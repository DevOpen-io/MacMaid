use std::collections::HashSet;
use std::fmt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSafetyError {
    EmptyOrSuspicious(String),
    ProtectedPath(PathBuf),
    OutsideCleanupRoots(PathBuf),
    SymlinkedAncestor(PathBuf),
    OutsideTrashRoots(PathBuf),
    ProtectedHomeAnchor(PathBuf),
    ProtectedLibraryContent(PathBuf),
    ProtectedBundle(PathBuf),
    NotOwnedByCurrentUser(PathBuf),
    TargetUnavailable(PathBuf),
}

impl fmt::Display for PathSafetyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOrSuspicious(msg) => write!(f, "empty or suspicious path: {msg}"),
            Self::ProtectedPath(p) => write!(f, "protected path: {}", p.display()),
            Self::OutsideCleanupRoots(p) => write!(f, "outside cleanup roots: {}", p.display()),
            Self::SymlinkedAncestor(p) => {
                write!(f, "symlinked ancestor is not allowed: {}", p.display())
            }
            Self::OutsideTrashRoots(p) => {
                write!(f, "outside Trash candidate roots: {}", p.display())
            }
            Self::ProtectedHomeAnchor(p) => write!(f, "protected home anchor: {}", p.display()),
            Self::ProtectedLibraryContent(p) => {
                write!(f, "protected Library content: {}", p.display())
            }
            Self::ProtectedBundle(p) => write!(f, "protected bundle/library: {}", p.display()),
            Self::NotOwnedByCurrentUser(p) => write!(
                f,
                "target is not owned by the current user: {}",
                p.display()
            ),
            Self::TargetUnavailable(p) => write!(f, "target is unavailable: {}", p.display()),
        }
    }
}

impl std::error::Error for PathSafetyError {}

pub struct PathSafety {
    pub hard_blocked: HashSet<PathBuf>,
    pub allowed_roots: Vec<PathBuf>,
}

impl Default for PathSafety {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl PathSafety {
    pub fn new(extra_allowed_roots: Vec<PathBuf>) -> Self {
        let hard_blocked: HashSet<PathBuf> = [
            "/",
            "/System",
            "/bin",
            "/sbin",
            "/usr",
            "/etc",
            "/var",
            "/private",
            "/Library",
            "/Applications",
            "/Users",
            "/Volumes",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();

        let allowed_roots = if let Some(home) = dirs_home() {
            let mut roots = vec![
                home.join("Library/Caches"),
                home.join("Library/Logs"),
                home.join("Library/DiagnosticReports"),
                home.join("Library/Saved Application State"),
                home.join("Library/Developer/Xcode/DerivedData"),
                home.join("Library/Developer/Xcode/iOS DeviceSupport"),
                home.join("Library/Developer/CoreSimulator/Caches"),
                home.join("Library/Caches/pip"),
                home.join("Library/Caches/pypoetry"),
                home.join(".cache/pip"),
                home.join(".cache/pypoetry"),
                home.join(".npm"),
                home.join(".gradle/caches"),
                home.join(".cargo/registry/cache"),
                home.join(".cargo/git/db"),
                home.join(".bun/install/cache"),
                home.join("Library/pnpm/store"),
                home.join(".Trash"),
            ];
            roots.extend(extra_allowed_roots);
            roots
        } else {
            extra_allowed_roots
        };

        Self {
            hard_blocked,
            allowed_roots,
        }
    }

    pub fn lexical(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = raw.as_ref();
        let raw_str = path.to_string_lossy();
        if raw_str.is_empty()
            || raw_str.contains('\0')
            || raw_str.contains('\n')
            || raw_str.contains('\r')
        {
            return Err(PathSafetyError::EmptyOrSuspicious(
                "empty or null/newline characters".into(),
            ));
        }

        let expanded = if raw_str.starts_with('~') {
            if let Some(home) = dirs_home() {
                if raw_str == "~" {
                    home
                } else if let Some(stripped) = raw_str.strip_prefix("~/") {
                    home.join(stripped)
                } else {
                    return Err(PathSafetyError::EmptyOrSuspicious(format!(
                        "unsupported user tilde expansion: {raw_str}"
                    )));
                }
            } else {
                return Err(PathSafetyError::EmptyOrSuspicious(
                    "home directory unavailable".into(),
                ));
            }
        } else {
            path.to_path_buf()
        };

        if !expanded.is_absolute() {
            return Err(PathSafetyError::EmptyOrSuspicious(format!(
                "path must be absolute: {raw_str}"
            )));
        }

        // Normalize lexical components without following symlinks
        let mut normalized = PathBuf::new();
        for component in expanded.components() {
            match component {
                Component::Prefix(p) => normalized.push(p.as_os_str()),
                Component::RootDir => normalized.push("/"),
                Component::CurDir => {}
                Component::ParentDir => {
                    return Err(PathSafetyError::EmptyOrSuspicious(format!(
                        "parent traversal '..' rejected: {raw_str}"
                    )));
                }
                Component::Normal(c) => normalized.push(c),
            }
        }

        Ok(normalized)
    }

    pub fn reject_symlink_ancestors(path: &Path) -> Result<(), PathSafetyError> {
        let mut current = path.parent();
        while let Some(parent) = current {
            if parent == Path::new("/") || parent.as_os_str().is_empty() {
                break;
            }
            match std::fs::symlink_metadata(parent) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(PathSafetyError::SymlinkedAncestor(parent.to_path_buf()));
                }
                Ok(_) => {}
                // A missing ancestor cannot redirect anything. Any other failure (for example a
                // permission error) means the ancestor could not be proven to be a real directory.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(PathSafetyError::TargetUnavailable(parent.to_path_buf())),
            }
            current = parent.parent();
        }
        Ok(())
    }

