//! RAM-only session cache of Storage Treemap listings.
//!
//! Walking a directory tree is the expensive part of the treemap, and a user who drills into a
//! folder and comes back with the breadcrumbs expects the folder to be there again. This module
//! keeps the listings the canvas already walked so ordinary navigation can reuse them.
//!
//! Only a finished measurement is retained: the immediate listing is painted while its directory
//! sizes are still pending, but it is never stored as the session's answer for the directory. A
//! partial listing is finished too — an unreadable descendant is a fact about the disk — and is
//! retained with its issues.
//!
//! The cache holds no authorization, no review plan and no token, and it never shortens a walk the
//! user asked for: an explicit `Scan Current`, `Scan Home`, Cmd+R or the refresh after an operation
//! always walks the disk again. Nothing is persisted — every entry dies with the process — and any
//! operation that completed drops the whole cache, including the walks that were already in flight
//! when it did.
//!
//! Retention is bounded twice over: by how many directories are kept, and by how many entries those
//! directories hold together. A listing wider than one entry may retain is shown for the walk that
//! produced it but never kept.

use macmaid_core::analyzer::{
    sort_entries_for_display, DirectoryEntry, DirectoryListing, EntryMeasurement, MeasurementState,
};
use std::collections::HashMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;
/// How many directories one session keeps.
///
/// A listing holds only the immediate children of its directory — the entries the canvas draws,
/// each carrying the recursive bytes measured for it — never the subtrees they were walked
/// through, so entries stay proportional to one directory rather than to the whole disk. The bound
/// then keeps a long drill-down walk from retaining every directory it passed through.
pub const TREEMAP_CACHE_CAPACITY: usize = 24;

/// The most children one retained listing may hold.
///
/// The canvas draws at most 400 rectangles before aggregating the tail, so a directory wider than
/// this is unusual. It still paints in full for the walk that produced it; only retention is
/// refused, which keeps one very wide folder from pinning the memory this session may use.
pub const TREEMAP_MAX_LISTING_NODES: usize = 512;

/// The most children the cache retains, summed over every retained directory.
///
/// Counting entries instead of directories is what bounds memory: child names and paths are the
/// weight a listing carries, and a directory's width is not correlated with how many directories
/// the user visited.
pub const TREEMAP_MAX_RETAINED_NODES: usize = 4_096;

const _: () = assert!(TREEMAP_MAX_RETAINED_NODES >= TREEMAP_MAX_LISTING_NODES);

/// One directory's listing, shared between the cache and the canvas. `Arc` keeps a cache hit a
/// pointer copy instead of a deep copy of the entries.
///
/// `complete` is false while directory sizes are still being measured. `issues` carries every
/// descendant failure the measurement reported, so a partial listing is visibly partial rather
/// than an exact-looking number. Entries keep the exact path they were enumerated from; actions
/// use that path and never rebuild one from a label.
#[derive(Clone, Debug, Default)]
pub struct TreemapListing {
    pub entries: Arc<Vec<DirectoryEntry>>,
    pub issues: Arc<Vec<String>>,
    pub complete: bool,
    /// True when the walk that was measuring this listing ended in an error.
    ///
    /// The rows the walk reached are still on screen, but the listing is not the directory's exact
    /// answer: the walk stopped before it could prove the rest. A listing with no pending row is
    /// still marked this way, so a directory whose refresh detected a change cannot be painted as
    /// an exact empty folder once the error banner is dismissed.
    pub walk_failed: bool,
    /// Exact path to row position, so a burst of measurements never scans the whole listing once
    /// per row. The type keeps it in step with `entries`; `apply_measurements` rebuilds it when a
    /// caller constructed the listing without one.
    pub path_index: HashMap<PathBuf, usize>,
}

