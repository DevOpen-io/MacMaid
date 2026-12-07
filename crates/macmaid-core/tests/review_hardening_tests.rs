//! Regressions for the safety review of Smart Clean, Trash emptying, duplicates, Project Purge,
//! protected locations and package handling.
//!
//! Every test that reads or writes below `HOME` re-executes itself through
//! `isolated_home::run_in_child`, so only a disposable fixture home is ever touched. Tests that
//! guard a side effect (running a command) check the pure refusal and never start a process.

#[path = "support/isolated_home.rs"]
mod isolated_home;

use macmaid_core::cleaner::Cleaner;
use macmaid_core::container_runtimes::ContainerRuntimeInventory;
use macmaid_core::developer::{DeveloperSection, DeveloperStorageCenter};
use macmaid_core::duplicates::{redundant_copies, DuplicateFinder, DuplicateGroup};
use macmaid_core::fs_ops::TargetIdentity;
use macmaid_core::large_files::LargeOldFileScanner;
use macmaid_core::models::{
    CleanupAction, CleanupCategory, CleanupItem, CleanupProfile, RiskLevel,
};
use macmaid_core::operations::OperationService;
use macmaid_core::purge::ProjectPurgeManager;
use macmaid_core::review::{RecoverySummary, Reversibility};
use macmaid_core::safety::{PathSafety, PathSafetyError};
use macmaid_core::scanner::{validate_brew_cleanup_command, Scanner};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("parent directory");
    fs::write(path, bytes).expect("fixture file");
}

/// The isolated home with the audit log folder the operation service requires.
fn prepared_home() -> PathBuf {
    let home = isolated_home::home();
    fs::create_dir_all(home.join("Library/Logs")).expect("logs");
    home
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn item(
    category: CleanupCategory,
    path: Option<PathBuf>,
    risk: RiskLevel,
    action: CleanupAction,
) -> CleanupItem {
    CleanupItem::new(category, "fixture", path, 4096, risk, "fixture", action)
}

// ──────────────────────────────────────────────
// Trash emptying
// ──────────────────────────────────────────────

#[test]
fn emptying_the_trash_cannot_share_an_operation_with_trash_moves() {
    const TEST_NAME: &str = "emptying_the_trash_cannot_share_an_operation_with_trash_moves";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let installer = home.join("Downloads/Old Installer.dmg");
    write(&installer, &[1u8; 8192]);
    let earlier = home.join(".Trash/trashed-last-week.txt");
    write(&earlier, b"still recoverable");

    let items = vec![
        item(
            CleanupCategory::Installers,
            Some(installer.clone()),
            RiskLevel::Moderate,
            CleanupAction::move_to_trash(),
        ),
        item(
            CleanupCategory::Trash,
            Some(home.join(".Trash")),
            RiskLevel::Aggressive,
            CleanupAction::remove_children(),
        ),
    ];

    let error = OperationService::new()
        .stage_clean(items.clone())
        .expect_err("a plan that trashes and empties the Trash must not be staged");
    assert!(error.contains("reviewed on its own"), "{error}");

    // The cleaner is the execution boundary a caller can reach without staging.
    let error = Cleaner::default()
        .execute(&items, true, true, |_, _, _, _| {})
        .expect_err("the cleaner must refuse the same mixed batch");
    assert!(error.contains("reviewed on its own"), "{error}");

    assert!(installer.is_file(), "the installer must stay where it was");
    assert!(
        earlier.is_file(),
        "an earlier Trash item must stay recoverable"
    );
}

#[test]
fn emptying_the_trash_deletes_only_the_entries_listed_in_the_review() {
    const TEST_NAME: &str = "emptying_the_trash_deletes_only_the_entries_listed_in_the_review";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let trash = home.join(".Trash");
    write(&trash.join("old-notes.txt"), b"reviewed");
    write(&trash.join("old-folder/inner.bin"), &[2u8; 4096]);

    let service = OperationService::new();
    let staged = service
        .stage_clean(vec![item(
            CleanupCategory::Trash,
            Some(trash.clone()),
            RiskLevel::Aggressive,
            CleanupAction::remove_children(),
        )])
        .expect("stage Trash emptying");

    let targets: Vec<&str> = staged
        .plan()
        .items
        .iter()
        .map(|item| item.target.as_str())
        .collect();
    assert_eq!(
        targets,
        vec![
            trash.join("old-folder").to_string_lossy().as_ref(),
            trash.join("old-notes.txt").to_string_lossy().as_ref(),
        ],
        "every Trash entry must be listed by name"
    );
    assert!(staged.plan().requires_extra_opt_in);
    assert_eq!(
        staged.plan().recovery_summary(),
        RecoverySummary::AllPermanent
    );

    // Something reaches the Trash after the review; it was never shown and must survive.
    let late = trash.join("trashed-after-review.txt");
    write(&late, b"not reviewed");

    let report = service.execute(staged, true).expect("execute");
    assert_eq!(report.failed, 0, "{:?}", report.details);
    assert!(!trash.join("old-notes.txt").exists());
    assert!(!trash.join("old-folder").exists());
    assert!(
        late.is_file(),
        "an item trashed after the review must remain"
    );

    let error = Cleaner::default()
        .remove_children(&trash)
        .expect_err("the Trash must never be emptied wholesale");
    assert!(error.to_string().contains("per-item"), "{error}");
    assert!(late.is_file());
}

// ──────────────────────────────────────────────
// Smart Clean revalidation and the brew pin
// ──────────────────────────────────────────────

#[test]
fn the_only_cleanup_command_is_brew_cleanup_from_a_homebrew_prefix() {
    let cleanup = vec!["cleanup".to_string()];
    for brew in ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"] {
        assert!(
            validate_brew_cleanup_command(brew, &cleanup).is_ok(),
            "{brew}"
        );
    }
    for (executable, arguments) in [
        ("/bin/rm", vec!["-rf".to_string(), "/".to_string()]),
        ("/Users/someone/bin/brew", cleanup.clone()),
        ("brew", cleanup.clone()),
        ("/opt/homebrew/bin/brew", vec!["uninstall".to_string()]),
        (
            "/opt/homebrew/bin/brew",
            vec!["cleanup".to_string(), "--prune=all".to_string()],
        ),
    ] {
        assert!(
            validate_brew_cleanup_command(executable, &arguments).is_err(),
            "{executable} {arguments:?} must be refused"
        );
    }
}

