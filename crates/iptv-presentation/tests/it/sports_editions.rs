use std::collections::BTreeSet;

use iptv_core::sports::editions::{
    Edition, EditionFormat, EditionKey, EditionMembership, MedalStatus, Session, SessionKey,
    SportKey, StageKey,
};
use iptv_core::sports::{Event, EventKey, EventStatus, Interval, LeagueKey};
use iptv_presentation::sports::GroupKey;
use iptv_presentation::sports::editions::{
    EditionContent, EditionFilter, MedalFilter, SportFilter, edition_group,
};

#[test]
fn world_cup_uses_the_same_soccer_fixture_and_expires_after_retention() {
    let soccer = LeagueKey("soccer".into());
    let events = [
        fixture("fixture-01", &soccer, Some(100)),
        fixture("fixture-02", &soccer, Some(120)),
    ];
    let edition = edition("world-cup-edition", EditionFormat::League(soccer.clone()));
    let links = [membership(&edition, &events[0])];
    let group = edition_group(&edition, &events, &links, 299, EditionFilter::default())
        .expect("retained edition");
    assert_eq!(group.key, GroupKey::Edition(edition.key.0.clone()));
    let EditionContent::Games(games) = group.content else {
        panic!("league layout");
    };
    let soccer_group: Vec<_> = events
        .iter()
        .filter(|event| event.league == soccer)
        .collect();
    assert_eq!(soccer_group.len(), 2);
    assert_eq!(games.len(), 1);
    assert!(std::ptr::eq(games[0], soccer_group[0]));
    assert!(edition_group(&edition, &events, &links, 300, EditionFilter::default()).is_none());
}

#[test]
fn multi_sport_sessions_distinguish_reused_ids_and_only_filter_explicit_facets() {
    let league = LeagueKey("multi-sport".into());
    let edition = edition("multi-sport-edition", EditionFormat::MultiSport);
    let track = SportKey("track".into());
    let swim = SportKey("swimming".into());
    let final_stage = StageKey("final".into());
    let events = [
        fixture("track-medal", &league, Some(100)),
        fixture("swim-medal", &league, Some(120)),
        fixture("track-unknown", &league, None),
        fixture("track-morning", &league, Some(70)),
    ];
    let links = [
        EditionMembership {
            session: Some(session(&track, "2")),
            stage: Some(final_stage.clone()),
            medal: MedalStatus::Medal,
            ..membership(&edition, &events[0])
        },
        EditionMembership {
            session: Some(session(&swim, "2")),
            stage: Some(final_stage.clone()),
            medal: MedalStatus::Medal,
            ..membership(&edition, &events[1])
        },
        EditionMembership {
            session: Some(session(&track, "2")),
            stage: Some(final_stage.clone()),
            ..membership(&edition, &events[2])
        },
        EditionMembership {
            session: Some(session(&track, "10")),
            medal: MedalStatus::NonMedal,
            ..membership(&edition, &events[3])
        },
    ];
    let group = edition_group(&edition, &events, &links, 0, EditionFilter::default())
        .expect("full edition");
    let EditionContent::Sessions(rows) = group.content else {
        panic!("multi-sport session layout");
    };
    assert_eq!(
        rows.len(),
        3,
        "matching provider session IDs are scoped by sport"
    );
    assert_eq!(rows[0].session.sport, swim);
    assert_eq!(
        rows[1].events,
        [&events[3]],
        "sessions in the same sport sort by start"
    );
    assert_eq!(
        rows[2].events,
        [&events[0], &events[2]],
        "TBD sorts after timed sessions"
    );

    let follows = BTreeSet::from([track.clone()]);
    let filtered = edition_group(
        &edition,
        &events,
        &links,
        0,
        EditionFilter {
            stage: Some(&final_stage),
            medals: MedalFilter::MedalEvents,
            sport: SportFilter::Followed(&follows),
        },
    )
    .expect("followed sports still have a visible edition");
    let EditionContent::Sessions(rows) = filtered.content else {
        panic!("multi-sport session layout");
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session.sport, track);
    assert_eq!(rows[0].events, [&events[0]]);
}

#[test]
fn inconsistent_membership_does_not_pretend_to_place_a_session() {
    let edition = edition("multi-sport-edition", EditionFormat::MultiSport);
    let league = LeagueKey("multi-sport".into());
    let events = [fixture("published", &league, Some(100))];
    let link = EditionMembership {
        session: Some(session(&SportKey("track".into()), "1")),
        ..membership(&edition, &events[0])
    };
    let conflicting = EditionMembership {
        session: Some(session(&SportKey("swimming".into()), "1")),
        ..link.clone()
    };
    let links = [link, conflicting];
    let edition = edition_group(&edition, &events, &links, 0, EditionFilter::default())
        .expect("visible edition");
    assert_eq!(edition.content, EditionContent::Sessions(Vec::new()));
}

fn edition(id: &str, format: EditionFormat) -> Edition {
    Edition {
        key: EditionKey(id.into()),
        name: id.into(),
        format,
        visibility: Interval::new(0, 300).expect("generated edition window"),
    }
}

fn membership(edition: &Edition, event: &Event) -> EditionMembership {
    EditionMembership {
        edition: edition.key.clone(),
        event: event.key.clone(),
        session: None,
        stage: None,
        medal: MedalStatus::Unknown,
    }
}

fn session(sport: &SportKey, id: &str) -> Session {
    Session {
        sport: sport.clone(),
        sport_name: sport.0.clone(),
        key: SessionKey(id.into()),
        name: id.into(),
    }
}

fn fixture(id: &str, league: &LeagueKey, start: Option<i64>) -> Event {
    Event {
        key: EventKey(id.into()),
        league: league.clone(),
        participants: Vec::new(),
        interval: start.and_then(|start| Interval::new(start, start + 30)),
        status: EventStatus::Scheduled,
        scores: None,
    }
}
