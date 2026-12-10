//! Standalone store for the shared playback control bar (pointer & TV bar)
//! and its measured layout bounds.

use std::rc::Rc;
use std::time::Duration;

use iptv_core::guide::Schedule;
use iptv_core::organization::Block;
use iptv_presentation::capabilities::Reason;
use iptv_presentation::play_bar::Control;
use iptv_presentation::play_bar::PlayBar;
use iptv_presentation::play_bar::layout::Arrangement as Layout;
use iptv_presentation::play_bar::recent::{self, RowFocus};
use nsh_core::element::desktop::WindowRef;
use nsh_core::prelude::*;

use crate::Playback;

/// The least height (points) a screen needs for the recently watched
/// row: a phone on its side keeps its video.
const RECENT_MIN_HEIGHT: f32 = 480.0;

/// Host clock and timeout port for [`PlayBarStore`].
pub(crate) trait PlayBarPort {
    /// Current monotonic app time in milliseconds.
    fn now_ms(&self) -> u64;
    /// Schedules `on_fire` to run after `duration` on the window's owner.
    fn schedule_timeout(&self, duration: Duration, on_fire: Box<dyn FnOnce()>);
}

/// Named commands for mutating the play bar state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlayBarCommand {
    PointerMoved,
    Tapped,
    Remote,
    Used,
    Hover(bool),
    KeepUntil(u64),
    ReleaseHold,
    ScreenReader(bool),
    SetIdleMs(u64),
    Hold(bool),
    FocusControl(Control),
    MoveFocus {
        delta: isize,
        enabled: Vec<Control>,
    },
    /// The remote enters the recently watched row, when it has channels.
    EnterRecent,
    /// The remote moves along the recently watched row.
    MoveRecent(isize),
    /// OK on the recently watched row: its focused channel plays.
    PlayRecent,
}

/// Typed destination for the play bar's back button (no prose).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackDestination {
    Multiview,
    Recordings,
    Movies,
    Shows,
    Guide,
}

