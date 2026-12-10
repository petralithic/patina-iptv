//! The row of recently watched live channels under the play bar's
//! controls (#770): one press away from the video, a way back to the
//! channels watched before this one.
//!
//! The runtime owns the list (`iptv_core::favorites::Recent`: live
//! channels only, newest first, kept across restarts). The row shows the
//! first [`LIMIT`] of them that are not on screen now. A remote moves
//! along it by channel identity ([`RowFocus`]), so a list that changes
//! under the focus (a channel started playing and left the row) keeps it
//! on a channel rather than on a place.

/// The most channels the row shows.
pub const LIMIT: usize = 15;

/// The row's channels: `recent` (newest first) without `current`, the
/// channel on screen (or the one a zap is about to tune), at most
/// [`LIMIT`] of them.
pub fn channels(recent: &[usize], current: Option<usize>) -> Vec<usize> {
    recent
        .iter()
        .copied()
        .filter(|&channel| Some(channel) != current)
        .take(LIMIT)
        .collect()
}

/// Remote focus in the row, by channel key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowFocus {
    key: Option<String>,
}

impl RowFocus {
    /// The focused key, once focus entered the row.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// Where the focus shows among `keys` (the row's channel keys, in
    /// order): its channel's place, or the first channel when its channel
    /// left the row. `None` for an empty row or before focus entered it.
    pub fn index(&self, keys: &[String]) -> Option<usize> {
        if self.key.is_none() || keys.is_empty() {
            return None;
        }
        Some(self.exact(keys).unwrap_or(0))
    }

    /// The focused channel's place among `keys`, only while it is there:
    /// what OK plays and a move starts from. A row that changed under the
    /// focus (a pending zap cancelled, a channel started) never makes OK
    /// play a channel other than the focused one.
    pub fn exact(&self, keys: &[String]) -> Option<usize> {
        let key = self.key.as_deref()?;
        keys.iter().position(|k| k == key)
    }

    /// Focus takes the channel it shows on ([`Self::index`]): after its
    /// channel left the row, the first. `None` for an empty row.
    pub fn settle(&mut self, keys: &[String]) -> Option<usize> {
        let at = self.index(keys)?;
        self.key = Some(keys[at].clone());
        Some(at)
    }

    /// Focus enters the row: on the channel it was on when that is still
    /// in the row, else on the first (the channel watched last).
    pub fn enter(&mut self, keys: &[String]) -> Option<usize> {
        let at = match self.key.as_deref() {
            Some(key) => keys.iter().position(|k| k == key).unwrap_or(0),
            None => 0,
        };
        self.key = keys.get(at).cloned();
        self.key.as_ref().map(|_| at)
    }

    /// Moves `step` channels along the row, stopping at its ends. A focus
    /// whose channel left the row does not move: it settles on the channel
    /// it shows on ([`Self::settle`]).
    pub fn step(&mut self, step: isize, keys: &[String]) -> Option<usize> {
        let Some(from) = self.exact(keys) else {
            return self.settle(keys);
        };
        let to = (from as isize + step).clamp(0, keys.len() as isize - 1) as usize;
        self.key = Some(keys[to].clone());
        Some(to)
    }

    /// Focus on `key` (a press on its channel).
    pub fn set(&mut self, key: &str) {
        self.key = Some(key.to_owned());
    }

    /// Forgets the focus: the bar hid.
    pub fn clear(&mut self) {
        self.key = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_row_leaves_out_the_channel_on_screen_and_stops_at_its_limit() {
        assert_eq!(channels(&[4, 9, 2], Some(4)), [9, 2]);
        assert_eq!(channels(&[4, 9, 2], Some(9)), [4, 2], "a zap's target");
        assert_eq!(channels(&[4, 9, 2], None), [4, 9, 2]);
        assert!(channels(&[4], Some(4)).is_empty(), "nothing to go back to");
        let long: Vec<usize> = (0..40).collect();
        let row = channels(&long, Some(0));
        assert_eq!(row.len(), LIMIT);
        assert_eq!(row.first(), Some(&1));
        assert_eq!(row.last(), Some(&LIMIT));
    }

    #[test]
    fn focus_follows_the_channel_and_stops_at_the_ends() {
        let row = keys(&["b", "c", "d"]);
        let mut focus = RowFocus::default();
        assert_eq!(focus.index(&row), None, "not entered yet");
        assert_eq!(focus.step(1, &row), None);
        assert_eq!(focus.enter(&row), Some(0));
        assert_eq!(focus.key(), Some("b"));
        assert_eq!(focus.step(-1, &row), Some(0), "stops at the first");
        assert_eq!(focus.step(5, &row), Some(2), "stops at the last");
        assert_eq!(focus.key(), Some("d"));
        // A channel played meanwhile moves d along: focus stays on d.
        let row = keys(&["a", "b", "c", "d"]);
        assert_eq!(focus.index(&row), Some(3));
        // Back in from elsewhere in the bar, on the same channel.
        assert_eq!(focus.enter(&row), Some(3));
    }

    #[test]
    fn a_focused_channel_that_leaves_the_row_hands_focus_to_the_first() {
        let mut focus = RowFocus::default();
        focus.set("c");
        // c started playing: it is on screen, so no longer in the row.
        let row = keys(&["b", "d"]);
        assert_eq!(focus.index(&row), Some(0), "it shows on the first");
        assert_eq!(focus.exact(&row), None, "but nothing is focused to act on");
        assert_eq!(focus.step(1, &row), Some(0), "a move first settles");
        assert_eq!(focus.key(), Some("b"));
        assert_eq!(focus.exact(&row), Some(0));
        assert_eq!(focus.step(1, &row), Some(1));
        assert_eq!(focus.key(), Some("d"));
        assert_eq!(focus.index(&[]), None, "an empty row has no focus");
        assert_eq!(focus.enter(&[]), None);
        assert_eq!(focus.key(), None);
        focus.set("b");
        focus.clear();
        assert_eq!(focus.index(&row), None);
    }
}
