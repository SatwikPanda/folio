use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::Location;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Element, ElementId, Font, FontFeatures, FontStyle, FontWeight, GlobalElementId,
    Hsla, InspectorElementId, IntoElement, LayoutId, LineLayout, Pixels, Style, TextRun, Window,
    point, px, relative, size,
};

use crate::ui::squircle::Spring1D;
use crate::ui::theme::ui_font_family;

const MORPH_DURATION_SECS: f32 = 0.32;
const MORPH_MAX_BLUR_PX: f32 = 4.8;
const WIDTH_SPRING_STIFFNESS: f32 = 340.0;
const WIDTH_SPRING_DAMPING: f32 = 28.0;

struct MorphState {
    prev_text: String,
    curr_text: String,
    changed_at: Instant,
    width_spring: Spring1D,
    last_tick: Instant,
}

thread_local! {
    static MORPH_STATES: RefCell<HashMap<&'static str, MorphState>> = RefCell::new(HashMap::new());
}

/// Computes `(blur_px, alpha, dy_px)` for the outgoing text across normalized time `t ∈ [0, 1]`.
/// Old text blurs out and fades away cleanly during the first half of the transition.
pub fn morph_out_params(t: f32) -> (f32, f32, f32) {
    let u = (t / 0.50).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - u).powi(2);
    (MORPH_MAX_BLUR_PX * e, 1.0 - e, -2.0 * e)
}

/// Computes `(blur_px, alpha, dy_px)` for the incoming text across normalized time `t ∈ [0, 1]`.
/// New text starts subtly blurred and resolves crisply into view as the width spring finishes.
pub fn morph_in_params(t: f32) -> (f32, f32, f32) {
    let u = ((t - 0.22) / 0.78).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - u).powi(3);
    (MORPH_MAX_BLUR_PX * (1.0 - e), e, 2.0 * (1.0 - e))
}

/// GPU-rendered text element with exact glyph tracking and blur-morphing transitions when its
/// text changes. Non-fill instances smoothly spring their layout width so buttons make space
/// simultaneously as the old word blurs out and the new word unblurs into view.
pub struct MorphingText {
    key: &'static str,
    text: String,
    font_size_px: f32,
    tracking_ratio: f32,
    weight: FontWeight,
    text_color: Hsla,
    centered: bool,
    fill_width: bool,
    line_height_px: Option<f32>,
}

impl MorphingText {
    pub fn new(key: &'static str, text: impl Into<String>) -> Self {
        Self {
            key,
            text: text.into(),
            font_size_px: 14.0,
            tracking_ratio: 0.0,
            weight: FontWeight::MEDIUM,
            text_color: Hsla::default(),
            centered: false,
            fill_width: false,
            line_height_px: None,
        }
    }

    pub fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = size_px;
        self
    }

    pub fn tracking(mut self, ratio: f32) -> Self {
        self.tracking_ratio = ratio;
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.text_color = color;
        self
    }

    pub fn centered(mut self, centered: bool) -> Self {
        self.centered = centered;
        self
    }

    pub fn fill_width(mut self, fill_width: bool) -> Self {
        self.fill_width = fill_width;
        self
    }

    pub fn line_height(mut self, height_px: f32) -> Self {
        self.line_height_px = Some(height_px);
        self
    }
}

impl IntoElement for MorphingText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

pub struct MorphLayoutState {
    curr_layout: Arc<LineLayout>,
    curr_w: f32,
    curr_h: f32,
    prev_layout: Option<Arc<LineLayout>>,
    prev_w: f32,
    prev_h: f32,
    progress: f32,
    animating: bool,
}

