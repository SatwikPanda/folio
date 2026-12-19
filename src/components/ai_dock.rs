use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Div, Entity, Focusable, FontWeight, HighlightStyle, MouseButton, StyledText, Window, div,
    img, prelude::*, px,
};

use crate::components::text_input::TextInput;
use crate::models::{AiProvider, ChatMessage, ChatRole, format_relative_time};
use crate::ui::anim;
use crate::ui::assets::{icon, provider_color_image};
use crate::ui::smooth_scroll::{SmoothScrollHandle, smooth_scroll_y};
use crate::ui::theme::{
    ACCENT_ERROR, ACCENT_WARNING, AI_ACCENT_BLUE, AI_ACCENT_FAST, AI_CODE_BG, AI_CODE_HEADER_BG,
    AI_COMPOSER_BG, AI_COMPOSER_BG_FOCUSED, AI_COMPOSER_BORDER, AI_COMPOSER_BORDER_FOCUSED,
    AI_DOCK_CARD_BG, AI_DOCK_CARD_BG_FOCUSED, AI_DOCK_CARD_BORDER, AI_DOCK_CARD_BORDER_FOCUSED,
    AI_DOCK_GHOST_HOVER, AI_DOCK_SEND_IDLE_BG, AI_DOCK_SEND_IDLE_HOVER, AI_DOCK_SEND_READY_BG,
    AI_DOCK_SEND_READY_FG, AI_DOCK_SEND_READY_HOVER, AI_DOCK_TRAY_BG, AI_DOCK_TRAY_BORDER,
    AI_DOCK_TRAY_HOVER, AI_INLINE_CODE_BG, AI_POPOVER_BG, AI_SURFACE_ACTIVE, AI_SURFACE_ELEVATED,
    AI_SURFACE_HOVER, BG_CODE, FONT_MONO, N50, SYNTAX_COMMAND, TEXT_PRIMARY, TEXT_SECONDARY,
    TEXT_TERTIARY, TOOLS_BG, TOOLS_BG_HOVER, TOOLS_TEXT, color, color_alpha, composer_shadow,
    popover_shadow, provider_accent_color, radius_pill,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiDockPopover {
    ToolsMenu,
    ModelPicker,
}

pub const MODEL_PICKER_ROW_HEIGHT_PX: f32 = 32.0;
pub const MODEL_PICKER_ROW_GAP_PX: f32 = 2.0;
pub const MODEL_PICKER_MAX_VISIBLE: usize = 5;

pub fn model_picker_list_height(model_count: usize) -> f32 {
    let visible = model_count.clamp(1, MODEL_PICKER_MAX_VISIBLE) as f32;
    visible * MODEL_PICKER_ROW_HEIGHT_PX + (visible - 1.0).max(0.0) * MODEL_PICKER_ROW_GAP_PX
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum VoiceInputState {
    #[default]
    Idle,
    Recording {
        elapsed_secs: f32,
        level: f32,
        gpu_ready: bool,
        live_transcribing: bool,
    },
    Transcribing,
}

#[derive(Debug, Clone)]
pub struct AiModelOption {
    pub id: String,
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
    pub provider: AiProvider,
    pub provider_label: &'static str,
    pub model_badge: String,
    pub active_model_id: String,
    pub model_options: Vec<AiModelOption>,
    pub model_picker_scroller: SmoothScrollHandle,
    pub has_api_key: bool,
    pub is_busy: bool,
    pub live_status_text: Option<String>,
    pub telemetry_pill: Option<String>,
    pub slow_warning: bool,
    pub has_error: bool,
    pub copied_key: Option<String>,
    pub voice_state: VoiceInputState,
    pub voice_active_here: bool,
}

pub struct AiDockActions {
    pub on_submit_prompt: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_stop: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_popover: Rc<dyn Fn(AiDockPopover, &mut Window, &mut App)>,
    pub on_close_popover: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_fast_mode: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_attach_file: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_attach_diagnostics: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_clear_selection: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_quick_prompt: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_select_provider: Rc<dyn Fn(AiProvider, &mut Window, &mut App)>,
    pub on_select_model: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_refresh_models: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_settings: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_debug: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_voice: Rc<dyn Fn(&mut Window, &mut App)>,
}

/// Floating bottom AI composer rendered over the LaTeX code editor.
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
        .max_w(px(680.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        // Popovers anchored cleanly above the composer card.
        .when_some(state.popover, |col, pop| {
            let pop_key = match pop {
                AiDockPopover::ToolsMenu => 0usize,
                AiDockPopover::ModelPicker => 1usize,
            };
            col.child(anim::pop_up_fade(
                ("dock-pop-anim", pop_key),
                150,
                8.0,
                render_composer_popover("dock", pop, state, &actions),
            ))
        })
        // Animated live streaming status pill directly above the composer when busy.
        .when(state.popover.is_none() && state.is_busy, |col| {
            col.child(anim::pop_up_fade(
                "dock-stream-pill-anim",
                160,
                6.0,
                render_live_streaming_pill(state, &actions),
            ))
        })
        // Main elevated composer card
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

fn render_live_streaming_pill(state: &AiComposerState, actions: &AiDockActions) -> Div {
    let on_debug = actions.on_open_ai_debug.clone();
    let on_stop = actions.on_stop.clone();
    let status_txt = state
        .live_status_text
        .clone()
        .unwrap_or_else(|| "Connecting… 0.0s".to_string());
    let dot_hex = if state.slow_warning {
        ACCENT_WARNING
    } else {
        provider_accent_color(state.provider)
    };
    let text_col = if state.slow_warning {
        ACCENT_WARNING
    } else {
        TEXT_SECONDARY
    };

    div()
        .w_full()
        .max_w(px(640.0))
        .px(px(12.0))
        .py(px(6.0))
        .rounded(radius_pill())
        .bg(color(AI_POPOVER_BG))
        .border_1()
        .border_color(color(if state.slow_warning {
            ACCENT_WARNING
        } else {
            AI_COMPOSER_BORDER
        }))
        .shadow(popover_shadow())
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
                .gap(px(8.0))
                .min_w_0()
                .child(anim::pulse_opacity(
                    "ai-live-dot-pulse",
                    1100,
                    0.3,
                    1.0,
                    div()
                        .size(px(7.0))
                        .flex_shrink_0()
                        .rounded(radius_pill())
                        .bg(color(dot_hex)),
                ))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(text_col))
                        .overflow_hidden()
                        .whitespace_nowrap()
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
                        .px(px(9.0))
                        .py(px(2.5))
                        .rounded(radius_pill())
                        .bg(color(AI_SURFACE_ELEVATED))
                        .border_1()
                        .border_color(color(AI_COMPOSER_BORDER))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                        .active(|s| s.bg(color(AI_SURFACE_ACTIVE)).opacity(0.85))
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
                        .px(px(9.0))
                        .py(px(2.5))
                        .rounded(radius_pill())
                        .bg(color(TOOLS_TEXT))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(AI_DOCK_SEND_READY_HOVER)))
                        .active(|s| s.opacity(0.8))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            on_stop(w, cx);
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.5))
                        .child(div().size(px(7.0)).rounded(px(1.5)).bg(color(TOOLS_BG)))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TOOLS_BG))
                                .child("Stop"),
                        ),
                ),
        )
}

