//! Root coordinator for [`PlayerStore`] and per-window [`Player`] handles.

use std::rc::Rc;

use iptv_core::interruption::Interruption;
use iptv_player_mpv::{PlayerEvent, PlayerEventError, PlayerEventKind, SourceProps};
use iptv_presentation::interruption::Response as InterruptionResponse;
use nsh_core::prelude::*;

use crate::playback::player::Player;
pub(crate) use crate::stores::player::{PlaybackFacts, PlayerCommand, PlayerHooks, PlayerStore};
use crate::stores::window::WindowSet;
use crate::{Playback, ViewMode};

fn build_hooks(owner: Owner) -> PlayerHooks {
    let coord = VideoCoord(owner);
    PlayerHooks {
        surface_rect: Rc::new(move |surface| layout_rect(owner, surface)),
        source_prop: Rc::new(move |surface| coord.source_prop(surface)),
        surface_paused: Rc::new(move |surface| {
            (surface == 0 && paused(owner)) || crate::playback::multiview::paused(owner, surface)
        }),
        surface_seek: Rc::new(move |surface| {
            try_player(owner).and_then(|p| p.stream(surface).seek.get())
        }),
        picture_size: Rc::new(move |surface| {
            let identity = crate::wiring::navigation::picture_identity(owner, surface);
            crate::root::shared::picture_for_channel(owner, identity.as_deref())
                .key()
                .to_owned()
        }),
        video_track: Rc::new(move |surface| {
            try_player(owner)
                .map(|p| p.stream(surface).choice.with(|c| c.video.clone()))
                .unwrap_or_default()
        }),
        audio_track: Rc::new(move |surface| {
            try_player(owner)
                .map(|p| p.stream(surface).choice.with(|c| c.audio.clone()))
                .unwrap_or_default()
        }),
        text_track: Rc::new(move |surface| {
            try_player(owner)
                .map(|p| p.stream(surface).choice.with(|c| c.text.clone()))
                .unwrap_or_default()
        }),
        surface_volume: Rc::new(move |surface| {
            crate::root::player_windows::on_surface(owner, surface)
                .map(|s| s.volume.level)
                .unwrap_or_else(|| crate::root::media::volume_level(owner))
        }),
        surface_muted: Rc::new(move |surface| {
            crate::root::player_windows::on_surface(owner, surface)
                .map(|s| s.volume.muted)
                .unwrap_or_else(|| crate::root::media::is_local_muted(owner))
                || !crate::playback::multiview::audible(owner, surface)
        }),
        surface_audio_delay: Rc::new(move |surface| {
            crate::root::player_windows::on_surface(owner, surface)
                .map(|s| s.audio_delay)
                .unwrap_or_else(|| crate::root::media::delay_ms(owner))
        }),
        surface_pip: Rc::new(move |surface| crate::playback::pip::prop(owner, surface)),
        on_native_event: Rc::new(move |surface, e| coord.on_native_event(surface, e)),
    }
}

pub(crate) fn build_player_store() -> (PlayerStore, Player) {
    let owner = Owner::current();
    let player = Player::new();
    provide_context(player);
    let store = PlayerStore::new(
        0,
        signal(None),
        player.stream(0).key,
        player.main().key,
        player.vod,
        player.recorded,
        build_hooks(owner),
    );
    (store, player)
}

pub(crate) fn build_secondary_player_store(parent: Owner, surface: usize) -> (PlayerStore, Player) {
    let owner = Owner::current();
    let parent_player = player(parent);
    let local = parent_player.for_window(surface);
    provide_context(local);
    let store = PlayerStore::new(
        surface,
        parent_player.stream(surface).channel,
        local.stream(surface).key,
        local.main().key,
        local.vod,
        local.recorded,
        build_hooks(owner),
    );
    (store, local)
}

fn store(owner: Owner) -> Option<PlayerStore> {
    owner.run(WindowSet::lookup).player()
}

pub(crate) fn surface(owner: Owner) -> Option<usize> {
    store(owner).map(|s| s.surface())
}

pub(crate) fn player(owner: Owner) -> Player {
    owner
        .run(use_context::<Player>)
        .expect("Player context must be installed on window owner")
}

pub(crate) fn try_player(owner: Owner) -> Option<Player> {
    owner.run(use_context::<Player>)
}

