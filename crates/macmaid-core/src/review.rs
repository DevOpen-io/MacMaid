use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::apps::{AppComponent, InstalledApplication};
use crate::developer::DeveloperSection;
use crate::memory::ProcessInfo;
use crate::models::{ActionType, CleanupCategory, CleanupItem, RiskLevel};
use crate::purge::ProjectArtifact;

pub const DEFAULT_MAX_TOKEN_AGE_SECS: u64 = 300; // 5 minutes

/// Whether a reviewed action can be undone from the Trash.
///
/// The review modal decides its recovery wording from this value, never from the display text of
/// an action, so a new or renamed action cannot be presented as recoverable by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reversibility {
    /// The item moves to `~/.Trash` and can be put back until the Trash is emptied.
    Recoverable,
    /// The item is deleted, a process is signalled or a tool removes data; nothing can be undone.
    Permanent,
}

/// How much of a plan can be undone, computed from every item rather than from any one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoverySummary {
    AllRecoverable,
    Mixed { permanent: usize },
    AllPermanent,
}

/// Opt-in sentences a plan may require. They are catalog keys rendered through `translate()`.
pub const OPT_IN_USER_DATA: &str =
    "I explicitly authorize deletion of the selected user data and preferences.";
pub const OPT_IN_USER_FILES_TO_TRASH: &str =
    "I authorize moving my selected personal files to the Trash.";
pub const OPT_IN_PERMANENT_DELETE: &str =
    "I understand the selected items are deleted permanently and cannot be restored.";
pub const OPT_IN_FORCE_KILL: &str =
    "I understand SIGKILL stops the process immediately and its unsaved work is lost.";
pub const OPT_IN_SNAPSHOTS: &str =
    "I understand thinning removes local Time Machine restore points.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    pub key: String,
    pub label: String,
    pub target: String,
    pub action: String,
    pub reversibility: Reversibility,
    pub risk: String,
    pub reason: String,
    pub estimated_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires_app_closed: Option<String>,
    pub user_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPlan {
    pub scope: String,
    pub title: String,
    pub items: Vec<ReviewItem>,
    pub impact: String,
    pub estimate_note: String,
    pub total_bytes: u64,
    pub requires_extra_opt_in: bool,
    /// The sentence the user confirms when `requires_extra_opt_in` is set.
    pub opt_in_label: String,
}

impl ReviewPlan {
    pub fn fingerprint(&self) -> String {
        // Canonical JSON payload for deterministic hashing
        #[derive(Serialize)]
        struct Canonical<'a> {
            scope: &'a str,
            title: &'a str,
            items: &'a [ReviewItem],
            total_bytes: u64,
            requires_extra_opt_in: bool,
            opt_in_label: &'a str,
        }
        let canonical = Canonical {
            scope: &self.scope,
            title: &self.title,
            items: &self.items,
            total_bytes: self.total_bytes,
            requires_extra_opt_in: self.requires_extra_opt_in,
            opt_in_label: &self.opt_in_label,
        };
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let hash = Sha256::digest(&bytes);
        format!("{:x}", hash)
    }

    /// Whether every item, some items or no item of this plan can be undone from the Trash.
    pub fn recovery_summary(&self) -> RecoverySummary {
        let permanent = self
            .items
            .iter()
            .filter(|item| item.reversibility == Reversibility::Permanent)
            .count();
        if permanent == 0 {
            RecoverySummary::AllRecoverable
        } else if permanent == self.items.len() {
            RecoverySummary::AllPermanent
        } else {
            RecoverySummary::Mixed { permanent }
        }
    }
}

fn reversibility_of(kind: ActionType) -> Reversibility {
    match kind {
        ActionType::MoveToTrash => Reversibility::Recoverable,
        ActionType::RemovePath
        | ActionType::RemoveChildren
        | ActionType::Command
        | ActionType::ManualCacheFallback => Reversibility::Permanent,
    }
}

// ──────────────────────────────────────────────
// Plan Constructors
// ──────────────────────────────────────────────

