//! Developer-only visual capture harness for populated MacMaid views.
//!
//! It renders the production view functions with deterministic fixture data, saves the eframe
//! viewport screenshot (`ViewportCommand::Screenshot`) as a PNG and closes itself. It never
//! scans the filesystem, never stages an operation and never calls `ApplicationManager`.
//!
//! ```sh
//! MACMAID_CAPTURE_OUT=build/ui-captures \
//! MACMAID_CAPTURE_VIEW=apps MACMAID_CAPTURE_THEME=dark \
//! MACMAID_CAPTURE_LANGUAGE=en MACMAID_CAPTURE_WIDTH=1180 MACMAID_CAPTURE_HEIGHT=790 \
//! cargo run --example ui_visual_capture
//! ```
//!
//! `MACMAID_CAPTURE_ICONS` selects where the application icons come from:
//!
//! - `fixture` (default) draws deterministic squares in memory. Nothing is read from disk and no
//!   bundle is opened.
//! - `native` reads the real icons of the explicitly listed bundles below, through the same
//!   `NSWorkspace` path the product uses. The list is fixed; `/Applications` and the home folder
//!   are never enumerated, and the window still ignores all input.

#[path = "../tests/support/redesigned_fixtures.rs"]
mod redesigned_fixtures;
#[path = "../tests/support/ui_fixture.rs"]
mod ui_fixture;

use eframe::egui;
use macmaid_core::analyzer::{DirectoryEntry, MeasurementState};
use macmaid_core::apps::{AppOwnership, InstalledApplication};
use macmaid_core::doctor::DiagnosticCheck;
use macmaid_core::i18n::Language;
use macmaid_core::memory::ProcessInfo;
use macmaid_core::operations::OperationService;
use macmaid_core::recovery::RestorableItem;
use macmaid_core::reporting::OperationRecord;
use macmaid_core::smart_downloads::{DownloadItem, SmartDownloadsReport};
use macmaid_core::snapshots::SnapshotInfo;
use macmaid_core::system::DiskStats;
use macmaid_gui::app_icons::read_bundle_icon;
use macmaid_gui::branding::BrandedLogo;
use macmaid_gui::modals::review_modal::{render_review_modal, ReviewModalState};
use macmaid_gui::scan_progress::{ScanProgress, ScanProgressRegistry, ScanScope};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::treemap_cache::TreemapListing as CaptureTreemapListing;
use macmaid_gui::views::app_uninstaller::{render_app_uninstaller_view, AppUninstallerViewState};
use macmaid_gui::views::browser::render_browser_privacy_view;
use macmaid_gui::views::developer::render_developer_storage_view;
use macmaid_gui::views::doctor::render_doctor_view;
use macmaid_gui::views::downloads::{
    render_smart_downloads_view, DownloadTab, SmartDownloadsViewState,
};
use macmaid_gui::views::duplicates::render_duplicates_view;
use macmaid_gui::views::history::render_history_view;
use macmaid_gui::views::large_files::render_large_files_view;
use macmaid_gui::views::memory::render_memory_view;
use macmaid_gui::views::project_purge::render_project_purge_view;
use macmaid_gui::views::settings::render_settings_view;
use macmaid_gui::views::sidebar::{
    render_sidebar_with_status, NavTab, SidebarDiskSummary, SIDEBAR_WIDTH,
};
use macmaid_gui::views::smart_clean::render_smart_clean_view;
use macmaid_gui::views::treemap::{render_treemap_view, TreemapViewState};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const MAX_FRAMES: u32 = 240;
const SETTLE_FRAMES: u32 = 3;

