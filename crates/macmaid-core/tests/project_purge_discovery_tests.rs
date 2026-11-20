//! Discovery tests for Project Purge.
//!
//! Every test runs against a disposable fake `HOME` so the walker is exercised with the same
//! root the desktop view passes, without ever touching the account's real home directory.

#[path = "support/fake_home.rs"]
mod fake_home;

use fake_home::{lock as home_lock, with_fake_home, HomeOverride};
use macmaid_core::purge::{ProjectArtifact, ProjectPurgeManager, PurgePhase};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn create_project(home: &Path, project: &str, marker: &str, artifact: &str) -> PathBuf {
    let project_path = home.join(project);
    fs::create_dir_all(&project_path).expect("create project directory");
    fs::write(project_path.join(marker), b"{\n}\n").expect("write project marker");
    let artifact_path = project_path.join(artifact);
    fs::create_dir_all(&artifact_path).expect("create artifact directory");
    fs::write(artifact_path.join("payload.bin"), vec![7u8; 4096]).expect("write artifact payload");
    artifact_path
}

fn scan(roots: &[PathBuf]) -> Vec<ProjectArtifact> {
    ProjectPurgeManager::scan_projects(roots, None, |_, _, _| {})
}

fn paths(artifacts: &[ProjectArtifact]) -> Vec<String> {
    artifacts
        .iter()
        .map(|artifact| artifact.path.clone())
        .collect()
}

#[test]
fn default_search_paths_is_the_home_folder_only() {
    with_fake_home(|home| {
        assert_eq!(
            ProjectPurgeManager::default_search_paths(),
            vec![home.to_path_buf()]
        );
    });
}

#[test]
fn missing_home_has_no_dot_fallback() {
    let _guard = home_lock();
    let _home = HomeOverride::clear();
    let roots = ProjectPurgeManager::default_search_paths();
    assert!(
        roots.is_empty(),
        "unresolved HOME must yield no roots, got {roots:?}"
    );
    assert!(!roots.contains(&PathBuf::from(".")));
}

#[test]
fn home_discovery_finds_projects_in_any_home_directory() {
    with_fake_home(|home| {
        let artifact = create_project(
            home,
            "Project/denemelik/custom-name",
            "package.json",
            "node_modules",
        );

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert_eq!(
            paths(&artifacts),
            vec![artifact.to_string_lossy().to_string()],
            "a project outside the old Projects/Developer/Desktop/Documents shortlist must be found"
        );
        assert_eq!(artifacts[0].project_name, "custom-name");
        assert_eq!(
            artifacts[0].project_path,
            home.join("Project/denemelik/custom-name")
                .to_string_lossy()
                .to_string()
        );
    });
}

#[test]
fn discovery_reaches_projects_deeper_than_eight_levels() {
    with_fake_home(|home| {
        let artifact = create_project(
            home,
            "Project/a/b/c/d/e/f/g/h/deep-app",
            "Cargo.toml",
            "target",
        );

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert_eq!(
            paths(&artifacts),
            vec![artifact.to_string_lossy().to_string()],
            "a real project nested deeper than the old eight-level bound must be found"
        );
    });
}

#[test]
fn a_large_artifact_is_reported_as_measuring_before_it_is_measured() {
    with_fake_home(|home| {
        let artifact = create_project(home, "Project/big", "Cargo.toml", "target");
        // Enough payload that measuring is real work rather than an empty directory.
        let payload = artifact.join("debug/incremental");
        fs::create_dir_all(&payload).expect("create measurement payload");
        fs::write(payload.join("blob.bin"), vec![3u8; 2 * 1024 * 1024]).expect("write payload");

        let mut measuring = Vec::new();
        let artifacts = ProjectPurgeManager::scan_projects(
            &ProjectPurgeManager::default_search_paths(),
            None,
            |_, path, phase| {
                if phase == PurgePhase::Measuring {
                    measuring.push(path.to_string());
                }
            },
        );

        assert_eq!(
            paths(&artifacts),
            vec![artifact.to_string_lossy().to_string()]
        );
        assert!(
            measuring.contains(&artifact.to_string_lossy().to_string()),
            "a discovered artifact must be named as measuring before its tree is walked, got {measuring:?}"
        );
    });
}

