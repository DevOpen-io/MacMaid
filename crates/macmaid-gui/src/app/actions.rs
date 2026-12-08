//! Routing a view action into a scan, a staged review or a persisted setting.

use super::*;

impl MacMaidGuiApp {
    pub(super) fn handle_smart_clean_action(
        &mut self,
        action: SmartCleanAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_app_uninstaller_action(
        &mut self,
        action: AppUninstallerAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_project_purge_action(
        &mut self,
        action: ProjectPurgeAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_developer_action(
        &mut self,
        action: DeveloperStorageAction,
        ctx: &egui::Context,
    ) {
        match action {
            DeveloperStorageAction::None => {}
            DeveloperStorageAction::TriggerScan => self.start_developer_scan(ctx),
            DeveloperStorageAction::StageClean(section) => self.open_review(
                OperationService::default().stage_developer_clean(section),
                false,
            ),
        }
    }

    pub(super) fn handle_memory_action(&mut self, action: MemoryAction, ctx: &egui::Context) {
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

    pub(super) fn handle_treemap_action(&mut self, action: TreemapAction, ctx: &egui::Context) {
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

    pub(super) fn handle_duplicates_action(
        &mut self,
        action: DuplicateAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_large_files_action(
        &mut self,
        action: LargeFilesAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_downloads_action(
        &mut self,
        action: SmartDownloadsAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_browser_action(
        &mut self,
        action: BrowserPrivacyAction,
        ctx: &egui::Context,
    ) {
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

    pub(super) fn handle_doctor_action(&mut self, action: DoctorAction, ctx: &egui::Context) {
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

    pub(super) fn handle_history_action(&mut self, action: HistoryAction, ctx: &egui::Context) {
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

    pub(super) fn handle_settings_action(&mut self, action: SettingsAction, ctx: &egui::Context) {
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

    pub(super) fn handle_modal_action(&mut self, modal_action: ModalAction, ctx: &egui::Context) {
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
