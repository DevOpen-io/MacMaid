//! Path-safety and filesystem-mutation regressions.
//!
//! The Trash candidate case creates a fixture below `HOME`, so it re-executes itself in a child
//! process with a disposable `HOME`. The parent process never changes its environment, which keeps
//! the inherited home untouched and avoids races with the other tests in this binary. Every fixture
//! is allocated through the same checked temp base, so no case creates state below the inherited
//! home even when the inherited `TMPDIR` resolves inside it.

#[path = "support/isolated_home.rs"]
mod isolated_home;

use macmaid_core::config::Config;
use macmaid_core::fs_ops::{move_to_trash_exclusive, remove_validated_path};
use macmaid_core::memory::MemoryService;
use macmaid_core::safety::{manual_cache_allowed, PathSafety, PathSafetyError};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

#[test]
fn test_hard_blocked_roots() {
    let safety = PathSafety::default();
    for blocked in &[
        "/",
        "/System",
        "/bin",
        "/sbin",
        "/usr",
        "/etc",
        "/var",
        "/private",
        "/Library",
        "/Applications",
        "/Users",
    ] {
        // The hard block itself must refuse these roots, not the later allowlist check.
        match safety.validate_deletion_path(blocked) {
            Err(PathSafetyError::ProtectedPath(path)) => assert_eq!(path, PathBuf::from(blocked)),
            other => panic!("Expected {blocked} to be hard-blocked, got {other:?}"),
        }
    }
}

#[test]
fn test_path_traversal_rejection() {
    let safety = PathSafety::default();
    let res = safety.validate_deletion_path("/Users/test/Library/Caches/../../etc/passwd");
    assert!(res.is_err());
    match res {
        Err(PathSafetyError::EmptyOrSuspicious(msg)) => {
            assert!(msg.contains("parent traversal"));
        }
        other => panic!("Expected EmptyOrSuspicious, got {:?}", other),
    }
}

#[test]
fn test_symlink_ancestor_rejection() {
    let temp = isolated_home::tempdir_outside_inherited_home("macmaid-safety-");
    let canonical = temp.path().canonicalize().unwrap();
    let real_dir = canonical.join("real_target");
    fs::create_dir_all(&real_dir).unwrap();

    let symlink_dir = canonical.join("symlink_ancestor");
    std::os::unix::fs::symlink(&real_dir, &symlink_dir).unwrap();

    let nested_file = symlink_dir.join("payload.txt");
    File::create(&nested_file).unwrap();

    let res = PathSafety::reject_symlink_ancestors(&nested_file);
    assert!(res.is_err(), "Expected symlink ancestor to be rejected");
}

#[test]
fn test_whitelist_protection() {
    let temp = isolated_home::tempdir_outside_inherited_home("macmaid-safety-");
    let canonical = temp.path().canonicalize().unwrap();
    let config_dir = canonical.join(".config/macmaid");
    fs::create_dir_all(&config_dir).unwrap();

    let whitelist_file = config_dir.join("whitelist");
    let mut f = File::create(&whitelist_file).unwrap();
    writeln!(f, "/Users/test/ProtectedDir").unwrap();
    writeln!(f, "*.secret").unwrap();

    let config = Config {
        config_dir: config_dir.clone(),
        whitelist_path: whitelist_file,
        settings_path: config_dir.join("settings.json"),
    };

    assert!(config
        .is_protected(&PathBuf::from("/Users/test/ProtectedDir/data.txt"))
        .unwrap());
    assert!(config
        .is_protected(&PathBuf::from("/any/path/file.secret"))
        .unwrap());
    assert!(!config
        .is_protected(&PathBuf::from("/Users/test/OtherDir/normal.txt"))
        .unwrap());
}

#[test]
fn unreadable_policy_fails_closed_instead_of_becoming_empty() {
    let temp = isolated_home::tempdir_outside_inherited_home("macmaid-policy-");
    let canonical = temp.path().canonicalize().unwrap();
    let config_dir = canonical.join(".config/macmaid");
    fs::create_dir_all(&config_dir).unwrap();

    // A dangling symlink is a policy file that cannot be read. Treating it as "no rules" would
    // let every path look unprotected, so the policy lookup must report the failure instead.
    let whitelist_file = config_dir.join("whitelist");
    std::os::unix::fs::symlink(canonical.join("missing-whitelist"), &whitelist_file).unwrap();

    let config = Config {
        config_dir: config_dir.clone(),
        whitelist_path: whitelist_file.clone(),
        settings_path: config_dir.join("settings.json"),
    };

    match config.patterns(true) {
        Err(PathSafetyError::SymlinkedAncestor(rejected)) => {
            assert_eq!(rejected, whitelist_file)
        }
        other => panic!("expected an unreadable policy to fail closed, got {other:?}"),
    }
    assert!(
        config.is_protected(&canonical.join("cache/item")).is_err(),
        "a protection lookup must not succeed while the policy cannot be read"
    );
}

