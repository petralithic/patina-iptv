//! Coordinates optional owner-approved artwork for the foreground Sports window.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use iptv_core::sports::{FixtureCoverage, LeagueKey, TeamKey};
use iptv_presentation::sports::{RowKey, rows};
use iptv_runtime::{
    Runtime,
    commands::sports::{
        ArtworkCache, ArtworkPolicy, ArtworkTeamLink, ArtworkVisibility, FixtureSnapshot,
        FixtureWindow, LogoCandidate, ProviderTeam, VettedArtwork,
    },
};
use nsh_core::prelude::*;

use crate::stores::sports::{
    SportsStore,
    artwork::{Mark, TeamArtwork},
};

const MAX_TEAM_LOGOS: usize = 12;
const MAX_INLINE_BYTES: usize = 8 * 1024 * 1024;
const MARK_REVISION: &str = "team-mark";

/// Binds one Sports window to its owner's separately approved artwork cache.
/// A missing policy or consent leaves rows on their initials.
pub(crate) fn provide_team_artwork(
    store: SportsStore,
    runtime: Rc<Runtime>,
    visible: Memo<bool>,
    fixture_revision: Signal<u64>,
    now: Memo<i64>,
    approved_links: impl Fn() -> BTreeMap<TeamKey, ArtworkTeamLink> + 'static,
    policy: impl Fn() -> Option<ArtworkPolicy> + 'static,
) {
    let cache = Rc::new(OnceCell::<ArtworkCache>::new());
    let logos = signal(BTreeMap::new());
    let generation = signal(0_u64);
    let current_policy = stored(None::<ArtworkPolicy>);
    TeamArtwork::provide(logos);
    cleanup({
        let cache = Rc::clone(&cache);
        move || {
            if let Some(cache) = cache.get() {
                cache.set_visibility(ArtworkVisibility::Hidden);
                cache.set_policy(None);
            }
        }
    });

    let teams = computed(move || {
        let focus = store.focus();
        let events = store.group_events(&focus.group);
        let rows = rows(&events);
        let start = focus
            .row
            .and_then(|key| rows.iter().position(|row| row.key == key))
            .map_or(0, |index| index.saturating_sub(3));
        rows.into_iter()
            .skip(start)
            .filter_map(|row| match row.key {
                RowKey::Team(key) => Some(key),
                _ => None,
            })
            .take(MAX_TEAM_LOGOS)
            .collect::<Vec<_>>()
    });
    effect(move || {
        let _ = fixture_revision.get();
        let current_time = now.get();
        let is_visible = visible.get();
        let approved = policy().filter(|_| runtime.sports_fixtures_enabled());
        let revision = generation.get_untracked().wrapping_add(1);
        generation.set(revision);
        let changed = current_policy.with(|previous| {
            let changed = *previous != approved;
            *previous = approved.clone();
            changed
        });
        if changed {
            logos.set(BTreeMap::new());
            if let Some(cache) = cache.get() {
                cache.set_policy(approved.clone());
            }
        }

        let Some(approved) = approved.filter(|_| is_visible) else {
            logos.set(BTreeMap::new());
            if let Some(cache) = cache.get() {
                cache.set_visibility(ArtworkVisibility::Hidden);
            }
            return;
        };
        // UI state is installed before the runtime service starts. Create the
        // cache only once that owner accepts an approved foreground request.
        let cache = cache.get_or_init(|| runtime.sports_artwork(raster_extent));
        cache.set_policy(Some(approved.clone()));
        cache.set_visibility(ArtworkVisibility::Visible);
        let keys = teams.get();
        if keys.is_empty() {
            logos.set(BTreeMap::new());
            return;
        }
        let fixtures = FixtureWindow::new(LeagueKey("nba".into()), store.window())
            .as_ref()
            .map(|window| runtime.cached_sports_fixtures(window, current_time))
            .unwrap_or_default();
        let keys = visible_sources(&keys, &approved_links(), &fixtures, &approved);
        logos.update(|logos| logos.retain(|key, mark| keys.get(key) == Some(&mark.team)));
        if keys.is_empty() {
            return;
        }

        let runtime = Rc::clone(&runtime);
        let cache = cache.clone();
        crate::wiring::tasks::spawn_in_app(async move {
            let current =
                || generation.try_get() == Some(revision) && runtime.sports_fixtures_enabled();
            let _ = runtime.refresh_sports_team_directory(current_time).await;
            if !current() {
                return;
            }
            let directory = runtime.cached_sports_team_directory(current_time);
            let choices = candidates(&keys, &directory, &fixtures, &approved);
            logos.update(|logos| logos.retain(|key, _| choices.contains_key(key)));
            for (key, (source, alternatives)) in choices {
                let mut result = None;
                for (provider, candidate) in alternatives {
                    if !current() {
                        return;
                    }
                    if let Ok(Some(artwork)) = cache
                        .fetch(provider, candidate, MARK_REVISION, current_time)
                        .await
                    {
                        result = Some(artwork);
                        break;
                    }
                }
                if !current() {
                    return;
                }
                logos.update(|logos| {
                    logos.remove(&key);
                    if let Some(artwork) = result {
                        let inline = raster_uri(&artwork);
                        let used = logos.values().map(|mark| mark.data.len()).sum::<usize>();
                        if used + inline.len() <= MAX_INLINE_BYTES {
                            logos.insert(
                                key,
                                Mark {
                                    team: source,
                                    data: inline.into(),
                                },
                            );
                        }
                    }
                });
            }
        });
    });
}