/// Formats a provider label and model identifier into `(primary, secondary)` parts
/// for the bottom-right model selector (e.g. `("Gemini 2.5", "Flash")`).
pub fn format_model_selector_parts(provider_label: &str, model_id: &str) -> (String, String) {
    let trimmed = model_id.trim();
    if trimmed.is_empty() {
        return (provider_label.to_string(), String::new());
    }

    let mut tokens: Vec<&str> = trimmed
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return (provider_label.to_string(), String::new());
    }

    // Strip a trailing 8-digit release date token (e.g. `-20250514`).
    if tokens.len() >= 2
        && let Some(last) = tokens.last()
        && last.len() == 8
        && last.bytes().all(|b| b.is_ascii_digit())
    {
        tokens.pop();
    }

    let is_tier = |tok: &str| {
        matches!(
            tok.to_ascii_lowercase().as_str(),
            "flash"
                | "pro"
                | "mini"
                | "nano"
                | "lite"
                | "medium"
                | "high"
                | "fast"
                | "turbo"
                | "sonnet"
                | "opus"
                | "haiku"
                | "thinking"
                | "preview"
                | "latest"
        )
    };

    let title_case = |tok: &str| -> String {
        match tok.to_ascii_lowercase().as_str() {
            "gemini" => "Gemini".to_string(),
            "claude" => "Claude".to_string(),
            "gpt" => "GPT".to_string(),
            "openai" => "OpenAI".to_string(),
            "llama" => "Llama".to_string(),
            "mistral" => "Mistral".to_string(),
            "deepseek" => "DeepSeek".to_string(),
            "qwen" => "Qwen".to_string(),
            _ => {
                let mut chars = tok.chars();
                match chars.next() {
                    Some(first) => {
                        let mut out = String::new();
                        out.extend(first.to_uppercase());
                        out.push_str(chars.as_str());
                        out
                    }
                    None => String::new(),
                }
            }
        }
    };

    let format_leading = |parts: &[&str]| -> String {
        let mut out: Vec<String> = Vec::with_capacity(parts.len());
        let mut i = 0;
        while i < parts.len() {
            let cur = parts[i];
            if i + 1 < parts.len()
                && cur.eq_ignore_ascii_case("gpt")
                && parts[i + 1]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
            {
                out.push(format!("GPT-{}", parts[i + 1]));
                i += 2;
                continue;
            }
            if i + 1 < parts.len()
                && cur.chars().all(|c| c.is_ascii_digit())
                && parts[i + 1].len() == 1
                && parts[i + 1].chars().all(|c| c.is_ascii_digit())
            {
                out.push(format!("{cur}.{}", parts[i + 1]));
                i += 2;
                continue;
            }
            out.push(title_case(cur));
            i += 1;
        }
        out.join(" ")
    };

    if tokens.len() >= 2
        && let Some(last) = tokens.last()
        && is_tier(last)
    {
        let primary = format_leading(&tokens[..tokens.len() - 1]);
        let secondary = title_case(last);
        (primary, secondary)
    } else {
        let primary = format_leading(&tokens);
        let secondary = if primary
            .to_ascii_lowercase()
            .starts_with(&provider_label.to_ascii_lowercase())
        {
            String::new()
        } else {
            provider_label.to_string()
        };
        (primary, secondary)
    }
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
    let focus_send_empty = input_focus.clone();
    let on_toggle_tools = actions.on_toggle_popover.clone();
    let on_toggle_models = actions.on_toggle_popover.clone();
    let on_toggle_fast = actions.on_toggle_fast_mode.clone();
    let on_toggle_file = actions.on_toggle_attach_file.clone();
    let on_toggle_diag = actions.on_toggle_attach_diagnostics.clone();
    let on_clear_sel = actions.on_clear_selection.clone();
    let on_submit = actions.on_submit_prompt.clone();
    let on_stop = actions.on_stop.clone();
    let on_debug = actions.on_open_ai_debug.clone();
    let on_toggle_voice = actions.on_toggle_voice.clone();
    let _ = &on_debug;
    let on_settings = actions.on_open_ai_settings.clone();

    let has_api_key = state.has_api_key;
    let is_busy = state.is_busy;
    let tools_open = state.popover == Some(AiDockPopover::ToolsMenu);
    let model_open = state.popover == Some(AiDockPopover::ModelPicker);
    let (model_primary, model_secondary) =
        format_model_selector_parts(state.provider_label, &state.active_model_id);

    let diag_active = state.attach_diagnostics;
    let diag_count = state.diagnostics_count;
    let diag_icon = if diag_count > 0 { "warning" } else { "info" };
    let diag_label = if diag_count > 0 {
        format!(
            "{} {}",
            diag_count,
            if diag_count == 1 { "issue" } else { "issues" }
        )
    } else {
        "Diagnostics".to_string()
    };
    let diag_color = if diag_active && diag_count > 0 {
        ACCENT_WARNING
    } else if diag_active {
        TEXT_SECONDARY
    } else {
        TEXT_TERTIARY
    };

    div()
        .relative()
        .w_full()
        .pt(px(38.0))
        // Child 1 (painted behind): Tucked upper context tray
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(14.0))
                .right(px(14.0))
                .h(px(54.0))
                .pb(px(16.0))
                .rounded_t(px(14.0))
                .bg(color(AI_DOCK_TRAY_BG))
                .border_t_1()
                .border_l_1()
                .border_r_1()
                .border_color(color(AI_DOCK_TRAY_BORDER))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .px(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                // Left context buttons: active file, diagnostics, optional selection pill
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .min_w_0()
                        .when(!state.active_file.is_empty(), |row| {
                            let on_tf = on_toggle_file.clone();
                            let file_fg = if state.attach_file {
                                TEXT_PRIMARY
                            } else {
                                TEXT_TERTIARY
                            };
                            row.child(
                                div()
                                    .id((id_prefix, 101u64))
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(AI_DOCK_TRAY_HOVER)))
                                    .active(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_tf(w, cx);
                                    })
                                    .child(icon("file_tex", 13.5, color(file_fg)))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(color(file_fg))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(state.active_file.clone()),
                                    ),
                            )
                        })
                        .child({
                            let on_td = on_toggle_diag.clone();
                            div()
                                .id((id_prefix, 102u64))
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(8.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .flex_shrink_0()
                                .hover(|s| s.bg(color(AI_DOCK_TRAY_HOVER)))
                                .active(|s| s.opacity(0.8))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_td(w, cx);
                                })
                                .child(icon(diag_icon, 13.5, color(diag_color)))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(diag_color))
                                        .whitespace_nowrap()
                                        .child(diag_label),
                                )
                        })
                        .when_some(state.selection_lines, |row, (s_line, e_line)| {
                            let on_cs = on_clear_sel.clone();
                            row.child(
                                div()
                                    .id((id_prefix, 103u64))
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(color(TOOLS_BG))
                                    .border_1()
                                    .border_color(color(TOOLS_BG_HOVER))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .hover(|s| s.bg(color(TOOLS_BG_HOVER)))
                                    .active(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_cs(w, cx);
                                    })
                                    .child(icon("sparkles", 11.0, color(TOOLS_TEXT)))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(color(TOOLS_TEXT))
                                            .whitespace_nowrap()
                                            .child(if s_line == e_line {
                                                format!("Line {s_line}")
                                            } else {
                                                format!("Lines {s_line}–{e_line}")
                                            }),
                                    )
                                    .child(icon("close", 9.0, color(TOOLS_TEXT))),
                            )
                        }),
                )
                // Right optional telemetry pill
                .when_some(state.telemetry_pill.as_ref(), |tray, pill| {
                    let on_dbg = on_debug.clone();
                    let pill_col = if state.has_error {
                        ACCENT_ERROR
                    } else if state.slow_warning {
                        ACCENT_WARNING
                    } else {
                        TEXT_TERTIARY
                    };
                    tray.child(
                        div()
                            .id((id_prefix, 104u64))
                            .h(px(24.0))
                            .px(px(7.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(AI_DOCK_TRAY_HOVER)))
                            .active(|s| s.opacity(0.8))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                on_dbg(w, cx);
                            })
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(pill_col))
                            .whitespace_nowrap()
                            .child(pill.clone()),
                    )
                }),
        )
        // Child 2 (painted in front): Main elevated composer card
        .child(
            div()
                .relative()
                .w_full()
                .rounded(px(22.0))
                .bg(color(if is_focused {
                    AI_DOCK_CARD_BG_FOCUSED
                } else {
                    AI_DOCK_CARD_BG
                }))
                .border_1()
                .border_color(color(if is_focused {
                    AI_DOCK_CARD_BORDER_FOCUSED
                } else {
                    AI_DOCK_CARD_BORDER
                }))
                .shadow(composer_shadow(is_focused))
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
                .pt(px(14.0))
                .pb(px(10.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                // Row 1: Prompt input
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .px(px(6.0))
                        .min_h(px(24.0))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.focus(&input_focus);
                        })
                        .child(input.clone()),
                )
                // Row 2: Borderless bottom controls bar
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        // Left controls: +, Fast mode / Reason mode
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .id((id_prefix, 1u64))
                                        .size(px(30.0))
                                        .flex_shrink_0()
                                        .rounded(radius_pill())
                                        .when(tools_open, |d| {
                                            d.bg(color(TOOLS_BG))
                                                .border_1()
                                                .border_color(color(TOOLS_BG_HOVER))
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(color(if tools_open {
                                                TOOLS_BG_HOVER
                                            } else {
                                                AI_DOCK_GHOST_HOVER
                                            }))
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_toggle_tools(AiDockPopover::ToolsMenu, w, cx);
                                        })
                                        .child(icon(
                                            if tools_open { "close" } else { "plus" },
                                            if tools_open { 12.5 } else { 16.0 },
                                            color(if tools_open {
                                                TOOLS_TEXT
                                            } else {
                                                TEXT_PRIMARY
                                            }),
                                        )),
                                )
                                .child(
                                    div()
                                        .id((id_prefix, 2u64))
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .flex_shrink_0()
                                        .rounded(px(9.0))
                                        .when(!state.fast_mode, |d| {
                                            d.bg(color(TOOLS_BG))
                                                .border_1()
                                                .border_color(color(TOOLS_BG_HOVER))
                                        })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(color(if state.fast_mode {
                                                AI_DOCK_GHOST_HOVER
                                            } else {
                                                TOOLS_BG_HOVER
                                            }))
                                        })
                                        .active(|s| s.opacity(0.78))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_toggle_fast(w, cx);
                                        })
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(if state.fast_mode {
                                                    FontWeight::NORMAL
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(color(if state.fast_mode {
                                                    TEXT_SECONDARY
                                                } else {
                                                    TOOLS_TEXT
                                                }))
                                                .whitespace_nowrap()
                                                .child(if state.fast_mode {
                                                    "Fast mode"
                                                } else {
                                                    "Reason mode"
                                                }),
                                        ),
                                ),
                        )
                        // Right controls: Model selector, AI Debug waveform, Brand Send/Stop circle
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .id((id_prefix, 3u64))
                                        .h(px(30.0))
                                        .px(px(9.0))
                                        .rounded(px(9.0))
                                        .when(model_open, |d| {
                                            d.bg(color(TOOLS_BG))
                                                .border_1()
                                                .border_color(color(TOOLS_BG_HOVER))
                                        })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(color(if model_open {
                                                TOOLS_BG_HOVER
                                            } else {
                                                AI_DOCK_GHOST_HOVER
                                            }))
                                        })
                                        .active(|s| s.opacity(0.8))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            if has_api_key {
                                                on_toggle_models(AiDockPopover::ModelPicker, w, cx);
                                            } else {
                                                on_settings(w, cx);
                                            }
                                        })
                                        .child(if has_api_key {
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(5.0))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(color(if model_open {
                                                            TOOLS_TEXT
                                                        } else {
                                                            TEXT_PRIMARY
                                                        }))
                                                        .whitespace_nowrap()
                                                        .child(model_primary),
                                                )
                                                .when(!model_secondary.is_empty(), |row| {
                                                    row.child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::NORMAL)
                                                            .text_color(if model_open {
                                                                color_alpha(0xade8f0aa)
                                                            } else {
                                                                color(TEXT_TERTIARY)
                                                            })
                                                            .whitespace_nowrap()
                                                            .child(model_secondary),
                                                    )
                                                })
                                                .into_any_element()
                                        } else {
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(5.0))
                                                .child(icon("lock", 12.0, color(ACCENT_WARNING)))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(color(ACCENT_WARNING))
                                                        .whitespace_nowrap()
                                                        .child("Setup"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_color(color(TEXT_TERTIARY))
                                                        .whitespace_nowrap()
                                                        .child(state.provider_label),
                                                )
                                                .into_any_element()
                                        }),
                                )
                                .child({
                                    let vs = state.voice_state;
                                    let active_here = state.voice_active_here;
                                    let is_recording = matches!(vs, VoiceInputState::Recording { .. });
                                    let is_transcribing = matches!(vs, VoiceInputState::Transcribing);
                                    let show_expanded = active_here && (is_recording || is_transcribing);
                                    if is_recording && (active_here || !is_busy) {
                                        let (elapsed_secs, level, gpu_ready, live_transcribing) = match vs {
                                            VoiceInputState::Recording {
                                                elapsed_secs,
                                                level,
                                                gpu_ready,
                                                live_transcribing,
                                            } => (elapsed_secs, level, gpu_ready, live_transcribing),
                                            _ => (0.0, 0.0, false, false),
                                        };
                                        let total_s = elapsed_secs.max(0.0) as u32;
                                        let mins = total_s / 60;
                                        let secs = total_s % 60;
                                        let prefix = if !gpu_ready {
                                            "GPU"
                                        } else if live_transcribing {
                                            "Live"
                                        } else {
                                            "Rec"
                                        };
                                        let timer_txt = format!("{prefix} · {mins}:{secs:02}");
                                        let bar_w = (4.0 + level.clamp(0.0, 1.0) * 14.0).round();
                                        let dot_col = if !gpu_ready {
                                            ACCENT_WARNING
                                        } else {
                                            ACCENT_ERROR
                                        };
                                        div()
                                            .id((id_prefix, 4u64))
                                            .h(px(30.0))
                                            .px(px(9.0))
                                            .rounded(radius_pill())
                                            .bg(color_alpha(0xff3d2f28))
                                            .border_1()
                                            .border_color(color_alpha(0xff3d2f66))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(color_alpha(0xff3d2f3a)))
                                            .active(|s| s.opacity(0.8))
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                on_toggle_voice(w, cx);
                                            })
                                            .child(anim::pulse_opacity(
                                                (id_prefix, 41u64),
                                                750,
                                                0.45,
                                                1.0,
                                                div()
                                                    .size(px(7.0))
                                                    .rounded(radius_pill())
                                                    .bg(color(dot_col)),
                                            ))
                                            .child(
                                                div()
                                                    .h(px(4.0))
                                                    .w(px(18.0))
                                                    .rounded(radius_pill())
                                                    .bg(color_alpha(0xffffff1a))
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .w(px(bar_w))
                                                            .rounded(radius_pill())
                                                            .bg(color(dot_col)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(color(dot_col))
                                                    .whitespace_nowrap()
                                                    .child(timer_txt),
                                            )
                                            .into_any_element()
                                    } else if show_expanded && is_transcribing {
                                        let dot_col = AI_ACCENT_BLUE;
                                        let label = "Finishing...";
                                        div()
                                            .id((id_prefix, 4u64))
                                            .h(px(30.0))
                                            .px(px(9.0))
                                            .rounded(radius_pill())
                                            .bg(color(AI_DOCK_TRAY_BG))
                                            .border_1()
                                            .border_color(color(AI_DOCK_TRAY_BORDER))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                on_toggle_voice(w, cx);
                                            })
                                            .child(anim::pulse_opacity(
                                                (id_prefix, 42u64),
                                                850,
                                                0.45,
                                                1.0,
                                                div()
                                                    .size(px(6.5))
                                                    .rounded(radius_pill())
                                                    .bg(color(dot_col)),
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color(TEXT_SECONDARY))
                                                    .whitespace_nowrap()
                                                    .child(label),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .id((id_prefix, 4u64))
                                            .size(px(30.0))
                                            .rounded(radius_pill())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(color(AI_DOCK_GHOST_HOVER)))
                                            .active(|s| s.opacity(0.8))
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                on_toggle_voice(w, cx);
                                            })
                                            .child(icon("mic", 15.0, color(TEXT_SECONDARY)))
                                            .into_any_element()
                                    }
                                })
                                .child(
                                    div()
                                        .id((id_prefix, 5u64))
                                        .size(px(34.0))
                                        .rounded(radius_pill())
                                        .bg(color(if is_busy || has_text {
                                            AI_DOCK_SEND_READY_BG
                                        } else {
                                            AI_DOCK_SEND_IDLE_BG
                                        }))
                                        .when(!is_busy && !has_text, |d| {
                                            d.border_1().border_color(color_alpha(0xade8f02b))
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(color(if is_busy || has_text {
                                                AI_DOCK_SEND_READY_HOVER
                                            } else {
                                                AI_DOCK_SEND_IDLE_HOVER
                                            }))
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            if is_busy {
                                                on_stop(w, cx);
                                            } else if has_text {
                                                on_submit(w, cx);
                                            } else {
                                                window_focus(&focus_send_empty, w);
                                            }
                                        })
                                        .child(if is_busy {
                                            anim::pulse_opacity(
                                                (id_prefix, 55u64),
                                                950,
                                                0.65,
                                                1.0,
                                                div()
                                                    .size(px(10.5))
                                                    .rounded(px(2.5))
                                                    .bg(color(AI_DOCK_SEND_READY_FG)),
                                            )
                                        } else {
                                            icon(
                                                "arrow_up",
                                                16.0,
                                                if has_text {
                                                    color(AI_DOCK_SEND_READY_FG)
                                                } else {
                                                    color_alpha(0xade8f0cc)
                                                },
                                            )
                                            .into_any_element()
                                        }),
                                ),
                        ),
                ),
        )
}

