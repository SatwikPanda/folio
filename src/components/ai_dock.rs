use std::rc::Rc;

use gpui::{App, Div, Entity, Focusable, FontWeight, MouseButton, Window, div, prelude::*, px};

use crate::components::text_input::TextInput;
use crate::models::{ChatMessage, ChatRole};
use crate::ui::anim;
use crate::ui::assets::icon;
use crate::ui::smooth_scroll::{SmoothScrollHandle, smooth_scroll_y};
use crate::ui::theme::{
    ACCENT_ERROR, ACCENT_SUCCESS, ACCENT_WARNING, BG_APP, BG_CODE, BG_PANEL, BORDER_DIVIDER, N50,
    N600, N700, N800, N900, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, color, color_alpha,
    dock_shadow, menu_shadow, radius_pill,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiDockPopover {
    ToolsMenu,
    ModelPicker,
}

#[derive(Debug, Clone)]
pub struct AiModelOption {
    pub id: String,
    pub hint: String,
}

#[derive(Clone)]
pub struct AiComposerState {
    pub active_file: String,
    pub selection_lines: Option<(usize, usize)>,
    pub diagnostics_count: usize,
    pub attach_file: bool,
    pub attach_diagnostics: bool,
    pub fast_mode: bool,
    pub popover: Option<AiDockPopover>,
    pub model_badge: String,
    pub active_model_id: String,
    pub model_options: Vec<AiModelOption>,
    pub has_api_key: bool,
    pub is_busy: bool,
    pub live_status_text: Option<String>,
    pub telemetry_pill: Option<String>,
    pub slow_warning: bool,
    pub has_error: bool,
}

pub struct AiDockActions {
    pub on_submit_prompt: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_stop: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_popover: Rc<dyn Fn(AiDockPopover, &mut Window, &mut App)>,
    pub on_close_popover: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_fast_mode: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_attach_file: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_attach_diagnostics: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_quick_prompt: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_select_model: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_refresh_models: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_settings: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_debug: Rc<dyn Fn(&mut Window, &mut App)>,
}

/// Floating bottom OpenAI ChatGPT-inspired AI composer rendered over the LaTeX code editor.
pub fn render_floating_ai_dock(
    input: &Entity<TextInput>,
    state: &AiComposerState,
    actions: AiDockActions,
    window: &Window,
    cx: &App,
) -> Div {
    let input_focus = input.focus_handle(cx);
    let is_focused = input_focus.is_focused(window);
    let has_text = !input.read(cx).text().trim().is_empty();

    div()
        .relative()
        .w_full()
        .max_w(px(640.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        // Popovers anchored cleanly above the composer card.
        .when_some(state.popover, |col, pop| {
            col.child(render_composer_popover(pop, state, &actions))
        })
        // Live streaming status bar directly above the composer when active or warning.
        .when(state.popover.is_none() && state.is_busy, |col| {
            let on_debug = actions.on_open_ai_debug.clone();
            let on_stop = actions.on_stop.clone();
            let status_txt = state
                .live_status_text
                .clone()
                .unwrap_or_else(|| "Connecting... 0.0s".to_string());
            let accent = if state.slow_warning {
                ACCENT_WARNING
            } else {
                TEXT_SECONDARY
            };
            col.child(
                div()
                    .w_full()
                    .max_w(px(616.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(radius_pill())
                    .bg(color(BG_APP))
                    .border_1()
                    .border_color(color(if state.slow_warning {
                        ACCENT_WARNING
                    } else {
                        BORDER_DIVIDER
                    }))
                    .shadow(menu_shadow())
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .min_w_0()
                            .child(
                                div()
                                    .size(px(6.0))
                                    .flex_shrink_0()
                                    .rounded(radius_pill())
                                    .bg(color(if state.slow_warning {
                                        ACCENT_WARNING
                                    } else {
                                        0x5ea2ff
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(color(accent))
                                    .overflow_hidden()
                                    .child(status_txt),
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
                                    .id("ai-stream-dbg-btn")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(radius_pill())
                                    .bg(color(BG_PANEL))
                                    .border_1()
                                    .border_color(color(BORDER_DIVIDER))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(N800)))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_debug(w, cx);
                                    })
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_SECONDARY))
                                    .child("Debug"),
                            )
                            .child(
                                div()
                                    .id("ai-dock-stop-pill")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(radius_pill())
                                    .bg(color(N800))
                                    .border_1()
                                    .border_color(color(BORDER_DIVIDER))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(N700)))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_stop(w, cx);
                                    })
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(TEXT_PRIMARY))
                                    .child("Stop"),
                            ),
                    ),
            )
        })
        // Main elevated ChatGPT-style composer card
        .child(render_composer_card(
            "dock",
            input,
            input_focus,
            is_focused,
            has_text,
            state,
            &actions,
        ))
}

