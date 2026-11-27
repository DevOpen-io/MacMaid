//! End-to-end review lifecycle for disposable downloads: scan, cancel, execute, audit and
//! restore.
//!
//! The whole file contains exactly one `#[test]` on purpose. The test points `HOME` and `TMPDIR`
//! at a disposable fixture before any core call, so it can never reach the real Downloads folder
//! or the real Trash. Changing process environment is only safe while no other test in this
//! binary runs, so adding a second test here would reintroduce a race; put new cases in their
//! own single-test file instead, or run them through `scripts/test-sandboxed.sh`, which points
//! the fixture `HOME` below `build/test-sandbox/` and denies network and outside writes.

use macmaid_core::operations::{OperationService, TrashSource};
use macmaid_core::recovery::RecoveryCenter;
use macmaid_core::smart_downloads::SmartDownloadsScanner;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

struct IsolatedHome {
    _root: tempfile::TempDir,
    home: PathBuf,
    previous_home: Option<OsString>,
    previous_tmpdir: Option<OsString>,
}

impl IsolatedHome {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("macmaid-lifecycle-")
            .tempdir()
            .expect("isolated fixture root");
        // macOS resolves the system temp root through the `/var` symlink; core validation
        // rejects symlinked ancestors, so the fixture HOME has to be the canonical path.
        let root_path = fs::canonicalize(root.path()).expect("canonical fixture root");
        let home = root_path.join("home");
        let tmp = root_path.join("tmp");
        for directory in [
            "Downloads",
            ".Trash",
            "Library/Caches",
            "Library/Logs",
            "Library/Application Support",
        ] {
            fs::create_dir_all(home.join(directory)).expect("fixture home directory");
        }
        fs::create_dir_all(&tmp).expect("fixture temp directory");

        let previous_home = std::env::var_os("HOME");
        let previous_tmpdir = std::env::var_os("TMPDIR");
        assert_ne!(
            previous_home.as_deref(),
            Some(home.as_os_str()),
            "the fixture HOME must never equal the inherited HOME"
        );
        assert!(
            home.starts_with(&root_path),
            "the fixture HOME must stay below the disposable root"
        );

        std::env::set_var("HOME", &home);
        std::env::set_var("TMPDIR", &tmp);

        Self {
            _root: root,
            home,
            previous_home,
            previous_tmpdir,
        }
    }

    fn downloads(&self) -> PathBuf {
        self.home.join("Downloads")
    }

    fn trash_entries(&self) -> Vec<PathBuf> {
        fs::read_dir(self.home.join(".Trash"))
            .expect("fixture Trash")
            .map(|entry| entry.expect("Trash entry").path())
            .collect()
    }
}

