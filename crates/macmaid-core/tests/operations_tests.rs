//! Operation staging and execution regressions.
//!
//! The reviewed cleanup case writes a fixture below `HOME`, so it re-executes itself in a child
//! process with a disposable `HOME`. The parent process never changes its environment, which keeps
//! the inherited home untouched and avoids races with the other tests in this binary.

#[path = "support/isolated_home.rs"]
mod isolated_home;

use macmaid_core::apps::{AppOwnership, ApplicationManager, InstalledApplication};
use macmaid_core::cleaner::Cleaner;
use macmaid_core::config::Config;
use macmaid_core::duplicates::DuplicateGroup;
use macmaid_core::memory::ProcessInfo;
use macmaid_core::models::{CleanupAction, CleanupCategory, CleanupItem, RiskLevel};
use macmaid_core::operations::{OperationService, TrashSource};
use macmaid_core::reporting::AuditLogger;
use macmaid_core::safety::PathSafety;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

fn process(is_protected: bool) -> ProcessInfo {
    ProcessInfo {
        pid: 4242,
        ppid: 1,
        name: "Example".into(),
        executable: "/Applications/Example.app/Contents/MacOS/Example".into(),
        application: Some("Example".into()),
        rss_bytes: 64 * 1024 * 1024,
        cpu_percent: 2.0,
        category: "applications".into(),
        is_protected,
        growth_bytes_per_sec: 0.0,
        start_time: 100,
        uid: Some(unsafe { libc::getuid() }),
        bundle_path: None,
        growth_bytes: None,
        growing: false,
        history_ready: false,
        growth_window_seconds: 600,
        growth_elapsed_seconds: 0,
        growth_remaining_seconds: 600,
        memory_history: Vec::new(),
    }
}

#[test]
fn duplicate_cleanup_refuses_to_remove_every_copy() {
    let group = DuplicateGroup {
        hash: "abc".into(),
        size: 1024,
        files: vec![
            "/Users/test/Documents/a.txt".into(),
            "/Users/test/Downloads/a.txt".into(),
        ],
    };
    let result = OperationService::new().stage_duplicate_trash(
        &[group],
        vec![
            PathBuf::from("/Users/test/Documents/a.txt"),
            PathBuf::from("/Users/test/Downloads/a.txt"),
        ],
    );
    let error = result.expect_err("all copies of a duplicate group must never be selectable");
    assert!(error.contains("At least one copy"), "{error}");
}

#[test]
fn duplicate_cleanup_rejects_paths_outside_the_reviewed_groups() {
    let group = DuplicateGroup {
        hash: "abc".into(),
        size: 1024,
        files: vec![
            "/Users/test/Documents/a.txt".into(),
            "/Users/test/Downloads/a.txt".into(),
        ],
    };
    let result = OperationService::new().stage_duplicate_trash(
        &[group],
        vec![PathBuf::from("/Users/test/Pictures/not-in-group.txt")],
    );
    let error = result.expect_err("a path outside every reviewed group must be refused");
    assert!(
        error.contains("not part of a reviewed duplicate group"),
        "{error}"
    );
}

#[test]
fn protected_process_cannot_be_staged_for_termination() {
    let result = OperationService::new().stage_process(process(true), false);
    assert!(result.is_err());
}

#[test]
fn arbitrary_home_directory_cannot_be_staged_as_browser_cache() {
    let path = macmaid_core::safety::dirs_home()
        .expect("HOME")
        .join("Documents");
    let result = OperationService::new().stage_browser_caches(vec![path]);
    assert!(result.is_err());
}

#[test]
fn purge_rejects_a_non_artifact_path_before_review() {
    let path = macmaid_core::safety::dirs_home()
        .expect("HOME")
        .join("Documents");
    let artifact = macmaid_core::purge::ProjectArtifact {
        name: "Documents".into(),
        path: path.to_string_lossy().to_string(),
        project_path: path.to_string_lossy().to_string(),
        project_name: "Documents".into(),
        bytes: 1,
        artifact_type: "build".into(),
    };
    assert!(OperationService::new().stage_purge(vec![artifact]).is_err());
}

