//! Readout data for one playlist's matching health.

use iptv_core::sports::profile::FixtureCoverage;
use iptv_library::SourceId;

/// A source row keyed by the playlist rather than its display label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceMatchingHealth {
    /// Playlist represented by this row.
    pub source: SourceId,
    /// Match counts for the selected time window.
    pub coverage: MatchingCoverage,
}

/// The game counts available for a localized readout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchingCoverage {
    /// No usable fixture denominator.
    Unknown,
    /// Counts of distinct evaluable fixtures for the selected window.
    Measured {
        /// Fixtures with an explained airing.
        found: u32,
        /// Total fresh, schedule-covered two-team fixtures the backtest can score.
        eligible: u32,
        /// Fixtures available for the unresolved-games view.
        unresolved: u32,
    },
}

impl SourceMatchingHealth {
    /// Project the runtime's source-wide coverage, which deduplicates games across rules.
    pub fn from_coverage(source: SourceId, coverage: FixtureCoverage) -> Self {
        let coverage = if coverage.eligible > 0 && coverage.explained <= coverage.eligible {
            MatchingCoverage::Measured {
                found: coverage.explained,
                eligible: coverage.eligible,
                unresolved: coverage.eligible - coverage.explained,
            }
        } else {
            MatchingCoverage::Unknown
        };
        Self { source, coverage }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_unknown_coverage_from_measured_matches() {
        let source = SourceId(42);
        let health = |explained, eligible| {
            SourceMatchingHealth::from_coverage(
                source,
                FixtureCoverage {
                    explained,
                    eligible,
                },
            )
        };
        assert_eq!(health(0, 0).coverage, MatchingCoverage::Unknown);
        assert_eq!(health(4, 3).coverage, MatchingCoverage::Unknown);
        assert_eq!(
            health(2, 3),
            SourceMatchingHealth {
                source,
                coverage: MatchingCoverage::Measured {
                    found: 2,
                    eligible: 3,
                    unresolved: 1
                },
            }
        );
    }

    #[test]
    fn guide_format_break_leaves_measured_zero_with_known_fixtures() {
        let source = SourceId(42);
        let health = SourceMatchingHealth::from_coverage(
            source,
            FixtureCoverage {
                explained: 0,
                eligible: 4,
            },
        );

        assert_eq!(
            health,
            SourceMatchingHealth {
                source,
                coverage: MatchingCoverage::Measured {
                    found: 0,
                    eligible: 4,
                    unresolved: 4,
                },
            }
        );
    }
}
