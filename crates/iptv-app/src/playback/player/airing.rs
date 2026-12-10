//! Binds an admitted Sports selection to the player publication that used it.

use std::rc::Rc;

use iptv_core::{playback::PlaySource, sports::WatchOption};
use iptv_guide::playback::{Resolution, ResolutionAuthority};
use iptv_presentation::playback_health::Phase;
use nsh_core::prelude::*;

use super::{Stream, clock, target};
use crate::{Playback, root::sports_tune::Guard};

/// The effective provider descriptor used before the relay rewrites a source.
/// Keep it in the playback layer, where it can be compared without exposing it
/// in Sports data.
pub(super) struct OpenIdentity {
    authority: ResolutionAuthority,
    input: PlaySource,
}

impl OpenIdentity {
    pub(super) fn new(authority: ResolutionAuthority, input: PlaySource) -> Self {
        Self { authority, input }
    }
}

#[derive(Default)]
pub(super) struct AiringPlayback {
    session: u64,
    guard: Option<Rc<Guard>>,
    identity: Option<OpenIdentity>,
    event: Option<(WatchOption, Playback)>,
}

impl AiringPlayback {
    pub(super) fn start(&mut self, session: u64, guard: Option<Guard>) {
        *self = Self {
            session,
            guard: guard.map(Rc::new),
            ..Self::default()
        };
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn published(&mut self, session: u64, identity: Option<OpenIdentity>) {
        if self.session != session {
            self.start(session, None);
        }
        self.identity = identity;
        if let Some(guard) = self.guard.take() {
            self.event = Some(guard.published());
        }
    }

    fn guard(&self, session: u64) -> Option<Rc<Guard>> {
        self.guard
            .as_ref()
            .filter(|_| self.session == session)
            .cloned()
    }
}

pub(super) fn check(ui: Owner, stream: Stream, surface: usize, session: u64) -> bool {
    let guard = stream.airing.with(|airing| airing.guard(session));
    let Some(guard) = guard else {
        return true;
    };
    if target(ui, surface).is_some_and(|(channel, playback)| guard.admits(channel, playback)) {
        return true;
    }
    // The selected airing fell out of eligibility while preparing its source.
    // No retry is allowed to publish this session as a channel-only tune.
    crate::wiring::runtime_owner::runtime().release_viewing(surface);
    super::fail(
        ui,
        surface,
        session,
        iptv_core::playback::ErrorKind::Unavailable,
        crate::kit::i18n::key("Channel unavailable").into(),
    );
    guard.rejected();
    false
}

pub(super) fn prepared(stream: Stream, session: u64) -> Option<(PlaySource, ResolutionAuthority)> {
    stream
        .airing
        .with(|airing| airing.guard(session))
        .map(|guard| guard.source())
}

pub(super) fn reject(stream: Stream, session: u64) {
    if let Some(guard) = stream.airing.with(|airing| airing.guard(session)) {
        guard.rejected();
    }
}

fn ready_session(stream: Stream) -> Option<u64> {
    let session = stream
        .health
        .with_untracked(|health| (*health.phase() == Phase::Playing).then(|| health.session()))?;
    stream.accepts_native(None).then_some(session)
}

fn same_event(left: &WatchOption, right: &WatchOption) -> bool {
    left.event == right.event && left.channel == right.channel && left.airing == right.airing
}

pub(crate) fn sports_event_playing(ui: Owner, option: &WatchOption) -> Option<Playback> {
    let stream = crate::root::player::try_player(ui)?.main();
    let session = ready_session(stream)?;
    let (_, mode) = target(ui, 0)?;
    stream.airing.with(|state| {
        let (current, playback) = state.event.as_ref()?;
        (state.session == session && same_event(current, option) && mode == *playback)
            .then_some(*playback)
    })
}

pub(crate) fn mark_sports_event(ui: Owner, option: WatchOption, playback: Playback) {
    if let Some(player) = crate::root::player::try_player(ui) {
        let stream = player.main();
        if let Some(session) = ready_session(stream) {
            stream.airing.with(|state| {
                if state.session == session {
                    state.event = Some((option, playback));
                }
            });
        }
    }
}

/// An existing guide session can be attached to a newly selected, verified
/// airing when its current effective direct stream is unchanged.
pub(crate) fn can_reuse_sports(
    ui: Owner,
    channel: usize,
    playback: Playback,
    authority: &ResolutionAuthority,
    option: &WatchOption,
) -> bool {
    if target(ui, 0) != Some((channel, playback)) {
        return false;
    }
    let Some(player) = crate::root::player::try_player(ui) else {
        return false;
    };
    let stream = player.main();
    let Some(session) = ready_session(stream) else {
        return false;
    };
    let owner = crate::wiring::runtime_owner::runtime();
    let schedule = owner.schedule();
    let resolution = if playback == Playback::Live {
        let Some((epg, local)) = iptv_guide::combined::epg_channel(&*schedule, channel) else {
            return false;
        };
        Some(epg.resolve_from(local, None, 0, clock(None)))
    } else {
        None
    };
    stream.airing.with(|state| {
        let Some(open) = state.identity.as_ref().filter(|_| state.session == session) else {
            return false;
        };
        if open.authority != *authority {
            return false;
        }
        match resolution {
            Some(Resolution::Play(mut source)) => {
                owner.apply_user_agent(&mut source.headers);
                source.allow_https_downgrade = owner.allows_https_downgrade();
                source == open.input
            }
            // An async portal locator can produce a different stream on the
            // next request. Only promote the already verified event/session.
            Some(Resolution::StalkerLink(_)) | None => state
                .event
                .as_ref()
                .is_some_and(|(current, mode)| *mode == playback && same_event(current, option)),
            Some(Resolution::Unavailable(_)) => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::same_event;
    use iptv_core::{
        live::Identity,
        sports::{EventKey, Interval, WatchOption, WatchStatus},
    };

    fn option() -> WatchOption {
        WatchOption {
            event: EventKey("generated-game".into()),
            channel: Identity {
                source: 1,
                incarnation: "generated-source".into(),
                channel: "generated-channel".into(),
            },
            airing: Interval::new(0, 100).unwrap(),
            revision: "first".into(),
            name: "Generated Sports".into(),
            status: WatchStatus::Confirmed,
        }
    }

    #[test]
    fn promotion_matches_the_exact_airing_and_incarnation() {
        let playing = option();
        let mut refreshed = option();
        refreshed.revision = "refreshed".into();
        assert!(same_event(&playing, &refreshed));
        refreshed.airing = Interval::new(100, 200).unwrap();
        assert!(!same_event(&playing, &refreshed));
        refreshed.airing = playing.airing;
        refreshed.channel.incarnation = "replacement".into();
        assert!(!same_event(&playing, &refreshed));
        refreshed.channel = playing.channel.clone();
        refreshed.event = EventKey("another-generated-game".into());
        assert!(!same_event(&playing, &refreshed));
    }
}
