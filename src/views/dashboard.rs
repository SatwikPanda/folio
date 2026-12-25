use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, BoxShadow, Context, Corners, Div, FontWeight,
    MouseButton, ObjectFit, WindowControlArea, canvas, div, img, point, prelude::*, px, size,
};

use crate::ui::anim;
use crate::app::{ActiveMenu, ActiveModal, PrismApp};
use crate::ui::assets::{folio_logo_image, icon};
use crate::components::settings_panel::SettingsTab;
use crate::models::{ProjectSummary, SortField, ViewMode, format_relative_time};
use crate::services::updater::UpdateState;
use crate::ui::morph_text::BlurRevealText;
use crate::ui::smooth_scroll::smooth_scroll_y;
use crate::ui::squircle::{
    SquircleButtonStyle, paint_squircle_button_styled, paint_squircle_tile,
    render_squircle_segmented_track,
};
use crate::ui::theme::{
    BG_ACTIVE, BG_APP, BG_HOVER, BG_PANEL, BORDER_DIVIDER, BRAND_BLUE, N50, N150, N300, N700,
    N900, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, color, color_alpha, menu_shadow,
    radius_pill,
};

const SUPPORT_URL: &str = "https://ko-fi.com/s4tw1k";

#[derive(Debug, Clone, Copy)]
struct SupportBannerAnimFrame {
    card_spring: f32,
    card_alpha: f32,
    logo_spring: f32,
    logo_alpha: f32,
    title_blur: f32,
    title_alpha: f32,
    title_dy: f32,
    line1_blur: f32,
    line1_alpha: f32,
    line1_dy: f32,
    line2_blur: f32,
    line2_alpha: f32,
    line2_dy: f32,
}

fn blur_reveal(t: f32, start: f32, span: f32, max_blur: f32, max_dy: f32) -> (f32, f32, f32) {
    let u = ((t - start) / span).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - u).powi(3);
    (max_blur * (1.0 - e), e, max_dy * (1.0 - e))
}

