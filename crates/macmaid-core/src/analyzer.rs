use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::cancellation::CancellationToken;
use crate::fs_ops::{AnchoredDirectory, AnchoredEntry, AnchoredEntryKind};
use crate::system::allocated_or_len;

const MAX_ANALYZER_DEPTH: usize = 96;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzerNode {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub is_dir: bool,
    pub item_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<AnalyzerNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzerReport {
    pub root_path: String,
    pub total_bytes: u64,
    pub total_items: usize,
    pub top_items: Vec<AnalyzerNode>,
    pub tree: AnalyzerNode,
    pub issues: Vec<String>,
}

/// How much of one immediate child's size is known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeasurementState {
    /// The entry's bytes are final for this listing.
    #[default]
    Complete,
    /// A directory whose descendants are still being measured.
    Pending,
    /// A directory whose descendants could not all be read; `bytes` is a lower bound.
    Partial,
    /// A directory that could not be opened at all; `bytes` is not a measurement.
    Unavailable,
}

/// One immediate child of a directory, as the Storage Treemap draws it.
///
/// `bytes` is allocated space: a file's own allocated bytes, or the recursive allocated bytes of
/// everything a directory holds. It is final only when `state` is [`MeasurementState::Complete`].
/// A `Partial` directory is a lower bound, and an `Unavailable` one was never measured, so neither
/// may be read as a folder that really is empty.
///
/// `path` is the exact native path the entry was enumerated from. Traversal and destructive
/// actions use it directly; `name` is a display rendering and is never turned back into a path.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntry {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub is_dir: bool,
    pub state: MeasurementState,
}

/// The identity of the directory a listing was enumerated from.
///
/// The measurement phase opens the root again and compares this identity, so a directory that was
/// replaced between the two phases is refused instead of being measured as if it were the one the
/// user saw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingAnchor {
    pub device: u64,
    pub inode: u64,
}

/// The four kinds an immediate name can have when a listing observes it, plus the one failure
/// mode the observation itself can record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ObservedEntryKind {
    File,
    Directory,
    Symlink,
    Other,
    /// The first phase enumerated the name but could not read its metadata.
    Unreadable,
}

impl From<AnchoredEntryKind> for ObservedEntryKind {
    fn from(kind: AnchoredEntryKind) -> Self {
        match kind {
            AnchoredEntryKind::File => Self::File,
            AnchoredEntryKind::Directory => Self::Directory,
            AnchoredEntryKind::Symlink => Self::Symlink,
            AnchoredEntryKind::Other => Self::Other,
        }
    }
}

/// What the immediate phase saw for one name, native path included.
///
/// The measurement phase compares this identity again before and after measuring each row. That is
/// a point-in-time comparison, not an atomic snapshot of the directory: a replacement that is
/// moved back before the check is no longer visible. Detecting the ordinary case is what stops a
/// stale listing from being cached as the directory's exact answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryObservation {
    pub path: PathBuf,
    pub device: u64,
    pub inode: u64,
    pub kind: ObservedEntryKind,
}

impl DirectoryObservation {
    fn matches(&self, entry: &AnchoredEntry) -> bool {
        // A name whose metadata could not be read has no identity to compare; its presence is
        // still checked against the listing's name set.
        self.kind == ObservedEntryKind::Unreadable
            || (self.device == entry.device
                && self.inode == entry.inode
                && self.kind == ObservedEntryKind::from(entry.kind))
    }
}

/// The immediate children of one directory and the descendant failures found while measuring them.
///
/// This is deliberately not a tree: it holds one level, so a caller can draw a level and ask for
/// the next one only when the user opens a folder. `complete` is false while directory sizes are
/// still `Pending`; only a complete listing is a finished measurement a caller may retain.
///
/// `observed` covers every name the immediate phase enumerated, including the symlinks and special
/// files the listing itself skips. `measure_sizes` compares it with the directory after measuring,
/// so an addition, a removal or a same-kind replacement between the two phases refuses the walk
/// instead of caching a result that no longer describes the directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryListing {
    pub root_path: PathBuf,
    pub anchor: ListingAnchor,
    pub entries: Vec<DirectoryEntry>,
    pub issues: Vec<String>,
    #[serde(default)]
    pub observed: Vec<DirectoryObservation>,
    pub complete: bool,
}

/// One row's progress during measurement, addressed by the exact path it describes.
///
/// A publication carries only the rows that changed since the previous one, so a directory with
/// many files produces one update per measured folder rather than one per file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryMeasurement {
    pub path: PathBuf,
    pub bytes: u64,
    pub state: MeasurementState,
}

#[derive(Default)]
struct TraversalState {
    scanned: usize,
    seen_files: HashSet<(u64, u64)>,
    issues: Vec<String>,
    root_device: Option<u64>,
}

pub struct IncrementalAnalyzer;

