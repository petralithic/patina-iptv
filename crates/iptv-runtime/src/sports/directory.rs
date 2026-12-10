//! Versioned local guide aliases. Fixture-provider IDs require a separate mapping.
use iptv_core::sports::{AiringKind, LeagueKey, Team, TeamKey};
use iptv_epg::Broadcast;

pub(super) const NBA: &str = "nba";
pub(super) const OTHER: &str = "other-sports";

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
    aliases: &'static [&'static str],
}

macro_rules! team {
    ($key:literal, $name:literal, $initials:literal $(, $alias:literal)*) => {
        Entry { key: $key, name: $name, initials: $initials, aliases: &[$($alias),*] }
    };
}

const NBA_TEAMS_V1: &[Entry] = &[
    team!("atl", "Atlanta Hawks", "ATL", "hawks"),
    team!("bos", "Boston Celtics", "BOS", "celtics"),
    team!("bkn", "Brooklyn Nets", "BKN", "nets"),
    team!("cha", "Charlotte Hornets", "CHA", "hornets"),
    team!("chi", "Chicago Bulls", "CHI", "bulls"),
    team!("cle", "Cleveland Cavaliers", "CLE", "cavaliers", "cavs"),
    team!("dal", "Dallas Mavericks", "DAL", "mavericks", "mavs"),
    team!("den", "Denver Nuggets", "DEN", "nuggets"),
    team!("det", "Detroit Pistons", "DET", "pistons"),
    team!("gsw", "Golden State Warriors", "GSW", "warriors"),
    team!("hou", "Houston Rockets", "HOU", "rockets"),
    team!("ind", "Indiana Pacers", "IND", "pacers"),
    team!(
        "lac",
        "Los Angeles Clippers",
        "LAC",
        "la clippers",
        "clippers"
    ),
    team!("lal", "Los Angeles Lakers", "LAL", "la lakers", "lakers"),
    team!("mem", "Memphis Grizzlies", "MEM", "grizzlies"),
    team!("mia", "Miami Heat", "MIA", "heat"),
    team!("mil", "Milwaukee Bucks", "MIL", "bucks"),
    team!(
        "min",
        "Minnesota Timberwolves",
        "MIN",
        "timberwolves",
        "wolves"
    ),
    team!("nop", "New Orleans Pelicans", "NOP", "pelicans"),
    team!("nyk", "New York Knicks", "NYK", "knicks"),
    team!("okc", "Oklahoma City Thunder", "OKC", "thunder"),
    team!("orl", "Orlando Magic", "ORL", "magic"),
    team!("phi", "Philadelphia 76ers", "PHI", "76ers", "sixers"),
    team!("phx", "Phoenix Suns", "PHX", "suns"),
    team!(
        "por",
        "Portland Trail Blazers",
        "POR",
        "trail blazers",
        "blazers"
    ),
    team!("sac", "Sacramento Kings", "SAC", "kings"),
    team!("sas", "San Antonio Spurs", "SAS", "spurs"),
    team!("tor", "Toronto Raptors", "TOR", "raptors"),
    team!("uta", "Utah Jazz", "UTA", "jazz"),
    team!("was", "Washington Wizards", "WAS", "wizards"),
];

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

fn teams() -> impl Iterator<Item = &'static Entry> {
    let teams = NBA_TEAMS_V1.iter();
    #[cfg(any(test, feature = "test-support"))]
    let teams = teams.chain(SYNTHETIC_TEAMS);
    teams
}

fn team(league: &str, text: &str) -> Option<Team> {
    if league != NBA {
        return None;
    }
    let value = teams().find(|entry| {
        text == iptv_search::fold(entry.name)
            || text.eq_ignore_ascii_case(entry.initials)
            || entry.aliases.contains(&text)
    })?;
    Some(Team {
        key: TeamKey(format!("{NBA}:{}", value.key)),
        name: value.name.to_owned(),
        initials: value.initials.to_owned(),
    })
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
            for alias in entry.aliases {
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
    let (league, body) = league_and_body(&title, &category)?;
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
    let body = body.strip_prefix("live ").unwrap_or(body);
    let body = body.strip_suffix(" live").unwrap_or(body);
    let pair = [" at ", " versus ", " vs ", " v "]
        .into_iter()
        .find_map(|separator| {
            let (left, right) = body.split_once(separator)?;
            let away = team(league, left)?;
            let home = team(league, right)?;
            (away.key != home.key).then_some([away, home])
        });
    let teams = pair.map_or_else(Vec::new, Vec::from);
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

fn has_word(title: &str, words: &[&str]) -> bool {
    title.split_whitespace().any(|word| words.contains(&word))
}
