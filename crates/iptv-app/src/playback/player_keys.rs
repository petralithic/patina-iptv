//! The remote over full-screen video, after the keymap (`iptv_nav`):
//!
//! | Key | Tap | Hold |
//! | --- | --- | --- |
//! | OK on TV | play bar | play bar |
//! | Menu | control strip (again: hide) | – |
//! | Up / Down | channel up / down (`remote.player_up_down`: the channel list) | repeats |
//! | Left | channel list over the video | channel list beside it |
//! | Right | most recent channel | History |
//! | Back | hide the panels, then the guide | stop playback |
//!
//! Over the card and the strip Left/Right move the focus, OK presses it and
//! Up/Down still zap. In a replay the `catchup.seek_keys` seek instead
//! (held: faster, `seek.rs`), the card showing its seek bar.

use std::{rc::Rc, sync::Arc};

use iptv_core::guide::Schedule;
use iptv_presentation::capabilities::Availability;
use iptv_settings::{Settings, keys};

use iptv_nav::{Action, Context, Press, RemoteKey, seek_arrows, seek_key, up_down_key};
use iptv_presentation::channel_list::ListMode;
use iptv_presentation::panels::{Control, Pick, QuickAction};
use iptv_presentation::zap::{ZapOrigin, zap_from_list};
use nsh_core::prelude::Owner;

use crate::stores::cast::CastStore;
use crate::stores::channels_list::ChannelsListStore;
use crate::stores::chooser::ChooserStore;
use crate::stores::chrome::{ChromeCommand, ChromeStore};
use crate::stores::guide::GuideStore;
use crate::stores::panels::{PanelCommand, PanelsStore};
use crate::stores::player::{PlayerCommand, PlayerStore};
use crate::stores::recordings::RecordingsStore;
use crate::stores::search::SearchStore;
use crate::{Playback, ViewMode};

use super::browse_playback::BrowseController;
use super::picker::Picker;
use super::player::Player;
use super::seek::SeekController;

/// The ordered runtime operations performed when a viewer stops Main.
pub(crate) trait PendingCastIntents {
    fn next_intent(&self);
    fn cancel_resolution(&self);
    fn cancel_native(&self);
}

type StopForHandoff = dyn Fn(&iptv_core::parental::Target);

pub(crate) struct TransportHooks {
    pub(crate) input_context: Rc<dyn Fn() -> Context>,
    pub(crate) set_paused: Rc<dyn Fn(bool)>,
    pub(crate) toggle_pause: Rc<dyn Fn()>,
    pub(crate) stop_surface: Rc<dyn Fn(usize)>,
    pub(crate) cast_intents: fn() -> Box<dyn PendingCastIntents>,
    pub(crate) external_stop: Rc<dyn Fn()>,
    pub(crate) close_multiview: Rc<dyn Fn()>,
    pub(crate) stop: Rc<dyn Fn()>,
    pub(crate) stop_for_handoff: Rc<StopForHandoff>,
}

#[derive(Clone)]
pub(crate) struct TransportController {
    pub(crate) lifetime: Owner,
    pub(crate) player: PlayerStore,
    pub(crate) chrome: Option<ChromeStore>,
    pub(crate) cast: Option<CastStore>,
    pub(crate) hooks: Rc<TransportHooks>,
}

impl TransportController {
    /// Native Play and Pause are idempotent except for an explicit override.
    pub(crate) fn play_pause(&self, key: RemoteKey, press: Press) {
        if crate::wiring::navigation::media_toggle_override(
            (self.hooks.input_context)(),
            key,
            press,
        ) {
            (self.hooks.toggle_pause)();
            return;
        }
        match key {
            RemoteKey::Play => (self.hooks.set_paused)(false),
            RemoteKey::Pause => (self.hooks.set_paused)(true),
            _ => (self.hooks.toggle_pause)(),
        }
    }

    /// Stop only the originating secondary, or retire Main and its tiles.
    pub(crate) fn stop_playback(&self) {
        if !self.lifetime.is_live() {
            return;
        }
        let surface = self.player.surface();
        if surface != 0 {
            (self.hooks.stop_surface)(surface);
            return;
        }
        let cast_intents = (self.hooks.cast_intents)();
        cast_intents.next_intent();
        cast_intents.cancel_resolution();
        cast_intents.cancel_native();
        if !self.lifetime.is_live() {
            return;
        }
        if let Some(cast) = self.cast
            && nsh_core::prelude::untracked(|| cast.is_remote())
        {
            cast.stop();
            return;
        }
        (self.hooks.external_stop)();
        if self.lifetime.is_live() {
            self.player.command(PlayerCommand::ViewerActed);
            log::info!("iptv player: stopped by the viewer");
            self.stopped();
        }
    }