/// Bundles the creator explictly opts into when `MACMAID_CAPTURE_ICONS=native`. Every entry is a
/// read-only icon probe of one bundle path; missing paths are simply skipped.
const NATIVE_PROBE_BUNDLES: [&str; 12] = [
    "/System/Applications/Calculator.app",
    "/System/Applications/Music.app",
    "/System/Applications/Maps.app",
    "/System/Applications/Notes.app",
    "/System/Applications/Calendar.app",
    "/System/Applications/Photos.app",
    "/System/Applications/App Store.app",
    "/System/Applications/Utilities/Terminal.app",
    "/System/Applications/Utilities/Activity Monitor.app",
    "/Applications/Safari.app",
    "/Applications/Keynote.app",
    "/Applications/Numbers.app",
];

/// The App Uninstaller state for the capture: fixture rows with in-memory squares by default, or
/// real bundle rows with real local icons when the operator asks for the native probe.
fn app_uninstaller_state(native_icons: bool) -> AppUninstallerViewState {
    if !native_icons {
        let mut state = ui_fixture::populated_app_uninstaller_state();
        ui_fixture::fixture_app_icons(&mut state);
        return state;
    }
    let apps: Vec<InstalledApplication> = NATIVE_PROBE_BUNDLES
        .iter()
        .filter_map(|path| probed_application(path))
        .collect();
    let selected_app_index = (!apps.is_empty()).then_some(apps.len().min(3) - 1);
    let mut state = AppUninstallerViewState {
        apps,
        selected_app_index,
        ..Default::default()
    };
    state
        .icons
        .sync_inventory(state.apps.iter().map(|app| app.path.as_str()));
    for app in &state.apps {
        let pixels = read_bundle_icon(&app.path);
        state.icons.store(&app.path, pixels);
    }
    state
}

/// Read the display metadata of one bundle for the probe rows. Only the bundle's own
/// `Contents/Info.plist` is opened; the directories around it are never listed.
fn probed_application(bundle_path: &str) -> Option<InstalledApplication> {
    let bundle = std::path::Path::new(bundle_path);
    let info = plist::Value::from_file(bundle.join("Contents/Info.plist")).ok()?;
    let dictionary = info.as_dictionary()?;
    let string = |key: &str| {
        dictionary
            .get(key)
            .and_then(plist::Value::as_string)
            .unwrap_or_default()
            .to_string()
    };
    let name = {
        let display = string("CFBundleDisplayName");
        if display.is_empty() {
            bundle.file_stem()?.to_string_lossy().into_owned()
        } else {
            display
        }
    };
    Some(InstalledApplication {
        name,
        path: bundle_path.to_string(),
        bundle_id: string("CFBundleIdentifier"),
        version: string("CFBundleShortVersionString"),
        // Only the bundle's own directory entry is read here; the probe never walks the bundle.
        bytes: std::fs::metadata(bundle)
            .map(|meta| meta.len())
            .unwrap_or(0),
        brew_cask: None,
        is_running: false,
        ownership: AppOwnership::Unmanaged,
    })
}

#[derive(Clone, Copy)]
enum CaptureView {
    SmartClean,
    Apps,
    Developer,
    ProjectPurge,
    LargeFiles,
    Duplicates,
    Browser,
    Downloads,
    Memory,
    Treemap,
    Doctor,
    History,
    Settings,
    Review,
}

impl CaptureView {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "smart-clean" => Some(Self::SmartClean),
            "apps" => Some(Self::Apps),
            "developer" => Some(Self::Developer),
            "project-purge" => Some(Self::ProjectPurge),
            "large-files" => Some(Self::LargeFiles),
            "duplicates" => Some(Self::Duplicates),
            "browser" => Some(Self::Browser),
            "downloads" => Some(Self::Downloads),
            "memory" => Some(Self::Memory),
            "treemap" => Some(Self::Treemap),
            "doctor" => Some(Self::Doctor),
            "history" => Some(Self::History),
            "settings" => Some(Self::Settings),
            "review" => Some(Self::Review),
            _ => None,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::SmartClean => "smart-clean",
            Self::Apps => "apps",
            Self::Developer => "developer",
            Self::ProjectPurge => "project-purge",
            Self::LargeFiles => "large-files",
            Self::Duplicates => "duplicates",
            Self::Browser => "browser",
            Self::Downloads => "downloads",
            Self::Memory => "memory",
            Self::Treemap => "treemap",
            Self::Doctor => "doctor",
            Self::History => "history",
            Self::Settings => "settings",
            Self::Review => "review",
        }
    }
}

