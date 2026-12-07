#[path = "support/redesigned_fixtures.rs"]
mod redesigned_fixtures;

use eframe::egui::{self, epaint, Pos2, Rect, Vec2};
use macmaid_core::apps::{AppOwnership, InstalledApplication};
use macmaid_core::doctor::DiagnosticCheck;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::memory::ProcessInfo;
use macmaid_core::operations::OperationService;
use macmaid_core::recovery::RestorableItem;
use macmaid_core::reporting::OperationRecord;
use macmaid_core::review::DEFAULT_MAX_TOKEN_AGE_SECS;
use macmaid_core::smart_downloads::{DownloadItem, SmartDownloadsReport};
use macmaid_core::snapshots::SnapshotInfo;
use macmaid_core::system::DiskStats;
use macmaid_gui::branding::BrandedLogo;
use macmaid_gui::modals::review_modal::{
    plan_recovery_label, render_review_modal, ModalAction, ReviewModalState, CONFIRM_ARM_DELAY,
};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::app_uninstaller::{
    render_app_uninstaller_view, AppUninstallerAction, AppUninstallerViewState,
};
use macmaid_gui::views::browser::render_browser_privacy_view;
use macmaid_gui::views::doctor::{render_doctor_view, DoctorViewState};
use macmaid_gui::views::downloads::{
    render_smart_downloads_view, total_selected_download_bytes, DownloadTab,
    SmartDownloadsViewState,
};
use macmaid_gui::views::history::{render_history_view, HistoryViewState};
use macmaid_gui::views::memory::{render_memory_view, MemoryViewState};
use macmaid_gui::views::settings::{render_settings_view, SettingsViewState};
use macmaid_gui::views::sidebar::{
    render_sidebar_with_status, NavTab, SidebarDiskSummary, SIDEBAR_WIDTH,
};
use macmaid_gui::views::smart_clean::render_smart_clean_view;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const CENTRAL_MARGIN_X: f32 = 18.0;
const CENTRAL_MARGIN_Y: f32 = 16.0;

fn flatten<'a>(shape: &'a epaint::Shape, out: &mut Vec<&'a epaint::Shape>) {
    match shape {
        epaint::Shape::Vec(shapes) => {
            for child in shapes {
                flatten(child, out);
            }
        }
        other => out.push(other),
    }
}

fn painted_texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        let mut shapes = Vec::new();
        flatten(&clipped.shape, &mut shapes);
        for shape in shapes {
            if let epaint::Shape::Text(text) = shape {
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                if rect.width() > 0.5 && rect.intersects(clipped.clip_rect) {
                    texts.push((text.galley.text().to_owned(), rect));
                }
            }
        }
    }
    texts
}

fn card_rects(output: &egui::FullOutput, theme: ThemeMode) -> Vec<Rect> {
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        let mut shapes = Vec::new();
        flatten(&clipped.shape, &mut shapes);
        for shape in shapes {
            if let epaint::Shape::Rect(rect_shape) = shape {
                if rect_shape.fill == theme.card_bg()
                    && rect_shape.corner_radius == theme.corner_radius_md()
                {
                    rects.push(rect_shape.rect);
                }
            }
        }
    }
    rects
}

fn stage_snapshot_modal_state() -> ReviewModalState {
    let staged = OperationService::default()
        .stage_snapshots(2 * 1024 * 1024 * 1024)
        .expect("stage snapshots");
    ReviewModalState {
        staged: Some(staged),
        allow_extra_opt_in: false,
        is_executing: false,
        // Past the arming delay, so a test click reaches the button the way a deliberate click
        // does. The arming delay itself has its own test.
        staged_at: Instant::now()
            .checked_sub(CONFIRM_ARM_DELAY + std::time::Duration::from_millis(50)),
    }
}

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Position of the painted confirm label after a few settle frames.
fn confirm_center(ctx: &egui::Context, theme: ThemeMode, state: &mut ReviewModalState) -> Pos2 {
    let _ = render_modal_frame(ctx, theme, Language::English, state, Vec::new());
    let _ = render_modal_frame(ctx, theme, Language::English, state, Vec::new());
    let (output, _) = render_modal_frame(ctx, theme, Language::English, state, Vec::new());
    painted_texts(&output)
        .into_iter()
        .find(|(text, _)| text == "Authorize & Execute")
        .expect("confirm button label")
        .1
        .center()
}