    /// An episode ending away from its player also returns to the guide.
    pub(crate) fn stopped(&self) {
        self.stop_to_guide(|| (self.hooks.stop)());
    }

    pub(crate) fn stopped_for_external(&self, target: &iptv_core::parental::Target) {
        self.stop_to_guide(|| (self.hooks.stop_for_handoff)(target));
    }

    fn stop_to_guide(&self, stop: impl FnOnce()) {
        if !self.lifetime.is_live() {
            return;
        }
        (self.hooks.close_multiview)();
        if !self.lifetime.is_live() {
            return;
        }
        self.player.command(PlayerCommand::SetPlaying(None));
        if !self.lifetime.is_live() {
            return;
        }
        stop();
        if self.lifetime.is_live()
            && let Some(chrome) = self.chrome
        {
            chrome.apply(ChromeCommand::ApplyMode(
                crate::kit::mode::Action::ReturnToBrowse,
            ));
        }
    }
}

pub(crate) struct KeyHooks {
    pub(crate) choice: fn(iptv_settings::keys::EnumKey) -> &'static str,
    pub(crate) settings: fn() -> Arc<Settings>,
    pub(crate) failed: Rc<dyn Fn() -> bool>,
    pub(crate) retry: Rc<dyn Fn()>,
    pub(crate) play_bar_remote: Rc<dyn Fn()>,
    pub(crate) previous_channel: Rc<dyn Fn()>,
    pub(crate) go_live: Rc<dyn Fn()>,
    pub(crate) guide_focused_channel: Rc<dyn Fn() -> Option<usize>>,
    pub(crate) channel_of: fn(&str) -> Option<usize>,
    pub(crate) schedule: fn() -> Rc<dyn Schedule>,
    pub(crate) show_channel: Rc<dyn Fn(usize)>,
    pub(crate) panel_enabled: Rc<dyn Fn(Control) -> bool>,
    pub(crate) multiview_availability: Rc<dyn Fn() -> Availability>,
    pub(crate) multiview_open: Rc<dyn Fn()>,
    pub(crate) pip_enter: Rc<dyn Fn()>,
    pub(crate) toggle_favorite: Rc<dyn Fn(usize)>,
}

#[derive(Clone)]
pub(crate) struct KeyController {
    pub(crate) player: PlayerStore,
    pub(crate) native: Player,
    pub(crate) chrome: ChromeStore,
    pub(crate) panels: PanelsStore,
    pub(crate) channels: ChannelsListStore,
    pub(crate) guide: GuideStore,
    pub(crate) chooser: ChooserStore,
    pub(crate) recordings: Option<RecordingsStore>,
    pub(crate) search: SearchStore,
    pub(crate) picker: Picker,
    pub(crate) transport: TransportController,
    pub(crate) seek: SeekController,
    pub(crate) browse: BrowseController,
    pub(crate) hooks: Rc<KeyHooks>,
}

impl KeyController {
    fn record_current(&self) {
        if let Some(recordings) = self.recordings {
            recordings.current();
        }
    }

    /// The player's action for `key` after the settings that change it: the
    /// seek keys in a replay, and Up/Down's choice.
    pub(crate) fn remap(
        &self,
        ctx: Context,
        key: RemoteKey,
        action: Option<Action>,
    ) -> Option<Action> {
        if !matches!(ctx, Context::Player | Context::Controls) {
            return action;
        }
        let replay = matches!(self.player.playback_untracked(), Playback::CatchUp { .. })
            || crate::playback::on_demand::active_for(self.native);
        let action = if replay && ctx == Context::Player {
            seek_key(self.seek_scheme(), key, action)
        } else {
            action
        };
        up_down_key((self.hooks.choice)(keys::PLAYER_UP_DOWN), key, action)
    }

    /// Whether `key` seeks now (in a replay, under the panels' Player context):
    /// it then has no long press, so holding it repeats the step.
    pub(crate) fn seeks(&self, ctx: Context, key: RemoteKey) -> bool {
        let replay = matches!(self.player.playback_untracked(), Playback::CatchUp { .. })
            || crate::playback::on_demand::active_for(self.native);
        replay && ctx == Context::Player && seek_arrows(self.seek_scheme()).contains(&key)
    }

