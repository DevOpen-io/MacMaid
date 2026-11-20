use eframe::egui;
use macmaid_core::analyzer::{DirectoryEntry, MeasurementState};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::models::{CleanupAction, CleanupCategory, CleanupItem, RiskLevel};
use macmaid_core::review::{cleanup_plan, AuthorizationError, AuthorizationManager};
use macmaid_gui::branding::{logo_pixels, sidebar_logo_color_image, viewport_icon, BrandedLogo};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::treemap_cache::TreemapListing;
use macmaid_gui::treemap_layout::compute_treemap_layout;
use macmaid_gui::views::app_uninstaller::{render_app_uninstaller_view, AppUninstallerViewState};
use macmaid_gui::views::browser::{render_browser_privacy_view, BrowserPrivacyViewState};
use macmaid_gui::views::developer::{render_developer_storage_view, DeveloperStorageViewState};
use macmaid_gui::views::doctor::{render_doctor_view, DoctorViewState};
use macmaid_gui::views::downloads::{render_smart_downloads_view, SmartDownloadsViewState};
use macmaid_gui::views::duplicates::{
    copy_role_label, render_duplicates_view, DuplicateFinderViewState,
};
use macmaid_gui::views::history::{render_history_view, HistoryViewState};
use macmaid_gui::views::large_files::{render_large_files_view, LargeFilesViewState};
use macmaid_gui::views::memory::{render_memory_view, MemoryViewState};
use macmaid_gui::views::project_purge::{render_project_purge_view, ProjectPurgeViewState};
use macmaid_gui::views::settings::{render_settings_view, SettingsViewState};
use macmaid_gui::views::sidebar::{
    nav_row_id, navigation_groups, navigation_tabs, render_sidebar, NavTab, SIDEBAR_WIDTH,
};
use macmaid_gui::views::smart_clean::{render_smart_clean_view, SmartCleanViewState};
use macmaid_gui::views::treemap::{
    render_treemap_view, undrawn_entries, TreemapAction, TreemapViewState,
};
use macmaid_gui::views::widgets::{page_header, status_banner};
use std::path::PathBuf;

#[test]
fn test_gui_navigation_tabs_count_and_titles() {
    let tabs = [
        NavTab::SmartClean,
        NavTab::AppUninstaller,
        NavTab::ProjectPurge,
        NavTab::DeveloperStorage,
        NavTab::MemoryManagement,
        NavTab::StorageTreemap,
        NavTab::DuplicateFinder,
        NavTab::LargeFiles,
        NavTab::SmartDownloads,
        NavTab::HealthDoctor,
        NavTab::BrowserPrivacy,
        NavTab::History,
        NavTab::Settings,
    ];

    assert_eq!(tabs.len(), 13, "MacMaid must have exactly 13 sidebar tabs");

    for tab in tabs {
        let en = tab.title(Language::English);
        let tr = tab.title(Language::Turkish);

        assert!(!en.is_empty(), "English title must not be empty");
        assert!(!tr.is_empty(), "Turkish title must not be empty");
        assert_ne!(
            en, tr,
            "Turkish and English titles must be distinct translations"
        );
        let _ = tab.icon();
    }
}

