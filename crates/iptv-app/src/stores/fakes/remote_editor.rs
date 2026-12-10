//! Fake `RemoteEditorPort` and store tests for [`RemoteEditorStore`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iptv_nav::remap::Field;
use iptv_nav::{Action, Context, Press, RemoteKey};
use iptv_presentation::capabilities::Keys;
use iptv_settings::KeyBinding;
use nsh_core::element::{Runtime, create_root};

use crate::stores::remote_editor::{RemoteEditorPort, RemoteEditorStore, RemoteStatus};

#[derive(Default)]
pub(crate) struct FakeRemoteEditorState {
    pub(crate) saved: RefCell<Vec<KeyBinding>>,
    pub(crate) calls: RefCell<Vec<String>>,
    pub(crate) save_calls: Cell<usize>,
    pub(crate) fail_resolve: Cell<bool>,
    pub(crate) fail_save: Cell<bool>,
    pub(crate) long_press: Cell<bool>,
    /// Not a TV: the recently watched strip is not offered.
    pub(crate) no_strip: Cell<bool>,
}

pub(crate) struct FakeRemoteEditorPort {
    pub(crate) state: Rc<FakeRemoteEditorState>,
}

impl RemoteEditorPort for FakeRemoteEditorPort {
    fn saved_bindings(&self) -> Vec<KeyBinding> {
        self.state
            .calls
            .borrow_mut()
            .push("saved_bindings".to_owned());
        self.state.saved.borrow().clone()
    }

    fn save_bindings(&self, bindings: Vec<KeyBinding>) {
        self.state
            .calls
            .borrow_mut()
            .push(format!("save_bindings({})", bindings.len()));
        if !self.state.fail_save.get() {
            *self.state.saved.borrow_mut() = bindings;
        }
        self.state.save_calls.set(self.state.save_calls.get() + 1);
    }

    fn resolve_effective(
        &self,
        _context: Context,
        _key: RemoteKey,
        _press: Press,
    ) -> Option<Action> {
        self.state
            .calls
            .borrow_mut()
            .push("resolve_effective".to_owned());
        if self.state.fail_resolve.get() {
            None
        } else {
            Some(Action::Select)
        }
    }

    fn record_offered(&self) -> bool {
        true
    }

    fn strip_offered(&self) -> bool {
        !self.state.no_strip.get()
    }

    fn keys_now(&self) -> Keys {
        Keys::Remote
    }

    fn long_press(&self) -> bool {
        self.state.long_press.get()
    }

    fn holds(&self, _key: RemoteKey) -> bool {
        self.state.long_press.get()
    }
}

#[test]
fn remote_editor_open_capture_save_reset_and_close() {
    let rt = Runtime::default();
    let _entered = rt.enter();
    let state = Rc::new(FakeRemoteEditorState::default());
    state.long_press.set(true);
    let (owner, store) = create_root(|| {
        RemoteEditorStore::new(FakeRemoteEditorPort {
            state: Rc::clone(&state),
        })
    });

    assert!(!store.is_open());
    assert_eq!(store.keys_kind(), Keys::Remote);
    assert!(store.fields().contains(&Field::Press));

    store.open();
    assert!(store.is_open());
    assert!(!store.capturing());
    assert!(store.snapshot().is_some());
    assert_eq!(
        store.status(),
        Some(RemoteStatus::Binding {
            effective: Some(Action::Select),
            custom: false,
        })
    );

    // Activate Capture field -> enters capturing mode -> capture(Menu) records key.
    store.activate(Field::Capture);
    assert!(store.capturing());
    assert_eq!(store.status(), Some(RemoteStatus::Capturing));
    store.capture(RemoteKey::Menu);
    assert!(!store.capturing());
    assert_eq!(store.snapshot().unwrap().key, RemoteKey::Menu);

    // Activate Save -> persists binding through port::save_bindings.
    store.activate(Field::Save);
    assert!(state.save_calls.get() >= 1);
    assert!(!state.saved.borrow().is_empty());

    // on_settings_changed bumps revision without closing.
    store.on_settings_changed();
    assert!(store.is_open());

    // Back closes editor.
    assert!(store.back());
    assert!(!store.is_open());

    owner.dispose();
}

#[test]
fn remote_editor_unresolved_binding_and_failed_save_paths() {
    let rt = Runtime::default();
    let _entered = rt.enter();
    let state = Rc::new(FakeRemoteEditorState::default());
    state.fail_resolve.set(true);
    state.fail_save.set(true);
    let (owner, store) = create_root(|| {
        RemoteEditorStore::new(FakeRemoteEditorPort {
            state: Rc::clone(&state),
        })
    });

    store.open();
    assert_eq!(
        store.status(),
        Some(RemoteStatus::Binding {
            effective: None,
            custom: false,
        })
    );
    store.activate(Field::Capture);
    store.capture(RemoteKey::Menu);
    store.activate(Field::Save);
    assert!(state.save_calls.get() >= 1);
    assert!(state.saved.borrow().is_empty());
    assert_eq!(
        store.status(),
        Some(RemoteStatus::Binding {
            effective: None,
            custom: false,
        })
    );

    owner.dispose();
}

/// The editor offers "Recently watched strip" only where the strip opens
/// (a TV), as it offers Record only where recording is (#770).
#[test]
fn remote_editor_offers_the_strip_only_where_it_opens() {
    let rt = Runtime::default();
    let _entered = rt.enter();
    let offered = |no_strip: bool| {
        let state = Rc::new(FakeRemoteEditorState::default());
        state.no_strip.set(no_strip);
        let (owner, store) = create_root(|| {
            RemoteEditorStore::new(FakeRemoteEditorPort {
                state: Rc::clone(&state),
            })
        });
        store.open();
        while store.snapshot().unwrap().context != Context::Player {
            store.activate(Field::Context);
        }
        let mut seen = Vec::new();
        for _ in 0..80 {
            store.activate(Field::Action);
            seen.push(store.snapshot().unwrap().action);
        }
        owner.dispose();
        seen.contains(&Action::ShowRecent)
    };
    assert!(offered(false), "on a TV");
    assert!(!offered(true), "off a TV");
}
