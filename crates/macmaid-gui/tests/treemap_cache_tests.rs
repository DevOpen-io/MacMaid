//! Headless regressions for the Storage Treemap session cache and canvas transitions.
//!
//! Every fixture is synthetic: nothing here scans the real home directory, starts a worker thread
//! or opens a window. The tests drive the same canvas transitions and the same cache the app uses,
//! so a cache hit, an eviction, an empty result, a refused stale walk, a bound that bites, a
//! progressive measurement and the refresh after an operation on another tab are all observable.

use macmaid_core::analyzer::{
    DirectoryEntry, DirectoryListing, EntryMeasurement, MeasurementState,
};
use macmaid_core::operations::RemovedEntryRecord;
use macmaid_gui::treemap_cache::{
    listing_from_directory, TreemapListing, TreemapSessionCache, TreemapStoreOutcome,
    TREEMAP_CACHE_CAPACITY, TREEMAP_MAX_LISTING_NODES, TREEMAP_MAX_RETAINED_NODES,
};
use macmaid_gui::treemap_layout::{TreemapCategory, TreemapRect};
use macmaid_gui::views::treemap::{TreemapListingPolicy, TreemapScanDecision, TreemapViewState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const HOME: &str = "/Users/fixture/Home";

fn dir(relative: &str) -> PathBuf {
    PathBuf::from(format!("{HOME}/{relative}"))
}

fn entry(name: &str, bytes: u64, is_dir: bool, state: MeasurementState) -> DirectoryEntry {
    DirectoryEntry {
        name: name.to_string(),
        path: dir(name),
        bytes,
        is_dir,
        state,
    }
}

/// A finished listing for the fixture home.
fn listing(entries: &[(&str, u64)]) -> TreemapListing {
    TreemapListing {
        entries: Arc::new(
            entries
                .iter()
                .map(|(name, bytes)| entry(name, *bytes, true, MeasurementState::Complete))
                .collect(),
        ),
        issues: Arc::new(Vec::new()),
        complete: true,
        walk_failed: false,
        path_index: Default::default(),
    }
}

/// A listing holding exactly `count` children, the way a wide directory would arrive.
fn wide_listing(count: usize) -> TreemapListing {
    TreemapListing {
        entries: Arc::new(
            (0..count)
                .map(|index| {
                    entry(
                        &format!("child-{index}.bin"),
                        1,
                        false,
                        MeasurementState::Complete,
                    )
                })
                .collect(),
        ),
        issues: Arc::new(Vec::new()),
        complete: true,
        walk_failed: false,
        path_index: Default::default(),
    }
}

/// A canvas that is showing `path`, exactly like the treemap tab after a first walk.
fn canvas_at(path: &Path) -> TreemapViewState {
    TreemapViewState {
        current_path: path.to_path_buf(),
        breadcrumbs: vec![path.to_path_buf()],
        items: TreemapListing::default(),
        is_scanning: false,
        hovered_item: None,
        pinned_item: None,
        has_scanned: false,
        pending_refresh: false,
    }
}

fn hovered_item() -> TreemapRect {
    TreemapRect {
        name: "Installers".into(),
        path: dir("Downloads/Installers"),
        bytes: 4_000,
        is_dir: true,
        x: 0.0,
        y: 0.0,
        w: 10.0,
        h: 10.0,
        percentage: 100.0,
        category: TreemapCategory::Folder,
        is_aggregate: false,
        state: MeasurementState::Complete,
    }
}

fn pinned() -> TreemapRect {
    hovered_item()
}

#[test]
fn navigating_back_to_a_walked_directory_needs_no_scan() {
    let mut cache = TreemapSessionCache::default();
    let mut canvas = canvas_at(Path::new(HOME));
    let downloads = dir("Downloads");
    let walked = listing(&[("Installers", 4_000), ("Archive.zip", 2_500)]);
    let epoch = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch, downloads.clone(), walked.clone()),
        TreemapStoreOutcome::Retained
    );

    let decision = canvas.open_directory(
        &mut cache,
        downloads.clone(),
        TreemapListingPolicy::ReuseSession,
    );

    assert_eq!(
        decision,
        TreemapScanDecision::Reused,
        "a directory this session already measured must not be scanned again"
    );
    assert!(
        !canvas.is_scanning,
        "a cache hit must not leave the canvas waiting for a walk"
    );
    assert!(canvas.has_scanned);
    assert_eq!(canvas.current_path, downloads);
    assert_eq!(
        canvas.breadcrumbs,
        vec![PathBuf::from(HOME), downloads],
        "the breadcrumb must follow the directory that is shown"
    );
    assert_eq!(canvas.items.len(), 2);
    assert_eq!(
        canvas.items.iter().map(|entry| entry.bytes).sum::<u64>(),
        6_500
    );
    assert!(
        Arc::ptr_eq(&canvas.items.entries, &walked.entries),
        "a cache hit must share the listing instead of copying every entry"
    );
}

