use glob::Pattern;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

use crate::safety::{dirs_home, PathSafety, PathSafetyError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
}

fn default_language() -> String {
    "en".to_string()
}

fn default_theme() -> String {
    "dark".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: default_language(),
            theme: default_theme(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub config_dir: PathBuf,
    pub whitelist_path: PathBuf,
    pub settings_path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        let home = dirs_home().unwrap_or_else(|| PathBuf::from("/Users/unknown"));
        let config_dir = home.join(".config/macmaid");
        let whitelist_path = config_dir.join("whitelist");
        let settings_path = config_dir.join("settings.json");
        Self {
            config_dir,
            whitelist_path,
            settings_path,
        }
    }
}

impl Config {
    pub fn ensure_config_dir(&self) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        PathSafety::reject_symlink_ancestors(&self.config_dir)
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
        let uid = unsafe { libc::getuid() };
        match fs::symlink_metadata(&self.config_dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "config directory must be a user-owned real directory",
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&self.config_dir)?;
                fs::set_permissions(&self.config_dir, fs::Permissions::from_mode(0o700))?;
                let meta = fs::symlink_metadata(&self.config_dir)?;
                if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "config directory must be a user-owned real directory",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
        PathSafety::reject_symlink_ancestors(&self.config_dir)
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
        Ok(())
    }

    pub fn load_settings(&self) -> AppSettings {
        if let Ok(content) = fs::read_to_string(&self.settings_path) {
            if let Ok(settings) = serde_json::from_str::<AppSettings>(&content) {
                return settings;
            }
        }
        // The legacy CLI stored only the interface language, in the same config directory. Import
        // it once so an upgrade keeps the user's language instead of silently resetting it. The
        // legacy file is read and never rewritten, and the whitelist next to it is already shared.
        if let Some(language) = self.legacy_language() {
            return AppSettings {
                language,
                ..AppSettings::default()
            };
        }
        AppSettings::default()
    }

    /// The language from the legacy `preferences.json`, if it is a regular user-owned file with a
    /// supported code. A symlink or an unexpected shape is ignored rather than followed.
    fn legacy_language(&self) -> Option<String> {
        let path = self.config_dir.join("preferences.json");
        let meta = fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return None;
        }
        let uid = unsafe { libc::getuid() };
        if meta.uid() != uid {
            return None;
        }
        let content = fs::read_to_string(&path).ok()?;
        let value: serde_json::Value = serde_json::from_str(&content).ok()?;
        match value.get("language").and_then(|language| language.as_str()) {
            Some("en") => Some("en".to_string()),
            Some("tr") => Some("tr".to_string()),
            _ => None,
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> io::Result<()> {
        self.ensure_config_dir()?;
        let json = serde_json::to_string_pretty(settings)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_write(&self.settings_path, json.as_bytes())
    }

    pub fn patterns(&self, strict: bool) -> Result<Vec<String>, PathSafetyError> {
        // Never treat an unreadable policy file as an empty policy. `exists` would swallow the
        // error and let a protected path look unprotected, so the missing file is the only case
        // that means "no rules"; every other failure is reported and fails closed. The absence is
        // only accepted after the ancestors are validated, because a symlinked parent would hide
        // where the policy is really read from and turn a configured policy into an empty one.
        PathSafety::reject_symlink_ancestors(&self.whitelist_path)?;

        let meta = match fs::symlink_metadata(&self.whitelist_path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => {
                return Err(PathSafetyError::TargetUnavailable(
                    self.whitelist_path.clone(),
                ))
            }
        };

        if meta.file_type().is_symlink() {
            return Err(PathSafetyError::SymlinkedAncestor(
                self.whitelist_path.clone(),
            ));
        }

        let uid = unsafe { libc::getuid() };
        if meta.uid() != uid {
            return Err(PathSafetyError::NotOwnedByCurrentUser(
                self.whitelist_path.clone(),
            ));
        }

        let content = fs::read_to_string(&self.whitelist_path)
            .map_err(|_| PathSafetyError::TargetUnavailable(self.whitelist_path.clone()))?;

        let mut rules = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if strict {
                // Validate pattern
                if trimmed.contains('\0') {
                    return Err(PathSafetyError::EmptyOrSuspicious(
                        "null byte in whitelist pattern".into(),
                    ));
                }
            }
            rules.push(trimmed.to_string());
        }

        Ok(rules)
    }

    pub fn load_protection_rules(&self) -> Result<ProtectionRules, PathSafetyError> {
        Ok(ProtectionRules::new(&self.patterns(true)?))
    }

    pub fn is_protected(&self, path: &Path) -> Result<bool, PathSafetyError> {
        let rules = ProtectionRules::new(&self.patterns(true)?);
        let path_buf = PathSafety::lexical(path)?;
        Ok(Self::is_internal_protected(&path_buf) || rules.protects(&path_buf))
    }

    /// Refuse a recursive removal when the policy protects any entry below `root`.
    ///
    /// A whitelist rule may describe only a nested descendant — a glob such as
    /// `cache/*/keep.txt` matches neither the root nor any direct child — so checking the root
    /// and the direct children is not enough before a recursive removal starts. The tree below
    /// `root` is read once during the preflight, and a protected entry observed anywhere inside
    /// blocks mutation of that item while the tree is still whole. The policy is read once for the
    /// walk and a policy that cannot be read fails closed. Symbolic links are checked as entries
    /// and never followed, and a missing root is accepted so cleaning an already removed cache
    /// stays idempotent.
    ///
    /// The preflight is a point-in-time check, not a snapshot and not atomic with the removal that
    /// follows it. It blocks mutation of the item when it observes a protected entry, but it does
    /// not cover entries or policy changes that appear after the walk. The descriptor-anchored
    /// removal keeps its own device, identity and symlink guards; this preflight does not replace
    /// them.
    pub fn require_no_protected_descendant(&self, root: &Path) -> Result<(), PathSafetyError> {
        let root = PathSafety::lexical(root)?;

        let metadata = match fs::symlink_metadata(&root) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(PathSafetyError::TargetUnavailable(root)),
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Ok(());
        }

        let rules = ProtectionRules::new(&self.patterns(true)?);
        // Without a configured rule only MacMaid's own data can be protected, and it lives in a
        // known location. Skip the walk entirely unless one of those locations is inside the
        // operation root, so a user who configured no whitelist pays nothing for this preflight.
        let internal = Self::internal_protected_roots();
        if rules.rules.is_empty()
            && !internal
                .iter()
                .any(|protected| protected.starts_with(&root))
        {
            return Ok(());
        }

        let mut pending = vec![root];
        while let Some(directory) = pending.pop() {
            let entries = fs::read_dir(&directory)
                .map_err(|_| PathSafetyError::TargetUnavailable(directory.clone()))?;
            for entry in entries {
                let entry =
                    entry.map_err(|_| PathSafetyError::TargetUnavailable(directory.clone()))?;
                let path = entry.path();
                if internal
                    .iter()
                    .any(|protected| crate::safety::starts_with_ignoring_case(&path, protected))
                    || rules.protects(&path)
                {
                    return Err(PathSafetyError::ProtectedPath(path));
                }
                let file_type = entry
                    .file_type()
                    .map_err(|_| PathSafetyError::TargetUnavailable(path.clone()))?;
                if file_type.is_dir() {
                    pending.push(path);
                }
            }
        }
        Ok(())
    }

    fn internal_protected_roots() -> Vec<PathBuf> {
        let Some(home) = dirs_home() else {
            return Vec::new();
        };
        vec![
            home.join(".config/macmaid"),
            home.join("Library/Logs/MacMaid"),
        ]
    }

    fn is_internal_protected(path: &Path) -> bool {
        Self::internal_protected_roots()
            .iter()
            .any(|root| crate::safety::starts_with_ignoring_case(path, root))
    }

    pub fn require_unprotected(&self, path: &Path) -> Result<(), PathSafetyError> {
        if self.is_protected(path)? {
            return Err(PathSafetyError::ProtectedPath(path.to_path_buf()));
        }
        Ok(())
    }

    pub fn save_whitelist(&self, rules: &[String]) -> io::Result<()> {
        self.ensure_config_dir()?;
        let mut normalized = Vec::with_capacity(rules.len());
        for rule in rules {
            normalized.push(validate_whitelist_rule(rule)?);
        }
        let content = if normalized.is_empty() {
            String::new()
        } else {
            normalized.join("\n") + "\n"
        };
        atomic_write(&self.whitelist_path, content.as_bytes())?;
        crate::review::AUTHORIZATION_MANAGER.bump_all_generations();
        Ok(())
    }

    pub fn add_rule(&self, rule: &str) -> io::Result<()> {
        self.ensure_config_dir()?;
        let trimmed = validate_new_whitelist_rule(rule)?;
        let mut rules = self
            .patterns(false)
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
        if !rules.contains(&trimmed) {
            rules.push(trimmed);
            self.save_whitelist(&rules)?;
        }
        Ok(())
    }

    pub fn remove_rule(&self, rule: &str) -> io::Result<()> {
        let mut rules = self
            .patterns(false)
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
        let trimmed = rule.trim();
        let initial_len = rules.len();
        rules.retain(|item| item != trimmed);
        if rules.len() != initial_len {
            self.save_whitelist(&rules)?;
        }
        Ok(())
    }
}