pub(crate) fn build_seek_controller(
    owner: Owner,
    store: PlayerStore,
    native: Player,
    shared: crate::stores::shared::SharedStore,
    chrome: crate::stores::chrome::ChromeStore,
    panels: crate::stores::panels::PanelsStore,
) -> crate::playback::seek::SeekController {
    crate::playback::seek::SeekController {
        owner,
        player: store,
        native,
        shared,
        chrome,
        panels,
        hooks: crate::playback::seek::SeekHooks {
            schedule: crate::wiring::runtime_owner::schedule,
            on_demand_step: Rc::new(move |delta| crate::playback::on_demand::step(owner, delta)),
            on_demand_seek_to: Rc::new(move |ms| crate::playback::on_demand::seek_to(owner, ms)),
            captures: Rc::new(move || crate::root::play_bar::captures(owner)),
            play: Rc::new(move |channel, playback| {
                crate::playback::player::play(owner, channel, playback);
            }),
        },
    }
}

fn seek_controller(owner: Owner) -> Option<crate::playback::seek::SeekController> {
    owner.run(WindowSet::lookup).seek_controller()
}

pub(crate) fn cancel_seek(owner: Owner) {
    if let Some(store) = store(owner) {
        crate::playback::seek::cancel(store);
    }
}

pub(crate) fn build_browse_controller(
    owner: Owner,
    guide: crate::stores::guide::GuideStore,
    chrome: crate::stores::chrome::ChromeStore,
    channels: crate::stores::channels_list::ChannelsListStore,
    player: PlayerStore,
    shared: crate::stores::shared::SharedStore,
) -> crate::playback::browse_playback::BrowseController {
    use crate::playback::browse_playback::{BrowseController, BrowseHooks};
    use crate::shell::ports::playback_input;

    BrowseController {
        owner,
        guide,
        chrome,
        channels,
        player,
        shared,
        hooks: Rc::new(BrowseHooks {
            input_context: Rc::new(move || crate::wiring::navigation::input_context(&owner)),
            multiview_picking: Rc::new(move || crate::playback::multiview::picking(owner)),
            list_view: Rc::new(move || crate::guide::lists::view(owner)),
            focused_channel: Rc::new(move || crate::guide::lists::focused_channel(owner)),
            schedule: crate::wiring::runtime_owner::schedule,
            settings: playback_input::settings,
            channel_of: crate::guide::favorites::channel_of,
            allow_guide_channel: Rc::new(|channel| {
                crate::playback::player::allow_guide_channel(channel)
            }),
            maybe_open_external: Rc::new(move |channel| {
                crate::playback::external_player::maybe_open(owner, channel, None)
            }),
            play: Rc::new(move |channel, playback| {
                crate::playback::player::play(owner, channel, playback);
            }),
            show_channel: Rc::new(move |channel| crate::guide::lists::show_channel(owner, channel)),
            info_on_switch: playback_input::info_on_switch,
            play_bar_shows: Rc::new(move || crate::root::play_bar::shows(owner)),
            show_playing: Rc::new(move || crate::root::panels::show_playing(owner)),
        }),
    }
}

fn browse_controller(owner: Owner) -> Option<crate::playback::browse_playback::BrowseController> {
    owner.run(WindowSet::lookup).browse_controller()
}

pub(crate) fn build_transport_controller(
    owner: Owner,
    player: PlayerStore,
    chrome: Option<crate::stores::chrome::ChromeStore>,
    cast: Option<crate::stores::cast::CastStore>,
) -> crate::playback::player_keys::TransportController {
    use crate::playback::player_keys::{TransportController, TransportHooks};
    use crate::shell::ports::playback_input;

    TransportController {
        lifetime: owner,
        player,
        chrome,
        cast,
        hooks: Rc::new(TransportHooks {
            input_context: Rc::new(move || crate::wiring::navigation::input_context(&owner)),
            set_paused: Rc::new(move |paused| crate::playback::player::set_paused(owner, paused)),
            toggle_pause: Rc::new(move || crate::playback::player::toggle_pause(owner)),
            stop_surface: Rc::new(move |surface| {
                crate::playback::player::stop_surface(owner, surface)
            }),
            cancel_pending_cast: playback_input::cancel_pending_cast,
            external_stop: Rc::new(move || crate::playback::external_player::stop(owner)),
            close_multiview: Rc::new(move || {
                crate::playback::multiview::close(owner);
            }),
            stop: Rc::new(move || crate::playback::player::stop(owner)),
            stop_for_handoff: Rc::new(move |target| {
                crate::playback::player::stop_for_handoff(owner, target)
            }),
        }),
    }
}