fn eval_support_banner_anim(t: f32) -> SupportBannerAnimFrame {
    let u_card = (t / 0.53).clamp(0.0, 1.0);
    let card_spring = anim::underdamped_spring(u_card, 5.4, 9.2);
    let card_alpha = (u_card * 3.2).clamp(0.0, 1.0);

    let u_logo = ((t - 0.22) / 0.53).clamp(0.0, 1.0);
    let logo_spring = anim::underdamped_spring(u_logo, 5.2, 9.6);
    let logo_alpha = (u_logo * 3.5).clamp(0.0, 1.0);

    let (title_blur, title_alpha, title_dy) = blur_reveal(t, 0.24, 0.52, 6.5, 5.0);
    let (line1_blur, line1_alpha, line1_dy) = blur_reveal(t, 0.29, 0.54, 6.0, 4.0);
    let (line2_blur, line2_alpha, line2_dy) = blur_reveal(t, 0.34, 0.56, 6.0, 4.0);

    SupportBannerAnimFrame {
        card_spring,
        card_alpha,
        logo_spring,
        logo_alpha,
        title_blur,
        title_alpha,
        title_dy,
        line1_blur,
        line1_alpha,
        line1_dy,
        line2_blur,
        line2_alpha,
        line2_dy,
    }
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn cmp_ascii_case_insensitive(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(b.bytes().map(|byte| byte.to_ascii_lowercase()))
}

pub fn render_dashboard(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    let query = app.search_input.read(cx).text().trim();
    let mut visible_projects: Vec<&ProjectSummary> = app
        .projects
        .iter()
        .filter(|p| contains_ascii_case_insensitive(&p.name, query))
        .collect();

    visible_projects.sort_by(|a, b| {
        let ord = match app.sort_field {
            SortField::Name => cmp_ascii_case_insensitive(&a.name, &b.name),
            SortField::Created => a.created_at.cmp(&b.created_at),
        };
        if app.sort_asc { ord } else { ord.reverse() }
    });

    div()
        .size_full()
        .bg(color(BG_APP))
        .flex()
        .flex_row()
        .p(px(10.0))
        // Main Dashboard Content Panel
        .child(
            div()
                .relative()
                .flex_1()
                .h_full()
                .bg(color(BG_PANEL))
                .rounded(px(16.0))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .flex()
                .flex_col()
                .overflow_hidden()
                // Top toolbar
                .child(
                    div()
                        .h(px(64.0))
                        .pl(px(22.0))
                        .pr(px(142.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Your Projects"),
                                )
                                .map(|d| match &app.update_state {
                                    UpdateState::Idle
                                    | UpdateState::Checking
                                    | UpdateState::UpToDate { .. }
                                    | UpdateState::Failed { .. } => d,
                                    UpdateState::Downloading(p) => {
                                        let label = if p.total_bytes > 0 {
                                            let pct = (p.overall_fraction.clamp(0.0, 1.0) * 100.0)
                                                .round()
                                                .clamp(0.0, 100.0)
                                                as u32;
                                            format!("Updating to {} · {pct}%", p.tag)
                                        } else {
                                            format!("Updating to {}…", p.tag)
                                        };
                                        d.child(
                                            div()
                                                .id("dash-update-progress-pill")
                                                .h(px(28.0))
                                                .px(px(11.0))
                                                .rounded(radius_pill())
                                                .bg(color(0x0c0d0e))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(color(N700)))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_settings(
                                                            SettingsTab::General,
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(icon("refresh", 12.0, color(0x60b4ff)))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(color(TEXT_SECONDARY))
                                                        .child(label),
                                                ),
                                        )
                                    }
                                    UpdateState::Verifying { tag, .. } => d.child(
                                        div()
                                            .id("dash-update-verifying-pill")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .rounded(radius_pill())
                                            .bg(color(0x0c0d0e))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(color(N700)))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.open_settings(
                                                        SettingsTab::General,
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(icon("refresh", 12.0, color(0x60b4ff)))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color(TEXT_SECONDARY))
                                                    .child(format!("Verifying {tag}…")),
                                            ),
                                    ),
                                    UpdateState::ReadyToRestart(staged) => {
                                        let tag = staged.tag.clone();
                                        d.child(anim::fade_in(
                                            ("dash-update-ready", 1usize),
                                            220,
                                            div().child(
                                                div()
                                                    .id("dash-restart-update-btn")
                                                    .relative()
                                                    .h(px(32.0))
                                                    .px(px(12.0))
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .cursor_pointer()
                                                    .hover(|s| s.opacity(0.92))
                                                    .active(|s| s.opacity(0.80))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.apply_staged_update_and_restart(
                                                                cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(
                                                        div().absolute().inset_0().child(
                                                            canvas(
                                                                |_, _, _| {},
                                                                |bounds, (), window, _| {
                                                                    paint_squircle_tile(
                                                                        window,
                                                                        bounds,
                                                                        11.0,
                                                                        color(0x0b2540),
                                                                        Some(color_alpha(
                                                                            0x0485f799,
                                                                        )),
                                                                    );
                                                                },
                                                            )
                                                            .size_full(),
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .relative()
                                                            .flex()
                                                            .items_center()
                                                            .child(icon(
                                                                "refresh",
                                                                13.0,
                                                                color(0x60b4ff),
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .relative()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(color(N50))
                                                            .child("Restart to update"),
                                                    )
                                                    .child(
                                                        div()
                                                            .relative()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(color(0x7cc4ff))
                                                            .child(tag),
                                                    ),
                                            ),
                                        ))
                                    }
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .window_control_area(WindowControlArea::Drag)
                                .occlude(),
                        )
                        // Right toolbar controls: Settings + Search + List/Grid + Import + + New
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                // Settings gear button (borderless darker surface matching List/Grid track)
                                .child(
                                    div()
                                        .id("dash-settings-btn")
                                        .relative()
                                        .size(px(36.0))
                                        .rounded(radius_pill())
                                        .bg(color(0x0c0d0e))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N700)))
                                        .active(|s| s.opacity(0.8))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.open_settings(SettingsTab::General, window, cx);
                                            }),
                                        )
                                        .child(icon("settings", 16.0, color(TEXT_SECONDARY)))
                                        .when(
                                            matches!(
                                                app.update_state,
                                                UpdateState::ReadyToRestart(_)
                                            ),
                                            |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top(px(6.0))
                                                        .right(px(6.0))
                                                        .size(px(7.0))
                                                        .rounded(radius_pill())
                                                        .bg(color(BRAND_BLUE)),
                                                )
                                            },
                                        ),
                                )
                                // Search pill (borderless darker surface matching List/Grid track)
                                .child(
                                    div()
                                        .w(px(280.0))
                                        .h(px(38.0))
                                        .px(px(14.0))
                                        .rounded(radius_pill())
                                        .bg(color(0x0c0d0e))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(icon("search", 15.0, color(TEXT_TERTIARY)))
                                        .child(div().flex_1().child(app.search_input.clone())),
                                )
                                // List / Grid squircle segmented toggle
                                .child(render_squircle_segmented_track(
                                    "dash-view-mode",
                                    if app.dashboard_view == ViewMode::List {
                                        0
                                    } else {
                                        1
                                    },
                                    32.0,
                                    34.0,
                                    3.0,
                                    0x0c0d0e,
                                    SquircleButtonStyle::segment_active(),
                                    vec![
                                        div()
                                            .id("view-list-btn")
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .active(|s| s.opacity(0.78))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.dashboard_view = ViewMode::List;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(icon(
                                                "list_view",
                                                15.0,
                                                if app.dashboard_view == ViewMode::List {
                                                    color(N50)
                                                } else {
                                                    color(TEXT_TERTIARY)
                                                },
                                            ))
                                            .into_any_element(),
                                        div()
                                            .id("view-grid-btn")
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .active(|s| s.opacity(0.78))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.dashboard_view = ViewMode::Grid;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(icon(
                                                "grid_view",
                                                15.0,
                                                if app.dashboard_view == ViewMode::Grid {
                                                    color(N50)
                                                } else {
                                                    color(TEXT_TERTIARY)
                                                },
                                            ))
                                            .into_any_element(),
                                    ],
                                ))
                                // Import split pill (clicking Import opens File Explorer directly; chevron opens Folder option)
                                .child(
                                    div()
                                        .h(px(36.0))
                                        .rounded(radius_pill())
                                        .bg(color(BG_ACTIVE))
                                        .border_1()
                                        .border_color(color(BORDER_DIVIDER))
                                        .overflow_hidden()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .id("dash-import-btn")
                                                .h_full()
                                                .pl(px(14.0))
                                                .pr(px(10.0))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(color(0x323436)))
                                                .active(|s| s.opacity(0.78))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, w, cx| {
                                                        cx.stop_propagation();
                                                        this.import_tex_file_dialog(w, cx);
                                                    }),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(color(TEXT_PRIMARY))
                                                        .child("Import"),
                                                ),
                                        )
                                        .child(div().w(px(1.0)).h(px(16.0)).bg(color(BORDER_DIVIDER)))
                                        .child(
                                            div()
                                                .id("dash-import-menu-btn")
                                                .h_full()
                                                .px(px(9.0))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(color(0x323436)))
                                                .active(|s| s.opacity(0.78))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.toggle_menu(ActiveMenu::DashboardImport, cx);
                                                    }),
                                                )
                                                .child(icon("chevron_down", 13.0, color(TEXT_SECONDARY))),
                                        ),
                                )
                                // + New brand-blue GPU squircle CTA
                                .child(
                                    div()
                                        .id("dash-new-btn")
                                        .relative()
                                        .h(px(36.0))
                                        .pl(px(12.0))
                                        .pr(px(11.0))
                                        .pt(px(0.5))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.92))
                                        .active(|s| s.opacity(0.78))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_menu(ActiveMenu::DashboardNew, cx);
                                            }),
                                        )
                                        .child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    |bounds, (), window, _| {
                                                        paint_squircle_button_styled(
                                                            window,
                                                            bounds,
                                                            SquircleButtonStyle::primary(false),
                                                        );
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .relative()
                                                .flex()
                                                .items_center()
                                                .child(icon("plus", 14.0, color(N50))),
                                        )
                                        .child(
                                            div()
                                                .relative()
                                                .text_size(px(13.0))
                                                .line_height(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(color(N50))
                                                .child("New"),
                                        )
                                        .child(
                                            div()
                                                .relative()
                                                .flex()
                                                .items_center()
                                                .child(icon("chevron_down", 13.0, color(N50))),
                                        ),
                                ),
                        ),
                )
                // Projects list / grid / empty state
                .child(anim::slide_up_fade(
                    ("dash-view-anim", app.dashboard_view as usize),
                    180,
                    8.0,
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(render_projects_body(app, &visible_projects, cx)),
                ))
                // Bottom-center floating support banner (replays on every Dashboard open)
                .child(render_dashboard_support_banner(app.screen_transition_seq)),
        )
}