pub fn cleanup_plan(title: &str, items: &[CleanupItem]) -> ReviewPlan {
    let mut review_items = Vec::with_capacity(items.len());
    let mut total_bytes = 0u64;
    let mut requires_extra = false;
    let mut has_user_data = false;
    let mut empties_trash = false;

    for item in items {
        total_bytes += item.estimated_bytes;
        let risk_str = match item.risk {
            RiskLevel::Safe => "SAFE",
            RiskLevel::Moderate => "MODERATE",
            RiskLevel::Aggressive => "AGGRESSIVE",
            RiskLevel::ManualOnly => "MANUAL",
        };
        let is_user_data = item.risk == RiskLevel::ManualOnly;
        has_user_data |= is_user_data;
        if is_user_data || item.risk == RiskLevel::Aggressive {
            requires_extra = true;
        }
        if item.category == CleanupCategory::Trash && item.action.kind != ActionType::MoveToTrash {
            empties_trash = true;
            requires_extra = true;
        }

        let action_str = match item.action.kind {
            ActionType::RemovePath => "Permanent delete",
            ActionType::RemoveChildren => "Permanent delete contents",
            ActionType::MoveToTrash => "Move to Trash (recoverable)",
            ActionType::Command => "Manager command",
            ActionType::ManualCacheFallback => "Manual cache fallback",
        };

        let target = if let Some(p) = &item.path {
            p.to_string_lossy().to_string()
        } else if let Some(exec) = &item.action.executable {
            format!("{exec} {}", item.action.arguments.join(" "))
        } else {
            action_str.to_string()
        };

        review_items.push(ReviewItem {
            key: item.id.clone(),
            label: item.label.clone(),
            target,
            action: action_str.to_string(),
            reversibility: reversibility_of(item.action.kind),
            risk: risk_str.to_string(),
            reason: item.reason.clone(),
            estimated_bytes: item.estimated_bytes,
            requires_app_closed: item.requires_app_closed.clone(),
            user_data: is_user_data,
        });
    }

    let opt_in_label = if has_user_data {
        OPT_IN_USER_DATA
    } else {
        OPT_IN_PERMANENT_DELETE
    };
    ReviewPlan {
        scope: "clean".into(),
        title: title.into(),
        items: review_items,
        impact: if empties_trash {
            "The listed Trash items are deleted permanently. Items moved to Trash later are not touched."
        } else {
            "Only the exact reviewed cleanup actions below will be requested."
        }
        .into(),
        estimate_note: "Estimated scan size is not guaranteed reclaimed disk space on APFS.".into(),
        total_bytes,
        requires_extra_opt_in: requires_extra,
        opt_in_label: opt_in_label.into(),
    }
}

pub fn application_plan(app: &InstalledApplication, components: &[AppComponent]) -> ReviewPlan {
    let mut review_items = Vec::with_capacity(components.len() + 1);
    let mut total_bytes = app.bytes;
    let mut requires_extra_opt_in = false;
    let is_cask = app.brew_cask.is_some();

    // App bundle itself
    review_items.push(ReviewItem {
        key: app.path.clone(),
        label: format!("Application: {}", app.name),
        target: app.path.clone(),
        action: if is_cask {
            "Homebrew Cask uninstall".into()
        } else {
            "Move to Trash (recoverable)".into()
        },
        reversibility: if is_cask {
            Reversibility::Permanent
        } else {
            Reversibility::Recoverable
        },
        risk: "AGGRESSIVE".into(),
        reason: "Reviewed application bundle".into(),
        estimated_bytes: app.bytes,
        requires_app_closed: Some(app.name.clone()),
        user_data: false,
    });

    for comp in components {
        if comp.path == app.path {
            continue; // already added bundle
        }
        total_bytes += comp.bytes;
        let is_user_data = comp.risk.contains("userData") || comp.risk.contains("Preferences");
        requires_extra_opt_in |= is_user_data;
        review_items.push(ReviewItem {
            key: comp.path.clone(),
            label: comp.label.clone(),
            target: comp.path.clone(),
            action: "Move to Trash (recoverable)".into(),
            reversibility: Reversibility::Recoverable,
            risk: if is_user_data {
                "AGGRESSIVE".into()
            } else {
                "SAFE".into()
            },
            reason: "Exact bundle-ID-derived component".into(),
            estimated_bytes: comp.bytes,
            requires_app_closed: Some(app.name.clone()),
            user_data: is_user_data,
        });
    }

    ReviewPlan {
        scope: "apps".into(),
        title: format!("Uninstall {}", app.name),
        items: review_items,
        impact: "The app must be closed. User-data components require explicit opt-in.".into(),
        estimate_note: "Application bundle and selected leftovers will move to ~/.Trash.".into(),
        total_bytes,
        requires_extra_opt_in,
        opt_in_label: OPT_IN_USER_DATA.into(),
    }
}

