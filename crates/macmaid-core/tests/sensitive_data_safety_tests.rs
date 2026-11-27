//! Comprehensive negative and end-to-end safety tests for sensitive user data protection,
//! dangling-symlink fail-closed behavior, Project Purge false-positive refusal, Browser Privacy
//! boundaries, Duplicate/LargeFile/SmartDownload/Scanner/Process safety.
//!
//! All tests that read or write under `HOME` run inside `isolated_home::run_in_child`, so the
//! real user's home directory is never touched.

#[path = "support/isolated_home.rs"]
mod isolated_home;

use macmaid_core::browser_storage::BrowserStorageInspector;
use macmaid_core::cancellation::CancellationToken;
use macmaid_core::cleaner::Cleaner;
use macmaid_core::config::Config;
use macmaid_core::duplicates::DuplicateFinder;
use macmaid_core::large_files::LargeOldFileScanner;
use macmaid_core::memory::MemoryService;
use macmaid_core::models::{
    CleanupAction, CleanupCategory, CleanupItem, CleanupProfile, RiskLevel,
};
use macmaid_core::operations::OperationService;
use macmaid_core::purge::ProjectPurgeManager;
use macmaid_core::recovery::RecoveryCenter;
use macmaid_core::reporting::AuditLogger;
use macmaid_core::safety::PathSafety;
use macmaid_core::scan_utils::safe_user_scan_roots;
use macmaid_core::scanner::Scanner;
use macmaid_core::smart_downloads::SmartDownloadsScanner;
use macmaid_core::system::process_running;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn sensitive_credentials_and_bundles_are_rejected_across_all_validators() {
    const TEST_NAME: &str = "sensitive_credentials_and_bundles_are_rejected_across_all_validators";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let sensitive_relatives = [
        ".ssh/id_ed25519",
        ".gnupg/private-keys-v1.d/key",
        ".aws/credentials",
        ".kube/config",
        ".docker/config.json",
        ".azure/accessTokens.json",
        ".gcloud/credentials.db",
        ".terraform.d/credentials.tfrc.json",
        ".password-store/bank.gpg",
        ".local/share/keyrings/login.keyring",
        ".1password/agent.sock",
        ".bitwarden/data.json",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        ".vault-token",
        "Library/Keychains/login.keychain-db",
        "Library/Mail/V10/account",
        "Library/Safari/Bookmarks.plist",
        "Documents/Wallet.keychain-db",
        "Pictures/Photos Library.photoslibrary/originals/img.jpg",
        "Applications/Custom.app/Contents/Info.plist",
    ];

    for rel in sensitive_relatives {
        let path = home.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent");
        }
        fs::write(&path, b"sensitive-secret").expect("create sensitive fixture");

        assert!(
            PathSafety::validate_analyzer_candidate(&path).is_err(),
            "analyzer must reject sensitive path {rel}"
        );
        assert!(
            PathSafety::validate_user_file_candidate(&path).is_err(),
            "user_file must reject sensitive path {rel}"
        );
        assert!(
            PathSafety::default().validate_deletion_path(&path).is_err(),
            "deletion_path must reject sensitive path {rel}"
        );
    }

    // Bundles and keychains inside Downloads or Desktop must also be rejected as trash/download candidates.
    for rel in [
        "Downloads/Installer.app",
        "Downloads/MyAlbum.photoslibrary",
        "Desktop/Keys.keychain-db",
    ] {
        let path = home.join(rel);
        if rel.ends_with(".app") || rel.ends_with(".photoslibrary") {
            fs::create_dir_all(path.join("Contents")).expect("bundle dir");
        } else {
            fs::create_dir_all(path.parent().unwrap()).expect("desktop dir");
            fs::write(&path, b"keychain").expect("keychain file");
        }
        assert!(
            PathSafety::validate_trash_candidate(&path).is_err(),
            "trash candidate must reject bundle/keychain {rel}"
        );
        assert!(
            PathSafety::validate_download_candidate(&path).is_err(),
            "download candidate must reject bundle/keychain {rel}"
        );
    }

    // safe_user_scan_roots must reject subdirectories inside Library, .ssh, or .app bundles.
    for dir_rel in [
        "Library/Mail",
        ".ssh",
        ".kube",
        "Applications/Custom.app/Contents",
    ] {
        let dir = home.join(dir_rel);
        fs::create_dir_all(&dir).expect("create excluded dir");
        assert!(
            safe_user_scan_roots(&[dir]).is_empty(),
            "safe_user_scan_roots must reject {dir_rel}"
        );
    }
}