impl IncrementalAnalyzer {
    /// Walk `path` and report it.
    ///
    /// A successful report is evidence about the disk: an empty tree means the root was read and
    /// really held nothing. A root that cannot be read or enumerated at all is an error instead, so
    /// a caller can never mistake "could not look" for "looked and found nothing". Descendants stay
    /// best effort: one that cannot be read records an issue while the rest of the walk still
    /// describes the disk.
    pub fn analyze<F>(
        path: &Path,
        top_limit: usize,
        min_file_bytes: u64,
        cancellation: Option<&CancellationToken>,
        mut progress: F,
    ) -> Result<AnalyzerReport, String>
    where
        F: FnMut(usize, &str, u64),
    {
        let root_meta =
            fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if root_meta.file_type().is_symlink() {
            return Err("Analyzer does not follow symbolic links".into());
        }
        if !root_meta.is_dir() {
            return Err("Analyzer requires a directory".into());
        }

        let mut state = TraversalState {
            root_device: Some(root_meta.dev()),
            ..TraversalState::default()
        };
        let mut all_nodes = Vec::new();

        let tree = Self::build_tree(
            path,
            0,
            &mut all_nodes,
            &mut state,
            cancellation,
            &mut progress,
        )?;

        all_nodes.sort_by_key(|node| std::cmp::Reverse(node.bytes));
        let top_items: Vec<AnalyzerNode> = all_nodes
            .into_iter()
            .filter(|node| node.bytes >= min_file_bytes)
            .take(top_limit)
            .collect();

        Ok(AnalyzerReport {
            root_path: path.to_string_lossy().to_string(),
            total_bytes: tree.bytes,
            total_items: tree.item_count,
            top_items,
            tree,
            issues: state.issues,
        })
    }
    /// Enumerate the immediate children of `path` without opening any of them.
    ///
    /// This is the first half of the Storage Treemap walk: names, file sizes and entry kinds come
    /// from `fstatat` through the pinned directory descriptor, so the caller can publish the
    /// listing before a single descendant is read. A directory starts as
    /// [`MeasurementState::Pending`] with no bytes; [`Self::measure_sizes`] fills it in.
    ///
    /// The listing is descriptor anchored: `path` is opened one component at a time with
    /// `O_DIRECTORY | O_NOFOLLOW`, so a symbolic link in any component — including an ancestor that
    /// was replaced after the path was cached — is refused instead of resolved and enumerated.
    /// `path` must be absolute; a relative or `.`/`..`-bearing path is rejected rather than
    /// interpreted.
    ///
    /// A root that cannot be opened or enumerated is an error instead of an empty listing, so a
    /// caller can never mistake "could not look" for "looked and found nothing". Symlinks and
    /// special files are not entries of a storage listing and are skipped. A directory on another
    /// filesystem is listed, recorded as partial and never traversed. Cancellation is an error,
    /// never a partial listing.
    pub fn list_immediate(
        path: &Path,
        cancellation: Option<&CancellationToken>,
    ) -> Result<DirectoryListing, String> {
        Self::check_cancelled(cancellation)?;
        let directory = AnchoredDirectory::open(path)
            .map_err(|error| Self::listing_open_error(path, &error))?;
        let anchor = ListingAnchor {
            device: directory.device(),
            inode: directory.inode(),
        };

        let mut names = match directory.entry_names_cancellable(cancellation) {
            Ok(names) => names,
            Err(error) => {
                // A cancelled enumeration is never a listing, even though the stream reports it as
                // a read error.
                Self::check_cancelled(cancellation)?;
                return Err(format!("{}: {error}", path.display()));
            }
        };
        // The stream can stop cooperatively; a cancelled enumeration is never a listing.
        Self::check_cancelled(cancellation)?;
        // Enumeration order is filesystem-defined; sorting by name makes the immediate listing and
        // the attribution of a shared hard link deterministic on every run.
        names.sort();

        let mut issues = Vec::new();
        let mut entries = Vec::new();
        let mut observed = Vec::new();
        let mut seen_files = HashSet::new();
        for name in names {
            Self::check_cancelled(cancellation)?;
            let entry_path = path.join(&name);
            let meta = match directory.entry(&name) {
                Ok(meta) => meta,
                Err(error) => {
                    observed.push(DirectoryObservation {
                        path: entry_path.clone(),
                        device: 0,
                        inode: 0,
                        kind: ObservedEntryKind::Unreadable,
                    });
                    issues.push(format!("{}: {error}", entry_path.display()));
                    continue;
                }
            };
            observed.push(DirectoryObservation {
                path: entry_path.clone(),
                device: meta.device,
                inode: meta.inode,
                kind: meta.kind.into(),
            });
            let display = name.to_string_lossy().into_owned();
            match meta.kind {
                AnchoredEntryKind::Symlink | AnchoredEntryKind::Other => continue,
                AnchoredEntryKind::File => {
                    // The first name for an inode owns its bytes; a second hard link stays
                    // navigable but describes no additional storage in this listing.
                    let bytes = if seen_files.insert((meta.device, meta.inode)) {
                        meta.bytes
                    } else {
                        0
                    };
                    entries.push(DirectoryEntry {
                        name: display,
                        path: entry_path,
                        bytes,
                        is_dir: false,
                        state: MeasurementState::Complete,
                    });
                }
                AnchoredEntryKind::Directory => {
                    let state = if meta.device != anchor.device {
                        issues.push(format!(
                            "Skipped a directory on another filesystem: {}",
                            entry_path.display()
                        ));
                        MeasurementState::Partial
                    } else {
                        MeasurementState::Pending
                    };
                    entries.push(DirectoryEntry {
                        name: display,
                        path: entry_path,
                        bytes: 0,
                        is_dir: true,
                        state,
                    });
                }
            }
        }

        Ok(DirectoryListing {
            root_path: path.to_path_buf(),
            anchor,
            entries,
            issues,
            observed,
            complete: false,
        })
    }

