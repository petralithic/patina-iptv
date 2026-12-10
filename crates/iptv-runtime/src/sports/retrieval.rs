//! Find the unique schedule candidate for the two sides named by a guide listing.

use super::{directory, fixtures::FixtureRecord};
use iptv_core::sports::{EventStatus, leagues::league};
use std::collections::{BTreeMap, BTreeSet};

const EARLY_SECONDS: i64 = 90 * 60;
const LATE_SECONDS: i64 = 30 * 60;
const MAX_AFFIX_WORDS: usize = 4;
// Long compound names still fit comfortably within this description search.
const MAX_DESCRIPTION_NAME_WORDS: usize = 8;

struct Scheduled<'a> {
    record: &'a FixtureRecord,
    kickoff: i64,
    names: [BTreeSet<String>; 2],
}

impl Scheduled<'_> {
    fn near(&self, start: i64) -> bool {
        (self.kickoff.saturating_sub(EARLY_SECONDS)..=self.kickoff.saturating_add(LATE_SECONDS))
            .contains(&start)
    }
}

pub(super) struct Retrieval<'a> {
    schedule: Vec<Scheduled<'a>>,
    by_name: BTreeMap<String, Vec<usize>>,
    kickoffs: Vec<i64>,
}

pub(super) enum Match<'a> {
    /// No fixture in the schedule explains this title.
    Unknown,
    /// The names occur in the schedule, but cannot establish a unique current game.
    Abstain,
    /// Both names and scope agree with one fixture.
    Unique(&'a FixtureRecord, NameEvidence),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NameEvidence {
    Title,
    Description,
}

impl<'a> Retrieval<'a> {
    pub(super) fn new(records: impl IntoIterator<Item = &'a FixtureRecord>) -> Self {
        let mut schedule = Vec::new();
        let mut by_name = BTreeMap::<String, Vec<usize>>::new();
        for record in records {
            let [first, second] = record.event.participants.as_slice() else {
                continue;
            };
            let Some(interval) = record.event.interval else {
                continue;
            };
            if first.key == second.key {
                continue;
            }
            let names = [first, second].map(|team| {
                let index = usize::from(team.key == second.key);
                let mut names = record
                    .matchup_names
                    .get(index)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .chain([team.name.as_str(), team.initials.as_str()])
                    .flat_map(|name| name_variants(name, &record.event.league.0))
                    .collect::<BTreeSet<_>>();
                names.extend(
                    directory::known_names(&record.event.league.0, team)
                        .flat_map(|name| name_variants(name, &record.event.league.0)),
                );
                names
            });
            for name in names[0].union(&names[1]) {
                by_name
                    .entry(name.clone())
                    .or_default()
                    .push(schedule.len());
            }
            schedule.push(Scheduled {
                record,
                kickoff: interval.start(),
                names,
            });
        }
        let mut kickoffs: Vec<_> = schedule.iter().map(|game| game.kickoff).collect();
        kickoffs.sort_unstable();
        kickoffs.dedup();
        Self {
            schedule,
            by_name,
            kickoffs,
        }
    }

    pub(super) fn may_retain(
        &self,
        title: &str,
        category: &str,
        description: Option<&str>,
        start: i64,
    ) -> bool {
        !self.by_name.is_empty()
            && has_matchup_delimiter(title)
            && !self
                .candidates(&Matchup::new(title, category), description, start)
                .0
                .is_empty()
    }