fn click(
    ctx: &egui::Context,
    theme: ThemeMode,
    state: &mut ReviewModalState,
    pos: Pos2,
) -> ModalAction {
    let _ = render_modal_frame(
        ctx,
        theme,
        Language::English,
        state,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let (_, action) = render_modal_frame(
        ctx,
        theme,
        Language::English,
        state,
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    action
}

fn render_modal_frame(
    ctx: &egui::Context,
    theme: ThemeMode,
    language: Language,
    state: &mut ReviewModalState,
    events: Vec<egui::Event>,
) -> (egui::FullOutput, ModalAction) {
    let mut action = ModalAction::None;
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1180.0, 790.0))),
        events,
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |_| {});
        action = render_review_modal(ctx, &theme, state, language);
    });
    (output, action)
}

#[test]
fn enter_key_never_confirms_safety_review_modal() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = stage_snapshot_modal_state();
    state.allow_extra_opt_in = true;
    let _ = confirm_center(&ctx, theme, &mut state);

    // Walk keyboard focus through every focusable widget of the modal — the checkbox, Cancel and
    // the confirm button — and press Enter and Space at each stop. A button that keeps focus
    // would be activated by either key, so this fails if the destructive button can be reached
    // and fired from the keyboard.
    let mut actions = Vec::new();
    for _ in 0..8 {
        let _ = render_modal_frame(
            &ctx,
            theme,
            Language::English,
            &mut state,
            vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)],
        );
        for activation in [egui::Key::Enter, egui::Key::Space] {
            let (_, action) = render_modal_frame(
                &ctx,
                theme,
                Language::English,
                &mut state,
                vec![key(activation, true)],
            );
            actions.push(action);
            let (_, action) = render_modal_frame(
                &ctx,
                theme,
                Language::English,
                &mut state,
                vec![key(activation, false)],
            );
            actions.push(action);
        }
    }
    assert!(
        actions
            .iter()
            .all(|action| !matches!(action, ModalAction::Confirm { .. })),
        "neither Enter nor Space may ever authorize a destructive action"
    );

    // Positive control: the same armed, opted-in modal is confirmable by an explicit click, so
    // the refusals above came from the keyboard guard and not from a disabled button.
    let pos = confirm_center(&ctx, theme, &mut state);
    assert!(matches!(
        click(&ctx, theme, &mut state, pos),
        ModalAction::Confirm { allow_extra: true }
    ));
}

#[test]
fn confirm_stays_disabled_right_after_a_review_opens() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = stage_snapshot_modal_state();
    state.allow_extra_opt_in = true;
    // Opened just now, as after the click that staged it.
    state.staged_at = Some(Instant::now());
    let pos = confirm_center(&ctx, theme, &mut state);
    assert!(
        matches!(click(&ctx, theme, &mut state, pos), ModalAction::None),
        "a second click of a double click must not land on Authorize & Execute"
    );

    state.staged_at = Instant::now().checked_sub(CONFIRM_ARM_DELAY);
    let pos = confirm_center(&ctx, theme, &mut state);
    assert!(matches!(
        click(&ctx, theme, &mut state, pos),
        ModalAction::Confirm { allow_extra: true }
    ));
}