fn render_dashboard_support_banner(seq: u64) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .with_animation(
            ("dash-support-banner", seq),
            Animation::new(Duration::from_millis(980)),
            move |wrapper, t| {
                let f = eval_support_banner_anim(t);
                let logo_px = (26.0 + 22.0 * f.logo_spring).clamp(20.0, 54.0);
                wrapper
                    .bottom(px(22.0 - (1.0 - f.card_spring) * 68.0))
                    .opacity(f.card_alpha)
                    .child(
                        div()
                            .id("dash-support-card")
                            .relative()
                            .pl(px(22.0))
                            .pr(px(26.0))
                            .py(px(16.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.0))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.94))
                            .active(|s| s.opacity(0.84))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                                cx.open_url(SUPPORT_URL);
                            })
                            // Deep obsidian squircle card with subtle bottom-only drop shadow
                            .child(
                                div().absolute().inset_0().child(
                                    canvas(
                                        |_, _, _| {},
                                        |bounds, (), window, _| {
                                            let bw = f32::from(bounds.size.width);
                                            let bh = f32::from(bounds.size.height);
                                            if bw > 32.0 && bh > 24.0 {
                                                let shadow_bounds = Bounds::new(
                                                    point(
                                                        px(f32::from(bounds.left()) + 16.0),
                                                        px(f32::from(bounds.top()) + bh * 0.48),
                                                    ),
                                                    size(px(bw - 32.0), px(bh * 0.52)),
                                                );
                                                window.paint_shadows(
                                                    shadow_bounds,
                                                    Corners::all(px(22.0)),
                                                    &[BoxShadow {
                                                        color: color_alpha(0x0000004a),
                                                        offset: point(px(0.0), px(7.0)),
                                                        blur_radius: px(14.0),
                                                        spread_radius: px(-2.0),
                                                    }],
                                                );
                                            }
                                            paint_squircle_tile(
                                                window,
                                                bounds,
                                                32.0,
                                                color(0x050607),
                                                Some(color_alpha(0xffffff12)),
                                            );
                                        },
                                    )
                                    .size_full(),
                                ),
                            )
                            // Folio logomark springs in after the card arrives
                            .child(
                                div()
                                    .relative()
                                    .size(px(48.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        img(folio_logo_image(48.0))
                                            .size(px(logo_px))
                                            .mt(px((1.0 - f.logo_spring) * 10.0))
                                            .opacity(f.logo_alpha)
                                            .object_fit(ObjectFit::Contain),
                                    ),
                            )
                            // 3-line message blurs -> unblurs simultaneously with the logo
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        BlurRevealText::new("Hi this is Satwik")
                                            .font_size(13.5)
                                            .tracking(-0.02)
                                            .weight(FontWeight::SEMIBOLD)
                                            .color(color(N50))
                                            .line_height(18.0)
                                            .blur(f.title_blur)
                                            .alpha(f.title_alpha)
                                            .dy(f.title_dy),
                                    )
                                    .child(
                                        div().mt(px(2.0)).child(
                                            BlurRevealText::new(
                                                "Enjoying folio? Your support means a lot!",
                                            )
                                            .font_size(11.5)
                                            .weight(FontWeight::NORMAL)
                                            .color(color(N300))
                                            .line_height(15.5)
                                            .blur(f.line1_blur)
                                            .alpha(f.line1_alpha)
                                            .dy(f.line1_dy),
                                        ),
                                    )
                                    .child(
                                        BlurRevealText::new(
                                            "Click the button to support me and keep the project going.",
                                        )
                                        .font_size(11.5)
                                        .weight(FontWeight::NORMAL)
                                        .color(color(N300))
                                        .line_height(15.5)
                                        .blur(f.line2_blur)
                                        .alpha(f.line2_alpha)
                                        .dy(f.line2_dy),
                                    ),
                            ),
                    )
            },
        )
        .into_any_element()
}

