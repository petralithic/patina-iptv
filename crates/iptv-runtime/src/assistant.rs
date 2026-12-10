//! Offline inspection and opt-in model requests for Sports rule authoring.

mod inspect;
#[cfg(feature = "native")]
mod model;

#[cfg(feature = "native")]
pub use crate::sports::assistant::inspect_catalog;
pub use inspect::Inspection;
use inspect::RedactedPrompt;
pub(crate) use inspect::{MAX_SAMPLES, Redactor};
#[cfg(feature = "native")]
pub use model::ModelClient;

use std::fmt;
use std::io::Read;

use iptv_core::sports::profile::{
    MAX_FIELD_BYTES, MAX_OFFSET_MINUTES, MAX_PATTERN_BYTES, MAX_PROFILE_BYTES, MAX_PROFILE_RULES,
    PROFILE_SCHEMA_V0, RuleAction, SourceProfile,
};

/// Assistant failures contain no network payload, profile text or credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssistantError {
    /// No usable key was supplied.
    InvalidKey,
    /// The platform key broker is unavailable.
    CredentialStore,
    /// The existing library could not be inspected.
    Library,
    /// Inspection requires access to a locally protected library.
    Locked,
    /// The local request could not be safely exported.
    Redacted,
    /// The service is not reachable or returned an error.
    ModelUnavailable,
    /// A response or profile failed the bounded v0 schema checks.
    InvalidProfile,
}

impl fmt::Display for AssistantError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidKey => "Enter a valid model API key.",
            Self::CredentialStore => "Secure credential storage is unavailable.",
            Self::Library => "The Patina library could not be inspected.",
            Self::Locked => "This library has parental restrictions.",
            Self::Redacted => "This request could not be anonymized.",
            Self::ModelUnavailable => "The model request failed.",
            Self::InvalidProfile => "The profile is invalid or exceeds a size limit.",
        })
    }
}

impl std::error::Error for AssistantError {}

/// Reads a bounded v0 profile for the desktop check stub.
///
/// This checks profile shape and size. The profile engine validates regex
/// compilation and backtests rules against local data before use.
pub fn read_profile(input: impl Read) -> Result<SourceProfile, AssistantError> {
    let mut bytes = Vec::new();
    input
        .take((MAX_PROFILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| AssistantError::InvalidProfile)?;
    if bytes.len() > MAX_PROFILE_BYTES {
        return Err(AssistantError::InvalidProfile);
    }
    let profile: SourceProfile =
        serde_json::from_slice(&bytes).map_err(|_| AssistantError::InvalidProfile)?;
    let mut ids = std::collections::BTreeSet::new();
    if profile.schema != PROFILE_SCHEMA_V0
        || profile.rules.len() > MAX_PROFILE_RULES
        || profile.rules.iter().any(|rule| {
            use RuleAction::*;
            let bounded = |field: &str| !field.trim().is_empty() && field.len() <= MAX_FIELD_BYTES;
            !bounded(&rule.id)
                || !ids.insert(&rule.id)
                || [&rule.scope.channel_group, &rule.scope.guide_id]
                    .into_iter()
                    .flatten()
                    .any(|field| !bounded(field))
                || match &rule.action {
                    Marker { token, .. } => !bounded(token),
                    Filler { pattern }
                    | ChannelClass { pattern, .. }
                    | Title { pattern }
                    | NextGame { pattern } => {
                        pattern.is_empty() || pattern.len() > MAX_PATTERN_BYTES
                    }
                    TimeOffset { minutes } => minutes.unsigned_abs() > MAX_OFFSET_MINUTES as u16,
                    Alias { spelling, team } => !bounded(spelling) || !bounded(&team.0),
                    Pin {
                        event,
                        channel,
                        incarnation,
                    } => !bounded(&event.0) || !bounded(channel) || !bounded(incarnation),
                    UnmarkedReplay { .. } => false,
                }
        })
    {
        return Err(AssistantError::InvalidProfile);
    }
    Ok(profile)
}

/// A locally prepared model request tied to its catalog read authorization.
pub struct PreparedRequest {
    inspection: Inspection,
    prompt: RedactedPrompt,
    authority: Box<dyn Fn() -> bool + Send + Sync>,
}

impl PreparedRequest {
    pub(crate) fn new(
        inspection: Inspection,
        prompt: RedactedPrompt,
        authority: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            inspection,
            prompt,
            authority: Box::new(authority),
        }
    }

    /// The reviewed text after local credential and address checks.
    pub fn prompt(&self) -> &str {
        self.prompt.as_str()
    }

    /// Whether this request may still be sent under its original local access.
    pub fn is_current(&self) -> bool {
        (self.authority)()
    }

    /// The redacted sample included in this request.
    pub fn inspection(&self) -> &Inspection {
        &self.inspection
    }
}

impl crate::Runtime {
    /// Runs an explicit assistant action on this catalog owner's native worker.
    #[cfg(feature = "native")]
    pub async fn run_assistant_task<T: Send + 'static>(
        &self,
        task: impl std::future::Future<Output = Result<T, AssistantError>> + Send + 'static,
    ) -> Result<T, AssistantError> {
        let services = self.services();
        let current = services.clone();
        let pending = services.spawn(async move {
            if !current.is_current() {
                return Err(AssistantError::Library);
            }
            task.await
        });
        pending.await.map_err(|_| AssistantError::Library)?
    }

    /// Captures a fresh administrative grant for a credential operation.
    #[cfg(feature = "native")]
    pub async fn assistant_admin_authority(
        &self,
    ) -> Result<impl Fn() -> bool + Clone + Send + Sync + use<>, AssistantError> {
        use std::sync::atomic::Ordering;

        self.parental_refresh_targets(Vec::new())
            .await
            .map_err(|_| AssistantError::Library)?;
        let has_pin = self.parental_has_pin();
        let snapshot = self.parental_snapshot();
        let current = self.assistant_authority();
        let admissible = move || {
            current()
                && snapshot.policy_current()
                && snapshot.epoch.load(Ordering::SeqCst) == snapshot.at
                && snapshot.settings_epoch.load(Ordering::SeqCst) == snapshot.settings_at
                && (!has_pin
                    || snapshot.access.granted(
                        &iptv_core::parental::Target::settings(),
                        crate::parental::now_ms(),
                    ))
        };
        if admissible() {
            Ok(admissible)
        } else {
            Err(AssistantError::Locked)
        }
    }

    /// Whether the current catalog owner still admits work.
    pub fn assistant_authority(&self) -> impl Fn() -> bool + Clone + Send + Sync + use<> {
        let services = self.services();
        move || services.is_current()
    }
}