#[test]
fn missing_policy_with_symlinked_ancestor_fails_closed() {
    let temp = isolated_home::tempdir_outside_inherited_home("macmaid-policy-ancestor-");
    let canonical = temp.path().canonicalize().unwrap();

    // The policy file is absent below a symlinked parent. Accepting that absence would report an
    // empty policy even though the real policy location is hidden behind the symlink.
    let real_config = canonical.join("real-config");
    fs::create_dir_all(&real_config).unwrap();
    let linked_config = canonical.join("linked-config");
    std::os::unix::fs::symlink(&real_config, &linked_config).unwrap();

    let config = Config {
        config_dir: linked_config.clone(),
        whitelist_path: linked_config.join("whitelist"),
        settings_path: linked_config.join("settings.json"),
    };

    match config.patterns(true) {
        Err(PathSafetyError::SymlinkedAncestor(rejected)) => assert_eq!(rejected, linked_config),
        other => panic!(
            "expected a missing policy below a symlinked ancestor to fail closed, got {other:?}"
        ),
    }
    assert!(
        config
            .is_protected(&canonical.join("cache/item"))
            .is_err(),
        "a protection lookup must not report a missing policy as empty through a symlinked ancestor"
    );

    // A policy file that is genuinely absent below real directories still means "no rules".
    let missing_config = canonical.join("missing-config");
    let missing = Config {
        config_dir: missing_config.clone(),
        whitelist_path: missing_config.join("whitelist"),
        settings_path: missing_config.join("settings.json"),
    };
    assert!(
        missing
            .patterns(true)
            .expect("a genuinely missing policy is valid")
            .is_empty(),
        "a missing policy below real directories must stay valid"
    );
    assert!(
        !missing
            .is_protected(&canonical.join("cache/item"))
            .expect("a genuinely missing policy must not fail the lookup"),
        "a genuinely missing policy must not protect the fixture path"
    );
}

#[test]
fn test_analyzer_candidate_validation() {
    let home = match std::env::var_os("HOME") {
        Some(h) => PathBuf::from(h),
        None => return,
    };

    // Home root itself is rejected
    assert!(PathSafety::validate_analyzer_candidate(&home).is_err());

    // Protected home anchors are rejected
    assert!(PathSafety::validate_analyzer_candidate(home.join("Library")).is_err());
    assert!(PathSafety::validate_analyzer_candidate(home.join("Applications")).is_err());
    assert!(PathSafety::validate_analyzer_candidate(home.join("Desktop")).is_err());
    assert!(PathSafety::validate_analyzer_candidate(home.join("Downloads")).is_err());

    // Inside Library is rejected
    assert!(PathSafety::validate_analyzer_candidate(home.join("Library/Caches")).is_err());

    // App bundle is rejected
    assert!(PathSafety::validate_analyzer_candidate(home.join("Documents/Test.app")).is_err());

    // Credentials and MacMaid state are never analyzer trash targets.
    for protected in [".ssh", ".gnupg", ".aws", ".config", ".Trash"] {
        assert!(
            PathSafety::validate_analyzer_candidate(home.join(protected)).is_err(),
            "{protected} must be protected"
        );
    }
}

#[test]
fn browser_cache_descendants_are_valid_cleanup_targets() {
    let home = std::env::var_os("HOME").map(PathBuf::from).expect("HOME");
    let child =
        home.join("Library/Application Support/Google/Chrome/Default/Cache/Cache_Data/entry.bin");
    assert!(
        PathSafety::default().validate_deletion_path(&child).is_ok(),
        "recursive browser-cache cleanup must allow validated descendants"
    );
    let persistent = home.join("Library/Application Support/Google/Chrome/Default/Cookies");
    assert!(
        PathSafety::default()
            .validate_deletion_path(&persistent)
            .is_err(),
        "persistent browser data must stay outside cleanup roots"
    );
}

