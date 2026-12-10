use super::*;

/// Maximum public functions on a converted store before it requires a
/// shrink-only exact-match exception in `CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS`.
const STORE_PUBLIC_FN_BUDGET: usize = 35;

/// Resolve both `crate::...` and relative `super::...` paths to crate-rooted
/// module paths (including intra-tree `super::sibling` references).
pub(super) fn resolved_paths(source: &str, file: &str) -> BTreeSet<Vec<String>> {
    let mut resolved = BTreeSet::new();
    for path in paths_from(source, "crate") {
        resolved.insert(path.into_iter().map(str::to_owned).collect());
    }
    let module_parts: Vec<&str> = file
        .strip_suffix("/mod.rs")
        .or_else(|| file.strip_suffix(".rs"))
        .unwrap_or(file)
        .split('/')
        .collect();
    for path in paths_from(source, "super") {
        let parents = path.iter().take_while(|part| **part == "super").count() + 1;
        let tail = &path[parents - 1..];
        if tail.is_empty() {
            continue;
        }
        let keep = module_parts.len().saturating_sub(parents);
        let mut full: Vec<String> = module_parts[..keep]
            .iter()
            .map(|part| (*part).to_owned())
            .collect();
        full.extend(tail.iter().map(|part| (*part).to_owned()));
        resolved.insert(full);
    }
    resolved
}

