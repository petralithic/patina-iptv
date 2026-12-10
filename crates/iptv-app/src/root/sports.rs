//! Coordinates the main-window Sports destination with runtime and player services.

mod reminders;

pub(crate) use reminders::ReminderNotifications;

use std::{cell::RefCell, rc::Rc};

use iptv_core::capabilities::FormFactor;
use iptv_core::sports::{EventKey, FixtureCoverage, Interval, LeagueKey, WatchOption, WatchStatus};
use iptv_import::CancelToken;
use iptv_presentation::search::SportsHit;
use iptv_runtime::{
    commands::sports::{
        ArtworkPolicy, EspnNbaEndpoints, FixtureConsent, FixtureSnapshot, FixtureWindow,
        SportsOption, SportsSnapshot,
    },
    model::InspectionControl,
};
use nsh_core::prelude::*;

use crate::root::sports_tune::{SportsPlaybackAction, SportsTuning};
use crate::stores::chrome::{ChromeCommand, ChromeStore};
use crate::stores::guide::{GuideCommand, GuideStore};
use crate::stores::shared::SharedStore;
use crate::stores::sports::{Choice, PlaybackIntent, Snapshot, SportsHooks, SportsStore};
use crate::stores::window::WindowSet;

const HOURS: i64 = 3600;
const DAYS: i64 = 24 * HOURS;
const QUERY_PERIOD_SECONDS: i64 = 5 * 60;

/// The main window's Sports destination and the stores it can navigate.
#[derive(Clone, Copy)]
pub(crate) struct SportsRoute {
    store: SportsStore,
    guide: GuideStore,
    chrome: ChromeStore,
    shared: SharedStore,
    eligible: Memo<bool>,
    index: Signal<Option<Rc<SportsSnapshot>>>,
}

impl SportsRoute {
    pub(crate) fn current() -> Option<Self> {
        use_context()
    }

    pub(crate) fn bind_runtime(self, runtime: Rc<iptv_runtime::Runtime>) {
        install_reviewed_nba_provider(&runtime);
        #[cfg(feature = "test-support")]
        crate::test_support::sports_fixture::install_for_setup(&runtime);
        self.store.configure_fixtures(
            runtime.sports_fixture_provider_supported(),
            runtime.sports_fixtures_enabled(),
        );
        reminders::bind(self, runtime);
    }

    pub(crate) fn explore_offered(self) -> bool {
        self.eligible.get() && self.store.fixture_consent().is_some()
    }

    pub(crate) fn explore(self) {
        if self.explore_offered() {
            self.restore_guide();
            self.store.explore();
        }
    }

    pub(crate) fn offered(self) -> bool {
        self.eligible.get() && self.shared.library_catalog_shown()
    }

    pub(crate) fn visible(self) -> bool {
        self.eligible.get()
            && self.store.is_open()
            && (self.store.exploring() || self.shared.library_catalog_shown())
            && self.chrome.mode() == crate::ViewMode::Guide
    }

    pub(crate) fn exploring(self) -> bool {
        self.store.exploring() && self.visible()
    }

    pub(crate) fn restore_preview(self) -> bool {
        if !self.offered() || !self.store.is_open() {
            return false;
        }
        self.restore_guide();
        true
    }

    pub(crate) fn open(self) {
        if self.offered() {
            self.show_route();
        }
    }

    pub(crate) fn open_event(self, event: &EventKey) -> bool {
        if !self.offered() || !self.store.open_event(event) {
            return false;
        }
        self.show_route();
        true
    }

    fn show_route(self) {
        self.guide.command(GuideCommand::ForgoPreview);
        self.restore_guide();
        self.store.show();
    }

    pub(crate) fn search_matches(self, query: &str) -> Vec<SportsHit> {
        if !self.offered() {
            return Vec::new();
        }
        self.index.with(|index| {
            let Some(index) = index else {
                return Vec::new();
            };
            index
                .search(query)
                .into_iter()
                .take(200)
                .map(|event| {
                    let watch = index
                        .options
                        .iter()
                        .filter(|choice| choice.option.event == event.key)
                        .map(|choice| choice.option.status)
                        .max_by_key(|status| match status {
                            WatchStatus::Confirmed => 3,
                            WatchStatus::Possible => 2,
                            WatchStatus::Stale => 1,
                            WatchStatus::Restricted => 0,
                        });
                    SportsHit {
                        event: event.clone(),
                        watch,
                    }
                })
                .collect()
        })
    }

