//! Portable league metadata shared by guide classification and fixture adapters.

use crate::message::key;

/// The expected shape of a fixture in a league's schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventShape {
    /// A game with two opposing teams.
    TeamMatch,
    /// A tournament or session whose field need not contain two teams.
    Tournament,
    /// A race with a field of entrants.
    Race,
    /// A tournament draw containing individual matches.
    Draw,
}

/// The two slugs in an ESPN fixture endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EspnLeague {
    /// Sport path segment.
    pub sport: &'static str,
    /// League path segment.
    pub league: &'static str,
    /// Enables schedule discovery for this endpoint after viewer consent.
    pub discovery_enabled: bool,
    /// Optional competition group in the scoreboard query.
    pub scoreboard_group: Option<u16>,
}

/// Stable league metadata. Display surfaces translate league names separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct League {
    /// Patina's provider-independent league key.
    pub key: &'static str,
    /// Catalog key for the league display name.
    pub name: &'static str,
    /// Folded guide aliases, with specific prefixes before shorter aliases.
    pub aliases: &'static [&'static str],
    /// Canonical team keys, names, initials and folded guide aliases in TSV order.
    pub team_aliases: Option<&'static str>,
    /// ESPN endpoint identity, where the league has one.
    pub espn: Option<EspnLeague>,
    /// Scheduled extent when no more specific extent can be presented.
    pub typical_minutes: i64,
    /// Expected schedule structure.
    pub shape: EventShape,
}

impl League {
    /// Leagues whose canonical team directories can establish exact game identity.
    pub fn supports_exact_team_identity(&self) -> bool {
        self.team_aliases.is_some()
    }
}

const fn espn(
    sport: &'static str,
    league: &'static str,
    discovery_enabled: bool,
) -> Option<EspnLeague> {
    Some(EspnLeague {
        sport,
        league,
        discovery_enabled,
        scoreboard_group: None,
    })
}

/// Canonical league key retained while FIFA World Cup discovery is paused.
pub const WORLD_CUP: &str = "world-cup";

