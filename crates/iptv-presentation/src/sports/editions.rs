//! Edition navigation and explicit stage, sport and medal filtering.

use std::collections::{BTreeMap, BTreeSet};

use iptv_core::sports::editions::{
    Edition, EditionFormat, EditionMembership, MedalStatus, Session, SessionKey, SportKey, StageKey,
};
use iptv_core::sports::{Event, EventKey};

use super::GroupKey;

/// Optional selection among the sports offered by a multi-sport edition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SportFilter<'a> {
    /// Show every sport.
    #[default]
    All,
    /// Show one selected sport.
    Sport(&'a SportKey),
    /// Show sports explicitly followed by the viewer.
    Followed(&'a BTreeSet<SportKey>),
}

/// Filter based on published medal metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MedalFilter {
    /// Include events without complete metadata.
    #[default]
    All,
    /// Require an explicit medal event.
    MedalEvents,
}

/// Filters a temporary edition using normalized, explicitly supplied facets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditionFilter<'a> {
    /// Selected stage, requiring an explicit stage association if set.
    pub stage: Option<&'a StageKey>,
    /// Medal event restriction.
    pub medals: MedalFilter,
    /// Sport selection for a multi-sport edition.
    pub sport: SportFilter<'a>,
}

impl EditionFilter<'_> {
    fn allows(self, membership: &EditionMembership) -> bool {
        if self
            .stage
            .is_some_and(|stage| membership.stage.as_ref() != Some(stage))
            || (self.medals == MedalFilter::MedalEvents && membership.medal != MedalStatus::Medal)
        {
            return false;
        }
        match self.sport {
            SportFilter::All => true,
            SportFilter::Sport(sport) => membership
                .session
                .as_ref()
                .is_some_and(|session| &session.sport == sport),
            SportFilter::Followed(follows) => membership
                .session
                .as_ref()
                .is_some_and(|session| follows.contains(&session.sport)),
        }
    }
}

/// A session row inside its edition and sport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow<'a> {
    /// Session identity and display data.
    pub session: &'a Session,
    /// Canonical fixtures in kickoff order, followed by any TBD fixtures.
    pub events: Vec<&'a Event>,
}

/// Group content using the same fixture references as the regular guide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditionContent<'a> {
    /// Fixtures for an existing league, in kickoff order.
    Games(Vec<&'a Event>),
    /// One set of session rows per sport, ordered by sport and kickoff.
    Sessions(Vec<SessionRow<'a>>),
}

/// A visible temporary edition and its filtered content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditionGroup<'a> {
    /// Identity used by navigation and restoration.
    pub key: GroupKey,
    /// Edition to display.
    pub edition: &'a Edition,
    /// Display data for this edition.
    pub content: EditionContent<'a>,
}

/// Projects one visible edition from explicit membership in the current event snapshot.
/// Contradictory memberships for the same event within an edition are left unresolved.
pub fn edition_group<'a>(
    edition: &'a Edition,
    events: &'a [Event],
    memberships: &'a [EditionMembership],
    now: i64,
    filter: EditionFilter<'_>,
) -> Option<EditionGroup<'a>> {
    if !edition.visible_at(now) {
        return None;
    }

    let mut by_event = BTreeMap::<&EventKey, Option<&EditionMembership>>::new();
    for membership in memberships
        .iter()
        .filter(|membership| membership.edition == edition.key)
    {
        by_event
            .entry(&membership.event)
            .and_modify(|previous| {
                if *previous != Some(membership) {
                    *previous = None;
                }
            })
            .or_insert(Some(membership));
    }

    let linked = events.iter().filter_map(|event| {
        let membership = by_event.remove(&event.key)??;
        filter.allows(membership).then_some((event, membership))
    });
    let content = match &edition.format {
        EditionFormat::League(league) => {
            let mut games: Vec<_> = linked
                .filter_map(|(event, membership)| {
                    (&event.league == league && membership.session.is_none()).then_some(event)
                })
                .collect();
            sort_games(&mut games);
            EditionContent::Games(games)
        }
        EditionFormat::MultiSport => {
            let mut sessions = BTreeMap::<(&SportKey, &SessionKey), SessionRow<'_>>::new();
            for (event, membership) in linked {
                if let Some(session) = &membership.session {
                    sessions
                        .entry((&session.sport, &session.key))
                        .or_insert_with(|| SessionRow {
                            session,
                            events: Vec::new(),
                        })
                        .events
                        .push(event);
                }
            }
            let mut sessions: Vec<_> = sessions.into_values().collect();
            for row in &mut sessions {
                sort_games(&mut row.events);
            }
            sessions.sort_by_key(|row| {
                let starts = row.events.first().and_then(|event| event.interval);
                (
                    &row.session.sport,
                    starts.is_none(),
                    starts,
                    &row.session.key,
                )
            });
            EditionContent::Sessions(sessions)
        }
    };
    Some(EditionGroup {
        key: GroupKey::Edition(edition.key.0.clone()),
        edition,
        content,
    })
}

fn sort_games(games: &mut [&Event]) {
    games.sort_by_key(|event| (event.interval.is_none(), event.interval, &event.key));
}