#[test]
fn every_measurement_returns_the_report_to_discovery() {
    with_fake_home(|home| {
        let first = create_project(home, "Project/one", "Cargo.toml", "target");
        let second = create_project(home, "Project/two", "package.json", "node_modules");
        fs::write(first.join("debug.bin"), vec![5u8; 8192]).expect("write first payload");
        fs::write(second.join("index.js"), b"module.exports = 1;\n").expect("write second file");

        let mut events = Vec::new();
        let artifacts = ProjectPurgeManager::scan_projects(
            &ProjectPurgeManager::default_search_paths(),
            None,
            |_, path, phase| events.push((phase, path.to_string())),
        );

        assert_eq!(artifacts.len(), 2, "both artifacts must still be reported");
        let mut measurements = 0;
        for pair in events.windows(2) {
            if pair[0].0 != PurgePhase::Measuring {
                continue;
            }
            measurements += 1;
            assert_eq!(
                pair[1].0,
                PurgePhase::Discovering,
                "a finished measurement must hand the report back to the walk: {events:?}"
            );
            assert_eq!(
                pair[1].1, pair[0].1,
                "the walk resumes at the artifact it just measured"
            );
        }
        assert_eq!(
            measurements,
            artifacts.len(),
            "every reported artifact spends time in the measuring phase: {events:?}"
        );
    });
}

#[test]
fn markerless_generated_directory_is_rejected_and_not_traversed() {
    with_fake_home(|home| {
        let generated = home.join("Project/loose/dist");
        fs::create_dir_all(generated.join("embedded")).expect("create generated tree");
        fs::write(generated.join("payload.bin"), b"generated output")
            .expect("write generated file");
        create_project(
            home,
            "Project/loose/dist/embedded",
            "package.json",
            "node_modules",
        );

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert!(
            artifacts.is_empty(),
            "a generated directory without a project marker must be dropped with its subtree, got {}",
            paths(&artifacts).join(", ")
        );
    });
}

#[test]
fn nested_dependency_projects_are_not_reported() {
    with_fake_home(|home| {
        let outer = create_project(home, "Project/monorepo", "package.json", "node_modules");
        fs::create_dir_all(outer.join("pkg")).expect("create nested package");
        fs::write(outer.join("pkg/package.json"), b"{}\n").expect("write nested marker");
        fs::create_dir_all(outer.join("pkg/node_modules/dependency")).expect("create nested deps");
        fs::write(outer.join("pkg/node_modules/dependency/index.js"), b"x").expect("write file");

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert_eq!(
            paths(&artifacts),
            vec![outer.to_string_lossy().to_string()],
            "dependency internals must not be enumerated or reported"
        );
    });
}

#[test]
fn dot_venv_is_detected_beside_its_marker() {
    with_fake_home(|home| {
        let project = home.join("Project/data-science");
        fs::create_dir_all(&project).expect("create project");
        fs::write(project.join("pyproject.toml"), b"[project]\n").expect("write marker");
        let venv = project.join(".venv");
        fs::create_dir_all(venv.join("lib/python3.11/site-packages")).expect("create venv");
        fs::write(venv.join("pyvenv.cfg"), b"home = /usr/bin\n").expect("write venv config");

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert_eq!(
            artifacts.len(),
            1,
            "hidden .venv must still be discoverable"
        );
        assert_eq!(artifacts[0].name, ".venv");
        assert_eq!(artifacts[0].project_name, "data-science");
        assert_eq!(artifacts[0].artifact_type, "dependencies");
    });
}

#[test]
fn protected_hidden_and_bundle_directories_are_skipped() {
    with_fake_home(|home| {
        create_project(
            home,
            "Library/Application Support/agent-cache",
            "package.json",
            "node_modules",
        );
        create_project(
            home,
            ".Trash/trashed-project",
            "package.json",
            "node_modules",
        );
        create_project(
            home,
            ".config/hidden-project",
            "package.json",
            "node_modules",
        );
        create_project(
            home,
            "Project/Packaged.app/Contents/Resources",
            "package.json",
            "node_modules",
        );
        let legit = create_project(home, "Project/legit", "package.json", "node_modules");

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert_eq!(
            paths(&artifacts),
            vec![legit.to_string_lossy().to_string()],
            "Library, Trash, hidden folders and app bundles must be skipped"
        );
        assert!(artifacts[0].path.contains("Project/legit/node_modules"));
    });
}