    /// Measure the recursive allocated bytes of every directory in `listing`.
    ///
    /// The walk is descriptor relative from the opened root: every child is looked up, opened with
    /// `O_NOFOLLOW` and checked against the identity that was looked up, so a name that was
    /// replaced by a symlink or by a different directory is never traversed. The root's identity is
    /// compared with the anchor the immediate listing recorded, and — because the walk never leaves
    /// the descriptor it opened — the root path is resolved again without following a symbolic link
    /// before a successful walk is returned, so a root renamed aside and replaced during the walk is
    /// an error rather than a measurement of a directory the user never saw.
    ///
    /// One inode set covers the displayed directory: immediate files are accounted first in name
    /// order, then child directories in name order, and a shared inode belongs to the first row that
    /// reached it. Opening a child therefore changes the accounting scope: a tile is that entry's
    /// share of the directory on screen, not the number it will show when it is opened on its own.
    /// The number is allocated space, not a promise of what a removal would reclaim.
    ///
    /// No descendant node is built: the walk returns one total per immediate child. After each
    /// child the changed row is published, so the canvas can rank entries progressively. A directory
    /// that cannot be read is `Partial` with the bytes that were counted; one that cannot be opened
    /// is `Unavailable`. Cancellation is an error and never a partial success.
    pub fn measure_sizes<F, P>(
        listing: &DirectoryListing,
        cancellation: Option<&CancellationToken>,
        mut progress: P,
        mut publish: F,
    ) -> Result<DirectoryListing, String>
    where
        F: FnMut(&[EntryMeasurement]),
        P: FnMut(usize, &Path),
    {
        Self::check_cancelled(cancellation)?;
        let directory = AnchoredDirectory::open(&listing.root_path)
            .map_err(|error| Self::listing_open_error(&listing.root_path, &error))?;
        if listing.anchor != ListingAnchor::default()
            && (directory.device(), directory.inode())
                != (listing.anchor.device, listing.anchor.inode)
        {
            return Err(format!(
                "Directory changed while it was being measured: {}",
                listing.root_path.display()
            ));
        }

        let mut walker = SizeWalker::new(directory.device(), cancellation);
        let mut entries = listing.entries.clone();
        let observations = listing
            .observed
            .iter()
            .map(|observation| (observation.path.clone(), observation.clone()))
            .collect::<HashMap<_, _>>();
        // A caller-built listing may carry no phase-one observations. When it does, the phase-one
        // identity is the baseline; when it does not, the first lookup in this phase is.
        let check_phase_one = !listing.observed.is_empty();
        // Immediate files first, then directories, both in name order: the same order the
        // immediate listing used for a hard link shared by two immediate files.
        let mut order = (0..entries.len()).collect::<Vec<_>>();
        order.sort_by(|left, right| {
            let left = &listing.entries[*left];
            let right = &listing.entries[*right];
            left.is_dir
                .cmp(&right.is_dir)
                .then_with(|| left.path.cmp(&right.path))
        });

        let mut measured_rows = 0usize;
        for index in order {
            Self::check_cancelled(cancellation)?;
            let current = &listing.entries[index];
            let Some(name) = current.path.file_name() else {
                // The listing is built from the root descriptor, so every entry ends in a name. A
                // caller-constructed listing that does not is refused rather than interpreted.
                return Err(format!(
                    "Listing entry has no file name: {}",
                    current.path.display()
                ));
            };
            // The identity at the start of this row's measurement. A name that vanished, changed
            // kind or was replaced by another object since phase one is refused instead of being
            // measured as the entry the user saw.
            let before = directory.entry(name).map_err(|error| {
                changed_while_measuring(&current.path, &format!("entry disappeared: {error}"))
            })?;
            if check_phase_one {
                if let Some(observation) = observations.get(&current.path) {
                    if !observation.matches(&before) {
                        return Err(changed_while_measuring(
                            &current.path,
                            "entry identity differs from the immediate listing",
                        ));
                    }
                }
            }
            let measured = if current.is_dir {
                walker.measure_directory(&directory, name, current)?
            } else {
                walker.measure_file(&directory, name, current)
            };
            if measured.bytes != current.bytes || measured.state != current.state {
                publish(&[EntryMeasurement {
                    path: measured.path.clone(),
                    bytes: measured.bytes,
                    state: measured.state,
                }]);
            }
            // The row can be replaced while its subtree is measured, including by the publisher
            // that just ran. Compare again so a result describing another inode is not retained.
            let after = directory.entry(name).map_err(|error| {
                changed_while_measuring(&current.path, &format!("entry disappeared: {error}"))
            })?;
            if !same_identity(&before, &after) {
                return Err(changed_while_measuring(
                    &current.path,
                    "entry changed while it was being measured",
                ));
            }
            entries[index] = measured;
            if current.is_dir {
                measured_rows += 1;
                progress(measured_rows, &current.path);
            }
        }

        // Phase one observed every name, not only the drawn ones. Re-enumerating here catches an
        // immediate child that was added or removed between the two phases, including the empty
        // directory that gained a file and would otherwise be cached as a measured zero.
        if check_phase_one || listing.entries.is_empty() {
            let current_names = match directory.entry_names_cancellable(cancellation) {
                Ok(names) => names,
                Err(error) => {
                    Self::check_cancelled(cancellation)?;
                    return Err(changed_while_measuring(
                        &listing.root_path,
                        &error.to_string(),
                    ));
                }
            };
            Self::check_cancelled(cancellation)?;
            if current_names.len() != listing.observed.len() {
                return Err(changed_while_measuring(
                    &listing.root_path,
                    "the immediate listing changed",
                ));
            }
            for name in current_names {
                // A wide directory is looked up once per name here, so the user leaving the canvas
                // must stop the sweep instead of making the replacement walk wait for it.
                Self::check_cancelled(cancellation)?;
                let path = listing.root_path.join(&name);
                let Some(observation) = observations.get(&path) else {
                    return Err(changed_while_measuring(
                        &path,
                        "a child appeared that the immediate listing never saw",
                    ));
                };
                let meta = directory.entry(&name).map_err(|error| {
                    changed_while_measuring(&path, &format!("entry disappeared: {error}"))
                })?;
                if !observation.matches(&meta) {
                    return Err(changed_while_measuring(
                        &path,
                        "child identity differs from the immediate listing",
                    ));
                }
            }
        }

        // The walk is descriptor anchored, so every check above describes the directory that was
        // opened first, not the path it was opened from: a root renamed aside and replaced by
        // another directory leaves that descriptor unchanged. The caller caches the returned
        // listing under the breadcrumb path, so that path has to name the measured directory one
        // last time before this can be a success.
        Self::check_cancelled(cancellation)?;
        Self::require_unchanged_root(&listing.root_path, &directory)?;

        let mut listing = listing.clone();
        listing.entries = entries;
        listing.issues.extend(walker.issues);
        listing.complete = true;
        sort_entries_for_display(&mut listing.entries);
        Ok(listing)
    }

    /// Refuse a walk whose root path no longer names the directory the walk measured.
    ///
    /// The path is reopened the same way the walk opened it — one component at a time with
    /// `O_NOFOLLOW` — so a root replaced by a symlink is refused instead of resolved. A different
    /// identity means the listing describes a directory that is not the one the breadcrumb now
    /// points at, and is reported as the change it is.
    fn require_unchanged_root(path: &Path, pinned: &AnchoredDirectory) -> Result<(), String> {
        let reopened = AnchoredDirectory::open(path).map_err(|error| {
            changed_while_measuring(
                path,
                &format!("the directory cannot be opened again: {error}"),
            )
        })?;
        if (reopened.device(), reopened.inode()) != (pinned.device(), pinned.inode()) {
            return Err(changed_while_measuring(
                path,
                "the path no longer names the directory that was measured",
            ));
        }
        Ok(())
    }

    /// Name the failure that stopped a listing from being opened.
    ///
    /// A symlinked component is refused as `ENOTDIR` or `ELOOP` depending on the platform, so the
    /// message is chosen by looking for one. That lookup only decides how an already-refused open
    /// is described: it never authorizes the walk, which the descriptor open has already refused.
    fn listing_open_error(path: &Path, error: &std::io::Error) -> String {
        match error.raw_os_error() {
            Some(code) if code == libc::ELOOP || code == libc::ENOTDIR => {
                if has_symlinked_component(path) {
                    "Storage Treemap does not follow symbolic links".to_string()
                } else {
                    "Storage Treemap requires a directory".to_string()
                }
            }
            _ => format!("{}: {error}", path.display()),
        }
    }