    pub fn validate_deletion_path(
        &self,
        raw: impl AsRef<Path>,
    ) -> Result<PathBuf, PathSafetyError> {
        let path = Self::lexical(raw)?;
        if self.hard_blocked.contains(&path) {
            return Err(PathSafetyError::ProtectedPath(path));
        }

        let mut allowed = self
            .allowed_roots
            .iter()
            .any(|root| path == *root || path.starts_with(root));
        let path_str = path.to_string_lossy();
        allowed |=
            path_str.starts_with("/private/tmp/") || path_str.starts_with("/private/var/tmp/");
        allowed |= Self::allowed_sandbox_cache(&path);
        allowed |= Self::allowed_app_support_cache(&path);

        if !allowed {
            return Err(PathSafetyError::OutsideCleanupRoots(path));
        }

        Self::reject_symlink_ancestors(&path)?;
        Ok(path)
    }

    pub fn validate_trash_candidate(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = Self::lexical(raw)?;
        let home = dirs_home()
            .ok_or_else(|| PathSafetyError::EmptyOrSuspicious("no home directory".into()))?;
        let downloads = home.join("Downloads");
        let desktop = home.join("Desktop");

        let allowed = (path.starts_with(&downloads) && path != downloads)
            || (path.starts_with(&desktop) && path != desktop);
        if !allowed {
            return Err(PathSafetyError::OutsideTrashRoots(path));
        }

        if has_protected_bundle_component(&home, &path) {
            return Err(PathSafetyError::ProtectedBundle(path));
        }

        Self::reject_symlink_ancestors(&path)?;
        let _ = Self::require_user_owned_entry(&path)?;
        Ok(path)
    }

