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
use crate::system::{brew_executable, run_command, size_of};

/// How a bundle is owned, established from evidence rather than a name guess.
///
/// - `Homebrew` requires the installed cask to declare this exact `.app` artifact, so removal is a
///   manager command and never a raw recursive delete.
/// - `Package` is a bundle owned by a pkg receipt; macOS has no supported uninstall for it, so
///   removal is refused.
/// - `AppStore` is a self-contained bundle with an App Store receipt; macOS removes those by
///   moving the bundle to the Trash.
/// - `Unmanaged` is a user-owned bundle with no manager or receipt claiming it.
/// - `Unknown` means ownership could not be established; the operation fails closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", tag = "kind", content = "detail")]
pub enum AppOwnership {
    #[default]
    Unmanaged,
    AppStore,
    Homebrew {
        token: String,
    },
    Package {
        id: String,
    },
    Unknown,
}

impl AppOwnership {
    /// Whether a reviewed uninstall route exists for this bundle.
    pub fn uninstall_supported(&self) -> bool {
        matches!(
            self,
            Self::Unmanaged | Self::AppStore | Self::Homebrew { .. }
        )
    }

    /// Whether removal runs through the owning package manager instead of the Trash.
    pub fn uses_manager(&self) -> bool {
        matches!(self, Self::Homebrew { .. })
    }
}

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
    #[serde(default)]
    pub ownership: AppOwnership,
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

        let (homebrew_casks, cask_app_map) = Self::detect_homebrew_casks();
        let brew_binary = brew_executable();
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
                        if let Some(mut app) = Self::inspect_app_bundle(
                            &path,
                            &homebrew_casks,
                            &cask_app_map,
                            brew_binary.as_deref(),
                            cancellation,
                        ) {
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
        cask_apps: &std::collections::HashMap<String, String>,
        brew: Option<&Path>,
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
        let bundle_file = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let cask_match = cask_apps.get(&bundle_file).cloned().or_else(|| {
            casks
                .iter()
                .find(|cask| normalize_app_key(cask) == normalized_stem)
                .cloned()
        });

        let ownership = Self::detect_ownership(path, cask_match.as_deref(), cask_apps, brew);
        Some(InstalledApplication {
            name,
            path: path.to_string_lossy().to_string(),
            bundle_id,
            version,
            bytes,
            brew_cask: cask_match,
            is_running: false,
            ownership,
        })
    }

    /// Establish ownership from evidence. A missing tool or any ambiguity becomes `Unknown`, which
    /// never unlocks removal.
    fn detect_ownership(
        bundle: &Path,
        cask: Option<&str>,
        cask_apps: &std::collections::HashMap<String, String>,
        brew: Option<&Path>,
    ) -> AppOwnership {
        if bundle.join("Contents/_MASReceipt/receipt").is_file() {
            return AppOwnership::AppStore;
        }
        let file_name = bundle
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        // A listing that already declares this artifact proves ownership without a second query.
        if let Some(token) = cask_apps.get(&file_name.to_lowercase()) {
            return AppOwnership::Homebrew {
                token: token.clone(),
            };
        }
        if let (Some(token), Some(brew)) = (cask, brew) {
            if Self::cask_declares_app(brew, token, &file_name) {
                return AppOwnership::Homebrew {
                    token: token.to_string(),
                };
            }
        }
        match package_owner(bundle) {
            Ok(Some(id)) => AppOwnership::Package { id },
            Ok(None) => AppOwnership::Unmanaged,
            // A query that could not run proves nothing, and an unproven bundle is never removed.
            Err(()) => AppOwnership::Unknown,
        }
    }

    /// Ask the owning cask whether it installs this exact `.app` file name. A name match alone is
    /// not enough: the manager must declare the artifact.
    fn cask_declares_app(brew: &Path, token: &str, file_name: &str) -> bool {
        if !valid_cask_token(token) {
            return false;
        }
        let res = run_command(
            &brew.to_string_lossy(),
            &["info", "--cask", "--json=v2", token],
            Duration::from_secs(20),
            None,
        );
        res.succeeded() && brew_json_declares_app(&res.stdout, token, file_name)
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

    /// Installed cask tokens, plus the `.app` artifact map when the listing exposes one. The map
    /// lets a cask whose token does not resemble its app name still prove ownership.
    fn detect_homebrew_casks() -> (HashSet<String>, std::collections::HashMap<String, String>) {
        let mut casks = HashSet::new();
        let mut app_map = std::collections::HashMap::new();
        if let Some(brew) = brew_executable() {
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
            let detailed = run_command(
                &brew.to_string_lossy(),
                &["list", "--cask", "--json=v2"],
                Duration::from_secs(20),
                None,
            );
            if detailed.succeeded() {
                app_map = brew_list_json_app_map(&detailed.stdout);
            }
        }
        (casks, app_map)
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

    /// Re-establish ownership right before a plan is staged or executed. A bundle whose manager
    /// claim disappeared (or appeared) between scan and execution is never removed on the old
    /// decision.
    pub fn verify_ownership(app: &InstalledApplication) -> AppOwnership {
        let brew_binary = brew_executable();
        let (_, cask_apps) = Self::detect_homebrew_casks();
        Self::detect_ownership(
            Path::new(&app.path),
            app.brew_cask.as_deref(),
            &cask_apps,
            brew_binary.as_deref(),
        )
    }

    /// Whether the bundle is still running. A running bundle is never removed.
    pub fn application_is_running(app: &InstalledApplication) -> bool {
        let prefix = format!("{}/Contents/", app.path);
        Self::running_process_snapshot()
            .iter()
            .any(|(name, executable)| {
                executable.starts_with(&prefix) || name.eq_ignore_ascii_case(&app.name)
            })
    }

    /// Removal is only ever performed by [`crate::operations::OperationService`], which stages a
    /// review plan and consumes a single-use token. This entry point refuses and explains why.
    pub fn uninstall_app(
        app: &InstalledApplication,
        _selected_components: &[AppComponent],
        _allow_user_data: bool,
        _cleaner: &Cleaner,
    ) -> Result<UninstallOutcome, String> {
        Err(Self::uninstall_refusal(app))
    }

    /// The exact reason an application cannot be removed automatically, or a pointer to the
    /// reviewed path when it can.
    pub fn uninstall_refusal(app: &InstalledApplication) -> String {
        match &app.ownership {
            AppOwnership::Package { id } => format!(
                "{} was installed by the package {id}. macOS records the receipt but offers no uninstall for it, so MacMaid will not remove the bundle behind the package manager's back",
                app.name
            ),
            AppOwnership::Unknown => format!(
                "MacMaid could not verify how {} was installed, so it will not remove it",
                app.name
            ),
            _ => format!(
                "{} can only be removed through a reviewed uninstall plan; nothing was removed",
                app.name
            ),
        }
    }
}

/// Cask tokens are restricted to a safe character set before they reach a command line.
pub fn valid_cask_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 128
        && token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '@' | '+'))
}