#[test]
fn fake_application_bundle_cannot_be_staged() {
    let home = macmaid_core::safety::dirs_home().expect("HOME");
    let fake = home.join("Applications/Not An App.app");
    let app = InstalledApplication {
        name: "Not An App".into(),
        path: fake.to_string_lossy().to_string(),
        bundle_id: "com.example.notreal".into(),
        version: "1".into(),
        bytes: 0,
        brew_cask: None,
        is_running: false,
        ownership: AppOwnership::Unmanaged,
    };
    assert!(OperationService::new()
        .stage_uninstall(app, Vec::new())
        .is_err());
}

#[test]
fn reviewed_unmanaged_application_stages_and_executes_once() {
    const TEST_NAME: &str = "reviewed_unmanaged_application_stages_and_executes_once";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let (bundle, app) = disposable_application();
    let staged = OperationService::new()
        .stage_uninstall(app.clone(), Vec::new())
        .expect("an unmanaged user bundle must stage a reviewed uninstall");
    assert_eq!(staged.scope(), "apps");
    assert!(
        staged
            .plan()
            .items
            .iter()
            .any(|item| item.target == bundle.to_string_lossy()),
        "the review plan must name the exact bundle"
    );
    assert!(
        bundle.join("Contents/Info.plist").is_file(),
        "staging must not touch the bundle"
    );

    let report = OperationService::new()
        .execute(staged, false)
        .expect("the approved uninstall must run");
    assert_eq!(report.scope, "apps");
    assert!(
        !bundle.exists(),
        "the approved bundle must leave its original location"
    );
    assert!(
        isolated_home::home()
            .join(".Trash/Ownership Fixture.app")
            .is_dir(),
        "the bundle must be recoverable from the Trash"
    );
}

#[test]
fn package_owned_application_is_refused_with_the_package_id() {
    const TEST_NAME: &str = "package_owned_application_is_refused_with_the_package_id";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let (bundle, mut app) = disposable_application();
    app.ownership = AppOwnership::Package {
        id: "com.vendor.ownership-fixture".into(),
    };
    let error = OperationService::new()
        .stage_uninstall(app, Vec::new())
        .expect_err("a package-owned bundle must never stage a removal");
    assert!(
        error.contains("com.vendor.ownership-fixture"),
        "the refusal must name the owning package: {error}"
    );
    assert!(
        bundle.join("Contents/Info.plist").is_file(),
        "a refused staging must leave the bundle untouched"
    );
}

#[test]
fn a_homebrew_claim_that_cannot_be_reverified_is_refused() {
    const TEST_NAME: &str = "a_homebrew_claim_that_cannot_be_reverified_is_refused";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let (bundle, mut app) = disposable_application();
    app.ownership = AppOwnership::Homebrew {
        token: "ownership-fixture".into(),
    };
    app.brew_cask = Some("ownership-fixture".into());
    let error = OperationService::new()
        .stage_uninstall(app, Vec::new())
        .expect_err("a manager claim that cannot be proven now must be refused");
    assert!(
        error.contains("ownership no longer matches"),
        "the refusal must name the ownership change: {error}"
    );
    assert!(
        bundle.join("Contents/Info.plist").is_file(),
        "a refused staging must leave the bundle untouched"
    );
}

#[test]
fn direct_application_uninstall_is_refused_before_any_removal() {
    const TEST_NAME: &str = "direct_application_uninstall_is_refused_before_any_removal";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let (bundle, app) = disposable_application();
    let payload = bundle.join("Contents/MacOS/Ownership Fixture");
    let error = ApplicationManager::uninstall_app(&app, &[], true, &Cleaner::default())
        .expect_err("direct automated application uninstall must be refused");
    assert!(
        error.contains("reviewed uninstall plan"),
        "direct execution must point at the reviewed route: {error}"
    );
    assert_eq!(
        fs::read(&payload).expect("fixture payload"),
        b"fixture payload",
        "a refused uninstall must not modify the bundle contents"
    );
    assert!(
        fs::metadata(&bundle).expect("fixture bundle").is_dir(),
        "a refused uninstall must preserve the disposable bundle"
    );
    assert!(
        !isolated_home::home().join(".Trash").exists(),
        "a refused uninstall must never move the bundle to Trash"
    );
}