#[test]
fn all_views_render_empty_states_without_panicking() {
    let theme = ThemeMode::Dark;
    let language = Language::Turkish;

    fn render_once(mut render: impl FnMut(&mut egui::Ui)) {
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_min_height(700.0);
                render(ui);
            });
        });
    }
    render_once(|ui| {
        let _ = render_smart_clean_view(
            ui,
            &theme,
            &mut SmartCleanViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_app_uninstaller_view(
            ui,
            &theme,
            &mut AppUninstallerViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_project_purge_view(
            ui,
            &theme,
            &mut ProjectPurgeViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_developer_storage_view(
            ui,
            &theme,
            &mut DeveloperStorageViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_memory_view(ui, &theme, &mut MemoryViewState::default(), language);
    });
    render_once(|ui| {
        let _ = render_treemap_view(ui, &theme, &mut TreemapViewState::default(), None, language);
    });
    render_once(|ui| {
        let _ = render_duplicates_view(
            ui,
            &theme,
            &mut DuplicateFinderViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_large_files_view(
            ui,
            &theme,
            &mut LargeFilesViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_smart_downloads_view(
            ui,
            &theme,
            &mut SmartDownloadsViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_doctor_view(ui, &theme, &mut DoctorViewState::default(), language);
    });
    render_once(|ui| {
        let _ = render_browser_privacy_view(
            ui,
            &theme,
            &mut BrowserPrivacyViewState::default(),
            None,
            language,
        );
    });
    render_once(|ui| {
        let _ = render_history_view(ui, &theme, &mut HistoryViewState::default(), language);
    });
    render_once(|ui| {
        let mut theme = theme;
        let mut language = language;
        let _ = render_settings_view(
            ui,
            &mut theme,
            &mut language,
            &mut SettingsViewState::default(),
        );
    });
}

#[test]
fn test_squarified_treemap_geometric_invariants() {
    let items = vec![
        DirectoryEntry {
            name: "Applications".into(),
            path: PathBuf::from("/Users/test/Applications"),
            bytes: 50 * 1024 * 1024 * 1024, // 50 GB (50%)
            is_dir: true,
            state: MeasurementState::Complete,
        },
        DirectoryEntry {
            name: "Library".into(),
            path: PathBuf::from("/Users/test/Library"),
            bytes: 30 * 1024 * 1024 * 1024, // 30 GB (30%)
            is_dir: true,
            state: MeasurementState::Complete,
        },
        DirectoryEntry {
            name: "Projects".into(),
            path: PathBuf::from("/Users/test/Projects"),
            bytes: 15 * 1024 * 1024 * 1024, // 15 GB (15%)
            is_dir: true,
            state: MeasurementState::Complete,
        },
        DirectoryEntry {
            name: "Downloads".into(),
            path: PathBuf::from("/Users/test/Downloads"),
            bytes: 5 * 1024 * 1024 * 1024, // 5 GB (5%)
            is_dir: true,
            state: MeasurementState::Complete,
        },
    ];

    let total_bytes: u64 = items.iter().map(|i| i.bytes).sum();
    assert_eq!(total_bytes, 100 * 1024 * 1024 * 1024);

    let bounds_w = 1000.0_f32;
    let bounds_h = 600.0_f32;
    let total_canvas_area = bounds_w * bounds_h;
    assert_eq!(total_canvas_area, 600_000.0);

    let layout = compute_treemap_layout(&items, 0.0, 0.0, bounds_w, bounds_h);
    assert_eq!(
        layout.len(),
        items.len(),
        "Each item must have a laid out rectangle"
    );

    let eps = 0.5_f32; // Floating point precision tolerance in pixels

    // Invariant 1: Containment
    for item in &layout {
        assert!(
            item.x >= -eps
                && (item.x + item.w) <= bounds_w + eps
                && item.y >= -eps
                && (item.y + item.h) <= bounds_h + eps,
            "Rectangle {:?} must be contained within [0, 0, {}, {}]",
            (item.x, item.y, item.w, item.h),
            bounds_w,
            bounds_h
        );
    }

    // Invariant 2: Non-overlapping rectangles
    for i in 0..layout.len() {
        for j in (i + 1)..layout.len() {
            let r1 = &layout[i];
            let r2 = &layout[j];
            let x_overlap = (r1.x + r1.w).min(r2.x + r2.w) - r1.x.max(r2.x);
            let y_overlap = (r1.y + r1.h).min(r2.y + r2.h) - r1.y.max(r2.y);
            let overlap_area = if x_overlap > 0.0 && y_overlap > 0.0 {
                x_overlap * y_overlap
            } else {
                0.0
            };
            assert!(
                overlap_area < 1.0,
                "Rectangles for '{}' and '{}' must not overlap. Overlap area: {}",
                r1.name,
                r2.name,
                overlap_area
            );
        }
    }

    // Invariant 3: Exact area proportionality
    let mut sum_area = 0.0_f32;
    for item in &layout {
        let area = item.w * item.h;
        sum_area += area;

        let expected_ratio = item.bytes as f32 / total_bytes as f32;
        let expected_area = total_canvas_area * expected_ratio;
        let diff = (area - expected_area).abs();
        let pct_error = diff / expected_area;

        assert!(
            pct_error < 0.01,
            "Item '{}' area ({}) must match proportional expected area ({}) within 1%. Error: {:.4}%",
            item.name,
            area,
            expected_area,
            pct_error * 100.0
        );

        // Invariant 4: Bounded aspect ratio (squarified property)
        let aspect = (item.w / item.h).max(item.h / item.w);
        assert!(
            aspect <= 4.0,
            "Squarified Treemap item '{}' aspect ratio ({:.2}) must be reasonably bounded (<= 4.0)",
            item.name,
            aspect
        );
    }

    // Invariant 5: Canvas coverage (100% of canvas covered)
    assert!(
        (sum_area - total_canvas_area).abs() < 10.0,
        "Total layout area ({}) must cover container area ({})",
        sum_area,
        total_canvas_area
    );
}

#[test]
fn zero_byte_directories_stay_reachable_through_the_fallback_list() {
    let items = vec![
        DirectoryEntry {
            name: "Full".into(),
            path: PathBuf::from("/Users/test/Full"),
            bytes: 100,
            is_dir: true,
            state: MeasurementState::Complete,
        },
        DirectoryEntry {
            name: "Empty".into(),
            path: PathBuf::from("/Users/test/Empty"),
            bytes: 0,
            is_dir: true,
            state: MeasurementState::Complete,
        },
    ];

    let layout = compute_treemap_layout(&items, 0.0, 0.0, 600.0, 400.0);
    let drawn = layout
        .iter()
        .filter(|rect| !rect.is_aggregate)
        .map(|rect| rect.path.clone())
        .collect::<std::collections::HashSet<PathBuf>>();
    assert!(!drawn.contains(&PathBuf::from("/Users/test/Empty")));

    let undrawn = undrawn_entries(&items, &drawn);
    assert_eq!(undrawn.len(), 1);
    assert_eq!(undrawn[0].name, "Empty");
    assert!(
        undrawn[0].bytes == 0,
        "the fallback must not invent a byte weight to make a rectangle"
    );

    // The same listing renders with the zero folder reachable from the compact list below.
    let theme = ThemeMode::Dark;
    let context = egui::Context::default();
    let mut state = TreemapViewState {
        items: TreemapListing {
            entries: std::sync::Arc::new(items),
            ..TreemapListing::default()
        },
        has_scanned: true,
        ..TreemapViewState::default()
    };
    let mut rendered_action = None;
    let _ = context.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.set_min_height(700.0);
            rendered_action = Some(render_treemap_view(
                ui,
                &theme,
                &mut state,
                None,
                Language::English,
            ));
        });
    });
    assert!(
        matches!(rendered_action, Some(TreemapAction::None)),
        "rendering the fallback must not start a walk or a destructive action by itself"
    );
}

#[test]
fn huge_directories_are_clustered_into_a_non_actionable_other_node() {
    let items = (0..450)
        .map(|index| DirectoryEntry {
            name: format!("item-{index}"),
            path: PathBuf::from(format!("/Users/test/folder/item-{index}")),
            bytes: 1024 + index as u64,
            is_dir: index % 2 == 0,
            state: MeasurementState::Complete,
        })
        .collect::<Vec<_>>();

    let layout = compute_treemap_layout(&items, 0.0, 0.0, 1000.0, 600.0);
    assert!(layout.len() <= 400);
    let aggregate = layout
        .iter()
        .find(|item| item.is_aggregate)
        .expect("aggregate node");
    assert!(
        !aggregate.is_dir,
        "aggregate must never be actionable as a directory"
    );
}

#[test]
fn measured_first_ranking_chooses_the_tiles_and_the_fallback() {
    let mut items = (0..399)
        .map(|index| DirectoryEntry {
            name: format!("complete-{index:03}"),
            path: PathBuf::from(format!("/Users/test/folder/complete-{index:03}")),
            bytes: 1_000_000,
            is_dir: false,
            state: MeasurementState::Complete,
        })
        .collect::<Vec<_>>();
    items.extend((0..2).map(|index| DirectoryEntry {
        name: format!("partial-{index}"),
        path: PathBuf::from(format!("/Users/test/folder/partial-{index}")),
        bytes: 1_100_000,
        is_dir: true,
        state: MeasurementState::Partial,
    }));

    let layout = compute_treemap_layout(&items, 0.0, 0.0, 1_000.0, 600.0);
    let drawn = layout
        .iter()
        .filter(|rect| !rect.is_aggregate)
        .map(|rect| rect.path.clone())
        .collect::<std::collections::HashSet<PathBuf>>();

    assert_eq!(
        drawn.len(),
        399,
        "every fully measured row must win a tile before a larger partial row"
    );
    assert!(
        items
            .iter()
            .filter(|item| item.state == MeasurementState::Complete)
            .all(|item| drawn.contains(&item.path)),
        "no measured row may be pushed into the aggregate by a partial subtotal"
    );
    assert!(
        layout.iter().any(|rect| rect.is_aggregate),
        "the partial rows that did not fit are aggregated"
    );

    let fallback = undrawn_entries(&items, &std::collections::HashSet::new());
    let states = fallback.iter().map(|entry| entry.state).collect::<Vec<_>>();
    assert_eq!(states.len(), 401);
    assert!(
        states[..399]
            .iter()
            .all(|state| *state == MeasurementState::Complete),
        "the fallback presents measured rows first"
    );
    assert!(
        states[399..]
            .iter()
            .all(|state| *state == MeasurementState::Partial),
        "partial subtotals stay visibly below measured rows"
    );
}

#[test]
fn a_wide_listing_is_tiled_with_one_exact_aggregate_and_no_full_ranking() {
    // 5,000 rows in an order no walk produces. The tile selection ranks them itself — the visible
    // set is selected by index, so a repaint of a wide directory neither clones nor sorts the whole
    // listing — and the aggregate carries exactly the tail it did not draw.
    let items = (0..5_000)
        .map(|index| DirectoryEntry {
            name: format!("row-{index:05}"),
            path: PathBuf::from(format!("/Users/test/wide/row-{index:05}")),
            bytes: if index % 7 == 0 {
                0
            } else {
                (index as u64 % 97) * 1_000 + 1
            },
            is_dir: index % 2 == 0,
            state: if index % 3 == 0 {
                MeasurementState::Partial
            } else {
                MeasurementState::Complete
            },
        })
        .collect::<Vec<_>>();

    let layout = compute_treemap_layout(&items, 0.0, 0.0, 1_200.0, 800.0);

    assert!(
        layout.len() <= 400,
        "the canvas draws a bounded number of rectangles"
    );
    let aggregate = layout
        .iter()
        .find(|rect| rect.is_aggregate)
        .expect("the rows beyond the budget are aggregated");
    let drawn_bytes = layout
        .iter()
        .filter(|rect| !rect.is_aggregate)
        .map(|rect| rect.bytes)
        .sum::<u64>();
    assert_eq!(
        drawn_bytes + aggregate.bytes,
        items.iter().map(|item| item.bytes).sum::<u64>(),
        "the aggregate is exactly the bytes the tiles did not draw"
    );
    assert!(
        layout
            .iter()
            .filter(|rect| !rect.is_aggregate)
            .all(|rect| rect.state == MeasurementState::Complete),
        "a measured row wins a tile before any partial subtotal"
    );
}

#[test]
fn test_review_authorization_safety_guarantees() {
    let item = CleanupItem::new(
        CleanupCategory::UserCaches,
        "Test Cache",
        Some(PathBuf::from("/Users/test/Library/Caches/com.test.app")),
        1024 * 1024,
        RiskLevel::Safe,
        "Temporary cache data",
        CleanupAction::remove_path(),
    );

    let plan = cleanup_plan("Test Review", &[item]);
    let auth = AuthorizationManager::new();
    let token = auth.issue_token("clean", &plan);

    assert!(!token.is_empty());
    assert!(token.split(':').count() >= 5);

    // First consumption must succeed
    let res1 = auth.validate_and_consume("clean", &token, &plan, false);
    assert!(res1.is_ok(), "First token consumption should succeed");

    // Replay attack must be blocked (fail-closed single-use token)
    let res2 = auth.validate_and_consume("clean", &token, &plan, false);
    assert!(res2.is_err(), "Token replay should be rejected");
}

#[test]
fn test_token_invalidation_on_selection_change() {
    let item1 = CleanupItem::new(
        CleanupCategory::UserCaches,
        "Cache 1",
        Some(PathBuf::from("/Users/test/Library/Caches/com.app.one")),
        1024 * 1024,
        RiskLevel::Safe,
        "Temporary cache",
        CleanupAction::remove_path(),
    );
    let item2 = CleanupItem::new(
        CleanupCategory::UserCaches,
        "Cache 2",
        Some(PathBuf::from("/Users/test/Library/Caches/com.app.two")),
        2048 * 1024,
        RiskLevel::Safe,
        "Temporary cache",
        CleanupAction::remove_path(),
    );

    let plan = cleanup_plan("Test Plan", &[item1, item2]);
    let auth = AuthorizationManager::new();
    let token = auth.issue_token("clean", &plan);

    // User modifies selection -> bump generation
    auth.bump_generation("clean");

    // Attempting to consume old token MUST fail with StaleGeneration
    let res = auth.validate_and_consume("clean", &token, &plan, false);
    assert!(
        matches!(res, Err(AuthorizationError::StaleGeneration { .. })),
        "Token issued before selection change must be rejected as stale generation"
    );
}

#[test]
fn original_logo_is_embedded_and_transparent_padding_is_removed() {
    let logo = logo_pixels().expect("embedded original MacMaid logo must decode");
    assert!(logo.width > 0 && logo.height > 0);
    assert_eq!(
        logo.rgba.len(),
        logo.width as usize * logo.height as usize * 4
    );

    // The source artwork carries wide transparent margins; branding must crop them.
    assert!(
        logo.width < 1100 && logo.height < 1100,
        "transparent padding must be cropped (got {}x{})",
        logo.width,
        logo.height
    );
    let center_alpha =
        logo.rgba[((logo.height / 2) * logo.width + logo.width / 2) as usize * 4 + 3];
    assert!(center_alpha > 0, "cropped logo must keep the artwork");

    let sidebar_image = sidebar_logo_color_image().expect("sidebar logo image");
    assert_eq!(sidebar_image.size, [128, 128]);

    let icon = viewport_icon().expect("viewport icon");
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba.len(), 256 * 256 * 4);
}

#[test]
fn sidebar_navigation_covers_every_view_once() {
    let tabs = navigation_tabs().collect::<Vec<_>>();
    assert_eq!(tabs.len(), 13, "all 13 views must stay in the sidebar");
    for tab in &tabs {
        assert_eq!(
            tabs.iter().filter(|candidate| *candidate == tab).count(),
            1,
            "each view must appear exactly once"
        );
    }

    for (group, group_tabs) in navigation_groups() {
        assert_ne!(
            translate(group, Language::English),
            translate(group, Language::Turkish)
        );
        assert!(!group_tabs.is_empty());
    }
    for tab in tabs.iter().copied() {
        assert_ne!(tab.title(Language::English), tab.title(Language::Turkish));
        if tab != NavTab::Settings {
            assert_ne!(nav_row_id(tab), nav_row_id(NavTab::Settings));
        }
    }
}

fn draw_sidebar(
    context: &egui::Context,
    selected: &mut NavTab,
    theme: &mut ThemeMode,
    logo: &BrandedLogo,
    input: egui::RawInput,
) {
    let _ = context.run(input, |ctx| {
        egui::SidePanel::left("test_sidebar")
            .exact_width(SIDEBAR_WIDTH)
            .show(ctx, |ui| {
                render_sidebar(ui, selected, Language::English, theme, logo.texture());
            });
    });
}

#[test]
fn sidebar_rows_are_keyboard_focusable_and_activatable() {
    let context = egui::Context::default();
    let mut selected = NavTab::SmartClean;
    let mut theme = ThemeMode::Dark;
    let mut logo = BrandedLogo::default();
    logo.ensure_loaded(&context);

    draw_sidebar(
        &context,
        &mut selected,
        &mut theme,
        &logo,
        egui::RawInput::default(),
    );
    context.memory_mut(|memory| memory.request_focus(nav_row_id(NavTab::Settings)));
    let enter = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    draw_sidebar(&context, &mut selected, &mut theme, &logo, enter.clone());
    assert_eq!(
        selected,
        NavTab::Settings,
        "focused sidebar row must activate with Enter"
    );

    context.memory_mut(|memory| memory.request_focus(nav_row_id(NavTab::SmartClean)));
    let arrow_down = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    draw_sidebar(&context, &mut selected, &mut theme, &logo, arrow_down);
    let focused = context
        .memory(|memory| memory.focused())
        .expect("ArrowDown must keep focus in the sidebar");
    let focused_tab = navigation_tabs()
        .find(|tab| nav_row_id(*tab) == focused)
        .expect("ArrowDown must focus a sidebar row");
    assert_ne!(
        focused_tab,
        NavTab::SmartClean,
        "ArrowDown must move focus to another sidebar row"
    );
    draw_sidebar(&context, &mut selected, &mut theme, &logo, enter);
    assert_eq!(
        selected, focused_tab,
        "keyboard activation must select the focused sidebar row"
    );
}

#[test]
fn sidebar_renders_branding_in_both_languages_and_appearances() {
    for language in [Language::English, Language::Turkish] {
        for mut theme in [ThemeMode::Dark, ThemeMode::Light] {
            let context = egui::Context::default();
            let mut selected = NavTab::SmartClean;
            let mut logo = BrandedLogo::default();
            logo.ensure_loaded(&context);
            let _ = context.run(egui::RawInput::default(), |ctx| {
                egui::SidePanel::left("branding_sidebar")
                    .exact_width(SIDEBAR_WIDTH)
                    .show(ctx, |ui| {
                        render_sidebar(ui, &mut selected, language, &mut theme, logo.texture());
                    });
            });
            assert_eq!(selected, NavTab::SmartClean);
        }
    }
}

#[test]
fn headers_and_status_banners_stay_inside_a_narrow_center_column() {
    for theme in [ThemeMode::Dark, ThemeMode::Light] {
        let context = egui::Context::default();
        let mut header_width = 0.0_f32;
        let mut banner_width = 0.0_f32;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(744.0, 700.0),
            )),
            ..Default::default()
        };
        let _ = context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                page_header(
                    ui,
                    &theme,
                    "Büyük ve Eski Dosyalar",
                    translate(
                        "Selected files are moved to Trash and remain recoverable.",
                        Language::Turkish,
                    ),
                    translate("Scan Now", Language::Turkish),
                    true,
                );
                header_width = ui.min_rect().width();
                ui.add_space(8.0);
                status_banner(
                    ui,
                    &theme,
                    "Tarama başarısız oldu: korunan dizinlere erişim izni verilmedi ve işlem durduruldu.",
                    true,
                    translate("Dismiss", Language::Turkish),
                );
                banner_width = ui.min_rect().width();
            });
        });
        assert!(
            header_width <= 744.5,
            "page header must not overflow the center column ({header_width})"
        );
        assert!(
            banner_width <= 744.5,
            "status banner must not overflow the center column ({banner_width})"
        );
    }
}