#[test]
fn dangling_symlinks_on_audit_trash_and_config_fail_closed() {
    const TEST_NAME: &str = "dangling_symlinks_on_audit_trash_and_config_fail_closed";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();

    // 1. Dangling symlink at audit log file fails closed before any deletion.
    let log_dir = home.join("Library/Logs/MacMaid");
    fs::create_dir_all(&log_dir).expect("log dir");
    let log_file = log_dir.join("operations.jsonl");
    symlink(home.join("nonexistent-target.jsonl"), &log_file).expect("dangling log symlink");
    let logger = AuditLogger::default();
    assert!(
        logger.ensure_audit_safe().is_err(),
        "dangling symlink at operations.jsonl must fail ensure_audit_safe"
    );

    let cache_dir = home.join("Library/Caches/com.example.safe");
    fs::create_dir_all(&cache_dir).expect("cache dir");
    let payload = cache_dir.join("cache.bin");
    fs::write(&payload, vec![1u8; 4096]).expect("cache payload");
    let item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "safe",
        Some(cache_dir.clone()),
        4096,
        RiskLevel::Safe,
        "cache",
        CleanupAction::remove_path(),
    );
    let err = Cleaner::default()
        .execute(&[item], true, false, |_, _, _, _| {})
        .expect_err("cleanup must abort when audit log is a dangling symlink");
    assert!(!err.is_empty());
    assert!(
        payload.exists(),
        "cache payload must survive when audit log safety check fails"
    );

    // 2. Dangling symlink at ~/.Trash fails closed.
    fs::remove_file(&log_file).expect("remove dangling log symlink");
    symlink(home.join("nonexistent-trash-dir"), home.join(".Trash")).expect("dangling trash link");
    let downloads = home.join("Downloads");
    fs::create_dir_all(&downloads).expect("downloads");
    let dl = downloads.join("sample.dmg");
    fs::write(&dl, b"dmg").expect("dl");
    let trash_err = Cleaner::default()
        .move_reviewed_item_to_trash(&dl, |p| PathSafety::validate_download_candidate(p), None)
        .expect_err("dangling symlink at ~/.Trash must fail closed");
    assert!(!trash_err.is_empty());
    assert!(
        dl.exists(),
        "source must survive when ~/.Trash is a dangling symlink"
    );

    // 3. Dangling symlink at ~/.config/macmaid fails closed.
    fs::create_dir_all(home.join(".config")).expect("config parent");
    symlink(
        home.join("nonexistent-config-dir"),
        home.join(".config/macmaid"),
    )
    .expect("dangling config dir symlink");
    let config = Config::default();
    assert!(
        config.ensure_config_dir().is_err(),
        "dangling symlink at ~/.config/macmaid must fail closed"
    );
}