#[test]
fn explicit_roots_below_a_protected_directory_are_rejected() {
    with_fake_home(|home| {
        let legit = create_project(home, "Project/legit", "package.json", "node_modules");
        let mut protected_roots = Vec::new();
        for relative in [
            "Library/deep/project",
            "Library/Application Support/agent-cache/project",
            ".Trash/trashed-project",
            ".config/hidden-project",
            ".cache/tool-cache/project",
            ".gradle/caches/project",
            "Project/Packaged.app/Contents/Resources/project",
            "Project/Helper.bundle/Contents/project",
            "Project/Runtime.framework/Versions/project",
            "Pictures/Album.photoslibrary/originals/project",
            "Project/repo/.git/hooks/project",
        ] {
            create_project(home, relative, "package.json", "node_modules");
            // The project directory itself is the explicit root, so the protected ancestor is what
            // the policy has to reject.
            protected_roots.push(home.join(relative));
        }

        let discovered = scan(&ProjectPurgeManager::default_search_paths());
        assert_eq!(
            paths(&discovered),
            vec![legit.to_string_lossy().to_string()],
            "the default walk must still skip every protected directory"
        );

        for root in &protected_roots {
            let artifacts = scan(std::slice::from_ref(root));
            assert!(
                artifacts.is_empty(),
                "an explicit root below a protected directory must be rejected: {} -> {}",
                root.display(),
                paths(&artifacts).join(", ")
            );
        }

        for relative in [
            "Library",
            ".Trash",
            ".config",
            ".cache",
            ".gradle",
            "Project/repo/.git",
        ] {
            let protected = home.join(relative);
            assert!(
                protected.is_dir(),
                "the protected root fixture must exist: {relative}"
            );
            let artifacts = scan(&[protected]);
            assert!(
                artifacts.is_empty(),
                "an explicit root that is itself protected must be rejected: {relative} -> {}",
                paths(&artifacts).join(", ")
            );
        }
    });
}

#[test]
fn explicit_roots_that_name_or_cross_a_generated_artifact_are_rejected() {
    with_fake_home(|home| {
        let legit = create_project(home, "Project/legit", "package.json", "node_modules");
        let mut crossed_roots = Vec::new();
        for relative in [
            "Project/monorepo/node_modules/dependency",
            "Project/native/target/debug/project",
            "Project/python/.venv/lib/project",
            "Project/python/venv/lib/project",
            "Project/python/__pycache__/cached/project",
            "Project/web/build/nested/project",
            "Project/web/dist/assets/project",
            "Project/ssr/.next/server/project",
            "Project/ssr/.nuxt/cache/project",
        ] {
            create_project(home, relative, "package.json", "node_modules");
            // The project directory itself is the explicit root, so the generated ancestor is what
            // the policy has to reject.
            crossed_roots.push(home.join(relative));
        }

        let discovered = scan(&ProjectPurgeManager::default_search_paths());
        assert_eq!(
            paths(&discovered),
            vec![legit.to_string_lossy().to_string()],
            "the default walk must report only the ordinary project"
        );

        for root in &crossed_roots {
            let artifacts = scan(std::slice::from_ref(root));
            assert!(
                artifacts.is_empty(),
                "an explicit root below a generated artifact must be rejected: {} -> {}",
                root.display(),
                paths(&artifacts).join(", ")
            );
        }

        for name in [
            "node_modules",
            "target",
            ".venv",
            "venv",
            "__pycache__",
            "build",
            "dist",
            ".next",
            ".nuxt",
        ] {
            let relative = format!("generated/{name}");
            let generated = create_project(home, &relative, "package.json", "node_modules");
            let artifacts = scan(&[home.join(relative.as_str())]);
            assert!(
                artifacts.is_empty(),
                "a generated artifact must never be an explicit scan root: {} -> {}",
                generated.display(),
                paths(&artifacts).join(", ")
            );
        }
    });
}

