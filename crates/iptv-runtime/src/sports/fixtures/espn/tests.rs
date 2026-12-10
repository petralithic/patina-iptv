use super::*;
use crate::network::{Body, Client, Network, NetworkConfig, Transport};
use iptv_import::{FetchError, StreamingResponse};
use iptv_providers::{HttpRequest, HttpResponse};
use std::future::pending;

const SCOREBOARD: &str = "https://fixtures.synthetic.invalid/nba/scoreboard";
const TEAMS: &str = "https://fixtures.synthetic.invalid/nba/teams";
// The shared fixture window covers November 7 UTC. Include both padding days.
const SCOREBOARD_DATES: [&str; 3] = ["20261106", "20261107", "20261108"];

#[derive(Default)]
struct Script {
    configs: Vec<NetworkConfig>,
    requests: Vec<HttpRequest>,
    responses: VecDeque<Option<HttpResponse>>,
    worker: Option<(std::thread::ThreadId, std::sync::mpsc::Sender<()>)>,
}

#[derive(Clone, Default)]
struct FakeNetwork(Arc<Mutex<Script>>);

impl FakeNetwork {
    fn replies(&self, responses: impl IntoIterator<Item = Option<HttpResponse>>) {
        self.0.lock().unwrap().responses.extend(responses);
    }
}

impl Network for FakeNetwork {
    fn client(&self, config: &NetworkConfig) -> Result<Client, FetchError> {
        self.0.lock().unwrap().configs.push(config.clone());
        Ok(Client::new(self.clone(), config.clone()))
    }
}

impl Transport for FakeNetwork {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }

    fn sleep(&self, _: Duration) -> NetFuture<'_, ()> {
        Box::pin(async {})
    }

    fn fetch(&self, request: HttpRequest) -> NetFuture<'_, Result<HttpResponse, FetchError>> {
        Box::pin(async move {
            let response = {
                let mut script = self.0.lock().unwrap();
                script.requests.push(request);
                if let Some((owner, notify)) = &script.worker {
                    assert_ne!(std::thread::current().id(), *owner);
                    assert!(tokio::runtime::Handle::try_current().is_ok());
                    notify.send(()).unwrap();
                }
                script.responses.pop_front().expect("one reply per request")
            };
            match response {
                Some(response) => Ok(response),
                None => pending().await,
            }
        })
    }

    fn fetch_stream(
        &self,
        _: HttpRequest,
    ) -> NetFuture<'_, Result<StreamingResponse<Body>, FetchError>> {
        panic!("fixtures use the bounded buffered client")
    }
}

fn endpoints() -> EspnNbaEndpoints {
    EspnNbaEndpoints::new(SCOREBOARD, TEAMS).unwrap()
}

fn executor() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn owner_with_network(network: FakeNetwork) -> (tempfile::TempDir, Runtime) {
    let directory = tempfile::tempdir().unwrap();
    let mut ports = Ports::new(directory.path().into(), |_| {
        Ok(DatabaseKey::from_bytes([0x36; 32]))
    });
    ports.network = Arc::new(network);
    let owner = Runtime::new(ports);
    owner.start_services();
    (directory, owner)
}

#[test]
fn only_public_uncredentialed_https_endpoints_are_accepted() {
    for invalid in [
        "http://fixtures.synthetic.invalid/board",
        "https://user:password@fixtures.synthetic.invalid/board",
        "https://fixtures.synthetic.invalid/board?token=generated",
        "https://fixtures.synthetic.invalid/board#generated",
        "https://127.0.0.1/nba/board",
        "https://fixture.internal/nba/board",
    ] {
        assert_eq!(
            EspnNbaEndpoints::new(invalid, TEAMS),
            Err(FixtureError::Unsupported)
        );
        assert_eq!(
            EspnNbaEndpoints::new(SCOREBOARD, invalid),
            Err(FixtureError::Unsupported)
        );
    }
    assert!(!format!("{:?}", endpoints()).contains("synthetic.invalid"));
}

