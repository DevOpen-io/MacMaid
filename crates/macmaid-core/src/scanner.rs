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

/// A `/private/tmp` entry younger than this may still belong to running work (a clone, a build or
/// a download), so the temporary-file sweep leaves it alone.
pub const TEMP_MIN_AGE: Duration = Duration::from_secs(3 * 86400);

/// The only Homebrew executables Smart Clean may run, and only as `brew cleanup`.
pub const BREW_EXECUTABLES: &[&str] = &["/opt/homebrew/bin/brew", "/usr/local/bin/brew"];

/// `~/Library/Caches` children the generic user-cache sweep never offers.
///
/// Some of them hold state that is not regenerable (IDE local history, Poetry virtual
/// environments, Deno local storage), some are browser caches that are only cleaned through the
/// browser inventory with the browser closed, and some are developer caches that have their own
/// reviewed section. Matching is case-insensitive because APFS names are.
const USER_CACHE_SWEEP_EXCLUDED: &[&str] = &[
    "cloudkit",
    "geoservices",
    "passkit",
    "familycircle",
    "addressbook",
    "calendar",
    "contacts",
    "jetbrains",
    "google",
    "pypoetry",
    "deno",
    "pip",
    "firefox",
    "mozilla",
    "bravesoftware",
    "microsoft edge",
    "chromium",
    "com.apple.safari",
];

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

                        // Skip internal Apple caches, caches that hold real state and caches that
                        // have their own reviewed cleanup route.
                        if !is_user_cache_sweep_candidate(&name) {
                            continue;
                        }
                        if self.config.is_protected(&path).unwrap_or(true)
                            || self.safety.validate_deletion_path(&path).is_err()
                            || self.safety.allowed_roots.contains(&path)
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
                        "Permanently deletes the items in Trash; each item is listed for review",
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
                        if !is_old_enough_for_temp_cleanup(&meta) {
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

        if let Some(brew) = which("brew").filter(|brew| {
            validate_brew_cleanup_command(&brew.to_string_lossy(), &["cleanup".to_string()]).is_ok()
        }) {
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

/// Whether a direct child of `~/Library/Caches` may be offered by the generic user-cache sweep.
pub fn is_user_cache_sweep_candidate(name: &str) -> bool {
    let lower = name.to_lowercase();
    !lower.starts_with("com.apple.") && !USER_CACHE_SWEEP_EXCLUDED.contains(&lower.as_str())
}

/// Whether a `/private/tmp` entry is old enough that no running work is likely to own it.
fn is_old_enough_for_temp_cleanup(meta: &fs::Metadata) -> bool {
    meta.modified()
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age >= TEMP_MIN_AGE)
}

/// The only manager command Smart Clean runs: `brew cleanup` from a standard Homebrew prefix.
///
/// A pure check, so a test can prove the refusal without ever starting a process.
pub fn validate_brew_cleanup_command(executable: &str, arguments: &[String]) -> Result<(), String> {
    if !BREW_EXECUTABLES.contains(&executable) {
        return Err(format!("Unrecognized cleanup command: {executable}"));
    }
    if arguments != ["cleanup"] {
        return Err(format!(
            "Unrecognized cleanup command arguments: {}",
            arguments.join(" ")
        ));
    }
    Ok(())
}

/// Check one Smart Clean item against the rule of the scanner that produced it.
///
/// Execution and staging both run this, so an item that was forged, edited or became stale
/// (another location, another action, a cache that is now excluded) is refused instead of being
/// handed to the generic cleaner, whose allowlist is wider than any single scanner.
pub fn revalidate_cleanup_item(item: &CleanupItem) -> Result<(), String> {
    revalidate_cleanup_items(std::slice::from_ref(item))
        .pop()
        .unwrap_or_else(|| Err("no item to revalidate".into()))
}

/// [`revalidate_cleanup_item`] for a whole batch, reading the browser inventory at most once.
pub fn revalidate_cleanup_items(items: &[CleanupItem]) -> Vec<Result<(), String>> {
    let mut browser_inventory = None;
    items
        .iter()
        .map(|item| revalidate_with(item, &mut browser_inventory))
        .collect()
}

fn revalidate_with(
    item: &CleanupItem,
    browser_inventory: &mut Option<std::collections::HashSet<PathBuf>>,
) -> Result<(), String> {
    use crate::models::ActionType;

    let home = dirs_home()
        .and_then(|home| PathSafety::lexical(home).ok())
        .ok_or("Home directory unavailable")?;
    let path = match &item.path {
        Some(path) => Some(PathSafety::lexical(path).map_err(|error| error.to_string())?),
        None => None,
    };
    let kind = item.action.kind;
    let parent_is = |root: PathBuf| path.as_deref().and_then(Path::parent) == Some(root.as_path());
    let name = path
        .as_deref()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();

    let accepted = match item.category {
        CleanupCategory::UserCaches => {
            kind == ActionType::RemovePath
                && parent_is(home.join("Library/Caches"))
                && is_user_cache_sweep_candidate(&name)
        }
        CleanupCategory::Logs => {
            (kind == ActionType::RemovePath && parent_is(home.join("Library/Logs")))
                || (kind == ActionType::RemoveChildren
                    && path.as_deref() == Some(home.join("Library/DiagnosticReports").as_path()))
        }
        CleanupCategory::AppCaches => {
            kind == ActionType::RemovePath
                && parent_is(home.join("Library/Saved Application State"))
        }
        CleanupCategory::BrowserCaches => {
            kind == ActionType::RemoveChildren
                && path.as_ref().is_some_and(|path| {
                    let known = browser_inventory
                        .get_or_insert_with(BrowserStorageInspector::known_cache_paths);
                    BrowserStorageInspector::validate_cache_paths_against(
                        known,
                        std::slice::from_ref(path),
                    )
                    .is_ok()
                })
        }
        CleanupCategory::Installers => {
            let lower = name.to_lowercase();
            kind == ActionType::MoveToTrash
                && (parent_is(home.join("Downloads")) || parent_is(home.join("Desktop")))
                && (lower.ends_with(".dmg") || lower.ends_with(".pkg") || lower.ends_with(".iso"))
        }
        CleanupCategory::Developer | CleanupCategory::PackageManagers => match kind {
            ActionType::RemoveChildren => path.as_ref().is_some_and(|path| {
                DeveloperStorageCenter::cleanable_section_paths().contains(path)
                    && DeveloperStorageCenter::validate_developer_path(path).is_ok()
            }),
            ActionType::Command => {
                return validate_brew_cleanup_command(
                    item.action.executable.as_deref().unwrap_or_default(),
                    &item.action.arguments,
                );
            }
            _ => false,
        },
        CleanupCategory::Trash => kind == ActionType::RemovePath && parent_is(home.join(".Trash")),
        CleanupCategory::Temporary => {
            kind == ActionType::RemovePath
                && parent_is(PathBuf::from("/private/tmp"))
                && path
                    .as_deref()
                    .and_then(|path| fs::symlink_metadata(path).ok())
                    .is_some_and(|meta| is_old_enough_for_temp_cleanup(&meta))
        }
    };
    if accepted {
        Ok(())
    } else {
        Err("item no longer matches what its scan would offer; rescan and review again".into())
    }
}