#[test]
fn smart_clean_refuses_items_its_scanners_would_not_offer() {
    const TEST_NAME: &str = "smart_clean_refuses_items_its_scanners_would_not_offer";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let ordinary = home.join("Library/Caches/com.example.viewer");
    write(&ordinary.join("blob"), &[3u8; 4096]);
    let jetbrains = home.join("Library/Caches/JetBrains");
    write(
        &jetbrains.join("IdeaIC/LocalHistory/changes.storageData"),
        b"edits",
    );
    let poetry = home.join("Library/Caches/pypoetry");
    write(&poetry.join("virtualenvs/app-py3.12/bin/python"), b"env");
    let maven = home.join(".m2/repository");
    write(
        &maven.join("com/example/local-only/1.0/local-only.jar"),
        b"jar",
    );

    let service = OperationService::new();
    service
        .stage_clean(vec![item(
            CleanupCategory::UserCaches,
            Some(ordinary.clone()),
            RiskLevel::Safe,
            CleanupAction::remove_path(),
        )])
        .expect("an ordinary application cache is still offered");

    let refused = [
        item(
            CleanupCategory::UserCaches,
            Some(jetbrains.clone()),
            RiskLevel::Safe,
            CleanupAction::remove_path(),
        ),
        item(
            CleanupCategory::UserCaches,
            Some(home.join("Library/Caches/jetbrains")),
            RiskLevel::Safe,
            CleanupAction::remove_path(),
        ),
        item(
            CleanupCategory::PackageManagers,
            Some(maven.clone()),
            RiskLevel::Moderate,
            CleanupAction::remove_children(),
        ),
        item(
            CleanupCategory::Developer,
            Some(poetry.clone()),
            RiskLevel::Moderate,
            CleanupAction::remove_children(),
        ),
        item(
            CleanupCategory::UserCaches,
            Some(home.join("Documents")),
            RiskLevel::Safe,
            CleanupAction::remove_path(),
        ),
        item(
            CleanupCategory::PackageManagers,
            None,
            RiskLevel::Safe,
            CleanupAction::command("/bin/rm", vec!["-rf".into(), "/".into()]),
        ),
    ];
    for candidate in refused {
        let label = format!("{:?} {:?}", candidate.category, candidate.path);
        let error = service
            .stage_clean(vec![candidate])
            .expect_err("an item its scanner would not offer must not be staged");
        assert!(
            error.contains("no longer matches") || error.contains("Unrecognized cleanup command"),
            "{label}: {error}"
        );
    }
    assert!(jetbrains
        .join("IdeaIC/LocalHistory/changes.storageData")
        .is_file());
    assert!(poetry.join("virtualenvs/app-py3.12/bin/python").is_file());
    assert!(maven
        .join("com/example/local-only/1.0/local-only.jar")
        .is_file());
}

#[test]
fn the_user_cache_sweep_skips_caches_that_hold_state_or_have_their_own_route() {
    const TEST_NAME: &str =
        "the_user_cache_sweep_skips_caches_that_hold_state_or_have_their_own_route";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let caches = home.join("Library/Caches");
    for name in [
        "JetBrains",
        "Google",
        "pypoetry",
        "deno",
        "Firefox",
        "BraveSoftware",
        "pip",
        "com.example.viewer",
    ] {
        write(&caches.join(name).join("payload.bin"), &[4u8; 8192]);
    }

    let result = Scanner::default().scan(CleanupProfile::Safe, false, false, None, |_, _, _| {});
    let swept: Vec<&str> = result
        .items
        .iter()
        .filter(|item| item.category == CleanupCategory::UserCaches)
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(swept, vec!["com.example.viewer"], "{swept:?}");
}

#[test]
fn developer_revalidation_list_covers_every_cleanable_section() {
    const TEST_NAME: &str = "developer_revalidation_list_covers_every_cleanable_section";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    for relative in [
        "Library/Developer/Xcode/DerivedData",
        "Library/Developer/Xcode/iOS DeviceSupport",
        "Library/Developer/CoreSimulator/Caches",
        ".cargo/registry/cache",
        ".cargo/git/db",
        ".npm",
        ".bun/install/cache",
        "Library/Caches/pip",
        "Library/Caches/pypoetry/cache",
        "Library/Caches/pypoetry/artifacts",
        "Library/Caches/pypoetry/virtualenvs",
        ".gradle/caches",
    ] {
        write(&home.join(relative).join("payload.bin"), &[5u8; 4096]);
    }

    let known = DeveloperStorageCenter::cleanable_section_paths();
    let sections = DeveloperStorageCenter::scan_storage(None);
    let cleanable: Vec<PathBuf> = sections
        .iter()
        .filter(|section| section.cleanable)
        .filter_map(|section| section.path.as_ref().map(PathBuf::from))
        .collect();
    assert_eq!(cleanable.len(), 11, "{cleanable:?}");
    for path in &cleanable {
        assert!(
            known.contains(path),
            "{} is not revalidated",
            path.display()
        );
    }
    assert!(
        !cleanable
            .iter()
            .any(|path| path.ends_with("pypoetry") || path.ends_with("virtualenvs")),
        "Poetry virtual environments must never be a cleanable section"
    );
}

#[test]
fn container_runtime_data_can_never_be_staged_for_deletion() {
    const TEST_NAME: &str = "container_runtime_data_can_never_be_staged_for_deletion";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    for relative in [
        "Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw",
        "Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img",
        ".orbstack/config/docker.json",
        ".colima/default/colima.yaml",
        ".colima/_lima/colima/disk",
        ".colima/_lima/_disks/colima/datadisk",
        ".lima/dev/lima.yaml",
        ".lima/dev/disk",
    ] {
        write(&home.join(relative), &[7u8; 8192]);
    }

    let runtimes = ContainerRuntimeInventory::scan(None).expect("inventory");
    let data_paths: Vec<PathBuf> = runtimes
        .iter()
        .flat_map(|runtime| runtime.data_paths.iter().cloned())
        .collect();
    assert_eq!(runtimes.len(), 4, "{runtimes:?}");
    assert_eq!(data_paths.len(), 7, "{data_paths:?}");

    let cleanable_roots = DeveloperStorageCenter::cleanable_section_paths();
    let developer_paths: Vec<PathBuf> = DeveloperStorageCenter::scan_storage(None)
        .into_iter()
        .filter_map(|section| section.path.map(PathBuf::from))
        .collect();
    let service = OperationService::default();
    for path in &data_paths {
        assert!(
            !cleanable_roots
                .iter()
                .any(|root| path.starts_with(root) || root.starts_with(path)),
            "{} overlaps a cleanable developer root",
            path.display()
        );
        assert!(
            !developer_paths
                .iter()
                .any(|section| path.starts_with(section) || section.starts_with(path)),
            "{} must not surface as a developer section",
            path.display()
        );
        assert!(
            DeveloperStorageCenter::validate_developer_path(path).is_err(),
            "{} must fail developer path validation",
            path.display()
        );

        // A forged section that claims the runtime data is a cleanable cache.
        let forged = DeveloperSection {
            name: "Forged runtime cache".into(),
            path: Some(path.to_string_lossy().into_owned()),
            bytes: 8192,
            description: "forged".into(),
            cleanable: true,
            action_type: "delete_children".into(),
        };
        assert!(
            service.stage_developer_clean(forged.clone()).is_err(),
            "{} must not be stageable",
            path.display()
        );
        assert!(DeveloperStorageCenter::clean_section(&forged, &Cleaner::default()).is_err());
    }
    for relative in [
        "Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw",
        "Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img",
        ".colima/_lima/_disks/colima/datadisk",
        ".lima/dev/disk",
    ] {
        assert!(home.join(relative).exists(), "{relative} must survive");
    }
}