#[test]
fn a_walked_but_empty_directory_is_reused_too() {
    let mut cache = TreemapSessionCache::default();
    let mut canvas = canvas_at(Path::new(HOME));
    let empty = dir("Empty");
    let epoch = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch, empty.clone(), listing(&[])),
        TreemapStoreOutcome::Retained
    );

    let decision = canvas.open_directory(&mut cache, empty, TreemapListingPolicy::ReuseSession);

    assert_eq!(
        decision,
        TreemapScanDecision::Reused,
        "a successful empty walk is a result, not a missing one"
    );
    assert!(canvas.items.is_empty());
    assert!(
        canvas.has_scanned,
        "an empty directory was walked, so the canvas must not claim it never scanned"
    );

    // Emptiness alone never means "reuse": a directory that was never walked is still a miss.
    let never_walked = dir("Void");
    let decision =
        canvas.open_directory(&mut cache, never_walked, TreemapListingPolicy::ReuseSession);
    assert_eq!(decision, TreemapScanDecision::ScanRequired);
    assert!(!canvas.has_scanned);
}

#[test]
fn an_explicit_refresh_never_reuses_the_cached_listing() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let walked = listing(&[("Installers", 4_000)]);
    let epoch = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch, downloads.clone(), walked.clone()),
        TreemapStoreOutcome::Retained
    );

    let mut canvas = canvas_at(&downloads);
    assert!(canvas.adopt_listing(&downloads, walked.clone()));

    let decision = canvas.open_directory(
        &mut cache,
        downloads.clone(),
        TreemapListingPolicy::RefreshFromDisk,
    );

    assert_eq!(
        decision,
        TreemapScanDecision::ScanRequired,
        "Scan Current, Cmd+R and the refresh after an operation must always walk the disk"
    );
    assert!(
        Arc::ptr_eq(&canvas.items.entries, &walked.entries),
        "refreshing the directory that is shown keeps its listing instead of flickering empty"
    );
    assert!(
        cache.get(&downloads).is_some(),
        "a refresh replaces the listing when it lands, not when it starts"
    );
}

#[test]
fn an_explicit_scan_of_another_directory_never_shows_the_previous_listing() {
    let mut cache = TreemapSessionCache::default();
    let home = PathBuf::from(HOME);
    // The session already has a listing for the destination, and Scan Home must ignore it.
    let epoch = cache.epoch();
    let walked_home = listing(&[("Downloads", 4_000)]);
    assert_eq!(
        cache.store_walk(epoch, home.clone(), walked_home),
        TreemapStoreOutcome::Retained
    );

    let mut canvas = canvas_at(&dir("Downloads/Installers"));
    canvas.breadcrumbs = vec![home.clone(), dir("Downloads"), dir("Downloads/Installers")];
    let old = listing(&[("Big.dmg", 9_000)]);
    assert!(canvas.adopt_listing(&dir("Downloads/Installers"), old));
    canvas.hovered_item = Some(hovered_item());
    canvas.pinned_item = Some(pinned());

    let decision = canvas.open_directory(
        &mut cache,
        home.clone(),
        TreemapListingPolicy::RefreshFromDisk,
    );

    assert_eq!(
        decision,
        TreemapScanDecision::ScanRequired,
        "an explicit request for another directory must walk it instead of reusing a listing"
    );
    assert!(
        canvas.items.is_empty(),
        "Scan Home must not leave the previous directory's data under the new breadcrumb"
    );
    assert!(!canvas.has_scanned);
    assert!(
        canvas.hovered_item.is_none(),
        "the hovered item belonged to the directory that was left"
    );
    assert!(
        canvas.pinned_item.is_none(),
        "the selection belonged to the directory that was left, so it cannot stay the action target"
    );
    assert_eq!(canvas.breadcrumbs, vec![home]);
}

#[test]
fn navigating_to_a_directory_that_was_never_walked_drops_the_previous_listing() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&downloads);
    canvas.breadcrumbs = vec![PathBuf::from(HOME), downloads.clone()];
    assert!(canvas.adopt_listing(&downloads, listing(&[("Installers", 4_000)])));
    canvas.hovered_item = Some(hovered_item());
    canvas.pinned_item = Some(pinned());

    let unknown = dir("Downloads/Installers");
    let decision = canvas.open_directory(
        &mut cache,
        unknown.clone(),
        TreemapListingPolicy::ReuseSession,
    );

    assert_eq!(decision, TreemapScanDecision::ScanRequired);
    assert!(
        canvas.items.is_empty(),
        "a walk of the new directory cannot fail into the previous directory's data"
    );
    assert!(!canvas.has_scanned);
    assert!(canvas.hovered_item.is_none());
    assert!(
        canvas.pinned_item.is_none(),
        "a selection from the previous directory must not become an action target here"
    );
    assert_eq!(
        canvas.breadcrumbs,
        vec![PathBuf::from(HOME), downloads, unknown]
    );
}

#[test]
fn a_walk_of_another_directory_is_never_painted() {
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&downloads);
    let movies = listing(&[("Music", 9_000)]);

    assert!(
        !canvas.adopt_listing(&dir("Movies"), movies.clone()),
        "a result for a directory the canvas no longer shows must not be painted"
    );
    assert!(canvas.items.is_empty());
    assert!(!canvas.has_scanned);

    assert!(canvas.adopt_listing(&downloads, movies.clone()));
    assert!(Arc::ptr_eq(&canvas.items.entries, &movies.entries));
}