fn render_composer_card(
    id_prefix: &'static str,
    input: &Entity<TextInput>,
    input_focus: gpui::FocusHandle,
    is_focused: bool,
    has_text: bool,
    state: &AiComposerState,
    actions: &AiDockActions,
) -> Div {
    let focus_outer = input_focus.clone();
    let on_toggle_tools = actions.on_toggle_popover.clone();
    let on_toggle_models = actions.on_toggle_popover.clone();
    let on_toggle_fast = actions.on_toggle_fast_mode.clone();
    let on_toggle_file = actions.on_toggle_attach_file.clone();
    let on_toggle_diag = actions.on_toggle_attach_diagnostics.clone();
    let on_submit = actions.on_submit_prompt.clone();
    let on_stop = actions.on_stop.clone();
    let on_debug = actions.on_open_ai_debug.clone();
    let on_settings = actions.on_open_ai_settings.clone();

    let show_chips = (state.attach_file && !state.active_file.is_empty())
        || state.selection_lines.is_some()
        || (state.attach_diagnostics && state.diagnostics_count > 0);

    let has_api_key = state.has_api_key;
    let is_busy = state.is_busy;
    let send_enabled = is_busy || has_text;
    let model_label = if has_api_key {
        state.model_badge.clone()
    } else {
        "Configure AI".to_string()
    };

    div()
        .w_full()
        .rounded(px(24.0))
        .bg(color(BG_APP))
        .border_1()
        .border_color(color(if is_focused {
            N600
        } else {
            BORDER_DIVIDER
        }))
        .shadow(dock_shadow())
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.focus(&focus_outer);
        })
        .on_mouse_up(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_scroll_wheel(|_, _, cx| {
            cx.stop_propagation();
        })
        .px(px(14.0))
        .pt(px(11.0))
        .pb(px(10.0))
        .flex()
        .flex_col()
        .gap(px(9.0))
        // Context attachment chips row
        .when(show_chips, |d| {
            d.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .when(state.attach_file && !state.active_file.is_empty(), |row| {
                        let on_tf = on_toggle_file.clone();
                        row.child(
                            div()
                                .id((id_prefix, 101u64))
                                .h(px(22.0))
                                .pl(px(8.0))
                                .pr(px(6.0))
                                .rounded(radius_pill())
                                .bg(color(BG_PANEL))
                                .border_1()
                                .border_color(color(BORDER_DIVIDER))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N800)))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_tf(w, cx);
                                })
                                .child(icon("file_tex", 11.0, color(TEXT_SECONDARY)))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(color(TEXT_SECONDARY))
                                        .child(state.active_file.clone()),
                                )
                                .child(icon("close", 9.0, color(TEXT_TERTIARY))),
                        )
                    })
                    .when_some(state.selection_lines, |row, (s_line, e_line)| {
                        row.child(
                            div()
                                .h(px(22.0))
                                .px(px(8.0))
                                .rounded(radius_pill())
                                .bg(color(N800))
                                .border_1()
                                .border_color(color(N600))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(icon("sparkles", 10.0, color(TEXT_PRIMARY)))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(if s_line == e_line {
                                            format!("Line {s_line}")
                                        } else {
                                            format!("Lines {s_line}–{e_line}")
                                        }),
                                ),
                        )
                    })
                    .when(state.attach_diagnostics && state.diagnostics_count > 0, |row| {
                        let on_td = on_toggle_diag.clone();
                        row.child(
                            div()
                                .id((id_prefix, 102u64))
                                .h(px(22.0))
                                .pl(px(8.0))
                                .pr(px(6.0))
                                .rounded(radius_pill())
                                .bg(color_alpha(0xe5a93c1c))
                                .border_1()
                                .border_color(color(ACCENT_WARNING))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_td(w, cx);
                                })
                                .child(icon("warning", 10.0, color(ACCENT_WARNING)))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(color(ACCENT_WARNING))
                                        .child(format!("{} diag", state.diagnostics_count)),
                                )
                                .child(icon("close", 9.0, color(ACCENT_WARNING))),
                        )
                    }),
            )
        })
        // Prompt input row
        .child(
            div()
                .w_full()
                .px(px(4.0))
                .py(px(2.0))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.focus(&input_focus);
                })
                .child(input.clone()),
        )
        // Bottom ChatGPT-style action bar
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                // Left controls: +, Fast/Reason toggle, Model Switcher
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .child(
                            div()
                                .id((id_prefix, 1u64))
                                .size(px(30.0))
                                .flex_shrink_0()
                                .rounded(radius_pill())
                                .bg(color(if state.popover == Some(AiDockPopover::ToolsMenu) {
                                    N700
                                } else {
                                    BG_PANEL
                                }))
                                .border_1()
                                .border_color(color(BORDER_DIVIDER))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N700)))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_toggle_tools(AiDockPopover::ToolsMenu, w, cx);
                                })
                                .child(icon("plus", 15.0, color(TEXT_PRIMARY))),
                        )
                        // Fast / Reason pill toggle
                        .child(
                            div()
                                .id((id_prefix, 2u64))
                                .h(px(28.0))
                                .px(px(10.0))
                                .flex_shrink_0()
                                .rounded(radius_pill())
                                .bg(color(if state.fast_mode { BG_PANEL } else { N800 }))
                                .border_1()
                                .border_color(color(if state.fast_mode {
                                    BORDER_DIVIDER
                                } else {
                                    N600
                                }))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N800)))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_toggle_fast(w, cx);
                                })
                                .child(icon(
                                    if state.fast_mode {
                                        "sparkles"
                                    } else {
                                        "waveform"
                                    },
                                    11.5,
                                    color(if state.fast_mode {
                                        ACCENT_SUCCESS
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                                ))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(if state.fast_mode {
                                            TEXT_SECONDARY
                                        } else {
                                            TEXT_PRIMARY
                                        }))
                                        .child(if state.fast_mode { "Fast" } else { "Reason" }),
                                ),
                        )
                        // Clickable Model Switcher pill
                        .child(
                            div()
                                .id((id_prefix, 3u64))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(radius_pill())
                                .bg(color(if state.popover == Some(AiDockPopover::ModelPicker) {
                                    N800
                                } else {
                                    BG_PANEL
                                }))
                                .border_1()
                                .border_color(color(BORDER_DIVIDER))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .min_w_0()
                                .hover(|s| s.bg(color(N800)))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    if has_api_key {
                                        on_toggle_models(AiDockPopover::ModelPicker, w, cx);
                                    } else {
                                        on_settings(w, cx);
                                    }
                                })
                                .child(icon(
                                    if state.has_api_key { "sparkles" } else { "lock" },
                                    11.0,
                                    color(if state.has_api_key {
                                        TEXT_SECONDARY
                                    } else {
                                        ACCENT_WARNING
                                    }),
                                ))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(color(if state.has_api_key {
                                            TEXT_SECONDARY
                                        } else {
                                            ACCENT_WARNING
                                        }))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(model_label),
                                )
                                .when(state.has_api_key, |d| {
                                    d.child(icon("chevron_down", 11.0, color(TEXT_TERTIARY)))
                                }),
                        ),
                )
                // Right controls: Telemetry pill + Circular Send / Stop button
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .flex_shrink_0()
                        .when_some(state.telemetry_pill.as_ref(), |d, pill| {
                            let pill_col = if state.has_error {
                                ACCENT_ERROR
                            } else if state.slow_warning {
                                ACCENT_WARNING
                            } else {
                                TEXT_TERTIARY
                            };
                            d.child(
                                div()
                                    .id((id_prefix, 4u64))
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(radius_pill())
                                    .bg(color(BG_PANEL))
                                    .border_1()
                                    .border_color(color(if state.has_error {
                                        ACCENT_ERROR
                                    } else {
                                        BORDER_DIVIDER
                                    }))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(N800)))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_debug(w, cx);
                                    })
                                    .text_size(px(10.5))
                                    .text_color(color(pill_col))
                                    .whitespace_nowrap()
                                    .child(pill.clone()),
                            )
                        })
                        .child(
                            div()
                                .id((id_prefix, 5u64))
                                .size(px(32.0))
                                .rounded(radius_pill())
                                .bg(color(if state.is_busy || has_text {
                                    N50
                                } else {
                                    N700
                                }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(send_enabled, |d| {
                                    d.cursor_pointer()
                                        .hover(|s| s.bg(color(0xe2e2e2)))
                                        .active(|s| s.opacity(0.78))
                                })
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    if is_busy {
                                        on_stop(w, cx);
                                    } else if has_text {
                                        on_submit(w, cx);
                                    }
                                })
                                .child(if state.is_busy {
                                    // Crisp ChatGPT-style dark rounded square Stop icon
                                    div()
                                        .size(px(11.0))
                                        .rounded(px(2.5))
                                        .bg(color(N900))
                                        .into_any_element()
                                } else {
                                    icon(
                                        "arrow_up",
                                        16.0,
                                        color(if has_text { N900 } else { TEXT_TERTIARY }),
                                    )
                                    .into_any_element()
                                }),
                        ),
                ),
        )
}

