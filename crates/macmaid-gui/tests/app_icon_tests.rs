//! Presentation regressions for the real bundle icons in the App Uninstaller.
//!
//! The native read runs in the application-scan worker, so these tests drive the same seam the
//! worker feeds: `AppIconCache` pixels in, cached textures out. Rendering is headless and inspects
//! the painted `epaint` shapes, so nothing here scans a home directory, stages an operation or
//! touches a real bundle except the explicitly selected read-only probe at the bottom.

use eframe::egui::{self, epaint, Color32, Rect, Vec2};
use macmaid_core::apps::{AppOwnership, InstalledApplication};
use macmaid_core::i18n::Language;
use macmaid_gui::app_icons::{
    app_icon, read_bundle_icon, AppIconCache, BundleIconPixels, DETAIL_ICON_SIZE,
    ICON_TEXTURE_EDGE, LIST_ICON_SIZE,
};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::app_uninstaller::{render_app_uninstaller_view, AppUninstallerViewState};

fn application(name: &str, path: &str) -> InstalledApplication {
    InstalledApplication {
        name: name.to_string(),
        path: path.to_string(),
        bundle_id: format!("com.example.{}", name.to_lowercase()),
        version: "1.0".to_string(),
        bytes: 1024 * 1024,
        brew_cask: None,
        is_running: false,
        ownership: AppOwnership::Unmanaged,
    }
}

/// Distinct opaque colour per call, so two bundles never share pixels by accident.
fn solid_icon(red: u8, green: u8, blue: u8) -> BundleIconPixels {
    let edge = ICON_TEXTURE_EDGE as usize;
    let mut rgba = Vec::with_capacity(edge * edge * 4);
    for _ in 0..edge * edge {
        rgba.extend_from_slice(&[red, green, blue, 255]);
    }
    BundleIconPixels::from_rgba(edge as u32, edge as u32, rgba).expect("solid icon is RGBA")
}

fn state_with(apps: Vec<InstalledApplication>, selected: Option<usize>) -> AppUninstallerViewState {
    let mut state = AppUninstallerViewState {
        apps,
        selected_app_index: selected,
        ..Default::default()
    };
    state
        .icons
        .sync_inventory(state.apps.iter().map(|app| app.path.as_str()));
    state
}

/// One GUI thread: a single `egui::Context` whose texture manager owns every uploaded icon.
struct Harness {
    context: egui::Context,
    theme: ThemeMode,
}

impl Harness {
    fn new(theme: ThemeMode) -> Self {
        let context = egui::Context::default();
        theme.apply(&context);
        Self { context, theme }
    }

    /// Render the production view headlessly and collect the painted image rectangles.
    fn render(&self, state: &mut AppUninstallerViewState) -> Vec<(epaint::TextureId, Rect)> {
        let mut textures = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1180.0, 790.0),
            )),
            ..Default::default()
        };
        let output = self.context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ =
                    render_app_uninstaller_view(ui, &self.theme, state, None, Language::English);
            });
        });
        for clipped in &output.shapes {
            flatten(&clipped.shape, &mut textures);
        }
        textures
    }

    fn allocated_textures(&self) -> usize {
        self.context.tex_manager().read().num_allocated()
    }
}

fn flatten(shape: &epaint::Shape, out: &mut Vec<(epaint::TextureId, Rect)>) {
    match shape {
        epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                flatten(shape, out);
            }
        }
        epaint::Shape::Mesh(mesh) if mesh.texture_id != epaint::TextureId::default() => {
            out.push((mesh.texture_id, mesh.calc_bounds()));
        }
        _ => {}
    }
}