#[test]
fn breadcrumbs_follow_the_directory_that_is_shown() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&dir("Downloads/Installers"));
    canvas.breadcrumbs = vec![
        PathBuf::from(HOME),
        downloads.clone(),
        dir("Downloads/Installers"),
    ];
    let epoch = cache.epoch();
    let listing = listing(&[("Build", 700)]);
    assert_eq!(
        cache.store_walk(epoch, downloads.clone(), listing.clone()),
        TreemapStoreOutcome::Retained
    );

    let decision = canvas.open_directory(
        &mut cache,
        downloads.clone(),
        TreemapListingPolicy::ReuseSession,
    );
    assert_eq!(decision, TreemapScanDecision::Reused);
    assert_eq!(
        canvas.breadcrumbs,
        vec![PathBuf::from(HOME), downloads.clone()],
        "coming back must truncate the breadcrumb instead of appending"
    );

    let build = dir("Downloads/Build");
    let decision = canvas.open_directory(
        &mut cache,
        build.clone(),
        TreemapListingPolicy::ReuseSession,
    );
    assert_eq!(decision, TreemapScanDecision::ScanRequired);
    assert_eq!(
        canvas.breadcrumbs,
        vec![PathBuf::from(HOME), downloads, build],
        "drilling into a new directory appends one crumb"
    );
}

#[test]
fn the_cache_keeps_a_bounded_number_of_directories() {
    let mut cache = TreemapSessionCache::default();
    let epoch = cache.epoch();
    for index in 0..TREEMAP_CACHE_CAPACITY {
        assert_eq!(
            cache.store_walk(epoch, dir(&format!("dir-{index}")), listing(&[("data", 1)])),
            TreemapStoreOutcome::Retained
        );
    }
    assert_eq!(cache.len(), TREEMAP_CACHE_CAPACITY);

    // Showing the oldest directory again makes the second oldest the next victim.
    assert!(cache.get(&dir("dir-0")).is_some());
    assert_eq!(
        cache.store_walk(epoch, dir("overflow"), listing(&[("data", 1)])),
        TreemapStoreOutcome::Retained
    );

    assert_eq!(
        cache.len(),
        TREEMAP_CACHE_CAPACITY,
        "the cache must never exceed its bound"
    );
    assert!(
        cache.get(&dir("dir-0")).is_some(),
        "a recently shown directory survives eviction"
    );
    assert!(
        cache.get(&dir("dir-1")).is_none(),
        "the least recently used directory is evicted first"
    );
    assert!(cache.get(&dir("overflow")).is_some());
}

#[test]
fn a_completed_operation_drops_every_listing() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let epoch = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch, downloads.clone(), listing(&[("Installers", 4_000)])),
        TreemapStoreOutcome::Retained
    );

    cache.invalidate();

    assert!(cache.is_empty(), "a mutation invalidates every directory");
    assert!(cache.get(&downloads).is_none());
    assert_eq!(cache.retained_nodes(), 0);
    assert_ne!(cache.epoch(), epoch, "invalidation starts a new epoch");
}

#[test]
fn a_walk_that_started_before_an_operation_is_never_retained() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let started = cache.epoch();

    cache.invalidate();

    assert_eq!(
        cache.store_walk(
            started,
            downloads.clone(),
            listing(&[("Installers", 4_000)])
        ),
        TreemapStoreOutcome::StaleEpoch,
        "a walk from before the operation describes storage that operation changed"
    );
    assert!(cache.is_empty());

    // The walk that replaces it starts in the new epoch and is retained like any other.
    let restarted = cache.epoch();
    assert_eq!(
        cache.store_walk(restarted, downloads.clone(), listing(&[("Installers", 0)])),
        TreemapStoreOutcome::Retained
    );
    assert!(cache.get(&downloads).is_some());
}

#[test]
fn an_unfinished_listing_is_painted_but_never_retained() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let epoch = cache.epoch();
    let mut immediate = listing(&[("Installers", 0)]);
    immediate.complete = false;
    immediate.entries = Arc::new(vec![entry(
        "Installers",
        0,
        true,
        MeasurementState::Pending,
    )]);

    assert_eq!(
        cache.store_walk(epoch, downloads.clone(), immediate.clone()),
        TreemapStoreOutcome::Unfinished,
        "a subtotal is not the session's answer for the directory"
    );
    assert!(cache.is_empty());

    let mut canvas = canvas_at(&downloads);
    assert!(
        canvas.adopt_progress_listing(&downloads, immediate.clone()),
        "the immediate listing is painted for the walk that produced it"
    );
    assert!(canvas.items.is_measuring());
    assert_eq!(canvas.items.len(), 1);
}

