//! Starting background scans and refreshing the view that owns them.
//!
//! Every worker carries the generation of the scan that started it, so a superseded result
//! can never repaint a newer one.

use super::*;

impl MacMaidGuiApp {
    pub(super) fn start_clean_scan(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_app_scan(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_purge_scan(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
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

    pub(super) fn start_developer_scan(&mut self, ctx: &egui::Context) {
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
    pub(super) fn tick_memory_sampling(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_memory_refresh(&mut self, ctx: &egui::Context) {
        self.memory_state.is_refreshing = true;
        let memory = Arc::clone(&self.memory_service);
        self.spawn(ctx, move |tx| {
            let result = std::panic::catch_unwind(|| memory.snapshot())
                .map_err(|_| "memory sampler panicked".to_string());
            let _ = tx.send(WorkerMessage::MemorySampled(result));
        });
    }

    pub(super) fn start_duplicate_scan(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_large_file_scan(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_downloads_scan(&mut self, min_age_days: u64, ctx: &egui::Context) {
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

    pub(super) fn start_disk_stats_probe(&self, ctx: &egui::Context) {
        self.spawn(ctx, |tx| {
            let stats = std::panic::catch_unwind(|| statvfs_disk_info(Path::new("/")))
                .ok()
                .flatten();
            let _ = tx.send(WorkerMessage::DiskStatsLoaded(stats));
        });
    }

    pub(super) fn start_browser_scan(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_doctor(&mut self, ctx: &egui::Context) {
        self.doctor_state.is_running = true;
        self.spawn(ctx, |tx| {
            let result = std::panic::catch_unwind(|| {
                (Doctor::run_diagnostics(), SnapshotManager::list_snapshots())
            })
            .map_err(|_| "diagnostic service panicked".to_string());
            let _ = tx.send(WorkerMessage::DoctorScanned(result));
        });
    }

    pub(super) fn start_history_load(&mut self, ctx: &egui::Context) {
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

    pub(super) fn start_update_check(&mut self, ctx: &egui::Context) {
        self.settings_state.is_checking_update = true;
        self.spawn(ctx, |tx| {
            let result = std::panic::catch_unwind(check_update_status)
                .map_err(|_| "update checker panicked".to_string());
            let _ = tx.send(WorkerMessage::UpdateChecked(result));
        });
    }

    pub(super) fn refresh_current(&mut self, ctx: &egui::Context) {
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

    pub(super) fn refresh_after_operation(&mut self, scope: &str, ctx: &egui::Context) {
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

    pub(super) fn maybe_start_initial_scan(&mut self, ctx: &egui::Context) {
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
}
