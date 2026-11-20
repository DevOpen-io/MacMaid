use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::browser_storage::BrowserStorageInspector;
use crate::cancellation::CancellationToken;
use crate::config::Config;
use crate::developer::DeveloperStorageCenter;
use crate::models::{
    CleanupAction, CleanupCategory, CleanupItem, CleanupProfile, RiskLevel, ScanResult,
};
use crate::safety::{dirs_home, PathSafety};
use crate::system::{size_of, which};

const MIN_CACHE_BYTES: u64 = 1024;
const MIN_LOG_BYTES: u64 = 512 * 1024;

#[derive(Default)]
pub struct Scanner {
    pub config: Config,
    pub safety: PathSafety,
}

impl Scanner {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            safety: PathSafety::default(),
        }
    }

    pub fn scan<F>(
        &self,
        profile: CleanupProfile,
        include_trash: bool,
        include_system_temp: bool,
        cancellation: Option<&CancellationToken>,
        mut progress: F,
    ) -> ScanResult
    where
        F: FnMut(usize, &str, &str),
    {
        let mut items = Vec::new();
        let mut notes = Vec::new();
        let mut issues = Vec::new();
        let home = match dirs_home() {
            Some(h) => h,
            None => {
                return ScanResult {
                    items: Vec::new(),
                    notes: vec!["Home directory not found".into()],
                    status: "failed".into(),
                    issues: vec!["Home directory unavailable".into()],
                }
            }
        };

        let max_risk = profile.maximum_risk();
        let uid = unsafe { libc::getuid() };

        // 1. User Caches
        progress(10, "Scanning User Caches", "~/Library/Caches");
        let caches_dir = home.join("Library/Caches");
        if caches_dir.exists() {
            match fs::read_dir(&caches_dir) {
                Ok(entries) => {
                    for entry in entries.flatten() {
                        if cancellation.is_some_and(CancellationToken::is_cancelled) {
                            return ScanResult {
                                items,
                                notes,
                                status: "cancelled".into(),
                                issues,
                            };
                        }
                        let path = entry.path();
                        let Ok(meta) = fs::symlink_metadata(&path) else {
                            continue;
                        };
                        if meta.file_type().is_symlink() || meta.uid() != uid {
                            continue;
                        }
                        let name = entry.file_name().to_string_lossy().to_string();

                        // Skip internal Apple caches that should not be deleted blindly.
                        if name.starts_with("com.apple.")
                            || matches!(
                                name.as_str(),
                                "CloudKit"
                                    | "GeoServices"
                                    | "PassKit"
                                    | "FamilyCircle"
                                    | "AddressBook"
                                    | "Calendar"
                                    | "Contacts"
                            )
                        {
                            continue;
                        }
                        if self.config.is_protected(&path).unwrap_or(true)
                            || self.safety.validate_deletion_path(&path).is_err()
                        {
                            continue;
                        }

                        let bytes = size_of(&path, cancellation);
                        if bytes > MIN_CACHE_BYTES {
                            items.push(CleanupItem::new(
                                CleanupCategory::UserCaches,
                                name,
                                Some(path),
                                bytes,
                                RiskLevel::Safe,
                                "User application cache",
                                CleanupAction::remove_path(),
                            ));
                        }
                    }
                }
                Err(error) => {
                    issues.push(format!("Could not read {}: {error}", caches_dir.display()));
                }
            }
        }

        // 2. Logs & Diagnostic Reports
        progress(25, "Scanning Logs & Diagnostics", "~/Library/Logs");
        let logs_dir = home.join("Library/Logs");
        if logs_dir.exists() {
            match fs::read_dir(&logs_dir) {
                Ok(entries) => {
                    for entry in entries.flatten() {
                        if cancellation.is_some_and(CancellationToken::is_cancelled) {
                            return ScanResult {
                                items,
                                notes,
                                status: "cancelled".into(),
                                issues,
                            };
                        }
                        let path = entry.path();
                        let Ok(meta) = fs::symlink_metadata(&path) else {
                            continue;
                        };
                        if meta.file_type().is_symlink() || meta.uid() != uid {
                            continue;
                        }
                        if self.config.is_protected(&path).unwrap_or(true)
                            || self.safety.validate_deletion_path(&path).is_err()
                        {
                            continue;
                        }
                        let bytes = size_of(&path, cancellation);
                        if bytes > MIN_LOG_BYTES {
                            items.push(CleanupItem::new(
                                CleanupCategory::Logs,
                                entry.file_name().to_string_lossy().to_string(),
                                Some(path),
                                bytes,
                                RiskLevel::Safe,
                                "Application and system log file",
                                CleanupAction::remove_path(),
                            ));
                        }
                    }
                }
                Err(error) => {
                    issues.push(format!("Could not read {}: {error}", logs_dir.display()));
                }
            }
        }

        let diag_dir = home.join("Library/DiagnosticReports");
        if diag_dir.exists() {
            let bytes = size_of(&diag_dir, cancellation);
            if bytes > 0 && !self.config.is_protected(&diag_dir).unwrap_or(true) {
                items.push(CleanupItem::new(
                    CleanupCategory::Logs,
                    "Diagnostic Reports",
                    Some(diag_dir),
                    bytes,
                    RiskLevel::Safe,
                    "Crash logs and diagnostic dumps",
                    CleanupAction::remove_children(),
                ));
            }
        }

        // 3. Saved Application State
        progress(
            40,
            "Scanning Saved Application State",
            "~/Library/Saved Application State",
        );
        let saved_state = home.join("Library/Saved Application State");
        if saved_state.exists() {
            if let Ok(entries) = fs::read_dir(&saved_state) {
                for entry in entries.flatten() {
                    if cancellation.is_some_and(CancellationToken::is_cancelled) {
                        return ScanResult {
                            items,
                            notes,
                            status: "cancelled".into(),
                            issues,
                        };
                    }
                    let path = entry.path();
                    let Ok(meta) = fs::symlink_metadata(&path) else {
                        continue;
                    };
                    if meta.file_type().is_symlink() || meta.uid() != uid {
                        continue;
                    }
                    if self.config.is_protected(&path).unwrap_or(true) {
                        continue;
                    }
                    if self.safety.validate_deletion_path(&path).is_err() {
                        continue;
                    }
                    let bytes = size_of(&path, cancellation);
                    if bytes > 100 * 1024 {
                        items.push(CleanupItem::new(
                            CleanupCategory::AppCaches,
                            entry.file_name().to_string_lossy().to_string(),
                            Some(path),
                            bytes,
                            RiskLevel::Moderate,
                            "Window state and saved application data",
                            CleanupAction::remove_path(),
                        ));
                    }
                }
            }
        }

        // 4. Browser Caches
        progress(55, "Scanning Browser Caches", "Browsers");
        self.scan_browser_caches(&mut items, cancellation);

        // 5. Old installers are recoverable through Trash and only appear in
        // profiles that explicitly allow moderate-risk cleanup.
        if max_risk >= RiskLevel::Moderate {
            progress(62, "Scanning Installer Files", "Downloads and Desktop");
            for item in scan_installers(30) {
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return ScanResult {
                        items,
                        notes,
                        status: "cancelled".into(),
                        issues: vec![],
                    };
                }
                if !self
                    .config
                    .is_protected(item.path.as_deref().unwrap_or(Path::new("")))
                    .unwrap_or(true)
                {
                    items.push(item);
                }
            }
        }

        // 6. Developer Storage (if profile includes developer)
        if profile.includes_developer() {
            progress(70, "Scanning Developer Tools", "Xcode, Cargo, Node, etc.");
            self.scan_developer_caches(&mut items, cancellation);
        }

        // 6. Trash
        if include_trash || profile == CleanupProfile::Aggressive {
            progress(85, "Scanning Trash", "~/.Trash");
            let trash_dir = home.join(".Trash");
            if trash_dir.exists() {
                let bytes = size_of(&trash_dir, cancellation);
                if bytes > 0 && !self.config.is_protected(&trash_dir).unwrap_or(true) {
                    items.push(CleanupItem::new(
                        CleanupCategory::Trash,
                        "Trash",
                        Some(trash_dir),
                        bytes,
                        RiskLevel::Aggressive,
                        "Permanently removes items already moved to Trash",
                        CleanupAction::remove_children(),
                    ));
                }
            }
        }

        // 7. Temporary files
        if include_system_temp {
            progress(95, "Scanning Temporary Files", "/private/tmp");
            let tmp = PathBuf::from("/private/tmp");
            if tmp.exists() {
                if let Ok(entries) = fs::read_dir(&tmp) {
                    for entry in entries.flatten() {
                        if cancellation.is_some_and(CancellationToken::is_cancelled) {
                            return ScanResult {
                                items,
                                notes,
                                status: "cancelled".into(),
                                issues,
                            };
                        }
                        let path = entry.path();
                        let Ok(meta) = fs::symlink_metadata(&path) else {
                            continue;
                        };
                        if meta.file_type().is_symlink()
                            || (!meta.is_file() && !meta.is_dir())
                            || meta.uid() != uid
                        {
                            continue;
                        }
                        let file_name = entry.file_name().to_string_lossy().to_string();
                        if file_name.starts_with("com.apple.") {
                            continue;
                        }
                        if self.config.is_protected(&path).unwrap_or(true) {
                            continue;
                        }
                        if self.safety.validate_deletion_path(&path).is_ok() {
                            let bytes = size_of(&path, cancellation);
                            if bytes > 1024 * 1024 {
                                items.push(CleanupItem::new(
                                    CleanupCategory::Temporary,
                                    file_name,
                                    Some(path),
                                    bytes,
                                    RiskLevel::Moderate,
                                    "System temporary directory item",
                                    CleanupAction::remove_path(),
                                ));
                            }
                        }
                    }
                }
            }
        }

        // Explicit Trash/temp inclusion is itself a deliberate scope decision.
        items.retain(|item| {
            item.risk <= max_risk
                || (include_trash && item.category == CleanupCategory::Trash)
                || (include_system_temp && item.category == CleanupCategory::Temporary)
        });

        progress(100, "Scan Complete", "");
        if !issues.is_empty() {
            notes.push(
                "Some cleanup locations could not be read. Grant Full Disk Access or review the listed issues."
                    .into(),
            );
        }

        ScanResult {
            status: if issues.is_empty() {
                "complete".into()
            } else {
                "partial".into()
            },
            items,
            notes,
            issues,
        }
    }

    pub fn scan_browser_caches(
        &self,
        items: &mut Vec<CleanupItem>,
        cancellation: Option<&CancellationToken>,
    ) {
        for report in BrowserStorageInspector::inspect() {
            for cache_entry in &report.cache_paths {
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return;
                }
                let path = PathBuf::from(&cache_entry.path);
                if self.config.is_protected(&path).unwrap_or(true)
                    || self.safety.validate_deletion_path(&path).is_err()
                {
                    continue;
                }
                let bytes = cache_entry.bytes;
                if bytes >= MIN_CACHE_BYTES {
                    let mut item = CleanupItem::new(
                        CleanupCategory::BrowserCaches,
                        format!(
                            "{} · {} · {}",
                            report.browser,
                            report.profile,
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        Some(path.clone()),
                        bytes,
                        RiskLevel::Safe,
                        "Disposable browser cache; cookies, sessions and site data are excluded",
                        CleanupAction::remove_children(),
                    );
                    if let Some(browser_app) =
                        BrowserStorageInspector::browser_process_for_cache_path(&path)
                    {
                        item = item.with_app_closed(browser_app);
                    }
                    items.push(item);
                }
            }
        }
    }

    fn scan_developer_caches(
        &self,
        items: &mut Vec<CleanupItem>,
        cancellation: Option<&CancellationToken>,
    ) {
        for section in DeveloperStorageCenter::scan_storage(cancellation) {
            let Some(path_string) = section.path else {
                continue;
            };
            if !section.cleanable || section.bytes < MIN_CACHE_BYTES {
                continue;
            }
            let path = PathBuf::from(path_string);
            if self.config.is_protected(&path).unwrap_or(true)
                || DeveloperStorageCenter::validate_developer_path(&path).is_err()
            {
                continue;
            }
            let category = if section.name.contains("Xcode")
                || section.name.contains("Simulator")
                || section.name.contains("Android")
            {
                CleanupCategory::Developer
            } else {
                CleanupCategory::PackageManagers
            };
            items.push(CleanupItem::new(
                category,
                section.name,
                Some(path),
                section.bytes,
                RiskLevel::Moderate,
                section.description,
                CleanupAction::remove_children(),
            ));
        }

        if let Some(brew) = which("brew") {
            items.push(CleanupItem::new(
                CleanupCategory::PackageManagers,
                "Homebrew Cleanup",
                None,
                0,
                RiskLevel::Safe,
                "Removes stale lockfiles and outdated downloads through Homebrew",
                CleanupAction::command(brew.to_string_lossy(), vec!["cleanup".into()]),
            ));
        }
    }
}

pub fn scan_installers(older_than_days: u64) -> Vec<CleanupItem> {
    let mut items = Vec::new();
    let home = match dirs_home() {
        Some(h) => h,
        None => return items,
    };
    let cutoff = SystemTime::now() - Duration::from_secs(older_than_days * 86400);

    for dir in [home.join("Downloads"), home.join("Desktop")] {
        if !dir.exists() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let is_installer =
                    name.ends_with(".dmg") || name.ends_with(".pkg") || name.ends_with(".iso");
                if !is_installer {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let allowed = if dir.ends_with("Downloads") {
                    PathSafety::validate_download_candidate(&path).is_ok()
                } else {
                    PathSafety::validate_trash_candidate(&path).is_ok()
                };
                if !allowed {
                    continue;
                }
                if let Ok(mtime) = meta.modified() {
                    if mtime <= cutoff {
                        items.push(CleanupItem::new(
                            CleanupCategory::Installers,
                            entry.file_name().to_string_lossy().to_string(),
                            Some(path),
                            meta.len(),
                            RiskLevel::Moderate,
                            "Older installer image (reversible Trash move)",
                            CleanupAction::move_to_trash(),
                        ));
                    }
                }
            }
        }
    }
    items
}