pub fn purge_plan(artifacts: &[ProjectArtifact]) -> ReviewPlan {
    let mut review_items = Vec::with_capacity(artifacts.len());
    let mut total_bytes = 0u64;

    for art in artifacts {
        total_bytes += art.bytes;
        review_items.push(ReviewItem {
            key: art.path.clone(),
            label: format!("{} · {}", art.project_name, art.name),
            target: art.path.clone(),
            action: "Move to Trash (recoverable)".into(),
            reversibility: Reversibility::Recoverable,
            risk: "MODERATE".into(),
            reason: format!("Rebuildable {} project artifact", art.artifact_type),
            estimated_bytes: art.bytes,
            requires_app_closed: None,
            user_data: false,
        });
    }

    ReviewPlan {
        scope: "purge".into(),
        title: "Project Artifact Purge".into(),
        items: review_items,
        impact: "Project source is never touched; only proven generated artifacts move to Trash."
            .into(),
        estimate_note: "Rebuildable output will be moved safely to Trash.".into(),
        total_bytes,
        requires_extra_opt_in: false,
        opt_in_label: String::new(),
    }
}

pub fn developer_plan(section: &DeveloperSection) -> ReviewPlan {
    let target = section.path.clone().unwrap_or_else(|| section.name.clone());
    let (action_str, reversibility) = match section.action_type.as_str() {
        "delete_children" => ("Permanent delete contents", Reversibility::Permanent),
        "command" => ("Owning manager command", Reversibility::Permanent),
        _ => ("Move to Trash (recoverable)", Reversibility::Recoverable),
    };

    let item = ReviewItem {
        key: section.name.clone(),
        label: section.name.clone(),
        target,
        action: action_str.into(),
        reversibility,
        risk: "MODERATE".into(),
        reason: section.description.clone(),
        estimated_bytes: section.bytes,
        requires_app_closed: None,
        user_data: false,
    };

    ReviewPlan {
        scope: "developer".into(),
        title: format!("Clean {}", section.name),
        items: vec![item],
        impact: "Manager-safe cache deletion; tool binaries and runtimes will not be deleted."
            .into(),
        estimate_note: "Developer caches will be reclaimed.".into(),
        total_bytes: section.bytes,
        requires_extra_opt_in: false,
        opt_in_label: String::new(),
    }
}

pub fn process_plan(proc: &ProcessInfo, force: bool) -> ReviewPlan {
    let action_str = if force {
        "Send SIGKILL"
    } else {
        "Send SIGTERM"
    };
    let item = ReviewItem {
        key: format!("{}:{}", proc.pid, proc.start_time),
        label: format!("Process: {} (PID {})", proc.name, proc.pid),
        target: proc.executable.clone(),
        action: action_str.into(),
        reversibility: Reversibility::Permanent,
        risk: if force {
            "AGGRESSIVE".into()
        } else {
            "MODERATE".into()
        },
        reason: format!(
            "Resident memory: {} bytes · CPU: {:.1}%",
            proc.rss_bytes, proc.cpu_percent
        ),
        estimated_bytes: proc.rss_bytes,
        requires_app_closed: None,
        user_data: false,
    };

    ReviewPlan {
        scope: "memory".into(),
        title: format!("Terminate Process {}", proc.name),
        items: vec![item],
        impact: if force {
            "SIGKILL immediately halts process execution. Unsaved work may be lost."
        } else {
            "SIGTERM requests graceful process shutdown. Applications may lose unsaved work."
        }
        .into(),
        estimate_note: "Process termination authorization is single-use and PID-bound.".into(),
        total_bytes: proc.rss_bytes,
        requires_extra_opt_in: force,
        opt_in_label: if force {
            OPT_IN_FORCE_KILL.into()
        } else {
            String::new()
        },
    }
}

