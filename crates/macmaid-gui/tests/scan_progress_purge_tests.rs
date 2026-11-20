//! End-to-end regression for the Project Purge progress path.
//!
//! The real purge walk, the real latest-value slot and the real progress registry are wired
//! together exactly as the desktop worker and the render loop wire them. The scan runs against a
//! disposable fake `HOME`, so no real user folder is walked; this binary owns its own process, so
//! replacing `HOME` cannot disturb another test binary.

use macmaid_core::purge::{ProjectPurgeManager, PurgePhase};
use macmaid_gui::scan_progress::{purge_stage, ScanProgress, ScanProgressRegistry, ScanScope};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Restores the previous `HOME` value even when an assertion fails mid-test.
struct HomeOverride {
    previous: Option<OsString>,
}

impl HomeOverride {
    fn set(home: &Path) -> Self {
        let previous = env::var_os("HOME");
        env::set_var("HOME", home);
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

/// A project with a marker and a generated artifact that holds real payload bytes.
fn create_project(home: &Path, project: &str, marker: &str, artifact: &str) {
    let project_path = home.join(project);
    fs::create_dir_all(&project_path).expect("create project directory");
    fs::write(project_path.join(marker), b"{}\n").expect("write project marker");
    let artifact_path = project_path.join(artifact);
    fs::create_dir_all(artifact_path.join("chunk")).expect("create artifact directory");
    fs::write(
        artifact_path.join("chunk/payload.bin"),
        vec![4u8; 16 * 1024],
    )
    .expect("write artifact payload");
}

/// The worker callback from `MacMaidGuiApp::start_purge_scan`, with the channel replaced by a
/// vector so the published reports can be inspected.
fn scan_through_production_wiring(
    roots: &[PathBuf],
    registry: &mut ScanProgressRegistry,
) -> Vec<ScanProgress> {
    let scan = registry.begin(ScanScope::ProjectPurge);
    let mut delivered = Vec::new();
    let artifacts = ProjectPurgeManager::scan_projects(roots, None, |scanned, path, phase| {
        let update = ScanProgress::new(purge_stage(phase), Some(path), Some(scanned as u64));
        scan.report(update.clone());
        delivered.push(update);
    });
    assert_eq!(
        artifacts.len(),
        2,
        "the fixture must keep both artifacts reportable: {artifacts:?}"
    );
    delivered
}

#[test]
fn two_measurements_back_to_back_and_the_walk_after_them_are_all_published() {
    let fixture = tempfile::Builder::new()
        .prefix("macmaid-progress-")
        .tempdir()
        .expect("create fake home");
    let home = fs::canonicalize(fixture.path()).expect("canonicalize fake home");
    create_project(&home, "Project/one", "Cargo.toml", "target");
    create_project(&home, "Project/two", "package.json", "node_modules");
    let _home = HomeOverride::set(&home);

    let mut registry = ScanProgressRegistry::default();
    let delivered =
        scan_through_production_wiring(&ProjectPurgeManager::default_search_paths(), &mut registry);
    let measured: Vec<&str> = delivered
        .iter()
        .filter(|update| update.stage == purge_stage(PurgePhase::Measuring))
        .filter_map(|update| update.path.as_deref())
        .collect();
    for artifact in ["Project/one/target", "Project/two/node_modules"] {
        assert!(
            measured.iter().any(|shown| shown.ends_with(artifact)),
            "every artifact measurement start must be published even when the previous report \
             arrived microseconds earlier, got {measured:?}"
        );
    }

    for pair in delivered.windows(2) {
        if pair[0].stage != purge_stage(PurgePhase::Measuring) {
            continue;
        }
        assert_eq!(
            pair[1].stage,
            purge_stage(PurgePhase::Discovering),
            "a finished measurement must be replaced by the walk it resumed: {delivered:?}"
        );
        assert_eq!(
            pair[1].path, pair[0].path,
            "the walk resumes at the artifact that was just measured"
        );
    }

    let active = {
        assert!(
            registry.take(ScanScope::ProjectPurge),
            "the worker published progress for the running scan"
        );
        registry
            .active(ScanScope::ProjectPurge)
            .expect("the indicator belongs to the running scan")
    };
    assert_eq!(
        active.progress.stage,
        purge_stage(PurgePhase::Discovering),
        "the strip must not keep showing a finished measurement"
    );
    assert_eq!(active.processed_unit(), "folders");
}
