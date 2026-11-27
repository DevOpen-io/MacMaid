use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, SystemTime};

use crate::cancellation::CancellationToken;
use crate::config::Config;
use crate::safety::{dirs_home, require_utf8_trash_target, PathSafety};
use crate::scan_utils::is_icloud_dataless;

/// A partial download younger than this may still be in progress in a browser, so it is not
/// offered. Browsers keep writing to the same file, so its modification time stays fresh while
/// the download runs.
pub const INCOMPLETE_MIN_AGE_DAYS: u64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub category: String,
    pub age_days: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartDownloadsReport {
    pub total_bytes: u64,
    pub installers: Vec<DownloadItem>,
    pub archives: Vec<DownloadItem>,
    pub incomplete: Vec<DownloadItem>,
    pub duplicates: Vec<DownloadItem>,
}

pub struct SmartDownloadsScanner;

impl SmartDownloadsScanner {
    pub fn scan(
        older_than_days: u64,
        cancellation: Option<&CancellationToken>,
    ) -> SmartDownloadsReport {
        let Ok(protection_rules) = Config::default().load_protection_rules() else {
            return SmartDownloadsReport::default();
        };
        let home = match dirs_home() {
            Some(h) => h,
            None => return SmartDownloadsReport::default(),
        };
        let downloads = home.join("Downloads");
        let uid = unsafe { libc::getuid() };
        if PathSafety::reject_symlink_ancestors(&downloads).is_err() {
            return SmartDownloadsReport::default();
        }
        let Ok(dir_meta) = std::fs::symlink_metadata(&downloads) else {
            return SmartDownloadsReport::default();
        };
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() || dir_meta.uid() != uid {
            return SmartDownloadsReport::default();
        }

        let mut report = SmartDownloadsReport::default();
        let now = SystemTime::now();

        if let Ok(entries) = fs::read_dir(&downloads) {
            for entry in entries.flatten() {
                if let Some(token) = cancellation {
                    if token.is_cancelled() {
                        return SmartDownloadsReport::default();
                    }
                }

                let path = entry.path();
                if require_utf8_trash_target(&path).is_err() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                let meta = match std::fs::symlink_metadata(&path) {
                    Ok(meta) => meta,
                    Err(_) => continue,
                };
                if meta.file_type().is_symlink()
                    || !meta.is_file()
                    || meta.uid() != uid
                    || is_icloud_dataless(&meta)
                    || protection_rules.protects_checked(&path)
                {
                    continue;
                }

                let size = meta.len();
                let mtime = meta.modified().unwrap_or(now);
                let age_days = now
                    .duration_since(mtime)
                    .unwrap_or(Duration::ZERO)
                    .as_secs()
                    / 86400;

                let lower_name = name.to_lowercase();
                let item = DownloadItem {
                    name: name.clone(),
                    path: path.to_string_lossy().to_string(),
                    size,
                    category: String::new(),
                    age_days,
                };

                if lower_name.ends_with(".crdownload")
                    || lower_name.ends_with(".part")
                    || lower_name.ends_with(".download")
                {
                    if age_days >= INCOMPLETE_MIN_AGE_DAYS.max(older_than_days) {
                        let mut it = item;
                        it.category = "incomplete".into();
                        report.total_bytes += size;
                        report.incomplete.push(it);
                    }
                } else if lower_name.ends_with(".dmg")
                    || lower_name.ends_with(".pkg")
                    || lower_name.ends_with(".iso")
                {
                    if age_days >= older_than_days {
                        let mut it = item;
                        it.category = "installer".into();
                        report.total_bytes += size;
                        report.installers.push(it);
                    }
                } else if lower_name.ends_with(".zip")
                    || lower_name.ends_with(".tar.gz")
                    || lower_name.ends_with(".tgz")
                    || lower_name.ends_with(".tar")
                    || lower_name.ends_with(".7z")
                    || lower_name.ends_with(".rar")
                {
                    if age_days >= older_than_days {
                        let mut it = item;
                        it.category = "archive".into();
                        report.total_bytes += size;
                        report.archives.push(it);
                    }
                } else if is_verified_copy(&downloads, &name, &meta) {
                    let mut it = item;
                    it.category = "duplicate".into();
                    report.total_bytes += size;
                    report.duplicates.push(it);
                }
            }
        }

        report
    }
}

/// The name a numbered or "copy" download would have had without the suffix, if it has one.
///
/// `Report (2).pdf`, `Report copy.pdf` and `Report kopya.pdf` all map to `Report.pdf`.
pub fn original_name_for_copy(name: &str) -> Option<String> {
    let path = std::path::Path::new(name);
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let lower = stem.to_lowercase();
    let base = if lower.ends_with(" copy") || lower.ends_with(" kopya") {
        stem[..stem.rfind(' ')?].to_string()
    } else {
        let open = stem.rfind(" (")?;
        let digits = stem.strip_suffix(')')?.get(open + 2..)?;
        if digits.is_empty() || !digits.chars().all(|character| character.is_ascii_digit()) {
            return None;
        }
        stem[..open].to_string()
    };
    if base.is_empty() {
        return None;
    }
    Some(format!("{base}{extension}"))
}

/// A download whose name marks it as a copy *and* whose unsuffixed original sits beside it with
/// the same size and the same content. A name alone (`Invoice (2).pdf`) is never enough.
fn is_verified_copy(downloads: &std::path::Path, name: &str, meta: &fs::Metadata) -> bool {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let Some(original_name) = original_name_for_copy(name) else {
        return false;
    };
    let original = downloads.join(original_name);
    let Ok(original_meta) = fs::symlink_metadata(&original) else {
        return false;
    };
    if original_meta.file_type().is_symlink()
        || !original_meta.is_file()
        || original_meta.len() != meta.len()
        || (original_meta.dev(), original_meta.ino()) == (meta.dev(), meta.ino())
        || is_icloud_dataless(&original_meta)
    {
        return false;
    }
    let digest = |path: &std::path::Path| -> Option<Vec<u8>> {
        let mut file = fs::File::open(path).ok()?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            let read = file.read(&mut buffer).ok()?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Some(hasher.finalize().to_vec())
    };
    let copy = downloads.join(name);
    matches!((digest(&original), digest(&copy)), (Some(a), Some(b)) if a == b)
}