#[test]
fn a_plan_with_some_permanent_items_is_never_called_reversible() {
    use macmaid_core::models::{CleanupAction, CleanupCategory, CleanupItem, RiskLevel};
    use macmaid_core::review::cleanup_plan;

    let trash_move = CleanupItem::new(
        CleanupCategory::Installers,
        "old.dmg",
        Some(PathBuf::from("/Users/tester/Downloads/old.dmg")),
        10,
        RiskLevel::Moderate,
        "fixture",
        CleanupAction::move_to_trash(),
    );
    let delete = CleanupItem::new(
        CleanupCategory::UserCaches,
        "cache",
        Some(PathBuf::from("/Users/tester/Library/Caches/com.example")),
        10,
        RiskLevel::Safe,
        "fixture",
        CleanupAction::remove_path(),
    );
    let mixed = cleanup_plan("Smart Clean", &[trash_move.clone(), delete.clone()]);
    let label = plan_recovery_label(&mixed, Language::English);
    assert!(
        label.starts_with("Mixed") && label.contains("1 permanent"),
        "{label}"
    );
    assert_eq!(
        plan_recovery_label(
            &cleanup_plan("Smart Clean", &[trash_move]),
            Language::English
        ),
        "Reversible via Trash"
    );
    assert_eq!(
        plan_recovery_label(&cleanup_plan("Smart Clean", &[delete]), Language::English),
        "Permanent Action"
    );
    assert!(plan_recovery_label(&mixed, Language::Turkish).starts_with("Karışık"));
}

#[test]
fn the_opt_in_sentence_names_what_this_plan_does() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = stage_snapshot_modal_state();
    let _ = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (output, _) = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let texts: Vec<String> = painted_texts(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text == macmaid_core::review::OPT_IN_SNAPSHOTS),
        "{texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == macmaid_core::review::OPT_IN_USER_DATA),
        "snapshot thinning is not user data deletion"
    );
}

#[test]
fn every_review_sentence_has_a_turkish_entry() {
    use macmaid_core::review::{
        OPT_IN_FORCE_KILL, OPT_IN_PERMANENT_DELETE, OPT_IN_SNAPSHOTS, OPT_IN_USER_DATA,
        OPT_IN_USER_FILES_TO_TRASH,
    };
    for key in [
        OPT_IN_USER_DATA,
        OPT_IN_USER_FILES_TO_TRASH,
        OPT_IN_PERMANENT_DELETE,
        OPT_IN_FORCE_KILL,
        OPT_IN_SNAPSHOTS,
    ] {
        assert_ne!(translate(key, Language::Turkish), key, "{key}");
    }
    let service = OperationService::default();
    let snapshot = service
        .stage_snapshots(2 * 1024 * 1024 * 1024)
        .expect("stage snapshots");
    for text in [
        snapshot.plan().impact.as_str(),
        snapshot.plan().items[0].reason.as_str(),
    ] {
        assert_ne!(translate(text, Language::Turkish), text, "{text}");
    }
}

#[test]
fn escape_key_cancels_safety_review_modal() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = stage_snapshot_modal_state();

    let _ = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (_, action) = render_modal_frame(
        &ctx,
        theme,
        Language::English,
        &mut state,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(
        matches!(action, ModalAction::Cancel),
        "Escape key must cancel Safety Review"
    );
}

#[test]
fn extra_opt_in_blocks_confirm_until_checked() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = stage_snapshot_modal_state();

    let _ = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let _ = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (output, _) = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (_, confirm_rect) = painted_texts(&output)
        .into_iter()
        .find(|(text, _)| text == "Authorize & Execute")
        .expect("confirm button label");

    let click_at = |state: &mut ReviewModalState, pos: Pos2| {
        let _ = render_modal_frame(
            &ctx,
            theme,
            Language::English,
            state,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, action) = render_modal_frame(
            &ctx,
            theme,
            Language::English,
            state,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        action
    };

    // Blocked while allow_extra_opt_in is false.
    let blocked = click_at(&mut state, confirm_rect.center());
    assert!(
        matches!(blocked, ModalAction::None),
        "extra opt-in gate must block confirmation when unchecked"
    );

    // Allowed once explicitly checked.
    state.allow_extra_opt_in = true;
    let _ = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (out2, _) = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (_, rect2) = painted_texts(&out2)
        .into_iter()
        .find(|(text, _)| text == "Authorize & Execute")
        .expect("confirm button label after opt-in");
    let confirmed = click_at(&mut state, rect2.center());
    assert!(
        matches!(confirmed, ModalAction::Confirm { allow_extra: true }),
        "checked extra opt-in must permit explicit click confirmation"
    );
}

