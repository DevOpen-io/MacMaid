//! Safety regressions for developer cleanup, Trash restore and process identity.
//!
//! The cases that write below `HOME` re-execute themselves in a child process with a disposable
//! `HOME`. The parent process never changes its environment, which keeps the inherited home
//! untouched and avoids races with the other tests in this binary. The isolation probe that checks
//! this property re-executes once more, with a disposable stand-in as its own inherited home, so
//! the helper's refusal to allocate below an inherited home is observed rather than assumed. The
//! borrowed child proves it reached the end of its assertions by printing a completion token to
//! captured stdout instead of writing an environment-supplied sentinel file.

#[path = "support/isolated_home.rs"]
mod isolated_home;

use macmaid_core::cleaner::Cleaner;
use macmaid_core::config::Config;
use macmaid_core::developer::{DeveloperSection, DeveloperStorageCenter};
use macmaid_core::memory::MemoryService;
use macmaid_core::models::{CleanupAction, CleanupCategory, CleanupItem, RiskLevel};
use macmaid_core::recovery::RecoveryCenter;
use macmaid_core::safety::{PathSafety, PathSafetyError};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const BORROWED_HOME_MARKER: &str = "MACMAID_BORROWED_HOME_CHILD";
const BORROWED_HOME: &str = "MACMAID_BORROWED_HOME";
const BORROWED_TMP: &str = "MACMAID_BORROWED_TMPDIR";
const BORROWED_CHILD_COMPLETION: &str = "MACMAID_BORROWED_CHILD_COMPLETE";