pub(crate) fn key_hooks(owner: Owner) -> Rc<crate::playback::player_keys::KeyHooks> {
    use crate::playback::player_keys::KeyHooks;
    use crate::shell::ports::playback_input;

    Rc::new(KeyHooks {
        choice: playback_input::choice,
        settings: playback_input::settings,
        failed: Rc::new(move || crate::playback::player::failed(owner)),
        retry: Rc::new(move || crate::playback::player::recover::retry(owner)),
        play_bar_remote: Rc::new(move || crate::root::play_bar::remote(owner)),
        previous_channel: Rc::new(move || crate::playback::player::previous_channel(owner)),
        go_live: Rc::new(move || crate::playback::player::go_live(owner)),
        guide_focused_channel: Rc::new(move || crate::guide::lists::focused_channel(owner)),
        channel_of: crate::guide::favorites::channel_of,
        schedule: crate::wiring::runtime_owner::schedule,
        show_channel: Rc::new(move |channel| crate::guide::lists::show_channel(owner, channel)),
        panel_enabled: Rc::new(move |control| crate::root::panels::enabled(owner, control)),
        multiview_availability: Rc::new(move || crate::playback::multiview::availability(owner)),
        multiview_open: Rc::new(move || crate::playback::multiview::open(owner)),
        pip_enter: Rc::new(move || crate::playback::pip::enter(owner)),
        toggle_favorite: Rc::new(move |channel| crate::guide::favorites::toggle(owner, channel)),
    })
}

fn key_controller(owner: Owner) -> Option<Rc<crate::playback::player_keys::KeyController>> {
    owner.run(WindowSet::lookup).key_controller()
}

fn transport_controller(owner: Owner) -> Option<crate::playback::player_keys::TransportController> {
    let window = owner.run(WindowSet::lookup);
    let keys = window.clone().key_controller();
    transport_in(owner, &window, keys.as_deref())
}

fn transport_in(
    _owner: Owner,
    _window: &crate::stores::window::WindowLookup,
    keys: Option<&crate::playback::player_keys::KeyController>,
) -> Option<crate::playback::player_keys::TransportController> {
    if let Some(keys) = keys {
        return Some(keys.transport.clone());
    }
    #[cfg(test)]
    if let crate::stores::window::WindowLookup::Fixture(..) = _window {
        return Some(build_transport_controller(
            _owner,
            _window.clone().player()?,
            _window.clone().chrome(),
            _window.clone().main(|main| main.cast),
        ));
    }
    None
}

/// Controllers for one event on its originating window. Holding these
/// handles does not keep the window's graph alive.
pub(crate) struct InputControllers {
    keys: Option<Rc<crate::playback::player_keys::KeyController>>,
    browse: Option<crate::playback::browse_playback::BrowseController>,
    transport: Option<crate::playback::player_keys::TransportController>,
}

impl InputControllers {
    pub(crate) fn for_window(owner: Owner) -> Self {
        let window = owner.run(WindowSet::lookup);
        let keys = window.clone().key_controller();
        let transport = transport_in(owner, &window, keys.as_deref());
        Self {
            keys,
            browse: window.browse_controller(),
            transport,
        }
    }

    pub(crate) fn live_keys(&self) -> Option<&crate::playback::player_keys::KeyController> {
        self.keys
            .as_deref()
            .filter(|keys| keys.transport.lifetime.is_live())
    }

    pub(crate) fn activity(&self) {
        note_browse_activity(self.browse.as_ref());
    }

    pub(crate) fn transport(&self) -> Option<&crate::playback::player_keys::TransportController> {
        self.transport.as_ref()
    }

    pub(crate) fn stop_playback(&self) {
        stop_transport(self.transport.as_ref());
    }
}

pub(crate) fn seek_elapsed(owner: Owner) -> Option<(i32, i32)> {
    seek_controller(owner)?.elapsed()
}

pub(crate) fn step_seek(owner: Owner, delta: i32) {
    if let Some(seek) = seek_controller(owner) {
        seek.step(delta);
    }
}

pub(crate) fn commit_pending_seek(owner: Owner) {
    if let Some(seek) = seek_controller(owner)
        && seek.pending()
    {
        seek.commit_now();
    }
}