#[test]
fn deletion_safety_rejects_allowed_root_removal_and_empty_profile_name() {
    const TEST_NAME: &str = "deletion_safety_rejects_allowed_root_removal_and_empty_profile_name";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    fs::create_dir_all(home.join("Library/Logs")).expect("logs parent");
    let caches = home.join("Library/Caches");
    fs::create_dir_all(&caches).expect("caches");
    let keep = caches.join("keep.txt");
    fs::write(&keep, b"data").expect("keep");

    // Removing the entire ~/Library/Caches directory itself via RemovePath must be refused.
    let item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "Caches root",
        Some(caches.clone()),
        4,
        RiskLevel::Safe,
        "root",
        CleanupAction::remove_path(),
    );
    let result = Cleaner::default()
        .execute(&[item], true, false, |_, _, _, _| {})
        .expect("returns report");
    assert_eq!(result.failed, 1);
    assert!(
        caches.is_dir(),
        "allowed root directory itself must survive"
    );
    assert!(keep.is_file());

    // Chromium profile validation must reject trailing-space "Profile " with no digits.
    let safety = PathSafety::default();
    assert!(
        safety
            .validate_deletion_path(
                home.join("Library/Application Support/Google/Chrome/Profile /Cache"),
            )
            .is_err(),
        "empty profile suffix must be rejected"
    );
    assert!(
        safety
            .validate_deletion_path(
                home.join("Library/Application Support/Google/Chrome/Profile 2/Cache"),
            )
            .is_ok(),
        "valid numbered profile cache must be accepted"
    );

    // Unset HOME yields no cleanup roots rather than /Users/unknown.
    let prev_home = std::env::var_os("HOME");
    std::env::remove_var("HOME");
    let empty_safety = PathSafety::default();
    assert!(empty_safety.allowed_roots.is_empty());
    if let Some(h) = prev_home {
        std::env::set_var("HOME", h);
    }
}

#[test]
fn move_reviewed_item_to_trash_checks_nested_whitelist_and_audits_real_size() {
    const TEST_NAME: &str =
        "move_reviewed_item_to_trash_checks_nested_whitelist_and_audits_real_size";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    fs::create_dir_all(home.join("Library/Logs")).expect("logs");
    let config = Config::default();
    config
        .add_rule(&format!("{}/Projects/*/secret.key", home.display()))
        .expect("add whitelist rule");

    let project_dir = home.join("Projects/demo");
    fs::create_dir_all(project_dir.join("nested")).expect("project dir");
    let secret = project_dir.join("secret.key");
    fs::write(&secret, b"top-secret").expect("secret");

    let err = Cleaner::default()
        .move_analyzer_item_to_trash(&project_dir, None)
        .expect_err("directory with whitelisted descendant must not move to Trash");
    assert!(err.contains("protected"), "unexpected error: {err}");
    assert!(secret.exists());

    // Now test moving a normal file with estimated_bytes: None records real bytes in audit log.
    let doc = home.join("Documents/archive.bin");
    fs::create_dir_all(doc.parent().unwrap()).expect("docs");
    fs::write(&doc, vec![0xAAu8; 8192]).expect("write archive");
    let trash_dest = Cleaner::default()
        .move_analyzer_item_to_trash(&doc, None)
        .expect("normal file moves to Trash");
    assert!(!doc.exists());
    assert!(trash_dest.exists());

    let records = AuditLogger::default().read_history(5);
    let record = records.first().expect("audit record");
    assert!(
        record.processed_estimated_bytes >= 8192,
        "audit record must capture real size before move, got {}",
        record.processed_estimated_bytes
    );
}