// ──────────────────────────────────────────────
// Duplicates
// ──────────────────────────────────────────────

/// A Documents copy and a Downloads copy of the same 6 KiB file.
fn duplicate_pair(home: &Path) -> (PathBuf, PathBuf, Vec<DuplicateGroup>) {
    let payload = vec![0x5Au8; 6 * 1024];
    let kept = home.join("Documents/Tax/return-2023.pdf");
    let redundant = home.join("Downloads/return-2023.pdf");
    write(&kept, &payload);
    write(&redundant, &payload);
    let groups = DuplicateFinder::find_duplicates(
        &[home.join("Downloads"), home.join("Documents")],
        1,
        None,
        |_, _, _| {},
    );
    (kept, redundant, groups)
}

#[test]
fn duplicate_auto_selection_keeps_the_copy_in_the_deliberate_location() {
    const TEST_NAME: &str = "duplicate_auto_selection_keeps_the_copy_in_the_deliberate_location";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let (kept, redundant, groups) = duplicate_pair(&home);
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(groups[0].files[0], kept.to_string_lossy(), "{groups:?}");
    assert_eq!(
        redundant_copies(&groups),
        vec![redundant.to_string_lossy().to_string()],
        "the Downloads copy is the redundant one, never the organised Documents copy"
    );
}

#[test]
fn duplicate_cleanup_needs_the_user_file_opt_in() {
    const TEST_NAME: &str = "duplicate_cleanup_needs_the_user_file_opt_in";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let (_, redundant, groups) = duplicate_pair(&home);
    let service = OperationService::new();
    let staged = service
        .stage_duplicate_trash(&groups, vec![redundant.clone()])
        .expect("stage");
    let plan = staged.plan();
    assert!(plan.requires_extra_opt_in);
    assert!(plan.items.iter().all(|item| item.user_data));
    assert!(plan.items.iter().all(|item| item.risk != "SAFE"));
    assert_eq!(plan.items[0].estimated_bytes, 6 * 1024);
    assert_eq!(plan.items[0].reversibility, Reversibility::Recoverable);

    let error = service
        .execute(staged, false)
        .expect_err("duplicate cleanup without the opt-in must be refused");
    assert!(error.contains("opt-in"), "{error}");
    assert!(redundant.is_file());
}

#[test]
fn duplicate_cleanup_stops_when_the_kept_copy_changed_after_review() {
    const TEST_NAME: &str = "duplicate_cleanup_stops_when_the_kept_copy_changed_after_review";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let (kept, redundant, groups) = duplicate_pair(&home);
    let service = OperationService::new();
    let staged = service
        .stage_duplicate_trash(&groups, vec![redundant.clone()])
        .expect("stage");

    // Same size, different content: only a re-read can tell.
    fs::write(&kept, vec![0x00u8; 6 * 1024]).expect("edit the kept copy");

    let error = service
        .execute(staged, true)
        .expect_err("the only remaining copy of the content must not be trashed");
    assert!(error.contains("no verified surviving copy"), "{error}");
    assert!(redundant.is_file(), "the selected copy must stay");
}

#[test]
fn duplicate_cleanup_stops_when_the_selected_copy_changed_after_review() {
    const TEST_NAME: &str = "duplicate_cleanup_stops_when_the_selected_copy_changed_after_review";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let (_, redundant, groups) = duplicate_pair(&home);
    let service = OperationService::new();
    let staged = service
        .stage_duplicate_trash(&groups, vec![redundant.clone()])
        .expect("stage");

    fs::write(&redundant, vec![0x01u8; 6 * 1024]).expect("edit the selected copy");

    let error = service
        .execute(staged, true)
        .expect_err("a copy that is no longer a duplicate must not be trashed");
    assert!(error.contains("no longer identical"), "{error}");
    assert!(redundant.is_file());
}

#[test]
fn a_link_to_the_selected_copy_never_counts_as_the_surviving_copy() {
    const TEST_NAME: &str = "a_link_to_the_selected_copy_never_counts_as_the_surviving_copy";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let payload = vec![0x42u8; 5000];
    let selected = home.join("Downloads/photo.jpg");
    write(&selected, &payload);
    let hard_link = home.join("Documents/photo-hardlink.jpg");
    fs::create_dir_all(hard_link.parent().unwrap()).expect("documents");
    fs::hard_link(&selected, &hard_link).expect("hard link");
    let soft_link = home.join("Documents/photo-symlink.jpg");
    symlink(&selected, &soft_link).expect("symlink");

    for survivor in [&hard_link, &soft_link] {
        let group = DuplicateGroup {
            hash: sha256_hex(&payload),
            size: payload.len() as u64,
            files: vec![
                survivor.to_string_lossy().to_string(),
                selected.to_string_lossy().to_string(),
            ],
        };
        let error = OperationService::new()
            .stage_duplicate_trash(&[group], vec![selected.clone()])
            .expect_err("a link to the selected file is not a second copy");
        assert!(
            error.contains("no verified surviving copy"),
            "{}: {error}",
            survivor.display()
        );
    }
    assert!(selected.is_file());
}