    fn check_cancelled(cancellation: Option<&CancellationToken>) -> Result<(), String> {
        match cancellation {
            Some(token) => token.check().map_err(str::to_string),
            None => Ok(()),
        }
    }
    fn build_tree<F>(
        path: &Path,
        depth: usize,
        all_nodes: &mut Vec<AnalyzerNode>,
        state: &mut TraversalState,
        cancellation: Option<&CancellationToken>,
        progress: &mut F,
    ) -> Result<AnalyzerNode, String>
    where
        F: FnMut(usize, &str, u64),
    {
        if let Some(token) = cancellation {
            token.check().map_err(str::to_string)?;
        }

        state.scanned += 1;
        if state.scanned.is_multiple_of(200) {
            progress(state.scanned, &path.to_string_lossy(), 0);
        }

        let empty = || AnalyzerNode {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            path: path.to_string_lossy().to_string(),
            bytes: 0,
            is_dir: false,
            item_count: 0,
            children: Vec::new(),
        };

        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(error) => {
                // `analyze` looked the root up before the walk started; this is the walk's own
                // lookup of it. A root that cannot be looked up now means the walk observed
                // nothing, and an empty tree would be indistinguishable from a directory that was
                // successfully measured as empty. Subdirectories differ: they record an issue while
                // the rest of the walk still describes the disk.
                if depth == 0 {
                    return Err(format!("{}: {error}", path.display()));
                }
                state.issues.push(format!("{}: {error}", path.display()));
                return Ok(empty());
            }
        };

        if meta.file_type().is_symlink() {
            return Ok(empty());
        }

        if !meta.is_dir() {
            if !state.seen_files.insert((meta.dev(), meta.ino())) {
                return Ok(empty());
            }
            let bytes = allocated_or_len(&meta);
            let node = AnalyzerNode {
                bytes,
                item_count: 1,
                ..empty()
            };
            all_nodes.push(node.clone());
            return Ok(node);
        }

        if depth >= MAX_ANALYZER_DEPTH {
            state.issues.push(format!(
                "Depth limit reached; contents not scanned: {}",
                path.display()
            ));
            return Ok(empty());
        }

        if state.root_device.is_some_and(|device| device != meta.dev()) {
            state.issues.push(format!(
                "Skipped a directory on another filesystem: {}",
                path.display()
            ));
            return Ok(empty());
        }

        let mut children = Vec::new();
        let mut total_bytes = 0u64;
        let mut total_items = 1usize;

        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) => {
                // The root is the directory the caller asked to analyze. If it cannot be
                // enumerated the walk observed nothing, and a report with an empty tree would be
                // indistinguishable from a directory that was successfully measured as empty.
                // Subdirectories differ: they record an issue while the rest of the walk still
                // describes the disk.
                if depth == 0 {
                    return Err(format!("{}: {error}", path.display()));
                }
                state.issues.push(format!("{}: {error}", path.display()));
                return Ok(empty());
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    // An entry the root's iterator cannot yield is a failure of the root
                    // enumeration itself, so the walk reports it instead of a listing that only
                    // looks complete. Subdirectories record an issue and the walk goes on.
                    if depth == 0 {
                        return Err(format!("{}: {error}", path.display()));
                    }
                    state.issues.push(format!("{}: {error}", path.display()));
                    continue;
                }
            };
            let child_node = Self::build_tree(
                &entry.path(),
                depth + 1,
                all_nodes,
                state,
                cancellation,
                progress,
            )?;
            total_bytes = total_bytes.saturating_add(child_node.bytes);
            total_items = total_items.saturating_add(child_node.item_count);
            if child_node.item_count > 0 || child_node.is_dir {
                children.push(child_node);
            }
        }

        children.sort_by_key(|node| std::cmp::Reverse(node.bytes));

        let node = AnalyzerNode {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            path: path.to_string_lossy().to_string(),
            bytes: total_bytes,
            is_dir: true,
            item_count: total_items,
            children,
        };

        all_nodes.push(node.clone());
        Ok(node)
    }
}

/// One measurement pass over a listing, with the inode set the whole displayed directory shares.
struct SizeWalker<'a> {
    root_device: u64,
    seen: HashSet<(u64, u64)>,
    issues: Vec<String>,
    cancellation: Option<&'a CancellationToken>,
}

impl<'a> SizeWalker<'a> {
    fn new(root_device: u64, cancellation: Option<&'a CancellationToken>) -> Self {
        Self {
            root_device,
            seen: HashSet::new(),
            issues: Vec::new(),
            cancellation,
        }
    }

    fn measure_file(
        &mut self,
        root: &AnchoredDirectory,
        name: &OsStr,
        current: &DirectoryEntry,
    ) -> DirectoryEntry {
        let meta = match root.entry(name) {
            Ok(meta) => meta,
            Err(error) => return self.unavailable(current, &error),
        };
        if meta.kind != AnchoredEntryKind::File {
            return self.changed(current, "Entry is no longer a file");
        }
        let bytes = if self.seen.insert((meta.device, meta.inode)) {
            meta.bytes
        } else {
            0
        };
        DirectoryEntry {
            bytes,
            state: MeasurementState::Complete,
            ..current.clone()
        }
    }

    fn measure_directory(
        &mut self,
        root: &AnchoredDirectory,
        name: &OsStr,
        current: &DirectoryEntry,
    ) -> Result<DirectoryEntry, String> {
        let meta = match root.entry(name) {
            Ok(meta) => meta,
            Err(error) => return Ok(self.unavailable(current, &error)),
        };
        if meta.kind != AnchoredEntryKind::Directory {
            return Ok(self.changed(current, "Entry is no longer a directory"));
        }
        if meta.device != self.root_device {
            self.issues.push(format!(
                "Skipped a directory on another filesystem: {}",
                current.path.display()
            ));
            return Ok(DirectoryEntry {
                bytes: 0,
                state: MeasurementState::Partial,
                ..current.clone()
            });
        }
        let child = match root.open_child(name) {
            Ok(child) => child,
            Err(error) => return Ok(self.unavailable(current, &error)),
        };
        if (child.device(), child.inode()) != (meta.device, meta.inode) {
            return Ok(self.changed(current, "Directory changed while it was being opened"));
        }

        let (bytes, complete) = self.sum_subtree(&child, &current.path, 1)?;
        Ok(DirectoryEntry {
            bytes,
            state: if complete {
                MeasurementState::Complete
            } else {
                MeasurementState::Partial
            },
            ..current.clone()
        })
    }

