use std::path::{Path, PathBuf};

use crate::safety::{dirs_home, PathSafety};

const EXCLUDED_DIRECTORY_NAMES: &[&str] = &[
    "Library",
    ".Trash",
    ".git",
    ".svn",
    ".hg",
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".cache",
    ".gradle",
    ".cargo",
];

pub fn safe_user_scan_roots(paths: &[PathBuf]) -> Vec<PathBuf> {
    let Some(home) = dirs_home().and_then(|h| PathSafety::lexical(h).ok()) else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for path in paths {
        let Ok(path) = PathSafety::lexical(path) else {
            continue;
        };
        let Ok(relative) = path.strip_prefix(&home) else {
            continue;
        };
        if relative
            .components()
            .any(|component| is_excluded_directory(Path::new(component.as_os_str())))
        {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if PathSafety::reject_symlink_ancestors(&path).is_err() {
            continue;
        }
        roots.push(path);
    }
    roots
}

pub fn is_excluded_directory(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
        return true;
    };
    if EXCLUDED_DIRECTORY_NAMES
        .iter()
        .any(|blocked| name == *blocked)
    {
        return true;
    }
    if name.starts_with('.') {
        return true;
    }
    let lower = name.to_lowercase();
    lower.ends_with(".app")
        || lower.ends_with(".photoslibrary")
        || lower.ends_with(".photolibrary")
        || lower.ends_with(".musiclibrary")
        || lower.ends_with(".tvlibrary")
        || lower.ends_with(".bundle")
        || lower.ends_with(".framework")
        || lower.ends_with(".keychain")
        || lower.ends_with(".keychain-db")
}

pub fn is_excluded_file(path: &Path) -> bool {
    path.file_name()
        .map(|name| {
            let name = name.to_string_lossy();
            name.starts_with('.') || name == ".DS_Store"
        })
        .unwrap_or(true)
}
