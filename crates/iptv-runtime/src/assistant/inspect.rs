//! Emits only bounded, redacted display fields and derived metrics.

use iptv_core::sports::{Event, profile::BacktestReport};
use iptv_library::inspection::{SportsAiring, SportsEvidence};
use iptv_providers::{
    Secret,
    model::{EmbyAuth, SourceConfig, StreamLocator},
};
use iptv_store_sqlite::Store;
use serde::Serialize;
use zeroize::Zeroizing;

use super::AssistantError;

const MAX_SAMPLES: usize = 48;
const MAX_DISPLAY_BYTES: usize = 256;
const MAX_TRANSCRIPT_BYTES: usize = 1024;

/// An export assembled from the Sports inspection lane. Fields are private so
/// data cannot bypass the redactor on the way to a model or the desktop CLI.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Inspection {
    samples: Vec<Sample>,
    unresolved_fixtures: Vec<Fixture>,
    rule_stats: Vec<RuleStats>,
}

#[derive(Clone, Debug, Serialize)]
struct Sample {
    channel: String,
    title: String,
    starts_at: i64,
}

#[derive(Clone, Debug, Serialize)]
struct Fixture {
    league: String,
    teams: Vec<String>,
    kickoff: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
struct RuleStats {
    rule_id: String,
    explained: u32,
    contradicted: u32,
    ambiguous: u32,
    fixtures_explained: u32,
    fixtures_eligible: u32,
}

impl Inspection {
    pub(crate) fn from_evidence<'a>(
        store: &Store,
        evidence: &SportsEvidence,
        unresolved: impl Iterator<Item = &'a Event>,
        stats: &BacktestReport,
    ) -> Result<Self, AssistantError> {
        let redactor = Redactor::from_catalog(store)?;
        let mut samples = Vec::new();
        for airing in evidence.airings.iter().take(MAX_SAMPLES) {
            let Some(row) = store
                .channel(airing.channel.source, &airing.channel.content)
                .map_err(|_| AssistantError::Library)?
            else {
                continue;
            };
            let mut stream = Redactor(Vec::new());
            match row.channel.stream {
                StreamLocator::Url {
                    url,
                    headers,
                    properties,
                } => {
                    stream.address(&url);
                    for (_, value) in headers.into_iter().chain(properties) {
                        stream.secret(&value);
                        if let Some((_, credential)) = value.split_once(' ') {
                            stream.secret(credential);
                        }
                    }
                }
                StreamLocator::Stalker { cmd, .. } => {
                    stream.secret(&cmd);
                    for item in cmd.split_whitespace() {
                        stream.address(item);
                    }
                }
                StreamLocator::Xtream { .. } | StreamLocator::Emby { .. } => {}
            }
            if let Some(url) = row.channel.catch_up.and_then(|catch_up| catch_up.source) {
                stream.address(&url);
            }
            if let Some(sample) = redactor.sample(airing)
                && stream.field(&sample.channel, MAX_DISPLAY_BYTES).is_some()
                && stream.field(&sample.title, MAX_DISPLAY_BYTES).is_some()
            {
                samples.push(sample);
            }
        }
        let unresolved_fixtures = unresolved
            .filter_map(|event| redactor.fixture(event))
            .take(MAX_SAMPLES)
            .collect();
        let rule_stats = stats
            .rules
            .iter()
            .filter_map(|stats| {
                Some(RuleStats {
                    rule_id: redactor.field(&stats.rule_id, MAX_DISPLAY_BYTES)?,
                    explained: stats.explained,
                    contradicted: stats.contradicted,
                    ambiguous: stats.ambiguous,
                    fixtures_explained: stats.coverage.explained,
                    fixtures_eligible: stats.coverage.eligible,
                })
            })
            .take(MAX_SAMPLES)
            .collect();
        Ok(Self {
            samples,
            unresolved_fixtures,
            rule_stats,
        })
    }
}

struct Redactor(Vec<Secret>);

impl Redactor {
    fn from_catalog(store: &Store) -> Result<Self, AssistantError> {
        let failed = |_| AssistantError::Library;
        let sources = store.sources().map_err(failed)?;
        const MAX_REDACTION_SOURCES: usize = 64;
        if sources.len() > MAX_REDACTION_SOURCES {
            return Err(AssistantError::Redacted);
        }
        let mut redactor = Self(Vec::new());
        for source in sources {
            let record = store
                .source(source.id)
                .map_err(failed)?
                .ok_or(AssistantError::Library)?;
            for guide in store.guide_sources(source.id).map_err(failed)? {
                redactor.address(guide.url.expose());
            }
            match record.source.config {
                SourceConfig::M3u(config) => {
                    redactor.address(config.location.expose());
                    if let Some(origin) = config.origin {
                        redactor.address(origin.expose());
                    }
                    if let Some(referrer) = config.referrer {
                        redactor.address(&referrer);
                    }
                }
                SourceConfig::Xtream(config) => {
                    redactor.address(&config.server_url);
                    redactor.secret(config.username.expose());
                    redactor.secret(config.password.expose());
                }
                SourceConfig::Stalker(config) => {
                    redactor.address(&config.portal_url);
                    redactor.secret(config.mac.expose());
                    for secret in [
                        config.serial,
                        config.device_id,
                        config.device_id2,
                        config.signature,
                        config.signature2,
                        config.login,
                        config.password,
                    ]
                    .into_iter()
                    .flatten()
                    {
                        redactor.secret(secret.expose());
                    }
                }
                SourceConfig::Emby(config) => {
                    redactor.address(&config.server_url);
                    redactor.secret(config.username.expose());
                    redactor.secret(&config.device_id);
                    match config.auth {
                        EmbyAuth::SignIn { password } => redactor.secret(password.expose()),
                        EmbyAuth::Session {
                            token,
                            user_id,
                            server_id,
                        } => {
                            redactor.secret(token.expose());
                            redactor.secret(&user_id);
                            redactor.secret(&server_id);
                        }
                    }
                }
            }
        }
        Ok(redactor)
    }