    pub fn validate_download_candidate(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = Self::lexical(raw)?;
        let home = dirs_home()
            .ok_or_else(|| PathSafetyError::EmptyOrSuspicious("no home directory".into()))?;
        let downloads = home.join("Downloads");
        if !path.starts_with(&downloads) || path == downloads {
            return Err(PathSafetyError::OutsideTrashRoots(path));
        }
        if has_protected_bundle_component(&home, &path) {
            return Err(PathSafetyError::ProtectedBundle(path));
        }
        Self::reject_symlink_ancestors(&path)?;
        let meta = Self::require_user_owned_entry(&path)?;
        if meta.is_dir() {
            return Err(PathSafetyError::EmptyOrSuspicious(
                "download cleanup only accepts files".into(),
            ));
        }
        Ok(path)
    }

    pub fn validate_user_file_candidate(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = Self::validate_analyzer_candidate(raw)?;
        let meta = Self::require_user_owned_entry(&path)?;
        if meta.is_dir() {
            return Err(PathSafetyError::EmptyOrSuspicious(
                "file cleanup only accepts regular files".into(),
            ));
        }
        Ok(path)
    }

    pub fn validate_restore_source(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = Self::lexical(raw)?;
        let home = dirs_home()
            .ok_or_else(|| PathSafetyError::EmptyOrSuspicious("no home directory".into()))?;
        let trash = home.join(".Trash");
        if !path.starts_with(&trash) || path == trash {
            return Err(PathSafetyError::OutsideTrashRoots(path));
        }
        Self::reject_symlink_ancestors(&path)?;
        let _ = Self::require_user_owned_entry(&path)?;
        Ok(path)
    }

