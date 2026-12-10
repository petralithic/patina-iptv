use super::*;

pub(super) fn struct_fields(source: &str, header: &str) -> BTreeSet<String> {
    let (_, definition) = source
        .split_once(header)
        .unwrap_or_else(|| panic!("missing `{header}`"));
    if definition.trim_start().starts_with('}') {
        return BTreeSet::new();
    }
    let (body, _) = definition
        .split_once("\n}")
        .unwrap_or_else(|| panic!("unterminated `{header}`"));
    let tokens = rust_tokens(body);
    let mut fields = BTreeSet::new();
    let mut i = 0usize;
    let mut depth = 0usize;
    while i < tokens.len() {
        if depth == 0 && tokens[i] == "#" && tokens.get(i + 1) == Some(&"[") {
            i += 2;
            let mut attr = 1usize;
            while i < tokens.len() && attr > 0 {
                match tokens[i] {
                    "[" => attr += 1,
                    "]" => attr -= 1,
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        if depth == 0 && tokens[i] == "pub" {
            i += 1;
            if tokens.get(i) == Some(&"(") {
                let mut vis = 1usize;
                i += 1;
                while i < tokens.len() && vis > 0 {
                    match tokens[i] {
                        "(" => vis += 1,
                        ")" => vis -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            continue;
        }
        if depth == 0
            && tokens[i].chars().next().is_some_and(is_word)
            && tokens.get(i + 1) == Some(&":")
        {
            fields.insert(tokens[i].to_owned());
            i += 2;
            // Advance past the field type to the top-level `,` separating fields.
            while i < tokens.len() {
                match tokens[i] {
                    "<" | "(" | "{" | "[" => depth += 1,
                    ">" if tokens.get(i.saturating_sub(1)) != Some(&"-") => {
                        depth = depth.saturating_sub(1);
                    }
                    ")" | "}" | "]" => depth = depth.saturating_sub(1),
                    "," if depth == 0 => {
                        i += 1;
                        break;
                    }
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    fields
}

#[test]
fn legacy_ui_handles_are_removed() {
    let (root, files) = app_sources();
    for file in &files {
        let name = file_name(&root, file);
        let source = code(file);
        let tokens = rust_tokens(&source);
        for pair in tokens.windows(2) {
            if pair[0] == "struct" && REMOVED_UI_STRUCTS.contains(&pair[1]) {
                panic!(
                    "{name} must not reintroduce `struct {}`; window state belongs in feature stores",
                    pair[1]
                );
            }
        }
    }
}

pub(super) fn ui_parameter_functions(source: &str) -> usize {
    parameter_type_functions(source, "Ui", false)
}

#[test]
fn ui_parameter_count_only_shrinks() {
    let (root, files) = app_sources();
    let mut actual: BTreeMap<&'static str, usize> =
        ALL_TREES.iter().map(|&tree| (tree, 0usize)).collect();
    for file in &files {
        let name = file_name(&root, file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        *actual.entry(top_level_tree(&name)).or_default() +=
            ui_parameter_functions(&shipped(&code(file)));
    }
    assert_tree_limits(
        actual,
        &UI_PARAMETER_LIMITS,
        "ui-parameter-limits",
        "shipped functions taking whole `Ui` (UI_PARAMETER_LIMITS)",
    );
}

#[test]
fn owner_parameter_count_only_shrinks() {
    let (root, files) = app_sources();
    let mut actual: BTreeMap<&'static str, usize> =
        ALL_TREES.iter().map(|&tree| (tree, 0usize)).collect();
    for file in &files {
        let name = file_name(&root, file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        *actual.entry(top_level_tree(&name)).or_default() +=
            owner_parameter_functions(&shipped(&code(file)));
    }
    assert_tree_limits(
        actual,
        &OWNER_PARAMETER_LIMITS,
        "owner-parameter-limits",
        "shipped functions taking `Owner` (OWNER_PARAMETER_LIMITS)",
    );
}

#[test]
fn root_call_site_count_only_shrinks() {
    let (root, files) = app_sources();
    let mut actual: BTreeMap<&'static str, usize> =
        ALL_TREES.iter().map(|&tree| (tree, 0usize)).collect();
    for file in &files {
        let name = file_name(&root, file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        let source = shipped(&code(file));
        let calls = if top_level_tree(&name) == "root" {
            root_call_sites_excluding(&source, root_module_stem(&name))
        } else {
            root_call_sites(&source)
        };
        *actual.entry(top_level_tree(&name)).or_default() += calls;
    }
    assert_tree_limits(
        actual,
        &ROOT_CALL_SITE_LIMITS,
        "root-call-site-limits",
        "shipped `root::` call sites including root-to-root (ROOT_CALL_SITE_LIMITS)",
    );
}

#[test]
fn ambient_service_call_count_only_shrinks() {
    let (root, files) = app_sources();
    let mut actual: BTreeMap<&'static str, usize> =
        ALL_TREES.iter().map(|&tree| (tree, 0usize)).collect();
    for file in &files {
        let name = file_name(&root, file);
        if name.ends_with("/tests.rs") {
            continue;
        }
        *actual.entry(top_level_tree(&name)).or_default() +=
            ambient_runtime_schedule_settings_calls(&shipped(&code(file)));
    }
    assert_tree_limits(
        actual,
        &AMBIENT_SERVICE_CALL_LIMITS,
        "ambient-service-call-limits",
        "shipped ambient `runtime()`, `schedule()`, and `settings::` calls across all trees (AMBIENT_SERVICE_CALL_LIMITS)",
    );
}

#[test]
fn root_to_root_and_ambient_service_counters_handle_edge_cases() {
    let root_source = "
        fn helper() {
            crate::root::player::playing(owner);
            crate::root::live_tune::tune(owner, 1, Playback::Live);
            crate::root::self::local(owner);
        }
        #[cfg(test)]
        mod tests {
            fn ignored() {
                crate::root::chrome::mode(owner);
            }
        }
    ";
    assert_eq!(
        root_call_sites_excluding(&shipped(root_source), Some("live_tune")),
        1
    );
    let ambient_source = "
        fn runtime() {}
        fn schedule() {}
        fn f(obj: Foo) {
            let _ = runtime();
            let _ = obj.runtime();
            let _ = crate::wiring::runtime_owner::schedule();
            let _ = obj.schedule();
            let _ = crate::wiring::settings::flag(keys::AUTOPLAY);
            let _ = crate::wiring::settings_wiring::read(owner);
        }
    ";
    assert_eq!(
        ambient_runtime_schedule_settings_calls(&shipped(ambient_source)),
        4
    );
}

#[test]
fn ui_parameter_counter_handles_refs_paths_generics_and_tests() {
    let source = "
        fn takes_value(ui: Ui) {}
        fn takes_ref(ui: &Ui, other: usize) {}
        fn takes_crate_path<T: Fn(Ui)>(ui: crate::Ui, cb: T) {}
        fn takes_sub_handle(screens: ScreensUi) {}
        fn takes_fn_ptr(cb: fn(Ui)) {}
        #[cfg(test)]
        mod tests {
            fn test_helper(ui: Ui) {}
        }
    ";
    assert_eq!(ui_parameter_functions(&shipped(source)), 3);
}
