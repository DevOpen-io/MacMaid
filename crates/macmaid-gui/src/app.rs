mod actions;
mod messages;
mod scans;
mod shortcuts;
mod treemap;
mod workers;

use self::messages::{
    TreemapUpdate, WorkerMessage, MAX_WORKER_MESSAGES_PER_FRAME, TREEMAP_MEASUREMENT_BATCH_ROWS,
    TREEMAP_MEASUREMENT_FLUSH_INTERVAL, WORKER_QUEUE_CAPACITY,
};
use crate::app_icons::read_bundle_icon;
use crate::branding::BrandedLogo;
use crate::icons::{icon, Icon};
use crate::modals::review_modal::{render_review_modal, ModalAction, ReviewModalState};
use crate::scan_progress::{
    duplicate_processed, duplicate_stage, purge_stage, ProgressThrottle, ScanProgress,
    ScanProgressRegistry, ScanScope, PROGRESS_MIN_INTERVAL,
};
use crate::theme::{metrics, text, ThemeMode};
use crate::treemap_cache::{
    listing_from_directory, TreemapListing, TreemapSessionCache, TreemapStoreOutcome,
};
use crate::views::app_uninstaller::{
    render_app_uninstaller_view, AppUninstallerAction, AppUninstallerViewState,
};
use crate::views::browser::{
    render_browser_privacy_view, BrowserPrivacyAction, BrowserPrivacyViewState,
};
use crate::views::developer::{
    render_developer_storage_view, DeveloperStorageAction, DeveloperStorageViewState,
};
use crate::views::doctor::{render_doctor_view, DoctorAction, DoctorViewState};
use crate::views::downloads::{
    render_smart_downloads_view, SmartDownloadsAction, SmartDownloadsViewState,
};
use crate::views::duplicates::{render_duplicates_view, DuplicateAction, DuplicateFinderViewState};
use crate::views::history::{render_history_view, HistoryAction, HistoryViewState};
use crate::views::large_files::{render_large_files_view, LargeFilesAction, LargeFilesViewState};
use crate::views::memory::{render_memory_view, MemoryAction, MemoryViewState};
use crate::views::project_purge::{
    render_project_purge_view, ProjectPurgeAction, ProjectPurgeViewState,
};
use crate::views::settings::{render_settings_view, SettingsAction, SettingsViewState};
use crate::views::sidebar::{
    render_sidebar_with_status, NavTab, SidebarDiskSummary, SIDEBAR_WIDTH,
};
use crate::views::smart_clean::{render_smart_clean_view, SmartCleanAction, SmartCleanViewState};
use crate::views::treemap::{
    render_treemap_view, TreemapAction, TreemapListingPolicy, TreemapScanDecision, TreemapViewState,
};
use crate::views::widgets::status_banner;
use eframe::egui::{self, RichText, Stroke};
use macmaid_core::analyzer::{EntryMeasurement, IncrementalAnalyzer};
use macmaid_core::apps::ApplicationManager;
use macmaid_core::browser_storage::BrowserStorageInspector;
use macmaid_core::cancellation::CancellationToken;
use macmaid_core::config::{AppSettings, Config};
use macmaid_core::container_runtimes::{ContainerRuntime, ContainerRuntimeInventory};
use macmaid_core::developer::{DeveloperSection, DeveloperStorageCenter};
use macmaid_core::doctor::Doctor;
use macmaid_core::duplicates::DuplicateFinder;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::large_files::LargeOldFileScanner;
use macmaid_core::memory::MemoryService;
use macmaid_core::models::RiskLevel;
use macmaid_core::operations::{OperationReport, OperationService, StagedOperation};
use macmaid_core::purge::ProjectPurgeManager;
use macmaid_core::recovery::RestorableItem;
use macmaid_core::reporting::OperationRecord;
use macmaid_core::scanner::Scanner;
use macmaid_core::smart_downloads::SmartDownloadsScanner;
use macmaid_core::snapshots::SnapshotManager;
use macmaid_core::system::{human_bytes, run_command, statvfs_disk_info};
use macmaid_core::update::check_update_status;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

type HistoryResult = Result<(Vec<OperationRecord>, Vec<RestorableItem>), String>;
/// Cleanable developer sections plus the read-only container runtime inventory.
type DeveloperScan = (Vec<DeveloperSection>, Vec<ContainerRuntime>);

