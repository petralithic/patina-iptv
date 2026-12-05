//! Adapter for the core's cancelable live-preview policy.
use crate::{Playback, ViewMode};
use iptv_core::capabilities::{FormFactor, Host};
use iptv_core::guide::{Airing, Schedule};
use iptv_nav::Context;
use iptv_presentation::browse_playback::{Effect, Policy, Surface, Target};
use iptv_presentation::channel_list::ListPane;
use iptv_presentation::lists::ListView;
use iptv_settings::{Settings, keys};
use nsh_core::prelude::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::stores::channels_list::ChannelsListStore;
use crate::stores::chrome::{ChromeCommand, ChromeStore};
use crate::stores::guide::{GuideCommand, GuideStore};
use crate::stores::player::{PlayerCommand, PlayerStore};
use crate::stores::shared::SharedStore;

/// Handhelds need connected keys before guide autoplay and its delay
/// apply. Desktops and TVs keep them regardless of the input report.
pub(crate) fn autoplay_supported(host: Host) -> bool {
    !crate::wiring::device::handheld(host.form_factor)
        || crate::kit::input::keys_for(host).is_some()
}

/// Whether choosing a channel in the guide over the video or in the
/// channel list keeps it open (`guide.after_choosing`) on a device of
/// `form_factor`. A phone or a tablet always goes full screen. The guide's
/// preview layout does not ask: there the first choice tunes the preview,
/// and choosing the playing channel goes full screen (`browse_playback`).
fn stays_after_choosing(s: &Settings, form_factor: FormFactor) -> bool {
    !crate::wiring::device::handheld(form_factor)
        && s.choice(keys::GUIDE_AFTER_CHOOSING, &iptv_settings::Target::Global) == "stay"
}

/// `guide.fullscreen_timeout` on a device of `form_factor`, in ms: a
/// TV's only; elsewhere 0 (never).
fn fullscreen_timeout_ms(s: &Settings, form_factor: FormFactor) -> u64 {
    if form_factor == FormFactor::Tv {
        u64::try_from(s.duration_ms(keys::FULLSCREEN_TIMEOUT, &iptv_settings::Target::Global))
            .unwrap_or(0)
    } else {
        0
    }
}

/// Sources of browse policy and the separate cross-owner tune workflows.
#[derive(Clone)]
pub(crate) struct BrowseHooks {
    pub(crate) input_context: Rc<dyn Fn() -> Context>,
    pub(crate) multiview_picking: Rc<dyn Fn() -> bool>,
    pub(crate) list_view: Rc<dyn Fn() -> ListView>,
    pub(crate) focused_channel: Rc<dyn Fn() -> Option<usize>>,
    pub(crate) schedule: fn() -> Rc<dyn Schedule>,
    pub(crate) settings: fn() -> Arc<Settings>,
    pub(crate) channel_of: Rc<dyn Fn(&str) -> Option<usize>>,
    pub(crate) allow_guide_channel: Rc<dyn Fn(usize) -> bool>,
    pub(crate) maybe_open_external: Rc<dyn Fn(usize) -> bool>,
    pub(crate) play: Rc<dyn Fn(usize, Playback)>,
    pub(crate) show_channel: Rc<dyn Fn(usize)>,
    pub(crate) info_on_switch: fn() -> bool,
    pub(crate) play_bar_shows: Rc<dyn Fn() -> bool>,
    pub(crate) show_playing: Rc<dyn Fn()>,
}

#[derive(Clone)]
pub(crate) struct BrowseController {
    owner: Owner,
    guide: GuideStore,
    chrome: ChromeStore,
    channels: ChannelsListStore,
    player: PlayerStore,
    shared: SharedStore,
    hooks: Rc<BrowseHooks>,
}

impl BrowseController {
    pub(crate) fn new(
        owner: Owner,
        guide: GuideStore,
        chrome: ChromeStore,
        channels: ChannelsListStore,
        player: PlayerStore,
        shared: SharedStore,
        hooks: BrowseHooks,
    ) -> Self {
        Self {
            owner,
            guide,
            chrome,
            channels,
            player,
            shared,
            hooks: Rc::new(hooks),
        }
    }

