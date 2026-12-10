//! Bounded, coherent sports evidence reads over the effective guide.
use super::{Result, digest, scope};
use crate::{Store, StoreError};
use iptv_epg::FeedId;
use iptv_library::SourceId;
use iptv_library::inspection::{CandidateRef, ChannelRef, InspectionError, Query, TimeWindow};
use iptv_providers::ContentId;
use rusqlite::{params, params_from_iter, types::Value};
use std::collections::BTreeMap;

const MAX_CHANNELS: usize = 12_000;
const MAX_AIRINGS: usize = 18_000;
const MAX_TITLE: usize = 512;
/// One day lets a regular daily guide refresh replace evidence before it expires.
pub const GUIDE_FRESH_SECONDS: i64 = 36 * 3_600;
const MAX_PREFERENCES: u32 = 256;

/// One admitted guide observation. Times include the effective group offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SportsAiring {
    pub channel: ChannelRef,
    pub source_incarnation: String,
    pub source_name: String,
    pub channel_name: String,
    pub station: Option<CandidateRef>,
    pub station_verified: bool,
    pub from: i64,
    pub to: i64,
    pub title: String,
    pub category: String,
    pub explicit_end: bool,
    pub fresh_until: Option<i64>,
    pub revision: String,
}

/// An explicit, exact rejection of one local option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SportsDismissal {
    pub channel: ChannelRef,
    pub source_incarnation: String,
    pub event: String,
    pub revision: String,
}

/// Canonical profile follow, independent of the currently enabled sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SportsPreference {
    League(String),
    Team(String),
}

/// A coherent bounded read. A partial/truncated read cannot prove absence.
#[derive(Debug)]
pub struct SportsEvidence {
    pub airings: Vec<SportsAiring>,
    pub channels: Vec<(ChannelRef, String, String, String)>,
    pub complete: bool,
    pub stale: bool,
    pub follows: Vec<SportsPreference>,
}

struct SelectedChannel {
    key: ChannelRef,
    name: String,
}

impl SportsPreference {
    fn columns(&self) -> (&'static str, &str) {
        match self {
            Self::League(key) => ("league", key),
            Self::Team(key) => ("team", key),
        }
    }
}