#[test]
fn recursive_cleanup_fails_closed_when_a_rule_matches_only_a_nested_descendant() {
    const TEST_NAME: &str =
        "recursive_cleanup_fails_closed_when_a_rule_matches_only_a_nested_descendant";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let caches = home.join("Library/Caches");
    fs::create_dir_all(&caches).expect("create cache root fixture");
    fs::create_dir_all(home.join("Library/Logs")).expect("create audit parent fixture");
    let config_dir = home.join(".config/macmaid");
    fs::create_dir_all(&config_dir).expect("create config fixture");
    let whitelist_path = config_dir.join("whitelist");

    // The first wildcard replaces the operation root's own component, so neither the root nor a
    // direct child matches the rule through the exact/ancestor comparison. Only the nested file
    // matches the glob, which is the case a check limited to the root and its direct children
    // misses.
    fs::write(
        &whitelist_path,
        format!("{}/*/app-*/protected.txt\n", caches.display()),
    )
    .expect("write whitelist fixture");

    let config = Config {
        config_dir: config_dir.clone(),
        whitelist_path: whitelist_path.clone(),
        settings_path: config_dir.join("settings.json"),
    };
    let cleaner = Cleaner::new(config);

    let cache_root = caches.join("macmaid-nested-policy");
    let nested = cache_root.join("app-cache");
    fs::create_dir_all(&nested).expect("create nested cache fixture");
    let protected = nested.join("protected.txt");
    let sibling = nested.join("throwaway.txt");
    fs::write(&protected, b"must survive").expect("write protected fixture");
    fs::write(&sibling, b"disposable").expect("write sibling fixture");

    // Prove the rule only reaches the descendant: the root and the direct child must not be
    // protected, otherwise this test would pass for the pre-existing direct-child check.
    assert!(!cleaner
        .config
        .is_protected(&cache_root)
        .expect("policy readable"));
    assert!(!cleaner
        .config
        .is_protected(&nested)
        .expect("policy readable"));
    assert!(cleaner
        .config
        .is_protected(&protected)
        .expect("policy readable"));

    let item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "nested policy cache",
        Some(cache_root.clone()),
        2,
        RiskLevel::Safe,
        "disposable cache fixture",
        CleanupAction::remove_children(),
    );
    let result = cleaner
        .execute(&[item], true, false, |_, _, _, _| {})
        .expect("cleanup must report its failure instead of returning an error");

    assert_eq!(result.failed, 1, "protected descendant must fail the item");
    assert_eq!(
        result.freed, 0,
        "a refused item must not claim reclaimed bytes"
    );
    assert_eq!(
        result.processed_estimated_bytes, 0,
        "a refused item must not be reported as processed"
    );
    assert!(
        result
            .details
            .iter()
            .any(|detail| detail.contains("protected path")),
        "failure must name the protected descendant, got: {:?}",
        result.details
    );
    assert!(protected.exists(), "protected descendant must survive");
    assert!(
        sibling.exists(),
        "the preflight must refuse before deleting any sibling"
    );

    let history = cleaner.logger.read_history(1);
    let summary = history
        .first()
        .expect("the failed operation must be logged");
    assert_eq!(
        summary.status, "completed_with_errors",
        "a refused cleanup must never be logged as a success"
    );
    assert_eq!(summary.failed, Some(1));

    // Removing a directory is recursive as well, so the same preflight must stop a RemovePath
    // item before it deletes the protected descendant.
    let remove_root = caches.join("macmaid-nested-policy-remove");
    let remove_nested = remove_root.join("app-cache");
    fs::create_dir_all(&remove_nested).expect("create remove fixture");
    let remove_protected = remove_nested.join("protected.txt");
    let remove_sibling = remove_nested.join("throwaway.txt");
    fs::write(&remove_protected, b"must survive").expect("write remove-protected fixture");
    fs::write(&remove_sibling, b"disposable").expect("write remove sibling fixture");
    let remove_item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "nested policy remove",
        Some(remove_root.clone()),
        2,
        RiskLevel::Safe,
        "disposable cache fixture",
        CleanupAction::remove_path(),
    );
    let remove_result = cleaner
        .execute(&[remove_item], true, false, |_, _, _, _| {})
        .expect("directory removal must report its failure instead of returning an error");
    assert_eq!(
        remove_result.failed, 1,
        "a recursive RemovePath must fail on a protected descendant"
    );
    assert!(
        remove_protected.exists(),
        "protected descendant must survive"
    );
    assert!(
        remove_sibling.exists(),
        "the preflight must refuse before removing the directory"
    );

    // A sibling cache with no protected descendant must still be cleaned, so the preflight refuses
    // only what the actual tree matches instead of every recursive cleanup while a glob is set.
    let clean_root = caches.join("macmaid-nested-policy-clean");
    let clean_child = clean_root.join("app-cache");
    fs::create_dir_all(&clean_child).expect("create clean cache fixture");
    fs::write(clean_child.join("throwaway.txt"), b"disposable").expect("write clean cache fixture");
    let clean_item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "unprotected cache",
        Some(clean_root.clone()),
        2,
        RiskLevel::Safe,
        "disposable cache fixture",
        CleanupAction::remove_children(),
    );
    let clean_result = cleaner
        .execute(&[clean_item], true, false, |_, _, _, _| {})
        .expect("unprotected cleanup must run");
    assert_eq!(
        clean_result.failed, 0,
        "details: {:?}",
        clean_result.details
    );
    assert!(
        !clean_child.exists(),
        "an unprotected nested cache must be removed"
    );
}

#[test]
fn developer_clean_rejects_unrecognized_directory() {
    const TEST_NAME: &str = "developer_clean_rejects_unrecognized_directory";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    // The fixture sits below a real cleanup root, so path validation succeeds and the only check
    // that can reject it is the one that proves the section is still a discovered cache.
    let cache_root = isolated_home::home().join(".npm");
    fs::create_dir_all(&cache_root).expect("create npm cache root");
    let fixture = tempfile::Builder::new()
        .prefix(".macmaid-regression-")
        .tempdir_in(&cache_root)
        .expect("create fixture");
    let marker = fixture.path().join("must-survive.txt");
    fs::write(&marker, b"do not delete").expect("write marker");

    let section = DeveloperSection {
        name: "Not a managed cache".into(),
        path: Some(fixture.path().to_string_lossy().to_string()),
        bytes: 14,
        description: "fixture".into(),
        cleanable: true,
        action_type: "delete_children".into(),
    };

    DeveloperStorageCenter::validate_developer_path(fixture.path()).expect(
        "the fixture must be a valid developer path so only cache recognition can reject the section",
    );

    let error = DeveloperStorageCenter::clean_section(&section, &Cleaner::default())
        .expect_err("unrecognized paths must fail closed");
    assert!(
        error.contains("no longer recognized"),
        "expected the cache-recognition rejection, got: {error}"
    );
    assert!(marker.exists(), "fixture content must not be deleted");
}

