use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use walkdir::WalkDir;

use crate::cancellation::CancellationToken;
use crate::config::Config;
use crate::scan_utils::{
    is_excluded_directory, is_excluded_file, is_icloud_dataless, safe_user_scan_roots,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeOldFile {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: String,
    pub extension: String,
}

pub struct LargeOldFileScanner;

impl LargeOldFileScanner {
    pub fn scan<F>(
        paths: &[PathBuf],
        min_size: u64,
        older_than_days: Option<u64>,
        cancellation: Option<&CancellationToken>,
        mut progress: F,
    ) -> Vec<LargeOldFile>
    where
        F: FnMut(usize, &str),
    {
        let Ok(protection_rules) = Config::default().load_protection_rules() else {
            return Vec::new();
        };
        let uid = unsafe { libc::getuid() };
        let cutoff = older_than_days.and_then(|days| {
            SystemTime::now().checked_sub(Duration::from_secs(days.saturating_mul(86400)))
        });
        let mut results = Vec::new();
        let mut scanned: usize = 0;

        for root in safe_user_scan_roots(paths) {
            let walker = WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    entry.depth() == 0
                        || (!entry.file_type().is_symlink() && !is_excluded_directory(entry.path()))
                });
            for entry in walker.filter_map(Result::ok) {
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return Vec::new();
                }
                scanned += 1;
                if scanned.is_multiple_of(500) {
                    progress(scanned, &entry.path().to_string_lossy());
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
                // An unknown modification time must never make a file look old.
                let mtime = meta.modified().unwrap_or_else(|_| SystemTime::now());
                if cutoff.is_some_and(|cut| mtime > cut) {
                    continue;
                }
                let dt: DateTime<Utc> = mtime.into();
                let path = entry.into_path();
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let extension = path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();

                results.push(LargeOldFile {
                    path: path.to_string_lossy().to_string(),
                    name,
                    size: meta.len(),
                    modified: dt.to_rfc3339(),
                    extension,
                });
            }
        }

        results.sort_by_key(|a| std::cmp::Reverse(a.size));
        results
    }
}
