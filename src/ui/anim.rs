use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, Div, ElementId, Styled, ease_out_quint, prelude::*, px,
};

pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t.clamp(0.0, 1.0)
}

/// Smooth cosine pulse wave mapped from `[min_opacity, max_opacity]` for `t` in `[0.0, 1.0]`.
pub fn pulse_wave_opacity(t: f32, min_opacity: f32, max_opacity: f32) -> f32 {
    let wave = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
    lerp(min_opacity, max_opacity, wave)
}

/// Normalized underdamped spring curve pinned strictly to `0.0` at `u <= 0` and `1.0` at `u >= 1`,
/// with natural spring overshoot in `(0, 1)`. Safe to evaluate inside GPUI `.with_animation` closures.
pub fn underdamped_spring(u: f32, decay: f32, omega: f32) -> f32 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let raw = 1.0 - (-decay * u).exp() * (omega * u).cos();
    let end = 1.0 - (-decay).exp() * omega.cos();
    if end.abs() > 1e-4 { raw / end } else { raw }
}

pub const LENIS_LERP: f32 = 0.1;
pub const SCROLL_SETTLE_EPSILON: f32 = 0.25;

/// Advances a Lenis-style frame-rate-independent exponentially damped scroll step.
/// Returns `(next_pos, velocity_px_per_sec, settled)`.
pub fn lenis_damp_step(current: f32, target: f32, dt_secs: f32) -> (f32, f32, bool) {
    let dt = dt_secs.clamp(1.0 / 240.0, 0.05);
    let diff = target - current;
    if diff.abs() <= SCROLL_SETTLE_EPSILON {
        return (target, 0.0, true);
    }
    let alpha = 1.0 - (1.0 - LENIS_LERP).powf(dt * 60.0);
    let next = current + diff * alpha;
    if (target - next).abs() <= SCROLL_SETTLE_EPSILON {
        (target, (target - current) / dt, true)
    } else {
        (next, (next - current) / dt, false)
    }
}

/// Accumulates a scroll wheel delta onto `active_target` (or `current_pos` if idle),
/// clamped to `[0.0, max_scroll]`.
pub fn accumulate_smooth_scroll_target(
    current_pos: f32,
    active_target: Option<f32>,
    delta_px: f32,
    max_scroll: f32,
) -> f32 {
    (active_target.unwrap_or(current_pos) + delta_px).clamp(0.0, max_scroll.max(0.0))
}

#[inline(never)]
pub fn fade_in(id: impl Into<ElementId>, duration_ms: u64, el: Div) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        |this, t| this.opacity(t),
    )
    .into_any_element()
}

#[inline(never)]
pub fn slide_up_fade(
    id: impl Into<ElementId>,
    duration_ms: u64,
    offset_px: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| this.opacity(t).mt(px(lerp(offset_px, 0.0, t))),
    )
    .into_any_element()
}

#[inline(never)]
pub fn slide_down_fade(
    id: impl Into<ElementId>,
    duration_ms: u64,
    offset_px: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| this.opacity(t).mt(px(lerp(-offset_px, 0.0, t))),
    )
    .into_any_element()
}

#[inline(never)]
pub fn slide_from_top_abs(
    id: impl Into<ElementId>,
    duration_ms: u64,
    target_top_px: f32,
    slide_px: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| {
            this.top(px(lerp(target_top_px - slide_px, target_top_px, t)))
                .opacity(t)
        },
    )
    .into_any_element()
}

#[inline(never)]
pub fn slide_from_bottom_abs(
    id: impl Into<ElementId>,
    duration_ms: u64,
    target_bottom_px: f32,
    slide_px: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| {
            this.bottom(px(lerp(target_bottom_px - slide_px, target_bottom_px, t)))
                .opacity(t)
        },
    )
    .into_any_element()
}

#[inline(never)]
pub fn expand_width_fade(
    id: impl Into<ElementId>,
    duration_ms: u64,
    target_w: f32,
    el: Div,
) -> AnyElement {
    el.overflow_hidden()
        .with_animation(
            id,
            Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
            move |this, t| this.w(px(target_w * (0.3 + 0.7 * t))).opacity(t),
        )
        .into_any_element()
}

#[inline(never)]
pub fn pulse_opacity(
    id: impl Into<ElementId>,
    duration_ms: u64,
    min_opacity: f32,
    max_opacity: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).repeat(),
        move |this, t| this.opacity(pulse_wave_opacity(t, min_opacity, max_opacity)),
    )
    .into_any_element()
}