#[test]
fn duplicate_finder_marks_the_preserved_copy_without_claiming_it_is_original() {
    for language in [Language::English, Language::Turkish] {
        let kept = copy_role_label(false, true, language);
        assert_eq!(kept, translate("Kept copy", language));
        assert_ne!(
            kept,
            translate("Original", language),
            "the preserved copy must never be labelled original"
        );
        assert_ne!(kept.to_lowercase(), "best");
        assert_eq!(
            copy_role_label(true, true, language),
            translate("Copy", language),
            "copies selected for removal stay plain copies"
        );
        assert_eq!(
            copy_role_label(false, false, language),
            translate("Copy", language),
            "an untouched group has no kept copy yet"
        );
    }
    assert_ne!(
        translate("Kept copy", Language::English),
        translate("Kept copy", Language::Turkish)
    );
}

#[test]
fn settings_explain_local_processing_and_user_initiated_network_use() {
    for language in [Language::English, Language::Turkish] {
        for mut theme in [ThemeMode::Dark, ThemeMode::Light] {
            let context = egui::Context::default();
            let mut state = SettingsViewState::default();
            let mut selected_language = language;
            let mut action = None;
            let _ = context.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = Some(render_settings_view(
                        ui,
                        &mut theme,
                        &mut selected_language,
                        &mut state,
                    ));
                });
            });
            assert!(
                matches!(
                    action,
                    Some(macmaid_gui::views::settings::SettingsAction::None)
                ),
                "rendering settings must not start a network action"
            );
            assert_eq!(selected_language, language);
        }
    }

    let local = translate(
        "Scans and cleanup run locally on this Mac.",
        Language::English,
    );
    let network = translate(
        "Update checks and opening the release page need network access, and only run when you start them.",
        Language::English,
    );
    assert!(network.contains("network access"));
    for text in [local, network] {
        assert_ne!(
            translate(text, Language::Turkish),
            text,
            "every settings notice needs a Turkish entry"
        );
    }
}

