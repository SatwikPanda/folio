use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, BoxShadow, Corners, Div, Hsla, Path, PathBuilder, Pixels, Point, Window,
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};

use crate::models::AiProvider;
use crate::ui::theme::{
    AI_DOCK_SEND_IDLE_BG, BRAND_BLUE, ONBOARDING_ACCENT, ONBOARDING_ACCENT_HOVER, color,
    color_alpha,
};

const DEFAULT_SEGS_PER_CORNER: usize = 20;
// Lamé superellipse exponent n = 3.2 (CSS superellipse(~1.68) / iOS continuous squircle):
// exp = 2.0 / n = 0.625 -> visibly rounder than boxy n = 4 while staying distinctly squircle
// (midpoint ~0.805 * r vs circular 0.707 * r).
const SQUIRCLE_EXP: f32 = 2.0 / 3.2;

/// Critically/slightly under-damped 1D harmonic spring for tactile 60fps UI motion.
#[derive(Debug, Clone, Copy)]
pub struct Spring1D {
    pub pos: f32,
    pub vel: f32,
}

impl Spring1D {
    pub fn new(initial: f32) -> Self {
        Self {
            pos: initial,
            vel: 0.0,
        }
    }

    /// Advances the spring toward `target` using semi-implicit Euler sub-stepping for
    /// unconditional stability at any refresh rate.
    pub fn step(&mut self, target: f32, dt: f32, stiffness: f32, damping: f32) -> f32 {
        let clamped_dt = dt.clamp(1.0 / 240.0, 0.033);
        let sub_steps = 4usize;
        let h = clamped_dt / (sub_steps as f32);
        for _ in 0..sub_steps {
            let force = (target - self.pos) * stiffness;
            let drag = self.vel * damping;
            self.vel += (force - drag) * h;
            self.pos += self.vel * h;
        }
        if (target - self.pos).abs() < 0.001 && self.vel.abs() < 0.005 {
            self.pos = target;
            self.vel = 0.0;
        }
        self.pos
    }
}

thread_local! {
    static NAMED_SPRINGS: RefCell<HashMap<&'static str, (Spring1D, Instant)>> =
        RefCell::new(HashMap::new());
}

/// Steps a thread-local named 1D spring toward `target`, returning `(pos, is_moving)`.
/// Callers should invoke `window.request_animation_frame()` only while `is_moving` is `true`
/// so settled controls consume zero CPU/GPU idle frames.
pub fn step_named_spring(
    key: &'static str,
    target: f32,
    stiffness: f32,
    damping: f32,
) -> (f32, bool) {
    let now = Instant::now();
    NAMED_SPRINGS.with(|cell| {
        let mut map = cell.borrow_mut();
        let (spring, last_tick) = map
            .entry(key)
            .or_insert_with(|| (Spring1D::new(target), now));
        let dt = now
            .duration_since(*last_tick)
            .as_secs_f32()
            .clamp(1.0 / 240.0, 0.033);
        *last_tick = now;
        let pos = spring.step(target, dt, stiffness, damping);
        let moving = (target - spring.pos).abs() > 0.001 || spring.vel.abs() > 0.005;
        (pos, moving)
    })
}

