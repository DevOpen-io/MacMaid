//! Progress-report regressions for the duplicate finder.
//!
//! A duplicate scan spends its slowest time hashing candidate files, after the walk has stopped
//! reporting. These tests pin what a callback sees during that pass, against a disposable fake
//! `HOME`, so no real user file is ever read.

#[path = "support/fake_home.rs"]
mod fake_home;

use fake_home::{lock as home_lock, with_fake_home, HomeOverride};
use macmaid_core::duplicates::{DuplicateFinder, DuplicateGroup, DuplicatePhase};
use std::fs;
use std::path::Path;

/// Two identical files and one different file of the same size, all larger than the minimum.
fn create_candidates(home: &Path) -> Vec<String> {
    let folder = home.join("Project/copies");
    fs::create_dir_all(&folder).expect("create candidate folder");
    let payload = vec![9u8; 64 * 1024];
    let mut paths = Vec::new();
    for name in ["first.bin", "second.bin"] {
        let path = folder.join(name);
        fs::write(&path, &payload).expect("write duplicate candidate");
        paths.push(path.to_string_lossy().to_string());
    }
    let distinct = folder.join("different.bin");
    let mut other = payload.clone();
    other[0] = 1;
    fs::write(&distinct, other).expect("write different candidate");
    paths.push(distinct.to_string_lossy().to_string());
    paths
}

fn scan(
    roots: &[std::path::PathBuf],
    events: &mut Vec<(DuplicatePhase, usize, String)>,
) -> Vec<DuplicateGroup> {
    DuplicateFinder::find_duplicates(roots, 1024, None, |processed, path, phase| {
        events.push((phase, processed, path.to_string()));
    })
}

#[test]
fn hashing_names_the_file_it_is_reading_before_and_while_it_hashes() {
    with_fake_home(|home| {
        let candidates = create_candidates(home);
        let mut events = Vec::new();
        let groups = scan(&[home.to_path_buf()], &mut events);

        assert_eq!(
            groups.len(),
            1,
            "the identical pair must still be the only reported group: {groups:?}"
        );
        assert_eq!(groups[0].files.len(), 2, "detection must keep both copies");

        let hashing: Vec<&(DuplicatePhase, usize, String)> = events
            .iter()
            .filter(|(phase, _, _)| *phase == DuplicatePhase::Hashing)
            .collect();
        assert_eq!(
            hashing.len(),
            2,
            "only the pair whose 4 KiB prefix matched is hashed, and both are named first: {events:?}"
        );
        for (_, _, path) in &hashing {
            assert!(
                candidates.contains(path),
                "a hashing report must name a real candidate, got {path}"
            );
        }
        let hashed: Vec<usize> = hashing.iter().map(|(_, processed, _)| *processed).collect();
        assert_eq!(
            hashed,
            vec![0, 1],
            "the hashing count must report finished hashes, in order"
        );
    });
}

#[test]
fn a_small_scan_reports_hashing_even_without_a_walk_sample() {
    with_fake_home(|home| {
        create_candidates(home);
        let mut events = Vec::new();
        let _ = scan(&[home.to_path_buf()], &mut events);

        assert!(
            events
                .iter()
                .all(|(phase, _, _)| *phase != DuplicatePhase::Enumerating),
            "three files never reach the walk's sampling boundary: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|(phase, _, path)| *phase == DuplicatePhase::Hashing && !path.is_empty()),
            "a scan too small to sample the walk must still name the file being hashed"
        );
    });
}

#[test]
fn prefix_reads_are_reported_before_the_full_hash_pass() {
    with_fake_home(|home| {
        let candidates = create_candidates(home);
        let mut events = Vec::new();
        let _ = scan(&[home.to_path_buf()], &mut events);

        let prefix: Vec<&(DuplicatePhase, usize, String)> = events
            .iter()
            .filter(|(phase, _, _)| *phase == DuplicatePhase::PrefixHashing)
            .collect();
        assert_eq!(
            prefix.len(),
            candidates.len(),
            "every same-size candidate must be named before its 4 KiB read: {events:?}"
        );
        for (_, _, path) in &prefix {
            assert!(
                candidates.contains(path),
                "a prefix report must name a real candidate, got {path}"
            );
        }
        let prefix_start = events
            .iter()
            .position(|(phase, _, _)| *phase == DuplicatePhase::PrefixHashing)
            .expect("the prefix pass must report its start");
        let full_start = events
            .iter()
            .position(|(phase, _, _)| *phase == DuplicatePhase::Hashing)
            .expect("the full pass must report its start");
        assert!(
            prefix_start < full_start,
            "the strip must name the prefix pass before the full hashes begin: {events:?}"
        );
    });
}

#[test]
fn no_home_reports_no_progress_and_scans_nothing() {
    let _guard = home_lock();
    let _home = HomeOverride::clear();
    let mut events = Vec::new();

    let groups = scan(&[std::path::PathBuf::from("/")], &mut events);

    assert!(
        groups.is_empty(),
        "without a home folder there is no scan root, so nothing may be reported"
    );
    assert!(
        events.is_empty(),
        "a scanner with no root must not claim progress: {events:?}"
    );
}