    pub(super) fn find(
        &self,
        title: &str,
        category: &str,
        station: &str,
        description: Option<&str>,
        start: i64,
    ) -> Match<'a> {
        if self.by_name.is_empty() || !has_matchup_delimiter(title) {
            return Match::Unknown;
        }
        let matchup = Matchup::new(title, category);
        let channel = iptv_search::fold(station);
        let channel_gender = gender(&channel);
        let (candidates, evidence) = self.candidates(&matchup, description, start);
        if candidates.is_empty() {
            return Match::Unknown;
        }
        let mut matching = None;
        for game in candidates {
            let key = game.record.event.league.0.as_str();
            if matchup.league.is_some_and(|hint| hint != key)
                || [
                    channel_gender,
                    matchup.title_gender,
                    matchup.category_gender,
                ]
                .into_iter()
                .flatten()
                .any(|hint| {
                    (matches!(key, "ncaab" | "ncaawb") && hint != key)
                        || (key == "ncaah" && hint == "ncaawb")
                })
                || !game.near(start)
            {
                continue;
            }
            if matches!(
                game.record.event.status,
                EventStatus::Canceled | EventStatus::Postponed | EventStatus::Unknown
            ) || matching
                .is_some_and(|prior: &FixtureRecord| prior.identity != game.record.identity)
            {
                return Match::Abstain;
            }
            matching = Some(game.record);
        }
        matching.map_or(Match::Abstain, |record| Match::Unique(record, evidence))
    }

    fn candidates(
        &self,
        matchup: &Matchup,
        description: Option<&str>,
        start: i64,
    ) -> (Vec<&Scheduled<'a>>, NameEvidence) {
        let mut incomplete = Vec::new();
        let mut contradictory = false;
        let mut candidates = Vec::new();
        for (first, second) in matchup.pairs() {
            let first = self.side_names(first);
            let second = self.side_names(second);
            if first.is_empty() || second.is_empty() {
                incomplete.push(if first.is_empty() { second } else { first });
            } else {
                let exact = self.pair(&first, &second);
                contradictory |= exact.is_empty();
                candidates.extend(exact);
            }
        }
        if !candidates.is_empty() || incomplete.is_empty() || contradictory {
            return (candidates, NameEvidence::Title);
        }
        // Descriptions need no scanning when no fresh kickoff is close enough.
        let earliest = start.saturating_sub(LATE_SECONDS);
        let latest = start.saturating_add(EARLY_SECONDS);
        let next = self.kickoffs.partition_point(|kickoff| *kickoff < earliest);
        if self
            .kickoffs
            .get(next)
            .is_none_or(|kickoff| *kickoff > latest)
        {
            return (candidates, NameEvidence::Title);
        }
        let title = &matchup.folded_title;
        let complete = |text: &str| -> Vec<_> {
            self.mentioned_games(text, start)
                .into_iter()
                .filter(|game| {
                    // Keep the identity supplied by a recognizable half of the title.
                    incomplete.iter().any(|hints| {
                        hints.is_empty()
                            || hints
                                .iter()
                                .any(|hint| game.names.iter().any(|names| names.contains(*hint)))
                    })
                })
                .collect()
        };
        candidates = complete(title);
        if candidates.is_empty()
            && let Some(description) = description
        {
            let description = iptv_search::fold(description);
            if !description.is_empty() {
                let text = format!("{title} | {description}");
                return (complete(&text), NameEvidence::Description);
            }
        }
        (candidates, NameEvidence::Title)
    }

    fn mentioned_games(&self, text: &str, airing_start: i64) -> Vec<&Scheduled<'a>> {
        let mut starts = vec![0];
        starts.extend(text.match_indices(' ').map(|(index, _)| index + 1));
        starts.push(text.len() + 1);
        let mut hits = BTreeMap::<usize, [Option<(usize, usize)>; 2]>::new();
        for (word, &start) in starts[..starts.len() - 1].iter().enumerate() {
            for &next in starts[word + 1..].iter().take(MAX_DESCRIPTION_NAME_WORDS) {
                let end = next - 1;
                let name = &text[start..end];
                if name.chars().count() < 3 {
                    continue;
                }
                for &index in self.by_name.get(name).into_iter().flatten() {
                    let game = &self.schedule[index];
                    if !game.near(airing_start) {
                        continue;
                    }
                    let [left, right] = &game.names;
                    let side = match (left.contains(name), right.contains(name)) {
                        (true, false) => 0,
                        (false, true) => 1,
                        _ => continue,
                    };
                    let before = &mut hits.entry(index).or_default()[side];
                    // Latest start and earliest end let us test for two
                    // non-overlapping mentions without retaining every hit.
                    *before = Some(before.map_or((start, end), |(last_start, first_end)| {
                        (last_start.max(start), first_end.min(end))
                    }));
                }
            }
        }
        hits.into_iter()
            .filter_map(|(index, [left, right])| {
                let ((left_start, left_end), (right_start, right_end)) = left.zip(right)?;
                (left_end <= right_start || right_end <= left_start)
                    .then_some(&self.schedule[index])
            })
            .collect()
    }

    fn side_names<'b>(&self, side: &'b str) -> Vec<&'b str> {
        if self.by_name.contains_key(side) {
            return vec![side];
        }
        let mut starts = vec![0];
        starts.extend(side.match_indices(' ').map(|(at, _)| at + 1));
        starts.push(side.len() + 1);
        let words = starts.len() - 1;
        for omitted in 1..=MAX_AFFIX_WORDS.min(words.saturating_sub(1)) {
            let mut names = Vec::new();
            for prefix in 0..=omitted {
                let suffix = omitted - prefix;
                let name = &side[starts[prefix]..starts[words - suffix] - 1];
                // Single-letter and two-letter tokens are too weak when
                // surrounded by other text. Exact short names still work.
                if name.chars().count() >= 3 && self.by_name.contains_key(name) {
                    names.push(name);
                }
            }
            if !names.is_empty() {
                // Use the longest distinct name(s) on this side. A shorter
                // mascot within a school name cannot pick a different team.
                return names;
            }
        }
        Vec::new()
    }

    fn pair<'b>(&'b self, first: &[&str], second: &[&str]) -> Vec<&'b Scheduled<'a>> {
        let mut candidates = Vec::new();
        for &first in first {
            for &second in second {
                if first == second {
                    continue;
                }
                // Each side must distinguish its team from the opponent.
                candidates.extend(self.by_name[first].iter().filter_map(|index| {
                    let game = &self.schedule[*index];
                    let [left, right] = &game.names;
                    let distinct = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
                        a.contains(first)
                            && !b.contains(first)
                            && b.contains(second)
                            && !a.contains(second)
                    };
                    (distinct(left, right) || distinct(right, left)).then_some(game)
                }));
            }
        }
        candidates
    }
}

