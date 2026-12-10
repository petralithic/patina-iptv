//! Headless desktop entry point for the local Patina agent bridge.

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn main() {
    let status =
        iptv_app::run_assistant_command(std::env::args_os().skip(1)).unwrap_or_else(|| {
            eprintln!("Usage: patina-cli agent inspect | patina-cli profile check <file>");
            2
        });
    std::process::exit(status);
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn main() {}