#[test]
fn project_purge_searches_the_home_folder_by_default() {
    let home = macmaid_core::safety::dirs_home().expect("tests require HOME");
    let state = ProjectPurgeViewState::default();
    assert_eq!(
        state.search_paths,
        vec![home],
        "project discovery must start from the home folder instead of a fixed folder shortlist"
    );
}

/// The Storage Treemap view driven headlessly, with the pointer and wheel events the production
/// view receives from a user, so reachability is checked through the real rendering path.
struct TreemapHarness {
    context: egui::Context,
    state: TreemapViewState,
    size: egui::Vec2,
    language: Language,
}

impl TreemapHarness {
    fn new(state: TreemapViewState) -> Self {
        Self {
            context: egui::Context::default(),
            state,
            size: egui::Vec2::new(900.0, 1100.0),
            language: Language::English,
        }
    }

    fn in_language(state: TreemapViewState, language: Language) -> Self {
        Self {
            language,
            ..Self::new(state)
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> (egui::FullOutput, TreemapAction) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut action = TreemapAction::None;
        let output = self.context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_min_height(self.size.y);
                action =
                    render_treemap_view(ui, &ThemeMode::Dark, &mut self.state, None, self.language);
            });
        });
        (output, action)
    }

    /// Scroll the compact list while the pointer is over one of its rows.
    fn scroll_list_to_end(&mut self, over_row: egui::Pos2) {
        for _ in 0..4 {
            self.frame(vec![
                egui::Event::PointerMoved(over_row),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::Vec2::new(0.0, -10_000.0),
                    modifiers: egui::Modifiers::default(),
                },
            ]);
        }
    }

    fn click_at(&mut self, position: egui::Pos2) -> TreemapAction {
        self.frame(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            },
        ]);
        let (_, action) = self.frame(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        }]);
        action
    }
}