/// One file or folder a Trash plan moves, with the size measured when it was staged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashPlanEntry {
    pub path: PathBuf,
    pub bytes: u64,
}

fn trash_items(
    entries: &[TrashPlanEntry],
    risk: &str,
    reason: &str,
    user_data: bool,
) -> Vec<ReviewItem> {
    let mut items: Vec<ReviewItem> = entries
        .iter()
        .map(|entry| ReviewItem {
            key: entry.path.to_string_lossy().to_string(),
            label: entry
                .path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| entry.path.to_string_lossy().to_string()),
            target: entry.path.to_string_lossy().to_string(),
            action: "Move to Trash (recoverable)".into(),
            reversibility: Reversibility::Recoverable,
            risk: risk.into(),
            reason: reason.into(),
            estimated_bytes: entry.bytes,
            requires_app_closed: None,
            user_data,
        })
        .collect();
    // Selections come from hash sets; a stable order keeps the review readable and the
    // fingerprint independent of set iteration order.
    items.sort_by(|a, b| a.target.cmp(&b.target));
    items
}

pub fn analyzer_trash_plan(entries: &[TrashPlanEntry], estimated_bytes: u64) -> ReviewPlan {
    ReviewPlan {
        scope: "analyzer".into(),
        title: "Move Selection to Trash".into(),
        items: trash_items(
            entries,
            "AGGRESSIVE",
            "User-selected disk analyzer item",
            true,
        ),
        impact: "Selected files will move to ~/.Trash. Trash remains recoverable until emptied."
            .into(),
        estimate_note: "User files and folders are moved to Trash.".into(),
        total_bytes: estimated_bytes,
        requires_extra_opt_in: true,
        opt_in_label: OPT_IN_USER_FILES_TO_TRASH.into(),
    }
}

pub fn duplicate_trash_plan(entries: &[TrashPlanEntry], estimated_bytes: u64) -> ReviewPlan {
    ReviewPlan {
        scope: "duplicates".into(),
        title: "Clean Duplicate Files".into(),
        items: trash_items(
            entries,
            "MODERATE",
            "Redundant duplicate copy; a byte-identical copy is verified to remain",
            true,
        ),
        impact: "Selected copies move to ~/.Trash. Before each move MacMaid re-reads the file and a kept copy and stops if they are no longer identical. With iCloud Desktop & Documents, a trashed copy is also removed from iCloud.".into(),
        estimate_note: "Recoverable from ~/.Trash. Cloned (APFS) copies may free less space than shown.".into(),
        total_bytes: estimated_bytes,
        requires_extra_opt_in: true,
        opt_in_label: OPT_IN_USER_FILES_TO_TRASH.into(),
    }
}

pub fn large_files_trash_plan(entries: &[TrashPlanEntry], estimated_bytes: u64) -> ReviewPlan {
    ReviewPlan {
        scope: "large-files".into(),
        title: "Move Large & Old Files to Trash".into(),
        items: trash_items(
            entries,
            "MODERATE",
            "User-selected large/old file candidate",
            true,
        ),
        impact: "Selected files will move to ~/.Trash. Trash remains recoverable until emptied."
            .into(),
        estimate_note: "Recoverable from ~/.Trash.".into(),
        total_bytes: estimated_bytes,
        requires_extra_opt_in: true,
        opt_in_label: OPT_IN_USER_FILES_TO_TRASH.into(),
    }
}