type ViewRenderer = Box<dyn FnMut(&mut egui::Ui)>;

/// Deterministic live progress fixture for the capture. The operator opts in with
/// `MACMAID_CAPTURE_PROGRESS=1`; the strip then shows a fixed stage, path and count, and no scan
/// ever runs.
fn fixture_scan_progress(scope: ScanScope) -> ScanProgressRegistry {
    let mut registry = ScanProgressRegistry::default();
    let scan = registry.begin(scope);
    scan.report(ScanProgress::new(
        match scope {
            ScanScope::ProjectPurge => "Measuring project artifacts",
            _ => scope.initial_stage(),
        },
        Some("~/Project/design-system/node_modules/.cache/webpack/deep/generated/chunk.js"),
        Some(4_218),
    ));
    assert!(registry.take(scope));
    registry
}

struct CaptureApp {
    theme: ThemeMode,
    language: Language,
    tab: NavTab,
    logo: BrandedLogo,
    render: ViewRenderer,
    frames: u32,
    screenshot_requested: bool,
    output_path: PathBuf,
}

impl CaptureApp {
    fn new(
        view: CaptureView,
        theme: ThemeMode,
        language: Language,
        viewport: [f32; 2],
        output_dir: PathBuf,
        native_icons: bool,
    ) -> Self {
        let mut logo = BrandedLogo::default();
        let with_progress =
            std::env::var("MACMAID_CAPTURE_PROGRESS").is_ok_and(|value| value == "1");
        let (tab, render): (NavTab, ViewRenderer) = match view {
            CaptureView::SmartClean => {
                let mut state = redesigned_fixtures::populated_smart_clean_state();
                let registry = with_progress.then(|| fixture_scan_progress(ScanScope::SmartClean));
                if registry.is_some() {
                    state.is_scanning = true;
                }
                (
                    NavTab::SmartClean,
                    Box::new(move |ui: &mut egui::Ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::SmartClean));
                        let _ = render_smart_clean_view(ui, &theme, &mut state, progress, language);
                    }),
                )
            }
            CaptureView::Apps => {
                let mut state = app_uninstaller_state(native_icons);
                let registry =
                    with_progress.then(|| fixture_scan_progress(ScanScope::AppUninstaller));
                (
                    NavTab::AppUninstaller,
                    Box::new(move |ui: &mut egui::Ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::AppUninstaller));
                        // Rendering must not stage anything: the returned action is dropped.
                        let _ =
                            render_app_uninstaller_view(ui, &theme, &mut state, progress, language);
                    }),
                )
            }
            CaptureView::Developer => {
                let mut state = ui_fixture::populated_developer_state();
                let registry =
                    with_progress.then(|| fixture_scan_progress(ScanScope::DeveloperStorage));
                if registry.is_some() {
                    state.is_scanning = true;
                }
                (
                    NavTab::DeveloperStorage,
                    Box::new(move |ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::DeveloperStorage));
                        let _ = render_developer_storage_view(
                            ui, &theme, &mut state, progress, language,
                        );
                    }),
                )
            }
            CaptureView::ProjectPurge => {
                let mut state = ui_fixture::populated_project_purge_state();
                let registry =
                    with_progress.then(|| fixture_scan_progress(ScanScope::ProjectPurge));
                if registry.is_some() {
                    state.is_scanning = true;
                }
                (
                    NavTab::ProjectPurge,
                    Box::new(move |ui: &mut egui::Ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::ProjectPurge));
                        let _ =
                            render_project_purge_view(ui, &theme, &mut state, progress, language);
                    }),
                )
            }
            CaptureView::LargeFiles => {
                let mut state = ui_fixture::populated_large_files_state();
                let registry = with_progress.then(|| fixture_scan_progress(ScanScope::LargeFiles));
                if registry.is_some() {
                    state.is_scanning = true;
                }
                (
                    NavTab::LargeFiles,
                    Box::new(move |ui: &mut egui::Ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::LargeFiles));
                        let _ = render_large_files_view(ui, &theme, &mut state, progress, language);
                    }),
                )
            }
            CaptureView::Duplicates => {
                let mut state = ui_fixture::populated_duplicates_state();
                let registry = with_progress.then(|| fixture_scan_progress(ScanScope::Duplicates));
                if registry.is_some() {
                    state.is_scanning = true;
                }
                (
                    NavTab::DuplicateFinder,
                    Box::new(move |ui: &mut egui::Ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::Duplicates));
                        let _ = render_duplicates_view(ui, &theme, &mut state, progress, language);
                    }),
                )
            }
            CaptureView::Browser => {
                let mut state = redesigned_fixtures::populated_browser_state();
                let registry =
                    with_progress.then(|| fixture_scan_progress(ScanScope::BrowserPrivacy));
                if registry.is_some() {
                    state.is_scanning = true;
                }
                (
                    NavTab::BrowserPrivacy,
                    Box::new(move |ui: &mut egui::Ui| {
                        let progress = registry
                            .as_ref()
                            .and_then(|registry| registry.active(ScanScope::BrowserPrivacy));
                        let _ =
                            render_browser_privacy_view(ui, &theme, &mut state, progress, language);
                    }),
                )
            }
            CaptureView::Downloads => {
                let item = |name: &str, size: u64, category: &str, age: u64| DownloadItem {
                    name: name.to_string(),
                    path: format!("/Users/tester/Downloads/{name}"),
                    size,
                    category: category.to_string(),
                    age_days: age,
                };
                let report = SmartDownloadsReport {
                    total_bytes: 4_950_000_000,
                    installers: vec![
                        item("Xcode_16.1.dmg", 3_400_000_000, "installer", 42),
                        item("Docker.dmg", 820_000_000, "installer", 68),
                        item("Firefox 133.pkg", 130_000_000, "installer", 12),
                    ],
                    archives: vec![
                        item("design-assets.zip", 480_000_000, "archive", 31),
                        item("dataset.tar.gz", 120_000_000, "archive", 90),
                    ],
                    incomplete: vec![item("ubuntu.iso.part", 620_000_000, "incomplete", 6)],
                    duplicates: vec![item("Firefox 133 (1).pkg", 130_000_000, "duplicate", 12)],
                };
                let mut state = SmartDownloadsViewState {
                    current_subtab: DownloadTab::Installers,
                    report: Some(report),
                    selected_paths: Default::default(),
                    is_scanning: false,
                    min_age_days: 30,
                };
                state
                    .selected_paths
                    .insert("/Users/tester/Downloads/Xcode_16.1.dmg".to_string());
                (
                    NavTab::SmartDownloads,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_smart_downloads_view(ui, &theme, &mut state, None, language);
                    }),
                )
            }
            CaptureView::Memory => {
                let process =
                    |pid: u32, name: &str, rss: u64, cpu: f32, category: &str, protected: bool| {
                        ProcessInfo {
                            pid,
                            ppid: 1,
                            name: name.to_string(),
                            executable: format!("/Applications/{name}.app/Contents/MacOS/{name}"),
                            application: Some(name.to_string()),
                            rss_bytes: rss,
                            cpu_percent: cpu,
                            category: category.to_string(),
                            is_protected: protected,
                            growth_bytes_per_sec: 0.0,
                            start_time: 1_700_000_000,
                            uid: Some(501),
                            bundle_path: None,
                            growth_bytes: None,
                            growing: false,
                            history_ready: false,
                            growth_window_seconds: 600,
                            growth_elapsed_seconds: 0,
                            growth_remaining_seconds: 600,
                            memory_history: Vec::new(),
                        }
                    };
                let series = |base: u64, step: i64, count: usize| -> Vec<u64> {
                    (0..count)
                        .map(|index| (base as i64 + step * index as i64).max(0) as u64)
                        .collect()
                };
                let mut safari = process(812, "Safari", 1_920_000_000, 12.4, "applications", false);
                safari.bundle_path = Some("/Applications/Safari.app".into());
                safari.growth_remaining_seconds = 420;
                safari.memory_history = series(1_700_000_000, 18_000_000, 13);
                let mut xcode = process(2044, "Xcode", 2_640_000_000, 4.1, "applications", false);
                xcode.bundle_path = Some("/Applications/Xcode.app".into());
                xcode.history_ready = true;
                xcode.growing = true;
                xcode.growth_bytes = Some(380 * 1024 * 1024);
                xcode.growth_elapsed_seconds = 600;
                xcode.growth_remaining_seconds = 0;
                xcode.memory_history = series(2_100_000_000, 45_000_000, 13);
                let mut docker = process(
                    978,
                    "Docker Desktop",
                    1_180_000_000,
                    2.7,
                    "applications",
                    false,
                );
                docker.bundle_path = Some("/Applications/Docker.app".into());
                docker.history_ready = true;
                docker.growth_bytes = Some(0);
                docker.growth_elapsed_seconds = 600;
                docker.growth_remaining_seconds = 0;
                docker.memory_history = series(1_150_000_000, 1_000_000, 13);
                let mut terminal = process(3110, "Terminal", 96_000_000, 0.3, "system", false);
                terminal.history_ready = true;
                terminal.growth_bytes = Some(0);
                terminal.growth_elapsed_seconds = 600;
                terminal.growth_remaining_seconds = 0;
                terminal.memory_history = series(94_000_000, 200_000, 13);
                let mut icons = macmaid_gui::app_icons::AppIconCache::default();
                for bundle in [
                    "/Applications/Safari.app",
                    "/Applications/Xcode.app",
                    "/Applications/Docker.app",
                ] {
                    if let Some(pixels) = macmaid_gui::app_icons::read_bundle_icon(bundle) {
                        icons.store(bundle, Some(pixels));
                    }
                }
                let mut state = macmaid_gui::views::memory::MemoryViewState {
                    processes: vec![
                        safari,
                        xcode,
                        docker,
                        terminal,
                        process(148, "WindowServer", 412_000_000, 8.9, "system", true),
                        process(0, "kernel_task", 780_000_000, 3.2, "system", true),
                    ],
                    search_query: String::new(),
                    group_by_app: true,
                    is_refreshing: false,
                    has_loaded: true,
                    selected: Some((812, 1_700_000_000)),
                    icons,
                    requested_icons: Default::default(),
                };
                if std::env::var("MACMAID_CAPTURE_MEMORY_UNGROUPED").is_ok_and(|value| value == "1")
                {
                    state.group_by_app = false;
                    state.selected = None;
                }
                (
                    NavTab::MemoryManagement,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_memory_view(ui, &theme, &mut state, language);
                    }),
                )
            }
            CaptureView::Treemap => {
                let entry = |name: &str, bytes: u64, is_dir: bool, state: MeasurementState| {
                    DirectoryEntry {
                        name: name.to_string(),
                        path: PathBuf::from(format!("/Users/tester/{name}")),
                        bytes,
                        is_dir,
                        state,
                    }
                };
                let listing = CaptureTreemapListing {
                    entries: Arc::new(vec![
                        entry("Movies", 42_000_000_000, true, MeasurementState::Complete),
                        entry("Library", 28_500_000_000, true, MeasurementState::Complete),
                        entry("Xcode", 18_200_000_000, true, MeasurementState::Complete),
                        entry("Documents", 9_400_000_000, true, MeasurementState::Complete),
                        entry("Downloads", 4_700_000_000, true, MeasurementState::Complete),
                        entry(
                            "Photos Library.photoslibrary",
                            3_900_000_000,
                            true,
                            MeasurementState::Partial,
                        ),
                        entry(
                            "design-system.sketch",
                            820_000_000,
                            false,
                            MeasurementState::Complete,
                        ),
                        entry(
                            "archive-2024.zip",
                            610_000_000,
                            false,
                            MeasurementState::Complete,
                        ),
                    ]),
                    issues: Arc::new(vec!["Library/Containers: permission denied".to_string()]),
                    complete: true,
                    walk_failed: false,
                    path_index: Default::default(),
                };
                let mut state = TreemapViewState {
                    current_path: PathBuf::from("/Users/tester"),
                    breadcrumbs: vec![PathBuf::from("/Users/tester")],
                    items: listing,
                    is_scanning: false,
                    hovered_item: None,
                    pinned_item: None,
                    has_scanned: true,
                    pending_refresh: false,
                };
                (
                    NavTab::StorageTreemap,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_treemap_view(ui, &theme, &mut state, None, language);
                    }),
                )
            }
            CaptureView::Doctor => {
                let mut state = macmaid_gui::views::doctor::DoctorViewState {
                    diagnostics: vec![
                        DiagnosticCheck {
                            id: "macos_version".into(),
                            title: "macOS Version".into(),
                            status: "ok".into(),
                            value: "15.2 (24C101)".into(),
                            detail: "Supported release.".into(),
                        },
                        DiagnosticCheck {
                            id: "disk_space".into(),
                            title: "Available Disk Space".into(),
                            status: "warning".into(),
                            value: "63% used".into(),
                            detail: "Free space is above the warning threshold.".into(),
                        },
                        DiagnosticCheck {
                            id: "architecture".into(),
                            title: "System Architecture".into(),
                            status: "ok".into(),
                            value: "Normal".into(),
                            detail: "No sustained swap growth.".into(),
                        },
                        DiagnosticCheck {
                            id: "full_disk_access".into(),
                            title: "Full Disk Access".into(),
                            status: "warning".into(),
                            value: "Not granted".into(),
                            detail: "Protected locations are reported instead of bypassed.".into(),
                        },
                    ],
                    snapshots: vec![
                        SnapshotInfo {
                            name: "com.apple.TimeMachine.2026-11-29-101500.local".into(),
                            date: "2026-11-29 10:15".into(),
                        },
                        SnapshotInfo {
                            name: "com.apple.TimeMachine.2026-11-30-090000.local".into(),
                            date: "2026-11-30 09:00".into(),
                        },
                    ],
                    target_gb: 10,
                    is_running: false,
                    disk_stats: Some(DiskStats {
                        total_bytes: 500_000_000_000,
                        free_bytes: 187_000_000_000,
                        available_bytes: 185_000_000_000,
                    }),
                };
                (
                    NavTab::HealthDoctor,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_doctor_view(ui, &theme, &mut state, language);
                    }),
                )
            }
            CaptureView::History => {
                let record = |id: &str, ts: &str, status: &str, freed: Option<u64>, est: u64| {
                    OperationRecord {
                        timestamp: ts.to_string(),
                        operation_id: id.to_string(),
                        event_type: Some("clean".into()),
                        category: Some("clean".into()),
                        label: Some("Smart Clean".into()),
                        path: None,
                        status: status.to_string(),
                        error: None,
                        trash_path: None,
                        trash_identity: None,
                        processed_estimated_bytes: est,
                        estimated_reclaimed_bytes: est,
                        reclaim_status: None,
                        details: None,
                        freed,
                        failed: None,
                        skipped: None,
                        scanned_estimated_bytes: None,
                        trash_moved_estimated_bytes: None,
                        observed_free_bytes_delta: None,
                    }
                };
                let mut state = macmaid_gui::views::history::HistoryViewState {
                    is_loading: false,
                    show_only_restorable: false,
                    operations: vec![
                        record(
                            "op-a41",
                            "2026-11-30 09:42",
                            "completed",
                            Some(4_900_000_000),
                            4_900_000_000,
                        ),
                        record(
                            "op-a40",
                            "2026-11-28 18:10",
                            "completed",
                            Some(2_100_000_000),
                            2_100_000_000,
                        ),
                        record(
                            "op-a39",
                            "2026-11-26 11:05",
                            "partial",
                            Some(780_000_000),
                            1_240_000_000,
                        ),
                    ],
                    restorable: vec![RestorableItem {
                        operation_id: "op-a40".into(),
                        timestamp: "2026-11-28 18:10".into(),
                        original_path: "/Users/tester/Library/Caches/com.example.app".into(),
                        trash_path: "/Users/tester/.Trash/com.example.app".into(),
                        label: "Application cache".into(),
                        bytes: 2_100_000_000,
                        exists_in_trash: true,
                    }],
                };
                (
                    NavTab::History,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_history_view(ui, &theme, &mut state, language);
                    }),
                )
            }
            CaptureView::Review => {
                // Stages a plan and renders the review modal; nothing is ever executed here.
                let staged = OperationService::default()
                    .stage_snapshots(2 * 1024 * 1024 * 1024)
                    .expect("stage snapshot review");
                let mut modal = ReviewModalState {
                    staged: Some(staged),
                    allow_extra_opt_in: false,
                    is_executing: false,
                    // Past the arming delay so the confirm button is shown in its real state.
                    staged_at: Instant::now().checked_sub(std::time::Duration::from_secs(2)),
                };
                (
                    NavTab::SmartClean,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_review_modal(ui.ctx(), &theme, &mut modal, language);
                    }),
                )
            }
            CaptureView::Settings => {
                let mut state = macmaid_gui::views::settings::SettingsViewState::default();
                let mut theme = theme;
                let mut language = language;
                (
                    NavTab::Settings,
                    Box::new(move |ui: &mut egui::Ui| {
                        let _ = render_settings_view(ui, &mut theme, &mut language, &mut state);
                    }),
                )
            }
        };
        let output_path = output_dir.join(format!(
            "{}-{}-{}-{}x{}.png",
            view.slug(),
            match theme {
                ThemeMode::Dark => "dark",
                ThemeMode::Light => "light",
            },
            language.code(),
            viewport[0] as i32,
            viewport[1] as i32
        ));
        Self {
            theme,
            language,
            tab,
            logo: std::mem::take(&mut logo),
            render,
            frames: 0,
            screenshot_requested: false,
            output_path,
        }
    }

    fn save_screenshot(&self, image: &egui::ColorImage) {
        let width = image.size[0] as u32;
        let height = image.size[1] as u32;
        let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
        for pixel in &image.pixels {
            rgba.extend_from_slice(&pixel.to_array());
        }
        match image::save_buffer(
            &self.output_path,
            &rgba,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        ) {
            Ok(()) => println!("captured {}", self.output_path.display()),
            Err(error) => {
                eprintln!("could not write {}: {error}", self.output_path.display());
                std::process::exit(2);
            }
        }
    }
}

