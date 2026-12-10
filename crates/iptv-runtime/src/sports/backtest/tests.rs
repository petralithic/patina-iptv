use iptv_core::sports::Team;
use iptv_core::sports::profile::{AiringFlags, ValidatedProfile};

use super::*;

fn profile() -> BoundProfile {
    ValidatedProfile::from_json(br#"{"schema":0,"rules":[
        {"id":"title","origin":"user","action":{"kind":"title","pattern":"(?<away>.+) @ (?<home>.+)"}},
        {"id":"class","origin":"user","action":{"kind":"channel_class","class":"team","pattern":".+"}},
        {"id":"unused","origin":"assistant","action":{"kind":"unmarked_replay"}}
    ]}"#)
        .unwrap()
        .bind(7, "demo-v1")
        .unwrap()
}

fn fixture(league: &LeagueKey, id: &str, kickoff: i64, teams: [&TeamKey; 2]) -> Event {
    Event {
        key: EventKey(id.into()),
        league: league.clone(),
        participants: teams
            .into_iter()
            .map(|key| Team {
                key: key.clone(),
                name: key.0.clone(),
                initials: String::new(),
            })
            .collect(),
        interval: Interval::new(kickoff, kickoff + 3_600),
        status: EventStatus::Scheduled,
        scores: None,
    }
}

fn claim(kickoff: i64, rule_ids: &[&str]) -> AiringClaim {
    AiringClaim {
        kickoff: Some(kickoff),
        rule_ids: rule_ids.iter().map(|&id| id.to_owned()).collect(),
        ..Default::default()
    }
}

