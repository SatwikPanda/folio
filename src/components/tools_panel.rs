use std::rc::Rc;

use gpui::{Div, Entity, Focusable, FontWeight, MouseButton, WindowControlArea, div, prelude::*, px};

use crate::components::text_input::TextInput;
use crate::latex::ats::{AtsReport, AtsSeverity};
use crate::models::{
    CommentFilter, CommentItem, DiagnosticItem, DiagnosticSeverity, DocumentStats, ToolsTab,
    VersionSnapshot, format_relative_long,
};
use crate::services::ai::{AiDebugTrace, AiModelBenchmarkRow, AiRequestPhase};
use crate::ui::anim;
use crate::ui::assets::icon;
use crate::ui::smooth_scroll::{SmoothScrollHandle, smooth_scroll_y};
use crate::ui::theme::{
    ACCENT_ERROR, ACCENT_SUCCESS, ACCENT_WARNING, AVATAR_RED, BG_APP, BG_PANEL, BORDER_DIVIDER,
    BORDER_INPUT, N50, N600, N700, N800, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, color,
    color_alpha, radius_pill,
};

const SETTINGS_CARD_BG: u32 = 0x101114;
const SETTINGS_CARD_BORDER: u32 = 0x22242a;
const SETTINGS_ROW_DIVIDER: u32 = 0x1d1f24;
const SETTINGS_INPUT_BG: u32 = 0x14161a;
const SETTINGS_INPUT_BORDER: u32 = 0x292c34;
const SETTINGS_TRACK_BG: u32 = 0x1a1c22;
const SETTINGS_BAR_FILL: u32 = 0xd8dade;

fn tools_section_heading(title: &'static str, subtitle: Option<&'static str>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(TEXT_PRIMARY))
                .child(title),
        )
        .when_some(subtitle, |d, sub| {
            d.child(
                div()
                    .text_size(px(12.0))
                    .text_color(color(TEXT_TERTIARY))
                    .child(sub),
            )
        })
}

fn tools_grouped_card() -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded(px(12.0))
        .bg(color(SETTINGS_CARD_BG))
        .border_1()
        .border_color(color(SETTINGS_CARD_BORDER))
        .overflow_hidden()
        .flex()
        .flex_col()
}

pub struct AiDebugViewState<'a> {
    pub active_provider_label: &'a str,
    pub active_model: &'a str,
    pub traces: &'a [AiDebugTrace],
    pub selected_id: Option<u64>,
    pub show_raw: bool,
    pub benchmarks: &'a [AiModelBenchmarkRow],
    pub benchmark_busy: bool,
    pub test_busy: bool,
    pub live_elapsed_ms: u64,
}

pub struct ToolsPanelActions {
    pub on_select_tab: Rc<dyn Fn(ToolsTab, &mut gpui::Window, &mut gpui::App)>,
    pub on_create_snapshot: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_restore_snapshot: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>,
    pub on_cycle_comment_filter: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_add_comment: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_toggle_comment_resolved: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>,
    pub on_jump_to_line: Rc<dyn Fn(usize, &mut gpui::Window, &mut gpui::App)>,
    pub on_fix_all_ai: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_fix_one_ai: Rc<dyn Fn(DiagnosticItem, &mut gpui::Window, &mut gpui::App)>,
    pub on_improve_ats_ai: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_test_stream: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_benchmark: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_copy_report: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_clear: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_select_trace: Rc<dyn Fn(u64, &mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_toggle_raw: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_use_model: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>,
    pub on_ai_debug_stop: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_tools_panel(
    active_tab: ToolsTab,
    stats: &DocumentStats,
    engine_label: &str,
    engine_reason: &str,
    package_audit: &[crate::latex::packages::PackageAuditEntry],
    downloading_packages: &std::collections::BTreeSet<String>,
    failed_packages: &std::collections::BTreeSet<String>,
    ats_report: &AtsReport,
    ats_jd_input: &Entity<TextInput>,
    versions: &[VersionSnapshot],
    comments: &[CommentItem],
    comment_filter: CommentFilter,
    comment_search_input: &Entity<TextInput>,
    comment_draft_input: &Entity<TextInput>,
    show_add_comment: bool,
    show_ai_debug: bool,
    diagnostics: &[DiagnosticItem],
    ai_debug: &AiDebugViewState<'_>,
    scroller: SmoothScrollHandle,
    actions: ToolsPanelActions,
) -> Div {
    let on_select_tab = actions.on_select_tab;
    let mut tab_items = vec![
        (ToolsTab::ProjectInfo, "Info"),
        (ToolsTab::AtsScore, "ATS"),
        (ToolsTab::Versions, "Versions"),
        (ToolsTab::Comments, "Comments"),
        (ToolsTab::Logs, "Logs"),
    ];
    if show_ai_debug {
        tab_items.push((ToolsTab::AiDebug, "AI Debug"));
    }
    let effective_tab = if !show_ai_debug && active_tab == ToolsTab::AiDebug {
        ToolsTab::ProjectInfo
    } else {
        active_tab
    };

    let body: Div = match effective_tab {
        ToolsTab::ProjectInfo => render_project_info(
            stats,
            engine_label,
            engine_reason,
            package_audit,
            downloading_packages,
            failed_packages,
        ),
        ToolsTab::AtsScore => render_ats_score(ats_report, ats_jd_input, actions.on_improve_ats_ai),
        ToolsTab::Versions => render_versions(
            versions,
            actions.on_create_snapshot,
            actions.on_restore_snapshot,
        ),
        ToolsTab::Comments => render_comments(
            comments,
            comment_filter,
            comment_search_input,
            comment_draft_input,
            show_add_comment,
            actions.on_cycle_comment_filter,
            actions.on_add_comment,
            actions.on_toggle_comment_resolved,
            actions.on_jump_to_line,
        ),
        ToolsTab::Logs => render_logs(
            diagnostics,
            actions.on_jump_to_line,
            actions.on_fix_all_ai,
            actions.on_fix_one_ai,
        ),
        ToolsTab::AiDebug => render_ai_debug(
            ai_debug,
            actions.on_ai_debug_test_stream,
            actions.on_ai_debug_benchmark,
            actions.on_ai_debug_copy_report,
            actions.on_ai_debug_clear,
            actions.on_ai_debug_select_trace,
            actions.on_ai_debug_toggle_raw,
            actions.on_ai_debug_use_model,
            actions.on_ai_debug_stop,
        ),
    };

    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(color(BG_APP))
        .rounded(px(16.0))
        .border_1()
        .border_color(color(BORDER_DIVIDER))
        .overflow_hidden()
        // Tab bar
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .h(px(56.0))
                .pl(px(14.0))
                .pr(px(118.0))
                .border_b_1()
                .border_color(color(BORDER_DIVIDER))
                .children(tab_items.into_iter().enumerate().map(|(idx, (tab, label))| {
                    let is_active = tab == effective_tab;
                    let cb = on_select_tab.clone();
                    div()
                        .id(("tools-tab", idx))
                        .relative()
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cb(tab, w, cx);
                        })
                        .child(
                            div()
                                .text_size(px(12.0))
                                .whitespace_nowrap()
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if is_active {
                                    color(TEXT_PRIMARY)
                                } else {
                                    color(TEXT_TERTIARY)
                                })
                                .child(label),
                        )
                        .when(is_active, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(2.0))
                                    .bg(color(TEXT_PRIMARY)),
                            )
                        })
                }))
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .window_control_area(WindowControlArea::Drag)
                        .occlude(),
                ),
        )
        .child(
            smooth_scroll_y(
                "tools-body",
                scroller,
                div().w_full().child(anim::slide_up_fade(
                    ("tools-body-anim", effective_tab as usize),
                    160,
                    8.0,
                    body,
                )),
            )
            .flex_1(),
        )
}

