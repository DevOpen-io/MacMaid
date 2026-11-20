use macmaid_core::browser_storage::{BrowserCachePath, BrowserProfileReport};
use macmaid_core::models::{
    CleanupAction, CleanupCategory, CleanupItem, CleanupProfile, RiskLevel,
};
use macmaid_gui::views::browser::BrowserPrivacyViewState;
use macmaid_gui::views::smart_clean::SmartCleanViewState;
use std::collections::HashSet;
use std::path::PathBuf;

pub fn populated_smart_clean_state() -> SmartCleanViewState {
    let mut items = vec![
        CleanupItem::new(
            CleanupCategory::UserCaches,
            "Xcode DerivedData Caches",
            Some(PathBuf::from(
                "/Users/tester/Library/Caches/com.apple.dt.Xcode",
            )),
            4_250_000_000,
            RiskLevel::Safe,
            "Rebuildable IDE cache",
            CleanupAction::remove_children(),
        ),
        CleanupItem::new(
            CleanupCategory::BrowserCaches,
            "Safari GPU & Network Cache",
            Some(PathBuf::from(
                "/Users/tester/Library/Caches/com.apple.Safari",
            )),
            840_000_000,
            RiskLevel::Safe,
            "Disposable browser cache",
            CleanupAction::remove_children(),
        ),
        CleanupItem::new(
            CleanupCategory::Logs,
            "Application Crash & Diagnostic Logs",
            Some(PathBuf::from(
                "/Users/tester/Library/Logs/DiagnosticReports",
            )),
            195_000_000,
            RiskLevel::Safe,
            "Old diagnostic logs",
            CleanupAction::remove_children(),
        ),
        CleanupItem::new(
            CleanupCategory::Developer,
            "Cargo Registry & Build Caches",
            Some(PathBuf::from("/Users/tester/.cargo/registry/cache")),
            1_620_000_000,
            RiskLevel::Moderate,
            "Re-downloadable crate archives",
            CleanupAction::remove_children(),
        ),
    ];
    let selected_ids: HashSet<String> = items
        .iter()
        .filter(|i| i.risk == RiskLevel::Safe)
        .map(|i| i.id.clone())
        .collect();
    if let Some(browser) = items.get_mut(1) {
        browser.requires_app_closed = Some("Safari".to_string());
    }
    SmartCleanViewState {
        profile: CleanupProfile::Developer,
        include_trash: false,
        include_system_temp: false,
        is_scanning: false,
        has_scanned: true,
        items,
        selected_ids,
        category_filter: None,
    }
}

pub fn populated_browser_state() -> BrowserPrivacyViewState {
    let cache_a = "/Users/tester/Library/Caches/com.apple.Safari/Cache.db".to_string();
    let cache_b = "/Users/tester/Library/Caches/Google/Chrome/Default/Cache".to_string();
    let mut selected = HashSet::new();
    selected.insert(cache_a.clone());
    BrowserPrivacyViewState {
        reports: vec![
            BrowserProfileReport {
                browser: "Safari".to_string(),
                profile: "Default".to_string(),
                cache_bytes: 512_000_000,
                persistent_bytes: 1_240_000_000,
                cache_paths: vec![BrowserCachePath {
                    path: cache_a,
                    bytes: 512_000_000,
                }],
                persistent_paths: vec!["/Users/tester/Library/Safari/Bookmarks.plist".to_string()],
                is_running: true,
            },
            BrowserProfileReport {
                browser: "Google Chrome".to_string(),
                profile: "Default".to_string(),
                cache_bytes: 760_000_000,
                persistent_bytes: 920_000_000,
                cache_paths: vec![BrowserCachePath {
                    path: cache_b,
                    bytes: 760_000_000,
                }],
                persistent_paths: vec![
                    "/Users/tester/Library/Application Support/Google/Chrome/Default/Cookies"
                        .to_string(),
                ],
                is_running: false,
            },
        ],
        selected_cache_paths: selected,
        is_scanning: false,
    }
}
