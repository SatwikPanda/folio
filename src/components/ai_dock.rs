use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, App, Bounds, BoxShadow, ContentMask, Corners, Div, Entity, Focusable,
    FontWeight, HighlightStyle, Hsla, MouseButton, ObjectFit, Pixels, RenderImage, StyledText,
    Window, canvas, div, ease_out_quint, img, point, prelude::*, px, size,
};

use crate::app::SidebarDragItem;
use crate::components::text_input::TextInput;
use crate::models::{
    AiContextAttachment, AiProvider, AiReasoningLevel, AttachmentKind, ChatMessage, ChatRole,
    format_relative_time, truncate_attachment_name,
};
use crate::ui::anim;
use crate::ui::assets::{icon, provider_color_image};
use crate::ui::morph_text::MorphingText;
use crate::ui::smooth_scroll::{SmoothScrollHandle, smooth_scroll_y};
use crate::ui::squircle::{
    SquircleButtonStyle, paint_circle_button_styled,
};
use crate::ui::theme::{
    ACCENT_ERROR, ACCENT_WARNING, AI_ACCENT_BLUE, AI_ACCENT_FAST, AI_CODE_BG, AI_CODE_HEADER_BG, AI_COMPOSER_BG,
    AI_COMPOSER_BG_FOCUSED, AI_COMPOSER_BORDER, AI_COMPOSER_BORDER_FOCUSED, AI_DOCK_CARD_BG,
    AI_DOCK_CARD_BG_FOCUSED, AI_DOCK_CARD_BORDER, AI_DOCK_CARD_BORDER_FOCUSED, AI_DOCK_GHOST_HOVER,
    AI_DOCK_SEND_READY_HOVER, AI_DOCK_TRAY_BG, AI_DOCK_TRAY_BORDER, AI_DOCK_TRAY_HOVER,
    AI_INLINE_CODE_BG, AI_POPOVER_BG, AI_SURFACE_ACTIVE, AI_SURFACE_ELEVATED, AI_SURFACE_HOVER,
    BG_CODE, BRAND_BLUE, FONT_MONO, N50, SYNTAX_COMMAND, TEXT_PRIMARY, TEXT_SECONDARY,
    TEXT_TERTIARY, TOOLS_BG, TOOLS_BG_HOVER, TOOLS_TEXT, color, color_alpha, composer_shadow,
    menu_shadow, popover_shadow, provider_accent_color, radius_pill,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiDockPopover {
    ToolsMenu,
    ProjectFilePicker,
    ReasoningPicker,
    ModelPicker,
}

pub const REASONING_SLIDER_WIDTH_PX: f32 = 236.0;
pub const REASONING_SLIDER_HEIGHT_PX: f32 = 28.0;
pub const REASONING_THUMB_SIZE_PX: f32 = 30.0;

pub fn reasoning_slider_frac_from_x(mouse_x: f32, track_x: f32, track_w: f32) -> f32 {
    if track_w <= 1.0 {
        return 1.0 / 3.0;
    }
    let pad = REASONING_THUMB_SIZE_PX * 0.5;
    let usable = (track_w - REASONING_THUMB_SIZE_PX).max(1.0);
    ((mouse_x - (track_x + pad)) / usable).clamp(0.0, 1.0)
}

pub fn reasoning_level_from_slider_x(
    mouse_x: f32,
    track_x: f32,
    track_w: f32,
) -> AiReasoningLevel {
    if track_w <= 1.0 {
        return AiReasoningLevel::Medium;
    }
    let t = reasoning_slider_frac_from_x(mouse_x, track_x, track_w);
    let idx = (t * 3.0).round() as usize;
    AiReasoningLevel::from_index(idx)
}

fn reasoning_level_fraction(level: AiReasoningLevel) -> f32 {
    level.index() as f32 / 3.0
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
        paused: bool,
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
    pub show_diagnostics: bool,
    pub attach_file: bool,
    pub attach_diagnostics: bool,
    pub reasoning_level: AiReasoningLevel,
    pub reasoning_prev_frac: f32,
    pub reasoning_drag_frac: Option<f32>,
    pub dragging_reasoning_slider: bool,
    pub reasoning_anim_seq: u64,
    pub reasoning_slider_bounds: Rc<Cell<[f32; 2]>>,
    pub attachments: Vec<AiContextAttachment>,
    pub project_files: Vec<String>,
    pub dock_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub is_drag_over: bool,
    pub drag_over_count: usize,
    pub drag_blur_image: Option<Arc<RenderImage>>,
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
    pub pkg_download_progress: Option<crate::app::PackageDownloadProgress>,
    pub pkg_download_hovered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AiGlowMode {
    Inactive,
    Loading,
    Voice {
        level: f32,
        live_transcribing: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub struct AiGlowAnimState {
    pub phase: f32,
    pub visibility: f32,
    pub smoothed_level: f32,
    pub peak_level: f32,
    pub last_frame: Option<Instant>,
}

impl AiGlowAnimState {
    /// Advances animation state for the current frame.
    /// Returns `true` if another animation frame should be requested.
    pub fn step(&mut self, mode: AiGlowMode, now: Instant) -> bool {
        let dt = match self.last_frame {
            Some(prev) => now.saturating_duration_since(prev).as_secs_f32().clamp(1.0 / 240.0, 0.05),
            None => 1.0 / 60.0,
        };
        self.last_frame = Some(now);

        match mode {
            AiGlowMode::Inactive => {
                let alpha = 1.0 - (-dt * 6.5).exp();
                self.visibility += (0.0 - self.visibility) * alpha;
                self.smoothed_level *= (-dt * 6.0).exp();
                self.peak_level *= (-dt * 5.0).exp();
                self.phase = (self.phase + dt * 0.35).rem_euclid(1000.0);
                if self.visibility < 0.005 {
                    self.visibility = 0.0;
                    self.smoothed_level = 0.0;
                    self.peak_level = 0.0;
                    self.last_frame = None;
                    return false;
                }
                true
            }
            AiGlowMode::Loading => {
                let vis_alpha = 1.0 - (-dt * 8.5).exp();
                self.visibility += (1.0 - self.visibility) * vis_alpha;
                self.phase = (self.phase + dt * 0.42).rem_euclid(1000.0);
                let target = 0.32 + 0.14 * (self.phase * 1.4).sin();
                let lvl_alpha = 1.0 - (-dt * 5.5).exp();
                self.smoothed_level += (target - self.smoothed_level) * lvl_alpha;
                self.peak_level = self.peak_level * (-dt * 2.6).exp();
                if self.smoothed_level > self.peak_level {
                    self.peak_level = self.smoothed_level;
                }
                true
            }
            AiGlowMode::Voice {
                level,
                live_transcribing,
            } => {
                let vis_alpha = 1.0 - (-dt * 8.5).exp();
                self.visibility += (1.0 - self.visibility) * vis_alpha;
                let boosted = level.clamp(0.0, 1.0).powf(0.62);
                let target = if live_transcribing {
                    boosted.max(0.18)
                } else {
                    boosted
                };
                let rate = if target > self.smoothed_level {
                    22.0
                } else {
                    7.5
                };
                let lvl_alpha = 1.0 - (-dt * rate).exp();
                self.smoothed_level += (target - self.smoothed_level) * lvl_alpha;
                let decayed_peak = self.peak_level * (-dt * 3.2).exp();
                self.peak_level = target.max(decayed_peak);
                self.phase = (self.phase + dt * (0.35 + self.smoothed_level * 1.15)).rem_euclid(1000.0);
                true
            }
        }
    }
}

pub fn resolve_ai_glow_mode(is_busy: bool, voice_state: VoiceInputState) -> AiGlowMode {
    match voice_state {
        VoiceInputState::Recording {
            level,
            live_transcribing,
            paused,
            ..
        } => {
            if paused {
                AiGlowMode::Voice {
                    level: 0.06,
                    live_transcribing: false,
                }
            } else {
                AiGlowMode::Voice {
                    level,
                    live_transcribing,
                }
            }
        }
        VoiceInputState::Transcribing => AiGlowMode::Loading,
        VoiceInputState::Idle => {
            if is_busy {
                AiGlowMode::Loading
            } else {
                AiGlowMode::Inactive
            }
        }
    }
}

/// Cyclic 5-stop iridescent aura palette matching the reference glow:
/// magenta → violet → cyan → cobalt → coral → magenta.
pub fn sample_aura_color(t: f32) -> Hsla {
    const STOPS: [(f32, f32, f32); 5] = [
        (1.000, 0.165, 0.522), // #ff2a85 magenta
        (0.576, 0.200, 0.918), // #9333ea violet
        (0.133, 0.827, 0.933), // #22d3ee cyan
        (0.231, 0.510, 0.965), // #3b82f6 cobalt
        (1.000, 0.420, 0.290), // #ff6b4a coral
    ];
    let n = STOPS.len();
    let wrapped = t.rem_euclid(1.0) * (n as f32);
    let idx = (wrapped.floor() as usize) % n;
    let next_idx = (idx + 1) % n;
    let frac = wrapped.fract();
    // Smoothstep interpolation avoids hard seams at palette stops.
    let s = frac * frac * (3.0 - 2.0 * frac);
    let a = STOPS[idx];
    let b = STOPS[next_idx];
    let r = a.0 + (b.0 - a.0) * s;
    let g = a.1 + (b.1 - a.1) * s;
    let bl = a.2 + (b.2 - a.2) * s;
    gpui::Rgba {
        r,
        g,
        b: bl,
        a: 1.0,
    }
    .into()
}

/// Animated luminous multi-stop gradient glowing border rising from the bottom
/// edge below the AI chatbox. Click-through (non-occluding) and stops scheduling
/// frames when completely faded out.
pub fn render_ai_bottom_glow(
    mode: AiGlowMode,
    glow_state: Rc<RefCell<AiGlowAnimState>>,
    live_recorder: Option<Arc<crate::services::voice::AudioRecorder>>,
) -> Div {
    div().absolute().inset_0().size_full().child(
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let effective_mode = match mode {
                    AiGlowMode::Voice {
                        level,
                        live_transcribing,
                    } => {
                        let live_level = live_recorder
                            .as_ref()
                            .map(|rec| rec.level())
                            .unwrap_or(level);
                        AiGlowMode::Voice {
                            level: live_level,
                            live_transcribing,
                        }
                    }
                    other => other,
                };

                let (vis, lvl, peak, phase, keep_animating) = {
                    let mut st = glow_state.borrow_mut();
                    let keep = st.step(effective_mode, Instant::now());
                    (st.visibility, st.smoothed_level, st.peak_level, st.phase, keep)
                };

                if keep_animating {
                    window.request_animation_frame();
                }

                if vis <= 0.001 {
                    return;
                }

                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                if w < 16.0 || h < 16.0 {
                    return;
                }

                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let energy = (lvl * 0.7 + peak * 0.3).clamp(0.0, 1.0);

                    // Layer 1: Wide multi-color aurora bloom across the full window bottom.
                    // Pure overlapping GPU analytic Gaussian pods (zero vertical seams, zero hard line).
                    const BLOOM_COUNT: usize = 10;
                    let seg_w = w / (BLOOM_COUNT as f32);
                    for i in 0..BLOOM_COUNT {
                        let u = (i as f32 + 0.5) / (BLOOM_COUNT as f32);
                        let wave = 0.5 + 0.5 * (phase * 1.65 + u * std::f32::consts::TAU).sin();
                        let col = sample_aura_color(u * 0.95 - phase * 0.22);
                        let bloom_alpha = ((0.42 + 0.42 * energy) + 0.12 * wave) * vis;
                        let blur = (78.0 + 58.0 * energy + 22.0 * wave).max(seg_w * 0.65);
                        let spread = 18.0 + 22.0 * energy + 6.0 * wave;
                        let pill_w = seg_w * 1.95;
                        let pill_h = 26.0 + 18.0 * energy;
                        let center_x = f32::from(bounds.left()) + u * w;
                        let shadow_bounds = Bounds::new(
                            point(
                                px(center_x - pill_w * 0.5),
                                bounds.bottom() + px(14.0 - 4.0 * wave * energy),
                            ),
                            size(px(pill_w), px(pill_h)),
                        );
                        window.paint_shadows(
                            shadow_bounds,
                            Corners::all(px(pill_h * 0.5)),
                            &[BoxShadow {
                                color: col.opacity(bloom_alpha.clamp(0.0, 0.94)),
                                offset: point(px(0.0), px(-10.0 - 16.0 * energy)),
                                blur_radius: px(blur),
                                spread_radius: px(spread),
                            }],
                        );
                    }

                    // Layer 2: Concentrated seamless bottom glow ribbon using overlapping Gaussian pods
                    // (replaces discrete paint_quad strips so there is zero color banding).
                    const CORE_COUNT: usize = 14;
                    let core_w = w / (CORE_COUNT as f32);
                    for i in 0..CORE_COUNT {
                        let u = (i as f32 + 0.5) / (CORE_COUNT as f32);
                        let wave = 0.5 + 0.5 * (phase * 2.0 + u * std::f32::consts::TAU).sin();
                        let col = sample_aura_color(u * 0.95 - phase * 0.22);
                        let core_alpha = ((0.50 + 0.36 * energy) + 0.08 * wave) * vis;
                        let blur = (36.0 + 28.0 * energy + 10.0 * wave).max(core_w * 0.50);
                        let spread = 6.0 + 10.0 * energy;
                        let pill_w = core_w * 1.90;
                        let pill_h = 18.0 + 10.0 * energy;
                        let center_x = f32::from(bounds.left()) + u * w;
                        let shadow_bounds = Bounds::new(
                            point(px(center_x - pill_w * 0.5), bounds.bottom() + px(12.0)),
                            size(px(pill_w), px(pill_h)),
                        );
                        window.paint_shadows(
                            shadow_bounds,
                            Corners::all(px(pill_h * 0.5)),
                            &[BoxShadow {
                                color: col.opacity(core_alpha.clamp(0.0, 0.94)),
                                offset: point(px(0.0), px(-6.0 - 8.0 * energy)),
                                blur_radius: px(blur),
                                spread_radius: px(spread),
                            }],
                        );
                    }

                    // Layer 3: Soft bottom-left & bottom-right outer corner aura (zero hard side line).
                    let side_h = ((120.0 + 135.0 * energy) * vis).min(h * 0.65);
                    let left_col = sample_aura_color(0.0 - phase * 0.22);
                    let right_col = sample_aura_color(0.95 - phase * 0.22);

                    for (is_left, col) in [(true, left_col), (false, right_col)] {
                        let x_glow = if is_left {
                            bounds.left() - px(22.0)
                        } else {
                            bounds.right() + px(8.0)
                        };
                        window.paint_shadows(
                            Bounds::new(
                                point(x_glow, bounds.bottom() - px(side_h * 0.78)),
                                size(px(14.0), px(side_h * 0.84)),
                            ),
                            Corners::all(px(7.0)),
                            &[BoxShadow {
                                color: col.opacity(((0.40 + 0.34 * energy) * vis).clamp(0.0, 0.9)),
                                offset: point(px(if is_left { 10.0 } else { -10.0 }), px(-4.0)),
                                blur_radius: px(46.0 + 38.0 * energy),
                                spread_radius: px(6.0 + 10.0 * energy),
                            }],
                        );
                    }
                });
            },
        )
        .size_full(),
    )
}