impl Drop for IsolatedHome {
    fn drop(&mut self) {
        match self.previous_home.take() {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
        match self.previous_tmpdir.take() {
            Some(value) => std::env::set_var("TMPDIR", value),
            None => std::env::remove_var("TMPDIR"),
        }
    }
}

fn stage_download(
    service: &OperationService,
    path: &Path,
) -> macmaid_core::operations::StagedOperation {
    service
        .stage_trash(TrashSource::Download, vec![path.to_path_buf()])
        .expect("a reviewed disposable download must be stageable")
}

fn audit_trash_path(service: &OperationService, original: &Path) -> PathBuf {
    let original_text = original.to_string_lossy().to_string();
    let record = service
        .audit_history(50)
        .into_iter()
        .find(|record| {
            record.event_type.as_deref() == Some("item")
                && record.status == "success"
                && record.path.as_deref() == Some(original_text.as_str())
        })
        .expect("a successful Trash move must be audited with the original path");
    PathBuf::from(
        record
            .trash_path
            .expect("the audit record must remember the Trash destination"),
    )
}

#[test]
fn disposable_download_cancel_execute_restore_and_collision_refusal() {
    let fixture = IsolatedHome::new();
    let service = OperationService::new();
    let original_bytes = b"disposable download payload".to_vec();

    let download = fixture.downloads().join("quarterly-report.zip");
    fs::write(&download, &original_bytes).expect("fixture download");

    let scanned = SmartDownloadsScanner::scan(0, None);
    assert!(
        scanned
            .archives
            .iter()
            .any(|item| Path::new(&item.path) == download),
        "the isolated scan must report the disposable download"
    );

    // Scan -> review -> cancel: dropping a staged operation without executing must leave the file.
    let cancelled = stage_download(&service, &download);
    let cancelled_plan = cancelled.plan();
    assert_eq!(
        cancelled_plan.items.len(),
        1,
        "the cancelled review must describe exactly the staged download"
    );
    assert_eq!(cancelled_plan.items[0].target, download.to_string_lossy());
    drop(cancelled);
    assert!(
        download.is_file(),
        "a cancelled review must not move the file"
    );
    assert_eq!(
        fs::read(&download).expect("download survives"),
        original_bytes
    );
    assert!(
        fixture.trash_entries().is_empty(),
        "a cancelled review must not write into Trash"
    );
    assert_eq!(
        service.audit_history(10).len(),
        0,
        "a cancelled review must not produce an audit record"
    );

    // Scan -> review -> execute: the file moves to Trash and the move is audited.
    let staged = stage_download(&service, &download);
    // Downloads are the user's files, so the reviewed move carries the user-file opt-in.
    let report = service
        .execute(staged, true)
        .expect("reviewed Trash move must execute");
    assert_eq!(report.failed, 0, "no reviewed step may fail: {report:?}");
    assert!(
        report.trashed_bytes > 0,
        "a Trash move reports processed bytes"
    );
    assert!(!download.exists(), "an executed move removes the source");
    let trash_path = audit_trash_path(&service, &download);
    assert!(trash_path.is_file(), "the audited Trash item must exist");
    assert_eq!(
        fs::read(&trash_path).expect("trashed bytes"),
        original_bytes,
        "the Trash copy must keep the original bytes"
    );

    // Public recovery call: RecoveryCenter::restore moves the audited Trash item back, so the
    // original path is recreated with the same bytes.
    let restored = RecoveryCenter::restore(&trash_path, &download).expect("restore from Trash");
    assert_eq!(restored, download);
    assert_eq!(
        fs::read(&download).expect("restored bytes"),
        original_bytes,
        "restore must preserve the original byte content"
    );
    assert!(!trash_path.exists(), "restore moves the item out of Trash");
    assert!(
        service
            .audit_history(20)
            .iter()
            .any(|record| record.event_type.as_deref() == Some("restore")),
        "restore must be audited"
    );

    // A restore collision must be refused and preserve the Trash copy.
    let second_bytes = b"second disposable payload".to_vec();
    let second = fixture.downloads().join("installer-candidate.dmg");
    fs::write(&second, &second_bytes).expect("second fixture download");
    let staged = stage_download(&service, &second);
    service
        .execute(staged, true)
        .expect("second reviewed Trash move must execute");
    let second_trash_path = audit_trash_path(&service, &second);
    let occupied_bytes = b"a newer file now occupies the original path".to_vec();
    fs::write(&second, &occupied_bytes).expect("collision fixture");

    let refusal = RecoveryCenter::restore(&second_trash_path, &second);
    assert!(
        refusal.is_err(),
        "restore must refuse an occupied original path"
    );
    assert!(
        second_trash_path.is_file(),
        "a refused restore must keep the Trash copy"
    );
    assert_eq!(
        fs::read(&second_trash_path).expect("preserved Trash bytes"),
        second_bytes,
        "a refused restore must preserve the Trash byte content"
    );
    assert_eq!(
        fs::read(&second).expect("occupying bytes"),
        occupied_bytes,
        "a refused restore must not overwrite the occupying file"
    );

    // Every fixture action stayed below the isolated HOME.
    assert!(
        fixture
            .trash_entries()
            .iter()
            .all(|path| path.starts_with(fixture.home.join(".Trash"))),
        "Trash writes must stay inside the disposable fixture home"
    );
}