#[test]
fn computes_exclusive_rule_outcomes_and_distinct_source_coverage() {
    let profile = profile();
    let league = LeagueKey("demo-league".into());
    let [north, lake, bay, red] =
        ["demo:north", "demo:lake", "demo:bay", "demo:red"].map(|name| TeamKey(name.into()));
    let id = Identity {
        source: 7,
        incarnation: "demo-v1".into(),
        channel: "demo-channel".into(),
    };
    let another_channel = Identity {
        channel: "demo-channel-2".into(),
        ..id.clone()
    };
    let other_playlist = Identity {
        source: 8,
        ..id.clone()
    };
    let other_incarnation = Identity {
        incarnation: "demo-v2".into(),
        ..id.clone()
    };
    let first = fixture(&league, "demo-1", 5_000, [&north, &lake]);
    let second = fixture(&league, "demo-2", 10_000, [&bay, &red]);
    let third = fixture(&league, "demo-3", 10_900, [&bay, &red]);
    let fourth = fixture(&league, "demo-4", 14_000, [&north, &red]);
    let canceled = Event {
        status: EventStatus::Canceled,
        ..fixture(&league, "demo-cancelled", 5_000, [&north, &lake])
    };
    let not_a_match = Event {
        participants: Vec::new(),
        ..fixture(&league, "demo-race", 5_000, [&north, &lake])
    };
    let clipped_fixture = fixture(&league, "demo-edge", 899, [&north, &red]);
    let covered = BTreeMap::from([(league.clone(), Interval::new(0, 25_000).unwrap())]);
    let fixtures = [
        first.clone(),
        first,
        second,
        third,
        fourth,
        canceled,
        not_a_match,
        clipped_fixture,
    ];
    let schedule = BacktestSchedule {
        window: Interval::new(0, 20_000).unwrap(),
        covered: &covered,
        fixtures: &fixtures,
    };
    let explained = claim(5_900, &["title", "class", "title", "not-local"]);
    let simulcast = claim(5_000, &["title"]);
    let ambiguity = claim(10_900, &["title"]);
    let fourth_claim = claim(14_000, &["title"]);
    let no_fixture = claim(6_000, &["title"]);
    let live_far = AiringClaim {
        flags: AiringFlags {
            live: true,
            ..Default::default()
        },
        ..claim(7_000, &["title"])
    };
    let wrong_team = AiringClaim {
        channel_class: ChannelClass::Team,
        ..claim(5_000, &["class"])
    };
    let replay = AiringClaim {
        flags: AiringFlags {
            replay: true,
            ..Default::default()
        },
        ..claim(5_000, &["title"])
    };
    let filler = AiringClaim {
        flags: AiringFlags {
            filler: true,
            ..Default::default()
        },
        ..claim(9_500, &["title"])
    };
    let clipped = claim(899, &["title"]);
    let plain_late = claim(7_000, &["title"]);
    let unresolved = LeagueKey("demo-uncovered".into());
    let listing = |claim, teams| BacktestClaim {
        channel: &id,
        claim,
        league: Some(&league),
        participants: Some(teams),
        channel_team: None,
    };

    let result = evaluate(
        &profile,
        schedule,
        [
            listing(&explained, [&lake, &north]),
            BacktestClaim {
                channel: &another_channel,
                ..listing(&simulcast, [&north, &lake])
            },
            listing(&ambiguity, [&bay, &red]),
            listing(&fourth_claim, [&north, &red]),
            listing(&no_fixture, [&north, &bay]),
            listing(&live_far, [&north, &lake]),
            BacktestClaim {
                channel_team: Some(&bay),
                ..listing(&wrong_team, [&north, &lake])
            },
            listing(&replay, [&north, &lake]),
            listing(&filler, [&bay, &red]),
            listing(&clipped, [&north, &red]),
            listing(&plain_late, [&north, &lake]),
            BacktestClaim {
                league: Some(&unresolved),
                ..listing(&no_fixture, [&north, &bay])
            },
            BacktestClaim {
                channel: &other_playlist,
                ..listing(&no_fixture, [&north, &bay])
            },
            BacktestClaim {
                channel: &other_incarnation,
                ..listing(&no_fixture, [&north, &bay])
            },
        ],
    );
    let coverage = FixtureCoverage {
        explained: 2,
        eligible: 4,
    };
    assert_eq!(
        result,
        SourceBacktest {
            source: SourceId(7),
            source_incarnation: "demo-v1".into(),
            report: BacktestReport {
                rules: vec![
                    RuleBacktest {
                        rule_id: "title".into(),
                        explained: 3,
                        contradicted: 3,
                        ambiguous: 1,
                        coverage,
                    },
                    RuleBacktest {
                        rule_id: "class".into(),
                        explained: 1,
                        contradicted: 1,
                        ambiguous: 0,
                        coverage: FixtureCoverage {
                            explained: 1,
                            eligible: 4,
                        },
                    },
                    RuleBacktest {
                        rule_id: "unused".into(),
                        explained: 0,
                        contradicted: 0,
                        ambiguous: 0,
                        coverage: FixtureCoverage {
                            explained: 0,
                            eligible: 4,
                        },
                    },
                ]
            },
            coverage,
            unresolved: vec![EventKey("demo-2".into()), EventKey("demo-3".into())],
        }
    );

    // A changed title format can leave every rule without a comparable claim.
    let format_break = evaluate(&profile, schedule, []);
    assert_eq!(
        format_break.coverage,
        FixtureCoverage {
            explained: 0,
            eligible: 4,
        }
    );
    assert_eq!(
        format_break.unresolved,
        ["demo-1", "demo-2", "demo-3", "demo-4"].map(|key| EventKey(key.into())),
    );
    assert!(format_break.report.rules.iter().all(|row| {
        row.explained == 0
            && row.contradicted == 0
            && row.ambiguous == 0
            && row.coverage == format_break.coverage
    }));

    let stale = evaluate(
        &profile,
        BacktestSchedule {
            covered: &BTreeMap::new(),
            ..schedule
        },
        [listing(&explained, [&lake, &north])],
    );
    assert_eq!(stale.coverage, FixtureCoverage::default());
    assert!(stale.unresolved.is_empty());
    assert!(
        stale
            .report
            .rules
            .iter()
            .all(|row| { row.explained == 0 && row.contradicted == 0 && row.ambiguous == 0 })
    );
}