#[inline]
fn window_focus(handle: &gpui::FocusHandle, window: &mut Window) {
    window.focus(handle);
}

fn render_composer_popover(
    id_prefix: &'static str,
    popover: AiDockPopover,
    state: &AiComposerState,
    actions: &AiDockActions,
) -> Div {
    let on_close = actions.on_close_popover.clone();

    match popover {
        AiDockPopover::ToolsMenu => {
            let on_tf = actions.on_toggle_attach_file.clone();
            let on_td = actions.on_toggle_attach_diagnostics.clone();
            let on_cs = actions.on_clear_selection.clone();
            let on_qp1 = actions.on_quick_prompt.clone();
            let on_qp2 = actions.on_quick_prompt.clone();
            let on_qp3 = actions.on_quick_prompt.clone();
            let on_qp4 = actions.on_quick_prompt.clone();
            let on_dbg = actions.on_open_ai_debug.clone();
            let on_close_cs = actions.on_close_popover.clone();

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_start()
                .child(
                    div()
                        .w(px(268.0))
                        .py(px(4.0))
                        .rounded(px(12.0))
                        .bg(color(AI_POPOVER_BG))
                        .border_1()
                        .border_color(color(AI_COMPOSER_BORDER))
                        .shadow(popover_shadow())
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll_wheel(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(popover_section_label("Context"))
                                .child(popover_toggle_row(
                                    (id_prefix, "pop-ctx-file"),
                                    "file_tex",
                                    &format!("Include {}", state.active_file),
                                    state.attach_file,
                                    on_tf,
                                ))
                                .child(popover_toggle_row(
                                    (id_prefix, "pop-ctx-diag"),
                                    "warning",
                                    &format!("Include diagnostics ({})", state.diagnostics_count),
                                    state.attach_diagnostics,
                                    on_td,
                                ))
                                .when_some(state.selection_lines, |col, (s_line, e_line)| {
                                    let label = if s_line == e_line {
                                        format!("Clear selection (Line {s_line})")
                                    } else {
                                        format!("Clear selection (Lines {s_line}–{e_line})")
                                    };
                                    col.child(popover_action_row(
                                        (id_prefix, "pop-ctx-clear-sel"),
                                        "close",
                                        &label,
                                        Rc::new(move |w, cx| {
                                            on_cs(w, cx);
                                            on_close_cs(w, cx);
                                        }),
                                    ))
                                }),
                        )
                        .child(popover_divider())
                        .child(
                            div()
                                .px(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(popover_section_label("Quick Prompts"))
                                .child(popover_action_row(
                                    (id_prefix, "pop-qp-fix"),
                                    "error",
                                    "Fix LaTeX errors",
                                    Rc::new(move |w, cx| {
                                        on_qp1("Fix all LaTeX compilation errors and warnings with minimal edits.".to_string(), w, cx);
                                    }),
                                ))
                                .child(popover_action_row(
                                    (id_prefix, "pop-qp-polish"),
                                    "pencil",
                                    "Polish prose & clarity",
                                    Rc::new(move |w, cx| {
                                        on_qp2("Polish the writing for clarity, conciseness, and professional tone without changing facts.".to_string(), w, cx);
                                    }),
                                ))
                                .child(popover_action_row(
                                    (id_prefix, "pop-qp-ats"),
                                    "sparkles",
                                    "Improve ATS & impact",
                                    Rc::new(move |w, cx| {
                                        on_qp3("Rewrite weak bullets to start with strong action verbs and clear quantified impact for ATS.".to_string(), w, cx);
                                    }),
                                ))
                                .child(popover_action_row(
                                    (id_prefix, "pop-qp-explain"),
                                    "info",
                                    "Explain selection",
                                    Rc::new(move |w, cx| {
                                        on_qp4("Briefly explain what the selected or active section does and flag any issues.".to_string(), w, cx);
                                    }),
                                )),
                        )
                        .child(popover_divider())
                        .child(
                            div()
                                .px(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(popover_action_row(
                                    (id_prefix, "pop-open-dbg"),
                                    "waveform",
                                    "Open AI Stream Debugger",
                                    Rc::new(move |w, cx| {
                                        on_close(w, cx);
                                        on_dbg(w, cx);
                                    }),
                                )),
                        ),
                )
        }
        AiDockPopover::ModelPicker => {
            let on_sel_provider = actions.on_select_provider.clone();
            let on_sel = actions.on_select_model.clone();
            let on_ref = actions.on_refresh_models.clone();
            let on_set = actions.on_open_ai_settings.clone();
            let on_close2 = actions.on_close_popover.clone();
            let scroll_id = if id_prefix == "chat" {
                "chat-model-picker-scroll"
            } else {
                "dock-model-picker-scroll"
            };
            let list_height = model_picker_list_height(state.model_options.len());
            let models_col = div().w_full().flex().flex_col().gap(px(MODEL_PICKER_ROW_GAP_PX)).children(
                state.model_options.iter().enumerate().map(|(i, opt)| {
                    let is_active = opt.id == state.active_model_id;
                    let cb = on_sel.clone();
                    let id_val = opt.id.clone();
                    let close_cb = actions.on_close_popover.clone();
                    div()
                        .id((id_prefix, 300u64 + i as u64))
                        .w_full()
                        .h(px(MODEL_PICKER_ROW_HEIGHT_PX))
                        .flex_shrink_0()
                        .px(px(8.0))
                        .rounded(px(8.0))
                        .bg(color(if is_active {
                            AI_SURFACE_ELEVATED
                        } else {
                            AI_POPOVER_BG
                        }))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                        .active(|s| s.bg(color(AI_SURFACE_ACTIVE)).opacity(0.85))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            cb(id_val.clone(), w, cx);
                            close_cb(w, cx);
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.0))
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(color(TEXT_PRIMARY))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(opt.id.clone()),
                        )
                        .when(is_active, |d| {
                            d.child(icon("check", 14.0, color(TEXT_PRIMARY)))
                        })
                }),
            );

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_end()
                .child(
                    div()
                        .mr(px(36.0))
                        .w(px(312.0))
                        .py(px(4.0))
                        .rounded(px(12.0))
                        .bg(color(AI_POPOVER_BG))
                        .border_1()
                        .border_color(color(AI_COMPOSER_BORDER))
                        .shadow(popover_shadow())
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll_wheel(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(popover_section_label("Provider"))
                                .child(
                                    div()
                                        .id((id_prefix, 199u64))
                                        .w_full()
                                        .overflow_x_scroll()
                                        .px(px(4.0))
                                        .pb(px(2.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .children(AiProvider::all().into_iter().enumerate().map(
                                            |(i, prov)| {
                                                let is_active = prov == state.provider;
                                                let cb = on_sel_provider.clone();
                                                let (active_bg, logo_sz) = match prov {
                                                    AiProvider::Gemini => (0xffffff, 26.0),
                                                    AiProvider::OpenAiCompatible => (0x10a37f, 24.0),
                                                    AiProvider::Anthropic => (0xfaf5ef, 25.0),
                                                    AiProvider::Ollama => (0x0268ca, 27.0),
                                                };
                                                let base = div()
                                                    .id((id_prefix, 200u64 + i as u64))
                                                    .relative()
                                                    .w(px(68.0))
                                                    .h(px(44.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(10.0))
                                                    .overflow_hidden()
                                                    .border_1()
                                                    .border_color(color(if is_active {
                                                        provider_accent_color(prov)
                                                    } else {
                                                        AI_COMPOSER_BORDER
                                                    }))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .active(|s| s.opacity(0.8))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            cb(prov, w, cx);
                                                        },
                                                    );
                                                if is_active {
                                                    base.bg(color(active_bg)).child(
                                                        img(provider_color_image(prov))
                                                            .size(px(logo_sz)),
                                                    )
                                                } else {
                                                    base.bg(color(AI_SURFACE_ELEVATED))
                                                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                                                        .child(icon(
                                                            prov.logo_icon(),
                                                            24.0,
                                                            color(0x9ca3af),
                                                        ))
                                                }
                                            },
                                        )),
                                ),
                        )
                        .child(popover_divider())
                        .child(
                            div()
                                .px(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(popover_section_label("Models"))
                                .child(
                                    smooth_scroll_y(
                                        scroll_id,
                                        state.model_picker_scroller.clone(),
                                        models_col,
                                    )
                                    .w_full()
                                    .h(px(list_height))
                                    .max_h(px(list_height)),
                                ),
                        )
                        .child(popover_divider())
                        .child(
                            div()
                                .px(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(popover_action_row(
                                    (id_prefix, "pop-model-refresh"),
                                    "refresh",
                                    "Refresh models",
                                    on_ref,
                                ))
                                .child(popover_action_row(
                                    (id_prefix, "pop-model-settings"),
                                    "settings",
                                    "Manage API keys & providers",
                                    Rc::new(move |w, cx| {
                                        on_close2(w, cx);
                                        on_set(w, cx);
                                    }),
                                )),
                        ),
                )
        }
    }
}

fn popover_divider() -> Div {
    div()
        .my(px(4.0))
        .w_full()
        .h(px(1.0))
        .bg(color(AI_COMPOSER_BORDER))
}

fn popover_section_label(label: &'static str) -> Div {
    div()
        .px(px(8.0))
        .pt(px(3.0))
        .pb(px(3.0))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(TEXT_TERTIARY))
        .child(label)
}

fn popover_toggle_row(
    id: (&'static str, &'static str),
    icon_name: &'static str,
    label: &str,
    checked: bool,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    div()
        .id(gpui::SharedString::from(format!("{}-{}", id.0, id.1)))
        .w_full()
        .px(px(8.0))
        .py(px(5.5))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
        .active(|s| s.bg(color(AI_SURFACE_ACTIVE)).opacity(0.85))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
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
                .gap(px(5.5))
                .min_w_0()
                .child(icon(icon_name, 15.0, color(TEXT_SECONDARY)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(color(TEXT_PRIMARY))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(label.to_string()),
                ),
        )
        .child(
            div()
                .size(px(16.0))
                .flex_shrink_0()
                .rounded(px(5.0))
                .bg(color(if checked {
                    TOOLS_TEXT
                } else {
                    AI_SURFACE_ELEVATED
                }))
                .border_1()
                .border_color(color(if checked {
                    TOOLS_TEXT
                } else {
                    AI_COMPOSER_BORDER
                }))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |d| d.child(icon("check", 11.0, color(TOOLS_BG)))),
        )
}