    fn restore_guide(self) {
        self.chrome
            .apply(ChromeCommand::ApplyMode(crate::kit::mode::Action::Restore(
                crate::ViewMode::Guide,
            )));
    }
}

fn eligible() -> bool {
    let viewport = crate::kit::viewport::size();
    let supported_host = crate::host::DESKTOP
        || crate::wiring::device::reported_android_form() == Some(FormFactor::Tv);
    supported_host && viewport.width.0 >= viewport.height.0
}

fn enabled() -> bool {
    // Android reports the form factor after the app mounts. The installed
    // store only becomes available to navigation and queries once offered.
    (cfg!(feature = "sports-hub")
        || crate::sports_ui::has_slot()
        || std::env::var_os("PATINA_SPORTS_HUB").is_some_and(|value| value == "1"))
        && !crate::host::is_tui_mode()
        && (crate::host::DESKTOP || crate::host::ANDROID)
}

/// Installs owner-bound Sports state only on an opted-in main window.
pub(crate) fn install(runtime: Rc<iptv_runtime::Runtime>) -> Option<SportsRoute> {
    let ui = Owner::current();
    if !enabled() {
        return None;
    }
    let WindowSet::Main(stores) = WindowSet::of(ui)? else {
        return None;
    };
    let (guide, search, shared, wizard) =
        (stores.guide, stores.search, stores.shared, stores.wizard);
    let tuning = SportsTuning::current()?;
    let tune_play = tuning.clone();
    let tune_offer = tuning.clone();
    let tune_add = tuning.clone();
    let tune_playing = tuning.clone();
    let watch_enabled = watch_enabled();
    let index = signal(None::<Rc<SportsSnapshot>>);
    let owner = stored(None::<SportsStore>);
    let index_request = Rc::new(RefCell::new(None::<CancelToken>));
    let now = crate::kit::clock::schedule_now_unix();
    let (today, window) = limits(now)?;
    let runtime_play = Rc::clone(&runtime);
    let runtime_can_add = Rc::clone(&runtime);
    let runtime_add = Rc::clone(&runtime);
    let follows_runtime = Rc::clone(&runtime);
    let guide_runtime = Rc::clone(&runtime);
    let switch_runtime = Rc::clone(&runtime);
    let dismiss_runtime = Rc::clone(&runtime);
    let reminder_runtime = Rc::clone(&runtime);
    let fixture_runtime = Rc::clone(&runtime);
    let hooks = SportsHooks {
        spawn: Rc::new(crate::wiring::tasks::spawn_in_app),
        play: Rc::new(move |option, action| {
            let rejected_key = option.event.clone();
            let origin = owner.with(|store| store.map(SportsStore::focus));
            let rejected = move || {
                if let Some(Some(store)) = owner.try_with(|value| *value) {
                    if let Some(origin) = origin {
                        store.restore_focus(origin);
                    }
                    store.show_details(rejected_key, true);
                    store.reload();
                }
            };
            let choice = find_choice(index, &option);
            if watch_enabled && let Some(choice) = choice {
                tune_play.select(
                    &runtime_play,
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
        can_add_to_multiview: Rc::new(move |option| {
            watch_enabled
                && find_choice(index, option).is_some_and(|choice| {
                    tune_offer.can_add_to_multiview(&runtime_can_add, &choice)
                })
        }),
        add_to_multiview: Rc::new(move |option| {
            let event = option.event.clone();
            let rejected = move || {
                if let Some(Some(store)) = owner.try_with(|value| *value) {
                    store.multiview_failed(&event);
                }
            };
            if watch_enabled && let Some(choice) = find_choice(index, &option) {
                tune_add.select_multiview(&runtime_add, choice, rejected);
            } else {
                rejected();
            }
        }),
        switch: Rc::new(move |option| {
            let known = find_choice(index, &option).is_some();
            if known && option.confirms_live(&option.event, crate::kit::clock::schedule_now_unix())
            {
                iptv_runtime::data::switch_to(
                    &switch_runtime,
                    iptv_runtime::model::SourceId(option.channel.source),
                );
            }
        }),
        playing: Rc::new(move |option| {
            find_choice(index, option)
                .and_then(|choice| tune_playing.playing_action(&choice))
                .map(|action| match action {
                    SportsPlaybackAction::WatchLive => PlaybackIntent::Live,
                    SportsPlaybackAction::StartOver => PlaybackIntent::StartOver,
                })
        }),
        cancel_play: Rc::new(move || tuning.cancel()),
        open_search: Rc::new(move || search.open()),
        return_search: Rc::new(move || search.on_left_sports()),
        dismiss: Rc::new(move |option| {
            let runtime = Rc::clone(&dismiss_runtime);
            let choice = find_choice(index, &option);
            Box::pin(async move {
                if let Some(choice) = choice {
                    runtime.dismiss_sports_option(&choice).await.is_ok()
                } else {
                    false
                }
            })
        }),
        remind: Rc::new(move |event, edit| {
            Box::pin(reminders::edit(Rc::clone(&reminder_runtime), event, edit))
        }),
        refresh_guide: Rc::new(move || {
            if !iptv_runtime::data::update_guide_now(&guide_runtime, Box::new(|| {})) {
                crate::wiring::navigation::guide_sources(ui, shared.library_shown_untracked());
            }
        }),
        fixture_consent: Rc::new(move |enabled| {
            fixture_runtime.set_sports_fixture_consent(if enabled {
                FixtureConsent::OptedIn
            } else {
                FixtureConsent::Disabled
            });
            if !enabled {
                index.set(None);
                search.search_again();
            }
        }),
        add_playlist: Rc::new(move || {
            if wizard.is_open() {
                wizard.send(iptv_presentation::wizard::WizardEvent::Tap(
                    iptv_presentation::wizard::Target::AddPlaylist,
                ));
            } else {
                wizard.open_add();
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
    let route = SportsRoute {
        store,
        guide,
        chrome: stores.chrome,
        shared,
        eligible: computed(eligible),
        index,
    };
    provide_context(route);
    effect(move || wizard.update_explore_sports(route.explore_offered()));

    // The token must outlive disposal of UI-owned signals and handles.
    cleanup({
        let cancel = Rc::clone(&index_request);
        let runtime = Rc::clone(&runtime);
        move || {
            runtime.set_sports_fixtures_visible(false);
            if let Some(token) = cancel.borrow_mut().take() {
                token.cancel();
            }
        }
    });
    let clock = computed(move || {
        guide.focus_now();
        shared.data_version();
        crate::kit::clock::schedule_now_unix()
    });
    let reminder_active = computed(move || {
        reminders::foreground() && store.has_reminders() && shared.library_catalog_shown()
    });
    let reminder_owner = Rc::clone(&runtime);
    effect(move || {
        if !reminder_active.get() {
            reminder_owner.quiesce_sports_reminders();
        }
    });
    let active = computed(move || {
        let browsing = route.visible() || route.offered() && search.is_open() && !search.picking();
        reminders::foreground() && (browsing || reminder_active.get())
    });
    let query_bucket = bind_clock(store, active, clock);
    let fixtures_visible = computed(move || route.visible() && reminders::foreground());
    let fixtures_changed = bind_fixtures(fixtures_visible, store, Rc::clone(&runtime), clock);
    let artwork = reviewed_nba_artwork();
    crate::wiring::sports_artwork::provide_team_artwork(
        store,
        Rc::clone(&runtime),
        fixtures_visible,
        fixtures_changed,
        clock,
        move || {
            index.with(|snapshot| {
                snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.artwork_team_links().clone())
                    .unwrap_or_default()
            })
        },
        move || {
            artwork
                .clone()
                .filter(|_| store.fixture_consent() == Some(true))
        },
    );
    effect(move || {
        let is_active = active.get();
        if let Some(token) = index_request.borrow_mut().take() {
            token.cancel();
        }
        if !is_active {
            return;
        }
        let _ = (
            query_bucket.get(),
            shared.data_version(),
            wake_count(),
            store.refresh_id(),
            fixtures_changed.get(),
        );
        let now = clock.get_untracked();
        let Some((_, window)) = limits(now) else {
            return;
        };
        let token = CancelToken::new();
        *index_request.borrow_mut() = Some(token.clone());
        let follow_revision = store.follow_revision();
        untracked(|| store.querying());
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
            if token.is_canceled() || !ui.is_live() {
                return;
            }
            ui.run(|| {
                match result {
                    Ok(snapshot) => {
                        if reminder_active.get_untracked() {
                            runtime.schedule_sports_reminders(&snapshot, now);
                        }
                        publish_snapshot(
                            &runtime,
                            store,
                            index,
                            snapshot,
                            follow_revision,
                            now,
                            watch_enabled,
                        );
                    }
                    Err(_) => {
                        runtime.quiesce_sports_reminders();
                        index.set(None);
                        store.publish(None);
                    }
                }
                search.search_again();
            });
        });
    });
    Some(route)
}

fn bind_fixtures(
    visible: Memo<bool>,
    store: SportsStore,
    runtime: Rc<iptv_runtime::Runtime>,
    clock: Memo<i64>,
) -> Signal<u64> {
    let changed = signal(0_u64);
    let minute = computed(move || clock.get().div_euclid(60));
    let last = stored(FixtureSnapshot::default());
    effect(move || {
        let is_visible = visible.get();
        runtime.set_sports_fixtures_visible(is_visible);
        if !is_visible || store.fixture_consent() != Some(true) {
            return;
        }
        let _ = minute.get();
        let now = clock.get_untracked();
        let Some(window) = limits(now)
            .and_then(|(_, range)| FixtureWindow::new(LeagueKey("nba".to_owned()), range))
        else {
            return;
        };
        let runtime = Rc::clone(&runtime);
        crate::wiring::tasks::spawn_in_app(async move {
            let _ = runtime.refresh_sports_fixtures(window.clone(), now).await;
            let current = runtime.cached_sports_fixtures(&window, now);
            if untracked(|| visible.try_get()) == Some(true)
                && last.try_with(|previous| {
                    if *previous == current {
                        return false;
                    }
                    *previous = current;
                    true
                }) == Some(true)
                && let Some(revision) = untracked(|| changed.try_get())
            {
                changed.try_set(revision.wrapping_add(1));
            }
        });
    });
    changed
}

fn watch_enabled() -> bool {
    std::env::var_os("PATINA_SPORTS_WATCH").is_none_or(|value| value != "0")
}

fn publish_snapshot(
    runtime: &iptv_runtime::Runtime,
    store: SportsStore,
    index: Signal<Option<Rc<SportsSnapshot>>>,
    mut snapshot: SportsSnapshot,
    follow_revision: u64,
    now: i64,
    watch_enabled: bool,
) {
    let options = snapshot
        .options
        .iter()
        .map(|choice| Choice {
            option: choice.option.clone(),
            source: choice.source_name().to_owned(),
            in_schedule: watch_enabled && runtime.sports_option_in_current_schedule(choice),
            start_over: watch_enabled && runtime.sports_can_start_over(choice, now),
        })
        .collect();
    if follow_revision != store.follow_revision() {
        snapshot.follows = store.snapshot().follows.clone();
    }
    store.publish(Some(Snapshot {
        events: snapshot.events.clone(),
        options,
        guide: snapshot.coverage,
        fixture_coverage: match snapshot.fixture_coverage {
            FixtureCoverage::Complete => {
                iptv_presentation::sports::Coverage::FreshComplete(store.window())
            }
            _ => iptv_presentation::sports::Coverage::Unverified,
        },
        fixture_freshness: snapshot.fixture_coverage,
        links: snapshot.links.clone(),
        fixture_only: snapshot.fixture_only_events(),
        follows: snapshot.follows.clone(),
    }));
    index.set(Some(Rc::new(snapshot)));
}

fn install_reviewed_nba_provider(runtime: &iptv_runtime::Runtime) {
    // The packager supplies both independently reviewed endpoints. Default
    // builds have no fixture source, and install alone never requests data.
    if let (Some(scoreboard), Some(teams)) = (
        option_env!("PATINA_APPROVED_NBA_SCOREBOARD"),
        option_env!("PATINA_APPROVED_NBA_TEAMS"),
    ) && let Ok(endpoints) = EspnNbaEndpoints::new(scoreboard, teams)
    {
        let _ = runtime.set_espn_nba_endpoints(Some(endpoints));
    }
}

fn reviewed_nba_artwork() -> Option<ArtworkPolicy> {
    #[cfg(feature = "test-support")]
    if crate::test_support::sports_fixture::uses_art() {
        use crate::test_support::sports_fixture::ART_ORIGIN;
        return ArtworkPolicy::new("synthetic", "generated-review", &[ART_ORIGIN]);
    }
    let origins: Vec<_> = option_env!("PATINA_APPROVED_NBA_ARTWORK_ORIGINS")?
        .split(',')
        .map(str::trim)
        .collect();
    ArtworkPolicy::new(
        "espn",
        option_env!("PATINA_APPROVED_NBA_ARTWORK_REVISION")?,
        &origins,
    )
}

fn bind_clock(store: SportsStore, active: Memo<bool>, clock: Memo<i64>) -> Memo<i64> {
    effect(move || {
        if active.get() {
            let now = clock.get();
            if let Some((today, window)) = limits(now) {
                store.set_time(now, today, window);
            }
        }
    });
    // Update the marker each minute while keeping periodic queries on the
    // five-minute key.
    computed(move || clock.get().div_euclid(QUERY_PERIOD_SECONDS))
}

fn find_choice(
    index: Signal<Option<Rc<SportsSnapshot>>>,
    option: &WatchOption,
) -> Option<SportsOption> {
    index.with(|index| {
        index
            .as_ref()?
            .options
            .iter()
            .find(|choice| &choice.option == option)
            .cloned()
    })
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::stores::{guide::GuideHooks, shared::SharedCommand};

    #[component]
    fn SportsRouteProbe() -> impl IntoElement {
        let owner = Owner::current();
        let shared = crate::root::shared::build_shared_store();
        let chrome = crate::root::chrome::build_chrome_store(owner, shared.settings_facts());
        let guide = GuideStore::new(
            Rc::new(iptv_presentation::lists::ChannelList::new(0, Vec::new())),
            GuideHooks::default(),
        );
        let viewport = crate::kit::viewport::provide(Size::new(px(1280.0), px(720.0)));
        let window = Interval::new(0, 300).unwrap();
        let sports = SportsStore::new(SportsHooks::default(), 120, window, window);
        let route = SportsRoute {
            store: sports,
            guide,
            chrome,
            shared,
            eligible: computed(eligible),
            index: signal(None),
        };
        shared.apply(SharedCommand::SetLibraryCatalogShown(true));
        let event = EventKey("generated-fixture".into());
        sports.publish(Some(Snapshot {
            events: vec![iptv_core::sports::Event {
                key: event.clone(),
                league: iptv_core::sports::LeagueKey("generated-league".into()),
                participants: Vec::new(),
                interval: Some(window),
                status: iptv_core::sports::EventStatus::Live,
                scores: None,
            }],
            ..Snapshot::default()
        }));
        sports.show();
        assert!(route.offered() && route.visible());

        viewport.set(Size::new(px(720.0), px(1280.0)));
        assert!(!route.offered());
        assert!(!route.open_event(&event));
        assert!(route.search_matches("generated").is_empty());
        assert!(!route.visible());
        assert!(!route.restore_preview());

        viewport.set(Size::new(px(1280.0), px(720.0)));
        assert!(route.visible());
        shared.apply(SharedCommand::SetLibraryCatalogShown(false));
        assert!(!route.offered());
        assert!(!route.open_event(&event));
        assert!(route.search_matches("generated").is_empty());
        assert!(!route.visible());
        assert!(!route.restore_preview());
        text("Sports route visibility verified")
    }

    #[test]
    fn an_open_sports_route_is_visible_only_in_landscape_with_a_catalog() {
        let mut app = crate::test_support::headless::Headless::start_controlled(
            nsh_engine::EngineConfig::new(nsh_core::element::Root::of::<SportsRouteProbe>()),
        )
        .unwrap();
        app.wait_for("text:Sports route visibility verified")
            .unwrap();
    }

    #[test]
    fn the_marker_advances_each_minute_and_the_query_key_every_five() {
        let runtime = nsh_core::element::Runtime::default();
        let _entered = runtime.enter();
        let queries = Rc::new(Cell::new(0));
        let observed = Rc::clone(&queries);
        let (owner, (store, clock)) = nsh_core::element::create_root(|| {
            let (today, window) = limits(120).unwrap();
            let store = SportsStore::new(SportsHooks::default(), 120, today, window);
            let clock = signal(120);
            let minute = computed(move || clock.get());
            let active = computed(|| true);
            let query = bind_clock(store, active, minute);
            effect(move || {
                query.get();
                observed.set(observed.get() + 1);
            });
            (store, clock)
        });

        assert_eq!(queries.get(), 1);
        clock.set(180);
        assert_eq!(store.now(), 180);
        clock.set(240);
        assert_eq!(store.now(), 240);
        assert_eq!(queries.get(), 1);
        clock.set(300);
        assert_eq!(store.now(), 300);
        assert_eq!(queries.get(), 2);
        owner.dispose();
    }
}
