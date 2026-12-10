//! A Sports choice owns the event and airing across every playback wait.

use std::{cell::Cell, rc::Rc, time::Duration};

use iptv_core::{parental::Target, playback::PlaySource, sports::WatchOption};
use iptv_guide::playback::{Resolution, ResolutionAuthority};
use iptv_runtime::{
    Runtime,
    inspection::InspectionControl,
    model::{LiveViewingCapacity, SourceId, StreamPurpose},
    parental::{VerifiedGrant, ViewingAdmission},
    sports::{SportsAdmission, SportsOption},
};
use nsh_core::prelude::{
    Owner, Stored, provide_context, set_timeout, stored, untracked, use_context,
};

use crate::{
    Playback,
    playback::player::{self, TuneGroup},
    root::live_tune::{LiveTuneEpoch, live_target},
    stores::window::WindowSet,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SportsPlaybackAction {
    WatchLive,
    StartOver,
}

/// A window-local marker lets Back cancel Sports work without disturbing
/// a regular guide or player action that has already superseded it.
#[derive(Clone, Copy)]
struct Pending(Stored<Option<PendingWork>>);

struct PendingWork {
    ticket: u64,
    control: InspectionControl,
}

impl Drop for PendingWork {
    fn drop(&mut self) {
        self.control.cancel.cancel();
    }
}

pub(super) fn provide() {
    provide_context(Pending(stored(None)));
}

pub(crate) fn cancel(ui: Owner) {
    let Some(pending) = ui.run(use_context::<Pending>) else {
        return;
    };
    if let Some(ticket) = pending.0.try_with(Option::take).flatten()
        && let Some(epoch) = LiveTuneEpoch::of(ui)
        && epoch.is_current(ticket.ticket)
    {
        epoch.advance();
        crate::wiring::runtime_owner::runtime()
            .cancel_stream_resolution(StreamPurpose::SportsPreview);
    }
}

fn now() -> i64 {
    let schedule = crate::wiring::runtime_owner::schedule();
    if !schedule.follows_wall_clock() {
        iptv_core::guide::unix_of(&*schedule, crate::kit::clock::now_minute_in(&*schedule))
    } else {
        crate::kit::clock::wall_unix()
    }
}

struct Request {
    ui: Owner,
    owner: Rc<Runtime>,
    epoch: LiveTuneEpoch,
    ticket: u64,
    pending: Pending,
    choice: SportsOption,
    action: SportsPlaybackAction,
    control: InspectionControl,
    rejected: Cell<Option<Box<dyn FnOnce()>>>,
}

impl Request {
    fn current(&self) -> bool {
        self.epoch.is_current(self.ticket)
            && Rc::ptr_eq(&self.owner, &crate::wiring::runtime_owner::runtime())
    }

    fn finish(&self) {
        self.pending.0.try_with(|pending| {
            if pending
                .as_ref()
                .is_some_and(|item| item.ticket == self.ticket)
            {
                *pending = None;
            }
        });
    }

    fn reject(&self) {
        self.finish();
        if self.current()
            && let Some(rejected) = self.rejected.take()
        {
            self.ui.run(rejected);
        }
    }

    fn selection(&self, admission: &SportsAdmission) -> Option<(usize, Playback)> {
        if !self.current() {
            return None;
        }
        match self.action {
            SportsPlaybackAction::WatchLive => self
                .owner
                .sports_live_row(admission, now())
                .ok()
                .map(|row| (row, Playback::Live)),
            SportsPlaybackAction::StartOver => self
                .owner
                .sports_archive_row(admission, now())
                .ok()
                .map(|(row, start)| (row, Playback::CatchUp { start, offset: 0 })),
        }
    }
}

/// Whether the current session already previewed this event. UI uses this
/// only to suppress the first-OK chooser. Selection revalidates all authority.
pub(crate) fn playing_action(ui: Owner, choice: &SportsOption) -> Option<SportsPlaybackAction> {
    player::sports_event_playing(ui, &choice.option).map(|playback| match playback {
        Playback::Live => SportsPlaybackAction::WatchLive,
        Playback::CatchUp { .. } => SportsPlaybackAction::StartOver,
    })
}

/// Runs a selected airing through the regular main player. Focus and guide
/// autoplay never enter this path.
pub(crate) fn select(
    ui: Owner,
    choice: SportsOption,
    action: SportsPlaybackAction,
    rejected: impl FnOnce() + 'static,
) {
    let Some(epoch) = LiveTuneEpoch::of(ui).filter(|epoch| epoch.surface == 0) else {
        return;
    };
    let Some(pending) = ui.run(use_context::<Pending>) else {
        return;
    };
    let ticket = epoch.advance();
    let owner = crate::wiring::runtime_owner::runtime();
    owner.cancel_stream_resolution(StreamPurpose::SportsPreview);
    let control = InspectionControl::default();
    pending.0.try_with(|pending| {
        *pending = Some(PendingWork {
            ticket,
            control: control.clone(),
        });
    });
    let request = Rc::new(Request {
        ui,
        owner,
        epoch,
        ticket,
        pending,
        choice,
        action,
        control,
        rejected: Cell::new(Some(Box::new(rejected))),
    });

    crate::root::player::command(ui, crate::root::player::PlayerCommand::CancelPendingZap);
    crate::playback::external_player::cancel_pending(ui);
    let settings = crate::wiring::settings_wiring::read(ui);
    let delay_ms = settings
        .duration_ms(
            iptv_settings::keys::SWITCH_DELAY,
            &iptv_settings::Target::Global,
        )
        .max(0) as u64;
    // Promotion rechecks evidence too. An already-ready player need not wait
    // through the delay intended for opening a different stream.
    let likely_promotion = playing_action(ui, &request.choice) == Some(action);
    if delay_ms == 0 || likely_promotion {
        verify(request, None, Waits::default(), None);
    } else {
        ui.run(|| {
            let _task = set_timeout(Duration::from_millis(delay_ms), move || {
                verify(request, None, Waits::default(), None);
            });
        });
    }
}

#[derive(Default)]
struct Waits {
    pin_requested: bool,
    capacity_waited: bool,
}

fn verify(
    request: Rc<Request>,
    grant: Option<VerifiedGrant>,
    waits: Waits,
    prepared: Option<Prepared>,
) {
    if !request.current() {
        return;
    }
    let lookup =
        request
            .owner
            .revalidate_sports(request.choice.clone(), now(), request.control.clone());
    crate::wiring::tasks::spawn_in_app(async move {
        let result = lookup.await;
        if !request.current() {
            return;
        }
        let ui = request.ui;
        match result {
            Ok(admission) => ui.run(|| admit(request, admission, grant, waits, prepared)),
            Err(_) => request.reject(),
        }
    });
}

struct Prepared {
    authority: ResolutionAuthority,
    source: PlaySource,
}

fn admit(
    request: Rc<Request>,
    admission: SportsAdmission,
    grant: Option<VerifiedGrant>,
    mut waits: Waits,
    prepared: Option<Prepared>,
) {
    let Some((channel, playback)) = request.selection(&admission) else {
        request.reject();
        return;
    };
    let ui = request.ui;
    let owner = &request.owner;
    if untracked(|| crate::root::cast::is_busy(ui))
        || owner.cast_target().is_some()
        || crate::root::cast::local_blocked(ui)
        || !player::allow_guide_channel(channel)
    {
        request.reject();
        return;
    }

    let option = admission.option();
    let source = SourceId(option.channel.source);
    let target = Target::live(source.0, &option.channel.channel);
    if live_target(ui, channel).as_ref() != Some(&target) {
        request.reject();
        return;
    }
    let schedule = owner.schedule();
    let Some(authority) = Runtime::playback_authority(&*schedule, channel) else {
        request.reject();
        return;
    };
    if owner.parental_allowed(&target)
        && player::can_reuse_sports(ui, channel, playback, &authority, option)
    {
        let already_previewed = player::sports_event_playing(ui, option) == Some(playback);
        player::mark_sports_event(ui, option.clone(), playback);
        request.finish();
        if already_previewed {
            fullscreen(ui);
        }
        return;
    }

    if playback == Playback::Live {
        match owner.live_viewing_capacity(Some(0), source, &option.channel.channel) {
            LiveViewingCapacity::Available => {}
            LiveViewingCapacity::Closing if !waits.capacity_waited => {
                waits.capacity_waited = true;
                let wait = owner.wait_for_live_viewing_capacity(
                    Some(0),
                    source,
                    option.channel.channel.clone(),
                );
                crate::wiring::tasks::spawn_in_app(async move {
                    wait.await;
                    verify(request, grant, waits, prepared);
                });
                return;
            }
            LiveViewingCapacity::Closing | LiveViewingCapacity::Full => {
                request.reject();
                return;
            }
        }
    }

    if grant.is_none() && !owner.parental_allowed(&target) {
        if waits.pin_requested {
            request.reject();
        } else {
            prompt(request, target, waits, prepared);
        }
        return;
    }

    let source_input = match prepared {
        Some(prepared) if prepared.authority == authority => prepared.source,
        Some(_) => {
            request.reject();
            return;
        }
        None => match player::sports_stream_resolution(&*schedule, channel, playback) {
            Some(Resolution::Play(source)) => source,
            Some(resolution @ Resolution::StalkerLink(_)) => {
                let lookup = owner.resolve_stream(
                    StreamPurpose::SportsPreview,
                    resolution,
                    Runtime::playback_context(&*schedule, channel),
                );
                crate::wiring::tasks::spawn_in_app(async move {
                    match lookup.await {
                        Ok(source) => {
                            verify(request, grant, waits, Some(Prepared { authority, source }))
                        }
                        Err(_) => request.reject(),
                    }
                });
                return;
            }
            Some(Resolution::Unavailable(_)) | None => {
                request.reject();
                return;
            }
        },
    };

    let leaving = crate::root::player::playing_untracked(ui).and_then(|old| live_target(ui, old));
    match owner.admit_and_reserve_viewing(
        0,
        Some((source, &option.channel.channel)),
        playback == Playback::Live,
        Some(&target),
        leaving.as_ref(),
        grant,
    ) {
        ViewingAdmission::Admitted => {
            #[cfg(feature = "test-support")]
            crate::test_support::playback::record_tune_request(0);
            player::start_sports_admitted(
                ui,
                channel,
                playback,
                TuneGroup::Current,
                Guard {
                    request,
                    admission,
                    authority,
                    playback,
                    source: source_input,
                },
            );
        }
        ViewingAdmission::ParentalRequired(required) if !waits.pin_requested => {
            prompt(
                request,
                required,
                waits,
                Some(Prepared {
                    authority,
                    source: source_input,
                }),
            );
        }
        ViewingAdmission::CapacityFull | ViewingAdmission::ParentalRequired(_) => {
            request.reject();
        }
    }
}

fn prompt(request: Rc<Request>, required: Target, mut waits: Waits, prepared: Option<Prepared>) {
    let Some(parental) = request.ui.run(WindowSet::lookup).parental() else {
        request.reject();
        return;
    };
    waits.pin_requested = true;
    let still_current = Rc::clone(&request);
    parental.request_grant_if(
        required,
        move || still_current.current(),
        move |grant| verify(request, grant, waits, prepared),
    );
}

fn fullscreen(ui: Owner) {
    crate::root::chrome::apply(
        ui,
        crate::root::chrome::ChromeCommand::ApplyMode(crate::kit::mode::Action::EnterFullscreen),
    );
    crate::root::panels::show_playing(ui);
}

/// Checks the same sealed airing and transport authority at the final player
/// boundary, after a portal resolution or relay preparation may have yielded.
pub(crate) struct Guard {
    request: Rc<Request>,
    admission: SportsAdmission,
    authority: ResolutionAuthority,
    playback: Playback,
    source: PlaySource,
}

impl Guard {
    pub(crate) fn admits(&self, channel: usize, playback: Playback) -> bool {
        let owner = &self.request.owner;
        let option = self.admission.option();
        self.playback == playback
            && self.request.selection(&self.admission) == Some((channel, playback))
            && owner.parental_allowed(&Target::live(
                option.channel.source,
                &option.channel.channel,
            ))
            && Runtime::playback_authority(&*owner.schedule(), channel).as_ref()
                == Some(&self.authority)
    }

    pub(crate) fn source(&self) -> (PlaySource, ResolutionAuthority) {
        (self.source.clone(), self.authority.clone())
    }

    pub(crate) fn rejected(&self) {
        self.request.reject();
    }

    pub(crate) fn published(&self) -> (WatchOption, Playback) {
        self.request.finish();
        (self.admission.option().clone(), self.playback)
    }
}