/// Reusable borderless darker-shade segmented control with short vertical separators between
/// inactive options and a spring-animated GPU squircle active thumb.
#[allow(clippy::too_many_arguments)]
pub fn render_squircle_segmented_track(
    key: &'static str,
    active_idx: usize,
    cell_w: f32,
    track_h: f32,
    pad: f32,
    track_bg: u32,
    thumb_style: SquircleButtonStyle,
    option_cells: Vec<AnyElement>,
) -> Div {
    let count = option_cells.len();
    let clamped_active = active_idx.min(count.saturating_sub(1));
    let total_w = count as f32 * cell_w + pad * 2.0;
    let inner_h = (track_h - pad * 2.0).max(4.0);
    let sep_h = (inner_h - 14.0).clamp(10.0, 14.0);
    let sep_top = ((inner_h - sep_h) * 0.5).max(0.0);

    div()
        .relative()
        .flex_shrink_0()
        .w(px(total_w))
        .h(px(track_h))
        .rounded(px(12.0))
        .bg(color(track_bg))
        .p(px(pad))
        .flex()
        .flex_row()
        .items_center()
        .child(
            div()
                .absolute()
                .top(px(pad))
                .left(px(pad))
                .right(px(pad))
                .bottom(px(pad))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            if count == 0 {
                                return;
                            }
                            let (raw, moving) = step_named_spring(
                                key,
                                clamped_active as f32,
                                380.0,
                                26.0,
                            );
                            if moving {
                                window.request_animation_frame();
                            }
                            let pos = raw.clamp(0.0, count.saturating_sub(1) as f32);
                            let thumb_x = f32::from(bounds.left()) + pos * cell_w;
                            let thumb_y = f32::from(bounds.top());
                            let thumb_h = f32::from(bounds.size.height).max(4.0);
                            let thumb_bounds = Bounds::new(
                                point(px(thumb_x), px(thumb_y)),
                                size(px(cell_w), px(thumb_h)),
                            );
                            paint_squircle_button_styled(window, thumb_bounds, thumb_style);
                        },
                    )
                    .size_full(),
                ),
        )
        .children(option_cells.into_iter().enumerate().map(|(i, cell)| {
            let show_sep = i > 0 && i != clamped_active && (i - 1) != clamped_active;
            div()
                .relative()
                .w(px(cell_w))
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .when(show_sep, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(sep_top))
                            .w(px(1.0))
                            .h(px(sep_h))
                            .bg(color_alpha(0xffffff1a)),
                    )
                })
                .child(cell)
        }))
}

/// Reusable GPU squircle button visual configuration.
#[derive(Debug, Clone, Copy)]
pub struct SquircleButtonStyle {
    pub rx: f32,
    pub ry: f32,
    pub fill_color: Hsla,
    pub drop_shadow: bool,
    pub top_inner_shadow: bool,
    pub top_rim: bool,
}

impl SquircleButtonStyle {
    /// Primary onboarding / action button style (`Get started`, `Continue`, etc.).
    pub fn primary(hovered: bool) -> Self {
        Self {
            rx: 21.0,
            ry: 18.0,
            fill_color: color(if hovered {
                ONBOARDING_ACCENT_HOVER
            } else {
                ONBOARDING_ACCENT
            }),
            drop_shadow: true,
            top_inner_shadow: true,
            top_rim: true,
        }
    }

    /// Reusable active squircle thumb style for segmented controls (Page size, Engine, etc.).
    pub fn segment_active() -> Self {
        Self {
            rx: 13.0,
            ry: 13.0,
            fill_color: color(ONBOARDING_ACCENT),
            drop_shadow: true,
            top_inner_shadow: true,
            top_rim: true,
        }
    }

    /// Squircle AI Send/Stop button styled to match the primary `Get started` CTA.
    pub fn send_button(active: bool) -> Self {
        Self {
            rx: 13.0,
            ry: 13.0,
            fill_color: color(if active {
                BRAND_BLUE
            } else {
                AI_DOCK_SEND_IDLE_BG
            }),
            drop_shadow: true,
            top_inner_shadow: true,
            top_rim: true,
        }
    }
}

/// Shared active-tile background color and icon scale factor for AI provider logo squircles.
pub fn provider_active_tile_style(provider: AiProvider) -> (u32, f32) {
    match provider {
        AiProvider::Gemini => (0xffffff, 0.65),
        AiProvider::OpenAiCompatible => (0x10a37f, 0.59),
        AiProvider::Anthropic => (0xfaf5ef, 0.62),
        AiProvider::Ollama => (0x0268ca, 0.65),
    }
}