#[test]
fn test_trash_candidate_validation() {
    const TEST_NAME: &str = "test_trash_candidate_validation";
    if !isolated_home::run_in_child(TEST_NAME) {
        return;
    }

    let home = isolated_home::home();

    // Existing Downloads item accepted
    std::fs::create_dir_all(home.join("Downloads")).expect("create Downloads");
    let download = tempfile::Builder::new()
        .prefix(".macmaid-safety-")
        .suffix(".dmg")
        .tempfile_in(home.join("Downloads"))
        .expect("create download fixture");
    assert!(PathSafety::validate_trash_candidate(download.path()).is_ok());
    drop(download);

    // An existing Documents item is rejected by the Downloads/Desktop scope check, not by the
    // ownership lookup that would also fail for a missing file.
    let documents = home.join("Documents");
    std::fs::create_dir_all(&documents).expect("create Documents");
    let doc_item = documents.join("secret.pdf");
    std::fs::write(&doc_item, b"not a Trash candidate").expect("write Documents fixture");
    match PathSafety::validate_trash_candidate(&doc_item) {
        Err(PathSafetyError::OutsideTrashRoots(rejected)) => assert_eq!(rejected, doc_item),
        other => panic!("expected OutsideTrashRoots for an existing Documents file, got {other:?}"),
    }
}

#[test]
fn test_manual_cache_allowed_matrix() {
    let home = match std::env::var_os("HOME") {
        Some(h) => PathBuf::from(h),
        None => return,
    };

    assert!(manual_cache_allowed("npm", &home.join(".npm")));
    assert!(manual_cache_allowed(
        "pip",
        &home.join("Library/Caches/pip")
    ));
    assert!(manual_cache_allowed(
        "cargo-registry",
        &home.join(".cargo/registry/cache")
    ));
    assert!(!manual_cache_allowed(
        "npm",
        &home.join(".npm/malicious_arbitrary")
    ));
    assert!(!manual_cache_allowed(
        "unknown_mgr",
        &home.join("Library/Caches/something")
    ));
}

#[test]
fn test_descriptor_anchored_deletion() {
    let temp = isolated_home::tempdir_outside_inherited_home("macmaid-safety-");
    let canonical = temp.path().canonicalize().unwrap();
    let target_dir = canonical.join("safe_to_delete");
    fs::create_dir_all(&target_dir).unwrap();
    let child_file = target_dir.join("file.txt");
    fs::write(&child_file, b"sample content").unwrap();

    let res = remove_validated_path(&target_dir, || Ok(()));
    assert!(res.is_ok(), "Expected removal to succeed, got {:?}", res);
    assert!(!target_dir.exists(), "Target dir should have been deleted");
}

#[test]
fn test_trash_move_exclusive_no_overwrite() {
    let temp = isolated_home::tempdir_outside_inherited_home("macmaid-safety-");
    let canonical = temp.path().canonicalize().unwrap();
    let source = canonical.join("item.txt");
    fs::write(&source, b"original content").unwrap();

    let destination = canonical.join("existing_dest.txt");
    fs::write(&destination, b"already exists").unwrap();

    // RENAME_EXCL must refuse to overwrite existing destination!
    let res = move_to_trash_exclusive(&source, &destination, || Ok(()));
    assert!(
        res.is_err(),
        "Exclusive rename must fail if destination exists"
    );
    assert!(source.exists(), "Source must not be removed on failure");
    assert_eq!(fs::read(&destination).unwrap(), b"already exists");
}

#[test]
fn test_protected_process_termination_refusal() {
    let mem = MemoryService::default();
    // Refuse PID 1
    let res1 = mem.terminate_process_checked(1, None, None, false);
    assert!(res1.is_err());
}

#[test]
fn a_decomposed_name_is_still_protected_by_a_composed_whitelist_rule() {
    let temp = tempfile::tempdir().expect("tempdir");
    let temp = std::fs::canonicalize(temp.path()).expect("canonical tempdir");
    let config_dir = temp.join("config");
    std::fs::create_dir_all(&config_dir).expect("config dir");
    let whitelist = config_dir.join("whitelist");
    // The rule is written in composed form (é = U+00E9), like most user input.
    std::fs::write(&whitelist, "~/Belgeler/Caf\u{e9}/*.txt\n").expect("whitelist");
    let config = macmaid_core::config::Config {
        config_dir,
        whitelist_path: whitelist,
        settings_path: temp.join("settings.json"),
    };
    // APFS may report the same name decomposed (e + U+0301).
    let decomposed = PathBuf::from("/Users/tester/Belgeler/Cafe\u{301}/gizli.txt");
    let composed = PathBuf::from("/Users/tester/Belgeler/Caf\u{e9}/gizli.txt");

    std::fs::write(
        &config.whitelist_path,
        "/Users/tester/Belgeler/Caf\u{e9}/*.txt\n",
    )
    .expect("absolute whitelist");
    assert!(config.is_protected(&decomposed).expect("protection query"));
    assert!(config.is_protected(&composed).expect("protection query"));
    assert!(!config
        .is_protected(&PathBuf::from("/Users/tester/Belgeler/other/gizli.txt"))
        .expect("protection query"));
}
