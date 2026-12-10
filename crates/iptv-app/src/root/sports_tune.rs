//! A Sports choice owns the event and airing across every playback wait.

use std::{cell::Cell, rc::Rc, time::Duration};

use iptv_core::{parental::Target, playback::PlaySource};
use iptv_guide::playback::{Resolution, ResolutionAuthority};
use iptv_runtime::{
    Runtime,
    inspection::InspectionControl,
    model::{LiveViewingCapacity, SourceId, StreamPurpose},
    parental::{SportsViewingKind, VerifiedGrant, ViewingAdmission},
    sports::{SportsAdmission, SportsOption},
};
use nsh_core::prelude::{
    Owner, Stored, provide_context, set_timeout, stored, untracked, use_context,
};

use crate::{
    Playback,
    playback::player::{self, Player, PreparedSports, TuneGroup},
    root::live_tune::{LiveTuneEpoch, live_target},
    stores::window::{MainStores, WindowSet},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SportsPlaybackAction {
    WatchLive,
    StartOver,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Main,
    NewTile,
    ExistingTile(usize),
}

impl Destination {
    fn surface(
        self,
        ui: Owner,
        owner: &Rc<Runtime>,
        player: Player,
        channel: usize,
    ) -> Option<usize> {
        match self {
            Self::Main => Some(0),
            Self::NewTile => {
                let WindowSet::Main(stores) = WindowSet::of(ui)? else {
                    return None;
                };
                ui.run(|| sports_tiles(owner, player, &stores))?
                    .verified_surface(&channel)
                    .filter(|&surface| surface > 0)
            }
            Self::ExistingTile(surface) => (crate::root::multiview::tile_on(ui, surface).is_some()
                && player::target(ui, surface) == Some((channel, Playback::Live)))
            .then_some(surface),
        }
    }
}

fn sports_tiles(
    owner: &Rc<Runtime>,
    player: Player,
    stores: &MainStores,
) -> Option<crate::stores::multiview::State> {
    use iptv_presentation::{
        capabilities::{MultiviewOffer, multiview_offer},
        multiview::{Limits, Multiview},
    };

    let main = player.main();
    if stores.player.playback() != Playback::Live
        || stores.cast.is_remote()
        || stores.cast.is_busy()
        || stores.cast.local_blocked()
        || player.vod.with(Option::is_some)
        || player.recorded.with(Option::is_some)
        || !main.native_published()
        || !main.health.with(|health| {
            matches!(
                health.phase(),
                iptv_presentation::playback_health::Phase::Playing
            )
        })
    {
        return None;
    }
    let current = stores.player.playing()?;
    let area = crate::kit::viewport::size();
    // A Combined guide can add a game from a different account. Let the
    // runtime check the selected provider's capacity after device preflight.
    let MultiviewOffer::Tiles(decoders) = multiview_offer(
        crate::wiring::device::current(),
        area.width.0 > area.height.0,
        None,
        crate::wiring::capture_limits::now().metered,
    ) else {
        return None;
    };
    let windows = stores
        .player_windows
        .sessions()
        .into_iter()
        .map(|s| s.surface);
    if let Some(state) = stores.multiview.state() {
        if state.limits().decoders > decoders
            || state
                .tile_on(0)
                .is_none_or(|at| state.tiles()[at].channel != current)
        {
            return None;
        }
        return Some(state.beside(windows));
    }

    stores.shared.settings_version();
    let connections = crate::playback::multiview::account_streams_for(
        owner,
        stores.shared.account_streams(),
        || Some(current),
    );
    let mut state = Multiview::open(
        current,
        Limits {
            decoders,
            connections,
        },
    )
    .beside(windows);
    state.set_paused(0, stores.player.paused());
    Some(state)
}

fn commit_tile(
    stores: &MainStores,
    mut state: crate::stores::multiview::State,
    channel: usize,
    surface: usize,
) -> bool {
    if surface == 0 || state.add_verified(channel) != Some(surface) {
        return false;
    }
    nsh_core::prelude::batch(|| {
        stores
            .multiview
            .command(crate::stores::multiview::MultiviewCommand::Open {
                state,
                cancel_pending_pick: false,
            });
        stores
            .panels
            .command(crate::stores::panels::PanelCommand::Hide);
        stores.play_bar.hide();
        stores
            .chrome
            .apply(crate::stores::chrome::ChromeCommand::ApplyMode(
                crate::kit::mode::Action::EnterFullscreen,
            ));
    });
    true
}

/// A window-local marker lets Back cancel Sports work without disturbing
/// a regular guide or player action that has already superseded it.
#[derive(Clone, Copy)]
struct Pending(Stored<Option<PendingWork>>);

struct PendingWork {
    ticket: u64,
    owner: Rc<Runtime>,
    control: InspectionControl,
    stage: Option<Stage>,
}

#[derive(Clone, Copy)]
struct Stage {
    surface: usize,
    revision: u64,
    prior_session: u64,
}

impl Stage {
    fn active(self, owner: &Runtime) -> bool {
        owner.viewing_reservation_revision(self.surface) == Some(self.revision)
    }

    fn abandon(self, ui: Owner, owner: &Runtime) {
        if owner.release_viewing_revision(self.surface, self.revision)
            && self.surface == 0
            && ui.is_live()
        {
            player::reauthorize(
                ui,
                0,
                player::Reauthorization::AbandonedSportsStage(self.prior_session),
            );
        }
    }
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
    if !ui.is_live() {
        return;
    }
    let Some(pending) = ui.run(use_context::<Pending>) else {
        return;
    };
    if let Some(ticket) = pending.0.try_with(Option::take).flatten()
        && let Some(epoch) = LiveTuneEpoch::of(ui)
        && epoch.is_current(ticket.ticket)
    {
        epoch.advance();
        ticket
            .owner
            .cancel_stream_resolution(StreamPurpose::SportsPreview);
        if let Some(stage) = ticket.stage {
            stage.abandon(ui, &ticket.owner);
        }
    }
}

pub(crate) fn staged_on_main(ui: Owner) -> bool {
    ui.is_live()
        && ui.run(use_context::<Pending>).is_some_and(|pending| {
            pending.0.try_with(|work| {
                work.as_ref()
                    .and_then(|item| item.stage)
                    .is_some_and(|stage| stage.surface == 0)
            }) == Some(true)
        })
}

/// Retry the same selection through fresh airing, access and capacity checks.
pub(crate) fn retry(
    ui: Owner,
    owner: &Rc<Runtime>,
    surface: usize,
    choice: SportsOption,
    playback: Playback,
) {
    let action = match playback {
        Playback::Live => SportsPlaybackAction::WatchLive,
        Playback::CatchUp { .. } => SportsPlaybackAction::StartOver,
    };
    let event = choice.option.event.clone();
    let destination = if surface == 0 {
        Destination::Main
    } else {
        Destination::ExistingTile(surface)
    };
    choose(ui, owner, choice, action, destination, move || {
        if let Some(store) = crate::root::sports::store(ui) {
            store.show_details(event, true);
            store.reload();
        }
    });
}

struct Request {
    ui: Owner,
    owner: Rc<Runtime>,
    player: Player,
    epoch: LiveTuneEpoch,
    ticket: u64,
    pending: Pending,
    choice: SportsOption,
    action: SportsPlaybackAction,
    destination: Destination,
    control: InspectionControl,
    rejected: Cell<Option<Box<dyn FnOnce()>>>,
}

impl Request {
    fn current(&self) -> bool {
        self.epoch.is_current(self.ticket)
    }

    fn staged(&self, stage: Stage) {
        self.pending.0.try_with(|pending| {
            if let Some(work) = pending.as_mut().filter(|work| work.ticket == self.ticket) {
                work.stage = Some(stage);
            }
        });
    }

    fn finish(&self) -> Option<PendingWork> {
        self.pending
            .0
            .try_with(|pending| {
                if pending
                    .as_ref()
                    .is_some_and(|item| item.ticket == self.ticket)
                {
                    pending.take()
                } else {
                    None
                }
            })
            .flatten()
    }

    fn reject(&self) {
        let pending = self.finish();
        if !self.current() {
            return;
        }
        if let Some(stage) = pending.and_then(|work| work.stage) {
            stage.abandon(self.ui, &self.owner);
        }
        if let Some(rejected) = self.rejected.take() {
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
                .sports_live_row(admission, crate::kit::clock::schedule_now_unix())
                .ok()
                .map(|row| (row, Playback::Live)),
            SportsPlaybackAction::StartOver => self
                .owner
                .sports_archive_row(admission, crate::kit::clock::schedule_now_unix())
                .ok()
                .map(|(row, start)| (row, Playback::CatchUp { start, offset: 0 })),
        }
    }
}

/// Whether the current session already previewed this event. UI uses this
/// only to suppress the first-OK chooser. Selection revalidates all authority.
pub(crate) fn playing_action(ui: Owner, choice: &SportsOption) -> Option<SportsPlaybackAction> {
    let player = ui.run(use_context::<Player>)?;
    let (_, playback) = player::target(ui, 0)?;
    player::sports_event_playing(player.main(), playback, &choice.option).map(|playback| {
        match playback {
            Playback::Live => SportsPlaybackAction::WatchLive,
            Playback::CatchUp { .. } => SportsPlaybackAction::StartOver,
        }
    })
}

/// Runs a selected airing through the regular main player. Focus and guide
/// autoplay never enter this path.
pub(crate) fn select(
    ui: Owner,
    owner: &Rc<Runtime>,
    choice: SportsOption,
    action: SportsPlaybackAction,
    rejected: impl FnOnce() + 'static,
) {
    choose(ui, owner, choice, action, Destination::Main, rejected);
}

/// Whether this choice can be offered as another tile. Admission still
/// revalidates the game and account capacity before mounting its stream.
pub(crate) fn can_add_to_multiview(ui: Owner, owner: &Rc<Runtime>, choice: &SportsOption) -> bool {
    let Some(player) = ui.run(use_context::<Player>) else {
        return false;
    };
    let Some(row) = owner.sports_option_current_row(choice) else {
        return false;
    };
    choice
        .option
        .confirms_live(&choice.option.event, crate::kit::clock::schedule_now_unix())
        && Destination::NewTile
            .surface(ui, owner, player, row)
            .is_some()
}

/// Adds a newly verified game while preserving the existing active stream.
pub(crate) fn select_multiview(
    ui: Owner,
    owner: &Rc<Runtime>,
    choice: SportsOption,
    rejected: impl FnOnce() + 'static,
) {
    choose(
        ui,
        owner,
        choice,
        SportsPlaybackAction::WatchLive,
        Destination::NewTile,
        rejected,
    );
}

fn choose(
    ui: Owner,
    owner: &Rc<Runtime>,
    choice: SportsOption,
    action: SportsPlaybackAction,
    destination: Destination,
    rejected: impl FnOnce() + 'static,
) {
    let Some(epoch) = LiveTuneEpoch::of(ui).filter(|epoch| epoch.surface == 0) else {
        return;
    };
    let Some(pending) = ui.run(use_context::<Pending>) else {
        return;
    };
    let Some(player) = ui.run(use_context::<Player>) else {
        return;
    };
    cancel(ui);
    let ticket = epoch.advance();
    owner.cancel_stream_resolution(StreamPurpose::SportsPreview);
    let control = InspectionControl::default();
    pending.0.try_with(|pending| {
        *pending = Some(PendingWork {
            ticket,
            owner: Rc::clone(owner),
            control: control.clone(),
            stage: None,
        });
    });
    let request = Rc::new(Request {
        ui,
        owner: Rc::clone(owner),
        player,
        epoch,
        ticket,
        pending,
        choice,
        action,
        destination,
        control,
        rejected: Cell::new(Some(Box::new(rejected))),
    });

    crate::root::player::command(ui, crate::root::player::PlayerCommand::CancelPendingZap);
    crate::playback::external_player::cancel_pending(ui);
    let delay_ms = owner
        .settings()
        .duration_ms(
            iptv_settings::keys::SWITCH_DELAY,
            &iptv_settings::Target::Global,
        )
        .max(0) as u64;
    // Promotion rechecks evidence too. An already-ready player need not wait
    // through the delay intended for opening a different stream.
    let likely_promotion =
        destination == Destination::Main && playing_action(ui, &request.choice) == Some(action);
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
    let lookup = request.owner.revalidate_sports(
        request.choice.clone(),
        crate::kit::clock::schedule_now_unix(),
        request.control.clone(),
    );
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

    let Some(surface) = request
        .destination
        .surface(ui, owner, request.player, channel)
    else {
        request.reject();
        return;
    };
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
    if surface == 0
        && owner.parental_allowed(&target)
        && player::target(ui, 0) == Some((channel, playback))
        && player::can_reuse_sports(
            owner,
            request.player.main(),
            channel,
            playback,
            &authority,
            option,
        )
    {
        let stream = request.player.main();
        let already_previewed =
            player::sports_event_playing(stream, playback, option) == Some(playback);
        player::mark_sports_event(stream, request.choice.clone(), playback);
        request.finish();
        if already_previewed {
            fullscreen(ui);
        }
        return;
    }

    if playback == Playback::Live {
        match owner.live_viewing_capacity(Some(surface), source, &option.channel.channel) {
            LiveViewingCapacity::Available => {}
            LiveViewingCapacity::Closing if !waits.capacity_waited => {
                waits.capacity_waited = true;
                let wait = owner.wait_for_live_viewing_capacity(
                    Some(surface),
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

    let Some(prior_session) = request.player.main_session() else {
        request.reject();
        return;
    };
    let kind = if playback == Playback::Live {
        SportsViewingKind::Live
    } else {
        SportsViewingKind::Archive
    };
    match owner.reserve_sports_viewing(
        surface,
        source,
        &option.channel.channel,
        kind,
        grant.as_ref(),
    ) {
        ViewingAdmission::Admitted => {
            let Some(revision) = owner.viewing_reservation_revision(surface) else {
                request.reject();
                return;
            };
            let stage = Stage {
                surface,
                revision,
                prior_session,
            };
            request.staged(stage);
            prepare(
                request,
                admission,
                stage,
                (channel, playback),
                grant,
                Prepared {
                    authority,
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

/// The existing player remains the visible session while the candidate relay
/// opens. The owner/airing and descriptor must still match before native dispatch.
fn prepare(
    request: Rc<Request>,
    admission: SportsAdmission,
    stage: Stage,
    selected: (usize, Playback),
    grant: Option<VerifiedGrant>,
    prepared: Prepared,
) {
    let owner = &request.owner;
    let option = admission.option();
    let source_id = SourceId(option.channel.source);
    let channel_key = option.channel.channel.clone();
    let mut input = prepared.source;
    owner.apply_user_agent(&mut input.headers);
    input.allow_https_downgrade = owner.allows_https_downgrade();

    let live = selected.1 == Playback::Live;
    let continuation = async move {
        let owner = &request.owner;
        let source = if live {
            owner
                .prepare_live_source(
                    stage.surface,
                    source_id,
                    channel_key.clone(),
                    input.clone(),
                    prepared.authority.clone(),
                )
                .await
        } else {
            owner
                .prepare_independent_source(
                    stage.surface,
                    Some((source_id, channel_key.clone())),
                    input.clone(),
                    Some(prepared.authority.clone()),
                )
                .await
        };
        if !request.current() {
            stage.abandon(request.ui, &request.owner);
            return;
        }
        let ui = request.ui;
        let ready = source.ok().filter(|_| {
            let owner = &request.owner;
            stage.active(owner)
                && request.player.main_session() == Some(stage.prior_session)
                && request.selection(&admission) == Some(selected)
                && request
                    .destination
                    .surface(ui, owner, request.player, selected.0)
                    == Some(stage.surface)
                && Runtime::playback_authority(&*owner.schedule(), selected.0).as_ref()
                    == Some(&prepared.authority)
        });
        let Some(source) = ready else {
            request.reject();
            return;
        };
        let target = Target::live(source_id.0, &channel_key);
        if !request.owner.parental_allowed(&target)
            && grant.is_none_or(|grant| {
                grant.target() != &target || request.owner.parental_grant(grant).is_err()
            })
        {
            request.reject();
            return;
        }
        let prepared = PreparedSports {
            owner: Rc::clone(&request.owner),
            choice: request.choice.clone(),
            source,
            input,
            authority: prepared.authority,
        };
        if request.destination == Destination::NewTile
            && !ui.run(|| {
                let Some(WindowSet::Main(stores)) = WindowSet::of(ui) else {
                    return false;
                };
                sports_tiles(&request.owner, request.player, &stores)
                    .is_some_and(|state| commit_tile(&stores, state, selected.0, stage.surface))
            })
        {
            request.reject();
            return;
        }
        if stage.surface == 0 {
            let old =
                crate::root::player::playing_untracked(ui).and_then(|row| live_target(ui, row));
            if let Some(old) = old.as_ref().filter(|old| *old != &target) {
                request.owner.parental_content_left(old);
            }
            if live && !request.owner.parental_is_blocked(&target) {
                request.owner.parental_unblocked_channel_played();
            }
        }
        request.finish();
        #[cfg(feature = "test-support")]
        crate::test_support::playback::record_tune_request(stage.surface);
        ui.run(|| {
            if stage.surface == 0 {
                player::start_main_admitted(
                    ui,
                    selected.0,
                    selected.1,
                    TuneGroup::Current,
                    Some(prepared),
                    || {
                        if let Some(WindowSet::Main(stores)) = WindowSet::of(ui) {
                            stores
                                .guide
                                .command(crate::stores::guide::GuideCommand::ResetBrowsePlayback);
                        }
                    },
                );
            } else {
                player::start_surface_admitted(ui, stage.surface, selected.0, Some(prepared));
            }
        });
    };
    #[cfg(feature = "test-support")]
    let continuation = crate::test_support::playback::acknowledge(
        stage.surface,
        if live {
            crate::test_support::playback::PlaybackContinuation::LivePreparation
        } else {
            crate::test_support::playback::PlaybackContinuation::IndependentPreparation
        },
        continuation,
    );
    crate::wiring::tasks::spawn_in_app(continuation);
}