#[test]
fn browser_privacy_protects_persistent_data_and_only_cleans_disposable_caches() {
    const TEST_NAME: &str =
        "browser_privacy_protects_persistent_data_and_only_cleans_disposable_caches";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    fs::create_dir_all(home.join("Library/Logs")).expect("logs");

    // Populate Chromium (unlikely to be running on CI/host) + Firefox profiles.
    let chrome_profile = home.join("Library/Application Support/Chromium/Default");
    let cache_dir = chrome_profile.join("Cache");
    fs::create_dir_all(&cache_dir).expect("cache");
    fs::write(cache_dir.join("entry.bin"), vec![1u8; 4096]).expect("cache entry");

    let cookies = chrome_profile.join("Cookies");
    let login_data = chrome_profile.join("Login Data");
    let history = chrome_profile.join("History");
    let local_storage = chrome_profile.join("Local Storage");
    fs::create_dir_all(&local_storage).expect("local storage");
    fs::write(&cookies, b"session-cookie-secret").expect("cookies");
    fs::write(&login_data, b"encrypted-passwords").expect("login data");
    fs::write(&history, b"browsing-history").expect("history");
    fs::write(local_storage.join("data.ldb"), b"site-state").expect("local storage file");

    let ff_cache = home.join("Library/Caches/Firefox/Profiles/test.default/cache2");
    let ff_support = home.join("Library/Application Support/Firefox/Profiles/test.default");
    fs::create_dir_all(&ff_cache).expect("ff cache");
    fs::create_dir_all(&ff_support).expect("ff support");
    fs::write(ff_cache.join("cached.bin"), vec![2u8; 2048]).expect("ff cache file");
    fs::write(ff_support.join("cookies.sqlite"), b"ff-cookies").expect("ff cookies");
    fs::write(ff_support.join("key4.db"), b"ff-keys").expect("ff keys");

    let reports = BrowserStorageInspector::inspect();
    let chromium_report = reports
        .iter()
        .find(|r| r.browser == "Chromium")
        .expect("Chromium report");
    assert!(chromium_report.cache_bytes >= 4096);
    assert!(chromium_report.persistent_bytes > 0);
    assert!(
        !chromium_report
            .cache_paths
            .iter()
            .any(|p| p.path.contains("Cookies") || p.path.contains("Login Data")),
        "persistent files must never appear in cache_paths"
    );

    let ff_report = reports
        .iter()
        .find(|r| r.browser == "Firefox")
        .expect("Firefox report");
    assert!(ff_report.persistent_bytes > 0);
    assert!(ff_report
        .persistent_paths
        .iter()
        .any(|p| p.ends_with("cookies.sqlite")));

    let service = OperationService::new();
    for forbidden in [&cookies, &login_data, &history, &local_storage] {
        assert!(
            BrowserStorageInspector::validate_cache_path(forbidden).is_err(),
            "validate_cache_path must reject {}",
            forbidden.display()
        );
        assert!(
            service
                .stage_browser_caches(vec![forbidden.clone()])
                .is_err(),
            "stage_browser_caches must reject {}",
            forbidden.display()
        );
    }

    if !chromium_report.is_running {
        let staged = service
            .stage_browser_caches(vec![cache_dir.clone()])
            .expect("stage Chromium cache");
        let report = service
            .execute(staged, false)
            .expect("clean Chromium cache");
        assert_eq!(report.failed, 0);
        assert!(cache_dir.is_dir(), "parent Cache dir remains");
        assert!(
            fs::read_dir(&cache_dir).unwrap().next().is_none(),
            "Cache dir contents are cleaned"
        );
    }

    // All persistent browser data must remain byte-for-byte untouched.
    assert_eq!(fs::read(&cookies).unwrap(), b"session-cookie-secret");
    assert_eq!(fs::read(&login_data).unwrap(), b"encrypted-passwords");
    assert_eq!(fs::read(&history).unwrap(), b"browsing-history");
    assert_eq!(
        fs::read(local_storage.join("data.ldb")).unwrap(),
        b"site-state"
    );
    assert_eq!(
        fs::read(ff_support.join("cookies.sqlite")).unwrap(),
        b"ff-cookies"
    );
    assert_eq!(fs::read(ff_support.join("key4.db")).unwrap(), b"ff-keys");
}

