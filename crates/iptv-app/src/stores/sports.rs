//! Window-local Sports navigation, reading owner-published fixture and lineup snapshots.

use std::collections::BTreeSet;
use std::rc::Rc;

use iptv_core::sports::identity::EventLinks;
use iptv_core::sports::reminders::{Reminder, ReminderKey};
use iptv_core::sports::{
    Event, EventKey, EventStatus, Interval, LeagueKey, WatchOption, WatchStatus,
};
use iptv_nav::Action;
use iptv_presentation::{
    guide::Move,
    sports::{self, Coverage, Focus, GroupKey, RowKey, Scores},
};
use iptv_runtime::sports::fixtures::FixtureCoverage;
use iptv_runtime::sports::{FollowState, GuideCoverage, SportsFollow, SportsFollows};
use nsh_core::prelude::*;

use crate::stores::ports::BoxFuture;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub option: WatchOption,
    pub source: String,
    pub in_schedule: bool,
    pub start_over: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub events: Vec<Event>,
    pub options: Vec<Choice>,
    pub guide: GuideCoverage,
    pub fixture_coverage: Coverage,
    pub fixture_freshness: FixtureCoverage,
    pub links: EventLinks,
    pub fixture_only: BTreeSet<EventKey>,
    pub follows: SportsFollows,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            options: Vec::new(),
            guide: GuideCoverage::Unknown,
            fixture_coverage: Coverage::Unverified,
            fixture_freshness: FixtureCoverage::Unsupported,
            links: EventLinks::default(),
            fixture_only: BTreeSet::new(),
            follows: SportsFollows::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaybackIntent {
    Live,
    StartOver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Details,
    Now,
    Search,
    Scores,
    FixtureData,
    AddPlaylist,
}

impl Control {
    pub(crate) const BASE: [Self; 4] = [Self::Details, Self::Now, Self::Search, Self::Scores];
    const WITH_FIXTURES: [Self; 5] = [
        Self::Details,
        Self::Now,
        Self::Search,
        Self::Scores,
        Self::FixtureData,
    ];
    const EXPLORING: [Self; 5] = [
        Self::Details,
        Self::Now,
        Self::Scores,
        Self::FixtureData,
        Self::AddPlaylist,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    Grid,
    Groups,
    Controls(usize),
    Details(EventKey, Option<DetailsAction>, bool),
    StartOver(WatchOption, usize, bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReminderEdit {
    Set,
    Cancel(ReminderKey),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DetailsAction {
    Watch(WatchOption),
    AddToMultiview(WatchOption),
    Switch(WatchOption),
    Follow(SportsFollow, FollowState),
    Dismiss(WatchOption),
    Reminder(EventKey, ReminderEdit),
    Guide,
}

impl DetailsAction {
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Watch(left), Self::Watch(right))
            | (Self::AddToMultiview(left), Self::AddToMultiview(right))
            | (Self::Switch(left), Self::Switch(right))
            | (Self::Dismiss(left), Self::Dismiss(right)) => {
                left.event == right.event
                    && left.channel == right.channel
                    && left.airing == right.airing
            }
            (Self::Follow(left, _), Self::Follow(right, _)) => left == right,
            (Self::Reminder(left, _), Self::Reminder(right, _)) => left == right,
            _ => self == other,
        }
    }
}

type ReminderEditor = Rc<dyn Fn(EventKey, ReminderEdit) -> BoxFuture<Option<Vec<Reminder>>>>;

type PlayingLookup = Rc<dyn Fn(&WatchOption) -> Option<PlaybackIntent>>;

pub(crate) struct Hooks {
    pub spawn: Rc<dyn Fn(BoxFuture<()>)>,
    pub play: Rc<dyn Fn(WatchOption, PlaybackIntent)>,
    pub can_add_to_multiview: Rc<dyn Fn(&WatchOption) -> bool>,
    pub add_to_multiview: Rc<dyn Fn(WatchOption)>,
    pub switch: Rc<dyn Fn(WatchOption)>,
    pub playing: PlayingLookup,
    pub cancel_play: Rc<dyn Fn()>,
    pub open_search: Rc<dyn Fn()>,
    pub return_search: Rc<dyn Fn()>,
    pub dismiss: Rc<dyn Fn(WatchOption) -> BoxFuture<bool>>,
    pub refresh_guide: Rc<dyn Fn()>,
    pub remind: ReminderEditor,
    pub fixture_consent: Rc<dyn Fn(bool)>,
    pub add_playlist: Rc<dyn Fn()>,
    pub follow: Rc<dyn Fn(SportsFollow, FollowState) -> BoxFuture<Option<SportsFollows>>>,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            spawn: Rc::new(|task| drop(spawn(task))),
            play: Rc::new(|_, _| {}),
            can_add_to_multiview: Rc::new(|_| false),
            add_to_multiview: Rc::new(|_| {}),
            switch: Rc::new(|_| {}),
            playing: Rc::new(|_| None),
            cancel_play: Rc::new(|| {}),
            open_search: Rc::new(|| {}),
            return_search: Rc::new(|| {}),
            dismiss: Rc::new(|_| Box::pin(async { false })),
            refresh_guide: Rc::new(|| {}),
            remind: Rc::new(|_, _| Box::pin(async { None })),
            fixture_consent: Rc::new(|_| {}),
            add_playlist: Rc::new(|| {}),
            follow: Rc::new(|_, _| Box::pin(async { None })),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SportsStore {
    hooks: Stored<Hooks>,
    open: Signal<bool>,
    panel: Signal<Pane>,
    focus: Signal<Focus>,
    now: Signal<i64>,
    window: Signal<Interval>,
    today: Signal<Interval>,
    scores: Signal<Scores>,
    snapshot: Signal<Rc<Snapshot>>,
    loading: Signal<bool>,
    failed: Signal<bool>,
    refresh: Signal<u64>,
    follow_pending: Signal<bool>,
    follow_revision: Signal<u64>,
    reset_pan: Signal<u64>,
    reminders: Signal<Option<Vec<Reminder>>>,
    reminder_pending: Signal<bool>,
    fixture_consent: Signal<Option<bool>>,
    exploring: Signal<bool>,
}

impl SportsStore {
    /// The Sports store installed on this window, if the host offers it.
    pub(crate) fn current() -> Option<Self> {
        use_context()
    }

