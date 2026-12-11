use serde_json::json;

use super::*;

fn profile_json() -> serde_json::Value {
    json!({
        "schema": PROFILE_SCHEMA_V0,
        "rules": [
            {"id": "live-mark", "origin": "builtin",
             "action": {"kind": "marker", "token": "LIVE", "flag": "live"}},
            {"id": "repeat", "origin": "induced",
             "scope": {"channel_group": "Generated Sports"},
             "action": {"kind": "unmarked_replay"}},
            {"id": "filler", "origin": "assistant",
             "action": {"kind": "filler", "pattern": "^Coming Up"}},
            {"id": "slots", "origin": "agent",
             "scope": {"guide_id": "arena.example", "channel_class": "event_slot"},
             "action": {"kind": "channel_class", "pattern": "^Arena (?P<league>\\w+)",
                        "class": "competition_slot"}},
            {"id": "matchup", "origin": "import",
             "action": {"kind": "title", "pattern": "(?P<away>.+) at (?P<home>.+)"}},
            {"id": "next", "origin": "user",
             "action": {"kind": "next_game",
                        "pattern": "(?P<away>.+) at (?P<home>.+) (?P<date>\\S+) (?P<time>\\S+) (?P<tz>\\S+)"}},
            {"id": "shift", "origin": "user",
             "action": {"kind": "time_offset", "minutes": -60}},
            {"id": "alias", "origin": "user",
             "action": {"kind": "alias", "spelling": "Generated FC", "team": "generated-fc"}}
        ]
    })
}

#[test]
fn every_v0_operation_round_trips_and_an_omitted_scope_matches_everything() {
    let profile: SourceProfile = serde_json::from_value(profile_json()).expect("valid profile");
    assert_eq!(profile.schema, PROFILE_SCHEMA_V0);
    assert_eq!(profile.rules.len(), 8);
    assert_eq!(profile.rules[0].scope, RuleScope::default());
    assert_eq!(
        profile.rules[0].action,
        RuleAction::Marker {
            token: "LIVE".into(),
            flag: MarkerFlag::Live,
        }
    );
    assert_eq!(profile.rules[1].action, RuleAction::UnmarkedReplay {});
    assert_eq!(
        profile.rules[1].scope.channel_group.as_deref(),
        Some("Generated Sports")
    );
    assert_eq!(
        profile.rules[3].scope,
        RuleScope {
            channel_group: None,
            guide_id: Some("arena.example".into()),
            channel_class: Some(ChannelClass::EventSlot),
        }
    );
    assert!(matches!(
        profile.rules[3].action,
        RuleAction::ChannelClass {
            class: ChannelClass::CompetitionSlot,
            ..
        }
    ));
    assert_eq!(
        profile.rules[6].action,
        RuleAction::TimeOffset { minutes: -60 }
    );
    assert_eq!(
        profile.rules[7].action,
        RuleAction::Alias {
            spelling: "Generated FC".into(),
            team: TeamKey("generated-fc".into()),
        }
    );
    let origins: Vec<_> = profile.rules.iter().map(|rule| rule.origin).collect();
    assert_eq!(
        origins,
        [
            RuleOrigin::Builtin,
            RuleOrigin::Induced,
            RuleOrigin::Assistant,
            RuleOrigin::Agent,
            RuleOrigin::Import,
            RuleOrigin::User,
            RuleOrigin::User,
            RuleOrigin::User,
        ]
    );

    let encoded = serde_json::to_value(&profile).expect("encode profile");
    assert_eq!(
        encoded["rules"][1]["action"],
        json!({"kind": "unmarked_replay"})
    );
    assert_eq!(encoded["rules"][0]["scope"]["channel_class"], json!(null));
    let decoded: SourceProfile = serde_json::from_value(encoded).expect("decode profile");
    assert_eq!(decoded, profile);
}

#[test]
fn unknown_fields_operations_and_labels_are_rejected_at_every_level() {
    let reject = |mutate: &dyn Fn(&mut serde_json::Value), expected: &str| {
        let mut document = profile_json();
        mutate(&mut document);
        let error = serde_json::from_value::<SourceProfile>(document)
            .expect_err(expected)
            .to_string();
        assert!(error.contains(expected), "{expected:?} not in {error:?}");
    };
    reject(
        &|doc| doc["authority"] = json!("watch"),
        "unknown field `authority`",
    );
    reject(
        &|doc| doc["rules"][0]["confidence"] = json!(1),
        "unknown field `confidence`",
    );
    reject(
        &|doc| doc["rules"][1]["scope"]["source"] = json!(2),
        "unknown field `source`",
    );
    reject(
        &|doc| doc["rules"][2]["action"]["flags"] = json!("i"),
        "unknown field `flags`",
    );
    reject(
        &|doc| doc["rules"][1]["action"]["minutes"] = json!(5),
        "unknown field `minutes`",
    );
    reject(
        &|doc| doc["rules"][0]["action"] = json!({"kind": "pin", "event": "generated-game"}),
        "unknown variant `pin`",
    );
    reject(
        &|doc| doc["rules"][0]["action"] = json!({"kind": "rewrite", "pattern": "x"}),
        "unknown variant `rewrite`",
    );
    reject(
        &|doc| doc["rules"][0]["action"] = json!({"token": "LIVE", "flag": "live"}),
        "missing field `kind`",
    );
    reject(
        &|doc| doc["rules"][0]["origin"] = json!("provider"),
        "unknown variant `provider`",
    );
    reject(
        &|doc| doc["rules"][0]["action"]["flag"] = json!("filler"),
        "unknown variant `filler`",
    );
    reject(
        &|doc| doc["rules"][3]["action"]["class"] = json!("league"),
        "unknown variant `league`",
    );
    reject(
        &|doc| doc["rules"][6]["action"]["minutes"] = json!(40_000),
        "invalid value",
    );
    reject(
        &|doc| {
            doc.as_object_mut().expect("object").remove("schema");
        },
        "missing field `schema`",
    );
}

