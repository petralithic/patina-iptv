//! Desktop CLI commands exit before launching the graphical shell.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::Path;

use iptv_runtime::assistant::{AssistantError, inspect_catalog, read_profile};

/// Dispatches assistant CLI commands before the graphical shell starts.
pub fn run_assistant_command(arguments: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut args = arguments.into_iter();
    let scope = args.next()?;
    if scope != "agent" && scope != "profile" {
        return None;
    }
    let command = args.next();
    let argument = args.next();
    let result = match (
        scope.to_str(),
        command.as_deref().and_then(OsStr::to_str),
        argument.as_deref(),
        args.next(),
    ) {
        (Some("agent"), Some("inspect"), None, None) => inspect(),
        (Some("profile"), Some("check"), Some(file), None) => check(Path::new(file)),
        _ => {
            eprintln!("Usage: patina agent inspect | patina profile check <file>");
            return Some(2);
        }
    };
    Some(match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    })
}

fn inspect() -> Result<(), AssistantError> {
    let directory =
        super::platform_data::resolve_data_dir().map_err(|_| AssistantError::Library)?;
    let path = directory.join("iptv.sqlite");
    if !path.is_file() {
        return Err(AssistantError::Library);
    }
    let key = super::credential_key::broker(&directory)(&path)
        .map_err(|_| AssistantError::CredentialStore)?;
    let now = crate::host::since_epoch().ok_or(AssistantError::Library)?;
    let now = i64::try_from(now.as_secs()).map_err(|_| AssistantError::Library)?;
    let report = inspect_catalog(&directory, &key, now)?;
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &report).map_err(|_| AssistantError::Library)?;
    writeln!(out).map_err(|_| AssistantError::Library)
}

fn check(path: &Path) -> Result<(), AssistantError> {
    let file = std::fs::File::open(path).map_err(|_| AssistantError::InvalidProfile)?;
    let profile = read_profile(file)?;
    writeln!(
        io::stdout().lock(),
        "Profile schema v{}: {} rules. Fixture backtesting is pending.",
        profile.schema,
        profile.rules.len(),
    )
    .map_err(|_| AssistantError::InvalidProfile)
}
