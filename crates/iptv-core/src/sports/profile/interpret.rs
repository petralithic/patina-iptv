use regex::Captures;

use crate::live::Identity;
use crate::sports::TeamKey;

use super::validate::CompiledRule;
use super::{
    AiringClaim, AiringFlags, ChannelClass, MAX_FIELD_BYTES, MAX_PROFILE_RULES,
    MAX_REGEX_INPUT_BYTES, MarkerFlag, ProfileError, RuleAction, RuleScope, ValidatedProfile, time,
    valid_field,
};

/// One validated profile pinned to a locally selected playlist incarnation.
#[derive(Clone, Debug)]
pub struct BoundProfile {
    source: i64,
    incarnation: String,
    profile: ValidatedProfile,
}

impl ValidatedProfile {
    /// Bind this proposal after selecting its source on this device.
    ///
    /// # Errors
    ///
    /// Rejects an empty or oversized source incarnation.
    pub fn bind(self, source: i64, incarnation: &str) -> Result<BoundProfile, ProfileError> {
        if !valid_field(incarnation) {
            return Err(ProfileError::InvalidIncarnation);
        }
        Ok(BoundProfile {
            source,
            incarnation: incarnation.to_owned(),
            profile: self,
        })
    }
}

/// Original channel facts from the bound source's local guide or lineup.
#[derive(Clone, Copy, Debug)]
pub struct ChannelInput<'a> {
    /// Playlist, incarnation and channel of this guide entry.
    pub identity: &'a Identity,
    /// Channel display name.
    pub name: &'a str,
    /// Exact group values associated with this channel.
    pub groups: &'a [&'a str],
    /// Upstream guide ID, if known.
    pub guide_id: Option<&'a str>,
}

/// Raw program fields and explicit timing supplied by the local guide.
#[derive(Clone, Copy, Debug, Default)]
pub struct AiringInput<'a> {
    /// Unmodified listing title.
    pub title: &'a str,
    /// Unmodified listing description, if available.
    pub description: Option<&'a str>,
    /// Flags already supplied by the guide.
    pub flags: AiringFlags,
    /// Explicit UTC kickoff in seconds, if the guide established one.
    pub kickoff: Option<i64>,
}

/// The rules for a single, locally scoped channel with its class already interpreted.
#[derive(Clone, Debug)]
pub struct ChannelProfile<'a> {
    profile: &'a BoundProfile,
    input: ChannelInput<'a>,
    class: ChannelClass,
    class_rule: Option<usize>,
    league: Option<&'a str>,
    team: Option<&'a str>,
}

/// Exact spellings can be absent, unique, or contradictory within one channel's scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AliasMatch<'a> {
    /// No scoped rule recognizes this spelling.
    Missing,
    /// All scoped rules for this spelling agree on one canonical team.
    Unique {
        /// Candidate canonical team for the resolver to verify.
        team: &'a TeamKey,
        /// Contributing rule IDs in profile order.
        rule_ids: Vec<&'a str>,
    },
    /// Scoped rules disagree about the canonical team.
    Ambiguous,
}

impl BoundProfile {
    /// The locally selected playlist ID.
    pub fn source(&self) -> i64 {
        self.source
    }

    /// The local incarnation, used to fence results when a source is recreated.
    pub fn incarnation(&self) -> &str {
        &self.incarnation
    }

    /// Whether this is a valid channel identity in the bound source incarnation.
    pub fn contains_channel(&self, identity: &Identity) -> bool {
        self.source == identity.source
            && self.incarnation == identity.incarnation
            && valid_field(&identity.channel)
    }

    /// Rule IDs in document order, including rules with no applicability or observed support.
    pub fn rule_ids(&self) -> impl Iterator<Item = &str> {
        self.profile.rules.iter().map(|rule| rule.rule.id.as_str())
    }