    fn current(&self) -> Option<Target> {
        self.shared.guide_data();
        let context = (self.hooks.input_context)();
        if let Some(target) = self.player.pending_zap()
            && matches!(
                context,
                Context::Player | Context::Controls | Context::ChannelList
            )
            && target.source == self.shared.library_shown().map(|s| s.0)
        {
            return Some(target);
        }
        let (ch, surface) = match context {
            Context::ChannelList if !(self.hooks.multiview_picking)() => {
                let c = self.channels.state()?;
                if c.pane != ListPane::Channels {
                    return None;
                }
                (self.guide.list_channel(c.row)?, Surface::List)
            }
            Context::Guide
                if self.chrome.mode() != ViewMode::Fullscreen
                    && self.guide.focus_pane() == iptv_presentation::guide::Pane::Guide =>
            {
                let v = (self.hooks.list_view)();
                let focus = self.guide.focus();
                let live = focus.program(&v).airing(focus.now) == Airing::Live;
                let ch = (self.hooks.focused_channel)()?;
                // A pan from the live program moves the focus along the row
                // without leaving the channel: a waiting choice stays, and
                // panning back starts no preview again.
                if !live {
                    let key = (self.hooks.schedule)().channel_key(ch)?;
                    let held = self
                        .guide
                        .pan_anchor()
                        .as_ref()
                        .is_some_and(|a| a.holds(&key, &focus));
                    if !held {
                        return None;
                    }
                }
                (
                    ch,
                    if self.chrome.mode() == ViewMode::Overlay {
                        Surface::Overlay
                    } else {
                        Surface::Guide
                    },
                )
            }
            _ => return None,
        };
        Some(Target {
            key: (self.hooks.schedule)().channel_key(ch)?,
            source: self.shared.library_shown().map(|s| s.0),
            surface,
        })
    }

    fn policy(&self, surface: Option<Surface>) -> Policy {
        self.shared.settings_version();
        let s = (self.hooks.settings)();
        let at = &iptv_settings::Target::Global;
        // The form factor only: a resized window changes nothing here.
        let host = crate::wiring::device::host();
        let form_factor = host.form_factor;
        Policy {
            // Off while its row is not offered (a phone or a tablet with no
            // keyboard or D-pad, #280), whatever is stored.
            autoplay: surface != Some(Surface::Player)
                && s.bool(keys::AUTOPLAY, at)
                && autoplay_supported(host),
            delay_ms: s.duration_ms(keys::SWITCH_DELAY, at).max(0) as u64,
            fullscreen_ms: if surface == Some(Surface::Player) {
                0
            } else {
                fullscreen_timeout_ms(&s, form_factor)
            },
            // The preview layout decides on every device (d77033af): the first
            // choice tunes the preview, choosing the playing channel again goes
            // full screen. The guide over the video and the channel list
            // follow `guide.after_choosing`.
            stay: match surface {
                Some(Surface::Guide | Surface::Player) => true,
                _ => stays_after_choosing(&s, form_factor),
            },
        }
    }
    /// Holds guide autoplay on the focused channel until the viewer moves to
    /// another one: the main window closed while recordings run (nothing may
    /// start playing in the hidden window, nor when it shows again), or a
    /// right-click or long press moved the focus to open a menu (`menu_view`).
    pub(crate) fn hold(&self) {
        let focused = untracked(|| self.current()).map(|t| t.key);
        self.guide.command(GuideCommand::HoldAutoplay(focused));
    }

