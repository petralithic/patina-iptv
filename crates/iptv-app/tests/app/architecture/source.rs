use super::*;

pub(super) fn assert_tree_limits(
    actual: BTreeMap<&'static str, usize>,
    expected: &[(&'static str, usize)],
    data_file: &str,
    label: &str,
) {
    assert!(
        expected.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "{label} tree list must be strictly sorted by tree name"
    );
    let expected_map: BTreeMap<&'static str, usize> = expected.iter().copied().collect();
    if bless_counts(data_file, &expected_map, &actual, false) {
        return;
    }
    let actual_total: usize = actual.values().sum();
    let expected_total: usize = expected_map.values().sum();
    assert_eq!(
        actual, expected_map,
        "{label} changed per tree (actual total={actual_total}, limit total={expected_total}); \
         lower only the converted tree's entry as it shrinks"
    );
}

pub(super) fn app_sources() -> (PathBuf, Vec<PathBuf>) {
    app_sources_at(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// The `[start, end)` token span of each argument of the call whose `(` is
/// at `open`. A closure's own `|a, b|` parameters split like arguments; the
/// predicates this reads take one.
pub(super) fn call_arguments(tokens: &[&str], open: usize) -> Vec<(usize, usize)> {
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut start = open + 1;
    for (j, &token) in tokens.iter().enumerate().skip(open) {
        match token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 {
                    if start < j {
                        args.push((start, j));
                    }
                    return args;
                }
            }
            "," if depth == 1 => {
                args.push((start, j));
                start = j + 1;
            }
            _ => {}
        }
    }
    args
}

/// The index of the token that closes the group opened at `open`.
pub(super) fn group_end(tokens: &[&str], open: usize) -> usize {
    let mut depth = 0usize;
    for (j, &token) in tokens.iter().enumerate().skip(open) {
        match token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// A `fn` item in a test source.
pub(super) struct FnItem<'a> {
    pub(super) name: &'a str,
    /// Its parameters' names (`self` for a receiver).
    pub(super) params: Vec<&'a str>,
    /// Its body's token span, braces excluded.
    pub(super) body: (usize, usize),
}

pub(super) fn fn_items<'a>(tokens: &[&'a str]) -> Vec<FnItem<'a>> {
    let mut items = Vec::new();
    for i in 0..tokens.len().saturating_sub(2) {
        if tokens[i] != "fn" || !tokens[i + 1].chars().next().is_some_and(is_word) {
            continue;
        }
        let mut j = i + 2;
        if tokens.get(j) == Some(&"<") {
            // Generics; `->` inside (`F: Fn(&Screen) -> bool`) closes none.
            let mut depth = 0usize;
            while j < tokens.len() {
                match tokens[j] {
                    "<" => depth += 1,
                    ">" if tokens[j - 1] != "-" => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
        }
        if tokens.get(j) != Some(&"(") {
            continue;
        }
        let params = call_arguments(tokens, j)
            .into_iter()
            .map(|(start, end)| {
                tokens[start..end]
                    .iter()
                    .copied()
                    .take_while(|&tok| tok != ":")
                    .find(|&tok| {
                        tok != "mut" && tok != "ref" && tok.chars().next().is_some_and(is_word)
                    })
                    .unwrap_or("_")
            })
            .collect();
        let mut k = group_end(tokens, j) + 1;
        while k < tokens.len() && tokens[k] != "{" && tokens[k] != ";" {
            k += 1;
        }
        if tokens.get(k) != Some(&"{") {
            continue;
        }
        items.push(FnItem {
            name: tokens[i + 1],
            params,
            body: (k + 1, group_end(tokens, k)),
        });
    }
    items
}
