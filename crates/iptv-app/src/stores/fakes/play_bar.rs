//! Fake `PlayBarPort` and store tests for
//! [`PlayBarStore`](crate::stores::play_bar::PlayBarStore).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use iptv_core::guide::SyntheticSchedule;
use iptv_presentation::play_bar::layout::Arrangement as Layout;
use nsh_core::prelude::view;

use crate::Playback;
use crate::stores::play_bar::{BackDestination, PlayBarHooks, PlayBarPort};

type PendingTimeout = (Duration, Box<dyn FnOnce()>);

#[derive(Default)]
pub(crate) struct FakePlayBarState {
    pub(crate) now_ms: Cell<u64>,
    pub(crate) drop_timeouts: Cell<bool>,
    pub(crate) calls: RefCell<Vec<String>>,
    pub(crate) timeouts: RefCell<Vec<PendingTimeout>>,
}

pub(crate) struct FakePlayBarPort {
    pub(crate) state: Rc<FakePlayBarState>,
}

impl PlayBarPort for FakePlayBarPort {
    fn now_ms(&self) -> u64 {
        self.state.now_ms.get()
    }

    fn schedule_timeout(&self, duration: Duration, on_fire: Box<dyn FnOnce()>) {
        self.state
            .calls
            .borrow_mut()
            .push(format!("schedule_timeout({}ms)", duration.as_millis()));
        if !self.state.drop_timeouts.get() {
            self.state.timeouts.borrow_mut().push((duration, on_fire));
        }
    }
}