    /// Select this channel only if it belongs to the profile's exact local source incarnation.
    pub fn for_channel<'a>(&'a self, input: ChannelInput<'a>) -> Option<ChannelProfile<'a>> {
        if !self.contains_channel(input.identity) {
            return None;
        }
        let mut channel = ChannelProfile {
            profile: self,
            input,
            class: ChannelClass::Unknown,
            class_rule: None,
            league: None,
            team: None,
        };
        let class_match = channel.rules().find_map(|(index, rule)| {
            let RuleAction::ChannelClass { class, .. } = &rule.rule.action else {
                return None;
            };
            let captures = search(rule, input.name)?;
            if !bounded_captures(&captures, &["league", "team"]) {
                return None;
            }
            Some((
                index,
                *class,
                capture(&captures, "league"),
                capture(&captures, "team"),
            ))
        });
        if let Some((index, class, league, team)) = class_match {
            channel.class_rule = Some(index);
            channel.class = class;
            channel.league = league;
            channel.team = team;
        }
        Some(channel)
    }
}

impl ChannelProfile<'_> {
    fn rules(&self) -> impl Iterator<Item = (usize, &CompiledRule)> {
        self.profile
            .profile
            .rules
            .iter()
            .enumerate()
            .filter(|(_, compiled)| self.matches(&compiled.rule.scope))
    }

    fn matches(&self, scope: &RuleScope) -> bool {
        scope
            .channel_group
            .as_deref()
            .is_none_or(|group| self.input.groups.contains(&group))
            && scope
                .guide_id
                .as_deref()
                .is_none_or(|id| self.input.guide_id == Some(id))
            && scope.channel_class.is_none_or(|class| self.class == class)
    }

    /// Interpret one airing. The result carries evidence for later fixture resolution.
    pub fn interpret(&self, input: AiringInput<'_>) -> AiringClaim {
        let mut claim = AiringClaim {
            channel_class: self.class,
            flags: input.flags,
            league_hint: self.league.map(str::to_owned),
            channel_team_hint: self.team.map(str::to_owned),
            kickoff: input.kickoff,
            ..Default::default()
        };
        let mut contributed = [false; MAX_PROFILE_RULES];
        if let Some(index) = self.class_rule {
            contributed[index] = true;
        }

        let title = (input.title.len() <= MAX_REGEX_INPUT_BYTES)
            .then(|| self.strip_markers(input.title, &mut claim.flags, &mut contributed));
        if let Some(title) = title
            && let Some((index, _)) = self.rules().find(|(_, rule)| {
                matches!(rule.rule.action, RuleAction::Filler { .. })
                    && rule
                        .regex
                        .as_ref()
                        .is_some_and(|regex| regex.is_match(title))
            })
        {
            claim.flags.filler = true;
            contributed[index] = true;
        }

        if let Some(description) = input.description {
            self.interpret_next_game(description, &mut claim, &mut contributed);
        }
        if let Some(title) = title
            && !claim.flags.filler
        {
            self.interpret_title(title, &mut claim, &mut contributed);
            if !claim.flags.live
                && !claim.flags.new
                && !claim.flags.replay
                && let Some((index, _)) = self
                    .rules()
                    .find(|(_, rule)| matches!(rule.rule.action, RuleAction::UnmarkedReplay {}))
            {
                claim.flags.replay = true;
                contributed[index] = true;
            }
        }

        if let Some(kickoff) = claim.kickoff
            && let Some((index, minutes)) =
                self.rules()
                    .find_map(|(index, rule)| match rule.rule.action {
                        RuleAction::TimeOffset { minutes } => Some((index, minutes)),
                        _ => None,
                    })
        {
            claim.kickoff = kickoff.checked_add(i64::from(minutes) * 60);
            contributed[index] = claim.kickoff.is_some();
        }

        claim.rule_ids = self
            .profile
            .rule_ids()
            .zip(contributed)
            .filter(|&(_, used)| used)
            .map(|(id, _)| id.to_owned())
            .collect();
        claim
    }

    fn strip_markers<'a>(
        &self,
        mut title: &'a str,
        flags: &mut AiringFlags,
        contributed: &mut [bool; MAX_PROFILE_RULES],
    ) -> &'a str {
        let markers: Vec<_> = self
            .rules()
            .filter_map(|(index, rule)| match &rule.rule.action {
                RuleAction::Marker { token, flag } => Some((index, token, flag)),
                _ => None,
            })
            .collect();
        title = title.trim();
        while let Some((index, flag, stripped)) =
            markers.iter().find_map(|&(index, token, flag)| {
                strip_marker(title, token).map(|stripped| (index, flag, stripped))
            })
        {
            match flag {
                MarkerFlag::Live => flags.live = true,
                MarkerFlag::New => flags.new = true,
                MarkerFlag::Replay => flags.replay = true,
            }
            contributed[index] = true;
            title = stripped;
        }
        title
    }

    fn interpret_title(
        &self,
        title: &str,
        claim: &mut AiringClaim,
        contributed: &mut [bool; MAX_PROFILE_RULES],
    ) {
        if let Some((index, pair, league)) = self.rules().find_map(|(index, rule)| {
            if !matches!(rule.rule.action, RuleAction::Title { .. }) {
                return None;
            }
            let captures = search(rule, title)?;
            if !bounded_captures(&captures, &["away", "home", "league"]) {
                return None;
            }
            Some((
                index,
                participants(&captures)?,
                capture(&captures, "league"),
            ))
        }) {
            claim.participants = Some(pair.map(str::to_owned));
            if let Some(league) = league {
                claim.league_hint = Some(league.to_owned());
            }
            contributed[index] = true;
        }
    }

    fn interpret_next_game(
        &self,
        description: &str,
        claim: &mut AiringClaim,
        contributed: &mut [bool; MAX_PROFILE_RULES],
    ) {
        if let Some((index, captures)) = self.rules().find_map(|(index, rule)| {
            if !matches!(rule.rule.action, RuleAction::NextGame { .. }) {
                return None;
            }
            let captures = search(rule, description)?;
            bounded_captures(&captures, &["away", "home", "date", "time", "tz"])
                .then_some((index, captures))
        }) {
            claim.flags.filler = true;
            claim.participants = participants(&captures).map(|pair| pair.map(str::to_owned));
            claim.kickoff = capture(&captures, "date")
                .zip(capture(&captures, "time"))
                .zip(capture(&captures, "tz"))
                .and_then(|((date, time), zone)| time::kickoff(date, time, zone));
            contributed[index] = true;
        }
    }

    /// Look up an exact spelling for this channel. Conflicting aliases require abstention.
    pub fn alias(&self, spelling: &str) -> AliasMatch<'_> {
        if !valid_field(spelling) {
            return AliasMatch::Missing;
        }
        let mut matches = self
            .rules()
            .filter_map(|(_, rule)| match &rule.rule.action {
                RuleAction::Alias {
                    spelling: exact,
                    team,
                } if exact == spelling => Some((team, rule.rule.id.as_str())),
                _ => None,
            });
        let Some((team, id)) = matches.next() else {
            return AliasMatch::Missing;
        };
        let mut rule_ids = vec![id];
        for (other, id) in matches {
            if other != team {
                return AliasMatch::Ambiguous;
            }
            rule_ids.push(id);
        }
        AliasMatch::Unique { team, rule_ids }
    }
}

