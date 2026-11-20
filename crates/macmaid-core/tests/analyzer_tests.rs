use macmaid_core::analyzer::IncrementalAnalyzer;
use macmaid_core::cancellation::CancellationToken;
use macmaid_core::fs_ops::{AnchoredDirectory, AnchoredEntryKind};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[test]
fn cancelled_analyzer_returns_an_error_instead_of_a_partial_report() {
    let fixture = tempfile::tempdir().expect("fixture");
    fs::write(fixture.path().join("file.bin"), vec![0u8; 4096]).expect("fixture file");
    let token = CancellationToken::new();
    token.cancel();

    let result = IncrementalAnalyzer::analyze(fixture.path(), 10, 0, Some(&token), |_, _, _| {});

    assert!(
        result.is_err(),
        "cancellation must not be reported as success"
    );
}

#[test]
fn hardlinks_are_counted_only_once() {
    let fixture = tempfile::tempdir().expect("fixture");
    let first = fixture.path().join("first.bin");
    let second = fixture.path().join("second.bin");
    fs::write(&first, vec![7u8; 64 * 1024]).expect("write fixture");
    fs::hard_link(&first, &second).expect("create hardlink");

    let report = IncrementalAnalyzer::analyze(fixture.path(), 10, 0, None, |_, _, _| {})
        .expect("analyze fixture");

    assert!(
        report.total_bytes < 128 * 1024,
        "hardlinked content must not be charged twice: {}",
        report.total_bytes
    );
}

#[test]
fn analyzer_does_not_follow_symlinks() {
    let fixture = tempfile::tempdir().expect("fixture");
    let outside = tempfile::tempdir().expect("outside fixture");
    fs::write(outside.path().join("secret.bin"), vec![1u8; 32 * 1024]).expect("outside");
    std::os::unix::fs::symlink(outside.path(), fixture.path().join("linked")).expect("symlink");

    let report = IncrementalAnalyzer::analyze(fixture.path(), 10, 0, None, |_, _, _| {})
        .expect("analyze fixture");

    assert_eq!(report.total_bytes, 0);
}

#[test]
fn an_empty_directory_is_reported_as_a_successful_empty_walk() {
    let fixture = tempfile::tempdir().expect("fixture");

    let report = IncrementalAnalyzer::analyze(fixture.path(), 10, 0, None, |_, _, _| {})
        .expect("an empty directory can be analyzed");

    assert!(report.tree.children.is_empty());
    assert_eq!(report.total_bytes, 0);
    assert_eq!(report.total_items, 1);
    assert!(
        report.issues.is_empty(),
        "a readable directory records no issue: {:?}",
        report.issues
    );
}

#[test]
fn an_unreadable_root_is_an_error_instead_of_an_empty_report() {
    let fixture = tempfile::tempdir().expect("fixture");
    let locked = fixture.path().join("locked");
    fs::create_dir(&locked).expect("locked directory");
    fs::write(locked.join("present.bin"), vec![3u8; 32 * 1024]).expect("fixture file");
    let mut permissions = fs::metadata(&locked).expect("metadata").permissions();
    permissions.set_mode(0o000);
    fs::set_permissions(&locked, permissions).expect("lock the fixture directory");

    let result = IncrementalAnalyzer::analyze(&locked, 10, 0, None, |_, _, _| {});

    // Restore access before the fixture is dropped so the temporary tree can be removed.
    let mut restored = fs::metadata(&locked).expect("metadata").permissions();
    restored.set_mode(0o700);
    fs::set_permissions(&locked, restored).expect("restore the fixture directory");

    match result {
        Ok(report) => panic!(
            "an unreadable root must not be reported as an empty walk: {} bytes, {} children",
            report.total_bytes,
            report.tree.children.len()
        ),
        Err(error) => assert!(
            error.contains("locked"),
            "the error must name the directory that could not be read: {error}"
        ),
    }
}

/// The fixture root with every symlink component resolved.
///
/// macOS keeps `TMPDIR` below the `/var` symlink, and the descriptor walk refuses a symlinked
/// component on purpose, so these tests address the same directory by its canonical path.
fn anchored_root(fixture: &tempfile::TempDir) -> PathBuf {
    fs::canonicalize(fixture.path()).expect("canonical fixture root")
}