#[test]
fn a_listing_wider_than_the_cache_retains_is_shown_but_not_kept() {
    let mut cache = TreemapSessionCache::default();
    let epoch = cache.epoch();
    let wide = wide_listing(TREEMAP_MAX_LISTING_NODES + 1);

    assert_eq!(
        cache.store_walk(epoch, dir("Wide"), wide.clone()),
        TreemapStoreOutcome::TooWide,
        "one very wide directory must not be retained"
    );
    assert!(cache.is_empty());
    assert_eq!(cache.retained_nodes(), 0);

    // The canvas still paints the walk that produced it.
    let mut canvas = canvas_at(&dir("Wide"));
    assert!(canvas.adopt_listing(&dir("Wide"), wide.clone()));
    assert_eq!(
        canvas.items.len(),
        TREEMAP_MAX_LISTING_NODES + 1,
        "skipping retention must not truncate what the canvas draws"
    );

    // A smaller listing for a directory that later grows past the bound replaces the old copy
    // instead of leaving an out-of-date one behind.
    assert_eq!(
        cache.store_walk(epoch, dir("Growing"), listing(&[("small", 1)])),
        TreemapStoreOutcome::Retained
    );
    assert_eq!(
        cache.store_walk(epoch, dir("Growing"), wide.clone()),
        TreemapStoreOutcome::TooWide
    );
    assert!(
        cache.get(&dir("Growing")).is_none(),
        "the retained listing described a directory that now has more children"
    );
}

#[test]
fn the_cache_bounds_the_entries_it_retains() {
    let mut cache = TreemapSessionCache::default();
    let epoch = cache.epoch();
    let wide = wide_listing(TREEMAP_MAX_LISTING_NODES);
    let fitting = TREEMAP_MAX_RETAINED_NODES / TREEMAP_MAX_LISTING_NODES;
    assert!(
        fitting < TREEMAP_CACHE_CAPACITY,
        "this regression only proves something while the entry budget bites before the entry bound"
    );

    for index in 0..=fitting {
        assert_eq!(
            cache.store_walk(epoch, dir(&format!("wide-{index}")), wide.clone()),
            TreemapStoreOutcome::Retained
        );
        assert!(
            cache.retained_nodes() <= TREEMAP_MAX_RETAINED_NODES,
            "retaining {} entries must stop at the budget",
            cache.retained_nodes()
        );
    }

    assert_eq!(cache.len(), fitting);
    assert!(
        cache.get(&dir("wide-0")).is_none(),
        "the least recently walked directory goes when the entry budget is reached"
    );
    assert!(cache.get(&dir(&format!("wide-{fitting}"))).is_some());
}

#[test]
fn an_operation_on_another_tab_clears_the_canvas_and_walks_it_again_on_return() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let walked = listing(&[("Installers", 4_000), ("Archive.zip", 2_500)]);
    let epoch = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch, downloads.clone(), walked.clone()),
        TreemapStoreOutcome::Retained
    );
    let mut canvas = canvas_at(&downloads);
    assert!(canvas.adopt_listing(&downloads, walked.clone()));
    canvas.hovered_item = Some(hovered_item());
    canvas.pinned_item = Some(pinned());

    // The user left for History and a restore completed there: the cache drops its listing, and the
    // listing the canvas still holds in its own `Arc` has to go with it.
    cache.invalidate();
    canvas.invalidate();

    assert!(
        canvas.items.is_empty(),
        "pre-restore data must not stay on a canvas that is shown again"
    );
    assert!(
        canvas.hovered_item.is_none(),
        "the hover was part of that data"
    );
    assert!(
        canvas.pinned_item.is_none(),
        "a selection of pre-operation data must not survive the operation that dated it"
    );
    assert!(!canvas.has_scanned);
    assert_eq!(
        canvas.take_entry_refresh(),
        Some(downloads.clone()),
        "the canvas must remember that its directory has to be walked again"
    );

    // Coming back to the tab: the app takes the pending refresh and walks the directory from disk.
    assert_eq!(canvas.current_path, downloads);
    let decision = canvas.open_directory(
        &mut cache,
        downloads.clone(),
        TreemapListingPolicy::RefreshFromDisk,
    );
    assert_eq!(
        decision,
        TreemapScanDecision::ScanRequired,
        "returning to the tab must start a walk instead of painting nothing"
    );
    assert_eq!(
        canvas.take_entry_refresh(),
        None,
        "one entry must start one walk, not one per frame"
    );
}

#[test]
fn a_walk_in_flight_when_an_operation_completes_is_walked_again_on_return() {
    let downloads = dir("Downloads");
    let mut cache = TreemapSessionCache::default();
    let mut canvas = canvas_at(&downloads);
    canvas.is_scanning = true;

    cache.invalidate();
    canvas.invalidate();

    assert!(canvas.items.is_empty());
    assert!(
        canvas.is_scanning,
        "the walk in flight is still the app's business; only its result will be refused"
    );
    assert_eq!(
        canvas.take_entry_refresh(),
        Some(downloads),
        "a walk that predates the operation must not be the last word for the directory"
    );
}

#[test]
fn a_canvas_that_was_never_used_is_not_walked_by_an_operation_on_another_tab() {
    let mut cache = TreemapSessionCache::default();
    let mut canvas = TreemapViewState::default();

    cache.invalidate();
    canvas.invalidate();

    assert!(
        canvas.take_entry_refresh().is_none(),
        "first entering the tab must stay a manual choice, never a reaction to another tab"
    );
    assert!(canvas.items.is_empty());
    assert!(!canvas.has_scanned);
}