/// A valid, user-owned fixture bundle below the disposable home. It satisfies every execution-time
/// check the removed uninstall path performed, so a regression that restores bundle deletion
/// removes it instead of failing an unrelated validation.
fn disposable_application() -> (PathBuf, InstalledApplication) {
    let home = isolated_home::home();
    // A real account always has this directory; the audit boundary refuses to run without it.
    fs::create_dir_all(home.join("Library/Logs/MacMaid")).expect("audit directory");
    let bundle = home.join("Applications/Ownership Fixture.app");
    fs::create_dir_all(bundle.join("Contents/MacOS")).expect("bundle contents");
    fs::write(
        bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.ownership-fixture</string>
<key>CFBundleName</key><string>Ownership Fixture</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
</dict></plist>
"#,
    )
    .expect("bundle info plist");
    fs::write(
        bundle.join("Contents/MacOS/Ownership Fixture"),
        b"fixture payload",
    )
    .expect("bundle payload");
    let app = InstalledApplication {
        name: "Ownership Fixture".into(),
        path: bundle.to_string_lossy().to_string(),
        bundle_id: "com.example.ownership-fixture".into(),
        version: "1.0".into(),
        bytes: macmaid_core::system::size_of(&bundle, None),
        brew_cask: None,
        is_running: false,
        ownership: AppOwnership::Unmanaged,
    };
    (bundle, app)
}

#[test]
fn reviewed_cleanup_executes_once_and_audits_a_disposable_cache() {
    const TEST_NAME: &str = "reviewed_cleanup_executes_once_and_audits_a_disposable_cache";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let cache_root = home.join("Library/Caches");
    fs::create_dir_all(&cache_root).expect("cache root");
    let fixture = tempfile::Builder::new()
        .prefix(".macmaid-operation-test-")
        .tempdir_in(&cache_root)
        .expect("cache fixture");
    let file = fixture.path().join("cache.bin");
    fs::write(&file, vec![0u8; 64 * 1024]).expect("cache file");

    let audit_root = tempfile::Builder::new()
        .prefix(".macmaid-audit-test-")
        .tempdir_in(&home)
        .expect("audit fixture");
    let config = Config {
        config_dir: audit_root.path().join("config"),
        whitelist_path: audit_root.path().join("config/whitelist"),
        settings_path: audit_root.path().join("config/settings.json"),
    };
    let log_dir = audit_root.path().join("logs");
    let logger = AuditLogger {
        log_file: log_dir.join("operations.jsonl"),
        log_dir,
    };
    let cleaner = Cleaner {
        config,
        safety: PathSafety::default(),
        logger,
    };
    let service = OperationService::with_cleaner(cleaner);
    let item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "Disposable cache",
        Some(fixture.path().to_path_buf()),
        64 * 1024,
        RiskLevel::Safe,
        "Integration fixture",
        CleanupAction::remove_path(),
    );

    let staged = service.stage_clean(vec![item]).expect("stage operation");
    let replay = staged.clone();
    let report = service.execute(staged, false).expect("execute operation");
    assert_eq!(report.failed, 0);
    assert!(!fixture.path().exists(), "reviewed cache must be removed");
    assert!(
        service.execute(replay, false).is_err(),
        "a consumed review token must not be replayable"
    );
    let history = service.audit_history(10);
    assert!(
        !history.is_empty(),
        "execution must produce an audit record"
    );
}

#[test]
fn trash_source_requires_matching_user_scope() {
    let home = macmaid_core::safety::dirs_home().expect("HOME");
    let documents = home.join("Documents/not-a-download.txt");
    let result = OperationService::new().stage_trash(TrashSource::Download, vec![documents]);
    assert!(result.is_err());
}

#[test]
fn cleanup_staging_refuses_a_non_utf8_trash_move() {
    let target = PathBuf::from(std::ffi::OsString::from_vec(
        b"/Users/test/Downloads/\xff.pkg".to_vec(),
    ));
    let item = CleanupItem::new(
        CleanupCategory::Installers,
        "old installer",
        Some(target),
        1024,
        RiskLevel::Moderate,
        "reversible Trash move",
        CleanupAction::move_to_trash(),
    );

    let error = OperationService::new()
        .stage_clean(vec![item])
        .expect_err("a non-UTF-8 Trash item must not reach a review plan");

    assert!(error.contains("UTF-8"), "{error}");
}