fn raster_extent(bytes: &[u8]) -> Option<(u32, u32)> {
    match crate::host::image_extent(bytes) {
        crate::host::Extent::Pixels(width, height) => Some((width, height)),
        _ => None,
    }
}

fn raster_uri(artwork: &VettedArtwork) -> String {
    let bytes = artwork.bytes();
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else {
        "image/webp"
    };
    nsh_core::platform::clipboard::data_uri(mime, bytes)
}

fn visible_sources(
    rows: &[TeamKey],
    links: &BTreeMap<TeamKey, ArtworkTeamLink>,
    fixtures: &FixtureSnapshot,
    approved: &ArtworkPolicy,
) -> BTreeMap<TeamKey, TeamKey> {
    let participating: BTreeSet<_> = fixtures
        .records
        .iter()
        .filter(|record| record.identity.provider == approved.provider())
        .flat_map(|record| record.event.participants.iter().map(|team| &team.key))
        .collect();
    rows.iter()
        .filter_map(|row| {
            let source = match (links.get(row), fixtures.coverage) {
                (
                    Some(ArtworkTeamLink::FixtureTeam(team)),
                    FixtureCoverage::Partial | FixtureCoverage::Complete,
                )
                | (Some(ArtworkTeamLink::ReviewedAiring(team)), FixtureCoverage::Complete) => team,
                _ => row,
            };
            participating
                .contains(source)
                .then(|| (row.clone(), source.clone()))
        })
        .collect()
}

type Candidate<'a> = (&'a str, &'a LogoCandidate);
type Alternatives<'a> = (TeamKey, Vec<Candidate<'a>>);

fn candidates<'a>(
    teams: &BTreeMap<TeamKey, TeamKey>,
    directory: &'a [ProviderTeam],
    fixtures: &'a FixtureSnapshot,
    approved: &ArtworkPolicy,
) -> BTreeMap<TeamKey, Alternatives<'a>> {
    let directory_marks = directory.iter().flat_map(|team| {
        team.logos
            .iter()
            .filter(|logo| logo.team == team.team.key)
            .map(|logo| (team.provider.as_str(), logo))
    });
    let fixture_marks = fixtures.records.iter().flat_map(|record| {
        record
            .logos
            .iter()
            .filter(|logo| {
                record
                    .event
                    .participants
                    .iter()
                    .any(|team| team.key == logo.team)
            })
            .map(|logo| (record.identity.provider.as_str(), logo))
    });
    let visible: BTreeSet<_> = teams.values().collect();
    let fixture_marks = preferred_marks(fixture_marks, &visible, approved);
    let directory_marks = preferred_marks(directory_marks, &visible, approved);
    teams
        .iter()
        .filter_map(|(row, key)| {
            let fixture = fixture_marks.get(key).copied();
            let directory = directory_marks
                .get(key)
                .copied()
                .filter(|(_, logo)| fixture.is_none_or(|(_, primary)| primary.href != logo.href));
            let alternatives: Vec<_> = fixture.into_iter().chain(directory).collect();
            (!alternatives.is_empty()).then(|| (row.clone(), (key.clone(), alternatives)))
        })
        .collect()
}