    pub(crate) fn new(hooks: Hooks, now: i64, today: Interval, window: Interval) -> Self {
        Self {
            hooks: stored(hooks),
            open: signal(false),
            panel: signal(Pane::Grid),
            focus: signal(Focus::new(GroupKey::Today, now)),
            now: signal(now),
            window: signal(window),
            today: signal(today),
            scores: signal(Scores::Hidden),
            snapshot: signal(Rc::new(Snapshot::default())),
            loading: signal(false),
            failed: signal(false),
            refresh: signal(0),
            follow_pending: signal(false),
            follow_revision: signal(0),
            reset_pan: signal(0),
            reminders: signal(None),
            reminder_pending: signal(false),
            fixture_consent: signal(None),
            exploring: signal(false),
        }
    }

    pub(crate) fn show(self) {
        if !self.open.get_untracked() {
            self.panel.set(Pane::Grid);
            self.open.set(true);
        }
    }

    pub(crate) fn cancel_pending_play(self) {
        self.hooks.with(|hooks| (hooks.cancel_play)());
    }

    pub(crate) fn close(self) {
        self.cancel_pending_play();
        self.open.set(false);
        self.exploring.set(false);
        self.panel.set(Pane::Grid);
        self.hooks.with(|hooks| (hooks.return_search)());
    }

    pub(crate) fn is_open(self) -> bool {
        self.open.get()
    }

    pub(crate) fn pane(self) -> Pane {
        self.panel.get()
    }

    pub(crate) fn focus(self) -> Focus {
        self.focus.get()
    }

    pub(crate) fn now(self) -> i64 {
        self.now.get()
    }

    pub(crate) fn scores(self) -> Scores {
        self.scores.get()
    }

    pub(crate) fn follow_revision(self) -> u64 {
        self.follow_revision.get_untracked()
    }

    pub(crate) fn pan_reset(self) -> u64 {
        self.reset_pan.get()
    }

    pub(crate) fn window(self) -> Interval {
        self.window.get()
    }

    pub(crate) fn set_time(self, now: i64, today: Interval, window: Interval) {
        self.now.set(now);
        self.today.set(today);
        self.window.set(window);
    }

    pub(crate) fn set_reminders(self, preferences: Vec<Reminder>) {
        self.reminders.set(Some(preferences));
    }

    pub(crate) fn has_reminders(self) -> bool {
        self.reminders
            .with(|saved| saved.as_ref().is_some_and(|saved| !saved.is_empty()))
    }

    pub(crate) fn configure_fixtures(self, supported: bool, opted_in: bool) {
        self.fixture_consent.set(supported.then_some(opted_in));
    }

    pub(crate) fn fixture_consent(self) -> Option<bool> {
        self.fixture_consent.get()
    }

    pub(crate) fn explore(self) {
        if let Some(enabled) = self.fixture_consent() {
            self.exploring.set(true);
            self.show();
            self.select_group(GroupKey::League(LeagueKey("nba".into())));
            if !enabled {
                self.panel.set(Pane::Controls(3));
            }
        }
    }

    pub(crate) fn exploring(self) -> bool {
        self.exploring.get()
    }

    pub(crate) fn controls(self) -> &'static [Control] {
        if self.exploring() {
            &Control::EXPLORING
        } else if self.fixture_consent().is_some() {
            &Control::WITH_FIXTURES
        } else {
            &Control::BASE
        }
    }

