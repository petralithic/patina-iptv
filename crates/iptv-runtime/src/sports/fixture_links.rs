//! Reversible fixture linkage over exact approved provider and airing identities.
use super::{ArtworkTeamLink, SportsOption, SportsSnapshot, directory, fixture_team_ids, fixtures};
use iptv_core::sports::identity::{EventLinks, EventRecord, LinkAuthority, VerifiedLink};
use iptv_core::sports::{EventStatus, FixtureRef, Team, TeamKey};
use iptv_library::inspection::{SportsDismissal, SportsFixtureApproval};
use std::collections::{BTreeMap, BTreeSet};

/// An assessor explicitly links this approved fixture reference and participant mapping
/// to an already corroborated airing. No name match alone creates this authority.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixtureLinkApproval {
    pub(super) row: SportsFixtureApproval,
}

#[cfg(any(test, feature = "test-support"))]
impl FixtureLinkApproval {
    /// Records reviewed fixture team keys ordered like the local event's participants.
    pub fn new(
        fixture: FixtureRef,
        local: &SportsOption,
        fixture_teams: [TeamKey; 2],
        revision: String,
    ) -> Option<Self> {
        let proof = local.proof().ok()?;
        if !proof.initially_confirmed
            || fixture.league != proof.event.league.0
            || fixture_teams[0] == fixture_teams[1]
            || revision.is_empty()
        {
            return None;
        }
        Some(Self {
            row: SportsFixtureApproval {
                fixture: iptv_library::inspection::SportsFixtureRef {
                    provider: fixture.provider,
                    sport: fixture.sport,
                    league: fixture.league,
                    event: fixture.event,
                },
                airing: proof.dismissal.clone(),
                fixture_teams: fixture_teams.map(|team| team.0),
                review_revision: revision,
                persisted_at: 0,
            },
        })
    }
}

