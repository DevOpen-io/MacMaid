//! Disposable `HOME` fixture for the core integration tests that must scan a home directory.
//!
//! The scanners read `HOME` from the process environment, so every test in a binary that replaces
//! it serialises through [`lock`] and restores the previous value through [`HomeOverride`]. No test
//! ever points `HOME` at the account's real home folder.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};

static HOME_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Serialises the tests of one binary that replace `HOME`.
pub fn lock() -> MutexGuard<'static, ()> {
    HOME_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Restores the previous `HOME` value even when an assertion fails mid-test.
pub struct HomeOverride {
    previous: Option<OsString>,
}

impl HomeOverride {
    pub fn set(home: &Path) -> Self {
        let previous = env::var_os("HOME");
        env::set_var("HOME", home);
        Self { previous }
    }

    pub fn clear() -> Self {
        let previous = env::var_os("HOME");
        env::remove_var("HOME");
        Self { previous }
    }
}

impl Drop for HomeOverride {
    fn drop(&mut self) {
        match &self.previous {
            Some(previous) => env::set_var("HOME", previous),
            None => env::remove_var("HOME"),
        }
    }
}

/// Runs `body` with `HOME` pointing at a fresh, canonical fixture directory.
///
/// The fixture is canonicalised because `TMPDIR` on macOS is reached through the `/var` symlink
/// and a symlinked ancestor is a rejected scan root.
pub fn with_fake_home<T>(body: impl FnOnce(&Path) -> T) -> T {
    let _guard = lock();
    let fixture = tempfile::Builder::new()
        .prefix("macmaid-home-")
        .tempdir()
        .expect("create fake home");
    let root = fs::canonicalize(fixture.path()).expect("canonicalize fake home");
    let _home = HomeOverride::set(&root);
    body(&root)
}