    /// `policy`, with autoplay off while it is held on `target`; moving to
    /// another target releases the hold. Autoplay also waits for the stored
    /// library: the placeholder guide shown until the startup read returns
    /// has no streams, and tuning it would skip "Play the last channel on
    /// start" (#453).
    fn policy_for(&self, target: Option<&Target>) -> Policy {
        let mut p = self.policy(target.map(|t| t.surface));
        if !self.shared.library_catalog_shown() {
            p.autoplay = false;
        }
        let key = target.map(|t| t.key.clone());
        match self.guide.autoplay_held() {
            Some(held) if held == key || key.is_none() => p.autoplay = false,
            Some(_) => untracked(|| self.guide.command(GuideCommand::ClearAutoplayHold)),
            None => {}
        }
        p
    }
    fn sync(&self) {
        let target = self.current();
        let p = self.policy_for(target.as_ref());
        let now = self.shared.now_ms();
        self.guide.command(GuideCommand::BrowseFocus {
            target,
            policy: p,
            now_ms: now,
            playing_live_key: None,
        });
    }
    /// A touch or mouse drag in the guide or a list crossed the drag
    /// threshold: a preview waiting to start is canceled; a tap's choice
    /// still plays (`BrowsePlayback::dragged`).
    pub(crate) fn dragged(&self) {
        self.guide.command(GuideCommand::BrowseDragged);
        self.activity();
    }
    pub(crate) fn activity(&self) {
        self.guide
            .command(GuideCommand::BrowseActivity(self.shared.now_ms()));
        self.arm();
    }
    pub(crate) fn select(&self) {
        // A choice hands playback to the viewer once it plays (`Ui::play`):
        // one a guard refuses changes nothing (`interruption.rs`).
        self.sync();
        self.guide
            .command(GuideCommand::BrowseSelect(self.shared.now_ms()));
        self.run();
    }
    fn run(&self) {
        // Revalidate at callback time, before using a queued identity.
        self.sync();
        let effect = self.guide.browse_tick(self.shared.now_ms());
        match effect {
            Some(Effect::Tune {
                target,
                fullscreen,
                chosen,
            }) => {
                if let Some(channel) = (self.hooks.channel_of)(&target.key)
                    && (self.hooks.allow_guide_channel)(channel)
                {
                    if chosen && (self.hooks.maybe_open_external)(channel) {
                        if self.owner.is_live() {
                            self.player.command(PlayerCommand::CancelPendingZap);
                        }
                        return;
                    }
                    // A touch's zap always shows its banner (#285). Read before
                    // `play(...)` because a secondary player window's admission
                    // path sends `CancelPendingZap`, which clears `touch_zapped`.
                    let touched =
                        target.surface == Surface::Player && self.player.touch_zapped_untracked();
                    if !self.playing_live(channel) {
                        let state = self.guide.browse_playback_untracked();
                        (self.hooks.play)(channel, Playback::Live);
                        if !self.owner.is_live() {
                            return;
                        }
                        self.guide.command(GuideCommand::SetBrowsePlayback(state));
                    }
                    if target.surface == Surface::Player {
                        self.player.command(PlayerCommand::CancelPendingZap);
                        (self.hooks.show_channel)(channel);
                        if !self.owner.is_live() {
                            return;
                        }
                        let list = self.guide.list_rc_untracked();
                        self.channels.follow(channel, &list);
                        if self.chrome.mode_untracked() == ViewMode::Fullscreen
                            && ((self.hooks.info_on_switch)()
                                || (touched && !untracked(|| (self.hooks.play_bar_shows)())))
                        {
                            (self.hooks.show_playing)();
                        }
                    } else if fullscreen {
                        self.full();
                    } else if self.playing_live(channel) {
                        self.guide.command(GuideCommand::BrowsePlaying {
                            key: target.key.clone(),
                            now_ms: self.shared.now_ms(),
                        });
                    }
                } else if target.surface == Surface::Player {
                    self.player.command(PlayerCommand::CancelPendingZap);
                }
            }
            Some(Effect::Fullscreen) => {
                if let Some(channel) = self.current().and_then(|t| (self.hooks.channel_of)(&t.key))
                    && self.playing_live(channel)
                    && (self.hooks.schedule)().channel_block(channel)
                        == iptv_core::organization::Block::None
                {
                    self.full();
                }
            }
            None => {}
        }
        if self.owner.is_live() {
            self.arm();
        }
    }
    fn playing_live(&self, channel: usize) -> bool {
        self.player.playing_untracked() == Some(channel)
            && self.player.playback_untracked() == Playback::Live
    }