/// League metadata. Endpoint identities are independent of provider consent and rollout.
pub const LEAGUES: &[League] = &[
    League {
        key: "nba",
        name: key("NBA"),
        aliases: &["nba basketball", "nba", "national basketball association"],
        team_aliases: Some(include_str!("nba-teams-v1.tsv")),
        espn: espn("basketball", "nba", true),
        typical_minutes: 135,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "nfl",
        name: key("NFL"),
        aliases: &["nfl football", "nfl", "national football league"],
        team_aliases: Some(include_str!("nfl-teams-v1.tsv")),
        espn: espn("football", "nfl", true),
        typical_minutes: 180,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "mlb",
        name: key("MLB"),
        aliases: &["mlb", "major league baseball"],
        team_aliases: Some(include_str!("mlb-teams-v1.tsv")),
        espn: espn("baseball", "mlb", true),
        typical_minutes: 180,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "ncaaf",
        name: key("College football"),
        aliases: &[
            "ncaa college football",
            "ncaa football",
            "ncaaf",
            "college football",
        ],
        team_aliases: None,
        espn: Some(EspnLeague {
            sport: "football",
            league: "college-football",
            discovery_enabled: true,
            scoreboard_group: Some(80),
        }),
        typical_minutes: 180,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "nhl",
        name: key("NHL"),
        aliases: &["nhl", "national hockey league"],
        team_aliases: Some(include_str!("nhl-teams-v1.tsv")),
        espn: espn("hockey", "nhl", true),
        typical_minutes: 150,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "premier-league",
        name: key("Premier League"),
        aliases: &["english premier league", "premier league", "epl"],
        team_aliases: None,
        espn: espn("soccer", "eng.1", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "champions-league",
        name: key("UEFA Champions League"),
        aliases: &["uefa champions league"],
        team_aliases: None,
        espn: espn("soccer", "uefa.champions", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: WORLD_CUP,
        name: key("FIFA World Cup"),
        aliases: &["fifa world cup"],
        team_aliases: None,
        espn: espn("soccer", "fifa.world", false),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "ncaab",
        name: key("Men's college basketball"),
        aliases: &[
            "mens college basketball",
            "men s college basketball",
            "ncaa men s basketball",
            "ncaam",
            "ncaab",
        ],
        team_aliases: None,
        espn: Some(EspnLeague {
            sport: "basketball",
            league: "mens-college-basketball",
            discovery_enabled: true,
            scoreboard_group: Some(50),
        }),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "ncaawb",
        name: key("Women's college basketball"),
        aliases: &[
            "womens college basketball",
            "women s college basketball",
            "ncaa women s basketball",
            "ncaaw",
            "ncaawb",
        ],
        team_aliases: None,
        espn: Some(EspnLeague {
            sport: "basketball",
            league: "womens-college-basketball",
            discovery_enabled: true,
            scoreboard_group: Some(50),
        }),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "europa-league",
        name: key("UEFA Europa League"),
        aliases: &["uefa europa league", "europa league"],
        team_aliases: None,
        espn: espn("soccer", "uefa.europa", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "conference-league",
        name: key("UEFA Conference League"),
        aliases: &[
            "uefa europa conference league",
            "uefa conference league",
            "conference league",
        ],
        team_aliases: None,
        espn: espn("soccer", "uefa.europa.conf", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "ncaah",
        name: key("Men's college hockey"),
        aliases: &[
            "mens college hockey",
            "men s college hockey",
            "ncaa hockey",
            "college hockey",
            "ncaah",
        ],
        team_aliases: None,
        espn: espn("hockey", "mens-college-hockey", true),
        typical_minutes: 150,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "championship",
        name: key("EFL Championship"),
        aliases: &[
            "english league championship",
            "english championship",
            "efl championship",
        ],
        team_aliases: None,
        espn: espn("soccer", "eng.2", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "la-liga",
        name: key("La Liga"),
        aliases: &["spanish la liga", "la liga", "laliga"],
        team_aliases: None,
        espn: espn("soccer", "esp.1", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "ligue-1",
        name: key("Ligue 1"),
        aliases: &["french ligue 1", "ligue 1"],
        team_aliases: None,
        espn: espn("soccer", "fra.1", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "bundesliga",
        name: key("Bundesliga"),
        aliases: &["german bundesliga", "bundesliga"],
        team_aliases: None,
        espn: espn("soccer", "ger.1", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "serie-a",
        name: key("Serie A"),
        aliases: &["italian serie a", "serie a"],
        team_aliases: None,
        espn: espn("soccer", "ita.1", true),
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "soccer",
        name: key("Soccer"),
        aliases: &["soccer", "association football"],
        team_aliases: None,
        espn: None,
        typical_minutes: 120,
        shape: EventShape::TeamMatch,
    },
    League {
        key: "pga",
        name: key("PGA Tour"),
        aliases: &["pga tour", "pga golf", "pga"],
        team_aliases: None,
        espn: espn("golf", "pga", false),
        typical_minutes: 240,
        shape: EventShape::Tournament,
    },
    League {
        key: "f1",
        name: key("Formula 1"),
        aliases: &["formula 1", "formula one", "f1"],
        team_aliases: None,
        espn: espn("racing", "f1", false),
        typical_minutes: 120,
        shape: EventShape::Race,
    },
    League {
        key: "atp",
        name: key("ATP Tour"),
        aliases: &["atp tour", "atp tennis", "atp"],
        team_aliases: None,
        espn: espn("tennis", "atp", false),
        typical_minutes: 120,
        shape: EventShape::Draw,
    },
    League {
        key: "wta",
        name: key("WTA Tour"),
        aliases: &["wta tour", "wta tennis", "wta"],
        team_aliases: None,
        espn: espn("tennis", "wta", false),
        typical_minutes: 120,
        shape: EventShape::Draw,
    },
    League {
        key: "olympics",
        name: key("Olympics"),
        aliases: &["olympic games", "olympics"],
        team_aliases: None,
        espn: None,
        typical_minutes: 120,
        shape: EventShape::Tournament,
    },
];

/// Finds metadata by its stable Patina league key.
pub fn league(key: &str) -> Option<&'static League> {
    LEAGUES.iter().find(|league| league.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn league_keys_are_unique_and_lookup_is_exact() {
        for (index, entry) in LEAGUES.iter().enumerate() {
            assert_eq!(league(entry.key), Some(entry), "{} resolves", entry.key);
            assert!(
                LEAGUES[index + 1..]
                    .iter()
                    .all(|later| later.key != entry.key),
                "{} is listed once",
                entry.key
            );
            assert!(!entry.aliases.is_empty() && entry.typical_minutes > 0);
        }
        assert_eq!(league("NBA"), None, "keys are case sensitive");
        assert_eq!(league("generated-league"), None);
        assert_eq!(league(""), None);
    }

    #[test]
    fn only_leagues_with_team_directories_support_exact_team_identity() {
        let exact: Vec<_> = LEAGUES
            .iter()
            .filter(|entry| entry.supports_exact_team_identity())
            .map(|entry| entry.key)
            .collect();
        assert_eq!(exact, ["nba", "nfl", "mlb", "nhl"]);
        for key in exact {
            let directory = league(key).and_then(|entry| entry.team_aliases);
            let teams = directory
                .expect("team directory")
                .lines()
                .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
                .count();
            assert!(teams >= 30, "{key} lists every team, got {teams}");
        }
        let premier = league("premier-league").expect("premier league");
        assert!(!premier.supports_exact_team_identity());
        assert_eq!(premier.shape, EventShape::TeamMatch);
    }

    #[test]
    fn espn_endpoints_carry_a_scoreboard_group_only_when_declared() {
        assert_eq!(
            espn("hockey", "nhl", false),
            Some(EspnLeague {
                sport: "hockey",
                league: "nhl",
                discovery_enabled: false,
                scoreboard_group: None,
            })
        );
        let nfl = league("nfl").and_then(|entry| entry.espn).expect("nfl");
        assert_eq!((nfl.sport, nfl.league), ("football", "nfl"));
        assert!(nfl.discovery_enabled && nfl.scoreboard_group.is_none());
        let college = league("ncaaf").and_then(|entry| entry.espn).expect("ncaaf");
        assert_eq!(college.scoreboard_group, Some(80));
        assert_eq!(league("soccer").and_then(|entry| entry.espn), None);
        for key in ["pga", "f1", "atp", "wta"] {
            let entry = league(key).expect(key);
            assert!(
                !entry.espn.expect(key).discovery_enabled,
                "{key} waits for rollout"
            );
            assert_ne!(entry.shape, EventShape::TeamMatch);
        }
    }
}
