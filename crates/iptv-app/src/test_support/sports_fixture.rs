//! A local guide with consecutive games on separate channels.

use std::fmt::Write as _;

/// Three generated stations and their current/upcoming guide for native Sports tests.
pub fn generated_sports_guide(now: i64) -> String {
    let now = now.div_euclid(60) * 60;
    let mut xml = String::from("<tv>");
    for (id, name) in [("a", "Local A"), ("b", "Local B"), ("c", "Local C")] {
        write!(
            xml,
            "<channel id=\"{id}\"><display-name>{name}</display-name></channel>"
        )
        .expect("writing generated XML into a String");
    }
    for (id, start, end, title, category) in [
        ("a", now - 1_800, now + 3_600, "Generated live", "News"),
        (
            "b",
            now - 1_800,
            now + 3_600,
            "Northport vs Lake City",
            "NBA",
        ),
        ("c", now + 3_600, now + 9_000, "Northport vs Summit", "NBA"),
        (
            "c",
            now + 10_800,
            now + 16_200,
            "Northport vs Bayview replay",
            "NBA",
        ),
    ] {
        let start = iptv_epg::format_xmltv_time(start);
        let end = iptv_epg::format_xmltv_time(end);
        let live = if category == "NBA" && !title.ends_with("replay") {
            "<live/>"
        } else {
            ""
        };
        write!(
            xml,
            "<programme channel=\"{id}\" start=\"{start}\" stop=\"{end}\">\
             <title>{title}</title><category>{category}</category>{live}</programme>"
        )
        .expect("writing generated XML into a String");
    }
    xml.push_str("</tv>");
    xml
}

use std::sync::Arc;

use iptv_core::sports::{
    Event, EventKey, EventStatus, FixtureCoverage, FixtureRef, Interval, LeagueKey, Team, TeamKey,
};
use iptv_runtime::Runtime;
use iptv_runtime::commands::sports::{FixtureRecord, Role, SyntheticProvider};

pub(crate) fn install_for_setup(runtime: &Runtime) {
    let now = crate::kit::clock::schedule_now_unix();
    let (start, end, status, scores) = match std::env::var("PATINA_TEST_SPORTS_FIXTURES").as_deref()
    {
        Ok("1") => (now - 120, now + 2 * 3600, EventStatus::Live, Some([29, 24])),
        Ok("late") => (
            now + 17 * 3600,
            now + 19 * 3600,
            EventStatus::Scheduled,
            None,
        ),
        _ => return,
    };
    let teams = [
        ("Northport", "NP", "northport"),
        ("Lake City", "LC", "lake-city"),
    ];
    let league = LeagueKey("nba".to_owned());
    let fixture = FixtureRecord {
        identity: FixtureRef {
            provider: "synthetic".to_owned(),
            sport: "basketball".to_owned(),
            league: "nba".to_owned(),
            event: "setup-one".to_owned(),
        },
        event: Event {
            key: EventKey("synthetic/setup-one".to_owned()),
            league,
            participants: teams
                .into_iter()
                .map(|(name, initials, slug)| Team {
                    key: TeamKey(format!("nba/{slug}")),
                    name: name.to_owned(),
                    initials: initials.to_owned(),
                })
                .collect(),
            interval: Interval::new(start, end),
            status,
            scores,
        },
        roles: vec![Role::Home, Role::Away],
        season: None,
        edition: None,
        broadcasts: Vec::new(),
        logos: if uses_art() {
            vec![iptv_runtime::sports::fixtures::LogoCandidate {
                team: TeamKey("nba/northport".into()),
                href: format!("{ART_ORIGIN}/mark.png"),
                variant: None,
            }]
        } else {
            Vec::new()
        },
    };
    runtime.set_synthetic_sports_provider(Some(Arc::new(SyntheticProvider::new(
        vec![fixture],
        FixtureCoverage::Complete,
    ))));
}

pub(crate) const ART_ORIGIN: &str = "https://marks.synthetic.invalid";

pub(crate) fn uses_art() -> bool {
    std::env::var_os("PATINA_TEST_SPORTS_ARTWORK").is_some_and(|value| value == "1")
}

use iptv_import::{FetchError, StreamingResponse};
use iptv_providers::{HttpRequest, HttpResponse};
use iptv_runtime::network::{Body, Chunks, Client, NetFuture, Network, NetworkConfig, Transport};
use std::time::Duration;

pub(crate) struct ArtworkNetwork(pub Arc<dyn Network>);

impl Network for ArtworkNetwork {
    fn client(&self, config: &NetworkConfig) -> Result<Client, FetchError> {
        if config.user_agent == "Patina-Sports-Artwork" {
            Ok(Client::new(ArtworkTransport, config.clone()))
        } else {
            self.0.client(config)
        }
    }
}

struct ArtworkTransport;
impl Transport for ArtworkTransport {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
    fn sleep(&self, _: Duration) -> NetFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }
    fn fetch(&self, _: HttpRequest) -> NetFuture<'_, Result<HttpResponse, FetchError>> {
        panic!("use bounded streaming")
    }
    fn fetch_stream(
        &self,
        request: HttpRequest,
    ) -> NetFuture<'_, Result<StreamingResponse<Body>, FetchError>> {
        assert_eq!(request.url, format!("{ART_ORIGIN}/mark.png"));
        assert!(request.public_only && request.header("Authorization").is_none());
        // A generated 16 × 16 solid blue PNG.
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x10, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0xf3, 0xff, 0x61, 0x00, 0x00, 0x00, 0x1a, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0x10, 0x59, 0x70, 0xe7, 0x3f, 0x25, 0x98, 0x61, 0xd4, 0x80, 0x51, 0x03,
            0x46, 0x0d, 0x18, 0x2e, 0x06, 0x00, 0x00, 0x4b, 0x6f, 0x8f, 0x1f, 0x8f, 0x4f, 0x3c,
            0x8b, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        Box::pin(std::future::ready(Ok(StreamingResponse {
            status: 200,
            same_request_origin: true,
            content_length: Some(PNG.len() as u64),
            body: Body::new(ArtworkBody(Some(PNG.to_vec()))),
        })))
    }
}

struct ArtworkBody(Option<Vec<u8>>);
impl Chunks for ArtworkBody {
    fn next_chunk(&mut self) -> NetFuture<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(std::future::ready(Ok(self.0.take())))
    }
}
