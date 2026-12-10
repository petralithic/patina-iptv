//! Local inspection for the Sports matching authoring tools.

use iptv_core::sports::{Interval, WatchStatus, profile::BacktestReport};
use iptv_library::inspection::{ChannelRef, SportsEvidence, TimeWindow};
use iptv_store_sqlite::Store;
use zeroize::Zeroizing;

use super::{SportsSnapshot, directory, source_query};
#[cfg(feature = "native")]
use super::{fixture_links, fixtures, local};
use crate::Runtime;
use crate::assistant::{AssistantError, Inspection, RedactedPrompt};
use crate::inspection::{InspectionControl, InspectionError, authorized_query};

fn evidence(
    store: &Store,
    window: Interval,
    now: i64,
) -> iptv_store_sqlite::Result<Result<SportsEvidence, InspectionError>> {
    let bounds = TimeWindow {
        from: window.start(),
        to: window.end(),
    };
    store.sports_evidence(
        &source_query(),
        bounds,
        now,
        None,
        directory::is_sports_listing,
    )
}

fn samples(
    store: &Store,
    evidence: &SportsEvidence,
    snapshot: &SportsSnapshot,
) -> Result<Inspection, AssistantError> {
    let unresolved = snapshot.events.iter().filter(|event| {
        snapshot.fixture_event_keys().contains(&event.key)
            && !snapshot.options.iter().any(|option| {
                option.option.event == event.key && option.option.status == WatchStatus::Confirmed
            })
    });
    Inspection::from_evidence(store, evidence, unresolved, &BacktestReport::default())
}

#[cfg(feature = "native")]
/// Inspects an existing, unlocked library and already cached fixture observations.
pub fn inspect_catalog(
    directory: &std::path::Path,
    key: &crate::model::DatabaseKey,
    now: i64,
) -> Result<Inspection, AssistantError> {
    let store = Store::open_encrypted_inspector(&directory.join("iptv.sqlite"), key)
        .map_err(|_| AssistantError::Library)?;
    if store
        .parental_credential()
        .map_err(|_| AssistantError::Library)?
        .is_some()
    {
        return Err(AssistantError::Locked);
    }
    let window = assistant_window(now)?;
    let evidence = evidence(&store, window, now)
        .map_err(|_| AssistantError::Library)?
        .map_err(|_| AssistantError::Library)?;
    let (mut snapshot, _) = local::project(
        SportsEvidence {
            airings: evidence.airings.clone(),
            channels: Vec::new(),
            complete: evidence.complete,
            stale: evidence.stale,
            follows: Vec::new(),
        },
        window,
        now,
        |dismissal| store.sports_dismissed(dismissal),
    )
    .map_err(|_| AssistantError::Library)?;
    snapshot.window = Some(window);
    snapshot.fixture_approvals = store
        .sports_fixture_approvals()
        .map_err(|_| AssistantError::Library)?;
    if fixture_cache_allowed(directory) {
        fixture_links::project(
            &mut snapshot,
            fixtures::inspection_observations(directory, window, now),
            now,
        );
    }
    samples(&store, &evidence, &snapshot)
}

#[cfg(feature = "native")]
fn fixture_cache_allowed(directory: &std::path::Path) -> bool {
    use std::io::Read;
    let Ok(settings) = std::fs::File::open(directory.join("settings.json")) else {
        return false;
    };
    let mut document = String::new();
    if settings
        .take(1024 * 1024)
        .read_to_string(&mut document)
        .is_err()
    {
        return false;
    }
    iptv_settings::Settings::from_json(&document).is_ok_and(|(settings, _)| {
        crate::settings::flag(&settings, iptv_settings::keys::SPORTS_ESPN_FIXTURES)
    })
}

fn assistant_window(now: i64) -> Result<Interval, AssistantError> {
    Interval::new(
        now.saturating_sub(12 * 3_600),
        now.saturating_add(24 * 3_600),
    )
    .ok_or(AssistantError::Library)
}

impl Runtime {
    /// Reads the minimum authorized Sports data for an explicit assistant request.
    ///
    /// Both the prompt and sample are redacted on the analysis lane. The caller
    /// can preview the redacted request before passing it to the model client.
    pub async fn assistant_inspection(
        &self,
        prompt: Zeroizing<String>,
        now: i64,
    ) -> Result<(Inspection, RedactedPrompt), AssistantError> {
        let window = assistant_window(now)?;
        let snapshot = self
            .query_sports(window, now, InspectionControl::default())
            .await
            .map_err(|_| AssistantError::Library)?;
        authorized_query(
            self,
            InspectionControl::default(),
            self.parental_snapshot(),
            move |store| {
                let evidence = match evidence(store, window, now)? {
                    Ok(evidence) => evidence,
                    Err(error) => return Ok(Err(error)),
                };
                let channels = evidence
                    .airings
                    .iter()
                    .map(|airing| airing.channel.clone())
                    .collect::<Vec<_>>();
                let outcome = samples(store, &evidence, &snapshot)
                    .and_then(|sample| Ok((sample, RedactedPrompt::from_catalog(store, &prompt)?)));
                Ok(Ok((outcome, channels)))
            },
            |(_, channels): &(_, Vec<ChannelRef>)| channels.clone(),
        )
        .await
        .map_err(|_| AssistantError::Library)?
        .0
    }
}