/// Computes a closed CSS `corner-shape: squircle` superellipse contour with independent
/// horizontal (`rx`) and vertical (`ry`) corner radii.
pub fn squircle_corner_points(
    bounds: Bounds<Pixels>,
    radius_x: f32,
    radius_y: f32,
    segs_per_corner: usize,
) -> Vec<Point<Pixels>> {
    let x = f32::from(bounds.left());
    let y = f32::from(bounds.top());
    let w = f32::from(bounds.size.width).max(0.0);
    let h = f32::from(bounds.size.height).max(0.0);
    let rx = radius_x.clamp(0.0, w * 0.45);
    let ry = radius_y.clamp(0.0, h * 0.5);
    let segs = segs_per_corner.max(2);

    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }

    let mut pts = Vec::with_capacity((segs + 1) * 4);
    let half_pi = std::f32::consts::FRAC_PI_2;

    // Top-right corner: theta 0 (right edge) -> pi/2 (top edge)
    for i in 0..=segs {
        let t = half_pi * (i as f32 / segs as f32);
        let dx = rx * t.cos().max(0.0).powf(SQUIRCLE_EXP);
        let dy = ry * t.sin().max(0.0).powf(SQUIRCLE_EXP);
        pts.push(point(px(x + w - rx + dx), px(y + ry - dy)));
    }

    // Top-left corner: theta pi/2 (top edge) -> 0 (left edge)
    for i in 0..=segs {
        let t = half_pi * (1.0 - i as f32 / segs as f32);
        let dx = rx * t.cos().max(0.0).powf(SQUIRCLE_EXP);
        let dy = ry * t.sin().max(0.0).powf(SQUIRCLE_EXP);
        pts.push(point(px(x + rx - dx), px(y + ry - dy)));
    }

    // Bottom-left corner: theta 0 (left edge) -> pi/2 (bottom edge)
    for i in 0..=segs {
        let t = half_pi * (i as f32 / segs as f32);
        let dx = rx * t.cos().max(0.0).powf(SQUIRCLE_EXP);
        let dy = ry * t.sin().max(0.0).powf(SQUIRCLE_EXP);
        pts.push(point(px(x + rx - dx), px(y + h - ry + dy)));
    }

    // Bottom-right corner: theta pi/2 (bottom edge) -> 0 (right edge)
    for i in 0..=segs {
        let t = half_pi * (1.0 - i as f32 / segs as f32);
        let dx = rx * t.cos().max(0.0).powf(SQUIRCLE_EXP);
        let dy = ry * t.sin().max(0.0).powf(SQUIRCLE_EXP);
        pts.push(point(px(x + w - rx + dx), px(y + h - ry + dy)));
    }

    pts
}

/// Builds a filled GPUI GPU vector path matching CSS `corner-shape: squircle` geometry.
pub fn build_squircle_fill(
    bounds: Bounds<Pixels>,
    radius_x: f32,
    radius_y: f32,
) -> Option<Path<Pixels>> {
    let pts = squircle_corner_points(bounds, radius_x, radius_y, DEFAULT_SEGS_PER_CORNER);
    if pts.len() < 3 {
        return None;
    }
    let mut builder = PathBuilder::fill();
    builder.add_polygon(&pts, true);
    builder.build().ok()
}

/// Builds a closed stroked GPUI GPU vector path around the inset squircle contour.
pub fn build_squircle_border(
    bounds: Bounds<Pixels>,
    radius_x: f32,
    radius_y: f32,
    stroke_width: f32,
) -> Option<Path<Pixels>> {
    let inset = (stroke_width * 0.5).max(0.5);
    let x = f32::from(bounds.left()) + inset;
    let y = f32::from(bounds.top()) + inset;
    let w = (f32::from(bounds.size.width) - inset * 2.0).max(0.0);
    let h = (f32::from(bounds.size.height) - inset * 2.0).max(0.0);
    if w <= 2.0 || h <= 2.0 {
        return None;
    }
    let inset_bounds = Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)));
    let pts = squircle_corner_points(
        inset_bounds,
        (radius_x - inset).max(0.0),
        (radius_y - inset).max(0.0),
        DEFAULT_SEGS_PER_CORNER,
    );
    if pts.len() < 3 {
        return None;
    }
    let mut builder = PathBuilder::stroke(px(stroke_width));
    builder.add_polygon(&pts, true);
    builder.build().ok()
}

