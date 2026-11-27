use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::cancellation::CancellationToken;
use crate::cleaner::Cleaner;
use crate::config::{Config, ProtectionRules};
use crate::safety::{dirs_home, PathSafety};
use crate::scan_utils::is_excluded_directory;
use crate::system::size_of;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectArtifact {
    pub name: String,
    pub path: String,
    pub project_path: String,
    pub project_name: String,
    pub bytes: u64,
    pub artifact_type: String, // "build" or "dependencies"
}

const ARTIFACT_NAMES: &[(&str, &str)] = &[
    ("node_modules", "dependencies"),
    ("target", "build"),
    (".venv", "dependencies"),
    ("venv", "dependencies"),
    ("build", "build"),
    ("dist", "build"),
    ("__pycache__", "build"),
    (".next", "build"),
    (".nuxt", "build"),
];

const NODE_MARKERS: &[&str] = &["package.json"];
const TARGET_MARKERS: &[&str] = &["Cargo.toml", "pom.xml"];
const VENV_MARKERS: &[&str] = &[
    "pyproject.toml",
    "requirements.txt",
    "setup.py",
    "setup.cfg",
    "Pipfile",
];

/// `build/` is a common name for hand-written folders (Electron resources, webpack configs, CI
/// scripts), so a project marker beside it is not enough. A `build/` folder is offered only when it
/// also carries the fingerprint the owning build tool writes into it.
const BUILD_FINGERPRINTS: &[(&[&str], &[&str])] = &[
    // Gradle and the Android Gradle plugin
    (
        &[
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ],
        &[
            "tmp",
            "intermediates",
            "classes",
            "generated",
            "kotlin",
            "outputs",
        ],
    ),
    // CMake out-of-source build directory
    (&["CMakeLists.txt"], &["CMakeCache.txt", "CMakeFiles"]),
    // setuptools
    (
        &["setup.py", "pyproject.toml", "setup.cfg"],
        &["lib", "bdist.macosx-universal2"],
    ),
    // Flutter
    (&["pubspec.yaml"], &["flutter_assets", ".last_build_id"]),
];

/// File suffixes a Python `dist/` folder holds when it only contains built distributions.
const PYTHON_DIST_SUFFIXES: &[&str] = &[".whl", ".tar.gz", ".zip", ".egg"];

/// Directory levels below a scan root that discovery visits. Generated artifact directories are
/// pruned instead of walked, so this only bounds ordinary project nesting; an artifact nested
/// deeper than this is not reported.
const MAX_DISCOVERY_DEPTH: usize = 32;

/// What a discovery progress callback is reporting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PurgePhase {
    /// Walking project folders. Reported while the walk samples folders and again as soon as a
    /// measurement finishes, so the strip never keeps a finished artifact on screen.
    Discovering,
    /// Sizing one detected artifact. A large build or dependency tree spends most of its time
    /// here, so the report is emitted before the measurement starts instead of after it.
    Measuring,
}

pub struct ProjectPurgeManager;

impl ProjectPurgeManager {
    /// Default discovery roots.
    ///
    /// The home folder is the only default root: projects live in arbitrary home directories, so a
    /// fixed shortlist silently misses them. Protected and generated directories are pruned by the
    /// walker itself. Without a resolvable home folder there is no root at all — never `"."`.
    pub fn default_search_paths() -> Vec<PathBuf> {
        dirs_home().into_iter().collect()
    }

    /// Read-only discovery of generated project artifacts below the given roots.
    ///
    /// A root is accepted only when it resolves inside the home folder, every component below the
    /// home folder is walkable, it is a real directory and it has no symlinked ancestor. The walk
    /// never follows links and prunes Library, Trash, hidden folders, version-control metadata,
    /// app/photo bundles, tool caches and every generated artifact directory. An artifact is
    /// reported only when a project marker sits beside it and it occupies bytes. Cancellation stops
    /// the walk between entries and sizes, so the returned list can then be partial.
    pub fn scan_projects<F>(
        search_paths: &[PathBuf],
        cancellation: Option<&CancellationToken>,
        mut progress: F,
    ) -> Vec<ProjectArtifact>
    where
        F: FnMut(usize, &str, PurgePhase),
    {
        let Ok(protection_rules) = Config::default().load_protection_rules() else {
            return Vec::new();
        };
        let mut artifacts = Vec::new();
        let mut scanned: usize = 0;

        for root in search_paths {
            let Some(root) = Self::validated_scan_root(root) else {
                continue;
            };
            Self::scan_root(
                &root,
                &protection_rules,
                cancellation,
                &mut scanned,
                &mut artifacts,
                &mut progress,
            );
            if Self::is_cancelled(cancellation) {
                break;
            }
        }

        artifacts.sort_by_key(|artifact| std::cmp::Reverse(artifact.bytes));
        artifacts
    }