fn render_project_info(
    stats: &DocumentStats,
    engine_label: &str,
    engine_reason: &str,
    package_audit: &[crate::latex::packages::PackageAuditEntry],
    downloading_packages: &std::collections::BTreeSet<String>,
    failed_packages: &std::collections::BTreeSet<String>,
) -> Div {
    let rows: [(&str, usize); 8] = [
        ("Words", stats.words),
        ("Words in Text", stats.words_in_text),
        ("Words in Headers", stats.words_in_headers),
        ("Words outside text", stats.words_outside_text),
        ("Number of headers", stats.num_headers),
        ("Number of figures", stats.num_figures),
        ("Number of math inlines", stats.num_math_inlines),
        ("Number of math displayed", stats.num_math_displayed),
    ];
    let last_idx = rows.len() - 1;

    div()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .w_full()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(TEXT_PRIMARY))
                .child("Summary"),
        )
        .child(
            tools_grouped_card().children(rows.into_iter().enumerate().map(|(idx, (label, val))| {
                let is_primary = idx == 0;
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(16.0))
                    .py(px(12.5))
                    .when(idx < last_idx, |d| {
                        d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(14.5))
                            .font_weight(if is_primary {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(color(if is_primary {
                                TEXT_PRIMARY
                            } else {
                                TEXT_SECONDARY
                            }))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(15.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(TEXT_PRIMARY))
                            .child(val.to_string()),
                    )
            })),
        )
        .child(
            div()
                .w_full()
                .mt(px(4.0))
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(TEXT_PRIMARY))
                .child("LaTeX Engine & Packages"),
        )
        .child(
            tools_grouped_card()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(16.0))
                        .py(px(12.0))
                        .when(!package_audit.is_empty(), |d| {
                            d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                        })
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child(engine_label.to_string()),
                        )
                        .when(!engine_reason.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(engine_reason.to_string()),
                            )
                        }),
                )
                .children(package_audit.iter().enumerate().map(|(idx, entry)| {
                    use crate::latex::packages::PackageSupportStatus;
                    let is_last = idx + 1 == package_audit.len();
                    let (badge, badge_color) = if downloading_packages.contains(&entry.name) {
                        ("Downloading…", 0x6ea8fe)
                    } else if failed_packages.contains(&entry.name) {
                        ("Failed", 0xf87171)
                    } else {
                        match entry.status {
                            PackageSupportStatus::BuiltIn => ("Built-in", 0x8a919e),
                            PackageSupportStatus::ProjectLocal => ("Local", 0x60a5fa),
                            PackageSupportStatus::SystemTex => ("System TeX", 0x4ade80),
                            PackageSupportStatus::DownloadedCtan => ("CTAN", 0x4ade80),
                            PackageSupportStatus::Missing => ("Queued", 0xfbbf24),
                        }
                    };
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(16.0))
                        .py(px(9.0))
                        .when(!is_last, |d| {
                            d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(13.0))
                                .text_color(color(TEXT_SECONDARY))
                                .child(if entry.inferred_from_body {
                                    format!("{} (body)", entry.name)
                                } else {
                                    entry.name.clone()
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(badge_color))
                                .child(badge),
                        )
                })),
        )
}

