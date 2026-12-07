use crate::app_icons::{read_bundle_icon, BundleIconPixels};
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
use macmaid_core::apps::{AppComponent, ApplicationManager, InstalledApplication};
use macmaid_core::browser_storage::{BrowserProfileReport, BrowserStorageInspector};
use macmaid_core::cancellation::CancellationToken;
use macmaid_core::config::{AppSettings, Config};
use macmaid_core::container_runtimes::{ContainerRuntime, ContainerRuntimeInventory};
use macmaid_core::developer::{DeveloperSection, DeveloperStorageCenter};

/// Cleanable developer sections plus the read-only container runtime inventory.
type DeveloperScan = (Vec<DeveloperSection>, Vec<ContainerRuntime>);
use macmaid_core::doctor::{DiagnosticCheck, Doctor};
use macmaid_core::duplicates::DuplicateFinder;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::large_files::LargeOldFileScanner;
use macmaid_core::memory::{MemoryService, ProcessInfo};
use macmaid_core::models::{RiskLevel, ScanResult};
use macmaid_core::operations::{OperationReport, OperationService, StagedOperation};
use macmaid_core::purge::{ProjectArtifact, ProjectPurgeManager};
use macmaid_core::recovery::RestorableItem;
use macmaid_core::reporting::OperationRecord;
use macmaid_core::scanner::Scanner;
use macmaid_core::smart_downloads::{SmartDownloadsReport, SmartDownloadsScanner};
use macmaid_core::snapshots::{SnapshotInfo, SnapshotManager};
use macmaid_core::system::{human_bytes, run_command, statvfs_disk_info, DiskStats};
use macmaid_core::update::{check_update_status, UpdateStatus};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

type HistoryResult = Result<(Vec<OperationRecord>, Vec<RestorableItem>), String>;

/// Bounded queue between workers and the render thread.
///
/// A worker blocks briefly when the UI is behind instead of growing an unbounded backlog. The
/// render loop drains at most [`MAX_WORKER_MESSAGES_PER_FRAME`] messages per tick, so a burst that
/// arrives between frames can never turn one frame into unbounded work.
const WORKER_QUEUE_CAPACITY: usize = 256;
const MAX_WORKER_MESSAGES_PER_FRAME: usize = 64;

/// Measurement rows one Storage Treemap publication may carry before it is sent.
const TREEMAP_MEASUREMENT_BATCH_ROWS: usize = 32;
/// The longest a single measured row waits for the next publication.
const TREEMAP_MEASUREMENT_FLUSH_INTERVAL: Duration = Duration::from_millis(100);

enum WorkerMessage {
    CleanScanned(u64, Result<ScanResult, String>),
    AppsScanned(u64, Result<Vec<InstalledApplication>, String>),
    AppIconsLoaded(u64, Vec<(String, Option<BundleIconPixels>)>),
    AppComponentsLoaded(u64, String, Vec<AppComponent>),
    DiskStatsLoaded(Option<DiskStats>),
    PurgeScanned(u64, Result<Vec<ProjectArtifact>, String>),
    DeveloperScanned(u64, Result<DeveloperScan, String>),
    MemorySampled(Result<Vec<ProcessInfo>, String>),
    MemoryIconLoaded {
        bundle_path: String,
        pixels: Option<BundleIconPixels>,
    },
    MemoryIconsLoaded(Vec<(String, Option<BundleIconPixels>)>),
    TreemapUpdated {
        generation: u64,
        /// The exact path this walk started in, so its result can never be painted under another
        /// breadcrumb.
        path: PathBuf,
        /// The cache epoch the walk started in. A walk from an older epoch predates a completed
        /// operation and is not retained.
        epoch: u64,
        update: TreemapUpdate,
    },
    DuplicatesScanned(
        u64,
        Result<Vec<macmaid_core::duplicates::DuplicateGroup>, String>,
    ),
    LargeFilesScanned(
        u64,
        Result<Vec<macmaid_core::large_files::LargeOldFile>, String>,
    ),
    DownloadsScanned(u64, Result<SmartDownloadsReport, String>),
    BrowserScanned(u64, Result<Vec<BrowserProfileReport>, String>),
    DoctorScanned(Result<(Vec<DiagnosticCheck>, Vec<SnapshotInfo>), String>),
    UpdateChecked(Result<UpdateStatus, String>),
    HistoryLoaded(HistoryResult),
    OperationFinished(Result<OperationReport, String>),
}