#[test]
fn expired_review_token_disables_confirm_and_shows_expiry_banner() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = stage_snapshot_modal_state();
    state.allow_extra_opt_in = true;
    state.staged_at =
        Instant::now().checked_sub(Duration::from_secs(DEFAULT_MAX_TOKEN_AGE_SECS + 5));

    let _ = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let (output, _) = render_modal_frame(&ctx, theme, Language::English, &mut state, Vec::new());
    let texts = painted_texts(&output);
    assert!(
        texts
            .iter()
            .any(|(text, _)| text.contains("Token expired — stage again")),
        "expired token must clearly inform the user to stage again"
    );

    let (_, confirm_rect) = texts
        .into_iter()
        .find(|(text, _)| text == "Authorize & Execute")
        .expect("confirm button");
    let _ = render_modal_frame(
        &ctx,
        theme,
        Language::English,
        &mut state,
        vec![
            egui::Event::PointerMoved(confirm_rect.center()),
            egui::Event::PointerButton {
                pos: confirm_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let (_, action) = render_modal_frame(
        &ctx,
        theme,
        Language::English,
        &mut state,
        vec![egui::Event::PointerButton {
            pos: confirm_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(
        matches!(action, ModalAction::None),
        "expired token must disable Authorize & Execute"
    );
}

#[test]
fn app_uninstaller_click_emits_async_select_app_action() {
    let ctx = egui::Context::default();
    let theme = ThemeMode::Dark;
    theme.apply(&ctx);
    let mut state = AppUninstallerViewState {
        apps: vec![InstalledApplication {
            name: "Fixture Editor".into(),
            path: "/Applications/Fixture Editor.app".into(),
            bundle_id: "com.example.fixture-editor".into(),
            version: "2.1.0".into(),
            bytes: 120_000_000,
            brew_cask: None,
            is_running: false,
            ownership: AppOwnership::Unmanaged,
        }],
        ..Default::default()
    };
    let target_name = state.apps[0].name.clone();

    let mut frame_render = |events: Vec<egui::Event>| {
        let mut action = AppUninstallerAction::None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1180.0, 790.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = render_app_uninstaller_view(
                        ui,
                        &theme,
                        &mut state,
                        None,
                        Language::English,
                    );
                });
            },
        );
        (output, action)
    };

    let _ = frame_render(Vec::new());
    let (output, _) = frame_render(Vec::new());
    let (_, row_rect) = painted_texts(&output)
        .into_iter()
        .find(|(text, _)| text == &target_name)
        .expect("first application row must be painted");
    let _ = frame_render(vec![
        egui::Event::PointerMoved(row_rect.center()),
        egui::Event::PointerButton {
            pos: row_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let (_, action) = frame_render(vec![egui::Event::PointerButton {
        pos: row_rect.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);

    assert!(
        matches!(action, AppUninstallerAction::SelectApp(0)),
        "clicking an app row must emit async SelectApp(0) instead of synchronous disk scan"
    );
    assert!(
        state.is_loading_components,
        "selecting an app must set is_loading_components while worker loads components"
    );
}

#[test]
fn smart_downloads_selected_bytes_sums_across_all_subtabs() {
    let inst_path = "/Users/tester/Downloads/Installer.dmg".to_string();
    let inc_path = "/Users/tester/Downloads/pending.crdownload".to_string();
    let report = SmartDownloadsReport {
        total_bytes: 350_000_000,
        installers: vec![DownloadItem {
            name: "Installer.dmg".into(),
            path: inst_path.clone(),
            size: 200_000_000,
            category: "installers".into(),
            age_days: 45,
        }],
        archives: Vec::new(),
        incomplete: vec![DownloadItem {
            name: "pending.crdownload".into(),
            path: inc_path.clone(),
            size: 150_000_000,
            category: "incomplete".into(),
            age_days: 60,
        }],
        duplicates: Vec::new(),
    };
    let mut selected = HashSet::new();
    selected.insert(inst_path);
    selected.insert(inc_path);

    let state = SmartDownloadsViewState {
        current_subtab: DownloadTab::Archives,
        report: Some(report.clone()),
        selected_paths: selected.clone(),
        is_scanning: false,
        min_age_days: 30,
    };
    assert_eq!(state.current_subtab, DownloadTab::Archives);
    assert_eq!(
        total_selected_download_bytes(&report, &selected),
        350_000_000,
        "selected byte total must include installers + incomplete even when viewing Archives"
    );
}

fn populated_downloads_state() -> SmartDownloadsViewState {
    let path = "/Users/tester/Downloads/Xcode_Command_Line_Tools_16.dmg".to_string();
    let mut selected = HashSet::new();
    selected.insert(path.clone());
    SmartDownloadsViewState {
        current_subtab: DownloadTab::Installers,
        report: Some(SmartDownloadsReport {
            total_bytes: 1_250_000_000,
            installers: vec![DownloadItem {
                name: "Xcode_Command_Line_Tools_16.dmg".into(),
                path,
                size: 850_000_000,
                category: "installers".into(),
                age_days: 42,
            }],
            archives: vec![DownloadItem {
                name: "release-backup-long-archive-name.tar.gz".into(),
                path: "/Users/tester/Downloads/release-backup-long-archive-name.tar.gz".into(),
                size: 400_000_000,
                category: "archives".into(),
                age_days: 90,
            }],
            incomplete: Vec::new(),
            duplicates: Vec::new(),
        }),
        selected_paths: selected,
        is_scanning: false,
        min_age_days: 30,
    }
}

fn populated_doctor_state() -> DoctorViewState {
    DoctorViewState {
        diagnostics: vec![
            DiagnosticCheck {
                id: "macos_version".into(),
                title: "macOS Version".into(),
                status: "ok".into(),
                value: "15.1".into(),
                detail: String::new(),
            },
            DiagnosticCheck {
                id: "full_disk_access".into(),
                title: "Full Disk Access".into(),
                status: "warning".into(),
                value: "not_granted".into(),
                detail: String::new(),
            },
        ],
        snapshots: vec![SnapshotInfo {
            name: "com.apple.TimeMachine.2026-11-19-101500.local".into(),
            date: "2026-11-19 10:15:00".into(),
        }],
        target_gb: 10,
        is_running: false,
        disk_stats: Some(DiskStats {
            total_bytes: 500_000_000_000,
            free_bytes: 185_000_000_000,
            available_bytes: 185_000_000_000,
        }),
    }
}

fn populated_memory_state() -> MemoryViewState {
    MemoryViewState {
        processes: vec![
            ProcessInfo {
                pid: 412,
                ppid: 1,
                name: "mds_stores".into(),
                executable: "/System/Library/Frameworks/CoreServices.framework/mds_stores".into(),
                application: Some("macOS System".into()),
                rss_bytes: 540_000_000,
                cpu_percent: 4.2,
                category: "protected".into(),
                is_protected: true,
                growth_bytes_per_sec: 0.0,
                start_time: 100,
                uid: Some(501),
                bundle_path: None,
                growth_bytes: None,
                growing: false,
                history_ready: false,
                growth_window_seconds: 600,
                growth_elapsed_seconds: 0,
                growth_remaining_seconds: 600,
                memory_history: Vec::new(),
            },
            ProcessInfo {
                pid: 2814,
                ppid: 1,
                name: "Safari".into(),
                executable: "/Applications/Safari.app/Contents/MacOS/Safari".into(),
                application: Some("Safari".into()),
                rss_bytes: 980_000_000,
                cpu_percent: 6.5,
                category: "applications".into(),
                is_protected: false,
                growth_bytes_per_sec: 340.0,
                start_time: 200,
                uid: Some(501),
                bundle_path: Some("/Applications/Safari.app".into()),
                growth_bytes: Some(340 * 1024 * 1024),
                growing: true,
                history_ready: true,
                growth_window_seconds: 600,
                growth_elapsed_seconds: 600,
                growth_remaining_seconds: 0,
                memory_history: (0..12).map(|i| 700_000_000 + i * 30_000_000).collect(),
            },
        ],
        search_query: String::new(),
        group_by_app: true,
        is_refreshing: false,
        has_loaded: true,
        selected: None,
        icons: Default::default(),
        requested_icons: Default::default(),
    }
}

fn populated_history_state() -> HistoryViewState {
    HistoryViewState {
        is_loading: false,
        show_only_restorable: false,
        operations: vec![OperationRecord {
            timestamp: "2026-11-19T12:00:00Z".into(),
            operation_id: "op-1".into(),
            event_type: Some("cleanup".into()),
            category: Some("User caches".into()),
            label: Some("Xcode DerivedData Cache".into()),
            path: Some("/Users/tester/Library/Caches/com.apple.dt.Xcode".into()),
            status: "completed".into(),
            error: None,
            trash_path: None,
            trash_identity: None,
            processed_estimated_bytes: 1_200_000_000,
            estimated_reclaimed_bytes: 1_200_000_000,
            reclaim_status: Some("estimated".into()),
            details: None,
            freed: Some(1_200_000_000),
            failed: Some(0),
            skipped: Some(0),
            scanned_estimated_bytes: Some(1_200_000_000),
            trash_moved_estimated_bytes: None,
            observed_free_bytes_delta: None,
        }],
        restorable: vec![RestorableItem {
            operation_id: "op-2".into(),
            timestamp: "2026-11-19T12:05:00Z".into(),
            original_path: "/Users/tester/Downloads/Installer.dmg".into(),
            trash_path: "/Users/tester/.Trash/Installer.dmg".into(),
            label: "Installer.dmg".into(),
            bytes: 200_000_000,
            exists_in_trash: true,
        }],
    }
}

#[test]
fn redesigned_views_stay_inside_center_column_bounds() {
    let disk_summary = SidebarDiskSummary {
        used_bytes: 315_000_000_000,
        total_bytes: 500_000_000_000,
        available_bytes: 185_000_000_000,
    };

    for size in [Vec2::new(960.0, 640.0), Vec2::new(1180.0, 790.0)] {
        let content = Rect::from_min_max(
            Pos2::new(SIDEBAR_WIDTH + CENTRAL_MARGIN_X, CENTRAL_MARGIN_Y),
            Pos2::new(size.x - CENTRAL_MARGIN_X, size.y - CENTRAL_MARGIN_Y),
        );
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            for language in [Language::English, Language::Turkish] {
                type ViewCase = (&'static str, NavTab, Box<dyn FnMut(&mut egui::Ui)>);
                let cases: [ViewCase; 7] = [
                    ("Smart Clean", NavTab::SmartClean, {
                        let mut state = redesigned_fixtures::populated_smart_clean_state();
                        Box::new(move |ui| {
                            let _ = render_smart_clean_view(ui, &theme, &mut state, None, language);
                        })
                    }),
                    ("Browser Privacy", NavTab::BrowserPrivacy, {
                        let mut state = redesigned_fixtures::populated_browser_state();
                        Box::new(move |ui| {
                            let _ =
                                render_browser_privacy_view(ui, &theme, &mut state, None, language);
                        })
                    }),
                    ("Smart Downloads", NavTab::SmartDownloads, {
                        let mut state = populated_downloads_state();
                        Box::new(move |ui| {
                            let _ =
                                render_smart_downloads_view(ui, &theme, &mut state, None, language);
                        })
                    }),
                    ("Health & Doctor", NavTab::HealthDoctor, {
                        let mut state = populated_doctor_state();
                        Box::new(move |ui| {
                            let _ = render_doctor_view(ui, &theme, &mut state, language);
                        })
                    }),
                    ("Memory & CPU", NavTab::MemoryManagement, {
                        let mut state = populated_memory_state();
                        Box::new(move |ui| {
                            let _ = render_memory_view(ui, &theme, &mut state, language);
                        })
                    }),
                    ("History & Recovery", NavTab::History, {
                        let mut state = populated_history_state();
                        Box::new(move |ui| {
                            let _ = render_history_view(ui, &theme, &mut state, language);
                        })
                    }),
                    ("Settings", NavTab::Settings, {
                        let mut state = SettingsViewState::default();
                        let mut lang = language;
                        let mut mode = theme;
                        Box::new(move |ui| {
                            let _ = render_settings_view(ui, &mut mode, &mut lang, &mut state);
                        })
                    }),
                ];

                for (name, tab, mut render) in cases {
                    let ctx = egui::Context::default();
                    theme.apply(&ctx);
                    let mut logo = BrandedLogo::default();
                    logo.ensure_loaded(&ctx);
                    let mut cur_tab = tab;
                    let mut mode = theme;
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::SidePanel::left("test_sidebar")
                                .resizable(false)
                                .exact_width(SIDEBAR_WIDTH)
                                .frame(
                                    egui::Frame::NONE
                                        .fill(mode.sidebar_bg())
                                        .inner_margin(egui::Margin::symmetric(12, 0)),
                                )
                                .show(ctx, |ui| {
                                    render_sidebar_with_status(
                                        ui,
                                        &mut cur_tab,
                                        language,
                                        &mut mode,
                                        logo.texture(),
                                        Some(&disk_summary),
                                    );
                                });
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE.fill(mode.bg()).inner_margin(
                                    egui::Margin::symmetric(
                                        CENTRAL_MARGIN_X as i8,
                                        CENTRAL_MARGIN_Y as i8,
                                    ),
                                ))
                                .show(ctx, |ui| render(ui));
                        },
                    );

                    for rect in card_rects(&output, theme) {
                        assert!(
                            rect.left() >= content.left() - 1.0
                                && rect.right() <= content.right() + 1.0,
                            "{name} ({size:?}, {theme:?}, {language:?}) card leaves center column: {:?}",
                            rect
                        );
                    }
                    for (text, rect) in painted_texts(&output) {
                        if rect.left() < content.left() - 1.0 {
                            continue;
                        }
                        assert!(
                            rect.right() <= content.right() + 1.0,
                            "{name} ({size:?}, {theme:?}, {language:?}) text '{text}' clips window edge: {:?}",
                            rect
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn every_gui_translation_key_has_turkish_entry() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_root = manifest.join("src");
    let mut stack = vec![src_root];
    let mut keys = HashSet::new();

    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                let text = std::fs::read_to_string(&path).expect("read rs file");
                extract_call_literals(&text, "t(", &mut keys);
                extract_call_literals(&text, "translate(", &mut keys);
            }
        }
    }

    assert!(!keys.is_empty(), "expected extracted GUI translation keys");
    let identical_terms: HashSet<&'static str> = [
        "CPU",
        "PID",
        "RSS",
        "Flutter / Dart",
        "Homebrew",
        "App Store",
    ]
    .into_iter()
    .collect();
    let mut missing: Vec<String> = keys
        .into_iter()
        .filter(|key| !identical_terms.contains(key.as_str()))
        .filter(|key| translate(key, Language::Turkish) == key.as_str())
        .collect();
    missing.sort();
    assert!(
        missing.is_empty(),
        "GUI keys missing Turkish translations in i18n.rs: {missing:?}"
    );
}

fn extract_call_literals(source: &str, marker: &str, out: &mut HashSet<String>) {
    let mut offset = 0usize;
    while let Some(rel) = source[offset..].find(marker) {
        let idx = offset + rel;
        let boundary_ok = idx == 0
            || !source[..idx]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        let after_marker = &source[idx + marker.len()..];
        if boundary_ok {
            let trimmed = after_marker.trim_start();
            if let Some(quoted) = trimmed.strip_prefix('"') {
                if let Some(end) = quoted.find('"') {
                    let candidate = &quoted[..end];
                    if !candidate.is_empty() && !candidate.contains('\\') {
                        out.insert(candidate.to_string());
                    }
                }
            }
        }
        offset = idx + marker.len();
    }
}