/// Builds a stroked path along the upper half of an inset squircle contour for a crisp
/// top inner specular rim highlight.
pub fn build_squircle_top_rim(
    bounds: Bounds<Pixels>,
    radius_x: f32,
    radius_y: f32,
    stroke_width: f32,
) -> Option<Path<Pixels>> {
    let inset = (stroke_width * 0.5).max(0.5);
    let x = f32::from(bounds.left()) + inset;
    let y = f32::from(bounds.top()) + inset;
    let w = (f32::from(bounds.size.width) - inset * 2.0).max(0.0);
    let h = (f32::from(bounds.size.height) - inset * 2.0).max(0.0);
    if w <= 2.0 || h <= 2.0 {
        return None;
    }
    let rx = (radius_x - inset).clamp(0.0, w * 0.45);
    let ry = (radius_y - inset).clamp(0.0, h * 0.5);
    let segs = DEFAULT_SEGS_PER_CORNER;
    let half_pi = std::f32::consts::FRAC_PI_2;

    let mut pts = Vec::with_capacity((segs + 1) * 2 + 2);
    let start_y = (y + ry + h * 0.10).min(y + h * 0.65);
    pts.push(point(px(x), px(start_y)));
    for i in 0..=segs {
        let t = half_pi * (i as f32 / segs as f32);
        let dx = rx * t.cos().max(0.0).powf(SQUIRCLE_EXP);
        let dy = ry * t.sin().max(0.0).powf(SQUIRCLE_EXP);
        pts.push(point(px(x + rx - dx), px(y + ry - dy)));
    }
    for i in 0..=segs {
        let t = half_pi * (1.0 - i as f32 / segs as f32);
        let dx = rx * t.cos().max(0.0).powf(SQUIRCLE_EXP);
        let dy = ry * t.sin().max(0.0).powf(SQUIRCLE_EXP);
        pts.push(point(px(x + w - rx + dx), px(y + ry - dy)));
    }
    pts.push(point(px(x + w), px(start_y)));

    let mut builder = PathBuilder::stroke(px(stroke_width));
    builder.add_polygon(&pts, false);
    builder.build().ok()
}

/// Paints a reusable 100%-GPU squircle button configured by [`SquircleButtonStyle`].
pub fn paint_squircle_button_styled(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    style: SquircleButtonStyle,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w < 4.0 || h < 4.0 {
        return;
    }

    if style.drop_shadow {
        let shadow_r = style.ry.clamp(0.0, (w * 0.5).min(h * 0.5)) * 0.90;
        window.paint_shadows(
            bounds,
            Corners::all(px(shadow_r)),
            &[
                BoxShadow {
                    color: color_alpha(0x0000005c),
                    offset: point(px(0.0), px(4.0)),
                    blur_radius: px(12.0),
                    spread_radius: px(-2.0),
                },
                BoxShadow {
                    color: color_alpha(0x00000038),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(3.0),
                    spread_radius: px(0.0),
                },
            ],
        );
    }

    if let Some(fill_path) = build_squircle_fill(bounds, style.rx, style.ry) {
        window.paint_path(fill_path, style.fill_color);
    }

    if style.top_inner_shadow
        && let Some(inner_wash_path) = build_squircle_fill(bounds, style.rx, style.ry)
    {
        window.paint_path(
            inner_wash_path,
            linear_gradient(
                180.0,
                linear_color_stop(color_alpha(0xffffff36), 0.0),
                linear_color_stop(color_alpha(0xffffff00), 0.34),
            ),
        );
    }

    if style.top_rim
        && let Some(top_rim) = build_squircle_top_rim(bounds, style.rx, style.ry, 1.25)
    {
        window.paint_path(
            top_rim,
            linear_gradient(
                180.0,
                linear_color_stop(color_alpha(0xffffff7a), 0.0),
                linear_color_stop(color_alpha(0xffffff00), 0.90),
            ),
        );
    }
}