#[test]
fn an_anchored_directory_reports_the_directory_it_actually_opened() {
    let fixture = tempfile::tempdir().expect("fixture");
    let root = anchored_root(&fixture);
    let expected = fs::symlink_metadata(&root).expect("fixture metadata");

    let directory = AnchoredDirectory::open(&root).expect("open fixture root");

    assert_eq!(
        directory.device(),
        expected.dev(),
        "the device must come from the opened descriptor"
    );
    assert_eq!(directory.inode(), expected.ino());
    assert!(directory.entry_names().expect("entry names").is_empty());
}

#[test]
fn an_anchored_directory_refuses_a_symlinked_component() {
    let fixture = tempfile::tempdir().expect("fixture");
    let outside = tempfile::tempdir().expect("outside fixture");
    let root = anchored_root(&fixture);
    let real = root.join("Real");
    fs::create_dir(&real).expect("real directory");
    std::os::unix::fs::symlink(&real, root.join("Final")).expect("final symlink");
    std::os::unix::fs::symlink(outside.path(), root.join("Ancestor")).expect("ancestor symlink");

    assert!(
        AnchoredDirectory::open(&root.join("Final")).is_err(),
        "a symlinked final component must not be opened"
    );
    assert!(
        AnchoredDirectory::open(&root.join("Ancestor")).is_err(),
        "a symlinked ancestor must not be resolved"
    );
    assert!(
        AnchoredDirectory::open(Path::new("relative/path")).is_err(),
        "a relative path cannot be walked descriptor-relatively"
    );
}

/// A `readdir` end-of-directory and a `readdir` failure are the same return value, so they are only
/// distinguishable through `errno` — which an earlier failing call may already have set. A
/// directory that was read completely must not be reported as a read failure because of it.
#[test]
fn an_empty_directory_is_not_a_read_failure_after_a_failed_system_call() {
    let fixture = tempfile::tempdir().expect("fixture");
    let root = anchored_root(&fixture);
    let directory = AnchoredDirectory::open(&root).expect("open fixture root");

    // `open` on a missing path leaves `ENOENT` in this thread for the next call to read.
    fs::File::open(root.join("missing")).expect_err("the fixture path must not exist");

    assert_eq!(
        directory
            .entry_names()
            .expect("a directory that was read completely is not a read failure"),
        Vec::<OsString>::new()
    );
}

/// The same stale `errno`, on a directory that does hold entries: an enumeration must neither fail
/// nor silently stop at the first name.
#[test]
fn a_stale_errno_does_not_shorten_a_directory_listing() {
    let fixture = tempfile::tempdir().expect("fixture");
    let root = anchored_root(&fixture);
    fs::write(root.join("first.bin"), vec![0u8; 8]).expect("first fixture file");
    fs::write(root.join("second.bin"), vec![0u8; 8]).expect("second fixture file");

    fs::File::open(root.join("missing")).expect_err("the fixture path must not exist");

    let listing = IncrementalAnalyzer::list_immediate(&root, None)
        .expect("a stale errno is not a read failure of the listing");
    let mut names = listing
        .entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, vec!["first.bin".to_owned(), "second.bin".to_owned()]);
}

#[test]
fn an_anchored_directory_refuses_a_child_replaced_by_a_symlink() {
    let fixture = tempfile::tempdir().expect("fixture");
    let outside = tempfile::tempdir().expect("outside fixture");
    fs::write(outside.path().join("secret.bin"), vec![0u8; 64 * 1024]).expect("outside file");
    let root = anchored_root(&fixture);
    let child = root.join("Child");
    fs::create_dir(&child).expect("child directory");

    let directory = AnchoredDirectory::open(&root).expect("open fixture root");
    let name = OsStr::new("Child");
    assert_eq!(
        directory.entry(name).expect("child entry").kind,
        AnchoredEntryKind::Directory
    );

    // The name stays the same while the object behind it becomes a link to somewhere else.
    fs::remove_dir(&child).expect("remove the real child");
    std::os::unix::fs::symlink(outside.path(), &child).expect("replace the child");

    assert_eq!(
        directory.entry(name).expect("replacement entry").kind,
        AnchoredEntryKind::Symlink,
        "a replaced child is reported as the symlink it became"
    );
    assert!(
        directory.open_child(name).is_err(),
        "a directory that became a symlink must not be opened, so its target is never traversed"
    );
}