    fn seek_scheme(&self) -> &'static str {
        (self.hooks.choice)(keys::SEEK_KEYS)
    }

    /// Seeking in a replay: whether OK plays and pauses (the arrows seek, as
    /// in a media player) instead of showing the card.
    fn ok_pauses(&self) -> bool {
        let replay = matches!(self.player.playback_untracked(), Playback::CatchUp { .. })
            || crate::playback::on_demand::active_for(self.native);
        replay && !seek_arrows(self.seek_scheme()).is_empty()
    }

    /// The player's own actions (full screen and its panels); false for any
    /// other. `repeat`: the key's auto-repeat.
    pub(crate) fn apply(&self, key: RemoteKey, press: Press, action: Action, repeat: bool) -> bool {
        let fullscreen = self.chrome.mode() == ViewMode::Fullscreen;
        let buttons = fullscreen && self.panels.captures_input();
        let seek = |step| {
            self.seek.key(step, repeat);
        };
        match action {
            Action::Record => self.record_current(),
            Action::MoveLeft if buttons => self.panels.command(PanelCommand::MoveFocus(-1)),
            Action::MoveRight if buttons => self.panels.command(PanelCommand::MoveFocus(1)),
            Action::MoveUp | Action::MoveDown if buttons => {}
            Action::Select if buttons => match self.panels.select() {
                Pick::Quick(action) => self.press_quick(action),
                Pick::Control(control) => self.press_control(control),
                Pick::Hidden | Pick::Nothing => {}
            },
            // The legacy cards remain available through a custom binding.
            Action::ShowPanels if (self.hooks.failed)() => (self.hooks.retry)(),
            Action::ShowPanels if self.seek.pending() => {
                self.seek.commit_now();
            }
            Action::ShowPanels if self.ok_pauses() => {
                (self.transport.hooks.toggle_pause)();
                if self.transport.lifetime.is_live() {
                    self.panels.command(PanelCommand::ShowInfo);
                }
            }
            Action::ShowPanels => self.panels.command(PanelCommand::ShowCard),
            Action::ShowControls if !fullscreen => return false,
            Action::ShowControls if nsh_core::prelude::idiom() == nsh_core::platform::Idiom::Tv => {
                if key == RemoteKey::Ok && (self.hooks.failed)() {
                    (self.hooks.retry)();
                } else if key == RemoteKey::Ok && self.seek.pending() {
                    self.seek.commit_now();
                } else {
                    (self.hooks.play_bar_remote)();
                }
            }
            Action::ShowControls if key == RemoteKey::Menu => {
                self.panels.command(PanelCommand::ToggleControls)
            }
            Action::ShowControls => self.panels.command(PanelCommand::ShowControls),
            Action::ShowInfo if fullscreen => self.panels.command(PanelCommand::ShowInfo),
            Action::ShowHistory => self.chooser.open(iptv_presentation::chooser::Kind::History),
            Action::PlayPause => self.transport.play_pause(key, press),
            // Catch-up seeking (`seek.rs`); nothing to seek in a live stream.
            Action::SeekBack => seek(-super::seek::steps_of(&(self.hooks.settings)()).rewind),
            Action::SeekForward => seek(super::seek::steps_of(&(self.hooks.settings)()).forward),
            Action::TimeBarBack => seek(-super::seek::steps_of(&(self.hooks.settings)()).timebar),
            Action::TimeBarForward => seek(super::seek::steps_of(&(self.hooks.settings)()).timebar),
            Action::ChannelUp => self.zap(-1),
            Action::ChannelDown => self.zap(1),
            Action::PreviousChannel => (self.hooks.previous_channel)(),
            Action::ShowChannels => self.channels.open(ListMode::Overlay),
            Action::ShowChannelsPreview => self.channels.open(ListMode::Preview),
            Action::Stop => self.transport.stop_playback(),
            Action::GoLive => (self.hooks.go_live)(),
            _ => return false,
        }
        true
    }

    /// Channel up/down: switches playback and keeps the focus on it. Wraps
    /// within the list on screen (from the playing channel's row, else the
    /// focused one); a channel the list does not have zaps within its group.
    pub(crate) fn zap(&self, step: isize) {
        let Some(to) = self.zap_target(step) else {
            return;
        };
        // Hands playback to the viewer once the channel plays (`Ui::play`).
        self.browse.zap(to);
    }

    /// The channel [`Self::zap`] by `step` goes to, if any: also what a swipe over
    /// the video shows before it is released (`touch_zap.rs`).
    pub(crate) fn zap_target(&self, step: isize) -> Option<usize> {
        let list = self.guide.list_rc();
        let playing = if self.chrome.mode_untracked() != ViewMode::Fullscreen {
            (self.hooks.guide_focused_channel)()
        } else {
            self.player
                .pending_zap_untracked()
                .and_then(|t| (self.hooks.channel_of)(&t.key))
                .or(self.player.playing())
        };
        let from = ZapOrigin::from_channel(
            playing,
            |channel| list.row_of(channel),
            || self.guide.focus_channel(),
        );
        let catalog = (self.hooks.schedule)();
        zap_from_list(&*catalog, &list, from, step, |channel| {
            catalog.channel_block(channel) == iptv_core::organization::Block::None
        })
    }

    /// OK (or a tap) on an action card under the info card.
    pub(crate) fn press_quick(&self, action: QuickAction) {
        self.panels.command(PanelCommand::Touch);
        if !self.transport.lifetime.is_live() {
            return;
        }
        match action {
            QuickAction::Guide => {
                if let Some(ch) = self.player.playing() {
                    (self.hooks.show_channel)(ch);
                }
                if self.transport.lifetime.is_live() {
                    self.chrome.apply(ChromeCommand::ApplyMode(
                        crate::kit::mode::Action::ReturnToBrowse,
                    ));
                }
            }
            QuickAction::History => self.chooser.open(iptv_presentation::chooser::Kind::History),
            QuickAction::Channels => self.channels.open(ListMode::Overlay),
            QuickAction::Favorite => self.press_control(Control::Favorite),
            QuickAction::Multiview => self.press_control(Control::Multiview),
            QuickAction::Controls => self.panels.command(PanelCommand::ShowControls),
        }
    }

    /// OK (or a tap) on a control-strip button.
    pub(crate) fn press_control(&self, control: Control) {
        self.panels.command(PanelCommand::Touch);
        if !self.transport.lifetime.is_live() {
            return;
        }
        if !(self.hooks.panel_enabled)(control) {
            log::info!("iptv control {control:?} not available");
            // Multiview drawn disabled says why (a TV at the account's limit).
            if control == Control::Multiview
                && let Some(reason) =
                    nsh_core::prelude::untracked(|| (self.hooks.multiview_availability)()).reason()
            {
                crate::kit::toast::notify(crate::wiring::capabilities::reason(reason));
            }
            return;
        }
        match control {
            Control::Recordings => {
                if let Some(recordings) = self.recordings {
                    recordings.open();
                }
            }
            Control::Record => self.record_current(),
            Control::Search => self.search.open(),
            Control::Multiview => (self.hooks.multiview_open)(),
            Control::ChannelList => self.channels.open(ListMode::Overlay),
            Control::Scaling
            | Control::SleepTimer
            | Control::VideoTracks
            | Control::AudioTracks
            | Control::Captions
            | Control::AudioOffset => {
                self.picker.open_panel(control);
            }
            Control::PictureInPicture => (self.hooks.pip_enter)(),
            Control::Favorite => {
                if let Some(ch) = self.player.playing() {
                    (self.hooks.toggle_favorite)(ch);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[nsh_core::prelude::component]
    fn StopOrderHarness() -> impl nsh_core::prelude::IntoElement {
        use std::{cell::RefCell, rc::Rc};

        use iptv_core::playback::PlaySource;
        use nsh_core::prelude::*;

        use crate::stores::chrome::ChromeCommand;
        use crate::stores::player::PlayerCommand;
        use crate::stores::shared::SharedStore;
        use crate::stores::window::FixtureStores;
        use crate::wiring::runtime_owner::{new_runtime, with_runtime};

        let directory = tempfile::tempdir().unwrap();
        let runtime = Rc::new(new_runtime(directory.path().to_owned()));
        cleanup(move || drop(directory));
        let intent = runtime.cast_intent();
        let observed = Rc::new(RefCell::new(Vec::new()));
        let trace = Rc::clone(&observed);
        let observe_runtime = Rc::clone(&runtime);
        let owner = Owner::current();
        let (player, native) = crate::root::player::build_player_store();
        let shared = SharedStore::new();
        let chrome = crate::root::chrome::build_chrome_store(owner, shared.settings_facts());
        FixtureStores::default()
            .with(player)
            .with(shared)
            .with(chrome)
            .provide();
        player.command(PlayerCommand::SetPlaying(Some(3)));
        native
            .main()
            .source
            .set(Some(PlaySource::new("https://example.test/play.ts")));
        with_runtime(runtime.clone(), || {
            chrome.apply(ChromeCommand::ApplyMode(
                crate::kit::mode::Action::EnterFullscreen,
            ));
        });
        effect(move || {
            trace.borrow_mut().push((
                player.playing(),
                native.main().source.with(Option::is_some),
                chrome.mode(),
                observe_runtime.cast_intent(),
            ));
        });
        let verified = signal(false);
        view()
            .child(
                view()
                    .label("Stop")
                    .w(px(120.))
                    .h(px(40.))
                    .on_press(move || {
                        with_runtime(runtime.clone(), || {
                            crate::root::player::transport_controller(owner)
                                .unwrap()
                                .stop_playback()
                        });
                    }),
            )
            .child(
                view()
                    .label("Check stop order")
                    .w(px(180.))
                    .h(px(40.))
                    .on_press(move || {
                        assert_eq!(
                            *observed.borrow(),
                            [
                                (Some(3), true, ViewMode::Fullscreen, intent),
                                (None, true, ViewMode::Fullscreen, intent + 1),
                                (None, false, ViewMode::Fullscreen, intent + 1),
                                (None, false, ViewMode::Guide, intent + 1),
                            ]
                        );
                        verified.set(true);
                    }),
            )
            .child(text(move || {
                if verified.get() {
                    "Stop order verified"
                } else {
                    "Ready"
                }
            }))
    }

    #[test]
    fn stopping_main_clears_playing_then_source_then_returns_to_the_guide() {
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_core::element::Root::of::<StopOrderHarness>(),
        ))
        .unwrap();
        app.wait_for("text:Ready").unwrap();
        app.press("label:Stop").unwrap();
        app.press("label:Check stop order").unwrap();
        app.wait_for("text:Stop order verified").unwrap();
    }

    #[test]
    fn seek_keys_choose_the_time_bar_keys() {
        // The player's Left/Right: the channel list and the most recent channel.
        let (list, recent) = (Some(Action::ShowChannels), Some(Action::PreviousChannel));
        let (up, down) = (Some(Action::ChannelUp), Some(Action::ChannelDown));
        let back = Some(Action::TimeBarBack);
        let forward = Some(Action::TimeBarForward);
        // Left/Right (default): instead of those; Up/Down still zap.
        assert_eq!(seek_key("left_right", RemoteKey::Left, list), back);
        assert_eq!(seek_key("left_right", RemoteKey::Right, recent), forward);
        assert_eq!(seek_key("left_right", RemoteKey::Up, up), up);
        // Down/Up: instead of zapping; Left/Right keep their meaning.
        assert_eq!(seek_key("down_up", RemoteKey::Down, down), back);
        assert_eq!(seek_key("down_up", RemoteKey::Up, up), forward);
        assert_eq!(seek_key("down_up", RemoteKey::Left, list), list);
        // Page keys zap whatever the choice.
        assert_eq!(seek_key("down_up", RemoteKey::PageUp, up), up);
        // Transport keys only: the arrows keep their meaning.
        for (key, action) in [
            (RemoteKey::Left, list),
            (RemoteKey::Right, recent),
            (RemoteKey::Up, up),
            (RemoteKey::Down, down),
        ] {
            assert_eq!(seek_key("transport", key, action), action);
        }
    }

    #[test]
    fn a_held_seek_arrow_seeks_instead_of_its_long_press() {
        // Long Left (the list beside the video) and Long Right (History)
        // give way to the seek in a replay: the arrows are the seek keys.
        let preview = Some(Action::ShowChannelsPreview);
        let history = Some(Action::ShowHistory);
        assert_eq!(
            seek_key("left_right", RemoteKey::Left, preview),
            Some(Action::TimeBarBack)
        );
        assert_eq!(
            seek_key("left_right", RemoteKey::Right, history),
            Some(Action::TimeBarForward)
        );
        assert_eq!(
            seek_arrows("left_right"),
            [RemoteKey::Left, RemoteKey::Right]
        );
        assert_eq!(seek_arrows("down_up"), [RemoteKey::Down, RemoteKey::Up]);
        assert!(seek_arrows("transport").is_empty());
    }

    #[test]
    fn up_down_switch_channels_or_open_the_channel_list() {
        let (up, down) = (Some(Action::ChannelUp), Some(Action::ChannelDown));
        let list = Some(Action::ShowChannels);
        assert_eq!(up_down_key("switch_channels", RemoteKey::Up, up), up);
        assert_eq!(up_down_key("switch_channels", RemoteKey::Down, down), down);
        assert_eq!(up_down_key("channel_list", RemoteKey::Up, up), list);
        assert_eq!(up_down_key("channel_list", RemoteKey::Down, down), list);
        // Channel+/− and the page keys zap whatever the choice.
        assert_eq!(up_down_key("channel_list", RemoteKey::ChannelUp, up), up);
        assert_eq!(up_down_key("channel_list", RemoteKey::PageDown, down), down);
        // A seek (Down/Up in a replay) stays a seek.
        let seek = Some(Action::TimeBarBack);
        assert_eq!(up_down_key("channel_list", RemoteKey::Down, seek), seek);
    }
}
