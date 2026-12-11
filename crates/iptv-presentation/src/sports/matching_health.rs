//! Readout data for one playlist's matching health.

use iptv_core::sports::profile::FixtureCoverage;
use iptv_library::SourceId;

const MIN_COMPARABLE_FIXTURES: u32 = 5;
const MIN_BASELINE_MATCHES: u32 = 2;
const MATERIAL_DROP_PERCENT: u128 = 25;

/// A source row keyed by the playlist rather than its display label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceMatchingHealth {
    /// Playlist represented by this row.
    pub source: SourceId,
    /// Distinct games with a uniquely explained airing in the evaluated window.
    pub matched_games: u32,
    /// Plausible sports listings that still need an explanation.
    pub unresolved_airings: u32,
    /// Change relative to the playlist's recent comparable result.
    pub trend: MatchingTrend,
}

/// Schedule coverage from a comparable recent evaluation of the same playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchingBaseline {
    /// Playlist that produced this baseline.
    pub source: SourceId,
    /// The earlier coverage used only to compare matching trends.
    pub coverage: FixtureCoverage,
}

/// Whether the source's recent coverage gives evidence of a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchingTrend {
    /// Recent comparable coverage with enough support is unavailable.
    Unknown,
    /// Current coverage held up against the earlier evaluation.
    Stable,
    /// The fraction of fixtures explained dropped materially.
    Dropped,
}

impl SourceMatchingHealth {
    /// Project the current backtest and an optional comparable recent baseline.
    ///
    /// The caller verifies that the baseline refers to the same source incarnation
    /// and has a comparable window and schedule. Report a drop of at least 25% relative
    /// to the baseline fraction, with at least five evaluable fixtures in each snapshot
    /// and at least two matches in the baseline. The row exposes counts for this source.
    pub fn from_backtest(
        source: SourceId,
        current: FixtureCoverage,
        unresolved_airings: u32,
        baseline: Option<MatchingBaseline>,
    ) -> Self {
        let trend = baseline
            .filter(|earlier| earlier.source == source)
            .map_or(MatchingTrend::Unknown, |earlier| {
                compare_coverage(current, earlier.coverage)
            });
        Self {
            source,
            matched_games: current.explained,
            unresolved_airings,
            trend,
        }
    }
}

fn compare_coverage(current: FixtureCoverage, baseline: FixtureCoverage) -> MatchingTrend {
    if [current, baseline].into_iter().any(|coverage| {
        coverage.eligible < MIN_COMPARABLE_FIXTURES || coverage.explained > coverage.eligible
    }) || baseline.explained < MIN_BASELINE_MATCHES
    {
        return MatchingTrend::Unknown;
    }
    // Cross-multiply to compare coverage fractions without rounding.
    let current_scaled = u128::from(current.explained) * u128::from(baseline.eligible);
    let baseline_scaled = u128::from(baseline.explained) * u128::from(current.eligible);
    if current_scaled * 100 <= baseline_scaled * (100 - MATERIAL_DROP_PERCENT) {
        MatchingTrend::Dropped
    } else {
        MatchingTrend::Stable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: SourceId = SourceId(42);

    fn coverage(explained: u32, eligible: u32) -> FixtureCoverage {
        FixtureCoverage {
            explained,
            eligible,
        }
    }

    fn baseline(explained: u32, eligible: u32) -> MatchingBaseline {
        MatchingBaseline {
            source: SOURCE,
            coverage: coverage(explained, eligible),
        }
    }

    #[test]
    fn counts_airings_independently_and_needs_a_comparable_baseline() {
        let current = coverage(8, 20);
        let health = SourceMatchingHealth::from_backtest(SOURCE, current, 3, None);
        assert_eq!(
            health,
            SourceMatchingHealth {
                source: SOURCE,
                matched_games: 8,
                unresolved_airings: 3,
                trend: MatchingTrend::Unknown,
            }
        );

        for earlier in [
            MatchingBaseline {
                source: SourceId(1),
                ..baseline(9, 10)
            },
            baseline(1, 20),
            baseline(2, 4),
            baseline(21, 20),
        ] {
            assert_eq!(
                SourceMatchingHealth::from_backtest(SOURCE, current, 3, Some(earlier)).trend,
                MatchingTrend::Unknown,
            );
        }
        assert_eq!(
            SourceMatchingHealth::from_backtest(SOURCE, coverage(0, 0), 3, Some(baseline(9, 10)))
                .trend,
            MatchingTrend::Unknown,
        );
    }

    #[test]
    fn compares_fractions_when_fixture_totals_change() {
        let observed = |matches, fixtures| {
            SourceMatchingHealth::from_backtest(
                SOURCE,
                coverage(matches, fixtures),
                3,
                Some(baseline(8, 10)),
            )
            .trend
        };
        assert_eq!(observed(4, 5), MatchingTrend::Stable);
        assert_eq!(observed(13, 20), MatchingTrend::Stable);
        assert_eq!(observed(12, 20), MatchingTrend::Dropped);
    }

    #[test]
    fn detects_a_format_break_even_with_low_usual_schedule_coverage() {
        let health =
            SourceMatchingHealth::from_backtest(SOURCE, coverage(0, 24), 3, Some(baseline(2, 20)));
        assert_eq!(
            health,
            SourceMatchingHealth {
                source: SOURCE,
                matched_games: 0,
                unresolved_airings: 3,
                trend: MatchingTrend::Dropped,
            },
        );
    }
}
