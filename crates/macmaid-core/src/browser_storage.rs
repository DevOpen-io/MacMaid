use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::safety::{dirs_home, PathSafety, PathSafetyError};
use crate::system::size_of;

const CHROMIUM_CACHE_LEAVES: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "GrShaderCache",
    "ShaderCache",
    "Media Cache",
];

const CHROMIUM_PERSISTENT_LEAVES: &[&str] = &[
    "Cookies",
    "History",
    "Login Data",
    "Web Data",
    "Local Storage",
    "IndexedDB",
    "Session Storage",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCachePath {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProfileReport {
    pub browser: String,
    pub profile: String,
    pub cache_bytes: u64,
    pub persistent_bytes: u64,
    pub cache_paths: Vec<BrowserCachePath>,
    pub persistent_paths: Vec<String>,
}

impl BrowserProfileReport {
    pub fn total_bytes(&self) -> u64 {
        self.cache_bytes.saturating_add(self.persistent_bytes)
    }
}

pub struct BrowserStorageInspector;

impl BrowserStorageInspector {
    pub fn inspect() -> Vec<BrowserProfileReport> {
        let Some(home) = dirs_home() else {
            return Vec::new();
        };
        let mut reports = Vec::new();

        let chromium = [
            (
                "Google Chrome",
                home.join("Library/Application Support/Google/Chrome"),
            ),
            (
                "Brave",
                home.join("Library/Application Support/BraveSoftware/Brave-Browser"),
            ),
            (
                "Microsoft Edge",
                home.join("Library/Application Support/Microsoft Edge"),
            ),
            (
                "Chromium",
                home.join("Library/Application Support/Chromium"),
            ),
        ];
        for (browser, root) in chromium {
            if root.is_dir() {
                reports.extend(inspect_chromium(browser, &root));
            }
        }

        reports.extend(inspect_safari(&home));
        reports.extend(inspect_firefox(&home));

        reports.sort_by_key(|report| {
            std::cmp::Reverse(report.cache_bytes.saturating_add(report.persistent_bytes))
        });
        reports
    }

    pub fn validate_cache_path(raw: &Path) -> Result<PathBuf, PathSafetyError> {
        let mut paths = Self::validate_cache_paths(&[raw.to_path_buf()])?;
        paths
            .pop()
            .ok_or_else(|| PathSafetyError::TargetUnavailable(raw.to_path_buf()))
    }

    pub fn validate_cache_paths(raw_paths: &[PathBuf]) -> Result<Vec<PathBuf>, PathSafetyError> {
        let known = Self::inspect()
            .into_iter()
            .flat_map(|report| report.cache_paths)
            .map(|entry| PathBuf::from(entry.path))
            .collect::<std::collections::HashSet<_>>();
        let uid = unsafe { libc::getuid() };
        let mut verified = Vec::with_capacity(raw_paths.len());
        for raw in raw_paths {
            let path = PathSafety::lexical(raw)?;
            if !known.contains(&path) {
                return Err(PathSafetyError::OutsideCleanupRoots(path));
            }
            let meta = fs::symlink_metadata(&path)
                .map_err(|_| PathSafetyError::TargetUnavailable(path.clone()))?;
            if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
                return Err(PathSafetyError::NotOwnedByCurrentUser(path));
            }
            PathSafety::reject_symlink_ancestors(&path)?;
            verified.push(path);
        }
        Ok(verified)
    }
}

fn inspect_chromium(browser: &str, root: &Path) -> Vec<BrowserProfileReport> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut reports = Vec::new();
    for entry in entries.flatten() {
        let profile = entry.file_name().to_string_lossy().to_string();
        if !valid_chromium_profile(&profile) {
            continue;
        }
        let profile_dir = entry.path();
        if !profile_dir.is_dir() || is_symlink(&profile_dir) {
            continue;
        }

        let cache_paths = CHROMIUM_CACHE_LEAVES
            .iter()
            .map(|leaf| profile_dir.join(leaf))
            .filter(|path| path.is_dir() && !is_symlink(path))
            .collect::<Vec<_>>();
        let persistent_paths = CHROMIUM_PERSISTENT_LEAVES
            .iter()
            .map(|leaf| profile_dir.join(leaf))
            .filter(|path| path.exists() && !is_symlink(path))
            .collect::<Vec<_>>();

        let cache_entries = cache_paths
            .into_iter()
            .map(|path| BrowserCachePath {
                bytes: size_of(&path, None),
                path: path.to_string_lossy().to_string(),
            })
            .collect::<Vec<_>>();
        let cache_bytes = cache_entries.iter().map(|entry| entry.bytes).sum();
        let persistent_bytes = persistent_paths
            .iter()
            .map(|path| size_of(path, None))
            .sum();
        if cache_bytes == 0 && persistent_bytes == 0 {
            continue;
        }
        reports.push(BrowserProfileReport {
            browser: browser.into(),
            profile,
            cache_bytes,
            persistent_bytes,
            cache_paths: cache_entries,
            persistent_paths: to_strings(persistent_paths),
        });
    }
    reports
}

