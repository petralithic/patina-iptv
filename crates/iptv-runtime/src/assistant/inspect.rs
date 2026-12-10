//! Emits only bounded, redacted display fields and derived metrics.

use std::collections::HashSet;

use iptv_core::sports::{Event, profile::BacktestReport};
use iptv_library::inspection::{SportsAiring, SportsEvidence};
use iptv_providers::{
    Secret,
    model::{EmbyAuth, SourceConfig, StreamLocator},
};
use iptv_store_sqlite::{ChannelOrder, ChannelQuery, Store};
use serde::Serialize;
use zeroize::Zeroizing;

use super::AssistantError;

pub(crate) const MAX_SAMPLES: usize = 48;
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

#[derive(Default)]
pub(crate) struct Redactor {
    terms: HashSet<Secret>,
    path_numbers: HashSet<Secret>,
    bytes: usize,
    incomplete: bool,
}

impl Redactor {
    pub(crate) fn inspection<'a>(
        &self,
        evidence: &SportsEvidence,
        unresolved: impl Iterator<Item = &'a Event>,
        stats: &BacktestReport,
    ) -> Inspection {
        let samples = evidence
            .airings
            .iter()
            .take(MAX_SAMPLES)
            .filter_map(|airing| self.sample(airing))
            .collect();
        let unresolved_fixtures = unresolved
            .filter_map(|event| self.fixture(event))
            .take(MAX_SAMPLES)
            .collect();
        let rule_stats = stats
            .rules
            .iter()
            .filter_map(|stats| {
                Some(RuleStats {
                    rule_id: self.field(&stats.rule_id, MAX_DISPLAY_BYTES)?,
                    explained: stats.explained,
                    contradicted: stats.contradicted,
                    ambiguous: stats.ambiguous,
                    fixtures_explained: stats.coverage.explained,
                    fixtures_eligible: stats.coverage.eligible,
                })
            })
            .take(MAX_SAMPLES)
            .collect();
        Inspection {
            samples,
            unresolved_fixtures,
            rule_stats,
        }
    }

    pub(crate) fn from_catalog(store: &Store) -> Result<Self, AssistantError> {
        let failed = |_| AssistantError::Library;
        let sources = store.sources().map_err(failed)?;
        const MAX_REDACTION_SOURCES: usize = 64;
        if sources.len() > MAX_REDACTION_SOURCES {
            return Err(AssistantError::Redacted);
        }
        let mut redactor = Self::default();
        let mut remaining_channels = 20_000_u32;
        for source in sources {
            let record = store
                .source(source.id)
                .map_err(failed)?
                .ok_or(AssistantError::Library)?;
            redactor.add_channel_secrets(store, source.id, &mut remaining_channels)?;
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
        if redactor.incomplete {
            return Err(AssistantError::Redacted);
        }
        Ok(redactor)
    }

    fn add_channel_secrets(
        &mut self,
        store: &Store,
        source: iptv_library::SourceId,
        remaining: &mut u32,
    ) -> Result<(), AssistantError> {
        const PAGE: u32 = 128;
        let mut query = ChannelQuery {
            include_hidden: true,
            order: ChannelOrder::Provider,
            limit: Some(PAGE),
            ..ChannelQuery::default()
        };
        loop {
            let rows = store
                .load_channels(source, &query)
                .map_err(|_| AssistantError::Library)?;
            let count = rows.len() as u32;
            *remaining = remaining
                .checked_sub(count)
                .ok_or(AssistantError::Redacted)?;
            for row in rows {
                match row.channel.stream {
                    StreamLocator::Url {
                        url,
                        headers,
                        properties,
                    } => {
                        self.address(&url);
                        for (name, value) in headers.into_iter().chain(properties) {
                            self.header(&name, &value);
                        }
                    }
                    StreamLocator::Stalker { cmd, .. } => {
                        self.secret(&cmd);
                        for item in cmd.split_whitespace() {
                            self.address(item);
                        }
                    }
                    StreamLocator::Xtream { .. } | StreamLocator::Emby { .. } => {}
                }
                if let Some(url) = row.channel.catch_up.and_then(|catch_up| catch_up.source) {
                    self.address(&url);
                }
                if self.incomplete {
                    return Err(AssistantError::Redacted);
                }
            }
            if count < PAGE {
                return Ok(());
            }
            query.offset += count;
        }
    }

    fn secret(&mut self, value: &str) {
        self.remember(value, false);
    }

    fn remember(&mut self, value: &str, standalone_number: bool) {
        const MAX_DICTIONARY_BYTES: usize = 8 * 1024 * 1024;
        const MAX_TERMS: usize = 200_000;
        // A complete value longer than any export field cannot occur in it.
        // Addresses are split separately to catch their credential fragments.
        if value.is_empty() || value.len() > MAX_TRANSCRIPT_BYTES || self.incomplete {
            return;
        }
        let count = self.terms.len() + self.path_numbers.len();
        let terms = if standalone_number {
            &mut self.path_numbers
        } else {
            &mut self.terms
        };
        let value = Secret::new(value.to_lowercase());
        if terms.contains(&value) {
            return;
        }
        self.bytes += value.expose().len();
        if self.bytes > MAX_DICTIONARY_BYTES || count >= MAX_TERMS {
            self.incomplete = true;
            return;
        }
        terms.insert(value);
    }

    fn header(&mut self, name: &str, value: &str) {
        self.secret(value);
        if let Some((_, credential)) = value.split_once(' ') {
            self.secret(credential);
        }
        for part in value.split_whitespace().filter(|part| part.contains("://")) {
            self.address(part);
            let trimmed = part.trim_matches(['(', ')', '<', '>', '"', '\'', ',', ';']);
            if trimmed != part {
                self.address(trimmed);
            }
        }
        if ["cookie", "set-cookie", "http-cookie"]
            .iter()
            .any(|cookie| name.eq_ignore_ascii_case(cookie))
        {
            for (_, value) in value.split(';').filter_map(|part| part.split_once('=')) {
                let value = value.trim().trim_matches('"');
                self.address(value);
                #[cfg(feature = "native")]
                self.url_component(value);
            }
        }
    }

    fn address(&mut self, value: &str) {
        self.secret(value);
        #[cfg(feature = "native")]
        if let Ok(url) = url::Url::parse(value) {
            if let Some(host) = url.host_str() {
                self.secret(host);
            }
            self.url_component(url.username());
            if let Some(password) = url.password() {
                self.url_component(password);
            }
            if let Some(segments) = url.path_segments() {
                let mut segments = segments.enumerate().peekable();
                while let Some((position, segment)) = segments.next() {
                    let last = segments.peek().is_none();
                    if position == 0 && !last && ordinary_route(segment) {
                        continue;
                    }
                    if last && let Some(number) = terminal_stream_number(segment) {
                        self.remember(number, true);
                        continue;
                    }
                    self.url_component(segment);
                }
            }
            for (_, value) in url.query_pairs() {
                self.secret(&value);
            }
        }
    }

    #[cfg(feature = "native")]
    fn url_component(&mut self, value: &str) {
        if value.as_bytes().contains(&b'%') {
            match percent_encoding::percent_decode_str(value).decode_utf8() {
                Ok(decoded) => self.secret(&Zeroizing::new(decoded.into_owned())),
                Err(_) => self.incomplete = true,
            }
        } else {
            self.secret(value);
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
            .terms
            .iter()
            .any(|secret| normalized.contains(secret.expose()))
            || text
                .split(|c: char| !c.is_alphanumeric() && c != ':')
                .any(|word| {
                    !word.is_empty()
                        && word.bytes().all(|byte| byte.is_ascii_digit())
                        && self.path_numbers.contains(&Secret::new(word))
                })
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

#[cfg(feature = "native")]
fn ordinary_route(segment: &str) -> bool {
    // Only the first path component has this special meaning. A later
    // username or password can use exactly the same word as a route.
    matches!(
        segment,
        "archive"
            | "catchup"
            | "channel"
            | "hls"
            | "iptv"
            | "live"
            | "movie"
            | "series"
            | "stream"
            | "vod"
    )
}

#[cfg(feature = "native")]
fn terminal_stream_number(segment: &str) -> Option<&str> {
    let name = segment
        .split_once('.')
        .filter(|(_, extension)| matches!(*extension, "m3u8" | "ts" | "mp4" | "mpd"))
        .map_or(segment, |(name, _)| name);
    // A small terminal number can be a credential or a stream ID. Match it as
    // a whole token so an ID of 1 does not suppress a listing at 18:00.
    (!name.is_empty() && name.len() <= 9 && name.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(name)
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
pub(crate) struct RedactedPrompt(String);

impl Redactor {
    pub(crate) fn prompt(&self, text: &str) -> Result<RedactedPrompt, AssistantError> {
        self.field(text, MAX_TRANSCRIPT_BYTES)
            .map(RedactedPrompt)
            .ok_or(AssistantError::Redacted)
    }
}

impl RedactedPrompt {
    pub(crate) fn as_str(&self) -> &str {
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
                Redactor::from_catalog(&store).unwrap().prompt(prompt),
                Err(AssistantError::Redacted)
            ));
        }

        let prompt = Redactor::from_catalog(&store)
            .unwrap()
            .prompt("Fix Søby vs. Northport at 18:00 ᴸᶦᵛᵉ")
            .expect("ordinary sports text remains available for rule authoring");
        assert_eq!(prompt.as_str(), "Fix Søby vs. Northport at 18:00 ᴸᶦᵛᵉ");
    }
    #[test]
    fn a_stream_credential_is_redacted_from_other_channels_and_the_prompt() {
        use iptv_library::inspection::ChannelRef;
        use iptv_providers::model::{Channel, M3uSourceConfig};
        use iptv_providers::{ContentId, SecretUrl};

        let mut store = Store::open_in_memory().unwrap();
        let source = store
            .add_source(&Source {
                name: "Generated lineup".into(),
                config: SourceConfig::M3u(M3uSourceConfig {
                    location: SecretUrl::new("https://example.test/playlist.m3u"),
                    user_agent: None,
                    referrer: None,
                    origin: None,
                }),
            })
            .unwrap();
        let channel = |name: &str, path: &str, headers| Channel {
            name: name.into(),
            id: ContentId::from_stored(name),
            provider_id: None,
            number: None,
            logo: None,
            groups: Vec::new(),
            stream: StreamLocator::Url {
                url: format!("https://example.test/{path}"),
                headers,
                properties: Vec::new(),
            },
            epg_id: None,
            epg_name: None,
            epg_shift_minutes: None,
            catch_up: None,
            radio: false,
        };
        let private = channel(
            "Foxes",
            "live/encoded%20phrase/1.ts",
            vec![
                ("Authorization".into(), "Bearer synthetic passphrase".into()),
                (
                    "Cookie".into(),
                    "SID=syntheticlocator; preference=blue".into(),
                ),
                (
                    "Referer".into(),
                    "https://aux.example.test/live/header%20locator/3.ts".into(),
                ),
            ],
        );
        let other = channel("Rooks", "live/2.ts", vec![]);
        store
            .replace_catalog(source, &[], &[private, other.clone()], &[], &[])
            .unwrap();
        let fixture = |title: &str| SportsAiring {
            channel: ChannelRef {
                source,
                content: other.id.clone(),
            },
            source_incarnation: String::new(),
            source_name: String::new(),
            channel_name: other.name.clone(),
            station_name: None,
            station: None,
            station_verified: true,
            from: 0,
            to: 1,
            title: title.into(),
            description: None,
            category: String::new(),
            explicit_end: true,
            broadcast: iptv_epg::Broadcast::Unknown,
            fresh_until: None,
            revision: String::new(),
        };
        let evidence = SportsEvidence {
            airings: vec![
                fixture("Show synthetic passphrase at 18:00"),
                fixture("Show encoded phrase at 18:00"),
                fixture("Show syntheticlocator at 18:00"),
                fixture("Show header locator at 18:00"),
                fixture("Show code 1 before 18:00"),
                fixture("Rooks vs Owls live at 18:00"),
            ],
            channels: Vec::new(),
            complete: true,
            stale: false,
            follows: Vec::new(),
        };
        let redactor = Redactor::from_catalog(&store).unwrap();
        for prompt in [
            "Use synthetic passphrase",
            "Use encoded phrase",
            "Use syntheticlocator",
            "Use header locator",
            "Use 1, please",
        ] {
            assert!(matches!(
                redactor.prompt(prompt),
                Err(AssistantError::Redacted)
            ));
        }
        assert!(redactor.prompt("Show live games at 17:00").is_ok());
        let sample = redactor.inspection(&evidence, std::iter::empty(), &BacktestReport::default());
        assert_eq!(sample.samples.len(), 1);
        assert_eq!(sample.samples[0].title, "Rooks vs Owls live at 18:00");
    }
}