/// Where the view painted `text`, so a test can aim the pointer at a rendered widget.
fn painted_text_position(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text_shape) if text_shape.galley.text() == text => {
                Some(text_shape.pos)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, text)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|clipped| find(&clipped.shape, text))
}

/// True when any painted shape carries text containing `needle`.
fn painted_text_contains(output: &egui::FullOutput, needle: &str) -> bool {
    fn find(shape: &egui::Shape, needle: &str) -> bool {
        match shape {
            egui::Shape::Text(text_shape) => text_shape.galley.text().contains(needle),
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| find(shape, needle)),
            _ => false,
        }
    }
    output
        .shapes
        .iter()
        .any(|clipped| find(&clipped.shape, needle))
}

fn progressive_treemap_state(complete: bool) -> TreemapViewState {
    let entries = vec![
        DirectoryEntry {
            name: "Archive.zip".into(),
            path: PathBuf::from("/Users/test/Downloads/Archive.zip"),
            bytes: 1_024,
            is_dir: false,
            state: MeasurementState::Complete,
        },
        DirectoryEntry {
            name: "Measuring".into(),
            path: PathBuf::from("/Users/test/Downloads/Measuring"),
            bytes: 0,
            is_dir: true,
            state: if complete {
                MeasurementState::Partial
            } else {
                MeasurementState::Pending
            },
        },
        DirectoryEntry {
            name: "Closed".into(),
            path: PathBuf::from("/Users/test/Downloads/Closed"),
            bytes: 0,
            is_dir: true,
            state: MeasurementState::Unavailable,
        },
    ];
    TreemapViewState {
        current_path: PathBuf::from("/Users/test/Downloads"),
        breadcrumbs: vec![PathBuf::from("/Users/test/Downloads")],
        items: TreemapListing {
            entries: std::sync::Arc::new(entries),
            issues: std::sync::Arc::new(Vec::new()),
            complete,
            walk_failed: false,
            path_index: Default::default(),
        },
        has_scanned: true,
        ..TreemapViewState::default()
    }
}