#[test]
fn explicit_ordinary_nested_roots_are_still_scanned() {
    with_fake_home(|home| {
        let artifact = create_project(
            home,
            "Project/denemelik/workspace/app",
            "Cargo.toml",
            "target",
        );

        for root in [
            home.join("Project/denemelik/workspace/app"),
            home.join("Project/denemelik/workspace"),
            home.join("Project/denemelik"),
        ] {
            let artifacts = scan(std::slice::from_ref(&root));
            assert_eq!(
                paths(&artifacts),
                vec![artifact.to_string_lossy().to_string()],
                "an ordinary nested root must stay scannable: {}",
                root.display()
            );
        }
    });
}

#[test]
fn home_folder_name_is_never_a_walker_exclusion() {
    with_fake_home(|fixture| {
        for home_name in ["dist", ".config", "Library"] {
            let home = fixture.join(home_name);
            fs::create_dir_all(&home).expect("create named home");
            let artifact = create_project(&home, "Project/web", "package.json", "node_modules");

            let _named_home = HomeOverride::set(&home);
            let artifacts = scan(&ProjectPurgeManager::default_search_paths());

            assert_eq!(
                paths(&artifacts),
                vec![artifact.to_string_lossy().to_string()],
                "the home folder itself must stay scannable whatever it is named: {home_name}"
            );
        }
    });
}

#[test]
fn version_control_metadata_is_skipped() {
    with_fake_home(|home| {
        let project = home.join("Project/vcs-repo");
        fs::create_dir_all(&project).expect("create project");
        fs::write(project.join("package.json"), b"{}\n").expect("write marker");
        let hooks = project.join(".git/hooks");
        fs::create_dir_all(&hooks).expect("create vcs metadata");
        fs::write(hooks.join("package.json"), b"{}\n").expect("write nested marker");
        fs::create_dir_all(hooks.join("node_modules")).expect("create nested artifact");
        fs::write(hooks.join("node_modules/payload.bin"), b"x").expect("write payload");

        let artifacts = scan(&ProjectPurgeManager::default_search_paths());

        assert!(
            artifacts.is_empty(),
            "version-control metadata must not be traversed, got {}",
            paths(&artifacts).join(", ")
        );
    });
}

#[test]
fn symlinked_roots_and_aliases_are_not_scanned() {
    with_fake_home(|home| {
        let artifact = create_project(home, "Project/real", "package.json", "node_modules");
        symlink(home.join("Project/real"), home.join("Project/alias")).expect("create alias");
        let link_root = home.join("linked-home");
        symlink(home, &link_root).expect("create linked root");

        let through_home = scan(&ProjectPurgeManager::default_search_paths());
        assert_eq!(
            paths(&through_home),
            vec![artifact.to_string_lossy().to_string()],
            "a symlinked alias must not duplicate the real project"
        );

        let through_link = scan(&[link_root]);
        assert!(
            through_link.is_empty(),
            "a symlinked scan root must be rejected, got {}",
            paths(&through_link).join(", ")
        );
    });
}

#[test]
fn scan_does_not_mutate_the_home_fixture() {
    with_fake_home(|home| {
        let artifact = create_project(home, "Project/untouched", "package.json", "node_modules");
        let before = snapshot(home);

        let _ = scan(&ProjectPurgeManager::default_search_paths());

        assert_eq!(
            snapshot(home),
            before,
            "discovery must not create, move or delete files"
        );
        assert_eq!(
            fs::read(artifact.join("payload.bin")).expect("read payload"),
            vec![7u8; 4096]
        );
    });
}

/// Recursively records every fixture entry with its type and size.
fn snapshot(root: &Path) -> Vec<(String, bool, u64)> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)
            .expect("read fixture directory")
            .filter_map(Result::ok)
        {
            let meta = fs::symlink_metadata(entry.path()).expect("stat fixture entry");
            entries.push((
                entry.path().to_string_lossy().to_string(),
                meta.is_dir(),
                meta.len(),
            ));
            if meta.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    entries.sort();
    entries
}