    pub fn validate_restore_destination(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = Self::lexical(raw)?;
        let home = dirs_home()
            .ok_or_else(|| PathSafetyError::EmptyOrSuspicious("no home directory".into()))?;
        if !path.starts_with(&home) || path == home {
            return Err(PathSafetyError::EmptyOrSuspicious(
                "restore destination must be below the current user's home".into(),
            ));
        }
        Self::reject_symlink_ancestors(&path)?;
        let parent = path.parent().ok_or_else(|| {
            PathSafetyError::EmptyOrSuspicious("destination has no parent".into())
        })?;
        let meta = std::fs::symlink_metadata(parent)
            .map_err(|_| PathSafetyError::TargetUnavailable(parent.to_path_buf()))?;
        let uid = unsafe { libc::getuid() };
        if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
            return Err(PathSafetyError::NotOwnedByCurrentUser(parent.to_path_buf()));
        }
        Ok(path)
    }

    fn require_user_owned_entry(path: &Path) -> Result<std::fs::Metadata, PathSafetyError> {
        let meta = std::fs::symlink_metadata(path)
            .map_err(|_| PathSafetyError::TargetUnavailable(path.to_path_buf()))?;
        let uid = unsafe { libc::getuid() };
        if meta.file_type().is_symlink() {
            return Err(PathSafetyError::SymlinkedAncestor(path.to_path_buf()));
        }
        if meta.uid() != uid {
            return Err(PathSafetyError::NotOwnedByCurrentUser(path.to_path_buf()));
        }
        Ok(meta)
    }

    pub fn validate_analyzer_candidate(raw: impl AsRef<Path>) -> Result<PathBuf, PathSafetyError> {
        let path = Self::lexical(raw)?;
        let home = dirs_home()
            .ok_or_else(|| PathSafetyError::EmptyOrSuspicious("no home directory".into()))?;

        if !path.starts_with(&home) || path == home {
            return Err(PathSafetyError::EmptyOrSuspicious(
                "analyzer target must be an item below the current user's home".into(),
            ));
        }

        // APFS names are case-insensitive, so every protection below compares case-folded
        // components: `~/library/Keychains` is the same directory as `~/Library/Keychains`.
        let protected_anchors = [
            "Library",
            "Applications",
            "Public",
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Movies",
            "Music",
        ];
        for anchor in protected_anchors {
            if same_path_ignoring_case(&path, &home.join(anchor)) {
                return Err(PathSafetyError::ProtectedHomeAnchor(path));
            }
        }

        if starts_with_ignoring_case(&path, &home.join("Library")) {
            return Err(PathSafetyError::ProtectedLibraryContent(path));
        }

        if protected_home_roots(&home)
            .iter()
            .any(|root| starts_with_ignoring_case(&path, root))
        {
            return Err(PathSafetyError::ProtectedPath(path));
        }

        if has_protected_bundle_component(&home, &path) {
            return Err(PathSafetyError::ProtectedBundle(path));
        }

        Self::reject_symlink_ancestors(&path)?;

        let meta = std::fs::symlink_metadata(&path)
            .map_err(|_| PathSafetyError::TargetUnavailable(path.clone()))?;
        if meta.file_type().is_symlink() {
            return Err(PathSafetyError::SymlinkedAncestor(path));
        }
        let uid = unsafe { libc::getuid() };
        if meta.uid() != uid {
            return Err(PathSafetyError::NotOwnedByCurrentUser(path));
        }

        Ok(path)
    }

    fn allowed_sandbox_cache(path: &Path) -> bool {
        let home = match dirs_home() {
            Some(h) => h,
            None => return false,
        };
        let containers = home.join("Library/Containers");
        let rel = match path.strip_prefix(&containers) {
            Ok(r) => r,
            Err(_) => return false,
        };
        let parts: Vec<_> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        parts.len() >= 4 && parts[1] == "Data" && parts[2] == "Library" && parts[3] == "Caches"
    }

    fn allowed_app_support_cache(path: &Path) -> bool {
        let home = match dirs_home() {
            Some(h) => h,
            None => return false,
        };
        let browser_roots = [
            home.join("Library/Application Support/Google/Chrome"),
            home.join("Library/Application Support/Chromium"),
            home.join("Library/Application Support/BraveSoftware/Brave-Browser"),
            home.join("Library/Application Support/Microsoft Edge"),
        ];

        let leaves = [
            "Cache",
            "Code Cache",
            "GPUCache",
            "DawnCache",
            "GrShaderCache",
            "ShaderCache",
            "Media Cache",
        ];

        for root in &browser_roots {
            if let Ok(rel) = path.strip_prefix(root) {
                let parts: Vec<_> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                if parts.len() >= 2 {
                    let profile = &parts[0];
                    let leaf = &parts[1];
                    let valid_profile = profile == "Default"
                        || profile == "Guest Profile"
                        || profile == "System Profile"
                        || profile.strip_prefix("Profile ").is_some_and(|number| {
                            !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
                        });
                    if valid_profile && leaves.contains(&leaf.as_str()) {
                        return true;
                    }
                }
            }
        }

        let app_names = [
            "Code",
            "Code - Insiders",
            "Cursor",
            "Slack",
            "discord",
            "Spotify",
        ];
        let app_leaves = [
            "Cache",
            "Code Cache",
            "GPUCache",
            "DawnCache",
            "GrShaderCache",
            "ShaderCache",
            "Media Cache",
            "Caches",
            "CachedData",
            "CachedExtensionVSIXs",
            "CachedProfilesData",
            "logs",
        ];

        for name in &app_names {
            let app_root = home.join("Library/Application Support").join(name);
            for leaf in app_leaves {
                let allowed_root = app_root.join(leaf);
                if path == allowed_root || path.starts_with(&allowed_root) {
                    return true;
                }
            }
        }

        false
    }
}