#[test]
fn duplicates_skip_package_contents_and_version_controlled_trees() {
    const TEST_NAME: &str = "duplicates_skip_package_contents_and_version_controlled_trees";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let payload = vec![0x33u8; 9000];
    write(
        &home.join("Documents/Clip.fcpbundle/Media/clip.mov"),
        &payload,
    );
    write(&home.join("Documents/Song.band/Media/take.aif"), &payload);
    write(
        &home.join("Pictures/Photo Booth Library/Pictures/shot.jpg"),
        &payload,
    );
    write(&home.join("Documents/repo-a/assets/logo.png"), &payload);
    fs::create_dir_all(home.join("Documents/repo-a/.git")).expect("git dir");
    write(&home.join("Documents/repo-b/assets/logo.png"), &payload);
    fs::create_dir_all(home.join("Documents/repo-b/.git")).expect("git dir");
    let loose = home.join("Downloads/clip.mov");
    write(&loose, &payload);

    let groups = DuplicateFinder::find_duplicates(
        &[
            home.join("Downloads"),
            home.join("Documents"),
            home.join("Pictures"),
        ],
        1,
        None,
        |_, _, _| {},
    );
    assert!(
        groups.is_empty(),
        "package contents and working trees must not be offered: {groups:?}"
    );
}

// ──────────────────────────────────────────────
// Project Purge
// ──────────────────────────────────────────────

#[test]
fn purge_only_offers_build_dist_and_target_with_tool_evidence() {
    const TEST_NAME: &str = "purge_only_offers_build_dist_and_target_with_tool_evidence";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let project = |name: &str, marker: &str, artifact: &str, inside: &str| -> PathBuf {
        let root = home.join("Projects").join(name);
        write(&root.join(marker), b"marker");
        let artifact = root.join(artifact);
        write(&artifact.join(inside), &[6u8; 4096]);
        artifact
    };

    let hand_written = [
        project("make-tool", "Makefile", "build", "release.sh"),
        project("electron-app", "package.json", "build", "icon.icns"),
        project("github-action", "package.json", "dist", "index.js"),
        project("swift-pkg", "Package.swift", "build", "notes.md"),
        project("cargo-lib", "Cargo.toml", "dist", "install.sh"),
        project("gradle-app", "build.gradle", "target", "config.yml"),
        project("gradle-res", "build.gradle", "build", "icon.png"),
        project("python-docs", "pyproject.toml", "dist", "notes.md"),
    ];
    let generated = [
        project("rust-app", "Cargo.toml", "target", "debug/app"),
        project("gradle-built", "build.gradle", "build", "tmp/compileJava/x"),
        project("cmake-app", "CMakeLists.txt", "build", "CMakeCache.txt"),
        project(
            "python-wheel",
            "pyproject.toml",
            "dist",
            "pkg-1.0-py3-none-any.whl",
        ),
        project("web-app", "package.json", "dist", "bundle.js"),
    ];
    write(
        &home.join("Projects/web-app/.gitignore"),
        b"node_modules\n/dist\n",
    );

    for path in &hand_written {
        assert!(
            ProjectPurgeManager::validate_project_artifact(path).is_err(),
            "hand-written folder must not be an artifact: {}",
            path.display()
        );
    }
    for path in &generated {
        ProjectPurgeManager::validate_project_artifact(path)
            .unwrap_or_else(|error| panic!("{} must be an artifact: {error}", path.display()));
    }

    let mut found: Vec<String> =
        ProjectPurgeManager::scan_projects(&[home.join("Projects")], None, |_, _, _| {})
            .into_iter()
            .map(|artifact| artifact.path)
            .collect();
    found.sort();
    let mut expected: Vec<String> = generated
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    expected.sort();
    assert_eq!(found, expected);
}

// ──────────────────────────────────────────────
// Protected locations, letter case and packages
// ──────────────────────────────────────────────

#[test]
fn protected_locations_are_refused_in_any_letter_case() {
    const TEST_NAME: &str = "protected_locations_are_refused_in_any_letter_case";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    write(
        &home.join("Library/Keychains/login.keychain-db"),
        b"keychain",
    );
    write(&home.join(".ssh/id_ed25519"), b"key");
    write(&home.join("Documents/report.txt"), b"doc");
    // The fixture lives on the Mac's case-insensitive APFS volume, so a differently cased spelling
    // names the same file. Without that, the refusals below would prove nothing.
    assert!(
        home.join("LIBRARY/keychains/LOGIN.keychain-db").exists(),
        "the fixture volume must be case-insensitive"
    );

    for (path, expected) in [
        (home.join("library/Keychains/login.keychain-db"), "library"),
        (home.join(".SSH/id_ed25519"), "protected"),
        (home.join("DOCUMENTS"), "anchor"),
    ] {
        let error = PathSafety::validate_analyzer_candidate(&path)
            .expect_err("a differently cased protected path must be refused");
        let matched = matches!(
            (&error, expected),
            (PathSafetyError::ProtectedLibraryContent(_), "library")
                | (PathSafetyError::ProtectedPath(_), "protected")
                | (PathSafetyError::ProtectedHomeAnchor(_), "anchor")
        );
        assert!(matched, "{}: unexpected {error:?}", path.display());
    }
}

#[test]
fn credentials_history_wallets_and_packages_are_refused_for_user_file_cleanup() {
    const TEST_NAME: &str =
        "credentials_history_wallets_and_packages_are_refused_for_user_file_cleanup";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let protected = [
        ".zsh_history",
        ".gitconfig",
        ".android/debug.keystore",
        ".cargo/credentials.toml",
        ".electrum/wallets/default_wallet",
        ".ollama/models/blob",
        ".local/share/app/state.db",
    ];
    for relative in protected {
        let path = home.join(relative);
        write(&path, b"sensitive");
        match PathSafety::validate_analyzer_candidate(&path) {
            Err(PathSafetyError::ProtectedPath(_)) => {}
            other => panic!("{relative} must be a protected path, got {other:?}"),
        }
    }

    let packages = [
        "VMs/Windows 11.pvm/disk.hdd",
        "VMs/Linux.utm/Data/disk.qcow2",
        "Documents/Vault.sparsebundle/bands/0",
        "Movies/Edit.fcpbundle/Media/clip.mov",
        "Pictures/Photo Booth Library/Pictures/shot.jpg",
    ];
    for relative in packages {
        let path = home.join(relative);
        write(&path, &[7u8; 4096]);
        match PathSafety::validate_analyzer_candidate(&path) {
            Err(PathSafetyError::ProtectedBundle(_)) => {}
            other => panic!("{relative} must be a protected package, got {other:?}"),
        }
    }

    // A file inside a package is never listed on its own by Large Files either.
    let large = LargeOldFileScanner::scan(
        &[
            home.join("VMs"),
            home.join("Documents"),
            home.join("Movies"),
        ],
        1024,
        None,
        None,
        |_, _| {},
    );
    assert!(large.is_empty(), "{large:?}");

    // Positive control: an ordinary document is still accepted.
    let ordinary = home.join("Documents/old-export.zip");
    write(&ordinary, b"zip");
    PathSafety::validate_analyzer_candidate(&ordinary).expect("ordinary file");
}

