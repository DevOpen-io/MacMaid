//! Headless regressions for the live scan progress strip.
//!
//! Every test renders the production view functions inside the same central panel the app uses and
//! inspects the painted `epaint` shapes. No window, GPU, worker thread or filesystem scan is
//! involved: the progress state comes from the same registry the app fills from worker messages.

use eframe::egui::{self, epaint, Color32, Pos2, Rect, Vec2};
use macmaid_core::duplicates::DuplicatePhase;
use macmaid_core::i18n::{translate, Language};
use macmaid_gui::scan_progress::{
    duplicate_processed, duplicate_stage, ScanProgress, ScanProgressRegistry, ScanScope,
};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::app_uninstaller::{render_app_uninstaller_view, AppUninstallerViewState};
use macmaid_gui::views::browser::{render_browser_privacy_view, BrowserPrivacyViewState};
use macmaid_gui::views::developer::{render_developer_storage_view, DeveloperStorageViewState};
use macmaid_gui::views::downloads::{render_smart_downloads_view, SmartDownloadsViewState};
use macmaid_gui::views::duplicates::{render_duplicates_view, DuplicateFinderViewState};
use macmaid_gui::views::large_files::{render_large_files_view, LargeFilesViewState};
use macmaid_gui::views::project_purge::{render_project_purge_view, ProjectPurgeViewState};
use macmaid_gui::views::sidebar::NavTab;
use macmaid_gui::views::smart_clean::{render_smart_clean_view, SmartCleanViewState};
use macmaid_gui::views::treemap::{render_treemap_view, TreemapViewState};

const CENTRAL_MARGIN_X: f32 = 18.0;
const CENTRAL_MARGIN_Y: f32 = 16.0;
const WINDOW: Vec2 = Vec2::new(960.0, 640.0);

type ViewRenderer =
    fn(&mut egui::Ui, &ThemeMode, Language, Option<&macmaid_gui::scan_progress::ActiveScan>);

fn screen_rect() -> Rect {
    Rect::from_min_size(Pos2::ZERO, WINDOW)
}

fn content_rect() -> Rect {
    Rect::from_min_max(
        Pos2::new(CENTRAL_MARGIN_X, CENTRAL_MARGIN_Y),
        Pos2::new(WINDOW.x - CENTRAL_MARGIN_X, WINDOW.y - CENTRAL_MARGIN_Y),
    )
}

/// Renders one view in the app's central panel at a fixed window size. `time` drives the
/// indicator animation deterministically.
fn capture(theme: ThemeMode, time: f64, mut render: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    let context = egui::Context::default();
    theme.apply(&context);
    let input = egui::RawInput {
        screen_rect: Some(screen_rect()),
        time: Some(time),
        ..Default::default()
    };
    context.run(input, |ctx| {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme.bg())
                    .inner_margin(egui::Margin::symmetric(
                        CENTRAL_MARGIN_X as i8,
                        CENTRAL_MARGIN_Y as i8,
                    )),
            )
            .show(ctx, |ui| render(ui));
    })
}

fn flatten<'a>(shape: &'a epaint::Shape, out: &mut Vec<&'a epaint::Shape>) {
    match shape {
        epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                flatten(shape, out);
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

/// Bounded rectangles painted with `fill`.
fn filled_rects(output: &egui::FullOutput, fill: Color32) -> Vec<Rect> {
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        let mut shapes = Vec::new();
        flatten(&clipped.shape, &mut shapes);
        for shape in shapes {
            if let epaint::Shape::Rect(rect) = shape {
                if rect.fill == fill {
                    rects.push(rect.rect);
                }
            }
        }
    }
    rects
}

/// The widest accent rectangle is the animated segment of the indeterminate bar.
fn accent_segment(output: &egui::FullOutput, theme: ThemeMode) -> Option<Rect> {
    filled_rects(output, theme.accent())
        .into_iter()
        .filter(|rect| rect.height() <= 4.0 && rect.width() >= 20.0)
        .max_by(|left, right| left.width().total_cmp(&right.width()))
}

