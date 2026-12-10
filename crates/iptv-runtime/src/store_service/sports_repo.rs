//! SQLite adapter for event-scoped Sports reminders.

use std::future::Future;

use iptv_core::sports::{
    Event, EventKey,
    reminders::{Alarm, Delivery, Reminder, ReminderKey},
};
use iptv_import::CancelToken;

use super::{Services, StoreError};

impl Services {
    pub(crate) fn sports_reminders(
        &self,
    ) -> impl Future<Output = Result<Vec<Reminder>, StoreError>> + use<> {
        self.call(|store| store.sports_reminders())
    }

    pub(crate) fn sports_reminder(
        &self,
        key: ReminderKey,
    ) -> impl Future<Output = Result<Option<Reminder>, StoreError>> + use<> {
        self.call(move |store| store.sports_reminder(&key))
    }

    pub(crate) fn upsert_sports_reminder(
        &self,
        key: ReminderKey,
        event: EventKey,
        lead_seconds: u32,
    ) -> impl Future<Output = Result<Reminder, StoreError>> + use<> {
        self.call(move |store| store.upsert_sports_reminder(&key, &event, lead_seconds))
    }

    pub(crate) fn cancel_sports_reminder(
        &self,
        key: ReminderKey,
    ) -> impl Future<Output = Result<(), StoreError>> + use<> {
        self.call(move |store| store.cancel_sports_reminder(&key))
    }

    pub(crate) fn claim_sports_alarm(
        &self,
        alarm: Alarm,
        event: Event,
        now: i64,
        delivery: Delivery,
        cancel: CancelToken,
    ) -> impl Future<Output = Result<bool, StoreError>> + use<> {
        self.call(move |store| {
            if cancel.is_canceled() {
                return Ok(false);
            }
            let Some(saved) = store.sports_reminder(&alarm.key)? else {
                return Ok(false);
            };
            if !alarm.is_due(&saved, &event, now, delivery) {
                return Ok(false);
            }
            store.claim_sports_alarm(&alarm)
        })
    }
}