/// The current user's home folder, taken from `HOME`.
///
/// `HOME` is deliberately the source: the test harness and the sandboxed test runner isolate every
/// destructive test by pointing `HOME` at a disposable fixture, so resolving the home folder from
/// the account database instead would aim those tests at the real home folder.
pub fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Credential, key, history and wallet locations below the home folder that no user-file
/// cleanup may move, even when the user selects them by hand.
pub fn protected_home_roots(home: &Path) -> Vec<PathBuf> {
    [
        ".ssh",
        ".gnupg",
        ".aws",
        ".kube",
        ".docker",
        ".azure",
        ".gcloud",
        ".config/gcloud",
        ".terraform.d",
        ".password-store",
        ".local/share",
        ".1password",
        ".bitwarden",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        ".gitconfig",
        ".vault-token",
        ".config",
        ".zsh_history",
        ".bash_history",
        ".zshrc",
        ".bashrc",
        ".bash_profile",
        ".profile",
        ".android",
        ".cargo/credentials",
        ".cargo/credentials.toml",
        ".gradle/gradle.properties",
        ".m2/settings.xml",
        ".electrum",
        ".bitcoin",
        ".ethereum",
        ".monero",
        ".lima",
        ".colima",
        ".orbstack",
        ".minikube",
        ".ollama",
        "Library/Logs/MacMaid",
        ".Trash",
    ]
    .iter()
    .map(|relative| home.join(relative))
    .collect()
}

/// Package and document-bundle suffixes whose contents are one unit for the user. A file inside
/// one of them is never offered on its own, and the package itself is never treated as a folder
/// of loose files.
pub const PROTECTED_PACKAGE_SUFFIXES: &[&str] = &[
    ".app",
    ".photoslibrary",
    ".photolibrary",
    ".musiclibrary",
    ".tvlibrary",
    ".aplibrary",
    ".migratedphotolibrary",
    ".imovielibrary",
    ".fcpbundle",
    ".logicx",
    ".band",
    ".lrdata",
    ".lrlibrary",
    ".bundle",
    ".framework",
    ".plugin",
    ".kext",
    ".keychain",
    ".keychain-db",
    ".sparsebundle",
    ".sparseimage",
    ".backupbundle",
    ".pvm",
    ".vmwarevm",
    ".utm",
    ".vbox",
    ".xcarchive",
    ".xcodeproj",
    ".xcworkspace",
    ".playground",
    ".rtfd",
    ".pages",
    ".numbers",
    ".key",
    ".dtbase2",
    ".scriv",
];

/// Folder names without a package suffix that are still managed libraries.
const PROTECTED_LIBRARY_NAMES: &[&str] = &["photo booth library", "virtualbox vms"];

/// Whether one path component names a package or managed library (case-insensitive).
pub fn is_protected_package_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    PROTECTED_PACKAGE_SUFFIXES
        .iter()
        .any(|suffix| lower.ends_with(suffix))
        || PROTECTED_LIBRARY_NAMES.contains(&lower.as_str())
}

/// Component-wise prefix test that ignores letter case, because APFS names are case-insensitive.
///
/// Use it only to *deny* (protect) a path. Allow-root matching stays exact, so a differently cased
/// spelling can only ever be refused, never admitted.
pub fn starts_with_ignoring_case(path: &Path, root: &Path) -> bool {
    let mut path_components = path.components();
    for root_component in root.components() {
        let Some(path_component) = path_components.next() else {
            return false;
        };
        if path_component.as_os_str().to_string_lossy().to_lowercase()
            != root_component.as_os_str().to_string_lossy().to_lowercase()
        {
            return false;
        }
    }
    true
}

/// Whole-path equality that ignores letter case. Deny-side only, like
/// [`starts_with_ignoring_case`].
pub fn same_path_ignoring_case(a: &Path, b: &Path) -> bool {
    a.components().count() == b.components().count() && starts_with_ignoring_case(a, b)
}

/// Packages that may never be a cleanup target themselves, not only never be entered.
const NEVER_A_TARGET_SUFFIXES: &[&str] = &[
    ".app",
    ".photoslibrary",
    ".photolibrary",
    ".musiclibrary",
    ".tvlibrary",
    ".bundle",
    ".framework",
    ".keychain",
    ".keychain-db",
];