/// The whitelist rules loaded once for one protection decision.
///
/// A recursive preflight checks every entry it finds, so the rules are expanded and the globs are
/// compiled once instead of once per entry. Each rule keeps both the lexical path used for the
/// exact/ancestor/descendant comparison and the compiled glob used for pattern matches.
pub struct ProtectionRules {
    rules: Vec<ProtectionRule>,
}

impl ProtectionRules {
    fn new(raw_rules: &[String]) -> Self {
        Self {
            rules: raw_rules
                .iter()
                .map(|rule| ProtectionRule::new(rule))
                .collect(),
        }
    }

    fn protects(&self, path: &Path) -> bool {
        let path_text = canonical_protection_text(&path.to_string_lossy());
        self.rules.iter().any(|rule| rule.matches(&path_text))
    }

    pub fn protects_checked(&self, path: &Path) -> bool {
        let Ok(normalized) = PathSafety::lexical(path) else {
            return true;
        };
        Config::is_internal_protected(&normalized) || self.protects(&normalized)
    }
}

struct ProtectionRule {
    path: PathBuf,
    pattern: Option<Pattern>,
}

impl ProtectionRule {
    fn new(raw: &str) -> Self {
        let expanded = canonical_protection_text(&expand_whitelist_rule(raw));
        Self {
            path: PathBuf::from(&expanded),
            pattern: Pattern::new(&expanded).ok(),
        }
    }