fn render_versions(
    versions: &[VersionSnapshot],
    on_create_snapshot: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_restore_snapshot: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>,
) -> Div {
    let count = versions.len();
    let date_label = versions
        .first()
        .map(|v| v.created_at.format("%b %-d, %Y").to_string())
        .unwrap_or_else(|| "Today".to_string());

    div()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TEXT_PRIMARY))
                                .child("Versions"),
                        )
                        .child(icon("info", 14.0, color(TEXT_TERTIARY))),
                )
                .child(
                    div()
                        .id("new-snapshot-btn")
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(radius_pill())
                        .bg(color(BG_PANEL))
                        .border_1()
                        .border_color(color(N700))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N700)))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_create_snapshot(w, cx);
                        })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child("+ Snapshot"),
                ),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(color(TEXT_TERTIARY))
                .child(date_label),
        )
        .children(versions.iter().enumerate().map(|(idx, v)| {
            let vid = v.id.clone();
            let restore_cb = on_restore_snapshot.clone();
            div()
                .p(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .rounded(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(color(N700))
                                        .text_size(px(11.0))
                                        .text_color(color(TEXT_SECONDARY))
                                        .child(format!("v{}", v.number)),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(v.label.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id(("restore-ver", idx))
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(radius_pill())
                                .bg(color(N700))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N600)))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    restore_cb(vid.clone(), w, cx);
                                })
                                .text_size(px(11.5))
                                .text_color(color(TEXT_PRIMARY))
                                .child("Restore"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(format_relative_long(v.created_at)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .size(px(18.0))
                                        .rounded(radius_pill())
                                        .bg(color(AVATAR_RED))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(color(N50))
                                        .child("Y"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_SECONDARY))
                                        .child(v.author.clone()),
                                ),
                        ),
                )
        }))
        .child(
            div()
                .pt(px(8.0))
                .text_size(px(12.0))
                .text_color(color(TEXT_TERTIARY))
                .child(format!("Showing {count} of {count} versions")),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_comments(
    comments: &[CommentItem],
    filter: CommentFilter,
    search_input: &Entity<TextInput>,
    draft_input: &Entity<TextInput>,
    show_add_comment: bool,
    on_cycle_filter: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_add_comment: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_toggle_resolved: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>,
    on_jump_to_line: Rc<dyn Fn(usize, &mut gpui::Window, &mut gpui::App)>,
) -> Div {
    let _ = show_add_comment;
    div()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("comments-filter-btn")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_cycle_filter(w, cx);
                        })
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TEXT_PRIMARY))
                                .child(filter.label()),
                        )
                        .child(icon("chevron_down", 14.0, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("add-comment-btn")
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(radius_pill())
                        .bg(color(BG_PANEL))
                        .border_1()
                        .border_color(color(N700))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N700)))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_add_comment(w, cx);
                        })
                        .text_size(px(12.0))
                        .text_color(color(TEXT_PRIMARY))
                        .child("+ Add"),
                ),
        )
        // Search pill input
        .child(
            div()
                .h(px(36.0))
                .px(px(12.0))
                .rounded(radius_pill())
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_INPUT))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(icon("search", 14.0, color(TEXT_TERTIARY)))
                .child(div().flex_1().child(search_input.clone())),
        )
        // Quick comment composer on current line
        .child(
            div()
                .p(px(10.0))
                .rounded(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().child(draft_input.clone())),
        )
        .when(comments.is_empty(), |d| {
            d.child(
                div()
                    .py(px(28.0))
                    .flex()
                    .justify_center()
                    .text_size(px(12.5))
                    .text_color(color(TEXT_TERTIARY))
                    .child("No comments yet. Type above and press Enter to add one."),
            )
        })
        .children(comments.iter().enumerate().map(|(idx, c)| {
            let cid = c.id.clone();
            let line_no = c.line;
            let toggle_cb = on_toggle_resolved.clone();
            let jump_cb = on_jump_to_line.clone();
            div()
                .p(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .rounded(px(12.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .id(("comment-jump", idx))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    jump_cb(line_no, w, cx);
                                })
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(format!("{}:{}", c.file, c.line)),
                        )
                        .child(
                            div()
                                .id(("comment-resolve", idx))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(radius_pill())
                                .bg(color(N700))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    toggle_cb(cid.clone(), w, cx);
                                })
                                .text_size(px(11.0))
                                .text_color(color(TEXT_SECONDARY))
                                .child(if c.resolved { "Reopen" } else { "Resolve" }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(TEXT_PRIMARY))
                        .child(c.body.clone()),
                )
        }))
}