pub fn downloads_trash_plan(entries: &[TrashPlanEntry], estimated_bytes: u64) -> ReviewPlan {
    ReviewPlan {
        scope: "downloads".into(),
        title: "Clean Categorized Downloads".into(),
        items: trash_items(
            entries,
            "MODERATE",
            "Categorized download item (installer, archive, stale partial download or verified copy)",
            true,
        ),
        impact: "Selected downloads will move to ~/.Trash.".into(),
        estimate_note: "Recoverable from ~/.Trash.".into(),
        total_bytes: estimated_bytes,
        requires_extra_opt_in: true,
        opt_in_label: OPT_IN_USER_FILES_TO_TRASH.into(),
    }
}

pub fn restore_plan(trash_path: &Path, original_path: &Path) -> ReviewPlan {
    let item = ReviewItem {
        key: trash_path.to_string_lossy().to_string(),
        label: original_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| original_path.to_string_lossy().to_string()),
        target: original_path.to_string_lossy().to_string(),
        action: "Restore from Trash".into(),
        reversibility: Reversibility::Recoverable,
        risk: "SAFE".into(),
        reason: format!(
            "Moves {} back to its original location",
            trash_path.display()
        ),
        estimated_bytes: 0,
        requires_app_closed: None,
        user_data: false,
    };
    ReviewPlan {
        scope: "restore".into(),
        title: "Restore from Trash".into(),
        items: vec![item],
        impact: "The item moves back to its original location. An existing file there is never replaced.".into(),
        estimate_note: "Only the exact item MacMaid moved to Trash is restored.".into(),
        total_bytes: 0,
        requires_extra_opt_in: false,
        opt_in_label: String::new(),
    }
}

pub fn snapshot_plan(target_gb: u64) -> ReviewPlan {
    let target_bytes = target_gb * 1024 * 1024 * 1024;
    let item = ReviewItem {
        key: "time-machine-thin".into(),
        label: "Thin local Time Machine snapshots".into(),
        target: format!("Reclaim target: {target_gb} GB"),
        action: "tmutil thinlocalsnapshots".into(),
        reversibility: Reversibility::Permanent,
        risk: "AGGRESSIVE".into(),
        reason: "Time Machine chooses reclaimable local APFS snapshots".into(),
        estimated_bytes: target_bytes,
        requires_app_closed: None,
        user_data: false,
    };

    ReviewPlan {
        scope: "snapshots".into(),
        title: "Thin Time Machine snapshots".into(),
        items: vec![item],
        impact: "Apple normally manages local snapshots automatically. Use this only for an immediate space need; local recovery snapshots may be removed, while backup-disk history is not selected.".into(),
        estimate_note: "Requested reclaim target is not a guarantee. Time Machine decides what is reclaimable; measured free-space change is recorded after the command.".into(),
        total_bytes: target_bytes,
        requires_extra_opt_in: true,
        opt_in_label: OPT_IN_SNAPSHOTS.into(),
    }
}

// ──────────────────────────────────────────────
// Authorization Error & Manager
// ──────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorizationError {
    MissingToken,
    InvalidTokenFormat,
    ExpiredToken { age_secs: u64, max_age: u64 },
    FutureToken,
    StaleGeneration { token_gen: u64, current_gen: u64 },
    FingerprintMismatch,
    InvalidSignature,
    TokenAlreadyConsumed,
    ExtraOptInRequired,
    TargetIdentityChanged(String),
}

impl fmt::Display for AuthorizationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingToken => write!(f, "A review token is required for this operation"),
            Self::InvalidTokenFormat => write!(f, "Invalid review token format"),
            Self::ExpiredToken { age_secs, max_age } => write!(
                f,
                "Review token expired (age {age_secs}s > max {max_age}s); fresh review required"
            ),
            Self::FutureToken => write!(f, "Review token timestamp is in the future"),
            Self::StaleGeneration { token_gen, current_gen } => write!(
                f,
                "Review is stale (generation {token_gen} != {current_gen}); rules or configuration changed"
            ),
            Self::FingerprintMismatch => write!(
                f,
                "Review plan fingerprint mismatch; selection or target items changed"
            ),
            Self::InvalidSignature => write!(f, "Invalid review token cryptographic signature"),
            Self::TokenAlreadyConsumed => write!(
                f,
                "Review token was already consumed; single-use tokens cannot be reused"
            ),
            Self::ExtraOptInRequired => write!(
                f,
                "Explicit user-data/aggressive opt-in is required for this operation"
            ),
            Self::TargetIdentityChanged(msg) => {
                write!(f, "Target identity changed since review: {msg}")
            }
        }
    }
}