#[test]
fn treemap_status_names_the_subtotal_pending_and_partial_states_in_both_languages() {
    for (language, subtotal, measuring, partial_total, not_measured) in [
        (
            Language::English,
            "Subtotal",
            "Measuring…",
            "Partial total",
            "Not measured",
        ),
        (
            Language::Turkish,
            "Ara toplam",
            "Ölçülüyor…",
            "Kısmi toplam",
            "Ölçülemedi",
        ),
    ] {
        let mut harness = TreemapHarness::in_language(progressive_treemap_state(false), language);
        let (output, _) = harness.frame(Vec::new());
        assert!(
            painted_text_contains(&output, subtotal),
            "a listing still being measured must say its total is a subtotal ({language:?})"
        );
        assert!(
            painted_text_contains(&output, measuring),
            "a pending folder must name the work in progress ({language:?})"
        );
        assert!(
            painted_text_contains(&output, not_measured),
            "an unavailable folder must not show a measured zero ({language:?})"
        );

        let mut harness = TreemapHarness::in_language(progressive_treemap_state(true), language);
        let (output, _) = harness.frame(Vec::new());
        assert!(
            painted_text_contains(&output, partial_total),
            "a finished walk with an unreadable descendant is a partial total ({language:?})"
        );
        assert!(
            !painted_text_contains(&output, subtotal),
            "a finished walk is not a subtotal ({language:?})"
        );
    }
}