/// Cross-owner hooks for [`PlayBarStore`].
#[derive(Clone)]
#[allow(clippy::type_complexity)]
pub(crate) struct PlayBarHooks {
    pub(crate) shows: Rc<dyn Fn() -> bool>,
    pub(crate) back_controls: Rc<dyn Fn() -> bool>,
    pub(crate) keys_shown: Rc<dyn Fn() -> bool>,
    pub(crate) layer_accessibility_hidden: Rc<dyn Fn() -> bool>,
    pub(crate) back_destination: Rc<dyn Fn() -> BackDestination>,
    pub(crate) hide_panels: Rc<dyn Fn()>,
    pub(crate) layout: Rc<dyn Fn() -> Layout>,
    pub(crate) show_timeline: Rc<dyn Fn() -> bool>,
    pub(crate) control_shown: Rc<dyn Fn(Control) -> bool>,
    pub(crate) control_enabled: Rc<dyn Fn(Control) -> bool>,
    pub(crate) control_label: Rc<dyn Fn(Control) -> &'static str>,
    pub(crate) activate: Rc<dyn Fn(Control, Option<WindowRef>)>,
    pub(crate) touch_zap_touched: Rc<dyn Fn()>,
    pub(crate) apple_airplay_picker: Rc<dyn Fn() -> bool>,
    pub(crate) airplay_overlay: Rc<dyn Fn(f32) -> View>,
    pub(crate) cast_is_busy: Rc<dyn Fn() -> bool>,
    pub(crate) cast_paused_intent: Rc<dyn Fn() -> bool>,
    pub(crate) cast_paused: Rc<dyn Fn() -> bool>,
    pub(crate) cast_picker_open: Rc<dyn Fn() -> bool>,
    pub(crate) cast_airplay_beside_cast: Rc<dyn Fn() -> bool>,
    pub(crate) cast_airplay_in_use: Rc<dyn Fn() -> bool>,
    pub(crate) cast_is_remote: Rc<dyn Fn() -> bool>,
    pub(crate) chooser_is_more: Rc<dyn Fn() -> bool>,
    pub(crate) chooser_is_cast: Rc<dyn Fn() -> bool>,
    pub(crate) recording_active: Rc<dyn Fn() -> bool>,
    pub(crate) multiview_disabled_reason: Rc<dyn Fn() -> Option<Reason>>,
    pub(crate) is_muted: Rc<dyn Fn() -> bool>,
    pub(crate) volume_level: Rc<dyn Fn() -> u8>,
    pub(crate) audible_volume: Rc<dyn Fn() -> u8>,
    pub(crate) set_volume: Rc<dyn Fn(i32)>,
    pub(crate) is_favorite: Rc<dyn Fn() -> bool>,
    pub(crate) play_again: Rc<dyn Fn() -> bool>,
    pub(crate) on_demand_active: Rc<dyn Fn() -> bool>,
    pub(crate) on_demand_seekable: Rc<dyn Fn() -> bool>,
    pub(crate) on_demand_title: Rc<dyn Fn() -> Option<String>>,
    pub(crate) playing_channel: Rc<dyn Fn() -> Option<usize>>,
    pub(crate) pending_channel: Rc<dyn Fn() -> Option<usize>>,
    pub(crate) playback_kind: Rc<dyn Fn() -> Playback>,
    pub(crate) is_paused: Rc<dyn Fn() -> bool>,
    pub(crate) video_size: Rc<dyn Fn() -> Option<(u32, u32)>>,
    pub(crate) stream_fps: Rc<dyn Fn() -> f32>,
    pub(crate) seek_elapsed: Rc<dyn Fn() -> Option<(i32, i32)>>,
    pub(crate) seek_span: Rc<dyn Fn() -> Option<(i32, i32)>>,
    pub(crate) seek_to: Rc<dyn Fn(i32, bool)>,
    pub(crate) seek_timeline: Rc<dyn Fn(bool)>,
    pub(crate) guide_data: Rc<dyn Fn() -> u64>,
    pub(crate) focus_now: Rc<dyn Fn() -> i32>,
    pub(crate) catalog: Rc<dyn Fn() -> Rc<dyn Schedule>>,
    pub(crate) channel_number: Rc<dyn Fn(usize) -> u32>,
    pub(crate) channel_name: Rc<dyn Fn(usize) -> String>,
    /// The recently watched live channels, newest first (the runtime's).
    pub(crate) recent_channels: Rc<dyn Fn() -> Vec<usize>>,
    /// Plays a channel of the row, live.
    pub(crate) play_recent: Rc<dyn Fn(usize)>,
}

/// Per-window store for the play bar's visibility, focus, idle deadline, and measured size.
#[derive(Clone, Copy)]
pub(crate) struct PlayBarStore {
    bar: Signal<PlayBar>,
    size: Signal<Option<Size<Points>>>,
    /// The remote's place in the recently watched row, by channel key.
    recent: Signal<RowFocus>,
    port: Stored<Rc<dyn PlayBarPort>>,
    hooks: Stored<PlayBarHooks>,
}

impl PlayBarStore {
    pub(crate) fn new(port: impl PlayBarPort + 'static, hooks: PlayBarHooks) -> Self {
        Self {
            bar: signal(PlayBar::default()),
            size: signal(None),
            recent: signal(RowFocus::default()),
            port: stored(Rc::new(port) as Rc<dyn PlayBarPort>),
            hooks: stored(hooks),
        }
    }

    /// The recently watched row's channels with their keys, in order:
    /// none but while a live channel plays (not a replay, a recording, a
    /// movie or an episode), on a screen tall enough for them.
    ///
    /// The channel playing is left out; so are blocked channels, which
    /// zapping skips too. A zap still waiting to tune changes nothing
    /// here: any other key cancels it, and the row must not change under
    /// the remote's focus as that key arrives. The row follows the runtime's
    /// list as any window plays a channel or history is cleared
    /// (`recent_channels` tracks the shared list version).
    pub(crate) fn recent_entries(self) -> Vec<(usize, String)> {
        let hooks = self.hooks();
        (hooks.guide_data)();
        if (hooks.playback_kind)() != Playback::Live || (hooks.on_demand_active)() {
            return Vec::new();
        }
        let Some(playing) = (hooks.playing_channel)() else {
            return Vec::new();
        };
        if crate::kit::viewport::size().height.0 < RECENT_MIN_HEIGHT {
            return Vec::new();
        }
        let catalog = (hooks.catalog)();
        let watched: Vec<usize> = (hooks.recent_channels)()
            .into_iter()
            .filter(|&channel| catalog.channel_block(channel) == Block::None)
            .collect();
        recent::channels(&watched, Some(playing))
            .into_iter()
            .filter_map(|channel| Some((channel, catalog.channel_key(channel)?)))
            .collect()
    }

