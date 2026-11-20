use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::cancellation::CancellationToken;
use crate::scan_utils::{is_excluded_directory, is_excluded_file, safe_user_scan_roots};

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
        // 1. Group files by exact size, skipping duplicate hardlink identities.
        let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        let mut seen_files = HashSet::new();
        let mut scanned_count: usize = 0;

        for root in safe_user_scan_roots(paths) {
            let walker = WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| !is_excluded_directory(entry.path()));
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
                if !meta.is_file() || is_excluded_file(entry.path()) || meta.len() < min_size {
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
                if let Ok(full_hash) = Self::hash_full(&file) {
                    hashed_count += 1;
                    full_groups
                        .entry((size, full_hash))
                        .or_default()
                        .push(file.to_string_lossy().to_string());
                }
            }
        }

        let mut results = Vec::new();
        for ((size, hash), files) in full_groups {
            if files.len() >= 2 {
                results.push(DuplicateGroup { hash, size, files });
            }
        }

        results.sort_by_key(|a| std::cmp::Reverse(a.size * a.files.len() as u64));
        results
    }

    fn hash_prefix(path: &Path, prefix_len: usize) -> io::Result<[u8; 32]> {
        let mut file = File::open(path)?;
        let mut buffer = vec![0u8; prefix_len];
        let bytes_read = file.read(&mut buffer)?;
        let mut hasher = Sha256::new();
        hasher.update(&buffer[..bytes_read]);
        let result = hasher.finalize();
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&result);
        Ok(arr)
    }

    fn hash_full(path: &Path) -> io::Result<String> {
        let mut file = File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            let bytes_read = file.read(&mut buffer)?;
            if bytes_read == 0 {
                break;
            }
            hasher.update(&buffer[..bytes_read]);
        }
        let result = hasher.finalize();
        Ok(format!("{:x}", result))
    }
}
