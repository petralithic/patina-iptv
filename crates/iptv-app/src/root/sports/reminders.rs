//! Foreground reminder delivery and revalidated entry into Sports details.

use std::{cell::Cell, rc::Rc};

use iptv_core::sports::reminders::{Alarm, Delivery, Reminder, ReminderKey};
use iptv_runtime::{Runtime, inspection::InspectionControl};
use nsh_core::notifications::Notification;
use nsh_core::prelude::*;

use super::{
    SearchIndex, limits, offered_store, open_event, publish_snapshot, store, watch_enabled,
};
use crate::kit::i18n::tr;
use crate::shell::overlays::{Overlay, top_overlay};
use crate::stores::sports::ReminderEdit;
use crate::wiring::tasks::spawn_in_app;

const LEAD_SECONDS: u32 = 5 * 60;
const PREFIX: &str = "patina.sports.reminder.";

#[derive(Clone, Copy)]
struct Pending(Signal<Option<ReminderKey>>);

pub(crate) fn bind(ui: Owner, runtime: Rc<Runtime>) {
    let Some(store) = store(ui) else { return };
    if runtime.sports_reminder_delivery() != Delivery::Foreground {
        return;
    }
    let pending = ui.run(|| {
        let pending = signal(None);
        provide_context(Pending(pending));
        pending
    });
    let preferences = runtime.list_sports_reminders();
    spawn_in_app(async move {
        if let Ok(preferences) = preferences.await
            && ui.is_live()
        {
            ui.run(|| store.set_reminders(preferences));
        }
    });
    spawn_in_app(async move {
        loop {
            let id = next_notification_press().await;
            if !ui.is_live() {
                return;
            }
            if let Some(key) = reminder_key(&id) {
                pending.set(Some(key));
            }
        }
    });
    let generation = Rc::new(Cell::new(0_u64));
    effect(move || {
        if !can_open(ui) || !foreground() {
            return;
        }
        let Some(key) = pending.get() else { return };
        let ticket = generation.get().wrapping_add(1);
        generation.set(ticket);
        untracked(|| pending.set(None));
        let generation = Rc::clone(&generation);
        spawn_in_app(open(ui, Rc::clone(&runtime), key, move || {
            generation.get() == ticket
        }));
    });
}

pub(super) fn foreground() -> bool {
    lifecycle() != nsh_core::platform::Lifecycle::Background
}

fn can_open(ui: Owner) -> bool {
    super::offered(ui) && matches!(top_overlay(ui), None | Some(Overlay::Sports))
}

pub(super) async fn edit(
    runtime: Rc<Runtime>,
    event: iptv_core::sports::EventKey,
    edit: ReminderEdit,
) -> Option<Vec<Reminder>> {
    let changed = match edit {
        ReminderEdit::Set => runtime
            .upsert_sports_reminder(event, LEAD_SECONDS)
            .await
            .map(|_| ()),
        ReminderEdit::Cancel(key) => {
            let id = notification_id(&key);
            let result = runtime.cancel_sports_reminder(key).await;
            if result.is_ok() {
                close_notification(id);
            }
            result
        }
    };
    match changed {
        Ok(()) => runtime.list_sports_reminders().await.ok(),
        Err(_) => {
            crate::kit::toast::notify_on(0, tr("Could not save kickoff reminder"));
            None
        }
    }
}

pub(crate) fn deliver(ui: Owner, alarm: Alarm) {
    if !foreground() || ui.run(use_context::<Pending>).is_none() {
        return;
    }
    spawn_in_app(async move {
        let title = tr("Sports kickoff reminder");
        let action = tr("Game details");
        let notice = Notification::new(notification_id(&alarm.key), title, action);
        if show_notification(notice).await || !ui.is_live() || !foreground() {
            return;
        }
        // A TV or a host without notification permission can still give the
        // viewer an explicit, actionable foreground reminder.
        let response = ui
            .run(|| {
                nsh_core::element::dialog(AlertDialogRequest {
                    id: 0,
                    title: Some(title.to_owned()),
                    message: None,
                    buttons: vec![
                        nsh_core::DialogButton {
                            text: tr("Dismiss").to_owned(),
                            style: nsh_core::DialogButtonStyle::Cancel,
                        },
                        nsh_core::DialogButton {
                            text: action.to_owned(),
                            style: nsh_core::DialogButtonStyle::Default,
                        },
                    ],
                    cancelable: true,
                    sheet: false,
                    input: None,
                })
            })
            .await;
        if response.index == 1
            && ui.is_live()
            && let Some(Pending(pending)) = ui.run(use_context::<Pending>)
        {
            pending.set(Some(alarm.key));
        }
    });
}

async fn open(ui: Owner, runtime: Rc<Runtime>, key: ReminderKey, still_current: impl Fn() -> bool) {
    let Some(store) = offered_store(ui) else {
        return;
    };
    let now = crate::kit::clock::schedule_now_unix();
    let Some((today, window)) = limits(now) else {
        return;
    };
    let follow_revision = store.follow_revision();
    let result = runtime
        .resolve_sports_reminder_press(key.clone(), window, now, InspectionControl::default())
        .await;
    if !ui.is_live() || !still_current() || !foreground() {
        return;
    }
    ui.run(|| {
        if !can_open(ui) {
            if let Some(Pending(pending)) = use_context::<Pending>() {
                pending.set(Some(key));
            }
            return;
        }
        if let Ok(Some((event, snapshot))) = result
            && let Some(SearchIndex(index)) = use_context::<SearchIndex>()
        {
            store.set_time(now, today, window);
            publish_snapshot(
                &runtime,
                store,
                index,
                snapshot,
                follow_revision,
                now,
                watch_enabled(),
            );
            store.cancel_pending_play();
            if open_event(ui, &event) {
                return;
            }
        }
        crate::kit::toast::notify_on(0, tr("This sports reminder is no longer available"));
    });
}

fn notification_id(key: &ReminderKey) -> String {
    format!("{PREFIX}{}", key.0)
}

fn reminder_key(id: &str) -> Option<ReminderKey> {
    let key = id.strip_prefix(PREFIX)?;
    (key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| ReminderKey(key.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_opaque_ids_from_the_sports_notification_namespace() {
        let key = ReminderKey("0123456789abcdef0123456789abcdef".into());
        assert_eq!(reminder_key(&notification_id(&key)), Some(key));
        assert_eq!(
            reminder_key("patina.recording.0123456789abcdef0123456789abcdef"),
            None
        );
        assert_eq!(
            reminder_key("patina.sports.reminder.fixture/provider"),
            None
        );
    }
}
