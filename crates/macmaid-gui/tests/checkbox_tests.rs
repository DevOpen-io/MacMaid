//! The shared checkbox must report a change when it flips, because every caller persists the new
//! value only on `Response::changed()`. A checkbox that toggles its local copy for one frame and
//! never reports the change looks unclickable.

use eframe::egui::{self, Pos2, Rect, Vec2};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::widgets::checkbox;

struct Harness {
    context: egui::Context,
    theme: ThemeMode,
}

impl Harness {
    fn new() -> Self {
        let context = egui::Context::default();
        let theme = ThemeMode::Dark;
        theme.apply(&context);
        Self { context, theme }
    }

    fn frame(&mut self, checked: &mut bool, events: Vec<egui::Event>) -> (Rect, bool, bool) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0))),
            events,
            ..Default::default()
        };
        let mut result = (Rect::NOTHING, false, false);
        let _ = self.context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    let response = checkbox(ui, &self.theme, checked);
                    result = (response.rect, *checked, response.changed());
                });
            });
        });
        result
    }

    fn click(&mut self, checked: &mut bool, position: Pos2) -> (bool, bool) {
        self.frame(
            checked,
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
        let (_, value, changed) = self.frame(
            checked,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        (value, changed)
    }
}

#[test]
fn a_checkbox_click_flips_the_value_and_reports_a_change() {
    let mut harness = Harness::new();
    let mut checked = false;
    let (rect, value, changed) = harness.frame(&mut checked, Vec::new());
    assert!(!value && !changed);
    assert!(rect.width() > 0.0 && rect.height() > 0.0);

    let (value, changed) = harness.click(&mut checked, rect.center());
    assert!(value, "the click must flip the flag");
    assert!(
        changed,
        "the click must report a change, or callers discard the new value"
    );

    let (value, changed) = harness.click(&mut checked, rect.center());
    assert!(!value);
    assert!(changed);
}

#[test]
fn a_click_outside_the_box_does_not_change_it() {
    let mut harness = Harness::new();
    let mut checked = false;
    let _ = harness.frame(&mut checked, Vec::new());
    let (value, changed) = harness.click(&mut checked, Pos2::new(230.0, 110.0));
    assert!(!value);
    assert!(!changed);
}