fn scan_cases() -> [(&'static str, ScanScope, ViewRenderer); 9] {
    [
        (
            "Smart Clean",
            ScanScope::SmartClean,
            |ui, theme, language, progress| {
                let mut state = SmartCleanViewState {
                    is_scanning: true,
                    ..SmartCleanViewState::default()
                };
                state.is_scanning = true;
                let _ = render_smart_clean_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "App Uninstaller",
            ScanScope::AppUninstaller,
            |ui, theme, language, progress| {
                let mut state = AppUninstallerViewState {
                    is_loading: true,
                    ..AppUninstallerViewState::default()
                };
                let _ = render_app_uninstaller_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Project Purge",
            ScanScope::ProjectPurge,
            |ui, theme, language, progress| {
                let mut state = ProjectPurgeViewState {
                    is_scanning: true,
                    ..ProjectPurgeViewState::default()
                };
                let _ = render_project_purge_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Developer Storage",
            ScanScope::DeveloperStorage,
            |ui, theme, language, progress| {
                let mut state = DeveloperStorageViewState {
                    is_scanning: true,
                    ..DeveloperStorageViewState::default()
                };
                let _ = render_developer_storage_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Treemap",
            ScanScope::Treemap,
            |ui, theme, language, progress| {
                let mut state = TreemapViewState {
                    is_scanning: true,
                    ..TreemapViewState::default()
                };
                let _ = render_treemap_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Duplicates",
            ScanScope::Duplicates,
            |ui, theme, language, progress| {
                let mut state = DuplicateFinderViewState {
                    is_scanning: true,
                    ..DuplicateFinderViewState::default()
                };
                let _ = render_duplicates_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Large Files",
            ScanScope::LargeFiles,
            |ui, theme, language, progress| {
                let mut state = LargeFilesViewState {
                    is_scanning: true,
                    ..LargeFilesViewState::default()
                };
                let _ = render_large_files_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Downloads",
            ScanScope::Downloads,
            |ui, theme, language, progress| {
                let mut state = SmartDownloadsViewState {
                    is_scanning: true,
                    ..SmartDownloadsViewState::default()
                };
                let _ = render_smart_downloads_view(ui, theme, &mut state, progress, language);
            },
        ),
        (
            "Browser Privacy",
            ScanScope::BrowserPrivacy,
            |ui, theme, language, progress| {
                let mut state = BrowserPrivacyViewState {
                    is_scanning: true,
                    ..BrowserPrivacyViewState::default()
                };
                let _ = render_browser_privacy_view(ui, theme, &mut state, progress, language);
            },
        ),
    ]
}

/// A live scan with a long, deep path, as a walker reports it.
fn live_scan(scope: ScanScope) -> ScanProgressRegistry {
    let mut registry = ScanProgressRegistry::default();
    let scan = registry.begin(scope);
    let path = match scope {
        ScanScope::ProjectPurge => {
            "~/Project/large-workspace/app/node_modules/@scope/package/dist/bundle.min.js"
        }
        _ => "~/Library/Developer/Xcode/DerivedData/Build/Intermediates.noindex/archive",
    };
    scan.report(ScanProgress::new(
        "Measuring project artifacts",
        Some(path),
        Some(1_284),
    ));
    assert!(registry.take(scope));
    registry
}

#[test]
fn every_scanning_tab_paints_a_bounded_progress_strip() {
    let content = content_rect();
    let mut problems = Vec::new();

    for (tab, scope, render) in scan_cases() {
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            for language in [Language::English, Language::Turkish] {
                let registry = live_scan(scope);
                let active = registry.active(scope);
                let output = capture(theme, 0.4, |ui| render(ui, &theme, language, active));
                let texts = painted_texts(&output);

                let stage = translate("Measuring project artifacts", language);
                if !texts.iter().any(|(text, _)| text == stage) {
                    problems.push(format!(
                        "{tab} ({theme:?}, {language:?}) did not paint the stage {stage:?}"
                    ));
                }

                let Some((path_text, path_rect)) = texts
                    .iter()
                    .find(|(text, _)| text.contains("bundle.min.js") || text.contains("archive"))
                else {
                    problems.push(format!(
                        "{tab} ({theme:?}, {language:?}) did not paint the scanned path"
                    ));
                    continue;
                };
                if path_text.is_empty() {
                    problems.push(format!("{tab} painted an empty path"));
                }
                if path_rect.left() < content.left() - 1.0
                    || path_rect.right() > content.right() + 1.0
                {
                    problems.push(format!(
                        "{tab} path leaves the content column: {:?}",
                        path_rect
                    ));
                }

                if let Some(unit) = [
                    translate("folders", language),
                    translate("entries", language),
                ]
                .into_iter()
                .find(|unit| texts.iter().any(|(text, _)| text.ends_with(unit)))
                {
                    let _ = unit;
                    if scope.processed_unit().is_empty() {
                        problems.push(format!(
                            "{tab} painted a processed count it does not report"
                        ));
                    }
                } else if !scope.processed_unit().is_empty() {
                    problems.push(format!(
                        "{tab} ({language:?}) did not paint its processed count"
                    ));
                }

                let Some(bar) = accent_segment(&output, theme) else {
                    problems.push(format!(
                        "{tab} ({theme:?}) did not paint the indeterminate bar"
                    ));
                    continue;
                };
                if bar.left() < content.left() - 1.0 || bar.right() > content.right() + 1.0 {
                    problems.push(format!("{tab} progress bar leaves the content: {bar:?}"));
                }
            }
        }
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_progress_strip_animates_without_a_percentage() {
    let theme = ThemeMode::Dark;
    let language = Language::English;
    let registry = live_scan(ScanScope::Duplicates);
    let active = registry.active(ScanScope::Duplicates);

    let early = capture(theme, 0.0, |ui| {
        let mut state = DuplicateFinderViewState {
            is_scanning: true,
            ..DuplicateFinderViewState::default()
        };
        let _ = render_duplicates_view(ui, &theme, &mut state, active, language);
    });
    let later = capture(theme, 0.35, |ui| {
        let mut state = DuplicateFinderViewState {
            is_scanning: true,
            ..DuplicateFinderViewState::default()
        };
        let _ = render_duplicates_view(ui, &theme, &mut state, active, language);
    });

    let early_bar = accent_segment(&early, theme).expect("first frame paints the bar");
    let later_bar = accent_segment(&later, theme).expect("second frame paints the bar");
    assert_ne!(
        early_bar.left(),
        later_bar.left(),
        "the indeterminate segment must move between frames"
    );
    let content = content_rect();
    for bar in [early_bar, later_bar] {
        assert!(
            bar.left() >= content.left() - 1.0 && bar.right() <= content.right() + 1.0,
            "the animated segment must stay inside the content column: {bar:?}"
        );
    }
    let texts = painted_texts(&early);
    assert!(
        !texts.iter().any(|(text, _)| text.trim_end().ends_with('%')),
        "the strip must not claim a percentage"
    );
}

#[test]
fn the_strip_disappears_when_its_scan_is_no_longer_running() {
    let theme = ThemeMode::Light;
    let language = Language::English;
    let registry = live_scan(ScanScope::LargeFiles);
    let active = registry.active(ScanScope::LargeFiles);

    let running = capture(theme, 0.2, |ui| {
        let mut state = LargeFilesViewState {
            is_scanning: true,
            ..LargeFilesViewState::default()
        };
        let _ = render_large_files_view(ui, &theme, &mut state, active, language);
    });
    assert!(accent_segment(&running, theme).is_some());

    let mut registry = registry;
    let generation = registry
        .active(ScanScope::LargeFiles)
        .expect("the scan is active")
        .generation;
    assert!(registry.finish(ScanScope::LargeFiles, generation));
    assert!(registry.active(ScanScope::LargeFiles).is_none());

    let idle = capture(theme, 0.2, |ui| {
        let mut state = LargeFilesViewState::default();
        let _ = render_large_files_view(ui, &theme, &mut state, None, language);
    });
    assert!(
        accent_segment(&idle, theme).is_none(),
        "an idle tab must not paint a progress bar"
    );
    assert!(
        !painted_texts(&idle)
            .iter()
            .any(|(text, _)| text == translate("Measuring project artifacts", language)),
        "an idle tab must not paint a previous scan's stage"
    );
}

#[test]
fn a_stale_or_foreign_update_cannot_repaint_another_tab() {
    let mut registry = ScanProgressRegistry::default();
    let stale = registry.begin(ScanScope::Treemap);
    let current = registry.begin(ScanScope::Treemap);
    let foreign = registry.begin(ScanScope::Duplicates);

    stale.report(ScanProgress::new(
        "Measuring project artifacts",
        Some("~/stale"),
        Some(1),
    ));
    foreign.report(ScanProgress::new(
        "Measuring project artifacts",
        Some("~/foreign"),
        Some(1),
    ));
    assert!(
        !registry.take(ScanScope::Treemap),
        "a superseded scan and another tab's scan both write to their own slots"
    );
    assert!(
        !registry.finish(ScanScope::Treemap, stale.generation()),
        "a stale result must not clear the newer strip"
    );
    assert_eq!(
        registry
            .active(ScanScope::Treemap)
            .map(|scan| scan.generation),
        Some(current.generation())
    );

    // The Treemap view only receives its own scope, so the Project Purge update above can never
    // appear on it.
    let theme = ThemeMode::Dark;
    let output = capture(theme, 0.1, |ui| {
        let mut state = TreemapViewState {
            is_scanning: true,
            ..TreemapViewState::default()
        };
        let _ = render_treemap_view(
            ui,
            &theme,
            &mut state,
            registry.active(ScanScope::Treemap),
            Language::English,
        );
    });
    assert!(
        !painted_texts(&output)
            .iter()
            .any(|(text, _)| text.contains("~/stale") || text.contains("~/foreign")),
        "a rejected update must never reach the strip"
    );
}

#[test]
fn a_worker_burst_leaves_only_the_latest_report_for_the_visible_tick() {
    let mut registry = ScanProgressRegistry::default();
    let scan = registry.begin(ScanScope::LargeFiles);
    let generation = scan.generation();
    let worker_scan = scan.clone();

    std::thread::spawn(move || {
        for processed in 0..250_000u64 {
            worker_scan.report(ScanProgress::new(
                ScanScope::LargeFiles.initial_stage(),
                Some("~/Library/Caches/burst.bin"),
                Some(processed),
            ));
        }
    })
    .join()
    .expect("the burst worker must finish");

    assert!(
        registry.take_visible(NavTab::LargeFiles),
        "the visible tick takes the newest report the worker published"
    );
    assert_eq!(
        registry
            .active(ScanScope::LargeFiles)
            .and_then(|active| active.progress.processed),
        Some(249_999),
        "the slot collapses the burst to the newest state instead of queueing it"
    );
    assert!(
        !registry.take_visible(NavTab::LargeFiles),
        "one visible tick drains the slot until the worker publishes again"
    );

    assert!(registry.finish(ScanScope::LargeFiles, generation));
    scan.report(ScanProgress::new(
        "Late report",
        Some("~/late.bin"),
        Some(1),
    ));
    assert!(
        !registry.take_visible(NavTab::LargeFiles),
        "a report from a finished scan must not resurrect the indicator"
    );
}

#[test]
fn the_duplicate_strip_names_the_file_being_hashed_without_the_walk_count() {
    let theme = ThemeMode::Dark;
    let path = "~/Library/Caches/vendor/site-assets/media/Holiday Promo Master.mov";
    let mut registry = ScanProgressRegistry::default();
    let scan = registry.begin(ScanScope::Duplicates);
    scan.report(ScanProgress::new(
        duplicate_stage(DuplicatePhase::Hashing),
        Some(path),
        duplicate_processed(DuplicatePhase::Hashing, 12),
    ));
    assert!(registry.take(ScanScope::Duplicates));

    for language in [Language::English, Language::Turkish] {
        let output = capture(theme, 0.3, |ui| {
            let mut state = DuplicateFinderViewState {
                is_scanning: true,
                ..DuplicateFinderViewState::default()
            };
            let _ = render_duplicates_view(
                ui,
                &theme,
                &mut state,
                registry.active(ScanScope::Duplicates),
                language,
            );
        });
        let texts = painted_texts(&output);
        let hashing_stage = translate("Hashing duplicate candidates...", language);
        assert!(
            texts.iter().any(|(text, _)| text == hashing_stage),
            "the hashing phase must replace the walk stage ({language:?}): {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(text, _)| text.ends_with("Holiday Promo Master.mov")),
            "the file being hashed must be named ({language:?}): {texts:?}"
        );
        let entries = translate("entries", language);
        assert!(
            !texts.iter().any(|(text, _)| text.ends_with(entries)),
            "hashing must not present the walk count as its own ({language:?}): {texts:?}"
        );
    }
}
