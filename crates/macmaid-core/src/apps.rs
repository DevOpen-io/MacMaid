use plist::Value;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};

use crate::cancellation::CancellationToken;
use crate::cleaner::Cleaner;
use crate::safety::dirs_home;
use crate::system::{run_command, size_of, which};

/// Automated application uninstall is unavailable: no supported route proves which package manager
/// owns a bundle. A `brew list --cask` name match is a heuristic, and neither a missing `brew`
/// binary nor an absent cask match proves that a bundle is unmanaged, so guessing could remove
/// files MacMaid does not own. The constant only tells the desktop view that the action cannot be
/// offered; [`ApplicationManager::uninstall_app`] and
/// [`crate::operations::OperationService::stage_uninstall`] refuse regardless of its value.
pub const AUTOMATED_UNINSTALL_AVAILABLE: bool = false;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApplication {
    pub name: String,
    pub path: String,
    pub bundle_id: String,
    pub version: String,
    pub bytes: u64,
    pub brew_cask: Option<String>,
    pub is_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppComponent {
    pub label: String,
    pub path: String,
    pub bytes: u64,
    pub risk: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallOutcome {
    pub bundle_removed: bool,
    pub components_removed: usize,
    pub trashed_bytes: u64,
    pub failed: usize,
    pub details: Vec<String>,
}

pub struct ApplicationManager;

impl ApplicationManager {
    /// The refusal every automated uninstall route returns before it touches the filesystem.
    pub fn automated_uninstall_refusal(app_name: &str) -> String {
        format!(
            "MacMaid cannot prove which package manager owns {app_name}, so it will not remove the application automatically; nothing was removed"
        )
    }

    pub fn valid_bundle_id(value: &str) -> bool {
        let parts: Vec<&str> = value.split('.').collect();
        parts.len() >= 2
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .next()
                        .map(|c| c.is_alphanumeric())
                        .unwrap_or(false)
                    && part
                        .chars()
                        .all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_')
            })
    }

    pub fn scan_applications(
        cancellation: Option<&CancellationToken>,
    ) -> Vec<InstalledApplication> {
        let mut apps = Vec::new();
        let home = dirs_home().unwrap_or_else(|| PathBuf::from("/Users/unknown"));
        let search_roots = [PathBuf::from("/Applications"), home.join("Applications")];

        let homebrew_casks = Self::detect_homebrew_casks();
        let running_processes = Self::running_process_snapshot();

        for root in &search_roots {
            if !root.exists() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(root) {
                for entry in entries.flatten() {
                    if let Some(token) = cancellation {
                        if token.is_cancelled() {
                            return apps;
                        }
                    }

                    let path = entry.path();
                    if path.is_dir() && path.extension().map(|e| e == "app").unwrap_or(false) {
                        if let Some(mut app) =
                            Self::inspect_app_bundle(&path, &homebrew_casks, cancellation)
                        {
                            let bundle_prefix = format!("{}/Contents/", app.path);
                            app.is_running = running_processes.iter().any(|(name, executable)| {
                                executable.starts_with(&bundle_prefix)
                                    || name.eq_ignore_ascii_case(&app.name)
                            });
                            apps.push(app);
                        }
                    }
                }
            }
        }

        apps.sort_by_key(|a| a.name.to_lowercase());
        apps
    }

    fn inspect_app_bundle(
        path: &Path,
        casks: &HashSet<String>,
        cancellation: Option<&CancellationToken>,
    ) -> Option<InstalledApplication> {
        let info_plist = path.join("Contents/Info.plist");
        if !info_plist.exists() {
            return None;
        }

        let plist_val = Value::from_file(&info_plist).ok()?;
        let dict = plist_val.as_dictionary()?;

        let bundle_id = dict
            .get("CFBundleIdentifier")
            .and_then(|v| v.as_string())
            .unwrap_or_default()
            .to_string();
        if !Self::valid_bundle_id(&bundle_id) || bundle_id.starts_with("com.apple.") {
            return None;
        }

        let name = dict
            .get("CFBundleDisplayName")
            .or_else(|| dict.get("CFBundleName"))
            .and_then(|v| v.as_string())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
            });

        let version = dict
            .get("CFBundleShortVersionString")
            .or_else(|| dict.get("CFBundleVersion"))
            .and_then(|v| v.as_string())
            .unwrap_or("")
            .to_string();

        let bytes = size_of(path, cancellation);

        // Check if bundle stem or name matches any homebrew cask
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let normalized_stem = normalize_app_key(&stem);
        let cask_match = casks
            .iter()
            .find(|cask| normalize_app_key(cask) == normalized_stem)
            .cloned();

        Some(InstalledApplication {
            name,
            path: path.to_string_lossy().to_string(),
            bundle_id,
            version,
            bytes,
            brew_cask: cask_match,
            is_running: false,
        })
    }

    fn running_process_snapshot() -> Vec<(String, String)> {
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::All, true);
        system
            .processes()
            .values()
            .map(|process| {
                (
                    process.name().to_string_lossy().to_string(),
                    process
                        .exe()
                        .map(|path| path.to_string_lossy().to_string())
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    fn detect_homebrew_casks() -> HashSet<String> {
        let mut casks = HashSet::new();
        if let Some(brew) = which("brew") {
            let res = run_command(
                &brew.to_string_lossy(),
                &["list", "--cask"],
                Duration::from_secs(10),
                None,
            );
            if res.succeeded() {
                for line in res.stdout.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        casks.insert(trimmed.to_string());
                    }
                }
            }
        }
        casks
    }

    pub fn scan_app_components(bundle_id: &str) -> Vec<AppComponent> {
        let mut components = Vec::new();
        if !Self::valid_bundle_id(bundle_id) {
            return components;
        }

        let home = match dirs_home() {
            Some(h) => h,
            None => return components,
        };

        let patterns = [
            ("Cache", format!("Library/Caches/{bundle_id}"), "safe", true),
            ("Logs", format!("Library/Logs/{bundle_id}"), "safe", true),
            (
                "Saved State",
                format!("Library/Saved Application State/{bundle_id}.savedState"),
                "safe",
                true,
            ),
            (
                "Preferences",
                format!("Library/Preferences/{bundle_id}.plist"),
                "userData",
                false,
            ),
            (
                "Application Support",
                format!("Library/Application Support/{bundle_id}"),
                "userData",
                false,
            ),
            (
                "Container",
                format!("Library/Containers/{bundle_id}"),
                "userData",
                false,
            ),
            (
                "WebKit",
                format!("Library/WebKit/{bundle_id}"),
                "userData",
                false,
            ),
            (
                "HTTP Storage",
                format!("Library/HTTPStorages/{bundle_id}"),
                "userData",
                false,
            ),
        ];

        for (label, subpath, risk, selected) in patterns {
            let target = home.join(subpath);
            if target.exists() {
                let bytes = size_of(&target, None);
                components.push(AppComponent {
                    label: label.into(),
                    path: target.to_string_lossy().to_string(),
                    bytes,
                    risk: risk.into(),
                    selected,
                });
            }
        }

        components
    }

    pub fn validate_app_bundle(
        raw: &Path,
        app: &InstalledApplication,
    ) -> Result<PathBuf, crate::safety::PathSafetyError> {
        let path = crate::safety::PathSafety::lexical(raw)?;
        let home = dirs_home().ok_or_else(|| {
            crate::safety::PathSafetyError::EmptyOrSuspicious("no home directory".into())
        })?;
        let roots = [PathBuf::from("/Applications"), home.join("Applications")];
        if !roots
            .iter()
            .any(|root| path.parent() == Some(root.as_path()))
            || path.extension().is_none_or(|extension| extension != "app")
        {
            return Err(crate::safety::PathSafetyError::OutsideCleanupRoots(path));
        }
        if app.bundle_id.starts_with("com.apple.") || !Self::valid_bundle_id(&app.bundle_id) {
            return Err(crate::safety::PathSafetyError::EmptyOrSuspicious(
                "Apple or unidentified applications cannot be removed".into(),
            ));
        }
        crate::safety::PathSafety::reject_symlink_ancestors(&path)?;
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| crate::safety::PathSafetyError::TargetUnavailable(path.clone()))?;
        let uid = unsafe { libc::getuid() };
        if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
            return Err(crate::safety::PathSafetyError::NotOwnedByCurrentUser(path));
        }
        let actual_id = read_bundle_id(&path)
            .ok_or_else(|| crate::safety::PathSafetyError::TargetUnavailable(path.clone()))?;
        if actual_id != app.bundle_id {
            return Err(crate::safety::PathSafetyError::EmptyOrSuspicious(
                "application bundle identity changed".into(),
            ));
        }
        Ok(path)
    }

    pub fn validate_app_component(raw: &Path) -> Result<PathBuf, crate::safety::PathSafetyError> {
        let path = crate::safety::PathSafety::lexical(raw)?;
        let home = dirs_home().ok_or_else(|| {
            crate::safety::PathSafetyError::EmptyOrSuspicious("no home directory".into())
        })?;
        let library = home.join("Library");
        let allowed_subdirs = [
            library.join("Caches"),
            library.join("Application Support"),
            library.join("Containers"),
            library.join("WebKit"),
            library.join("Preferences"),
            library.join("Saved Application State"),
            library.join("HTTPStorages"),
            library.join("Logs"),
        ];
        if !allowed_subdirs
            .iter()
            .any(|sub| path.starts_with(sub) && path != *sub)
        {
            return Err(crate::safety::PathSafetyError::OutsideCleanupRoots(path));
        }
        crate::safety::PathSafety::reject_symlink_ancestors(&path)?;
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| crate::safety::PathSafetyError::TargetUnavailable(path.clone()))?;
        let uid = unsafe { libc::getuid() };
        if meta.file_type().is_symlink() || meta.uid() != uid {
            return Err(crate::safety::PathSafetyError::NotOwnedByCurrentUser(path));
        }
        Ok(path)
    }

    /// Automated bundle removal stays fail-closed. A package-manager guess would either run a
    /// manager command for a bundle the manager does not own, or move a managed bundle to Trash,
    /// so this refuses before any manager command or Trash move, and never falls back from one to
    /// the other. Read-only inventory and inspection stay available.
    pub fn uninstall_app(
        app: &InstalledApplication,
        _selected_components: &[AppComponent],
        _allow_user_data: bool,
        _cleaner: &Cleaner,
    ) -> Result<UninstallOutcome, String> {
        Err(Self::automated_uninstall_refusal(&app.name))
    }
}

fn normalize_app_key(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn read_bundle_id(bundle: &Path) -> Option<String> {
    let plist = Value::from_file(bundle.join("Contents/Info.plist")).ok()?;
    plist
        .as_dictionary()?
        .get("CFBundleIdentifier")?
        .as_string()
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::normalize_app_key;

    #[test]
    fn cask_names_match_human_app_names() {
        assert_eq!(
            normalize_app_key("google-chrome"),
            normalize_app_key("Google Chrome")
        );
        assert_eq!(
            normalize_app_key("visual-studio-code"),
            normalize_app_key("Visual Studio Code")
        );
    }
}