#[test]
fn an_unreadable_ancestor_is_not_treated_as_a_real_directory() {
    const TEST_NAME: &str = "an_unreadable_ancestor_is_not_treated_as_a_real_directory";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let locked = home.join("Documents/locked");
    write(&locked.join("inner/file.txt"), b"x");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock");

    let result = PathSafety::reject_symlink_ancestors(&locked.join("inner/file.txt"));

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock");
    match result {
        Err(PathSafetyError::TargetUnavailable(path)) => {
            assert_eq!(path, locked.join("inner"));
        }
        other => panic!("an ancestor that cannot be inspected must fail closed, got {other:?}"),
    }
}

// ──────────────────────────────────────────────
// Smart Downloads
// ──────────────────────────────────────────────

fn age_days(path: &Path, days: u64) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| {
            file.set_modified(
                std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86400),
            )
        })
        .expect("set modification time");
}

#[test]
fn downloads_never_offer_an_active_partial_download_or_a_copy_by_name_alone() {
    const TEST_NAME: &str =
        "downloads_never_offer_an_active_partial_download_or_a_copy_by_name_alone";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let downloads = home.join("Downloads");
    let active = downloads.join("movie.mkv.crdownload");
    write(&active, &[1u8; 4096]);
    let stale = downloads.join("old.zip.part");
    write(&stale, &[2u8; 4096]);
    age_days(&stale, 3);

    let invoice_copy = downloads.join("Invoice (2).pdf");
    write(&invoice_copy, b"invoice number two");
    write(&downloads.join("Invoice.pdf"), b"invoice number one");
    let lonely = downloads.join("Tax Return (2023).pdf");
    write(&lonely, b"the only tax return");
    let real_copy = downloads.join("Report (1).pdf");
    write(&real_copy, b"identical report");
    write(&downloads.join("Report.pdf"), b"identical report");

    let report = macmaid_core::smart_downloads::SmartDownloadsScanner::scan(0, None);
    let incomplete: Vec<&str> = report
        .incomplete
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(
        incomplete,
        vec!["old.zip.part"],
        "a fresh partial download may be in progress"
    );
    let copies: Vec<&str> = report
        .duplicates
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(
        copies,
        vec!["Report (1).pdf"],
        "only a name whose original sits beside it with identical content is a copy"
    );

    assert_eq!(
        macmaid_core::smart_downloads::original_name_for_copy("Report (12).pdf").as_deref(),
        Some("Report.pdf")
    );
    assert_eq!(
        macmaid_core::smart_downloads::original_name_for_copy("Notes kopya.txt").as_deref(),
        Some("Notes.txt")
    );
    assert_eq!(
        macmaid_core::smart_downloads::original_name_for_copy("Tax Return (2023a).pdf"),
        None
    );
}

// ──────────────────────────────────────────────
// Whitelist matching
// ──────────────────────────────────────────────

#[test]
fn whitelist_rules_protect_whatever_spelling_names_the_location() {
    const TEST_NAME: &str = "whitelist_rules_protect_whatever_spelling_names_the_location";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let config = macmaid_core::config::Config::default();
    config
        .add_rule("~/documents/client-secrets")
        .expect("lower-case rule");
    config
        .add_rule("/tmp/macmaid-build-cache")
        .expect("tmp alias rule");
    config.add_rule("~/Projects/*/*.KEY").expect("glob rule");

    for protected in [
        home.join("Documents/Client-Secrets/contract.pdf"),
        PathBuf::from("/private/tmp/macmaid-build-cache/objects"),
        PathBuf::from("/System/Volumes/Data/private/tmp/macmaid-build-cache"),
        home.join("Projects/api/server.key"),
    ] {
        assert!(
            config.is_protected(&protected).expect("rules readable"),
            "{} must be protected",
            protected.display()
        );
    }
    assert!(
        !config
            .is_protected(&home.join("Documents/other.pdf"))
            .expect("rules readable"),
        "an unrelated file stays unprotected"
    );

    for rule in ["Documents/relative", "notes.txt", "~/Projects/[unclosed"] {
        assert!(
            config.add_rule(rule).is_err(),
            "{rule} would never protect anything and must be refused"
        );
    }
}

// ──────────────────────────────────────────────
// Restore
// ──────────────────────────────────────────────

#[test]
fn restore_refuses_a_different_item_that_took_the_same_trash_name() {
    const TEST_NAME: &str = "restore_refuses_a_different_item_that_took_the_same_trash_name";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let original = home.join("Documents/plan.txt");
    write(&original, b"the reviewed plan");
    let trash_path = Cleaner::default()
        .move_analyzer_item_to_trash(&original, None)
        .expect("trash the reviewed file");

    // The Trash is emptied and an unrelated item later lands under the same name.
    fs::remove_file(&trash_path).expect("empty the Trash");
    write(&trash_path, b"someone else's file");

    let entry = macmaid_core::recovery::RecoveryCenter::list_restorable(10)
        .into_iter()
        .find(|entry| Path::new(&entry.trash_path) == trash_path)
        .expect("history entry");
    assert!(!entry.exists_in_trash, "the stranger must not be offered");

    let error = macmaid_core::recovery::RecoveryCenter::restore(&trash_path, &original)
        .expect_err("a different item must not be restored to the reviewed location");
    assert!(error.contains("no longer the one"), "{error}");
    assert!(!original.exists());
    assert!(trash_path.is_file());
}