fn popover_action_row(
    id: (&'static str, &'static str),
    icon_name: &'static str,
    label: &str,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    div()
        .id(gpui::SharedString::from(format!("{}-{}", id.0, id.1)))
        .w_full()
        .px(px(8.0))
        .py(px(5.5))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
        .active(|s| s.bg(color(AI_SURFACE_ACTIVE)).opacity(0.85))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.5))
        .child(icon(icon_name, 15.0, color(TEXT_SECONDARY)))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(color(TEXT_PRIMARY))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(label.to_string()),
        )
}

// ---------------------------------------------------------------------------
// Markdown / LaTeX block & inline parser for editorial assistant messages
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatBlock {
    Heading { level: u8, text: String },
    CodeBlock { lang: String, code: String },
    BulletList(Vec<String>),
    NumberedList(Vec<(String, String)>),
    Paragraph(String),
    Divider,
}

pub fn parse_chat_markdown_blocks(input: &str) -> Vec<ChatBlock> {
    let mut blocks: Vec<ChatBlock> = Vec::new();
    let mut paragraph_lines: Vec<String> = Vec::new();
    let mut bullet_items: Vec<String> = Vec::new();
    let mut numbered_items: Vec<(String, String)> = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines: Vec<String> = Vec::new();

    let flush_para = |buf: &mut Vec<String>, out: &mut Vec<ChatBlock>| {
        if !buf.is_empty() {
            let text = buf.join("\n").trim().to_string();
            if !text.is_empty() {
                out.push(ChatBlock::Paragraph(text));
            }
            buf.clear();
        }
    };
    let flush_bullets = |buf: &mut Vec<String>, out: &mut Vec<ChatBlock>| {
        if !buf.is_empty() {
            out.push(ChatBlock::BulletList(std::mem::take(buf)));
        }
    };
    let flush_numbered = |buf: &mut Vec<(String, String)>, out: &mut Vec<ChatBlock>| {
        if !buf.is_empty() {
            out.push(ChatBlock::NumberedList(std::mem::take(buf)));
        }
    };

    for raw_line in input.replace("\r\n", "\n").lines() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(ChatBlock::CodeBlock {
                    lang: std::mem::take(&mut code_lang),
                    code: code_lines.join("\n"),
                });
                code_lines.clear();
                in_code = false;
            } else {
                flush_para(&mut paragraph_lines, &mut blocks);
                flush_bullets(&mut bullet_items, &mut blocks);
                flush_numbered(&mut numbered_items, &mut blocks);
                in_code = true;
                code_lang = rest.trim().to_ascii_lowercase();
            }
            continue;
        }

        if in_code {
            code_lines.push(raw_line.to_string());
            continue;
        }

        if trimmed.is_empty() {
            flush_para(&mut paragraph_lines, &mut blocks);
            flush_bullets(&mut bullet_items, &mut blocks);
            flush_numbered(&mut numbered_items, &mut blocks);
            continue;
        }

        if matches!(trimmed, "---" | "***" | "___") {
            flush_para(&mut paragraph_lines, &mut blocks);
            flush_bullets(&mut bullet_items, &mut blocks);
            flush_numbered(&mut numbered_items, &mut blocks);
            blocks.push(ChatBlock::Divider);
            continue;
        }

        if let Some(h) = trimmed.strip_prefix("### ") {
            flush_para(&mut paragraph_lines, &mut blocks);
            flush_bullets(&mut bullet_items, &mut blocks);
            flush_numbered(&mut numbered_items, &mut blocks);
            blocks.push(ChatBlock::Heading {
                level: 3,
                text: h.trim().to_string(),
            });
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            flush_para(&mut paragraph_lines, &mut blocks);
            flush_bullets(&mut bullet_items, &mut blocks);
            flush_numbered(&mut numbered_items, &mut blocks);
            blocks.push(ChatBlock::Heading {
                level: 2,
                text: h.trim().to_string(),
            });
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            flush_para(&mut paragraph_lines, &mut blocks);
            flush_bullets(&mut bullet_items, &mut blocks);
            flush_numbered(&mut numbered_items, &mut blocks);
            blocks.push(ChatBlock::Heading {
                level: 1,
                text: h.trim().to_string(),
            });
            continue;
        }

        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            flush_para(&mut paragraph_lines, &mut blocks);
            flush_numbered(&mut numbered_items, &mut blocks);
            bullet_items.push(item.trim().to_string());
            continue;
        }

        if let Some(dot_pos) = trimmed.find(". ") {
            let prefix = &trimmed[..dot_pos];
            if !prefix.is_empty() && prefix.len() <= 3 && prefix.chars().all(|c| c.is_ascii_digit())
            {
                flush_para(&mut paragraph_lines, &mut blocks);
                flush_bullets(&mut bullet_items, &mut blocks);
                numbered_items.push((
                    format!("{prefix}."),
                    trimmed[dot_pos + 2..].trim().to_string(),
                ));
                continue;
            }
        }

        flush_bullets(&mut bullet_items, &mut blocks);
        flush_numbered(&mut numbered_items, &mut blocks);
        paragraph_lines.push(raw_line.to_string());
    }

    if in_code && !code_lines.is_empty() {
        blocks.push(ChatBlock::CodeBlock {
            lang: code_lang,
            code: code_lines.join("\n"),
        });
    }
    flush_para(&mut paragraph_lines, &mut blocks);
    flush_bullets(&mut bullet_items, &mut blocks);
    flush_numbered(&mut numbered_items, &mut blocks);
    blocks
}

