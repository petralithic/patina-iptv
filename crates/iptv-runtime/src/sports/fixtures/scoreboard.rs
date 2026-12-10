//! Bounded normalization shared by the reviewed NBA endpoint and generated evaluator.
#[cfg(any(test, feature = "test-support"))]
use super::FixtureProvider;
use super::{
    FixtureBatch, FixtureCoverage, FixtureError, FixtureRecord, FixtureWindow, LogoCandidate,
    MAX_BODY, MAX_RECORDS, Role, relevant,
};
#[cfg(any(test, feature = "test-support"))]
use crate::network::NetFuture;
use crate::network::{Client, Network, NetworkConfig};
use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, Utc};
use iptv_core::sports::{
    BroadcastOffer, Event, EventKey, EventStatus, FixtureRef, Interval, LeagueKey, Team, TeamKey,
};
use iptv_import::{CancelToken, Fetch};
use iptv_providers::{HttpRequest, content_url};
use serde_json::Value;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

const SPORT: &str = "basketball";
const LEAGUE: &str = "nba";
const NOMINAL_GAME_SECONDS: i64 = 135 * 60;
const MAX_SCOREBOARD_WINDOW_BYTES: usize = 4 * MAX_BODY;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Namespace {
    Espn,
    #[cfg(any(test, feature = "test-support"))]
    Generated,
}

impl Namespace {
    fn provider(self) -> &'static str {
        match self {
            Self::Espn => "espn",
            #[cfg(any(test, feature = "test-support"))]
            Self::Generated => "generated-scoreboard",
        }
    }
}

/// A generated scoreboard reader. It cannot address a real fixture endpoint.
#[cfg(any(test, feature = "test-support"))]
pub struct ScoreboardMock {
    origin: String,
    client: Client,
}

