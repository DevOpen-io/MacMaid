use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::fs_ops::rename_exclusive;
use crate::reporting::AuditLogger;
use crate::safety::PathSafety;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorableItem {
    pub operation_id: String,
    pub timestamp: String,
    pub original_path: String,
    pub trash_path: String,
    pub label: String,
    pub bytes: u64,
    pub exists_in_trash: bool,
}

pub struct RecoveryCenter;

impl RecoveryCenter {
    pub fn list_restorable(limit: usize) -> Vec<RestorableItem> {
        let logger = AuditLogger::default();
        let records = logger.read_history(limit.saturating_mul(4).max(limit));
        let mut restorable = Vec::new();
        let mut seen_trash_paths = std::collections::HashSet::new();

        // Completed item records are authoritative.
        for record in &records {
            if record.event_type.as_deref() != Some("item") || record.status != "success" {
                continue;
            }
            if let (Some(trash_str), Some(orig_str)) = (&record.trash_path, &record.path) {
                let trash_path = PathBuf::from(trash_str);
                let exists = trash_path.exists()
                    && identity_matches(record.trash_identity.as_deref(), &trash_path);
                seen_trash_paths.insert(trash_str.clone());
                restorable.push(RestorableItem {
                    operation_id: record.operation_id.clone(),
                    timestamp: record.timestamp.clone(),
                    original_path: orig_str.clone(),
                    trash_path: trash_str.clone(),
                    label: record.label.clone().unwrap_or_else(|| {
                        trash_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string()
                    }),
                    bytes: record.processed_estimated_bytes,
                    exists_in_trash: exists,
                });
                if restorable.len() >= limit {
                    return restorable;
                }
            }
        }

        // A pending intent is the crash window: the move may have completed, but the success
        // record did not. It becomes restorable only when the destination exists and its identity
        // still matches the identity captured before the move. A missing destination or a reused
        // Trash name stays non-restorable.
        for record in &records {
            if record.event_type.as_deref() != Some("trash-intent") || record.status != "pending" {
                continue;
            }
            let (Some(trash_str), Some(orig_str)) = (&record.trash_path, &record.path) else {
                continue;
            };
            if seen_trash_paths.contains(trash_str) {
                continue;
            }
            let trash_path = PathBuf::from(trash_str);
            if !trash_path.exists()
                || !identity_matches(record.trash_identity.as_deref(), &trash_path)
            {
                continue;
            }
            seen_trash_paths.insert(trash_str.clone());
            restorable.push(RestorableItem {
                operation_id: record.operation_id.clone(),
                timestamp: record.timestamp.clone(),
                original_path: orig_str.clone(),
                trash_path: trash_str.clone(),
                label: record.label.clone().unwrap_or_else(|| {
                    trash_path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string()
                }),
                bytes: record.processed_estimated_bytes,
                exists_in_trash: true,
            });
            if restorable.len() >= limit {
                break;
            }
        }

        restorable
    }

    pub fn restore(trash_path: &Path, original_path: &Path) -> Result<PathBuf, String> {
        let verified_trash =
            PathSafety::validate_restore_source(trash_path).map_err(|e| e.to_string())?;
        let destination =
            PathSafety::validate_restore_destination(original_path).map_err(|e| e.to_string())?;

        if std::fs::symlink_metadata(&destination).is_ok() {
            return Err(format!(
                "Original path already exists: {}",
                destination.display()
            ));
        }
        let recorded_identity = AuditLogger::default()
            .read_history(usize::MAX)
            .into_iter()
            .find(|record| {
                let completed =
                    record.event_type.as_deref() == Some("item") && record.status == "success";
                let pending = record.event_type.as_deref() == Some("trash-intent")
                    && record.status == "pending";
                (completed || pending) && record.trash_path.as_deref() == verified_trash.to_str()
            })
            .and_then(|record| record.trash_identity);
        if !identity_matches(recorded_identity.as_deref(), &verified_trash) {
            return Err(format!(
                "The item in Trash is no longer the one MacMaid moved there: {}",
                verified_trash.display()
            ));
        }

        let authorize = || -> Result<(), crate::safety::PathSafetyError> {
            PathSafety::validate_restore_source(&verified_trash)?;
            PathSafety::validate_restore_destination(&destination)?;
            Ok(())
        };
        rename_exclusive(&verified_trash, &destination, authorize).map_err(|e| e.to_string())?;
        AuditLogger::default()
            .log_restore(
                &uuid::Uuid::new_v4().to_string(),
                &verified_trash,
                &destination,
            )
            .map_err(|error| error.to_string())?;
        Ok(destination)
    }
}

/// Whether the item at `trash_path` is the one an audit record describes.
///
/// A record without an identity cannot prove which object it describes, so it is not restorable.
/// The old behavior accepted every such record, which let any file that later took the same Trash
/// name be restored to the recorded original location.
fn identity_matches(recorded: Option<&str>, trash_path: &Path) -> bool {
    let Some(expected) = recorded else {
        return false;
    };
    crate::reporting::trash_identity_of(trash_path).as_deref() == Some(expected)
}
