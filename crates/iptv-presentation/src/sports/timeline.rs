use iptv_core::sports::{Event, EventStatus, Interval};

/// The prototype's minimum time skipped by a single break.
const MINIMUM_GAP_SECONDS: i64 = 90 * 60;
/// Display extent equivalent to roughly eighteen points at the reference zoom.
const BREAK_SECONDS: i64 = 5 * 60;
/// Keep a live fixture's current area and next ruler caption clear.
const LIVE_BUFFER_SECONDS: i64 = 15 * 60;

/// Evidence for empty time in the currently selected group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coverage {
    /// Local-only, stale, partial or unsupported fixture coverage.
    #[default]
    Unverified,
    /// Verified fresh and complete coverage of all fixtures in this interval.
    FreshComplete(Interval),
}

/// Common time coordinates for Sports rows, ruler and pointer hit testing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    window: Interval,
    breaks: Vec<Interval>,
}

impl Timeline {
    /// Projects a common ruler from all fixtures before visibility filters apply.
    pub fn new(window: Interval, now: i64, coverage: Coverage, events: &[Event]) -> Self {
        Self::with_protected(window, now, coverage, events, &[])
    }

    /// Uses internal occupancy only to veto whole gaps. It never exposes an
    /// actual finish or a score-derived timestamp as a displayed gap boundary.
    pub fn with_protected(
        window: Interval,
        now: i64,
        coverage: Coverage,
        events: &[Event],
        protected: &[Interval],
    ) -> Self {
        let mut projection = Self {
            window,
            breaks: Vec::new(),
        };
        let Coverage::FreshComplete(complete) = coverage else {
            return projection;
        };

        let fixtures = events
            .iter()
            .filter(|event| event.status != EventStatus::Canceled || event.interval.is_some());
        let Some(mut occupied) = fixtures
            .clone()
            .map(|event| event.interval)
            .collect::<Option<Vec<_>>>()
        else {
            // A fixture with no time could occupy any unverified gap.
            return projection;
        };

        let live_overrun = fixtures
            .filter(|event| event.status == EventStatus::Live)
            .filter_map(|event| {
                let interval = event.interval?;
                (interval.start() <= now).then(|| {
                    Interval::new(interval.start(), now.saturating_add(LIVE_BUFFER_SECONDS))
                })?
            })
            .collect::<Vec<_>>();

        occupied.retain(|interval| interval.overlaps(window));
        occupied.sort_unstable();
        let mut previous_end = window.start();
        for interval in occupied {
            if let Some(gap) = Interval::new(previous_end, interval.start())
                && previous_end > window.start()
                && gap.duration() >= MINIMUM_GAP_SECONDS
                && complete.start() <= gap.start()
                && gap.end() <= complete.end()
                && !gap.contains(now)
                && !protected
                    .iter()
                    .chain(&live_overrun)
                    .any(|interval| interval.overlaps(gap))
            {
                projection.breaks.push(gap);
            }
            previous_end = previous_end.max(interval.end());
        }
        projection
    }

    /// Actual UTC span before gap compression.
    pub fn window(&self) -> Interval {
        self.window
    }

    /// Display duration in seconds at the selected linear time-to-pixel scale.
    pub fn duration(&self) -> i64 {
        self.window.duration() - self.breaks.iter().map(skipped).sum::<i64>()
    }

    /// Omitted UTC intervals, in ruler order. Their endpoints remain projectable.
    pub fn breaks(&self) -> impl Iterator<Item = Interval> + '_ {
        self.breaks.iter().copied()
    }

    /// Position in display seconds, or None for an omitted or out-of-window instant.
    pub fn offset(&self, instant: i64) -> Option<i64> {
        if instant < self.window.start() || instant > self.window.end() {
            return None;
        }

        let mut offset = instant - self.window.start();
        for gap in &self.breaks {
            if instant <= gap.start() {
                break;
            }
            if instant < gap.end() {
                return None;
            }
            offset -= skipped(gap);
        }
        Some(offset)
    }

    /// Resolves a ruler or pointer coordinate. The body of a break has no instant.
    pub fn instant(&self, offset: i64) -> Option<i64> {
        if !(0..=self.duration()).contains(&offset) {
            return None;
        }

        let mut projected = offset;
        for gap in &self.breaks {
            let start = gap.start() - self.window.start();
            if projected <= start {
                break;
            }
            if projected < start + BREAK_SECONDS {
                return None;
            }
            projected += skipped(gap);
        }
        Some(self.window.start() + projected)
    }
}

fn skipped(gap: &Interval) -> i64 {
    gap.duration() - BREAK_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_core::sports::{EventKey, LeagueKey};

    fn fixture(key: &str, start: i64, status: EventStatus) -> Event {
        Event {
            key: EventKey(key.into()),
            league: LeagueKey("generated-league".into()),
            participants: Vec::new(),
            interval: Interval::new(start, start + 100),
            status,
            scores: None,
        }
    }

    #[test]
    fn canceled_fixture_occupies_time_only_while_it_has_a_grid_cell() {
        let window = Interval::new(0, 30_000).unwrap();
        let coverage = Coverage::FreshComplete(window);
        let mut events = [
            fixture("generated-game-a", 100, EventStatus::Scheduled),
            fixture("generated-game-b", 9_000, EventStatus::Canceled),
            fixture("generated-game-c", 20_000, EventStatus::Scheduled),
        ];
        let timeline = Timeline::new(window, 50, coverage, &events);
        assert_eq!(timeline.breaks().count(), 2);
        let canceled = timeline.offset(9_050).unwrap();
        assert_eq!(timeline.instant(canceled), Some(9_050));

        events[1].interval = None;
        let timeline = Timeline::new(window, 50, coverage, &events);
        assert_eq!(timeline.breaks().count(), 1);
        assert!(timeline.offset(9_050).is_none());
    }
}