fn measure_tracked_line(
    window: &mut Window,
    text: &str,
    font_size_px: f32,
    tracking_ratio: f32,
    weight: FontWeight,
    color: Hsla,
) -> (Arc<LineLayout>, f32, f32) {
    let font_size = px(font_size_px);
    let tracking = font_size_px * tracking_ratio;
    let run = TextRun {
        len: text.len(),
        font: Font {
            family: ui_font_family().into(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight,
            style: FontStyle::Normal,
        },
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let layout = window
        .text_system()
        .layout_line(text, font_size, &[run], None);
    let glyph_count: usize = layout.runs.iter().map(|r| r.glyphs.len()).sum();
    let tracked_w = (f32::from(layout.width)
        + (glyph_count.saturating_sub(1) as f32) * tracking)
        .max(0.0);
    let line_h = f32::from(layout.ascent + layout.descent).max(font_size_px);
    (layout, tracked_w, line_h)
}

fn paint_glyph_line_blurred(
    window: &mut Window,
    layout: &LineLayout,
    start_x: f32,
    baseline_y: f32,
    font_size_px: f32,
    tracking_ratio: f32,
    base_color: Hsla,
    blur_px: f32,
    alpha: f32,
) {
    if alpha <= 0.01 {
        return;
    }
    let font_size = px(font_size_px);
    let tracking = font_size_px * tracking_ratio;

    if blur_px < 0.15 {
        let c = base_color.opacity(alpha.clamp(0.0, 1.0));
        let mut glyph_idx = 0usize;
        for r in &layout.runs {
            for g in &r.glyphs {
                let gx = start_x + f32::from(g.position.x) + (glyph_idx as f32) * tracking;
                let gy = baseline_y + f32::from(g.position.y);
                let _ = window.paint_glyph(point(px(gx), px(gy)), r.font_id, g.id, font_size, c);
                glyph_idx += 1;
            }
        }
        return;
    }

    // 9-tap two-ring Gaussian approximation rendered directly on the GPU via paint_glyph:
    // center (0.20) + 4 inner cardinal taps @ 0.50*r (0.12 each) + 4 outer diagonal taps @ r (0.08 each)
    let r_in = blur_px * 0.50;
    let r_out = blur_px * std::f32::consts::FRAC_1_SQRT_2;
    let taps: [(f32, f32, f32); 9] = [
        (0.0, 0.0, 0.20),
        (r_in, 0.0, 0.12),
        (-r_in, 0.0, 0.12),
        (0.0, r_in, 0.12),
        (0.0, -r_in, 0.12),
        (r_out, r_out, 0.08),
        (-r_out, r_out, 0.08),
        (r_out, -r_out, 0.08),
        (-r_out, -r_out, 0.08),
    ];

    for (ox, oy, w) in taps {
        let c = base_color.opacity((alpha * w).clamp(0.0, 1.0));
        let mut glyph_idx = 0usize;
        for r in &layout.runs {
            for g in &r.glyphs {
                let gx = start_x + f32::from(g.position.x) + (glyph_idx as f32) * tracking + ox;
                let gy = baseline_y + f32::from(g.position.y) + oy;
                let _ = window.paint_glyph(point(px(gx), px(gy)), r.font_id, g.id, font_size, c);
                glyph_idx += 1;
            }
        }
    }
}

impl Element for MorphingText {
    type RequestLayoutState = MorphLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let now = Instant::now();
        let (curr_layout, curr_w, curr_h) = measure_tracked_line(
            window,
            &self.text,
            self.font_size_px,
            self.tracking_ratio,
            self.weight,
            self.text_color,
        );

        let (prev_text_opt, progress, spring_w, width_moving) = MORPH_STATES.with(|cell| {
            let mut map = cell.borrow_mut();
            let entry = map.entry(self.key).or_insert_with(|| MorphState {
                prev_text: String::new(),
                curr_text: self.text.clone(),
                changed_at: now - Duration::from_secs(1),
                width_spring: Spring1D::new(curr_w),
                last_tick: now,
            });

            if entry.curr_text != self.text {
                entry.prev_text = std::mem::replace(&mut entry.curr_text, self.text.clone());
                entry.changed_at = now;
            }

            let dt = now
                .duration_since(entry.last_tick)
                .as_secs_f32()
                .clamp(1.0 / 240.0, 0.033);
            entry.last_tick = now;

            let elapsed = now.duration_since(entry.changed_at).as_secs_f32();
            let t = (elapsed / MORPH_DURATION_SECS).clamp(0.0, 1.0);

            let sw = entry.width_spring.step(
                curr_w,
                dt,
                WIDTH_SPRING_STIFFNESS,
                WIDTH_SPRING_DAMPING,
            );
            let w_moving = (curr_w - entry.width_spring.pos).abs() > 0.25
                || entry.width_spring.vel.abs() > 0.5;
            if !w_moving {
                entry.width_spring.pos = curr_w;
                entry.width_spring.vel = 0.0;
            }

            let prev_opt = if t < 1.0 && !entry.prev_text.is_empty() {
                Some(entry.prev_text.clone())
            } else {
                None
            };

            (prev_opt, t, sw.max(0.0), w_moving)
        });

        let (prev_layout, prev_w, prev_h) = match prev_text_opt {
            Some(ref pt) => {
                let (l, w, h) = measure_tracked_line(
                    window,
                    pt,
                    self.font_size_px,
                    self.tracking_ratio,
                    self.weight,
                    self.text_color,
                );
                (Some(l), w, h)
            }
            None => (None, 0.0, 0.0),
        };

        let animating = progress < 1.0 || width_moving;
        let height_px = self.line_height_px.unwrap_or(curr_h).ceil();
        let style = if self.fill_width {
            Style {
                size: size(relative(1.0).into(), px(height_px).into()),
                ..Default::default()
            }
        } else {
            Style {
                size: size(px(spring_w.ceil()).into(), px(height_px).into()),
                ..Default::default()
            }
        };

        let layout_id = window.request_layout(style, [], cx);
        (
            layout_id,
            MorphLayoutState {
                curr_layout,
                curr_w,
                curr_h,
                prev_layout,
                prev_w,
                prev_h,
                progress,
                animating,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        if state.animating {
            window.request_animation_frame();
        }

        let left = f32::from(bounds.left());
        let top = f32::from(bounds.top());
        let bw = f32::from(bounds.size.width);
        let bh = f32::from(bounds.size.height);

        let (out_blur, out_alpha, out_dy) = morph_out_params(state.progress);
        let (in_blur, in_alpha, in_dy) = if state.prev_layout.is_some() {
            morph_in_params(state.progress)
        } else if state.progress < 1.0 {
            morph_in_params(state.progress)
        } else {
            (0.0, 1.0, 0.0)
        };

        // Paint outgoing text blurring out
        if let Some(ref prev_l) = state.prev_layout
            && out_alpha > 0.01
        {
            let px_x = if self.centered {
                left + (bw - state.prev_w) * 0.5
            } else {
                left
            };
            let py_base = top + (bh - state.prev_h) * 0.5 + f32::from(prev_l.ascent) + out_dy;
            paint_glyph_line_blurred(
                window,
                prev_l,
                px_x,
                py_base,
                self.font_size_px,
                self.tracking_ratio,
                self.text_color,
                out_blur,
                out_alpha,
            );
        }

        // Paint incoming text unblurring into focus
        if in_alpha > 0.01 {
            let cx_x = if self.centered {
                left + (bw - state.curr_w) * 0.5
            } else {
                left
            };
            let cy_base =
                top + (bh - state.curr_h) * 0.5 + f32::from(state.curr_layout.ascent) + in_dy;
            paint_glyph_line_blurred(
                window,
                &state.curr_layout,
                cx_x,
                cy_base,
                self.font_size_px,
                self.tracking_ratio,
                self.text_color,
                in_blur,
                in_alpha,
            );
        }
    }
}

/// GPU-rendered single-line text element with externally driven optical blur, opacity, and
/// vertical offset. Reuses `paint_glyph_line_blurred` (9-tap two-ring Gaussian) so parent
/// `.with_animation` closures can choreograph blur-to-unblur reveals with zero idle frames.
pub struct BlurRevealText {
    text: String,
    font_size_px: f32,
    tracking_ratio: f32,
    weight: FontWeight,
    text_color: Hsla,
    line_height_px: Option<f32>,
    blur_px: f32,
    alpha: f32,
    dy_px: f32,
}

impl BlurRevealText {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            font_size_px: 13.0,
            tracking_ratio: 0.0,
            weight: FontWeight::NORMAL,
            text_color: Hsla::default(),
            line_height_px: None,
            blur_px: 0.0,
            alpha: 1.0,
            dy_px: 0.0,
        }
    }

    pub fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = size_px;
        self
    }

    pub fn tracking(mut self, ratio: f32) -> Self {
        self.tracking_ratio = ratio;
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.text_color = color;
        self
    }

    pub fn line_height(mut self, height_px: f32) -> Self {
        self.line_height_px = Some(height_px);
        self
    }

    pub fn blur(mut self, blur_px: f32) -> Self {
        self.blur_px = blur_px.max(0.0);
        self
    }

    pub fn alpha(mut self, alpha: f32) -> Self {
        self.alpha = alpha.clamp(0.0, 1.0);
        self
    }

    pub fn dy(mut self, dy_px: f32) -> Self {
        self.dy_px = dy_px;
        self
    }
}

