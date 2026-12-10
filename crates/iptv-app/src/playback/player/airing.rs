//! Binds an admitted Sports selection to the player publication that used it.

use iptv_core::{playback::PlaySource, sports::WatchOption};
use iptv_guide::playback::{Resolution, ResolutionAuthority};
use iptv_presentation::playback_health::Phase;
use iptv_runtime::sports::SportsOption;
use nsh_core::prelude::*;

use super::{Stream, clock, target};
use crate::Playback;

/// The effective provider descriptor used before the relay rewrites a source.
/// Keep it in the playback layer, where it can be compared without exposing it
/// in Sports data.
pub(super) struct OpenIdentity {
    authority: ResolutionAuthority,
    input: PlaySource,
    opened_at: i64,
}

impl OpenIdentity {
    pub(super) fn new(authority: ResolutionAuthority, input: PlaySource) -> Self {
        let schedule = crate::wiring::runtime_owner::schedule();
        let opened_at = if schedule.follows_wall_clock() {
            crate::kit::clock::wall_unix()
        } else {
            iptv_core::guide::unix_of(&*schedule, crate::kit::clock::now_minute_in(&*schedule))
        };
        Self {
            authority,
            input,
            opened_at,
        }
    }
}

#[derive(Clone)]
pub(super) struct SportsAttempt {
    pub(super) choice: SportsOption,
    pub(super) playback: Playback,
}

impl SportsAttempt {
    pub(super) fn new(choice: SportsOption, playback: Playback) -> Self {
        Self { choice, playback }
    }
}

#[derive(Default)]
pub(super) struct AiringPlayback {
    session: u64,
    identity: Option<OpenIdentity>,
    event: Option<SportsAttempt>,
}

impl AiringPlayback {
    pub(super) fn start(&mut self, session: u64) {
        *self = Self {
            session,
            ..Self::default()
        };
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn published(&mut self, session: u64, identity: Option<OpenIdentity>) {
        if self.session != session {
            self.start(session);
        }
        self.identity = identity;
    }

    pub(super) fn set_event(&mut self, attempt: SportsAttempt) {
        self.event = Some(attempt);
    }
}

pub(super) fn attempt(stream: Stream, session: u64) -> Option<SportsAttempt> {
    stream.airing.with(|state| {
        state
            .event
            .as_ref()
            .filter(|_| state.session == session)
            .cloned()
    })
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

fn supports_direct_reuse(
    bound: Option<(&WatchOption, Playback)>,
    option: &WatchOption,
    playback: Playback,
    opened_at: i64,
) -> bool {
    match bound {
        Some((current, mode)) => mode == playback && same_event(current, option),
        None => playback == Playback::Live && option.airing.contains(opened_at),
    }
}

pub(crate) fn sports_event_playing(ui: Owner, option: &WatchOption) -> Option<Playback> {
    let stream = crate::root::player::try_player(ui)?.main();
    let session = ready_session(stream)?;
    let (_, mode) = target(ui, 0)?;
    stream.airing.with(|state| {
        let event = state.event.as_ref()?;
        (state.session == session
            && same_event(&event.choice.option, option)
            && mode == event.playback)
            .then_some(event.playback)
    })
}

pub(crate) fn mark_sports_event(ui: Owner, choice: SportsOption, playback: Playback) {
    if let Some(player) = crate::root::player::try_player(ui) {
        let stream = player.main();
        if let Some(session) = ready_session(stream) {
            stream.airing.with(|state| {
                if state.session == session {
                    state.set_event(SportsAttempt::new(choice, playback));
                }
            });
        }
    }
}

/// Reuse requires the same effective stream and evidence that the current
/// session was opened for this airing. A recycled slot can keep its locator.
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
                    && supports_direct_reuse(
                        state
                            .event
                            .as_ref()
                            .map(|event| (&event.choice.option, event.playback)),
                        option,
                        playback,
                        open.opened_at,
                    )
            }
            // An async portal locator can produce a different stream on the
            // next request. Only promote the already verified event/session.
            Some(Resolution::StalkerLink(_)) | None => state.event.as_ref().is_some_and(|event| {
                event.playback == playback && same_event(&event.choice.option, option)
            }),
            Some(Resolution::Unavailable(_)) => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{same_event, supports_direct_reuse};
    use crate::Playback;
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

    #[test]
    fn a_recycled_locator_cannot_keep_the_previous_game_session() {
        let earlier = option();
        let mut next = option();
        next.event = EventKey("next-generated-game".into());
        next.airing = Interval::new(100, 200).unwrap();

        assert!(!supports_direct_reuse(
            Some((&earlier, Playback::Live)),
            &next,
            Playback::Live,
            150
        ));
        assert!(!supports_direct_reuse(None, &next, Playback::Live, 99));
        assert!(supports_direct_reuse(None, &next, Playback::Live, 100));
        assert!(supports_direct_reuse(
            Some((&next, Playback::Live)),
            &next,
            Playback::Live,
            150
        ));
    }
}