    fn reminder_action(self, key: &EventKey, event: Option<&Event>) -> Option<DetailsAction> {
        self.reminders.with(|saved| {
            let saved = saved.as_ref()?;
            let edit = if let Some(existing) = saved.iter().find(|reminder| &reminder.event == key)
            {
                ReminderEdit::Cancel(existing.key.clone())
            } else if event.is_some_and(|event| {
                event.status != EventStatus::Live && is_upcoming(event, self.now())
            }) {
                ReminderEdit::Set
            } else {
                return None;
            };
            Some(DetailsAction::Reminder(key.clone(), edit))
        })
    }

    pub(crate) fn refresh_id(self) -> u64 {
        self.refresh.get()
    }

    pub(crate) fn refresh_guide(self) {
        self.hooks.with(|hooks| (hooks.refresh_guide)());
        self.reload();
    }

    pub(crate) fn reload(self) {
        self.refresh.update(|id| *id = id.wrapping_add(1));
    }

    pub(crate) fn querying(self) {
        self.loading.set(true);
        self.failed.set(false);
    }

    pub(crate) fn publish(self, snapshot: Option<Snapshot>) {
        self.loading.set(false);
        self.failed.set(snapshot.is_none());
        if let Some(snapshot) = snapshot {
            self.apply_event_links(&snapshot.links);
            self.snapshot.set(Rc::new(snapshot));
            self.reconcile();
        } else {
            // Keep the last schedule visible while its choices lose authority.
            self.snapshot.update(|current| {
                let current = Rc::make_mut(current);
                current.guide = GuideCoverage::Stale;
                current.fixture_coverage = Coverage::Unverified;
                if current.fixture_freshness != FixtureCoverage::Unsupported {
                    current.fixture_freshness = FixtureCoverage::Stale;
                }
                for choice in &mut current.options {
                    if choice.option.status == WatchStatus::Confirmed {
                        choice.option.status = WatchStatus::Stale;
                    }
                }
            });
        }
    }

    fn apply_event_links(self, links: &EventLinks) {
        let redirect = |key: &EventKey| links.canonical(key).filter(|canonical| *canonical != key);
        let focused = self
            .focus
            .with_untracked(|focus| focus.event.as_ref().and_then(redirect).cloned());
        if let Some(canonical) = focused {
            self.focus.update(|focus| focus.event = Some(canonical));
        }
        let detail = self.panel.with_untracked(|pane| {
            let event = match pane {
                Pane::Details(event, ..) => event,
                Pane::StartOver(option, ..) => &option.event,
                _ => return None,
            };
            redirect(event).cloned()
        });
        if let Some(canonical) = detail {
            // A confirmed action still needs selection from the new exact options.
            self.panel.set(Pane::Details(canonical, None, false));
        }
    }

    pub(crate) fn snapshot(self) -> Rc<Snapshot> {
        self.snapshot.get()
    }

    pub(crate) fn load_state(self) -> (bool, bool) {
        (self.loading.get(), self.failed.get())
    }

    pub(crate) fn groups(self) -> Vec<GroupKey> {
        let snapshot = self.snapshot();
        let mut keys: BTreeSet<_> = snapshot.events.iter().map(|e| e.league.clone()).collect();
        keys.extend(snapshot.follows.leagues.iter().cloned());
        if self.fixture_consent() == Some(true) || self.exploring() {
            keys.insert(LeagueKey("nba".into()));
        }
        let mut groups = vec![GroupKey::Today, GroupKey::Following];
        groups.extend(keys.into_iter().map(GroupKey::League));
        groups
    }

    pub(crate) fn group_events(self, group: &GroupKey) -> Vec<Event> {
        let snapshot = self.snapshot();
        let today = self.today.get();
        snapshot
            .events
            .iter()
            .filter(|event| match group {
                GroupKey::Today => event
                    .interval
                    .is_none_or(|interval| interval.overlaps(today)),
                GroupKey::Following => follows_event(&snapshot.follows, event),
                GroupKey::League(league) => &event.league == league,
                GroupKey::Edition(_) => false,
            })
            .cloned()
            .collect()
    }

    pub(crate) fn event(self, key: &EventKey) -> Option<Event> {
        self.snapshot.with(|snapshot| {
            snapshot
                .events
                .iter()
                .find(|event| &event.key == key)
                .cloned()
        })
    }

    pub(crate) fn open_event(self, key: &EventKey) -> bool {
        let snapshot = self.snapshot();
        let key = snapshot.links.canonical(key).unwrap_or(key);
        let Some(event) = self.event(key) else {
            return false;
        };
        self.show();
        if self.focus.with(|focus| {
            !self
                .group_events(&focus.group)
                .iter()
                .any(|event| &event.key == key)
        }) {
            self.select_group(GroupKey::League(event.league));
        }
        let events = self.group_events(&self.focus().group);
        if let Some(row) = sports::rows(&events)
            .into_iter()
            .find(|row| row.events.iter().any(|event| &event.key == key))
            && let Some(event) = self.event(key)
        {
            self.focus.update(|focus| focus.select(&row, &event));
            self.show_details(key.clone(), false);
            return true;
        }
        false
    }

