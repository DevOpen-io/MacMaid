use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::cancellation::CancellationToken;
use crate::cleaner::Cleaner;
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

/// Markers that authorize reporting an artifact beside them. Discovery and the execution-time
/// `validate_project_artifact` check must agree on this list.
const PROJECT_MARKERS: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "go.mod",
    "pom.xml",
    "build.gradle",
    ".git",
];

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
        let mut artifacts = Vec::new();
        let mut scanned: usize = 0;

        for root in search_paths {
            let Some(root) = Self::validated_scan_root(root) else {
                continue;
            };
            Self::scan_root(
                &root,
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
                    // Prune every generated directory, valid or not, so build and dependency
                    // internals are never walked and never reported as a second project.
                    continue;
                }

                if depth + 1 >= MAX_DISCOVERY_DEPTH || is_excluded_directory(&path) {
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
        let home = dirs_home();
        let mut curr = artifact_path.parent();
        while let Some(parent) = curr {
            for marker in PROJECT_MARKERS {
                if parent.join(marker).exists() {
                    return Some(parent.to_path_buf());
                }
            }
            if parent == Path::new("/") || home.as_deref() == Some(parent) {
                break;
            }
            curr = parent.parent();
        }
        None
    }

    pub fn validate_project_artifact(
        raw: &Path,
    ) -> Result<PathBuf, crate::safety::PathSafetyError> {
        let path = crate::safety::PathSafety::lexical(raw)?;
        let home = crate::safety::dirs_home()
            .ok_or_else(|| crate::safety::PathSafetyError::EmptyOrSuspicious("no home".into()))?;
        if path == home || !path.starts_with(&home) {
            return Err(crate::safety::PathSafetyError::OutsideCleanupRoots(path));
        }
        if path.starts_with(home.join("Library")) {
            return Err(crate::safety::PathSafetyError::ProtectedLibraryContent(
                path,
            ));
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
