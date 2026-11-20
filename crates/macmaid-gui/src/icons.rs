use eframe::egui::{
    pos2, vec2, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    Clean,
    Uninstall,
    Purge,
    Developer,
    Memory,
    Treemap,
    Duplicates,
    LargeFiles,
    Downloads,
    Doctor,
    Browser,
    History,
    Settings,
    Shield,
    Refresh,
    Search,
}

pub fn icon(ui: &mut Ui, icon: Icon, color: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_icon(ui.painter(), rect, icon, color);
    response
}

/// Paint one catalogue glyph inside an already allocated square, so a view can reserve the same
/// footprint for a real bundle icon and for the glyph used as its fallback.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let size = rect.width().min(rect.height());
    let stroke = Stroke::new((size / 11.0).max(1.25), color);
    let center = rect.center();
    let s = size;

    match icon {
        Icon::Clean => {
            let star = star_points(center, s * 0.34, s * 0.12);
            painter.add(Shape::closed_line(star, stroke));
            painter.line_segment(
                [
                    pos2(rect.left() + s * 0.18, rect.bottom() - s * 0.18),
                    pos2(rect.left() + s * 0.38, rect.bottom() - s * 0.38),
                ],
                stroke,
            );
        }
        Icon::Uninstall => {
            let body = Rect::from_center_size(center, vec2(s * 0.48, s * 0.5));
            painter.rect_stroke(body, s * 0.08, stroke, eframe::egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    pos2(body.left(), body.top() - s * 0.08),
                    pos2(body.right(), body.top() - s * 0.08),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x, body.top() + s * 0.1),
                    pos2(center.x, body.bottom() - s * 0.1),
                ],
                stroke,
            );
        }
        Icon::Purge => {
            let case = Rect::from_center_size(center, vec2(s * 0.58, s * 0.42));
            painter.rect_stroke(case, s * 0.06, stroke, eframe::egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    pos2(center.x - s * 0.15, case.top() - s * 0.08),
                    pos2(center.x + s * 0.15, case.top() - s * 0.08),
                ],
                stroke,
            );
        }
        Icon::Developer => {
            painter.line_segment(
                [
                    pos2(rect.left() + s * 0.18, rect.top() + s * 0.32),
                    pos2(rect.left() + s * 0.4, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(rect.left() + s * 0.4, center.y),
                    pos2(rect.left() + s * 0.18, rect.bottom() - s * 0.32),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(rect.left() + s * 0.48, rect.bottom() - s * 0.3),
                    pos2(rect.right() - s * 0.16, rect.bottom() - s * 0.3),
                ],
                stroke,
            );
        }
        Icon::Memory => {
            let points = (0..7)
                .map(|index| {
                    let x = rect.left() + s * (0.12 + index as f32 * 0.125);
                    let y = center.y + if index % 2 == 0 { -s * 0.12 } else { s * 0.12 };
                    pos2(x, y)
                })
                .collect::<Vec<_>>();
            painter.add(Shape::line(points, stroke));
        }
        Icon::Treemap => {
            let outer = rect.shrink(s * 0.16);
            painter.rect_stroke(outer, s * 0.05, stroke, eframe::egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    pos2(outer.left() + outer.width() * 0.55, outer.top()),
                    pos2(outer.left() + outer.width() * 0.55, outer.bottom()),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(outer.left(), outer.top() + outer.height() * 0.45),
                    pos2(
                        outer.left() + outer.width() * 0.55,
                        outer.top() + outer.height() * 0.45,
                    ),
                ],
                stroke,
            );
        }
        Icon::Duplicates => {
            let back = Rect::from_min_size(
                pos2(rect.left() + s * 0.18, rect.top() + s * 0.18),
                Vec2::splat(s * 0.48),
            );
            let front = Rect::from_min_size(
                pos2(rect.left() + s * 0.34, rect.top() + s * 0.34),
                Vec2::splat(s * 0.48),
            );
            painter.rect_stroke(back, s * 0.06, stroke, eframe::egui::StrokeKind::Inside);
            painter.rect_stroke(front, s * 0.06, stroke, eframe::egui::StrokeKind::Inside);
        }
        Icon::LargeFiles => {
            let page = Rect::from_center_size(center, vec2(s * 0.44, s * 0.58));
            painter.rect_stroke(page, s * 0.05, stroke, eframe::egui::StrokeKind::Inside);
            for offset in [0.0, 0.12, 0.24] {
                painter.line_segment(
                    [
                        pos2(page.left() + s * 0.1, page.top() + s * 0.22 + offset),
                        pos2(page.right() - s * 0.1, page.top() + s * 0.22 + offset),
                    ],
                    stroke,
                );
            }
        }
        Icon::Downloads => {
            painter.line_segment(
                [
                    pos2(center.x, rect.top() + s * 0.14),
                    pos2(center.x, rect.top() + s * 0.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x - s * 0.16, rect.top() + s * 0.42),
                    pos2(center.x, rect.top() + s * 0.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x + s * 0.16, rect.top() + s * 0.42),
                    pos2(center.x, rect.top() + s * 0.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(rect.left() + s * 0.2, rect.bottom() - s * 0.18),
                    pos2(rect.right() - s * 0.2, rect.bottom() - s * 0.18),
                ],
                stroke,
            );
        }
        Icon::Doctor => {
            let radius = s * 0.28;
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    pos2(center.x - radius * 0.55, center.y),
                    pos2(center.x + radius * 0.55, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x, center.y - radius * 0.55),
                    pos2(center.x, center.y + radius * 0.55),
                ],
                stroke,
            );
        }
        Icon::Browser => {
            painter.circle_stroke(center, s * 0.3, stroke);
            painter.line_segment(
                [
                    pos2(center.x, center.y - s * 0.3),
                    pos2(center.x, center.y + s * 0.3),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x - s * 0.3, center.y),
                    pos2(center.x + s * 0.3, center.y),
                ],
                stroke,
            );
        }
        Icon::History => {
            painter.circle_stroke(center, s * 0.3, stroke);
            painter.line_segment([center, pos2(center.x, center.y - s * 0.18)], stroke);
            painter.line_segment(
                [center, pos2(center.x + s * 0.15, center.y + s * 0.06)],
                stroke,
            );
        }
        Icon::Settings => {
            painter.circle_stroke(center, s * 0.16, stroke);
            painter.circle_stroke(center, s * 0.3, stroke);
            for index in 0..8 {
                let angle = index as f32 * std::f32::consts::TAU / 8.0;
                let inner = center + vec2(angle.cos(), angle.sin()) * s * 0.31;
                let outer = center + vec2(angle.cos(), angle.sin()) * s * 0.38;
                painter.line_segment([inner, outer], stroke);
            }
        }
        Icon::Shield => {
            let points = vec![
                pos2(center.x, rect.top() + s * 0.12),
                pos2(rect.right() - s * 0.2, rect.top() + s * 0.26),
                pos2(rect.right() - s * 0.24, rect.top() + s * 0.58),
                pos2(center.x, rect.bottom() - s * 0.12),
                pos2(rect.left() + s * 0.24, rect.top() + s * 0.58),
                pos2(rect.left() + s * 0.2, rect.top() + s * 0.26),
            ];
            painter.add(Shape::closed_line(points, stroke));
        }
        Icon::Refresh => {
            painter.circle_stroke(center, s * 0.3, stroke);
            painter.line_segment(
                [
                    pos2(center.x + s * 0.24, center.y - s * 0.22),
                    pos2(center.x + s * 0.32, center.y - s * 0.05),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x + s * 0.32, center.y - s * 0.05),
                    pos2(center.x + s * 0.14, center.y - s * 0.02),
                ],
                stroke,
            );
        }
        Icon::Search => {
            let circle_center = center + vec2(-s * 0.08, -s * 0.08);
            painter.circle_stroke(circle_center, s * 0.2, stroke);
            painter.line_segment(
                [
                    circle_center + vec2(s * 0.15, s * 0.15),
                    pos2(rect.right() - s * 0.2, rect.bottom() - s * 0.2),
                ],
                stroke,
            );
        }
    }
}

fn star_points(center: Pos2, outer: f32, inner: f32) -> Vec<Pos2> {
    (0..10)
        .map(|index| {
            let radius = if index % 2 == 0 { outer } else { inner };
            let angle = -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::PI / 5.0;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect()
}