    pub(crate) fn restore_focus(self, origin: Focus) {
        self.focus.set(origin);
        self.reconcile();
    }

    pub(crate) fn select_group(self, group: GroupKey) {
        let mut focus = Focus::new(group, self.now.get_untracked());
        focus.reconcile(&sports::rows(&self.group_events(&focus.group)));
        self.focus.set(focus);
        self.panel.set(Pane::Grid);
    }

    pub(crate) fn focus_event(self, row: &RowKey, key: &EventKey) -> bool {
        let events = self.group_events(&self.focus.get_untracked().group);
        if let Some(row) = sports::rows(&events).into_iter().find(|r| &r.key == row)
            && let Some(event) = row.events.iter().find(|event| &event.key == key)
        {
            let already_focused = self.focus.with(|focus| {
                focus.row.as_ref() == Some(&row.key) && focus.event.as_ref() == Some(key)
            });
            if !already_focused {
                self.focus.update(|focus| focus.select(&row, event));
            }
            return true;
        }
        false
    }

    fn reconcile(self) {
        let mut focus = self.focus.get_untracked();
        if !self.groups().contains(&focus.group) {
            focus = Focus::new(GroupKey::Today, self.now.get_untracked());
        }
        focus.reconcile(&sports::rows(&self.group_events(&focus.group)));
        self.focus.set(focus);
    }

    fn move_game(self, direction: Move) {
        let mut focus = self.focus.get_untracked();
        let events = self.group_events(&focus.group);
        if focus.step(&sports::rows(&events), direction) {
            self.focus.set(focus);
        } else if direction == Move::Up {
            self.panel.set(Pane::Controls(0));
        } else if direction == Move::Left {
            self.panel.set(Pane::Groups);
        }
    }

    pub(crate) fn control(self, control: Control) {
        match control {
            Control::Details => {
                if let Some(event) = self.focus.get_untracked().event {
                    self.show_details(event, false);
                }
            }
            Control::Now => {
                self.select_group(self.focus.get_untracked().group);
                self.reset_pan
                    .update(|reset| *reset = reset.wrapping_add(1));
            }
            Control::Search => self.hooks.with(|hooks| (hooks.open_search)()),
            Control::Scores => self.scores.update(|scores| {
                *scores = match scores {
                    Scores::Hidden => Scores::Visible,
                    Scores::Visible => Scores::Hidden,
                };
            }),
            Control::FixtureData => {
                if let Some(enabled) = self.fixture_consent() {
                    if enabled {
                        self.cancel_pending_play();
                        self.clear_fixture_data();
                    }
                    self.hooks.with(|hooks| (hooks.fixture_consent)(!enabled));
                    self.fixture_consent.set(Some(!enabled));
                    self.reload();
                }
            }
            Control::AddPlaylist => {
                self.close();
                self.hooks.with(|hooks| (hooks.add_playlist)());
            }
        }
    }

    fn clear_fixture_data(self) {
        self.snapshot.update(|snapshot| {
            let snapshot = Rc::make_mut(snapshot);
            let fixture_only = std::mem::take(&mut snapshot.fixture_only);
            snapshot.events.retain_mut(|event| {
                event.scores = None;
                !fixture_only.contains(&event.key)
            });
            snapshot.fixture_coverage = Coverage::Unverified;
            snapshot.fixture_freshness = FixtureCoverage::Unsupported;
            snapshot.links = EventLinks::default();
        });
        self.reconcile();
    }

    pub(crate) fn jump_to_next(self, key: &EventKey) {
        let events = self.group_events(&self.focus.get_untracked().group);
        if let Some(row) = sports::rows(&events)
            .into_iter()
            .find(|row| row.events.iter().any(|event| &event.key == key))
            && let Some(event) = self.event(key)
        {
            self.focus.update(|focus| focus.select(&row, &event));
            self.panel.set(Pane::Grid);
        }
    }

    pub(crate) fn activate_focused(self) {
        let Some(event) = self.focus.get_untracked().event else {
            return;
        };
        let snapshot = self.snapshot();
        let mut live = snapshot.options.iter().filter(|candidate| {
            candidate.in_schedule
                && candidate
                    .option
                    .confirms_live(&event, self.now.get_untracked())
        });
        if let Some((choice, action)) = snapshot
            .options
            .iter()
            .filter(|choice| choice.option.event == event)
            .find_map(|choice| {
                self.hooks
                    .with(|hooks| (hooks.playing)(&choice.option))
                    .map(|action| (choice, action))
            })
        {
            self.play(choice.option.clone(), action);
        } else if let Some(choice) = live.next()
            && live.next().is_none()
        {
            self.choose_live(choice, false);
        } else {
            self.show_details(event, false);
        }
    }

    pub(crate) fn show_details(self, event: EventKey, failed: bool) {
        if self.open.get_untracked() {
            let initial = self.details_actions(&event).into_iter().next();
            self.panel.set(Pane::Details(event, initial, failed));
        }
    }