pub struct AiDockActions {
    pub on_submit_prompt: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_stop: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_popover: Rc<dyn Fn(AiDockPopover, &mut Window, &mut App)>,
    pub on_open_popover: Rc<dyn Fn(AiDockPopover, &mut Window, &mut App)>,
    pub on_close_popover: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_begin_reasoning_slider_drag: Rc<dyn Fn(f32, &mut Window, &mut App)>,
    pub on_drag_reasoning_slider: Rc<dyn Fn(f32, &mut Window, &mut App)>,
    pub on_end_reasoning_slider_drag: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_attach_file: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_attach_diagnostics: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_pick_context_files: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_project_file_context: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_remove_attachment: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_drop_sidebar_file: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_drop_external_files: Rc<dyn Fn(Vec<PathBuf>, &mut Window, &mut App)>,
    pub on_clear_selection: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_quick_prompt: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_select_provider: Rc<dyn Fn(AiProvider, &mut Window, &mut App)>,
    pub on_select_model: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_refresh_models: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_settings: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_debug: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_voice: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_voice_pause: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_hover_pkg_download: Rc<dyn Fn(bool, &mut Window, &mut App)>,
}

fn popover_anim_key(pop: AiDockPopover) -> usize {
    match pop {
        AiDockPopover::ToolsMenu => 0,
        AiDockPopover::ProjectFilePicker => 1,
        AiDockPopover::ReasoningPicker => 2,
        AiDockPopover::ModelPicker => 3,
    }
}