#[test]
fn readable_icons_paint_in_the_list_row_and_the_selected_header() {
    let apps = vec![
        application("Antigravity", "/Applications/Antigravity.app"),
        application("Firefox", "/Applications/Firefox.app"),
    ];
    let mut state = state_with(apps, Some(0));
    state.icons.store(
        "/Applications/Antigravity.app",
        Some(solid_icon(10, 20, 30)),
    );
    state
        .icons
        .store("/Applications/Firefox.app", Some(solid_icon(200, 90, 0)));
    state.selected_component_paths.clear();
    state.app_components.clear();

    let images = Harness::new(ThemeMode::Dark).render(&mut state);

    assert!(
        state.icons.is_ready("/Applications/Antigravity.app"),
        "the selected bundle icon must be uploaded for the detail header"
    );
    assert!(
        state.icons.is_ready("/Applications/Firefox.app"),
        "the unselected row icon must be uploaded for the list"
    );
    assert_eq!(
        images.len(),
        3,
        "expected a row icon for both applications plus the detail icon, found {}",
        images.len()
    );
    for ((texture, rect), expected_edge) in images.iter().zip([34.0, 34.0, DETAIL_ICON_SIZE]) {
        assert_ne!(*texture, epaint::TextureId::default());
        assert!(
            (rect.width() - expected_edge).abs() < 0.5
                && (rect.height() - expected_edge).abs() < 0.5,
            "expected a {expected_edge}-point square icon, got {rect:?}"
        );
    }
}

#[test]
fn unreadable_icon_keeps_the_fallback_glyph_and_the_application_visible() {
    let apps = vec![application("Antigravity", "/Applications/Antigravity.app")];
    let mut state = state_with(apps, Some(0));
    state.icons.store("/Applications/Antigravity.app", None);
    state.selected_component_paths.clear();
    state.app_components.clear();

    let images = Harness::new(ThemeMode::Dark).render(&mut state);

    assert!(!state.icons.is_ready("/Applications/Antigravity.app"));
    assert!(
        images.is_empty(),
        "a bundle without an icon must not paint a texture"
    );
    assert_eq!(
        state.apps.len(),
        1,
        "an unreadable icon must never remove the application"
    );
}

#[test]
fn distinct_bundle_paths_get_distinct_textures_and_repeat_render_reuses_them() {
    let apps = vec![
        application("Studio", "/Applications/Studio.app"),
        application("Studio", "/Volumes/Backup/Studio.app"),
    ];
    let mut state = state_with(apps, None);
    state
        .icons
        .store("/Applications/Studio.app", Some(solid_icon(1, 2, 3)));
    state
        .icons
        .store("/Volumes/Backup/Studio.app", Some(solid_icon(4, 5, 6)));

    let harness = Harness::new(ThemeMode::Light);
    let first = harness.render(&mut state);
    let allocated_after_first = harness.allocated_textures();
    let mut ids: Vec<epaint::TextureId> = first.iter().map(|(texture, _)| *texture).collect();
    ids.sort_by_key(|id| format!("{id:?}"));
    ids.dedup();
    assert_eq!(
        ids.len(),
        2,
        "two bundles with the same name in different folders must not share one texture"
    );

    let second = harness.render(&mut state);
    let allocated_after_second = harness.allocated_textures();
    assert_eq!(
        first.len(),
        second.len(),
        "a repeated render must paint the same number of icon images"
    );
    assert_eq!(
        allocated_after_first, allocated_after_second,
        "a repeated render must not upload a second texture per bundle"
    );
}

#[test]
fn refresh_prunes_vanished_bundles_and_keeps_the_remaining_texture() {
    let mut cache = AppIconCache::default();
    cache.sync_inventory(["/Applications/One.app", "/Applications/Two.app"]);
    assert!(cache.contains("/Applications/One.app"));
    cache.store("/Applications/One.app", Some(solid_icon(9, 9, 9)));
    cache.store("/Applications/Two.app", Some(solid_icon(7, 7, 7)));

    let context = egui::Context::default();
    let handle_one = cache
        .texture_id(&context, "/Applications/One.app")
        .expect("stored pixels upload on first use");
    let handle_two = cache
        .texture_id(&context, "/Applications/Two.app")
        .expect("stored pixels upload on first use");
    assert_ne!(handle_one, handle_two);

    // Two.app was uninstalled: the refresh drops it and keeps One.app's uploaded texture.
    cache.sync_inventory(["/Applications/One.app"]);
    assert!(cache.contains("/Applications/One.app"));
    assert!(!cache.contains("/Applications/Two.app"));
    assert!(cache.is_ready("/Applications/One.app"));
    assert_eq!(
        cache.texture_id(&context, "/Applications/One.app"),
        Some(handle_one),
        "the surviving bundle must keep its texture instead of re-reading it"
    );

    // A bundle that returns waits for fresh pixels instead of reusing stale ones.
    cache.sync_inventory(["/Applications/One.app", "/Applications/Three.app"]);
    assert!(!cache.is_ready("/Applications/Three.app"));
    cache.store("/Applications/Three.app", None);
    assert!(!cache.is_ready("/Applications/Three.app"));
    assert!(cache.contains("/Applications/Three.app"));
}