fn visible_signal_fields(source: &str) -> Vec<String> {
    const REACTIVE: &[&str] = &["Signal", "ReadSignal", "Memo", "Stored", "RequestUi"];
    let tokens = rust_tokens(source);
    let mut violations = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        if tokens[i] != "pub" {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if tokens.get(j) == Some(&"(") {
            let mut vis = 1usize;
            j += 1;
            while j < tokens.len() && vis > 0 {
                match tokens[j] {
                    "(" => vis += 1,
                    ")" => vis -= 1,
                    _ => {}
                }
                j += 1;
            }
        }
        match tokens.get(j).copied() {
            // Public/crate-visible getter returning a writable reactive handle directly.
            Some("fn") => {
                let mut k = j + 1;
                while k < tokens.len() && !matches!(tokens[k], "{" | ";") {
                    if tokens[k] == "-" && tokens.get(k + 1) == Some(&">") {
                        k += 2;
                        while k < tokens.len() && !matches!(tokens[k], "{" | ";" | "where") {
                            if REACTIVE.contains(&tokens[k]) && tokens.get(k + 1) == Some(&"<") {
                                violations.push(format!("pub fn -> {}<...>", tokens[k]));
                                break;
                            }
                            k += 1;
                        }
                        break;
                    }
                    k += 1;
                }
            }
            Some("struct" | "enum" | "trait" | "type" | "const" | "static" | "mod" | "use") => {}
            // Tuple struct field: `pub(crate) Signal<...>`
            Some(kind) if REACTIVE.contains(&kind) && tokens.get(j + 1) == Some(&"<") => {
                violations.push(format!("pub {kind}<...>"));
            }
            // Named struct field (single-line or multi-line): `pub(crate) name: Signal<...>`
            Some(field) if tokens.get(j + 1) == Some(&":") => {
                let mut k = j + 2;
                let mut depth = 0usize;
                while k < tokens.len() {
                    if REACTIVE.contains(&tokens[k]) && tokens.get(k + 1) == Some(&"<") {
                        violations.push(format!("pub {field}: {}<...>", tokens[k]));
                        break;
                    }
                    match tokens[k] {
                        "<" | "(" | "{" | "[" => depth += 1,
                        ">" if tokens.get(k.saturating_sub(1)) != Some(&"-") => {
                            depth = depth.saturating_sub(1);
                        }
                        ")" | "}" | "]" => depth = depth.saturating_sub(1),
                        "," | ";" if depth == 0 => break,
                        _ => {}
                    }
                    k += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    violations
}

fn generic_mutators(source: &str, check_page_updates: bool) -> Vec<String> {
    let tokens = rust_tokens(source);
    let mut violations = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        // Check public / pub(...) function signatures for Fn/FnMut/FnOnce taking &mut.
        if tokens[i] == "pub" {
            let mut j = i + 1;
            if tokens.get(j) == Some(&"(") {
                let mut vis = 1usize;
                j += 1;
                while j < tokens.len() && vis > 0 {
                    match tokens[j] {
                        "(" => vis += 1,
                        ")" => vis -= 1,
                        _ => {}
                    }
                    j += 1;
                }
            }
            if tokens.get(j) == Some(&"fn") {
                let mut k = j + 1;
                while k < tokens.len() && !matches!(tokens[k], "{" | ";") {
                    if matches!(tokens[k], "Fn" | "FnMut" | "FnOnce")
                        && tokens.get(k + 1) == Some(&"(")
                    {
                        let mut p = k + 2;
                        let mut paren = 1usize;
                        while p < tokens.len() && paren > 0 {
                            match tokens[p] {
                                "(" => paren += 1,
                                ")" => paren -= 1,
                                "&" => {
                                    let next = tokens.get(p + 1).copied();
                                    let after_lt = if next == Some("'") {
                                        tokens.get(p + 3).copied()
                                    } else {
                                        next
                                    };
                                    if after_lt == Some("mut") {
                                        violations.push(format!("{}(&mut ...)", tokens[k]));
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            p += 1;
                        }
                    }
                    k += 1;
                }
            }
        }
        if tokens[i] == "RequestUi"
            && tokens.get(i + 1) == Some(&"::")
            && tokens.get(i + 2) == Some(&"update")
        {
            violations.push("RequestUi::update".to_owned());
        }
        if check_page_updates
            && tokens[i] == "."
            && tokens.get(i + 1) == Some(&"update")
            && tokens.get(i + 2) == Some(&"(")
            && tokens.get(i + 3) == Some(&"|")
        {
            violations.push(".update(|...|)".to_owned());
        }
        i += 1;
    }
    violations
}

fn ambient_service_calls(source: &str, file: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for path in resolved_paths(source, file) {
        let first = path.first().map(String::as_str);
        let second = path.get(1).map(String::as_str);
        if first == Some("wiring")
            && matches!(
                second,
                Some("runtime_owner" | "settings" | "settings_wiring" | "data" | "*") | None
            )
        {
            violations.push(format!("crate::{}", path.join("::")));
        } else if first == Some("schedule") {
            violations.push("crate::schedule".to_owned());
        }
    }
    let tokens = rust_tokens(source);
    for (i, &tok) in tokens.iter().enumerate() {
        if matches!(tok, "runtime" | "schedule")
            && tokens.get(i + 1) == Some(&"(")
            && tokens.get(i + 2) == Some(&")")
            && tokens.get(i.saturating_sub(1)) != Some(&".")
            && tokens.get(i.saturating_sub(1)) != Some(&"fn")
        {
            violations.push(format!("{tok}()"));
        }
        if matches!(tok, "settings" | "settings_wiring")
            && tokens.get(i + 1) == Some(&"::")
            && let Some(&member) = tokens.get(i + 2)
        {
            violations.push(format!("{tok}::{member}"));
        }
    }
    violations
}

fn page_runtime_or_settings_refs(source: &str, file: &str) -> Vec<String> {
    let mut violations = ambient_service_calls(source, file);
    let tokens = rust_tokens(source);
    for (i, &tok) in tokens.iter().enumerate() {
        let is_enum_variant = i >= 2
            && tokens[i - 1] == "::"
            && tokens[i - 2].chars().next().is_some_and(char::is_uppercase);
        if matches!(tok, "iptv_runtime" | "iptv_settings")
            || (matches!(tok, "Runtime" | "Settings")
                && tokens.get(i.saturating_sub(1)) != Some(&"fn")
                && !is_enum_variant)
        {
            violations.push(tok.to_owned());
        }
    }
    violations
}

fn sibling_feature_imports(
    root: &Path,
    store_name: &str,
    own_files: &BTreeSet<String>,
    file: &str,
    source: &str,
) -> Vec<String> {
    let mut violations = Vec::new();
    for path in resolved_paths(source, file) {
        let Some(first) = path.first().map(String::as_str) else {
            continue;
        };
        let (tree, target_module) = if FEATURE_TREES.contains(&first) || first == "stores" {
            let Some(second) = path.get(1).map(String::as_str) else {
                violations.push(path.join("::"));
                continue;
            };
            (first, second)
        } else if let Some(tree) = FEATURE_TREES
            .into_iter()
            .find(|tree| is_module_in(root, tree, first))
        {
            (tree, first)
        } else {
            continue;
        };
        if matches!(target_module, "*" | "self") {
            violations.push(path.join("::"));
            continue;
        }
        let exact_file = format!("{tree}/{target_module}.rs");
        let dir_prefix = format!("{tree}/{target_module}/");
        let is_self = (tree == "stores"
            && (target_module == store_name || target_module == "ports"))
            || own_files
                .iter()
                .any(|own| own == &exact_file || own.starts_with(&dir_prefix));
        if !is_self {
            violations.push(path.join("::"));
        }
    }
    violations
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

fn names_window_set(source: &str) -> bool {
    rust_tokens(source).iter().any(|token| {
        matches!(
            *token,
            "WindowSet" | "WindowLookup" | "MainStores" | "SecondaryStores"
        )
    })
}

fn local_enum_variants<'a>(tokens: &[&'a str]) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut local_enums: BTreeMap<&'a str, Vec<&'a str>> = BTreeMap::new();
    let mut idx = 0usize;
    while idx + 2 < tokens.len() {
        if tokens[idx] == "enum" && tokens[idx + 1].chars().next().is_some_and(is_word) {
            let enum_name = tokens[idx + 1];
            let mut j = skip_balanced(tokens, idx + 2, "<", ">");
            while j < tokens.len() && !matches!(tokens[j], "{" | ";") {
                j += 1;
            }
            if tokens.get(j) == Some(&"{") {
                let end = skip_balanced(tokens, j, "{", "}");
                let mut variants = Vec::new();
                let mut k = j + 1;
                while k < end.saturating_sub(1) {
                    if tokens[k] == "#" && tokens.get(k + 1) == Some(&"[") {
                        k = skip_balanced(tokens, k + 1, "[", "]");
                        continue;
                    }
                    if tokens[k].chars().next().is_some_and(is_word) {
                        variants.push(tokens[k]);
                        k += 1;
                        let mut d = 0usize;
                        while k < end.saturating_sub(1) {
                            match tokens[k] {
                                "(" | "{" | "[" => d += 1,
                                ")" | "}" | "]" => d = d.saturating_sub(1),
                                "," if d == 0 => {
                                    k += 1;
                                    break;
                                }
                                _ => {}
                            }
                            k += 1;
                        }
                        continue;
                    }
                    k += 1;
                }
                if !variants.is_empty() {
                    local_enums.insert(enum_name, variants);
                }
                idx = end;
                continue;
            }
        }
        idx += 1;
    }
    local_enums
}

fn store_public_functions(source: &str) -> usize {
    let tokens = rust_tokens(source);
    let local_enums = local_enum_variants(&tokens);
    let mut count = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        if tokens[i] != "pub" {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if tokens.get(j) == Some(&"(") {
            let mut depth = 1usize;
            j += 1;
            while j < tokens.len() && depth > 0 {
                match tokens[j] {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
        }
        while let Some(&qual) = tokens.get(j) {
            if matches!(qual, "const" | "async" | "unsafe") {
                j += 1;
            } else if qual == "extern" {
                j += 1;
                if tokens.get(j) == Some(&"\"\"") {
                    j += 1;
                }
            } else {
                break;
            }
        }
        if tokens.get(j) == Some(&"fn")
            && tokens
                .get(j + 1)
                .is_some_and(|name| name.chars().next().is_some_and(is_word))
        {
            let mut k = skip_balanced(&tokens, j + 2, "<", ">");
            let mut enum_variant_sum = 0usize;
            if tokens.get(k) == Some(&"(") {
                let end = skip_balanced(&tokens, k, "(", ")");
                let mut p = k + 1;
                let mut depth = 0usize;
                let mut seen_enums = BTreeSet::new();
                while p < end.saturating_sub(1) {
                    match tokens[p] {
                        "(" | "<" | "[" | "{" => depth += 1,
                        ")" | "]" | "}" => depth = depth.saturating_sub(1),
                        ">" if tokens.get(p.saturating_sub(1)) != Some(&"-") => {
                            depth = depth.saturating_sub(1);
                        }
                        ":" if depth == 0 => {
                            let mut t = p + 1;
                            if tokens.get(t) == Some(&"&") {
                                t += 1;
                                if tokens.get(t) == Some(&"'") {
                                    t += 2;
                                }
                                if tokens.get(t) == Some(&"mut") {
                                    t += 1;
                                }
                            }
                            while tokens
                                .get(t)
                                .is_some_and(|w| w.chars().next().is_some_and(is_word))
                                && tokens.get(t + 1) == Some(&"::")
                            {
                                t += 2;
                            }
                            if let Some(&ty_name) = tokens.get(t)
                                && matches!(tokens.get(t + 1), Some(&"," | &")"))
                                && let Some(variants) = local_enums.get(ty_name)
                                && seen_enums.insert(ty_name)
                            {
                                enum_variant_sum += variants.len();
                            }
                        }
                        _ => {}
                    }
                    p += 1;
                }
                k = end;
            }
            count += enum_variant_sum.max(1);
            i = k;
            continue;
        }
        i += 1;
    }
    count
}

fn store_and_root_edges(source: &str, raw_source: &str, file: &str) -> BTreeSet<(String, String)> {
    let caller_stem = file
        .strip_suffix("/mod.rs")
        .or_else(|| file.strip_suffix(".rs"))
        .unwrap_or(file);
    let mut edges = BTreeSet::new();
    for path in resolved_paths(source, file) {
        let Some(area) = path.first().map(String::as_str) else {
            continue;
        };
        if !matches!(area, "stores" | "root") {
            continue;
        }
        let module = path.get(1).map(String::as_str).unwrap_or("");
        let op = path.get(2).map(String::as_str).unwrap_or("");
        // Exclude intra-module self-references inside the same store/root module.
        let own_prefix = format!("{area}/{module}");
        if !module.is_empty()
            && (caller_stem == own_prefix || caller_stem.starts_with(&format!("{own_prefix}/")))
        {
            continue;
        }
        assert!(
            path.len() >= 3 && !matches!(module, "*" | "self") && !matches!(op, "*" | "self"),
            "{file} imports `{}` at module/glob granularity; import individual operations so STORE_ROOT_OPERATION_EDGES tracks every edge",
            path.join("::")
        );
        edges.insert((file.to_owned(), format!("{area}::{module}::{op}")));
    }
    // Keep per-store edges when a caller uses a typed window projection.
    let tokens = rust_tokens(raw_source);
    for call in tokens.windows(7) {
        if let ["WindowSet", "::", "lookup", ")", ".", field, "("] = call
            && *field != "main"
        {
            edges.insert((
                file.to_owned(),
                format!("stores::window::WindowSet.{field}"),
            ));
        }
    }
    for call in tokens.windows(13) {
        let [
            "WindowSet",
            "::",
            "lookup",
            ")",
            ".",
            "main" | "both",
            "(",
            "|",
            binding,
            "|",
            value,
            ".",
            field,
        ] = call
        else {
            continue;
        };
        if binding != value {
            continue;
        }
        edges.insert((
            file.to_owned(),
            format!("stores::window::WindowSet.{field}"),
        ));
    }
    edges
}

fn external_signal_writes(source: &str) -> usize {
    const HANDLES: &[&str] = &[
        "app", "guide", "playback", "screens", "chrome", "cast", "player", "media", "library",
    ];
    let tokens = rust_tokens(source);
    let mut count = 0usize;
    for (i, &tok) in tokens.iter().enumerate() {
        if !matches!(tok, "set" | "update" | "try_set")
            || tokens.get(i + 1) != Some(&"(")
            || tokens.get(i.saturating_sub(1)) != Some(&".")
        {
            continue;
        }
        let mut cursor = i.saturating_sub(2);
        let mut segments = Vec::new();
        while let Some(&seg) = tokens.get(cursor) {
            if seg.chars().next().is_some_and(is_word) {
                segments.push(seg);
                if cursor >= 2 && tokens[cursor - 1] == "." {
                    cursor -= 2;
                    continue;
                }
            }
            break;
        }
        if segments.len() >= 2
            && segments.last() != Some(&"self")
            && segments[1..].iter().any(|seg| HANDLES.contains(seg))
        {
            count += 1;
        }
    }
    count
}

fn is_drawing_file(source: &str) -> bool {
    let tokens = rust_tokens(source);
    for (i, &tok) in tokens.iter().enumerate() {
        if matches!(tok, "IntoElement" | "AnyElement") {
            return true;
        }
        if tok == "View"
            && tokens.get(i.saturating_sub(1)) == Some(&">")
            && tokens.get(i.saturating_sub(2)) == Some(&"-")
        {
            return true;
        }
        if matches!(tok, "view" | "text" | "when")
            && tokens.get(i + 1) == Some(&"(")
            && !matches!(tokens.get(i.saturating_sub(1)), Some(&"::" | &"."))
        {
            return true;
        }
    }
    false
}

#[test]
fn converted_stores_stay_at_zero() {
    let (root, files) = app_sources();
    let reviewed = include_str!("../architecture-data/converted-stores.tsv");
    let stores = store_file_sets(&root, &files, reviewed);
    let mut exceptions = BTreeMap::new();
    for (name, files) in &stores {
        let store_files = &files.store;
        let own_files: BTreeSet<String> = store_files.union(&files.pages).cloned().collect();
        let mut public_fns = 0usize;
        for file in store_files {
            let raw = shipped(&std::fs::read_to_string(root.join(file)).unwrap());
            let source = shipped(&code(&root.join(file)));
            assert!(
                !names_window_set(&raw),
                "converted store `{}` ({file}) names `WindowSet`",
                name
            );
            assert!(
                !resolved_paths(&source, file)
                    .iter()
                    .any(|p| p.first().map(String::as_str) == Some("root") && p.len() >= 3),
                "converted store `{}` ({file}) reaches root; inject a hook at composition",
                name
            );
            public_fns += store_public_functions(&raw);
            assert_eq!(
                ui_parameter_functions(&source),
                0,
                "converted store `{}` ({file}) still takes whole `Ui`",
                name
            );
            assert!(
                !resolved_paths(&source, file)
                    .iter()
                    .any(|p| p == &["Ui"] || p == &["ui", "Ui"]),
                "converted store `{}` ({file}) names whole `Ui`",
                name
            );
            assert!(
                visible_signal_fields(&source).is_empty(),
                "converted store `{}` ({file}) exposes signal fields: {:?}",
                name,
                visible_signal_fields(&source)
            );
            assert!(
                generic_mutators(&source, false).is_empty(),
                "converted store `{}` ({file}) exposes generic mutators: {:?}",
                name,
                generic_mutators(&source, false)
            );
            assert!(
                ambient_service_calls(&source, file).is_empty()
                    && !resolved_paths(&source, file)
                        .iter()
                        .any(|p| p.first().map(String::as_str) == Some("wiring")
                            && p.get(1).map(String::as_str) == Some("tasks")),
                "converted store `{}` ({file}) calls ambient services: {:?}",
                name,
                ambient_service_calls(&source, file)
            );
        }
        if public_fns > STORE_PUBLIC_FN_BUDGET {
            exceptions.insert(name.as_str(), public_fns);
        }
        if is_blessing() {
            // The batch update below still refuses increases or new exceptions.
        } else if let Some(&(_, limit)) = CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS
            .iter()
            .find(|(entry, _)| *entry == name)
        {
            assert!(
                limit > STORE_PUBLIC_FN_BUDGET,
                "converted store `{}` exception ({limit}) is at or below budget ({STORE_PUBLIC_FN_BUDGET}); remove it from CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS",
                name
            );
            assert_eq!(
                public_fns, limit,
                "converted store `{}` public function count changed (actual={public_fns}, limit={limit}); lower CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS or remove it once <= {STORE_PUBLIC_FN_BUDGET}",
                name
            );
        } else {
            assert!(
                public_fns <= STORE_PUBLIC_FN_BUDGET,
                "converted store `{}` has {public_fns} public functions (budget={STORE_PUBLIC_FN_BUDGET}); replace single-value getters with view structs",
                name
            );
        }
        for file in &files.pages {
            let raw = shipped(&std::fs::read_to_string(root.join(file)).unwrap());
            let source = shipped(&code(&root.join(file)));
            assert!(
                !names_window_set(&raw),
                "converted store `{}` page ({file}) names `WindowSet`",
                name
            );
            assert_eq!(
                ui_parameter_functions(&source),
                0,
                "converted store `{}` page ({file}) still takes whole `Ui`",
                name
            );
            assert!(
                !resolved_paths(&source, file)
                    .iter()
                    .any(|p| p == &["Ui"] || p == &["ui", "Ui"]),
                "converted store `{}` page ({file}) names whole `Ui`",
                name
            );
            assert!(
                generic_mutators(&source, true).is_empty(),
                "converted store `{}` page ({file}) uses generic mutators: {:?}",
                name,
                generic_mutators(&source, true)
            );
            assert!(
                page_runtime_or_settings_refs(&source, file).is_empty(),
                "converted store `{}` page ({file}) references runtime or settings: {:?}",
                name,
                page_runtime_or_settings_refs(&source, file)
            );
        }
        for file in &files.ports {
            let source = shipped(&code(&root.join(file)));
            assert_eq!(
                ui_parameter_functions(&source),
                0,
                "converted store `{}` port ({file}) still takes whole `Ui`",
                name
            );
            assert!(
                !resolved_paths(&source, file).iter().any(|p| p == &["Ui"]
                    || p == &["ui", "Ui"]
                    || p == &["ui", "*"]
                    || p == &["*"]),
                "converted store `{}` port ({file}) names whole `Ui`",
                name
            );
            assert!(
                visible_signal_fields(&source).is_empty(),
                "converted store `{}` port ({file}) exposes signal fields: {:?}",
                name,
                visible_signal_fields(&source)
            );
            assert!(
                generic_mutators(&source, false).is_empty(),
                "converted store `{}` port ({file}) exposes generic mutators: {:?}",
                name,
                generic_mutators(&source, false)
            );
            assert!(
                ambient_service_calls(&source, file).is_empty()
                    && !resolved_paths(&source, file)
                        .iter()
                        .any(|p| p.first().map(String::as_str) == Some("wiring")
                            && p.get(1).map(String::as_str) == Some("tasks")),
                "converted store `{}` port ({file}) calls ambient services: {:?}",
                name,
                ambient_service_calls(&source, file)
            );
            assert!(
                sibling_feature_imports(&root, name, store_files, file, &source).is_empty(),
                "converted store `{}` port ({file}) imports feature pages or sibling stores: {:?}",
                name,
                sibling_feature_imports(&root, name, store_files, file, &source)
            );
        }
        for file in &own_files {
            let source = shipped(&code(&root.join(file)));
            let siblings = sibling_feature_imports(&root, name, &own_files, file, &source);
            assert!(
                siblings.is_empty(),
                "converted store `{}` ({file}) imports sibling features: {siblings:?}",
                name,
            );
        }
    }
    let expected = CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS
        .iter()
        .copied()
        .collect();
    if bless_counts(
        "converted-store-public-fn-exceptions",
        &expected,
        &exceptions,
        true,
    ) {
        return;
    }
    for &(name, _) in CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS.iter() {
        assert!(
            stores.contains_key(name),
            "unknown store `{name}` in CONVERTED_STORE_PUBLIC_FN_EXCEPTIONS"
        );
    }
}

/// Counts shipped `pub` / `pub(crate)` functions in a `src/root/*.rs` file
/// that only look up the window's store and forward to it (no cross-store
/// coordination, no `crate::` calls, no `effect`, no `match`/`for`).
fn root_forwarder_functions(raw_source: &str) -> usize {
    let tokens = rust_tokens(raw_source);
    let mut count = 0usize;
    let mut i = 0usize;
    let mut brace_depth = 0usize;
    while i < tokens.len() {
        match tokens[i] {
            "{" => {
                brace_depth += 1;
                i += 1;
                continue;
            }
            "}" => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {}
        }
        if brace_depth == 0 && tokens[i] == "pub" {
            let mut j = i + 1;
            if tokens.get(j) == Some(&"(") {
                j = skip_balanced(&tokens, j, "(", ")");
            }
            while matches!(tokens.get(j).copied(), Some("async" | "const" | "unsafe")) {
                j += 1;
            }
            if tokens.get(j) == Some(&"fn") {
                while j < tokens.len() && !matches!(tokens[j], "{" | ";") {
                    j += 1;
                }
                if tokens.get(j) == Some(&"{") {
                    let end = skip_balanced(&tokens, j, "{", "}");
                    let body = &tokens[j + 1..end.saturating_sub(1)];
                    let looks_up_store = body.windows(2).any(|w| {
                        (w[0] == "store" && w[1] == "(") || (w[0] == "WindowSet" && w[1] == "::")
                    });
                    let has_coordination = body.iter().any(|&t| {
                        matches!(t, "crate" | "effect" | "match" | "for" | "while" | "loop")
                            || t.ends_with("Hooks")
                            || t.starts_with("Live")
                    });
                    if looks_up_store && !has_coordination {
                        count += 1;
                    }
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    count
}

#[test]
fn root_file_budgets_match_checked_in_list() {
    assert!(
        ROOT_FILE_LIMITS
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0),
        "ROOT_FILE_LIMITS must be strictly sorted by file path"
    );
    let (root, files) = app_sources();
    let mut found = BTreeMap::new();
    for file in files {
        let name = file_name(&root, &file);
        if name == "root.rs" {
            let raw = shipped(&std::fs::read_to_string(&file).unwrap());
            let source = shipped(&code(&file));
            assert_eq!(
                (
                    store_public_functions(&raw),
                    ui_parameter_functions(&source),
                    root_forwarder_functions(&raw),
                ),
                (0, 0, 0),
                "root.rs should only declare submodules; put coordinator functions in src/root/<feature>.rs"
            );
            continue;
        }
        if !name.starts_with("root/") || name.ends_with("/tests.rs") {
            continue;
        }
        let raw = shipped(&std::fs::read_to_string(&file).unwrap());
        let source = shipped(&code(&file));
        found.insert(
            name,
            (
                store_public_functions(&raw),
                ui_parameter_functions(&source),
                root_forwarder_functions(&raw),
            ),
        );
    }
    let expected: BTreeMap<String, (usize, usize, usize)> = ROOT_FILE_LIMITS
        .iter()
        .map(|&(file, pub_fns, ui_fns, fwd_fns)| (file.to_owned(), (pub_fns, ui_fns, fwd_fns)))
        .collect();
    if is_blessing() && found != expected {
        for (file, &(public, ui, forwarders)) in &found {
            if let Some(&(old_public, old_ui, old_forwarders)) = expected.get(file) {
                assert!(
                    public <= old_public && ui <= old_ui && forwarders <= old_forwarders,
                    "root-file-limits cannot bless an increase for {file}"
                );
            } else {
                assert_eq!(
                    ui, 0,
                    "a new root module must take Owner, not whole Ui: {file}"
                );
            }
        }
        let row = |(file, (public, ui, forwarders)): (&String, &(usize, usize, usize))| {
            format!("{file}\t{public}\t{ui}\t{forwarders}")
        };
        write_rows(
            "root-file-limits",
            expected.iter().map(row),
            found.iter().map(row),
        );
        return;
    }
    assert_eq!(
        found, expected,
        "root file counts changed; run IPTV_ARCHITECTURE_BLESS=1 with architecture:: and review the diff"
    );
}

#[test]
fn window_set_stays_in_shell_and_root() {
    let (root, files) = app_sources();
    let mut found = BTreeSet::new();
    for file in files {
        let name = file_name(&root, &file);
        if name.ends_with("/tests.rs")
            || name == "shell.rs"
            || name.starts_with("shell/")
            || name == "root.rs"
            || name.starts_with("root/")
            || name == "stores/window.rs"
            || name == "playback/player_windows.rs"
        {
            continue;
        }
        let raw = shipped(&std::fs::read_to_string(&file).unwrap());
        if names_window_set(&raw) {
            found.insert(name);
        }
    }
    let expected: BTreeSet<String> = WINDOW_STORES_OUTSIDE_SHELL_AND_ROOT
        .iter()
        .map(|file| (*file).to_owned())
        .collect();
    if bless_rows(
        "window-stores-outside-shell-and-root",
        &expected,
        &found,
        String::clone,
    ) {
        return;
    }
    assert_eq!(
        found, expected,
        "files outside the window wiring naming WindowSet changed; route cross-feature calls through root::*"
    );
}

#[test]
fn store_and_root_operation_edges_match_checked_in_list() {
    let (root, files) = app_sources();
    let mut found = BTreeSet::new();
    for file in files {
        let name = file_name(&root, &file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        let raw = shipped(&std::fs::read_to_string(&file).unwrap());
        let source = shipped(&code(&file));
        found.extend(store_and_root_edges(&source, &raw, &name));
    }
    let expected: BTreeSet<_> = STORE_ROOT_OPERATION_EDGES
        .iter()
        .map(|(caller, op)| ((*caller).to_owned(), (*op).to_owned()))
        .collect();
    if bless_inventory(
        "store-root-operation-edges",
        &expected,
        &found,
        |(caller, operation)| format!("{caller}\t{operation}"),
    ) {
        return;
    }
    assert_eq!(
        found, expected,
        "store/root operation edges changed; run IPTV_ARCHITECTURE_BLESS=1 with architecture:: and review the diff"
    );
}

#[test]
fn external_signal_writes_only_shrink() {
    let (root, files) = app_sources();
    let mut actual: BTreeMap<&'static str, usize> =
        ALL_TREES.iter().map(|&tree| (tree, 0usize)).collect();
    for file in &files {
        let name = file_name(&root, file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        *actual.entry(top_level_tree(&name)).or_default() +=
            external_signal_writes(&shipped(&code(file)));
    }
    assert_tree_limits(
        actual,
        &EXTERNAL_SIGNAL_WRITE_LIMITS,
        "external-signal-write-limits",
        "external signal writes (EXTERNAL_SIGNAL_WRITE_LIMITS)",
    );
}

#[test]
fn view_runtime_and_settings_refs_only_shrink() {
    let (root, files) = app_sources();
    let mut actual: BTreeMap<&'static str, usize> = FEATURE_TREES
        .into_iter()
        .chain(["shell"])
        .map(|tree| (tree, 0usize))
        .collect();
    for file in &files {
        let name = file_name(&root, file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        if !(FEATURE_TREES
            .iter()
            .any(|t| name.starts_with(&format!("{t}/")))
            || name.starts_with("shell/"))
        {
            continue;
        }
        let source = shipped(&code(file));
        if is_drawing_file(&source) {
            *actual.entry(top_level_tree(&name)).or_default() +=
                page_runtime_or_settings_refs(&source, &name).len();
        }
    }
    assert_tree_limits(
        actual,
        &VIEW_RUNTIME_SETTINGS_REF_LIMITS,
        "view-runtime-settings-ref-limits",
        "view runtime/settings refs (VIEW_RUNTIME_SETTINGS_REF_LIMITS)",
    );
}

#[test]
fn converted_store_detectors_catch_each_escape_hatch() {
    let (root, _) = app_sources();
    // struct_fields handles restricted visibility, multi-line types, and `->`.
    let fields = struct_fields(
        "pub(crate) struct S {\n\
            pub(in crate::ui) extra: bool,\n\
            pub multiline:\n\
                Signal<foo::Bar<fn() -> ()>>,\n\
            private: u32,\n\
        }\n",
        "pub(crate) struct S {",
    );
    assert_eq!(
        fields,
        BTreeSet::from([
            "extra".to_owned(),
            "multiline".to_owned(),
            "private".to_owned()
        ])
    );
    assert!(struct_fields("pub(crate) struct Empty {}", "pub(crate) struct Empty {").is_empty());
    // store_public_functions counts each variant of a local command-enum parameter.
    let cmd_store = "pub(crate) enum DemoCmd { Alpha, Beta(u32), Gamma { x: bool } }\n\
                     impl DemoStore {\n\
                         pub(crate) fn apply(&self, cmd: DemoCmd) {}\n\
                         pub(crate) fn open(&self) -> bool { false }\n\
                     }";
    assert_eq!(store_public_functions(cmd_store), 4);
    // owner_parameter_functions handles multi-line signatures, refs, and qualified paths.
    let owner_sample = "fn a(owner: Owner) {}\n\
                        fn b(\n    ui: &nsh_core::prelude::Owner,\n) {}\n\
                        fn c(f: fn(Owner)) {}\n\
                        fn d(x: usize) {}";
    assert_eq!(owner_parameter_functions(owner_sample), 2);
    // root_call_sites counts root::...(...) calls including multi-line and turbofish calls.
    let root_calls = "crate::root::chrome::mode(ui);\n\
                      root::shared::with_favorites::<bool>(\n    ui,\n    |_| true,\n);\n\
                      let _ = crate::root::chrome::ChromeCommand::ApplyLastPress;";
    assert_eq!(root_call_sites(root_calls), 2);
    // root_forwarder_functions counts store-lookup forwarders but not multi-store workflows.
    let root_sample = "pub(crate) fn fwd(owner: Owner) { if let Some(s) = store(owner) { s.open(); } }\n\
                       pub(crate) fn workflow(ui: Ui) { if let Some(s) = store(ui.owner) { crate::root::other::go(ui); s.open(); } }";
    assert_eq!(root_forwarder_functions(root_sample), 1);
    // visible_signal_fields catches multi-line fields, Memo, tuple structs, and getters.
    assert_eq!(
        visible_signal_fields(
            "pub(crate) open:\n    Signal<bool>,\n\
             pub(crate) count: Memo<usize>,\n\
             pub struct Wrap(pub(crate) Stored<u64>);\n\
             pub(crate) fn raw(&self) -> Signal<bool> { todo!() }\n\
             private: Signal<bool>,"
        )
        .len(),
        4
    );
    // generic_mutators catches Fn/FnMut/FnOnce with lifetimes, allows private helpers,
    // and catches page `.update(|...|)` and `RequestUi::update`.
    assert_eq!(
        generic_mutators(
            "fn private_helper(f: impl FnOnce(&mut State)) {}\n\
             pub(crate) fn edit<'a>(f: impl Fn(&'a mut State)) { RequestUi::update(x, f); }",
            false
        ),
        vec!["Fn(&mut ...)", "RequestUi::update"]
    );
    assert_eq!(
        generic_mutators("req.update(|s| s.open = true);", true),
        vec![".update(|...|)"]
    );
    // ambient_service_calls and page_runtime_or_settings_refs catch relative paths,
    // settings_wiring, iptv_settings, and ignore string literals.
    assert!(
        !ambient_service_calls("use super::wiring::settings_wiring::read;", "stores/vod.rs")
            .is_empty()
    );
    assert!(!ambient_service_calls("let _ = settings::flag(key);", "stores/vod.rs").is_empty());
    assert!(
        page_runtime_or_settings_refs("let label = \"Runtime Settings\";", "screens/p.rs")
            .is_empty()
    );
    assert!(
        !page_runtime_or_settings_refs("use iptv_settings::Settings;", "screens/p.rs").is_empty()
    );
    assert!(
        page_runtime_or_settings_refs("let _ = RailItem::Settings;", "guide/rail.rs").is_empty()
    );
    // sibling_feature_imports catches `super::` siblings, prefix collisions, and bare trees.
    let own = BTreeSet::from(["stores/vod_details.rs".to_owned()]);
    assert!(
        !sibling_feature_imports(
            &root,
            "vod_details",
            &own,
            "stores/vod_details.rs",
            "use super::vod::open;"
        )
        .is_empty()
    );
    assert!(
        !sibling_feature_imports(
            &root,
            "vod_details",
            &own,
            "stores/vod_details.rs",
            "use crate::stores::vod::open;"
        )
        .is_empty()
    );
    assert!(
        !sibling_feature_imports(
            &root,
            "vod_details",
            &own,
            "stores/vod_details.rs",
            "use crate::screens;"
        )
        .is_empty()
    );
    assert!(
        sibling_feature_imports(
            &root,
            "vod_details",
            &own,
            "stores/vod_details.rs",
            "use crate::stores::vod_details::helper;"
        )
        .is_empty()
    );
    // store_and_root_edges tracks operations through turbofish, records
    // Typed window projections are counted after a URL string literal, and self-edges are excluded.
    assert_eq!(
        store_and_root_edges(
            "use crate::root::playback::tune; crate::stores::vod::load::<u32>();",
            "const URL: &str = \"https://example.test/\"; \
             let _ = owner.run(crate::stores::window::WindowSet::lookup).parental();",
            "screens/vod_view.rs"
        ),
        BTreeSet::from([
            (
                "screens/vod_view.rs".to_owned(),
                "root::playback::tune".to_owned()
            ),
            (
                "screens/vod_view.rs".to_owned(),
                "stores::vod::load".to_owned()
            ),
            (
                "screens/vod_view.rs".to_owned(),
                "stores::window::WindowSet.parental".to_owned()
            ),
        ])
    );
    assert!(
        store_and_root_edges(
            "use super::State;",
            "use super::State;",
            "stores/vod/sub.rs"
        )
        .is_empty()
    );
    // Check (7): names_window_set catches WindowSet references and ignores comments/strings.
    assert!(!names_window_set(
        "// WindowSet::of(owner)\nlet label = \"WindowSet\";"
    ));
    assert!(names_window_set("use crate::stores::window::WindowSet;"));
    assert!(names_window_set(
        "let s = owner.run(WindowSet::lookup).parental();"
    ));
    assert!(names_window_set("fn take(s: WindowSet) {}"));
    // Check (8): store_public_functions counts pub / pub(...) functions with qualifiers
    // and ignores private functions, fn-pointer fields, comments, and strings.
    assert_eq!(
        store_public_functions(
            "pub(crate) struct S { pub(crate) cb: fn() -> bool }\n\
             // pub fn commented() {}\n\
             const DOC: &str = \"pub(crate) fn in_string() {}\";\n\
             impl S {\n\
                 pub fn one(&self) {}\n\
                 pub(crate) fn two(&self) {}\n\
                 pub(in crate::stores) async fn three(&self) {}\n\
                 pub(crate) const unsafe fn four() {}\n\
                 fn private(&self) {}\n\
             }"
        ),
        4
    );
    // is_drawing_file does not misclassify `settings::text(...)`.
    assert!(!is_drawing_file("let v = settings::text(key);"));
    assert!(is_drawing_file("let el = text(\"hello\");"));
    assert_eq!(
        external_signal_writes(
            "ui.screens.vod.update(|s| {}); self.open.set(true); screens.menu.set(None);"
        ),
        2
    );
    assert_eq!(top_level_tree("library_ui/custom_groups.rs"), "library_ui");
    assert_eq!(top_level_tree("root.rs"), "root");
    assert_eq!(top_level_tree("ui.rs"), "crate");
}
