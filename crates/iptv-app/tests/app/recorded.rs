//! State a test records itself (a batch observer's, a fake's) and reads
//! only by waiting for it.
//!
//! What an observer records comes in when the test applies the app's
//! batches, which the app sends when its workers get to them; a read right
//! after an action can still see the state from before it (#792). So a
//! [`Recorded`] has no plain read: a test waits until what it needs was
//! recorded ([`Recorded::wait`], [`Recorded::run_until`]) and asserts on the
//! copy that wait returns, or checks that something was never recorded
//! ([`Recorded::never`]) once a wait acknowledged the transition.

use crate::Headless;
use crate::personalization::step;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// State a test records itself, read only by waiting (see the module).
pub(crate) struct Recorded<T>(Arc<Mutex<T>>);

impl<T> Clone for Recorded<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Default> Default for Recorded<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Recorded<T> {
    fn state(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records: for the observer or fake that fills it.
    pub(crate) fn record(&self, change: impl FnOnce(&mut T)) {
        change(&mut self.state());
    }

    /// Panics with `what` (and what was recorded) if `happened` holds now:
    /// for checking, after a wait acknowledged a transition, that something
    /// was not recorded. To read what an action recorded, wait for it.
    #[track_caller]
    pub(crate) fn never(&self, what: &str, happened: impl FnOnce(&T) -> bool)
    where
        T: std::fmt::Debug,
    {
        let state = self.state();
        assert!(!happened(&state), "{what}: {:?}", *state);
    }
}

impl<T: Clone> Recorded<T> {
    /// Waits until `done` holds for what was recorded (the app's clock
    /// fixed, as [`Headless::wait_outside`]), `timeout` at most; then what
    /// was recorded, to assert on.
    #[track_caller]
    pub(crate) fn wait(
        &self,
        app: &mut Headless,
        what: &str,
        timeout: Duration,
        mut done: impl FnMut(&T) -> bool,
    ) -> T {
        step(app.wait_outside(what, timeout, || done(&self.state())));
        self.state().clone()
    }

    /// Whether `done` already holds once the batches the app sent so far
    /// are applied (a wait of no time): for choosing whether to move app
    /// time before a [`Recorded::wait`], never to assert.
    pub(crate) fn holds(&self, app: &mut Headless, mut done: impl FnMut(&T) -> bool) -> bool {
        app.wait_outside("recorded state", Duration::ZERO, || done(&self.state()))
            .is_ok()
    }

    /// Moves the app's clock until `done` holds for what was recorded,
    /// `max_app_time` at most, as [`Headless::run_until`]; then what was
    /// recorded, to assert on.
    #[track_caller]
    pub(crate) fn run_until(
        &self,
        app: &mut Headless,
        what: &str,
        max_app_time: Duration,
        done: impl Fn(&T) -> bool,
    ) -> T {
        step(app.run_until(what, max_app_time, |_| done(&self.state())));
        self.state().clone()
    }
}