#[test]
fn app_icon_falls_back_to_the_shared_glyph_for_a_missing_bundle_entry() {
    let context = egui::Context::default();
    let mut cache = AppIconCache::default();
    let mut images = Vec::new();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(200.0, 100.0),
        )),
        ..Default::default()
    };
    let output = context.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            app_icon(
                ui,
                &mut cache,
                "/Applications/Absent.app",
                LIST_ICON_SIZE,
                Color32::WHITE,
            );
        });
    });
    for clipped in &output.shapes {
        flatten(&clipped.shape, &mut images);
    }
    assert!(
        images.is_empty(),
        "an unknown bundle must paint the catalogue glyph, not a texture"
    );
}

#[test]
fn stale_icon_batch_cannot_restore_a_pruned_bundle_or_replace_newer_artwork() {
    let one = application("One", "/Applications/One.app");
    let two = application("Two", "/Applications/Two.app");

    // First scan: two bundles, both waiting for their icons.
    let mut state = AppUninstallerViewState::default();
    let first_scan = 1;
    state.begin_app_scan(first_scan);
    assert!(
        state.is_loading,
        "starting a scan must show the loading state"
    );
    assert_eq!(
        state.apply_app_inventory(first_scan, Ok(vec![one.clone(), two.clone()])),
        None
    );
    assert!(!state.is_loading);

    // Refresh while the first icon batch is still decoding: Two.app disappeared in the meantime.
    let second_scan = 2;
    state.begin_app_scan(second_scan);
    assert!(state.is_loading);

    // A failure of the superseded scan must neither surface nor end the running scan.
    assert_eq!(
        state.apply_app_inventory(first_scan, Err("old application scan failed".into())),
        None,
        "an error of an older scan must be dropped"
    );
    assert!(
        state.is_loading,
        "a stale error must not end the newer scan"
    );

    assert_eq!(
        state.apply_app_inventory(second_scan, Ok(vec![one.clone()])),
        None
    );
    assert_eq!(state.apps.len(), 1);
    assert!(
        !state.icons.contains("/Applications/Two.app"),
        "the newer inventory must prune the vanished bundle"
    );

    // The older inventory must not come back and replace the newer rows.
    assert_eq!(
        state.apply_app_inventory(first_scan, Ok(vec![one.clone(), two.clone()])),
        None
    );
    assert_eq!(state.apps.len(), 1);

    // The older icon batch must not re-introduce the pruned bundle or upload anything.
    assert!(!state.apply_app_icons(
        first_scan,
        vec![
            (
                "/Applications/One.app".to_string(),
                Some(solid_icon(9, 9, 9))
            ),
            (
                "/Applications/Two.app".to_string(),
                Some(solid_icon(8, 8, 8))
            ),
        ]
    ));
    assert!(
        !state.icons.contains("/Applications/Two.app"),
        "a stale batch must not resurrect a pruned icon slot"
    );
    assert!(!state.icons.is_ready("/Applications/One.app"));

    // The current batch applies instead.
    assert!(state.apply_app_icons(
        second_scan,
        vec![(
            "/Applications/One.app".to_string(),
            Some(solid_icon(1, 2, 3))
        )]
    ));

    // Its artwork survives a late copy of the older batch.
    let context = egui::Context::default();
    let current = state
        .icons
        .texture_id(&context, "/Applications/One.app")
        .expect("current pixels upload on first use");
    assert!(!state.apply_app_icons(
        first_scan,
        vec![(
            "/Applications/One.app".to_string(),
            Some(solid_icon(9, 9, 9))
        )]
    ));
    assert_eq!(
        state.icons.texture_id(&context, "/Applications/One.app"),
        Some(current),
        "a stale batch must not replace the uploaded artwork"
    );
}

