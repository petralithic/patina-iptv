use super::*;

#[test]
fn the_initialized_provider_exports_keyed_data_on_new_connections() {
    initialize().expect("initialize SQLite and SQLCipher");
    initialize().expect("repeat initialization");

    let conn = Connection::open_in_memory().expect("open a new database after initialization");
    conn.execute_batch(
        "PRAGMA key = \"x'7171717171717171717171717171717171717171717171717171717171717171'\";
         CREATE TABLE generated (value INTEGER);
         INSERT INTO generated VALUES (42);
         ATTACH DATABASE ':memory:' AS generated_export KEY '';
         SELECT sqlcipher_export('generated_export');",
    )
    .expect("export with the registered SQLCipher auto-extension");
    let stored: i64 = conn
        .query_row("SELECT value FROM generated_export.generated", [], |row| {
            row.get(0)
        })
        .expect("read the exported row");
    assert_eq!(stored, 42);
}

#[test]
fn delayed_export_registration_is_polled_until_visible() {
    let ready = OnceLock::new();
    let mut observations = [false, false, true].into_iter();
    wait_for_export(
        &ready,
        || {
            assert_eq!(ready.get(), None, "no probe has seen the export yet");
            Ok(observations.next().expect("at most three probes"))
        },
        Instant::now() + EXPORT_WAIT,
    )
    .expect("export is available after the third probe");
    assert_eq!(observations.next(), None);
    assert_eq!(ready.get(), Some(&()));
}

#[test]
fn the_deadline_returns_busy_when_export_registration_is_missing() {
    let ready = OnceLock::new();
    let error =
        wait_for_export(&ready, || Ok(false), Instant::now()).expect_err("registration timed out");
    let rusqlite::Error::SqliteFailure(code, Some(message)) = error else {
        panic!("expected a SQLite busy error with a diagnostic, got {error:?}");
    };
    assert_eq!(code.extended_code, ffi::SQLITE_BUSY);
    assert!(message.contains("SQLCipher export"));
    assert_eq!(ready.get(), None, "timeout leaves initialization retryable");
    wait_for_export(&ready, || Ok(true), Instant::now())
        .expect("registration found on the next attempt");
    assert_eq!(ready.get(), Some(&()));
}

#[test]
fn a_probe_failure_retains_the_extended_sqlite_status() {
    let ready = OnceLock::new();
    let error = wait_for_export(
        &ready,
        || {
            check(ffi::SQLITE_IOERR_READ)?;
            Ok(false)
        },
        Instant::now(),
    )
    .expect_err("SQLCipher readiness probe failed");
    assert_eq!(
        error.sqlite_error().map(|code| code.extended_code),
        Some(ffi::SQLITE_IOERR_READ)
    );
    assert_eq!(ready.get(), None);
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn an_openssl_initialization_failure_stops_initialization() {
    openssl_status(1).expect("OpenSSL reports success");
    let error = openssl_status(0).expect_err("OpenSSL reports failure");
    let rusqlite::Error::SqliteFailure(code, Some(message)) = error else {
        panic!("expected a SQLite failure with a message, got {error:?}");
    };
    assert_eq!(code.extended_code, ffi::SQLITE_ERROR);
    assert_eq!(message, "OpenSSL initialization failed");
}

/// OpenSSL's exit cleanup assumes no other thread is running, so a thread
/// still ending at exit double-frees its thread-stop list (#741). After
/// `initialize`, process exit must not run that cleanup. The child process
/// asks OpenSSL to call `cleanup_ran` from `OPENSSL_cleanup`; it exits
/// with 41 if OpenSSL ran it.
#[cfg(not(target_vendor = "apple"))]
#[test]
fn process_exit_leaves_openssl_running() {
    const CHILD: &str = "IPTV_SQLCIPHER_EXIT_CHILD";
    const CLEANUP_RAN: std::ffi::c_int = 41;
    unsafe extern "C" {
        fn OPENSSL_atexit(handler: extern "C" fn()) -> std::ffi::c_int;
        fn _exit(status: std::ffi::c_int) -> !;
    }
    extern "C" fn cleanup_ran() {
        // SAFETY: `_exit` ends the process at once; nothing else runs.
        unsafe { _exit(CLEANUP_RAN) }
    }
    if std::env::var_os(CHILD).is_some() {
        initialize().expect("initialize SQLite and SQLCipher");
        // SAFETY: OpenSSL is initialized and `cleanup_ran` lives as long as
        // the process.
        assert_eq!(unsafe { OPENSSL_atexit(cleanup_ran) }, 1);
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "tests::process_exit_leaves_openssl_running",
            "--exact",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .output()
        .expect("run the child process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "OpenSSL cleaned up at exit ({}):\n{stdout}{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}
