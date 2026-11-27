use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::cancellation::CancellationToken;
use crate::config::Config;
use crate::safety::dirs_home;
use crate::scan_utils::{
    is_excluded_directory, is_excluded_file, is_icloud_dataless, is_version_controlled_tree,
    safe_user_scan_roots,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub hash: String,
    pub size: u64,
    pub files: Vec<String>,
}

/// What a duplicate scan progress callback is reporting. The phases count different work, so a
/// view must not present one count as another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuplicatePhase {
    /// Walking the roots and grouping candidate files by size. The count is walk entries.
    Enumerating,
    /// Reading the first 4 KiB of candidates that share a size. The file is named before the
    /// read starts, because a candidate can be stored on a slow volume even though only a prefix
    /// is read.
    PrefixHashing,
    /// Reading a candidate end to end because its 4 KiB prefix matched. The count is files whose
    /// full hash has finished, which says nothing about how far the walk got.
    Hashing,
}

pub struct DuplicateFinder;

impl DuplicateFinder {
    pub fn find_duplicates<F>(
        paths: &[PathBuf],
        min_size: u64,
        cancellation: Option<&CancellationToken>,
        mut progress: F,
    ) -> Vec<DuplicateGroup>
    where
        F: FnMut(usize, &str, DuplicatePhase),
    {
        let min_size = min_size.max(1);
        let Ok(protection_rules) = Config::default().load_protection_rules() else {
            return Vec::new();
        };
        let uid = unsafe { libc::getuid() };

        // 1. Group files by exact size, skipping duplicate hardlink identities.
        let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        let mut seen_files = HashSet::new();
        let mut scanned_count: usize = 0;

        for root in safe_user_scan_roots(paths) {
            let walker = WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    let walkable = entry.depth() == 0
                        || (!entry.file_type().is_symlink()
                            && !is_excluded_directory(entry.path()));
                    // A version-controlled working tree is skipped whole: its files belong to the
                    // project, and two clones are not copies to thin out file by file.
                    walkable
                        && !(entry.file_type().is_dir() && is_version_controlled_tree(entry.path()))
                });
            for entry in walker.filter_map(Result::ok) {
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return Vec::new();
                }
                scanned_count += 1;
                if scanned_count.is_multiple_of(500) {
                    progress(
                        scanned_count,
                        &entry.path().to_string_lossy(),
                        DuplicatePhase::Enumerating,
                    );
                }

                let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                    continue;
                };
                if meta.file_type().is_symlink()
                    || !meta.is_file()
                    || meta.uid() != uid
                    || is_icloud_dataless(&meta)
                    || is_excluded_file(entry.path())
                    || meta.len() < min_size
                    || protection_rules.protects_checked(entry.path())
                {
                    continue;
                }
                if !seen_files.insert((meta.dev(), meta.ino())) {
                    continue;
                }
                by_size
                    .entry(meta.len())
                    .or_default()
                    .push(entry.into_path());
            }
        }

        // Keep only sizes with at least 2 files
        by_size.retain(|_, files| files.len() >= 2);

        // 2. Fast pass: hash first 4KB prefix. The file is named before each read because the
        // pass runs after the walk stopped reporting and a slow volume must not look frozen.
        let mut prefix_hashed_count: usize = 0;
        let mut prefix_groups: HashMap<(u64, [u8; 32]), Vec<PathBuf>> = HashMap::new();
        for (size, files) in by_size {
            for file in files {
                if let Some(token) = cancellation {
                    if token.is_cancelled() {
                        return Vec::new();
                    }
                }
                progress(
                    prefix_hashed_count,
                    &file.to_string_lossy(),
                    DuplicatePhase::PrefixHashing,
                );
                if let Ok(prefix_hash) = Self::hash_prefix(&file, 4096) {
                    prefix_hashed_count += 1;
                    prefix_groups
                        .entry((size, prefix_hash))
                        .or_default()
                        .push(file);
                }
            }
        }

        prefix_groups.retain(|_, files| files.len() >= 2);

        // 3. Full pass: hash entire file for prefix collisions. Hashing a large file takes long
        // enough that the walk's last report would look frozen, so the file is named before its
        // hash starts.
        let mut hashed_count: usize = 0;
        let mut full_groups: HashMap<(u64, String), Vec<String>> = HashMap::new();
        for ((size, _), files) in prefix_groups {
            for file in files {
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return Vec::new();
                }
                progress(
                    hashed_count,
                    &file.to_string_lossy(),
                    DuplicatePhase::Hashing,
                );
                if let Ok(full_hash) = Self::hash_full(&file, cancellation) {
                    hashed_count += 1;
                    full_groups
                        .entry((size, full_hash))
                        .or_default()
                        .push(file.to_string_lossy().to_string());
                } else if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return Vec::new();
                }
            }
        }

        let mut results = Vec::new();
        for ((size, hash), mut files) in full_groups {
            if files.len() >= 2 {
                order_by_keeper_preference(&mut files);
                results.push(DuplicateGroup { hash, size, files });
            }
        }

        results.sort_by_key(|a| std::cmp::Reverse(a.size.saturating_mul(a.files.len() as u64)));
        results
    }

    fn hash_prefix(path: &Path, prefix_len: usize) -> io::Result<[u8; 32]> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let mut buffer = vec![0u8; prefix_len];
        let mut total_read = 0usize;
        while total_read < prefix_len {
            match file.read(&mut buffer[total_read..]) {
                Ok(0) => break,
                Ok(n) => total_read += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        let mut hasher = Sha256::new();
        hasher.update(&buffer[..total_read]);
        let result = hasher.finalize();
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&result);
        Ok(arr)
    }

    pub(crate) fn hash_full(
        path: &Path,
        cancellation: Option<&CancellationToken>,
    ) -> io::Result<String> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            if cancellation.is_some_and(CancellationToken::is_cancelled) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "operation cancelled",
                ));
            }
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buffer[..n]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        let result = hasher.finalize();
        Ok(format!("{:x}", result))
    }
}