impl eframe::App for CaptureApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Clicking an application row would call `ApplicationManager::scan_app_components`, so
        // the fixture window ignores pointer input. Only the screenshot reply is kept.
        ctx.input_mut(|input| {
            input.pointer = egui::PointerState::default();
            input
                .events
                .retain(|event| matches!(event, egui::Event::Screenshot { .. }));
        });
        self.theme.apply(ctx);
        self.logo.ensure_loaded(ctx);
        let mut tab = self.tab;
        let mut theme = self.theme;
        // Mirror the production Pure shell so a capture shows what the app shows.
        egui::TopBottomPanel::top("capture_topbar")
            .exact_height(52.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme.bg())
                    .inner_margin(egui::Margin::symmetric(36, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            eframe::egui::RichText::new(macmaid_core::i18n::translate(
                                "Local Processing",
                                self.language,
                            ))
                            .size(10.5)
                            .color(theme.text_secondary()),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(
                                eframe::egui::RichText::new("MacMaid")
                                    .size(10.5)
                                    .color(theme.text_secondary()),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                eframe::egui::RichText::new("/")
                                    .size(10.5)
                                    .color(theme.text_secondary()),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                eframe::egui::RichText::new(self.tab.title(self.language))
                                    .size(10.5)
                                    .strong()
                                    .color(theme.text_primary()),
                            );
                        });
                    });
                });
                let line_y = ui.max_rect().bottom() - 0.5;
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    line_y,
                    eframe::egui::Stroke::new(1.0_f32, theme.separator_color()),
                );
            });
        egui::SidePanel::left("capture_sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_WIDTH)
            .frame(
                egui::Frame::NONE
                    .fill(theme.sidebar_bg())
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                let disk = SidebarDiskSummary {
                    used_bytes: 315_000_000_000,
                    total_bytes: 500_000_000_000,
                    available_bytes: 185_000_000_000,
                };
                render_sidebar_with_status(
                    ui,
                    &mut tab,
                    self.language,
                    &mut theme,
                    self.logo.texture(),
                    Some(&disk),
                );
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme.bg())
                    .inner_margin(egui::Margin::symmetric(36, 28)),
            )
            .show(ctx, |ui| (self.render)(ui));

        self.frames += 1;
        if self.frames < SETTLE_FRAMES {
            ctx.request_repaint();
            return;
        }
        if !self.screenshot_requested {
            self.screenshot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint();
            return;
        }
        let image = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            self.save_screenshot(&image);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.frames > MAX_FRAMES {
            eprintln!("no screenshot event after {MAX_FRAMES} frames");
            std::process::exit(2);
        }
        ctx.request_repaint();
    }
}