#[test]
fn channel_roles_and_airing_claims_start_unknown_and_unmarked() {
    assert_eq!(ChannelClass::default(), ChannelClass::Unknown);
    for (class, name) in [
        (ChannelClass::Unknown, "unknown"),
        (ChannelClass::Network, "network"),
        (ChannelClass::Team, "team"),
        (ChannelClass::EventSlot, "event_slot"),
        (ChannelClass::CompetitionSlot, "competition_slot"),
    ] {
        assert_eq!(serde_json::to_value(class).expect("encode"), json!(name));
        assert_eq!(
            serde_json::from_value::<ChannelClass>(json!(name)).expect("decode"),
            class
        );
    }
    let claim = AiringClaim::default();
    assert_eq!(claim.channel_class, ChannelClass::Unknown);
    assert_eq!(claim.flags, AiringFlags::default());
    assert!(!(claim.flags.live || claim.flags.new || claim.flags.replay || claim.flags.filler));
    assert!(claim.participants.is_none() && claim.kickoff.is_none());
    assert!(claim.rule_ids.is_empty());
}

fn event() -> EventKey {
    EventKey("generated:game-1".into())
}

fn arena() -> Identity {
    Identity {
        source: 1,
        incarnation: "generated-catalog".into(),
        channel: "arena-3".into(),
    }
}

#[test]
fn a_local_pin_needs_a_bounded_non_blank_event_and_channel() {
    assert!(LocalPin::from_user_correction(event(), arena()).is_some());
    let longest = "g".repeat(MAX_FIELD_BYTES);
    assert!(
        LocalPin::from_user_correction(
            EventKey(longest.clone()),
            Identity {
                channel: longest.clone(),
                incarnation: longest.clone(),
                ..arena()
            },
        )
        .is_some(),
        "the limit itself is accepted"
    );

    let too_long = "g".repeat(MAX_FIELD_BYTES + 1);
    for invalid in ["", "   ", too_long.as_str()] {
        assert!(LocalPin::from_user_correction(EventKey(invalid.into()), arena()).is_none());
        assert!(
            LocalPin::from_user_correction(
                event(),
                Identity {
                    channel: invalid.into(),
                    ..arena()
                }
            )
            .is_none()
        );
        assert!(
            LocalPin::from_user_correction(
                event(),
                Identity {
                    incarnation: invalid.into(),
                    ..arena()
                }
            )
            .is_none()
        );
    }
}

#[test]
fn a_local_pin_applies_only_to_its_exact_eligible_and_fresh_airing() {
    let pin = LocalPin::from_user_correction(event(), arena()).expect("valid pin");
    let now = 1_000;
    assert!(pin.applies(&event(), &arena(), Access::Eligible, Some(now + 1), now));

    assert!(
        !pin.applies(&event(), &arena(), Access::Eligible, Some(now), now),
        "freshness is half-open"
    );
    assert!(
        !pin.applies(&event(), &arena(), Access::Eligible, None, now),
        "unknown freshness never applies"
    );
    assert!(
        !pin.applies(&event(), &arena(), Access::Restricted, Some(now + 1), now),
        "a correction never overrides restricted access"
    );
    assert!(!pin.applies(
        &EventKey("generated:game-2".into()),
        &arena(),
        Access::Eligible,
        Some(now + 1),
        now
    ));
    for other in [
        Identity {
            source: 2,
            ..arena()
        },
        Identity {
            incarnation: "recreated-catalog".into(),
            ..arena()
        },
        Identity {
            channel: "arena-4".into(),
            ..arena()
        },
    ] {
        assert!(!pin.applies(&event(), &other, Access::Eligible, Some(now + 1), now));
    }
}

#[test]
fn backtest_reports_start_empty_and_keep_counts_per_rule() {
    let empty = BacktestReport::default();
    assert!(empty.rules.is_empty());
    assert_eq!(
        serde_json::to_value(&empty).expect("encode"),
        json!({"rules": []})
    );
    assert_eq!(
        FixtureCoverage::default(),
        FixtureCoverage {
            explained: 0,
            eligible: 0
        }
    );

    let report: BacktestReport = serde_json::from_value(json!({
        "rules": [{
            "rule_id": "matchup",
            "explained": 12,
            "contradicted": 1,
            "ambiguous": 2,
            "coverage": {"explained": 9, "eligible": 10}
        }]
    }))
    .expect("report");
    let rule = &report.rules[0];
    assert_eq!(rule.rule_id, "matchup");
    assert_eq!(
        (rule.explained, rule.contradicted, rule.ambiguous),
        (12, 1, 2)
    );
    assert_eq!(
        rule.coverage,
        FixtureCoverage {
            explained: 9,
            eligible: 10
        }
    );
    let encoded = serde_json::to_value(&report).expect("encode");
    assert_eq!(
        serde_json::from_value::<BacktestReport>(encoded).expect("decode"),
        report
    );
    assert!(
        serde_json::from_value::<BacktestReport>(json!({
            "rules": [{"rule_id": "matchup", "explained": -1, "contradicted": 0,
                       "ambiguous": 0, "coverage": {"explained": 0, "eligible": 0}}]
        }))
        .is_err(),
        "counts are unsigned"
    );
}