    /// The row's channel keys, in order.
    pub(crate) fn recent_keys(self) -> Vec<String> {
        self.recent_entries()
            .into_iter()
            .map(|(_, key)| key)
            .collect()
    }

    /// Where the remote's focus is in the row of `keys`, while the row
    /// has it.
    pub(crate) fn recent_index(self, keys: &[String]) -> Option<usize> {
        if self.focus() != Some(Control::Recent) {
            return None;
        }
        self.recent.with(|r| r.index(keys))
    }

    /// The channel the remote's focus is on in the row, only while that
    /// very channel is in it (never the first in its place).
    pub(crate) fn recent_focused_untracked(self) -> Option<usize> {
        if self.focus_untracked() != Some(Control::Recent) {
            return None;
        }
        let entries = untracked(|| self.recent_entries());
        let keys: Vec<String> = entries.iter().map(|(_, key)| key.clone()).collect();
        let at = self.recent.with_untracked(|r| r.exact(&keys))?;
        entries.get(at).map(|&(channel, _)| channel)
    }

    /// Keeps the remote's focus on a channel of the row as the row
    /// changes: when its channel leaves (it started playing, here or in
    /// another window), focus takes the first, where it shows
    /// ([`RowFocus::index`]). What is highlighted is what OK plays.
    pub(crate) fn bind_recent(self) {
        effect(move || {
            let keys = self.recent_keys();
            untracked(|| {
                let mut row = self.recent.get_untracked();
                if row.key().is_some() && row.exact(&keys).is_none() && row.settle(&keys).is_some()
                {
                    self.recent.set(row);
                }
            });
        });
    }

    pub(crate) fn hooks(self) -> PlayBarHooks {
        self.hooks.with(|h| h.clone())
    }

    fn port(self) -> Rc<dyn PlayBarPort> {
        self.port.with(|p| Rc::clone(p))
    }

    pub(crate) fn shown(self) -> bool {
        self.bar.with(|b| b.shown)
    }

    pub(crate) fn shown_untracked(self) -> bool {
        self.bar.with_untracked(|b| b.shown)
    }

    pub(crate) fn holding_untracked(self) -> bool {
        untracked(|| self.bar.try_get()).is_some_and(|b| b.holding())
    }

    pub(crate) fn focus(self) -> Option<Control> {
        self.bar.with(|b| b.focus)
    }

    pub(crate) fn focus_untracked(self) -> Option<Control> {
        self.bar.with_untracked(|b| b.focus)
    }

    #[cfg(test)]
    pub(crate) fn snapshot_untracked(self) -> PlayBar {
        self.bar.get_untracked()
    }

    pub(crate) fn size(self) -> Option<Size<Points>> {
        self.size.get()
    }

    pub(crate) fn set_size(self, size: Option<Size<Points>>) {
        if self.size.get_untracked() != size {
            self.size.set(size);
        }
    }

    pub(crate) fn clear_size_if_live(self) {
        if untracked(|| self.size.try_get()).flatten().is_some() {
            self.size.set(None);
        }
    }

    pub(crate) fn hide(self) {
        if untracked(|| self.bar.try_get()).is_some() {
            self.bar.update(PlayBar::hide);
            self.forget_recent_if_hidden();
        }
    }

    /// A hidden bar forgets where the remote was in the row: shown again,
    /// Down enters it on the channel watched last.
    fn forget_recent_if_hidden(self) {
        if !self.bar.with_untracked(|b| b.shown)
            && self.recent.with_untracked(|r| r.key().is_some())
        {
            self.recent.update(RowFocus::clear);
        }
    }