fn zero_byte_folder_listing(count: usize) -> TreemapViewState {
    let entries = (0..count)
        .map(|index| DirectoryEntry {
            name: format!("entry-{index:03}"),
            path: PathBuf::from(format!("/Users/test/folder/entry-{index:03}")),
            bytes: 0,
            is_dir: true,
            state: MeasurementState::Complete,
        })
        .collect::<Vec<_>>();
    TreemapViewState {
        items: TreemapListing {
            entries: std::sync::Arc::new(entries),
            ..TreemapListing::default()
        },
        has_scanned: true,
        ..TreemapViewState::default()
    }
}

#[test]
fn zero_byte_folders_past_the_former_fallback_limit_open_from_the_production_view() {
    // None of these folders has a rectangle, so the compact list is the only way to open any of
    // them. Row 599 is one of the entries a 512-row truncation made unreachable.
    let mut harness = TreemapHarness::new(zero_byte_folder_listing(600));

    let (output, _) = harness.frame(Vec::new());
    let first_row = painted_text_position(&output, "entry-000/")
        .expect("the compact list paints its first folder");
    harness.scroll_list_to_end(first_row + egui::Vec2::new(4.0, 6.0));

    let (output, _) = harness.frame(Vec::new());
    let last_row = painted_text_position(&output, "entry-599/")
        .expect("the compact list must keep every folder, including the ones past 512 rows");
    let action = harness.click_at(last_row + egui::Vec2::new(4.0, 6.0));

    assert_eq!(
        action,
        TreemapAction::Navigate(PathBuf::from("/Users/test/folder/entry-599")),
        "a folder past the former 512-row limit must open when it is clicked"
    );
}

#[test]
fn folders_clustered_into_the_aggregate_open_from_the_production_view() {
    // The layout draws 399 rectangles and folds the rest into one "Other" tile, which is not
    // actionable. Every folded folder must still be reachable from the compact list.
    let entries = (0..450)
        .map(|index| DirectoryEntry {
            name: format!("item-{index:03}"),
            path: PathBuf::from(format!("/Users/test/folder/item-{index:03}")),
            bytes: (450 - index) as u64 * 1024 * 1024,
            is_dir: true,
            state: MeasurementState::Complete,
        })
        .collect::<Vec<_>>();
    let state = TreemapViewState {
        items: TreemapListing {
            entries: std::sync::Arc::new(entries),
            ..TreemapListing::default()
        },
        has_scanned: true,
        ..TreemapViewState::default()
    };
    let mut harness = TreemapHarness::new(state);

    let (output, _) = harness.frame(Vec::new());
    let first_undrawn_row =
        painted_text_position(&output, "item-399/").expect("the first aggregated folder is listed");
    harness.scroll_list_to_end(first_undrawn_row + egui::Vec2::new(4.0, 6.0));

    let (output, _) = harness.frame(Vec::new());
    let last_undrawn_row =
        painted_text_position(&output, "item-449/").expect("the last aggregated folder is listed");
    let action = harness.click_at(last_undrawn_row + egui::Vec2::new(4.0, 6.0));

    assert_eq!(
        action,
        TreemapAction::Navigate(PathBuf::from("/Users/test/folder/item-449")),
        "a folder behind the aggregate tile must open when it is clicked"
    );
}

