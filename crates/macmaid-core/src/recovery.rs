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
        let records = logger.read_history(limit * 3);
        let mut restorable = Vec::new();

        for record in records {
            if record.event_type.as_deref() != Some("item") || record.status != "success" {
                continue;
            }
            if let (Some(trash_str), Some(orig_str)) = (&record.trash_path, &record.path) {
                let trash_path = PathBuf::from(trash_str);
                let exists = trash_path.exists();
                restorable.push(RestorableItem {
                    operation_id: record.operation_id,
                    timestamp: record.timestamp,
                    original_path: orig_str.clone(),
                    trash_path: trash_str.clone(),
                    label: record.label.unwrap_or_else(|| {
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
                    break;
                }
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
