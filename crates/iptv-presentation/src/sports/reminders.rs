//! Score-safe notification content for a validated kickoff reminder.

use iptv_core::sports::reminders::{Alarm, Delivery, Reminder};
use iptv_core::sports::{Event, EventKey};

use super::event_title;

/// Text and navigation data safe to show on any notification surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    /// Canonical details destination.
    pub event: EventKey,
    /// Composed matchup. When empty, hosts use their localized Sports wording.
    pub title: String,
    /// Scheduled kickoff in UTC, ready for host-localized formatting.
    pub kickoff: i64,
}

/// Displays only the matchup and kickoff of an alarm that can still be delivered.
pub fn notification(
    alarm: &Alarm,
    reminder: &Reminder,
    event: &Event,
    now: i64,
    delivery: Delivery,
) -> Option<Notification> {
    alarm
        .is_due(reminder, event, now, delivery)
        .then(|| Notification {
            event: event.key.clone(),
            title: event_title(event),
            kickoff: alarm.kickoff,
        })
}