#[test]
fn a_painted_walk_settles_the_entry_refresh() {
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&downloads);
    assert!(canvas.adopt_listing(&downloads, listing(&[("Installers", 4_000)])));

    // An operation completes while the user is on another tab.
    canvas.invalidate();
    assert_eq!(canvas.take_entry_refresh(), Some(downloads.clone()));

    // Coming back, a walk of the same directory lands: adopting it is exactly what the pending
    // refresh asked for, so it must not start a second walk for that directory.
    assert!(canvas.adopt_listing(&downloads, listing(&[("Installers", 0)])));
    assert_eq!(
        canvas.take_entry_refresh(),
        None,
        "the painted listing is already the current one"
    );
}

#[test]
fn a_new_listing_of_the_shown_directory_clears_the_selection() {
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&downloads);
    assert!(canvas.adopt_listing(&downloads, listing(&[("Installers", 4_000)])));
    canvas.hovered_item = Some(hovered_item());
    canvas.pinned_item = Some(pinned());

    // The directory is walked again and the fresh listing replaces the one the selection was made
    // in, so the selected entry is no longer known to be the entry the canvas shows.
    assert!(canvas.adopt_listing(&downloads, listing(&[("Installers", 0)])));

    assert!(
        canvas.pinned_item.is_none(),
        "the selection belonged to the listing that was replaced"
    );
    assert!(canvas.hovered_item.is_none());
}

#[test]
fn progressive_updates_match_rows_by_path_reorder_them_and_keep_the_selection() {
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&downloads);
    let mut immediate = TreemapListing {
        entries: Arc::new(vec![
            entry("Archive.zip", 1_000, false, MeasurementState::Complete),
            entry("Installers", 0, true, MeasurementState::Pending),
            entry("Library", 0, true, MeasurementState::Pending),
        ]),
        issues: Arc::new(Vec::new()),
        complete: false,
        walk_failed: false,
        path_index: Default::default(),
    };
    let mut first = immediate.clone();
    first.complete = true;
    assert!(canvas.adopt_listing(&downloads, first));
    assert!(canvas.adopt_progress_listing(&downloads, std::mem::take(&mut immediate)));
    canvas.pinned_item = Some(TreemapRect {
        name: "Installers".into(),
        path: dir("Installers"),
        ..hovered_item()
    });
    let selected = canvas
        .pinned_item
        .as_ref()
        .map(|rect| rect.path.clone())
        .expect("selection");

    assert!(canvas.apply_measurements(
        &downloads,
        &[
            EntryMeasurement {
                path: dir("Installers"),
                bytes: 900_000,
                state: MeasurementState::Complete,
            },
            EntryMeasurement {
                path: dir("Library"),
                bytes: 0,
                state: MeasurementState::Unavailable,
            },
            EntryMeasurement {
                path: dir("Vanished"),
                bytes: 9,
                state: MeasurementState::Complete,
            },
        ],
    ));
    canvas.sort_listing();

    assert_eq!(
        canvas
            .items
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Installers", "Archive.zip", "Library"],
        "a completed folder is ranked by its measured bytes; an unavailable one stays last"
    );
    assert_eq!(
        canvas.items[0].state,
        MeasurementState::Complete,
        "the update reached the row its exact path named"
    );
    assert_eq!(
        canvas.items[2].state,
        MeasurementState::Unavailable,
        "an update for an entry the listing does not hold is ignored"
    );
    assert_eq!(
        canvas.pinned_item.as_ref().map(|rect| rect.path.clone()),
        Some(selected),
        "the selection names an exact path and survives the reordering"
    );
}

#[test]
fn measurements_for_another_directory_are_ignored() {
    let downloads = dir("Downloads");
    let mut canvas = canvas_at(&downloads);
    assert!(canvas.adopt_progress_listing(
        &downloads,
        TreemapListing {
            entries: Arc::new(vec![entry(
                "Installers",
                0,
                true,
                MeasurementState::Pending
            )]),
            issues: Arc::new(Vec::new()),
            complete: false,
            walk_failed: false,
            path_index: Default::default(),
        }
    ));
    let pinned = pinned();
    canvas.pinned_item = Some(pinned.clone());

    assert!(
        !canvas.apply_measurements(
            &dir("Movies"),
            &[EntryMeasurement {
                path: dir("Installers"),
                bytes: 10,
                state: MeasurementState::Complete,
            }],
        ),
        "a row update for a directory the canvas left must not reach the listing"
    );
    assert_eq!(canvas.items[0].state, MeasurementState::Pending);
    assert!(canvas.pinned_item.is_some());
}

#[test]
fn a_listing_keeps_zero_pending_and_unavailable_directories_navigable() {
    let listing = listing_from_directory(DirectoryListing {
        root_path: PathBuf::from(HOME),
        anchor: Default::default(),
        entries: vec![
            entry("Empty", 0, true, MeasurementState::Complete),
            entry("Closed", 0, true, MeasurementState::Unavailable),
            entry("Measuring", 0, true, MeasurementState::Pending),
            entry("File.bin", 10, false, MeasurementState::Complete),
        ],
        issues: vec![format!("{HOME}/Closed: Permission denied")],
        observed: Vec::new(),
        complete: false,
    });

    assert_eq!(listing.len(), 4);
    assert!(listing.is_measuring());
    assert!(listing.is_partial());
    let zero_and_unfinished = listing
        .iter()
        .filter(|entry| entry.bytes == 0)
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        zero_and_unfinished,
        vec!["Empty", "Measuring", "Closed"],
        "zero-byte, unavailable and pending folders all stay in the listing so they can be opened, \
         in the display ranking the canvas paints: measured rows, then pending, then unavailable"
    );
}