/// Read-only probe of one explicitly selected local bundle. It never scans `/Applications` and
/// never lists the home folder; it only proves that the native path produces real pixel bytes.
#[cfg(target_os = "macos")]
#[test]
fn native_probe_reads_one_explicit_system_bundle_icon() {
    const PROBE_BUNDLE: &str = "/System/Applications/Calculator.app";
    let pixels = std::thread::spawn(|| read_bundle_icon(PROBE_BUNDLE))
        .join()
        .expect("the icon worker thread must not panic");
    let pixels = pixels.unwrap_or_else(|| {
        panic!("{PROBE_BUNDLE} produced no icon pixels; the native read failed")
    });
    assert!(pixels.width > 0 && pixels.height > 0);
    assert!(
        pixels.width.max(pixels.height) <= ICON_TEXTURE_EDGE,
        "the worker must downscale to the cached texture edge"
    );
    assert_eq!(
        pixels.rgba.len(),
        pixels.width as usize * pixels.height as usize * 4
    );
    let opaque = (3..pixels.rgba.len())
        .step_by(4)
        .any(|alpha| pixels.rgba[alpha] > 0);
    assert!(opaque, "the decoded icon must carry visible pixels");
}

/// `NSWorkspace` answers a path without artwork with macOS's generic application icon, so a
/// missing bundle may legitimately still produce pixels. The native read promises only a bounded
/// payload, never a specific outcome: a generic icon is the documented native fallback, and the
/// shared catalogue glyph belongs to a read that fails outright.
#[cfg(target_os = "macos")]
#[test]
fn native_read_of_a_missing_path_is_bounded_or_fails() {
    let pixels = std::thread::spawn(|| read_bundle_icon("/Applications/MacMaid Not Installed.app"))
        .join()
        .expect("the icon worker thread must not panic");
    if let Some(pixels) = pixels {
        assert!(pixels.width > 0 && pixels.height > 0);
        assert!(
            pixels.width.max(pixels.height) <= ICON_TEXTURE_EDGE,
            "the generic fallback icon must be downscaled like any other icon"
        );
        assert_eq!(
            pixels.rgba.len(),
            pixels.width as usize * pixels.height as usize * 4
        );
    }
}

/// Two native reads of the same bundle on one worker thread must produce the same pixels and must
/// leave no AppKit graphics context installed. Each conversion runs in its own autorelease pool and
/// restores the thread-local context, so the second bundle is drawn into its own bitmap.
///
/// The read also cannot resize an image another caller owns, because `drawInRect:fromRect:` scales
/// into the destination rectangle instead of calling `setSize`. Comparing the size of repeated
/// `iconForFile` lookups would not detect a regression there: this SDK returns a distinct `NSImage`
/// instance per lookup (measured), so the observable invariant is the repeated-read one below.
#[cfg(target_os = "macos")]
#[test]
fn repeated_native_reads_on_one_thread_stay_identical_and_leave_no_context() {
    use objc2_app_kit::NSGraphicsContext;

    const PROBE_BUNDLE: &str = "/System/Applications/Calculator.app";

    let (context_free_before, first, second, context_free_after) = std::thread::spawn(|| {
        let context_free_before = NSGraphicsContext::currentContext().is_none();
        let first = read_bundle_icon(PROBE_BUNDLE);
        let second = read_bundle_icon(PROBE_BUNDLE);
        let context_free_after = NSGraphicsContext::currentContext().is_none();
        (context_free_before, first, second, context_free_after)
    })
    .join()
    .expect("the icon worker thread must not panic");

    assert!(
        context_free_before,
        "the probe thread must start without an AppKit graphics context"
    );
    assert!(
        context_free_after,
        "every native conversion must restore the thread-local AppKit graphics context"
    );
    let (first, second) = (
        first.expect("the first native read must return pixels"),
        second.expect("the second native read must return pixels"),
    );
    assert_eq!(
        first, second,
        "two conversions of the same bundle must not leak state into each other"
    );
}