#[test]
fn an_unmeasured_folder_labels_its_partial_subtotal_on_the_tile_and_on_hover() {
    let entries = vec![
        DirectoryEntry {
            name: "Partial".into(),
            path: PathBuf::from("/Users/test/Partial"),
            bytes: 500 * 1024 * 1024,
            is_dir: true,
            state: MeasurementState::Partial,
        },
        DirectoryEntry {
            name: "Full".into(),
            path: PathBuf::from("/Users/test/Full"),
            bytes: 500 * 1024 * 1024,
            is_dir: true,
            state: MeasurementState::Complete,
        },
    ];
    let state = TreemapViewState {
        items: TreemapListing {
            entries: std::sync::Arc::new(entries),
            issues: std::sync::Arc::new(vec!["Partial: permission denied".into()]),
            complete: true,
            walk_failed: false,
            path_index: Default::default(),
        },
        has_scanned: true,
        ..TreemapViewState::default()
    };
    let mut harness = TreemapHarness::new(state);

    let (output, _) = harness.frame(Vec::new());
    let tile = painted_text_position(&output, "Partial\n500.0 MB · Partial").expect(
        "the tile must label a positive subtotal as partial, in the short form it has room for",
    );
    assert!(
        painted_text_position(&output, "Partial\n500.0 MB · Partial total").is_none(),
        "the full wording belongs to the hover card, which is wide enough to carry it"
    );
    assert!(
        painted_text_position(&output, "Full\n500.0 MB").is_some(),
        "a measured folder keeps a plain size"
    );

    let (output, _) = harness.frame(vec![egui::Event::PointerMoved(
        tile + egui::Vec2::new(10.0, 10.0),
    )]);
    assert!(
        painted_text_position(&output, "500.0 MB · Partial total").is_some(),
        "the hover card must repeat the partial total for the same folder"
    );
}

#[test]
fn a_pinned_tile_keeps_its_actions_after_the_pointer_leaves_the_canvas() {
    let entries = vec![
        DirectoryEntry {
            name: "Installers.dmg".into(),
            path: PathBuf::from("/Users/test/folder/Installers.dmg"),
            bytes: 600 * 1024 * 1024,
            is_dir: false,
            state: MeasurementState::Complete,
        },
        DirectoryEntry {
            name: "Downloads".into(),
            path: PathBuf::from("/Users/test/folder/Downloads"),
            bytes: 400 * 1024 * 1024,
            is_dir: true,
            state: MeasurementState::Complete,
        },
    ];
    let state = TreemapViewState {
        items: TreemapListing {
            entries: std::sync::Arc::new(entries),
            ..TreemapListing::default()
        },
        has_scanned: true,
        ..TreemapViewState::default()
    };
    let mut harness = TreemapHarness::new(state);
    let trash_button = translate("Move to Trash", Language::English);

    let (output, _) = harness.frame(Vec::new());
    let tile = painted_text_position(&output, "Installers.dmg\n600.0 MB")
        .expect("the file tile paints its name and size");
    let on_tile = tile + egui::Vec2::new(10.0, 10.0);

    // A hover only previews the entry: an action offered there would vanish the moment the
    // pointer leaves the canvas on its way to the button.
    harness.frame(vec![egui::Event::PointerMoved(on_tile)]);
    let (output, action) = harness.frame(vec![egui::Event::PointerMoved(on_tile)]);
    assert_eq!(action, TreemapAction::None);
    assert!(
        painted_text_position(&output, "Installers.dmg").is_some(),
        "the card still previews the hovered entry and its details"
    );
    assert!(
        painted_text_position(&output, trash_button).is_none(),
        "hovering alone must never offer a destructive action"
    );

    // A click is the deliberate selection the card acts on, and selecting is not an operation.
    let action = harness.click_at(on_tile);
    assert_eq!(action, TreemapAction::None, "a click only selects");

    let (output, _) = harness.frame(vec![egui::Event::PointerMoved(egui::Pos2::new(8.0, 8.0))]);
    assert!(
        harness.state.hovered_item.is_none(),
        "the pointer left the canvas, so nothing is hovered"
    );
    let trash = painted_text_position(&output, trash_button).expect(
        "the pinned entry keeps its actions after the pointer leaves the canvas and its tile",
    );

    let action = harness.click_at(trash + egui::Vec2::new(4.0, 5.0));
    assert_eq!(
        action,
        TreemapAction::StageTrash(PathBuf::from("/Users/test/folder/Installers.dmg")),
        "the card stages exactly the entry the user pinned"
    );
}
