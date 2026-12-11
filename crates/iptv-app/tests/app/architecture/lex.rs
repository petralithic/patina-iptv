//! Token and path helpers shared by the application checks and coupling reporter.

use std::collections::BTreeSet;

pub(super) fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

pub(super) fn tokens(mut source: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        source = source.trim_start();
        let first = source.chars().next()?;
        let length = if is_word(first) {
            source
                .find(|character| !is_word(character))
                .unwrap_or(source.len())
        } else if source.starts_with("::") {
            2
        } else {
            first.len_utf8()
        };
        let (token, rest) = source.split_at(length);
        source = rest;
        Some(token)
    })
}

/// Expand use trees as well as ordinary paths so aliases, groups and globs
/// cannot hide an import. Qualified calls have the same boundary as imports.
pub(super) fn paths_from<'a>(source: &'a str, root: &str) -> BTreeSet<Vec<&'a str>> {
    let tokens: Vec<_> = tokens(source).collect();
    let mut paths = BTreeSet::new();
    for (at, pair) in tokens.windows(2).enumerate() {
        if pair == [root, "::"] {
            expand_path(&tokens, &mut (at + 2), &mut Vec::new(), &mut paths);
        }
    }
    paths
}

fn expand_path<'a>(
    tokens: &[&'a str],
    at: &mut usize,
    prefix: &mut Vec<&'a str>,
    paths: &mut BTreeSet<Vec<&'a str>>,
) {
    let Some(&component) = tokens.get(*at) else {
        return;
    };
    *at += 1;
    if component == "{" {
        while tokens.get(*at).is_some_and(|token| *token != "}") {
            expand_path(tokens, at, prefix, paths);
            if tokens.get(*at) == Some(&"as") {
                *at += 2;
            }
            if tokens.get(*at) != Some(&",") {
                break;
            }
            *at += 1;
        }
        if tokens.get(*at) == Some(&"}") {
            *at += 1;
        }
    } else if component == "*" || component.chars().next().is_some_and(is_word) {
        prefix.push(component);
        if tokens.get(*at) == Some(&"::") {
            *at += 1;
            // Skip turbofish generic arguments `::<...>` so `a::b::<T>::c` or
            // `a::b::<T>()` retains its path.
            if tokens.get(*at) == Some(&"<") {
                let mut angle = 1usize;
                *at += 1;
                while *at < tokens.len() && angle > 0 {
                    match tokens[*at] {
                        "<" => angle += 1,
                        ">" if tokens.get(at.saturating_sub(1)) != Some(&"-") => angle -= 1,
                        _ => {}
                    }
                    *at += 1;
                }
                if tokens.get(*at) == Some(&"::") {
                    *at += 1;
                    expand_path(tokens, at, prefix, paths);
                } else {
                    paths.insert(prefix.clone());
                }
            } else {
                expand_path(tokens, at, prefix, paths);
            }
        } else {
            paths.insert(prefix.clone());
        }
        prefix.pop();
    }
}

/// Drop everything after `//` on each line, as the source counters expect.
pub(super) fn without_line_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn rust_tokens(source: &str) -> Vec<&str> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment.
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment.
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal: r"...", r#"..."#, br"...", br#"..."#
        let raw_start = if b == b'r' {
            Some(i + 1)
        } else if b == b'b' && bytes.get(i + 1) == Some(&b'r') {
            Some(i + 2)
        } else {
            None
        };
        if let Some(mut j) = raw_start {
            let mut hashes = 0usize;
            while bytes.get(j) == Some(&b'#') {
                hashes += 1;
                j += 1;
            }
            if bytes.get(j) == Some(&b'"') {
                j += 1;
                while j < bytes.len() {
                    if bytes[j] == b'"' {
                        let mut k = j + 1;
                        let mut matched = 0usize;
                        while matched < hashes && bytes.get(k) == Some(&b'#') {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            j = k;
                            break;
                        }
                    }
                    j += 1;
                }
                out.push("\"\"");
                i = j;
                continue;
            }
        }
        // Normal or byte string literal.
        let str_start = if b == b'"' {
            Some(i + 1)
        } else if b == b'b' && bytes.get(i + 1) == Some(&b'"') {
            Some(i + 2)
        } else {
            None
        };
        if let Some(mut j) = str_start {
            while j < bytes.len() {
                if bytes[j] == b'\\' {
                    j += 2;
                } else if bytes[j] == b'"' {
                    j += 1;
                    break;
                } else {
                    j += 1;
                }
            }
            out.push("\"\"");
            i = j;
            continue;
        }
        // Character literal (not a lifetime like `'a`).
        if b == b'\'' {
            if bytes.get(i + 1) == Some(&b'\\') {
                let mut j = i + 2;
                while j < bytes.len() && bytes[j] != b'\'' {
                    j += 1;
                }
                out.push("''");
                i = (j + 1).min(bytes.len());
                continue;
            }
            if let Some(ch) = source[i + 1..].chars().next() {
                let end = i + 1 + ch.len_utf8();
                if bytes.get(end) == Some(&b'\'') {
                    out.push("''");
                    i = end + 1;
                    continue;
                }
            }
        }
        let ch = source[i..].chars().next().unwrap();
        if is_word(ch) {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let next = source[i..].chars().next().unwrap();
                if is_word(next) {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            out.push(&source[start..i]);
        } else if source[i..].starts_with("::") {
            out.push("::");
            i += 2;
        } else {
            let len = ch.len_utf8();
            out.push(&source[i..i + len]);
            i += len;
        }
    }
    out
}

pub(super) fn skip_balanced(tokens: &[&str], mut i: usize, open: &str, close: &str) -> usize {
    if tokens.get(i) != Some(&open) {
        return i;
    }
    let mut depth = 1usize;
    i += 1;
    while i < tokens.len() && depth > 0 {
        if tokens[i] == open {
            depth += 1;
        } else if tokens[i] == close
            && !(close == ">" && tokens.get(i.saturating_sub(1)) == Some(&"-"))
        {
            depth -= 1;
        }
        i += 1;
    }
    i
}
