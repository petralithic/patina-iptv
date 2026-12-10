//! Optional team directory with the fixture owner's consent and visibility.

use super::super::ProviderTeam;
use super::{Cache, DEADLINE, FixtureError, FixtureProvider, MAX_RECORDS, MAX_WAITERS, guarded};
use crate::store_service::Services;
use crate::time::Instant;
use futures_channel::oneshot;
use iptv_import::CancelToken;
use std::{cell::RefCell, future::Future, rc::Rc, sync::Arc, time::Duration};

const DIRECTORY_TTL: i64 = 24 * 60 * 60;
const DIRECTORY_BYTES: usize = 1024 * 1024;
const MAX_LOGOS_PER_TEAM: usize = 9;

type Outcome = Result<bool, FixtureError>;

#[derive(Default)]
pub(super) struct State {
    entry: Option<(i64, Arc<[ProviderTeam]>)>,
    flight: Option<Flight>,
    retry: Option<(i64, i64)>,
    unsupported: bool,
}

pub(super) struct Flight {
    ticket: u64,
    cancel: CancelToken,
    waiters: Vec<oneshot::Sender<Outcome>>,
}

struct Lease {
    cache: Rc<RefCell<super::State>>,
    ticket: u64,
    cancel: CancelToken,
}

enum Read {
    Cached,
    Joined(oneshot::Receiver<Outcome>),
    New {
        provider: Arc<dyn FixtureProvider>,
        lease: Lease,
    },
}

impl State {
    pub(super) fn retire(&mut self, purge: bool) -> Option<Flight> {
        if purge {
            self.entry = None;
            self.retry = None;
            self.unsupported = false;
        }
        self.flight.take()
    }

    fn teams(&self, now: i64) -> Option<Arc<[ProviderTeam]>> {
        self.entry
            .as_ref()
            .filter(|(at, _)| (0..DIRECTORY_TTL).contains(&now.saturating_sub(*at)))
            .map(|(_, teams)| Arc::clone(teams))
    }

    fn write(&mut self, result: Result<Vec<ProviderTeam>, FixtureError>, now: i64) -> Outcome {
        match result.and_then(bounded) {
            Ok(teams) => {
                self.entry = Some((now, Arc::from(teams)));
                self.retry = None;
                Ok(true)
            }
            Err(error) => {
                match &error {
                    FixtureError::Unsupported => self.unsupported = true,
                    FixtureError::Canceled => {}
                    FixtureError::RateLimited(delay) => {
                        let delay = i64::try_from(delay.as_secs()).unwrap_or(i64::MAX).max(60);
                        self.retry = Some((now, now.saturating_add(delay)));
                    }
                    _ => self.retry = Some((now, now.saturating_add(60))),
                }
                Err(error)
            }
        }
    }
}

pub(super) fn cancel(flight: Option<Flight>) {
    if let Some(flight) = flight {
        flight.cancel.cancel();
    }
}

impl Cache {
    pub(in crate::sports) fn team_directory(&self, now: i64) -> Arc<[ProviderTeam]> {
        let state = self.0.borrow();
        state
            .directory
            .teams(now)
            .filter(|_| state.consent && !state.denied)
            .unwrap_or_default()
    }

    pub(in crate::sports) fn refresh_directory(
        &self,
        now: i64,
        services: Services,
    ) -> impl Future<Output = Outcome> + use<> {
        let cache = self.clone();
        let revision = self.0.borrow().access_revision;
        async move {
            if !services.is_current() || cache.0.borrow().access_revision != revision {
                return Err(FixtureError::Canceled);
            }
            let result = match cache.admit_directory(now)? {
                Read::Cached => Ok(false),
                Read::Joined(reply) => reply.await.unwrap_or(Err(FixtureError::Canceled)),
                Read::New { provider, lease } => {
                    let cancel = lease.cancel.clone();
                    let worker = services.clone();
                    let deadline = Instant::now() + DEADLINE;
                    let result = services
                        .spawn(async move {
                            if !worker.is_current() || cancel.is_canceled() {
                                return Err(FixtureError::Canceled);
                            }
                            let request = provider.teams(cancel.clone());
                            guarded(&worker, &cancel, deadline, request).await
                        })
                        .await
                        .unwrap_or(Err(FixtureError::Transport));
                    lease.finish(&services, result, now)
                }
            };
            if result.is_ok() && cache.0.borrow().access_revision != revision {
                return Err(FixtureError::Canceled);
            }
            result
        }
    }