/// Order the files of one duplicate group so the copy to keep comes first.
///
/// The kept copy is the one in the most deliberate location: Pictures, then Documents, then
/// Desktop, then any other folder, and Downloads last. Within one location the oldest file is kept
/// (it is most likely the original), then the shortest path, then the path text, so the order is
/// stable. Every view that pre-selects redundant copies uses this order through
/// [`redundant_copies`].
pub fn order_by_keeper_preference(files: &mut [String]) {
    let home = dirs_home();
    let rank = |path: &str| -> u8 {
        let Some(home) = home.as_ref() else {
            return 3;
        };
        let path = Path::new(path);
        let under = |name: &str| path.starts_with(home.join(name));
        if under("Pictures") {
            0
        } else if under("Documents") {
            1
        } else if under("Desktop") {
            2
        } else if under("Downloads") {
            4
        } else {
            3
        }
    };
    let modified = |path: &str| {
        std::fs::symlink_metadata(path)
            .and_then(|meta| meta.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    };
    files.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| modified(a).cmp(&modified(b)))
            .then_with(|| a.len().cmp(&b.len()))
            .then_with(|| a.cmp(b))
    });
}

/// Every copy except the preferred one of each group, as a starting selection for review.
pub fn redundant_copies(groups: &[DuplicateGroup]) -> Vec<String> {
    groups
        .iter()
        .flat_map(|group| group.files.iter().skip(1).cloned())
        .collect()
}

/// How thoroughly [`verify_duplicate_selection`] re-reads the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuplicateCheck {
    /// Metadata only: type, size and identity. Cheap enough for staging on the UI thread.
    Metadata,
    /// Metadata plus a full SHA-256 of every selected copy and of the kept copy. Used right
    /// before anything moves.
    Content,
}

/// Prove that trashing `selected` leaves a byte-identical copy of every touched group.
///
/// Each selected file must still be a regular, non-symlinked file of the group's size (and, with
/// [`DuplicateCheck::Content`], of the group's hash). Each touched group must keep at least one
/// unselected copy that is a regular, non-symlinked file of the same size and hash on a different
/// inode than every selected copy, so a hard link or a symlink to the selected file never counts
/// as the surviving copy. Any doubt fails closed.
pub fn verify_duplicate_selection(
    groups: &[DuplicateGroup],
    selected: &[PathBuf],
    check: DuplicateCheck,
) -> Result<(), String> {
    let selected_strings: Vec<String> = selected
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    for path in &selected_strings {
        if !groups.iter().any(|group| group.files.contains(path)) {
            return Err(format!(
                "Selected path is not part of a reviewed duplicate group: {path}"
            ));
        }
    }

    for group in groups {
        let chosen: Vec<&String> = group
            .files
            .iter()
            .filter(|file| selected_strings.contains(file))
            .collect();
        if chosen.is_empty() {
            continue;
        }
        if chosen.len() == group.files.len() {
            return Err("At least one copy in every duplicate group must be preserved".into());
        }

        let mut chosen_identities = Vec::with_capacity(chosen.len());
        for file in &chosen {
            let meta = regular_file_metadata(file)
                .ok_or_else(|| format!("Duplicate selection changed before execution: {file}"))?;
            if meta.len() != group.size {
                return Err(format!(
                    "Duplicate copy is no longer identical to its group: {file}"
                ));
            }
            if check == DuplicateCheck::Content
                && DuplicateFinder::hash_full(Path::new(file.as_str()), None)
                    .ok()
                    .as_deref()
                    != Some(group.hash.as_str())
            {
                return Err(format!(
                    "Duplicate copy is no longer identical to its group: {file}"
                ));
            }
            chosen_identities.push((meta.dev(), meta.ino()));
        }

        let survivor = group
            .files
            .iter()
            .filter(|file| !selected_strings.contains(file))
            .any(|file| {
                let Some(meta) = regular_file_metadata(file) else {
                    return false;
                };
                if meta.len() != group.size || chosen_identities.contains(&(meta.dev(), meta.ino()))
                {
                    return false;
                }
                check == DuplicateCheck::Metadata
                    || DuplicateFinder::hash_full(Path::new(file.as_str()), None)
                        .ok()
                        .as_deref()
                        == Some(group.hash.as_str())
            });
        if !survivor {
            return Err(
                "Duplicate cleanup cancelled because no verified surviving copy remains".into(),
            );
        }
    }
    Ok(())
}

/// Metadata of a regular, non-symlinked file owned by the current user.
fn regular_file_metadata(path: &str) -> Option<std::fs::Metadata> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.uid() != unsafe { libc::getuid() } {
        return None;
    }
    Some(meta)
}