pub(super) fn project(
    snapshot: &mut SportsSnapshot,
    fixtures: fixtures::FixtureSnapshot,
    now: i64,
) {
    snapshot.fixture_coverage = fixtures.coverage;
    let mut originals: BTreeMap<_, _> = snapshot
        .events
        .iter()
        .map(|event| (event.key.clone(), None))
        .chain(
            fixtures
                .records
                .iter()
                .map(|record| (record.event.key.clone(), None)),
        )
        .collect();
    let mut active = BTreeMap::<FixtureRef, Vec<&SportsFixtureApproval>>::new();
    let mut verified = Vec::new();
    let mut published_mappings = BTreeMap::<_, Vec<_>>::new();
    if fixtures.coverage == fixtures::FixtureCoverage::Complete {
        let airings: BTreeMap<&SportsDismissal, &SportsOption> = snapshot
            .options
            .iter()
            .filter_map(|option| {
                let proof = option.proof().ok()?;
                (proof.initially_confirmed && proof.fresh_until.is_some_and(|until| now < until))
                    .then_some((&proof.dismissal, option))
            })
            .collect();
        for approval in &snapshot.fixture_approvals {
            if !airings.contains_key(&approval.airing) {
                continue;
            }
            let fixture = &approval.fixture;
            active
                .entry(FixtureRef {
                    provider: fixture.provider.clone(),
                    sport: fixture.sport.clone(),
                    league: fixture.league.clone(),
                    event: fixture.event.clone(),
                })
                .or_default()
                .push(approval);
        }
        let mut accepted = Vec::new();
        let mut candidates = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        for record in &fixtures.records {
            let Some(approvals) = active.get(&record.identity) else {
                continue;
            };
            let corroborated: Vec<_> = approvals
                .iter()
                .filter_map(|approval| {
                    let option = airings.get(&approval.airing)?;
                    let pair = reviewed_pair(approval, option)?;
                    same_fixture(record, option, approval).then_some((*approval, *option, pair))
                })
                .collect();
            let Some((_, _, first)) = corroborated.first() else {
                continue;
            };
            if corroborated.iter().any(|(_, _, pair)| pair != first) {
                continue;
            }
            for (_, option, _) in &corroborated {
                let key = &option.option.event;
                if candidates
                    .insert(key, &record.identity)
                    .is_some_and(|previous| previous != &record.identity)
                {
                    ambiguous.insert(key);
                }
            }
            accepted.push((record, corroborated));
        }
        for (record, corroborated) in accepted {
            for (approval, option, pair) in corroborated {
                let key = &option.option.event;
                if ambiguous.contains(key) {
                    continue;
                }
                if let Some(known) = originals.get_mut(key) {
                    let first = approval.persisted_at;
                    *known = Some(known.map_or(first, |recorded: i64| recorded.min(first)));
                }
                published_mappings
                    .entry(record.identity.clone())
                    .or_default()
                    .push((pair, option));
                verified.push(VerifiedLink {
                    first: option.option.event.clone(),
                    second: record.event.key.clone(),
                    authority: LinkAuthority::Fixture(record.identity.clone()),
                    revision: approval.review_revision.clone(),
                });
            }
        }
    }
    let originals: Vec<_> = originals
        .into_iter()
        .map(|(key, persisted_at)| EventRecord { key, persisted_at })
        .collect();
    let links = EventLinks::from_verified(&originals, &verified);
    let mut events: BTreeMap<_, _> = std::mem::take(&mut snapshot.events)
        .into_iter()
        .map(|event| (event.key.clone(), event))
        .collect();
    let mut artwork_links = BTreeMap::new();
    for record in fixtures.records {
        let fixture_event = &record.event;
        let canonical = links
            .canonical(&fixture_event.key)
            .unwrap_or(&fixture_event.key);
        if let Some(approvals) = published_mappings.get(&record.identity)
            && let Some((pair, _)) = approvals
                .iter()
                .find(|(_, option)| &option.option.event == canonical)
            && let Some(local) = events.get_mut(canonical)
        {
            local.scores = scores_in_local_order(&record, pair, &local.participants);
            for (pair, option) in approvals {
                if links.canonical(&option.option.event) == Some(canonical)
                    && let Ok(proof) = option.proof()
                    && same_teams(&local.participants, &proof.event.participants)
                {
                    for team in &proof.event.participants {
                        if let Some((_, key)) = pair.iter().find(|(local, _)| *local == team.key.0)
                        {
                            add_artwork_link(
                                &mut artwork_links,
                                &team.key,
                                ArtworkTeamLink::ReviewedAiring(TeamKey((*key).to_owned())),
                            );
                        }
                    }
                }
            }
            snapshot.fixture_events.insert(canonical.clone());
            snapshot
                .search
                .entry(canonical.clone())
                .or_default()
                .extend(directory::alias_words(
                    &fixture_event.league,
                    &fixture_event.participants,
                ));
        } else if let std::collections::btree_map::Entry::Vacant(entry) =
            events.entry(fixture_event.key.clone())
        {
            let mut event = record.event;
            if fixture_team_ids::is_nba_source(&record.identity, &event.league) {
                for team in &mut event.participants {
                    if let Some(local) = fixture_team_ids::canonical_participant(team) {
                        add_artwork_link(
                            &mut artwork_links,
                            &local.key,
                            ArtworkTeamLink::FixtureTeam(team.key.clone()),
                        );
                        *team = local;
                    }
                }
            }
            snapshot.fixture_events.insert(event.key.clone());
            entry.insert(event);
        }
    }
    for option in &mut snapshot.options {
        let Some(canonical) = links
            .canonical(&option.option.event)
            .filter(|key| **key != option.option.event)
        else {
            continue;
        };
        option.canonical = Some(canonical.clone());
        option.option.event = canonical.clone();
    }
    for (key, event) in events {
        let selected = links.canonical(&key).unwrap_or(&key);
        if selected != &key {
            continue;
        }
        snapshot
            .search
            .entry(key)
            .or_insert_with(|| directory::alias_words(&event.league, &event.participants));
        snapshot.events.push(event);
    }
    snapshot.links = links;
    snapshot.artwork_team_links = artwork_links
        .into_iter()
        .filter_map(|(team, provider)| Some((team, provider?)))
        .collect();
}