fn render_composer_popover(
    popover: AiDockPopover,
    state: &AiComposerState,
    actions: &AiDockActions,
) -> Div {
    let on_close = actions.on_close_popover.clone();

    match popover {
        AiDockPopover::ToolsMenu => {
            let on_tf = actions.on_toggle_attach_file.clone();
            let on_td = actions.on_toggle_attach_diagnostics.clone();
            let on_qp1 = actions.on_quick_prompt.clone();
            let on_qp2 = actions.on_quick_prompt.clone();
            let on_qp3 = actions.on_quick_prompt.clone();
            let on_qp4 = actions.on_quick_prompt.clone();
            let on_dbg = actions.on_open_ai_debug.clone();

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_start()
                .child(
                    div()
                        .w(px(268.0))
                        .p(px(8.0))
                        .rounded(px(16.0))
                        .bg(color(BG_APP))
                        .border_1()
                        .border_color(color(BORDER_DIVIDER))
                        .shadow(menu_shadow())
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(popover_section_label("Context"))
                        .child(popover_toggle_row(
                            "pop-ctx-file",
                            "file_tex",
                            &format!("Include {}", state.active_file),
                            state.attach_file,
                            on_tf,
                        ))
                        .child(popover_toggle_row(
                            "pop-ctx-diag",
                            "warning",
                            &format!("Include diagnostics ({})", state.diagnostics_count),
                            state.attach_diagnostics,
                            on_td,
                        ))
                        .child(div().my(px(4.0)).h(px(1.0)).bg(color(BORDER_DIVIDER)))
                        .child(popover_section_label("Quick Prompts"))
                        .child(popover_action_row(
                            "pop-qp-fix",
                            "error",
                            "Fix LaTeX errors",
                            Rc::new(move |w, cx| {
                                on_qp1("Fix all LaTeX compilation errors and warnings with minimal edits.".to_string(), w, cx);
                            }),
                        ))
                        .child(popover_action_row(
                            "pop-qp-polish",
                            "pencil",
                            "Polish prose & clarity",
                            Rc::new(move |w, cx| {
                                on_qp2("Polish the writing for clarity, conciseness, and professional tone without changing facts.".to_string(), w, cx);
                            }),
                        ))
                        .child(popover_action_row(
                            "pop-qp-ats",
                            "sparkles",
                            "Improve ATS & impact",
                            Rc::new(move |w, cx| {
                                on_qp3("Rewrite weak bullets to start with strong action verbs and clear quantified impact for ATS.".to_string(), w, cx);
                            }),
                        ))
                        .child(popover_action_row(
                            "pop-qp-explain",
                            "info",
                            "Explain selection",
                            Rc::new(move |w, cx| {
                                on_qp4("Briefly explain what the selected or active section does and flag any issues.".to_string(), w, cx);
                            }),
                        ))
                        .child(div().my(px(4.0)).h(px(1.0)).bg(color(BORDER_DIVIDER)))
                        .child(popover_action_row(
                            "pop-open-dbg",
                            "waveform",
                            "Open AI Stream Debugger",
                            Rc::new(move |w, cx| {
                                on_close(w, cx);
                                on_dbg(w, cx);
                            }),
                        )),
                )
        }
        AiDockPopover::ModelPicker => {
            let on_sel = actions.on_select_model.clone();
            let on_ref = actions.on_refresh_models.clone();
            let on_set = actions.on_open_ai_settings.clone();
            let on_close2 = actions.on_close_popover.clone();

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_start()
                .child(
                    div()
                        .ml(px(88.0))
                        .w(px(292.0))
                        .p(px(8.0))
                        .rounded(px(16.0))
                        .bg(color(BG_APP))
                        .border_1()
                        .border_color(color(BORDER_DIVIDER))
                        .shadow(menu_shadow())
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(popover_section_label("Select Model"))
                        .children(state.model_options.iter().enumerate().take(6).map(|(i, opt)| {
                            let is_active = opt.id == state.active_model_id;
                            let cb = on_sel.clone();
                            let id_val = opt.id.clone();
                            let close_cb = actions.on_close_popover.clone();
                            div()
                                .id(("pop-model-opt", i))
                                .w_full()
                                .px(px(10.0))
                                .py(px(5.5))
                                .rounded(px(10.0))
                                .bg(color(if is_active { N800 } else { BG_APP }))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(N800)))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    cb(id_val.clone(), w, cx);
                                    close_cb(w, cx);
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(if is_active {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(color(TEXT_PRIMARY))
                                                .overflow_hidden()
                                                .child(opt.id.clone()),
                                        )
                                        .when(!opt.hint.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(color(TEXT_TERTIARY))
                                                    .child(opt.hint.clone()),
                                            )
                                        }),
                                )
                                .when(is_active, |d| {
                                    d.child(icon("check", 13.0, color(ACCENT_SUCCESS)))
                                })
                        }))
                        .child(div().my(px(4.0)).h(px(1.0)).bg(color(BORDER_DIVIDER)))
                        .child(popover_action_row(
                            "pop-model-refresh",
                            "refresh",
                            "Refresh models",
                            on_ref,
                        ))
                        .child(popover_action_row(
                            "pop-model-settings",
                            "settings",
                            "Manage API keys & providers",
                            Rc::new(move |w, cx| {
                                on_close2(w, cx);
                                on_set(w, cx);
                            }),
                        )),
                )
        }
    }
}