    /// `path_text` must already be in [`canonical_protection_text`] form.
    fn matches(&self, path_text: &str) -> bool {
        let path = Path::new(path_text);
        path == self.path
            || path.starts_with(&self.path)
            || self.path.starts_with(path)
            || self.pattern.as_ref().is_some_and(|pattern| {
                pattern.matches_with(
                    path_text,
                    glob::MatchOptions {
                        case_sensitive: false,
                        require_literal_separator: false,
                        require_literal_leading_dot: false,
                    },
                )
            })
    }
}

/// The spelling a protection rule and a candidate path are compared in.
///
/// Protection must hold however a location is written, so both sides are folded the same way:
/// letter case is ignored (APFS is case-insensitive), the `/tmp`, `/var` and `/etc` aliases are
/// resolved to their `/private` targets, and the `/System/Volumes/Data` firmlink prefix is
/// dropped. Unicode normalization is not applied; a rule should be typed as the name appears.
/// This folding only ever widens what a rule protects; it is never used to admit a path.
fn canonical_protection_text(raw: &str) -> String {
    // APFS can return composed or decomposed spellings of the same name. Both the rule and the
    // candidate are normalized before the case fold, so a whitelist entry remains a denial for
    // either spelling. This widening applies to protection only; allow-root matching stays exact.
    let composed: String = raw.nfc().collect();
    let mut text: String = composed.to_lowercase().nfc().collect();
    if let Some(rest) = text.strip_prefix("/system/volumes/data") {
        if rest.is_empty() || rest.starts_with('/') {
            text = if rest.is_empty() {
                "/".into()
            } else {
                rest.to_string()
            };
        }
    }
    for alias in ["/tmp", "/var", "/etc"] {
        if text == alias || text.starts_with(&format!("{alias}/")) {
            text = format!("/private{text}");
            break;
        }
    }
    text
}