#[test]
fn restore_runs_through_a_single_use_review() {
    const TEST_NAME: &str = "restore_runs_through_a_single_use_review";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let original = home.join("Documents/notes.md");
    write(&original, b"notes");
    let trash_path = Cleaner::default()
        .move_analyzer_item_to_trash(&original, None)
        .expect("trash");

    let service = OperationService::new();
    let staged = service
        .stage_restore(trash_path.clone(), original.clone())
        .expect("stage restore");
    assert_eq!(staged.scope(), "restore");
    assert_eq!(
        staged.plan().recovery_summary(),
        RecoverySummary::AllRecoverable
    );
    let replay = staged.clone();
    service.execute(staged, false).expect("restore");
    assert!(original.is_file());
    assert!(service.execute(replay, false).is_err(), "single use");

    // An occupied original location is refused before a review exists.
    let error = service
        .stage_restore(trash_path, original.clone())
        .expect_err("occupied destination");
    assert!(
        error.contains("already exists") || error.contains("unavailable"),
        "{error}"
    );
}

// ──────────────────────────────────────────────
// Pure guards: release URL and process protection
// ──────────────────────────────────────────────

#[test]
fn only_macmaid_release_pages_are_opened() {
    use macmaid_core::update::{is_trusted_release_url, trusted_release_url};
    for url in [
        "https://github.com/DevOpen-io/MacMaid/releases",
        "https://github.com/DevOpen-io/MacMaid/releases/tag/v0.20.0",
    ] {
        assert!(is_trusted_release_url(url), "{url}");
    }
    for url in [
        "file:///Applications/Calculator.app",
        "http://github.com/DevOpen-io/MacMaid/releases",
        "https://github.com/DevOpen-io/MacMaid/releasesX",
        "https://github.com/DevOpen-io/MacMaid/releases.evil.example",
        "https://github.com/DevOpen-io/MacMaid/releases/../../evil",
        "https://github.com/DevOpen-io/MacMaid/releases/tag/v1 --args",
        "x-apple.systempreferences:com.apple.preference",
    ] {
        assert!(!is_trusted_release_url(url), "{url} must not be opened");
    }
    assert_eq!(
        trusted_release_url(Some("file:///etc/passwd")),
        macmaid_core::update::MACMAID_RELEASES_URL
    );
}

#[test]
fn processes_are_protected_by_executable_name_and_system_location() {
    use macmaid_core::memory::is_protected_process;
    let names: std::collections::HashSet<&'static str> =
        ["NotificationCenter", "Finder"].into_iter().collect();
    // A kernel-shortened name still matches through the executable's own name.
    assert!(is_protected_process(
        &names,
        "NotificationCent",
        "/System/Library/CoreServices/NotificationCenter.app/Contents/MacOS/NotificationCenter"
    ));
    assert!(is_protected_process(
        &names,
        "Finde",
        "/Users/x/Applications/Finder"
    ));
    assert!(is_protected_process(
        &names,
        "helper",
        "/System/Applications/Mail.app/Contents/MacOS/Mail"
    ));
    assert!(!is_protected_process(
        &names,
        "Example",
        "/Applications/Example.app/Contents/MacOS/Example"
    ));
}

// ──────────────────────────────────────────────
// Execution boundaries reached without staging
// ──────────────────────────────────────────────

#[test]
fn the_cleaner_runs_no_command_but_brew_cleanup_whatever_route_reaches_it() {
    // `/usr/bin/true` is harmless, so even with the guard removed this test cannot change the
    // machine; it only proves the refusal happens before anything is started.
    let command = item(
        CleanupCategory::PackageManagers,
        None,
        RiskLevel::Safe,
        CleanupAction::command("/usr/bin/true", Vec::new()),
    );
    let error = Cleaner::default()
        .execute_item(&command, false)
        .expect_err("an arbitrary executable must never be run by the cleaner");
    assert!(error.contains("Unrecognized cleanup command"), "{error}");
}

#[test]
fn a_lower_case_rule_on_a_nested_file_blocks_removal_of_its_mixed_case_parent() {
    const TEST_NAME: &str =
        "a_lower_case_rule_on_a_nested_file_blocks_removal_of_its_mixed_case_parent";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let cache = home.join("Library/Caches/com.Example.Notes");
    let kept = cache.join("Keep/notes.txt");
    write(&kept, b"the only copy of my notes");
    write(&cache.join("blob.bin"), &[1u8; 4096]);
    macmaid_core::config::Config::default()
        .add_rule("~/library/caches/com.example.notes/keep/notes.txt")
        .expect("rule");
    // A rule deeper than a target protects the target itself, whatever case either is written in.
    assert!(macmaid_core::config::Config::default()
        .is_protected(&cache)
        .expect("rules readable"));

    let service = OperationService::new();
    let staged = service
        .stage_clean(vec![item(
            CleanupCategory::UserCaches,
            Some(cache.clone()),
            RiskLevel::Safe,
            CleanupAction::remove_path(),
        )])
        .expect("stage");
    let report = service.execute(staged, false).expect("execute report");
    assert_eq!(report.failed, 1, "{:?}", report.details);
    assert!(kept.is_file(), "the protected nested file must survive");
}

#[test]
fn a_refused_smart_clean_item_is_audited_as_a_failure() {
    const TEST_NAME: &str = "a_refused_smart_clean_item_is_audited_as_a_failure";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let cache = home.join("Library/Application Support/Google/Chrome/Default/Cache");
    write(&cache.join("data_0"), &[9u8; 8192]);

    let service = OperationService::new();
    let staged = service
        .stage_clean(vec![item(
            CleanupCategory::BrowserCaches,
            Some(cache.clone()),
            RiskLevel::Safe,
            CleanupAction::remove_children(),
        )])
        .expect("stage a browser cache the inventory reports");

    // The cache disappears from the inventory before execution, so the item is refused.
    fs::remove_dir_all(&cache).expect("remove cache");
    let report = service.execute(staged, false).expect("report");
    assert_eq!(report.failed, 1, "{:?}", report.details);

    let history = macmaid_core::reporting::AuditLogger::default().read_history(10);
    assert!(
        history
            .iter()
            .any(|record| record.status == "failed" && record.path.as_deref() == cache.to_str()),
        "the refused item must be audited: {history:?}"
    );
    assert!(
        history.iter().any(
            |record| record.event_type.as_deref() == Some("operation_summary")
                && record.failed == Some(1)
        ),
        "a run in which nothing executed still writes a summary: {history:?}"
    );
}