fn preferred_marks<'a>(
    marks: impl Iterator<Item = Candidate<'a>>,
    teams: &BTreeSet<&TeamKey>,
    approved: &ArtworkPolicy,
) -> BTreeMap<&'a TeamKey, Candidate<'a>> {
    let mut selected = BTreeMap::<_, Candidate<'a>>::new();
    for (provider, logo) in marks {
        if !teams.contains(&logo.team) || !approved.allows(provider, &logo.href) {
            continue;
        }
        let dark = logo.variant.as_deref() == Some("dark");
        // Live TV and Sports share dark logo wells in every Patina palette.
        selected
            .entry(&logo.team)
            .and_modify(|current| {
                if dark && current.1.variant.as_deref() != Some("dark") {
                    *current = (provider, logo);
                }
            })
            .or_insert((provider, logo));
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_core::sports::Team;

    #[test]
    fn marks_require_the_displayed_team_identity_and_reviewed_origin() {
        let exact = TeamKey("fixture:espn:basketball:nba:generated".into());
        let local = TeamKey("nba:generated".into());
        let team = |key, provider: &str, logos| ProviderTeam {
            provider: provider.into(),
            team: Team {
                key,
                name: "Generated Team".into(),
                initials: "GT".into(),
            },
            logos,
        };
        let logo = |team: TeamKey, href: &str| LogoCandidate {
            team,
            href: href.into(),
            variant: None,
        };
        let approved_origin = "https://marks.synthetic.invalid";
        let approved_url = "https://marks.synthetic.invalid/team.png";
        let directory = [
            team(
                exact.clone(),
                "generated-other",
                vec![logo(exact.clone(), approved_url)],
            ),
            team(
                exact.clone(),
                "espn",
                vec![
                    logo(local.clone(), approved_url),
                    logo(exact.clone(), "https://other.synthetic.invalid/team.png"),
                    logo(exact.clone(), approved_url),
                ],
            ),
        ];
        let policy = ArtworkPolicy::new("espn", "generated", &[approved_origin]).unwrap();
        let fixtures = FixtureSnapshot::default();
        let unrelated = TeamKey("nba:unrelated".into());
        let canonical = TeamKey("nba:generated-canonical".into());
        let rows = [
            exact.clone(),
            local.clone(),
            canonical.clone(),
            unrelated.clone(),
        ];
        let links = BTreeMap::from([
            (
                local.clone(),
                ArtworkTeamLink::ReviewedAiring(exact.clone()),
            ),
            (
                canonical.clone(),
                ArtworkTeamLink::FixtureTeam(exact.clone()),
            ),
        ]);
        let mut fixtures = fixtures;
        use iptv_core::sports::{Event, EventKey, EventStatus, FixtureRef};
        use iptv_runtime::commands::sports::FixtureRecord;
        fixtures.records.push(FixtureRecord {
            identity: FixtureRef {
                provider: "espn".into(),
                sport: "basketball".into(),
                league: "nba".into(),
                event: "generated".into(),
            },
            event: Event {
                key: EventKey("generated".into()),
                league: LeagueKey("nba".into()),
                participants: vec![directory[1].team.clone()],
                interval: None,
                status: EventStatus::Scheduled,
                scores: None,
            },
            roles: Vec::new(),
            season: None,
            edition: None,
            broadcasts: Vec::new(),
            logos: vec![
                logo(
                    exact.clone(),
                    "https://marks.synthetic.invalid/fixture-neutral.png",
                ),
                LogoCandidate {
                    variant: Some("dark".into()),
                    ..logo(
                        exact.clone(),
                        "https://marks.synthetic.invalid/fixture-dark.png",
                    )
                },
            ],
        });
        fixtures.coverage = FixtureCoverage::Stale;
        let delayed = visible_sources(&rows, &links, &fixtures, &policy);
        assert_eq!(delayed, BTreeMap::from([(exact.clone(), exact.clone())]));
        fixtures.coverage = FixtureCoverage::Partial;
        let partial = visible_sources(&rows, &links, &fixtures, &policy);
        assert_eq!(
            partial,
            BTreeMap::from([
                (exact.clone(), exact.clone()),
                (canonical.clone(), exact.clone()),
            ])
        );
        let matched = candidates(&partial, &directory, &fixtures, &policy);
        assert_eq!(
            matched[&canonical].1[0].1.href,
            "https://marks.synthetic.invalid/fixture-dark.png"
        );
        fixtures.coverage = FixtureCoverage::Complete;
        let visible = visible_sources(&rows, &links, &fixtures, &policy);
        let matched = candidates(&visible, &directory, &fixtures, &policy);
        assert_eq!(matched.len(), 3);
        assert_eq!(
            matched[&exact].1[0].1.href,
            "https://marks.synthetic.invalid/fixture-dark.png"
        );
        assert_eq!(matched[&exact].1[1].1.href, approved_url);
        assert_eq!(matched[&local].0, exact);
        assert!(!matched.contains_key(&unrelated));
    }
}