/// The one Storage Treemap worker that may be running, and the token that stops it when the user
/// navigates before it finishes.
struct TreemapJob {
    generation: u64,
    path: PathBuf,
    cancellation: CancellationToken,
}

pub struct MacMaidGuiApp {
    pub theme_mode: ThemeMode,
    pub current_tab: NavTab,
    pub language: Language,

    pub smart_clean_state: SmartCleanViewState,
    pub app_uninstaller_state: AppUninstallerViewState,
    pub project_purge_state: ProjectPurgeViewState,
    pub developer_state: DeveloperStorageViewState,
    pub memory_state: MemoryViewState,
    /// When the active Memory tab last asked the sampler for a snapshot.
    memory_last_sample: Option<Instant>,
    pub treemap_state: TreemapViewState,
    pub duplicates_state: DuplicateFinderViewState,
    pub large_files_state: LargeFilesViewState,
    pub downloads_state: SmartDownloadsViewState,
    pub doctor_state: DoctorViewState,
    pub browser_state: BrowserPrivacyViewState,
    pub history_state: HistoryViewState,
    pub settings_state: SettingsViewState,

    pub review_modal: ReviewModalState,
    pub global_status: Option<(String, bool)>,
    /// Live progress of the scan each tab is running. Updates carry the generation of the scan
    /// that produced them, so a superseded scan can neither repaint nor clear the indicator.
    scan_progress: ScanProgressRegistry,
    /// Directory listings the Storage Treemap already walked; see `treemap_cache`. RAM only, and
    /// dropped by every completed operation.
    treemap_cache: TreemapSessionCache,
    /// The single worker measuring the directory on screen.
    treemap_job: Option<TreemapJob>,
    /// The latest directory a navigation asked for while that worker was still exiting.
    treemap_pending: Option<PathBuf>,
    active_operation_scope: Option<String>,
    /// A close request that arrived while a destructive operation was running. It is honoured
    /// only after the operation worker has finalized its report and audit records.
    pending_close_after_operation: bool,
    sidebar_disk: Option<SidebarDiskSummary>,
    disk_stats_loaded: bool,
    app_components_generation: u64,
    logo: BrandedLogo,

    config: Config,
    memory_service: Arc<MemoryService>,
    worker_tx: SyncSender<WorkerMessage>,
    worker_rx: Receiver<WorkerMessage>,
    auto_started: HashSet<NavTab>,
}

impl Default for MacMaidGuiApp {
    fn default() -> Self {
        Self::new()
    }
}

impl MacMaidGuiApp {
    pub fn new() -> Self {
        let config = Config::default();
        let settings = config.load_settings();
        let language = Language::from_code(&settings.language);
        let theme_mode = if settings.theme == "light" {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        let (worker_tx, worker_rx) = sync_channel(WORKER_QUEUE_CAPACITY);

        Self {
            theme_mode,
            current_tab: NavTab::SmartClean,
            language,
            smart_clean_state: SmartCleanViewState::default(),
            app_uninstaller_state: AppUninstallerViewState::default(),
            project_purge_state: ProjectPurgeViewState::default(),
            developer_state: DeveloperStorageViewState::default(),
            memory_state: MemoryViewState::default(),
            memory_last_sample: None,
            treemap_state: TreemapViewState::default(),
            duplicates_state: DuplicateFinderViewState::default(),
            large_files_state: LargeFilesViewState::default(),
            downloads_state: SmartDownloadsViewState::default(),
            doctor_state: DoctorViewState::default(),
            browser_state: BrowserPrivacyViewState::default(),
            history_state: HistoryViewState::default(),
            settings_state: SettingsViewState::default(),
            review_modal: ReviewModalState::default(),
            global_status: None,
            scan_progress: ScanProgressRegistry::default(),
            treemap_cache: TreemapSessionCache::default(),
            treemap_job: None,
            treemap_pending: None,
            active_operation_scope: None,
            pending_close_after_operation: false,
            sidebar_disk: None,
            disk_stats_loaded: false,
            app_components_generation: 0,
            logo: BrandedLogo::default(),
            config,
            memory_service: Arc::new(MemoryService::default()),
            worker_tx,
            worker_rx,
            auto_started: HashSet::new(),
        }
    }

    fn t(&self, key: &'static str) -> &'static str {
        translate(key, self.language)
    }

    fn persist_preferences(&mut self) {
        let settings = AppSettings {
            language: self.language.code().to_string(),
            theme: match self.theme_mode {
                ThemeMode::Dark => "dark".into(),
                ThemeMode::Light => "light".into(),
            },
        };
        if let Err(error) = self.config.save_settings(&settings) {
            self.global_status = Some((
                format!("{}: {error}", self.t("Could not save settings.")),
                true,
            ));
        }
    }

    fn spawn<F>(&self, ctx: &egui::Context, task: F)
    where
        F: FnOnce(SyncSender<WorkerMessage>) + Send + 'static,
    {
        let tx = self.worker_tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            task(tx);
            ctx.request_repaint();
        });
    }