#[test]
fn a_burst_of_measurements_reaches_every_exact_row_and_survives_a_reorder() {
    let entries = (0..1_000)
        .map(|index| {
            entry(
                &format!("burst-{index:04}"),
                0,
                true,
                MeasurementState::Pending,
            )
        })
        .collect::<Vec<_>>();
    let mut listing = TreemapListing::from_parts(entries, Vec::new(), false);
    let updates = (0..1_000)
        .map(|index| EntryMeasurement {
            path: dir(&format!("burst-{index:04}")),
            bytes: index as u64 + 1,
            state: MeasurementState::Complete,
        })
        .collect::<Vec<_>>();

    assert!(listing.apply_measurements(&updates));
    assert!(
        listing
            .iter()
            .all(|item| item.state == MeasurementState::Complete),
        "every row in a coalesced burst must be matched by its exact path"
    );

    // Sorting reorders the rows; a later batch must still find them by path.
    listing.sort_for_display();
    let late = EntryMeasurement {
        path: dir("burst-0000"),
        bytes: 9_999,
        state: MeasurementState::Complete,
    };
    assert!(listing.apply_measurements(&[late]));
    assert!(
        listing
            .iter()
            .any(|item| item.path == dir("burst-0000") && item.bytes == 9_999),
        "the exact-path index must be rebuilt when the listing is re-ranked"
    );
}

#[test]
fn a_terminal_failure_settles_pending_rows_as_unavailable() {
    let mut listing = TreemapListing::from_parts(
        vec![
            entry("Measured", 4_000, false, MeasurementState::Complete),
            entry("Pending", 0, true, MeasurementState::Pending),
        ],
        Vec::new(),
        false,
    );

    listing.settle_failure();

    assert!(!listing.is_measuring());
    assert!(
        listing
            .iter()
            .all(|item| item.state != MeasurementState::Pending),
        "no row may keep claiming it is still being measured after the walk stopped"
    );
    assert!(listing.is_partial());
}

#[test]
fn a_cached_zero_directory_is_reused_so_opening_it_never_needs_another_walk() {
    let mut cache = TreemapSessionCache::default();
    let mut canvas = canvas_at(Path::new(HOME));
    let empty = dir("Empty");
    let walked = listing_from_directory(DirectoryListing {
        root_path: empty.clone(),
        anchor: Default::default(),
        entries: vec![entry("Nested", 0, true, MeasurementState::Complete)],
        issues: Vec::new(),
        observed: Vec::new(),
        complete: true,
    });
    let epoch = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch, empty.clone(), walked.clone()),
        TreemapStoreOutcome::Retained
    );

    assert_eq!(
        canvas.open_directory(&mut cache, empty, TreemapListingPolicy::ReuseSession),
        TreemapScanDecision::Reused,
        "a folder with zero bytes was still measured and must be reused"
    );
    assert!(canvas
        .items
        .iter()
        .any(|entry| entry.is_dir && entry.bytes == 0));
}

#[test]
fn removing_a_cached_entry_updates_parent_and_ancestors_without_rescanning() {
    let mut cache = TreemapSessionCache::default();
    let home = PathBuf::from(HOME);
    let downloads = dir("Downloads");
    let pictures = dir("Pictures");
    let trash = dir(".Trash");
    let target = dir("Downloads/Huge.dmg");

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
                bytes: 500,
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
                name: "Huge.dmg".into(),
                path: target.clone(),
                bytes: 4_000,
                is_dir: false,
                state: MeasurementState::Complete,
            },
            DirectoryEntry {
                name: "Keep.iso".into(),
                path: dir("Downloads/Keep.iso"),
                bytes: 6_000,
                is_dir: false,
                state: MeasurementState::Complete,
            },
        ],
        Vec::new(),
        true,
    );
    let pictures_listing = listing(&[("Vacation", 2_000)]);
    let trash_listing = TreemapListing::from_parts(
        vec![DirectoryEntry {
            name: "Old.zip".into(),
            path: dir(".Trash/Old.zip"),
            bytes: 500,
            is_dir: false,
            state: MeasurementState::Complete,
        }],
        Vec::new(),
        true,
    );

    let epoch0 = cache.epoch();
    assert_eq!(
        cache.store_walk(epoch0, home.clone(), home_listing),
        TreemapStoreOutcome::Retained
    );
    assert_eq!(
        cache.store_walk(epoch0, downloads.clone(), downloads_listing),
        TreemapStoreOutcome::Retained
    );
    assert_eq!(
        cache.store_walk(epoch0, pictures.clone(), pictures_listing),
        TreemapStoreOutcome::Retained
    );
    assert_eq!(
        cache.store_walk(epoch0, trash.clone(), trash_listing),
        TreemapStoreOutcome::Retained
    );

    let resolved = cache.apply_removed_entries(
        &[RemovedEntryRecord {
            path: target.clone(),
            bytes: 4_000,
            moved_to_trash: true,
        }],
        Some(&trash),
        &HashMap::new(),
    );

    assert_ne!(cache.epoch(), epoch0, "patching must still bump the epoch");
    assert_eq!(resolved.get(&target), Some(&Some(4_000)));

    let updated_downloads = cache
        .get(&downloads)
        .expect("direct parent stays cached without the removed item");
    assert_eq!(updated_downloads.len(), 1);
    assert_eq!(updated_downloads[0].name, "Keep.iso");

    let updated_home = cache
        .get(&home)
        .expect("ancestor listing updates child + .Trash bytes");
    assert_eq!(
        updated_home
            .iter()
            .find(|e| e.path == downloads)
            .expect("Downloads")
            .bytes,
        6_000
    );
    assert_eq!(
        updated_home
            .iter()
            .find(|e| e.path == trash)
            .expect(".Trash")
            .bytes,
        4_500
    );

    assert!(
        cache.get(&pictures).is_some(),
        "unrelated sibling directory must remain cached"
    );
    assert!(
        cache.get(&trash).is_none(),
        "a cached .Trash listing must be evicted after receiving a trashed item"
    );
    // Home (2) + Downloads (1) + Pictures (1) = 4 retained nodes.
    assert_eq!(cache.retained_nodes(), 4);
}

