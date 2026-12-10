//! Local inspection for the Sports matching authoring tools.

use std::collections::BTreeSet;

use iptv_core::sports::{Interval, WatchStatus, profile::BacktestReport};
use iptv_library::inspection::{ChannelRef, SportsEvidence, TimeWindow};
use iptv_store_sqlite::Store;
use zeroize::Zeroizing;

use super::{SportsSnapshot, directory, retrieval::Retrieval, source_query};
#[cfg(feature = "native")]
use super::{fixture_links, fixtures, local};
use crate::Runtime;
use crate::assistant::{AssistantError, Inspection, MAX_SAMPLES, PreparedRequest, Redactor};
use crate::inspection::{InspectionControl, InspectionError, authorized_query};

fn evidence(
    store: &Store,
    window: Interval,
    now: i64,
    retrieval: &Retrieval<'_>,
) -> iptv_store_sqlite::Result<Result<SportsEvidence, InspectionError>> {
    let bounds = TimeWindow {
        from: window.start(),
        to: window.end(),
    };
    store.sports_evidence_with_descriptions(
        &source_query(),
        bounds,
        now,
        None,
        |title, category, start| retrieval.needs_description(title, category, start),
        |title, category, description, start| {
            directory::is_sports_listing(title, category)
                || retrieval.may_retain(title, category, description, start)
        },
    )
}

fn samples(
    redactor: &Redactor,
    evidence: &SportsEvidence,
    snapshot: &SportsSnapshot,
) -> Inspection {
    let unresolved = snapshot.events.iter().filter(|event| {
        snapshot.fixture_event_keys().contains(&event.key)
            && !snapshot.options.iter().any(|option| {
                option.option.event == event.key && option.option.status == WatchStatus::Confirmed
            })
    });
    redactor.inspection(evidence, unresolved, &BacktestReport::default())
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
    let observed = fixture_cache_allowed(directory)
        .then(|| fixtures::inspection_observations(directory, window, now));
    let retrieval = Retrieval::new(
        observed
            .iter()
            .flat_map(fixtures::Observations::fresh_records),
    );
    let evidence = evidence(&store, window, now, &retrieval)
        .map_err(|_| AssistantError::Library)?
        .map_err(|_| AssistantError::Library)?;
    let (mut snapshot, _) = local::project_with_fixtures(
        SportsEvidence {
            airings: evidence.airings.clone(),
            channels: Vec::new(),
            complete: evidence.complete,
            stale: evidence.stale,
            follows: Vec::new(),
        },
        window,
        now,
        &retrieval,
        |dismissal| store.sports_dismissed(dismissal),
    )
    .map_err(|_| AssistantError::Library)?;
    snapshot.window = Some(window);
    snapshot.fixture_approvals = store
        .sports_fixture_approvals()
        .map_err(|_| AssistantError::Library)?;
    if let Some(observed) = observed {
        fixture_links::project(&mut snapshot, observed, now);
    }
    Ok(samples(
        &Redactor::from_catalog(&store)?,
        &evidence,
        &snapshot,
    ))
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
    ) -> Result<PreparedRequest, AssistantError> {
        let window = assistant_window(now)?;
        let authorization = self.parental_snapshot();
        let snapshot = self
            .query_sports(window, now, InspectionControl::default())
            .await
            .map_err(|_| AssistantError::Library)?;
        let dependencies = authorization.clone();
        let owner = self.assistant_authority();
        authorized_query(
            self,
            InspectionControl::default(),
            authorization.clone(),
            move |store| {
                let evidence = match evidence(store, window, now, &Retrieval::new([]))? {
                    Ok(evidence) => evidence,
                    Err(error) => return Ok(Err(error)),
                };
                let channels = evidence
                    .airings
                    .iter()
                    .take(MAX_SAMPLES)
                    .map(|airing| airing.channel.clone())
                    .chain(
                        snapshot
                            .options
                            .iter()
                            .filter(|option| {
                                option.option.status == WatchStatus::Confirmed
                                    && snapshot.fixture_event_keys().contains(&option.option.event)
                            })
                            .filter_map(|option| {
                                let proof = option.proof().ok()?;
                                Some(proof.dismissal.channel.clone())
                            }),
                    )
                    .collect::<BTreeSet<_>>();
                let result = Redactor::from_catalog(store).and_then(|redactor| {
                    Ok((
                        samples(&redactor, &evidence, &snapshot),
                        redactor.prompt(&prompt)?,
                    ))
                });
                let mut grants = Vec::new();
                for channel in &channels {
                    grants.extend(crate::store_service::ParentalRepo::inspection_dependencies(
                        store,
                        &dependencies,
                        channel,
                    )?);
                }
                Ok(Ok((result, channels, grants)))
            },
            |(_, channels, _): &(_, BTreeSet<ChannelRef>, _)| channels.iter().cloned().collect(),
        )
        .await
        .map_err(|_| AssistantError::Library)
        .and_then(|(result, _, grants)| {
            let (inspection, prompt) = result?;
            Ok(PreparedRequest::new(inspection, prompt, move || {
                owner() && authorization.inspection_current(&grants)
            }))
        })
    }
}
