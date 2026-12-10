//! Read-only, window-local team marks shared by the native and TSX guides.

use std::collections::BTreeMap;
use std::rc::Rc;

use iptv_core::sports::TeamKey;
use iptv_presentation::sports::RowKey;
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct TeamArtwork(Signal<BTreeMap<TeamKey, Mark>>);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) team: TeamKey,
    pub(crate) data: Rc<str>,
}

impl TeamArtwork {
    pub(crate) fn provide(logos: Signal<BTreeMap<TeamKey, Mark>>) {
        provide_context(Self(logos));
    }

    pub(crate) fn current() -> Option<Self> {
        use_context()
    }

    pub(crate) fn logo(self, row: &RowKey) -> Option<Rc<str>> {
        let RowKey::Team(team) = row else {
            return None;
        };
        self.0
            .with(|logos| logos.get(team).map(|mark| Rc::clone(&mark.data)))
    }
}
