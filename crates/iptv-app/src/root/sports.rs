//! Coordinates the main-window Sports destination with runtime and player services.

use std::rc::Rc;

use iptv_core::capabilities::FormFactor;
use iptv_core::sports::{Interval, WatchOption};
use iptv_import::CancelToken;
use iptv_runtime::inspection::InspectionControl;
use iptv_runtime::sports::SportsOption;
use nsh_core::prelude::*;

use crate::root::sports_tune::{self, SportsPlaybackAction};
use crate::stores::sports::{Choice, Hooks, PlaybackIntent, Snapshot, SportsStore};

const HOURS: i64 = 3600;
const DAYS: i64 = 24 * HOURS;

pub(crate) fn store(ui: Owner) -> Option<SportsStore> {
    ui.run(use_context::<SportsStore>)
}

pub(crate) fn offered(ui: Owner) -> bool {
    store(ui).is_some()
        && crate::root::shared::library_catalog_shown(ui)
        && crate::kit::viewport::size().width.0 >= crate::kit::viewport::size().height.0
}

pub(crate) fn visible(ui: Owner) -> bool {
    store(ui).is_some_and(|store| store.is_open())
        && crate::root::chrome::mode(ui) == crate::ViewMode::Guide
}

pub(crate) fn restore_preview(ui: Owner) -> bool {
    if !store(ui).is_some_and(|store| store.is_open()) {
        return false;
    }
    restore_preview_mode(ui);
    true
}

pub(crate) fn open(ui: Owner) {
    if offered(ui)
        && let Some(store) = store(ui)
    {
        crate::guide::lists::forgo_preview(ui);
        restore_preview_mode(ui);
        store.show();
    }
}

fn restore_preview_mode(ui: Owner) {
    crate::root::chrome::apply(
        ui,
        crate::root::chrome::ChromeCommand::ApplyMode(crate::kit::mode::Action::Restore(
            crate::ViewMode::Guide,
        )),
    );
}

fn enabled() -> bool {
    let host = crate::wiring::device::host();
    (cfg!(feature = "sports-hub")
        || std::env::var_os("PATINA_SPORTS_HUB").is_some_and(|value| value == "1"))
        && !crate::host::is_tui_mode()
        && (crate::host::DESKTOP || crate::host::ANDROID && host.form_factor == FormFactor::Tv)
}