    fn admit_directory(&self, now: i64) -> Result<Read, FixtureError> {
        let mut state = self.0.borrow_mut();
        if !state.visible {
            return Err(FixtureError::Canceled);
        }
        let provider = state
            .provider
            .as_ref()
            .filter(|_| state.consent && !state.denied && !state.directory.unsupported)
            .cloned()
            .ok_or(FixtureError::Unsupported)?;
        if state.directory.teams(now).is_some() {
            return Ok(Read::Cached);
        }
        if let Some(flight) = state.directory.flight.as_mut() {
            if flight.waiters.len() == MAX_WAITERS {
                return Err(FixtureError::Busy);
            }
            let (send, recv) = oneshot::channel();
            flight.waiters.push(send);
            return Ok(Read::Joined(recv));
        }
        if let Some((attempted, retry)) = state.directory.retry
            && (attempted..retry).contains(&now)
        {
            return Err(FixtureError::RateLimited(Duration::from_secs(
                retry.saturating_sub(now) as u64,
            )));
        }

        state.next = state.next.wrapping_add(1);
        let ticket = state.next;
        let cancel = CancelToken::new();
        state.directory.flight = Some(Flight {
            ticket,
            cancel: cancel.clone(),
            waiters: Vec::new(),
        });
        Ok(Read::New {
            provider,
            lease: Lease {
                cache: Rc::clone(&self.0),
                ticket,
                cancel,
            },
        })
    }
}

impl Lease {
    fn take(&self, directory: &mut State) -> Option<Flight> {
        directory
            .flight
            .as_ref()
            .filter(|flight| flight.ticket == self.ticket)?;
        directory.flight.take()
    }

    fn finish(
        &self,
        services: &Services,
        result: Result<Vec<ProviderTeam>, FixtureError>,
        now: i64,
    ) -> Outcome {
        let (result, waiters) = {
            let mut state = self.cache.borrow_mut();
            let Some(flight) = self.take(&mut state.directory) else {
                return Err(FixtureError::Canceled);
            };
            let result = if services.is_current()
                && !self.cancel.is_canceled()
                && state.consent
                && state.visible
                && !state.denied
            {
                state.directory.write(result, now)
            } else {
                Err(FixtureError::Canceled)
            };
            (result, flight.waiters)
        };
        for waiter in waiters {
            let _ = waiter.send(result.clone());
        }
        result
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let flight = self.take(&mut self.cache.borrow_mut().directory);
        cancel(flight);
    }
}

fn bounded(teams: Vec<ProviderTeam>) -> Result<Vec<ProviderTeam>, FixtureError> {
    if teams.len() > MAX_RECORDS {
        return Err(FixtureError::LimitExceeded);
    }
    let mut remaining = DIRECTORY_BYTES;
    for team in &teams {
        if team.logos.len() > MAX_LOGOS_PER_TEAM {
            return Err(FixtureError::LimitExceeded);
        }
        for text in [
            team.provider.as_str(),
            team.team.key.0.as_str(),
            team.team.name.as_str(),
            team.team.initials.as_str(),
        ]
        .into_iter()
        .chain(team.logos.iter().flat_map(|logo| {
            [
                logo.team.0.as_str(),
                logo.href.as_str(),
                logo.variant.as_deref().unwrap_or(""),
            ]
        })) {
            remaining = remaining
                .checked_sub(text.len())
                .ok_or(FixtureError::LimitExceeded)?;
        }
    }
    Ok(teams)
}