fn render_projects_body(
    app: &PrismApp,
    projects: &[&ProjectSummary],
    cx: &mut Context<PrismApp>,
) -> gpui::AnyElement {
    if projects.is_empty() {
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(TEXT_PRIMARY))
                    .child("You don't have any projects yet"),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(color(TEXT_TERTIARY))
                    .child("Start with a local LaTeX project"),
            )
            .child(
                div()
                    .id("empty-start-btn")
                    .mt(px(8.0))
                    .h(px(36.0))
                    .px(px(18.0))
                    .rounded(radius_pill())
                    .bg(color(N50))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(color(N150)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.create_and_open_blank(window, cx);
                        }),
                    )
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(N900))
                    .child("Start from Scratch"),
            )
            .into_any_element();
    }

    match app.dashboard_view {
        ViewMode::List => div()
            .flex_1()
            .flex()
            .flex_col()
            .px(px(22.0))
            // Header row: Name ↕ | Created ⌄
            .child(
                div()
                    .h(px(36.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(color(BORDER_DIVIDER))
                    .child(
                        div()
                            .id("sort-name-btn")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if this.sort_field == SortField::Name {
                                        this.sort_asc = !this.sort_asc;
                                    } else {
                                        this.sort_field = SortField::Name;
                                        this.sort_asc = true;
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_TERTIARY))
                                    .child("Name"),
                            )
                            .child(icon("sort", 12.0, color(TEXT_TERTIARY))),
                    )
                    .child(
                        div()
                            .id("sort-created-btn")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if this.sort_field == SortField::Created {
                                        this.sort_asc = !this.sort_asc;
                                    } else {
                                        this.sort_field = SortField::Created;
                                        this.sort_asc = false;
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_TERTIARY))
                                    .child("Created"),
                            )
                            .child(icon("chevron_down", 12.0, color(TEXT_TERTIARY))),
                    ),
            )
            // Rows
            .child(
                smooth_scroll_y(
                    "projects-list-scroll",
                    app.smooth_scrolls.get("projects-list-scroll"),
                    div()
                        .pt(px(6.0))
                        .pb(px(120.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(projects.iter().enumerate().map(|(idx, proj)| {
                            let pid_open = proj.id.clone();
                            let pid_menu = proj.id.clone();
                            div()
                                .id(("project-row", idx))
                                .h(px(58.0))
                                .px(px(10.0))
                                .rounded(px(12.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(BG_HOVER)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        this.open_project(&pid_open, window, cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(14.0))
                                        // Mini white thumbnail
                                        .child(
                                            div()
                                                .w(px(28.0))
                                                .h(px(36.0))
                                                .rounded(px(4.0))
                                                .bg(color(N50))
                                                .border_1()
                                                .border_color(color(N150))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(icon("file_tex", 13.0, color(0x8b9094))),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child(proj.name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(18.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(color(TEXT_TERTIARY))
                                                .child(format_relative_time(proj.created_at)),
                                        )
                                        .child(
                                            div()
                                                .id(("row-more", idx))
                                                .size(px(28.0))
                                                .rounded(radius_pill())
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(color(N700)))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.toggle_menu(
                                                            ActiveMenu::ProjectRow(
                                                                pid_menu.clone(),
                                                            ),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(icon(
                                                    "more_horizontal",
                                                    15.0,
                                                    color(TEXT_SECONDARY),
                                                )),
                                        ),
                                )
                        })),
                )
                .flex_1(),
            )
            .into_any_element(),
        ViewMode::Grid => smooth_scroll_y(
            "projects-grid-scroll",
            app.smooth_scrolls.get("projects-grid-scroll"),
            div()
                .px(px(24.0))
                .pt(px(14.0))
                .pb(px(120.0))
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(24.0))
                .children(projects.iter().enumerate().map(|(idx, proj)| {
                    let pid_open = proj.id.clone();
                    let pid_menu = proj.id.clone();
                    div()
                        .id(("project-card", idx))
                        .w(px(128.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.open_project(&pid_open, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .relative()
                                .w(px(92.0))
                                .h(px(74.0))
                                .rounded(px(12.0))
                                .bg(color(N50))
                                .border_1()
                                .border_color(color(N150))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("file_tex", 24.0, color(0x8b9094)))
                                .child(
                                    div()
                                        .id(("grid-more", idx))
                                        .absolute()
                                        .top(px(4.0))
                                        .right(px(4.0))
                                        .size(px(22.0))
                                        .rounded(radius_pill())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(color(0xebebeb)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_menu(
                                                    ActiveMenu::ProjectRow(pid_menu.clone()),
                                                    cx,
                                                );
                                            }),
                                        )
                                        .child(icon("more_horizontal", 12.0, color(0x737373))),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child(proj.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(format_relative_time(proj.created_at)),
                        )
                })),
        )
        .flex_1()
        .into_any_element(),
    }
}

pub fn render_dashboard_overlays(app: &PrismApp, cx: &mut Context<PrismApp>) -> Option<AnyElement> {
    match app.open_menu.as_ref()? {
        ActiveMenu::DashboardNew => Some(anim::slide_from_top_abs(
            "dash-menu-new",
            150,
            64.0,
            8.0,
            div()
                .absolute()
                .right(px(142.0))
                .w(px(200.0))
                .py(px(4.0))
                .rounded(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .shadow(menu_shadow())
                .overflow_hidden()
                .flex()
                .flex_col()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .px(px(4.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(menu_row("Blank project", "plus", cx.listener(|this, _, w, cx| {
                            this.open_menu = None;
                            this.create_and_open_blank(w, cx);
                        })))
                        .child(menu_row("Example project", "sparkles", cx.listener(|this, _, w, cx| {
                            this.open_menu = None;
                            this.create_and_open_example(w, cx);
                        }))),
                ),
        )),
        ActiveMenu::DashboardImport => Some(anim::slide_from_top_abs(
            "dash-menu-import",
            150,
            64.0,
            8.0,
            div()
                .absolute()
                .right(px(254.0))
                .w(px(216.0))
                .py(px(4.0))
                .rounded(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .shadow(menu_shadow())
                .overflow_hidden()
                .flex()
                .flex_col()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .px(px(4.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(menu_row("Import .tex File...", "file_tex", cx.listener(|this, _, w, cx| {
                            this.import_tex_file_dialog(w, cx);
                        })))
                        .child(menu_row("Import Folder...", "folder", cx.listener(|this, _, w, cx| {
                            this.import_folder_dialog(w, cx);
                        }))),
                ),
        )),
        ActiveMenu::ProjectRow(pid) => {
            let pid1 = pid.clone();
            let pid2 = pid.clone();
            let pid3 = pid.clone();
            let pid4 = pid.clone();
            let current_name = app
                .projects
                .iter()
                .find(|p| p.id == *pid)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            Some(anim::slide_from_top_abs(
                "dash-menu-row",
                150,
                130.0,
                8.0,
                div()
                    .absolute()
                    .right(px(40.0))
                    .w(px(192.0))
                    .py(px(4.0))
                    .rounded(px(12.0))
                    .bg(color(BG_PANEL))
                    .border_1()
                    .border_color(color(BORDER_DIVIDER))
                    .shadow(menu_shadow())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(menu_row("Open", "external_link", cx.listener(move |this, _, w, cx| {
                                this.open_menu = None;
                                this.open_project(&pid1, w, cx);
                            })))
                            .child(menu_row("Rename", "pencil", cx.listener(move |this, _, w, cx| {
                                this.open_modal(ActiveModal::RenameProject(pid2.clone()), &current_name, w, cx);
                            })))
                            .child(menu_row("Duplicate", "copy", cx.listener(move |this, _, _, cx| {
                                this.open_menu = None;
                                this.duplicate_project(&pid3, cx);
                            }))),
                    )
                    .child(div().my(px(4.0)).w_full().h(px(1.0)).bg(color(BORDER_DIVIDER)))
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(menu_row("Delete", "trash", cx.listener(move |this, _, _, cx| {
                                this.open_menu = None;
                                this.delete_project(&pid4, cx);
                            }))),
                    ),
            ))
        }
        _ => None,
    }
}

pub fn menu_row(
    label: &'static str,
    icon_name: &'static str,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(label)
        .h(px(32.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(|s| s.bg(color(BG_ACTIVE)))
        .on_mouse_down(MouseButton::Left, on_click)
        .child(icon(icon_name, 15.5, color(TEXT_SECONDARY)))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(TEXT_PRIMARY))
                .child(label),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_support_banner_choreography_stages_card_then_logo_and_blur() {
        let f0 = eval_support_banner_anim(0.0);
        assert_eq!(f0.card_spring, 0.0);
        assert_eq!(f0.card_alpha, 0.0);
        assert_eq!(f0.logo_spring, 0.0);
        assert_eq!(f0.logo_alpha, 0.0);
        assert_eq!(f0.title_alpha, 0.0);
        assert!(f0.title_blur > 6.0);

        // Card enters first while logo & text are still hidden
        let f_early = eval_support_banner_anim(0.14);
        assert!(f_early.card_spring > 0.25 && f_early.card_alpha > 0.5);
        assert_eq!(f_early.logo_alpha, 0.0);
        assert_eq!(f_early.title_alpha, 0.0);
        assert_eq!(f_early.line1_alpha, 0.0);
        assert_eq!(f_early.line2_alpha, 0.0);

        // Mid-sequence: logo pops in simultaneously with text unblurring
        let f_mid = eval_support_banner_anim(0.45);
        assert!(f_mid.logo_spring > 0.5 && f_mid.logo_alpha > 0.9);
        assert!(f_mid.title_alpha > 0.5 && f_mid.title_blur > 0.1 && f_mid.title_blur < 6.5);
        assert!(f_mid.line1_alpha > 0.3 && f_mid.line1_blur > 0.1 && f_mid.line1_blur < 6.0);
        assert!(f_mid.line2_alpha > 0.1 && f_mid.line2_blur > 0.1 && f_mid.line2_blur < 6.0);

        // Settled cleanly at crisp 100% alpha and zero blur
        let f_end = eval_support_banner_anim(1.0);
        assert_eq!(f_end.card_spring, 1.0);
        assert_eq!(f_end.card_alpha, 1.0);
        assert_eq!(f_end.logo_spring, 1.0);
        assert_eq!(f_end.logo_alpha, 1.0);
        assert_eq!(f_end.title_blur, 0.0);
        assert_eq!(f_end.title_alpha, 1.0);
        assert_eq!(f_end.line1_blur, 0.0);
        assert_eq!(f_end.line1_alpha, 1.0);
        assert_eq!(f_end.line2_blur, 0.0);
        assert_eq!(f_end.line2_alpha, 1.0);
    }
}