/// What one Storage Treemap worker reports, in the order it happens.
enum TreemapUpdate {
    /// The anchored immediate listing, published before any descendant is measured.
    Listed(TreemapListing),
    /// Rows whose size changed since the previous publication, matched by exact path.
    Measured(Vec<EntryMeasurement>),
    /// The finished measurement, or the error that stopped the walk.
    Finished(Result<TreemapListing, String>),
}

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

    fn start_clean_scan(&mut self, ctx: &egui::Context) {
        if self.smart_clean_state.is_scanning {
            return;
        }
        self.smart_clean_state.is_scanning = true;
        self.invalidate_reviews_for("clean");
        let scan = self.scan_progress.begin(ScanScope::SmartClean);
        let generation = scan.generation();
        let profile = self.smart_clean_state.profile;
        let include_trash = self.smart_clean_state.include_trash;
        let include_system_temp = self.smart_clean_state.include_system_temp;
        self.spawn(ctx, move |tx| {
            let scanner = Scanner::default();
            let result = std::panic::catch_unwind(move || {
                scanner.scan(
                    profile,
                    include_trash,
                    include_system_temp,
                    None,
                    |_, stage, detail| {
                        // The cleanup scanner reports stage boundaries only, so every callback is
                        // a new phase and replaces the previous strip text.
                        scan.report(ScanProgress::new(stage, Some(detail), None));
                    },
                )
            })
            .map_err(|_| "cleanup scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::CleanScanned(generation, result));
        });
    }

    fn start_app_scan(&mut self, ctx: &egui::Context) {
        if self.app_uninstaller_state.is_loading {
            return;
        }
        // Each scan gets its own generation: inventory, icons, progress and errors of a scan that a
        // newer one superseded are dropped instead of overwriting the newer state.
        let generation = self
            .scan_progress
            .begin(ScanScope::AppUninstaller)
            .generation();
        self.app_uninstaller_state.begin_app_scan(generation);
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(|| ApplicationManager::scan_applications(None))
                .map_err(|_| "application scanner panicked".to_string());
            let bundle_paths: Vec<String> = result
                .as_ref()
                .map(|apps| apps.iter().map(|app| app.path.clone()).collect())
                .unwrap_or_default();
            // The inventory reaches the list first so the rows never wait for icon decoding.
            let _ = tx.send(WorkerMessage::AppsScanned(generation, result));
            if bundle_paths.is_empty() {
                return;
            }
            let icons = bundle_paths
                .into_iter()
                .map(|path| {
                    let pixels = std::panic::catch_unwind(|| read_bundle_icon(&path))
                        .ok()
                        .flatten();
                    (path, pixels)
                })
                .collect();
            let _ = tx.send(WorkerMessage::AppIconsLoaded(generation, icons));
        });
    }

    fn start_purge_scan(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if self.project_purge_state.is_scanning {
            return;
        }
        self.project_purge_state.is_scanning = true;
        let scan = self.scan_progress.begin(ScanScope::ProjectPurge);
        let generation = scan.generation();
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(move || {
                ProjectPurgeManager::scan_projects(&paths, None, |scanned, path, phase| {
                    // Measuring a large artifact and returning to the walk are both starts that a
                    // sampled report would miss, so every purge callback replaces the strip.
                    scan.report(ScanProgress::new(
                        purge_stage(phase),
                        Some(path),
                        Some(scanned as u64),
                    ));
                })
            })
            .map_err(|_| "project purge scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::PurgeScanned(generation, result));
        });
    }

    fn start_developer_scan(&mut self, ctx: &egui::Context) {
        if self.developer_state.is_scanning {
            return;
        }
        self.developer_state.is_scanning = true;
        let generation = self
            .scan_progress
            .begin(ScanScope::DeveloperStorage)
            .generation();
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(|| {
                let sections = DeveloperStorageCenter::scan_storage(None);
                // The runtime inventory is information only; a failure there must not hide the
                // cleanable caches, so it degrades to an empty list.
                let runtimes = ContainerRuntimeInventory::scan(None).unwrap_or_default();
                (sections, runtimes)
            })
            .map_err(|_| "developer scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::DeveloperScanned(generation, result));
        });
    }

    /// The ten-minute detector needs a sample every five seconds while the tab is visible. The
    /// timer is driven by the tab, so no process table is sampled in the background.
    fn tick_memory_sampling(&mut self, ctx: &egui::Context) {
        if self.current_tab != NavTab::MemoryManagement {
            return;
        }
        let due = self.memory_last_sample.is_none_or(|last| {
            last.elapsed() >= Duration::from_secs(macmaid_core::memory::SAMPLE_INTERVAL_SECONDS)
        });
        if due && !self.memory_state.is_refreshing {
            self.memory_last_sample = Some(Instant::now());
            self.start_memory_refresh(ctx);
        }
        ctx.request_repaint_after(Duration::from_secs(
            macmaid_core::memory::SAMPLE_INTERVAL_SECONDS,
        ));
    }

    fn start_memory_refresh(&mut self, ctx: &egui::Context) {
        self.memory_state.is_refreshing = true;
        let memory = Arc::clone(&self.memory_service);
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(|| memory.snapshot())
                .map_err(|_| "memory sampler panicked".to_string());
            let _ = tx.send(WorkerMessage::MemorySampled(result));
        });
    }

    fn start_treemap_scan(&mut self, path: PathBuf, ctx: &egui::Context) {
        if self.treemap_job.is_some() {
            return;
        }
        self.treemap_pending = None;
        self.treemap_state.is_scanning = true;
        let scan = self.scan_progress.begin(ScanScope::Treemap);
        let generation = scan.generation();
        // The walk records the epoch it starts in. If an operation completes while it runs, the
        // cache is invalidated and every message this walk sends is refused.
        let epoch = self.treemap_cache.epoch();
        let cancellation = CancellationToken::new();
        self.treemap_job = Some(TreemapJob {
            generation,
            path: path.clone(),
            cancellation: cancellation.clone(),
        });
        let scanned_path = path.clone();
        self.spawn(ctx, move |tx| {
            let mut throttle = ProgressThrottle::new(PROGRESS_MIN_INTERVAL);
            // Phase one reads metadata only: the listing is published before a single descendant
            // is opened, so the canvas can be used while the sizes are still being computed.
            let listing = match IncrementalAnalyzer::list_immediate(&path, Some(&cancellation)) {
                Ok(listing) => listing,
                Err(error) => {
                    let _ = tx.send(WorkerMessage::TreemapUpdated {
                        generation,
                        path: scanned_path,
                        epoch,
                        update: TreemapUpdate::Finished(Err(error)),
                    });
                    return;
                }
            };
            let _ = tx.send(WorkerMessage::TreemapUpdated {
                generation,
                path: scanned_path.clone(),
                epoch,
                update: TreemapUpdate::Listed(listing_from_directory(listing.clone())),
            });

            // Phase two measures one recursive total per immediate child without building a
            // subtree. A changed row is coalesced with its neighbours so a directory with many
            // folders publishes batches, never one message per row, and a slow row still reaches
            // the canvas after a bounded wait.
            let measured = {
                let mut pending: Vec<EntryMeasurement> = Vec::new();
                let mut last_flush = Instant::now();
                let result = IncrementalAnalyzer::measure_sizes(
                    &listing,
                    Some(&cancellation),
                    |done, current| {
                        let current = current.to_string_lossy();
                        if let Some(update) = throttle.accept(
                            ScanScope::Treemap.initial_stage(),
                            Some(&current),
                            Some(done as u64),
                        ) {
                            scan.report(update);
                        }
                    },
                    |updates| {
                        pending.extend_from_slice(updates);
                        if pending.len() >= TREEMAP_MEASUREMENT_BATCH_ROWS
                            || last_flush.elapsed() >= TREEMAP_MEASUREMENT_FLUSH_INTERVAL
                        {
                            let batch = std::mem::take(&mut pending);
                            last_flush = Instant::now();
                            let _ = tx.send(WorkerMessage::TreemapUpdated {
                                generation,
                                path: scanned_path.clone(),
                                epoch,
                                update: TreemapUpdate::Measured(batch),
                            });
                        }
                    },
                );
                if !pending.is_empty() {
                    let _ = tx.send(WorkerMessage::TreemapUpdated {
                        generation,
                        path: scanned_path.clone(),
                        epoch,
                        update: TreemapUpdate::Measured(pending),
                    });
                }
                result
            };
            let _ = tx.send(WorkerMessage::TreemapUpdated {
                generation,
                path: scanned_path,
                epoch,
                update: TreemapUpdate::Finished(measured.map(listing_from_directory)),
            });
        });
    }

    /// Show a directory on the treemap canvas and walk it when the canvas has no listing for it.
    ///
    /// `ReuseSession` is ordinary navigation: a directory this session already measured is painted
    /// from the cache and nothing is scanned, which is what makes coming back through the
    /// breadcrumbs instant — including a directory that really is empty. `RefreshFromDisk` is an
    /// explicit request and never reads the cache, so Scan Current, Scan Home, Cmd+R and the
    /// refresh after an operation always walk the disk again.
    ///
    /// Navigation never waits for a measurement: a cache hit paints at once, and a directory that
    /// has to be walked becomes the single latest destination. The running worker is cancelled so
    /// it stops reading a directory the user left, and the replacement starts only when that worker
    /// has exited. No second worker is ever started beside it.
    fn show_treemap_directory(
        &mut self,
        path: PathBuf,
        policy: TreemapListingPolicy,
        ctx: &egui::Context,
    ) {
        // An invalidation that happened while a worker was still running must survive this
        // navigation: if that worker's result is refused, the canvas still needs its replacement.
        let entry_refresh = self.treemap_state.pending_refresh;
        let decision =
            self.treemap_state
                .open_directory(&mut self.treemap_cache, path.clone(), policy);
        if self.treemap_job.is_some() {
            if decision == TreemapScanDecision::Reused {
                // The cached listing is what the user asked to see. The old worker still has to
                // exit, but the canvas is not waiting for it.
                self.treemap_pending = None;
                self.treemap_state.is_scanning = false;
            } else {
                self.treemap_pending = Some(path);
                self.treemap_state.pending_refresh = entry_refresh;
            }
            if let Some(job) = &self.treemap_job {
                job.cancellation.cancel();
            }
            return;
        }
        if decision == TreemapScanDecision::ScanRequired {
            self.start_treemap_scan(path, ctx);
        }
    }

    /// Adopt a finished walk and retain it for the rest of the session.
    ///
    /// The caller has already refused a walk from an older epoch, so a listing the cache still
    /// refuses here is one an invalidation made stale in between. That listing is neither retained
    /// nor painted, and no replacement is started from this path: the invalidation marked the
    /// canvas for a walk and `resume_treemap_refresh` is the only place that takes it.
    fn apply_treemap_listing(&mut self, epoch: u64, path: PathBuf, listing: TreemapListing) {
        let outcome = self
            .treemap_cache
            .store_walk(epoch, path.clone(), listing.clone());
        // A listing too wide to retain is still the walk of the directory on screen; the canvas
        // keeps its own reference for as long as it shows it.
        if outcome != TreemapStoreOutcome::StaleEpoch {
            self.treemap_state.adopt_listing(&path, listing);
        }
    }

    /// Drop both copies of a listing after a completed operation or restore: the session cache and
    /// the listing the canvas is showing, which the cache cannot reach.
    fn invalidate_treemap_listings(&mut self) {
        self.treemap_cache.invalidate();
        self.treemap_state.invalidate();
        // The walk in flight describes storage the completion may have changed. Ask it to stop
        // instead of letting it finish work whose result will be refused, and so an entry refresh
        // is not queued behind a long anchored enumeration.
        if let Some(job) = &self.treemap_job {
            job.cancellation.cancel();
        }
    }

    /// Update cached and visible Treemap listings in place when an operation cleanly removed
    /// exact entries with zero failures or skips; otherwise fail closed with full invalidation.
    ///
    /// Returns `true` when the visible canvas stayed valid without needing a disk re-walk.
    fn update_treemap_after_operation(&mut self, report: &OperationReport) -> bool {
        if self.treemap_job.is_some()
            || !report.succeeded()
            || report.skipped > 0
            || report.removed_entries.is_empty()
        {
            self.invalidate_treemap_listings();
            return false;
        }

        let trash_dir = macmaid_core::safety::dirs_home().map(|home| home.join(".Trash"));
        let mut canvas_deltas = HashMap::new();
        if self.treemap_state.has_scanned
            && !self.treemap_state.is_scanning
            && self.treemap_state.items.complete
            && !self.treemap_state.items.walk_failed
        {
            for record in &report.removed_entries {
                if record.path.parent() == Some(self.treemap_state.current_path.as_path()) {
                    let delta = self
                        .treemap_state
                        .items
                        .iter()
                        .find(|entry| entry.path == record.path)
                        .and_then(|entry| {
                            (entry.state == macmaid_core::analyzer::MeasurementState::Complete)
                                .then_some(entry.bytes)
                        });
                    canvas_deltas.insert(record.path.clone(), delta);
                }
            }
        }

        let resolved = self.treemap_cache.apply_removed_entries(
            &report.removed_entries,
            trash_dir.as_deref(),
            &canvas_deltas,
        );
        self.treemap_state.apply_removed_entries(
            &report.removed_entries,
            trash_dir.as_deref(),
            &resolved,
        )
    }

    /// Walk the Treemap directory again when the canvas is shown after an invalidation.
    ///
    /// The request is only taken while the tab is visible and no walk is running, so a mutation on
    /// another tab never starts a Treemap scan by itself and one entry starts one walk. This is also
    /// the only place a walk that predates an operation is replaced: taking the request is what
    /// spends the retry, so a refused stale result — success or failure — leaves one walk behind
    /// it instead of one per completion.
    fn resume_treemap_refresh(&mut self, ctx: &egui::Context) {
        if self.current_tab != NavTab::StorageTreemap || self.treemap_job.is_some() {
            return;
        }
        let Some(path) = self.treemap_state.take_entry_refresh() else {
            return;
        };
        self.show_treemap_directory(path, TreemapListingPolicy::RefreshFromDisk, ctx);
    }

    fn start_duplicate_scan(&mut self, ctx: &egui::Context) {
        if self.duplicates_state.is_scanning {
            return;
        }
        self.duplicates_state.is_scanning = true;
        self.invalidate_reviews_for("duplicates");
        let scan = self.scan_progress.begin(ScanScope::Duplicates);
        let generation = scan.generation();
        let paths = self.duplicates_state.search_paths.clone();
        let minimum = self.duplicates_state.min_size_bytes;
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(move || {
                DuplicateFinder::find_duplicates(&paths, minimum, None, |processed, path, phase| {
                    // Prefix reads and full hashes each start a potentially slow I/O operation, so
                    // every callback replaces the strip instead of being sampled away.
                    scan.report(ScanProgress::new(
                        duplicate_stage(phase),
                        Some(path),
                        duplicate_processed(phase, processed),
                    ));
                })
            })
            .map_err(|_| "duplicate scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::DuplicatesScanned(generation, result));
        });
    }

    fn start_large_file_scan(&mut self, ctx: &egui::Context) {
        if self.large_files_state.is_scanning {
            return;
        }
        self.large_files_state.is_scanning = true;
        self.invalidate_reviews_for("large-files");
        let scan = self.scan_progress.begin(ScanScope::LargeFiles);
        let generation = scan.generation();
        let paths = self.large_files_state.search_paths.clone();
        let minimum = self.large_files_state.min_size_bytes;
        let older = self.large_files_state.older_than_days;
        self.spawn(ctx, move |tx| {
            let mut throttle = ProgressThrottle::new(PROGRESS_MIN_INTERVAL);
            let result = std::panic::catch_unwind(move || {
                LargeOldFileScanner::scan(&paths, minimum, older, None, |scanned, path| {
                    if let Some(update) = throttle.accept(
                        ScanScope::LargeFiles.initial_stage(),
                        Some(path),
                        Some(scanned as u64),
                    ) {
                        scan.report(update);
                    }
                })
            })
            .map_err(|_| "large file scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::LargeFilesScanned(generation, result));
        });
    }

    fn start_downloads_scan(&mut self, min_age_days: u64, ctx: &egui::Context) {
        if self.downloads_state.is_scanning {
            return;
        }
        self.downloads_state.is_scanning = true;
        self.invalidate_reviews_for("downloads");
        let generation = self.scan_progress.begin(ScanScope::Downloads).generation();
        self.spawn(ctx, move |tx| {
            let result =
                std::panic::catch_unwind(|| SmartDownloadsScanner::scan(min_age_days, None))
                    .map_err(|_| "Downloads scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::DownloadsScanned(generation, result));
        });
    }

    fn start_disk_stats_probe(&self, ctx: &egui::Context) {
        self.spawn(ctx, |tx| {
            let stats = std::panic::catch_unwind(|| statvfs_disk_info(Path::new("/")))
                .ok()
                .flatten();
            let _ = tx.send(WorkerMessage::DiskStatsLoaded(stats));
        });
    }

    fn start_browser_scan(&mut self, ctx: &egui::Context) {
        if self.browser_state.is_scanning {
            return;
        }
        self.browser_state.is_scanning = true;
        self.invalidate_reviews_for("browser");
        let generation = self
            .scan_progress
            .begin(ScanScope::BrowserPrivacy)
            .generation();
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(BrowserStorageInspector::inspect)
                .map_err(|_| "browser storage scanner panicked".to_string());
            let _ = tx.send(WorkerMessage::BrowserScanned(generation, result));
        });
    }

    fn start_doctor(&mut self, ctx: &egui::Context) {
        self.doctor_state.is_running = true;
        self.spawn(ctx, |tx| {
            let result = std::panic::catch_unwind(|| {
                (Doctor::run_diagnostics(), SnapshotManager::list_snapshots())
            })
            .map_err(|_| "diagnostic service panicked".to_string());
            let _ = tx.send(WorkerMessage::DoctorScanned(result));
        });
    }

    fn start_history_load(&mut self, ctx: &egui::Context) {
        self.history_state.is_loading = true;
        self.spawn(ctx, |tx| {
            let result = std::panic::catch_unwind(|| {
                let logger = macmaid_core::reporting::AuditLogger::default();
                let operations = logger.read_history(200);
                let restorable = macmaid_core::recovery::RecoveryCenter::list_restorable(200);
                (operations, restorable)
            })
            .map_err(|_| "history worker panicked".to_string());
            let _ = tx.send(WorkerMessage::HistoryLoaded(result));
        });
    }

    fn start_update_check(&mut self, ctx: &egui::Context) {
        self.settings_state.is_checking_update = true;
        self.spawn(ctx, |tx| {
            let result = std::panic::catch_unwind(check_update_status)
                .map_err(|_| "update checker panicked".to_string());
            let _ = tx.send(WorkerMessage::UpdateChecked(result));
        });
    }

    fn poll_workers(&mut self, ctx: &egui::Context) {
        let mut received = false;
        let mut treemap_rows_changed = false;
        let mut processed = 0usize;
        while processed < MAX_WORKER_MESSAGES_PER_FRAME {
            let message = match self.worker_rx.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            };
            received = true;
            processed += 1;
            match message {
                WorkerMessage::CleanScanned(generation, result) => {
                    if !self.scan_progress.finish(ScanScope::SmartClean, generation) {
                        continue;
                    }
                    self.smart_clean_state.is_scanning = false;
                    match result {
                        Ok(scan) => {
                            self.smart_clean_state.has_scanned = true;
                            if scan.is_complete() {
                                self.smart_clean_state.selected_ids = scan
                                    .items
                                    .iter()
                                    .filter(|item| item.risk == RiskLevel::Safe)
                                    .map(|item| item.id.clone())
                                    .collect();
                                self.smart_clean_state.items = scan.items;
                            } else {
                                self.smart_clean_state.items.clear();
                                self.smart_clean_state.selected_ids.clear();
                                self.set_error(format!(
                                    "{} {}",
                                    self.t("Scan failed."),
                                    scan.issues.join("; ")
                                ));
                            }
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::AppsScanned(generation, result) => {
                    self.scan_progress
                        .finish(ScanScope::AppUninstaller, generation);
                    if let Some(error) = self
                        .app_uninstaller_state
                        .apply_app_inventory(generation, result)
                    {
                        self.set_error(error);
                    }
                }
                WorkerMessage::AppIconsLoaded(generation, icons) => {
                    self.app_uninstaller_state
                        .apply_app_icons(generation, icons);
                }
                WorkerMessage::AppComponentsLoaded(generation, bundle_id, components) => {
                    if generation != self.app_components_generation {
                        continue;
                    }
                    let selected_matches = self
                        .app_uninstaller_state
                        .selected_app_index
                        .and_then(|idx| self.app_uninstaller_state.apps.get(idx))
                        .is_some_and(|app| app.bundle_id == bundle_id);
                    if !selected_matches {
                        continue;
                    }
                    self.app_uninstaller_state.is_loading_components = false;
                    self.app_uninstaller_state.selected_component_paths = components
                        .iter()
                        .filter(|component| !component.risk.contains("userData"))
                        .map(|component| component.path.clone())
                        .collect();
                    self.app_uninstaller_state.app_components = components;
                }
                WorkerMessage::DiskStatsLoaded(stats) => {
                    self.doctor_state.disk_stats = stats.clone();
                    self.sidebar_disk = stats.map(|s| SidebarDiskSummary {
                        used_bytes: s.total_bytes.saturating_sub(s.available_bytes),
                        total_bytes: s.total_bytes,
                        available_bytes: s.available_bytes,
                    });
                }
                WorkerMessage::PurgeScanned(generation, result) => {
                    if !self
                        .scan_progress
                        .finish(ScanScope::ProjectPurge, generation)
                    {
                        continue;
                    }
                    self.project_purge_state.is_scanning = false;
                    match result {
                        Ok(artifacts) => {
                            self.project_purge_state.artifacts = artifacts;
                            self.project_purge_state.selected_paths.clear();
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::DeveloperScanned(generation, result) => {
                    if !self
                        .scan_progress
                        .finish(ScanScope::DeveloperStorage, generation)
                    {
                        continue;
                    }
                    self.developer_state.is_scanning = false;
                    match result {
                        Ok((sections, runtimes)) => {
                            self.developer_state.has_scanned = true;
                            self.developer_state.sections = sections;
                            self.developer_state.runtimes = runtimes;
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::MemorySampled(Ok(processes)) => {
                    self.memory_state.is_refreshing = false;
                    self.memory_state.has_loaded = true;
                    self.memory_state.processes = processes;
                }
                WorkerMessage::MemorySampled(Err(error)) => {
                    self.memory_state.is_refreshing = false;
                    self.set_error(error);
                }
                WorkerMessage::MemoryIconLoaded {
                    bundle_path,
                    pixels,
                } => {
                    self.memory_state.icons.store(&bundle_path, pixels);
                }
                WorkerMessage::MemoryIconsLoaded(icons) => {
                    for (bundle_path, pixels) in icons {
                        self.memory_state.icons.store(&bundle_path, pixels);
                    }
                }
                WorkerMessage::TreemapUpdated {
                    generation,
                    path,
                    epoch,
                    update,
                } => {
                    // An update is current only while the worker that sent it is still the one
                    // measuring the directory on screen, in the cache epoch it started in. A
                    // navigation, an operation or a newer walk makes every later message stale.
                    let current = epoch == self.treemap_cache.epoch()
                        && self.treemap_state.current_path == path
                        && self
                            .scan_progress
                            .active(ScanScope::Treemap)
                            .is_some_and(|active| active.generation == generation);
                    let running = current
                        && self.treemap_job.as_ref().is_some_and(|job| {
                            job.generation == generation
                                && job.path == path
                                && !job.cancellation.is_cancelled()
                        });
                    match update {
                        TreemapUpdate::Listed(listing) => {
                            if running {
                                self.treemap_state.adopt_progress_listing(&path, listing);
                            }
                        }
                        TreemapUpdate::Measured(updates) => {
                            if running && self.treemap_state.apply_measurements(&path, &updates) {
                                treemap_rows_changed = true;
                            }
                        }
                        TreemapUpdate::Finished(result) => {
                            if !self.scan_progress.finish(ScanScope::Treemap, generation) {
                                continue;
                            }
                            let job = self.treemap_job.take();
                            let cancelled = job.as_ref().is_some_and(|job| {
                                job.generation == generation
                                    && job.path == path
                                    && job.cancellation.is_cancelled()
                            });
                            self.treemap_state.is_scanning = false;
                            // A walk that started before a completed operation described storage
                            // that operation changed, and a cancelled walk described a directory
                            // the user left: neither is painted, retained or reported.
                            if current && !cancelled {
                                match result {
                                    Ok(listing) => {
                                        self.apply_treemap_listing(epoch, path.clone(), listing)
                                    }
                                    Err(error) => {
                                        // The failure disproves what the session retained for
                                        // this directory, so the exact listing is dropped instead
                                        // of being served again from the breadcrumbs. A terminal
                                        // failure also settles the rows the canvas is showing: no
                                        // row can still claim it is measuring after the walk that
                                        // would have measured it has stopped, and a listing with
                                        // no pending row is marked partial too.
                                        self.treemap_cache.evict(&path);
                                        self.treemap_state.settle_failure();
                                        self.set_error(error);
                                    }
                                }
                            }
                            // The latest destination of a navigation interrupted this worker. It
                            // is spent once, and only while the epoch it belongs to is current.
                            if let Some(next) = self.treemap_pending.take() {
                                if next == self.treemap_state.current_path
                                    && epoch == self.treemap_cache.epoch()
                                {
                                    self.start_treemap_scan(next, ctx);
                                }
                            }
                        }
                    }
                }
                WorkerMessage::DuplicatesScanned(generation, result) => {
                    if !self.scan_progress.finish(ScanScope::Duplicates, generation) {
                        continue;
                    }
                    self.duplicates_state.is_scanning = false;
                    match result {
                        Ok(groups) => {
                            self.duplicates_state.has_scanned = true;
                            self.duplicates_state.groups = groups;
                            self.duplicates_state.selected_paths.clear();
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::LargeFilesScanned(generation, result) => {
                    if !self.scan_progress.finish(ScanScope::LargeFiles, generation) {
                        continue;
                    }
                    self.large_files_state.is_scanning = false;
                    match result {
                        Ok(files) => {
                            self.large_files_state.has_scanned = true;
                            self.large_files_state.files = files;
                            self.large_files_state.selected_paths.clear();
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::DownloadsScanned(generation, result) => {
                    if !self.scan_progress.finish(ScanScope::Downloads, generation) {
                        continue;
                    }
                    self.downloads_state.is_scanning = false;
                    match result {
                        Ok(report) => {
                            self.downloads_state.report = Some(report);
                            self.downloads_state.selected_paths.clear();
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::BrowserScanned(generation, result) => {
                    if !self
                        .scan_progress
                        .finish(ScanScope::BrowserPrivacy, generation)
                    {
                        continue;
                    }
                    self.browser_state.is_scanning = false;
                    match result {
                        Ok(reports) => {
                            self.browser_state.reports = reports;
                            self.browser_state.selected_cache_paths.clear();
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::DoctorScanned(Ok((diagnostics, snapshots))) => {
                    self.doctor_state.is_running = false;
                    self.doctor_state.diagnostics = diagnostics;
                    self.doctor_state.snapshots = snapshots;
                }
                WorkerMessage::DoctorScanned(Err(error)) => {
                    self.doctor_state.is_running = false;
                    self.set_error(error);
                }
                WorkerMessage::UpdateChecked(Ok(status)) => {
                    self.settings_state.is_checking_update = false;
                    self.settings_state.update_status = Some(status);
                }
                WorkerMessage::UpdateChecked(Err(error)) => {
                    self.settings_state.is_checking_update = false;
                    self.set_error(error);
                }
                WorkerMessage::HistoryLoaded(result) => {
                    self.history_state.is_loading = false;
                    match result {
                        Ok((operations, restorable)) => {
                            self.history_state.operations = operations;
                            self.history_state.restorable = restorable;
                        }
                        Err(error) => self.set_error(error),
                    }
                }
                WorkerMessage::OperationFinished(result) => {
                    self.review_modal.is_executing = false;
                    self.review_modal.staged = None;
                    self.review_modal.staged_at = None;
                    self.start_disk_stats_probe(ctx);
                    let active_scope = self.active_operation_scope.take();
                    match result {
                        Ok(report) => {
                            let treemap_patched = self.update_treemap_after_operation(&report);
                            if report.scope == "restore" {
                                // A restore put a directory entry back: every listing that
                                // predates it may describe storage that has changed.
                                self.invalidate_treemap_listings();
                                self.auto_started.remove(&NavTab::History);
                            }
                            self.clear_selection_for_scope(&report.scope);
                            let headline = operation_headline(&report);
                            let mut message = format!(
                                "{} · {} {}",
                                self.t(headline),
                                human_bytes(report.reclaimed_bytes),
                                self.t("reclaimed")
                            );
                            if report.trashed_bytes > 0 {
                                message.push_str(&format!(
                                    " · {} {}",
                                    human_bytes(report.trashed_bytes),
                                    self.t("moved to Trash")
                                ));
                            }
                            if report.failed > 0 {
                                message.push_str(&format!(
                                    " · {} {}",
                                    report.failed,
                                    self.t("Failed")
                                ));
                            }
                            if report.skipped > 0 {
                                message.push_str(&format!(
                                    " · {} {}",
                                    report.skipped,
                                    self.t("Skipped")
                                ));
                            }
                            // Every reason an item was skipped or failed is shown, not only the
                            // counts, so a run that changed nothing never reads as a success.
                            for detail in report.details.iter().take(MAX_STATUS_DETAILS) {
                                message.push('\n');
                                message.push_str(detail);
                            }
                            if report.details.len() > MAX_STATUS_DETAILS {
                                message.push_str(&format!(
                                    "\n… {} {}",
                                    report.details.len() - MAX_STATUS_DETAILS,
                                    self.t("more in History")
                                ));
                            }
                            self.global_status =
                                Some((message, report.failed > 0 || report.skipped > 0));
                            if !(report.scope == "analyzer" && treemap_patched) {
                                self.refresh_after_operation(&report.scope, ctx);
                            }
                        }
                        Err(error) => {
                            self.invalidate_treemap_listings();
                            self.set_error(error);
                            if let Some(scope) = active_scope {
                                self.refresh_after_operation(&scope, ctx);
                            }
                        }
                    }
                }
            }
        }
        if treemap_rows_changed {
            // Rows are matched by path while they arrive, so the canvas can be re-ranked once for
            // the whole batch instead of once per row.
            self.treemap_state.sort_listing();
        }
        if received {
            // A budgeted drain that stopped with messages still queued must be picked up on the
            // next frame even when no worker thread is left to request it.
            ctx.request_repaint();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // While a review is open nothing behind it may change: no tab switch and no rescan that
        // would replace the items the review was built from.
        if self.review_modal.staged.is_some() {
            return;
        }
        let shortcut_tabs = [
            NavTab::SmartClean,
            NavTab::AppUninstaller,
            NavTab::ProjectPurge,
            NavTab::DeveloperStorage,
            NavTab::MemoryManagement,
            NavTab::StorageTreemap,
            NavTab::DuplicateFinder,
            NavTab::LargeFiles,
            NavTab::SmartDownloads,
        ];
        let keys = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        for (tab, key) in shortcut_tabs.into_iter().zip(keys) {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, key)) {
                self.current_tab = tab;
            }
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma)) {
            self.current_tab = NavTab::Settings;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            self.refresh_current(ctx);
        }
    }

    fn refresh_current(&mut self, ctx: &egui::Context) {
        let busy = match self.current_tab {
            NavTab::SmartClean => self.smart_clean_state.is_scanning,
            NavTab::AppUninstaller => self.app_uninstaller_state.is_loading,
            NavTab::ProjectPurge => self.project_purge_state.is_scanning,
            NavTab::DeveloperStorage => self.developer_state.is_scanning,
            NavTab::MemoryManagement => self.memory_state.is_refreshing,
            NavTab::StorageTreemap => self.treemap_state.is_scanning,
            NavTab::DuplicateFinder => self.duplicates_state.is_scanning,
            NavTab::LargeFiles => self.large_files_state.is_scanning,
            NavTab::SmartDownloads => self.downloads_state.is_scanning,
            NavTab::HealthDoctor => self.doctor_state.is_running,
            NavTab::BrowserPrivacy => self.browser_state.is_scanning,
            NavTab::History => self.history_state.is_loading,
            NavTab::Settings => self.settings_state.is_checking_update,
        };
        if busy {
            return;
        }
        match self.current_tab {
            NavTab::SmartClean => self.start_clean_scan(ctx),
            NavTab::AppUninstaller => self.start_app_scan(ctx),
            NavTab::ProjectPurge => {
                let paths = self.project_purge_state.search_paths.clone();
                self.start_purge_scan(paths, ctx);
            }
            NavTab::DeveloperStorage => self.start_developer_scan(ctx),
            NavTab::MemoryManagement => self.start_memory_refresh(ctx),
            NavTab::StorageTreemap => {
                let path = self.treemap_state.current_path.clone();
                self.show_treemap_directory(path, TreemapListingPolicy::RefreshFromDisk, ctx);
            }
            NavTab::DuplicateFinder => self.start_duplicate_scan(ctx),
            NavTab::LargeFiles => self.start_large_file_scan(ctx),
            NavTab::SmartDownloads => {
                self.start_downloads_scan(self.downloads_state.min_age_days, ctx)
            }
            NavTab::HealthDoctor => self.start_doctor(ctx),
            NavTab::BrowserPrivacy => self.start_browser_scan(ctx),
            NavTab::History => self.start_history_load(ctx),
            NavTab::Settings => self.start_update_check(ctx),
        }
    }

    fn refresh_after_operation(&mut self, scope: &str, ctx: &egui::Context) {
        match (scope, self.current_tab) {
            ("clean", NavTab::SmartClean) => self.start_clean_scan(ctx),
            ("apps", NavTab::AppUninstaller) => self.start_app_scan(ctx),
            ("purge", NavTab::ProjectPurge) => {
                let paths = self.project_purge_state.search_paths.clone();
                self.start_purge_scan(paths, ctx)
            }
            ("developer", NavTab::DeveloperStorage) => self.start_developer_scan(ctx),
            ("memory", NavTab::MemoryManagement) => self.start_memory_refresh(ctx),
            ("analyzer", NavTab::StorageTreemap) => {
                let path = self.treemap_state.current_path.clone();
                self.show_treemap_directory(path, TreemapListingPolicy::RefreshFromDisk, ctx)
            }
            ("duplicates", NavTab::DuplicateFinder) => self.start_duplicate_scan(ctx),
            ("large-files", NavTab::LargeFiles) => self.start_large_file_scan(ctx),
            ("downloads", NavTab::SmartDownloads) => {
                self.start_downloads_scan(self.downloads_state.min_age_days, ctx)
            }
            ("browser", NavTab::BrowserPrivacy) => self.start_browser_scan(ctx),
            ("snapshots", NavTab::HealthDoctor) => self.start_doctor(ctx),
            ("restore", NavTab::History) => self.start_history_load(ctx),
            _ => {}
        }
    }

    fn maybe_start_initial_scan(&mut self, ctx: &egui::Context) {
        if !self.disk_stats_loaded {
            self.disk_stats_loaded = true;
            self.start_disk_stats_probe(ctx);
        }
        if !self.auto_started.insert(self.current_tab) {
            return;
        }
        match self.current_tab {
            NavTab::SmartClean => self.start_clean_scan(ctx),
            NavTab::AppUninstaller => self.start_app_scan(ctx),
            NavTab::DeveloperStorage => self.start_developer_scan(ctx),
            NavTab::MemoryManagement => self.start_memory_refresh(ctx),
            NavTab::HealthDoctor => self.start_doctor(ctx),
            NavTab::BrowserPrivacy => self.start_browser_scan(ctx),
            NavTab::History => self.start_history_load(ctx),
            _ => {}
        }
    }

    fn handle_smart_clean_action(&mut self, action: SmartCleanAction, ctx: &egui::Context) {
        match action {
            SmartCleanAction::None => {}
            SmartCleanAction::TriggerScan { .. } => self.start_clean_scan(ctx),
            SmartCleanAction::StageClean(items) => {
                if !self.refuse_while_scanning(self.smart_clean_state.is_scanning) {
                    self.open_review(OperationService::default().stage_clean(items), false)
                }
            }
        }
    }

    fn handle_app_uninstaller_action(&mut self, action: AppUninstallerAction, ctx: &egui::Context) {
        match action {
            AppUninstallerAction::None => {}
            AppUninstallerAction::RefreshApps => self.start_app_scan(ctx),
            AppUninstallerAction::SelectApp(index) => {
                let Some(bundle_id) = self
                    .app_uninstaller_state
                    .apps
                    .get(index)
                    .map(|app| app.bundle_id.clone())
                else {
                    self.app_uninstaller_state.is_loading_components = false;
                    return;
                };
                self.app_components_generation = self.app_components_generation.wrapping_add(1);
                let generation = self.app_components_generation;
                self.app_uninstaller_state.is_loading_components = true;
                self.spawn(ctx, move |tx| {
                    let components = std::panic::catch_unwind(|| {
                        ApplicationManager::scan_app_components(&bundle_id)
                    })
                    .unwrap_or_default();
                    let _ = tx.send(WorkerMessage::AppComponentsLoaded(
                        generation, bundle_id, components,
                    ));
                });
            }
            AppUninstallerAction::StageUninstall { app, components } => self.open_review(
                OperationService::default().stage_uninstall(app, components),
                false,
            ),
        }
    }

    fn handle_project_purge_action(&mut self, action: ProjectPurgeAction, ctx: &egui::Context) {
        match action {
            ProjectPurgeAction::None => {}
            ProjectPurgeAction::TriggerScan(paths) => self.start_purge_scan(paths, ctx),
            ProjectPurgeAction::StagePurge(artifacts) => {
                if !self.refuse_while_scanning(self.project_purge_state.is_scanning) {
                    self.open_review(OperationService::default().stage_purge(artifacts), false)
                }
            }
        }
    }

    fn handle_developer_action(&mut self, action: DeveloperStorageAction, ctx: &egui::Context) {
        match action {
            DeveloperStorageAction::None => {}
            DeveloperStorageAction::TriggerScan => self.start_developer_scan(ctx),
            DeveloperStorageAction::StageClean(section) => self.open_review(
                OperationService::default().stage_developer_clean(section),
                false,
            ),
        }
    }

    fn handle_memory_action(&mut self, action: MemoryAction, ctx: &egui::Context) {
        match action {
            MemoryAction::None => {}
            MemoryAction::Refresh => self.start_memory_refresh(ctx),
            MemoryAction::StageTerminate { process, force } => self.open_review(
                OperationService::default().stage_process(*process, force),
                false,
            ),
            MemoryAction::LoadIcon { bundle_path } => {
                self.spawn(ctx, move |tx| {
                    let pixels = std::panic::catch_unwind(|| {
                        crate::app_icons::read_bundle_icon(&bundle_path)
                    })
                    .ok()
                    .flatten();
                    let _ = tx.send(WorkerMessage::MemoryIconLoaded {
                        bundle_path,
                        pixels,
                    });
                });
            }
            MemoryAction::LoadIcons { bundle_paths } => {
                self.spawn(ctx, move |tx| {
                    let icons = bundle_paths
                        .into_iter()
                        .map(|bundle_path| {
                            let pixels = std::panic::catch_unwind(|| {
                                crate::app_icons::read_bundle_icon(&bundle_path)
                            })
                            .ok()
                            .flatten();
                            (bundle_path, pixels)
                        })
                        .collect();
                    let _ = tx.send(WorkerMessage::MemoryIconsLoaded(icons));
                });
            }
        }
    }

    fn handle_treemap_action(&mut self, action: TreemapAction, ctx: &egui::Context) {
        match action {
            TreemapAction::None => {}
            TreemapAction::Navigate(path) => {
                self.show_treemap_directory(path, TreemapListingPolicy::ReuseSession, ctx)
            }
            TreemapAction::TriggerScan(path) => {
                self.show_treemap_directory(path, TreemapListingPolicy::RefreshFromDisk, ctx)
            }
            TreemapAction::RevealInFinder(path) => {
                if let Some(target) = path.to_str().map(str::to_string) {
                    self.spawn(ctx, move |_| {
                        let _ = run_command(
                            "/usr/bin/open",
                            &["-R", &target],
                            Duration::from_secs(5),
                            None,
                        );
                    });
                }
            }
            TreemapAction::StageTrash(path) => self.open_review(
                OperationService::default()
                    .stage_trash(macmaid_core::operations::TrashSource::Analyzer, vec![path]),
                false,
            ),
        }
    }

    fn handle_duplicates_action(&mut self, action: DuplicateAction, ctx: &egui::Context) {
        match action {
            DuplicateAction::None => {}
            DuplicateAction::TriggerScan { .. } => self.start_duplicate_scan(ctx),
            DuplicateAction::StageTrash { groups, selected } => {
                if !self.refuse_while_scanning(self.duplicates_state.is_scanning) {
                    self.open_review(
                        OperationService::default().stage_duplicate_trash(&groups, selected),
                        false,
                    )
                }
            }
        }
    }

    fn handle_large_files_action(&mut self, action: LargeFilesAction, ctx: &egui::Context) {
        match action {
            LargeFilesAction::None => {}
            LargeFilesAction::TriggerScan { .. } => self.start_large_file_scan(ctx),
            LargeFilesAction::StageTrash(paths) => {
                if !self.refuse_while_scanning(self.large_files_state.is_scanning) {
                    self.open_review(
                        OperationService::default()
                            .stage_trash(macmaid_core::operations::TrashSource::LargeFile, paths),
                        false,
                    )
                }
            }
        }
    }

    fn handle_downloads_action(&mut self, action: SmartDownloadsAction, ctx: &egui::Context) {
        match action {
            SmartDownloadsAction::None => {}
            SmartDownloadsAction::TriggerScan(days) => self.start_downloads_scan(days, ctx),
            SmartDownloadsAction::StageTrash(paths) => {
                if !self.refuse_while_scanning(self.downloads_state.is_scanning) {
                    self.open_review(
                        OperationService::default()
                            .stage_trash(macmaid_core::operations::TrashSource::Download, paths),
                        false,
                    )
                }
            }
        }
    }

    fn handle_browser_action(&mut self, action: BrowserPrivacyAction, ctx: &egui::Context) {
        match action {
            BrowserPrivacyAction::None => {}
            BrowserPrivacyAction::Refresh => self.start_browser_scan(ctx),
            BrowserPrivacyAction::StageClean(paths) => {
                if !self.refuse_while_scanning(self.browser_state.is_scanning) {
                    self.open_review(
                        OperationService::default().stage_browser_caches(paths),
                        false,
                    )
                }
            }
        }
    }

    fn handle_doctor_action(&mut self, action: DoctorAction, ctx: &egui::Context) {
        match action {
            DoctorAction::None => {}
            DoctorAction::RunDiagnostics => self.start_doctor(ctx),
            DoctorAction::StageThinSnapshots(target_gb) => {
                let target_bytes = target_gb.saturating_mul(1024 * 1024 * 1024);
                self.open_review(
                    OperationService::default().stage_snapshots(target_bytes),
                    false,
                )
            }
        }
    }

    fn handle_history_action(&mut self, action: HistoryAction, ctx: &egui::Context) {
        match action {
            HistoryAction::None => {}
            HistoryAction::Refresh => self.start_history_load(ctx),
            HistoryAction::Restore {
                trash_path,
                original_path,
            } => self.open_review(
                OperationService::default().stage_restore(trash_path, original_path),
                false,
            ),
        }
    }

    fn handle_settings_action(&mut self, action: SettingsAction, ctx: &egui::Context) {
        match action {
            SettingsAction::None => {}
            SettingsAction::CheckUpdates => self.start_update_check(ctx),
            SettingsAction::AddWhitelistRule(rule) => match self.config.add_rule(&rule) {
                Ok(()) => {
                    self.settings_state.whitelist_rules =
                        self.config.patterns(false).unwrap_or_default();
                    self.settings_state.whitelist_error = None;
                }
                Err(error) => self.settings_state.whitelist_error = Some(error.to_string()),
            },
            SettingsAction::RemoveWhitelistRule(rule) => match self.config.remove_rule(&rule) {
                Ok(()) => {
                    self.settings_state.whitelist_rules =
                        self.config.patterns(false).unwrap_or_default();
                    self.settings_state.whitelist_error = None;
                }
                Err(error) => self.settings_state.whitelist_error = Some(error.to_string()),
            },
            SettingsAction::OpenRelease(url) => {
                if !macmaid_core::update::is_trusted_release_url(&url) {
                    self.set_error(self.t("Only MacMaid release pages on github.com are opened."));
                    return;
                }
                let _ = macmaid_core::system::run_command(
                    "/usr/bin/open",
                    &[&url],
                    Duration::from_secs(5),
                    None,
                );
            }
        }
    }

    fn handle_modal_action(&mut self, modal_action: ModalAction, ctx: &egui::Context) {
        match modal_action {
            ModalAction::None => {}
            ModalAction::Cancel => {
                if !self.review_modal.is_executing {
                    self.review_modal.staged = None;
                    self.review_modal.staged_at = None;
                    self.review_modal.allow_extra_opt_in = false;
                }
            }
            ModalAction::Confirm { allow_extra } => {
                let Some(staged) = self.review_modal.staged.clone() else {
                    return;
                };
                self.review_modal.is_executing = true;
                self.active_operation_scope = Some(staged.scope().to_string());
                self.spawn(ctx, move |tx| {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        OperationService::default().execute(staged, allow_extra)
                    }))
                    .unwrap_or_else(|_| Err("operation worker panicked".into()));
                    let _ = tx.send(WorkerMessage::OperationFinished(result));
                });
            }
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

impl eframe::App for MacMaidGuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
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
mod tests {
    use super::*;
    use macmaid_core::analyzer::{DirectoryEntry, MeasurementState};

    /// An app whose canvas shows `path`, without a window and without a first walk.
    ///
    /// `path` deliberately does not exist, so a walk a resumed entry starts fails on the spot
    /// instead of reading the disk; every completion this module needs is delivered by the test.
    fn app_showing(path: PathBuf) -> MacMaidGuiApp {
        let mut app = MacMaidGuiApp::new();
        app.current_tab = NavTab::StorageTreemap;
        app.treemap_state.current_path = path.clone();
        app.treemap_state.breadcrumbs = vec![path];
        app
    }

    fn walked_listing() -> TreemapListing {
        TreemapListing {
            entries: Arc::new(vec![DirectoryEntry {
                name: "Installers".into(),
                path: PathBuf::from("/Users/fixture/Downloads/Installers"),
                bytes: 4_000,
                is_dir: true,
                state: MeasurementState::Complete,
            }]),
            issues: Arc::new(Vec::new()),
            complete: true,
            walk_failed: false,
            path_index: Default::default(),
        }
    }

    /// Wait for the worker the app really started to report its terminal message.
    fn wait_for_treemap_worker(app: &mut MacMaidGuiApp, ctx: &egui::Context) {
        for _ in 0..400 {
            app.poll_workers(ctx);
            if app.treemap_job.is_none() && !app.treemap_state.is_scanning {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the Storage Treemap worker did not finish");
    }

    /// The app begins a walk of the visible canvas and an operation completes while it runs.
    fn interrupt_treemap_walk(app: &mut MacMaidGuiApp) -> (u64, u64) {
        let generation = app.scan_progress.begin(ScanScope::Treemap).generation();
        let epoch = app.treemap_cache.epoch();
        app.treemap_state.is_scanning = true;
        app.invalidate_treemap_listings();
        (generation, epoch)
    }

    #[test]
    fn a_stale_walk_result_is_refused_and_the_entry_refresh_starts_one_replacement() {
        let fixture = tempfile::tempdir().expect("fixture");
        let removed = fixture.path().join("removed-by-the-operation");
        let mut app = app_showing(removed.clone());
        let ctx = egui::Context::default();
        let (stale_generation, stale_epoch) = interrupt_treemap_walk(&mut app);

        app.worker_tx
            .send(WorkerMessage::TreemapUpdated {
                generation: stale_generation,
                path: removed.clone(),
                epoch: stale_epoch,
                update: TreemapUpdate::Finished(Ok(walked_listing())),
            })
            .expect("send");
        app.poll_workers(&ctx);

        assert!(!app.treemap_state.is_scanning);
        assert!(
            app.treemap_state.items.is_empty(),
            "a listing from before the operation must not be painted on the cleared canvas"
        );
        assert!(
            app.scan_progress.active(ScanScope::Treemap).is_none(),
            "the completion itself must not start a replacement walk"
        );
        assert!(
            app.treemap_state.pending_refresh,
            "the entry refresh must still own the replacement"
        );

        app.resume_treemap_refresh(&ctx);
        let fresh_generation = app
            .scan_progress
            .active(ScanScope::Treemap)
            .expect("the entry must start the replacement")
            .generation;
        assert_ne!(fresh_generation, stale_generation);
        assert!(app.treemap_state.is_scanning);
        assert!(
            !app.treemap_state.pending_refresh,
            "the retry is spent once, not once per completion"
        );

        // The first fresh walk fails, because the operation removed the directory.
        wait_for_treemap_worker(&mut app, &ctx);

        assert!(!app.treemap_state.is_scanning);
        assert!(
            app.global_status
                .as_ref()
                .is_some_and(|(_, is_error)| *is_error),
            "a walk of the current epoch fails on real terms and is reported"
        );
        app.resume_treemap_refresh(&ctx);
        assert!(
            app.scan_progress.active(ScanScope::Treemap).is_none(),
            "a failed first replacement must not queue a second one"
        );
    }

    /// Put a job in the app with a token the test can observe, without starting a real walk.
    fn fake_treemap_job(app: &mut MacMaidGuiApp, path: PathBuf) -> CancellationToken {
        let generation = app.scan_progress.begin(ScanScope::Treemap).generation();
        let token = CancellationToken::new();
        app.treemap_job = Some(TreemapJob {
            generation,
            path,
            cancellation: token.clone(),
        });
        app.treemap_state.is_scanning = true;
        token
    }

    #[test]
    fn invalidation_cancels_the_walk_whose_result_it_will_refuse() {
        let fixture = tempfile::tempdir().expect("fixture");
        let path = fixture.path().join("walked");
        let mut app = app_showing(path.clone());
        let token = fake_treemap_job(&mut app, path);
        let epoch = app.treemap_cache.epoch();

        app.invalidate_treemap_listings();

        assert!(
            token.is_cancelled(),
            "an operation must stop the walk it just made stale instead of waiting for it"
        );
        assert_ne!(app.treemap_cache.epoch(), epoch);
        assert!(app.treemap_state.pending_refresh);
    }

    #[test]
    fn a_terminal_error_settles_pending_rows_instead_of_leaving_them_measuring() {
        let fixture = tempfile::tempdir().expect("fixture");
        let path = fixture.path().join("walked");
        let mut app = app_showing(path.clone());
        let ctx = egui::Context::default();
        let pending = TreemapListing {
            entries: Arc::new(vec![DirectoryEntry {
                name: "Folder".into(),
                path: path.join("Folder"),
                bytes: 0,
                is_dir: true,
                state: MeasurementState::Pending,
            }]),
            issues: Arc::new(Vec::new()),
            complete: false,
            walk_failed: false,
            path_index: Default::default(),
        };
        assert!(app.treemap_state.adopt_progress_listing(&path, pending));
        let _token = fake_treemap_job(&mut app, path.clone());
        let generation = app.treemap_job.as_ref().expect("job").generation;
        let epoch = app.treemap_cache.epoch();

        app.worker_tx
            .send(WorkerMessage::TreemapUpdated {
                generation,
                path,
                epoch,
                update: TreemapUpdate::Finished(Err("permission denied".into())),
            })
            .expect("send");
        app.poll_workers(&ctx);

        assert!(!app.treemap_state.is_scanning);
        assert!(
            !app.treemap_state.items.is_measuring(),
            "a stopped walk must not leave the header claiming a subtotal"
        );
        assert!(app.treemap_state.items.is_partial());
        assert_eq!(
            app.treemap_state.items[0].state,
            MeasurementState::Unavailable,
            "a pending row must settle instead of keeping `Measuring…` forever"
        );
        assert!(app
            .global_status
            .as_ref()
            .is_some_and(|(_, is_error)| *is_error));
    }

    #[test]
    fn a_failed_refresh_drops_the_exact_listing_it_disproved() {
        // The session cached a directory it measured as empty. A refresh of that same directory
        // detects a child that appeared and fails, so the retained listing is no longer the
        // directory's answer and the canvas must stop painting it as one.
        let fixture = tempfile::tempdir().expect("fixture");
        let path = fixture.path().join("walked");
        let mut app = app_showing(path.clone());
        let ctx = egui::Context::default();
        let empty = TreemapListing::from_parts(Vec::new(), Vec::new(), true);
        let epoch = app.treemap_cache.epoch();
        assert_eq!(
            app.treemap_cache
                .store_walk(epoch, path.clone(), empty.clone()),
            TreemapStoreOutcome::Retained
        );
        assert!(app.treemap_state.adopt_listing(&path, empty));
        let _token = fake_treemap_job(&mut app, path.clone());
        let generation = app.treemap_job.as_ref().expect("job").generation;

        app.worker_tx
            .send(WorkerMessage::TreemapUpdated {
                generation,
                path: path.clone(),
                epoch,
                update: TreemapUpdate::Finished(Err(
                    "Directory changed while it was being measured".into(),
                )),
            })
            .expect("send");
        app.poll_workers(&ctx);

        assert!(
            app.treemap_cache.get(&path).is_none(),
            "a failed walk must evict the exact listing it disproved, so navigating back cannot \
             serve it again"
        );
        assert!(
            !app.treemap_state.items.is_measuring(),
            "the failed walk has stopped, so nothing is still being measured"
        );
        assert!(
            app.treemap_state.items.is_partial(),
            "an empty listing whose refresh failed is not an exact empty folder"
        );
        assert!(
            app.global_status
                .as_ref()
                .is_some_and(|(_, is_error)| *is_error),
            "the failure is still reported"
        );
    }

    #[test]
    fn one_frame_drains_a_bounded_number_of_worker_messages() {
        let mut app = MacMaidGuiApp::new();
        let ctx = egui::Context::default();
        let sent = MAX_WORKER_MESSAGES_PER_FRAME + 10;
        for _ in 0..sent {
            app.worker_tx
                .send(WorkerMessage::MemorySampled(Ok(Vec::new())))
                .expect("send");
        }

        app.poll_workers(&ctx);

        let mut remaining = 0usize;
        while app.worker_rx.try_recv().is_ok() {
            remaining += 1;
        }
        assert_eq!(
            remaining,
            sent - MAX_WORKER_MESSAGES_PER_FRAME,
            "one frame must not drain an unbounded burst"
        );
    }

    #[test]
    fn navigation_during_a_measurement_starts_only_the_latest_destination() {
        let fixture = tempfile::tempdir().expect("fixture");
        let first = fixture.path().join("first");
        let second = fixture.path().join("second");
        let third = fixture.path().join("third");
        let mut app = app_showing(first.clone());
        let ctx = egui::Context::default();
        let token = fake_treemap_job(&mut app, first.clone());
        let generation = app.treemap_job.as_ref().expect("job").generation;
        let epoch = app.treemap_cache.epoch();

        // Two navigations while the worker is still reading the first directory. Only the latest
        // destination survives, and the running walk is asked to stop.
        app.show_treemap_directory(second.clone(), TreemapListingPolicy::ReuseSession, &ctx);
        app.show_treemap_directory(third.clone(), TreemapListingPolicy::ReuseSession, &ctx);

        assert!(
            token.is_cancelled(),
            "the stale walk is cancelled at navigation"
        );
        assert_eq!(
            app.treemap_pending.as_deref(),
            Some(third.as_path()),
            "only the latest destination is pending"
        );
        assert_eq!(app.treemap_state.current_path, third);
        assert_eq!(
            app.treemap_job.as_ref().map(|job| job.generation),
            Some(generation),
            "no second worker starts beside the one that is still exiting"
        );

        // The cancelled worker reports its exit; the pending destination replaces it.
        app.worker_tx
            .send(WorkerMessage::TreemapUpdated {
                generation,
                path: first,
                epoch,
                update: TreemapUpdate::Finished(Err("operation cancelled".into())),
            })
            .expect("send");
        app.poll_workers(&ctx);

        assert!(app.treemap_pending.is_none());
        assert_eq!(
            app.treemap_job.as_ref().map(|job| job.path.clone()),
            Some(third.clone()),
            "the latest destination is the one that walks"
        );
        assert_ne!(
            app.treemap_job.as_ref().map(|job| job.generation),
            Some(generation),
            "the replacement walk has its own generation"
        );

        // A cache hit needs no replacement at all: it paints at once and drops the pending walk.
        let mut app = app_showing(fixture.path().join("elsewhere"));
        let cached = fixture.path().join("cached");
        let walked = walked_listing();
        let epoch = app.treemap_cache.epoch();
        let _ = app.treemap_cache.store_walk(epoch, cached.clone(), walked);
        let token = fake_treemap_job(&mut app, fixture.path().join("reading"));
        app.show_treemap_directory(cached.clone(), TreemapListingPolicy::ReuseSession, &ctx);

        assert!(token.is_cancelled());
        assert!(app.treemap_pending.is_none());
        assert!(!app.treemap_state.is_scanning, "a cache hit paints at once");
        assert_eq!(app.treemap_state.current_path, cached);
    }

    #[test]
    fn a_stale_walk_failure_on_another_tab_is_discarded_and_the_return_walks_once() {
        let fixture = tempfile::tempdir().expect("fixture");
        let removed = fixture.path().join("removed-by-the-operation");
        let mut app = app_showing(removed.clone());
        let ctx = egui::Context::default();
        let (stale_generation, stale_epoch) = interrupt_treemap_walk(&mut app);

        // The user left for History and a restore completed there.
        app.current_tab = NavTab::History;
        app.worker_tx
            .send(WorkerMessage::TreemapUpdated {
                generation: stale_generation,
                path: removed.clone(),
                epoch: stale_epoch,
                update: TreemapUpdate::Finished(Err(
                    "removed-by-the-operation: Permission denied".into()
                )),
            })
            .expect("send");
        app.poll_workers(&ctx);

        assert!(
            app.global_status.is_none(),
            "a failure from before the operation must not become the visible tab's status"
        );
        assert!(!app.treemap_state.is_scanning);
        assert!(app.treemap_state.items.is_empty());

        // Coming back to the tab walks the directory, and one entry starts one walk.
        app.current_tab = NavTab::StorageTreemap;
        app.resume_treemap_refresh(&ctx);
        let fresh_generation = app
            .scan_progress
            .active(ScanScope::Treemap)
            .expect("the entry must start a walk")
            .generation;
        app.resume_treemap_refresh(&ctx);
        assert_eq!(
            app.scan_progress
                .active(ScanScope::Treemap)
                .map(|active| active.generation),
            Some(fresh_generation),
            "one entry must start one walk, not one per frame"
        );
    }

    #[test]
    fn successful_analyzer_trash_patches_treemap_without_starting_a_new_walk() {
        let home = macmaid_core::safety::dirs_home().expect("home");
        let downloads = home.join("Downloads");
        let trash = home.join(".Trash");
        let removed = downloads.join("Stale.dmg");
        let kept = downloads.join("Keep.txt");

        let mut app = app_showing(downloads.clone());
        let ctx = egui::Context::default();
        let epoch0 = app.treemap_cache.epoch();
        let home_listing = TreemapListing::from_parts(
            vec![
                DirectoryEntry {
                    name: "Downloads".into(),
                    path: downloads.clone(),
                    bytes: 10_000,
                    is_dir: true,
                    state: MeasurementState::Complete,
                },
                DirectoryEntry {
                    name: ".Trash".into(),
                    path: trash.clone(),
                    bytes: 200,
                    is_dir: true,
                    state: MeasurementState::Complete,
                },
            ],
            Vec::new(),
            true,
        );
        let downloads_listing = TreemapListing::from_parts(
            vec![
                DirectoryEntry {
                    name: "Stale.dmg".into(),
                    path: removed.clone(),
                    bytes: 4_000,
                    is_dir: false,
                    state: MeasurementState::Complete,
                },
                DirectoryEntry {
                    name: "Keep.txt".into(),
                    path: kept.clone(),
                    bytes: 6_000,
                    is_dir: false,
                    state: MeasurementState::Complete,
                },
            ],
            Vec::new(),
            true,
        );
        assert_eq!(
            app.treemap_cache
                .store_walk(epoch0, home.clone(), home_listing),
            TreemapStoreOutcome::Retained
        );
        assert_eq!(
            app.treemap_cache
                .store_walk(epoch0, downloads.clone(), downloads_listing.clone()),
            TreemapStoreOutcome::Retained
        );
        assert!(app
            .treemap_state
            .adopt_listing(&downloads, downloads_listing));

        let report = OperationReport {
            scope: "analyzer".into(),
            title: "Move to Trash".into(),
            processed_bytes: 4_000,
            trashed_bytes: 4_000,
            removed_entries: vec![macmaid_core::operations::RemovedEntryRecord {
                path: removed,
                bytes: 4_000,
                moved_to_trash: true,
            }],
            ..OperationReport::default()
        };
        app.worker_tx
            .send(WorkerMessage::OperationFinished(Ok(report)))
            .expect("send");
        app.poll_workers(&ctx);

        assert!(
            app.treemap_job.is_none(),
            "clean removal must patch in place instead of spawning a new disk walk"
        );
        assert!(!app.treemap_state.is_scanning);
        assert!(!app.treemap_state.pending_refresh);
        assert_eq!(app.treemap_state.items.len(), 1);
        assert_eq!(app.treemap_state.items[0].path, kept);

        let updated_home = app
            .treemap_cache
            .get(&home)
            .expect("ancestor remains cached");
        assert_eq!(
            updated_home
                .iter()
                .find(|entry| entry.path == downloads)
                .expect("Downloads")
                .bytes,
            6_000
        );
        assert_eq!(
            updated_home
                .iter()
                .find(|entry| entry.path == trash)
                .expect(".Trash")
                .bytes,
            4_200
        );
    }

    #[test]
    fn failed_analyzer_operation_falls_back_to_full_invalidation() {
        let fixture = tempfile::tempdir().expect("fixture");
        let missing = fixture.path().join("missing-dir");
        let mut app = app_showing(missing.clone());
        let ctx = egui::Context::default();
        let epoch0 = app.treemap_cache.epoch();
        let dir_listing = TreemapListing::from_parts(
            vec![DirectoryEntry {
                name: "Item".into(),
                path: missing.join("Item"),
                bytes: 1_000,
                is_dir: false,
                state: MeasurementState::Complete,
            }],
            Vec::new(),
            true,
        );
        assert_eq!(
            app.treemap_cache
                .store_walk(epoch0, missing.clone(), dir_listing.clone()),
            TreemapStoreOutcome::Retained
        );
        assert!(app.treemap_state.adopt_listing(&missing, dir_listing));

        let report = OperationReport {
            scope: "analyzer".into(),
            title: "Move to Trash".into(),
            failed: 1,
            ..OperationReport::default()
        };
        app.worker_tx
            .send(WorkerMessage::OperationFinished(Ok(report)))
            .expect("send");
        app.poll_workers(&ctx);

        assert!(app.treemap_cache.is_empty());
        assert!(app.treemap_state.items.is_empty());

        // The refresh starts a real walk of the missing directory. That walk can fail and be
        // drained inside the same `poll_workers` call, so whether it is still running at this
        // point depends on thread timing. Wait for its terminal message instead: the listing
        // shown before the operation was complete, so only a walk the refresh actually started,
        // in the current epoch, can settle the canvas as failed.
        wait_for_treemap_worker(&mut app, &ctx);
        assert!(
            app.treemap_state.items.walk_failed,
            "the failed operation must start a replacement walk of the visible directory"
        );
        assert!(app.treemap_cache.is_empty());
    }

    fn staged_snapshot_review() -> StagedOperation {
        // Staging only builds a plan and a token; nothing is executed.
        OperationService::default()
            .stage_snapshots(2 * 1024 * 1024 * 1024)
            .expect("stage snapshots")
    }

    fn press_command_key(app: &mut MacMaidGuiApp, ctx: &egui::Context, key: egui::Key) {
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
            modifiers: egui::Modifiers::COMMAND,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.handle_shortcuts(ctx));
    }

    #[test]
    fn shortcuts_cannot_change_anything_behind_an_open_review() {
        let ctx = egui::Context::default();
        let mut app = MacMaidGuiApp::new();
        app.current_tab = NavTab::HealthDoctor;
        app.review_modal.staged = Some(staged_snapshot_review());

        press_command_key(&mut app, &ctx, egui::Key::Num1);
        assert_eq!(
            app.current_tab,
            NavTab::HealthDoctor,
            "a tab shortcut must not switch views under the review"
        );

        // Positive control: with the review closed the same shortcut works.
        app.review_modal.staged = None;
        press_command_key(&mut app, &ctx, egui::Key::Num1);
        assert_eq!(app.current_tab, NavTab::SmartClean);
    }

    #[test]
    fn a_new_scan_closes_the_open_review_of_its_own_scope_only() {
        let mut app = MacMaidGuiApp::new();
        app.review_modal.staged = Some(staged_snapshot_review());
        app.invalidate_reviews_for("duplicates");
        assert!(
            app.review_modal.staged.is_some(),
            "another scope's scan leaves the review alone"
        );
        app.invalidate_reviews_for("snapshots");
        assert!(
            app.review_modal.staged.is_none(),
            "a rescan of the reviewed scope closes the review"
        );
    }

    #[test]
    fn a_finished_operation_clears_the_selection_of_its_scope() {
        let mut app = MacMaidGuiApp::new();
        app.duplicates_state
            .selected_paths
            .insert("/Users/fixture/Downloads/a.bin".into());
        app.downloads_state
            .selected_paths
            .insert("/Users/fixture/Downloads/b.dmg".into());
        app.clear_selection_for_scope("duplicates");
        assert!(app.duplicates_state.selected_paths.is_empty());
        assert_eq!(app.downloads_state.selected_paths.len(), 1);
    }

    #[test]
    fn a_run_that_changed_nothing_is_not_announced_as_completed() {
        let report = |failed: usize, skipped: usize, processed: u64| OperationReport {
            scope: "browser".into(),
            failed,
            skipped,
            processed_bytes: processed,
            ..OperationReport::default()
        };
        assert_eq!(
            operation_headline(&report(0, 0, 10)),
            "Operation completed."
        );
        assert_eq!(operation_headline(&report(0, 2, 0)), "Nothing was changed.");
        assert_eq!(
            operation_headline(&report(1, 0, 10)),
            "Operation finished with problems."
        );
    }

    #[test]
    fn staging_is_refused_while_the_list_is_being_rescanned() {
        let mut app = MacMaidGuiApp::new();
        assert!(app.refuse_while_scanning(true));
        assert!(app.global_status.as_ref().is_some_and(|(_, error)| *error));
        assert!(app.review_modal.staged.is_none());
        assert!(!app.refuse_while_scanning(false));
    }
}