#[test]
fn removing_a_directory_evicts_cached_descendants_and_updates_parent() {
    let mut cache = TreemapSessionCache::default();
    let downloads = dir("Downloads");
    let old_dir = dir("Downloads/OldDir");
    let sub_dir = dir("Downloads/OldDir/Sub");

    let epoch = cache.epoch();
    let _ = cache.store_walk(
        epoch,
        downloads.clone(),
        TreemapListing::from_parts(
            vec![
                DirectoryEntry {
                    name: "OldDir".into(),
                    path: old_dir.clone(),
                    bytes: 3_000,
                    is_dir: true,
                    state: MeasurementState::Complete,
                },
                DirectoryEntry {
                    name: "Other".into(),
                    path: dir("Downloads/Other"),
                    bytes: 1_000,
                    is_dir: false,
                    state: MeasurementState::Complete,
                },
            ],
            Vec::new(),
            true,
        ),
    );
    let _ = cache.store_walk(
        epoch,
        old_dir.clone(),
        TreemapListing::from_parts(
            vec![DirectoryEntry {
                name: "Sub".into(),
                path: sub_dir.clone(),
                bytes: 3_000,
                is_dir: true,
                state: MeasurementState::Complete,
            }],
            Vec::new(),
            true,
        ),
    );
    let _ = cache.store_walk(
        epoch,
        sub_dir.clone(),
        TreemapListing::from_parts(
            vec![DirectoryEntry {
                name: "blob.bin".into(),
                path: dir("Downloads/OldDir/Sub/blob.bin"),
                bytes: 3_000,
                is_dir: false,
                state: MeasurementState::Complete,
            }],
            Vec::new(),
            true,
        ),
    );

    cache.apply_removed_entries(
        &[RemovedEntryRecord {
            path: old_dir.clone(),
            bytes: 3_000,
            moved_to_trash: true,
        }],
        Some(&dir(".Trash")),
        &HashMap::new(),
    );

    assert!(cache.get(&old_dir).is_none());
    assert!(cache.get(&sub_dir).is_none());
    let updated_downloads = cache.get(&downloads).expect("parent stays cached");
    assert_eq!(updated_downloads.len(), 1);
    assert_eq!(updated_downloads[0].name, "Other");
    assert_eq!(cache.retained_nodes(), 1);
}

#[test]
fn removing_directly_inside_home_updates_trash_sibling_and_fails_closed_if_trash_missing() {
    let mut cache = TreemapSessionCache::default();
    let home = PathBuf::from(HOME);
    let trash = dir(".Trash");
    let target = dir("RootDump.tar");

    // Case 1: .Trash is Complete in Home -> target removed, .Trash incremented.
    let epoch = cache.epoch();
    let _ = cache.store_walk(
        epoch,
        home.clone(),
        TreemapListing::from_parts(
            vec![
                DirectoryEntry {
                    name: "RootDump.tar".into(),
                    path: target.clone(),
                    bytes: 2_000,
                    is_dir: false,
                    state: MeasurementState::Complete,
                },
                DirectoryEntry {
                    name: ".Trash".into(),
                    path: trash.clone(),
                    bytes: 100,
                    is_dir: true,
                    state: MeasurementState::Complete,
                },
            ],
            Vec::new(),
            true,
        ),
    );
    cache.apply_removed_entries(
        &[RemovedEntryRecord {
            path: target.clone(),
            bytes: 2_000,
            moved_to_trash: true,
        }],
        Some(&trash),
        &HashMap::new(),
    );
    let patched = cache.get(&home).expect("home remains cached");
    assert_eq!(patched.len(), 1);
    assert_eq!(patched[0].path, trash);
    assert_eq!(patched[0].bytes, 2_100);

    // Case 2: .Trash is Unavailable -> target removed, .Trash stays Unavailable without eviction.
    let _ = cache.store_walk(
        cache.epoch(),
        home.clone(),
        TreemapListing::from_parts(
            vec![
                DirectoryEntry {
                    name: "RootDump.tar".into(),
                    path: target.clone(),
                    bytes: 2_000,
                    is_dir: false,
                    state: MeasurementState::Complete,
                },
                DirectoryEntry {
                    name: ".Trash".into(),
                    path: trash.clone(),
                    bytes: 0,
                    is_dir: true,
                    state: MeasurementState::Unavailable,
                },
            ],
            Vec::new(),
            true,
        ),
    );
    cache.apply_removed_entries(
        &[RemovedEntryRecord {
            path: target.clone(),
            bytes: 2_000,
            moved_to_trash: true,
        }],
        Some(&trash),
        &HashMap::new(),
    );
    let patched = cache.get(&home).expect("home remains cached");
    assert_eq!(patched.len(), 1);
    assert_eq!(patched[0].state, MeasurementState::Unavailable);

    // Case 3: .Trash does not exist in Home listing -> fails closed and evicts Home.
    let _ = cache.store_walk(
        cache.epoch(),
        home.clone(),
        TreemapListing::from_parts(
            vec![DirectoryEntry {
                name: "RootDump.tar".into(),
                path: target.clone(),
                bytes: 2_000,
                is_dir: false,
                state: MeasurementState::Complete,
            }],
            Vec::new(),
            true,
        ),
    );
    cache.apply_removed_entries(
        &[RemovedEntryRecord {
            path: target,
            bytes: 2_000,
            moved_to_trash: true,
        }],
        Some(&trash),
        &HashMap::new(),
    );
    assert!(cache.get(&home).is_none());
}

