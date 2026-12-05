//! Seeking while a program plays from the archive (catch-up).
//!
//! Archive addresses are time-based, so a seek opens the archive again from
//! the new time (`Playback::CatchUp::offset`); that works the same for every
//! provider and container. Presses add up to one target, shown on the info
//! card, and the archive reopens once the keys pause.
//!
//! Steps are the `catchup.*_step` settings (by default fast-forward 30 s,
//! rewind 10 s, one time-bar step 5 min); `catchup.seek_keys` chooses
//! which keys step along the time bar (`player_keys.rs`). A held key steps
//! a few times a second, faster the longer it is held
//! (`iptv_presentation::seek_hold`); OK opens the archive at the target at once.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use iptv_core::guide::Schedule;
use iptv_presentation::seek_hold::SeekHold;
use iptv_settings::{Settings, Target, keys};
use nsh_core::prelude::*;

use crate::Playback;
use crate::stores::chrome::ChromeStore;
use crate::stores::panels::{PanelCommand, PanelsStore};
use crate::stores::player::{PlayerCommand, PlayerStore};
use crate::stores::shared::SharedStore;

use super::player::Player;

/// Seek steps in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps {
    pub forward: i32,
    pub rewind: i32,
    pub timebar: i32,
}

/// The steps chosen in `catchup.*_step`.
pub fn steps_of(s: &Settings) -> Steps {
    let secs = |key| i32::try_from(s.duration_ms(key, &Target::Global) / 1000).unwrap_or(i32::MAX);
    Steps {
        forward: secs(keys::FORWARD_STEP),
        rewind: secs(keys::REWIND_STEP),
        timebar: secs(keys::TIMEBAR_STEP),
    }
}

/// The current steps.
pub fn steps() -> Steps {
    steps_of(&crate::wiring::settings::get())
}
/// The archive reopens this long after the last seek key.
const COMMIT_AFTER: Duration = Duration::from_millis(900);
/// A seek stops this far before the archive's end (the program's end,
/// or now for a program still airing).
const END_MARGIN: i32 = 10;

thread_local! {
    /// The latest seek key; an older commit timer does nothing.
    static PRESSES: Cell<u64> = const { Cell::new(0) };
    /// The seek key being held.
    static HOLD: Cell<SeekHold> = Cell::new(SeekHold::default());
}

/// A seek is being chosen (the archive has not reopened there yet).
pub(crate) fn pending(player: PlayerStore) -> bool {
    player.seek_target_untracked().is_some()
}

/// Retires the old archive's draft whenever playback changes or stops.
pub(crate) fn cancel(player: PlayerStore) {
    if pending(player) {
        PRESSES.with(|p| p.set(p.get().wrapping_add(1)));
        player.command(PlayerCommand::SetSeekTarget(None));
    }
}

/// Runtime and existing workflows used by the seek controller.
#[derive(Clone)]
pub(crate) struct SeekHooks {
    pub(crate) schedule: fn() -> Rc<dyn Schedule>,
    pub(crate) on_demand_step: Rc<dyn Fn(i32) -> bool>,
    pub(crate) on_demand_seek_to: Rc<dyn Fn(u64) -> bool>,
    pub(crate) captures: Rc<dyn Fn() -> bool>,
    pub(crate) play: Rc<dyn Fn(usize, Playback)>,
}

/// Controls one window's seek draft and timer.
#[derive(Clone)]
pub(crate) struct SeekController {
    owner: Owner,
    player: PlayerStore,
    native: Player,
    shared: SharedStore,
    chrome: ChromeStore,
    panels: PanelsStore,
    hooks: SeekHooks,
}

impl SeekController {
    pub(crate) fn new(
        owner: Owner,
        player: PlayerStore,
        native: Player,
        shared: SharedStore,
        chrome: ChromeStore,
        panels: PanelsStore,
        hooks: SeekHooks,
    ) -> Self {
        Self {
            owner,
            player,
            native,
            shared,
            chrome,
            panels,
            hooks,
        }
    }

    /// The archived program playing: its start and length in seconds and how
    /// far into it the archive can go now.
    fn program(&self) -> Option<(i32, i32, i32)> {
        let channel = self.player.playing_untracked()?;
        let Playback::CatchUp { start, offset } = self.player.playback_untracked() else {
            return None;
        };
        let schedule = (self.hooks.schedule)();
        let p = schedule.program_at(channel, start);
        let length = (p.end - p.start) * 60;
        let aired = crate::kit::clock::wall_unix() - iptv_core::guide::unix_of(&*schedule, p.start);
        let limit = length.min(i32::try_from(aired).unwrap_or(i32::MAX)) - END_MARGIN;
        Some((offset, length, limit.max(0)))
    }

    /// Seconds into the archived program: the seek being chosen, else where
    /// the stream is. `None` unless a program plays from the archive.
    pub(crate) fn elapsed(&self) -> Option<(i32, i32)> {
        if crate::playback::on_demand::active_for(self.native) {
            let t = self.native.main().timeline.get();
            return Some((
                i32::try_from(t.position_ms / 1000).unwrap_or(i32::MAX),
                i32::try_from(t.duration_ms.unwrap_or(0) / 1000).unwrap_or(i32::MAX),
            ));
        }
        let Playback::CatchUp { offset, start } = self.player.playback() else {
            return None;
        };
        let channel = self.player.playing()?;
        let p = (self.hooks.schedule)().program_at(channel, start);
        let length = (p.end - p.start) * 60;
        let at = self.player.seek_target().unwrap_or_else(|| {
            let played =
                i32::try_from(self.native.main().position_ms.get() / 1000).unwrap_or(i32::MAX);
            offset.saturating_add(played)
        });
        Some((at.clamp(0, length), length))
    }