/// Parses inline `` `code` `` and `**bold**` markers into plain text plus strictly disjoint highlight ranges.
pub fn parse_inline_markdown(input: &str) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut out = String::with_capacity(input.len());
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(rel_end) = input[i + 1..].find('`')
            && rel_end > 0
        {
            let inner = &input[i + 1..i + 1 + rel_end];
            let start = out.len();
            out.push_str(inner);
            highlights.push((
                start..out.len(),
                HighlightStyle {
                    color: Some(color(SYNTAX_COMMAND)),
                    background_color: Some(color(AI_INLINE_CODE_BG)),
                    font_weight: Some(FontWeight::MEDIUM),
                    ..Default::default()
                },
            ));
            i += rel_end + 2;
            continue;
        }
        if bytes[i] == b'*'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'*'
            && let Some(rel_end) = input[i + 2..].find("**")
            && rel_end > 0
        {
            let inner = &input[i + 2..i + 2 + rel_end];
            let start = out.len();
            out.push_str(inner);
            highlights.push((
                start..out.len(),
                HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    color: Some(color(N50)),
                    ..Default::default()
                },
            ));
            i += rel_end + 4;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    (out, highlights)
}

fn render_inline_styled(text: &str) -> StyledText {
    let (plain, hl) = parse_inline_markdown(text);
    if hl.is_empty() {
        StyledText::new(plain)
    } else {
        StyledText::new(plain).with_highlights(hl)
    }
}

fn code_block_is_applicable(lang: &str, code: &str) -> bool {
    matches!(lang, "latex" | "tex" | "bibtex" | "") || code.contains('\\')
}