pub(crate) fn hold_browse(owner: Owner) {
    if let Some(browse) = browse_controller(owner) {
        browse.hold();
    }
}

pub(crate) fn browse_activity(owner: Owner) {
    note_browse_activity(browse_controller(owner).as_ref());
}

fn note_browse_activity(browse: Option<&crate::playback::browse_playback::BrowseController>) {
    if let Some(browse) = browse {
        browse.activity();
    }
}

pub(crate) fn browse_dragged(owner: Owner) {
    if let Some(browse) = browse_controller(owner) {
        browse.dragged();
    }
}

pub(crate) fn select_browse(owner: Owner) {
    if let Some(browse) = browse_controller(owner) {
        browse.select();
    }
}

pub(crate) fn browse_pending_channel(owner: Owner) -> Option<usize> {
    browse_controller(owner)?.pending_channel()
}

pub(crate) fn browse_zap_by(owner: Owner, channel: usize, touch: bool) {
    if let Some(browse) = browse_controller(owner) {
        browse.zap_by(channel, touch);
    }
}

pub(crate) fn press_quick(owner: Owner, action: iptv_presentation::panels::QuickAction) {
    if let Some(keys) = key_controller(owner) {
        keys.press_quick(action);
    }
}

pub(crate) fn press_control(owner: Owner, control: iptv_presentation::panels::Control) {
    if let Some(keys) = key_controller(owner) {
        keys.press_control(control);
    }
}

pub(crate) fn zap(owner: Owner, step: isize) {
    if let Some(keys) = key_controller(owner) {
        keys.zap(step);
    }
}

pub(crate) fn zap_target(owner: Owner, step: isize) -> Option<usize> {
    key_controller(owner)?.zap_target(step)
}

pub(crate) fn stop_playback(owner: Owner) {
    stop_transport(transport_controller(owner).as_ref());
}

fn stop_transport(transport: Option<&crate::playback::player_keys::TransportController>) {
    if let Some(transport) = transport {
        transport.stop_playback();
    }
}

pub(crate) fn return_to_guide_after_stop(owner: Owner) {
    if let Some(transport) = transport_controller(owner) {
        transport.stopped();
    }
}

pub(crate) fn return_to_guide_for_external(owner: Owner, target: &iptv_core::parental::Target) {
    if let Some(transport) = transport_controller(owner) {
        transport.stopped_for_external(target);
    }
}

pub(crate) fn set_surface_channel(owner: Owner, surface: usize, channel: Option<usize>) {
    if let Some(p) = try_player(owner) {
        p.stream(surface).channel.set(channel);
    }
}

pub(crate) fn facts(owner: Owner) -> Option<PlaybackFacts> {
    store(owner).map(|s| s.facts())
}

pub(crate) fn playing(owner: Owner) -> Option<usize> {
    store(owner).and_then(|s| s.playing())
}

pub(crate) fn playing_untracked(owner: Owner) -> Option<usize> {
    store(owner).and_then(|s| s.playing_untracked())
}

pub(crate) fn playback(owner: Owner) -> Playback {
    store(owner).map_or(Playback::Live, |s| s.playback())
}

pub(crate) fn playback_untracked(owner: Owner) -> Playback {
    store(owner).map_or(Playback::Live, |s| s.playback_untracked())
}

pub(crate) fn paused(owner: Owner) -> bool {
    store(owner).is_some_and(|s| s.paused())
}

pub(crate) fn paused_untracked(owner: Owner) -> bool {
    store(owner).is_some_and(|s| s.paused_untracked())
}

pub(crate) fn seek_target(owner: Owner) -> Option<i32> {
    store(owner).and_then(|s| s.seek_target())
}

pub(crate) fn report_interruption(
    owner: Owner,
    interruption: Interruption,
    stream_id: u64,
    playing: bool,
) -> Option<InterruptionResponse> {
    store(owner).and_then(|s| s.report_interruption(interruption, stream_id, playing))
}

pub(crate) fn command(owner: Owner, cmd: PlayerCommand) {
    if let Some(store) = store(owner) {
        store.command(cmd);
    }
}