    pub(crate) fn choices(self, key: &EventKey) -> Vec<Choice> {
        self.snapshot.with(|snapshot| {
            snapshot
                .options
                .iter()
                .filter(|choice| &choice.option.event == key)
                .cloned()
                .collect()
        })
    }

    pub(crate) fn details_actions(self, key: &EventKey) -> Vec<DetailsAction> {
        let now = self.now();
        let snapshot = self.snapshot();
        let choices = self.choices(key);
        let mut actions = Vec::new();
        for choice in &choices {
            let live = choice.option.confirms_live(key, now);
            if choice.in_schedule && (live || choice.start_over) {
                actions.push(DetailsAction::Watch(choice.option.clone()));
                if self.can_add_to_multiview(choice, key, now) {
                    actions.push(DetailsAction::AddToMultiview(choice.option.clone()));
                }
            } else if !choice.in_schedule && live {
                actions.push(DetailsAction::Switch(choice.option.clone()));
            }
        }
        let event = self.event(key);
        actions.extend(self.reminder_action(key, event.as_ref()));
        if let Some(event) = event {
            for team in event.participants {
                let state = toggle_follow(snapshot.follows.teams.contains(&team.key));
                actions.push(DetailsAction::Follow(SportsFollow::Team(team.key), state));
            }
            // Unidentified feed listings can be browsed but have no durable league target.
            if event.league.0 != "other" {
                let state = toggle_follow(snapshot.follows.leagues.contains(&event.league));
                actions.push(DetailsAction::Follow(
                    SportsFollow::League(event.league),
                    state,
                ));
            }
        }
        actions.extend(
            choices
                .into_iter()
                .filter(|choice| {
                    matches!(
                        choice.option.status,
                        WatchStatus::Confirmed | WatchStatus::Possible
                    )
                })
                .map(|choice| DetailsAction::Dismiss(choice.option)),
        );
        actions.push(DetailsAction::Guide);
        actions
    }

    fn can_add_to_multiview(self, choice: &Choice, key: &EventKey, now: i64) -> bool {
        choice.in_schedule
            && choice.option.confirms_live(key, now)
            && self
                .hooks
                .with(|hooks| (hooks.can_add_to_multiview)(&choice.option))
    }

    pub(crate) fn multiview_failed(self, event: &EventKey) {
        if self.open.get_untracked()
            && let Pane::Details(shown, selected, _) = self.panel.get_untracked()
            && &shown == event
        {
            self.panel.set(Pane::Details(shown, selected, true));
            self.reload();
        }
    }

    pub(crate) fn details_action(self, action: DetailsAction) {
        match action {
            DetailsAction::Watch(option) => {
                let Some(choice) = self
                    .choices(&option.event)
                    .into_iter()
                    .find(|choice| choice.option == option)
                else {
                    return;
                };
                if choice
                    .option
                    .confirms_live(&option.event, self.now.get_untracked())
                {
                    self.choose_live(&choice, true);
                } else if choice.start_over {
                    self.play(option, PlaybackIntent::StartOver);
                }
            }
            DetailsAction::AddToMultiview(option) => {
                if !matches!(self.panel.get_untracked(), Pane::Details(shown, ..) if shown == option.event)
                {
                    return;
                }
                let eligible = self.choices(&option.event).iter().any(|choice| {
                    choice.option == option
                        && self.can_add_to_multiview(
                            choice,
                            &option.event,
                            self.now.get_untracked(),
                        )
                });
                if eligible {
                    self.hooks.with(|hooks| (hooks.add_to_multiview)(option));
                } else {
                    self.multiview_failed(&option.event);
                }
            }
            DetailsAction::Switch(option) => {
                self.hooks.with(|hooks| (hooks.cancel_play)());
                self.hooks.with(|hooks| (hooks.switch)(option));
            }
            DetailsAction::Follow(follow, state) => {
                if self.follow_pending.get_untracked() {
                    return;
                }
                self.follow_pending.set(true);
                let (run, save) = self
                    .hooks
                    .with(|hooks| (Rc::clone(&hooks.spawn), Rc::clone(&hooks.follow)));
                run(Box::pin(async move {
                    let result = save(follow, state).await;
                    self.follow_pending.set(false);
                    if let Some(follows) = result {
                        self.snapshot
                            .update(|snapshot| Rc::make_mut(snapshot).follows = follows);
                        self.reconcile();
                    }
                }));
            }
            DetailsAction::Dismiss(option) => {
                self.hooks.with(|hooks| (hooks.cancel_play)());
                let key = option.event.clone();
                let (run, dismiss) = self
                    .hooks
                    .with(|hooks| (Rc::clone(&hooks.spawn), Rc::clone(&hooks.dismiss)));
                run(Box::pin(async move {
                    let dismissed = dismiss(option).await;
                    if self.open.try_get() == Some(true) {
                        if let Pane::Details(shown, selected, _) = self.pane()
                            && shown == key
                        {
                            self.panel.set(Pane::Details(key, selected, !dismissed));
                        }
                        self.reload();
                    }
                }));
            }
            DetailsAction::Reminder(event, edit) => {
                if self.reminder_pending.get_untracked()
                    || self.reminder_action(&event, self.event(&event).as_ref())
                        != Some(DetailsAction::Reminder(event.clone(), edit.clone()))
                {
                    return;
                }
                self.reminder_pending.set(true);
                let (run, remind) = self
                    .hooks
                    .with(|hooks| (Rc::clone(&hooks.spawn), Rc::clone(&hooks.remind)));
                run(Box::pin(async move {
                    let preferences = remind(event, edit).await;
                    if self.reminder_pending.try_set(false) {
                        if let Some(preferences) = preferences {
                            self.set_reminders(preferences);
                        }
                        self.reload();
                    }
                }));
            }
            DetailsAction::Guide => self.close(),
        }
    }