#[test]
fn both_reads_use_the_reviewed_urls_and_share_a_distinct_provider_namespace() {
    let net = FakeNetwork::default();
    let mut first = fixture("x", NOW + 60, Some(0));
    first["date"] = json!("2026-11-07T00:01Z");
    first["competitions"][0]["date"] = json!("2026-11-07T00:01Z");
    let generated = json_board(vec![first.clone()], true);
    let directory = json!({"sports": [{"slug": "basketball", "leagues": [{
        "slug": "nba",
        "teams": [{"team": {"id": "a", "displayName": "Generated Northport"}}]
    }]}]});
    first["competitions"][0]["competitors"][1]["score"] = json!("1");
    net.replies([
        Some(HttpResponse::ok(json_board(
            vec![
                fixture("x", NOW + 60, Some(0)),
                fixture("conflict", NOW + 60, Some(0)),
                fixture("outside", NOW - 1, Some(0)),
            ],
            false,
        ))),
        Some(HttpResponse::ok(json_board(
            vec![first, fixture("conflict", NOW + 120, Some(0))],
            false,
        ))),
        Some(HttpResponse::ok(json_board(
            vec![fixture("y", NOW + 60, Some(4))],
            false,
        ))),
        Some(HttpResponse::ok(serde_json::to_vec(&directory).unwrap())),
    ]);
    let provider = EspnNbaProvider::new(&net, endpoints()).unwrap();
    let run = executor();
    let batch = run
        .block_on(provider.fixtures(window(), CancelToken::default()))
        .unwrap();
    let teams = run
        .block_on(provider.teams(CancelToken::default()))
        .unwrap();

    assert_eq!(batch.coverage, FixtureCoverage::Partial);
    assert_eq!(
        batch
            .records
            .iter()
            .map(|record| record.identity.event.as_str())
            .collect::<Vec<_>>(),
        ["x:x", "y:y"],
        "deduplicate the same game across days and exclude events outside the requested UTC window"
    );
    assert_eq!(batch.records[0].event.scores, Some([1, 3]));
    assert_eq!(batch.records[1].event.scores, Some([4, 3]));
    assert_eq!(batch.records[0].event.interval.unwrap().start(), NOW + 60);
    assert_eq!(batch.records[0].identity.provider, "espn");
    assert_eq!(teams[0].team.key.0, "fixture:espn:basketball:nba:a");
    assert_eq!(
        batch.records[0].event.participants[0].key,
        teams[0].team.key
    );
    let mock = parse_scoreboard(&generated, &window()).unwrap();
    assert_eq!(mock.coverage, FixtureCoverage::Complete);
    assert_ne!(batch.records[0].event.key, mock.records[0].event.key);

    let script = net.0.lock().unwrap();
    let [config] = script.configs.as_slice() else {
        panic!("one isolated client")
    };
    assert_eq!(config.max_redirects, 0);
    assert_eq!(config.max_buffered_bytes, MAX_BODY);
    assert!(!config.allow_files);
    #[cfg(debug_assertions)]
    assert!(!config.allow_private_fixture);
    assert_eq!(script.requests.len(), SCOREBOARD_DATES.len() + 1);
    for (request, date) in script.requests.iter().zip(SCOREBOARD_DATES) {
        assert_eq!(request.url, format!("{SCOREBOARD}?dates={date}&limit=512"));
    }
    assert_eq!(script.requests.last().unwrap().url, TEAMS);
    for request in &script.requests {
        assert!(request.public_only);
        assert_eq!(request.headers.len(), 2);
        assert_eq!(request.header("Accept"), Some("application/json"));
        assert_eq!(request.header("User-Agent"), Some("Patina-Sports"));
    }
}

#[test]
fn team_reads_honor_retry_hints_and_can_be_canceled_in_flight() {
    let net = FakeNetwork::default();
    net.replies([
        Some(HttpResponse::new(503, b"busy".to_vec()).with_retry_after(Some("75"))),
        None,
    ]);
    let provider = EspnNbaProvider::new(&net, endpoints()).unwrap();
    assert_eq!(
        executor().block_on(provider.teams(CancelToken::default())),
        Err(FixtureError::RateLimited(Duration::from_secs(75)))
    );

    let cancel = CancelToken::default();
    let mut future = pin!(provider.teams(cancel.clone()));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(future.as_mut().poll(&mut cx).is_pending());
    cancel.cancel();
    assert_eq!(
        future.as_mut().poll(&mut cx),
        Poll::Ready(Err(FixtureError::Canceled))
    );
}

