//! Storage Treemap orchestration: one walk at a time, stale epochs refused, cached listings
//! reused only when they still describe the visible breadcrumb.

use super::*;

impl MacMaidGuiApp {
    pub(super) fn start_treemap_scan(&mut self, path: PathBuf, ctx: &egui::Context) {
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
    pub(super) fn show_treemap_directory(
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
    pub(super) fn apply_treemap_listing(
        &mut self,
        epoch: u64,
        path: PathBuf,
        listing: TreemapListing,
    ) {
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
    pub(super) fn invalidate_treemap_listings(&mut self) {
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
    pub(super) fn update_treemap_after_operation(&mut self, report: &OperationReport) -> bool {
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
    pub(super) fn resume_treemap_refresh(&mut self, ctx: &egui::Context) {
        if self.current_tab != NavTab::StorageTreemap || self.treemap_job.is_some() {
            return;
        }
        let Some(path) = self.treemap_state.take_entry_refresh() else {
            return;
        };
        self.show_treemap_directory(path, TreemapListingPolicy::RefreshFromDisk, ctx);
    }
}
