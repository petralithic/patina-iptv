//! Refresh mechanical inventories and validate reviewed window-sharing evidence.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::files::{app_sources_at, store_file_sets};
use super::lists::{is_blessing, write_rows};
use super::round_two::write_report;

#[test]
fn generated_inventory_matches_checked_in_lists() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data = app.join("tests/app/architecture-data");
    let output = tempfile::tempdir().unwrap();
    write_report(&app.join("../.."), &data, output.path()).unwrap();

    macro_rules! check {
        ($($name:literal),+ $(,)?) => {
            $(check_rows(
                $name,
                include_str!(concat!("../architecture-data/", $name, ".tsv")),
                &fs::read_to_string(output.path().join(concat!($name, ".tsv"))).unwrap(),
            );)+
        };
    }
    check!(
        "root-functions",
        "runtime-ports",
        "screen-references",
        "test-tiers",
        "wiring",
    );
}

#[test]
fn window_sharing_has_reviewed_evidence() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    check_reviewed_evidence(
        &app.join("src"),
        include_str!("../architecture-data/window-sharing.tsv"),
    );
}

fn check_reviewed_evidence(source: &Path, records: &str) {
    let rows: Vec<_> = records.lines().collect();
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
    for row in rows {
        let columns: Vec<_> = row.split('\t').collect();
        let [subject, file, symbol, reason] = columns.as_slice() else {
            panic!("expected a subject, source file, symbol and reason in {row}");
        };
        let text = fs::read_to_string(source.join(file)).unwrap();
        assert!(
            !symbol.is_empty() && !reason.is_empty() && text.contains(symbol),
            "review the evidence for {subject} in {file} ({symbol})",
        );
    }
}

fn check_rows(name: &str, checked_in: &str, generated: &str) {
    let expected: BTreeSet<_> = checked_in.lines().collect();
    assert!(
        checked_in.lines().eq(expected.iter().copied()),
        "{name} must have strictly sorted rows"
    );
    if checked_in == generated {
        return;
    }
    if is_blessing() {
        write_rows(
            name,
            expected.into_iter().map(str::to_owned),
            generated.lines().map(str::to_owned),
        );
        return;
    }
    let actual: BTreeSet<_> = generated.lines().collect();
    let removed: Vec<_> = expected.difference(&actual).take(10).collect();
    let added: Vec<_> = actual.difference(&expected).take(10).collect();
    panic!(
        "{name}: {} rows, expected {}. First removed: {removed:?}. First added: {added:?}. \
         Run IPTV_ARCHITECTURE_BLESS=1 with this test and review the data diff.",
        actual.len(),
        expected.len(),
    );
}

#[test]
fn conventional_store_files_are_covered_without_an_ownership_record() {
    let app = tempfile::tempdir().unwrap();
    let source = app.path().join("src");
    for file in [
        "stores/new_page.rs",
        "stores/new_page/nested.rs",
        "stores/window.rs",
        "stores/other_name/mod.rs",
        "screens/new_page_view.rs",
        "shell/ports/new_page.rs",
        "library_ui/new_page_view.rs",
    ] {
        let path = source.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let (root, files) = app_sources_at(app.path());
    let stores = store_file_sets(
        &root,
        &files,
        "reviewed\tstores/other_name/mod.rs\tlibrary_ui/new_page_view.rs\t-",
    );
    assert_eq!(
        stores.keys().map(String::as_str).collect::<Vec<_>>(),
        ["new_page", "reviewed"]
    );
    let new_page = &stores["new_page"];
    assert_eq!(
        new_page.store,
        BTreeSet::from([
            "stores/new_page.rs".to_owned(),
            "stores/new_page/nested.rs".to_owned()
        ])
    );
    assert_eq!(
        new_page.pages,
        BTreeSet::from(["screens/new_page_view.rs".to_owned()])
    );
    assert_eq!(
        new_page.ports,
        BTreeSet::from(["shell/ports/new_page.rs".to_owned()])
    );
    assert_eq!(
        stores["reviewed"].pages,
        BTreeSet::from(["library_ui/new_page_view.rs".to_owned()])
    );
}