fn expand_whitelist_rule(rule: &str) -> String {
    let Some(home) = dirs_home() else {
        return rule.to_string();
    };
    if rule == "~" {
        return home.to_string_lossy().to_string();
    }
    match rule.strip_prefix("~/") {
        Some(stripped) => home.join(stripped).to_string_lossy().to_string(),
        None => rule.to_string(),
    }
}

fn validate_whitelist_rule(raw: &str) -> io::Result<String> {
    let rule = raw.trim();
    if rule.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "whitelist rule cannot be empty",
        ));
    }
    if rule.len() > 4096 || rule.contains(['\0', '\n', '\r']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "whitelist rule contains invalid characters",
        ));
    }
    Ok(rule.to_string())
}

/// Stricter check for a rule the user is adding now.
///
/// A relative rule or a broken glob would be saved but could never protect anything, which is
/// worse than refusing it: the user would believe the data is protected. Rules already on disk
/// are only checked by [`validate_whitelist_rule`], so an old rule never blocks editing the list.
fn validate_new_whitelist_rule(raw: &str) -> io::Result<String> {
    let rule = validate_whitelist_rule(raw)?;
    if !(rule.starts_with('/') || rule == "~" || rule.starts_with("~/")) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "whitelist rule must be an absolute path or start with ~/",
        ));
    }
    if Pattern::new(&rule).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "whitelist rule is not a valid pattern",
        ));
    }
    Ok(rule)
}

pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let parent_meta = fs::symlink_metadata(parent)?;
    let uid = unsafe { libc::getuid() };
    if parent_meta.file_type().is_symlink() || !parent_meta.is_dir() || parent_meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "atomic write parent must be a user-owned real directory",
        ));
    }
    PathSafety::reject_symlink_ancestors(parent)
        .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;

    let temp_file_name = format!(
        ".tmp_{}_{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        uuid::Uuid::new_v4()
    );
    let temp_path = parent.join(temp_file_name);

    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
    }

    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}

use std::os::unix::fs::OpenOptionsExt;

#[cfg(test)]
mod tests {
    use super::*;

    fn config_in(dir: &Path) -> Config {
        Config {
            config_dir: dir.to_path_buf(),
            whitelist_path: dir.join("whitelist"),
            settings_path: dir.join("settings.json"),
        }
    }

    #[test]
    fn legacy_language_is_imported_when_no_rust_settings_exist() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("preferences.json"), br#"{"language":"tr"}"#)
            .expect("legacy preferences");
        let settings = config_in(dir.path()).load_settings();
        assert_eq!(settings.language, "tr");
        assert_eq!(settings.theme, default_theme());
    }

    #[test]
    fn rust_settings_win_over_the_legacy_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("preferences.json"), br#"{"language":"tr"}"#)
            .expect("legacy preferences");
        fs::write(
            dir.path().join("settings.json"),
            br#"{"language":"en","theme":"light"}"#,
        )
        .expect("rust settings");
        let settings = config_in(dir.path()).load_settings();
        assert_eq!(settings.language, "en");
        assert_eq!(settings.theme, "light");
    }

    #[test]
    fn an_unsupported_or_symlinked_legacy_language_is_ignored() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("preferences.json"), br#"{"language":"de"}"#)
            .expect("legacy preferences");
        assert_eq!(config_in(dir.path()).load_settings().language, "en");

        let outside = dir.path().join("outside.json");
        fs::write(&outside, br#"{"language":"tr"}"#).expect("outside file");
        let link = dir.path().join("preferences.json");
        fs::remove_file(&link).expect("remove legacy file");
        std::os::unix::fs::symlink(&outside, &link).expect("symlink");
        assert_eq!(config_in(dir.path()).load_settings().language, "en");
    }
}
