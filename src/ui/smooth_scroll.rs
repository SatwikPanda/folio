use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, Div, InteractiveElement, ParentElement, ScrollDelta, ScrollHandle, ScrollWheelEvent,
    Stateful, StatefulInteractiveElement, Styled, Window, div, point, px,
};

use crate::ui::anim;

const LINE_SCROLL_PX: f32 = 52.0;

#[derive(Default)]
struct SmoothScrollInner {
    handle: ScrollHandle,
    target_y: Option<f32>,
    last_frame: Option<Instant>,
    frame_scheduled: bool,
}

#[derive(Clone)]
pub struct SmoothScrollHandle {
    inner: Rc<RefCell<SmoothScrollInner>>,
}

impl Default for SmoothScrollHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl SmoothScrollHandle {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(SmoothScrollInner::default())),
        }
    }

    pub fn scroll_handle(&self) -> ScrollHandle {
        self.inner.borrow().handle.clone()
    }

    #[allow(dead_code)]
    pub fn reset(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.target_y = None;
        inner.last_frame = None;
        inner.handle.set_offset(point(px(0.0), px(0.0)));
    }

    pub fn is_scrolled_from_bottom(&self, threshold_px: f32) -> bool {
        let inner = self.inner.borrow();
        let max_y = f32::from(inner.handle.max_offset().height).max(0.0);
        if max_y <= threshold_px {
            return false;
        }
        let cur_y = (-f32::from(inner.handle.offset().y)).clamp(0.0, max_y);
        (max_y - cur_y) > threshold_px
    }

    pub fn scroll_to_bottom(&self, window: &mut Window) {
        let should_schedule = {
            let mut inner = self.inner.borrow_mut();
            let max_y = f32::from(inner.handle.max_offset().height).max(0.0);
            if max_y <= 0.5 {
                return;
            }
            inner.target_y = Some(max_y);
            if inner.last_frame.is_none() {
                inner.last_frame = Some(Instant::now());
            }
            if !inner.frame_scheduled {
                inner.frame_scheduled = true;
                true
            } else {
                false
            }
        };
        if should_schedule {
            self.schedule_frame(window);
        }
        window.refresh();
    }

    pub fn on_wheel(&self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut App) {
        let dy = compute_wheel_delta_y(event.delta);
        if dy.abs() <= 0.001 {
            return;
        }

        let should_schedule = {
            let mut inner = self.inner.borrow_mut();
            let max_y = f32::from(inner.handle.max_offset().height).max(0.0);
            if max_y <= 0.5 {
                // Nothing to scroll here — let parent smooth scroller handle the wheel event.
                return;
            }

            let cur_y = (-f32::from(inner.handle.offset().y)).clamp(0.0, max_y);
            let next_target =
                anim::accumulate_smooth_scroll_target(cur_y, inner.target_y, dy, max_y);

            // If already at the boundary and trying to scroll further out, allow bubbling to parent.
            if (next_target - cur_y).abs() <= anim::SCROLL_SETTLE_EPSILON
                && inner.target_y.is_none()
            {
                return;
            }

            cx.stop_propagation();
            inner.target_y = Some(next_target);
            if inner.last_frame.is_none() {
                inner.last_frame = Some(Instant::now());
            }
            if !inner.frame_scheduled {
                inner.frame_scheduled = true;
                true
            } else {
                false
            }
        };

        if should_schedule {
            self.schedule_frame(window);
        }
        window.refresh();
    }

    fn schedule_frame(&self, window: &mut Window) {
        let scroller = self.clone();
        window.on_next_frame(move |window, cx| {
            scroller.step_frame(window, cx);
        });
    }

    fn step_frame(&self, window: &mut Window, _cx: &mut App) {
        let schedule_next = {
            let mut inner = self.inner.borrow_mut();
            let Some(raw_target) = inner.target_y else {
                inner.frame_scheduled = false;
                inner.last_frame = None;
                return;
            };

            let max_y = f32::from(inner.handle.max_offset().height).max(0.0);
            if max_y <= 0.5 {
                inner.target_y = None;
                inner.frame_scheduled = false;
                inner.last_frame = None;
                inner.handle.set_offset(point(inner.handle.offset().x, px(0.0)));
                return;
            }

            let now = Instant::now();
            let dt = inner
                .last_frame
                .map(|prev| now.duration_since(prev).as_secs_f32())
                .unwrap_or(1.0 / 60.0);
            inner.last_frame = Some(now);

            let cur_x = inner.handle.offset().x;
            let cur_y = (-f32::from(inner.handle.offset().y)).clamp(0.0, max_y);
            let target = raw_target.clamp(0.0, max_y);
            let (next_y, _, settled) = anim::lenis_damp_step(cur_y, target, dt);
            let clamped_next = next_y.clamp(0.0, max_y);
            inner.handle.set_offset(point(cur_x, px(-clamped_next)));

            if settled {
                inner.target_y = None;
                inner.last_frame = None;
                inner.frame_scheduled = false;
                false
            } else {
                inner.target_y = Some(target);
                true
            }
        };

        window.refresh();
        if schedule_next {
            self.schedule_frame(window);
        }
    }
}

