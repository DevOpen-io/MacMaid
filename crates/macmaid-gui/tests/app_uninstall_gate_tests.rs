//! The desktop App Uninstaller must not offer an automated uninstall while the core cannot prove
//! bundle ownership, and must say why in both languages.
//!
//! Rendering is headless and inspects the painted `epaint` shapes, so nothing here scans a home
//! directory, stages an operation or touches a real bundle.

use eframe::egui::{self, epaint, Rect, Vec2};
use macmaid_core::apps::{InstalledApplication, AUTOMATED_UNINSTALL_AVAILABLE};
use macmaid_core::i18n::{translate, Language};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::app_uninstaller::{
    render_app_uninstaller_view, AppUninstallerAction, AppUninstallerViewState,
};

const UNINSTALL_BUTTON: &str = "Uninstall Application";
const UNAVAILABLE_REASON: &str = "Automated uninstall is unavailable because MacMaid cannot prove which package manager owns this application. Remove it with the tool that installed it.";

fn selected_state() -> AppUninstallerViewState {
    let app = InstalledApplication {
        name: "Ownership Fixture".into(),
        path: "/Applications/Ownership Fixture.app".into(),
        bundle_id: "com.example.ownership-fixture".into(),
        version: "1.0".into(),
        bytes: 1024 * 1024,
        brew_cask: None,
        is_running: false,
    };
    AppUninstallerViewState {
        apps: vec![app],
        selected_app_index: Some(0),
        ..Default::default()
    }
}

/// One GUI thread whose context survives across frames, so a pointer press and release reach the
/// same widget the production view rendered.
struct Harness {
    context: egui::Context,
    theme: ThemeMode,
    language: Language,
}

impl Harness {
    fn new(language: Language) -> Self {
        let context = egui::Context::default();
        let theme = ThemeMode::Dark;
        theme.apply(&context);
        Self {
            context,
            theme,
            language,
        }
    }

    fn frame(
        &mut self,
        state: &mut AppUninstallerViewState,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, AppUninstallerAction) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1180.0, 790.0),
            )),
            events,
            ..Default::default()
        };
        let mut action = AppUninstallerAction::None;
        let output = self.context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                action = render_app_uninstaller_view(ui, &self.theme, state, None, self.language);
            });
        });
        (output, action)
    }

    fn click_at(
        &mut self,
        state: &mut AppUninstallerViewState,
        position: egui::Pos2,
    ) -> AppUninstallerAction {
        self.frame(
            state,
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
        );
        let (_, action) = self.frame(
            state,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        action
    }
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

/// Visible painted text with its screen-space rectangle.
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

#[test]
fn the_unavailable_uninstall_reason_is_painted_in_both_languages() {
    const {
        assert!(
            !AUTOMATED_UNINSTALL_AVAILABLE,
            "the core cannot prove bundle ownership, so the view must not offer automated uninstall"
        );
    }
    for language in [Language::English, Language::Turkish] {
        let mut harness = Harness::new(language);
        let mut state = selected_state();
        let (output, _) = harness.frame(&mut state, Vec::new());
        let texts = painted_texts(&output);

        let reason = translate(UNAVAILABLE_REASON, language);
        assert!(
            texts.iter().any(|(text, _)| text == reason),
            "the uninstaller must explain the disabled action in {language:?}: {reason}"
        );
        let button = translate(UNINSTALL_BUTTON, language);
        assert!(
            texts.iter().any(|(text, _)| text == button),
            "the uninstall button stays visible in {language:?}"
        );
    }
}

#[test]
fn clicking_the_uninstall_button_stages_no_operation() {
    let mut harness = Harness::new(Language::English);
    let mut state = selected_state();
    let (output, _) = harness.frame(&mut state, Vec::new());
    let (_, button_rect) = painted_texts(&output)
        .into_iter()
        .find(|(text, _)| text == UNINSTALL_BUTTON)
        .expect("the uninstall button must be painted for a selected application");

    let action = harness.click_at(&mut state, button_rect.center());
    assert!(
        matches!(action, AppUninstallerAction::None),
        "a disabled uninstall button must never stage an uninstall"
    );
}