pub(crate) fn hooks() -> PlayBarHooks {
    PlayBarHooks {
        shows: Rc::new(|| true),
        back_controls: Rc::new(|| false),
        keys_shown: Rc::new(|| false),
        layer_accessibility_hidden: Rc::new(|| false),
        back_destination: Rc::new(|| BackDestination::Guide),
        hide_panels: Rc::new(|| {}),
        layout: Rc::new(|| Layout {
            row: vec![],
            more: vec![],
        }),
        show_timeline: Rc::new(|| false),
        control_shown: Rc::new(|_| true),
        control_enabled: Rc::new(|_| true),
        control_label: Rc::new(|_| "Control"),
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
        volume_level: Rc::new(|| 100),
        audible_volume: Rc::new(|| 100),
        set_volume: Rc::new(|_| {}),
        is_favorite: Rc::new(|| false),
        play_again: Rc::new(|| false),
        on_demand_active: Rc::new(|| false),
        on_demand_seekable: Rc::new(|| false),
        on_demand_title: Rc::new(|| None),
        playing_channel: Rc::new(|| Some(0)),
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
        catalog: Rc::new(|| Rc::new(SyntheticSchedule)),
        channel_number: Rc::new(|i| (i + 1) as u32),
        channel_name: Rc::new(|i| format!("Channel {i}")),
        recent_channels: Rc::new(Vec::new),
        play_recent: Rc::new(|_| {}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::play_bar::{PlayBarCommand, PlayBarStore};
    use iptv_presentation::play_bar::Control;
    use nsh_core::element::{Runtime, create_root};

    #[test]
    fn play_bar_pointer_moved_focus_and_idle_timeout_hide() {
        let rt = Runtime::default();
        let _entered = rt.enter();
        let state = Rc::new(FakePlayBarState::default());
        let (owner, store) = create_root(|| {
            PlayBarStore::new(
                FakePlayBarPort {
                    state: Rc::clone(&state),
                },
                hooks(),
            )
        });

        assert!(!store.shown());
        store.command(PlayBarCommand::SetIdleMs(3_000));
        store.command(PlayBarCommand::PointerMoved);
        assert!(store.shown());

        store.command(PlayBarCommand::FocusControl(Control::PlayPause));
        assert_eq!(store.focus(), Some(Control::PlayPause));
        store.command(PlayBarCommand::MoveFocus {
            delta: 1,
            enabled: vec![Control::PlayPause, Control::Volume],
        });
        assert_eq!(store.focus(), Some(Control::Volume));

        // Fire scheduled auto-hide timeout past idle deadline.
        assert!(!state.timeouts.borrow().is_empty());
        let pending: Vec<_> = state.timeouts.borrow_mut().drain(..).collect();
        for (dur, cb) in pending {
            state
                .now_ms
                .set(state.now_ms.get().saturating_add(dur.as_millis() as u64));
            cb();
        }
        assert!(!store.shown());

        owner.dispose();
    }

    #[test]
    fn play_bar_dropped_timeout_and_hold_keep_bar_visible() {
        let rt = Runtime::default();
        let _entered = rt.enter();
        let state = Rc::new(FakePlayBarState::default());
        state.drop_timeouts.set(true);
        let (owner, store) = create_root(|| {
            PlayBarStore::new(
                FakePlayBarPort {
                    state: Rc::clone(&state),
                },
                hooks(),
            )
        });

        // 1. With drop_timeouts=true, auto-hide cannot fire and bar remains shown.
        store.command(PlayBarCommand::SetIdleMs(2_000));
        store.command(PlayBarCommand::PointerMoved);
        assert!(store.shown());
        assert!(state.timeouts.borrow().is_empty());

        // 2. KeepUntil holds the bar open even when timeouts are enabled and fired.
        state.drop_timeouts.set(false);
        store.command(PlayBarCommand::KeepUntil(20_000));
        assert!(store.holding_untracked());
        state.now_ms.set(10_000);
        let pending: Vec<_> = state.timeouts.borrow_mut().drain(..).collect();
        for (_, cb) in pending {
            cb();
        }
        assert!(store.shown());

        owner.dispose();
    }

    /// The remote enters the recently watched row on the channel watched
    /// last, moves along it by channel, and a hidden bar forgets where it
    /// was (#770).
    #[test]
    fn the_recent_row_keeps_its_focus_by_channel_until_the_bar_hides() {
        use std::cell::RefCell;
        let rt = Runtime::default();
        let _entered = rt.enter();
        let state = Rc::new(FakePlayBarState::default());
        let row = Rc::new(RefCell::new(vec![0_usize, 5, 9, 2]));
        let shown_row = Rc::clone(&row);
        let played = Rc::new(std::cell::Cell::new(None));
        let plays = Rc::clone(&played);
        let (owner, store) = create_root(|| {
            crate::kit::viewport::provide(nsh_core::Size::new(
                nsh_core::prelude::px(960.0),
                nsh_core::prelude::px(540.0),
            ));
            PlayBarStore::new(
                FakePlayBarPort {
                    state: Rc::clone(&state),
                },
                PlayBarHooks {
                    // Channel 0 plays (`hooks`), so the row leaves it out.
                    recent_channels: Rc::new(move || shown_row.borrow().clone()),
                    play_recent: Rc::new(move |channel| plays.set(Some(channel))),
                    ..hooks()
                },
            )
        });
        // The row reads the window's size, which the root provides.
        owner.run(|| {
            store.command(PlayBarCommand::Remote);
            assert_eq!(store.recent_focused_untracked(), None, "not in the row yet");
            store.command(PlayBarCommand::EnterRecent);
            assert_eq!(store.focus(), Some(Control::Recent));
            assert_eq!(store.recent_focused_untracked(), Some(5));
            store.command(PlayBarCommand::MoveRecent(1));
            assert_eq!(store.recent_focused_untracked(), Some(9));
            // 9 started playing and left the row: focus goes to its first
            // channel, the one just left.
            *row.borrow_mut() = vec![0, 7, 5, 2];
            assert_eq!(store.recent_focused_untracked(), Some(7));
            store.command(PlayBarCommand::MoveRecent(5));
            assert_eq!(
                store.recent_focused_untracked(),
                Some(2),
                "stops at the end"
            );
            store.command(PlayBarCommand::PlayRecent);
            assert_eq!(played.get(), Some(2));
            // Up to the controls and back: the same channel.
            store.command(PlayBarCommand::FocusControl(Control::PlayPause));
            assert_eq!(store.recent_focused_untracked(), None);
            store.command(PlayBarCommand::EnterRecent);
            assert_eq!(store.recent_focused_untracked(), Some(2));
            // Hidden and shown again: the channel watched last.
            store.hide();
            store.command(PlayBarCommand::Remote);
            store.command(PlayBarCommand::EnterRecent);
            assert_eq!(store.recent_focused_untracked(), Some(7));
            // No row, no way in: focus stays where it was.
            *row.borrow_mut() = vec![0];
            store.command(PlayBarCommand::FocusControl(Control::PlayPause));
            store.command(PlayBarCommand::EnterRecent);
            assert_eq!(store.focus(), Some(Control::PlayPause));
        });
        owner.dispose();
    }

    /// The row is for live channels on a screen with room for it: not a
    /// replay, a recording, a movie or an episode, nor a phone on its side.
    #[test]
    fn the_recent_row_is_for_live_channels_on_a_tall_enough_screen() {
        let rt = Runtime::default();
        let _entered = rt.enter();
        let row = |hooks: PlayBarHooks, height: f32| {
            let (owner, entries) = create_root(|| {
                crate::kit::viewport::provide(nsh_core::Size::new(
                    nsh_core::prelude::px(800.0),
                    nsh_core::prelude::px(height),
                ));
                let store = PlayBarStore::new(
                    FakePlayBarPort {
                        state: Rc::new(FakePlayBarState::default()),
                    },
                    PlayBarHooks {
                        recent_channels: Rc::new(|| vec![4, 0, 6]),
                        ..hooks
                    },
                );
                store.recent_entries()
            });
            owner.dispose();
            entries
                .into_iter()
                .map(|(channel, _)| channel)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            row(hooks(), 540.0),
            [4, 6],
            "the playing channel is left out"
        );
        assert_eq!(
            row(
                PlayBarHooks {
                    pending_channel: Rc::new(|| Some(4)),
                    ..hooks()
                },
                540.0
            ),
            [0, 6],
            "a zap about to tune: the channel it leaves comes first"
        );
        assert!(row(hooks(), 360.0).is_empty(), "a phone on its side");
        for not_live in [
            PlayBarHooks {
                playback_kind: Rc::new(|| Playback::CatchUp {
                    start: 0,
                    offset: 0,
                }),
                ..hooks()
            },
            PlayBarHooks {
                on_demand_active: Rc::new(|| true),
                ..hooks()
            },
            PlayBarHooks {
                playing_channel: Rc::new(|| None),
                ..hooks()
            },
        ] {
            assert!(row(not_live, 540.0).is_empty());
        }
    }
}
