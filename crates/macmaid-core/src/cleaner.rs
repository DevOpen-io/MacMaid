use std::collections::HashMap;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

use crate::config::Config;
use crate::fs_ops::{
    move_to_trash_exclusive, remove_children_of_directory, remove_validated_path_with_identity,
    unique_trash_destination, TargetIdentity,
};
use crate::models::{
    ActionType, CleanupAction, CleanupCategory, CleanupItem, OperationResult, RiskLevel,
};
use crate::reporting::{AuditLogger, FreeSpaceProbe};
use crate::safety::{
    dirs_home, has_protected_bundle_component, require_utf8_trash_target, PathSafety,
    PathSafetyError,
};
use crate::system::{human_bytes, process_running, run_command, size_of};

#[derive(Default)]
pub struct Cleaner {
    pub config: Config,
    pub safety: PathSafety,
    pub logger: AuditLogger,
}

impl Cleaner {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            safety: PathSafety::default(),
            logger: AuditLogger::default(),
        }
    }

    pub fn execute<F>(
        &self,
        items: &[CleanupItem],
        apply: bool,
        allow_manual_fallback: bool,
        progress: F,
    ) -> Result<OperationResult, String>
    where
        F: FnMut(usize, usize, &CleanupItem, &str),
    {
        self.execute_with_identities(
            items,
            apply,
            allow_manual_fallback,
            &HashMap::new(),
            progress,
        )
    }

    /// Execute items whose reviewed identities were captured at staging.
    ///
    /// A path whose opened object no longer matches the captured device, inode, owner or kind is
    /// refused. Cleaner callers that never staged a review pass an empty map and rely on the
    /// path-level checks; the desktop application always comes through `OperationService`.
    pub fn execute_with_identities<F>(
        &self,
        items: &[CleanupItem],
        apply: bool,
        allow_manual_fallback: bool,
        identities: &HashMap<PathBuf, TargetIdentity>,
        mut progress: F,
    ) -> Result<OperationResult, String>
    where
        F: FnMut(usize, usize, &CleanupItem, &str),
    {
        let mut result = OperationResult {
            scanned_estimated_bytes: items.iter().map(|i| i.estimated_bytes).sum(),
            ..Default::default()
        };

        if !apply {
            result.skipped = items.len();
            result.details.push("DRY RUN: no files were changed".into());
            return Ok(result);
        }

        let euid = unsafe { libc::geteuid() };
        let uid = unsafe { libc::getuid() };
        if euid == 0 || uid == 0 {
            return Err("MacMaid must run as your normal user, never with sudo/root".into());
        }

        reject_trash_emptying_with_trash_moves(items)?;
        self.logger.ensure_audit_safe().map_err(|e| e.to_string())?;

        let operation_id = Uuid::new_v4().to_string();
        let free_space = FreeSpaceProbe::capture(items.iter().map(|i| i.path.as_deref()));

        for (idx, item) in items.iter().enumerate() {
            let index = idx + 1;
            progress(index, items.len(), item, "running");

            if item.risk == RiskLevel::ManualOnly
                && !(allow_manual_fallback && item.action.kind == ActionType::ManualCacheFallback)
            {
                result.skipped += 1;
                let _ = self.logger.log_item(
                    item,
                    "skipped",
                    Some("Manual action requires explicit authorization"),
                    &operation_id,
                    None,
                    0,
                    0,
                    None,
                );
                progress(index, items.len(), item, "skipped");
                continue;
            }

            if let Some(app) = &item.requires_app_closed {
                if process_running(app) || process_running(&format!("{app}.app")) {
                    result.skipped += 1;
                    let msg = format!("Close {app} first");
                    result.details.push(format!("{}: {msg}", item.label));
                    let _ = self.logger.log_item(
                        item,
                        "skipped",
                        Some(&msg),
                        &operation_id,
                        None,
                        0,
                        0,
                        None,
                    );
                    progress(index, items.len(), item, "skipped");
                    continue;
                }
            }

            let measured_path = if item.action.kind != ActionType::MoveToTrash {
                item.path.as_deref()
            } else {
                None
            };
            let before = measured_path.map(|p| size_of(p, None)).unwrap_or(0);

            let expected = item
                .path
                .as_ref()
                .and_then(|path| identities.get(path))
                .copied();
            let intent_destination = if item.action.kind == ActionType::MoveToTrash {
                let path = item.path.as_deref().ok_or("missing path")?;
                let destination =
                    unique_trash_destination(path).map_err(|error| error.to_string())?;
                if let Err(error) = self.logger.log_trash_intent(item, &destination) {
                    result.failed += 1;
                    let message = format!("restore intent could not be written: {error}");
                    result.details.push(format!("{}: {message}", item.label));
                    progress(index, items.len(), item, "failed");
                    continue;
                }
                Some(destination)
            } else {
                None
            };
            match self.execute_item_checked(
                item,
                allow_manual_fallback,
                expected,
                intent_destination.as_deref(),
            ) {
                Ok(trash_destination) => {
                    let after = measured_path.map(|p| size_of(p, None)).unwrap_or(0);
                    let mut reclaimed = 0;
                    result.processed_estimated_bytes += item.estimated_bytes;

                    let reclaim_status = if item.action.kind == ActionType::MoveToTrash {
                        result.trash_moved_estimated_bytes += item.estimated_bytes;
                        "moved_to_trash_not_reclaimed"
                    } else if item.action.kind == ActionType::Command {
                        if item.path.is_some() && before > 0 && after >= before {
                            result.failed += 1;
                            let msg = format!(
                                "command reported success but {} remains in path",
                                human_bytes(after)
                            );
                            result.details.push(format!("{}: {msg}", item.label));
                            let _ = self.logger.log_item(
                                item,
                                "failed",
                                Some(&msg),
                                &operation_id,
                                None,
                                0,
                                0,
                                None,
                            );
                            progress(index, items.len(), item, "failed");
                            continue;
                        }
                        reclaimed = before.saturating_sub(after);
                        if reclaimed > 0 {
                            result.freed += reclaimed;
                            "verified_reduction"
                        } else {
                            result.unknown_reclaim_count += 1;
                            "unknown_manager_effect"
                        }
                    } else {
                        reclaimed = before.saturating_sub(after);
                        if before > 0 && after >= before {
                            result.failed += 1;
                            let msg = format!(
                                "cleanup returned success but {} remains in path",
                                human_bytes(after)
                            );
                            result.details.push(format!("{}: {msg}", item.label));
                            let _ = self.logger.log_item(
                                item,
                                "failed",
                                Some(&msg),
                                &operation_id,
                                None,
                                0,
                                0,
                                None,
                            );
                            progress(index, items.len(), item, "failed");
                            continue;
                        }
                        result.freed += reclaimed;
                        "estimated_from_target_size"
                    };

                    let logged = self.logger.log_item(
                        item,
                        "success",
                        None,
                        &operation_id,
                        trash_destination.as_deref(),
                        item.estimated_bytes,
                        reclaimed,
                        Some(reclaim_status),
                    );
                    if item.action.kind == ActionType::MoveToTrash {
                        if let Err(error) = logged {
                            // The move happened but its completion record did not. The intent
                            // record still names the destination and identity; report failure so
                            // the batch is never presented as an unqualified success.
                            result.failed += 1;
                            let message =
                                format!("moved to Trash but completion record failed: {error}");
                            result.details.push(format!("{}: {message}", item.label));
                            progress(index, items.len(), item, "failed");
                            continue;
                        }
                    } else {
                        let _ = logged;
                    }
                    progress(index, items.len(), item, "success");
                }
                Err(err_msg) => {
                    result.failed += 1;
                    result.details.push(format!("{}: {err_msg}", item.label));
                    let _ = self.logger.log_item(
                        item,
                        "failed",
                        Some(&err_msg),
                        &operation_id,
                        None,
                        0,
                        0,
                        None,
                    );
                    progress(index, items.len(), item, "failed");
                }
            }
        }

        let (delta, notes) = free_space.finish();
        result.observed_free_bytes_delta = delta;
        result.measurement_notes = notes;

        let _ = self
            .logger
            .log_summary("Cleanup operation", &result, &operation_id);
        Ok(result)
    }

    pub fn execute_authorized<F>(
        &self,
        scope: &str,
        token: &str,
        plan: &crate::review::ReviewPlan,
        items: &[CleanupItem],
        extra_opt_in: bool,
        progress: F,
    ) -> Result<OperationResult, String>
    where
        F: FnMut(usize, usize, &CleanupItem, &str),
    {
        crate::review::AUTHORIZATION_MANAGER
            .validate_and_consume(scope, token, plan, extra_opt_in)
            .map_err(|e| format!("Core authorization rejected: {e}"))?;

        self.execute(items, true, extra_opt_in, progress)
    }

    pub fn execute_item(
        &self,
        item: &CleanupItem,
        allow_manual_fallback: bool,
    ) -> Result<Option<PathBuf>, String> {
        self.execute_item_checked(item, allow_manual_fallback, None, None)
    }

    fn execute_item_checked(
        &self,
        item: &CleanupItem,
        _allow_manual_fallback: bool,
        expected: Option<TargetIdentity>,
        trash_destination: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        require_normal_user()?;
        match item.action.kind {
            ActionType::RemovePath => {
                let path = item.path.as_ref().ok_or("missing path")?;
                self.remove_path_checked(path, expected)
                    .map_err(|e| e.to_string())?;
                Ok(None)
            }
            ActionType::RemoveChildren => {
                let path = item.path.as_ref().ok_or("missing path")?;
                self.remove_children_checked(path, expected)
                    .map_err(|e| e.to_string())?;
                Ok(None)
            }
            ActionType::MoveToTrash => {
                let path = item.path.as_ref().ok_or("missing path")?;
                let dest = match trash_destination {
                    Some(destination) => destination.to_path_buf(),
                    None => unique_trash_destination(path).map_err(|e| e.to_string())?,
                };
                self.move_to_trash_to(path, &dest)
                    .map_err(|e| e.to_string())?;
                Ok(Some(dest))
            }
            ActionType::Command => {
                let exec = item
                    .action
                    .executable
                    .as_ref()
                    .ok_or("missing executable")?;
                // The cleaner is an execution boundary of its own: whatever route reaches it, the
                // only command it runs is `brew cleanup` from a standard Homebrew prefix.
                crate::scanner::validate_brew_cleanup_command(exec, &item.action.arguments)?;
                if let Some(path) = &item.path {
                    self.config
                        .require_unprotected(path)
                        .map_err(|e| e.to_string())?;
                }
                if !self
                    .config
                    .patterns(true)
                    .map_err(|e| e.to_string())?
                    .is_empty()
                {
                    return Err("Command-wide scope cannot be checked against whitelist".into());
                }
                let args: Vec<&str> = item.action.arguments.iter().map(|s| s.as_str()).collect();
                let res = run_command(exec, &args, Duration::from_secs(600), None);
                if !res.succeeded() {
                    let err = if !res.stderr.is_empty() {
                        res.stderr
                    } else if !res.stdout.is_empty() {
                        res.stdout
                    } else {
                        "command failed".into()
                    };
                    return Err(err);
                }
                Ok(None)
            }
            ActionType::ManualCacheFallback => Err(
                "manual recursive cache fallback is not a supported operation; no scanner emits it"
                    .into(),
            ),
        }
    }

    fn remove_path_checked(&self, raw: &Path, expected: Option<TargetIdentity>) -> io::Result<()> {
        let authorize = || -> Result<(), PathSafetyError> {
            let validated = self.safety.validate_deletion_path(raw)?;
            if let Some(home) = dirs_home() {
                if has_protected_bundle_component(&home, &validated) {
                    return Err(PathSafetyError::ProtectedBundle(validated));
                }
            }
            if self.safety.allowed_roots.contains(&validated) {
                return Err(PathSafetyError::ProtectedPath(validated));
            }
            self.config.require_unprotected(&validated)?;
            Ok(())
        };
        authorize().map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
        // A policy rule can protect only a nested descendant of a directory target, so the whole
        // tree is checked before the recursive removal starts. A file target has no descendants
        // and the check returns without walking it.
        self.require_no_protected_descendant(raw)?;
        remove_validated_path_with_identity(raw, expected, authorize)
    }

    fn require_no_protected_descendant(&self, root: &Path) -> io::Result<()> {
        self.config
            .require_no_protected_descendant(root)
            .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))
    }

    pub fn remove_children(&self, raw: &Path) -> io::Result<()> {
        self.remove_children_checked(raw, None)
    }

    fn remove_children_checked(
        &self,
        raw: &Path,
        expected: Option<TargetIdentity>,
    ) -> io::Result<()> {
        let root = self
            .safety
            .validate_deletion_path(raw)
            .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
        if let Some(home) = dirs_home() {
            if has_protected_bundle_component(&home, &root) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "a package or managed library is never a recursive cleanup root",
                ));
            }
        }
        // Emptying the Trash wholesale would also delete items moved there after the review.
        // The Trash is emptied only through one reviewed item per entry.
        if dirs_home().is_some_and(|home| root == home.join(".Trash")) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the Trash is emptied only through reviewed per-item deletions",
            ));
        }
        self.require_owned_directory(&root, "cleanup root", true)?;
        self.config
            .require_unprotected(&root)
            .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;

        if !root.exists() {
            return Ok(());
        }
        // Fail before the first removal when a live rule protects any descendant. The descriptor
        // path below then keeps the enumeration and every child removal anchored to the opened
        // root, so a path swapped after the open cannot redirect them.
        self.require_no_protected_descendant(&root)?;
        remove_children_of_directory(&root, expected, |child| {
            self.safety.validate_deletion_path(child)?;
            self.config.require_unprotected(child)?;
            Ok(())
        })
    }

    fn move_to_trash_to(&self, raw: &Path, destination: &Path) -> io::Result<()> {
        require_utf8_trash_target(raw)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let authorize = || -> Result<(), PathSafetyError> {
            let path = PathSafety::validate_trash_candidate(raw)?;
            if std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                return Err(PathSafetyError::SymlinkedAncestor(path));
            }
            let meta = std::fs::symlink_metadata(&path)
                .map_err(|_| PathSafetyError::TargetUnavailable(path.clone()))?;
            let uid = unsafe { libc::getuid() };
            if meta.uid() != uid {
                return Err(PathSafetyError::NotOwnedByCurrentUser(path));
            }
            self.config.require_unprotected(&path)?;
            Ok(())
        };

        authorize().map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
        self.require_no_protected_descendant(raw)?;
        let _trash = user_trash_directory()?;
        move_to_trash_exclusive(raw, destination, authorize)
    }

    /// Move one reviewed path to the Trash and record it.
    ///
    /// This is the core Trash boundary for a native path, so it refuses a path the audit record
    /// cannot carry exactly before it authorizes anything or moves anything: a non-UTF-8 name would
    /// be stored lossily and could not be restored to its own name.
    pub fn move_reviewed_item_to_trash<V>(
        &self,
        raw: &Path,
        validate: V,
        estimated_bytes: Option<u64>,
    ) -> Result<PathBuf, String>
    where
        V: Fn(&Path) -> Result<PathBuf, PathSafetyError>,
    {
        require_utf8_trash_target(raw)?;
        require_normal_user()?;
        self.logger.ensure_audit_safe().map_err(|e| e.to_string())?;

        let authorize = || -> Result<(), PathSafetyError> {
            let path = validate(raw)?;
            if std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                return Err(PathSafetyError::SymlinkedAncestor(path));
            }
            self.config.require_unprotected(&path)?;
            Ok(())
        };

        authorize().map_err(|e| e.to_string())?;
        self.config
            .require_no_protected_descendant(raw)
            .map_err(|e| e.to_string())?;
        let estimate = estimated_bytes.unwrap_or_else(|| size_of(raw, None));
        let _trash = user_trash_directory().map_err(|error| error.to_string())?;
        let destination = unique_trash_destination(raw).map_err(|e| e.to_string())?;
        let item = CleanupItem::new(
            CleanupCategory::Trash,
            raw.file_name().unwrap_or_default().to_string_lossy(),
            Some(raw.to_path_buf()),
            estimate,
            RiskLevel::Aggressive,
            "Explicitly reviewed Trash target",
            CleanupAction::move_to_trash(),
        );
        // The intent is durable before the rename. A crash after the move still leaves the
        // original path, destination and identity for History to verify and restore.
        self.logger
            .log_trash_intent(&item, &destination)
            .map_err(|error| format!("restore intent could not be written: {error}"))?;
        move_to_trash_exclusive(raw, &destination, authorize).map_err(|e| e.to_string())?;

        let operation_id = Uuid::new_v4().to_string();
        self.logger
            .log_item(
                &item,
                "success",
                None,
                &operation_id,
                Some(&destination),
                estimate,
                0,
                Some("moved_to_trash_not_reclaimed"),
            )
            .map_err(|error| format!("moved to Trash but completion record failed: {error}"))?;

        Ok(destination)
    }

    pub fn move_analyzer_item_to_trash(
        &self,
        raw: &Path,
        estimated_bytes: Option<u64>,
    ) -> Result<PathBuf, String> {
        self.move_reviewed_item_to_trash(
            raw,
            |p| PathSafety::validate_analyzer_candidate(p),
            estimated_bytes,
        )
    }

    fn require_owned_directory(
        &self,
        path: &Path,
        label: &str,
        allow_missing: bool,
    ) -> io::Result<()> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) => {
                if allow_missing && e.kind() == io::ErrorKind::NotFound {
                    return Ok(());
                }
                return Err(e);
            }
        };

        let uid = unsafe { libc::getuid() };
        if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{label} must be a user-owned directory: {}", path.display()),
            ));
        }

        Ok(())
    }
}