    fn secret(&mut self, value: &str) {
        if !value.is_empty() {
            self.0.push(Secret::new(value.to_lowercase()));
        }
    }

    fn address(&mut self, value: &str) {
        self.secret(value);
        #[cfg(all(
            feature = "native",
            any(
                target_os = "android",
                target_os = "linux",
                target_os = "macos",
                windows
            )
        ))]
        if let Ok(url) = url::Url::parse(value) {
            if let Some(host) = url.host_str() {
                self.secret(host);
            }
            self.secret(url.username());
            if let Some(password) = url.password() {
                self.secret(password);
            }
            if let Some(segments) = url.path_segments() {
                for segment in segments {
                    self.secret(segment);
                }
            }
            for (_, value) in url.query_pairs() {
                self.secret(&value);
            }
        }
    }

    fn field(&self, text: &str, budget: usize) -> Option<String> {
        let text = text.trim();
        if text.is_empty()
            || text.len() > budget
            || text.chars().any(char::is_control)
            || text.split_whitespace().any(sensitive_token)
        {
            return None;
        }
        let normalized = Zeroizing::new(text.to_lowercase());
        if self
            .0
            .iter()
            .any(|secret| normalized.contains(secret.expose()))
        {
            return None;
        }
        Some(text.to_owned())
    }

    fn sample(&self, airing: &SportsAiring) -> Option<Sample> {
        Some(Sample {
            channel: self.field(&airing.channel_name, MAX_DISPLAY_BYTES)?,
            title: self.field(&airing.title, MAX_DISPLAY_BYTES)?,
            starts_at: airing.from,
        })
    }

    fn fixture(&self, event: &Event) -> Option<Fixture> {
        Some(Fixture {
            league: self.field(&event.league.0, MAX_DISPLAY_BYTES)?,
            teams: event
                .participants
                .iter()
                .map(|team| self.field(&team.name, MAX_DISPLAY_BYTES))
                .collect::<Option<_>>()?,
            kickoff: event.interval.map(|interval| interval.start()),
        })
    }
}

fn sensitive_token(token: &str) -> bool {
    let raw = token.trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | ',' | '.' | '"' | '\''));
    if matches!(raw, "@" | ":" | "-" | "+" | "•") {
        return false;
    }
    if raw.len() > 48
        || raw.contains(['.', '@', '/', '\\', '=', '&', '%', '#', '?', '_'])
        || raw.matches(':').count() > 1
        || raw.trim_end_matches(':').contains(':')
            && !raw
                .split(':')
                .all(|part| part.is_empty() || part.bytes().all(|c| c.is_ascii_digit()))
    {
        return true;
    }
    let token = Zeroizing::new(raw.to_ascii_lowercase());
    token.starts_with("sk-")
        || token.starts_with("bearer")
        || matches!(
            token.as_str(),
            "password"
                | "username"
                | "secret"
                | "credential"
                | "token"
                | "apikey"
                | "api-key"
                | "http"
                | "https"
        )
        || raw.bytes().filter(u8::is_ascii_digit).count() >= 10
}

/// A locally checked request for use with the redacted inspection.
pub struct RedactedPrompt(String);

impl RedactedPrompt {
    pub(crate) fn from_catalog(store: &Store, text: &str) -> Result<Self, AssistantError> {
        Redactor::from_catalog(store)?
            .field(text, MAX_TRANSCRIPT_BYTES)
            .map(Self)
            .ok_or(AssistantError::Redacted)
    }

    /// The text remaining after local credential and address checks.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_providers::model::{Source, XtreamCredentials};

    #[test]
    fn opaque_prompt_refuses_known_plain_credentials_and_navigation_data() {
        let mut store = Store::open_in_memory().unwrap();
        let source = Source {
            name: "Generated lineup".into(),
            config: SourceConfig::Xtream(XtreamCredentials {
                server_url: "https://generated.example.test:9443".into(),
                username: Secret::new("synthetic subscriber"),
                password: Secret::new("synthetic secret phrase"),
                user_agent: None,
            }),
        };
        store.add_source(&source).unwrap();

        for prompt in [
            "Fix synthetic subscriber games",
            "Fix SYNTHETIC SECRET PHRASE schedule",
            "Fix generated.example.test",
            "Fix replay at https://synthetic.example.test/path",
            "Fix 127.0.0.1",
            "Fix [::1]",
            "Fix user@example.test",
            "Fix username=generated",
        ] {
            assert!(matches!(
                RedactedPrompt::from_catalog(&store, prompt),
                Err(AssistantError::Redacted)
            ));
        }

        let prompt = RedactedPrompt::from_catalog(&store, "Fix Søby vs. Northport at 18:00 ᴸᶦᵛᵉ")
            .expect("ordinary sports text remains available for rule authoring");
        assert_eq!(prompt.as_str(), "Fix Søby vs. Northport at 18:00 ᴸᶦᵛᵉ");
    }
}
