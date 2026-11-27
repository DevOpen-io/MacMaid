use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use sysinfo::{ProcessesToUpdate, System};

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
    #[serde(default)]
    pub is_running: bool,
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
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::All, true);
        let mut reports = Vec::new();

        let chromium = [
            (
                "Google Chrome",
                "Google Chrome",
                home.join("Library/Application Support/Google/Chrome"),
            ),
            (
                "Brave",
                "Brave Browser",
                home.join("Library/Application Support/BraveSoftware/Brave-Browser"),
            ),
            (
                "Microsoft Edge",
                "Microsoft Edge",
                home.join("Library/Application Support/Microsoft Edge"),
            ),
            (
                "Chromium",
                "Chromium",
                home.join("Library/Application Support/Chromium"),
            ),
        ];
        for (browser, process_name, root) in chromium {
            if root.is_dir() {
                let running = browser_process_running(&system, process_name, process_name);
                reports.extend(inspect_chromium(browser, &root, running));
            }
        }

        let safari_running = browser_process_running(&system, "Safari", "Safari");
        reports.extend(inspect_safari(&home, safari_running));
        let firefox_running = browser_process_running(&system, "Firefox", "firefox");
        reports.extend(inspect_firefox(&home, firefox_running));

        reports.sort_by_key(|report| {
            std::cmp::Reverse(report.cache_bytes.saturating_add(report.persistent_bytes))
        });
        reports
    }

    pub fn browser_process_for_cache_path(path: &Path) -> Option<&'static str> {
        let home = dirs_home().and_then(|h| PathSafety::lexical(h).ok())?;
        let norm = PathSafety::lexical(path).ok()?;
        let mappings = [
            (
                home.join("Library/Application Support/Google/Chrome"),
                "Google Chrome",
            ),
            (
                home.join("Library/Application Support/BraveSoftware/Brave-Browser"),
                "Brave Browser",
            ),
            (
                home.join("Library/Application Support/Microsoft Edge"),
                "Microsoft Edge",
            ),
            (
                home.join("Library/Application Support/Chromium"),
                "Chromium",
            ),
            (
                home.join("Library/Containers/com.apple.Safari/Data/Library/Caches"),
                "Safari",
            ),
            (home.join("Library/Caches/com.apple.Safari"), "Safari"),
            (home.join("Library/Caches/Firefox/Profiles"), "Firefox"),
        ];
        mappings
            .into_iter()
            .find(|(root, _)| norm.starts_with(root))
            .map(|(_, app)| app)
    }

    pub fn validate_cache_path(raw: &Path) -> Result<PathBuf, PathSafetyError> {
        let mut paths = Self::validate_cache_paths(&[raw.to_path_buf()])?;
        paths
            .pop()
            .ok_or_else(|| PathSafetyError::TargetUnavailable(raw.to_path_buf()))
    }

    pub fn validate_cache_paths(raw_paths: &[PathBuf]) -> Result<Vec<PathBuf>, PathSafetyError> {
        Self::validate_cache_paths_against(&Self::known_cache_paths(), raw_paths)
    }

    /// Every disposable cache path the inspector currently reports. Building it reads every
    /// browser profile, so a caller validating several items builds it once.
    pub fn known_cache_paths() -> std::collections::HashSet<PathBuf> {
        Self::inspect()
            .into_iter()
            .flat_map(|report| report.cache_paths)
            .map(|entry| PathBuf::from(entry.path))
            .collect()
    }

    /// [`Self::validate_cache_paths`] against an inventory the caller already built.
    pub fn validate_cache_paths_against(
        known: &std::collections::HashSet<PathBuf>,
        raw_paths: &[PathBuf],
    ) -> Result<Vec<PathBuf>, PathSafetyError> {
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

fn inspect_chromium(browser: &str, root: &Path, is_running: bool) -> Vec<BrowserProfileReport> {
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
            is_running,
        });
    }
    reports
}

fn inspect_safari(home: &Path, is_running: bool) -> Vec<BrowserProfileReport> {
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
        is_running,
    }])
}

fn inspect_firefox(home: &Path, is_running: bool) -> Vec<BrowserProfileReport> {
    let root = home.join("Library/Caches/Firefox/Profiles");
    let support_root = home.join("Library/Application Support/Firefox/Profiles");
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    const FIREFOX_PERSISTENT_LEAVES: &[&str] = &[
        "cookies.sqlite",
        "places.sqlite",
        "logins.json",
        "key4.db",
        "formhistory.sqlite",
        "storage",
        "sessionstore-backups",
        "sessionstore.jsonlz4",
    ];
    let mut reports = Vec::new();
    for entry in entries.flatten() {
        let profile_dir = entry.path();
        if !profile_dir.is_dir() || is_symlink(&profile_dir) {
            continue;
        }
        let profile_name = entry.file_name().to_string_lossy().to_string();
        let caches = ["cache2", "startupCache", "shader-cache"]
            .into_iter()
            .map(|leaf| profile_dir.join(leaf))
            .filter(|path| path.is_dir() && !is_symlink(path))
            .collect::<Vec<_>>();
        let support_profile = support_root.join(&profile_name);
        let persistent = if support_profile.is_dir() && !is_symlink(&support_profile) {
            FIREFOX_PERSISTENT_LEAVES
                .iter()
                .map(|leaf| support_profile.join(leaf))
                .filter(|path| {
                    fs::symlink_metadata(path)
                        .map(|m| !m.file_type().is_symlink())
                        .unwrap_or(false)
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if caches.is_empty() && persistent.is_empty() {
            continue;
        }
        reports.push(BrowserProfileReport {
            browser: "Firefox".into(),
            profile: profile_name,
            cache_bytes: caches.iter().map(|path| size_of(path, None)).sum(),
            persistent_bytes: persistent.iter().map(|path| size_of(path, None)).sum(),
            cache_paths: to_cache_entries(caches),
            persistent_paths: to_strings(persistent),
            is_running,
        });
    }
    reports
}

fn browser_process_running(system: &System, app_bundle_name: &str, process_name: &str) -> bool {
    let bundle_marker = format!("/{app_bundle_name}.app/Contents/");
    system.processes().values().any(|proc_| {
        let name = proc_.name().to_string_lossy();
        let exe = proc_
            .exe()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        name.eq_ignore_ascii_case(process_name) || exe.contains(&bundle_marker)
    })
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