struct Matchup {
    folded_title: String,
    title_gender: Option<&'static str>,
    category_gender: Option<&'static str>,
    bodies: Vec<String>,
    league: Option<&'static str>,
}

impl Matchup {
    fn new(title: &str, category: &str) -> Self {
        let folded_title = directory::fold_matchup(title);
        let context = iptv_search::fold(category);
        let league =
            directory::league_and_body(directory::strip_title_markers(&folded_title), &context)
                .and_then(|(key, _)| {
                    // Generic sports categories leave league unknown. Conflicting
                    // named categories and titles exclude all fixture candidates.
                    (key != directory::OTHER
                        || directory::title_league(directory::strip_title_markers(&folded_title))
                            .is_some())
                    .then_some(key)
                });
        let bodies = title
            .split(['•', '∙', '·'])
            .map(|segment| {
                let folded = directory::fold_matchup(segment);
                let trimmed = directory::strip_title_markers(&folded);
                if let Some((_, body)) = directory::title_league(trimmed) {
                    return body.to_owned();
                }
                if let Some((_, body)) = segment.split_once(':') {
                    let body = directory::fold_matchup(body);
                    if directory::MATCH_SEPARATORS
                        .iter()
                        .any(|sep| body.contains(sep))
                    {
                        return body;
                    }
                }
                directory::fold_matchup(&segment.replace(" : ", " vs "))
            })
            .collect();
        Self {
            title_gender: gender(&folded_title),
            category_gender: gender(&context),
            folded_title,
            bodies,
            league,
        }
    }

    fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.bodies.iter().flat_map(|body| {
            let body = directory::strip_title_markers(body);
            directory::MATCH_SEPARATORS
                .iter()
                .filter_map(move |separator| body.split_once(separator))
                .filter(|(left, right)| !left.is_empty() && !right.is_empty())
        })
    }
}

fn has_matchup_delimiter(title: &str) -> bool {
    title.contains(['@', ':', '–', '—'])
        || title.split_whitespace().any(|word| {
            ["at", "versus", "vs", "vs.", "v", "c.", "-"]
                .iter()
                .any(|separator| word.eq_ignore_ascii_case(separator))
        })
}

fn gender(folded: &str) -> Option<&'static str> {
    let words: Vec<_> = folded.split_whitespace().collect();
    if words
        .iter()
        .any(|word| matches!(*word, "women" | "womens" | "ncaaw" | "ncaawb"))
    {
        Some("ncaawb")
    } else if words
        .iter()
        .any(|word| matches!(*word, "men" | "mens" | "ncaam" | "ncaab"))
    {
        Some("ncaab")
    } else {
        None
    }
}

fn name_variants(raw: &str, league_key: &str) -> Vec<String> {
    let mut names = Vec::with_capacity(4);
    let unqualified = without_qualifier(raw);
    for source in std::iter::once(raw).chain(unqualified.as_deref()) {
        let name = iptv_search::fold(source);
        if name.is_empty() {
            continue;
        }
        let words: Vec<_> = name.split_whitespace().collect();
        if matches!(league_key, "ncaab" | "ncaawb" | "ncaaf")
            && words
                .iter()
                .skip(1)
                .any(|word| matches!(*word, "st" | "state"))
        {
            let alternative = words
                .iter()
                .enumerate()
                .map(|(index, &word)| match (index, word) {
                    (1.., "st") => "state",
                    (1.., "state") => "st",
                    _ => word,
                })
                .collect::<Vec<_>>()
                .join(" ");
            names.push(alternative);
        }
        if league(league_key)
            .and_then(|league| league.espn)
            .is_some_and(|espn| espn.sport == "soccer")
        {
            let club = |word: &str| {
                matches!(
                    word,
                    "fc" | "cf" | "afc" | "ac" | "sc" | "sk" | "aif" | "fk" | "sv" | "if" | "bk"
                )
            };
            let first = words.iter().position(|word| !club(word));
            let last = words.iter().rposition(|word| !club(word));
            if let Some((first, last)) = first.zip(last) {
                names.push(words[first..=last].join(" "));
            }
        }
        if let Some((base, suffix)) = name.rsplit_once(' ')
            && matches!(league_key, "ncaab" | "ncaawb" | "ncaaf" | "ncaah")
            && matches!(
                suffix,
                "ma" | "pa"
                    | "ny"
                    | "oh"
                    | "fl"
                    | "ca"
                    | "tx"
                    | "in"
                    | "il"
                    | "mn"
                    | "wi"
                    | "nc"
                    | "sc"
            )
        {
            names.push(base.to_owned());
        }
        names.push(name);
    }
    names
}

fn without_qualifier(name: &str) -> Option<String> {
    let (index, open) = name.char_indices().find(|&(_, c)| matches!(c, '(' | '['))?;
    let close = if open == '(' { ')' } else { ']' };
    let (before, after_open) = name.split_at(index);
    let (qualifier, tail) = after_open[1..].split_once(close)?;
    // The schedule uses short state and regional abbreviations within names.
    if qualifier.len() <= 3
        && !qualifier.is_empty()
        && qualifier.bytes().all(|byte| byte.is_ascii_uppercase())
    {
        return Some(format!("{} {}", before.trim_end(), tail.trim_start()));
    }
    None
}
