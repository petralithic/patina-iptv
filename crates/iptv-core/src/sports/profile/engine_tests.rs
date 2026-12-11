use serde_json::{Value, json};

use super::*;
use crate::live::Identity;
use crate::sports::Access;

fn compile(rules: Value) -> Result<ValidatedProfile, ProfileError> {
    ValidatedProfile::from_json(&serde_json::to_vec(&json!({"schema": 0, "rules": rules})).unwrap())
}

fn profile(rules: Value) -> BoundProfile {
    compile(rules).unwrap().bind(7, "demo-v1").unwrap()
}

fn identity() -> Identity {
    Identity {
        source: 7,
        incarnation: "demo-v1".into(),
        channel: "demo-channel".into(),
    }
}

fn channel(identity: &Identity) -> ChannelInput<'_> {
    ChannelInput {
        identity,
        name: "Demo League: Northport",
        groups: &["Demo League", "Demo events"],
        guide_id: Some("demo-guide"),
    }
}

#[test]
fn rejects_unknown_fields_operations_and_version() {
    for invalid in [
        r#"{"schema":0,"rules":[],"source_fingerprint":"demo"}"#,
        r#"{"schema":0,"rules":[{"id":"a","origin":"user","backtest":{},"action":{"kind":"unmarked_replay"}}]}"#,
        r#"{"schema":0,"rules":[{"id":"a","origin":"user","scope":{"group":"demo"},"action":{"kind":"unmarked_replay"}}]}"#,
        r#"{"schema":0,"rules":[{"id":"a","origin":"user","action":{"kind":"unmarked_replay","extra":true}}]}"#,
        r#"{"schema":0,"rules":[{"id":"a","origin":"user","action":{"kind":"script"}}]}"#,
        r#"{"schema":0,"schema":0,"rules":[]}"#,
    ] {
        assert!(
            matches!(
                ValidatedProfile::from_json(invalid.as_bytes()),
                Err(ProfileError::InvalidJson { .. })
            ),
            "{invalid}"
        );
    }
    assert_eq!(
        ValidatedProfile::from_json(br#"{"schema":1,"rules":[]}"#).unwrap_err(),
        ProfileError::UnsupportedSchema(1)
    );
}

#[test]
fn rejects_invalid_rules_and_enforces_encoded_and_compiled_caps() {
    let rule = |id: Value, scope: Value, action: Value| {
        json!({
            "id": id, "origin": "user", "scope": scope, "action": action,
        })
    };
    let repeated = "é".repeat(MAX_FIELD_BYTES / 2);
    let oversized = format!("{repeated}x");
    let replay = json!({"kind":"unmarked_replay"});
    let complete = br#"{"schema":0,"rules":[]}"#;
    let mut document = complete.to_vec();
    document.resize(MAX_PROFILE_BYTES, b' ');
    assert!(ValidatedProfile::from_json(&document).is_ok());
    document.push(b' ');
    assert_eq!(
        ValidatedProfile::from_json(&document).unwrap_err(),
        ProfileError::TooLarge
    );

    let rules: Vec<_> = (0..=MAX_PROFILE_RULES)
        .map(|i| rule(json!(i.to_string()), json!({}), replay.clone()))
        .collect();
    assert!(compile(json!(rules[..MAX_PROFILE_RULES])).is_ok());
    assert_eq!(
        compile(json!(rules)).unwrap_err(),
        ProfileError::TooManyRules
    );

    assert!(compile(json!([rule(json!(repeated), json!({}), replay.clone())])).is_ok());
    for (scope, action, field) in [
        (
            json!({"guide_id":oversized}),
            replay.clone(),
            "scope.guide_id",
        ),
        (
            json!({"channel_class":"network"}),
            json!({"kind":"channel_class","class":"team","pattern":"a"}),
            "scope.channel_class",
        ),
        (
            json!({}),
            json!({"kind":"marker","flag":"live","token":" "}),
            "action.token",
        ),
        (
            json!({}),
            json!({"kind":"alias","spelling":"Demo","team":oversized}),
            "action.team",
        ),
        (
            json!({}),
            json!({"kind":"channel_class","class":"unknown","pattern":".*"}),
            "action.class",
        ),
        (
            json!({}),
            json!({"kind":"time_offset","minutes":MAX_OFFSET_MINUTES + 1}),
            "action.minutes",
        ),
        (
            json!({}),
            json!({"kind":"time_offset","minutes":i16::MIN}),
            "action.minutes",
        ),
        (
            json!({}),
            json!({"kind":"title","pattern":"(?<away>.+)"}),
            "action.pattern captures",
        ),
        (
            json!({}),
            json!({"kind":"next_game","pattern":"(?<away>.+)(?<home>.+)(?<time>.+)"}),
            "action.pattern captures",
        ),
        (
            json!({}),
            json!({"kind":"filler","pattern":"a".repeat(MAX_PATTERN_BYTES + 1)}),
            "action.pattern",
        ),
        (
            json!({}),
            json!({"kind":"filler","pattern":r"(a)\1"}),
            "action.pattern",
        ),
        (
            json!({}),
            json!({"kind":"filler","pattern":r"\p{L}{1000}"}),
            "action.pattern",
        ),
    ] {
        assert_eq!(
            compile(json!([rule(json!("demo"), scope, action)])).unwrap_err(),
            ProfileError::InvalidRule { index: 0, field },
        );
    }
    for id in [" ", oversized.as_str()] {
        assert_eq!(
            compile(json!([rule(json!(id), json!({}), replay.clone())])).unwrap_err(),
            ProfileError::InvalidRule {
                index: 0,
                field: "id"
            },
        );
    }
    let duplicate = rule(json!("demo"), json!({}), replay);
    assert_eq!(
        compile(json!([duplicate, duplicate])).unwrap_err(),
        ProfileError::InvalidRule {
            index: 1,
            field: "id"
        },
    );
}

#[test]
fn interprets_in_stages_and_reports_only_used_rules_in_document_order() {
    let profile = profile(json!([
        {"id":"title","origin":"user","scope":{"channel_class":"team"},"action":
            {"kind":"title","pattern":"^(?<league>[^:]+): (?<away>.+) @ (?<home>.+)$"}},
        {"id":"replay","origin":"user","scope":{"channel_class":"team"},"action":{"kind":"unmarked_replay"}},
        {"id":"class","origin":"user","scope":{"channel_group":"Demo League","guide_id":"demo-guide"},"action":
            {"kind":"channel_class","class":"team","pattern":"^(?<league>.+): (?<team>.+)$"}},
        {"id":"other-class","origin":"user","action":{"kind":"channel_class","class":"network","pattern":".+"}},
        {"id":"live","origin":"user","scope":{"channel_class":"team"},"action":{"kind":"marker","flag":"live","token":"ᴸᶦᵛᵉ"}},
        {"id":"new","origin":"user","action":{"kind":"marker","flag":"new","token":"[NEW]"}},
        {"id":"other-title","origin":"agent","action":{"kind":"title","pattern":"^(?<away>.+): (?<home>.+)$"}},
        {"id":"offset","origin":"user","action":{"kind":"time_offset","minutes":-30}},
        {"id":"other-offset","origin":"user","action":{"kind":"time_offset","minutes":30}},
    ]));
    let identity = identity();
    let channel = profile.for_channel(channel(&identity)).unwrap();
    assert_eq!(
        channel.interpret(AiringInput {
            title: "[NEW] ᴸᶦᵛᵉ Demo Cup: Northport @ Lake City ᴸᶦᵛᵉ",
            kickoff: Some(10_000),
            ..Default::default()
        }),
        AiringClaim {
            channel_class: ChannelClass::Team,
            flags: AiringFlags {
                live: true,
                new: true,
                ..Default::default()
            },
            participants: Some(["Northport".into(), "Lake City".into()]),
            kickoff: Some(8_200),
            league_hint: Some("Demo Cup".into()),
            channel_team_hint: Some("Northport".into()),
            rule_ids: ["title", "class", "live", "new", "offset"]
                .map(str::to_owned)
                .to_vec(),
        },
    );

    let replay = channel.interpret(AiringInput {
        title: "Demo Cup: Northport @ Lake Cityᴸᶦᵛᵉ",
        kickoff: Some(i64::MIN),
        ..Default::default()
    });
    assert!(replay.flags.replay);
    assert!(!replay.flags.live);
    assert_eq!(replay.kickoff, None);
    assert!(!replay.rule_ids.iter().any(|id| id == "offset"));

    let flagged = channel.interpret(AiringInput {
        title: "Demo Cup: Northport @ Lake City",
        flags: AiringFlags {
            new: true,
            ..Default::default()
        },
        ..Default::default()
    });
    assert!(flagged.flags.new);
    assert!(!flagged.flags.replay);
}

#[test]
fn scopes_use_exact_group_guide_and_source_incarnation() {
    let profile = profile(json!([
        {"id":"scoped","origin":"user","scope":{"channel_group":"Demo events","guide_id":"demo-guide"},"action":
            {"kind":"filler","pattern":"^No Game Today$"}},
    ]));
    let id = identity();
    let original = channel(&id);
    let input = AiringInput {
        title: "No Game Today",
        ..Default::default()
    };
    assert!(
        profile
            .for_channel(original)
            .unwrap()
            .interpret(input)
            .flags
            .filler
    );
    for mismatched in [
        ChannelInput {
            groups: &["demo events"],
            ..original
        },
        ChannelInput {
            guide_id: None,
            ..original
        },
        ChannelInput {
            guide_id: Some("demo-guide-2"),
            ..original
        },
    ] {
        assert!(
            !profile
                .for_channel(mismatched)
                .unwrap()
                .interpret(input)
                .flags
                .filler
        );
    }
    for identity in [
        Identity {
            source: 8,
            ..identity()
        },
        Identity {
            incarnation: "demo-v2".into(),
            ..identity()
        },
        Identity {
            channel: String::new(),
            ..identity()
        },
    ] {
        assert!(profile.for_channel(channel(&identity)).is_none());
    }
}

#[test]
fn future_announcements_are_filler_even_without_a_resolved_time() {
    let profile = profile(json!([
        {"id":"offset","origin":"user","action":{"kind":"time_offset","minutes":60}},
        {"id":"title","origin":"user","action":{"kind":"title","pattern":"^(?<away>.+) @ (?<home>.+)$"}},
        {"id":"filler","origin":"user","action":{"kind":"filler","pattern":"^Next event$"}},
        {"id":"future","origin":"user","action":{"kind":"next_game","pattern":
            r"^Next Game: (?<away>.+) @ (?<home>.+) on (?<date>\d{4}-\d\d-\d\d) at (?<time>.+) (?<tz>\S+)$"}},
    ]));
    let id = identity();
    let channel = profile.for_channel(channel(&id)).unwrap();
    for (zone, expected) in [
        ("UTC", Some(1_767_297_600)),
        ("EST", Some(1_767_315_600)),
        ("+05:30", Some(1_767_277_800)),
        ("ET", None),
        ("-00:00", None),
    ] {
        let description = format!("Next Game: Red Valley @ Bayview on 2026-01-01 at 7:00PM {zone}");
        let claim = channel.interpret(AiringInput {
            title: "Northport @ Lake City",
            description: Some(&description),
            kickoff: Some(45),
            ..Default::default()
        });
        assert!(claim.flags.filler);
        assert_eq!(claim.kickoff, expected, "{zone}");
        assert_eq!(
            claim.participants,
            Some(["Red Valley".into(), "Bayview".into()])
        );
        let expected_ids = if expected.is_some() {
            vec!["offset", "future"]
        } else {
            vec!["future"]
        };
        assert_eq!(claim.rule_ids, expected_ids);
    }
}

#[test]
fn never_truncates_provider_fields_or_captures_into_matches() {
    let profile = profile(json!([
        {"id":"class","origin":"user","action":{"kind":"channel_class","class":"network","pattern":"Demo"}},
        {"id":"marker","origin":"user","action":{"kind":"marker","flag":"live","token":"[LIVE]"}},
        {"id":"title","origin":"user","action":{"kind":"title","pattern":"(?<away>.+) @ (?<home>.+)"}},
        {"id":"future","origin":"user","action":{"kind":"next_game","pattern":
            r"Next Game: (?<away>.+) @ (?<home>.+) on (?<date>\S+) at (?<time>\S+) (?<tz>\S+)"}},
        {"id":"replay","origin":"user","action":{"kind":"unmarked_replay"}},
    ]));
    let oversized = format!("Demo{}", "é".repeat(MAX_REGEX_INPUT_BYTES / 2));
    let id = identity();
    let channel = profile
        .for_channel(ChannelInput {
            name: &oversized,
            ..channel(&id)
        })
        .unwrap();
    let title = format!("[LIVE] Northport @ Lake City {oversized}");
    let description =
        format!("Next Game: Northport @ Lake City on 2026-01-01 at 19:00 UTC {oversized}");
    assert_eq!(
        channel.interpret(AiringInput {
            title: &title,
            description: Some(&description),
            ..Default::default()
        }),
        AiringClaim::default()
    );

    let at_cap = "é".repeat(MAX_FIELD_BYTES / 2);
    let claim = channel.interpret(AiringInput {
        title: &format!("{at_cap} @ Lake City"),
        ..Default::default()
    });
    assert!(claim.participants.is_some());
    let claim = channel.interpret(AiringInput {
        title: &format!("{at_cap}x @ Lake City"),
        ..Default::default()
    });
    assert!(claim.participants.is_none());
    assert_eq!(claim.rule_ids, ["replay"]);
}

#[test]
fn appendix_profile_uses_default_and_explicit_scope() {
    let bytes = r#"{
        "schema": 0,
        "rules": [
            {
                "id": "live-marker",
                "origin": "user",
                "action": { "kind": "marker", "token": "ᴸᶦᵛᵉ", "flag": "live" }
            },
            {
                "id": "slot-title",
                "origin": "user",
                "scope": { "channel_group": "Demo event slots" },
                "action": { "kind": "title", "pattern": "^(?<away>.+?) @ (?<home>.+?)$" }
            }
        ]
    }"#;
    let profile = ValidatedProfile::from_json(bytes.as_bytes())
        .unwrap()
        .bind(7, "demo-v1")
        .unwrap();
    let identity = identity();
    let input = AiringInput {
        title: "Northport @ Lake City ᴸᶦᵛᵉ",
        ..Default::default()
    };
    let channel_input = channel(&identity);
    let unscoped = profile.for_channel(channel_input).unwrap().interpret(input);
    assert!(unscoped.flags.live);
    assert_eq!(unscoped.participants, None);
    let scoped = profile
        .for_channel(ChannelInput {
            groups: &["Demo event slots"],
            ..channel_input
        })
        .unwrap()
        .interpret(input);
    assert!(scoped.flags.live);
    assert_eq!(
        scoped.participants,
        Some(["Northport".into(), "Lake City".into()])
    );
}

