//! Versioned local guide aliases. Fixture-provider IDs require a separate mapping.
use iptv_core::sports::{AiringKind, Interval, LeagueKey, Team, TeamKey};
use iptv_epg::Broadcast;

pub(super) const NBA: &str = "nba";
pub(super) const OTHER: &str = "other-sports";

/// Stable grid extents keep changes to a broadcast's actual finish out of cell geometry.
pub(super) fn nominal_interval(league: &LeagueKey, kickoff: i64) -> Option<Interval> {
    let minutes = match league.0.as_str() {
        NBA => 135,
        "nfl" | "ncaaf" | "mlb" => 180,
        "nhl" => 150,
        _ => 120,
    };
    Interval::new(kickoff, kickoff.checked_add(minutes * 60)?)
}

const LEAGUES: &[(&str, &[&str])] = &[
    (NBA, &["nba", "national basketball association"]),
    ("nfl", &["nfl", "national football league"]),
    ("mlb", &["mlb", "major league baseball"]),
    ("ncaaf", &["ncaaf", "college football"]),
    ("nhl", &["nhl", "national hockey league"]),
    ("soccer", &["soccer", "association football"]),
];

#[derive(Clone, Copy)]
struct Entry {
    key: &'static str,
    name: &'static str,
    initials: &'static str,
    aliases: &'static str,
}

// Canonical names are sports directory data. Interface labels are translated separately.
const NBA_TEAMS_V1: &str = include_str!("nba-teams-v1.tsv");

#[cfg(any(test, feature = "test-support"))]
macro_rules! team {
    ($key:literal, $name:literal, $initials:literal) => {
        Entry {
            key: $key,
            name: $name,
            initials: $initials,
            aliases: "",
        }
    };
}

#[cfg(any(test, feature = "test-support"))]
const SYNTHETIC_TEAMS: &[Entry] = &[
    team!("northport", "Northport", "NP"),
    team!("lake-city", "Lake City", "LC"),
    team!("bayview", "Bayview", "BV"),
    team!("red-valley", "Red Valley", "RV"),
    team!("east-bay", "East Bay", "EB"),
    team!("milltown", "Milltown", "MT"),
    team!("summit", "Summit", "SU"),
];

fn teams() -> impl Iterator<Item = Entry> {
    let teams = NBA_TEAMS_V1
        .lines()
        .filter(|row| !row.starts_with('#'))
        .filter_map(|row| {
            let mut fields = row.splitn(4, '\t');
            Some(Entry {
                key: fields.next()?,
                name: fields.next()?,
                initials: fields.next()?,
                aliases: fields.next()?,
            })
        });
    #[cfg(any(test, feature = "test-support"))]
    let teams = teams.chain(SYNTHETIC_TEAMS.iter().copied());
    teams
}

fn team(league: &str, text: &str) -> Option<Team> {
    if league != NBA {
        return None;
    }
    let value = teams().find(|entry| {
        text == iptv_search::fold(entry.name)
            || text.eq_ignore_ascii_case(entry.initials)
            || entry
                .aliases
                .split('|')
                .any(|alias| !alias.is_empty() && text == alias)
    })?;
    Some(roster_team(value))
}

fn roster_team(entry: Entry) -> Team {
    Team {
        key: TeamKey(format!("{NBA}:{}", entry.key)),
        name: entry.name.to_owned(),
        initials: entry.initials.to_owned(),
    }
}

pub(super) fn nba_team(key: &str) -> Option<Team> {
    let key = key.strip_prefix("nba:")?;
    teams().find(|entry| entry.key == key).map(roster_team)
}

pub(super) fn alias_words(league: &LeagueKey, participants: &[Team]) -> Vec<String> {
    let mut words = iptv_search::tokens(&league.0);
    if let Some((_, aliases)) = LEAGUES.iter().find(|(key, _)| *key == league.0) {
        for alias in *aliases {
            words.extend(iptv_search::tokens(alias));
        }
    }
    for participant in participants {
        words.extend(iptv_search::tokens(&participant.name));
        words.extend(iptv_search::tokens(&participant.initials));
        if league.0 == NBA
            && let Some(key) = participant.key.0.strip_prefix("nba:")
            && let Some(entry) = teams().find(|entry| entry.key == key)
        {
            for alias in entry.aliases.split('|').filter(|alias| !alias.is_empty()) {
                words.extend(iptv_search::tokens(alias));
            }
        }
    }
    words
}

