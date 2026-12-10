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
    let native = SetDescription {
        specifier: "iptv-rs/native".into(),
        exports: vec![ExportDescription {
            name: "App".into(),
            kind: ExportKind::Component,
        }],
        declarations: String::new(),
        reexported_values: Vec::new(),
        reexported_types: Vec::new(),
        native_values: Vec::new(),
        assets: Vec::new(),
        undocumented: Vec::new(),
    };
    let bundle = nsh_bundler::bundle(&nsh_bundler::BundleOptions {
        entry: PathBuf::from("App.tsx"),
        ui_sets: vec![native],
        ..Default::default()
    })
    .unwrap_or_else(|error| panic!("build Patina TSX bundle: {error}"));
    for path in bundle.watch_files {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(output.join("patina.js"), bundle.code).expect("write the Patina TSX bundle");
}