#[test]
fn resolves_only_unambiguous_scoped_aliases() {
    let profile = profile(json!([
        {"id":"north","origin":"assistant","action":{"kind":"alias","spelling":"NP","team":"demo:northport"}},
        {"id":"north-dup","origin":"import","action":{"kind":"alias","spelling":"NP","team":"demo:northport"}},
        {"id":"north-other","origin":"agent","scope":{"guide_id":"demo-guide-2"},"action":
            {"kind":"alias","spelling":"NP","team":"demo:ridgefield"}},
    ]));
    let identity = identity();
    let input = channel(&identity);
    let channel = profile.for_channel(input).unwrap();
    assert_eq!(
        channel.interpret(AiringInput::default()),
        AiringClaim::default()
    );
    assert_eq!(channel.alias("np"), AliasMatch::Missing);
    assert_eq!(
        channel.alias("NP"),
        AliasMatch::Unique {
            team: &TeamKey("demo:northport".into()),
            rule_ids: vec!["north", "north-dup"],
        }
    );
    assert_eq!(
        profile
            .for_channel(ChannelInput {
                guide_id: Some("demo-guide-2"),
                ..input
            })
            .unwrap()
            .alias("NP"),
        AliasMatch::Ambiguous
    );
}

#[test]
fn pins_require_an_explicit_local_correction() {
    for origin in ["builtin", "induced", "assistant", "agent", "import", "user"] {
        let rejected = compile(json!([{
            "id": "pin",
            "origin": origin,
            "action": {
                "kind": "pin", "event": "demo-event", "channel": "demo-channel",
                "incarnation": "demo-v1"
            }
        }]))
        .unwrap_err();
        assert!(matches!(rejected, ProfileError::InvalidJson { .. }));
    }

    let identity = identity();
    let event = EventKey("demo-event".into());
    let pin = LocalPin::from_user_correction(event.clone(), identity.clone()).unwrap();
    assert!(pin.applies(&event, &identity, Access::Eligible, Some(100), 99));
    assert!(!pin.applies(&event, &identity, Access::Eligible, Some(100), 100));
    assert!(!pin.applies(&event, &identity, Access::Eligible, None, 99));
    assert!(!pin.applies(&event, &identity, Access::Restricted, Some(100), 99));
    assert!(!pin.applies(
        &EventKey("demo-event-2".into()),
        &identity,
        Access::Eligible,
        Some(100),
        99
    ));
    for other in [
        Identity {
            source: 8,
            ..identity.clone()
        },
        Identity {
            incarnation: "demo-v2".into(),
            ..identity.clone()
        },
        Identity {
            channel: "other-channel".into(),
            ..identity.clone()
        },
    ] {
        assert!(!pin.applies(&event, &other, Access::Eligible, Some(100), 99));
    }
}
