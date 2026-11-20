//! Re-executes one home-writing test in a child process with a disposable `HOME`.
//!
//! `std::env::set_var` is process-global, so overriding `HOME` in a multi-test binary races with
//! every sibling test thread that reads the environment. A test that must write below a home
//! directory therefore re-runs itself with `HOME` and `TMPDIR` pointed at a fresh fixture. The
//! parent process never changes its environment, so the inherited home is untouched and no other
//! test observes a substituted value.
//!
//! Both sides fail closed. The parent canonicalizes the temp base and the inherited `HOME`, and
//! refuses to create the fixture when the temp base falls below the inherited home. The child
//! refuses to write anything unless the inherited marker variables describe exactly the fixture
//! the parent created; a stale or forged marker therefore panics instead of writing below the real
//! home.
//!
//! The refusal above is observable: a caller may run itself once more in a process whose own
//! inherited `HOME` is a disposable stand-in, and then require this helper to reject it. The
//! [`allocated_fixtures`] counter is the seam a refusal test uses to prove the temp-base check
//! rejects the fixture before anything is created.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const CHILD_MARKER: &str = "MACMAID_ISOLATED_HOME_CHILD";
const CHILD_MARKER_VALUE: &str = "1";
const SENTINEL: &str = "MACMAID_ISOLATED_HOME_SENTINEL";
const PARENT_HOME: &str = "MACMAID_ISOLATED_PARENT_HOME";
pub const SENTINEL_NAME: &str = "entered";
const HOME_DIR: &str = "home";
const TMP_DIR: &str = "tmp";
const FIXTURE_PREFIX: &str = "macmaid-isolated-home-";

static ALLOCATED_FIXTURES: AtomicUsize = AtomicUsize::new(0);

/// Number of disposable fixtures this process allocated through
/// [`tempdir_outside_inherited_home`].
///
/// A refusal test checks that this value does not change when a fixture is rejected, which proves
/// the temp-base check runs before anything is created below the inherited home.
pub fn allocated_fixtures() -> usize {
    ALLOCATED_FIXTURES.load(Ordering::SeqCst)
}

/// Runs `test_name` in a child process with a disposable `HOME`.
///
/// Returns `true` inside that child, where the caller must run the test body, and `false` in the
/// parent once the child ran exactly `test_name` successfully.
pub fn run_in_child(test_name: &str) -> bool {
    run_in_child_with_env(test_name, &[])
}

/// Whether the current process is already the isolated child.
///
/// A probe that hands a stand-in to its child must branch on this before allocating the stand-in,
/// so the child validates its environment without creating a fixture of its own.
pub fn is_isolated_child() -> bool {
    env::var_os(CHILD_MARKER).is_some()
}

/// Like [`run_in_child`], but forwards `extra_env` to the child only.
pub fn run_in_child_with_env(test_name: &str, extra_env: &[(&str, &OsStr)]) -> bool {
    if is_isolated_child() {
        enter_child(test_name);
        true
    } else {
        spawn_child(test_name, extra_env);
        false
    }
}

/// The disposable home prepared for the current isolated child process.
pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").expect("isolated child HOME"))
}

/// Allocates a canonical disposable directory that is guaranteed to live outside the inherited
/// home.
///
/// Callers that need a stand-in for the inherited home must allocate it this way, so the check that
/// refuses a temp base below the inherited home also runs before anything is created there.
pub fn tempdir_outside_inherited_home(prefix: &str) -> tempfile::TempDir {
    let inherited_home = canonical_dir(&inherited_home_path(), "inherited HOME");
    let temp_base = checked_temp_base(&inherited_home);
    let dir = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(&temp_base)
        .unwrap_or_else(|error| {
            panic!(
                "cannot create a disposable fixture below {}: {error}",
                temp_base.display()
            )
        });
    ALLOCATED_FIXTURES.fetch_add(1, Ordering::SeqCst);
    let canonical = fs::canonicalize(dir.path()).unwrap_or_else(|error| {
        panic!(
            "cannot canonicalize the disposable fixture {}: {error}",
            dir.path().display()
        )
    });
    assert_eq!(
        canonical,
        dir.path(),
        "the disposable fixture must already be canonical"
    );
    assert!(
        !canonical.starts_with(&inherited_home),
        "the disposable fixture must stay outside the inherited HOME {}; point TMPDIR at a path outside it",
        inherited_home.display()
    );
    dir
}