    /// A root must be the home folder or an ordinary directory below it whose components stay
    /// inside the walker policy. Symlinked roots and symlinked ancestors are rejected so an alias
    /// cannot bypass that policy.
    fn validated_scan_root(raw: &Path) -> Option<PathBuf> {
        let home = PathSafety::lexical(dirs_home()?).ok()?;
        let root = PathSafety::lexical(raw).ok()?;
        if !root.starts_with(&home) {
            return None;
        }
        if Self::crosses_walker_exclusion(&root, &home) {
            return None;
        }
        let meta = std::fs::symlink_metadata(&root).ok()?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return None;
        }
        PathSafety::reject_symlink_ancestors(&root).ok()?;
        Some(root)
    }

    /// True when any component below the home folder is a protected directory or names a generated
    /// artifact directory. An explicit root must not smuggle the walk past the default policy into
    /// Library, Trash, hidden folders, bundles, version-control metadata, tool caches or generated
    /// trees.
    ///
    /// The home folder itself is never matched: it is the default root and carries whatever name
    /// the account was created with. Returned artifacts are unaffected, because the default walker
    /// still detects artifact directories and simply prunes them.
    fn crosses_walker_exclusion(root: &Path, home: &Path) -> bool {
        let Ok(relative) = root.strip_prefix(home) else {
            return true;
        };
        relative.components().any(|component| {
            let name = component.as_os_str().to_string_lossy();
            is_excluded_directory(Path::new(component.as_os_str()))
                || ARTIFACT_NAMES
                    .iter()
                    .any(|(candidate, _)| name == *candidate)
        })
    }

    fn scan_root<F>(
        root: &Path,
        protection_rules: &ProtectionRules,
        cancellation: Option<&CancellationToken>,
        scanned: &mut usize,
        artifacts: &mut Vec<ProjectArtifact>,
        progress: &mut F,
    ) where
        F: FnMut(usize, &str, PurgePhase),
    {
        let mut pending = vec![(root.to_path_buf(), 0usize)];

        while let Some((directory, depth)) = pending.pop() {
            if Self::is_cancelled(cancellation) {
                return;
            }
            let Ok(entries) = std::fs::read_dir(&directory) else {
                // An unreadable directory (permission prompt declined, for example) is skipped
                // instead of guessed at; discovery never claims to have read it.
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                if Self::is_cancelled(cancellation) {
                    return;
                }
                // `file_type` describes the entry itself, so a symlink is never a directory here.
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if !file_type.is_dir() {
                    continue;
                }
                let path = entry.path();
                *scanned += 1;
                if (*scanned).is_multiple_of(200) {
                    progress(*scanned, &path.to_string_lossy(), PurgePhase::Discovering);
                }

                let name = entry.file_name();
                let name = name.to_string_lossy();
                // Artifact detection runs before the hidden-directory rule so `.venv`, `.next` and
                // `.nuxt` stay discoverable beside their marker.
                if let Some((_, artifact_type)) = ARTIFACT_NAMES
                    .iter()
                    .find(|(candidate, _)| name.as_ref() == *candidate)
                {
                    if !protection_rules.protects_checked(&path) {
                        if let Some(artifact) = Self::detect_artifact(
                            &path,
                            &name,
                            artifact_type,
                            cancellation,
                            *scanned,
                            progress,
                        ) {
                            artifacts.push(artifact);
                        }
                    }
                    // Prune every generated directory, valid or not, so build and dependency
                    // internals are never walked and never reported as a second project.
                    continue;
                }

                if depth + 1 >= MAX_DISCOVERY_DEPTH
                    || is_excluded_directory(&path)
                    || protection_rules.protects_checked(&path)
                {
                    continue;
                }
                pending.push((path, depth + 1));
            }
        }
    }

    fn detect_artifact<F>(
        path: &Path,
        name: &str,
        artifact_type: &str,
        cancellation: Option<&CancellationToken>,
        scanned: usize,
        progress: &mut F,
    ) -> Option<ProjectArtifact>
    where
        F: FnMut(usize, &str, PurgePhase),
    {
        let project_root = Self::find_project_root(path)?;
        // The measurement below walks the whole artifact tree; report what is being measured
        // first so a large artifact does not look like a frozen scan.
        progress(scanned, &path.to_string_lossy(), PurgePhase::Measuring);
        let bytes = size_of(path, cancellation);
        // Measurement is over, so return the strip to the walk even when the next 200-folder
        // discovery sample is far away; otherwise the measured artifact stays on screen as if it
        // were still being sized.
        if !Self::is_cancelled(cancellation) {
            progress(scanned, &path.to_string_lossy(), PurgePhase::Discovering);
        }
        if bytes == 0 {
            return None;
        }
        Some(ProjectArtifact {
            name: name.to_string(),
            path: path.to_string_lossy().to_string(),
            project_path: project_root.to_string_lossy().to_string(),
            project_name: project_root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            bytes,
            artifact_type: artifact_type.to_string(),
        })
    }

    fn is_cancelled(cancellation: Option<&CancellationToken>) -> bool {
        cancellation.is_some_and(CancellationToken::is_cancelled)
    }

    fn find_project_root(artifact_path: &Path) -> Option<PathBuf> {
        let home = dirs_home().and_then(|h| PathSafety::lexical(h).ok())?;
        let parent = artifact_path.parent()?;
        if parent == home || !parent.starts_with(&home) {
            return None;
        }
        let artifact_name = artifact_path.file_name()?.to_string_lossy();

        let has_marker_file = |dir: &Path, markers: &[&str]| {
            markers.iter().any(|marker| {
                std::fs::symlink_metadata(dir.join(marker))
                    .map(|meta| meta.is_file())
                    .unwrap_or(false)
            })
        };

        let matched = match artifact_name.as_ref() {
            "node_modules" | ".next" | ".nuxt" => has_marker_file(parent, NODE_MARKERS),
            "target" => has_marker_file(parent, TARGET_MARKERS),
            ".venv" | "venv" => has_marker_file(parent, VENV_MARKERS),
            "build" => build_is_generated(parent, artifact_path, &has_marker_file),
            "dist" => dist_is_generated(parent, artifact_path, &home, &has_marker_file),
            "__pycache__" => {
                if has_marker_file(parent, VENV_MARKERS) {
                    true
                } else {
                    let has_py_sibling = std::fs::read_dir(parent)
                        .ok()
                        .into_iter()
                        .flatten()
                        .filter_map(Result::ok)
                        .any(|entry| {
                            entry.file_type().is_ok_and(|ft| ft.is_file())
                                && entry.path().extension().is_some_and(|ext| ext == "py")
                        });
                    if !has_py_sibling {
                        false
                    } else {
                        let mut curr = parent.parent();
                        let mut found = false;
                        while let Some(ancestor) = curr {
                            if ancestor == home || !ancestor.starts_with(&home) {
                                break;
                            }
                            if has_marker_file(ancestor, VENV_MARKERS)
                                || std::fs::symlink_metadata(ancestor.join(".git")).is_ok()
                            {
                                found = true;
                                break;
                            }
                            curr = ancestor.parent();
                        }
                        found
                    }
                }
            }
            _ => false,
        };

        matched.then(|| parent.to_path_buf())
    }

    pub fn validate_project_artifact(
        raw: &Path,
    ) -> Result<PathBuf, crate::safety::PathSafetyError> {
        let path = crate::safety::PathSafety::lexical(raw)?;
        let raw_home = crate::safety::dirs_home()
            .ok_or_else(|| crate::safety::PathSafetyError::EmptyOrSuspicious("no home".into()))?;
        let home = crate::safety::PathSafety::lexical(raw_home)?;
        if path == home || !path.starts_with(&home) {
            return Err(crate::safety::PathSafetyError::OutsideCleanupRoots(path));
        }
        if path.starts_with(home.join("Library")) {
            return Err(crate::safety::PathSafetyError::ProtectedLibraryContent(
                path,
            ));
        }
        let parent = path.parent().ok_or_else(|| {
            crate::safety::PathSafetyError::EmptyOrSuspicious("no artifact parent".into())
        })?;
        if parent == home || Self::crosses_walker_exclusion(parent, &home) {
            return Err(crate::safety::PathSafetyError::OutsideCleanupRoots(path));
        }
        let name = path
            .file_name()
            .ok_or_else(|| {
                crate::safety::PathSafetyError::EmptyOrSuspicious("no artifact name".into())
            })?
            .to_string_lossy();
        if !ARTIFACT_NAMES
            .iter()
            .any(|(candidate, _)| name == *candidate)
        {
            return Err(crate::safety::PathSafetyError::EmptyOrSuspicious(
                "path is not a recognized project artifact".into(),
            ));
        }
        if Config::default().is_protected(&path).unwrap_or(true) {
            return Err(crate::safety::PathSafetyError::ProtectedPath(path));
        }
        crate::safety::PathSafety::reject_symlink_ancestors(&path)?;
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|_| crate::safety::PathSafetyError::TargetUnavailable(path.clone()))?;
        if meta.file_type().is_symlink()
            || !meta.is_dir()
            || meta.uid() != unsafe { libc::getuid() }
        {
            return Err(crate::safety::PathSafetyError::NotOwnedByCurrentUser(path));
        }
        if Self::find_project_root(&path).is_none() {
            return Err(crate::safety::PathSafetyError::EmptyOrSuspicious(
                "project marker no longer exists beside the artifact".into(),
            ));
        }
        Ok(path)
    }

    pub fn purge_artifact(artifact: &ProjectArtifact, cleaner: &Cleaner) -> Result<u64, String> {
        let path = Self::validate_project_artifact(Path::new(&artifact.path))
            .map_err(|error| error.to_string())?;
        let bytes = size_of(&path, None);
        cleaner.move_reviewed_item_to_trash(&path, Self::validate_project_artifact, Some(bytes))?;
        Ok(bytes)
    }
}

