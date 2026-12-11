use std::collections::BTreeSet;
use std::fmt;

use regex::{Regex, RegexBuilder};

use super::{
    ChannelClass, MAX_OFFSET_MINUTES, MAX_PATTERN_BYTES, MAX_PROFILE_BYTES, MAX_PROFILE_RULES,
    MAX_REGEX_BYTES, PROFILE_SCHEMA_V0, ProfileRule, RuleAction, SourceProfile, valid_field,
};

/// A v0 document that failed local validation. Diagnostics omit rule values.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProfileError {
    /// The encoded JSON exceeded the profile byte cap.
    TooLarge,
    /// The document did not conform to the JSON schema.
    InvalidJson {
        /// One-based JSON line, or zero if unavailable.
        line: usize,
        /// JSON column, or zero if unavailable.
        column: usize,
    },
    /// The declared schema version is unsupported.
    UnsupportedSchema(u32),
    /// The document exceeded the rule count cap.
    TooManyRules,
    /// The rule has an invalid field, including duplicate IDs and missing captures.
    InvalidRule {
        /// Zero-based position of the rule in the document.
        index: usize,
        /// Schema field containing the invalid value.
        field: &'static str,
    },
    /// The selected source's incarnation is empty or exceeds the field cap.
    InvalidIncarnation,
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "profile exceeds {MAX_PROFILE_BYTES} bytes"),
            Self::InvalidJson { line, column } => {
                write!(f, "invalid profile JSON at line {line}, column {column}")
            }
            Self::UnsupportedSchema(version) => write!(f, "unsupported profile schema {version}"),
            Self::TooManyRules => write!(f, "profile exceeds {MAX_PROFILE_RULES} rules"),
            Self::InvalidRule { index, field } => {
                write!(f, "rule {} has invalid {field}", index + 1)
            }
            Self::InvalidIncarnation => f.write_str("invalid local source incarnation"),
        }
    }
}

impl std::error::Error for ProfileError {}

#[derive(Clone)]
pub(super) struct CompiledRule {
    pub(super) rule: ProfileRule,
    pub(super) regex: Option<Regex>,
}

/// A size-checked, fully compiled profile proposal awaiting local source selection.
#[derive(Clone)]
pub struct ValidatedProfile {
    pub(super) rules: Vec<CompiledRule>,
}

impl fmt::Debug for ValidatedProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct(stringify!(ValidatedProfile))
            .field("rule_count", &self.rules.len())
            .finish()
    }
}

impl ValidatedProfile {
    /// Parse a bounded JSON document and compile all its expressions before binding.
    ///
    /// # Errors
    ///
    /// Rejects malformed or out-of-schema JSON and rules outside the v0 limits.
    pub fn from_json(bytes: &[u8]) -> Result<Self, ProfileError> {
        if bytes.len() > MAX_PROFILE_BYTES {
            return Err(ProfileError::TooLarge);
        }
        let SourceProfile { schema, rules } =
            serde_json::from_slice(bytes).map_err(|error| ProfileError::InvalidJson {
                line: error.line(),
                column: error.column(),
            })?;
        if schema != PROFILE_SCHEMA_V0 {
            return Err(ProfileError::UnsupportedSchema(schema));
        }
        if rules.len() > MAX_PROFILE_RULES {
            return Err(ProfileError::TooManyRules);
        }

        let mut ids = BTreeSet::new();
        for (index, rule) in rules.iter().enumerate() {
            if !valid_field(&rule.id) || !ids.insert(rule.id.as_str()) {
                return Err(ProfileError::InvalidRule { index, field: "id" });
            }
        }
        rules
            .into_iter()
            .enumerate()
            .map(|(index, rule)| {
                validate_rule(&rule)
                    .map(|regex| CompiledRule { rule, regex })
                    .map_err(|field| ProfileError::InvalidRule { index, field })
            })
            .collect::<Result<_, _>>()
            .map(|rules| Self { rules })
    }
}

fn validate_rule(rule: &ProfileRule) -> Result<Option<Regex>, &'static str> {
    let scope = &rule.scope;
    for (name, selector) in [
        ("scope.channel_group", &scope.channel_group),
        ("scope.guide_id", &scope.guide_id),
    ] {
        if selector.as_deref().is_some_and(|value| !valid_field(value)) {
            return Err(name);
        }
    }

    let (pattern, required_captures): (&str, &[&str]) = match &rule.action {
        RuleAction::ChannelClass {
            class: ChannelClass::Unknown,
            ..
        } => return Err("action.class"),
        RuleAction::ChannelClass { pattern, .. } => {
            if scope.channel_class.is_some() {
                return Err("scope.channel_class");
            }
            (pattern, &[])
        }
        RuleAction::Filler { pattern } => (pattern, &[]),
        RuleAction::Title { pattern } => (pattern, &["away", "home"]),
        RuleAction::NextGame { pattern } => (pattern, &["away", "home", "date", "time", "tz"]),
        RuleAction::Marker { token, .. } => {
            if !valid_field(token) || token.trim() != token {
                return Err("action.token");
            }
            return Ok(None);
        }
        RuleAction::Alias { spelling, team } => {
            if !valid_field(spelling) {
                return Err("action.spelling");
            }
            if !valid_field(&team.0) {
                return Err("action.team");
            }
            return Ok(None);
        }
        RuleAction::TimeOffset { minutes }
            if minutes.unsigned_abs() > MAX_OFFSET_MINUTES as u16 =>
        {
            return Err("action.minutes");
        }
        RuleAction::TimeOffset { .. } | RuleAction::UnmarkedReplay {} => return Ok(None),
    };

    if pattern.len() > MAX_PATTERN_BYTES || pattern.trim().is_empty() {
        return Err("action.pattern");
    }
    let regex = RegexBuilder::new(pattern)
        .size_limit(MAX_REGEX_BYTES)
        .dfa_size_limit(MAX_REGEX_BYTES)
        .build()
        .map_err(|_| "action.pattern")?;
    if required_captures.iter().any(|name| {
        !regex
            .capture_names()
            .flatten()
            .any(|capture| capture == *name)
    }) {
        return Err("action.pattern captures");
    }

    Ok(Some(regex))
}