/// Validates the inherited child state before any write, then marks the fixture as entered with
/// an exclusive sentinel that carries the requested test name.
fn enter_child(test_name: &str) {
    assert_eq!(
        env::var(CHILD_MARKER).as_deref(),
        Ok(CHILD_MARKER_VALUE),
        "{CHILD_MARKER} has an unexpected value; refusing to run the test body with an unverified HOME"
    );
    assert_eq!(
        allocated_fixtures(),
        0,
        "the isolated child must not allocate a disposable fixture of its own"
    );
    let sentinel = required_path(SENTINEL);
    let home = required_path("HOME");
    let tmp = required_path("TMPDIR");
    let parent_home = canonical_dir(&required_path(PARENT_HOME), PARENT_HOME);

    let root = home
        .parent()
        .filter(|_| home.file_name() == Some(OsStr::new(HOME_DIR)))
        .unwrap_or_else(|| {
            panic!(
                "isolated child HOME must be <fixture>/{HOME_DIR}, got {}",
                home.display()
            )
        });
    assert_eq!(
        sentinel,
        root.join(SENTINEL_NAME),
        "isolated child sentinel must be {}",
        root.join(SENTINEL_NAME).display()
    );
    assert_eq!(
        tmp,
        root.join(TMP_DIR),
        "isolated child TMPDIR must be {}",
        root.join(TMP_DIR).display()
    );
    assert!(
        root.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(FIXTURE_PREFIX)),
        "isolated child fixture must be named {FIXTURE_PREFIX}<random>, got {}",
        root.display()
    );

    let canonical_root = canonical_dir(root, "isolated fixture root");
    let canonical_home = canonical_dir(&home, "isolated child HOME");
    let canonical_tmp = canonical_dir(&tmp, "isolated child TMPDIR");
    assert_eq!(
        canonical_root, root,
        "isolated fixture root must already be canonical"
    );
    assert_eq!(
        canonical_home, home,
        "isolated child HOME must already be canonical"
    );
    // A symlinked `${root}/tmp` would satisfy the entry-name check above while resolving anywhere,
    // including below the inherited home, so the temp directory must resolve to itself.
    assert_eq!(
        canonical_tmp, tmp,
        "isolated child TMPDIR must already be canonical"
    );
    assert_eq!(
        canonical_tmp,
        canonical_root.join(TMP_DIR),
        "isolated child TMPDIR must resolve to {}",
        canonical_root.join(TMP_DIR).display()
    );
    assert_eq!(
        canonical_home,
        canonical_root.join(HOME_DIR),
        "isolated child HOME must resolve to {}",
        canonical_root.join(HOME_DIR).display()
    );
    assert!(
        !canonical_home.starts_with(&parent_home),
        "isolated child HOME must stay outside the inherited HOME"
    );
    assert!(
        !canonical_root.starts_with(&parent_home),
        "isolated fixture must stay outside the inherited HOME"
    );

    // A fresh fixture contains exactly the two directories the parent created; anything else is
    // stale state that must not be reused.
    let mut entries: Vec<_> = fs::read_dir(root)
        .unwrap_or_else(|error| {
            panic!(
                "cannot read isolated fixture root {}: {error}",
                root.display()
            )
        })
        .map(|entry| entry.expect("read isolated fixture entry").file_name())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        [OsString::from(HOME_DIR), OsString::from(TMP_DIR)],
        "isolated fixture root must contain only {HOME_DIR} and {TMP_DIR}"
    );
    assert_empty_dir(&canonical_home, "isolated child HOME");
    assert_empty_dir(&canonical_tmp, "isolated child TMPDIR");

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&sentinel)
        .unwrap_or_else(|error| {
            panic!(
                "refusing to reuse the isolated sentinel {}: {error}",
                sentinel.display()
            )
        });
    file.write_all(test_name.as_bytes())
        .expect("write isolated child sentinel");
}

/// Creates the disposable fixture outside the inherited home, runs the child and verifies it.
fn spawn_child(test_name: &str, extra_env: &[(&str, &OsStr)]) {
    let inherited_home = canonical_dir(&inherited_home_path(), "inherited HOME");
    let dir = tempdir_outside_inherited_home(FIXTURE_PREFIX);
    let root = dir.path().to_path_buf();
    assert!(
        !root.starts_with(&inherited_home),
        "the canonical isolated fixture must stay outside the inherited HOME"
    );

    let home = root.join(HOME_DIR);
    let tmp = root.join(TMP_DIR);
    fs::create_dir(&home).expect("create isolated home");
    fs::create_dir(&tmp).expect("create isolated temp");
    let sentinel = root.join(SENTINEL_NAME);

    let mut command = Command::new(env::current_exe().expect("test executable"));
    command
        .arg("--exact")
        .arg("--test-threads=1")
        .arg(test_name)
        .env(CHILD_MARKER, CHILD_MARKER_VALUE)
        .env(SENTINEL, &sentinel)
        .env(PARENT_HOME, &inherited_home)
        .env("HOME", &home)
        .env("TMPDIR", &tmp);
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let output = command.output().expect("run isolated test child");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "isolated child `{test_name}` failed ({})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    let entered = fs::read(&sentinel).unwrap_or_else(|error| {
        panic!(
            "isolated child `{test_name}` did not run the requested test: {error}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        )
    });
    assert_eq!(
        entered,
        test_name.as_bytes(),
        "isolated child ran a different test\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

fn inherited_home_path() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("the isolated home tests require HOME"))
}

/// The canonical temp base every disposable fixture is created below.
///
/// The core rejects symlinked ancestors, and macOS reaches the system temp root through `/var`, so
/// fixtures are created below the canonical temp base. A base that resolves inside
/// `inherited_home` is refused before anything is allocated below it.
fn checked_temp_base(inherited_home: &Path) -> PathBuf {
    let temp_base = canonical_dir(&env::temp_dir(), "temp base");
    assert!(
        !temp_base.starts_with(inherited_home),
        "refusing to create a fixture below the inherited HOME {}; point TMPDIR at a path outside it",
        inherited_home.display()
    );
    temp_base
}

fn assert_empty_dir(path: &Path, what: &str) {
    let mut entries = fs::read_dir(path)
        .unwrap_or_else(|error| panic!("cannot read {what} {}: {error}", path.display()));
    assert!(
        entries.next().is_none(),
        "{what} must be empty before the isolated test writes anything: {}",
        path.display()
    );
}

fn required_path(name: &str) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{name} is not set; refusing to run the isolated test body"))
}

pub fn canonical_dir(path: &Path, what: &str) -> PathBuf {
    let canonical = fs::canonicalize(path)
        .unwrap_or_else(|error| panic!("cannot canonicalize {what} {}: {error}", path.display()));
    let metadata = fs::metadata(&canonical)
        .unwrap_or_else(|error| panic!("cannot read {what} {}: {error}", canonical.display()));
    assert!(
        metadata.is_dir(),
        "{what} must be a directory: {}",
        canonical.display()
    );
    canonical
}