fn inspect_safari(home: &Path) -> Vec<BrowserProfileReport> {
    let cache_roots = [
        home.join("Library/Containers/com.apple.Safari/Data/Library/Caches"),
        home.join("Library/Caches/com.apple.Safari"),
    ];
    let caches = cache_roots
        .into_iter()
        .filter(|path| path.is_dir() && !is_symlink(path))
        .collect::<Vec<_>>();
    let persistent_roots = [home.join("Library/Safari")]
        .into_iter()
        .filter(|path| path.exists() && !is_symlink(path))
        .collect::<Vec<_>>();
    if caches.is_empty() && persistent_roots.is_empty() {
        return Vec::new();
    }
    let cache_paths = to_cache_entries(caches);
    Vec::from([BrowserProfileReport {
        browser: "Safari".into(),
        profile: "Default".into(),
        cache_bytes: cache_paths.iter().map(|entry| entry.bytes).sum(),
        persistent_bytes: persistent_roots
            .iter()
            .map(|path| size_of(path, None))
            .sum(),
        cache_paths,
        persistent_paths: to_strings(persistent_roots),
    }])
}

fn inspect_firefox(home: &Path) -> Vec<BrowserProfileReport> {
    let root = home.join("Library/Caches/Firefox/Profiles");
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut reports = Vec::new();
    for entry in entries.flatten() {
        let profile_dir = entry.path();
        if !profile_dir.is_dir() || is_symlink(&profile_dir) {
            continue;
        }
        let caches = ["cache2", "startupCache", "shader-cache"]
            .into_iter()
            .map(|leaf| profile_dir.join(leaf))
            .filter(|path| path.is_dir() && !is_symlink(path))
            .collect::<Vec<_>>();
        if caches.is_empty() {
            continue;
        }
        reports.push(BrowserProfileReport {
            browser: "Firefox".into(),
            profile: entry.file_name().to_string_lossy().to_string(),
            cache_bytes: caches.iter().map(|path| size_of(path, None)).sum(),
            persistent_bytes: 0,
            cache_paths: to_cache_entries(caches),
            persistent_paths: Vec::new(),
        });
    }
    reports
}

fn valid_chromium_profile(name: &str) -> bool {
    matches!(name, "Default" | "Guest Profile" | "System Profile")
        || name
            .strip_prefix("Profile ")
            .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(true)
}

fn to_strings(paths: Vec<PathBuf>) -> Vec<String> {
    paths
        .into_iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect()
}

fn to_cache_entries(paths: Vec<PathBuf>) -> Vec<BrowserCachePath> {
    paths
        .into_iter()
        .map(|path| BrowserCachePath {
            bytes: size_of(&path, None),
            path: path.to_string_lossy().to_string(),
        })
        .collect()
}
