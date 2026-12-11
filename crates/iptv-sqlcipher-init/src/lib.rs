//! Complete native SQLCipher initialization before a connection is opened.
//!
//! Bundled SQLite publishes its core-ready flag before its SQLCipher extra
//! hook finishes. Another first-opener may return from `sqlite3_initialize`
//! while the cipher provider is absent. Run the idempotent cipher hook after
//! core initialization, then wait for its export registration to be visible.
//! Only successful process readiness is cached; no key, path or owner is kept.
use rusqlite::{Connection, Result, ffi};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

// Exact ABI of sqlcipher-src 420.0.0 / SQLCipher 4.20.0, pinned in Cargo.lock.
// Its export auto-extension callback is static, so it cannot be registered here.
unsafe extern "C" {
    fn sqlcipher_extra_init(argument: *const std::ffi::c_char) -> std::ffi::c_int;
}

static READY: OnceLock<()> = OnceLock::new();
const EXPORT_WAIT: Duration = Duration::from_secs(5);

/// Finish native initialization, including the SQLCipher export auto-extension.
/// Errors are returned to the caller and never cached or treated as plaintext.
pub fn initialize() -> Result<()> {
    if READY.get().is_some() {
        return Ok(());
    }
    #[cfg(not(target_vendor = "apple"))]
    skip_openssl_exit_cleanup()?;
    // SAFETY: SQLite documents this API as thread-safe and idempotent. This
    // adapter never installs shutdown callbacks or changes threading mode.
    check(unsafe { ffi::sqlite3_initialize() })?;
    // SAFETY: the pinned hook accepts a null argument and serializes itself
    // with SQLite's static master mutex. Core initialization already returned,
    // so its recursive SQLite allocations cannot re-enter incomplete core init.
    // It either waits for a foreign first-opener or completes cipher setup here.
    check(unsafe { sqlcipher_extra_init(std::ptr::null()) })?;

    wait_for_export(&READY, export_registered, Instant::now() + EXPORT_WAIT)
}

/// `OPENSSL_INIT_NO_ATEXIT` (OpenSSL 1.1.1b and later; the vendored copy
/// is 3.x).
#[cfg(not(target_vendor = "apple"))]
const OPENSSL_INIT_NO_ATEXIT: u64 = 0x0008_0000;

#[cfg(not(target_vendor = "apple"))]
unsafe extern "C" {
    // Vendored OpenSSL, linked statically through SQLCipher (every native
    // target but Apple's, which uses CommonCrypto).
    fn OPENSSL_init_crypto(opts: u64, settings: *const std::ffi::c_void) -> std::ffi::c_int;
}

/// Keeps OpenSSL from tearing itself down when the process exits (#741).
///
/// By default OpenSSL registers `OPENSSL_cleanup` with `atexit`, and that
/// handler assumes no other thread is running. It frees every thread's
/// list of thread-stop handlers without taking the lock that guards them.
/// A thread that used SQLCipher's crypto (a store lane, or Tokio's blocking
/// pool, which the app does not join) can still be ending at exit. It then
/// runs OpenSSL's per-thread destructor, which frees the same list: a double
/// free, and glibc aborts the process. Process exit returns the memory
/// anyway, so OpenSSL keeps it. The first initialization of OpenSSL decides
/// whether it registers the handler, and SQLite's initialization seeds
/// SQLCipher from OpenSSL's random generator, so this must run first.
#[cfg(not(target_vendor = "apple"))]
fn skip_openssl_exit_cleanup() -> Result<()> {
    // SAFETY: OpenSSL documents OPENSSL_init_crypto as thread-safe with a null
    // settings pointer; repeated calls return at once.
    openssl_status(unsafe { OPENSSL_init_crypto(OPENSSL_INIT_NO_ATEXIT, std::ptr::null()) })
}

/// `OPENSSL_init_crypto` returns 1 on success and 0 on failure.
#[cfg(not(target_vendor = "apple"))]
fn openssl_status(code: std::ffi::c_int) -> Result<()> {
    match code {
        1 => Ok(()),
        _ => Err(rusqlite::Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_ERROR),
            Some("OpenSSL initialization failed".into()),
        )),
    }
}

fn export_registered() -> Result<bool> {
    // The hook registers the extension after releasing its mutex. Each probe
    // opens a fresh connection so it can see an extension registered later.
    let connection = Connection::open_in_memory()?;
    let query = "SELECT EXISTS(SELECT 1 FROM pragma_function_list WHERE name='sqlcipher_export')";
    connection.query_row(query, [], |row| row.get(0))
}

fn wait_for_export(
    ready: &OnceLock<()>,
    mut registered: impl FnMut() -> Result<bool>,
    deadline: Instant,
) -> Result<()> {
    loop {
        if registered()? {
            let _ = ready.set(());
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(rusqlite::Error::SqliteFailure(
                ffi::Error::new(ffi::SQLITE_BUSY),
                Some("SQLCipher export initialization did not complete".into()),
            ));
        }
        std::thread::yield_now();
    }
}

fn check(code: std::ffi::c_int) -> Result<()> {
    if code == ffi::SQLITE_OK {
        Ok(())
    } else {
        Err(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None))
    }
}

#[cfg(test)]
mod tests;
