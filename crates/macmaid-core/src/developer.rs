use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::cancellation::CancellationToken;
use crate::cleaner::Cleaner;
use crate::safety::dirs_home;
use crate::system::size_of;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeveloperSection {
    pub name: String,
    pub path: Option<String>,
    pub bytes: u64,
    pub description: String,
    pub cleanable: bool,
    pub action_type: String, // "delete_children", "command", "trash"
}

pub struct DeveloperStorageCenter;

impl DeveloperStorageCenter {
    pub fn scan_storage(cancellation: Option<&CancellationToken>) -> Vec<DeveloperSection> {
        let mut sections = Vec::new();
        let home = match dirs_home() {
            Some(h) => h,
            None => return sections,
        };

        // 1. Xcode DerivedData
        let derived_data = home.join("Library/Developer/Xcode/DerivedData");
        if derived_data.exists() {
            let bytes = size_of(&derived_data, cancellation);
            sections.push(DeveloperSection {
                name: "Xcode DerivedData".into(),
                path: Some(derived_data.to_string_lossy().to_string()),
                bytes,
                description: "Build artifacts, intermediate files, and module indexes".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 2. iOS DeviceSupport
        let device_support = home.join("Library/Developer/Xcode/iOS DeviceSupport");
        if device_support.exists() {
            let bytes = size_of(&device_support, cancellation);
            sections.push(DeveloperSection {
                name: "Xcode iOS DeviceSupport".into(),
                path: Some(device_support.to_string_lossy().to_string()),
                bytes,
                description: "Symbols for previously connected iOS devices; needed to symbolicate their crash logs and re-copied when a device reconnects".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 3. CoreSimulator Caches
        let sim_caches = home.join("Library/Developer/CoreSimulator/Caches");
        if sim_caches.exists() {
            let bytes = size_of(&sim_caches, cancellation);
            sections.push(DeveloperSection {
                name: "iOS Simulator Caches".into(),
                path: Some(sim_caches.to_string_lossy().to_string()),
                bytes,
                description: "iOS Simulator assets and runtime caches".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 4. Cargo Registry & Git Cache
        let cargo_cache = home.join(".cargo/registry/cache");
        if cargo_cache.exists() {
            let bytes = size_of(&cargo_cache, cancellation);
            sections.push(DeveloperSection {
                name: "Rust / Cargo Registry Archives".into(),
                path: Some(cargo_cache.to_string_lossy().to_string()),
                bytes,
                description: "Downloaded .crate archive packages".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        let cargo_git = home.join(".cargo/git/db");
        if cargo_git.exists() {
            let bytes = size_of(&cargo_git, cancellation);
            sections.push(DeveloperSection {
                name: "Rust / Cargo Git Repositories".into(),
                path: Some(cargo_git.to_string_lossy().to_string()),
                bytes,
                description: "Cloned git dependencies for Cargo projects".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 5. Node.js (npm, pnpm, yarn, bun)
        let npm = home.join(".npm");
        if npm.exists() {
            let bytes = size_of(&npm, cancellation);
            sections.push(DeveloperSection {
                name: "npm Cache".into(),
                path: Some(npm.to_string_lossy().to_string()),
                bytes,
                description: "Global tarball download cache for npm".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        let pnpm = home.join("Library/pnpm/store");
        if pnpm.exists() {
            let bytes = size_of(&pnpm, cancellation);
            sections.push(DeveloperSection {
                name: "pnpm Store".into(),
                path: Some(pnpm.to_string_lossy().to_string()),
                bytes,
                description: "Hard-linked content-addressable package store".into(),
                cleanable: false, // Managed via `pnpm store prune`
                action_type: "command".into(),
            });
        }

        let bun = home.join(".bun/install/cache");
        if bun.exists() {
            let bytes = size_of(&bun, cancellation);
            sections.push(DeveloperSection {
                name: "Bun Cache".into(),
                path: Some(bun.to_string_lossy().to_string()),
                bytes,
                description: "Bun package install cache".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 6. Python (pip, poetry)
        let pip = home.join("Library/Caches/pip");
        if pip.exists() {
            let bytes = size_of(&pip, cancellation);
            sections.push(DeveloperSection {
                name: "pip Cache".into(),
                path: Some(pip.to_string_lossy().to_string()),
                bytes,
                description: "Python wheel and source download cache".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // Poetry keeps project virtual environments in `pypoetry/virtualenvs`. Those hold installed
        // packages and are not a cache, so only the package cache and the wheel artifacts are
        // offered; the environments are never part of a cleanable section.
        let poetry_cache = home.join("Library/Caches/pypoetry/cache");
        if poetry_cache.exists() {
            let bytes = size_of(&poetry_cache, cancellation);
            sections.push(DeveloperSection {
                name: "Poetry Cache".into(),
                path: Some(poetry_cache.to_string_lossy().to_string()),
                bytes,
                description: "Poetry package metadata cache; virtual environments are kept".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        let poetry_artifacts = home.join("Library/Caches/pypoetry/artifacts");
        if poetry_artifacts.exists() {
            let bytes = size_of(&poetry_artifacts, cancellation);
            sections.push(DeveloperSection {
                name: "Poetry Artifacts".into(),
                path: Some(poetry_artifacts.to_string_lossy().to_string()),
                bytes,
                description: "Downloaded Poetry wheels and sdists; virtual environments are kept"
                    .into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 7. Gradle
        let gradle = home.join(".gradle/caches");
        if gradle.exists() {
            let bytes = size_of(&gradle, cancellation);
            sections.push(DeveloperSection {
                name: "Gradle Caches".into(),
                path: Some(gradle.to_string_lossy().to_string()),
                bytes,
                description: "Downloaded dependencies and transform caches for Gradle".into(),
                cleanable: true,
                action_type: "delete_children".into(),
            });
        }

        // 8. Container runtime VMs (Docker Desktop, OrbStack, Colima, Lima) are reported by
        // `crate::container_runtimes`, which is read-only and never part of a cleanable section.

        // 9. Android Virtual Devices (AVD)
        let avd_dir = home.join(".android/avd");
        if avd_dir.exists() {
            let bytes = size_of(&avd_dir, cancellation);
            sections.push(DeveloperSection {
                name: "Android Virtual Devices (AVD)".into(),
                path: Some(avd_dir.to_string_lossy().to_string()),
                bytes,
                description: "Configured Android emulator virtual device disks".into(),
                cleanable: false,
                action_type: "info".into(),
            });
        }

        sections.sort_by_key(|a| std::cmp::Reverse(a.bytes));
        sections
    }

    /// Every path a cleanable developer section may point at, without measuring anything.
    ///
    /// Smart Clean revalidates a developer item against this list at execution, so a forged or
    /// stale item cannot turn another allowed root (for example `~/.m2/repository`) into a
    /// recursive cleanup target. A test keeps this list in step with [`Self::scan_storage`].
    pub fn cleanable_section_paths() -> Vec<PathBuf> {
        let Some(home) = dirs_home() else {
            return Vec::new();
        };
        [
            "Library/Developer/Xcode/DerivedData",
            "Library/Developer/Xcode/iOS DeviceSupport",
            "Library/Developer/CoreSimulator/Caches",
            ".cargo/registry/cache",
            ".cargo/git/db",
            ".npm",
            ".bun/install/cache",
            "Library/Caches/pip",
            "Library/Caches/pypoetry/cache",
            "Library/Caches/pypoetry/artifacts",
            ".gradle/caches",
        ]
        .iter()
        .map(|relative| home.join(relative))
        .collect()
    }

    pub fn validate_developer_path(raw: &Path) -> Result<PathBuf, crate::safety::PathSafetyError> {
        let path = crate::safety::PathSafety::lexical(raw)?;
        let home = dirs_home().ok_or_else(|| {
            crate::safety::PathSafetyError::EmptyOrSuspicious("no home directory".into())
        })?;
        if path == home || !path.starts_with(&home) {
            return Err(crate::safety::PathSafetyError::OutsideCleanupRoots(path));
        }
        crate::safety::PathSafety::default().validate_deletion_path(&path)?;
        crate::safety::PathSafety::reject_symlink_ancestors(&path)?;
        Ok(path)
    }

    pub fn reviewed_item(section: &DeveloperSection) -> Result<crate::models::CleanupItem, String> {
        let path_str = section
            .path
            .as_ref()
            .ok_or_else(|| "No path associated with this section".to_string())?;
        let path = Self::validate_developer_path(Path::new(path_str))
            .map_err(|error| error.to_string())?;

        // A section is only executable if it is still the exact, currently discovered
        // cache belonging to the owning tool. This prevents a stale or forged section
        // from turning an arbitrary home directory into a recursive cleanup target.
        let current = Self::scan_storage(None)
            .into_iter()
            .find(|candidate| {
                candidate.name == section.name
                    && candidate.path.as_deref() == Some(path_str)
                    && candidate.action_type == section.action_type
            })
            .ok_or_else(|| "Developer cache changed or is no longer recognized".to_string())?;
        if !current.cleanable || current.bytes == 0 {
            return Err("Developer cache is not cleanable".into());
        }
        let action = match current.action_type.as_str() {
            "delete_children" => crate::models::CleanupAction::remove_children(),
            "trash" => crate::models::CleanupAction::move_to_trash(),
            _ => {
                return Err(format!(
                    "Action type {} is not directly cleanable",
                    current.action_type
                ))
            }
        };
        Ok(crate::models::CleanupItem::new(
            crate::models::CleanupCategory::Developer,
            current.name,
            Some(path),
            current.bytes,
            crate::models::RiskLevel::Moderate,
            current.description,
            action,
        ))
    }

    pub fn clean_section(section: &DeveloperSection, cleaner: &Cleaner) -> Result<u64, String> {
        Self::clean_section_with_identity(section, cleaner, None)
    }

    /// Clean a reviewed developer section while binding the opened root to the reviewed identity.
    pub fn clean_section_with_identity(
        section: &DeveloperSection,
        cleaner: &Cleaner,
        expected: Option<crate::fs_ops::TargetIdentity>,
    ) -> Result<u64, String> {
        let item = Self::reviewed_item(section)?;
        let mut identities = std::collections::HashMap::new();
        if let (Some(path), Some(identity)) = (item.path.clone(), expected) {
            identities.insert(path, identity);
        }
        let result =
            cleaner.execute_with_identities(&[item], true, false, &identities, |_, _, _, _| {})?;
        if result.failed > 0 {
            return Err(result
                .details
                .first()
                .cloned()
                .unwrap_or_else(|| "Developer cache cleanup failed".into()));
        }
        Ok(result.freed)
    }
}