impl std::error::Error for AuthorizationError {}

#[derive(Debug, Clone)]
struct ActiveToken {
    scope: String,
    generation: u64,
    fingerprint: String,
    created_at: u64,
}

pub struct AuthorizationManager {
    secret: [u8; 32],
    generations: Mutex<HashMap<String, u64>>,
    active_tokens: Mutex<HashMap<String, ActiveToken>>,
}

impl Default for AuthorizationManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AuthorizationManager {
    pub fn new() -> Self {
        let mut secret = [0u8; 32];
        let uuid1 = Uuid::new_v4();
        let uuid2 = Uuid::new_v4();
        secret[..16].copy_from_slice(uuid1.as_bytes());
        secret[16..].copy_from_slice(uuid2.as_bytes());

        Self {
            secret,
            generations: Mutex::new(HashMap::new()),
            active_tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn bump_generation(&self, scope: &str) {
        let mut gens = self
            .generations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = gens.entry(scope.to_string()).or_insert(0);
        *entry += 1;
    }

    pub fn bump_all_generations(&self) {
        for scope in [
            "clean",
            "whitelist",
            "apps",
            "purge",
            "developer",
            "memory",
            "analyzer",
            "duplicates",
            "large-files",
            "downloads",
            "snapshots",
            "browser",
            "restore",
        ] {
            self.bump_generation(scope);
        }
    }

    pub fn generation(&self, scope: &str) -> u64 {
        let gens = self
            .generations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        gens.get(scope).copied().unwrap_or(0)
    }

    pub fn issue_token(&self, scope: &str, plan: &ReviewPlan) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let generation = self.generation(scope);
        let fingerprint = plan.fingerprint();
        let nonce = Uuid::new_v4().simple().to_string();

        let payload = format!("{now}:{generation}:{fingerprint}:{nonce}");
        let sig = self.compute_signature(scope, &payload);
        let full_token = format!("{payload}:{sig}");

        let mut tokens = self
            .active_tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Prune old tokens if exceeding capacity
        if tokens.len() >= 256 {
            tokens.retain(|_, t| now.saturating_sub(t.created_at) < DEFAULT_MAX_TOKEN_AGE_SECS);
        }

        tokens.insert(
            full_token.clone(),
            ActiveToken {
                scope: scope.to_string(),
                generation,
                fingerprint,
                created_at: now,
            },
        );

        full_token
    }

    pub fn validate_and_consume(
        &self,
        scope: &str,
        token: &str,
        plan: &ReviewPlan,
        extra_opt_in: bool,
    ) -> Result<(), AuthorizationError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.validate_and_consume_at(scope, token, plan, extra_opt_in, now)
    }

