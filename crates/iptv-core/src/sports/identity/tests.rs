use crate::sports::WatchStatus;

use super::*;

#[test]
fn earliest_persisted_original_wins_in_any_link_order() {
    let records = [
        record("a-unsaved", None),
        record("b-saved", Some(10)),
        record("c-earliest", Some(5)),
        record("d-same-time", Some(5)),
    ];
    let links = [
        link(&records[1], &records[0]),
        link(&records[1], &records[2]),
        link(&records[3], &records[0]),
        link(&records[1], &records[3]),
    ];
    let projection = EventLinks::from_verified(&records, &links);
    assert_eq!(projection.redirects().count(), 3);
    assert_eq!(projection.original_records().count(), 4);
    for record in &records {
        assert_eq!(projection.canonical(&record.key), Some(&records[2].key));
    }

    let mut reordered = records.clone();
    reordered.reverse();
    let mut reversed_links = links;
    reversed_links.reverse();
    assert_eq!(
        projection,
        EventLinks::from_verified(&reordered, &reversed_links)
    );
}

#[test]
fn losing_link_authority_restores_originals_and_keeps_dismissals_local() {
    let records = [
        record("observed-original", Some(5)),
        record("later-local-observation", Some(10)),
    ];
    let linked = EventLinks::from_verified(&records, &[link(&records[0], &records[1])]);
    assert_eq!(linked.canonical(&records[1].key), Some(&records[0].key));
    let option = WatchOption {
        event: records[1].key.clone(),
        channel: channel(),
        airing: interval(),
        revision: "revision-1".into(),
        name: "Arena 3".into(),
        status: WatchStatus::Confirmed,
    };
    let dismissal = Dismissal::for_original(&option);
    let canonical_option = WatchOption {
        event: records[0].key.clone(),
        ..option.clone()
    };
    assert!(
        !dismissal.applies_to(&canonical_option),
        "no transfer across display aliases"
    );

    let split = EventLinks::from_verified(&records, &[]);
    assert_eq!(split.canonical(&records[1].key), Some(&records[1].key));
    assert_eq!(split.redirects().count(), 0);
    assert!(
        dismissal.applies_to(&option),
        "original choice survives regrouping"
    );
    for candidate in [
        WatchOption {
            channel: Identity {
                source: 2,
                ..channel()
            },
            ..option.clone()
        },
        WatchOption {
            channel: Identity {
                incarnation: "recreated-catalog".into(),
                ..channel()
            },
            ..option.clone()
        },
        WatchOption {
            channel: Identity {
                channel: "arena-4".into(),
                ..channel()
            },
            ..option.clone()
        },
        WatchOption {
            airing: Interval::new(1, 120).expect("shifted airing"),
            ..option.clone()
        },
        WatchOption {
            revision: "revision-2".into(),
            ..option.clone()
        },
    ] {
        assert!(!dismissal.applies_to(&candidate));
    }
}

#[test]
fn unsaved_component_is_deterministic_and_missing_records_are_never_invented() {
    let records = [record("known-a", None), record("known-b", None)];
    let missing = record("not-in-owner", None);
    let invalid = VerifiedLink {
        revision: String::new(),
        ..link(&records[0], &records[1])
    };
    let projection = EventLinks::from_verified(&records, &[invalid, link(&records[0], &missing)]);
    assert_eq!(projection.canonical(&records[1].key), Some(&records[1].key));
    assert_eq!(projection.canonical(&missing.key), None);

    let projection = EventLinks::from_verified(&records, &[link(&records[1], &records[0])]);
    assert_eq!(projection.canonical(&records[1].key), Some(&records[0].key));
}

fn record(key: &str, persisted_at: Option<i64>) -> EventRecord {
    EventRecord {
        key: EventKey(key.into()),
        persisted_at,
    }
}

fn link(first: &EventRecord, second: &EventRecord) -> VerifiedLink {
    VerifiedLink {
        first: first.key.clone(),
        second: second.key.clone(),
        authority: LinkAuthority::Airing {
            channel: channel(),
            interval: interval(),
        },
        revision: "revision-1".into(),
    }
}

fn channel() -> Identity {
    Identity {
        source: 1,
        incarnation: "original-catalog".into(),
        channel: "arena-3".into(),
    }
}

fn interval() -> Interval {
    Interval::new(0, 120).expect("generated airing")
}
