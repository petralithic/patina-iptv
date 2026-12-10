//! Normalized tournament groups and multi-sport sessions.

use super::{EventKey, Interval, LeagueKey};

/// Canonical identity of a tournament edition, including its season.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EditionKey(pub String);

/// Canonical identity of a sport across editions.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SportKey(pub String);

/// A session key whose scope is the edition and sport.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionKey(pub String);

/// A stage key whose scope is the edition.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StageKey(pub String);

/// How an edition's events are classified and laid out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditionFormat {
    /// Tournament matches also appear in the identified regular league group.
    League(LeagueKey),
    /// Olympic-style sessions are grouped by sport and session.
    MultiSport,
}

/// A temporary group of already-known fixture identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edition {
    /// Stable edition identity for navigation and follows.
    pub key: EditionKey,
    /// Display name for this edition.
    pub name: String,
    /// Scope of a temporary league group or multi-sport schedule.
    pub format: EditionFormat,
    /// The interval during which the group can appear, including retention.
    pub visibility: Interval,
}

impl Edition {
    /// Whether the group can be discovered at this UTC instant.
    pub fn visible_at(&self, now: i64) -> bool {
        self.visibility.contains(now)
    }
}

/// A timed or TBD multi-sport session from the approved schedule contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Sport identity used for following and grouping across editions.
    pub sport: SportKey,
    /// Name of the sport shown in the edition's navigation.
    pub sport_name: String,
    /// Session identity within the edition and sport.
    pub key: SessionKey,
    /// Display label distinguishing the session.
    pub name: String,
}

/// Published medal classification, independent of match title and stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MedalStatus {
    /// Medal metadata is missing or the value is unrecognized.
    #[default]
    Unknown,
    /// This event does not award a medal.
    NonMedal,
    /// This event awards at least one medal.
    Medal,
}

/// Verified placement of an existing fixture within one edition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditionMembership {
    /// Tournament edition to which this metadata applies.
    pub edition: EditionKey,
    /// Canonical fixture shared with Search and any other group.
    pub event: EventKey,
    /// Present on a multi-sport session. League matches have no session.
    pub session: Option<Session>,
    /// Stage explicitly assigned by the edition's schedule.
    pub stage: Option<StageKey>,
    /// Explicit medal classification.
    pub medal: MedalStatus,
}