fn env_or(name: &str, fallback: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fallback.to_string())
}

fn main() -> eframe::Result<()> {
    let view_name = env_or("MACMAID_CAPTURE_VIEW", "apps");
    let Some(view) = CaptureView::parse(&view_name) else {
        eprintln!(
            "unknown MACMAID_CAPTURE_VIEW '{view_name}'; expected smart-clean, apps, developer, \
             project-purge, large-files, duplicates, browser, downloads, memory, treemap, doctor, \
             history, settings or review"
        );
        std::process::exit(2);
    };
    let theme = match env_or("MACMAID_CAPTURE_THEME", "dark").as_str() {
        "light" => ThemeMode::Light,
        _ => ThemeMode::Dark,
    };
    let language = match env_or("MACMAID_CAPTURE_LANGUAGE", "en").as_str() {
        "tr" => Language::Turkish,
        _ => Language::English,
    };
    let width = env_or("MACMAID_CAPTURE_WIDTH", "1180")
        .parse::<f32>()
        .unwrap_or(1180.0);
    let height = env_or("MACMAID_CAPTURE_HEIGHT", "790")
        .parse::<f32>()
        .unwrap_or(790.0);
    let output_dir = PathBuf::from(env_or("MACMAID_CAPTURE_OUT", "build/ui-captures"));
    if let Err(error) = std::fs::create_dir_all(&output_dir) {
        eprintln!(
            "could not create capture directory {}: {error}",
            output_dir.display()
        );
        std::process::exit(2);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([width, height])
            .with_title("MacMaid UI capture"),
        ..Default::default()
    };
    let native_icons = env_or("MACMAID_CAPTURE_ICONS", "fixture") == "native";
    let app = CaptureApp::new(
        view,
        theme,
        language,
        [width, height],
        output_dir,
        native_icons,
    );
    eframe::run_native(
        "macmaid-ui-capture",
        options,
        Box::new(move |cc| {
            macmaid_gui::fonts::install_macos_fonts(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