fn strip_marker<'a>(title: &'a str, token: &str) -> Option<&'a str> {
    let boundary = |rest: &str| rest.is_empty() || rest.starts_with(char::is_whitespace);
    if let Some(rest) = title.strip_prefix(token).filter(|rest| boundary(rest)) {
        return Some(rest.trim_start());
    }
    title
        .strip_suffix(token)
        .filter(|rest| rest.is_empty() || rest.ends_with(char::is_whitespace))
        .map(str::trim_end)
}

fn search<'a>(rule: &CompiledRule, field: &'a str) -> Option<Captures<'a>> {
    if field.len() > MAX_REGEX_INPUT_BYTES {
        return None;
    }
    rule.regex.as_ref()?.captures(field)
}

fn bounded_captures(captures: &Captures<'_>, names: &[&str]) -> bool {
    names.iter().all(|name| {
        captures
            .name(name)
            .is_none_or(|value| value.len() <= MAX_FIELD_BYTES)
    })
}

fn capture<'a>(captures: &Captures<'a>, name: &str) -> Option<&'a str> {
    let value = captures.name(name)?.as_str().trim();
    (!value.is_empty()).then_some(value)
}

fn participants<'a>(captures: &Captures<'a>) -> Option<[&'a str; 2]> {
    Some([capture(captures, "away")?, capture(captures, "home")?])
}