fn popover_section_label(label: &'static str) -> Div {
    div()
        .px(px(10.0))
        .pt(px(4.0))
        .pb(px(3.0))
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(TEXT_TERTIARY))
        .child(label)
}

fn popover_toggle_row(
    id: &'static str,
    icon_name: &'static str,
    label: &str,
    checked: bool,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(10.0))
        .cursor_pointer()
        .hover(|s| s.bg(color(N800)))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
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
                .gap(px(8.0))
                .min_w_0()
                .child(icon(icon_name, 13.0, color(TEXT_SECONDARY)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(color(TEXT_PRIMARY))
                        .overflow_hidden()
                        .child(label.to_string()),
                ),
        )
        .child(
            div()
                .size(px(16.0))
                .flex_shrink_0()
                .rounded(px(5.0))
                .bg(color(if checked { N50 } else { BG_PANEL }))
                .border_1()
                .border_color(color(if checked { N50 } else { BORDER_DIVIDER }))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |d| d.child(icon("check", 11.0, color(N900)))),
        )
}

fn popover_action_row(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(10.0))
        .cursor_pointer()
        .hover(|s| s.bg(color(N800)))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(icon(icon_name, 13.0, color(TEXT_SECONDARY)))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(color(TEXT_PRIMARY))
                .child(label),
        )
}