#[test]
fn project_purge_rejects_false_positives_and_restores_valid_artifacts() {
    const TEST_NAME: &str = "project_purge_rejects_false_positives_and_restores_valid_artifacts";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    fs::create_dir_all(home.join("Library/Logs")).expect("logs");

    // 1. Even if a marker sits in $HOME itself, ~/Documents/build must NEVER be treated as a project artifact.
    fs::write(home.join("package.json"), b"{}").expect("home package.json");
    let docs_build = home.join("Documents/build");
    fs::create_dir_all(&docs_build).expect("docs build");
    fs::write(docs_build.join("important.docx"), b"work").expect("important doc");

    // 2. A git repo with a docs/build folder (and NO compatible build marker in docs/) must NOT be flagged.
    let git_repo = home.join("Projects/my-book");
    fs::create_dir_all(git_repo.join(".git")).expect(".git");
    let repo_docs_build = git_repo.join("docs/build");
    fs::create_dir_all(&repo_docs_build).expect("docs/build");
    fs::write(repo_docs_build.join("chapter1.md"), b"source").expect("chapter");

    // 3. A sensitive dotdir ~/.ssh/repo/target with Cargo.toml must be rejected.
    let ssh_proj = home.join(".ssh/repo");
    fs::create_dir_all(ssh_proj.join("target")).expect("ssh target");
    fs::write(ssh_proj.join("Cargo.toml"), b"[package]\n").expect("cargo toml");
    fs::write(ssh_proj.join("target/bin"), b"x").expect("bin");
    assert!(ProjectPurgeManager::validate_project_artifact(&ssh_proj.join("target")).is_err());

    // 4. A real Cargo project with Cargo.toml + target + src/main.rs IS discovered and safely purged.
    let rust_proj = home.join("Projects/real-app");
    fs::create_dir_all(rust_proj.join("src")).expect("src");
    fs::write(rust_proj.join("src/main.rs"), b"fn main() {}").expect("main.rs");
    fs::write(
        rust_proj.join("Cargo.toml"),
        b"[package]\nname=\"real-app\"\n",
    )
    .expect("Cargo.toml");
    let rust_target = rust_proj.join("target");
    fs::create_dir_all(&rust_target).expect("target");
    fs::write(rust_target.join("debug.bin"), vec![9u8; 4096]).expect("debug bin");

    let discovered =
        ProjectPurgeManager::scan_projects(std::slice::from_ref(&home), None, |_, _, _| {});
    let found_paths: Vec<&str> = discovered.iter().map(|a| a.path.as_str()).collect();
    assert_eq!(
        found_paths,
        vec![rust_target.to_string_lossy().as_ref()],
        "only the genuine Cargo target should be discovered, got {found_paths:?}"
    );

    let service = OperationService::new();
    let staged = service.stage_purge(discovered).expect("stage purge");
    let report = service.execute(staged, false).expect("execute purge");
    assert_eq!(report.failed, 0);
    assert!(!rust_target.exists(), "target moved to Trash");
    assert!(
        rust_proj.join("src/main.rs").is_file(),
        "project source code must remain intact"
    );

    // Verify Trash recovery restores target completely.
    let restorable = RecoveryCenter::list_restorable(10);
    let entry = restorable
        .iter()
        .find(|item| Path::new(&item.original_path) == rust_target)
        .expect("restorable purge entry");
    RecoveryCenter::restore(Path::new(&entry.trash_path), &rust_target).expect("restore target");
    assert!(rust_target.join("debug.bin").is_file());
}

