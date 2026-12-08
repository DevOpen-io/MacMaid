//! Draining background worker messages on the render thread.
//!
//! The queue is bounded and drained in small batches, and every payload carries the generation or
//! epoch it belongs to, so a stale result can never repaint or clear a newer one.

use super::*;

impl MacMaidGuiApp {
    pub(super) fn poll_workers(&mut self, ctx: &egui::Context) {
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
                    // The operation and its audit records are finalized. Honour a close request
                    // that arrived while it was mutating the disk.
                    if self.pending_close_after_operation {
                        self.pending_close_after_operation = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
}