    fn full(&self) {
        if self.channels.is_open() {
            self.channels.close();
        }
        self.chrome.apply(ChromeCommand::ApplyMode(
            crate::kit::mode::Action::EnterFullscreen,
        ));
        (self.hooks.show_playing)();
    }
    fn arm(&self) {
        if let Some(at) = self.guide.browse_deadline_untracked() {
            let browse = self.clone();
            self.owner.run(|| {
                drop(set_timeout(
                    Duration::from_millis(at.saturating_sub(self.shared.now_ms())),
                    move || {
                        // Input may have extended this deadline; old timers do nothing.
                        if browse.owner.is_live()
                            && browse
                                .guide
                                .browse_deadline_untracked()
                                .is_some_and(|at| browse.shared.now_ms() >= at)
                        {
                            browse.run();
                        }
                    },
                ));
            });
        }
    }
    pub(crate) fn bind(&self) {
        // A pan's anchor ends once the focus moves anywhere it does not hold
        // (keys, a tap, another list, a zap): coming back later is no pan.
        let browse = self.clone();
        effect(move || {
            let focus = browse.guide.focus();
            let _ = browse.guide.list_len();
            let channel = untracked(|| (browse.hooks.focused_channel)())
                .and_then(|ch| (browse.hooks.schedule)().channel_key(ch));
            let stale = browse
                .guide
                .pan_anchor_untracked()
                .is_some_and(|a| channel.as_deref().is_none_or(|c| !a.holds(c, &focus)));
            if stale {
                browse.guide.command(GuideCommand::SetPanAnchor(None));
            }
        });
        let browse = self.clone();
        effect(move || {
            let target = browse.current();
            let p = browse.policy_for(target.as_ref());
            let playing = browse
                .player
                .playing()
                .and_then(|c| (browse.hooks.schedule)().channel_key(c));
            let live = browse.player.playback() == Playback::Live;
            untracked(|| {
                browse.guide.command(GuideCommand::BrowseFocus {
                    target,
                    policy: p,
                    now_ms: browse.shared.now_ms(),
                    playing_live_key: live.then_some(playing).flatten(),
                });
                browse.arm();
            });
        });
    }

    /// The channel a full-screen zap waits to tune (`guide.switch_delay`):
    /// the banner and the play bar name it at once.
    pub(crate) fn pending_channel(&self) -> Option<usize> {
        if self.chrome.mode() != ViewMode::Fullscreen {
            return None;
        }
        self.player
            .pending_zap()
            .filter(|t| t.surface == Surface::Player)
            .and_then(|t| (self.hooks.channel_of)(&t.key))
    }

    /// Debounced full-screen/list zapping; repeated zaps start from the pending
    /// channel rather than reopening the currently playing one repeatedly.
    pub(crate) fn zap(&self, channel: usize) {
        self.zap_by(channel, false);
    }

    /// [`Self::zap`]; `touch`: a touch's zap (a swipe, a play bar button, a screen
    /// reader's action), whose banner shows when it tunes whatever
    /// `player.info_on_switch` says (`touch_zap.rs`).
    pub(crate) fn zap_by(&self, channel: usize, touch: bool) {
        if self.chrome.mode_untracked() != ViewMode::Fullscreen {
            (self.hooks.show_channel)(channel);
            if self.owner.is_live() {
                self.select();
            }
            return;
        }
        if let Some(key) = (self.hooks.schedule)().channel_key(channel) {
            let target = Target {
                key,
                source: self.shared.library_shown_untracked().map(|s| s.0),
                surface: Surface::Player,
            };
            self.player
                .command(PlayerCommand::SchedulePendingZap { target, touch });
            self.select();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_settings::Value;

    #[test]
    fn the_stay_choice_and_the_full_screen_timeout_follow_the_device() {
        let mut s = Settings::new();
        s.set("guide.after_choosing", Value::choice("stay"))
            .unwrap();
        s.set("guide.fullscreen_timeout", Value::secs(5)).unwrap();
        for (form, stays, timeout) in [
            (FormFactor::Phone, false, 0),
            (FormFactor::Tablet, false, 0),
            (FormFactor::Desktop, true, 0),
            (FormFactor::Tv, true, 5_000),
        ] {
            assert_eq!(stays_after_choosing(&s, form), stays, "{form:?}");
            assert_eq!(fullscreen_timeout_ms(&s, form), timeout, "{form:?}");
        }
        // The default goes full screen everywhere.
        let s = Settings::new();
        assert!(!stays_after_choosing(&s, FormFactor::Tv));
        assert!(!stays_after_choosing(&s, FormFactor::Desktop));
    }
}