#[test]
fn restore_rejects_a_symlinked_destination_parent() {
    const TEST_NAME: &str = "restore_rejects_a_symlinked_destination_parent";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let trash_root = home.join(".Trash");
    fs::create_dir_all(&trash_root).expect("create Trash directory");
    let trash_fixture = tempfile::Builder::new()
        .prefix(".macmaid-restore-source-")
        .tempdir_in(&trash_root)
        .expect("create Trash fixture");
    let fixture = tempfile::Builder::new()
        .prefix(".macmaid-restore-destination-")
        .tempdir_in(&home)
        .expect("create destination fixture");
    let trash_file = trash_fixture.path().join("item.txt");
    fs::write(&trash_file, b"restore me").expect("write trash item");

    let real_parent = fixture.path().join("real");
    fs::create_dir(&real_parent).expect("create real parent");
    let linked_parent = fixture.path().join("linked");
    symlink(&real_parent, &linked_parent).expect("create destination symlink");
    let destination = linked_parent.join("item.txt");

    // Both endpoints validate on their own, so the failure below can only come from the symlinked
    // destination parent and not from an unrelated rejection of the source or the destination home.
    PathSafety::validate_restore_source(&trash_file)
        .expect("the Trash item must be a valid source");
    PathSafety::validate_restore_destination(real_parent.join("item.txt"))
        .expect("the real destination must validate");
    match PathSafety::validate_restore_destination(&destination) {
        Err(PathSafetyError::SymlinkedAncestor(rejected)) => assert_eq!(rejected, linked_parent),
        other => panic!("expected the symlinked destination parent to be rejected, got {other:?}"),
    }

    let error = RecoveryCenter::restore(&trash_file, &destination)
        .expect_err("restore must reject symlinked ancestors");
    assert!(
        error.contains("symlinked ancestor is not allowed"),
        "expected the symlink rejection, got: {error}"
    );
    assert!(
        trash_file.exists(),
        "failed restore must preserve Trash item"
    );
    assert!(
        !real_parent.join("item.txt").exists(),
        "restore must not write through a symlink"
    );
}

#[test]
fn isolated_child_writes_never_reach_the_inherited_home() {
    const TEST_NAME: &str = "isolated_child_writes_never_reach_the_inherited_home";
    const PROBE: &str = ".macmaid-isolation-probe";
    const PROBE_INHERITED_HOME: &str = "MACMAID_ISOLATION_PROBE_INHERITED_HOME";

    // The child validates its isolated environment before anything else and never allocates a
    // fixture of its own; the stand-in belongs to the parent and reaches the child by environment.
    if isolated_home::is_isolated_child() {
        assert!(
            isolated_home::run_in_child(TEST_NAME),
            "the isolated child marker must select the child body"
        );
        assert_eq!(
            isolated_home::allocated_fixtures(),
            0,
            "the isolated child must validate before allocating any fixture"
        );
        let home = isolated_home::canonical_dir(&isolated_home::home(), "isolated child HOME");
        let inherited = isolated_home::canonical_dir(
            &PathBuf::from(env::var_os(PROBE_INHERITED_HOME).expect("probe inherited home")),
            "stand-in inherited home",
        );
        assert_ne!(
            home, inherited,
            "the isolated child HOME must not be the stand-in"
        );
        assert!(
            !home.starts_with(&inherited),
            "the isolated child HOME must not be nested below the stand-in"
        );

        fs::write(home.join(PROBE), b"child write").expect("write isolation probe");
        assert!(
            fs::read_dir(&inherited)
                .expect("read stand-in inherited home")
                .next()
                .is_none(),
            "an isolated child write must never reach the inherited home"
        );
        return;
    }

    // Only the parent allocates the stand-in, after the child branch was ruled out.
    let inherited_home =
        isolated_home::tempdir_outside_inherited_home("macmaid-probe-inherited-home-");
    let inherited_home_path =
        fs::canonicalize(inherited_home.path()).expect("canonicalize disposable inherited home");
    assert!(
        !isolated_home::run_in_child_with_env(
            TEST_NAME,
            &[(PROBE_INHERITED_HOME, inherited_home_path.as_os_str())],
        ),
        "the parent invocation must spawn the isolated child"
    );
    assert!(
        fs::read_dir(&inherited_home_path)
            .expect("read stand-in inherited home")
            .next()
            .is_none(),
        "the isolated child must not write outside its disposable home"
    );
}