#[derive(Default)]
pub struct SmoothScrollRegistry {
    handles: RefCell<HashMap<&'static str, SmoothScrollHandle>>,
}

impl SmoothScrollRegistry {
    pub fn get(&self, key: &'static str) -> SmoothScrollHandle {
        let mut map = self.handles.borrow_mut();
        map.entry(key)
            .or_insert_with(SmoothScrollHandle::new)
            .clone()
    }
}

/// Converts a GPUI scroll wheel delta to positive-downward pixel delta.
pub fn compute_wheel_delta_y(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(p) => -p.y * LINE_SCROLL_PX,
        ScrollDelta::Pixels(p) => -f32::from(p.y),
    }
}

/// Wraps a scrollable list with GPUI `overflow_y_scroll` + `track_scroll` on the outer
/// container and captures wheel events on the immediate inner wrapper so GPUI's built-in
/// instant jump listener never overrides Lenis smoothing.
pub fn smooth_scroll_y(
    id: &'static str,
    scroller: SmoothScrollHandle,
    content: Div,
) -> Stateful<Div> {
    let handle = scroller.scroll_handle();
    div()
        .id(id)
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&handle)
        .child(
            content
                .w_full()
                .min_h_full()
                .on_scroll_wheel(move |ev, window, cx| {
                    scroller.on_wheel(ev, window, cx);
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_delta_y_maps_downward_wheel_to_positive_pixels() {
        let down_lines = compute_wheel_delta_y(ScrollDelta::Lines(point(0.0, -3.0)));
        assert!((down_lines - 156.0).abs() < 1e-4);

        let up_lines = compute_wheel_delta_y(ScrollDelta::Lines(point(0.0, 2.0)));
        assert!((up_lines + 104.0).abs() < 1e-4);

        let down_px = compute_wheel_delta_y(ScrollDelta::Pixels(point(px(0.0), px(-45.0))));
        assert!((down_px - 45.0).abs() < 1e-4);
    }

    #[test]
    fn smooth_target_clamping_and_lenis_convergence() {
        let target = anim::accumulate_smooth_scroll_target(0.0, None, 150.0, 400.0);
        let target = anim::accumulate_smooth_scroll_target(0.0, Some(target), 500.0, 400.0);
        assert!((target - 400.0).abs() < 1e-4);

        let mut pos = 0.0;
        let mut settled = false;
        for _ in 0..160 {
            let (next, _, done) = anim::lenis_damp_step(pos, target, 1.0 / 60.0);
            assert!(next >= pos);
            pos = next;
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!((pos - 400.0).abs() <= anim::SCROLL_SETTLE_EPSILON);
    }
}