    /// Add up every file below `directory` without building a node for it.
    ///
    /// `complete` is false as soon as one descendant could not be read, was skipped because it is
    /// on another filesystem, or sits below the depth limit. The bytes that were counted stay in
    /// the total, so a partial directory reports a lower bound instead of a measured zero.
    fn sum_subtree(
        &mut self,
        directory: &AnchoredDirectory,
        path: &Path,
        depth: usize,
    ) -> Result<(u64, bool), String> {
        IncrementalAnalyzer::check_cancelled(self.cancellation)?;
        if depth > MAX_ANALYZER_DEPTH {
            self.issues.push(format!(
                "Depth limit reached; contents not measured: {}",
                path.display()
            ));
            return Ok((0, false));
        }
        let names = match directory.entry_names_cancellable(self.cancellation) {
            Ok(names) => names,
            Err(error) => {
                // Cancellation is not a partial directory result, whichever step noticed it.
                IncrementalAnalyzer::check_cancelled(self.cancellation)?;
                self.issues.push(format!("{}: {error}", path.display()));
                return Ok((0, false));
            }
        };

        let mut total = 0u64;
        let mut complete = true;
        for name in names {
            IncrementalAnalyzer::check_cancelled(self.cancellation)?;
            let entry_path = path.join(&name);
            let meta = match directory.entry(&name) {
                Ok(meta) => meta,
                Err(error) => {
                    self.issues
                        .push(format!("{}: {error}", entry_path.display()));
                    complete = false;
                    continue;
                }
            };
            match meta.kind {
                AnchoredEntryKind::File => {
                    if self.seen.insert((meta.device, meta.inode)) {
                        total = total.saturating_add(meta.bytes);
                    }
                }
                AnchoredEntryKind::Directory => {
                    if meta.device != self.root_device {
                        self.issues.push(format!(
                            "Skipped a directory on another filesystem: {}",
                            entry_path.display()
                        ));
                        complete = false;
                        continue;
                    }
                    let child = match directory.open_child(&name) {
                        Ok(child) => child,
                        Err(error) => {
                            self.issues
                                .push(format!("{}: {error}", entry_path.display()));
                            complete = false;
                            continue;
                        }
                    };
                    if (child.device(), child.inode()) != (meta.device, meta.inode) {
                        self.issues.push(format!(
                            "Directory changed while it was being opened: {}",
                            entry_path.display()
                        ));
                        complete = false;
                        continue;
                    }
                    let (bytes, child_complete) =
                        self.sum_subtree(&child, &entry_path, depth + 1)?;
                    total = total.saturating_add(bytes);
                    complete &= child_complete;
                }
                AnchoredEntryKind::Symlink | AnchoredEntryKind::Other => {}
            }
        }
        Ok((total, complete))
    }

    fn unavailable(&mut self, entry: &DirectoryEntry, error: &std::io::Error) -> DirectoryEntry {
        self.issues
            .push(format!("{}: {error}", entry.path.display()));
        DirectoryEntry {
            bytes: 0,
            state: MeasurementState::Unavailable,
            ..entry.clone()
        }
    }

    fn changed(&mut self, entry: &DirectoryEntry, reason: &str) -> DirectoryEntry {
        self.issues
            .push(format!("{reason}: {}", entry.path.display()));
        DirectoryEntry {
            bytes: 0,
            state: MeasurementState::Unavailable,
            ..entry.clone()
        }
    }
}

/// Order a listing the way the canvas draws it.
///
/// Fully measured rows come first, largest first, with the name and then the exact path breaking a
/// tie so the same bytes always draw in the same order. Partial rows follow with the lower bounds
/// they have, then the rows still pending and the ones that could not be measured at all. A row
/// never moves because its state changed definition: the four groups stay visibly apart.
///
/// The same ordering chooses the visible tiles and presents the compact fallback list, so a large
/// partial row can never displace a fully measured one from the canvas.
pub fn compare_entries_for_display(left: &DirectoryEntry, right: &DirectoryEntry) -> Ordering {
    fn rank(state: MeasurementState) -> u8 {
        match state {
            MeasurementState::Complete => 0,
            MeasurementState::Partial => 1,
            MeasurementState::Pending => 2,
            MeasurementState::Unavailable => 3,
        }
    }

    let left_rank = rank(left.state);
    let right_rank = rank(right.state);
    left_rank
        .cmp(&right_rank)
        .then_with(|| {
            if left_rank <= 1 {
                right.bytes.cmp(&left.bytes)
            } else {
                Ordering::Equal
            }
        })
        .then_with(|| left.name.cmp(&right.name))
        .then_with(|| left.path.cmp(&right.path))
}

pub fn sort_entries_for_display(entries: &mut [DirectoryEntry]) {
    entries.sort_by(compare_entries_for_display);
}

/// Whether two lookups of one name still describe the same object and kind.
fn same_identity(left: &AnchoredEntry, right: &AnchoredEntry) -> bool {
    left.kind == right.kind && left.device == right.device && left.inode == right.inode
}

/// The error a walk returns when the directory no longer matches the listing the user saw.
fn changed_while_measuring(path: &Path, detail: &str) -> String {
    format!(
        "Directory changed while it was being measured: {} ({detail})",
        path.display()
    )
}

