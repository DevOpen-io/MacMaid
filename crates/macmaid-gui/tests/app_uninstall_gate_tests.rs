//! The desktop App Uninstaller may offer removal only when the core proved ownership, and must
//! explain every refusal in both languages.
//!
//! Rendering is headless and inspects the painted `epaint` shapes, so nothing here scans a home
//! directory, stages an operation or touches a real bundle.

use eframe::egui::{self, epaint, Rect, Vec2};
use macmaid_core::apps::{AppOwnership, InstalledApplication};
use macmaid_core::i18n::{translate, Language};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::app_uninstaller::{
    render_app_uninstaller_view, AppUninstallerAction, AppUninstallerViewState,
};

const UNINSTALL_BUTTON: &str = "Uninstall Application";
const HOMEBREW_BUTTON: &str = "Uninstall with Homebrew";
const UNVERIFIED_REASON: &str =
    "MacMaid could not verify how this application was installed, so removal is unavailable.";
const PKG_REASON: &str = "macOS has no supported uninstall for a pkg receipt, so MacMaid will not remove it behind the package manager's back.";
const TRASH_NOTE: &str = "The bundle and selected leftovers move to Trash and remain recoverable.";

fn state_with(ownership: AppOwnership, is_running: bool) -> AppUninstallerViewState {
    let app = InstalledApplication {
        name: "Ownership Fixture".into(),
        path: "/Applications/Ownership Fixture.app".into(),
        bundle_id: "com.example.ownership-fixture".into(),
        version: "1.0".into(),
        bytes: 1024 * 1024,
        brew_cask: match &ownership {
            AppOwnership::Homebrew { token } => Some(token.clone()),
            _ => None,
        },
        is_running,
        ownership,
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

    fn click_label(
        &mut self,
        state: &mut AppUninstallerViewState,
        label: &str,
        language: Language,
    ) -> AppUninstallerAction {
        let (output, _) = self.frame(state, Vec::new());
        let localized = translate(label, language);
        let (_, rect) = painted_texts(&output)
            .into_iter()
            .find(|(text, _)| text == localized)
            .unwrap_or_else(|| panic!("{localized} must be painted for a selected application"));
        let position = rect.center();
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

fn painted_contains(output: &egui::FullOutput, needle: &str) -> bool {
    painted_texts(output)
        .iter()
        .any(|(text, _)| text.contains(needle))
}

#[test]
fn unmanaged_application_offers_a_reviewed_trash_uninstall() {
    let mut harness = Harness::new(Language::English);
    let mut state = state_with(AppOwnership::Unmanaged, false);
    let (output, _) = harness.frame(&mut state, Vec::new());

    assert!(
        painted_contains(&output, translate(TRASH_NOTE, Language::English)),
        "an unmanaged bundle must state that removal is recoverable"
    );
    assert!(
        painted_contains(&output, UNINSTALL_BUTTON),
        "an unmanaged bundle must offer the uninstall action"
    );

    let action = harness.click_label(&mut state, UNINSTALL_BUTTON, Language::English);
    assert!(
        matches!(action, AppUninstallerAction::StageUninstall { .. }),
        "clicking the offered action must stage a reviewed uninstall"
    );
}

#[test]
fn homebrew_owned_application_offers_the_manager_route() {
    let mut harness = Harness::new(Language::English);
    let mut state = state_with(
        AppOwnership::Homebrew {
            token: "ownership-fixture".into(),
        },
        false,
    );
    let (output, _) = harness.frame(&mut state, Vec::new());

    assert!(
        painted_contains(&output, HOMEBREW_BUTTON),
        "a Homebrew-owned bundle must name the manager route"
    );
    assert!(
        painted_contains(&output, "brew uninstall --cask ownership-fixture"),
        "the manager route must quote the exact cask command"
    );

    let action = harness.click_label(&mut state, HOMEBREW_BUTTON, Language::English);
    assert!(
        matches!(action, AppUninstallerAction::StageUninstall { .. }),
        "a proven Homebrew bundle must stage a reviewed manager uninstall"
    );
}

#[test]
fn package_owned_application_refuses_in_both_languages() {
    for language in [Language::English, Language::Turkish] {
        let mut harness = Harness::new(language);
        let mut state = state_with(
            AppOwnership::Package {
                id: "com.vendor.ownership-fixture".into(),
            },
            false,
        );
        let (output, _) = harness.frame(&mut state, Vec::new());

        assert!(
            painted_contains(&output, translate(PKG_REASON, language)),
            "a package-owned bundle must explain the refusal in {language:?}"
        );
        assert!(
            painted_contains(&output, "com.vendor.ownership-fixture"),
            "the refusal must name the owning package in {language:?}"
        );
        let action = harness.click_label(&mut state, UNINSTALL_BUTTON, language);
        assert!(
            matches!(action, AppUninstallerAction::None),
            "a package-owned bundle must never stage a removal in {language:?}"
        );
    }
}

#[test]
fn unverified_ownership_refuses_in_both_languages() {
    for language in [Language::English, Language::Turkish] {
        let mut harness = Harness::new(language);
        let mut state = state_with(AppOwnership::Unknown, false);
        let (output, _) = harness.frame(&mut state, Vec::new());
        assert!(
            painted_contains(&output, translate(UNVERIFIED_REASON, language)),
            "unverified ownership must explain the refusal in {language:?}"
        );
        let action = harness.click_label(&mut state, UNINSTALL_BUTTON, language);
        assert!(matches!(action, AppUninstallerAction::None));
    }
}

#[test]
fn running_application_never_offers_uninstall() {
    let mut harness = Harness::new(Language::English);
    let mut state = state_with(AppOwnership::Unmanaged, true);
    let (output, _) = harness.frame(&mut state, Vec::new());
    assert!(painted_contains(&output, UNINSTALL_BUTTON));
    let action = harness.click_label(&mut state, UNINSTALL_BUTTON, Language::English);
    assert!(
        matches!(action, AppUninstallerAction::None),
        "a running bundle must never stage a removal"
    );
}