#[cfg(debug_assertions)]
pub(crate) fn synthetic_url(channel: usize, playback: Playback) -> Option<String> {
    use crate::host::MOCK_SERVER;
    Some(match playback {
        Playback::Live => format!("{MOCK_SERVER}/ch{}/index.m3u8", channel % 3),
        Playback::CatchUp { start, offset } => {
            let s = crate::wiring::runtime_owner::schedule();
            let p = s.program_at(channel, start);
            let utc = iptv_core::guide::unix_of(&*s, p.start) + i64::from(offset);
            let duration = (p.end - p.start) * 60 - offset;
            format!(
                "{MOCK_SERVER}/archive/ch{}/index.m3u8?utc={utc}&duration={duration}",
                channel % 3
            )
        }
    })
}

#[cfg(not(debug_assertions))]
pub(crate) fn synthetic_url(_channel: usize, _playback: Playback) -> Option<String> {
    None
}

pub(crate) fn layout_rect(owner: Owner, surface: usize) -> (f32, f32, f32, f32) {
    if crate::playback::pip::fills_app(owner) {
        let w = crate::kit::viewport::size();
        return match surface {
            0 => (0.0, 0.0, w.width.0, w.height.0),
            _ => (0.0, 0.0, 0.0, 0.0),
        };
    }
    if crate::playback::multiview::is_open(owner) {
        return crate::playback::multiview::surface_rect(owner, surface)
            .unwrap_or((0.0, 0.0, 0.0, 0.0));
    }
    if surface != 0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let w = crate::kit::viewport::size();
    if crate::root::chrome::mode(owner) != ViewMode::Guide {
        crate::root::channels_list::preview_rect(owner, w.width.0, w.height.0)
            .unwrap_or((0.0, 0.0, w.width.0, w.height.0))
    } else {
        crate::root::guide::preview_rect()
    }
}

pub(crate) fn backdrop_clear(owner: Owner) -> bool {
    if !crate::host::video_under_page() {
        return false;
    }
    let Some(p) = try_player(owner) else {
        return false;
    };
    let stream = p.main();
    VideoCoord(owner).plays(0)
        && stream.source.with(Option::is_some)
        && stream.rendered.get() == Some(stream.token.get())
}

#[derive(Clone, Copy)]
struct VideoCoord(Owner);

impl VideoCoord {
    fn plays(self, surface: usize) -> bool {
        let Some(p) = try_player(self.0) else {
            return false;
        };
        if surface == 0 {
            playing(self.0).is_some()
                || crate::playback::player::resume::playing(self.0)
                || p.recorded.with(Option::is_some)
                || p.vod.with(Option::is_some)
        } else {
            p.stream(surface).channel.get().is_some()
        }
    }

    fn source_prop(self, surface: usize) -> Option<SourceProps> {
        let p = try_player(self.0)?;
        let stream = p.stream(surface);
        if !self.plays(surface) {
            return None;
        }
        let token = stream.token.get();
        let live = stream.live.get_untracked();
        let reconnect = stream.reconnect.get_untracked();
        stream.source.with(|s| {
            s.as_ref().map(|s| SourceProps {
                url: s.url.clone(),
                public_only: s.public_only,
                headers: s.headers.iter().cloned().collect(),
                token,
                live,
                reconnect,
            })
        })
    }

    fn on_native_event(self, surface: usize, e: &NativeEvent) {
        #[cfg(feature = "test-support")]
        if e.name.as_ref() == "test.parental.lock" {
            if self.0.is_live() {
                crate::wiring::runtime_owner::runtime().parental_lock();
            }
            return;
        }
        match PlayerEvent::decode(&e.name, &e.data) {
            Ok(event) => self.on_event(surface, event),
            Err(error) => self.on_unread(surface, error),
        }
    }

    fn on_unread(self, surface: usize, error: PlayerEventError) {
        let Some(player) = try_player(self.0) else {
            return;
        };
        let stream = player.stream(surface);
        if !stream.accepts_native(None) {
            return;
        }
        let (kind, status) = match error {
            PlayerEventError::UnknownName
            | PlayerEventError::NoPosition
            | PlayerEventError::NoRenderToken => return,
            PlayerEventError::NoPacing(field) => {
                crate::playback::pacing::on_malformed(stream, surface, field);
                return;
            }
            PlayerEventError::UnknownAction(action) => {
                log::info!("iptv pip: {action}");
                return;
            }
            PlayerEventError::UnknownAudio(change) => {
                log::info!("iptv audio: {change}");
                return;
            }
            PlayerEventError::UnknownState(name) => (PlayerEventKind::State, name),
            PlayerEventError::NoSize { width, height } => {
                if surface == 0 {
                    crate::kit::startup::mark("video size");
                }
                (PlayerEventKind::Size, format!("{width}×{height}"))
            }
        };
        self.report(surface, kind, status);
    }

