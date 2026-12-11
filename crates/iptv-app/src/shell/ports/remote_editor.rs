//! Live shell port for `RemoteEditorStore`.

use std::rc::Rc;

use iptv_nav::{Action, Context, Press, RemoteKey};
use iptv_presentation::capabilities::Keys;
use iptv_runtime::Runtime;
use iptv_settings::{KeyBinding, Target, Value, keys};
use nsh_core::prelude::untracked;

use crate::stores::remote_editor::RemoteEditorPort;

/// Live implementation of [`RemoteEditorPort`] backed by an explicit [`Runtime`].
pub(crate) struct LiveRemoteEditorPort {
    runtime: Rc<Runtime>,
}

impl LiveRemoteEditorPort {
    pub(crate) fn new(runtime: Rc<Runtime>) -> Self {
        Self { runtime }
    }
}

impl RemoteEditorPort for LiveRemoteEditorPort {
    fn saved_bindings(&self) -> Vec<KeyBinding> {
        self.runtime
            .settings()
            .key_bindings(keys::KEY_OVERRIDES, &Target::Global)
            .to_vec()
    }

    fn save_bindings(&self, bindings: Vec<KeyBinding>) {
        if let Err(e) = self
            .runtime
            .set_setting(keys::KEY_OVERRIDES.as_str(), Value::KeyBindings(bindings))
        {
            log::warn!("iptv remote: {e}");
        }
    }

    fn resolve_effective(&self, context: Context, key: RemoteKey, press: Press) -> Option<Action> {
        crate::shell::keymap::keymap_for(&self.saved_bindings(), self.record_offered())
            .resolve(context, key, press)
    }

    fn record_offered(&self) -> bool {
        untracked(crate::wiring::capabilities::record_now).offered()
    }

    fn strip_offered(&self) -> bool {
        crate::shell::keymap::strip_offered()
    }

    fn keys_now(&self) -> Keys {
        crate::shell::input::keys_now().unwrap_or(Keys::Remote)
    }

    fn long_press(&self) -> bool {
        crate::shell::input::long_press()
    }

    fn holds(&self, key: RemoteKey) -> bool {
        crate::shell::input::holds(key)
    }
}
