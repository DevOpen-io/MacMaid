use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use crate::apps::{AppComponent, AppOwnership, ApplicationManager, InstalledApplication};
use crate::browser_storage::BrowserStorageInspector;
use crate::cleaner::{reject_trash_emptying_with_trash_moves, require_normal_user, Cleaner};
use crate::developer::{DeveloperSection, DeveloperStorageCenter};
use crate::duplicates::{verify_duplicate_selection, DuplicateCheck, DuplicateGroup};
use crate::fs_ops::TargetIdentity;
use crate::memory::{MemoryService, ProcessInfo};
use crate::models::{
    ActionType, CleanupAction, CleanupCategory, CleanupItem, OperationResult, RiskLevel,
};
use crate::purge::{ProjectArtifact, ProjectPurgeManager};
use crate::review::{
    analyzer_trash_plan, application_plan, cleanup_plan, developer_plan, downloads_trash_plan,
    duplicate_trash_plan, large_files_trash_plan, process_plan, purge_plan, snapshot_plan,
    ReviewPlan, TrashPlanEntry, AUTHORIZATION_MANAGER,
};
use crate::safety::PathSafety;
use crate::scanner::revalidate_cleanup_items;
use crate::snapshots::SnapshotManager;
use crate::system::size_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrashSource {
    Analyzer,
    Duplicate,
    LargeFile,
    Download,
}

impl TrashSource {
    fn validate(self, path: &std::path::Path) -> Result<PathBuf, String> {
        let validation = match self {
            Self::Analyzer => PathSafety::validate_analyzer_candidate(path),
            Self::Duplicate | Self::LargeFile => PathSafety::validate_user_file_candidate(path),
            Self::Download => PathSafety::validate_download_candidate(path),
        };
        validation.map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone)]
enum OperationKind {
    Cleanup(Vec<CleanupItem>),
    Purge(Vec<ProjectArtifact>),
    Developer(DeveloperSection),
    Trash {
        source: TrashSource,
        paths: Vec<PathBuf>,
        duplicate_groups: Vec<DuplicateGroup>,
    },
    Process {
        process: ProcessInfo,
        force: bool,
    },
    Snapshots {
        target_bytes: u64,
    },
    Restore {
        trash_path: PathBuf,
        original_path: PathBuf,
    },
    BrowserCaches {
        items: Vec<CleanupItem>,
    },
    Apps {
        app: InstalledApplication,
        components: Vec<AppComponent>,
    },
}

#[derive(Debug, Clone)]
pub struct StagedOperation {
    plan: ReviewPlan,
    token: String,
    kind: OperationKind,
    /// Paths whose `(device, inode)` was captured when the plan and token were issued.
    identities: Vec<(PathBuf, TargetIdentity)>,
}

impl StagedOperation {
    pub fn plan(&self) -> &ReviewPlan {
        &self.plan
    }