fn render_logs(
    diagnostics: &[DiagnosticItem],
    on_jump_to_line: Rc<dyn Fn(usize, &mut gpui::Window, &mut gpui::App)>,
    on_fix_all_ai: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_fix_one_ai: Rc<dyn Fn(DiagnosticItem, &mut gpui::Window, &mut gpui::App)>,
) -> Div {
    div()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TEXT_PRIMARY))
                                .child("Warnings and Errors"),
                        )
                        .child(icon("chevron_down", 14.0, color(TEXT_SECONDARY))),
                )
                .when(!diagnostics.is_empty(), |row| {
                    row.child(
                        div()
                            .id("fix-all-ai-btn")
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(radius_pill())
                            .bg(color(N800))
                            .border_1()
                            .border_color(color(N700))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(N700)))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                on_fix_all_ai(w, cx);
                            })
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_PRIMARY))
                            .child("Fix all with AI"),
                    )
                }),
        )
        .when(diagnostics.is_empty(), |d| {
            d.child(
                div()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(color(SETTINGS_CARD_BG))
                    .border_1()
                    .border_color(color(SETTINGS_CARD_BORDER))
                    .text_size(px(13.0))
                    .text_color(color(TEXT_SECONDARY))
                    .child("No warnings or errors detected."),
            )
        })
        .children(diagnostics.iter().enumerate().map(|(idx, diag)| {
            let line_no = diag.line;
            let diag_clone = diag.clone();
            let jump_cb = on_jump_to_line.clone();
            let fix_cb = on_fix_one_ai.clone();
            let (icon_name, icon_col) = match diag.severity {
                DiagnosticSeverity::Warning => ("warning", color(ACCENT_WARNING)),
                DiagnosticSeverity::Error => ("error", color(ACCENT_ERROR)),
            };
            div()
                .p(px(14.0))
                .rounded(px(14.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.0))
                        .child(div().pt(px(2.0)).child(icon(icon_name, 16.0, icon_col)))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(diag.message.clone()),
                                )
                                .child(
                                    div()
                                        .id(("diag-jump", idx))
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(color(TEXT_PRIMARY)))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            jump_cb(line_no, w, cx);
                                        })
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(format!("{}:{}", diag.file, diag.line)),
                                ),
                        ),
                )
                .child(
                    div()
                        .id(("fix-one-ai", idx))
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(radius_pill())
                        .bg(color(N700))
                        .cursor_pointer()
                        .hover(|s| s.bg(color_alpha(0xffffff28)))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            fix_cb(diag_clone.clone(), w, cx);
                        })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child("Fix with AI"),
                )
        }))
}

fn ats_score_color(score: u32) -> u32 {
    if score >= 80 {
        ACCENT_SUCCESS
    } else if score >= 60 {
        ACCENT_WARNING
    } else {
        ACCENT_ERROR
    }
}