#[inline(never)]
pub fn pop_up_fade(
    id: impl Into<ElementId>,
    duration_ms: u64,
    offset_px: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| this.mt(px(lerp(offset_px, 0.0, t))).opacity(t),
    )
    .into_any_element()
}

#[inline(never)]
pub fn stagger_slide_up_fade(
    id: impl Into<ElementId>,
    index: usize,
    base_ms: u64,
    offset_px: f32,
    el: Div,
) -> AnyElement {
    let duration_ms = base_ms + (index.min(5) as u64) * 35;
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| this.opacity(t).mt(px(lerp(offset_px, 0.0, t))),
    )
    .into_any_element()
}

#[inline(never)]
pub fn slide_horizontal_fade(
    id: impl Into<ElementId>,
    duration_ms: u64,
    from_x_px: f32,
    el: Div,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, t| this.opacity(t).ml(px(lerp(from_x_px, 0.0, t))),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_interpolates_endpoints_and_midpoint() {
        assert!((lerp(10.0, 30.0, 0.0) - 10.0).abs() < 1e-6);
        assert!((lerp(10.0, 30.0, 0.5) - 20.0).abs() < 1e-6);
        assert!((lerp(10.0, 30.0, 1.0) - 30.0).abs() < 1e-6);
        assert!((lerp(10.0, 30.0, -0.5) - 10.0).abs() < 1e-6);
        assert!((lerp(10.0, 30.0, 1.5) - 30.0).abs() < 1e-6);
    }

    #[test]
    fn pulse_wave_opacity_stays_within_bounds() {
        let min_o = 0.35;
        let max_o = 1.0;
        assert!((pulse_wave_opacity(0.0, min_o, max_o) - min_o).abs() < 1e-5);
        assert!((pulse_wave_opacity(0.5, min_o, max_o) - max_o).abs() < 1e-5);
        assert!((pulse_wave_opacity(1.0, min_o, max_o) - min_o).abs() < 1e-5);
        for i in 0..=40 {
            let t = i as f32 / 40.0;
            let v = pulse_wave_opacity(t, min_o, max_o);
            assert!(v >= min_o - 1e-5 && v <= max_o + 1e-5, "out of range: {v}");
        }
    }

    #[test]
    fn ease_out_quint_stays_in_unit_range() {
        let ease = ease_out_quint();
        assert!((ease(0.0) - 0.0).abs() < 1e-6);
        assert!((ease(1.0) - 1.0).abs() < 1e-6);
        for i in 0..=20 {
            let v = ease(i as f32 / 20.0);
            assert!((0.0..=1.0).contains(&v), "out of range: {v}");
        }
    }

    #[test]
    fn accumulate_smooth_scroll_target_clamps_and_stacks_momentum() {
        assert_eq!(accumulate_smooth_scroll_target(100.0, None, 60.0, 500.0), 160.0);
        assert_eq!(
            accumulate_smooth_scroll_target(100.0, Some(220.0), 60.0, 500.0),
            280.0
        );
        assert_eq!(
            accumulate_smooth_scroll_target(400.0, Some(480.0), 100.0, 500.0),
            500.0
        );
        assert_eq!(
            accumulate_smooth_scroll_target(20.0, Some(10.0), -50.0, 500.0),
            0.0
        );
    }

    #[test]
    fn lenis_damp_step_converges_cleanly() {
        let mut pos = 0.0f32;
        let target = 400.0f32;
        for _ in 0..180 {
            let (next, _vel, settled) = lenis_damp_step(pos, target, 1.0 / 60.0);
            assert!(next >= pos && next <= target);
            pos = next;
            if settled {
                assert!((pos - target).abs() <= SCROLL_SETTLE_EPSILON);
                return;
            }
        }
        panic!("lenis_damp_step did not converge within 180 frames (pos={pos})");
    }

    #[test]
    fn underdamped_spring_starts_at_zero_overshoots_and_settles_at_one() {
        assert_eq!(underdamped_spring(-0.2, 5.4, 9.2), 0.0);
        assert_eq!(underdamped_spring(0.0, 5.4, 9.2), 0.0);
        assert_eq!(underdamped_spring(1.0, 5.4, 9.2), 1.0);
        assert_eq!(underdamped_spring(1.3, 5.4, 9.2), 1.0);
        let peak = (0..=100)
            .map(|i| underdamped_spring(i as f32 / 100.0, 5.4, 9.2))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.05, "expected noticeable spring overshoot, got {peak}");
    }
}