/// `brew info --cask --json=v2 <token>` declares the artifacts it installs. Ownership is proven
/// only when an `app` artifact's file name equals the installed bundle's file name.
pub fn brew_json_declares_app(json: &str, token: &str, file_name: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return false;
    };
    let Some(casks) = value.get("casks").and_then(|value| value.as_array()) else {
        return false;
    };
    casks.iter().any(|cask| {
        let cask_token = cask.get("token").and_then(|value| value.as_str());
        if cask_token != Some(token) {
            return false;
        }
        cask.get("artifacts")
            .and_then(|value| value.as_array())
            .is_some_and(|artifacts| {
                artifacts.iter().any(|artifact| {
                    artifact
                        .get("app")
                        .and_then(|value| value.as_array())
                        .is_some_and(|targets| {
                            targets
                                .iter()
                                .filter_map(|target| target.as_str())
                                .any(|target| {
                                    let declared = Path::new(target)
                                        .file_name()
                                        .map(|name| name.to_string_lossy().to_string())
                                        .unwrap_or_default();
                                    declared.eq_ignore_ascii_case(file_name)
                                })
                        })
                })
            })
    })
}

/// Map every `.app` artifact an installed-cask listing declares to its owning token.
pub fn brew_list_json_app_map(json: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return map;
    };
    let Some(casks) = value.get("casks").and_then(|value| value.as_array()) else {
        return map;
    };
    for cask in casks {
        let Some(token) = cask.get("token").and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(artifacts) = cask.get("artifacts").and_then(|value| value.as_array()) else {
            continue;
        };
        for artifact in artifacts {
            let Some(targets) = artifact.get("app").and_then(|value| value.as_array()) else {
                continue;
            };
            for target in targets.iter().filter_map(|target| target.as_str()) {
                let declared = Path::new(target)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if !declared.is_empty() {
                    map.entry(declared).or_insert_with(|| token.to_string());
                }
            }
        }
    }
    map
}

