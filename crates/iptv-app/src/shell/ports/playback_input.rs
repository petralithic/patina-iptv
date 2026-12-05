//! Live settings reads for playback input.

use std::sync::Arc;

use iptv_settings::{Settings, keys};

pub(crate) fn settings() -> Arc<Settings> {
    crate::wiring::settings::get()
}

pub(crate) fn info_on_switch() -> bool {
    crate::wiring::settings::flag(keys::INFO_ON_SWITCH)
}