/// Whether `path` or one of its ancestors is a symbolic link.
///
/// This only decides how a refused listing is described; it never authorizes a walk. The
/// descriptor open has already refused the path, and a path lookup here cannot widen that.
fn has_symlinked_component(path: &Path) -> bool {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        if fs::symlink_metadata(&prefix).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_device(fixture: &tempfile::TempDir) -> u64 {
        fs::symlink_metadata(fixture.path())
            .expect("fixture metadata")
            .dev()
    }

    #[test]
    fn a_root_that_cannot_be_looked_up_during_the_walk_is_an_error() {
        // `analyze` checks the root once, then the walk looks it up again. Reproduce the second
        // lookup for a root that disappeared in between: a tree with no children would be cached
        // by the Treemap as a directory that was read and measured as empty.
        let fixture = tempfile::tempdir().expect("fixture");
        let vanished = fixture.path().join("vanished");
        let mut state = TraversalState {
            root_device: Some(fixture_device(&fixture)),
            ..TraversalState::default()
        };
        let mut nodes = Vec::new();

        let result = IncrementalAnalyzer::build_tree(
            &vanished,
            0,
            &mut nodes,
            &mut state,
            None,
            &mut |_, _, _| {},
        );

        assert!(
            result.is_err(),
            "a root the walk cannot look up is not an empty directory"
        );
        assert!(nodes.is_empty());
        assert!(
            state.issues.is_empty(),
            "the failure is reported as an error, not filed away as a best-effort issue"
        );
    }

    #[test]
    fn a_descendant_that_cannot_be_looked_up_stays_best_effort() {
        let fixture = tempfile::tempdir().expect("fixture");
        let vanished = fixture.path().join("vanished");
        let mut state = TraversalState::default();
        let mut nodes = Vec::new();

        let result = IncrementalAnalyzer::build_tree(
            &vanished,
            1,
            &mut nodes,
            &mut state,
            None,
            &mut |_, _, _| {},
        );

        assert!(
            result.is_ok(),
            "one unreadable subdirectory must not fail the whole walk"
        );
        assert_eq!(state.issues.len(), 1);
        assert!(result.expect("best-effort node").children.is_empty());
    }

    fn file_bytes(path: &Path) -> u64 {
        allocated_or_len(&fs::symlink_metadata(path).expect("fixture file metadata"))
    }

    /// The fixture root with every symlink component resolved.
    ///
    /// The listing walk refuses a symlinked component, and macOS keeps `TMPDIR` below the `/var`
    /// symlink, which is not the directory under test. Tests therefore address the same directory
    /// by the canonical path.
    fn fixture_root(fixture: &tempfile::TempDir) -> std::path::PathBuf {
        fs::canonicalize(fixture.path()).expect("canonical fixture root")
    }

    fn root_listing(root: &Path) -> DirectoryListing {
        IncrementalAnalyzer::list_immediate(root, None).expect("immediate listing")
    }

    fn measured_listing(root: &Path) -> DirectoryListing {
        let listing = root_listing(root);
        IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {})
            .expect("measured listing")
    }

    fn entry_named<'a>(listing: &'a DirectoryListing, name: &str) -> &'a DirectoryEntry {
        listing
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("listing holds {name}"))
    }

    #[test]
    fn an_immediate_listing_is_published_before_any_descendant_is_read() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let parent = root.join("Parent");
        let grandchild = parent.join("Grandchild");
        fs::create_dir_all(&grandchild).expect("fixture directories");
        fs::write(root.join("top.bin"), vec![0u8; 64 * 1024]).expect("top file");
        fs::write(parent.join("direct.bin"), vec![0u8; 8 * 1024]).expect("direct file");
        fs::write(grandchild.join("deep.bin"), vec![0u8; 1024 * 1024]).expect("deep file");

        // The immediate phase reads one directory: the file's size is known, and the folder is
        // pending even though it holds a megabyte below it.
        let listing = root_listing(&root);
        assert_eq!(
            listing.entries.len(),
            2,
            "no descendant is added to the listing"
        );
        let parent_entry = entry_named(&listing, "Parent");
        assert!(parent_entry.is_dir);
        assert_eq!(parent_entry.state, MeasurementState::Pending);
        assert_eq!(parent_entry.bytes, 0);
        assert!(!listing.complete);
        assert_eq!(
            entry_named(&listing, "top.bin").bytes,
            file_bytes(&root.join("top.bin"))
        );

        // The measurement phase fills the folder in, and still lists one level.
        let mut published = Vec::new();
        let measured = IncrementalAnalyzer::measure_sizes(
            &listing,
            None,
            |_, _| {},
            |update| published.extend_from_slice(update),
        )
        .expect("measured listing");
        assert!(measured.complete);
        let parent_entry = entry_named(&measured, "Parent");
        assert_eq!(parent_entry.state, MeasurementState::Complete);
        assert_eq!(
            parent_entry.bytes,
            file_bytes(&parent.join("direct.bin")) + file_bytes(&grandchild.join("deep.bin")),
            "the folder's size is every file below it, measured without listing any of them"
        );
        assert!(
            measured
                .entries
                .iter()
                .all(|entry| entry.name != "Grandchild" && entry.name != "deep.bin"),
            "grandchildren are measured into the folder's total, never displayed"
        );
        assert!(
            published
                .iter()
                .any(|update| update.state == MeasurementState::Complete),
            "a finished row is published while the walk continues"
        );
    }

    #[test]
    fn recursive_size_changes_the_ranking_without_displaying_grandchildren() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let folder = root.join("Folder");
        let nested = folder.join("Nested");
        fs::create_dir_all(&nested).expect("fixture directories");
        fs::write(root.join("small.bin"), vec![0u8; 4 * 1024]).expect("small file");
        fs::write(nested.join("deep.bin"), vec![0u8; 2 * 1024 * 1024]).expect("deep file");

        let measured = measured_listing(&root);

        assert_eq!(measured.entries[0].name, "Folder");
        assert_eq!(
            measured.entries[0].bytes,
            file_bytes(&nested.join("deep.bin"))
        );
        assert_eq!(measured.entries[1].name, "small.bin");
        assert!(
            measured
                .entries
                .iter()
                .all(|entry| entry.name != "Nested" && entry.name != "deep.bin"),
            "the recursive bytes change the parent's rank; the tree below it is never built"
        );
    }

    #[test]
    fn zero_pending_unavailable_and_partial_rows_are_distinct() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        fs::create_dir(root.join("Empty")).expect("empty directory");
        let closed = root.join("Closed");
        fs::create_dir(&closed).expect("closed directory");
        fs::write(closed.join("secret.bin"), b"x").expect("fixture file");
        let folder = root.join("Folder");
        let closed_below = folder.join("Closed");
        fs::create_dir_all(&closed_below).expect("fixture directories");
        fs::write(folder.join("visible.bin"), vec![0u8; 16 * 1024]).expect("visible file");
        fs::write(closed_below.join("secret.bin"), b"x").expect("fixture file");

        let immediate = root_listing(&root);
        assert_eq!(
            entry_named(&immediate, "Empty").state,
            MeasurementState::Pending
        );

        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000))
            .expect("remove read permission");
        fs::set_permissions(&closed_below, fs::Permissions::from_mode(0o000))
            .expect("remove read permission");
        let result = IncrementalAnalyzer::measure_sizes(&immediate, None, |_, _| {}, |_| {});
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o755))
            .expect("restore read permission");
        fs::set_permissions(&closed_below, fs::Permissions::from_mode(0o755))
            .expect("restore read permission");
        let measured = result.expect("measurement remains best effort");

        let empty = entry_named(&measured, "Empty");
        assert_eq!(empty.state, MeasurementState::Complete);
        assert_eq!(empty.bytes, 0, "a readable empty folder is a measured zero");

        let unavailable = entry_named(&measured, "Closed");
        assert_eq!(
            unavailable.state,
            MeasurementState::Unavailable,
            "a folder that cannot be opened was not measured as zero"
        );

        let partial = entry_named(&measured, "Folder");
        assert_eq!(
            partial.state,
            MeasurementState::Partial,
            "a folder with an unreadable descendant still reports what it could read"
        );
        assert_eq!(partial.bytes, file_bytes(&folder.join("visible.bin")));
        assert!(!measured.issues.is_empty());
    }

    #[test]
    fn a_hard_link_across_sibling_directories_is_counted_once() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let first = root.join("A");
        let second = root.join("B");
        fs::create_dir(&first).expect("fixture directory");
        fs::create_dir(&second).expect("fixture directory");
        let original = first.join("original.bin");
        fs::write(&original, vec![0u8; 128 * 1024]).expect("fixture file");
        fs::hard_link(&original, second.join("link.bin")).expect("hard link");

        let measured = measured_listing(&root);
        let a = entry_named(&measured, "A");
        let b = entry_named(&measured, "B");

        assert_eq!(a.bytes, file_bytes(&original));
        assert_eq!(
            b.bytes, 0,
            "the first row in name order owns the shared inode"
        );
        assert_eq!(
            a.bytes + b.bytes,
            file_bytes(&original),
            "one inode is charged once across the displayed directory"
        );
        assert_eq!(a.state, MeasurementState::Complete);
        assert_eq!(b.state, MeasurementState::Complete);
    }

    #[test]
    fn an_entry_keeps_its_exact_native_path_for_actions() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let name = "a name with spaces and ünïcode.bin";
        fs::write(root.join(name), b"x").expect("fixture file");

        let listing = root_listing(&root);
        let entry = entry_named(&listing, name);

        assert_eq!(
            entry.path,
            root.join(name),
            "the entry keeps the native path it was enumerated from; the label never becomes one"
        );
        assert_eq!(entry.path.file_name(), Some(std::ffi::OsStr::new(name)));
    }

    #[test]
    fn a_measurement_refuses_a_root_replaced_after_the_listing() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        fs::write(root.join("original.bin"), vec![0u8; 4096]).expect("fixture file");
        let listing = root_listing(&root);

        let moved = tempfile::tempdir().expect("moved fixture");
        fs::rename(&root, moved.path().join("measured")).expect("move the measured directory");
        fs::create_dir(&root).expect("replacement directory");
        fs::write(root.join("other.bin"), vec![0u8; 8192]).expect("replacement file");

        let error = IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {})
            .expect_err("a replaced root must not be measured as the one the user saw");
        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_measurement_refuses_a_root_replaced_from_a_measurement_callback() {
        // The root is still the pinned directory while the walk reads it, and the replacement
        // happens between two measurements of that same descriptor. Only resolving the breadcrumb
        // path again before success can see it, so a walk that kept validating children through
        // the descriptor alone would return a listing the caller caches under the new directory.
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let first = root.join("A");
        let second = root.join("B");
        fs::create_dir(&first).expect("first fixture directory");
        fs::create_dir(&second).expect("second fixture directory");
        fs::write(first.join("data.bin"), vec![0u8; 4096]).expect("first fixture file");
        fs::write(second.join("data.bin"), vec![0u8; 8192]).expect("second fixture file");
        let listing = root_listing(&root);
        let root_path = root.clone();
        let moved = tempfile::tempdir().expect("moved fixture");
        let aside = moved.path().join("measured");
        let mut replaced = false;

        let error = IncrementalAnalyzer::measure_sizes(
            &listing,
            None,
            |_, _| {},
            |updates| {
                if replaced || updates.is_empty() {
                    return;
                }
                replaced = true;
                fs::rename(&root_path, &aside).expect("move the measured directory aside");
                fs::create_dir(&root_path).expect("replacement directory");
                fs::write(root_path.join("later.bin"), vec![0u8; 1024]).expect("replacement file");
            },
        )
        .expect_err("a root replaced during the walk must not be reported as measured");

        assert!(replaced, "the callback must have replaced the root");
        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_cancelled_walk_is_an_error_instead_of_a_measured_listing() {
        // The token is cancelled while the last row is measured, so every per-row check has already
        // passed. A listing returned here would make the canvas paint a directory the user left and
        // make the replacement walk wait for it.
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let folder = root.join("Folder");
        fs::create_dir(&folder).expect("fixture directory");
        fs::write(folder.join("data.bin"), vec![0u8; 4096]).expect("fixture file");
        let mut listing = root_listing(&root);
        // A caller-built listing carries no phase-one observations, so nothing after the rows but
        // the checks before success can stop this walk.
        listing.observed.clear();
        let token = CancellationToken::new();
        let cancel_token = token.clone();

        let error = IncrementalAnalyzer::measure_sizes(
            &listing,
            Some(&token),
            |_, _| {},
            |updates| {
                if !updates.is_empty() {
                    cancel_token.cancel();
                }
            },
        )
        .expect_err("a walk cancelled after its rows were measured must not be returned");

        assert!(error.to_lowercase().contains("cancelled"), "{error}");
    }

    #[test]
    fn a_listing_skips_symlinks_and_refuses_a_symlinked_root() {
        let fixture = tempfile::tempdir().expect("fixture");
        let outside = tempfile::tempdir().expect("outside fixture");
        fs::write(outside.path().join("secret.bin"), vec![0u8; 256 * 1024]).expect("outside file");
        let root = fixture_root(&fixture);
        let real = root.join("Real");
        fs::create_dir(&real).expect("real directory");
        fs::write(real.join("data.bin"), vec![0u8; 4096]).expect("fixture file");
        std::os::unix::fs::symlink(&real, root.join("Link")).expect("fixture symlink");
        std::os::unix::fs::symlink(outside.path(), root.join("Outside")).expect("outside symlink");

        let listing = root_listing(&root);
        assert!(
            listing.entries.iter().any(|entry| entry.name == "Real"),
            "a real directory is listed"
        );
        assert!(
            !listing
                .entries
                .iter()
                .any(|entry| entry.name == "Link" || entry.name == "Outside"),
            "a symlinked child must not be listed or followed"
        );

        let error = IncrementalAnalyzer::list_immediate(&root.join("Link"), None)
            .expect_err("a symlinked root is refused");
        assert!(error.contains("symbolic links"), "{error}");
    }

    #[test]
    fn a_listing_refuses_a_root_whose_ancestor_became_a_symlink() {
        // The canvas caches a path, then an ancestor is replaced by a symlink. Opening that cached
        // path must fail instead of enumerating whatever the link now points at.
        let fixture = tempfile::tempdir().expect("fixture");
        let elsewhere = tempfile::tempdir().expect("elsewhere fixture");
        let root = fixture_root(&fixture);
        let real = root.join("Real");
        let child = real.join("Child");
        fs::create_dir_all(&child).expect("fixture directories");
        fs::write(child.join("private.bin"), vec![0u8; 4096]).expect("fixture file");
        let elsewhere_child = elsewhere.path().join("Child");
        fs::create_dir(&elsewhere_child).expect("elsewhere child");
        fs::write(elsewhere_child.join("secret.bin"), vec![0u8; 512 * 1024])
            .expect("elsewhere file");

        let cached_path = child.clone();
        fs::rename(&real, root.join("Moved")).expect("move the real directory");
        std::os::unix::fs::symlink(&elsewhere_child, &real).expect("replace the ancestor");

        let error = IncrementalAnalyzer::list_immediate(&cached_path, None)
            .expect_err("a symlinked ancestor is refused");
        assert!(error.contains("symbolic links"), "{error}");

        // The directory itself is still reachable through the path that has no symlink in it.
        let listing = root_listing(&root.join("Moved").join("Child"));
        assert!(
            listing
                .entries
                .iter()
                .any(|entry| entry.name == "private.bin"),
            "the real directory is still listable"
        );
    }

    #[test]
    fn a_root_that_cannot_be_read_is_an_error_not_an_empty_listing() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let missing = root.join("missing");
        assert!(
            IncrementalAnalyzer::list_immediate(&missing, None).is_err(),
            "a missing root must not look like a measured empty directory"
        );

        let file = root.join("file.bin");
        fs::write(&file, b"x").expect("fixture file");
        assert!(
            IncrementalAnalyzer::list_immediate(&file, None).is_err(),
            "a non-directory root has no listing"
        );
    }

    #[test]
    fn an_empty_directory_is_measured_as_zero_and_not_as_unmeasured() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        fs::create_dir(root.join("Empty")).expect("empty directory");

        let listing = measured_listing(&root);
        let entry = entry_named(&listing, "Empty");

        assert_eq!(entry.bytes, 0);
        assert_eq!(
            entry.state,
            MeasurementState::Complete,
            "a readable empty folder is measured as zero, not left unknown"
        );
        assert!(listing.issues.is_empty());
    }

    #[test]
    fn an_empty_directory_that_gains_a_child_between_phases_is_refused() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let listing = root_listing(&root);
        assert!(listing.entries.is_empty());

        fs::write(root.join("appeared.bin"), vec![0u8; 4096]).expect("new fixture file");

        let error = IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {})
            .expect_err("a directory that gained a child must not be cached as a measured zero");
        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_same_kind_replacement_between_phases_is_refused() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let folder = root.join("Folder");
        fs::create_dir(&folder).expect("fixture directory");
        fs::write(folder.join("original.bin"), vec![0u8; 4096]).expect("fixture file");
        let listing = root_listing(&root);

        // The name and kind are unchanged: only the identity of the directory differs.
        fs::rename(&folder, root.join("Moved")).expect("move the original directory");
        fs::create_dir(&folder).expect("replacement directory");
        fs::write(folder.join("replacement.bin"), vec![0u8; 8192]).expect("replacement file");

        let error = IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {})
            .expect_err("a same-kind replacement must not be measured as the listed folder");
        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_child_removed_between_phases_is_refused() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let file = root.join("removed.bin");
        fs::write(&file, vec![0u8; 4096]).expect("fixture file");
        let listing = root_listing(&root);

        fs::remove_file(&file).expect("remove the listed child");

        let error = IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {})
            .expect_err("a removed child must not be reported as an unavailable partial result");
        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_child_replaced_while_it_is_measured_is_refused() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        let first = root.join("A");
        let second = root.join("B");
        fs::create_dir(&first).expect("first fixture directory");
        fs::create_dir(&second).expect("second fixture directory");
        fs::write(first.join("data.bin"), vec![0u8; 4096]).expect("first fixture file");
        fs::write(second.join("data.bin"), vec![0u8; 4096]).expect("second fixture file");
        let listing = root_listing(&root);
        let first_path = first.clone();
        let moved = root.join("A-moved");

        let error = IncrementalAnalyzer::measure_sizes(
            &listing,
            None,
            |_, _| {},
            |updates| {
                if updates.iter().any(|update| update.path == first_path) && !moved.exists() {
                    // Replace the row after its size was measured, before the walk can publish a
                    // finished listing for it.
                    fs::rename(&first_path, &moved).expect("move the measured directory");
                    fs::create_dir(&first_path).expect("replacement directory");
                    fs::write(first_path.join("later.bin"), vec![0u8; 8192])
                        .expect("replacement file");
                }
            },
        )
        .expect_err("a directory replaced after measuring must not be accepted");

        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_cancelled_enumeration_is_an_error_instead_of_a_listing() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        fs::write(root.join("data.bin"), b"x").expect("fixture file");
        let token = CancellationToken::new();
        token.cancel();
        let directory = AnchoredDirectory::open(&root).expect("open fixture root");

        let error = directory
            .entry_names_cancellable(Some(&token))
            .expect_err("a cancelled stream must stop before reading names");
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    }

    #[test]
    fn a_cancelled_measurement_is_an_error_instead_of_a_partial_result() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixture_root(&fixture);
        fs::write(root.join("data.bin"), b"x").expect("fixture file");
        let listing = root_listing(&root);
        let token = CancellationToken::new();
        token.cancel();

        let result = IncrementalAnalyzer::measure_sizes(&listing, Some(&token), |_, _| {}, |_| {});

        assert!(result.is_err(), "cancellation must not look like a listing");
    }
}
