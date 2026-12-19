use gpui::{AnyElement, Context, Div, FontWeight, MouseButton, WindowControlArea, div, prelude::*, px};

use crate::ui::anim;
use crate::app::{ActiveMenu, ActiveModal, PrismApp};
use crate::ui::assets::icon;
use crate::components::settings_panel::SettingsTab;
use crate::models::{ProjectSummary, SortField, ViewMode, format_relative_time};
use crate::ui::smooth_scroll::smooth_scroll_y;
use crate::ui::theme::{
    ACCENT_SUCCESS, ACCENT_WARNING, BG_ACTIVE, BG_APP, BG_HOVER, BG_PANEL, BORDER_DIVIDER,
    BORDER_INPUT, N50, N150, N700, N800, N900, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, color,
    menu_shadow, radius_pill,
};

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
        .gap(px(10.0))
        // Left Sidebar
        .when(app.dashboard_sidebar_open, |d| {
            let sidebar_div = div()
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .px(px(6.0))
                .py(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        // Top row: Prism logo + collapse button
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(8.0))
                                .h(px(36.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(icon("prism_logo", 20.0, color(TEXT_PRIMARY)))
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child("Prism"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .window_control_area(WindowControlArea::Drag),
                                )
                                .child(
                                    div()
                                        .id("dash-collapse-sidebar")
                                        .size(px(32.0))
                                        .rounded(px(8.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N800)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.dashboard_sidebar_open = false;
                                                cx.notify();
                                            }),
                                        )
                                        .child(icon("sidebar_toggle", 16.0, color(TEXT_SECONDARY))),
                                ),
                        )
                        // Active "Your Projects" nav pill
                        .child(
                            div()
                                .h(px(40.0))
                                .px(px(14.0))
                                .rounded(px(12.0))
                                .bg(color(BG_ACTIVE))
                                .flex()
                                .items_center()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child("Your Projects"),
                        ),
                )
                // Left sidebar footer: Settings menu + Local Workspace label
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("dash-settings-btn")
                                .h(px(38.0))
                                .px(px(12.0))
                                .rounded(px(10.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(BG_HOVER)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_settings(SettingsTab::General, window, cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(icon("settings", 15.0, color(TEXT_SECONDARY)))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child("Settings"),
                                        ),
                                )
                                .child(
                                    div()
                                        .size(px(7.0))
                                        .rounded(radius_pill())
                                        .bg(color(if app.ai_configured {
                                            ACCENT_SUCCESS
                                        } else {
                                            ACCENT_WARNING
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(4.0))
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Local Workspace"),
                        ),
                );
            d.child(anim::expand_width_fade(
                "dash-sidebar-anim",
                200,
                268.0,
                sidebar_div,
            ))
        })
        // Main Dashboard Content Panel
        .child(
            div()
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
                                .when(!app.dashboard_sidebar_open, |d| {
                                    d.child(
                                        div()
                                            .id("dash-expand-sidebar")
                                            .size(px(32.0))
                                            .rounded(px(8.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(color(N700)))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.dashboard_sidebar_open = true;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(icon("sidebar_toggle", 16.0, color(TEXT_SECONDARY))),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Your Projects"),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .window_control_area(WindowControlArea::Drag),
                        )
                        // Right toolbar controls: Search + List/Grid + Import + + New
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                // Search pill
                                .child(
                                    div()
                                        .w(px(280.0))
                                        .h(px(38.0))
                                        .px(px(14.0))
                                        .rounded(radius_pill())
                                        .bg(color(BG_APP))
                                        .border_1()
                                        .border_color(color(BORDER_INPUT))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(icon("search", 15.0, color(TEXT_TERTIARY)))
                                        .child(div().flex_1().child(app.search_input.clone())),
                                )
                                // List / Grid segmented toggle
                                .child(
                                    div()
                                        .h(px(36.0))
                                        .p(px(3.0))
                                        .rounded(radius_pill())
                                        .bg(color(BG_APP))
                                        .border_1()
                                        .border_color(color(BORDER_DIVIDER))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .id("view-list-btn")
                                                .size(px(30.0))
                                                .rounded(radius_pill())
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .active(|s| s.opacity(0.78))
                                                .when(app.dashboard_view == ViewMode::List, |d| {
                                                    d.bg(color(BG_ACTIVE))
                                                })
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
                                                        color(TEXT_PRIMARY)
                                                    } else {
                                                        color(TEXT_TERTIARY)
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("view-grid-btn")
                                                .size(px(30.0))
                                                .rounded(radius_pill())
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .active(|s| s.opacity(0.78))
                                                .when(app.dashboard_view == ViewMode::Grid, |d| {
                                                    d.bg(color(BG_ACTIVE))
                                                })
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
                                                        color(TEXT_PRIMARY)
                                                    } else {
                                                        color(TEXT_TERTIARY)
                                                    },
                                                )),
                                        ),
                                )
                                // Import button
                                .child(
                                    div()
                                        .id("dash-import-btn")
                                        .h(px(36.0))
                                        .px(px(14.0))
                                        .rounded(radius_pill())
                                        .bg(color(BG_ACTIVE))
                                        .border_1()
                                        .border_color(color(BORDER_DIVIDER))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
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
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child("Import"),
                                        )
                                        .child(icon("chevron_down", 13.0, color(TEXT_SECONDARY))),
                                )
                                // + New white pill CTA
                                .child(
                                    div()
                                        .id("dash-new-btn")
                                        .h(px(36.0))
                                        .px(px(14.0))
                                        .rounded(radius_pill())
                                        .bg(color(N50))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N150)))
                                        .active(|s| s.opacity(0.78))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_menu(ActiveMenu::DashboardNew, cx);
                                            }),
                                        )
                                        .child(icon("plus", 14.0, color(N900)))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(color(N900))
                                                .child("New"),
                                        )
                                        .child(icon("chevron_down", 13.0, color(N900))),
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
                )),
        )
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
                    .child("Start with a local LaTeX project on Prism"),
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
                        .py(px(6.0))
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
                                                .child(icon("prism_logo", 13.0, color(0xcacbcc))),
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
                .py(px(14.0))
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
                                .child(icon("prism_logo", 24.0, color(0xd4d5d8)))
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
                        .child(menu_row("Import Folder", "folder", cx.listener(|this, _, w, cx| {
                            this.open_modal(ActiveModal::ImportFolder, "", w, cx);
                        })))
                        .child(menu_row("Import .tex File", "file_tex", cx.listener(|this, _, w, cx| {
                            this.open_modal(ActiveModal::ImportTexFile, "", w, cx);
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
