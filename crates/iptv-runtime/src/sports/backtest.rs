//! Evaluate rule support against a fresh local schedule snapshot for one source.

use std::collections::{BTreeMap, BTreeSet};

use iptv_core::live::Identity;
use iptv_core::sports::profile::{
    AiringClaim, BacktestReport, BoundProfile, ChannelClass, FixtureCoverage, RuleBacktest,
};
use iptv_core::sports::{Event, EventKey, EventStatus, Interval, LeagueKey, TeamKey};
use iptv_library::SourceId;

const KICKOFF_TOLERANCE_SECS: i64 = 15 * 60;

type Pair<'a> = [&'a TeamKey; 2];
type Kickoffs<'a> = Vec<(i64, &'a EventKey)>;

/// The runtime's coherent fixture observations and source-specific broadcaster hints.
#[derive(Clone, Copy, Debug)]
pub struct BacktestSchedule<'a> {
    /// Window reported to the user. Coverage intervals may include extra time at its edges.
    pub window: Interval,
    /// Time ranges with complete, fresh fixture coverage by league in this snapshot.
    pub covered: &'a BTreeMap<LeagueKey, Interval>,
    /// Independently normalized fixtures from the same fresh schedule as `covered`.
    pub fixtures: &'a [Event],
    /// Fixture keys with a broadcaster hint for the profile's selected source.
    pub broadcaster_hints: &'a BTreeSet<EventKey>,
}

/// One fresh, eligible listing interpreted by a profile and resolved by the runtime.
#[derive(Clone, Copy, Debug)]
pub struct BacktestClaim<'a> {
    /// Exact local channel identity in the evaluated guide snapshot.
    pub channel: &'a Identity,
    /// The interpretation and its contributing rule IDs, including any aliases used.
    pub claim: &'a AiringClaim,
    /// Independently resolved league, when unique.
    pub league: Option<&'a LeagueKey>,
    /// The resolved, distinct participants, when both are known.
    pub participants: Option<Pair<'a>>,
    /// Canonical team independently established for a dedicated team channel.
    pub channel_team: Option<&'a TeamKey>,
}

/// Local diagnostics for a single source and snapshot. Recompute after either input refreshes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceBacktest {
    /// Playlist whose profile and broadcaster hints were evaluated.
    pub source: SourceId,
    /// Scope to check before publishing if the source was recreated during evaluation.
    pub source_incarnation: String,
    /// One row for each profile rule in document order.
    pub report: BacktestReport,
    /// Union of explained fixtures across rules, within the hinted population.
    pub coverage: FixtureCoverage,
    /// Eligible fixture keys without an explained claim, sorted by identity.
    pub unresolved: Vec<EventKey>,
}

enum Outcome<'a> {
    Explained(&'a EventKey),
    Contradicted,
    Ambiguous,
}

#[derive(Default)]
struct RuleCounts<'a> {
    explained: u32,
    contradicted: u32,
    ambiguous: u32,
    fixtures: BTreeSet<&'a EventKey>,
}

impl<'a> RuleCounts<'a> {
    fn record(&mut self, outcome: &Outcome<'a>, eligible: &BTreeSet<&EventKey>) {
        let count = match outcome {
            Outcome::Explained(event) => {
                if eligible.contains(event) {
                    self.fixtures.insert(event);
                }
                &mut self.explained
            }
            Outcome::Contradicted => &mut self.contradicted,
            Outcome::Ambiguous => &mut self.ambiguous,
        };
        *count = count.saturating_add(1);
    }
}