    fn choose_live(self, choice: &Choice, details: bool) {
        if choice.start_over && self.scores() == Scores::Hidden {
            self.hooks.with(|hooks| (hooks.cancel_play)());
            self.panel
                .set(Pane::StartOver(choice.option.clone(), 0, details));
        } else {
            self.play(choice.option.clone(), PlaybackIntent::Live);
        }
    }

    pub(crate) fn play(self, option: WatchOption, intent: PlaybackIntent) {
        self.panel.set(Pane::Grid);
        self.hooks.with(|hooks| (hooks.play)(option, intent));
    }

    pub(crate) fn back(self) {
        self.hooks.with(|hooks| (hooks.cancel_play)());
        match self.pane() {
            Pane::Grid | Pane::Controls(_) if self.exploring() => self.close(),
            Pane::Grid | Pane::Controls(_) => self.panel.set(Pane::Groups),
            Pane::Groups => self.close(),
            Pane::Details(..) | Pane::StartOver(_, _, false) => self.panel.set(Pane::Grid),
            Pane::StartOver(option, _, true) => {
                let event = option.event.clone();
                self.panel.set(Pane::Details(
                    event,
                    Some(DetailsAction::Watch(option)),
                    false,
                ));
            }
        }
    }

    pub(crate) fn key(self, action: Action) {
        match action {
            Action::Back => return self.back(),
            Action::OpenSearch => return self.control(Control::Search),
            Action::JumpToNow => return self.control(Control::Now),
            _ => {}
        }
        match self.pane() {
            Pane::Grid => match action {
                Action::MoveLeft => self.move_game(Move::Left),
                Action::MoveRight => self.move_game(Move::Right),
                Action::MoveUp | Action::PageUp => self.move_game(Move::Up),
                Action::MoveDown | Action::PageDown => self.move_game(Move::Down),
                Action::ShowMenu => self.control(Control::Details),
                Action::Select => self.activate_focused(),
                Action::ShowGroups | Action::ToggleGroups => self.panel.set(Pane::Groups),
                _ => {}
            },
            Pane::Groups => match action {
                Action::MoveUp | Action::MoveDown => {
                    let groups = self.groups();
                    let group = self.focus.get_untracked().group;
                    if let Some(at) = groups.iter().position(|entry| entry == &group) {
                        self.select_group(
                            groups[neighbor(at, groups.len(), action == Action::MoveDown)].clone(),
                        );
                        self.panel.set(Pane::Groups);
                    }
                }
                Action::MoveRight | Action::Select | Action::ToggleGroups => {
                    self.panel.set(Pane::Grid)
                }
                Action::MoveLeft => self.close(),
                _ => {}
            },
            Pane::Controls(at) => {
                let controls = self.controls();
                match action {
                    Action::MoveLeft | Action::MoveRight => self.panel.set(Pane::Controls(
                        neighbor(at, controls.len(), action == Action::MoveRight),
                    )),
                    Action::MoveDown => self.panel.set(Pane::Grid),
                    Action::Select => {
                        if let Some(&control) = controls.get(at) {
                            self.control(control);
                        }
                    }
                    _ => {}
                }
            }
            Pane::Details(event, selected, failed) => {
                let actions = self.details_actions(&event);
                let at = details_index(&actions, selected.as_ref());
                match action {
                    Action::MoveUp | Action::MoveDown => {
                        let at = neighbor(at, actions.len(), action == Action::MoveDown);
                        self.panel
                            .set(Pane::Details(event, actions.get(at).cloned(), failed));
                    }
                    Action::Select => {
                        if let Some(action) = actions.get(at) {
                            self.details_action(action.clone());
                        }
                    }
                    Action::ShowMenu => self.back(),
                    _ => {}
                }
            }
            Pane::StartOver(option, at, details) => match action {
                Action::MoveLeft | Action::MoveRight => self.panel.set(Pane::StartOver(
                    option,
                    neighbor(at, 2, action == Action::MoveRight),
                    details,
                )),
                Action::Select => self.play(
                    option,
                    if at == 0 {
                        PlaybackIntent::StartOver
                    } else {
                        PlaybackIntent::Live
                    },
                ),
                _ => {}
            },
        }
    }
}

fn follows_event(follows: &SportsFollows, event: &Event) -> bool {
    follows.leagues.contains(&event.league)
        || event
            .participants
            .iter()
            .any(|team| follows.teams.contains(&team.key))
}

fn toggle_follow(followed: bool) -> FollowState {
    if followed {
        FollowState::Unfollowed
    } else {
        FollowState::Following
    }
}

/// Resolve the same action against current data, or focus the Live TV action if it disappeared.
pub(crate) fn details_index(actions: &[DetailsAction], selected: Option<&DetailsAction>) -> usize {
    match selected {
        Some(selected) => actions
            .iter()
            .position(|action| action.same_target(selected))
            .unwrap_or(actions.len().saturating_sub(1)),
        None => 0,
    }
}

fn neighbor(at: usize, count: usize, forward: bool) -> usize {
    let last = count.saturating_sub(1);
    if forward {
        at.saturating_add(1).min(last)
    } else {
        at.saturating_sub(1).min(last)
    }
}

pub(crate) fn is_upcoming(event: &Event, now: i64) -> bool {
    !matches!(
        event.status,
        EventStatus::Canceled | EventStatus::Final | EventStatus::Postponed
    ) && event
        .interval
        .is_some_and(|interval| interval.start() >= now)
}

pub(crate) fn league_name(league: &LeagueKey) -> &str {
    match league.0.as_str() {
        "nba" => "NBA",
        "nfl" => "NFL",
        "mlb" => "MLB",
        "ncaaf" => "NCAAF",
        "nhl" => "NHL",
        "soccer" => crate::kit::i18n::tr("Soccer"),
        "other" => crate::kit::i18n::tr("Other sports"),
        name => name,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    fn feed(event: &EventKey, channel: &str, airing: Interval) -> Choice {
        Choice {
            option: WatchOption {
                event: event.clone(),
                channel: iptv_core::live::Identity {
                    source: 1,
                    incarnation: "synthetic".into(),
                    channel: channel.into(),
                },
                airing,
                revision: "initial".into(),
                name: format!("Generated {channel}"),
                status: WatchStatus::Confirmed,
            },
            source: "Generated lineup".into(),
            in_schedule: true,
            start_over: false,
        }
    }

    #[test]
    fn details_focus_stays_on_the_same_feed_through_reordering_and_removal() {
        let runtime = nsh_core::element::Runtime::default();
        let _entered = runtime.enter();
        let (owner, ()) = nsh_core::element::create_root(|| {
            let plays = Rc::new(RefCell::new(Vec::new()));
            let observed = Rc::clone(&plays);
            let window = Interval::new(0, 300).unwrap();
            let store = SportsStore::new(
                Hooks {
                    play: Rc::new(move |option, intent| {
                        observed.borrow_mut().push((option, intent))
                    }),
                    ..Hooks::default()
                },
                120,
                window,
                window,
            );
            let event = EventKey("generated-fixture".into());
            let first = feed(&event, "first", window);
            let mut second = feed(&event, "second", window);
            let publish = |options| {
                store.publish(Some(Snapshot {
                    options,
                    ..Snapshot::default()
                }));
            };

            store.show();
            publish(vec![first.clone(), second.clone()]);
            store.show_details(event.clone(), false);
            assert_eq!(
                store.pane(),
                Pane::Details(
                    event.clone(),
                    Some(DetailsAction::Watch(first.option.clone())),
                    false,
                )
            );
            store.key(Action::MoveDown);
            assert_eq!(
                store.pane(),
                Pane::Details(
                    event.clone(),
                    Some(DetailsAction::Watch(second.option.clone())),
                    false,
                )
            );

            second.option.revision = "refreshed".into();
            publish(vec![second.clone(), first.clone()]);
            let Pane::Details(_, selected, _) = store.pane() else {
                panic!("fixture should still be open after guide refresh");
            };
            assert_eq!(
                details_index(&store.details_actions(&event), selected.as_ref()),
                0
            );
            store.key(Action::Select);
            assert_eq!(
                *plays.borrow(),
                [(second.option.clone(), PlaybackIntent::Live)]
            );

            store.show_details(event, false);
            publish(vec![first]);
            store.key(Action::Select);
            assert_eq!(
                plays.borrow().len(),
                1,
                "a vanished feed must not tune another feed"
            );
        });
        owner.dispose();
    }

    #[test]
    fn multiview_details_rechecks_the_selected_live_feed_on_activation() {
        let runtime = nsh_core::element::Runtime::default();
        let _entered = runtime.enter();
        let (owner, ()) = nsh_core::element::create_root(|| {
            let can_add = Rc::new(Cell::new(true));
            let additions = Rc::new(RefCell::new(Vec::new()));
            let allowed = Rc::clone(&can_add);
            let observed = Rc::clone(&additions);
            let window = Interval::new(0, 300).unwrap();
            let store = SportsStore::new(
                Hooks {
                    can_add_to_multiview: Rc::new(move |option| {
                        allowed.get() && option.channel.channel != "first"
                    }),
                    add_to_multiview: Rc::new(move |option| observed.borrow_mut().push(option)),
                    ..Hooks::default()
                },
                120,
                window,
                window,
            );
            let event = EventKey("generated-fixture".into());
            let first = feed(&event, "first", window);
            let mut second = feed(&event, "second", window);
            second.start_over = true;
            let mut other_playlist = feed(&event, "other-playlist", window);
            other_playlist.in_schedule = false;
            let mut possible = feed(&event, "possible", window);
            possible.option.status = WatchStatus::Possible;
            let mut ended = feed(&event, "ended", Interval::new(0, 100).unwrap());
            ended.start_over = true;
            let publish = |options| {
                store.publish(Some(Snapshot {
                    options,
                    ..Snapshot::default()
                }));
            };
            let multiview_choices = || {
                store
                    .details_actions(&event)
                    .into_iter()
                    .filter_map(|action| match action {
                        DetailsAction::AddToMultiview(option) => Some(option),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };

            store.show();
            publish(vec![
                first.clone(),
                second.clone(),
                other_playlist,
                possible,
                ended,
            ]);
            assert_eq!(multiview_choices(), [second.option.clone()]);
            store.show_details(event.clone(), false);
            store.key(Action::MoveDown);
            store.key(Action::MoveDown);
            let previous = DetailsAction::AddToMultiview(second.option.clone());
            assert_eq!(
                store.pane(),
                Pane::Details(event.clone(), Some(previous.clone()), false)
            );

            second.option.revision = "refreshed".into();
            publish(vec![second.clone(), first]);
            store.details_action(previous);
            assert!(additions.borrow().is_empty());

            store.key(Action::Select);
            assert_eq!(*additions.borrow(), [second.option.clone()]);
            assert!(matches!(store.pane(), Pane::Details(shown, ..) if shown == event));

            can_add.set(false);
            assert!(multiview_choices().is_empty());
            store.details_action(DetailsAction::AddToMultiview(second.option));
            assert_eq!(additions.borrow().len(), 1);
            assert!(matches!(store.pane(), Pane::Details(shown, _, true) if shown == event));
        });
        owner.dispose();
    }

    #[test]
    fn upcoming_game_sets_and_cancels_a_reminder_without_playing() {
        let runtime = nsh_core::element::Runtime::default();
        let _entered = runtime.enter();
        let (owner, ()) = nsh_core::element::create_root(|| {
            let tasks = Rc::new(RefCell::new(Vec::<BoxFuture<()>>::new()));
            let enqueue = Rc::clone(&tasks);
            let event = EventKey("generated-kickoff".into());
            let key = ReminderKey("generated-reminder".into());
            let expected = event.clone();
            let saved_key = key.clone();
            let schedule = Interval::new(0, 300).unwrap();
            let store = SportsStore::new(
                Hooks {
                    spawn: Rc::new(move |future| enqueue.borrow_mut().push(future)),
                    play: Rc::new(|_, _| panic!("reminders cannot start playback")),
                    remind: Rc::new(move |event, edit| {
                        assert_eq!(event, expected);
                        let preferences = match edit {
                            ReminderEdit::Set => vec![Reminder {
                                key: saved_key.clone(),
                                event,
                                lead_seconds: 300,
                                revision: 1,
                            }],
                            ReminderEdit::Cancel(key) => {
                                assert_eq!(key, saved_key);
                                Vec::new()
                            }
                        };
                        Box::pin(async move { Some(preferences) })
                    }),
                    ..Hooks::default()
                },
                120,
                schedule,
                schedule,
            );
            store.publish(Some(Snapshot {
                events: vec![Event {
                    key: event.clone(),
                    league: LeagueKey("generated-league".into()),
                    participants: vec![],
                    interval: Interval::new(180, 240),
                    status: EventStatus::Scheduled,
                    scores: None,
                }],
                ..Snapshot::default()
            }));
            let set = DetailsAction::Reminder(event.clone(), ReminderEdit::Set);
            assert!(!store.details_actions(&event).contains(&set));
            store.set_reminders(vec![]);
            assert!(store.details_actions(&event).contains(&set));
            store.details_action(set.clone());
            let mut task = tasks.borrow_mut().pop().unwrap();
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(task.as_mut().poll(&mut context).is_ready());
            let cancel = DetailsAction::Reminder(event.clone(), ReminderEdit::Cancel(key));
            assert!(store.details_actions(&event).contains(&cancel));
            store.details_action(set.clone());
            assert!(
                tasks.borrow().is_empty(),
                "a stale Set action must be ignored"
            );
            store.details_action(cancel);
            let mut task = tasks.borrow_mut().pop().unwrap();
            assert!(task.as_mut().poll(&mut context).is_ready());
            assert!(store.details_actions(&event).contains(&set));
        });
        owner.dispose();
    }
}