#[test]
fn isolated_fixture_refuses_a_temp_base_below_the_inherited_home() {
    const TEST_NAME: &str = "isolated_fixture_refuses_a_temp_base_below_the_inherited_home";

    // The borrowed child is entered first: it stands in for its own inherited home, so it must not
    // allocate that stand-in before the helper is exercised.
    if env::var_os(BORROWED_HOME_MARKER).is_some() {
        enter_borrowed_child();
        let home = isolated_home::canonical_dir(&isolated_home::home(), "borrowed home");
        assert_empty(&home, "borrowed home");
        let allocated = isolated_home::allocated_fixtures();

        let message = match std::panic::catch_unwind(|| isolated_home::run_in_child(TEST_NAME)) {
            Ok(_) => panic!("the fixture helper must refuse a temp base inside the inherited home"),
            Err(payload) => panic_message(payload),
        };
        assert!(
            message.contains("refusing to create a fixture below the inherited HOME"),
            "expected the temp-base refusal, got: {message}"
        );
        assert_eq!(
            isolated_home::allocated_fixtures(),
            allocated,
            "the refused fixture must be rejected before anything is allocated below the inherited home"
        );
        assert_empty(&home, "borrowed home");

        // Only a child that reached this point, after every assertion, reports completion.
        println!("{BORROWED_CHILD_COMPLETION}:{TEST_NAME}");
        return;
    }

    // The stand-in is allocated through the checked temp base, so the probe itself never creates
    // anything below the inherited home before the helper validates it.
    let stand_in = isolated_home::tempdir_outside_inherited_home("macmaid-probe-inherited-home-");
    let stand_in_path =
        fs::canonicalize(stand_in.path()).expect("canonicalize stand-in inherited home");

    // The helper runs from a process whose own inherited home and temp base are the stand-in, so a
    // fixture created before the temp-base check would either succeed where it must refuse or
    // leave state below that home.
    spawn_borrowed_child(TEST_NAME, &stand_in_path, &stand_in_path);

    assert!(
        fs::read_dir(&stand_in_path)
            .expect("read stand-in inherited home")
            .next()
            .is_none(),
        "the fixture helper must not write below the inherited home it refuses"
    );
}