    pub(crate) fn command(self, cmd: PlayBarCommand) {
        if untracked(|| self.bar.try_get()).is_none() {
            return;
        }
        let port = self.port();
        let now = port.now_ms();
        match cmd {
            PlayBarCommand::PointerMoved => self.bar.update(|b| b.pointer_moved(now)),
            PlayBarCommand::Tapped => self.bar.update(|b| b.tapped(now)),
            PlayBarCommand::Remote => self.bar.update(|b| b.remote(now)),
            PlayBarCommand::Used => self.bar.update(|b| b.used(now)),
            PlayBarCommand::Hover(over) => self.bar.update(|b| b.hover(over, now)),
            PlayBarCommand::KeepUntil(at) => self.bar.update(|b| b.keep_until(at)),
            PlayBarCommand::ReleaseHold => self.bar.update(|b| b.release_hold()),
            PlayBarCommand::ScreenReader(on) => {
                if self.bar.with_untracked(|b| b.reader == on) {
                    return;
                }
                self.bar.update(|b| b.screen_reader(on, now));
            }
            PlayBarCommand::SetIdleMs(idle) => {
                if self.bar.with_untracked(|b| b.idle_ms() == idle) {
                    return;
                }
                self.bar.update(|b| b.set_idle_ms(idle, now));
            }
            PlayBarCommand::Hold(open) => {
                if self.bar.with_untracked(|b| b.held == open) {
                    return;
                }
                self.bar.update(|b| b.hold(open, now));
            }
            PlayBarCommand::FocusControl(control) => {
                self.bar.update(|b| b.focus_control(control, now))
            }
            PlayBarCommand::MoveFocus { delta, enabled } => {
                self.bar.update(|b| b.move_focus(delta, &enabled, now))
            }
            PlayBarCommand::EnterRecent => {
                let keys = untracked(|| self.recent_keys());
                let mut row = self.recent.get_untracked();
                if row.enter(&keys).is_some() {
                    self.recent.set(row);
                    self.bar.update(|b| b.focus_control(Control::Recent, now));
                } else {
                    self.bar.update(|b| b.used(now));
                }
            }
            PlayBarCommand::MoveRecent(delta) => {
                let keys = untracked(|| self.recent_keys());
                let mut row = self.recent.get_untracked();
                if row.step(delta, &keys).is_some() && row != self.recent.get_untracked() {
                    self.recent.set(row);
                }
                self.bar.update(|b| b.used(now));
            }
            PlayBarCommand::PlayRecent => {
                // The focused channel itself, not one that took its place
                // (the row changed under the focus: a pending zap the key
                // cancelled), and not the one already playing.
                let playing = (self.hooks().playing_channel)();
                match self.recent_focused_untracked() {
                    Some(channel) if Some(channel) != playing => {
                        (self.hooks().play_recent)(channel);
                    }
                    _ => {}
                }
                self.bar.update(|b| b.used(now));
            }
        }
        self.forget_recent_if_hidden();
        let Some(at) = self.bar.with_untracked(PlayBar::hide_at_ms) else {
            return;
        };
        port.schedule_timeout(
            Duration::from_millis(at.saturating_sub(now)),
            Box::new(move || {
                let now = self.port().now_ms();
                if untracked(|| self.bar.try_get())
                    .is_some_and(|b| b.hide_at_ms().is_some_and(|at| now >= at))
                {
                    self.bar.update(|b| {
                        b.tick(now);
                    });
                    self.forget_recent_if_hidden();
                }
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::create_root;
    use std::cell::{Cell, RefCell};

    type ScheduledTimer = (Duration, Box<dyn FnOnce()>);

    #[derive(Default)]
    struct FakePlayBarPort {
        now_ms: Cell<u64>,
        timers: RefCell<Vec<ScheduledTimer>>,
    }

    impl FakePlayBarPort {
        fn advance_and_fire(&self, ms: u64) {
            self.now_ms.set(self.now_ms.get() + ms);
            let pending: Vec<_> = self.timers.borrow_mut().drain(..).collect();
            for (_, cb) in pending {
                cb();
            }
        }
    }

    impl PlayBarPort for Rc<FakePlayBarPort> {
        fn now_ms(&self) -> u64 {
            self.now_ms.get()
        }

        fn schedule_timeout(&self, duration: Duration, on_fire: Box<dyn FnOnce()>) {
            self.timers.borrow_mut().push((duration, on_fire));
        }
    }

    fn noop_hooks() -> PlayBarHooks {
        PlayBarHooks {
            shows: Rc::new(|| false),
            back_controls: Rc::new(|| false),
            keys_shown: Rc::new(|| false),
            layer_accessibility_hidden: Rc::new(|| false),
            back_destination: Rc::new(|| BackDestination::Guide),
            hide_panels: Rc::new(|| {}),
            layout: Rc::new(|| Layout {
                row: Vec::new(),
                more: Vec::new(),
            }),
            show_timeline: Rc::new(|| false),
            control_shown: Rc::new(|_| false),
            control_enabled: Rc::new(|_| false),
            control_label: Rc::new(|_| ""),
            activate: Rc::new(|_, _| {}),
            touch_zap_touched: Rc::new(|| {}),
            apple_airplay_picker: Rc::new(|| false),
            airplay_overlay: Rc::new(|_| view()),
            cast_is_busy: Rc::new(|| false),
            cast_paused_intent: Rc::new(|| false),
            cast_paused: Rc::new(|| false),
            cast_picker_open: Rc::new(|| false),
            cast_airplay_beside_cast: Rc::new(|| false),
            cast_airplay_in_use: Rc::new(|| false),
            cast_is_remote: Rc::new(|| false),
            chooser_is_more: Rc::new(|| false),
            chooser_is_cast: Rc::new(|| false),
            recording_active: Rc::new(|| false),
            multiview_disabled_reason: Rc::new(|| None),
            is_muted: Rc::new(|| false),
            volume_level: Rc::new(|| 0),
            audible_volume: Rc::new(|| 0),
            set_volume: Rc::new(|_| {}),
            is_favorite: Rc::new(|| false),
            play_again: Rc::new(|| false),
            on_demand_active: Rc::new(|| false),
            on_demand_seekable: Rc::new(|| false),
            on_demand_title: Rc::new(|| None),
            playing_channel: Rc::new(|| None),
            pending_channel: Rc::new(|| None),
            playback_kind: Rc::new(|| Playback::Live),
            is_paused: Rc::new(|| false),
            video_size: Rc::new(|| None),
            stream_fps: Rc::new(|| 0.0),
            seek_elapsed: Rc::new(|| None),
            seek_span: Rc::new(|| None),
            seek_to: Rc::new(|_, _| {}),
            seek_timeline: Rc::new(|_| {}),
            guide_data: Rc::new(|| 0),
            focus_now: Rc::new(|| 0),
            catalog: Rc::new(|| {
                Rc::new(iptv_guide::EpgSchedule::new(
                    vec![],
                    iptv_epg::GuideStore::default(),
                    0,
                ))
            }),
            channel_number: Rc::new(|_| 0),
            channel_name: Rc::new(|_| String::new()),
            recent_channels: Rc::new(Vec::new),
            play_recent: Rc::new(|_| {}),
        }
    }

    #[test]
    fn remote_show_auto_hides_unless_held_and_tracks_size() {
        let rt = nsh_core::element::Runtime::default();
        let _entered = rt.enter();
        let port = Rc::new(FakePlayBarPort::default());

        let (owner, store) = create_root(|| PlayBarStore::new(Rc::clone(&port), noop_hooks()));
        assert!(!store.shown());

        store.command(PlayBarCommand::Remote);
        assert!(store.shown());
        assert_eq!(store.focus(), Some(Control::PlayPause));

        let hide_at = store.snapshot_untracked().hide_at_ms().unwrap();
        port.advance_and_fire(hide_at + 1);
        assert!(!store.shown());

        // Holding keeps the bar open across timer ticks.
        store.command(PlayBarCommand::Tapped);
        store.command(PlayBarCommand::Hold(true));
        port.advance_and_fire(60_000);
        assert!(store.shown());

        // Measured size updates and clears cleanly.
        let measured = Size::new(px(640.0), px(120.0));
        store.set_size(Some(measured));
        assert_eq!(store.size(), Some(measured));
        store.clear_size_if_live();
        assert_eq!(store.size(), None);

        owner.dispose();
    }
}