impl IntoElement for BlurRevealText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

pub struct BlurRevealLayoutState {
    layout: Arc<LineLayout>,
    line_h: f32,
}

impl Element for BlurRevealText {
    type RequestLayoutState = BlurRevealLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let (layout, tracked_w, line_h) = measure_tracked_line(
            window,
            &self.text,
            self.font_size_px,
            self.tracking_ratio,
            self.weight,
            self.text_color,
        );
        let style = Style {
            size: size(
                px(tracked_w.ceil()).into(),
                px(self.line_height_px.unwrap_or(line_h)).into(),
            ),
            ..Default::default()
        };
        let layout_id = window.request_layout(style, [], cx);
        (layout_id, BlurRevealLayoutState { layout, line_h })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let bh = f32::from(bounds.size.height);
        let baseline_y = f32::from(bounds.top())
            + (bh - state.line_h) * 0.5
            + f32::from(state.layout.ascent)
            + self.dy_px;
        paint_glyph_line_blurred(
            window,
            &state.layout,
            f32::from(bounds.left()),
            baseline_y,
            self.font_size_px,
            self.tracking_ratio,
            self.text_color,
            self.blur_px,
            self.alpha,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morph_out_blurs_and_fades_completely_by_midpoint() {
        let (b0, a0, dy0) = morph_out_params(0.0);
        assert!(b0 < 0.01 && (a0 - 1.0).abs() < 0.01 && dy0.abs() < 0.01);

        let (bm, am, _) = morph_out_params(0.25);
        assert!(bm > 1.0 && am > 0.0 && am < 1.0);

        let (b1, a1, dy1) = morph_out_params(0.50);
        assert!((b1 - MORPH_MAX_BLUR_PX).abs() < 0.01);
        assert!(a1.abs() < 0.01);
        assert!(dy1 < -1.9);
    }

    #[test]
    fn morph_in_starts_hidden_blurred_and_resolves_crisp() {
        let (b0, a0, dy0) = morph_in_params(0.0);
        assert!((b0 - MORPH_MAX_BLUR_PX).abs() < 0.01);
        assert!(a0.abs() < 0.01);
        assert!(dy0 > 1.9);

        let (bm, am, _) = morph_in_params(0.55);
        assert!(bm > 0.1 && bm < MORPH_MAX_BLUR_PX);
        assert!(am > 0.1 && am < 1.0);

        let (b1, a1, dy1) = morph_in_params(1.0);
        assert!(b1.abs() < 0.01 && (a1 - 1.0).abs() < 0.01 && dy1.abs() < 0.01);
    }

    #[test]
    fn width_spring_converges_cleanly() {
        let mut s = Spring1D::new(82.0);
        for _ in 0..120 {
            s.step(138.0, 1.0 / 60.0, WIDTH_SPRING_STIFFNESS, WIDTH_SPRING_DAMPING);
        }
        assert!((s.pos - 138.0).abs() < 0.25, "pos={}", s.pos);
    }
}
