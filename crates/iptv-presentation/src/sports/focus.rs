use iptv_core::sports::{Event, EventKey, Interval};

use crate::guide::Move;

use super::{GroupKey, Row, RowKey};

/// Identity and UTC anchor of a focused game across data and viewport changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    /// Selected guide group.
    pub group: GroupKey,
    /// The row on which the event was focused.
    pub row: Option<RowKey>,
    /// The underlying game, potentially shared by other rows.
    pub event: Option<EventKey>,
    /// The requested time for vertical movement and recovery if the game disappears.
    pub anchor: i64,
    interval: Option<Interval>,
}

impl Focus {
    /// Focus starts at the group until its data is available.
    pub fn new(group: GroupKey, anchor: i64) -> Self {
        Self {
            group,
            row: None,
            event: None,
            anchor,
            interval: None,
        }
    }

    /// Select a visible game through the pointer, row navigation, or an explicit jump.
    pub fn select(&mut self, row: &Row<'_>, event: &Event) {
        if let Some(event) = row
            .events
            .iter()
            .find(|candidate| candidate.key == event.key)
        {
            self.set(row, event);
            if let Some(interval) = event.interval {
                self.anchor = interval.start();
            }
        }
    }

    /// Retains the same row and event, then falls back within the row and finally the group.
    pub fn reconcile(&mut self, rows: &[Row<'_>]) {
        let focused_row = rows.iter().find(|row| Some(&row.key) == self.row.as_ref());
        if let Some(row) = focused_row {
            if let Some(event) = row
                .events
                .iter()
                .find(|event| Some(&event.key) == self.event.as_ref())
            {
                if let Some(interval) = event.interval
                    && self.interval.map(Interval::start) != Some(interval.start())
                {
                    self.anchor = interval.start();
                }
                self.set(row, event);
                return;
            }
        }
        // A timed event may move to the TBD strip (or vice versa) after a
        // schedule correction. Stay with that identity across the two surfaces.
        if let Some((row, event)) = event_in_rows(rows, self.event.as_ref())
            && (focused_row.is_none() || self.interval.is_none() != event.interval.is_none())
        {
            self.select(row, event);
            return;
        }
        if let Some(row) = focused_row
            && let Some(event) = nearest(row, self.anchor)
        {
            self.set(row, event);
            return;
        }
        self.focus_at(rows, self.anchor);
    }

    /// Moves within the row in time order or to the closest event on the adjacent row.
    pub fn step(&mut self, rows: &[Row<'_>], direction: Move) -> bool {
        self.reconcile(rows);
        let Some((index, row)) = rows
            .iter()
            .enumerate()
            .find(|(_, row)| Some(&row.key) == self.row.as_ref())
        else {
            return false;
        };

        match direction {
            Move::Left | Move::Right => {
                let Some(index) = row
                    .events
                    .iter()
                    .position(|event| Some(&event.key) == self.event.as_ref())
                else {
                    return false;
                };
                let next = if direction == Move::Left {
                    index.checked_sub(1)
                } else {
                    index.checked_add(1)
                };
                let Some(event) = next.and_then(|index| row.events.get(index)) else {
                    return false;
                };
                self.select(row, event);
            }
            Move::Up | Move::Down => {
                let next = if direction == Move::Up {
                    index.checked_sub(1)
                } else {
                    index.checked_add(1)
                };
                let Some(row) = next.and_then(|index| rows.get(index)) else {
                    return false;
                };
                let Some(event) = nearest(row, self.anchor) else {
                    return false;
                };
                self.set(row, event);
            }
        }
        true
    }

    /// Restores the real-time anchor and focuses the nearest game, where available.
    pub fn now(&mut self, rows: &[Row<'_>], now: i64) {
        self.focus_at(rows, now);
    }

    fn focus_at(&mut self, rows: &[Row<'_>], anchor: i64) {
        self.anchor = anchor;
        let nearest = rows
            .iter()
            .filter_map(|row| nearest(row, anchor).map(|event| (row, event)))
            .min_by_key(|(_, event)| distance(event, anchor));
        if let Some((row, event)) = nearest {
            self.set(row, event);
        } else {
            self.row = None;
            self.event = None;
            self.interval = None;
        }
    }

    fn set(&mut self, row: &Row<'_>, event: &Event) {
        self.row = Some(row.key.clone());
        self.event = Some(event.key.clone());
        self.interval = event.interval;
    }
}

fn nearest<'a>(row: &Row<'a>, anchor: i64) -> Option<&'a Event> {
    row.events
        .iter()
        .copied()
        .min_by_key(|event| distance(event, anchor))
}

fn distance(event: &Event, anchor: i64) -> u64 {
    event.interval.map_or(u64::MAX, |interval| {
        if anchor < interval.start() {
            anchor.abs_diff(interval.start())
        } else {
            anchor.abs_diff(anchor.min(interval.end() - 1))
        }
    })
}

fn event_in_rows<'r, 'e>(
    rows: &'r [Row<'e>],
    key: Option<&EventKey>,
) -> Option<(&'r Row<'e>, &'e Event)> {
    let key = key?;
    rows.iter().find_map(|row| {
        row.events
            .iter()
            .copied()
            .find(|event| &event.key == key)
            .map(|event| (row, event))
    })
}
