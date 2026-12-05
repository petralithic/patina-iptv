//! Live settings reads for playback input.

use std::{rc::Rc, sync::Arc};

use iptv_runtime::{Runtime, model::StreamPurpose};
use iptv_settings::{Settings, keys};

use crate::playback::player_keys::PendingCastIntents;

pub(crate) fn settings() -> Arc<Settings> {
    crate::wiring::settings::get()
}

pub(crate) fn info_on_switch() -> bool {
    crate::wiring::settings::flag(keys::INFO_ON_SWITCH)
}

pub(crate) fn choice(key: keys::EnumKey) -> &'static str {
    crate::wiring::settings::choice(key)
}

struct LivePendingCastIntents(Rc<Runtime>);

impl PendingCastIntents for LivePendingCastIntents {
    fn next_intent(&self) {
        self.0.next_cast_intent();
    }

    fn cancel_resolution(&self) {
        self.0.cancel_stream_resolution(StreamPurpose::Cast);
    }

    fn cancel_native(&self) {
        self.0.cancel_pending_native_cast();
    }
}

pub(crate) fn cast_intents() -> Box<dyn PendingCastIntents> {
    Box::new(LivePendingCastIntents(
        crate::wiring::runtime_owner::runtime(),
    ))
}