fn add_artwork_link(
    links: &mut BTreeMap<TeamKey, Option<ArtworkTeamLink>>,
    team: &TeamKey,
    link: ArtworkTeamLink,
) {
    links
        .entry(team.clone())
        .and_modify(|previous| {
            let Some(current) = previous.as_mut() else {
                return;
            };
            if current.provider_team() != link.provider_team() {
                *previous = None;
            } else if matches!(link, ArtworkTeamLink::FixtureTeam(_)) {
                *current = link.clone();
            }
        })
        .or_insert(Some(link));
}

fn same_fixture(
    record: &fixtures::FixtureRecord,
    option: &SportsOption,
    approval: &SportsFixtureApproval,
) -> bool {
    let Some(proof) = option.proof().ok() else {
        return false;
    };
    !matches!(
        record.event.status,
        EventStatus::Canceled | EventStatus::Postponed
    ) && record.event.league == proof.event.league
        && record
            .event
            .interval
            .is_some_and(|interval| interval.start() == proof.airing.start())
        && matches!(record.event.participants.as_slice(), [first, second] if
            (first.key.0 == approval.fixture_teams[0] && second.key.0 == approval.fixture_teams[1])
            || (first.key.0 == approval.fixture_teams[1] && second.key.0 == approval.fixture_teams[0]))
}

fn reviewed_pair<'a>(
    approval: &'a SportsFixtureApproval,
    option: &'a SportsOption,
) -> Option<[(&'a str, &'a str); 2]> {
    let [first, second] = option.proof().ok()?.event.participants.as_slice() else {
        return None;
    };
    let [upstream_first, upstream_second] = &approval.fixture_teams;
    if approval.review_revision.trim().is_empty()
        || first.key == second.key
        || upstream_first == upstream_second
    {
        return None;
    }
    let mut pair = [
        (first.key.0.as_str(), upstream_first.as_str()),
        (second.key.0.as_str(), upstream_second.as_str()),
    ];
    pair.sort_unstable();
    Some(pair)
}

fn same_teams(first: &[Team], second: &[Team]) -> bool {
    matches!((first, second), ([a, b], [c, d])
        if (a.key == c.key && b.key == d.key) || (a.key == d.key && b.key == c.key))
}

fn scores_in_local_order(
    record: &fixtures::FixtureRecord,
    pair: &[(&str, &str); 2],
    local: &[Team],
) -> Option<[u16; 2]> {
    let [first, second] = record.event.scores?;
    let [away, home] = record.event.participants.as_slice() else {
        return None;
    };
    let [local_first, local_second] = local else {
        return None;
    };
    let (_, upstream_first) = pair.iter().find(|(team, _)| *team == local_first.key.0)?;
    let (_, upstream_second) = pair.iter().find(|(team, _)| *team == local_second.key.0)?;
    if away.key.0 == *upstream_first && home.key.0 == *upstream_second {
        Some([first, second])
    } else if away.key.0 == *upstream_second && home.key.0 == *upstream_first {
        Some([second, first])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_reviewed_artwork_team_stays_ambiguous() {
        let mut links = BTreeMap::new();
        let local = TeamKey("generated-local".into());
        let fixture = TeamKey("generated-upstream".into());
        let reviewed = ArtworkTeamLink::ReviewedAiring(fixture.clone());
        let exact = ArtworkTeamLink::FixtureTeam(fixture);
        add_artwork_link(&mut links, &local, reviewed.clone());
        add_artwork_link(&mut links, &local, exact.clone());
        add_artwork_link(&mut links, &local, reviewed);
        assert_eq!(links[&local], Some(exact.clone()));
        add_artwork_link(
            &mut links,
            &local,
            ArtworkTeamLink::ReviewedAiring(TeamKey("generated-other".into())),
        );
        add_artwork_link(&mut links, &local, exact);
        assert_eq!(links[&local], None);
    }
}