    pub fn scope(&self) -> &str {
        &self.plan.scope
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedEntryRecord {
    pub path: PathBuf,
    pub bytes: u64,
    pub moved_to_trash: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationReport {
    pub scope: String,
    pub title: String,
    pub processed_bytes: u64,
    pub trashed_bytes: u64,
    pub reclaimed_bytes: u64,
    pub observed_free_bytes_delta: Option<i64>,
    pub failed: usize,
    pub skipped: usize,
    pub details: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_entries: Vec<RemovedEntryRecord>,
}

impl OperationReport {
    pub fn succeeded(&self) -> bool {
        self.failed == 0
    }
}

#[derive(Default)]
pub struct OperationService {
    cleaner: Cleaner,
}

impl OperationService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_cleaner(cleaner: Cleaner) -> Self {
        Self { cleaner }
    }

    pub fn audit_history(&self, limit: usize) -> Vec<crate::reporting::OperationRecord> {
        self.cleaner.logger.read_history(limit)
    }

    pub fn stage_clean(&self, items: Vec<CleanupItem>) -> Result<StagedOperation, String> {
        if items.is_empty() {
            return Err("No cleanup items were selected".into());
        }
        reject_trash_emptying_with_trash_moves(&items)?;
        let items = expand_trash_emptying(items)?;
        for item in &items {
            if item.action.kind == ActionType::MoveToTrash {
                let path = item
                    .path
                    .as_ref()
                    .ok_or_else(|| "Trash item has no path".to_string())?;
                require_utf8_trash_targets(std::slice::from_ref(path))?;
            }
        }
        for (item, verdict) in items.iter().zip(revalidate_cleanup_items(&items)) {
            verdict.map_err(|error| format!("{}: {error}", item.label))?;
        }
        self.stage(
            cleanup_plan("Smart Clean", &items),
            OperationKind::Cleanup(items),
        )
    }

    /// Stage an application removal only when ownership is proven and a supported route exists.
    ///
    /// - Homebrew-owned: the plan is permanent and execution runs `brew uninstall --cask`.
    /// - App Store or unmanaged: the bundle and selected leftovers move to the Trash.
    /// - Package-owned or unverified: refused before a review plan and token exist, because macOS
    ///   has no supported uninstall for a pkg receipt and a guess could break the manager.
    pub fn stage_uninstall(
        &self,
        mut app: InstalledApplication,
        components: Vec<AppComponent>,
    ) -> Result<StagedOperation, String> {
        require_normal_user()?;
        if !app.ownership.uninstall_supported() {
            return Err(ApplicationManager::uninstall_refusal(&app));
        }
        let verified = match &app.ownership {
            AppOwnership::Homebrew { token } => {
                if !crate::apps::valid_cask_token(token) {
                    return Err("invalid Homebrew cask token; nothing was staged".into());
                }
                ApplicationManager::verify_ownership(&app)
            }
            _ => ApplicationManager::verify_ownership(&app),
        };
        if verified != app.ownership {
            return Err(format!(
                "{} ownership no longer matches the reviewed decision; nothing was staged",
                app.name
            ));
        }
        if ApplicationManager::application_is_running(&app) {
            return Err(format!(
                "{} is running; close it before reviewing its uninstall",
                app.name
            ));
        }
        let bundle = ApplicationManager::validate_app_bundle(std::path::Path::new(&app.path), &app)
            .map_err(|error| error.to_string())?;
        for component in &components {
            ApplicationManager::validate_app_component(std::path::Path::new(&component.path))
                .map_err(|error| error.to_string())?;
        }
        app.path = bundle.to_string_lossy().to_string();
        let plan = application_plan(&app, &components);
        self.stage(plan, OperationKind::Apps { app, components })
    }

    pub fn stage_purge(&self, artifacts: Vec<ProjectArtifact>) -> Result<StagedOperation, String> {
        if artifacts.is_empty() {
            return Err("No project artifacts were selected".into());
        }
        for artifact in &artifacts {
            ProjectPurgeManager::validate_project_artifact(std::path::Path::new(&artifact.path))
                .map_err(|error| error.to_string())?;
        }
        self.stage(purge_plan(&artifacts), OperationKind::Purge(artifacts))
    }

    pub fn stage_developer_clean(
        &self,
        section: DeveloperSection,
    ) -> Result<StagedOperation, String> {
        if !section.cleanable {
            return Err("This developer section is not directly cleanable".into());
        }
        DeveloperStorageCenter::validate_developer_path(std::path::Path::new(
            section.path.as_deref().unwrap_or_default(),
        ))
        .map_err(|error| error.to_string())?;
        self.stage(developer_plan(&section), OperationKind::Developer(section))
    }

    pub fn stage_trash(
        &self,
        source: TrashSource,
        paths: Vec<PathBuf>,
    ) -> Result<StagedOperation, String> {
        if paths.is_empty() {
            return Err("No files were selected".into());
        }
        require_utf8_trash_targets(&paths)?;
        let mut total = 0u64;
        let mut entries = Vec::with_capacity(paths.len());
        for path in &paths {
            source.validate(path)?;
            let bytes = size_of(path, None);
            total = total.saturating_add(bytes);
            entries.push(TrashPlanEntry {
                path: path.clone(),
                bytes,
            });
        }
        let plan = match source {
            TrashSource::Analyzer => analyzer_trash_plan(&entries, total),
            TrashSource::Duplicate => duplicate_trash_plan(&entries, total),
            TrashSource::LargeFile => large_files_trash_plan(&entries, total),
            TrashSource::Download => downloads_trash_plan(&entries, total),
        };
        self.stage(
            plan,
            OperationKind::Trash {
                source,
                paths,
                duplicate_groups: Vec::new(),
            },
        )
    }

    pub fn stage_duplicate_trash(
        &self,
        groups: &[DuplicateGroup],
        selected: Vec<PathBuf>,
    ) -> Result<StagedOperation, String> {
        if selected.is_empty() {
            return Err("No duplicate files were selected".into());
        }
        require_utf8_trash_targets(&selected)?;
        // Staging runs on the interface thread, so it proves the selection with metadata only;
        // execution re-reads every touched file before anything moves.
        verify_duplicate_selection(groups, &selected, DuplicateCheck::Metadata)?;
        let mut total = 0u64;
        let mut entries = Vec::with_capacity(selected.len());
        for path in &selected {
            TrashSource::Duplicate.validate(path)?;
            let path_string = path.to_string_lossy();
            let bytes = groups
                .iter()
                .find(|group| group.files.iter().any(|file| file == &path_string))
                .map(|group| group.size)
                .unwrap_or_default();
            total = total.saturating_add(bytes);
            entries.push(TrashPlanEntry {
                path: path.clone(),
                bytes,
            });
        }
        self.stage(
            duplicate_trash_plan(&entries, total),
            OperationKind::Trash {
                source: TrashSource::Duplicate,
                paths: selected,
                duplicate_groups: groups.to_vec(),
            },
        )
    }

    pub fn stage_process(
        &self,
        process: ProcessInfo,
        force: bool,
    ) -> Result<StagedOperation, String> {
        if process.is_protected {
            return Err("Protected processes cannot be terminated".into());
        }
        self.stage(
            process_plan(&process, force),
            OperationKind::Process { process, force },
        )
    }

    pub fn stage_snapshots(&self, target_bytes: u64) -> Result<StagedOperation, String> {
        if target_bytes == 0 {
            return Err("Snapshot reclaim target must be greater than zero".into());
        }
        let target_gb = target_bytes / (1024 * 1024 * 1024);
        if target_gb == 0 {
            return Err("Snapshot reclaim target must be at least 1 GB".into());
        }
        self.stage(
            snapshot_plan(target_gb),
            OperationKind::Snapshots { target_bytes },
        )
    }

    /// Review a History restore. Moving an item out of the Trash changes the user's folders too,
    /// so it goes through the same single-use review as every other operation.
    pub fn stage_restore(
        &self,
        trash_path: PathBuf,
        original_path: PathBuf,
    ) -> Result<StagedOperation, String> {
        PathSafety::validate_restore_source(&trash_path).map_err(|error| error.to_string())?;
        PathSafety::validate_restore_destination(&original_path)
            .map_err(|error| error.to_string())?;
        if std::fs::symlink_metadata(&original_path).is_ok() {
            return Err(format!(
                "Original path already exists: {}",
                original_path.display()
            ));
        }
        self.stage(
            crate::review::restore_plan(&trash_path, &original_path),
            OperationKind::Restore {
                trash_path,
                original_path,
            },
        )
    }

    pub fn stage_browser_caches(&self, paths: Vec<PathBuf>) -> Result<StagedOperation, String> {
        if paths.is_empty() {
            return Err("No browser caches were selected".into());
        }
        let verified_paths = BrowserStorageInspector::validate_cache_paths(&paths)
            .map_err(|error| error.to_string())?;
        let mut items = Vec::with_capacity(verified_paths.len());
        for path in verified_paths {
            let bytes = size_of(&path, None);
            let mut item = CleanupItem::new(
                CleanupCategory::BrowserCaches,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string(),
                Some(path.clone()),
                bytes,
                RiskLevel::Safe,
                "Disposable browser cache; site data is excluded",
                CleanupAction::remove_children(),
            );
            if let Some(browser_app) =
                BrowserStorageInspector::browser_process_for_cache_path(&path)
            {
                item = item.with_app_closed(browser_app);
            }
            items.push(item);
        }
        let mut plan = cleanup_plan("Browser Cache Cleanup", &items);
        plan.scope = "browser".into();
        plan.impact =
            "Only disposable browser caches are removed. Cookies, sessions and site data stay untouched."
                .into();
        self.stage(plan, OperationKind::BrowserCaches { items })
    }

    fn stage(&self, plan: ReviewPlan, kind: OperationKind) -> Result<StagedOperation, String> {
        require_normal_user()?;
        if plan.items.is_empty() {
            return Err("The reviewed operation has no items".into());
        }
        let identities = Self::capture_identities(&kind)?;
        let token = AUTHORIZATION_MANAGER.issue_token(&plan.scope, &plan);
        Ok(StagedOperation {
            plan,
            token,
            kind,
            identities,
        })
    }

    /// Capture the identity of every path a staged action would touch.
    ///
    /// A path that already disappeared is not recorded: the per-item revalidation reports it as a
    /// failure. Any other metadata error fails staging, because an unverifiable target cannot be
    /// reviewed safely.
    fn capture_identities(kind: &OperationKind) -> Result<Vec<(PathBuf, TargetIdentity)>, String> {
        let mut paths: Vec<PathBuf> = Vec::new();
        match kind {
            OperationKind::Cleanup(items) | OperationKind::BrowserCaches { items } => {
                paths.extend(items.iter().filter_map(|item| item.path.clone()));
            }
            OperationKind::Purge(artifacts) => {
                paths.extend(
                    artifacts
                        .iter()
                        .map(|artifact| PathBuf::from(&artifact.path)),
                );
            }
            OperationKind::Developer(section) => {
                if let Some(path) = &section.path {
                    paths.push(PathBuf::from(path));
                }
            }
            OperationKind::Trash { paths: targets, .. } => paths.extend(targets.iter().cloned()),
            OperationKind::Restore { trash_path, .. } => paths.push(trash_path.clone()),
            OperationKind::Apps { app, components } => {
                paths.push(PathBuf::from(&app.path));
                paths.extend(
                    components
                        .iter()
                        .map(|component| PathBuf::from(&component.path)),
                );
            }
            OperationKind::Process { .. } | OperationKind::Snapshots { .. } => {}
        }

        let mut identities = Vec::with_capacity(paths.len());
        for path in paths {
            match TargetIdentity::of_path(&path) {
                Ok(identity) => identities.push((path, identity)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "Reviewed target cannot be verified: {}: {error}",
                        path.display()
                    ))
                }
            }
        }
        Ok(identities)
    }