#[test]
fn duplicates_large_files_and_downloads_enforce_safety_rules() {
    const TEST_NAME: &str = "duplicates_large_files_and_downloads_enforce_safety_rules";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    fs::create_dir_all(home.join("Library/Logs")).expect("logs");
    let docs = home.join("Documents");
    let downloads = home.join("Downloads");
    fs::create_dir_all(&docs).expect("docs");
    fs::create_dir_all(&downloads).expect("downloads");

    // Zero-byte files must never be reported as duplicates even when min_size == 0.
    fs::write(docs.join("__init__.py"), b"").expect("empty 1");
    fs::write(downloads.join("__init__.py"), b"").expect("empty 2");

    // Hardlinks to the same inode must not be reported as duplicates.
    let hl_a = docs.join("hardlink_a.bin");
    let hl_b = docs.join("hardlink_b.bin");
    fs::write(&hl_a, vec![0x55u8; 4096]).expect("hl_a");
    fs::hard_link(&hl_a, &hl_b).expect("hl_b");

    // Real duplicate pair (5 KB, identical) vs prefix-only collision (same first 4KB, different tail).
    let mut payload_a = vec![0x11u8; 5000];
    let payload_b = payload_a.clone();
    let mut payload_c = payload_a.clone();
    payload_c[4500] = 0x99;
    let dup1 = docs.join("copy1.dat");
    let dup2 = downloads.join("copy2.dat");
    let near = docs.join("near.dat");
    fs::write(&dup1, &payload_a).expect("dup1");
    fs::write(&dup2, &payload_b).expect("dup2");
    fs::write(&near, &payload_c).expect("near");
    payload_a.clear();

    // Whitelisted duplicate pair & large file & download must be skipped.
    let protected_dir = docs.join("Protected");
    fs::create_dir_all(&protected_dir).expect("protected dir");
    let prot1 = protected_dir.join("p1.dat");
    let prot2 = protected_dir.join("p2.dat");
    fs::write(&prot1, vec![0x77u8; 8192]).expect("prot1");
    fs::write(&prot2, vec![0x77u8; 8192]).expect("prot2");
    let wl_dl = downloads.join("protected.dmg");
    fs::write(&wl_dl, vec![0x33u8; 4096]).expect("wl_dl");

    let config = Config::default();
    config
        .add_rule(&format!("{}/*", protected_dir.display()))
        .expect("add protected dir rule");
    config
        .add_rule(&wl_dl.to_string_lossy())
        .expect("add protected dl rule");

    let groups =
        DuplicateFinder::find_duplicates(&[docs.clone(), downloads.clone()], 0, None, |_, _, _| {});
    assert_eq!(
        groups.len(),
        1,
        "only the unprotected real pair matches: {groups:?}"
    );
    assert_eq!(groups[0].files.len(), 2);
    assert!(!groups[0]
        .files
        .contains(&near.to_string_lossy().to_string()));

    // Execution-time surviving-copy check: if copy1 disappears after staging, trashing copy2 fails closed.
    let service = OperationService::new();
    let staged = service
        .stage_duplicate_trash(&groups, vec![dup2.clone()])
        .expect("stage copy2");
    fs::remove_file(&dup1).expect("simulate copy1 disappearing before execute");
    // The opt-in is given, so the refusal below can only come from the surviving-copy check.
    let err = service
        .execute(staged, true)
        .expect_err("must refuse when no surviving copy remains at execution");
    assert!(err.contains("surviving copy"), "unexpected error: {err}");
    assert!(dup2.is_file(), "copy2 must be preserved when refused");

    // Large files must omit whitelisted files.
    let large = LargeOldFileScanner::scan(&[docs], 4096, None, None, |_, _| {});
    assert!(!large.iter().any(|f| f.path.contains("Protected")));

    // Smart Downloads must omit whitelisted files and symlinks.
    let normal_incomplete = downloads.join("pending.crdownload");
    fs::write(&normal_incomplete, b"part").expect("crdownload");
    // A partial download is only offered once it is old enough not to be in progress.
    fs::File::options()
        .write(true)
        .open(&normal_incomplete)
        .and_then(|file| {
            file.set_modified(
                std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86400),
            )
        })
        .expect("age the partial download");
    let sym_incomplete = downloads.join("link.crdownload");
    symlink(&normal_incomplete, &sym_incomplete).expect("symlink");
    let dl_report = SmartDownloadsScanner::scan(0, None);
    assert!(!dl_report
        .installers
        .iter()
        .any(|i| i.path == wl_dl.to_string_lossy()));
    assert_eq!(dl_report.incomplete.len(), 1);
    assert_eq!(dl_report.incomplete[0].name, "pending.crdownload");

    // Cancelled duplicate scan returns empty.
    let token = CancellationToken::new();
    token.cancel();
    assert!(
        DuplicateFinder::find_duplicates(&[downloads], 1, Some(&token), |_, _, _| {}).is_empty()
    );
}