    fn report(self, surface: usize, kind: PlayerEventKind, status: String) {
        log::info!("iptv player {surface} {}: {status}", kind.wire());
        if surface == 0 {
            command(self.0, PlayerCommand::SetStatus(status));
        }
    }

    fn on_event(self, surface: usize, event: PlayerEvent) {
        let ui = self.0;
        let Some(player) = try_player(ui) else {
            return;
        };
        let stream = player.stream(surface);
        let accepts = match &event {
            PlayerEvent::PictureLost { token } => {
                untracked(|| stream.token.try_get()) == Some(*token)
            }
            PlayerEvent::Reauthorize { token, .. }
            | PlayerEvent::Timeline { token, .. }
            | PlayerEvent::FirstRender { token } => stream.accepts_native(Some(*token)),
            PlayerEvent::Pip { .. } | PlayerEvent::PipAction(_) | PlayerEvent::Audio(_) => true,
            PlayerEvent::Pacing(_) => true,
            _ => stream.accepts_native(None),
        };
        if !accepts {
            return;
        }
        let kind = event.kind();
        let status = match event {
            PlayerEvent::Reauthorize { allowed, .. } => {
                crate::playback::player::reauthorize(ui, surface, allowed);
                return;
            }
            PlayerEvent::Position { ms } => {
                stream.position_ms.set(ms);
                crate::playback::player::watch_time::observe(ui, surface, ms);
                return;
            }
            PlayerEvent::Timeline {
                token,
                seek_id,
                ms,
                duration_ms,
                seekable,
            } => {
                crate::playback::on_demand::observe(
                    ui,
                    surface,
                    token,
                    seek_id,
                    ms,
                    duration_ms,
                    seekable,
                );
                return;
            }
            PlayerEvent::Tracks(tracks) => {
                return crate::playback::media::on_tracks(stream, surface, tracks);
            }
            PlayerEvent::Format { fps, channels } => {
                return crate::playback::media::on_format(stream, fps, channels);
            }
            PlayerEvent::Pip {
                supported,
                tv,
                active,
            } => return crate::playback::pip::on_state(ui, supported, tv, active),
            PlayerEvent::PipAction(action) => return crate::playback::pip::on_action(ui, action),
            PlayerEvent::Audio(change) => {
                return crate::playback::interruption::on_change(ui, surface, change);
            }
            PlayerEvent::Pacing(pacing) => {
                if surface == 0 && stream.accepts_native(Some(pacing.token)) {
                    crate::root::rate_match::pacing(ui, &pacing);
                }
                return crate::playback::pacing::on_pacing(stream, surface, pacing);
            }
            PlayerEvent::FirstRender { token } => {
                #[cfg(feature = "test-support")]
                crate::wiring::performance_probe::rendered(ui, surface, token);
                if token == stream.token.get_untracked() {
                    if surface == 0 {
                        crate::kit::startup::mark("video rendered");
                    }
                    if stream.render_logged.get_untracked() != token {
                        stream.render_logged.set(token);
                        log::info!("iptv player {surface} {}: {token}", kind.wire());
                    }
                    if crate::host::video_under_page() {
                        stream.rendered.set(Some(token));
                    }
                }
                return;
            }
            PlayerEvent::PictureLost { token } => {
                if stream.rendered.get_untracked() == Some(token) {
                    stream.rendered.set(None);
                }
                return;
            }
            PlayerEvent::State(state) => {
                crate::playback::player::on_state(ui, surface, state);
                state.name().to_owned()
            }
            PlayerEvent::Size { width, height } => {
                stream.size.set(Some((width as u32, height as u32)));
                if surface == 0 {
                    crate::kit::startup::mark("video size");
                }
                format!("{width}×{height}")
            }
            PlayerEvent::Error { code, http } => {
                if crate::host::video_under_page() {
                    stream.rendered.set(None);
                }
                crate::playback::player::on_error(ui, surface, &code, http);
                format!("error {code}")
            }
        };
        self.report(surface, kind, status);
    }
}