/// A path is refused when any folder above it is a package or managed library (a file inside one
/// is never moved on its own), or when it is itself an application, a media library, a bundle or
/// a keychain. Other packages — a virtual machine, a disk image bundle, a Keynote file — may still
/// be moved to the Trash as a whole when the user selects them deliberately.
pub(crate) fn has_protected_bundle_component(home: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(home) else {
        return false;
    };
    let components: Vec<String> = rel
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();
    let Some((last, ancestors)) = components.split_last() else {
        return false;
    };
    let last = last.to_lowercase();
    ancestors.iter().any(|name| is_protected_package_name(name))
        || NEVER_A_TARGET_SUFFIXES
            .iter()
            .any(|suffix| last.ends_with(suffix))
}

/// Refuse a Trash target whose native path cannot be written back losslessly.
///
/// The review plan, the audit record and the History restore path all carry strings. A non-UTF-8
/// name would be flattened by `to_string_lossy` into a path that is not the one the user reviewed,
/// and a successful move could not be restored to its exact original name. Until review and
/// recovery can represent such a path, every Trash boundary fails closed instead of authorizing a
/// lossy move — before anything is moved and before any authorization is asked for.
pub fn require_utf8_trash_target(path: &Path) -> Result<(), String> {
    if path.to_str().is_none() {
        return Err(format!(
            "Trash requires a UTF-8 target path: {}",
            path.display()
        ));
    }
    Ok(())
}

pub fn manual_cache_allowed(manager: &str, path: &Path) -> bool {
    let home = match dirs_home() {
        Some(h) => h,
        None => return false,
    };
    let norm = match PathSafety::lexical(path) {
        Ok(p) => p,
        Err(_) => return false,
    };

    let exact_npm = [
        home.join(".npm"),
        home.join(".npm/_npx"),
        home.join(".npm/_libvips"),
        home.join(".npm/_logs"),
    ];
    let exact_pipx = [
        home.join(".local/pipx/.cache"),
        home.join("Library/Caches/pipx"),
        home.join(".cache/pipx"),
    ];
    let exact_pip = [home.join("Library/Caches/pip"), home.join(".cache/pip")];
    let exact_bun = [home.join(".bun/install/cache")];
    let exact_go = [
        home.join("Library/Caches/go-build"),
        home.join(".cache/go-build"),
    ];
    let exact_brew = [
        home.join("Library/Caches/Homebrew"),
        home.join(".cache/Homebrew"),
    ];
    let exact_gradle = [home.join(".gradle/caches")];
    let exact_cargo_reg = [home.join(".cargo/registry/cache")];
    let exact_cargo_git = [home.join(".cargo/git/db")];
    let exact_pixi = [home.join("Library/Caches/pixi"), home.join(".cache/pixi")];
    let exact_rattler = [
        home.join("Library/Caches/rattler"),
        home.join(".cache/rattler"),
    ];

    let mgr = manager.to_lowercase();
    match mgr.as_str() {
        "pipx" => exact_pipx.contains(&norm),
        "pip" => exact_pip.contains(&norm),
        "npm" => exact_npm.contains(&norm),
        "bun" => exact_bun.contains(&norm),
        "go" => exact_go.contains(&norm),
        "brew-downloads" => exact_brew.contains(&norm),
        "gradle" => exact_gradle.contains(&norm),
        "cargo-registry" => exact_cargo_reg.contains(&norm),
        "cargo-git" => exact_cargo_git.contains(&norm),
        "pixi" => exact_pixi.contains(&norm),
        "rattler" => exact_rattler.contains(&norm),
        "pnpm" => {
            let roots = [
                home.join("Library/pnpm/store"),
                home.join(".local/share/pnpm/store"),
            ];
            roots.iter().any(|r| norm == *r || norm.starts_with(r))
        }
        "yarn-classic" => {
            let roots = [home.join("Library/Caches/Yarn"), home.join(".cache/yarn")];
            roots.iter().any(|r| norm == *r || norm.starts_with(r))
        }
        "composer" => {
            let roots = [
                home.join("Library/Caches/composer"),
                home.join(".cache/composer"),
            ];
            roots.iter().any(|r| norm == *r || norm.starts_with(r))
        }
        _ => false,
    }
}