/// Score a profile against one runtime publication. Supply each eligible listing once
/// and only the broadcaster hints for the bound source. Missing fixture coverage
/// produces no rule support. These diagnostics carry no playback authority.
pub fn evaluate<'a>(
    profile: &BoundProfile,
    schedule: BacktestSchedule<'_>,
    claims: impl IntoIterator<Item = BacktestClaim<'a>>,
) -> SourceBacktest {
    let mut eligible = BTreeSet::new();
    let mut index = BTreeMap::<(&LeagueKey, Pair<'_>), Kickoffs<'_>>::new();
    for fixture in schedule.fixtures {
        let Some(kickoff) = covered_kickoff(fixture, schedule.covered) else {
            continue;
        };
        if schedule.window.contains(kickoff) && schedule.broadcaster_hints.contains(&fixture.key) {
            eligible.insert(&fixture.key);
        }
        if let [first, second] = fixture.participants.as_slice()
            && let Some(pair) = distinct_pair([&first.key, &second.key])
        {
            index
                .entry((&fixture.league, pair))
                .or_default()
                .push((kickoff, &fixture.key));
        }
    }
    for kickoffs in index.values_mut() {
        kickoffs.sort_unstable();
        kickoffs.dedup();
    }

    let rule_indices: BTreeMap<_, _> = profile
        .rule_ids()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let mut counts: Vec<_> = profile.rule_ids().map(|_| RuleCounts::default()).collect();
    for listing in claims {
        if !profile.contains_channel(listing.channel) || listing.claim.rule_ids.is_empty() {
            continue;
        }
        let Some(outcome) = outcome(listing, &schedule, &index) else {
            continue;
        };
        let contributing: BTreeSet<_> = listing
            .claim
            .rule_ids
            .iter()
            .filter_map(|id| rule_indices.get(id.as_str()))
            .copied()
            .collect();
        for index in contributing {
            counts[index].record(&outcome, &eligible);
        }
    }

    let eligible_count = metric_count(eligible.len());
    let mut found = BTreeSet::new();
    let rules = profile
        .rule_ids()
        .zip(counts)
        .map(|(id, counts)| {
            let explained = metric_count(counts.fixtures.len());
            found.extend(counts.fixtures);
            RuleBacktest {
                rule_id: id.to_owned(),
                explained: counts.explained,
                contradicted: counts.contradicted,
                ambiguous: counts.ambiguous,
                coverage: FixtureCoverage {
                    explained,
                    eligible: eligible_count,
                },
            }
        })
        .collect();
    SourceBacktest {
        source: SourceId(profile.source()),
        source_incarnation: profile.incarnation().to_owned(),
        report: BacktestReport { rules },
        coverage: FixtureCoverage {
            explained: metric_count(found.len()),
            eligible: eligible_count,
        },
        unresolved: eligible
            .difference(&found)
            .map(|&event| event.clone())
            .collect(),
    }
}

fn outcome<'a>(
    listing: BacktestClaim<'_>,
    schedule: &BacktestSchedule<'_>,
    index: &BTreeMap<(&LeagueKey, Pair<'_>), Kickoffs<'a>>,
) -> Option<Outcome<'a>> {
    let claim = listing.claim;
    if claim.flags.filler || claim.flags.replay {
        return None;
    }
    let kickoff = claim
        .kickoff
        .filter(|&time| schedule.window.contains(time))?;
    let league = listing.league?;
    let pair = distinct_pair(listing.participants?)?;
    let covered = schedule.covered.get(league)?;
    let earliest = kickoff.checked_sub(KICKOFF_TOLERANCE_SECS)?;
    let latest = kickoff.checked_add(KICKOFF_TOLERANCE_SECS)?;
    if !covered.contains(earliest) || !covered.contains(latest) {
        // A clipped horizon cannot establish uniqueness or absence at the edge.
        return None;
    }
    if claim.channel_class == ChannelClass::Team
        && listing
            .channel_team
            .is_some_and(|team| !team.0.is_empty() && !pair.contains(&team))
    {
        return Some(Outcome::Contradicted);
    }
    let Some(kickoffs) = index.get(&(league, pair)) else {
        return Some(Outcome::Contradicted);
    };
    let start = kickoffs.partition_point(|(time, _)| *time < earliest);
    let end = kickoffs.partition_point(|(time, _)| *time <= latest);
    match &kickoffs[start..end] {
        [(_, event)] => Some(Outcome::Explained(event)),
        [] if claim.flags.live => Some(Outcome::Contradicted),
        [] => None,
        _ => Some(Outcome::Ambiguous),
    }
}

fn covered_kickoff(fixture: &Event, covered: &BTreeMap<LeagueKey, Interval>) -> Option<i64> {
    if matches!(
        fixture.status,
        EventStatus::Postponed | EventStatus::Canceled | EventStatus::Unknown
    ) || fixture.key.0.is_empty()
        || fixture.league.0.is_empty()
    {
        return None;
    }
    let kickoff = fixture.interval?.start();
    covered
        .get(&fixture.league)?
        .contains(kickoff)
        .then_some(kickoff)
}

fn distinct_pair(mut pair: Pair<'_>) -> Option<Pair<'_>> {
    if pair[0] == pair[1] || pair.iter().any(|team| team.0.is_empty()) {
        return None;
    }
    pair.sort_unstable();
    Some(pair)
}

fn metric_count(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