/// Compact circular progress ring + `downloaded/total` counter for the chatbox upper context tray.
fn render_circular_pkg_progress(
    id_prefix: &'static str,
    prog: &crate::app::PackageDownloadProgress,
    on_hover: Rc<dyn Fn(bool, &mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    let active = prog.active;
    let fill_frac = if active {
        prog.fraction().clamp(0.08, 1.0)
    } else {
        1.0
    };
    let accent = if active {
        0x4b8df8
    } else if prog.failed > 0 && prog.succeeded == 0 {
        0xf87171
    } else {
        0x4ade80
    };

    div()
        .id((id_prefix, 106u64))
        .h(px(26.0))
        .px(px(6.0))
        .rounded(px(8.0))
        .cursor_default()
        .hover(|s| s.bg(color(AI_DOCK_TRAY_HOVER)))
        .on_hover(move |hovered, w, cx| {
            on_hover(*hovered, w, cx);
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .flex_shrink_0()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let cx_p = bounds.origin.x + bounds.size.width * 0.5;
                    let cy_p = bounds.origin.y + bounds.size.height * 0.5;
                    let r = 5.5_f32;
                    let track_pts: Vec<_> = (0..28)
                        .map(|i| {
                            let a = (i as f32 / 28.0) * std::f32::consts::TAU;
                            point(cx_p + px(a.cos() * r), cy_p + px(a.sin() * r))
                        })
                        .collect();
                    let mut tb = gpui::PathBuilder::stroke(px(1.8));
                    tb.add_polygon(&track_pts, true);
                    if let Ok(tp) = tb.build() {
                        window.paint_path(tp, color_alpha(0xffffff28));
                    }

                    let is_full = fill_frac >= 0.999;
                    let start_angle = -std::f32::consts::FRAC_PI_2;
                    let sweep = fill_frac * std::f32::consts::TAU;
                    let segs = ((fill_frac * 28.0).ceil() as usize).clamp(4, 28);
                    let arc_pts: Vec<_> = (0..=segs)
                        .map(|i| {
                            let a = start_angle + sweep * (i as f32 / segs as f32);
                            point(cx_p + px(a.cos() * r), cy_p + px(a.sin() * r))
                        })
                        .collect();
                    let mut ab = gpui::PathBuilder::stroke(px(1.8));
                    ab.add_polygon(&arc_pts, is_full);
                    if let Ok(ap) = ab.build() {
                        window.paint_path(ap, color(accent));
                    }
                },
            )
            .size(px(15.0))
            .flex_shrink_0(),
        )
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(format!("{}/{}", prog.completed, prog.total)),
        )
}