    fn set_error(&mut self, message: impl Into<String>) {
        self.global_status = Some((format!("{}: {}", self.t("Error"), message.into()), true));
    }

    /// A new scan replaces the items an open review was built from, so the review of that scope
    /// is closed and every token already issued for the scope becomes stale.
    fn invalidate_reviews_for(&mut self, scope: &str) {
        macmaid_core::review::AUTHORIZATION_MANAGER.bump_generation(scope);
        if !self.review_modal.is_executing
            && self
                .review_modal
                .staged
                .as_ref()
                .is_some_and(|staged| staged.scope() == scope)
        {
            self.review_modal.staged = None;
            self.review_modal.staged_at = None;
            self.review_modal.allow_extra_opt_in = false;
        }
    }

    /// After an operation the selection of its scope names items that were just moved or
    /// deleted, so it is cleared whichever tab is visible.
    fn clear_selection_for_scope(&mut self, scope: &str) {
        match scope {
            "clean" => self.smart_clean_state.selected_ids.clear(),
            "duplicates" => self.duplicates_state.selected_paths.clear(),
            "large-files" => self.large_files_state.selected_paths.clear(),
            "downloads" => self.downloads_state.selected_paths.clear(),
            "purge" => self.project_purge_state.selected_paths.clear(),
            "browser" => self.browser_state.selected_cache_paths.clear(),
            _ => {}
        }
    }

    /// Staging from a list that is being rescanned would review items of the previous scan.
    fn refuse_while_scanning(&mut self, scanning: bool) -> bool {
        if scanning {
            self.set_error(self.t("Wait for the scan to finish before reviewing."));
        }
        scanning
    }

    fn open_review(&mut self, staged: Result<StagedOperation, String>, allow_extra_default: bool) {
        match staged {
            Ok(operation) => {
                self.review_modal.staged = Some(operation);
                self.review_modal.allow_extra_opt_in = allow_extra_default;
                self.review_modal.is_executing = false;
                self.review_modal.staged_at = Some(std::time::Instant::now());
            }
            Err(error) => self.set_error(error),
        }
    }
}

/// How many skip or failure reasons the status banner lists before pointing to History.
const MAX_STATUS_DETAILS: usize = 4;

/// The headline of a finished operation. A run that changed nothing because every item was
/// skipped or failed must not be announced as completed.
fn operation_headline(report: &OperationReport) -> &'static str {
    let changed = report.processed_bytes > 0
        || report.trashed_bytes > 0
        || report.reclaimed_bytes > 0
        || !report.removed_entries.is_empty()
        || report.scope == "memory"
        || report.scope == "snapshots"
        || report.scope == "restore";
    if report.failed == 0 && report.skipped == 0 {
        "Operation completed."
    } else if changed {
        "Operation finished with problems."
    } else {
        "Nothing was changed."
    }
}

impl MacMaidGuiApp {
    /// Whether a destructive operation worker is still running.
    ///
    /// A modal can also be executing through an older staged operation, so both flags are read.
    fn operation_in_progress(&self) -> bool {
        self.review_modal.is_executing || self.active_operation_scope.is_some()
    }