#[test]
fn scanner_and_dry_run_protect_apple_and_whitelisted_caches() {
    const TEST_NAME: &str = "scanner_and_dry_run_protect_apple_and_whitelisted_caches";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();
    let caches = home.join("Library/Caches");
    fs::create_dir_all(&caches).expect("caches");
    let apple_cache = caches.join("com.apple.nsurlsessiond");
    let passkit_cache = caches.join("PassKit");
    let third_party = caches.join("com.example.tool");
    let whitelisted = caches.join("com.example.keep");
    for dir in [&apple_cache, &passkit_cache, &third_party, &whitelisted] {
        fs::create_dir_all(dir).expect("cache subdir");
        fs::write(dir.join("blob.bin"), vec![4u8; 4096]).expect("blob");
    }

    let macmaid_logs = home.join("Library/Logs/MacMaid");
    fs::create_dir_all(&macmaid_logs).expect("macmaid logs");
    fs::write(macmaid_logs.join("operations.jsonl"), vec![0u8; 600 * 1024]).expect("big log");

    Config::default()
        .add_rule(&whitelisted.to_string_lossy())
        .expect("whitelist");

    let scanner = Scanner::default();
    let result = scanner.scan(CleanupProfile::Safe, false, false, None, |_, _, _| {});
    assert!(result.is_complete(), "scan issues: {:?}", result.issues);
    assert!(result
        .items
        .iter()
        .any(|i| i.path.as_ref() == Some(&third_party)));
    assert!(!result
        .items
        .iter()
        .any(|i| i.path.as_ref() == Some(&apple_cache)));
    assert!(!result
        .items
        .iter()
        .any(|i| i.path.as_ref() == Some(&passkit_cache)));
    assert!(!result
        .items
        .iter()
        .any(|i| i.path.as_ref() == Some(&whitelisted)));
    assert!(!result
        .items
        .iter()
        .any(|i| i.path.as_ref() == Some(&macmaid_logs)));

    // Dry run must mutate nothing.
    let dry = Cleaner::default()
        .execute(&result.items, false, false, |_, _, _, _| {})
        .expect("dry run");
    assert_eq!(dry.skipped, result.items.len());
    assert!(third_party.join("blob.bin").is_file());

    // Cancelled scan must not report complete.
    let token = CancellationToken::new();
    token.cancel();
    let cancelled = scanner.scan(
        CleanupProfile::Safe,
        false,
        false,
        Some(&token),
        |_, _, _| {},
    );
    assert!(!cancelled.is_complete());
    assert_eq!(cancelled.status, "cancelled");
}

#[test]
fn memory_safety_protects_critical_daemons_and_detects_pid_reuse() {
    let memory = MemoryService::new();
    let processes = memory.snapshot();
    for protected_name in ["cfprefsd", "bird", "launchd"] {
        if let Some(proc_info) = processes.iter().find(|p| p.name == protected_name) {
            assert!(
                proc_info.is_protected,
                "{protected_name} must be marked protected"
            );
            assert!(OperationService::new()
                .stage_process(proc_info.clone(), true)
                .is_err());
        }
    }

    // Spawn a disposable child and simulate PID reuse via mismatched start_time.
    let mut child = Command::new("/bin/sleep")
        .arg("30")
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn sleep");
    let pid = child.id();

    let err = memory
        .terminate_process_checked(pid, Some(1), None, true)
        .expect_err("mismatched start_time must block SIGKILL on PID reuse");
    assert!(err.contains("recycled"), "unexpected error: {err}");
    assert!(
        child.try_wait().expect("poll child").is_none(),
        "rejected SIGKILL must leave child running"
    );

    // Unrelated command names must not false-match `process_running`.
    assert!(!process_running("macmaid_nonexistent_browser_xyz"));

    let _ = child.kill();
    let _ = child.wait();
}