#[test]
fn removing_a_partial_or_unmatched_entry_fails_closed_by_evicting() {
    let mut cache = TreemapSessionCache::default();
    let home = PathBuf::from(HOME);
    let downloads = dir("Downloads");
    let unrelated = dir("Movies");
    let target = dir("Downloads/PartialFolder");

    let epoch = cache.epoch();
    let _ = cache.store_walk(
        epoch,
        home.clone(),
        TreemapListing::from_parts(
            vec![
                DirectoryEntry {
                    name: "Downloads".into(),
                    path: downloads.clone(),
                    bytes: 5_000,
                    is_dir: true,
                    state: MeasurementState::Complete,
                },
                DirectoryEntry {
                    name: ".Trash".into(),
                    path: dir(".Trash"),
                    bytes: 0,
                    is_dir: true,
                    state: MeasurementState::Complete,
                },
            ],
            Vec::new(),
            true,
        ),
    );
    let _ = cache.store_walk(
        epoch,
        downloads.clone(),
        TreemapListing::from_parts(
            vec![DirectoryEntry {
                name: "PartialFolder".into(),
                path: target.clone(),
                bytes: 5_000,
                is_dir: true,
                state: MeasurementState::Partial,
            }],
            vec!["unreadable child".into()],
            true,
        ),
    );
    let _ = cache.store_walk(epoch, unrelated.clone(), listing(&[("Film.mp4", 9_000)]));

    cache.apply_removed_entries(
        &[RemovedEntryRecord {
            path: target,
            bytes: 5_000,
            moved_to_trash: true,
        }],
        Some(&dir(".Trash")),
        &HashMap::new(),
    );

    assert!(
        cache.get(&downloads).is_none(),
        "removing a Partial entry must evict its parent listing instead of leaving stale issues"
    );
    assert!(
        cache.get(&home).is_none(),
        "ancestors must evict when the direct parent listing could not resolve exact bytes"
    );
    assert!(
        cache.get(&unrelated).is_some(),
        "unrelated cached listings must remain intact"
    );
}

#[test]
fn canvas_patch_removes_entry_clears_selection_and_avoids_rescan() {
    let downloads = dir("Downloads");
    let target = dir("Downloads/Installers");
    let mut canvas = canvas_at(&downloads);
    canvas.breadcrumbs = vec![PathBuf::from(HOME), downloads.clone()];
    let walked = TreemapListing::from_parts(
        vec![
            DirectoryEntry {
                name: "Installers".into(),
                path: target.clone(),
                bytes: 4_000,
                is_dir: true,
                state: MeasurementState::Complete,
            },
            DirectoryEntry {
                name: "Notes.txt".into(),
                path: dir("Downloads/Notes.txt"),
                bytes: 1_000,
                is_dir: false,
                state: MeasurementState::Complete,
            },
        ],
        Vec::new(),
        true,
    );
    assert!(canvas.adopt_listing(&downloads, walked));
    canvas.hovered_item = Some(hovered_item());
    canvas.pinned_item = Some(pinned());

    let mut resolved = HashMap::new();
    resolved.insert(target.clone(), Some(4_000));
    let stayed_valid = canvas.apply_removed_entries(
        &[RemovedEntryRecord {
            path: target,
            bytes: 4_000,
            moved_to_trash: true,
        }],
        Some(&dir(".Trash")),
        &resolved,
    );

    assert!(stayed_valid);
    assert!(canvas.has_scanned);
    assert!(!canvas.pending_refresh);
    assert!(canvas.hovered_item.is_none());
    assert!(canvas.pinned_item.is_none());
    assert_eq!(canvas.items.len(), 1);
    assert_eq!(canvas.items[0].name, "Notes.txt");
}