/// Installs owner-bound Sports state only on an opted-in main window.
pub(crate) fn install(ui: Owner, runtime: Rc<iptv_runtime::Runtime>) -> Option<SportsStore> {
    if !enabled() {
        return None;
    }
    let watch_enabled = std::env::var_os("PATINA_SPORTS_WATCH").is_none_or(|value| value != "0");
    let authority = stored(Vec::<SportsOption>::new());
    let owner = stored(None::<SportsStore>);
    let cancel = stored(None::<CancelToken>);
    let now = now_unix();
    let (today, window) = limits(now)?;
    let follows_runtime = Rc::clone(&runtime);
    let guide_runtime = Rc::clone(&runtime);
    let switch_runtime = Rc::clone(&runtime);
    let hooks = Hooks {
        spawn: Rc::new(|task| crate::wiring::tasks::spawn_in_app(task)),
        play: Rc::new(move |option, action| {
            let rejected_key = option.event.clone();
            let rejected = move || {
                if let Some(store) = owner.with(|value| *value) {
                    store.show_details(rejected_key, true);
                    store.reload();
                }
            };
            let choice = authority.with(|choices| find_choice(choices, &option));
            if watch_enabled && let Some(choice) = choice {
                sports_tune::select(
                    ui,
                    choice,
                    match action {
                        PlaybackIntent::Live => SportsPlaybackAction::WatchLive,
                        PlaybackIntent::StartOver => SportsPlaybackAction::StartOver,
                    },
                    rejected,
                );
            } else {
                rejected();
            }
        }),
        switch: Rc::new(move |option| {
            let known = authority.with(|choices| find_choice(choices, &option).is_some());
            if known && option.confirms_live(&option.event, now_unix()) {
                iptv_runtime::data::switch_to(
                    &switch_runtime,
                    iptv_runtime::model::SourceId(option.channel.source),
                );
            }
        }),
        playing: Rc::new(move |option| {
            authority.with(|choices| {
                choices
                    .iter()
                    .find(|choice| &choice.option == option)
                    .and_then(|choice| sports_tune::playing_action(ui, choice))
                    .map(|action| match action {
                        SportsPlaybackAction::WatchLive => PlaybackIntent::Live,
                        SportsPlaybackAction::StartOver => PlaybackIntent::StartOver,
                    })
            })
        }),
        cancel_play: Rc::new(move || sports_tune::cancel(ui)),
        open_search: Rc::new(move || crate::root::search::open(ui)),
        refresh_guide: Rc::new(move || {
            if !iptv_runtime::data::update_guide_now(&guide_runtime, Box::new(|| {})) {
                crate::wiring::navigation::guide_sources(
                    ui,
                    crate::root::shared::library_shown_untracked(ui),
                );
            }
        }),
        follow: Rc::new(move |follow, state| {
            let runtime = Rc::clone(&follows_runtime);
            Box::pin(async move { runtime.set_sports_follow(follow, state).await.ok() })
        }),
    };
    let store = SportsStore::new(hooks, now, today, window);
    owner.with(|value| *value = Some(store));
    provide_context(store);

    // Replacement and owner disposal both retire in-flight inspection.
    cleanup(move || {
        cancel.with(|request| {
            if let Some(token) = request.take() {
                token.cancel();
            }
        })
    });
    let epoch = stored(0_u64);
    let query_bucket = computed(move || {
        crate::root::guide::focus_now(ui);
        now_unix().div_euclid(300)
    });
    let active =
        computed(move || store.is_open() && crate::root::shared::library_catalog_shown(ui));
    effect(move || {
        let is_active = active.get();
        let next_epoch = epoch.with(|value| {
            *value = value.wrapping_add(1);
            *value
        });
        cancel.with(|request| {
            if let Some(token) = request.take() {
                token.cancel();
            }
        });
        if !is_active {
            return;
        }
        let _ = (
            query_bucket.get(),
            crate::root::shared::data_version(ui),
            store.refresh_id(),
        );
        let now = now_unix();
        let Some((today, window)) = limits(now) else {
            return;
        };
        let token = CancelToken::new();
        cancel.with(|request| *request = Some(token.clone()));
        untracked(|| {
            store.set_time(now, today, window);
            store.querying();
        });
        let runtime = Rc::clone(&runtime);
        crate::wiring::tasks::spawn_in_app(async move {
            let result = runtime
                .query_sports(
                    window,
                    now,
                    InspectionControl {
                        cancel: token.clone(),
                        ..InspectionControl::default()
                    },
                )
                .await;
            if token.is_canceled() || epoch.with(|value| *value != next_epoch) {
                return;
            }
            ui.run(|| match result {
                Ok(snapshot) => {
                    let options = snapshot
                        .options
                        .iter()
                        .map(|choice| Choice {
                            option: choice.option.clone(),
                            source: choice.source_name().to_owned(),
                            in_schedule: watch_enabled
                                && runtime.sports_option_in_current_schedule(choice),
                            start_over: watch_enabled && runtime.sports_can_start_over(choice, now),
                        })
                        .collect();
                    authority.with(|choices| *choices = snapshot.options);
                    store.publish(Some(Snapshot {
                        events: snapshot.events,
                        options,
                        guide: snapshot.coverage,
                        fixture_coverage: iptv_presentation::sports::Coverage::Unverified,
                        follows: snapshot.follows,
                    }));
                }
                Err(_) => {
                    authority.with(Vec::clear);
                    store.publish(None);
                }
            });
        });
    });
    Some(store)
}

fn find_choice(choices: &[SportsOption], option: &WatchOption) -> Option<SportsOption> {
    choices
        .iter()
        .find(|choice| &choice.option == option)
        .cloned()
}

fn now_unix() -> i64 {
    let schedule = crate::wiring::runtime_owner::schedule();
    iptv_core::guide::unix_of(&*schedule, crate::kit::clock::now_minute_in(&*schedule))
}

/// Local-day boundaries are evaluated at the boundary's own UTC offset so
/// the current day's search spans a DST fold or gap in full.
fn limits(now: i64) -> Option<(Interval, Interval)> {
    let offset = i64::from(crate::kit::clock::offset_minutes(now)) * 60;
    let local_midnight = (now + offset).div_euclid(DAYS) * DAYS;
    let midnight = |local: i64| {
        let near = local - offset;
        local - i64::from(crate::kit::clock::offset_minutes(near)) * 60
    };
    let today = Interval::new(midnight(local_midnight), midnight(local_midnight + DAYS))?;
    let browsable = Interval::new(today.start() - DAYS, midnight(local_midnight + 7 * DAYS))?;
    Some((today, browsable))
}
