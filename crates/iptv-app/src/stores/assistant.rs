//! The current owner's temporary assistant key receiver UI state.

use iptv_import::CancelToken;
use nsh_core::prelude::*;

#[derive(Clone, PartialEq, Eq)]
enum Phase {
    Closed,
    Preparing,
    Waiting(String),
    Approval,
}

#[derive(Clone, Copy)]
pub(crate) struct AssistantPanel {
    phase: Signal<Phase>,
    cancel: Stored<Option<CancelToken>>,
}

impl AssistantPanel {
    pub(crate) fn new() -> Self {
        Self {
            phase: signal(Phase::Closed),
            cancel: stored(None),
        }
    }

    pub(crate) fn is_open(self) -> bool {
        self.phase.with(|phase| *phase != Phase::Closed)
    }

    pub(crate) fn close(self) -> bool {
        if let Some(cancel) = self.cancel.replace(None) {
            cancel.cancel();
        }
        let shown = self.phase.with_untracked(|phase| *phase != Phase::Closed);
        self.phase.set(Phase::Closed);
        shown
    }

    pub(crate) fn prepare(self) -> CancelToken {
        self.close();
        let stop = CancelToken::new();
        self.cancel.replace(Some(stop.clone()));
        self.phase.set(Phase::Preparing);
        stop
    }

    pub(crate) fn show_code(self, qr: String) {
        self.phase.set(Phase::Waiting(qr));
    }

    pub(crate) fn request_approval(self) {
        self.phase.set(Phase::Approval);
    }

    pub(crate) fn code(self) -> Option<String> {
        self.phase.with(|phase| match phase {
            Phase::Waiting(qr) => Some(qr.clone()),
            Phase::Closed | Phase::Preparing | Phase::Approval => None,
        })
    }
}