/// Floating hover tooltip above the chatbox right side listing active, completed, and queued packages.
fn render_pkg_download_tooltip(prog: &crate::app::PackageDownloadProgress) -> Div {
    let title = if prog.active {
        "Downloading packages"
    } else if prog.failed > 0 && prog.succeeded == 0 {
        "Package downloads failed"
    } else {
        "Packages ready"
    };

    // Build up to 5 compact rows prioritizing: active, latest completed, upcoming queued.
    let mut rows: Vec<(String, &'static str, u32)> = Vec::new();
    let max_rows = 5usize;
    let cur_name = prog.current_package.as_deref();
    if prog.active
        && let Some(cur) = cur_name
    {
        rows.push((cur.to_string(), "downloading", 0x6ea8fe));
    }
    for (name, ok) in prog.completed_status.iter().rev() {
        if rows.len() >= max_rows {
            break;
        }
        if *ok {
            rows.push((name.clone(), "check", 0x4ade80));
        } else {
            rows.push((name.clone(), "close", 0xf87171));
        }
    }
    let done_count = prog.completed_status.len();
    let queued: Vec<&String> = prog
        .packages
        .iter()
        .filter(|p| {
            cur_name != Some(p.as_str())
                && !prog.completed_status.iter().any(|(d, _)| d == *p)
        })
        .collect();
    let mut shown_queued = 0usize;
    for q in &queued {
        if rows.len() >= max_rows {
            break;
        }
        rows.push(((*q).clone(), "queued", TEXT_TERTIARY));
        shown_queued += 1;
    }
    let hidden_count = prog
        .total
        .saturating_sub(done_count + usize::from(prog.active && cur_name.is_some()) + shown_queued);

    div()
        .w(px(248.0))
        .rounded(px(12.0))
        .bg(color(AI_POPOVER_BG))
        .border_1()
        .border_color(color(AI_COMPOSER_BORDER))
        .shadow(popover_shadow())
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_SECONDARY))
                        .child(format!("{}/{}", prog.completed, prog.total)),
                ),
        )
        .children(rows.into_iter().map(|(name, kind, col)| {
            let status_txt = match kind {
                "downloading" => "downloading…",
                "check" => "done",
                "close" => "failed",
                _ => "queued",
            };
            div()
                .w_full()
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
                        .overflow_hidden()
                        .when(kind == "downloading", |r| {
                            r.child(icon("download", 11.5, color(col)))
                        })
                        .when(kind == "check", |r| {
                            r.child(icon("check", 11.5, color(col)))
                        })
                        .when(kind == "close", |r| {
                            r.child(icon("close", 10.0, color(col)))
                        })
                        .when(kind == "queued", |r| {
                            r.child(
                                div()
                                    .size(px(5.0))
                                    .mx(px(3.0))
                                    .rounded(radius_pill())
                                    .bg(color_alpha(0xffffff38)),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(11.5))
                                .text_color(if kind == "queued" {
                                    color(TEXT_TERTIARY)
                                } else {
                                    color(TEXT_PRIMARY)
                                })
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(10.5))
                        .text_color(color(col))
                        .child(status_txt),
                )
        }))
        .when(hidden_count > 0, |col| {
            col.child(
                div()
                    .text_size(px(10.5))
                    .text_color(color(TEXT_TERTIARY))
                    .child(format!("+{hidden_count} more")),
            )
        })
        .child(
            div()
                .pt(px(4.0))
                .border_t_1()
                .border_color(color(AI_COMPOSER_BORDER))
                .text_size(px(10.5))
                .text_color(color(TEXT_TERTIARY))
                .child("Sandboxed in app cache"),
        )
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
            let pop_key = popover_anim_key(pop);
            col.child(anim::pop_up_fade(
                ("dock-pop-anim", pop_key),
                170,
                10.0,
                render_composer_popover("dock", pop, state, &actions),
            ))
        })
        // Right-aligned hover tooltip above the chatbox context tray during package downloads.
        .when(state.pkg_download_hovered && state.popover.is_none(), |col| {
            col.when_some(state.pkg_download_progress.as_ref(), |col, prog| {
                col.child(
                    div()
                        .w_full()
                        .pr(px(14.0))
                        .flex()
                        .flex_row()
                        .justify_end()
                        .child(render_pkg_download_tooltip(prog)),
                )
            })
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

#[allow(dead_code)]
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
                .when(state.show_diagnostics, |row| {
                    row.child(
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
                })
                .child(
                    div()
                        .id("ai-dock-stop-pill")
                        .px(px(9.0))
                        .py(px(2.5))
                        .rounded(radius_pill())
                        .bg(color(BRAND_BLUE))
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
                        .child(div().size(px(7.0)).rounded(px(1.5)).bg(color(N50)))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(N50))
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
    let on_toggle_reasoning = actions.on_toggle_popover.clone();
    let on_toggle_models = actions.on_toggle_popover.clone();
    let on_toggle_file_picker = actions.on_toggle_popover.clone();
    let on_toggle_file = actions.on_toggle_attach_file.clone();
    let on_toggle_diag = actions.on_toggle_attach_diagnostics.clone();
    let on_clear_sel = actions.on_clear_selection.clone();
    let on_submit = actions.on_submit_prompt.clone();
    let on_stop = actions.on_stop.clone();
    let on_debug = actions.on_open_ai_debug.clone();
    let on_toggle_voice = actions.on_toggle_voice.clone();
    let on_toggle_voice_pause = actions.on_toggle_voice_pause.clone();
    let on_hover_pkg_download = actions.on_hover_pkg_download.clone();
    let on_settings = actions.on_open_ai_settings.clone();
    let on_drop_sidebar = actions.on_drop_sidebar_file.clone();
    let on_drop_external = actions.on_drop_external_files.clone();
    let on_remove_att = actions.on_remove_attachment.clone();
    let dock_bounds_cell = state.dock_bounds.clone();

    let has_api_key = state.has_api_key;
    let is_busy = state.is_busy;
    let tools_open = state.popover == Some(AiDockPopover::ToolsMenu);
    let file_picker_open = state.popover == Some(AiDockPopover::ProjectFilePicker);
    let reasoning_open = state.popover == Some(AiDockPopover::ReasoningPicker);
    let model_open = state.popover == Some(AiDockPopover::ModelPicker);
    let (model_primary, model_secondary) =
        format_model_selector_parts(state.provider_label, &state.active_model_id);
    let can_send = has_text || !state.attachments.is_empty();
    let active_file_short = truncate_attachment_name(&state.active_file, 26);
    let att_count = state.attachments.len();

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
        .flex()
        .flex_col()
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
                // Left context buttons: active file, diagnostics, context file picker, optional selection pill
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
                                            .child(active_file_short),
                                    ),
                            )
                        })
                        .when(state.show_diagnostics, |row| {
                            let on_td = on_toggle_diag.clone();
                            row.child(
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
                                    ),
                            )
                        })
                        .child({
                            let ctx_fg = if file_picker_open || att_count > 0 {
                                TOOLS_TEXT
                            } else {
                                TEXT_TERTIARY
                            };
                            div()
                                .id((id_prefix, 105u64))
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(8.0))
                                .when(file_picker_open, |d| d.bg(color(AI_DOCK_TRAY_HOVER)))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .flex_shrink_0()
                                .hover(|s| s.bg(color(AI_DOCK_TRAY_HOVER)))
                                .active(|s| s.opacity(0.8))
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_toggle_file_picker(AiDockPopover::ProjectFilePicker, w, cx);
                                })
                                .child(icon("plus", 12.0, color(ctx_fg)))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(ctx_fg))
                                        .whitespace_nowrap()
                                        .child(if att_count > 0 {
                                            format!(
                                                "{att_count} {}",
                                                if att_count == 1 { "file" } else { "files" }
                                            )
                                        } else {
                                            "Context".to_string()
                                        }),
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
                // Right side: package download circular progress ring + optional telemetry pill
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .when_some(state.pkg_download_progress.as_ref(), |right, prog| {
                            right.child(render_circular_pkg_progress(
                                id_prefix,
                                prog,
                                on_hover_pkg_download.clone(),
                            ))
                        })
                        .when(state.show_diagnostics, |right| {
                            right.when_some(state.telemetry_pill.as_ref(), |right, pill| {
                                let on_dbg = on_debug.clone();
                                let pill_col = if state.has_error {
                                    ACCENT_ERROR
                                } else if state.slow_warning {
                                    ACCENT_WARNING
                                } else {
                                    TEXT_TERTIARY
                                };
                                right.child(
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
                            })
                        }),
                ),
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
                .overflow_hidden()
                .occlude()
                .on_drop::<SidebarDragItem>(move |item, w, cx| {
                    if let SidebarDragItem::File(rel) = item {
                        cx.stop_propagation();
                        on_drop_sidebar(rel.clone(), w, cx);
                    }
                })
                .on_drop::<gpui::ExternalPaths>(move |paths, w, cx| {
                    cx.stop_propagation();
                    on_drop_external(paths.paths().to_vec(), w, cx);
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if !is_busy {
                        window.focus(&focus_outer);
                    }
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
                .gap(px(12.0))
                // Bounds tracker for AI-dock-only drag blur overlay
                .child(
                    canvas(
                        move |bounds, _, _| {
                            dock_bounds_cell.set(bounds);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                // Row 0: Attached files preview strip (images show thumbnails, PDFs/docs show icon cards)
                .when(!state.attachments.is_empty(), |card| {
                    card.child(
                        div()
                            .w_full()
                            .px(px(4.0))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .children(state.attachments.iter().enumerate().map(|(i, att)| {
                                render_attachment_tile(
                                    id_prefix,
                                    i,
                                    att,
                                    on_remove_att.clone(),
                                )
                            })),
                    )
                })
                // Row 1: Prompt input (dimmed & locked while AI is responding)
                .child(
                    div()
                        .relative()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .px(px(6.0))
                        .min_h(px(24.0))
                        .when(is_busy, |d| d.opacity(0.42))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            if !is_busy {
                                window.focus(&input_focus);
                            }
                        })
                        .child(input.clone())
                        .when(is_busy, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .cursor_default()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    }),
                            )
                        }),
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
                        // Left controls: + tools button only (Fast/Reason removed)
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
                                        .when(!is_busy && tools_open, |d| {
                                            d.bg(color(TOOLS_BG))
                                                .border_1()
                                                .border_color(color(TOOLS_BG_HOVER))
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(is_busy, |d| d.opacity(0.35).cursor_default())
                                        .when(!is_busy, |d| {
                                            d.cursor_pointer()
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
                                                    on_toggle_tools(
                                                        AiDockPopover::ToolsMenu,
                                                        w,
                                                        cx,
                                                    );
                                                })
                                        })
                                        .child(icon(
                                            if tools_open && !is_busy {
                                                "close"
                                            } else {
                                                "plus"
                                            },
                                            if tools_open && !is_busy { 12.5 } else { 16.0 },
                                            color(if tools_open && !is_busy {
                                                TOOLS_TEXT
                                            } else {
                                                TEXT_PRIMARY
                                            }),
                                        )),
                                ),
                        )
                        // Right controls: Reasoning & Model smoothly animate out when Voice is active,
                        // replaced by the floating light voice pill (Reference Image 1) with spring entrance.
                        .child({
                            let vs = state.voice_state;
                            let active_here = state.voice_active_here;
                            let is_recording = matches!(vs, VoiceInputState::Recording { .. });
                            let is_transcribing = matches!(vs, VoiceInputState::Transcribing);
                            let show_expanded = active_here && (is_recording || is_transcribing);
                            let voice_mode_active =
                                (is_recording && (active_here || !is_busy))
                                    || (show_expanded && is_transcribing);

                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                // Model + Reasoning controls (collapse away while recording)
                                .when(!voice_mode_active, |row| {
                                    row.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .id((id_prefix, 6u64))
                                                    .size(px(30.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(9.0))
                                                    .when(!is_busy && reasoning_open, |d| {
                                                        d.bg(color(TOOLS_BG))
                                                            .border_1()
                                                            .border_color(color(TOOLS_BG_HOVER))
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when(is_busy, |d| {
                                                        d.opacity(0.35).cursor_default()
                                                    })
                                                    .when(!is_busy, |d| {
                                                        d.cursor_pointer()
                                                            .hover(|s| {
                                                                s.bg(color(if reasoning_open {
                                                                    TOOLS_BG_HOVER
                                                                } else {
                                                                    AI_DOCK_GHOST_HOVER
                                                                }))
                                                            })
                                                            .active(|s| s.opacity(0.78))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                move |_, w, cx| {
                                                                    cx.stop_propagation();
                                                                    on_toggle_reasoning(
                                                                        AiDockPopover::ReasoningPicker,
                                                                        w,
                                                                        cx,
                                                                    );
                                                                },
                                                            )
                                                    })
                                                    .child(icon(
                                                        "reasoning_sliders",
                                                        15.0,
                                                        color(if reasoning_open && !is_busy {
                                                            TOOLS_TEXT
                                                        } else {
                                                            TEXT_SECONDARY
                                                        }),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id((id_prefix, 3u64))
                                                    .h(px(30.0))
                                                    .px(px(9.0))
                                                    .rounded(px(9.0))
                                                    .when(!is_busy && model_open, |d| {
                                                        d.bg(color(TOOLS_BG))
                                                            .border_1()
                                                            .border_color(color(TOOLS_BG_HOVER))
                                                    })
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .when(is_busy, |d| {
                                                        d.opacity(0.35).cursor_default()
                                                    })
                                                    .when(!is_busy, |d| {
                                                        d.cursor_pointer()
                                                            .hover(|s| {
                                                                s.bg(color(if model_open {
                                                                    TOOLS_BG_HOVER
                                                                } else {
                                                                    AI_DOCK_GHOST_HOVER
                                                                }))
                                                            })
                                                            .active(|s| s.opacity(0.8))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                move |_, w, cx| {
                                                                    cx.stop_propagation();
                                                                    if has_api_key {
                                                                        on_toggle_models(
                                                                            AiDockPopover::ModelPicker,
                                                                            w,
                                                                            cx,
                                                                        );
                                                                    } else {
                                                                        on_settings(w, cx);
                                                                    }
                                                                },
                                                            )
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
                                                            .when(
                                                                !model_secondary.is_empty(),
                                                                |row| {
                                                                    row.child(
                                                                        div()
                                                                            .text_size(px(13.0))
                                                                            .font_weight(
                                                                                FontWeight::NORMAL,
                                                                            )
                                                                            .text_color(
                                                                                if model_open {
                                                                                    color_alpha(
                                                                                        0xade8f0aa,
                                                                                    )
                                                                                } else {
                                                                                    color(
                                                                                        TEXT_TERTIARY,
                                                                                    )
                                                                                },
                                                                            )
                                                                            .whitespace_nowrap()
                                                                            .child(model_secondary),
                                                                    )
                                                                },
                                                            )
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(icon(
                                                                "lock",
                                                                12.0,
                                                                color(ACCENT_WARNING),
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_size(px(13.0))
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(color(
                                                                        ACCENT_WARNING,
                                                                    ))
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
                                            .with_animation(
                                                (id_prefix, 301u64),
                                                Animation::new(Duration::from_millis(220))
                                                    .with_easing(ease_out_quint()),
                                                |this, t| {
                                                    this.opacity(t)
                                                        .ml(px(6.0 * (1.0 - t)))
                                                },
                                            ),
                                    )
                                })
                                // Voice button OR Spring-animated Light Recording Pill
                                .child({
                                    if is_recording && (active_here || !is_busy) {
                                        let (gpu_ready, paused) = match vs {
                                            VoiceInputState::Recording {
                                                gpu_ready,
                                                paused,
                                                ..
                                            } => (gpu_ready, paused),
                                            _ => (false, false),
                                        };
                                        let (sq_col, label_txt, label_col) = if !gpu_ready {
                                            (0x8c4c50, "Wait", 0x9e6367)
                                        } else if paused {
                                            (0x8c4c50, "Paused", 0x9e6367)
                                        } else {
                                            (0xff3b30, "Speak", 0xff453a)
                                        };
                                        let pill = div()
                                            .h(px(34.0))
                                            .px(px(12.0))
                                            .rounded(radius_pill())
                                            .bg(color(0x0b0c0e))
                                            .border_1()
                                            .border_color(color_alpha(0xffffff22))
                                            .shadow(menu_shadow())
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(9.0))
                                            // Stop + status text
                                            .child(
                                                div()
                                                    .id((id_prefix, 4u64))
                                                    .h(px(26.0))
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(7.0))
                                                    .cursor_pointer()
                                                    .active(|s| s.opacity(0.72))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            on_toggle_voice(w, cx);
                                                        },
                                                    )
                                                    .child(
                                                        div()
                                                            .size(px(11.0))
                                                            .flex_shrink_0()
                                                            .rounded(px(3.0))
                                                            .bg(color(sq_col)),
                                                    )
                                                    .child(
                                                        MorphingText::new(
                                                            "voice-pill-status",
                                                            label_txt,
                                                        )
                                                        .font_size(12.5)
                                                        .line_height(15.0)
                                                        .weight(FontWeight::SEMIBOLD)
                                                        .color(color(label_col)),
                                                    ),
                                            )
                                            // Thin vertical separator
                                            .child(
                                                div()
                                                    .w(px(1.0))
                                                    .h(px(15.0))
                                                    .flex_shrink_0()
                                                    .bg(color_alpha(0xffffff22)),
                                            )
                                            // Pause / Resume toggle
                                            .child(
                                                div()
                                                    .id((id_prefix, 43u64))
                                                    .size(px(24.0))
                                                    .rounded(radius_pill())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(color_alpha(0xffffff16)))
                                                    .active(|s| s.opacity(0.65))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            on_toggle_voice_pause(w, cx);
                                                        },
                                                    )
                                                    .child(if paused {
                                                        icon("chevron_right", 14.0, color(N50))
                                                            .into_any_element()
                                                    } else {
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(2.5))
                                                            .child(
                                                                div()
                                                                    .w(px(2.5))
                                                                    .h(px(11.0))
                                                                    .rounded(px(1.0))
                                                                    .bg(color(N50)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .w(px(2.5))
                                                                    .h(px(11.0))
                                                                    .rounded(px(1.0))
                                                                    .bg(color(N50)),
                                                            )
                                                            .into_any_element()
                                                    }),
                                            );
                                        pill.with_animation(
                                            (id_prefix, 401u64),
                                            Animation::new(Duration::from_millis(380)),
                                            |this, t| {
                                                // Compute spring overshoot inside the closure so GPUI's
                                                // easing delta stays strictly within 0.0..=1.0.
                                                let s = 1.0 - (-7.5 * t).exp() * (t * 10.5).cos();
                                                let op = (t * 2.4).clamp(0.0, 1.0);
                                                this.opacity(op).ml(px((1.0 - s) * 14.0))
                                            },
                                        )
                                        .into_any_element()
                                    } else if show_expanded && is_transcribing {
                                        let pill = div()
                                            .h(px(34.0))
                                            .px(px(12.0))
                                            .rounded(radius_pill())
                                            .bg(color(0x0b0c0e))
                                            .border_1()
                                            .border_color(color_alpha(0xffffff22))
                                            .shadow(menu_shadow())
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .child(
                                                div()
                                                    .id((id_prefix, 4u64))
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(7.0))
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            on_toggle_voice(w, cx);
                                                        },
                                                    )
                                                    .child(anim::pulse_opacity(
                                                        (id_prefix, 42u64),
                                                        780,
                                                        0.45,
                                                        1.0,
                                                        div()
                                                            .size(px(9.0))
                                                            .rounded(radius_pill())
                                                            .bg(color(BRAND_BLUE)),
                                                    ))
                                                    .child(
                                                        MorphingText::new(
                                                            "voice-pill-status",
                                                            "Wait",
                                                        )
                                                        .font_size(12.5)
                                                        .line_height(15.0)
                                                        .weight(FontWeight::SEMIBOLD)
                                                        .color(color(N50)),
                                                    ),
                                            );
                                        pill.into_any_element()
                                    } else {
                                        div()
                                            .id((id_prefix, 4u64))
                                            .size(px(30.0))
                                            .rounded(radius_pill())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(is_busy, |d| d.opacity(0.35).cursor_default())
                                            .when(!is_busy, |d| {
                                                d.cursor_pointer()
                                                    .hover(|s| s.bg(color(AI_DOCK_GHOST_HOVER)))
                                                    .active(|s| s.opacity(0.8))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, cx| {
                                                            cx.stop_propagation();
                                                            on_toggle_voice(w, cx);
                                                        },
                                                    )
                                            })
                                            .child(icon("mic", 15.0, color(TEXT_SECONDARY)))
                                            .into_any_element()
                                    }
                                })
                                .child({
                                    let send_active = is_busy || can_send;
                                    div()
                                        .id((id_prefix, 5u64))
                                        .relative()
                                        .size(px(34.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.92))
                                        .active(|s| s.opacity(0.78))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            if is_busy {
                                                on_stop(w, cx);
                                            } else if can_send {
                                                on_submit(w, cx);
                                            } else {
                                                window_focus(&focus_send_empty, w);
                                            }
                                        })
                                        .child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, (), window, _| {
                                                        paint_circle_button_styled(
                                                            window,
                                                            bounds,
                                                            SquircleButtonStyle::send_button(
                                                                send_active,
                                                            ),
                                                        );
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                        .child(
                                            div().relative().flex().items_center().justify_center().child(
                                                if is_busy {
                                                    canvas(
                                                        |_, _, _| {},
                                                        |bounds, (), window, _| {
                                                            use std::sync::OnceLock;
                                                            static SPINNER_EPOCH: OnceLock<Instant> =
                                                                OnceLock::new();
                                                            let epoch = SPINNER_EPOCH
                                                                .get_or_init(Instant::now);
                                                            let elapsed =
                                                                epoch.elapsed().as_secs_f32();
                                                            window.request_animation_frame();

                                                            let bw = f32::from(bounds.size.width);
                                                            let bh = f32::from(bounds.size.height);
                                                            let cx_p = f32::from(bounds.left())
                                                                + bw * 0.5;
                                                            let cy_p = f32::from(bounds.top())
                                                                + bh * 0.5;
                                                            let r = (bw.min(bh) * 0.5 - 1.5).max(3.0);

                                                            // Subtle full circular track
                                                            let track_pts: Vec<_> = (0..=32)
                                                                .map(|i| {
                                                                    let a = std::f32::consts::TAU
                                                                        * (i as f32 / 32.0);
                                                                    point(
                                                                        px(cx_p + r * a.cos()),
                                                                        px(cy_p + r * a.sin()),
                                                                    )
                                                                })
                                                                .collect();
                                                            let mut tb =
                                                                gpui::PathBuilder::stroke(px(2.0));
                                                            tb.add_polygon(&track_pts, true);
                                                            if let Ok(tp) = tb.build() {
                                                                window.paint_path(
                                                                    tp,
                                                                    color_alpha(0xffffff38),
                                                                );
                                                            }

                                                            // Rotating crisp white 250-degree spinner arc
                                                            let start_angle = elapsed
                                                                * 1.35
                                                                * std::f32::consts::TAU;
                                                            let sweep = 250.0_f32.to_radians();
                                                            let arc_pts: Vec<_> = (0..=24)
                                                                .map(|i| {
                                                                    let a = start_angle
                                                                        + sweep
                                                                            * (i as f32 / 24.0);
                                                                    point(
                                                                        px(cx_p + r * a.cos()),
                                                                        px(cy_p + r * a.sin()),
                                                                    )
                                                                })
                                                                .collect();
                                                            let mut ab =
                                                                gpui::PathBuilder::stroke(px(2.0));
                                                            ab.add_polygon(&arc_pts, false);
                                                            if let Ok(ap) = ab.build() {
                                                                window.paint_path(ap, color(N50));
                                                            }
                                                        },
                                                    )
                                                    .size(px(18.0))
                                                    .into_any_element()
                                                } else {
                                                    icon(
                                                        "arrow_up",
                                                        16.0,
                                                        if can_send {
                                                            color(N50)
                                                        } else {
                                                            color_alpha(0xffffffb8)
                                                        },
                                                    )
                                                    .into_any_element()
                                                },
                                            ),
                                        )
                                })
                        }),
                )
                // AI-dock-only blurred drop overlay (shown only while dragging over the composer)
                .when(state.is_drag_over, |card| {
                    let blur_opt = state.drag_blur_image.clone();
                    let label = if state.drag_over_count > 1 {
                        format!("Drop {} files as context", state.drag_over_count)
                    } else {
                        "Drop to attach as context".to_string()
                    };
                    let overlay = div()
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded(px(22.0))
                        .overflow_hidden()
                        .border_2()
                        .border_color(color_alpha(0xade8f0cc))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if let Some(blur_img) = blur_opt {
                            div()
                                .absolute()
                                .inset_0()
                                .size_full()
                                .child(
                                    canvas(
                                        |_, _, _| {},
                                        move |bounds, (), window, _| {
                                            let _ = window.paint_image(
                                                bounds,
                                                Corners::all(px(22.0)),
                                                blur_img.clone(),
                                                0,
                                                false,
                                            );
                                        },
                                    )
                                    .size_full(),
                                )
                                .child(div().absolute().inset_0().bg(color_alpha(0x11131888)))
                        } else {
                            div()
                                .absolute()
                                .inset_0()
                                .size_full()
                                .bg(color_alpha(0x111318dc))
                        })
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(icon("drop_files", 30.0, color(TOOLS_TEXT)))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(label),
                                ),
                        );
                    card.child(anim::fade_in(
                        gpui::SharedString::from(format!("{id_prefix}-dock-drag-blur-anim")),
                        130,
                        overlay,
                    ))
                }),
        )
}