impl TreemapListing {
    /// A listing with its exact-path index built and its rows ranked for display.
    ///
    /// Rows are ranked once, here, so a repaint never sorts the listing: the tile selection, the
    /// fallback list and the header all read the order this leaves behind.
    pub fn from_parts(entries: Vec<DirectoryEntry>, issues: Vec<String>, complete: bool) -> Self {
        let mut listing = Self {
            entries: Arc::new(entries),
            issues: Arc::new(issues),
            complete,
            walk_failed: false,
            path_index: HashMap::new(),
        };
        listing.sort_for_display();
        listing
    }

    /// True while at least one directory size is still being measured.
    pub fn is_measuring(&self) -> bool {
        !self.complete
    }

    /// True when the drawn total is not the directory's exact size.
    pub fn is_partial(&self) -> bool {
        self.walk_failed
            || !self.issues.is_empty()
            || self.entries.iter().any(|entry| {
                matches!(
                    entry.state,
                    MeasurementState::Partial | MeasurementState::Unavailable
                )
            })
    }

    /// Apply the rows a measurement published, matching each by its exact path.
    ///
    /// A row is never matched by index: the canvas sorts entries as their sizes land, so only the
    /// path an update carries identifies the row it belongs to. An update for an entry the listing
    /// no longer holds — the walk moved on, or another listing replaced this one — is ignored.
    /// Returns whether any row changed.
    pub fn apply_measurements(&mut self, updates: &[EntryMeasurement]) -> bool {
        if self.path_index.len() != self.entries.len() {
            self.rebuild_index();
        }
        let entries = Arc::make_mut(&mut self.entries);
        let mut changed = false;
        for update in updates {
            let Some(index) = self.path_index.get(&update.path).copied() else {
                continue;
            };
            let Some(entry) = entries.get_mut(index) else {
                continue;
            };
            if entry.bytes == update.bytes && entry.state == update.state {
                continue;
            }
            entry.bytes = update.bytes;
            entry.state = update.state;
            changed = true;
        }
        changed
    }

    /// Re-rank the entries the way the canvas draws them: measured first and largest first, the
    /// remaining states visibly apart. See [`sort_entries_for_display`].
    pub fn sort_for_display(&mut self) {
        sort_entries_for_display(Arc::make_mut(&mut self.entries).as_mut_slice());
        self.rebuild_index();
    }

    /// Settle a listing whose walk ended in an error.
    ///
    /// Pending rows describe work that will never be published, so they become `Unavailable`
    /// instead of leaving `Measuring…` on the canvas. The listing is marked failed whether or not
    /// any row was still pending: a listing the walk disproved is not an exact answer, and it is
    /// never stored by the cache because the app settles a terminal failure without adopting the
    /// result.
    pub fn settle_failure(&mut self) {
        self.walk_failed = true;
        let entries = Arc::make_mut(&mut self.entries);
        for entry in entries.iter_mut() {
            if entry.state == MeasurementState::Pending {
                entry.state = MeasurementState::Unavailable;
                entry.bytes = 0;
            }
        }
        self.complete = true;
        self.sort_for_display();
    }

    fn rebuild_index(&mut self) {
        self.path_index.clear();
        self.path_index.extend(
            self.entries
                .iter()
                .enumerate()
                .map(|(index, entry)| (entry.path.clone(), index)),
        );
    }
}

impl Deref for TreemapListing {
    type Target = [DirectoryEntry];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

/// Adopt the listing the Storage Treemap walk produced.
///
/// The entries are already one level and already measured; this only moves them into the shared
/// `Arc` the cache and the canvas exchange. `complete` travels with the listing so an unfinished
/// one can be painted but never retained.
pub fn listing_from_directory(listing: DirectoryListing) -> TreemapListing {
    TreemapListing::from_parts(listing.entries, listing.issues, listing.complete)
}

/// What became of a finished walk handed to the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum TreemapStoreOutcome {
    /// The listing is retained and may be painted. A later navigation reuses it.
    Retained,
    /// The walk started before an operation invalidated the cache, so it describes storage that
    /// has changed. It must be neither retained nor painted, and the directory walks again.
    StaleEpoch,
    /// The walk's directory sizes are still being measured. It may be painted for the walk that
    /// produced it but it is not the session's answer for the directory.
    Unfinished,
    /// The listing is wider than the cache retains. The walk it came from is current and may be
    /// painted, but the session does not keep it.
    TooWide,
}