impl Store {
    /// Reads Sports candidates in one database snapshot on the analysis lane.
    pub fn sports_evidence(
        &self,
        query: &Query,
        window: TimeWindow,
        now: i64,
        channel: Option<&ChannelRef>,
    ) -> Result<SportsEvidence> {
        if !window.valid()
            || !query.text.is_empty()
            || query.cursor.is_some()
            || query.include_hidden
        {
            return Ok(Err(InspectionError::InvalidRequest));
        }
        self.read_snapshot(|store| {
            let ids = match scope(store, query)? {
                Ok(value) => value,
                Err(error) => return Ok(Err(error)),
            };
            if channel.is_some_and(|channel| !ids.contains(&channel.source)) {
                return Ok(Err(InspectionError::InvalidRequest));
            }
            let mut output = SportsEvidence {
                airings: Vec::new(),
                channels: Vec::new(),
                complete: true,
                stale: false,
                follows: if channel.is_none() {
                    store.sports_follows()?
                } else {
                    Vec::new()
                },
            };
            let mut channels_examined = 0;
            for source in ids {
                let remaining = MAX_CHANNELS - channels_examined;
                if remaining == 0 || output.airings.len() == MAX_AIRINGS {
                    output.complete = false;
                    break;
                }
                let selected = store.sports_channels(source, channel, remaining + 1)?;
                let (source_name, incarnation): (String, String) = store.conn.query_row(
                    "SELECT s.name, r.incarnation FROM sources s
                     JOIN guide_revisions r ON r.source_id=s.id WHERE s.id=?1",
                    [source.0],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let mut builder = Collect {
                    store,
                    window,
                    now,
                    source,
                    incarnation,
                    source_name,
                    feeds: BTreeMap::new(),
                    output: &mut output,
                };
                let limited = selected.len() > remaining;
                for selected in selected.into_iter().take(remaining) {
                    channels_examined += 1;
                    if builder.output.airings.len() == MAX_AIRINGS {
                        builder.output.complete = false;
                        break;
                    }
                    builder.channel(selected)?;
                }
                if limited {
                    output.complete = false;
                    break;
                }
            }
            output.complete &= channels_examined > 0;
            Ok(Ok(output))
        })
    }

    fn sports_channels(
        &self,
        source: SourceId,
        channel: Option<&ChannelRef>,
        limit: usize,
    ) -> crate::Result<Vec<SelectedChannel>> {
        let mut args = vec![
            Value::Integer(source.0),
            Value::Text(
                channel
                    .map_or("", |channel| channel.content.as_str())
                    .to_owned(),
            ),
            Value::Integer(limit as i64),
        ];
        let allowed = self.inspection_live_filter("ch", "o", &mut args);
        let requested = if channel.is_some() { "ch.id=?2" } else { "?2=''" };
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT ch.id, substr(COALESCE(o.custom_name, ch.name), 1, 512)
             FROM channels ch LEFT JOIN channel_overlays o
                  ON o.source_id=ch.source_id AND o.channel_id=ch.id
             WHERE ch.source_id=?1 AND {requested}
                   AND COALESCE(o.hidden,0)=0 AND ({allowed})
             ORDER BY ch.id LIMIT ?3"
        ))?;
        let rows = statement.query_map(params_from_iter(args), |row| {
            Ok(SelectedChannel {
                key: ChannelRef {
                    source,
                    content: ContentId::from_stored(row.get::<_, String>(0)?),
                },
                name: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn sports_follows(&self) -> crate::Result<Vec<SportsPreference>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT kind, follow_key FROM sports_follows ORDER BY kind, follow_key LIMIT ?1",
        )?;
        let rows = statement.query_map([MAX_PREFERENCES], |row| {
            let key = row.get(1)?;
            Ok(if row.get_ref(0)?.as_str()? == "league" {
                SportsPreference::League(key)
            } else {
                SportsPreference::Team(key)
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Inserts or deletes one durable follow on the writer lane.
    pub fn set_sports_follow(
        &mut self,
        follow: &SportsPreference,
        enabled: bool,
    ) -> crate::Result<Vec<SportsPreference>> {
        let (kind, key) = follow.columns();
        if key.is_empty()
            || key.len() > 160
            || key
                .bytes()
                .any(|byte| !byte.is_ascii_alphanumeric() && !b"-:_.".contains(&byte))
        {
            return Err(StoreError::InvalidData("invalid sports follow key".into()));
        }
        let tx = self.conn.transaction()?;
        if enabled {
            let count: u32 =
                tx.query_row("SELECT COUNT(*) FROM sports_follows", [], |row| row.get(0))?;
            if count >= MAX_PREFERENCES
                && !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sports_follows WHERE kind=?1 AND follow_key=?2)",
                    params![kind, key],
                    |row| row.get::<_, bool>(0),
                )?
            {
                return Err(StoreError::InvalidData("too many sports follows".into()));
            }
            tx.execute(
                "INSERT OR IGNORE INTO sports_follows VALUES (?1,?2)",
                params![kind, key],
            )?;
        } else {
            tx.execute(
                "DELETE FROM sports_follows WHERE kind=?1 AND follow_key=?2",
                params![kind, key],
            )?;
        }
        tx.commit()?;
        self.sports_follows()
    }

    pub fn sports_dismissed(&self, dismissal: &SportsDismissal) -> crate::Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sports_dismissals WHERE source_id=?1 AND source_incarnation=?2
                            AND event_key=?3 AND channel_id=?4 AND airing_revision=?5)",
            params![dismissal.channel.source.0, dismissal.source_incarnation, dismissal.event,
                dismissal.channel.content.as_str(), dismissal.revision],
            |row| row.get(0),
        )?)
    }

    /// Records a correction only if its original source still exists unchanged.
    pub fn dismiss_sports_airing(&mut self, dismissal: &SportsDismissal) -> crate::Result<bool> {
        if !self.source_policy(dismissal.channel.source)?.enabled
            || self.source_incarnation(dismissal.channel.source)? != dismissal.source_incarnation
        {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO sports_dismissals VALUES (?1,?2,?3,?4,?5)",
            params![
                dismissal.channel.source.0,
                dismissal.source_incarnation,
                dismissal.event,
                dismissal.channel.content.as_str(),
                dismissal.revision
            ],
        )?;
        Ok(true)
    }
}

type FeedEvidence = (Option<String>, Option<i64>);
struct Collect<'a> {
    store: &'a Store,
    window: TimeWindow,
    now: i64,
    source: SourceId,
    incarnation: String,
    source_name: String,
    feeds: BTreeMap<FeedId, FeedEvidence>,
    output: &'a mut SportsEvidence,
}

struct Binding {
    candidate: CandidateRef,
    verified: bool,
    fresh_until: Option<i64>,
}

