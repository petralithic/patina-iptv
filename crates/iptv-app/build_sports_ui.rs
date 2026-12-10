use std::path::PathBuf;

use nsh_core::element::description::{ExportDescription, ExportKind, SetDescription};

pub fn bundle_desktop() {
    if !matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("linux" | "macos" | "windows")
    ) {
        return;
    }

    println!("cargo:rerun-if-changed=build_sports_ui.rs");
    println!("cargo:rerun-if-changed=App.tsx");
    println!("cargo:rerun-if-changed=nsh.json");
    let patina = set(
        "iptv-rs/native",
        &[
            ("App", ExportKind::Component),
            ("SportsUi", ExportKind::Module),
        ],
    );
    let base = set("nsh/base", &[("Button", ExportKind::Component)]);
    let bundle = nsh_bundler::bundle(&nsh_bundler::BundleOptions {
        entry: PathBuf::from("App.tsx"),
        ui_sets: vec![patina, base],
        ..Default::default()
    })
    .unwrap_or_else(|error| panic!("build Patina TSX bundle: {error}"));
    for path in bundle.watch_files {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(output.join("patina.js"), bundle.code).expect("write the Patina TSX bundle");
}

// `iptv-app` cannot link its runtime registry into its own build script.
// The bundle needs only the module and export names to compile native imports.
fn set(specifier: &str, exports: &[(&str, ExportKind)]) -> SetDescription {
    SetDescription {
        specifier: specifier.into(),
        exports: exports
            .iter()
            .map(|(name, kind)| ExportDescription {
                name: (*name).into(),
                kind: *kind,
            })
            .collect(),
        declarations: String::new(),
        reexported_values: Vec::new(),
        reexported_types: Vec::new(),
        native_values: Vec::new(),
        assets: Vec::new(),
        undocumented: Vec::new(),
    }
}