#[derive(Debug)]
struct CacheEntry {
    listing: TreemapListing,
    /// Entries retained by this listing, so the session-wide entry budget can be kept without
    /// re-walking every entry.
    nodes: usize,
    /// Logical time of the last use, so the least recently shown directory is the first to go.
    used: u64,
}

/// Directory listings this session has already measured, keyed by the exact path that was walked.
#[derive(Debug, Default)]
pub struct TreemapSessionCache {
    entries: HashMap<PathBuf, CacheEntry>,
    retained_nodes: usize,
    clock: u64,
    epoch: u64,
}

impl TreemapSessionCache {
    /// The current freshness epoch.
    ///
    /// A walk records the epoch it started in and hands it back with its result. A walk that
    /// started in an older epoch describes storage a completed operation has already modified.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The listing this session measured for `path`, if it is still retained. Taking a listing
    /// counts as a use.
    pub fn get(&mut self, path: &Path) -> Option<TreemapListing> {
        self.clock += 1;
        let used = self.clock;
        let entry = self.entries.get_mut(path)?;
        entry.used = used;
        Some(entry.listing.clone())
    }

    /// Retain a finished measurement of `path`.
    ///
    /// Only a complete listing is retained. An unfinished one may be on screen, but storing it
    /// would make coming back to the directory show a subtotal as if it were the directory's size.
    /// A re-walk of the same directory replaces the older listing; when a bound is reached the
    /// least recently used directory is evicted. Directories are dropped until both the entry
    /// bound and the retained-entry budget leave room for this listing.
    pub fn store_walk(
        &mut self,
        epoch: u64,
        path: PathBuf,
        listing: TreemapListing,
    ) -> TreemapStoreOutcome {
        if epoch != self.epoch {
            return TreemapStoreOutcome::StaleEpoch;
        }
        if !listing.complete {
            return TreemapStoreOutcome::Unfinished;
        }

        // The walk that just finished replaces whatever this directory described before, even when
        // the new result is too wide to keep: the retained listing would be out of date.
        if let Some(previous) = self.entries.remove(&path) {
            self.retained_nodes -= previous.nodes;
        }

        let nodes = listing.entries.len();
        if nodes > TREEMAP_MAX_LISTING_NODES {
            return TreemapStoreOutcome::TooWide;
        }

        while !self.entries.is_empty()
            && (self.entries.len() >= TREEMAP_CACHE_CAPACITY
                || self.retained_nodes + nodes > TREEMAP_MAX_RETAINED_NODES)
        {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(path, _)| path.clone())
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.retained_nodes -= entry.nodes;
            }
        }

        self.clock += 1;
        let used = self.clock;
        self.retained_nodes += nodes;
        self.entries.insert(
            path,
            CacheEntry {
                listing,
                nodes,
                used,
            },
        );
        TreemapStoreOutcome::Retained
    }

    /// Drop the retained listing for `path` after a walk of it ended in an error.
    ///
    /// A failed walk is the disk saying that what the cache holds for this directory is not what it
    /// shows: a cached empty folder whose refresh detected a new child must not be served again as
    /// that folder's exact answer. Only the failed directory is dropped; every other listing the
    /// session measured is untouched.
    pub fn evict(&mut self, path: &Path) {
        if let Some(entry) = self.entries.remove(path) {
            self.retained_nodes -= entry.nodes;
        }
    }

    /// Drop every listing and invalidate the walks still in flight.
    ///
    /// Called for every completed operation and restore, including a partial or failed one:
    /// anything that may have changed what a listing describes must not be served afterwards.
    pub fn invalidate(&mut self) {
        self.entries.clear();
        self.retained_nodes = 0;
        self.epoch += 1;
    }

    /// Number of retained directories.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Entries retained across every retained directory.
    pub fn retained_nodes(&self) -> usize {
        self.retained_nodes
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