fn render_attachment_tile(
    id_prefix: &'static str,
    index: usize,
    att: &AiContextAttachment,
    on_remove: Rc<dyn Fn(String, &mut Window, &mut App)>,
) -> gpui::Stateful<Div> {
    let rem_id = att.id.clone();
    let remove_btn = div()
        .id((id_prefix, 600u64 + index as u64))
        .absolute()
        .top(px(4.0))
        .right(px(4.0))
        .size(px(18.0))
        .rounded(radius_pill())
        .bg(color_alpha(0x0b0c0ed9))
        .border_1()
        .border_color(color_alpha(0xffffff26))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(color_alpha(0x0b0c0eff)))
        .active(|s| s.opacity(0.75))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_remove(rem_id.clone(), w, cx);
        })
        .child(icon("close", 9.0, color(TEXT_PRIMARY)));

    match att.kind {
        AttachmentKind::Image => div()
            .id((id_prefix, 500u64 + index as u64))
            .relative()
            .size(px(64.0))
            .flex_shrink_0()
            .rounded(px(12.0))
            .overflow_hidden()
            .bg(color(AI_SURFACE_ELEVATED))
            .border_1()
            .border_color(color(AI_COMPOSER_BORDER))
            .child(
                img(att.path.clone())
                    .size(px(64.0))
                    .object_fit(ObjectFit::Cover),
            )
            .child(remove_btn),
        kind => {
            let (icon_name, badge_bg, icon_fg) = match kind {
                AttachmentKind::Pdf => ("file_pdf", 0x3b1b1d, 0xff6b6b),
                AttachmentKind::Latex => ("file_tex", 0x0d2638, TOOLS_TEXT),
                AttachmentKind::Document => ("file_doc", 0x1c2536, 0x7cb7ff),
                AttachmentKind::Other | AttachmentKind::Image => ("file_doc", 0x24262b, TEXT_SECONDARY),
            };
            let truncated = truncate_attachment_name(&att.display_name, 16);
            let badge = kind.badge_label(&att.display_name);
            div()
                .id((id_prefix, 500u64 + index as u64))
                .relative()
                .h(px(64.0))
                .max_w(px(168.0))
                .pl(px(10.0))
                .pr(px(24.0))
                .flex_shrink_0()
                .rounded(px(12.0))
                .bg(color(AI_SURFACE_ELEVATED))
                .border_1()
                .border_color(color(AI_COMPOSER_BORDER))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .child(
                    div()
                        .size(px(34.0))
                        .flex_shrink_0()
                        .rounded(px(9.0))
                        .bg(color(badge_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(icon_name, 18.0, color(icon_fg))),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.5))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(truncated),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(TEXT_TERTIARY))
                                .whitespace_nowrap()
                                .child(badge),
                        ),
                )
                .child(remove_btn)
        }
    }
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
            let on_pick_ext = actions.on_pick_context_files.clone();
            let on_open_proj_picker = actions.on_open_popover.clone();
            let on_cs = actions.on_clear_selection.clone();
            let on_qp1 = actions.on_quick_prompt.clone();
            let on_qp2 = actions.on_quick_prompt.clone();
            let on_qp3 = actions.on_quick_prompt.clone();
            let on_qp4 = actions.on_quick_prompt.clone();
            let on_dbg = actions.on_open_ai_debug.clone();
            let on_close_cs = actions.on_close_popover.clone();
            let on_close_pick = actions.on_close_popover.clone();

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_start()
                .child(
                    div()
                        .w(px(276.0))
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
                                    &format!("Include {}", truncate_attachment_name(&state.active_file, 22)),
                                    state.attach_file,
                                    on_tf,
                                ))
                                .when(state.show_diagnostics, |col| {
                                    col.child(popover_toggle_row(
                                        (id_prefix, "pop-ctx-diag"),
                                        "warning",
                                        &format!("Include diagnostics ({})", state.diagnostics_count),
                                        state.attach_diagnostics,
                                        on_td,
                                    ))
                                })
                                .child(popover_action_row(
                                    (id_prefix, "pop-ctx-pick-proj"),
                                    "folder",
                                    "Select project files…",
                                    Rc::new(move |w, cx| {
                                        on_open_proj_picker(AiDockPopover::ProjectFilePicker, w, cx);
                                    }),
                                ))
                                .child(popover_action_row(
                                    (id_prefix, "pop-ctx-pick-ext"),
                                    "plus",
                                    "Attach files from computer…",
                                    Rc::new(move |w, cx| {
                                        on_close_pick(w, cx);
                                        on_pick_ext(w, cx);
                                    }),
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
                        .when(state.show_diagnostics, |menu| {
                            menu.child(popover_divider()).child(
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
                            )
                        }),
                )
        }
        AiDockPopover::ProjectFilePicker => {
            let on_toggle_proj = actions.on_toggle_project_file_context.clone();
            let on_pick_ext = actions.on_pick_context_files.clone();
            let on_close_ext = actions.on_close_popover.clone();
            let files = &state.project_files;
            let list_h = (files.len().clamp(1, 6) as f32) * 32.0 + 4.0;

            let rows = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(files.iter().enumerate().map(|(i, rel)| {
                    let is_checked = state
                        .attachments
                        .iter()
                        .any(|a| a.project_rel_path.as_deref() == Some(rel.as_str()));
                    let (kind, _) = AttachmentKind::from_path(std::path::Path::new(rel));
                    let ic = match kind {
                        AttachmentKind::Image => "file_image",
                        AttachmentKind::Pdf => "file_pdf",
                        AttachmentKind::Latex => "file_tex",
                        AttachmentKind::Document | AttachmentKind::Other => "file_doc",
                    };
                    let cb = on_toggle_proj.clone();
                    let rel_owned = rel.clone();
                    div()
                        .id((id_prefix, 700u64 + i as u64))
                        .w_full()
                        .h(px(30.0))
                        .flex_shrink_0()
                        .px(px(8.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                        .active(|s| s.bg(color(AI_SURFACE_ACTIVE)).opacity(0.85))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            cb(rel_owned.clone(), w, cx);
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(icon(ic, 14.0, color(TEXT_SECONDARY)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_PRIMARY))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(truncate_attachment_name(rel, 28)),
                                ),
                        )
                        .child(
                            div()
                                .size(px(16.0))
                                .flex_shrink_0()
                                .rounded(px(5.0))
                                .bg(color(if is_checked {
                                    TOOLS_TEXT
                                } else {
                                    AI_SURFACE_ELEVATED
                                }))
                                .border_1()
                                .border_color(color(if is_checked {
                                    TOOLS_TEXT
                                } else {
                                    AI_COMPOSER_BORDER
                                }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(is_checked, |d| d.child(icon("check", 11.0, color(TOOLS_BG)))),
                        )
                }));

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_start()
                .child(
                    div()
                        .w(px(284.0))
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
                                .child(popover_section_label("Project Context Files"))
                                .child(
                                    div()
                                        .id((id_prefix, 790u64))
                                        .w_full()
                                        .max_h(px(list_h))
                                        .overflow_y_scroll()
                                        .child(rows),
                                ),
                        )
                        .child(popover_divider())
                        .child(
                            div()
                                .px(px(4.0))
                                .child(popover_action_row(
                                    (id_prefix, "pop-proj-pick-ext"),
                                    "plus",
                                    "Attach from computer…",
                                    Rc::new(move |w, cx| {
                                        on_close_ext(w, cx);
                                        on_pick_ext(w, cx);
                                    }),
                                )),
                        ),
                )
        }
        AiDockPopover::ReasoningPicker => {
            let on_open_models = actions.on_open_popover.clone();
            let on_begin_drag = actions.on_begin_reasoning_slider_drag.clone();
            let on_drag_move = actions.on_drag_reasoning_slider.clone();
            let on_drag_end = actions.on_end_reasoning_slider_drag.clone();
            let is_dragging = state.dragging_reasoning_slider;
            let slider_bounds = state.reasoning_slider_bounds.clone();
            let (model_primary, model_secondary) =
                format_model_selector_parts(state.provider_label, &state.active_model_id);
            let model_display = if model_secondary.is_empty() {
                model_primary
            } else {
                format!("{model_primary} {model_secondary}")
            };

            let from_frac = state.reasoning_prev_frac;
            let to_frac = reasoning_level_fraction(state.reasoning_level);
            let drag_frac = state.reasoning_drag_frac;
            let anim_id = (id_prefix, 850u64.wrapping_add(state.reasoning_anim_seq));
            let travel = (REASONING_SLIDER_WIDTH_PX - REASONING_THUMB_SIZE_PX).max(0.0);
            let cur_level = state.reasoning_level;

            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_end()
                .child(
                    div()
                        .mr(px(48.0))
                        .w(px(268.0))
                        .px(px(16.0))
                        .py(px(14.0))
                        .rounded(px(18.0))
                        .bg(color(0x25272b))
                        .border_1()
                        .border_color(color(AI_COMPOSER_BORDER))
                        .shadow(popover_shadow())
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll_wheel(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(14.0))
                        // Header: Reasoning level title + clickable model link
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(0x7cc4ff))
                                        .child(cur_level.label()),
                                )
                                .child(
                                    div()
                                        .id((id_prefix, 840u64))
                                        .px(px(6.0))
                                        .py(px(1.5))
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(AI_SURFACE_HOVER)))
                                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_open_models(AiDockPopover::ModelPicker, w, cx);
                                        })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(color(TEXT_SECONDARY))
                                                .child(model_display),
                                        )
                                        .child(icon("chevron_right", 11.0, color(TEXT_TERTIARY))),
                                ),
                        )
                        // Interactive 4-stop pill slider matching reference screenshot
                        .child(
                            div()
                                .id((id_prefix, 845u64))
                                .relative()
                                .w(px(REASONING_SLIDER_WIDTH_PX))
                                .h(px(REASONING_THUMB_SIZE_PX))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                                    cx.stop_propagation();
                                    on_begin_drag(f32::from(ev.position.x), w, cx);
                                })
                                .child(
                                    canvas(
                                        move |bounds, _, _| {
                                            slider_bounds.set([
                                                f32::from(bounds.left()),
                                                f32::from(bounds.size.width),
                                            ]);
                                        },
                                        move |_, (), window, _| {
                                            if is_dragging {
                                                let move_cb = on_drag_move.clone();
                                                window.on_mouse_event::<gpui::MouseMoveEvent>(
                                                    move |ev, _, window, cx| {
                                                        move_cb(f32::from(ev.position.x), window, cx);
                                                    },
                                                );
                                                let end_cb = on_drag_end.clone();
                                                window.on_mouse_event::<gpui::MouseUpEvent>(
                                                    move |_, _, window, cx| {
                                                        end_cb(window, cx);
                                                    },
                                                );
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0()
                                    .size_full(),
                                )
                                // Rounded capsule track
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .h(px(REASONING_SLIDER_HEIGHT_PX))
                                        .rounded(radius_pill())
                                        .bg(color(0x3a3c42))
                                        .overflow_hidden()
                                        // Animated or 1:1 dragged blue fill
                                        .child(if let Some(df) = drag_frac {
                                            let w = REASONING_THUMB_SIZE_PX * 0.5
                                                + df * travel
                                                + 4.0;
                                            div()
                                                .h_full()
                                                .w(px(w))
                                                .rounded(radius_pill())
                                                .bg(color(0x0a84ff))
                                                .into_any_element()
                                        } else {
                                            div()
                                                .h_full()
                                                .rounded(radius_pill())
                                                .bg(color(0x0a84ff))
                                                .with_animation(
                                                    (anim_id.0, anim_id.1.wrapping_add(10_000)),
                                                    Animation::new(Duration::from_millis(140))
                                                        .with_easing(ease_out_quint()),
                                                    move |this, t| {
                                                        let frac = anim::lerp(from_frac, to_frac, t);
                                                        let w = REASONING_THUMB_SIZE_PX * 0.5
                                                            + frac * travel
                                                            + 4.0;
                                                        this.w(px(w))
                                                    },
                                                )
                                                .into_any_element()
                                        })
                                        // 4 discrete stop dots inside the track
                                        .children((0..4usize).map(|idx| {
                                            let dot_x = REASONING_THUMB_SIZE_PX * 0.5
                                                + (idx as f32 / 3.0) * travel
                                                - 2.0;
                                            div()
                                                .absolute()
                                                .left(px(dot_x))
                                                .top(px((REASONING_SLIDER_HEIGHT_PX - 4.0) * 0.5))
                                                .size(px(4.0))
                                                .rounded(radius_pill())
                                                .bg(if idx <= cur_level.index() {
                                                    color_alpha(0xffffff80)
                                                } else {
                                                    color_alpha(0xffffff48)
                                                })
                                        })),
                                )
                                // Crisp white sliding circular thumb
                                .child(if let Some(df) = drag_frac {
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left(px(df * travel))
                                        .size(px(REASONING_THUMB_SIZE_PX))
                                        .rounded(radius_pill())
                                        .bg(color(0xffffff))
                                        .shadow(popover_shadow())
                                        .into_any_element()
                                } else {
                                    div()
                                        .absolute()
                                        .top_0()
                                        .size(px(REASONING_THUMB_SIZE_PX))
                                        .rounded(radius_pill())
                                        .bg(color(0xffffff))
                                        .shadow(popover_shadow())
                                        .with_animation(
                                            anim_id,
                                            Animation::new(Duration::from_millis(140))
                                                .with_easing(ease_out_quint()),
                                            move |this, t| {
                                                let frac = anim::lerp(from_frac, to_frac, t);
                                                this.left(px(frac * travel))
                                            },
                                        )
                                        .into_any_element()
                                }),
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
                                                div()
                                                    .id((id_prefix, 200u64 + i as u64))
                                                    .relative()
                                                    .w(px(68.0))
                                                    .h(px(44.0))
                                                    .flex_shrink_0()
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
                                                    )
                                                    .child(
                                                        div().absolute().inset_0().child(
                                                            canvas(
                                                                |_, _, _| {},
                                                                move |bounds, (), window, _| {
                                                                    crate::ui::squircle::paint_squircle_tile(
                                                                        window,
                                                                        bounds,
                                                                        15.0,
                                                                        color(if is_active {
                                                                            active_bg
                                                                        } else {
                                                                            AI_SURFACE_ELEVATED
                                                                        }),
                                                                        Some(color(if is_active {
                                                                            provider_accent_color(
                                                                                prov,
                                                                            )
                                                                        } else {
                                                                            AI_COMPOSER_BORDER
                                                                        })),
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
                                                            .justify_center()
                                                            .map(|d| {
                                                                if is_active {
                                                                    d.child(
                                                                        img(provider_color_image(
                                                                            prov,
                                                                        ))
                                                                        .size(px(logo_sz)),
                                                                    )
                                                                } else {
                                                                    d.child(icon(
                                                                        prov.logo_icon(),
                                                                        24.0,
                                                                        color(0x9ca3af),
                                                                    ))
                                                                }
                                                            }),
                                                    )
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
    pub on_open_ai_debug: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_open_ai_settings: Rc<dyn Fn(&mut Window, &mut App)>,
}

pub fn render_chat_tab_composer(
    input: &Entity<TextInput>,
    composer_state: &AiComposerState,
    actions: &AiDockActions,
    window: &Window,
    cx: &App,
) -> Div {
    let input_focus = input.focus_handle(cx);
    let is_focused = input_focus.is_focused(window);
    let has_text = !input.read(cx).text().trim().is_empty();

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .when_some(composer_state.popover, |col, pop| {
            let pop_key = popover_anim_key(pop);
            col.child(
                div().w_full().max_w(px(720.0)).child(anim::pop_up_fade(
                    ("chat-pop-anim", pop_key),
                    170,
                    10.0,
                    render_composer_popover("chat", pop, composer_state, actions),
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
                actions,
            )),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn render_chat_tab_view(
    thread_title: &str,
    messages: &[ChatMessage],
    composer_state: &AiComposerState,
    streaming_preview: &str,
    scroller: SmoothScrollHandle,
    actions: ChatTabActions,
    _window: &Window,
    _cx: &App,
) -> Div {
    let on_starter = actions.on_starter_prompt;
    let on_copy = actions.on_copy_message;
    let on_regen = actions.on_regenerate_message;
    let on_reuse = actions.on_reuse_prompt;
    let on_apply_code = actions.on_apply_code;
    let on_new_chat = actions.on_new_chat;
    let on_clear_chat = actions.on_clear_chat;
    let on_back = actions.on_back_to_editor;
    let on_debug = actions.on_open_ai_debug;
    let on_open_settings = actions.on_open_ai_settings;

    let badge_for_msgs = composer_state.model_badge.clone();
    let show_scroll_bottom = !messages.is_empty() && scroller.is_scrolled_from_bottom(80.0);
    let scroller_for_btn = scroller.clone();

    div()
        .relative()
        .size_full()
        .bg(color(BG_CODE))
        .overflow_hidden()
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
                        .pb(px(164.0))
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
                                            "{} · {} · {} reasoning",
                                            composer_state.provider_label,
                                            badge_for_msgs,
                                            composer_state.reasoning_level.label()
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
                            .pb(px(184.0))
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
                                                        .when(composer_state.show_diagnostics, |row| {
                                                            row.child(msg_action_btn(
                                                                ("chat-asst-dbg", idx),
                                                                "waveform",
                                                                "Debug",
                                                                false,
                                                                Rc::new(move |w, cx| {
                                                                    dbg_cb(w, cx);
                                                                }),
                                                            ))
                                                        }),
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
                        156.0,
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

    #[test]
    fn reasoning_level_from_slider_x_snaps_to_four_stops() {
        let track_x = 100.0;
        let track_w = REASONING_SLIDER_WIDTH_PX;
        assert_eq!(reasoning_level_from_slider_x(90.0, track_x, track_w), AiReasoningLevel::Low);
        assert_eq!(reasoning_level_from_slider_x(115.0, track_x, track_w), AiReasoningLevel::Low);
        assert_eq!(reasoning_level_from_slider_x(184.0, track_x, track_w), AiReasoningLevel::Medium);
        assert_eq!(reasoning_level_from_slider_x(252.0, track_x, track_w), AiReasoningLevel::High);
        assert_eq!(reasoning_level_from_slider_x(321.0, track_x, track_w), AiReasoningLevel::ExtraHigh);
        assert_eq!(reasoning_level_from_slider_x(400.0, track_x, track_w), AiReasoningLevel::ExtraHigh);
        assert_eq!(reasoning_slider_frac_from_x(0.0, track_x, track_w), 0.0);
        assert_eq!(reasoning_slider_frac_from_x(500.0, track_x, track_w), 1.0);
        let mid = reasoning_slider_frac_from_x(100.0 + track_w * 0.5, track_x, track_w);
        assert!((mid - 0.5).abs() < 1e-4);
    }

    #[test]
    fn sample_aura_color_wraps_smoothly_with_valid_hsla() {
        let c0 = sample_aura_color(0.0);
        let c1 = sample_aura_color(1.0);
        let c_neg = sample_aura_color(-1.0);
        assert!((c0.h - c1.h).abs() < 1e-4);
        assert!((c0.s - c1.s).abs() < 1e-4);
        assert!((c0.l - c1.l).abs() < 1e-4);
        assert!((c0.l - c_neg.l).abs() < 1e-4);
        for i in 0..=40 {
            let c = sample_aura_color(i as f32 / 40.0);
            assert!(c.h.is_finite() && (0.0..=1.0).contains(&c.h));
            assert!(c.s.is_finite() && (0.0..=1.0).contains(&c.s));
            assert!(c.l.is_finite() && (0.0..=1.0).contains(&c.l));
            assert!((c.a - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn ai_glow_anim_state_handles_idle_loading_voice_reactivity_and_fadeout() {
        let mut st = AiGlowAnimState::default();
        let mut now = Instant::now();
        let dt = Duration::from_millis(16);

        // Inactive from rest immediately stops animating.
        assert!(!st.step(AiGlowMode::Inactive, now));
        assert_eq!(st.visibility, 0.0);

        // Loading ramps visibility up cleanly.
        for _ in 0..20 {
            now += dt;
            assert!(st.step(AiGlowMode::Loading, now));
        }
        assert!(st.visibility > 0.85);
        assert!(st.smoothed_level > 0.15);

        // Voice mode reacts quickly to louder levels.
        let before = st.smoothed_level;
        for _ in 0..10 {
            now += dt;
            assert!(st.step(
                AiGlowMode::Voice {
                    level: 0.95,
                    live_transcribing: false,
                },
                now,
            ));
        }
        assert!(st.smoothed_level > before + 0.3);
        assert!(st.peak_level >= st.smoothed_level);

        // Returning to Inactive fades down to 0 and stops requesting frames.
        let mut settled = false;
        for _ in 0..150 {
            now += dt;
            if !st.step(AiGlowMode::Inactive, now) {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(st.visibility, 0.0);
        assert!(st.last_frame.is_none());
    }
}
