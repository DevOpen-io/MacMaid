//! Painted surface effects: module gradients, the window backdrop, glow and gradient fills.
//!
//! egui has no gradient brush, so every gradient here is a small vertex-coloured mesh. Every
//! effect is static (no animation of its own) so the interface stays calm; motion comes only from
//! the widgets that already animate, such as the scan gauge.

use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use eframe::egui::{self, epaint, Color32, Painter, Pos2, Rect};

/// Linear interpolation between two colours, channel by channel.
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// The two colours of a module's gradient, from start (top/left) to end (bottom/right).
///
/// The same pair tints the sidebar badge, the page header, primary buttons and the backdrop, so
/// each module keeps one recognisable colour identity.
pub fn module_gradient(tab: NavTab, theme: &ThemeMode) -> (Color32, Color32) {
    let (start, end) = match tab {
        NavTab::SmartClean => ((46, 139, 255), (138, 92, 255)),
        NavTab::AppUninstaller => ((180, 77, 255), (255, 79, 216)),
        NavTab::ProjectPurge => ((255, 159, 28), (255, 77, 109)),
        NavTab::DeveloperStorage => ((91, 91, 255), (0, 194, 255)),
        NavTab::StorageTreemap => ((0, 209, 178), (46, 139, 255)),
        NavTab::DuplicateFinder => ((255, 61, 127), (255, 138, 61)),
        NavTab::LargeFiles => ((255, 176, 32), (255, 94, 58)),
        NavTab::SmartDownloads => ((31, 162, 255), (18, 216, 250)),
        NavTab::MemoryManagement => ((43, 214, 123), (0, 184, 217)),
        NavTab::HealthDoctor => ((255, 77, 77), (255, 154, 60)),
        NavTab::BrowserPrivacy => ((20, 201, 201), (123, 97, 255)),
        NavTab::History => ((108, 99, 255), (182, 109, 255)),
        NavTab::Settings => ((122, 139, 168), (88, 104, 140)),
    };
    let rgb = |(r, g, b): (u8, u8, u8)| Color32::from_rgb(r, g, b);
    match theme {
        ThemeMode::Dark => (rgb(start), rgb(end)),
        // Light appearance keeps the hue but darkens it slightly so white text stays readable.
        ThemeMode::Light => (
            lerp_color(rgb(start), Color32::BLACK, 0.12),
            lerp_color(rgb(end), Color32::BLACK, 0.12),
        ),
    }
}

/// Paint the window backdrop: a deep vertical gradient with two soft glows in the module colours.
pub fn paint_backdrop(painter: &Painter, rect: Rect, theme: &ThemeMode, tab: NavTab) {
    let (top, bottom) = match theme {
        ThemeMode::Dark => (Color32::from_rgb(16, 14, 36), Color32::from_rgb(9, 9, 22)),
        ThemeMode::Light => (
            Color32::from_rgb(244, 242, 255),
            Color32::from_rgb(232, 240, 253),
        ),
    };
    let mut mesh = epaint::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));

    let (start, end) = module_gradient(tab, theme);
    let strength = match theme {
        ThemeMode::Dark => 0.30,
        ThemeMode::Light => 0.16,
    };
    let span = rect.width().max(rect.height());
    radial_glow(
        painter,
        egui::pos2(
            rect.right() - rect.width() * 0.18,
            rect.top() + rect.height() * 0.05,
        ),
        span * 0.42,
        start,
        strength,
    );
    radial_glow(
        painter,
        egui::pos2(rect.left() + rect.width() * 0.35, rect.bottom()),
        span * 0.38,
        end,
        strength * 0.8,
    );
}