    fn verify_staged_identities(identities: &[(PathBuf, TargetIdentity)]) -> Result<(), String> {
        for (path, expected) in identities {
            match std::fs::symlink_metadata(path) {
                Ok(meta) => {
                    if meta.dev() != expected.device || meta.ino() != expected.inode {
                        return Err(format!(
                            "Reviewed target changed after review: {}",
                            path.display()
                        ));
                    }
                }
                // A vanished target is not a different object; the per-item revalidation will
                // report it and the other reviewed items can still run.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "Reviewed target cannot be verified: {}: {error}",
                        path.display()
                    ))
                }
            }
        }
        Ok(())
    }

    pub fn execute(
        &self,
        staged: StagedOperation,
        extra_opt_in: bool,
    ) -> Result<OperationReport, String> {
        require_normal_user()?;
        let StagedOperation {
            plan,
            token,
            kind,
            identities,
        } = staged;
        AUTHORIZATION_MANAGER
            .validate_and_consume(&plan.scope, &token, &plan, extra_opt_in)
            .map_err(|error| error.to_string())?;
        // The token proves the plan is the one the user reviewed; this proves the objects at its
        // paths are still the reviewed objects. A name that was moved aside and recreated between
        // review and execution is refused before the first mutation.
        Self::verify_staged_identities(&identities)?;
        let identities: std::collections::HashMap<PathBuf, TargetIdentity> =
            identities.into_iter().collect();

        let operation_id = uuid::Uuid::new_v4().to_string();
        let clean_already_logs_summary = matches!(
            &kind,
            OperationKind::Cleanup(_)
                | OperationKind::Developer(_)
                | OperationKind::BrowserCaches { .. }
                | OperationKind::Snapshots { .. }
        );
        let mut report = OperationReport {
            scope: plan.scope.clone(),
            title: plan.title.clone(),
            ..OperationReport::default()
        };

        let execution: Result<(), String> = (|| {
            match kind {
                OperationKind::Cleanup(items) => {
                    // Every item is checked again against what its scanner would offer now; an
                    // item that no longer qualifies is reported as failed and never executed.
                    reject_trash_emptying_with_trash_moves(&items)?;
                    let verdicts = revalidate_cleanup_items(&items);
                    let mut current = Vec::with_capacity(items.len());
                    let mut refused = Vec::new();
                    for (item, verdict) in items.into_iter().zip(verdicts) {
                        match verdict {
                            Ok(()) => current.push(item),
                            Err(error) => {
                                // A refused item is a failure and is audited like one.
                                self.cleaner
                                    .logger
                                    .ensure_audit_safe()
                                    .map_err(|error| error.to_string())?;
                                self.cleaner
                                    .logger
                                    .log_item(
                                        &item,
                                        "failed",
                                        Some(&error),
                                        &operation_id,
                                        None,
                                        0,
                                        0,
                                        None,
                                    )
                                    .map_err(|error| error.to_string())?;
                                refused.push(format!("{}: {error}", item.label));
                            }
                        }
                    }
                    let nothing_ran = current.is_empty();
                    let result = if nothing_ran {
                        crate::models::OperationResult::default()
                    } else {
                        self.cleaner.execute_with_identities(
                            &current,
                            true,
                            extra_opt_in,
                            &identities,
                            |_, _, _, _| {},
                        )?
                    };
                    report = report_from_clean_result(plan.title.clone(), result);
                    report.failed += refused.len();
                    report.details.extend(refused);
                    report.scope = "clean".into();
                    if nothing_ran {
                        // The cleaner did not run, so it wrote no summary; write one here.
                        self.log_operation_summary(&report, &operation_id)?;
                    }
                }
                OperationKind::Purge(artifacts) => {
                    for artifact in artifacts {
                        match ProjectPurgeManager::purge_artifact(&artifact, &self.cleaner) {
                            Ok(bytes) => {
                                report.processed_bytes =
                                    report.processed_bytes.saturating_add(bytes);
                                report.trashed_bytes = report.trashed_bytes.saturating_add(bytes);
                                report.removed_entries.push(RemovedEntryRecord {
                                    path: PathBuf::from(&artifact.path),
                                    bytes,
                                    moved_to_trash: true,
                                });
                            }
                            Err(error) => {
                                report.failed += 1;
                                report.details.push(format!("{}: {error}", artifact.path));
                            }
                        }
                    }
                }
                OperationKind::Developer(section) => {
                    let expected = section
                        .path
                        .as_ref()
                        .and_then(|path| identities.get(&PathBuf::from(path)))
                        .copied();
                    let reclaimed = DeveloperStorageCenter::clean_section_with_identity(
                        &section,
                        &self.cleaner,
                        expected,
                    )?;
                    report.processed_bytes = reclaimed;
                    report.reclaimed_bytes = reclaimed;
                }
                OperationKind::Trash {
                    source,
                    paths,
                    duplicate_groups,
                } => {
                    if source == TrashSource::Duplicate {
                        // Re-read every selected copy and a kept copy of each touched group. A
                        // copy edited, replaced or swapped for a link since the scan stops the
                        // whole operation before the first move.
                        verify_duplicate_selection(
                            &duplicate_groups,
                            &paths,
                            DuplicateCheck::Content,
                        )?;
                    }
                    for path in paths {
                        if let Err(error) = source.validate(&path) {
                            report.failed += 1;
                            report.details.push(format!("{}: {error}", path.display()));
                            continue;
                        }
                        let bytes = size_of(&path, None);
                        match self.cleaner.move_reviewed_item_to_trash(
                            &path,
                            |candidate| match source {
                                TrashSource::Analyzer => {
                                    PathSafety::validate_analyzer_candidate(candidate)
                                }
                                TrashSource::Duplicate | TrashSource::LargeFile => {
                                    PathSafety::validate_user_file_candidate(candidate)
                                }
                                TrashSource::Download => {
                                    PathSafety::validate_download_candidate(candidate)
                                }
                            },
                            Some(bytes),
                        ) {
                            Ok(_) => {
                                report.processed_bytes =
                                    report.processed_bytes.saturating_add(bytes);
                                report.trashed_bytes = report.trashed_bytes.saturating_add(bytes);
                                report.removed_entries.push(RemovedEntryRecord {
                                    path,
                                    bytes,
                                    moved_to_trash: true,
                                });
                            }
                            Err(error) => {
                                report.failed += 1;
                                report.details.push(format!("{}: {error}", path.display()));
                            }
                        }
                    }
                }
                OperationKind::Process { process, force } => {
                    MemoryService::default().terminate_process_checked(
                        process.pid,
                        Some(process.start_time),
                        Some(&process.executable),
                        force,
                    )?;
                    report.details.push(format!(
                        "{} signal sent to {} (PID {})",
                        if force { "SIGKILL" } else { "SIGTERM" },
                        process.name,
                        process.pid
                    ));
                }
                OperationKind::Snapshots { target_bytes } => {
                    let result = SnapshotManager::thin_snapshots(target_bytes, &self.cleaner)?;
                    report.processed_bytes = result.requested_reclaim_bytes;
                    report.reclaimed_bytes =
                        result.observed_free_bytes_delta.unwrap_or_default().max(0) as u64;
                    report.observed_free_bytes_delta = result.observed_free_bytes_delta;
                    if !result.success {
                        return Err(if result.error.is_empty() {
                            "tmutil did not complete snapshot thinning".into()
                        } else {
                            result.error
                        });
                    }
                    report.details.push(result.output);
                }
                OperationKind::Restore {
                    trash_path,
                    original_path,
                } => {
                    let restored =
                        crate::recovery::RecoveryCenter::restore(&trash_path, &original_path)?;
                    report
                        .details
                        .push(format!("Restored: {}", restored.display()));
                }
                OperationKind::Apps { app, components } => {
                    execute_application_uninstall(&self.cleaner, &app, &components, &mut report)?;
                }
                OperationKind::BrowserCaches { items } => {
                    let requested_paths = items
                        .iter()
                        .map(|item| {
                            item.path
                                .clone()
                                .ok_or_else(|| "Browser cache item has no path".to_string())
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let verified_paths =
                        BrowserStorageInspector::validate_cache_paths(&requested_paths)
                            .map_err(|error| error.to_string())?;
                    let mut verified_items = Vec::with_capacity(items.len());
                    for (mut item, verified) in items.into_iter().zip(verified_paths) {
                        item.path = Some(verified);
                        verified_items.push(item);
                    }
                    let result = self.cleaner.execute_with_identities(
                        &verified_items,
                        true,
                        false,
                        &identities,
                        |_, _, _, _| {},
                    )?;
                    report = report_from_clean_result(plan.title.clone(), result);
                    report.scope = "browser".into();
                }
            }
            Ok(())
        })();

        if let Err(error) = execution {
            report.failed += 1;
            report.details.push(error.clone());
            self.log_operation_summary(&report, &operation_id)?;
            return Err(error);
        }

        if !clean_already_logs_summary {
            self.log_operation_summary(&report, &operation_id)?;
        }

        Ok(report)
    }
}

/// Execute the reviewed application route. Ownership, the running state and every path are
/// re-established now: a bundle whose manager claim changed is never removed on the old decision,
/// and a manager-owned bundle never falls back to a raw Trash move.
fn execute_application_uninstall(
    cleaner: &Cleaner,
    app: &InstalledApplication,
    components: &[AppComponent],
    report: &mut OperationReport,
) -> Result<(), String> {
    let verified = ApplicationManager::verify_ownership(app);
    if verified != app.ownership {
        return Err(format!(
            "{} ownership changed since review; nothing was removed",
            app.name
        ));
    }
    if ApplicationManager::application_is_running(app) {
        return Err(format!("{} is running; nothing was removed", app.name));
    }
    match &app.ownership {
        AppOwnership::Homebrew { token } => {
            if !crate::apps::valid_cask_token(token) {
                return Err("invalid Homebrew cask token; nothing was removed".into());
            }
            let brew = crate::system::brew_executable().ok_or_else(|| {
                "Homebrew is no longer available; nothing was removed".to_string()
            })?;
            let result = crate::system::run_command(
                &brew.to_string_lossy(),
                &["uninstall", "--cask", token],
                std::time::Duration::from_secs(600),
                None,
            );
            if !result.succeeded() {
                let detail = result.stderr.trim();
                return Err(if detail.is_empty() {
                    format!("Homebrew could not uninstall the cask {token}")
                } else {
                    format!("Homebrew could not uninstall the cask {token}: {detail}")
                });
            }
            report.processed_bytes = report.processed_bytes.saturating_add(app.bytes);
            // The manager deleted the files; nothing is waiting in the Trash.
            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(app.bytes);
            report.removed_entries.push(RemovedEntryRecord {
                path: PathBuf::from(&app.path),
                bytes: app.bytes,
                moved_to_trash: false,
            });
            report
                .details
                .push(format!("Homebrew cask uninstalled: {token}"));
            // The plan also lists the reviewed leftovers. The manager removes the app; the
            // selected components still move to the Trash exactly as reviewed.
            for component in components {
                let path = std::path::Path::new(&component.path);
                match cleaner.move_reviewed_item_to_trash(
                    path,
                    ApplicationManager::validate_app_component,
                    Some(component.bytes),
                ) {
                    Ok(_) => {
                        report.processed_bytes =
                            report.processed_bytes.saturating_add(component.bytes);
                        report.trashed_bytes = report.trashed_bytes.saturating_add(component.bytes);
                        report.removed_entries.push(RemovedEntryRecord {
                            path: path.to_path_buf(),
                            bytes: component.bytes,
                            moved_to_trash: true,
                        });
                    }
                    Err(error) => {
                        report.failed += 1;
                        report.details.push(format!("{}: {error}", component.label));
                    }
                }
            }
            Ok(())
        }
        AppOwnership::Unmanaged | AppOwnership::AppStore => {
            let bundle_path =
                ApplicationManager::validate_app_bundle(std::path::Path::new(&app.path), app)
                    .map_err(|error| error.to_string())?;
            cleaner
                .move_reviewed_item_to_trash(
                    &bundle_path,
                    |path| ApplicationManager::validate_app_bundle(path, app),
                    Some(app.bytes),
                )
                .map_err(|error| format!("{}: {error}", app.name))?;
            report.processed_bytes = report.processed_bytes.saturating_add(app.bytes);
            report.trashed_bytes = report.trashed_bytes.saturating_add(app.bytes);
            report.removed_entries.push(RemovedEntryRecord {
                path: bundle_path.clone(),
                bytes: app.bytes,
                moved_to_trash: true,
            });
            for component in components {
                let path = std::path::Path::new(&component.path);
                match cleaner.move_reviewed_item_to_trash(
                    path,
                    ApplicationManager::validate_app_component,
                    Some(component.bytes),
                ) {
                    Ok(_) => {
                        report.processed_bytes =
                            report.processed_bytes.saturating_add(component.bytes);
                        report.trashed_bytes = report.trashed_bytes.saturating_add(component.bytes);
                        report.removed_entries.push(RemovedEntryRecord {
                            path: path.to_path_buf(),
                            bytes: component.bytes,
                            moved_to_trash: true,
                        });
                    }
                    Err(error) => {
                        report.failed += 1;
                        report.details.push(format!("{}: {error}", component.label));
                    }
                }
            }
            Ok(())
        }
        AppOwnership::Package { .. } | AppOwnership::Unknown => {
            Err(ApplicationManager::uninstall_refusal(app))
        }
    }
}

impl OperationService {
    fn log_operation_summary(
        &self,
        report: &OperationReport,
        operation_id: &str,
    ) -> Result<(), String> {
        self.cleaner
            .logger
            .ensure_audit_safe()
            .map_err(|error| error.to_string())?;
        let summary = OperationResult {
            freed: report.reclaimed_bytes,
            failed: report.failed,
            skipped: report.skipped,
            details: report.details.clone(),
            scanned_estimated_bytes: report.processed_bytes,
            processed_estimated_bytes: report.processed_bytes,
            trash_moved_estimated_bytes: report.trashed_bytes,
            observed_free_bytes_delta: report.observed_free_bytes_delta,
            unknown_reclaim_count: 0,
            measurement_notes: Vec::new(),
        };
        self.cleaner
            .logger
            .log_summary(&report.title, &summary, operation_id)
            .map_err(|error| error.to_string())
    }
}

/// Replace a reviewed "empty Trash" item with one permanent-delete item per entry now in Trash.
///
/// Emptying the Trash used to remove whatever `~/.Trash` held at execution time, including items
/// moved there after the review. Each entry is now listed in the plan by name, and execution can
/// only delete those exact entries; anything trashed later stays recoverable.
fn expand_trash_emptying(items: Vec<CleanupItem>) -> Result<Vec<CleanupItem>, String> {
    use std::os::unix::fs::MetadataExt;

    let mut expanded = Vec::with_capacity(items.len());
    for item in items {
        let empties_trash_root = item.category == CleanupCategory::Trash
            && item.action.kind == ActionType::RemoveChildren;
        if !empties_trash_root {
            expanded.push(item);
            continue;
        }
        let trash = crate::safety::dirs_home()
            .map(|home| home.join(".Trash"))
            .ok_or_else(|| "Home directory unavailable".to_string())?;
        if item.path.as_deref() != Some(trash.as_path()) {
            return Err("Only ~/.Trash can be emptied".into());
        }
        let uid = unsafe { libc::getuid() };
        let mut children = Vec::new();
        for entry in std::fs::read_dir(&trash).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.uid() != uid || entry.file_name() == ".DS_Store" {
                continue;
            }
            let bytes = if meta.file_type().is_symlink() {
                0
            } else {
                size_of(&path, None)
            };
            children.push(CleanupItem::new(
                CleanupCategory::Trash,
                entry.file_name().to_string_lossy().to_string(),
                Some(path),
                bytes,
                RiskLevel::Aggressive,
                "Item in Trash; deleted permanently",
                CleanupAction::remove_path(),
            ));
        }
        if children.is_empty() {
            return Err("Trash has no items to delete".into());
        }
        children.sort_by(|a, b| a.path.cmp(&b.path));
        expanded.extend(children);
    }
    Ok(expanded)
}

/// Refuse a Trash target whose native path cannot be written back losslessly.
///
/// The review plan, the audit record and the History restore path all carry strings, so a
/// non-UTF-8 name would be flattened into a path the user never reviewed. Staging fails closed
/// for every target before a review plan exists; the Cleaner enforces the same rule at the
/// execution boundary.
fn require_utf8_trash_targets(paths: &[PathBuf]) -> Result<(), String> {
    for path in paths {
        crate::safety::require_utf8_trash_target(path)?;
    }
    Ok(())
}

fn report_from_clean_result(title: String, result: OperationResult) -> OperationReport {
    OperationReport {
        scope: String::new(),
        title,
        processed_bytes: result.processed_estimated_bytes,
        trashed_bytes: result.trash_moved_estimated_bytes,
        reclaimed_bytes: result.freed,
        observed_free_bytes_delta: result.observed_free_bytes_delta,
        failed: result.failed,
        skipped: result.skipped,
        details: result.details,
        removed_entries: Vec::new(),
    }
}