fn render_ats_score(
    report: &AtsReport,
    jd_input: &Entity<TextInput>,
    on_improve_ats_ai: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
) -> Div {
    let score_col = ats_score_color(report.overall_score);
    let quant_pct = if report.bullet_count > 0 {
        ((report.quantified_bullets as f32 / report.bullet_count as f32) * 100.0).round() as u32
    } else {
        0
    };
    let verb_pct = if report.bullet_count > 0 {
        ((report.action_verb_bullets as f32 / report.bullet_count as f32) * 100.0).round() as u32
    } else {
        0
    };
    let jd_clear_entity = jd_input.clone();

    let inline_metric = |label: &'static str, value: String| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(TEXT_PRIMARY))
                    .child(value),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(color(TEXT_TERTIARY))
                    .whitespace_nowrap()
                    .child(label),
            )
    };

    let mut root = div()
        .p(px(18.0))
        .pb(px(32.0))
        .flex()
        .flex_col()
        .gap(px(18.0));

    // Section 1: Header + Overview Card (Score, Inline Metrics, Minimal Monochrome Bar Graph)
    let overview_card = tools_grouped_card()
        // Row 1: Overall ATS Score & Gauge (the only colored element in the ATS tab)
        .child(
            div()
                .w_full()
                .px(px(16.0))
                .py(px(14.0))
                .border_b_1()
                .border_color(color(SETTINGS_ROW_DIVIDER))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(32.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(color(score_col))
                                        .child(format!("{}", report.overall_score)),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child("/ 100"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(score_col))
                                .child(report.grade_label),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.0))
                        .rounded(radius_pill())
                        .bg(color(SETTINGS_TRACK_BG))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(
                                    (report.overall_score as f32 / 100.0).clamp(0.02, 1.0),
                                ))
                                .rounded(radius_pill())
                                .bg(color(score_col)),
                        ),
                ),
        )
        // Row 2: Borderless inline metrics
        .child(
            div()
                .w_full()
                .px(px(16.0))
                .py(px(12.0))
                .when(!report.categories.is_empty(), |d| {
                    d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                })
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(inline_metric("Words", format!("{}", report.word_count)))
                .child(inline_metric("Bullets", format!("{}", report.bullet_count)))
                .child(inline_metric("Quantified", format!("{quant_pct}%")))
                .child(inline_metric("Action Verbs", format!("{verb_pct}%"))),
        )
        // Row 3: Minimal monochrome horizontal bar graph of category scores
        .when(!report.categories.is_empty(), |card| {
            card.child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(13.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_TERTIARY))
                            .child("Category Scores"),
                    )
                    .children(report.categories.iter().map(|cat| {
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(122.0))
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(11.5))
                                    .text_color(color(TEXT_SECONDARY))
                                    .child(cat.name),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(3.5))
                                    .rounded(radius_pill())
                                    .bg(color(SETTINGS_TRACK_BG))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(
                                                (cat.score as f32 / 100.0).clamp(0.02, 1.0),
                                            ))
                                            .rounded(radius_pill())
                                            .bg(color(SETTINGS_BAR_FILL)),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(26.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_end()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(format!("{}", cat.score)),
                            )
                    })),
            )
        });

    root = root.child(
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(tools_section_heading(
                        "ATS Readiness",
                        Some(if report.has_job_description {
                            "Weighted with target job description"
                        } else {
                            "Simulated resume rubric"
                        }),
                    ))
                    .child(
                        div()
                            .id("ats-improve-ai-btn")
                            .h(px(30.0))
                            .px(px(12.0))
                            .rounded(radius_pill())
                            .bg(color(N50))
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(0xe2e2e2)))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_improve_ats_ai(w, cx);
                            })
                            .child(icon("sparkles", 12.0, color(0x0b0c0e)))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(0x0b0c0e))
                                    .child("Improve with AI"),
                            ),
                    ),
            )
            .child(overview_card),
    );

    // Section 2: Target Job Description (Settings-style input + monochrome keyword chips)
    let jd_card = tools_grouped_card()
        .child(
            div()
                .w_full()
                .px(px(14.0))
                .py(px(12.0))
                .child(
                    div()
                        .w_full()
                        .h(px(34.0))
                        .px(px(11.0))
                        .rounded(px(8.0))
                        .bg(color(SETTINGS_INPUT_BG))
                        .border_1()
                        .border_color(color(SETTINGS_INPUT_BORDER))
                        .flex()
                        .items_center()
                        .on_mouse_down(MouseButton::Left, {
                            let focus_input = jd_input.clone();
                            move |_, window, cx| {
                                cx.stop_propagation();
                                window.focus(&focus_input.focus_handle(cx));
                            }
                        })
                        .child(jd_input.clone()),
                ),
        )
        .when(!report.matched_keywords.is_empty(), |card| {
            card.child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(11.0))
                    .border_t_1()
                    .border_color(color(SETTINGS_ROW_DIVIDER))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_SECONDARY))
                            .child(format!("Matched ({})", report.matched_keywords.len())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(5.0))
                            .children(report.matched_keywords.iter().map(|kw| {
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(radius_pill())
                                    .bg(color(0x1b1d22))
                                    .border_1()
                                    .border_color(color(0x32353f))
                                    .text_size(px(11.0))
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(kw.clone())
                            })),
                    ),
            )
        })
        .when(!report.missing_keywords.is_empty(), |card| {
            card.child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(11.0))
                    .border_t_1()
                    .border_color(color(SETTINGS_ROW_DIVIDER))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_TERTIARY))
                            .child(format!("Missing ({})", report.missing_keywords.len())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(5.0))
                            .children(report.missing_keywords.iter().map(|kw| {
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(radius_pill())
                                    .bg(color(SETTINGS_INPUT_BG))
                                    .border_1()
                                    .border_color(color(SETTINGS_CARD_BORDER))
                                    .text_size(px(11.0))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(kw.clone())
                            })),
                    ),
            )
        });

    root = root.child(
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(tools_section_heading(
                        "Target Job Description",
                        Some("Paste a JD or keywords to score relevance"),
                    ))
                    .when(report.has_job_description, |d| {
                        d.child(
                            div()
                                .id("ats-clear-jd-btn")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(radius_pill())
                                .bg(color(N800))
                                .border_1()
                                .border_color(color(BORDER_DIVIDER))
                                .flex_shrink_0()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N700)))
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    jd_clear_entity.update(cx, |ti, cx| ti.clear(cx));
                                })
                                .text_size(px(11.5))
                                .text_color(color(TEXT_SECONDARY))
                                .child("Clear"),
                        )
                    }),
            )
            .child(jd_card),
    );

    // Section 3: Recommendations
    if !report.top_suggestions.is_empty() {
        let last_tip = report.top_suggestions.len() - 1;
        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(tools_section_heading("Recommendations", None))
                .child(tools_grouped_card().children(
                    report.top_suggestions.iter().enumerate().map(|(idx, tip)| {
                        div()
                            .w_full()
                            .min_w_0()
                            .px(px(14.0))
                            .py(px(10.5))
                            .when(idx < last_tip, |d| {
                                d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                            })
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .pt(px(1.0))
                                    .text_size(px(12.0))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child("•"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(color(TEXT_SECONDARY))
                                    .child(tip.clone()),
                            )
                    }),
                )),
        );
    }

    // Section 4: Monochrome Category Breakdown Cards
    if !report.categories.is_empty() {
        let mut breakdown = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(tools_section_heading(
                "Breakdown",
                Some("Checks evaluated per ATS rubric category"),
            ));

        for cat in &report.categories {
            let last_chk = cat.checks.len().saturating_sub(1);
            let cat_card = tools_grouped_card()
                .child(
                    div()
                        .w_full()
                        .px(px(14.0))
                        .py(px(11.0))
                        .when(!cat.checks.is_empty(), |d| {
                            d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(cat.name),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .whitespace_nowrap()
                                        .child(format!("{}% weight", cat.weight_percent)),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TEXT_PRIMARY))
                                .child(format!("{}/100", cat.score)),
                        ),
                )
                .children(cat.checks.iter().enumerate().map(|(idx, chk)| {
                    let (icon_name, icon_col, badge_label, badge_col) = match chk.severity {
                        AtsSeverity::Pass => ("check", TEXT_PRIMARY, "Pass", TEXT_TERTIARY),
                        AtsSeverity::Warn => ("warning", TEXT_SECONDARY, "Warn", TEXT_SECONDARY),
                        AtsSeverity::Fail => ("close", TEXT_TERTIARY, "Fix", TEXT_PRIMARY),
                    };
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(14.0))
                        .py(px(10.0))
                        .when(idx < last_chk, |d| {
                            d.border_b_1().border_color(color(SETTINGS_ROW_DIVIDER))
                        })
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(8.0))
                                .child(div().pt(px(2.0)).child(icon(icon_name, 12.0, color(icon_col))))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.5))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child(chk.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(color(TEXT_TERTIARY))
                                                .child(chk.detail.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .pt(px(1.0))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(badge_col))
                                .child(badge_label),
                        )
                }));
            breakdown = breakdown.child(cat_card);
        }

        root = root.child(breakdown);
    }

    root
}