    /// Moves the seek target by `delta` seconds; the archive reopens there
    /// once the keys pause. False when nothing plays from the archive.
    pub(crate) fn step(&self, delta: i32) -> bool {
        if crate::playback::on_demand::active_for(self.native) {
            let moved = (self.hooks.on_demand_step)(delta);
            if moved {
                self.show_info();
            }
            return moved;
        }
        let Some((offset, _, limit)) = self.program() else {
            return false;
        };
        let from = self.player.seek_target_untracked().unwrap_or_else(|| {
            let played = i32::try_from(self.native.main().position_ms.get_untracked() / 1000)
                .unwrap_or(i32::MAX);
            offset.saturating_add(played)
        });
        self.player.command(PlayerCommand::ViewerActed);
        self.player.command(PlayerCommand::SetSeekTarget(Some(
            (from + delta).clamp(0, limit),
        )));
        self.show_info();
        self.commit_later(COMMIT_AFTER);
        true
    }

    /// A seek key: one `step` (seconds, negative back), or a multiple of it
    /// while the key is held (`repeat`: an auto-repeat); some repeats take
    /// no step. False when nothing plays from the archive.
    pub(crate) fn key(&self, step: i32, repeat: bool) -> bool {
        let factor = HOLD.with(|h| {
            let mut hold = h.get();
            let factor = hold.step(step, repeat, self.shared.now_ms());
            h.set(hold);
            factor
        });
        match factor {
            Some(f) => self.step(step.saturating_mul(f)),
            None => {
                self.program().is_some() || crate::playback::on_demand::seekable_for(self.native)
            }
        }
    }

    /// OK while a seek is being chosen: the archive opens there now.
    pub(crate) fn commit_now(&self) {
        PRESSES.with(|p| p.set(p.get() + 1));
        self.commit();
    }

    pub(crate) fn pending(&self) -> bool {
        pending(self.player)
    }

    /// The program playing from the archive: its length in seconds and how
    /// far into it a seek may go now. `None` unless one plays.
    pub(crate) fn span(&self) -> Option<(i32, i32)> {
        if crate::playback::on_demand::active_for(self.native) {
            if !crate::playback::on_demand::seekable_for(self.native) {
                return None;
            }
            let (_, length) = self.elapsed()?;
            return (length > 0).then_some((length, length));
        }
        self.program().map(|(_, length, limit)| (length, limit))
    }

    /// A seek to `target` seconds into the archived program being chosen
    /// (the play bar's progress bar under a finger or the mouse, within
    /// [`Self::span`]'s limit): shown at once, opened once `commit` says so or the
    /// pointer pauses.
    pub(crate) fn to(&self, target: i32, commit_now: bool) {
        if crate::playback::on_demand::active_for(self.native) {
            (self.hooks.on_demand_seek_to)(target.max(0) as u64 * 1000);
            return;
        }
        self.player.command(PlayerCommand::ViewerActed);
        self.player
            .command(PlayerCommand::SetSeekTarget(Some(target.max(0))));
        self.commit_later(if commit_now {
            Duration::ZERO
        } else {
            COMMIT_AFTER
        });
    }

    /// Opens the archive at the target after `wait`, unless another seek came.
    fn commit_later(&self, wait: Duration) {
        let press = PRESSES.with(|p| {
            p.set(p.get() + 1);
            p.get()
        });
        let seek = self.clone();
        self.owner.run(|| {
            let _task = set_timeout(wait, move || {
                if seek.owner.is_live() && PRESSES.with(Cell::get) == press {
                    seek.commit();
                }
            });
        });
    }

    /// The info card shows where a remote's seek goes; a pointer's shows on
    /// the play bar.
    fn show_info(&self) {
        if self.chrome.keys_shown() && !(self.hooks.captures)() {
            self.panels.command(PanelCommand::ShowInfo);
        }
    }

    /// Opens the archive at the chosen target.
    fn commit(&self) {
        let Some(target) = self.player.seek_target_untracked() else {
            return;
        };
        let (Some(channel), Playback::CatchUp { start, .. }) = (
            self.player.playing_untracked(),
            self.player.playback_untracked(),
        ) else {
            self.player.command(PlayerCommand::SetSeekTarget(None));
            return;
        };
        log::info!("iptv seek: catch-up to {target} s into the program");
        self.native.main().position_ms.set(0);
        (self.hooks.play)(
            channel,
            Playback::CatchUp {
                start,
                offset: target,
            },
        );
        if self.owner.is_live() {
            self.player.command(PlayerCommand::SetSeekTarget(None));
            self.show_info();
        }
    }
}

/// `m:ss` or `h:mm:ss`.
#[cfg(test)]
mod tests {
    use crate::kit::clock::hms;
    use iptv_settings::Value;

    use super::*;

    #[test]
    fn steps_follow_the_settings() {
        let mut s = Settings::new();
        let defaults = Steps {
            forward: 30,
            rewind: 10,
            timebar: 300,
        };
        assert_eq!(steps_of(&s), defaults);
        s.set("catchup.forward_step", Value::secs(60)).unwrap();
        s.set("catchup.rewind_step", Value::secs(5)).unwrap();
        s.set("catchup.timebar_step", Value::secs(15 * 60)).unwrap();
        assert_eq!(
            steps_of(&s),
            Steps {
                forward: 60,
                rewind: 5,
                timebar: 900,
            }
        );
    }

    #[test]
    fn times_read_as_minutes_or_hours() {
        assert_eq!(hms(0), "0:00");
        assert_eq!(hms(75), "1:15");
        assert_eq!(hms(3600 + 62), "1:01:02");
        assert_eq!(hms(-5), "0:00");
    }
}

#[cfg(test)]
#[path = "../stores/fakes/seek_timer.rs"]
mod timer_tests;