    /// Defer a window close or Command-Q while an operation is mutating the disk.
    ///
    /// eframe turns the native close request into a viewport event. Cancelling it keeps the process
    /// alive until `OperationFinished` has written the audit summary; the worker itself is never
    /// interrupted. This does not protect against SIGKILL, power loss or a crash.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        if self.operation_in_progress() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_close_after_operation = true;
            self.global_status = Some((
                self.t("An operation is running. MacMaid will close when it finishes.")
                    .to_string(),
                false,
            ));
        }
    }
}

impl eframe::App for MacMaidGuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_close_request(ctx);
        self.poll_workers(ctx);
        // Progress is a latest-value slot, not a message queue: the visible tab takes whatever
        // its worker published most recently on this tick. A worker therefore never wakes or
        // queues behind the render thread, and a burst of reports collapses to the newest state.
        self.scan_progress.take_visible(self.current_tab);
        self.tick_memory_sampling(ctx);
        self.theme_mode.apply(ctx);
        self.handle_shortcuts(ctx);
        self.logo.ensure_loaded(ctx);

        let previous_language = self.language;
        let previous_theme = self.theme_mode;
        let logo = self.logo.texture();

        // The shared Pure shell: one top bar, a flat monochrome sidebar and the content column.
        egui::TopBottomPanel::top("macmaid_topbar")
            .exact_height(metrics::HEADER_HEIGHT)
            .frame(
                egui::Frame::NONE
                    .fill(self.theme_mode.bg())
                    .inner_margin(egui::Margin::symmetric(metrics::CONTENT_PADDING_X as i8, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        icon(ui, Icon::Shield, self.theme_mode.text_secondary(), 13.0);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(self.t("Local Processing"))
                                .size(text::META)
                                .color(self.theme_mode.text_secondary()),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new("MacMaid")
                                    .size(text::META)
                                    .color(self.theme_mode.text_secondary()),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("/")
                                    .size(text::META)
                                    .color(self.theme_mode.text_secondary()),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(self.current_tab.title(self.language))
                                    .size(text::META)
                                    .strong()
                                    .color(self.theme_mode.text_primary()),
                            );
                        });
                    });
                });
                let line_y = ui.max_rect().bottom() - 0.5;
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    line_y,
                    Stroke::new(1.0_f32, self.theme_mode.separator_color()),
                );
            });

        egui::SidePanel::left("macmaid_sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_WIDTH)
            .frame(
                egui::Frame::NONE
                    .fill(self.theme_mode.sidebar_bg())
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                render_sidebar_with_status(
                    ui,
                    &mut self.current_tab,
                    self.language,
                    &mut self.theme_mode,
                    logo,
                    self.sidebar_disk.as_ref(),
                );
            });

        // Sidebar and shortcuts may have just brought the user back to the canvas. An operation or
        // restore completed while it was off screen, so the directory it shows is walked again
        // before the frame paints rather than leaving pre-operation data or an empty canvas there.
        self.resume_treemap_refresh(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(self.theme_mode.bg()).inner_margin(
                egui::Margin::symmetric(
                    metrics::CONTENT_PADDING_X as i8,
                    metrics::CONTENT_PADDING_Y as i8,
                ),
            ))
            .show(ctx, |ui| {
                if let Some((message, is_error)) = self.global_status.clone() {
                    if status_banner(ui, &self.theme_mode, &message, is_error, self.t("Dismiss")) {
                        self.global_status = None;
                    }
                    ui.add_space(8.0);
                }

                match self.current_tab {
                    NavTab::SmartClean => {
                        let action = render_smart_clean_view(
                            ui,
                            &self.theme_mode,
                            &mut self.smart_clean_state,
                            self.scan_progress.active(ScanScope::SmartClean),
                            self.language,
                        );
                        self.handle_smart_clean_action(action, ctx);
                    }
                    NavTab::AppUninstaller => {
                        let action = render_app_uninstaller_view(
                            ui,
                            &self.theme_mode,
                            &mut self.app_uninstaller_state,
                            self.scan_progress.active(ScanScope::AppUninstaller),
                            self.language,
                        );
                        self.handle_app_uninstaller_action(action, ctx);
                    }
                    NavTab::ProjectPurge => {
                        let action = render_project_purge_view(
                            ui,
                            &self.theme_mode,
                            &mut self.project_purge_state,
                            self.scan_progress.active(ScanScope::ProjectPurge),
                            self.language,
                        );
                        self.handle_project_purge_action(action, ctx);
                    }
                    NavTab::DeveloperStorage => {
                        let action = render_developer_storage_view(
                            ui,
                            &self.theme_mode,
                            &mut self.developer_state,
                            self.scan_progress.active(ScanScope::DeveloperStorage),
                            self.language,
                        );
                        self.handle_developer_action(action, ctx);
                    }
                    NavTab::MemoryManagement => {
                        let action = render_memory_view(
                            ui,
                            &self.theme_mode,
                            &mut self.memory_state,
                            self.language,
                        );
                        self.handle_memory_action(action, ctx);
                    }
                    NavTab::StorageTreemap => {
                        let action = render_treemap_view(
                            ui,
                            &self.theme_mode,
                            &mut self.treemap_state,
                            self.scan_progress.active(ScanScope::Treemap),
                            self.language,
                        );
                        self.handle_treemap_action(action, ctx);
                    }
                    NavTab::DuplicateFinder => {
                        let action = render_duplicates_view(
                            ui,
                            &self.theme_mode,
                            &mut self.duplicates_state,
                            self.scan_progress.active(ScanScope::Duplicates),
                            self.language,
                        );
                        self.handle_duplicates_action(action, ctx);
                    }
                    NavTab::LargeFiles => {
                        let action = render_large_files_view(
                            ui,
                            &self.theme_mode,
                            &mut self.large_files_state,
                            self.scan_progress.active(ScanScope::LargeFiles),
                            self.language,
                        );
                        self.handle_large_files_action(action, ctx);
                    }
                    NavTab::SmartDownloads => {
                        let action = render_smart_downloads_view(
                            ui,
                            &self.theme_mode,
                            &mut self.downloads_state,
                            self.scan_progress.active(ScanScope::Downloads),
                            self.language,
                        );
                        self.handle_downloads_action(action, ctx);
                    }
                    NavTab::HealthDoctor => {
                        let action = render_doctor_view(
                            ui,
                            &self.theme_mode,
                            &mut self.doctor_state,
                            self.language,
                        );
                        self.handle_doctor_action(action, ctx);
                    }
                    NavTab::BrowserPrivacy => {
                        let action = render_browser_privacy_view(
                            ui,
                            &self.theme_mode,
                            &mut self.browser_state,
                            self.scan_progress.active(ScanScope::BrowserPrivacy),
                            self.language,
                        );
                        self.handle_browser_action(action, ctx);
                    }
                    NavTab::History => {
                        let action = render_history_view(
                            ui,
                            &self.theme_mode,
                            &mut self.history_state,
                            self.language,
                        );
                        self.handle_history_action(action, ctx);
                    }
                    NavTab::Settings => {
                        let action = render_settings_view(
                            ui,
                            &mut self.theme_mode,
                            &mut self.language,
                            &mut self.settings_state,
                        );
                        self.handle_settings_action(action, ctx);
                    }
                }
            });

        if self.language != previous_language || self.theme_mode != previous_theme {
            self.persist_preferences();
        }

        let modal_action =
            render_review_modal(ctx, &self.theme_mode, &mut self.review_modal, self.language);
        self.handle_modal_action(modal_action, ctx);

        self.maybe_start_initial_scan(ctx);

        if self
            .scan_progress
            .active_for_tab(self.current_tab)
            .is_some()
        {
            // The indeterminate bar is positioned from frame time, so the visible strip needs a
            // steady repaint; every other busy state is fine with a slow tick.
            ctx.request_repaint_after(Duration::from_millis(40));
        } else if self.review_modal.staged.is_some()
            || self.review_modal.is_executing
            || self.smart_clean_state.is_scanning
            || self.app_uninstaller_state.is_loading
            || self.app_uninstaller_state.is_loading_components
            || self.project_purge_state.is_scanning
            || self.developer_state.is_scanning
            || self.memory_state.is_refreshing
            || self.treemap_state.is_scanning
            || self.duplicates_state.is_scanning
            || self.large_files_state.is_scanning
            || self.downloads_state.is_scanning
            || self.doctor_state.is_running
            || self.browser_state.is_scanning
            || self.history_state.is_loading
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }
}

#[cfg(test)]
mod tests;