fn render_assistant_markdown(
    msg_key: &str,
    content: &str,
    copied_key: Option<&str>,
    on_copy: &Rc<dyn Fn(String, String, &mut Window, &mut App)>,
    on_apply_code: &Rc<dyn Fn(String, &mut Window, &mut App)>,
) -> Div {
    let blocks = parse_chat_markdown_blocks(content);
    let mut container = div().w_full().flex().flex_col().gap(px(9.0));

    for (b_idx, block) in blocks.into_iter().enumerate() {
        match block {
            ChatBlock::Heading { level, text } => {
                let (sz, pt) = match level {
                    1 => (16.5, 4.0),
                    2 => (15.0, 3.0),
                    _ => (14.0, 2.0),
                };
                container = container.child(
                    div()
                        .pt(px(pt))
                        .text_size(px(sz))
                        .line_height(px(sz + 6.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child(render_inline_styled(&text)),
                );
            }
            ChatBlock::Paragraph(text) => {
                container = container.child(
                    div()
                        .w_full()
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(color(TEXT_PRIMARY))
                        .child(render_inline_styled(&text)),
                );
            }
            ChatBlock::BulletList(items) => {
                let mut list = div().w_full().flex().flex_col().gap(px(4.5));
                for item in items {
                    list = list.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(9.0))
                            .pl(px(4.0))
                            .child(
                                div()
                                    .pt(px(8.0))
                                    .child(
                                        div()
                                            .size(px(4.5))
                                            .rounded(radius_pill())
                                            .bg(color(TEXT_TERTIARY)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(render_inline_styled(&item)),
                            ),
                    );
                }
                container = container.child(list);
            }
            ChatBlock::NumberedList(items) => {
                let mut list = div().w_full().flex().flex_col().gap(px(4.5));
                for (num, item) in items {
                    list = list.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(8.0))
                            .pl(px(2.0))
                            .child(
                                div()
                                    .min_w(px(18.0))
                                    .text_size(px(13.5))
                                    .line_height(px(22.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(num),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(render_inline_styled(&item)),
                            ),
                    );
                }
                container = container.child(list);
            }
            ChatBlock::Divider => {
                container = container.child(div().my(px(4.0)).h(px(1.0)).bg(color(AI_COMPOSER_BORDER)));
            }
            ChatBlock::CodeBlock { lang, code } => {
                let ck = format!("code-{msg_key}-{b_idx}");
                let is_copied = copied_key == Some(ck.as_str());
                let copy_cb = on_copy.clone();
                let copy_code = code.clone();
                let apply_cb = on_apply_code.clone();
                let apply_code = code.clone();
                let display_lang = if lang.is_empty() {
                    "code".to_string()
                } else {
                    lang.clone()
                };
                let can_apply = code_block_is_applicable(&lang, &code);
                let btn_id_copy = format!("copy-{ck}");
                let btn_id_apply = format!("apply-{ck}");

                container = container.child(
                    div()
                        .w_full()
                        .rounded(px(12.0))
                        .bg(color(AI_CODE_BG))
                        .border_1()
                        .border_color(color(AI_COMPOSER_BORDER))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(34.0))
                                .px(px(12.0))
                                .bg(color(AI_CODE_HEADER_BG))
                                .border_b_1()
                                .border_color(color(AI_COMPOSER_BORDER))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(display_lang),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(can_apply, |row| {
                                            row.child(
                                                div()
                                                    .id(gpui::SharedString::from(btn_id_apply))
                                                    .h(px(22.0))
                                                    .px(px(8.0))
                                                    .rounded(radius_pill())
                                                    .bg(color_alpha(0x5ea2ff1f))
                                                    .border_1()
                                                    .border_color(color_alpha(0x5ea2ff55))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(color_alpha(0x5ea2ff33)))
                                                    .active(|s| s.opacity(0.8))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            apply_cb(apply_code.clone(), w, cx);
                                                        },
                                                    )
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(icon(
                                                        "sparkles",
                                                        10.0,
                                                        color(AI_ACCENT_BLUE),
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(color(AI_ACCENT_BLUE))
                                                            .child("Apply"),
                                                    ),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(gpui::SharedString::from(btn_id_copy))
                                                .h(px(22.0))
                                                .px(px(8.0))
                                                .rounded(radius_pill())
                                                .bg(color(AI_SURFACE_ELEVATED))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                                                .active(|s| s.opacity(0.8))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_, w, cx| {
                                                        cx.stop_propagation();
                                                        copy_cb(
                                                            ck.clone(),
                                                            copy_code.clone(),
                                                            w,
                                                            cx,
                                                        );
                                                    },
                                                )
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(icon(
                                                    if is_copied { "check" } else { "copy" },
                                                    10.5,
                                                    color(if is_copied {
                                                        AI_ACCENT_FAST
                                                    } else {
                                                        TEXT_SECONDARY
                                                    }),
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(color(if is_copied {
                                                            AI_ACCENT_FAST
                                                        } else {
                                                            TEXT_SECONDARY
                                                        }))
                                                        .child(if is_copied {
                                                            "Copied"
                                                        } else {
                                                            "Copy"
                                                        }),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .p(px(12.0))
                                .font_family(FONT_MONO)
                                .text_size(px(12.5))
                                .line_height(px(19.0))
                                .text_color(color(TEXT_PRIMARY))
                                .child(code),
                        ),
                );
            }
        }
    }

    container
}

// ---------------------------------------------------------------------------
// Full Chat Tab View (editorial layout + header + starter grid + scroll pill)
// ---------------------------------------------------------------------------

pub struct ChatTabActions {
    pub on_starter_prompt: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_copy_message: Rc<dyn Fn(String, String, &mut Window, &mut App)>,
    pub on_regenerate_message: Rc<dyn Fn(usize, &mut Window, &mut App)>,
    pub on_reuse_prompt: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_apply_code: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_new_chat: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_clear_chat: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_back_to_editor: Rc<dyn Fn(&mut Window, &mut App)>,
    pub dock: AiDockActions,
}

#[allow(clippy::too_many_arguments)]
pub fn render_chat_tab_view(
    thread_title: &str,
    messages: &[ChatMessage],
    input: &Entity<TextInput>,
    composer_state: &AiComposerState,
    streaming_preview: &str,
    scroller: SmoothScrollHandle,
    actions: ChatTabActions,
    window: &Window,
    cx: &App,
) -> Div {
    let on_starter = actions.on_starter_prompt;
    let on_copy = actions.on_copy_message;
    let on_regen = actions.on_regenerate_message;
    let on_reuse = actions.on_reuse_prompt;
    let on_apply_code = actions.on_apply_code;
    let on_new_chat = actions.on_new_chat;
    let on_clear_chat = actions.on_clear_chat;
    let on_back = actions.on_back_to_editor;
    let on_debug = actions.dock.on_open_ai_debug.clone();
    let on_open_settings = actions.dock.on_open_ai_settings.clone();

    let input_focus = input.focus_handle(cx);
    let is_focused = input_focus.is_focused(window);
    let has_text = !input.read(cx).text().trim().is_empty();
    let badge_for_msgs = composer_state.model_badge.clone();
    let show_scroll_bottom = !messages.is_empty() && scroller.is_scrolled_from_bottom(80.0);
    let scroller_for_btn = scroller.clone();

    div()
        .size_full()
        .bg(color(BG_CODE))
        .flex()
        .flex_col()
        // 1. Thread Header Bar
        .child(
            div()
                .h(px(44.0))
                .flex_shrink_0()
                .px(px(16.0))
                .border_b_1()
                .border_color(color(AI_COMPOSER_BORDER))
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
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            img(provider_color_image(composer_state.provider))
                                .size(px(16.0))
                                .rounded(px(4.0))
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(thread_title.to_string()),
                        )
                        .when(!messages.is_empty(), |d| {
                            d.child(
                                div()
                                    .px(px(7.0))
                                    .py(px(1.5))
                                    .rounded(radius_pill())
                                    .bg(color(AI_SURFACE_ELEVATED))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(format!("{} msgs", messages.len())),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .child(header_pill_btn(
                            "chat-hdr-editor",
                            "file_tex",
                            "Editor",
                            on_back,
                        ))
                        .when(!messages.is_empty(), |row| {
                            row.child(header_pill_btn(
                                "chat-hdr-clear",
                                "trash",
                                "Clear",
                                on_clear_chat,
                            ))
                        })
                        .child(header_pill_btn(
                            "chat-hdr-new",
                            "plus",
                            "New chat",
                            on_new_chat,
                        )),
                ),
        )
        // 2. Body: Empty welcome + starter grid OR editorial conversation thread
        .child(
            div()
                .relative()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .flex_col()
                .child(if messages.is_empty() && !composer_state.is_busy {
                    let starters: [(&str, &str, &str, &str); 4] = [
                        (
                            "sparkles",
                            "Review paper",
                            "Structure, math notation & LaTeX critique",
                            "Review this LaTeX paper for clarity, structure, mathematical notation, and LaTeX issues, and suggest concrete improvements.",
                        ),
                        (
                            "error",
                            "Fix LaTeX errors",
                            "Resolve diagnostics & warnings cleanly",
                            "Analyze the current LaTeX diagnostics and provide exact fixes with minimal edits.",
                        ),
                        (
                            "pencil",
                            "Polish academic prose",
                            "Tighten clarity, flow & tone",
                            "Polish the active section for clarity, conciseness, and scholarly tone without changing meaning or facts.",
                        ),
                        (
                            "waveform",
                            "Boost ATS & impact",
                            "Quantify bullets & action verbs",
                            "Rewrite weak resume bullets to start with strong action verbs and quantified impact for ATS screening.",
                        ),
                    ];

                    div()
                        .flex_1()
                        .w_full()
                        .px(px(24.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(20.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.0))
                                .child(anim::pop_up_fade(
                                    "chat-empty-emblem",
                                    220,
                                    8.0,
                                    div()
                                        .size(px(44.0))
                                        .rounded(px(13.0))
                                        .bg(color(AI_COMPOSER_BG))
                                        .border_1()
                                        .border_color(color(AI_COMPOSER_BORDER))
                                        .shadow(composer_shadow(false))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            img(provider_color_image(composer_state.provider))
                                                .size(px(24.0))
                                                .rounded(px(5.0)),
                                        ),
                                ))
                                .child(
                                    div()
                                        .text_size(px(22.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("How can I help with your paper?"),
                                )
                                .child(if composer_state.has_api_key {
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(format!(
                                            "{} · {} · {} mode",
                                            composer_state.provider_label,
                                            badge_for_msgs,
                                            if composer_state.fast_mode {
                                                "Fast"
                                            } else {
                                                "Reason"
                                            }
                                        ))
                                        .into_any_element()
                                } else {
                                    let on_cfg = on_open_settings.clone();
                                    div()
                                        .id("chat-empty-setup-btn")
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(radius_pill())
                                        .bg(color_alpha(0xffb2001c))
                                        .border_1()
                                        .border_color(color_alpha(0xffb20055))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color_alpha(0xffb20030)))
                                        .active(|s| s.opacity(0.8))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_cfg(w, cx);
                                        })
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(ACCENT_WARNING))
                                        .child("Configure AI provider →")
                                        .into_any_element()
                                }),
                        )
                        // 2×2 staggered starter prompt cards
                        .child(
                            div()
                                .w_full()
                                .max_w(px(620.0))
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_center()
                                .gap(px(10.0))
                                .children(starters.into_iter().enumerate().map(
                                    |(i, (ico, title, sub, prompt))| {
                                        let cb = on_starter.clone();
                                        let p = prompt.to_string();
                                        let card = div()
                                            .id(("chat-starter-card", i))
                                            .w(px(302.0))
                                            .p(px(13.0))
                                            .rounded(px(14.0))
                                            .bg(color(AI_COMPOSER_BG))
                                            .border_1()
                                            .border_color(color(AI_COMPOSER_BORDER))
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(color(AI_SURFACE_ELEVATED))
                                                    .border_color(color(AI_COMPOSER_BORDER_FOCUSED))
                                            })
                                            .active(|s| s.bg(color(AI_SURFACE_HOVER)).opacity(0.85))
                                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                cx.stop_propagation();
                                                cb(p.clone(), w, cx);
                                            })
                                            .flex()
                                            .flex_row()
                                            .items_start()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .size(px(28.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(8.0))
                                                    .bg(color(AI_SURFACE_ELEVATED))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon(
                                                        ico,
                                                        13.5,
                                                        color(provider_accent_color(
                                                            composer_state.provider,
                                                        )),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(color(TEXT_PRIMARY))
                                                            .child(title),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(color(TEXT_TERTIARY))
                                                            .child(sub),
                                                    ),
                                            );
                                        anim::stagger_slide_up_fade(
                                            ("chat-starter-anim", i),
                                            i,
                                            190,
                                            10.0,
                                            div().child(card),
                                        )
                                    },
                                )),
                        )
                        .into_any_element()
                } else {
                    smooth_scroll_y(
                        "chat-messages-scroll",
                        scroller,
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .px(px(20.0))
                            .pt(px(18.0))
                            .pb(px(22.0))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(720.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(20.0))
                                    .children(messages.iter().enumerate().map(|(idx, m)| {
                                        let is_user = m.role == ChatRole::User;
                                        let msg_ck = format!("msg-{idx}");
                                        let is_msg_copied =
                                            composer_state.copied_key.as_deref()
                                                == Some(msg_ck.as_str());
                                        let copy_cb = on_copy.clone();
                                        let copy_txt = m.content.clone();
                                        let rel_ts = format_relative_time(m.timestamp);

                                        let msg_div = if is_user {
                                            let reuse_cb = on_reuse.clone();
                                            let reuse_txt = m.content.clone();
                                            div()
                                                .w_full()
                                                .flex()
                                                .flex_col()
                                                .items_end()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .max_w(px(540.0))
                                                        .px(px(16.0))
                                                        .py(px(10.0))
                                                        .rounded(px(20.0))
                                                        .bg(color(AI_SURFACE_ELEVATED))
                                                        .text_size(px(14.0))
                                                        .line_height(px(21.0))
                                                        .text_color(color(TEXT_PRIMARY))
                                                        .child(m.content.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(2.0))
                                                        .pr(px(4.0))
                                                        .child(msg_action_btn(
                                                            ("chat-user-copy", idx),
                                                            if is_msg_copied {
                                                                "check"
                                                            } else {
                                                                "copy"
                                                            },
                                                            if is_msg_copied {
                                                                "Copied"
                                                            } else {
                                                                "Copy"
                                                            },
                                                            is_msg_copied,
                                                            Rc::new(move |w, cx| {
                                                                copy_cb(
                                                                    msg_ck.clone(),
                                                                    copy_txt.clone(),
                                                                    w,
                                                                    cx,
                                                                );
                                                            }),
                                                        ))
                                                        .child(msg_action_btn(
                                                            ("chat-user-reuse", idx),
                                                            "pencil",
                                                            "Reuse",
                                                            false,
                                                            Rc::new(move |w, cx| {
                                                                reuse_cb(reuse_txt.clone(), w, cx);
                                                            }),
                                                        )),
                                                )
                                        } else {
                                            let assistant_label = badge_for_msgs.clone();
                                            let regen_cb = on_regen.clone();
                                            let dbg_cb = on_debug.clone();
                                            div()
                                                .w_full()
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0))
                                                // Editorial open assistant header
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(8.0))
                                                        .child(
                                                            img(provider_color_image(
                                                                composer_state.provider,
                                                            ))
                                                            .size(px(16.0))
                                                            .rounded(px(4.0)),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(12.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(color(TEXT_PRIMARY))
                                                                .child(assistant_label),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(color(TEXT_TERTIARY))
                                                                .child(rel_ts),
                                                        ),
                                                )
                                                // Borderless full-width markdown/LaTeX body
                                                .child(
                                                    div().pl(px(24.0)).child(
                                                        render_assistant_markdown(
                                                            &format!("m{idx}"),
                                                            &m.content,
                                                            composer_state.copied_key.as_deref(),
                                                            &on_copy,
                                                            &on_apply_code,
                                                        ),
                                                    ),
                                                )
                                                // Quiet bottom action bar (ChatGPT / Gemini style)
                                                .child(
                                                    div()
                                                        .pl(px(20.0))
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(2.0))
                                                        .child(msg_action_btn(
                                                            ("chat-asst-copy", idx),
                                                            if is_msg_copied {
                                                                "check"
                                                            } else {
                                                                "copy"
                                                            },
                                                            if is_msg_copied {
                                                                "Copied"
                                                            } else {
                                                                "Copy"
                                                            },
                                                            is_msg_copied,
                                                            Rc::new(move |w, cx| {
                                                                copy_cb(
                                                                    msg_ck.clone(),
                                                                    copy_txt.clone(),
                                                                    w,
                                                                    cx,
                                                                );
                                                            }),
                                                        ))
                                                        .child(msg_action_btn(
                                                            ("chat-asst-regen", idx),
                                                            "rotate_ccw",
                                                            "Regenerate",
                                                            false,
                                                            Rc::new(move |w, cx| {
                                                                regen_cb(idx, w, cx);
                                                            }),
                                                        ))
                                                        .child(msg_action_btn(
                                                            ("chat-asst-dbg", idx),
                                                            "waveform",
                                                            "Debug",
                                                            false,
                                                            Rc::new(move |w, cx| {
                                                                dbg_cb(w, cx);
                                                            }),
                                                        )),
                                                )
                                        };
                                        anim::slide_up_fade(
                                            ("chat-msg-anim", idx),
                                            180,
                                            8.0,
                                            msg_div,
                                        )
                                    }))
                                    // Live streaming assistant response
                                    .when(composer_state.is_busy, |d| {
                                        let status = composer_state
                                            .live_status_text
                                            .clone()
                                            .unwrap_or_else(|| "Connecting… 0.0s".to_string());
                                        d.child(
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
                                                        .gap(px(8.0))
                                                        .child(anim::pulse_opacity(
                                                            "chat-stream-emblem-pulse",
                                                            1050,
                                                            0.35,
                                                            1.0,
                                                            div().child(
                                                                img(provider_color_image(
                                                                    composer_state.provider,
                                                                ))
                                                                .size(px(16.0))
                                                                .rounded(px(4.0)),
                                                            ),
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.0))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(color(
                                                                    if composer_state.slow_warning {
                                                                        ACCENT_WARNING
                                                                    } else {
                                                                        TEXT_SECONDARY
                                                                    },
                                                                ))
                                                                .child(status),
                                                        ),
                                                )
                                                .when(!streaming_preview.is_empty(), |b| {
                                                    b.child(
                                                        div().pl(px(24.0)).child(
                                                            render_assistant_markdown(
                                                                "stream",
                                                                streaming_preview,
                                                                composer_state
                                                                    .copied_key
                                                                    .as_deref(),
                                                                &on_copy,
                                                                &on_apply_code,
                                                            ),
                                                        ),
                                                    )
                                                }),
                                        )
                                    }),
                            ),
                    )
                    .flex_1()
                    .into_any_element()
                })
                // Floating circular scroll-to-bottom button (Claude / Grok / Mistral pattern)
                .when(show_scroll_bottom, |wrap| {
                    wrap.child(anim::slide_from_bottom_abs(
                        "chat-scroll-bottom-anim",
                        150,
                        12.0,
                        8.0,
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .id("chat-scroll-to-bottom-btn")
                                    .size(px(32.0))
                                    .rounded(radius_pill())
                                    .bg(color(AI_COMPOSER_BG_FOCUSED))
                                    .border_1()
                                    .border_color(color(AI_COMPOSER_BORDER_FOCUSED))
                                    .shadow(popover_shadow())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                                    .active(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        scroller_for_btn.scroll_to_bottom(w);
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("chevron_down", 15.0, color(TEXT_PRIMARY))),
                            ),
                    ))
                }),
        )
        // 3. Bottom Composer Area
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .px(px(18.0))
                .pt(px(8.0))
                .pb(px(14.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .when_some(composer_state.popover, |col, pop| {
                    let pop_key = match pop {
                        AiDockPopover::ToolsMenu => 0usize,
                        AiDockPopover::ModelPicker => 1usize,
                    };
                    col.child(
                        div().w_full().max_w(px(720.0)).child(anim::pop_up_fade(
                            ("chat-pop-anim", pop_key),
                            150,
                            8.0,
                            render_composer_popover("chat", pop, composer_state, &actions.dock),
                        )),
                    )
                })
                .when(composer_state.popover.is_none() && composer_state.is_busy, |col| {
                    col.child(
                        div().w_full().max_w(px(720.0)).child(anim::pop_up_fade(
                            "chat-stream-pill-anim",
                            160,
                            6.0,
                            render_live_streaming_pill(composer_state, &actions.dock),
                        )),
                    )
                })
                .child(
                    div().w_full().max_w(px(720.0)).child(render_composer_card(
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

fn header_pill_btn(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .rounded(radius_pill())
        .bg(color(AI_SURFACE_ELEVATED))
        .border_1()
        .border_color(color(AI_COMPOSER_BORDER))
        .cursor_pointer()
        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
        .active(|s| s.bg(color(AI_SURFACE_ACTIVE)).opacity(0.85))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(icon(icon_name, 11.5, color(TEXT_SECONDARY)))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(TEXT_SECONDARY))
                .child(label),
        )
}

fn msg_action_btn(
    id: (&'static str, usize),
    icon_name: &'static str,
    label: &'static str,
    highlighted: bool,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    let fg = if highlighted {
        AI_ACCENT_FAST
    } else {
        TEXT_TERTIARY
    };
    div()
        .id(id)
        .h(px(24.0))
        .px(px(7.0))
        .rounded(radius_pill())
        .cursor_pointer()
        .hover(|s| s.bg(color(AI_SURFACE_ELEVATED)))
        .active(|s| s.bg(color(AI_SURFACE_HOVER)).opacity(0.85))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(icon(icon_name, 11.0, color(fg)))
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(fg))
                .child(label),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_headings_lists_code_and_dividers() {
        let md = "\
# Overview
Here is a paragraph with `\\alpha` and **bold**.

- First item
- Second item

1. Step one
2. Step two

```latex
\\section{Intro}
Hello world.
```

---
Done.";
        let blocks = parse_chat_markdown_blocks(md);
        assert_eq!(
            blocks,
            vec![
                ChatBlock::Heading {
                    level: 1,
                    text: "Overview".to_string()
                },
                ChatBlock::Paragraph("Here is a paragraph with `\\alpha` and **bold**.".to_string()),
                ChatBlock::BulletList(vec!["First item".to_string(), "Second item".to_string()]),
                ChatBlock::NumberedList(vec![
                    ("1.".to_string(), "Step one".to_string()),
                    ("2.".to_string(), "Step two".to_string()),
                ]),
                ChatBlock::CodeBlock {
                    lang: "latex".to_string(),
                    code: "\\section{Intro}\nHello world.".to_string(),
                },
                ChatBlock::Divider,
                ChatBlock::Paragraph("Done.".to_string()),
            ]
        );
    }

    #[test]
    fn parses_unclosed_streaming_code_block_gracefully() {
        let md = "Working on it:\n```tex\n\\begin{align}";
        let blocks = parse_chat_markdown_blocks(md);
        assert_eq!(
            blocks,
            vec![
                ChatBlock::Paragraph("Working on it:".to_string()),
                ChatBlock::CodeBlock {
                    lang: "tex".to_string(),
                    code: "\\begin{align}".to_string(),
                },
            ]
        );
    }

    #[test]
    fn inline_markdown_produces_disjoint_valid_utf8_ranges() {
        let input = "Use `\\textbf{x}` for **strong** emphasis — done!";
        let (plain, hl) = parse_inline_markdown(input);
        assert_eq!(plain, "Use \\textbf{x} for strong emphasis — done!");
        assert_eq!(hl.len(), 2);
        assert_eq!(&plain[hl[0].0.clone()], "\\textbf{x}");
        assert_eq!(&plain[hl[1].0.clone()], "strong");
        assert!(hl[0].0.end <= hl[1].0.start);
        assert!(hl[0].1.background_color.is_some());
        assert_eq!(hl[1].1.font_weight, Some(FontWeight::SEMIBOLD));
    }

    #[test]
    fn code_block_is_applicable_detects_latex_snippets() {
        assert!(code_block_is_applicable("latex", "abc"));
        assert!(code_block_is_applicable("tex", "abc"));
        assert!(code_block_is_applicable("", "abc"));
        assert!(code_block_is_applicable("text", "\\section{A}"));
        assert!(!code_block_is_applicable("json", "{\"ok\": true}"));
    }

    #[test]
    fn formats_model_selector_parts_across_providers() {
        assert_eq!(
            format_model_selector_parts("Gemini", "gemini-2.5-flash"),
            ("Gemini 2.5".to_string(), "Flash".to_string())
        );
        assert_eq!(
            format_model_selector_parts("OpenAI", "gpt-4o-mini"),
            ("GPT-4o".to_string(), "Mini".to_string())
        );
        assert_eq!(
            format_model_selector_parts("Claude", "claude-sonnet-4-20250514"),
            ("Claude Sonnet 4".to_string(), String::new())
        );
        assert_eq!(
            format_model_selector_parts("Claude", "claude-3-5-sonnet-20241022"),
            ("Claude 3.5".to_string(), "Sonnet".to_string())
        );
        assert_eq!(
            format_model_selector_parts("Local", "llama3.2"),
            ("Llama3.2".to_string(), "Local".to_string())
        );
        assert_eq!(
            format_model_selector_parts("Gemini", "   "),
            ("Gemini".to_string(), String::new())
        );
    }

    #[test]
    fn model_picker_list_height_caps_at_five_visible_rows() {
        assert_eq!(model_picker_list_height(0), 32.0);
        assert_eq!(model_picker_list_height(1), 32.0);
        assert_eq!(model_picker_list_height(3), 100.0);
        assert_eq!(model_picker_list_height(5), 168.0);
        assert_eq!(model_picker_list_height(6), 168.0);
        assert_eq!(model_picker_list_height(20), 168.0);
    }
}