/// A soft radial glow: a disc whose colour fades from `strength` alpha at the centre to zero at
/// `radius`, drawn as one mesh so it costs a single draw call.
pub fn radial_glow(painter: &Painter, center: Pos2, radius: f32, color: Color32, strength: f32) {
    if radius <= 0.0 || strength <= 0.0 {
        return;
    }
    const RINGS: usize = 10;
    const SEGMENTS: usize = 48;
    let mut mesh = epaint::Mesh::default();
    let tint = |t: f32| {
        // Ease-out falloff reads as light rather than as a flat circle.
        let alpha = strength * (1.0 - t).powf(2.2);
        color.gamma_multiply(alpha)
    };
    mesh.colored_vertex(center, tint(0.0));
    for ring in 1..=RINGS {
        let t = ring as f32 / RINGS as f32;
        for segment in 0..SEGMENTS {
            let angle = segment as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(
                center + egui::vec2(angle.cos(), angle.sin()) * radius * t,
                tint(t),
            );
        }
    }
    for segment in 0..SEGMENTS {
        let a = 1 + segment as u32;
        let b = 1 + ((segment + 1) % SEGMENTS) as u32;
        mesh.add_triangle(0, a, b);
    }
    for ring in 1..RINGS {
        let inner = 1 + ((ring - 1) * SEGMENTS) as u32;
        let outer = 1 + (ring * SEGMENTS) as u32;
        for segment in 0..SEGMENTS as u32 {
            let next = (segment + 1) % SEGMENTS as u32;
            mesh.add_triangle(inner + segment, outer + segment, outer + next);
            mesh.add_triangle(inner + segment, outer + next, inner + next);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Outline of a rounded rectangle, clockwise from the top-left corner.
fn rounded_rect_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let radius = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    const STEPS: usize = 6;
    let corners = [
        (
            rect.left_top() + egui::vec2(radius, radius),
            std::f32::consts::PI,
        ),
        (
            rect.right_top() + egui::vec2(-radius, radius),
            std::f32::consts::PI * 1.5,
        ),
        (rect.right_bottom() + egui::vec2(-radius, -radius), 0.0),
        (
            rect.left_bottom() + egui::vec2(radius, -radius),
            std::f32::consts::FRAC_PI_2,
        ),
    ];
    let mut points = Vec::with_capacity(4 * (STEPS + 1));
    for (center, start) in corners {
        for step in 0..=STEPS {
            let angle = start + step as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
            points.push(center + egui::vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    points
}

/// A rounded rectangle filled with a left-to-right gradient.
pub fn gradient_rounded_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    left: Color32,
    right: Color32,
) {
    painter.add(gradient_rounded_rect_shape(rect, radius, left, right));
}

/// The shape [`gradient_rounded_rect`] paints, for callers that reserve a slot below a widget.
pub fn gradient_rounded_rect_shape(
    rect: Rect,
    radius: f32,
    left: Color32,
    right: Color32,
) -> egui::Shape {
    let color_at = |x: f32| {
        let t = if rect.width() > 0.0 {
            (x - rect.left()) / rect.width()
        } else {
            0.0
        };
        lerp_color(left, right, t)
    };
    let mut mesh = epaint::Mesh::default();
    mesh.colored_vertex(rect.center(), color_at(rect.center().x));
    let points = rounded_rect_points(rect, radius);
    for point in &points {
        mesh.colored_vertex(*point, color_at(point.x));
    }
    let count = points.len() as u32;
    for index in 0..count {
        mesh.add_triangle(0, 1 + index, 1 + (index + 1) % count);
    }
    egui::Shape::mesh(mesh)
}

/// A soft glow around a rounded rectangle, made of a few widening translucent layers.
pub fn rect_glow(painter: &Painter, rect: Rect, radius: f32, color: Color32, strength: f32) {
    const LAYERS: usize = 6;
    for layer in (1..=LAYERS).rev() {
        let t = layer as f32 / LAYERS as f32;
        let grow = 2.0 + t * 10.0;
        painter.rect_filled(
            rect.expand(grow),
            egui::CornerRadius::same((radius + grow).round().clamp(0.0, 255.0) as u8),
            color.gamma_multiply(strength * (1.0 - t) * 0.5),
        );
    }
}

/// Where and how wide [`gradient_arc`] strokes.
#[derive(Clone, Copy, Debug)]
pub struct ArcGeometry {
    pub center: Pos2,
    pub radius: f32,
    pub from_angle: f32,
    pub sweep: f32,
    pub width: f32,
}

/// An arc stroked with a gradient from `start` to `end`, used by the scan gauge.
pub fn gradient_arc(painter: &Painter, arc: ArcGeometry, start: Color32, end: Color32) {
    let ArcGeometry {
        center,
        radius,
        from_angle,
        sweep,
        width,
    } = arc;
    let steps = ((sweep.abs() / std::f32::consts::TAU) * 96.0)
        .ceil()
        .max(2.0) as usize;
    let point = |t: f32| {
        let angle = from_angle + sweep * t;
        center + egui::vec2(angle.cos(), angle.sin()) * radius
    };
    for step in 0..steps {
        let t0 = step as f32 / steps as f32;
        let t1 = (step + 1) as f32 / steps as f32;
        painter.line_segment(
            [point(t0), point(t1)],
            egui::Stroke::new(width, lerp_color(start, end, (t0 + t1) / 2.0)),
        );
    }
    // Round caps keep the segmented stroke from looking cut off.
    painter.circle_filled(point(0.0), width / 2.0, start);
    painter.circle_filled(point(1.0), width / 2.0, end);
}