impl Collect<'_> {
    fn binding(&mut self, selected: &SelectedChannel) -> crate::Result<Option<Binding>> {
        use iptv_epg::{ChannelKey, MatchKind};
        let content = selected.key.content.as_str();
        let Some((feed, epg_channel, kind)) = self
            .store
            .epg_binding(self.source, &ChannelKey::new(content))?
        else {
            return Ok(None);
        };
        let feed_evidence = match self.feeds.entry(feed) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let incarnation = self
                    .store
                    .inspection_stored_feed_incarnation(self.source, feed)?;
                let freshest = self.store.conn.query_row(
                    "SELECT f.fetched_at FROM epg_feeds f
                     JOIN epg_guides g ON g.source_id=f.source_id
                     JOIN epg_feed_results r ON r.source_id=f.source_id AND r.feed_id=f.feed_id
                     WHERE f.source_id=?1 AND f.feed_id=?2 AND r.error_kind IS NULL
                           AND g.last_error_kind IS NULL AND g.replaced_at IS NOT NULL",
                    params![self.source.0, feed.0],
                    |row| row.get::<_, i64>(0),
                );
                use rusqlite::OptionalExtension;
                let fresh_until = freshest
                    .optional()?
                    .filter(|instant| *instant <= self.now)
                    .and_then(|instant| instant.checked_add(GUIDE_FRESH_SECONDS));
                entry.insert((incarnation, fresh_until))
            }
        };
        let Some(incarnation) = &feed_evidence.0 else {
            self.output.stale = true;
            return Ok(None);
        };
        // Automatic name and case-insensitive fallback matches do not establish
        // station identity. An explicit override must name this particular feed.
        let verified = self.store.conn.query_row(
            "SELECT c.epg_id, o.epg_mode, o.epg_source, o.epg_channel
             FROM channels c LEFT JOIN channel_overlays o ON o.source_id=c.source_id AND o.channel_id=c.id
             WHERE c.source_id=?1 AND c.id=?2",
            params![self.source.0, content],
            |row| Ok(match kind {
                MatchKind::Override => row.get::<_, Option<String>>(1)?.as_deref() == Some("xmltv")
                    && row.get::<_, Option<u32>>(2)? == Some(feed.0)
                    && row.get::<_, Option<String>>(3)?.as_deref() == Some(&epg_channel),
                MatchKind::TvgId => row.get::<_, Option<String>>(0)?.as_deref() == Some(&epg_channel),
                MatchKind::Name => false,
            }),
        )?;
        Ok(Some(Binding {
            candidate: CandidateRef {
                source: self.source,
                feed,
                incarnation: incarnation.clone(),
                epg_channel,
            },
            verified,
            fresh_until: feed_evidence.1,
        }))
    }

    fn channel(&mut self, selected: SelectedChannel) -> crate::Result<()> {
        if self
            .store
            .guide_channel_blocked(self.source, selected.key.content.as_str())?
        {
            return Ok(());
        }
        self.output.channels.push((
            selected.key.clone(),
            self.incarnation.clone(),
            self.source_name.clone(),
            selected.name.clone(),
        ));
        let Some(binding) = self.binding(&selected)? else {
            self.output.complete = false;
            return Ok(());
        };
        let fresh = binding
            .fresh_until
            .is_some_and(|fresh_until| fresh_until > self.now);
        self.output.stale |= !fresh;
        self.output.complete &= fresh && binding.verified;
        let offset = self
            .store
            .channel_guide_offset_seconds(self.source, selected.key.content.as_str())?;
        let limit = MAX_AIRINGS - self.output.airings.len();
        let mut statement = self.store.conn.prepare_cached(
            "SELECT p.start, p.stop, substr(p.title,1,?6), substr(p.category,1,?6),
                    p.flags & 1, length(p.title)
             FROM epg_bindings b JOIN epg_programs p ON p.channel_id=b.epg_channel_id
             WHERE b.source_id=?1 AND b.channel_key=?2 AND p.stop>?3 AND p.start<?4
             ORDER BY p.start LIMIT ?5",
        )?;
        let mut rows = statement.query(params![
            self.source.0,
            selected.key.content.as_str(),
            self.window.from.saturating_sub(offset),
            self.window.to.saturating_sub(offset),
            limit as i64 + 1,
            MAX_TITLE as i64,
        ])?;
        let mut cursor = self.window.from;
        while let Some(row) = rows.next()? {
            if self.output.airings.len() == MAX_AIRINGS {
                self.output.complete = false;
                break;
            }
            let from = row.get::<_, i64>(0)?.saturating_add(offset);
            let to = row.get::<_, i64>(1)?.saturating_add(offset);
            let title: String = row.get(2)?;
            let category = row.get::<_, Option<String>>(3)?.unwrap_or_default();
            let explicit_end = row.get::<_, bool>(4)?;
            let length = row.get::<_, i64>(5)?;
            self.output.complete &= explicit_end
                && from <= cursor
                && to > from
                && usable_title(&title, &selected.name)
                && length <= MAX_TITLE as i64;
            cursor = cursor.max(to);
            if length > MAX_TITLE as i64 || to <= from {
                continue;
            }
            let candidate = &binding.candidate;
            let revision = digest([
                self.source.0.to_string(),
                self.incarnation.clone(),
                selected.key.content.to_string(),
                candidate.feed.0.to_string(),
                candidate.incarnation.clone(),
                candidate.epg_channel.clone(),
                from.to_string(),
                to.to_string(),
                title.clone(),
                category.clone(),
                explicit_end.to_string(),
                binding.verified.to_string(),
            ]);
            self.output.airings.push(SportsAiring {
                channel: selected.key.clone(),
                source_incarnation: self.incarnation.clone(),
                source_name: self.source_name.clone(),
                channel_name: selected.name.clone(),
                station: Some(candidate.clone()),
                station_verified: binding.verified,
                from,
                to,
                title,
                category,
                explicit_end,
                fresh_until: binding.fresh_until,
                revision,
            });
        }
        self.output.complete &= cursor >= self.window.to;
        Ok(())
    }
}

fn usable_title(title: &str, channel: &str) -> bool {
    let title = title.trim();
    !title.is_empty()
        && !title.eq_ignore_ascii_case(channel.trim())
        && ![
            "no information",
            "no program",
            "to be announced",
            "tba",
            "off air",
        ]
        .iter()
        .any(|filler| title.eq_ignore_ascii_case(filler))
}
