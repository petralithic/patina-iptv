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
    use nsh_core::element::batch;
    use nsh_core::element::{Runtime, create_root};
    use nsh_core::prelude::signal;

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
        let played = Rc::new(RefCell::new(Vec::new()));
        let plays = Rc::clone(&played);
        let (owner, (store, row, playing, pending)) = create_root(|| {
            crate::kit::viewport::provide(nsh_core::Size::new(
                nsh_core::prelude::px(960.0),
                nsh_core::prelude::px(540.0),
            ));
            // The runtime's list, newest first; channel 0 plays.
            let row = signal(vec![0_usize, 5, 9, 2]);
            let playing = signal(0_usize);
            let pending = signal(None::<usize>);
            let store = PlayBarStore::new(
                FakePlayBarPort {
                    state: Rc::clone(&state),
                },
                PlayBarHooks {
                    recent_channels: Rc::new(move || row.get()),
                    playing_channel: Rc::new(move || Some(playing.get())),
                    pending_channel: Rc::new(move || pending.get()),
                    play_recent: Rc::new(move |channel| plays.borrow_mut().push(channel)),
                    ..hooks()
                },
            );
            store.bind_recent();
            (store, row, playing, pending)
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
            // A zap waiting to tune to 9 changes nothing in the row: the
            // key that cancels it must find 9 where the focus shows it.
        });
        // Effects run once the change is done, outside the owner's run.
        pending.set(Some(9));
        owner.run(|| assert_eq!(store.recent_focused_untracked(), Some(9)));
        pending.set(None);
        // 9 started playing (another window played 7 meanwhile): it left
        // the row, and focus takes its first channel, where it shows, the
        // one just left.
        batch(|| {
            playing.set(9);
            row.set(vec![9, 7, 0, 5, 2]);
        });
        owner.run(|| {
            assert_eq!(store.recent_focused_untracked(), Some(7));
            assert_eq!(
                store.recent_index(&store.recent_keys()),
                Some(0),
                "highlighted where OK acts"
            );
            store.command(PlayBarCommand::PlayRecent);
            assert_eq!(*played.borrow(), [7]);
        });
        batch(|| {
            playing.set(0);
            row.set(vec![0, 7, 5, 2]);
        });
        owner.run(|| {
            assert_eq!(store.recent_focused_untracked(), Some(7));
            store.command(PlayBarCommand::MoveRecent(5));
            assert_eq!(
                store.recent_focused_untracked(),
                Some(2),
                "stops at the end"
            );
            store.command(PlayBarCommand::PlayRecent);
            assert_eq!(*played.borrow(), [7, 2]);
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
        });
        // No row, no way in: focus stays where it was.
        row.set(vec![0]);
        owner.run(|| {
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
            [4, 6],
            "a zap waiting to tune changes nothing"
        );
        assert_eq!(
            row(
                PlayBarHooks {
                    catalog: Rc::new(|| Rc::new(BlocksFour) as Rc<dyn iptv_core::guide::Schedule>),
                    ..hooks()
                },
                540.0
            ),
            [6],
            "blocked channels are left out, as zapping skips them"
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

    /// The synthetic guide with channel 4 blocked.
    struct BlocksFour;

    impl iptv_core::guide::Schedule for BlocksFour {
        fn channel_count(&self) -> usize {
            SyntheticSchedule.channel_count()
        }
        fn group_count(&self) -> usize {
            SyntheticSchedule.group_count()
        }
        fn group_start(&self, group: usize) -> usize {
            SyntheticSchedule.group_start(group)
        }
        fn program_at(&self, channel: usize, minute: i32) -> iptv_core::guide::Program {
            SyntheticSchedule.program_at(channel, minute)
        }
        fn programs_between(
            &self,
            channel: usize,
            from: i32,
            minutes: i32,
        ) -> Vec<iptv_core::guide::Program> {
            SyntheticSchedule.programs_between(channel, from, minutes)
        }
        fn catchup_days(&self, channel: usize) -> u8 {
            SyntheticSchedule.catchup_days(channel)
        }
        fn channel_name(&self, channel: usize) -> String {
            SyntheticSchedule.channel_name(channel)
        }
        fn group_label(&self, group: usize) -> iptv_core::guide::GroupName {
            SyntheticSchedule.group_label(group)
        }
        fn listing(
            &self,
            channel: usize,
            program: iptv_core::guide::Program,
        ) -> Option<iptv_core::guide::Listing> {
            SyntheticSchedule.listing(channel, program)
        }
        fn channel_key(&self, channel: usize) -> Option<String> {
            SyntheticSchedule.channel_key(channel)
        }
        fn channel_block(&self, channel: usize) -> iptv_core::organization::Block {
            if channel == 4 {
                iptv_core::organization::Block::Channel
            } else {
                iptv_core::organization::Block::None
            }
        }
    }
}
