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
                "Directory changed while it was being measured".into()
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

#[test]
#[ignore = "resource stress; run explicitly with --ignored"]
fn stress_review_open_and_cancel_cycles() {
    // Cancelling a review drops the staged plan and token; a long session must not retain either.
    // The controller is exercised directly because a keyboard cannot click the modal controls.
    let ctx = egui::Context::default();
    let mut app = MacMaidGuiApp::new();
    for cycle in 0..100 {
        app.review_modal.staged = Some(staged_snapshot_review());
        app.review_modal.staged_at = Some(Instant::now());
        app.review_modal.allow_extra_opt_in = true;
        app.handle_modal_action(ModalAction::Cancel, &ctx);
        assert!(
            app.review_modal.staged.is_none(),
            "cycle {cycle}: cancellation must release the staged plan"
        );
        assert!(
            app.review_modal.staged_at.is_none() && !app.review_modal.allow_extra_opt_in,
            "cycle {cycle}: cancellation must reset the modal state"
        );
    }
}

fn close_request_input() -> egui::RawInput {
    let mut input = egui::RawInput::default();
    input
        .viewports
        .entry(input.viewport_id)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    input
}

#[test]
fn a_close_request_is_cancelled_while_an_operation_is_mutating_the_disk() {
    let mut app = MacMaidGuiApp::new();
    app.review_modal.is_executing = true;
    let ctx = egui::Context::default();

    let output = ctx.run(close_request_input(), |ctx| app.handle_close_request(ctx));

    assert!(
        app.pending_close_after_operation,
        "the close must wait for the operation to finish"
    );
    assert!(
        output.viewport_output.values().any(|viewport| viewport
            .commands
            .contains(&egui::ViewportCommand::CancelClose)),
        "eframe must receive CancelClose, or the window closes mid-operation"
    );
}

#[test]
fn a_close_request_is_allowed_once_no_operation_is_running() {
    let mut app = MacMaidGuiApp::new();
    app.review_modal.is_executing = false;
    app.active_operation_scope = None;
    let ctx = egui::Context::default();

    let output = ctx.run(close_request_input(), |ctx| app.handle_close_request(ctx));

    assert!(!app.pending_close_after_operation);
    assert!(
        !output.viewport_output.values().any(|viewport| viewport
            .commands
            .contains(&egui::ViewportCommand::CancelClose)),
        "a completed operation must not block the user's close"
    );
}