/// Refuse one batch that both moves items to the Trash and deletes items in the Trash.
///
/// Running them together would destroy, seconds later, an item the review presented as
/// recoverable, together with anything else moved to the Trash before. Emptying the Trash must be
/// reviewed and run on its own.
pub fn reject_trash_emptying_with_trash_moves(items: &[CleanupItem]) -> Result<(), String> {
    let moves_to_trash = items
        .iter()
        .any(|item| item.action.kind == ActionType::MoveToTrash);
    let deletes_from_trash = items.iter().any(|item| {
        item.category == CleanupCategory::Trash && item.action.kind != ActionType::MoveToTrash
    });
    if moves_to_trash && deletes_from_trash {
        return Err(
            "Emptying the Trash must be reviewed on its own; it cannot run in the same operation that moves items to the Trash"
                .into(),
        );
    }
    Ok(())
}

pub fn require_normal_user() -> Result<(), String> {
    let euid = unsafe { libc::geteuid() };
    let uid = unsafe { libc::getuid() };
    if euid == 0 || uid == 0 {
        Err("MacMaid must run as your normal user, never with sudo/root".into())
    } else {
        Ok(())
    }
}

fn user_trash_directory() -> io::Result<PathBuf> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let home =
        dirs_home().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home unavailable"))?;
    let trash = home.join(".Trash");
    PathSafety::reject_symlink_ancestors(&trash)
        .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
    let uid = unsafe { libc::getuid() };
    let meta = match std::fs::symlink_metadata(&trash) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir(&trash)?;
            std::fs::set_permissions(&trash, std::fs::Permissions::from_mode(0o700))?;
            std::fs::symlink_metadata(&trash)?
        }
        Err(error) => return Err(error),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "~/.Trash must be a user-owned real directory",
        ));
    }
    PathSafety::reject_symlink_ancestors(&trash)
        .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error.to_string()))?;
    Ok(trash)
}