pub struct ChatTabActions {
    pub on_review_paper: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_copy_message: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub dock: AiDockActions,
}

/// Center-pane full Chat Tab view with ChatGPT-style composer, live token streaming, and copy actions.
pub fn render_chat_tab_view(
    messages: &[ChatMessage],
    input: &Entity<TextInput>,
    composer_state: &AiComposerState,
    streaming_preview: &str,
    scroller: SmoothScrollHandle,
    actions: ChatTabActions,
    window: &Window,
    cx: &App,
) -> Div {
    let on_review = actions.on_review_paper;
    let on_copy = actions.on_copy_message;
    let input_focus = input.focus_handle(cx);
    let is_focused = input_focus.is_focused(window);
    let has_text = !input.read(cx).text().trim().is_empty();
    let badge_for_msgs = composer_state.model_badge.clone();

    div()
        .size_full()
        .bg(color(BG_CODE))
        .flex()
        .flex_col()
        .justify_between()
        .p(px(18.0))
        .gap(px(12.0))
        // Body: either empty "Ready when you are!" or message thread
        .child(if messages.is_empty() && !composer_state.is_busy {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child("Ready when you are!"),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(TEXT_SECONDARY))
                        .child(if composer_state.has_api_key {
                            format!("Connected to {}", badge_for_msgs)
                        } else {
                            "Configure your AI provider in Settings → Models to chat".to_string()
                        }),
                )
                .into_any_element()
        } else {
            smooth_scroll_y(
                "chat-messages-scroll",
                scroller,
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .children(messages.iter().enumerate().map(|(idx, m)| {
                        let is_user = m.role == ChatRole::User;
                        let assistant_label = badge_for_msgs.clone();
                        let copy_cb = on_copy.clone();
                        let copy_txt = m.content.clone();
                        let msg_div = div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .justify_start()
                            .when(is_user, |d| d.justify_end())
                            .child(
                                div()
                                    .max_w(px(620.0))
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .rounded(px(16.0))
                                    .bg(if is_user { color(N700) } else { color(BG_PANEL) })
                                    .border_1()
                                    .border_color(color(BORDER_DIVIDER))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .when(!is_user, |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(12.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(icon(
                                                            "sparkles",
                                                            12.0,
                                                            color(TEXT_SECONDARY),
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(color(TEXT_TERTIARY))
                                                                .child(assistant_label),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(("chat-copy-msg", idx))
                                                        .px(px(6.0))
                                                        .py(px(2.0))
                                                        .rounded(radius_pill())
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(color(N800)))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_, w, cx| {
                                                                copy_cb(copy_txt.clone(), w, cx);
                                                            },
                                                        )
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .child(icon(
                                                            "copy",
                                                            11.0,
                                                            color(TEXT_TERTIARY),
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_size(px(10.0))
                                                                .text_color(color(TEXT_TERTIARY))
                                                                .child("Copy"),
                                                        ),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .line_height(px(20.0))
                                            .text_color(color(TEXT_PRIMARY))
                                            .child(m.content.clone()),
                                    ),
                            );
                        anim::slide_up_fade(("chat-msg-anim", idx), 180, 8.0, msg_div)
                    }))
                    // Live streaming assistant bubble (never frozen "Thinking...")
                    .when(composer_state.is_busy, |d| {
                        let status = composer_state
                            .live_status_text
                            .clone()
                            .unwrap_or_else(|| "Connecting... 0.0s".to_string());
                        d.child(
                            div().w_full().flex().flex_row().justify_start().child(
                                div()
                                    .max_w(px(620.0))
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .rounded(px(16.0))
                                    .bg(color(BG_PANEL))
                                    .border_1()
                                    .border_color(color(BORDER_DIVIDER))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .child(icon("sparkles", 12.0, color(0x5ea2ff)))
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color(if composer_state.slow_warning {
                                                        ACCENT_WARNING
                                                    } else {
                                                        TEXT_SECONDARY
                                                    }))
                                                    .child(status),
                                            ),
                                    )
                                    .when(!streaming_preview.is_empty(), |b| {
                                        b.child(
                                            div()
                                                .text_size(px(13.5))
                                                .line_height(px(20.0))
                                                .text_color(color(TEXT_PRIMARY))
                                                .child(streaming_preview.to_string()),
                                        )
                                    }),
                            ),
                        )
                    }),
            )
            .flex_1()
            .into_any_element()
        })
        // Bottom composer + suggestion chip
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .when(messages.is_empty(), |d| {
                    let on_review = on_review.clone();
                    d.child(
                        div()
                            .id("review-paper-chip")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .py(px(8.0))
                            .rounded(radius_pill())
                            .bg(color(N800))
                            .border_1()
                            .border_color(color(BORDER_DIVIDER))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(N700)))
                            .active(|s| s.opacity(0.75))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_review(w, cx);
                            })
                            .child(icon("sparkles", 14.0, color(TEXT_PRIMARY)))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_PRIMARY))
                                    .child("Review paper"),
                            ),
                    )
                })
                .when_some(composer_state.popover, |col, pop| {
                    col.child(
                        div()
                            .w_full()
                            .max_w(px(640.0))
                            .child(render_composer_popover(pop, composer_state, &actions.dock)),
                    )
                })
                .child(
                    div().w_full().max_w(px(640.0)).child(render_composer_card(
                        "chat",
                        input,
                        input_focus,
                        is_focused,
                        has_text,
                        composer_state,
                        &actions.dock,
                    )),
                ),
        )
}