/// A `build/` folder beside a build-tool marker that also contains that tool's own output.
fn build_is_generated(
    parent: &Path,
    artifact: &Path,
    has_marker_file: &dyn Fn(&Path, &[&str]) -> bool,
) -> bool {
    BUILD_FINGERPRINTS.iter().any(|(markers, fingerprints)| {
        has_marker_file(parent, markers)
            && fingerprints
                .iter()
                .any(|name| std::fs::symlink_metadata(artifact.join(name)).is_ok())
    })
}

/// A `dist/` folder that is provably build output.
///
/// For Python projects it must hold only built distributions. For JavaScript projects it must be
/// ignored by a `.gitignore` of the project (a committed `dist/`, as GitHub Actions ship, is
/// source). Anything else is not offered.
fn dist_is_generated(
    parent: &Path,
    artifact: &Path,
    home: &Path,
    has_marker_file: &dyn Fn(&Path, &[&str]) -> bool,
) -> bool {
    if has_marker_file(parent, &["setup.py", "pyproject.toml", "setup.cfg"]) {
        let Ok(entries) = std::fs::read_dir(artifact) else {
            return false;
        };
        let mut any = false;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name == ".ds_store" {
                continue;
            }
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if !is_file
                || !PYTHON_DIST_SUFFIXES
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
            {
                return false;
            }
            any = true;
        }
        return any;
    }
    if has_marker_file(parent, &["package.json"]) {
        return gitignore_ignores_dir(parent, "dist", home);
    }
    false
}

/// Whether a `.gitignore` in `project` or in one of its ancestors up to the repository root
/// ignores the directory `name` directly below `project`.
///
/// Only plain patterns are understood (`dist`, `dist/`, `/dist`, `/dist/`); a later `!` negation
/// of the same name wins. Anything the parser does not understand leaves the folder offered as
/// "not ignored", which keeps it out of the purge list.
fn gitignore_ignores_dir(project: &Path, name: &str, home: &Path) -> bool {
    let mut dir = Some(project);
    while let Some(current) = dir {
        if current == home || !current.starts_with(home) {
            break;
        }
        let anchored = current == project;
        if let Ok(text) = std::fs::read_to_string(current.join(".gitignore")) {
            let mut ignored = None;
            for line in text.lines() {
                let line = line.trim();
                let (negated, pattern) = match line.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, line),
                };
                let pattern = pattern.trim_end_matches('/');
                let matches = pattern == name || (anchored && pattern == format!("/{name}"));
                if matches {
                    ignored = Some(!negated);
                }
            }
            if let Some(result) = ignored {
                return result;
            }
        }
        if std::fs::symlink_metadata(current.join(".git")).is_ok() {
            break;
        }
        dir = current.parent();
    }
    false
}