#[test]
fn trash_staging_refuses_a_non_utf8_target_before_authorization() {
    // Review and History both carry the path as a string, so a non-UTF-8 name cannot be restored
    // to its exact original path. Staging must refuse it rather than authorize a lossy move.
    let target = PathBuf::from(std::ffi::OsString::from_vec(
        b"/Users/test/Documents/\xff.bin".to_vec(),
    ));

    let error = OperationService::new()
        .stage_trash(TrashSource::Analyzer, vec![target])
        .expect_err("a non-UTF-8 Trash target must not reach a review plan");

    assert!(error.contains("UTF-8"), "{error}");
}

#[test]
fn the_reviewed_trash_boundary_refuses_a_non_utf8_target_before_anything_moves() {
    // The GUI stages through `OperationService`, but `Cleaner::move_analyzer_item_to_trash` is the
    // core boundary a caller can reach directly. It must refuse the same target before it
    // authorizes or moves anything, because the audit record cannot carry the path back exactly.
    const TEST_NAME: &str =
        "the_reviewed_trash_boundary_refuses_a_non_utf8_target_before_anything_moves";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let documents = home.join("Documents");
    fs::create_dir_all(&documents).expect("documents fixture");
    // APFS cannot hold a name that is not valid UTF-8, so the refusal is asserted on the native
    // path the boundary is handed. The path does not exist either: only the UTF-8 rule can produce
    // this error, which proves the refusal is ordered before validation and before any effect.
    let target = documents.join(std::ffi::OsString::from_vec(b"\xff-installer.pkg".to_vec()));

    let error = Cleaner::default()
        .move_analyzer_item_to_trash(&target, Some(4096))
        .expect_err("a non-UTF-8 Trash target must be refused by the reviewed boundary");

    assert!(error.contains("UTF-8"), "{error}");
    assert!(
        documents.is_dir(),
        "a refused Trash move must not touch the reviewed directory"
    );
    assert!(
        !home.join(".Trash").exists(),
        "a refused Trash move must not create a Trash destination"
    );
}

#[test]
fn analyzer_trash_execution_records_verified_removed_entries() {
    const TEST_NAME: &str = "analyzer_trash_execution_records_verified_removed_entries";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let docs = home.join("Documents");
    fs::create_dir_all(&docs).expect("documents");
    fs::create_dir_all(home.join(".Trash")).expect("trash");

    let target = docs.join("disposable-bundle.bin");
    fs::write(&target, vec![7u8; 32 * 1024]).expect("target file");
    let vanished = docs.join("vanished-after-stage.bin");
    fs::write(&vanished, vec![9u8; 8 * 1024]).expect("vanished file");

    let audit_root = tempfile::Builder::new()
        .prefix(".macmaid-op-removed-")
        .tempdir_in(&home)
        .expect("audit fixture");
    let config = Config {
        config_dir: audit_root.path().join("config"),
        whitelist_path: audit_root.path().join("config/whitelist"),
        settings_path: audit_root.path().join("config/settings.json"),
    };
    let log_dir = audit_root.path().join("logs");
    let logger = AuditLogger {
        log_file: log_dir.join("operations.jsonl"),
        log_dir,
    };
    let service = OperationService::with_cleaner(Cleaner {
        config,
        safety: PathSafety::default(),
        logger,
    });

    let staged = service
        .stage_trash(
            TrashSource::Analyzer,
            vec![target.clone(), vanished.clone()],
        )
        .expect("stage analyzer trash");
    // Remove one file after staging so execution sees 1 success and 1 failure.
    fs::remove_file(&vanished).expect("remove vanished before execute");

    let report = service.execute(staged, true).expect("execute report");
    assert_eq!(report.failed, 1);
    assert_eq!(report.removed_entries.len(), 1);
    assert_eq!(report.removed_entries[0].path, target);
    assert!(report.removed_entries[0].bytes > 0);
    assert!(report.removed_entries[0].moved_to_trash);
    assert!(!target.exists());
}