pub(super) struct Listing {
    pub league: LeagueKey,
    pub teams: Vec<Team>,
    pub kind: AiringKind,
}

fn league_and_body<'a>(title: &'a str, category: &str) -> Option<(&'static str, &'a str)> {
    let title_league = LEAGUES.iter().find_map(|(key, aliases)| {
        aliases.iter().find_map(|alias| {
            title.strip_prefix(alias).and_then(|suffix| {
                (suffix.is_empty() || suffix.starts_with(' ')).then(|| (*key, suffix.trim()))
            })
        })
    });
    if let Some((key, body)) = title_league {
        // A conflicting, explicitly named league is not evidence for either one.
        if LEAGUES
            .iter()
            .any(|(other, aliases)| *other != key && aliases.contains(&category))
        {
            return Some((OTHER, title));
        }
        return Some((key, body));
    }
    LEAGUES
        .iter()
        .find_map(|(key, aliases)| aliases.contains(&category).then_some((*key, title)))
        .or_else(|| {
            matches!(category, "sports" | "sport" | "sporting event").then_some((OTHER, title))
        })
}

pub(super) fn parse(title: &str, category: &str, broadcast: Broadcast) -> Option<Listing> {
    let title = iptv_search::fold(title);
    let category = iptv_search::fold(category);
    let (league, body) = match league_and_body(&title, &category) {
        Some(listing) => listing,
        None if category.is_empty() => {
            // Some XMLTV lineups leave category blank. An exact roster pair
            // makes the listing discoverable, but supplies no Watch authority.
            return Some(Listing {
                league: LeagueKey(NBA.to_owned()),
                teams: Vec::from(matchup(NBA, without_live_marker(&title))?),
                kind: AiringKind::Unknown,
            });
        }
        None => return None,
    };
    let explicitly_live = body.starts_with("live ") || body.ends_with(" live");
    let kind = if broadcast == Broadcast::PreviouslyShown
        || has_word(
            &title,
            &["replay", "repeat", "encore", "classic", "tape", "delayed"],
        ) {
        AiringKind::Replay
    } else if has_word(
        &title,
        &[
            "highlight",
            "highlights",
            "pregame",
            "postgame",
            "preview",
            "recap",
            "studio",
            "analysis",
            "countdown",
        ],
    ) || title.contains("pre game")
        || title.contains("post game")
    {
        AiringKind::Studio
    } else if broadcast == Broadcast::Live || explicitly_live {
        AiringKind::FirstRun
    } else {
        AiringKind::Unknown
    };
    let teams = matchup(league, without_live_marker(body)).map_or_else(Vec::new, Vec::from);
    Some(Listing {
        league: LeagueKey(league.to_owned()),
        kind: if teams.len() != 2 && kind == AiringKind::FirstRun {
            AiringKind::Unknown
        } else {
            kind
        },
        teams,
    })
}

fn without_live_marker(title: &str) -> &str {
    let title = title.strip_prefix("live ").unwrap_or(title);
    title.strip_suffix(" live").unwrap_or(title)
}

fn matchup(league: &str, title: &str) -> Option<[Team; 2]> {
    [" at ", " versus ", " vs ", " v "]
        .into_iter()
        .find_map(|separator| {
            let (left, right) = title.split_once(separator)?;
            let away = team(league, left)?;
            let home = team(league, right)?;
            (away.key != home.key).then_some([away, home])
        })
}

fn has_word(title: &str, words: &[&str]) -> bool {
    title.split_whitespace().any(|word| words.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untitled_league_metadata_yields_discovery_without_first_run_authority() {
        let event = parse("Northport vs Lake City", "", Broadcast::Live).unwrap();
        assert_eq!(event.league.0, NBA);
        assert_eq!(event.teams.len(), 2);
        assert_eq!(event.kind, AiringKind::Unknown);
        assert!(parse("Northport vs Unrecognized", "", Broadcast::Live).is_none());
        assert!(parse("Northport vs Lake City", "News", Broadcast::Live).is_none());
    }
}