#[cfg(any(test, feature = "test-support"))]
impl std::fmt::Debug for ScoreboardMock {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScoreboardMock")
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ScoreboardMock {
    /// Opens a dedicated, uncredentialed client to an explicitly local test server.
    pub fn new(network: &dyn Network, origin: &str) -> Result<Self, FixtureError> {
        let origin = origin.trim_end_matches('/');
        let authority = origin
            .strip_prefix("http://")
            .ok_or(FixtureError::Unsupported)?;
        if authority.contains(['/', '#', '?', '@'])
            || content_url::LoopbackOrigin::picked_playlist(origin).is_none()
        {
            return Err(FixtureError::Unsupported);
        }
        Ok(Self {
            origin: origin.to_owned(),
            client: client(network, Namespace::Generated)?,
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FixtureProvider for ScoreboardMock {
    fn supports(&self, league: &LeagueKey) -> bool {
        supports(league)
    }

    fn fixtures(
        &self,
        window: FixtureWindow,
        cancel: CancelToken,
    ) -> NetFuture<'_, Result<FixtureBatch, FixtureError>> {
        Box::pin(async move {
            let endpoint = format!(
                "{}/apis/site/v2/sports/{SPORT}/{LEAGUE}/scoreboard",
                self.origin
            );
            fixtures(
                &self.client,
                &endpoint,
                &window,
                cancel,
                Namespace::Generated,
            )
            .await
        })
    }
}

pub(super) fn supports(league: &LeagueKey) -> bool {
    league.0 == LEAGUE
}

pub(super) fn client(network: &dyn Network, namespace: Namespace) -> Result<Client, FixtureError> {
    let config = NetworkConfig {
        user_agent: match namespace {
            Namespace::Espn => "Patina-Sports",
            #[cfg(any(test, feature = "test-support"))]
            Namespace::Generated => "Patina-Fixture-Evaluation",
        }
        .into(),
        request_timeout: Duration::from_secs(5),
        read_timeout: Duration::from_secs(3),
        max_redirects: 0,
        max_streamed_bytes: MAX_BODY as u64,
        max_buffered_bytes: MAX_BODY,
        allow_files: false,
        #[cfg(debug_assertions)]
        allow_private_fixture: namespace != Namespace::Espn,
    };
    network.client(&config).map_err(|_| FixtureError::Transport)
}

pub(super) async fn fixtures(
    client: &Client,
    endpoint: &str,
    window: &FixtureWindow,
    cancel: CancelToken,
    namespace: Namespace,
) -> Result<FixtureBatch, FixtureError> {
    if cancel.is_canceled() {
        return Err(FixtureError::Canceled);
    }
    if !supports(window.league()) {
        return Err(FixtureError::Unsupported);
    }
    let from = DateTime::<Utc>::from_timestamp(window.interval().start(), 0)
        .and_then(|time| time.date_naive().checked_sub_days(Days::new(1)))
        .ok_or(FixtureError::InvalidResponse)?;
    let to = DateTime::<Utc>::from_timestamp(window.interval().end().saturating_sub(1), 0)
        .and_then(|time| time.date_naive().checked_add_days(Days::new(1)))
        .ok_or(FixtureError::InvalidResponse)?;
    if namespace == Namespace::Espn {
        return daily_espn_fixtures(client, endpoint, window, cancel, from, to).await;
    }
    let from = from.format("%Y%m%d");
    let to = to.format("%Y%m%d");
    let url = format!("{endpoint}?dates={from}-{to}&limit={MAX_RECORDS}");
    let body = fetch_json(client, &url, cancel, namespace).await?;
    parse_scoreboard_for(&body, window, namespace)
}

async fn daily_espn_fixtures(
    client: &Client,
    endpoint: &str,
    window: &FixtureWindow,
    cancel: CancelToken,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<FixtureBatch, FixtureError> {
    let mut records: BTreeMap<FixtureRef, Option<FixtureRecord>> = BTreeMap::new();
    let mut bytes_read = 0;
    // The bounded UTC window supplies the daily request limit. Each response also
    // uses the client's own body cap.
    for day in from.iter_days().take_while(|day| *day <= to) {
        let day = day.format("%Y%m%d");
        let url = format!("{endpoint}?dates={day}&limit={MAX_RECORDS}");
        let body = fetch_json(client, &url, cancel.clone(), Namespace::Espn).await?;
        bytes_read += body.len();
        if bytes_read > MAX_SCOREBOARD_WINDOW_BYTES {
            return Err(FixtureError::LimitExceeded);
        }
        let batch = parse_scoreboard_for(&body, window, Namespace::Espn)?;
        for record in batch.records {
            match records.entry(record.identity.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(Some(record));
                }
                Entry::Occupied(mut entry) => {
                    // Later daily responses can advance scores or status. Conflicting
                    // schedules or participants cannot authorize a fixture link.
                    let consistent = entry
                        .get()
                        .as_ref()
                        .is_some_and(|previous| same_scheduled_game(previous, &record));
                    entry.insert(consistent.then_some(record));
                }
            }
            if records.len() > MAX_RECORDS {
                return Err(FixtureError::LimitExceeded);
            }
        }
    }
    Ok(FixtureBatch {
        records: records.into_values().flatten().collect(),
        coverage: FixtureCoverage::Partial,
    })
}

fn same_scheduled_game(previous: &FixtureRecord, current: &FixtureRecord) -> bool {
    previous.event.interval == current.event.interval
        && previous.season == current.season
        && previous.edition == current.edition
        && previous.roles == current.roles
        && previous
            .event
            .participants
            .iter()
            .map(|team| &team.key)
            .eq(current.event.participants.iter().map(|team| &team.key))
}

pub(super) async fn fetch_json(
    client: &Client,
    endpoint: &str,
    cancel: CancelToken,
    namespace: Namespace,
) -> Result<Vec<u8>, FixtureError> {
    let mut request = HttpRequest::get(endpoint).with_header("Accept", "application/json");
    request.public_only = namespace == Namespace::Espn;
    let mut response = pin!(client.fetch(request));
    let mut stop = pin!(cancel.canceled());
    let response = poll_fn(|cx| {
        if stop.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(FixtureError::Canceled));
        }
        response.as_mut().poll(cx).map(|result| {
            result.map_err(|error| {
                if error.kind == iptv_import::FetchErrorKind::TooLarge {
                    FixtureError::LimitExceeded
                } else {
                    FixtureError::Transport
                }
            })
        })
    })
    .await?;
    if cancel.is_canceled() {
        return Err(FixtureError::Canceled);
    }
    match response.status {
        200..=299 => Ok(response.body),
        401 | 403 => Err(FixtureError::Unsupported),
        429 | 503 if response.retry_after().is_some() || response.status == 429 => {
            let seconds = retry_after(response.retry_after(), crate::time::now_unix());
            Err(FixtureError::RateLimited(Duration::from_secs(seconds)))
        }
        _ => Err(FixtureError::Transport),
    }
}

fn retry_after(value: Option<&str>, now: i64) -> u64 {
    value
        .and_then(|value| {
            value.trim().parse::<u64>().ok().or_else(|| {
                let deadline = DateTime::parse_from_rfc2822(value.trim()).ok()?.timestamp();
                Some(deadline.saturating_sub(now).max(0) as u64)
            })
        })
        .unwrap_or(60)
}

fn document(bytes: &[u8]) -> Result<Value, FixtureError> {
    if bytes.len() > MAX_BODY {
        return Err(FixtureError::LimitExceeded);
    }
    serde_json::from_slice(bytes).map_err(|_| FixtureError::InvalidResponse)
}

/// Normalizes one generated NBA scoreboard without trusting envelope success or an empty list.
/// Completeness requires an explicit test-server coverage witness; an undocumented upstream
/// has no authority to assert that this response includes all schedule pages.
#[cfg(any(test, feature = "test-support"))]
pub fn parse_scoreboard(
    bytes: &[u8],
    window: &FixtureWindow,
) -> Result<FixtureBatch, FixtureError> {
    parse_scoreboard_for(bytes, window, Namespace::Generated)
}

fn parse_scoreboard_for(
    bytes: &[u8],
    window: &FixtureWindow,
    namespace: Namespace,
) -> Result<FixtureBatch, FixtureError> {
    if !supports(window.league()) {
        return Err(FixtureError::Unsupported);
    }
    let json = document(bytes)?;
    if namespace == Namespace::Espn && other_slug(&json["leagues"][0], LEAGUE) {
        return Err(FixtureError::InvalidResponse);
    }
    let rows = json["events"]
        .as_array()
        .ok_or(FixtureError::InvalidResponse)?;
    if rows.len() > MAX_RECORDS {
        return Err(FixtureError::LimitExceeded);
    }
    let mut unique = BTreeMap::new();
    let mut complete =
        namespace != Namespace::Espn && certified(&json["coverage"], window, rows.len());
    let mut conflicts = BTreeSet::new();
    for row in rows {
        let Some(event_id) = identifier(&row["id"]) else {
            complete = false;
            continue;
        };
        let Some(competitions) = row["competitions"].as_array() else {
            complete = false;
            continue;
        };
        if competitions.is_empty() || competitions.len() > 8 {
            complete = false;
            continue;
        }
        for value in competitions {
            let Some(record) = normalize(event_id, row, value, window, namespace) else {
                complete = false;
                continue;
            };
            let identity = record.identity.clone();
            if let Some(old) = unique.insert(identity.clone(), record.clone())
                && old != record
            {
                conflicts.insert(identity);
                complete = false;
            }
            if unique.len() > MAX_RECORDS {
                return Err(FixtureError::LimitExceeded);
            }
        }
    }
    for key in conflicts {
        unique.remove(&key);
    }
    Ok(FixtureBatch {
        records: unique
            .into_values()
            .filter(|record| relevant(record, window))
            .collect(),
        coverage: if complete {
            FixtureCoverage::Complete
        } else {
            FixtureCoverage::Partial
        },
    })
}

fn certified(value: &Value, scope: &FixtureWindow, count: usize) -> bool {
    value["complete"].as_bool() == Some(true)
        && value.get("nextPage").is_some_and(Value::is_null)
        && value["totalEvents"].as_u64() == Some(count as u64)
        && count < MAX_RECORDS
        && timestamp(&value["from"]).is_some_and(|from| from <= scope.interval().start())
        && timestamp(&value["to"]).is_some_and(|to| to >= scope.interval().end())
}

fn normalize(
    id: &str,
    row: &Value,
    competition: &Value,
    scope: &FixtureWindow,
    namespace: Namespace,
) -> Option<FixtureRecord> {
    let competition_id = identifier(&competition["id"])?;
    let competitors = competition["competitors"].as_array()?;
    if competitors.len() != 2 {
        return None;
    }
    let kind = &competition.get("status").unwrap_or(&row["status"])["type"];
    let status = status(kind);
    let explicit_tbd = competition["dateValid"].as_bool() == Some(false)
        || kind["name"].as_str() == Some("STATUS_TBD");
    let interval = if explicit_tbd {
        None
    } else {
        let start = timestamp(&competition["date"]).or_else(|| timestamp(&row["date"]))?;
        let end = start.checked_add(NOMINAL_GAME_SECONDS)?;
        Some(Interval::new(start, end)?)
    };
    let participants: Option<Vec<_>> = competitors
        .iter()
        .map(|value| participant(value, namespace))
        .collect();
    let mut participants = participants?;
    if participants[0].team.key == participants[1].team.key {
        return None;
    }
    participants.sort_by(|first, second| {
        role_order(first.role)
            .cmp(&role_order(second.role))
            .then_with(|| first.team.key.cmp(&second.team.key))
    });
    let scores = if matches!(status, EventStatus::Live | EventStatus::Final) {
        participants[0]
            .score
            .zip(participants[1].score)
            .map(|(first, second)| [first, second])
    } else {
        None
    };
    let reference = FixtureRef {
        provider: namespace.provider().into(),
        sport: SPORT.into(),
        league: scope.league().0.clone(),
        event: format!("{id}:{competition_id}"),
    };
    let key = EventKey(crate::inspection::sports_observation_key([
        reference.provider.as_str(),
        reference.sport.as_str(),
        reference.league.as_str(),
        reference.event.as_str(),
    ]));
    let season = row["season"]["year"]
        .as_u64()
        .filter(|year| (1900..=2200).contains(year))
        .map(|year| year.to_string());
    let roles = participants
        .iter()
        .map(|participant| participant.role)
        .collect();
    let logos = participants
        .iter()
        .flat_map(|participant| participant.logos.iter().cloned())
        .collect();
    let participants = participants
        .into_iter()
        .map(|participant| participant.team)
        .collect();
    Some(FixtureRecord {
        identity: reference,
        event: Event {
            key,
            league: scope.league().clone(),
            participants,
            interval,
            status,
            scores,
        },
        roles,
        season,
        edition: label(&row["season"]["slug"]).map(str::to_owned),
        broadcasts: broadcasts(competition),
        logos,
    })
}

fn broadcasts(competition: &Value) -> Vec<BroadcastOffer> {
    let mut offers = Vec::new();
    if let Some(rows) = competition["geoBroadcasts"].as_array() {
        for broadcast in rows.iter().take(12) {
            let Some(network) = label(&broadcast["media"]["shortName"]) else {
                continue;
            };
            offers.push(BroadcastOffer {
                network: network.to_owned(),
                affiliate: label(&broadcast["media"]["affiliate"]).map(str::to_owned),
                language: label(&broadcast["lang"]).map(str::to_owned),
                region: label(&broadcast["market"]["type"]).map(str::to_owned),
            });
        }
    }
    if let Some(rows) = competition["broadcasts"].as_array() {
        for names in rows
            .iter()
            .take(8)
            .filter_map(|row| row["names"].as_array())
        {
            for network in names.iter().take(8).filter_map(label) {
                if !offers.iter().any(|offer| offer.network == network) && offers.len() < 16 {
                    offers.push(BroadcastOffer {
                        network: network.to_owned(),
                        affiliate: None,
                        language: None,
                        region: None,
                    });
                }
            }
        }
    }
    offers
}

/// A provider-scoped directory entry. Names alone never rewrite a canonical local follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderTeam {
    /// Provider identity associated with the directory and artwork approval.
    pub provider: String,
    /// Provider-scoped discovery identity and safe display text.
    pub team: Team,
    /// Candidate marks needing their own rights and network policy.
    pub logos: Vec<LogoCandidate>,
}

/// Normalizes a generated team directory, rejecting overlong and contradictory entries.
#[cfg(any(test, feature = "test-support"))]
pub fn parse_teams(bytes: &[u8]) -> Result<Vec<ProviderTeam>, FixtureError> {
    parse_teams_for(bytes, Namespace::Generated)
}

pub(super) fn parse_teams_for(
    bytes: &[u8],
    namespace: Namespace,
) -> Result<Vec<ProviderTeam>, FixtureError> {
    let json = document(bytes)?;
    let sport = &json["sports"][0];
    let league = &sport["leagues"][0];
    if namespace == Namespace::Espn && (other_slug(sport, SPORT) || other_slug(league, LEAGUE)) {
        return Err(FixtureError::InvalidResponse);
    }
    let rows = league["teams"]
        .as_array()
        .ok_or(FixtureError::InvalidResponse)?;
    if rows.len() > MAX_RECORDS {
        return Err(FixtureError::LimitExceeded);
    }
    let mut teams = BTreeMap::new();
    for row in rows {
        let team = provider_team(&row["team"], namespace).ok_or(FixtureError::InvalidResponse)?;
        if let Some(previous) = teams.insert(team.team.key.clone(), team.clone())
            && previous != team
        {
            return Err(FixtureError::InvalidResponse);
        }
    }
    Ok(teams.into_values().collect())
}

fn other_slug(value: &Value, expected: &str) -> bool {
    value["slug"].as_str().is_some_and(|slug| slug != expected)
}

struct Participant {
    team: Team,
    logos: Vec<LogoCandidate>,
    role: Role,
    score: Option<u16>,
}

fn participant(value: &Value, namespace: Namespace) -> Option<Participant> {
    let provider = provider_team(&value["team"], namespace)?;
    let score = value["score"]
        .as_u64()
        .and_then(|score| u16::try_from(score).ok())
        .or_else(|| value["score"].as_str()?.parse().ok());
    let role = match value["homeAway"].as_str() {
        Some("home") => Role::Home,
        Some("away") => Role::Away,
        _ => Role::Unspecified,
    };
    Some(Participant {
        team: provider.team,
        logos: provider.logos,
        role,
        score,
    })
}

fn provider_team(value: &Value, namespace: Namespace) -> Option<ProviderTeam> {
    let id = identifier(&value["id"])?;
    let name = label(&value["displayName"]).or_else(|| label(&value["shortDisplayName"]))?;
    let key = TeamKey(format!(
        "fixture:{}:{SPORT}:{LEAGUE}:{id}",
        namespace.provider()
    ));
    let marks = value["logos"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(|logo| {
            artwork(
                &key,
                &logo["href"],
                logo["rel"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .find(|rel| matches!(*rel, "dark" | "light")),
            )
        });
    let logos = artwork(&key, &value["logo"], None)
        .into_iter()
        .chain(marks)
        .collect();
    let initials = label(&value["abbreviation"])
        .filter(|s| s.chars().count() <= 5)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            name.split_whitespace()
                .filter_map(|part| part.chars().next())
                .take(3)
                .flat_map(char::to_uppercase)
                .collect()
        });
    Some(ProviderTeam {
        provider: namespace.provider().to_owned(),
        team: Team {
            key,
            name: name.to_owned(),
            initials,
        },
        logos,
    })
}

fn artwork(team: &TeamKey, value: &Value, variant: Option<&str>) -> Option<LogoCandidate> {
    let href = value.as_str()?;
    if href.len() > 512
        || !href.starts_with("https://")
        || href.contains(['#', '?'])
        || content_url::validate_uncredentialed_http(href).is_err()
        || content_url::validate(href).is_err()
    {
        return None;
    }
    Some(LogoCandidate {
        team: team.clone(),
        href: href.to_owned(),
        variant: variant.map(str::to_owned),
    })
}

fn status(kind: &Value) -> EventStatus {
    match kind["name"].as_str() {
        Some("STATUS_POSTPONED") => EventStatus::Postponed,
        Some("STATUS_CANCELED") => EventStatus::Canceled,
        Some("STATUS_TBD") => EventStatus::Unknown,
        _ => match kind["state"].as_str() {
            Some("pre") => EventStatus::Scheduled,
            Some("in") => EventStatus::Live,
            Some("post") if kind["completed"].as_bool() == Some(true) => EventStatus::Final,
            _ => EventStatus::Unknown,
        },
    }
}

fn role_order(role: Role) -> u8 {
    match role {
        Role::Away => 0,
        Role::Home => 1,
        Role::Unspecified => 2,
    }
}

fn label(value: &Value) -> Option<&str> {
    let text = value.as_str()?.trim();
    (!text.is_empty() && text.len() <= 120 && !text.chars().any(char::is_control)).then_some(text)
}

fn identifier(value: &Value) -> Option<&str> {
    let text = value.as_str()?;
    (!text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)))
    .then_some(text)
}

fn timestamp(value: &Value) -> Option<i64> {
    let value = value.as_str()?;
    DateTime::parse_from_rfc3339(value)
        .map(|date| date.timestamp())
        .ok()
        .or_else(|| {
            // NBA scoreboard kickoffs can omit seconds while retaining the UTC suffix.
            NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%MZ")
                .ok()
                .map(|date| date.and_utc().timestamp())
        })
}