#[test]
fn a_whole_package_may_be_trashed_deliberately_but_never_its_contents_or_an_app() {
    const TEST_NAME: &str =
        "a_whole_package_may_be_trashed_deliberately_but_never_its_contents_or_an_app";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let vm = home.join("VMs/Old Ubuntu.utm");
    write(&vm.join("Data/disk.qcow2"), &[1u8; 4096]);
    PathSafety::validate_analyzer_candidate(&vm).expect("a whole VM can be selected");
    assert!(PathSafety::validate_analyzer_candidate(vm.join("Data/disk.qcow2")).is_err());

    let keynote = home.join("Downloads/Quarterly.key");
    write(&keynote, b"flat keynote export");
    PathSafety::validate_download_candidate(&keynote).expect("a downloaded document file");

    let app = home.join("Applications/Tool.app");
    write(&app.join("Contents/Info.plist"), b"plist");
    match PathSafety::validate_analyzer_candidate(&app) {
        Err(PathSafetyError::ProtectedBundle(_)) | Err(PathSafetyError::ProtectedHomeAnchor(_)) => {
        }
        other => panic!("an application bundle is never a target, got {other:?}"),
    }
}

#[test]
fn a_reviewed_path_replaced_after_review_is_not_deleted() {
    const TEST_NAME: &str = "a_reviewed_path_replaced_after_review_is_not_deleted";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let victim = home.join("Library/Caches/com.example.victim");
    write(&victim.join("reviewed.bin"), b"reviewed");
    let aside = home.join("Library/Caches/com.example.victim-aside");

    let service = OperationService::new();
    let staged = service
        .stage_clean(vec![item(
            CleanupCategory::UserCaches,
            Some(victim.clone()),
            RiskLevel::Safe,
            CleanupAction::remove_path(),
        )])
        .expect("stage the reviewed cache");

    // The reviewed path is moved aside and a different directory takes the same name.
    fs::rename(&victim, &aside).expect("move reviewed directory aside");
    write(&victim.join("unreviewed.bin"), b"must survive");

    let error = service
        .execute(staged, false)
        .expect_err("a replaced target must not be deleted");
    assert!(error.contains("changed after review"));
    assert!(
        victim.join("unreviewed.bin").is_file(),
        "the unreviewed replacement must survive"
    );
    assert!(
        aside.join("reviewed.bin").is_file(),
        "the reviewed object must still be at the path it was moved to"
    );
}

#[test]
fn a_reviewed_file_replaced_after_review_is_not_moved_to_trash() {
    const TEST_NAME: &str = "a_reviewed_file_replaced_after_review_is_not_moved_to_trash";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let victim = home.join("Documents/reviewed.txt");
    write(&victim, b"reviewed");
    let aside = home.join("Documents/reviewed-aside.txt");

    let service = OperationService::new();
    let staged = service
        .stage_trash(
            macmaid_core::operations::TrashSource::Analyzer,
            vec![victim.clone()],
        )
        .expect("stage the reviewed file");

    fs::rename(&victim, &aside).expect("move reviewed file aside");
    write(&victim, b"must survive");

    let error = service
        .execute(staged, true)
        .expect_err("a replaced file must not be moved to the Trash");
    assert!(error.contains("changed after review"));
    assert_eq!(fs::read(&victim).expect("replacement"), b"must survive");
    assert_eq!(fs::read(&aside).expect("reviewed file"), b"reviewed");
    assert!(
        !home.join(".Trash").join("reviewed.txt").exists(),
        "nothing may be moved into the Trash for a replaced target"
    );
}

#[test]
fn a_legacy_history_record_without_identity_is_not_restorable() {
    const TEST_NAME: &str = "a_legacy_history_record_without_identity_is_not_restorable";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    use macmaid_core::recovery::RecoveryCenter;
    use macmaid_core::reporting::OperationRecord;

    let home = prepared_home();
    let log_dir = home.join("Library/Logs/MacMaid");
    fs::create_dir_all(&log_dir).expect("log dir");
    fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o700)).expect("chmod");
    let trash = home.join(".Trash");
    let trashed = trash.join("legacy.txt");
    write(&trashed, b"a file that later took the Trash name");
    fs::create_dir_all(home.join("Documents")).expect("documents");
    let original = home.join("Documents/legacy.txt");

    let record = OperationRecord {
        timestamp: "2026-01-01T00:00:00Z".into(),
        operation_id: "legacy-operation".into(),
        event_type: Some("item".into()),
        category: Some("Analyzer".into()),
        label: Some("legacy.txt".into()),
        path: Some(original.to_string_lossy().to_string()),
        status: "success".into(),
        error: None,
        trash_path: Some(trashed.to_string_lossy().to_string()),
        trash_identity: None,
        processed_estimated_bytes: 1,
        estimated_reclaimed_bytes: 1,
        reclaim_status: None,
        details: None,
        freed: None,
        failed: None,
        skipped: None,
        scanned_estimated_bytes: None,
        trash_moved_estimated_bytes: None,
        observed_free_bytes_delta: None,
    };
    fs::write(
        log_dir.join("operations.jsonl"),
        format!("{}\n", serde_json::to_string(&record).expect("record json")),
    )
    .expect("history log");

    let restorable = RecoveryCenter::list_restorable(10);
    assert_eq!(restorable.len(), 1);
    assert!(
        !restorable[0].exists_in_trash,
        "a record without identity cannot prove the Trash object"
    );
    let error = RecoveryCenter::restore(&trashed, &original)
        .expect_err("a legacy record must not authorize a restore");
    assert!(error.contains("no longer the one"), "{error}");
    assert_eq!(
        fs::read(&trashed).expect("trashed file"),
        b"a file that later took the Trash name"
    );
    assert!(
        !original.exists(),
        "nothing may be restored for a legacy record"
    );
}

#[test]
fn a_cleaner_root_replaced_after_review_does_not_enumerate_the_replacement() {
    const TEST_NAME: &str =
        "a_cleaner_root_replaced_after_review_does_not_enumerate_the_replacement";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let root = home.join("Library/Caches/com.example.identity-root");
    write(&root.join("reviewed.bin"), b"reviewed");
    let aside = home.join("Library/Caches/com.example.identity-root-aside");
    let expected = TargetIdentity::of_path(&root).expect("reviewed identity");
    let cache_item = item(
        CleanupCategory::UserCaches,
        Some(root.clone()),
        RiskLevel::Safe,
        CleanupAction::remove_children(),
    );

    fs::rename(&root, &aside).expect("move reviewed root aside");
    write(&root.join("unreviewed.bin"), b"must survive");

    let mut identities = std::collections::HashMap::new();
    identities.insert(root.clone(), expected);
    let result = Cleaner::default()
        .execute_with_identities(&[cache_item], true, false, &identities, |_, _, _, _| {})
        .expect("the batch reports a per-item failure instead of a false success");
    assert_eq!(
        result.failed, 1,
        "the replaced root must be reported as failed"
    );
    assert!(
        result
            .details
            .iter()
            .any(|detail| detail.contains("changed before execution")),
        "{:?}",
        result.details
    );
    assert_eq!(
        fs::read(root.join("unreviewed.bin")).expect("replacement sentinel"),
        b"must survive",
        "the replacement directory's contents must not be enumerated or removed"
    );
    assert!(
        aside.join("reviewed.bin").is_file(),
        "the reviewed directory must remain where it was moved"
    );
}

