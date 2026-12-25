use gpui::{Div, Window, WindowControlArea, div, prelude::*, px};

use crate::ui::assets::icon;
use crate::ui::theme::{BORDER_PREVIEW, N100, N150, N200, N900, color, color_alpha};

pub fn render_floating_window_controls(
    window: &Window,
    light_surface: bool,
    top_px: f32,
    right_px: f32,
) -> Div {
    let is_maximized = window.is_maximized();
    let icon_color = if light_surface {
        color(N900)
    } else {
        color(N200)
    };
    let close_icon_color = if light_surface {
        color(N900)
    } else {
        color(N100)
    };
    let hover_bg = if light_surface {
        color(BORDER_PREVIEW)
    } else {
        color_alpha(0xffffff14)
    };
    let active_bg = if light_surface {
        color(N150)
    } else {
        color_alpha(0xffffff0c)
    };
    let close_hover_bg = if light_surface {
        color(0xfee2e2)
    } else {
        color(0xc42b1c)
    };
    let close_active_bg = if light_surface {
        color(0xfecaca)
    } else {
        color(0x9e2115)
    };

    let min_btn = div()
        .id("window-minimize")
        .w(px(34.0))
        .h(px(30.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(WindowControlArea::Min)
        .occlude()
        .hover(move |s| s.bg(hover_bg))
        .active(move |s| s.bg(active_bg))
        .child(icon("window_minimize", 11.0, icon_color));

    #[cfg(not(target_os = "windows"))]
    let min_btn = min_btn.on_click(|_, window, _| window.minimize_window());

    let max_btn = div()
        .id("window-maximize")
        .w(px(34.0))
        .h(px(30.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(WindowControlArea::Max)
        .occlude()
        .hover(move |s| s.bg(hover_bg))
        .active(move |s| s.bg(active_bg))
        .child(icon(
            if is_maximized {
                "window_restore"
            } else {
                "window_maximize"
            },
            11.0,
            icon_color,
        ));

    #[cfg(not(target_os = "windows"))]
    let max_btn = max_btn.on_click(|_, window, _| window.zoom_window());

    let close_btn = div()
        .id("window-close")
        .w(px(34.0))
        .h(px(30.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(WindowControlArea::Close)
        .occlude()
        .hover(move |s| s.bg(close_hover_bg))
        .active(move |s| s.bg(close_active_bg))
        .child(icon("window_close", 11.0, close_icon_color));

    #[cfg(not(target_os = "windows"))]
    let close_btn = close_btn.on_click(|_, window, _| window.remove_window());

    div()
        .absolute()
        .top(px(top_px))
        .right(px(right_px))
        .h(px(32.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .occlude()
        .child(min_btn)
        .child(max_btn)
        .child(close_btn)
}