#[test]
fn executable_identity_change_blocks_process_signal() {
    let mut child = Command::new("/usr/bin/perl")
        .args(["-e", "sleep 30"])
        .spawn()
        .expect("spawn disposable test child");
    let pid = child.id();

    let result = MemoryService::default().terminate_process_checked(
        pid,
        None,
        Some("/bin/not-the-reviewed-executable"),
        false,
    );

    // `try_wait` reaps the child, so an exited child cannot answer `kill(pid, 0)` as a zombie and
    // make the liveness check pass for the wrong reason.
    let exited = child.try_wait().expect("poll the owned test child");
    if exited.is_none() {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
    let _ = child.wait();

    assert!(
        exited.is_none(),
        "a rejected signal must leave the reviewed process running"
    );
    let error = result.expect_err("changed executable identity must fail closed");
    assert!(
        error.contains("Process executable changed after review"),
        "expected the executable-identity rejection, got: {error}"
    );
}

#[test]
fn graceful_termination_never_escalates_to_sigkill() {
    let mut child = Command::new("/usr/bin/perl")
        .args([
            "-e",
            "$SIG{TERM}='IGNORE'; $| = 1; print \"ready\\n\"; sleep 30",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn disposable signal-resistant test child");
    let pid = child.id();

    // Readiness: the child reports only after installing its SIGTERM handler and flushing, so the
    // signal below cannot meet the default disposition of an unprotected process.
    let mut readiness = String::new();
    BufReader::new(child.stdout.take().expect("piped child stdout"))
        .read_line(&mut readiness)
        .expect("read child readiness");
    assert_eq!(
        readiness.trim_end(),
        "ready",
        "the child must confirm its SIGTERM handler before the signal is sent"
    );

    let result = MemoryService::default().terminate_process_checked(pid, None, None, false);

    thread::sleep(Duration::from_millis(2100));
    let exited = child.try_wait().expect("poll the owned test child");
    if exited.is_none() {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
    let _ = child.wait();

    assert!(
        result.is_ok(),
        "SIGTERM should be delivered without immediate failure: {:?}",
        result.err()
    );
    assert!(
        exited.is_none(),
        "a graceful stop request must not silently become SIGKILL; the child exited with {exited:?}"
    );
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| message.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<non-string panic payload>".to_string())
}

fn assert_empty(path: &Path, what: &str) {
    assert!(
        fs::read_dir(path)
            .unwrap_or_else(|error| panic!("cannot read {what} {}: {error}", path.display()))
            .next()
            .is_none(),
        "{what} must be empty before any write: {}",
        path.display()
    );
}

fn enter_borrowed_child() {
    assert_eq!(
        env::var(BORROWED_HOME_MARKER).as_deref(),
        Ok("1"),
        "{BORROWED_HOME_MARKER} has an unexpected value; refusing to run the test body with an unverified HOME"
    );
    let home = isolated_home::canonical_dir(
        &env::var_os("HOME")
            .map(PathBuf::from)
            .expect("borrowed child HOME"),
        "borrowed HOME",
    );
    let tmp = isolated_home::canonical_dir(
        &env::var_os("TMPDIR")
            .map(PathBuf::from)
            .expect("borrowed child TMPDIR"),
        "borrowed TMPDIR",
    );
    let declared_home = isolated_home::canonical_dir(
        &PathBuf::from(env::var_os(BORROWED_HOME).expect(BORROWED_HOME)),
        BORROWED_HOME,
    );
    let declared_tmp = isolated_home::canonical_dir(
        &PathBuf::from(env::var_os(BORROWED_TMP).expect(BORROWED_TMP)),
        BORROWED_TMP,
    );
    assert_eq!(
        home, declared_home,
        "the borrowed child HOME must be {BORROWED_HOME}"
    );
    assert_eq!(
        tmp, declared_tmp,
        "the borrowed child TMPDIR must be {BORROWED_TMP}"
    );
    assert_empty(&home, "borrowed child HOME");
    assert_empty(&tmp, "borrowed child TMPDIR");
}

fn spawn_borrowed_child(test_name: &str, home: &Path, tmp: &Path) {
    let home = isolated_home::canonical_dir(home, "borrowed HOME");
    let tmp = isolated_home::canonical_dir(tmp, "borrowed TMPDIR");

    let mut command = Command::new(env::current_exe().expect("test executable"));
    command
        .arg("--exact")
        .arg("--test-threads=1")
        .arg("--nocapture")
        .arg(test_name)
        .env(BORROWED_HOME_MARKER, "1")
        .env(BORROWED_HOME, &home)
        .env(BORROWED_TMP, &tmp)
        .env("HOME", &home)
        .env("TMPDIR", &tmp);
    let output = command.output().expect("run borrowed home test child");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "borrowed home child `{test_name}` failed ({})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    let expected = format!("{BORROWED_CHILD_COMPLETION}:{test_name}");
    assert!(
        stdout.contains(&expected),
        "borrowed home child `{test_name}` did not complete its assertions\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