#[test]
fn a_trash_move_is_refused_when_the_restore_intent_cannot_be_written() {
    const TEST_NAME: &str = "a_trash_move_is_refused_when_the_restore_intent_cannot_be_written";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let victim = home.join("Documents/intent-failure.txt");
    write(&victim, b"must not move");
    // A regular file where the log directory should be makes ensure_audit_safe fail closed.
    let blocker = home.join("not-a-directory");
    write(&blocker, b"blocker");
    let cleaner = Cleaner {
        logger: macmaid_core::reporting::AuditLogger {
            log_dir: blocker.join("MacMaid"),
            log_file: blocker.join("MacMaid/operations.jsonl"),
        },
        ..Cleaner::default()
    };

    let error = cleaner
        .move_analyzer_item_to_trash(&victim, None)
        .expect_err("a move without a durable intent must be refused");
    assert!(
        error.contains("restore intent") || error.contains("unavailable"),
        "{error}"
    );
    assert_eq!(fs::read(&victim).expect("victim"), b"must not move");
}

#[test]
fn a_pending_intent_after_an_interrupted_move_is_restorable_only_with_matching_identity() {
    const TEST_NAME: &str =
        "a_pending_intent_after_an_interrupted_move_is_restorable_only_with_matching_identity";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    use macmaid_core::recovery::RecoveryCenter;
    use macmaid_core::reporting::AuditLogger;

    let home = prepared_home();
    fs::create_dir_all(home.join(".Trash")).expect("trash");
    fs::create_dir_all(home.join("Documents")).expect("documents");
    let original = home.join("Documents/interrupted.txt");
    write(&original, b"interrupted move payload");
    let destination = home.join(".Trash/interrupted.txt");
    let cache_item = item(
        CleanupCategory::Trash,
        Some(original.clone()),
        RiskLevel::Aggressive,
        CleanupAction::move_to_trash(),
    );
    let logger = AuditLogger::default();
    logger
        .log_trash_intent(&cache_item, &destination)
        .expect("intent record");

    // Simulate the process dying after rename and before the success record.
    fs::rename(&original, &destination).expect("interrupted rename");
    let restorable = RecoveryCenter::list_restorable(10);
    assert_eq!(restorable.len(), 1, "the pending intent must be reconciled");
    assert!(restorable[0].exists_in_trash);
    let restored = RecoveryCenter::restore(&destination, &original).expect("verified restore");
    assert_eq!(restored, original);
    assert_eq!(
        fs::read(&original).expect("restored file"),
        b"interrupted move payload"
    );

    // A different object that later takes the Trash name is not the recorded one.
    fs::remove_file(&original).expect("remove restored original");
    write(&destination, b"a different object");
    let error = RecoveryCenter::restore(&destination, &original)
        .expect_err("a reused Trash name must not restore");
    assert!(error.contains("no longer the one"), "{error}");
}

#[test]
fn a_package_bundle_inside_a_cache_root_is_not_entered() {
    const TEST_NAME: &str = "a_package_bundle_inside_a_cache_root_is_not_entered";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let root = home.join("Library/Caches/com.example.bundle-root");
    write(&root.join("ordinary.bin"), b"removable");
    write(
        &root.join("Helper.app/Contents/payload.bin"),
        b"protected bundle",
    );

    let item = item(
        CleanupCategory::UserCaches,
        Some(root.clone()),
        RiskLevel::Safe,
        CleanupAction::remove_children(),
    );
    let error = Cleaner::default()
        .execute_item(&item, false)
        .expect_err("a protected bundle must stop the recursive cleanup");
    assert!(error.contains("could not be removed"), "{error}");
    assert!(
        root.join("Helper.app/Contents/payload.bin").is_file(),
        "a package inside the cache root must survive"
    );
}

#[test]
fn a_manual_cache_fallback_is_never_supported() {
    const TEST_NAME: &str = "a_manual_cache_fallback_is_never_supported";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    let home = prepared_home();
    let path = home.join("Library/Caches/com.example.manual");
    write(&path.join("data.bin"), b"must survive");
    let action = CleanupAction {
        kind: macmaid_core::models::ActionType::ManualCacheFallback,
        executable: None,
        arguments: Vec::new(),
        dry_run_arguments: None,
        fallback_manager: Some("brew".into()),
    };
    let manual = item(
        CleanupCategory::UserCaches,
        Some(path.clone()),
        RiskLevel::ManualOnly,
        action,
    );
    let error = Cleaner::default()
        .execute_item(&manual, true)
        .expect_err("the unreachable manual fallback must be refused");
    assert!(error.contains("not a supported operation"), "{error}");
    assert!(path.join("data.bin").is_file());
}

#[test]
fn a_successful_trash_move_leaves_both_the_intent_and_the_completion_record() {
    const TEST_NAME: &str =
        "a_successful_trash_move_leaves_both_the_intent_and_the_completion_record";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }
    use macmaid_core::reporting::AuditLogger;

    let home = prepared_home();
    fs::create_dir_all(home.join(".Trash")).expect("trash");
    fs::create_dir_all(home.join("Documents")).expect("documents");
    let victim = home.join("Documents/intent-success.txt");
    write(&victim, b"move me");

    let destination = Cleaner::default()
        .move_analyzer_item_to_trash(&victim, None)
        .expect("a reviewed Trash move");
    assert!(destination.is_file());
    let history = AuditLogger::default().read_history(20);
    assert!(
        history.iter().any(|record| {
            record.event_type.as_deref() == Some("trash-intent")
                && record.trash_path.as_deref() == destination.to_str()
                && record.trash_identity.is_some()
        }),
        "the recovery intent must be durable before the completed item record"
    );
    assert!(
        history.iter().any(|record| {
            record.event_type.as_deref() == Some("item")
                && record.status == "success"
                && record.trash_path.as_deref() == destination.to_str()
        }),
        "the completion record must name the same destination"
    );
}