#[test]
fn owner_refresh_requires_consent_and_clears_data_when_endpoints_are_removed() {
    let net = FakeNetwork::default();
    net.replies([
        Some(HttpResponse::ok(json_board(vec![], false))),
        Some(HttpResponse::ok(json_board(
            vec![fixture("x", NOW + 1, Some(0))],
            true,
        ))),
        Some(HttpResponse::ok(json_board(vec![], false))),
    ]);
    let (_directory, owner) = owner_with_network(net.clone());
    let run = executor();

    assert!(!owner.sports_fixture_provider_supported());
    owner.set_espn_nba_endpoints(Some(endpoints())).unwrap();
    owner.set_sports_fixtures_visible(true);
    assert!(owner.sports_fixture_provider_supported());
    assert!(!owner.sports_fixtures_enabled());
    assert_eq!(
        run.block_on(owner.refresh_sports_fixtures(window(), NOW)),
        Err(FixtureError::Unsupported)
    );
    assert!(net.0.lock().unwrap().requests.is_empty());

    owner.set_sports_fixture_consent(FixtureConsent::OptedIn);
    let snapshot = run
        .block_on(owner.refresh_sports_fixtures(window(), NOW))
        .unwrap();
    assert_eq!(snapshot.coverage, FixtureCoverage::Partial);
    assert_eq!(snapshot.records[0].identity.provider, "espn");
    assert_eq!(
        owner.cached_sports_fixtures(&window(), NOW).records,
        snapshot.records
    );
    let pending = owner.refresh_sports_fixtures(window(), NOW);
    owner.set_sports_fixture_consent(FixtureConsent::Disabled);
    assert_eq!(run.block_on(pending), Err(FixtureError::Canceled));
    owner.set_espn_nba_endpoints(None).unwrap();
    assert!(!owner.sports_fixtures_enabled());
    assert!(
        owner
            .cached_sports_fixtures(&window(), NOW)
            .records
            .is_empty()
    );
    assert_eq!(net.0.lock().unwrap().requests.len(), SCOREBOARD_DATES.len());
}

#[test]
fn owner_directory_is_cached_only_for_the_opted_in_visible_source() {
    let net = FakeNetwork::default();
    let (notify, worker) = std::sync::mpsc::channel();
    net.0.lock().unwrap().worker = Some((std::thread::current().id(), notify));
    let directory = json!({"sports": [{"slug": "basketball", "leagues": [{
        "slug": "nba",
        "teams": [{"team": {"id": "a", "displayName": "Generated Northport"}}]
    }]}]});
    net.replies([
        Some(HttpResponse::ok(serde_json::to_vec(&directory).unwrap())),
        None,
    ]);
    let (_directory, owner) = owner_with_network(net.clone());
    let run = executor();
    owner.set_espn_nba_endpoints(Some(endpoints())).unwrap();
    owner.set_sports_fixture_consent(FixtureConsent::OptedIn);
    assert_eq!(
        run.block_on(owner.refresh_sports_team_directory(NOW)),
        Err(FixtureError::Canceled)
    );
    owner.set_sports_fixtures_visible(true);
    owner.set_sports_fixture_consent(FixtureConsent::Disabled);
    assert_eq!(
        run.block_on(owner.refresh_sports_team_directory(NOW)),
        Err(FixtureError::Unsupported)
    );
    assert!(net.0.lock().unwrap().requests.is_empty());
    owner.set_sports_fixture_consent(FixtureConsent::OptedIn);
    assert_eq!(
        run.block_on(owner.refresh_sports_team_directory(NOW)),
        Ok(true)
    );
    worker.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(
        run.block_on(owner.refresh_sports_team_directory(NOW + 1)),
        Ok(false)
    );
    assert_eq!(
        owner.cached_sports_team_directory(NOW)[0].team.key.0,
        "fixture:espn:basketball:nba:a"
    );

    let mut next = pin!(owner.refresh_sports_team_directory(NOW + ONE_DAY));
    run.block_on(std::future::poll_fn(|cx| {
        assert!(next.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    }));
    worker.recv_timeout(Duration::from_secs(3)).unwrap();
    let mut joined = pin!(owner.refresh_sports_team_directory(NOW + ONE_DAY));
    run.block_on(std::future::poll_fn(|cx| {
        assert!(joined.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    }));
    owner.set_sports_fixture_consent(FixtureConsent::Disabled);
    assert_eq!(run.block_on(next), Err(FixtureError::Canceled));
    assert_eq!(run.block_on(joined), Err(FixtureError::Canceled));
    assert!(owner.cached_sports_team_directory(NOW).is_empty());
    assert_eq!(net.0.lock().unwrap().requests.len(), 2);
}