    /// [`Self::validate_and_consume`] with the clock passed in. Private, so only this module's
    /// own tests can move time; the public API always uses the real clock.
    fn validate_and_consume_at(
        &self,
        scope: &str,
        token: &str,
        plan: &ReviewPlan,
        extra_opt_in: bool,
        now: u64,
    ) -> Result<(), AuthorizationError> {
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() != 5 {
            return Err(AuthorizationError::InvalidTokenFormat);
        }

        let timestamp: u64 = parts[0]
            .parse()
            .map_err(|_| AuthorizationError::InvalidTokenFormat)?;
        let token_gen: u64 = parts[1]
            .parse()
            .map_err(|_| AuthorizationError::InvalidTokenFormat)?;
        let fingerprint = parts[2];
        let _nonce = parts[3];
        let signature = parts[4];

        // 1. Check timestamp
        if timestamp > now + 5 {
            return Err(AuthorizationError::FutureToken);
        }
        let age = now.saturating_sub(timestamp);
        if age > DEFAULT_MAX_TOKEN_AGE_SECS {
            return Err(AuthorizationError::ExpiredToken {
                age_secs: age,
                max_age: DEFAULT_MAX_TOKEN_AGE_SECS,
            });
        }

        // 2. Check generation
        let current_gen = self.generation(scope);
        if token_gen != current_gen {
            return Err(AuthorizationError::StaleGeneration {
                token_gen,
                current_gen,
            });
        }

        // 3. Check fingerprint
        let plan_fingerprint = plan.fingerprint();
        if fingerprint != plan_fingerprint {
            return Err(AuthorizationError::FingerprintMismatch);
        }

        // 4. Verify cryptographic signature
        let payload = format!("{timestamp}:{token_gen}:{fingerprint}:{_nonce}");
        let expected_sig = self.compute_signature(scope, &payload);
        if !constant_time_eq_str(signature, &expected_sig) {
            return Err(AuthorizationError::InvalidSignature);
        }

        // 5. Extra opt-in check for aggressive/user-data operations
        if plan.requires_extra_opt_in && !extra_opt_in {
            return Err(AuthorizationError::ExtraOptInRequired);
        }

        // 6. Check active tokens map and consume (SINGLE-USE!)
        let mut tokens = self
            .active_tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match tokens.remove(token) {
            Some(record) => {
                if record.scope != scope
                    || record.generation != current_gen
                    || record.fingerprint != plan_fingerprint
                {
                    return Err(AuthorizationError::FingerprintMismatch);
                }
            }
            None => {
                return Err(AuthorizationError::TokenAlreadyConsumed);
            }
        }

        Ok(())
    }

    fn compute_signature(&self, scope: &str, payload: &str) -> String {
        let message = format!("{scope}:{payload}");
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.secret).expect("HMAC accepts keys of any length");
        mac.update(message.as_bytes());
        format!("{:x}", mac.finalize().into_bytes())
    }
}

pub static AUTHORIZATION_MANAGER: LazyLock<AuthorizationManager> =
    LazyLock::new(AuthorizationManager::new);

// ──────────────────────────────────────────────
// Crypto Helper Functions
// ──────────────────────────────────────────────

fn constant_time_eq_str(a: &str, b: &str) -> bool {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    if a_bytes.len() != b_bytes.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a_bytes.iter().zip(b_bytes.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod token_clock_tests {
    use super::*;

    fn plan() -> ReviewPlan {
        restore_plan(
            Path::new("/Users/x/.Trash/a.txt"),
            Path::new("/Users/x/a.txt"),
        )
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    #[test]
    fn a_token_older_than_the_maximum_age_is_refused_and_not_consumed() {
        let manager = AuthorizationManager::new();
        let plan = plan();
        let token = manager.issue_token("restore", &plan);
        let later = now() + DEFAULT_MAX_TOKEN_AGE_SECS + 2;

        match manager.validate_and_consume_at("restore", &token, &plan, false, later) {
            Err(AuthorizationError::ExpiredToken { max_age, .. }) => {
                assert_eq!(max_age, DEFAULT_MAX_TOKEN_AGE_SECS)
            }
            other => panic!("an expired token must be refused, got {other:?}"),
        }
        // The refusal did not consume the token, and inside the window it is still accepted once.
        manager
            .validate_and_consume_at("restore", &token, &plan, false, now())
            .expect("a fresh token is accepted");
        assert_eq!(
            manager.validate_and_consume_at("restore", &token, &plan, false, now()),
            Err(AuthorizationError::TokenAlreadyConsumed)
        );
    }

    #[test]
    fn a_token_from_the_future_is_refused() {
        let manager = AuthorizationManager::new();
        let plan = plan();
        let token = manager.issue_token("restore", &plan);
        let earlier = now().saturating_sub(60);
        assert_eq!(
            manager.validate_and_consume_at("restore", &token, &plan, false, earlier),
            Err(AuthorizationError::FutureToken)
        );
    }
}
