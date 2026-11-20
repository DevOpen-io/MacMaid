use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::apps::{AppComponent, ApplicationManager, InstalledApplication};
use crate::browser_storage::BrowserStorageInspector;
use crate::cleaner::{require_normal_user, Cleaner};
use crate::developer::{DeveloperSection, DeveloperStorageCenter};
use crate::duplicates::DuplicateGroup;
use crate::memory::{MemoryService, ProcessInfo};
use crate::models::{
    ActionType, CleanupAction, CleanupCategory, CleanupItem, OperationResult, RiskLevel,
};
use crate::purge::{ProjectArtifact, ProjectPurgeManager};
use crate::review::{
    analyzer_trash_plan, cleanup_plan, developer_plan, downloads_trash_plan, duplicate_trash_plan,
    large_files_trash_plan, process_plan, purge_plan, snapshot_plan, ReviewPlan,
    AUTHORIZATION_MANAGER,
};
use crate::safety::PathSafety;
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
    BrowserCaches {
        items: Vec<CleanupItem>,
    },
}

#[derive(Debug, Clone)]
pub struct StagedOperation {
    plan: ReviewPlan,
    token: String,
    kind: OperationKind,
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
        for item in &items {
            if item.action.kind == ActionType::MoveToTrash {
                let path = item
                    .path
                    .as_ref()
                    .ok_or_else(|| "Trash item has no path".to_string())?;
                require_utf8_trash_targets(std::slice::from_ref(path))?;
            }
        }
        self.stage(
            cleanup_plan("Smart Clean", &items),
            OperationKind::Cleanup(items),
        )
    }

    /// Automated application removal stays fail-closed while no supported route proves which
    /// package manager owns a bundle, so staging refuses before a review plan and token exist.
    pub fn stage_uninstall(
        &self,
        app: InstalledApplication,
        _components: Vec<AppComponent>,
    ) -> Result<StagedOperation, String> {
        Err(ApplicationManager::automated_uninstall_refusal(&app.name))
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
        for path in &paths {
            source.validate(path)?;
            total = total.saturating_add(size_of(path, None));
        }
        let plan = match source {
            TrashSource::Analyzer => analyzer_trash_plan(&paths, total),
            TrashSource::Duplicate => duplicate_trash_plan(&paths, total),
            TrashSource::LargeFile => large_files_trash_plan(&paths, total),
            TrashSource::Download => downloads_trash_plan(&paths, total),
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
        let mut total = 0u64;
        for path in &selected {
            let path_string = path.to_string_lossy();
            if !groups
                .iter()
                .any(|group| group.files.iter().any(|file| file == &path_string))
            {
                return Err(format!(
                    "Selected path is not part of a reviewed duplicate group: {}",
                    path.display()
                ));
            }
        }
        for group in groups {
            let group_selected = group
                .files
                .iter()
                .filter(|path| selected.iter().any(|candidate| candidate == *path))
                .count();
            if group_selected == group.files.len() {
                return Err("At least one copy in every duplicate group must be preserved".into());
            }
            if group_selected > 0 {
                let surviving_copy = group
                    .files
                    .iter()
                    .filter(|path| !selected.iter().any(|candidate| candidate == *path))
                    .any(|path| std::path::Path::new(path).is_file());
                if !surviving_copy {
                    return Err(
                        "A duplicate group only has selected or missing copies; nothing would be preserved"
                            .into(),
                    );
                }
                total = total.saturating_add(group_selected as u64 * group.size);
            }
        }
        for path in &selected {
            TrashSource::Duplicate.validate(path)?;
        }
        self.stage(
            duplicate_trash_plan(&selected, total),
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
        let token = AUTHORIZATION_MANAGER.issue_token(&plan.scope, &plan);
        Ok(StagedOperation { plan, token, kind })
    }

    pub fn execute(
        &self,
        staged: StagedOperation,
        extra_opt_in: bool,
    ) -> Result<OperationReport, String> {
        require_normal_user()?;
        AUTHORIZATION_MANAGER
            .validate_and_consume(
                &staged.plan.scope,
                &staged.token,
                &staged.plan,
                extra_opt_in,
            )
            .map_err(|error| error.to_string())?;

        let operation_id = uuid::Uuid::new_v4().to_string();
        let clean_already_logs_summary = matches!(
            &staged.kind,
            OperationKind::Cleanup(_)
                | OperationKind::Developer(_)
                | OperationKind::BrowserCaches { .. }
                | OperationKind::Snapshots { .. }
        );
        let mut report = OperationReport {
            scope: staged.plan.scope.clone(),
            title: staged.plan.title.clone(),
            ..OperationReport::default()
        };

        let execution: Result<(), String> = (|| {
            match staged.kind {
                OperationKind::Cleanup(items) => {
                    let result =
                        self.cleaner
                            .execute(&items, true, extra_opt_in, |_, _, _, _| {})?;
                    report = report_from_clean_result(staged.plan.title, result);
                    report.scope = "clean".into();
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
                    let reclaimed = DeveloperStorageCenter::clean_section(&section, &self.cleaner)?;
                    report.processed_bytes = reclaimed;
                    report.reclaimed_bytes = reclaimed;
                }
                OperationKind::Trash {
                    source,
                    paths,
                    duplicate_groups,
                } => {
                    if source == TrashSource::Duplicate {
                        for path in &paths {
                            if !duplicate_groups.iter().any(|group| {
                                group
                                    .files
                                    .iter()
                                    .any(|file| file == &path.to_string_lossy())
                            }) {
                                return Err(format!(
                                    "Duplicate selection changed before execution: {}",
                                    path.display()
                                ));
                            }
                        }
                        for group in &duplicate_groups {
                            let touches_selection = group.files.iter().any(|file| {
                                paths
                                    .iter()
                                    .any(|path| path.to_string_lossy() == file.as_str())
                            });
                            if touches_selection
                                && !group
                                    .files
                                    .iter()
                                    .filter(|file| {
                                        !paths
                                            .iter()
                                            .any(|path| path.to_string_lossy() == file.as_str())
                                    })
                                    .any(|file| std::path::Path::new(file).is_file())
                            {
                                return Err(
                                    "Duplicate cleanup cancelled because no surviving copy remains"
                                        .into(),
                                );
                            }
                        }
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
                    let result =
                        self.cleaner
                            .execute(&verified_items, true, false, |_, _, _, _| {})?;
                    report = report_from_clean_result(staged.plan.title, result);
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