fn phase_badge_color(phase: AiRequestPhase) -> u32 {
    match phase {
        AiRequestPhase::Completed => ACCENT_SUCCESS,
        AiRequestPhase::Failed => ACCENT_ERROR,
        AiRequestPhase::Cancelled => ACCENT_WARNING,
        AiRequestPhase::Streaming => 0x5ea2ff,
        AiRequestPhase::Thinking | AiRequestPhase::WaitingHeaders => ACCENT_WARNING,
        AiRequestPhase::Connecting | AiRequestPhase::Sending => TEXT_SECONDARY,
    }
}

fn fmt_ms_opt(ms: Option<u64>) -> String {
    match ms {
        Some(v) if v >= 1000 => format!("{:.2}s", v as f32 / 1000.0),
        Some(v) => format!("{v}ms"),
        None => "—".to_string(),
    }
}

fn fmt_ms_val(v: u64) -> String {
    if v >= 1000 {
        format!("{:.2}s", v as f32 / 1000.0)
    } else {
        format!("{v}ms")
    }
}

#[allow(clippy::too_many_arguments)]
fn render_ai_debug(
    state: &AiDebugViewState<'_>,
    on_test_stream: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_benchmark: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_copy_report: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_clear: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_select_trace: Rc<dyn Fn(u64, &mut gpui::Window, &mut gpui::App)>,
    on_toggle_raw: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    on_use_model: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>,
    on_stop: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
) -> Div {
    let selected = state
        .selected_id
        .and_then(|id| state.traces.iter().find(|t| t.id == id))
        .or_else(|| state.traces.first());

    let any_active = state.traces.iter().any(|t| t.phase.is_active()) || state.test_busy;

    div()
        .w_full()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Header + active target summary
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("AI Stream Debugger"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(format!(
                                            "{} · {}",
                                            state.active_provider_label, state.active_model
                                        )),
                                ),
                        )
                        .when(any_active, |d| {
                            let on_stop = on_stop.clone();
                            d.child(
                                div()
                                    .id("ai-dbg-stop-btn")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(radius_pill())
                                    .bg(color_alpha(0xff3d2f22))
                                    .border_1()
                                    .border_color(color(ACCENT_ERROR))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        on_stop(w, cx);
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(ACCENT_ERROR))
                                    .child(format!(
                                        "Stop · {:.1}s",
                                        state.live_elapsed_ms as f32 / 1000.0
                                    )),
                            )
                        }),
                )
                // Action button strip
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(debug_action_btn(
                            "ai-dbg-test-btn",
                            if state.test_busy {
                                "Testing..."
                            } else {
                                "Test Stream"
                            },
                            true,
                            !state.test_busy,
                            on_test_stream,
                        ))
                        .child(debug_action_btn(
                            "ai-dbg-bench-btn",
                            if state.benchmark_busy {
                                "Benchmarking..."
                            } else {
                                "Benchmark Models"
                            },
                            false,
                            !state.benchmark_busy,
                            on_benchmark,
                        ))
                        .child(debug_action_btn(
                            "ai-dbg-copy-btn",
                            "Copy Report",
                            false,
                            selected.is_some(),
                            on_copy_report,
                        ))
                        .child(debug_action_btn(
                            "ai-dbg-clear-btn",
                            "Clear",
                            false,
                            !state.traces.is_empty() || !state.benchmarks.is_empty(),
                            on_clear,
                        )),
                ),
        )
        // Benchmark Results Table
        .when(!state.benchmarks.is_empty(), |col| {
            col.child(
                div()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(color(BG_PANEL))
                    .border_1()
                    .border_color(color(BORDER_DIVIDER))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(TEXT_PRIMARY))
                                    .child("Model Latency Benchmark (8s probe)"),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child("Click Use to switch"),
                            ),
                    )
                    .children(state.benchmarks.iter().enumerate().map(|(i, row)| {
                        let is_current = row.model == state.active_model;
                        let badge_col = if row.ok { ACCENT_SUCCESS } else { ACCENT_ERROR };
                        let status_text = match row.http_status {
                            Some(st) => format!("HTTP {st}"),
                            None => if row.ok { "OK".to_string() } else { "TIMEOUT".to_string() },
                        };
                        let use_cb = on_use_model.clone();
                        let model_id = row.model.clone();
                        div()
                            .id(("ai-dbg-bench-row", i))
                            .w_full()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(color(if is_current { N800 } else { BG_APP }))
                            .border_1()
                            .border_color(color(BORDER_DIVIDER))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .size(px(6.0))
                                                    .flex_shrink_0()
                                                    .rounded(radius_pill())
                                                    .bg(color(badge_col)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color(TEXT_PRIMARY))
                                                    .overflow_hidden()
                                                    .child(row.model.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(color(badge_col))
                                                    .child(status_text),
                                            )
                                            .child(
                                                div()
                                                    .id(("ai-dbg-use-model", i))
                                                    .px(px(8.0))
                                                    .py(px(2.0))
                                                    .rounded(radius_pill())
                                                    .bg(color(if is_current { N700 } else { N50 }))
                                                    .cursor_pointer()
                                                    .when(!is_current, |d| {
                                                        d.hover(|s| s.bg(color(0xe2e2e2)))
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            use_cb(model_id.clone(), w, cx);
                                                        },
                                                    )
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(color(if is_current {
                                                        TEXT_SECONDARY
                                                    } else {
                                                        BG_APP
                                                    }))
                                                    .child(if is_current { "Active" } else { "Use" }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(format!(
                                        "Headers {} · TTFT {} · Total {} · {} chars",
                                        fmt_ms_opt(row.headers_ms),
                                        fmt_ms_opt(row.ttft_ms),
                                        fmt_ms_val(row.total_ms),
                                        row.chars,
                                    )),
                            )
                            .when_some(row.error.as_ref(), |d, err| {
                                let short = if err.len() > 110 {
                                    let mut end = 110;
                                    while !err.is_char_boundary(end) {
                                        end -= 1;
                                    }
                                    format!("{}...", &err[..end])
                                } else {
                                    err.clone()
                                };
                                d.child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(color(ACCENT_ERROR))
                                        .child(short),
                                )
                            })
                    })),
            )
        })
        // Selected Trace Card
        .child(if let Some(tr) = selected {
            let phase_col = phase_badge_color(tr.phase);
            let total_ref = tr
                .total_ms
                .unwrap_or_else(|| if tr.phase.is_active() { state.live_elapsed_ms } else { 1 })
                .max(1) as f32;
            let connect_ms = tr.connect_ms.unwrap_or(0);
            let send_dur = tr.send_ms.unwrap_or(connect_ms).saturating_sub(connect_ms);
            let hdr_dur = tr
                .headers_ms
                .unwrap_or(tr.send_ms.unwrap_or(0))
                .saturating_sub(tr.send_ms.unwrap_or(0));
            let ttft_dur = tr
                .ttft_ms
                .unwrap_or(tr.headers_ms.unwrap_or(0))
                .saturating_sub(tr.headers_ms.unwrap_or(0));
            let stream_dur = (total_ref as u64).saturating_sub(tr.ttft_ms.unwrap_or(total_ref as u64));

            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .flex()
                .flex_col()
                .gap(px(10.0))
                // Top row: Phase badge + model + HTTP status
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded(radius_pill())
                                        .bg(color(N800))
                                        .border_1()
                                        .border_color(color(phase_col))
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(phase_col))
                                        .child(tr.phase.label()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(format!("#{} · {}", tr.id, tr.source)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(format!(
                                    "{} · {} · {}",
                                    tr.timestamp,
                                    tr.http_protocol,
                                    tr.http_status
                                        .map(|s| format!("HTTP {s}"))
                                        .unwrap_or_else(|| "—".to_string())
                                )),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(color(TEXT_SECONDARY))
                        .child(format!(
                            "{} ({} reasoning)",
                            tr.model,
                            tr.reasoning_level.label()
                        )),
                )
                // Segmented waterfall bar
                .child(
                    div()
                        .w_full()
                        .h(px(8.0))
                        .rounded(radius_pill())
                        .bg(color(N800))
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .when(connect_ms > 0, |d| {
                            d.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((connect_ms as f32 / total_ref).clamp(0.02, 1.0)))
                                    .bg(color(0x6b7280)),
                            )
                        })
                        .when(send_dur > 0, |d| {
                            d.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((send_dur as f32 / total_ref).clamp(0.02, 1.0)))
                                    .bg(color(0x9ca3af)),
                            )
                        })
                        .when(hdr_dur > 0, |d| {
                            d.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((hdr_dur as f32 / total_ref).clamp(0.02, 1.0)))
                                    .bg(color(ACCENT_WARNING)),
                            )
                        })
                        .when(ttft_dur > 0, |d| {
                            d.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((ttft_dur as f32 / total_ref).clamp(0.02, 1.0)))
                                    .bg(color(0xa855f7)),
                            )
                        })
                        .when(stream_dur > 0 && tr.ttft_ms.is_some(), |d| {
                            d.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((stream_dur as f32 / total_ref).clamp(0.02, 1.0)))
                                    .bg(color(ACCENT_SUCCESS)),
                            )
                        }),
                )
                // Timing KPI grid
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(debug_kpi("Connect", fmt_ms_opt(tr.connect_ms), 0x6b7280))
                        .child(debug_kpi("Headers", fmt_ms_opt(tr.headers_ms), ACCENT_WARNING))
                        .child(debug_kpi("TTFT", fmt_ms_opt(tr.ttft_ms), 0xa855f7))
                        .child(debug_kpi(
                            "Total",
                            fmt_ms_val(tr.total_ms.unwrap_or(state.live_elapsed_ms)),
                            ACCENT_SUCCESS,
                        ))
                        .child(debug_kpi(
                            "Speed",
                            if tr.chars_per_sec >= 1.0 {
                                format!("{:.0} c/s", tr.chars_per_sec)
                            } else {
                                "—".to_string()
                            },
                            TEXT_SECONDARY,
                        ))
                        .child(debug_kpi(
                            "SSE",
                            format!("{} ev · {} B", tr.sse_events_received, tr.raw_bytes_received),
                            TEXT_SECONDARY,
                        )),
                )
                // Error box if failed
                .when_some(tr.error.as_ref(), |d, err| {
                    d.child(
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(color_alpha(0xff3d2f1a))
                            .border_1()
                            .border_color(color(ACCENT_ERROR))
                            .text_size(px(11.0))
                            .text_color(color(ACCENT_ERROR))
                            .child(err.clone()),
                    )
                })
                // Live stream preview
                .when(!tr.stream_preview.is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(format!(
                                        "Stream Preview ({} chars{})",
                                        tr.output_chars,
                                        tr.hunks_produced
                                            .map(|h| format!(" · {h} diff hunk(s)"))
                                            .unwrap_or_default()
                                    )),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .p(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(color(BG_APP))
                                    .border_1()
                                    .border_color(color(BORDER_DIVIDER))
                                    .text_size(px(10.5))
                                    .text_color(color(TEXT_SECONDARY))
                                    .child(tr.stream_preview.clone()),
                            ),
                    )
                })
                // Wire event timeline
                .when(!tr.chunk_log.is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(TEXT_TERTIARY))
                                    .child("Wire Event Timeline"),
                            )
                            .children(tr.chunk_log.iter().take(18).map(|ev| {
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(8.0))
                                    .text_size(px(10.5))
                                    .child(
                                        div()
                                            .w(px(52.0))
                                            .flex_shrink_0()
                                            .text_color(color(TEXT_TERTIARY))
                                            .child(format!("+{}ms", ev.at_ms)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(color(TEXT_SECONDARY))
                                            .child(ev.summary.clone()),
                                    )
                            })),
                    )
                })
                // Collapsible sanitized payload & raw wire inspector
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("ai-dbg-toggle-raw")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    on_toggle_raw(w, cx);
                                })
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_SECONDARY))
                                        .child(if state.show_raw {
                                            "▾ Hide Payload & Raw Wire Output"
                                        } else {
                                            "▸ Inspect Payload & Raw Wire Output"
                                        }),
                                ),
                        )
                        .when(state.show_raw, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .p(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(color(BG_APP))
                                    .border_1()
                                    .border_color(color(BORDER_DIVIDER))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(color(TEXT_TERTIARY))
                                            .child(format!("Endpoint: {}", tr.endpoint_url)),
                                    )
                                    .when(!tr.request_payload_sanitized.is_empty(), |c| {
                                        let snip = tr.request_payload_sanitized.chars().take(900).collect::<String>();
                                        c.child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(color(TEXT_SECONDARY))
                                                .child(snip),
                                        )
                                    })
                                    .when(!tr.raw_response_excerpt.is_empty(), |c| {
                                        let snip = tr.raw_response_excerpt.chars().take(900).collect::<String>();
                                        c.child(
                                            div()
                                                .pt(px(4.0))
                                                .border_t_1()
                                                .border_color(color(BORDER_DIVIDER))
                                                .text_size(px(10.0))
                                                .text_color(color(TEXT_TERTIARY))
                                                .child(snip),
                                        )
                                    }),
                            )
                        }),
                )
        } else {
            div()
                .w_full()
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(color(BG_PANEL))
                .border_1()
                .border_color(color(BORDER_DIVIDER))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(icon("sparkles", 18.0, color(TEXT_TERTIARY)))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child("No AI requests captured yet"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(color(TEXT_TERTIARY))
                        .child("Click Test Stream, Benchmark Models, or send a prompt from the editor dock to inspect live SSE timing."),
                )
        })
        // Recent traces list
        .when(state.traces.len() > 1, |col| {
            col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(TEXT_TERTIARY))
                            .child("Recent Traces"),
                    )
                    .children(state.traces.iter().enumerate().map(|(i, tr)| {
                        let is_sel = selected.is_some_and(|s| s.id == tr.id);
                        let p_col = phase_badge_color(tr.phase);
                        let cb = on_select_trace.clone();
                        let tid = tr.id;
                        div()
                            .id(("ai-dbg-trace-row", i))
                            .w_full()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(color(if is_sel { N800 } else { BG_PANEL }))
                            .border_1()
                            .border_color(color(if is_sel { N600 } else { BORDER_DIVIDER }))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cb(tid, w, cx);
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .flex_shrink_0()
                                            .rounded(radius_pill())
                                            .bg(color(p_col)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(color(TEXT_PRIMARY))
                                            .child(format!("#{} {}", tr.id, tr.model)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(color(TEXT_TERTIARY))
                                    .flex_shrink_0()
                                    .child(format!(
                                        "{} · {}",
                                        tr.phase.label(),
                                        fmt_ms_opt(tr.ttft_ms.or(tr.total_ms))
                                    )),
                            )
                    })),
            )
        })
}

fn debug_action_btn(
    id: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    on_click: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(radius_pill())
        .bg(color(if primary { N50 } else { N800 }))
        .when(!primary, |d| d.border_1().border_color(color(BORDER_DIVIDER)))
        .when(!enabled, |d| d.opacity(0.45))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(color(if primary { 0xe2e2e2 } else { N700 })))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    on_click(w, cx);
                })
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(if primary { BG_APP } else { TEXT_PRIMARY }))
        .child(label)
}

fn debug_kpi(label: &'static str, value: String, accent: u32) -> Div {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .bg(color(BG_APP))
        .border_1()
        .border_color(color(BORDER_DIVIDER))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(
            div()
                .text_size(px(9.5))
                .text_color(color(accent))
                .child(label),
        )
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(TEXT_PRIMARY))
                .child(value),
        )
}
