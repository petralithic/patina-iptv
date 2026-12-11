//! Native-independent Sports guide rows, focus and timeline.

pub mod editions;
mod focus;
pub mod matching_health;
pub mod reminders;
mod timeline;

use std::collections::{BTreeMap, BTreeSet};

use iptv_core::sports::{Event, LeagueKey, Team, TeamKey};

pub use focus::Focus;
pub use timeline::{Coverage, Timeline};

/// A Sports destination whose identity survives changes in labels or ordering.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey {
    /// The default overview of games today.
    Today,
    /// Sports, leagues, teams and editions followed by the viewer.
    Following,
    /// A canonical league.
    League(LeagueKey),
    /// A temporary tournament edition.
    Edition(String),
}

/// The row on which a game's focus originated.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowKey {
    /// Timed fixtures with a given canonical participant.
    Team(TeamKey),
    /// Timed fixtures whose participants do not resolve to canonical teams.
    Unresolved,
    /// Fixtures without a known start, shown outside the time grid.
    Unscheduled,
}

/// Games arranged under a shared team in a particular group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// Stable focus identity within a group.
    pub key: RowKey,
    /// A team's display name and initials where resolved.
    pub team: Option<&'a Team>,
    /// Read-only games from the owning snapshot, sorted by time then identity.
    pub events: Vec<&'a Event>,
}

/// Projects the selected group's events into keyed rows, sharing each timed fixture
/// across all of its participating teams and putting TBD events on one strip.
pub fn rows(events: &[Event]) -> Vec<Row<'_>> {
    let mut by_key = BTreeMap::new();
    for event in events {
        if event.interval.is_none() {
            push(&mut by_key, RowKey::Unscheduled, None, event);
        } else if event.participants.is_empty() {
            push(&mut by_key, RowKey::Unresolved, None, event);
        } else {
            for team in &event.participants {
                push(
                    &mut by_key,
                    RowKey::Team(team.key.clone()),
                    Some(team),
                    event,
                );
            }
        }
    }

    let mut rows: Vec<_> = by_key.into_values().collect();
    rows.sort_by_cached_key(|row| {
        (
            row.team.is_none(),
            row.team.map(|team| team.name.to_lowercase()),
        )
    });
    for row in &mut rows {
        row.events.sort_by_key(|event| (event.interval, &event.key));
        let mut seen = BTreeSet::new();
        row.events.retain(|event| seen.insert(&event.key));
    }
    rows
}

fn push<'a>(
    rows: &mut BTreeMap<RowKey, Row<'a>>,
    key: RowKey,
    team: Option<&'a Team>,
    event: &'a Event,
) {
    rows.entry(key.clone())
        .or_insert_with(|| Row {
            key,
            team,
            events: Vec::new(),
        })
        .events
        .push(event);
}

/// Viewer-controlled policy for every surface before deliberate playback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scores {
    /// Keep scores and score-derived presentation out of labels.
    #[default]
    Hidden,
    /// Show normalized scores, when recorded.
    Visible,
}

impl Scores {
    /// The score pair an interface can show or announce.
    pub fn for_event(self, event: &Event) -> Option<[u16; 2]> {
        match self {
            Self::Hidden => None,
            Self::Visible => event.scores,
        }
    }
}

/// A score-safe composed title using only normalized participant names.
/// Empty names yield an empty string so the view can use a localized fallback.
pub fn event_title(event: &Event) -> String {
    event
        .participants
        .iter()
        .map(|team| team.name.as_str())
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(" – ")
}