/// `pkgutil --file-info <bundle>` names the package that installed the path, when one did.
pub fn parse_pkgutil_owner(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        let (key, value) = line.trim().split_once(':')?;
        (key.trim() == "pkgid" && !value.trim().is_empty()).then(|| value.trim().to_string())
    })
}

/// True ownership evidence: `Ok(Some(id))` for a package-owned path, `Ok(None)` for a path no
/// receipt claims, and `Err(())` when the query itself could not run.
fn package_owner(bundle: &Path) -> Result<Option<String>, ()> {
    let res = run_command(
        "/usr/sbin/pkgutil",
        &["--file-info", &bundle.to_string_lossy()],
        Duration::from_secs(10),
        None,
    );
    if !res.succeeded() {
        return Err(());
    }
    Ok(parse_pkgutil_owner(&res.stdout))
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
    use super::{
        brew_json_declares_app, brew_list_json_app_map, normalize_app_key, parse_pkgutil_owner,
        valid_cask_token,
    };

    #[test]
    fn cask_artifact_must_match_the_bundle_file_name() {
        let json = r#"{"casks":[{"token":"google-chrome","artifacts":[{"app":["Google Chrome.app"]},{"binary":["Google Chrome"]}]}]}"#;
        assert!(brew_json_declares_app(
            json,
            "google-chrome",
            "Google Chrome.app"
        ));
        assert!(!brew_json_declares_app(
            json,
            "google-chrome",
            "Chromium.app"
        ));
        assert!(!brew_json_declares_app(
            json,
            "other-cask",
            "Google Chrome.app"
        ));
        assert!(!brew_json_declares_app(
            "not json",
            "google-chrome",
            "Google Chrome.app"
        ));
    }

    #[test]
    fn a_cask_listing_maps_artifact_names_to_tokens() {
        let json = r#"{"casks":[{"token":"iterm2","artifacts":[{"app":["iTerm.app"]}]},{"token":"google-chrome","artifacts":[{"app":["Google Chrome.app"]}]},{"token":"no-artifact"}]}"#;
        let map = brew_list_json_app_map(json);
        assert_eq!(map.get("iterm.app").map(String::as_str), Some("iterm2"));
        assert_eq!(
            map.get("google chrome.app").map(String::as_str),
            Some("google-chrome")
        );
        assert!(!map.contains_key("no-artifact"));
    }

    #[test]
    fn pkgutil_output_names_the_owning_package() {
        let owned = "volume: /\npath: /Applications/Foo.app\npkgid: com.vendor.foo\n";
        assert_eq!(
            parse_pkgutil_owner(owned),
            Some("com.vendor.foo".to_string())
        );
        let unowned = "volume: /\npath: /Applications/Foo.app\n";
        assert_eq!(parse_pkgutil_owner(unowned), None);
    }

    #[test]
    fn cask_tokens_cannot_carry_a_command_line() {
        for token in ["google-chrome", "font-fira-code", "1password@beta"] {
            assert!(valid_cask_token(token), "{token} must be accepted");
        }
        for token in ["", "google chrome", "x; rm -rf /", "$(whoami)", "a\nb"] {
            assert!(!valid_cask_token(token), "{token} must be rejected");
        }
    }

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