/// Computes a closed circular polygon centered in `bounds` with radius `min(w, h) * 0.5`.
pub fn circle_points(bounds: Bounds<Pixels>, segs: usize) -> Vec<Point<Pixels>> {
    let w = f32::from(bounds.size.width).max(0.0);
    let h = f32::from(bounds.size.height).max(0.0);
    let r = (w.min(h) * 0.5).max(0.0);
    let cx = f32::from(bounds.left()) + w * 0.5;
    let cy = f32::from(bounds.top()) + h * 0.5;
    let n = segs.max(12);
    if r <= 0.0 {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let theta = std::f32::consts::TAU * (i as f32 / n as f32);
        pts.push(point(px(cx + r * theta.cos()), px(cy + r * theta.sin())));
    }
    pts
}

/// Paints a 100%-GPU true circular glossy button styled by [`SquircleButtonStyle`]
/// (neutral black drop shadow, white top inner shadow wash, crisp upper-arc specular rim).
pub fn paint_circle_button_styled(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    style: SquircleButtonStyle,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let r = (w.min(h) * 0.5).max(0.0);
    if r < 2.0 {
        return;
    }
    let cx = f32::from(bounds.left()) + w * 0.5;
    let cy = f32::from(bounds.top()) + h * 0.5;
    let circle_bounds = Bounds::new(point(px(cx - r), px(cy - r)), size(px(r * 2.0), px(r * 2.0)));

    if style.drop_shadow {
        window.paint_shadows(
            circle_bounds,
            Corners::all(px(r)),
            &[
                BoxShadow {
                    color: color_alpha(0x0000005c),
                    offset: point(px(0.0), px(4.0)),
                    blur_radius: px(12.0),
                    spread_radius: px(-2.0),
                },
                BoxShadow {
                    color: color_alpha(0x00000038),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(3.0),
                    spread_radius: px(0.0),
                },
            ],
        );
    }

    let pts = circle_points(circle_bounds, 48);
    if pts.len() >= 3 {
        let mut fill_b = PathBuilder::fill();
        fill_b.add_polygon(&pts, true);
        if let Ok(path) = fill_b.build() {
            window.paint_path(path, style.fill_color);
        }

        if style.top_inner_shadow {
            let mut wash_b = PathBuilder::fill();
            wash_b.add_polygon(&pts, true);
            if let Ok(wash_path) = wash_b.build() {
                window.paint_path(
                    wash_path,
                    linear_gradient(
                        180.0,
                        linear_color_stop(color_alpha(0xffffff36), 0.0),
                        linear_color_stop(color_alpha(0xffffff00), 0.34),
                    ),
                );
            }
        }
    }

    if style.top_rim {
        let rim_w = 1.25_f32;
        let rim_r = (r - rim_w * 0.5).max(1.0);
        let arc_segs = 28usize;
        let half_arc = 75.0_f32.to_radians();
        let center_angle = -std::f32::consts::FRAC_PI_2;
        let mut arc_pts = Vec::with_capacity(arc_segs + 1);
        for i in 0..=arc_segs {
            let u = i as f32 / arc_segs as f32;
            let theta = center_angle - half_arc + u * (half_arc * 2.0);
            arc_pts.push(point(
                px(cx + rim_r * theta.cos()),
                px(cy + rim_r * theta.sin()),
            ));
        }
        let mut rim_b = PathBuilder::stroke(px(rim_w));
        rim_b.add_polygon(&arc_pts, false);
        if let Ok(rim_path) = rim_b.build() {
            window.paint_path(
                rim_path,
                linear_gradient(
                    180.0,
                    linear_color_stop(color_alpha(0xffffff7a), 0.0),
                    linear_color_stop(color_alpha(0xffffff00), 0.90),
                ),
            );
        }
    }
}

