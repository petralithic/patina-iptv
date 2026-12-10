//! Exact NBA fixture team IDs for cross-source team follows. Game identities stay independent.

use iptv_core::sports::{FixtureRef, LeagueKey, Team, TeamKey};

use super::directory;

const PREFIX: &str = "fixture:espn:basketball:nba:";

// Public franchise IDs referenced against the NBA team's Patina roster key.
// See https://github.com/machina-sports/sports-skills/blob/main/skills/nba-data/references/api-reference.md#team-ids
const NBA_TEAM_IDS: &[(&str, &str)] = &[
    ("1", "nba:atl"),
    ("2", "nba:bos"),
    ("17", "nba:bkn"),
    ("30", "nba:cha"),
    ("4", "nba:chi"),
    ("5", "nba:cle"),
    ("6", "nba:dal"),
    ("7", "nba:den"),
    ("8", "nba:det"),
    ("9", "nba:gsw"),
    ("10", "nba:hou"),
    ("11", "nba:ind"),
    ("12", "nba:lac"),
    ("13", "nba:lal"),
    ("29", "nba:mem"),
    ("14", "nba:mia"),
    ("15", "nba:mil"),
    ("16", "nba:min"),
    ("3", "nba:nop"),
    ("18", "nba:nyk"),
    ("25", "nba:okc"),
    ("19", "nba:orl"),
    ("20", "nba:phi"),
    ("21", "nba:phx"),
    ("22", "nba:por"),
    ("23", "nba:sac"),
    ("24", "nba:sas"),
    ("28", "nba:tor"),
    ("26", "nba:uta"),
    ("27", "nba:was"),
];

#[cfg(any(test, feature = "test-support"))]
const GENERATED_TEAM_IDS: &[(&str, &str)] = &[("generated-northport", "nba:northport")];

fn identities() -> impl Iterator<Item = (&'static str, &'static str)> {
    let identities = NBA_TEAM_IDS.iter().copied();
    #[cfg(any(test, feature = "test-support"))]
    let identities = identities.chain(GENERATED_TEAM_IDS.iter().copied());
    identities
}

pub(super) fn is_nba_source(source: &FixtureRef, league: &LeagueKey) -> bool {
    source.provider == "espn"
        && source.sport == "basketball"
        && source.league == directory::NBA
        && league.0 == directory::NBA
}

fn canonical_key(key: &str) -> Option<&'static str> {
    let id = key.strip_prefix(PREFIX)?;
    identities().find_map(|(provider, local)| (provider == id).then_some(local))
}

pub(super) fn canonical_follow(key: &str) -> Option<TeamKey> {
    canonical_key(key).map(|local| TeamKey(local.to_owned()))
}

pub(super) fn legacy_follow(key: &str) -> Option<String> {
    identities().find_map(|(provider, local)| (local == key).then(|| format!("{PREFIX}{provider}")))
}

pub(super) fn canonical_participant(team: &Team) -> Option<Team> {
    directory::nba_team(canonical_key(&team.key.0)?)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn nba_roster_mapping_is_one_to_one() {
        let ids: BTreeSet<_> = NBA_TEAM_IDS.iter().map(|(id, _)| id).collect();
        let keys: BTreeSet<_> = NBA_TEAM_IDS.iter().map(|(_, key)| key).collect();
        assert_eq!(NBA_TEAM_IDS.len(), 30);
        assert_eq!(ids.len(), NBA_TEAM_IDS.len());
        assert_eq!(keys.len(), NBA_TEAM_IDS.len());
        assert!(
            keys.into_iter()
                .all(|key| directory::nba_team(key).is_some())
        );
    }
}
