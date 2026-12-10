//! A local guide with consecutive games on separate channels.

use std::fmt::Write as _;

/// Three generated stations and their current/upcoming guide for native Sports tests.
pub fn generated_sports_guide(now: i64) -> String {
    let now = now.div_euclid(60) * 60;
    let mut xml = String::from("<tv>");
    for (id, name) in [("a", "Local A"), ("b", "Local B"), ("c", "Local C")] {
        write!(
            xml,
            "<channel id=\"{id}\"><display-name>{name}</display-name></channel>"
        )
        .expect("writing generated XML into a String");
    }
    for (id, start, end, title, category) in [
        ("a", now - 1_800, now + 3_600, "Generated live", "News"),
        (
            "b",
            now - 1_800,
            now + 3_600,
            "Northport vs Lake City",
            "NBA",
        ),
        ("c", now + 3_600, now + 9_000, "Northport vs Summit", "NBA"),
        (
            "c",
            now + 10_800,
            now + 16_200,
            "Northport vs Bayview replay",
            "NBA",
        ),
    ] {
        let start = iptv_epg::format_xmltv_time(start);
        let end = iptv_epg::format_xmltv_time(end);
        let live = if category == "NBA" && !title.ends_with("replay") {
            "<live/>"
        } else {
            ""
        };
        write!(
            xml,
            "<programme channel=\"{id}\" start=\"{start}\" stop=\"{end}\">\
             <title>{title}</title><category>{category}</category>{live}</programme>"
        )
        .expect("writing generated XML into a String");
    }
    xml.push_str("</tv>");
    xml
}

use std::sync::Arc;

use iptv_core::sports::{
    Event, EventKey, EventStatus, FixtureCoverage, FixtureRef, Interval, LeagueKey, Team, TeamKey,
};
use iptv_runtime::Runtime;
use iptv_runtime::commands::sports::{FixtureRecord, Role, SyntheticProvider};

pub(crate) fn install_for_setup(runtime: &Runtime) {
    let now = crate::kit::clock::schedule_now_unix();
    let (start, end, status, scores) = match std::env::var("PATINA_TEST_SPORTS_FIXTURES").as_deref()
    {
        Ok("1") => (now - 120, now + 2 * 3600, EventStatus::Live, Some([29, 24])),
        Ok("late") => (
            now + 17 * 3600,
            now + 19 * 3600,
            EventStatus::Scheduled,
            None,
        ),
        _ => return,
    };
    let teams = [
        ("Northport", "NP", "northport"),
        ("Lake City", "LC", "lake-city"),
    ];
    let league = LeagueKey("nba".to_owned());
    let fixture = FixtureRecord {
        identity: FixtureRef {
            provider: "synthetic".to_owned(),
            sport: "basketball".to_owned(),
            league: "nba".to_owned(),
            event: "setup-one".to_owned(),
        },
        event: Event {
            key: EventKey("synthetic/setup-one".to_owned()),
            league,
            participants: teams
                .into_iter()
                .map(|(name, initials, slug)| Team {
                    key: TeamKey(format!("nba/{slug}")),
                    name: name.to_owned(),
                    initials: initials.to_owned(),
                })
                .collect(),
            interval: Interval::new(start, end),
            status,
            scores,
        },
        roles: vec![Role::Home, Role::Away],
        season: None,
        edition: None,
        broadcasts: Vec::new(),
        logos: Vec::new(),
    };
    runtime.set_synthetic_sports_provider(Some(Arc::new(SyntheticProvider::new(
        vec![fixture],
        FixtureCoverage::Complete,
    ))));
}