/// Paints a 100%-GPU squircle logo tile with optional stroked squircle border.
pub fn paint_squircle_tile(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: f32,
    fill_color: Hsla,
    border_color: Option<Hsla>,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w < 4.0 || h < 4.0 {
        return;
    }
    if let Some(fill_path) = build_squircle_fill(bounds, radius, radius) {
        window.paint_path(fill_path, fill_color);
    }
    if let Some(bc) = border_color
        && let Some(border_path) = build_squircle_border(bounds, radius, radius, 1.0)
    {
        window.paint_path(border_path, bc);
    }
}

/// Convenience wrapper matching the original signature.
#[allow(dead_code)]
pub fn paint_squircle_button(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius_x: f32,
    radius_y: f32,
    fill_color: Hsla,
) {
    paint_squircle_button_styled(
        window,
        bounds,
        SquircleButtonStyle {
            rx: radius_x,
            ry: radius_y,
            fill_color,
            drop_shadow: true,
            top_inner_shadow: true,
            top_rim: true,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn superellipse_n32_midpoint_is_rounder_than_n4_and_fuller_than_circle() {
        let rx = 21.0_f32;
        let ry = 18.0_f32;
        let b = Bounds::new(point(px(0.0), px(0.0)), size(px(120.0), px(36.0)));
        let pts = squircle_corner_points(b, rx, ry, 20);
        assert_eq!(pts.len(), 4 * 21);

        let mid = pts[10];
        let dx = f32::from(mid.x) - (120.0 - rx);
        let dy = ry - f32::from(mid.y);
        let factor = std::f32::consts::FRAC_1_SQRT_2.powf(SQUIRCLE_EXP);
        assert!((dx - rx * factor).abs() < 0.05, "dx={dx}, expected={}", rx * factor);
        assert!((dy - ry * factor).abs() < 0.05, "dy={dy}, expected={}", ry * factor);
        assert!(factor > 0.76 && factor < 0.83, "factor={factor}");

        for p in &pts {
            let px_v = f32::from(p.x);
            let py_v = f32::from(p.y);
            assert!(px_v >= -0.01 && px_v <= 120.01, "x out of bounds: {px_v}");
            assert!(py_v >= -0.01 && py_v <= 36.01, "y out of bounds: {py_v}");
        }
    }

    #[test]
    fn squircle_path_builders_succeed_for_valid_bounds() {
        let b = Bounds::new(point(px(10.0), px(10.0)), size(px(120.0), px(36.0)));
        assert!(build_squircle_fill(b, 21.0, 18.0).is_some());
        assert!(build_squircle_top_rim(b, 21.0, 18.0, 1.25).is_some());
        assert!(build_squircle_border(b, 18.0, 18.0, 1.0).is_some());
    }

    #[test]
    fn spring_1d_converges_smoothly_to_target() {
        let mut s = Spring1D::new(0.0);
        for _ in 0..120 {
            s.step(3.0, 1.0 / 60.0, 360.0, 26.0);
        }
        assert!((s.pos - 3.0).abs() < 0.01, "spring did not settle: {}", s.pos);
        assert!(s.vel.abs() < 0.01, "spring velocity not settled: {}", s.vel);
    }

    #[test]
    fn named_spring_initializes_and_converges() {
        let key = "test_named_spring_seg";
        let (p0, moving0) = step_named_spring(key, 1.0, 380.0, 26.0);
        assert!((p0 - 1.0).abs() < 0.001);
        assert!(!moving0);

        let (p1, moving1) = step_named_spring(key, 2.0, 380.0, 26.0);
        assert!(moving1);
        assert!(p1 > 1.0 && p1 <= 2.2);
    }

    #[test]
    fn circle_points_stay_centered_at_expected_radius() {
        let b = Bounds::new(point(px(10.0), px(20.0)), size(px(34.0), px(34.0)));
        let pts = circle_points(b, 48);
        assert_eq!(pts.len(), 48);
        let cx = 27.0_f32;
        let cy = 37.0_f32;
        for p in pts {
            let dx = f32::from(p.x) - cx;
            let dy = f32::from(p.y) - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            assert!((dist - 17.0).abs() < 0.05, "dist={dist}");
        }
    }
}
