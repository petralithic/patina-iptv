//! Live settings and pending cast operations used by playback input.

use std::sync::Arc;

use iptv_runtime::model::StreamPurpose;
use iptv_settings::{Settings, keys};

pub(crate) fn settings() -> Arc<Settings> {
    crate::wiring::settings::get()
}

pub(crate) fn info_on_switch() -> bool {
    crate::wiring::settings::flag(keys::INFO_ON_SWITCH)
}

pub(crate) fn choice(key: keys::EnumKey) -> &'static str {
    crate::wiring::settings::choice(key)
}

pub(crate) fn cancel_pending_cast() {
    let runtime = crate::wiring::runtime_owner::runtime();
    runtime.next_cast_intent();
    runtime.cancel_stream_resolution(StreamPurpose::Cast);
    runtime.cancel_pending_native_cast();
}
