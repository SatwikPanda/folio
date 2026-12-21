use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    BorderStyle, Bounds, BoxShadow, ContentMask, Context, Corners, Div, Edges, Entity, Focusable,
    FontWeight, MouseButton, ObjectFit, RenderImage, WindowControlArea, canvas, div, img, point,
    prelude::*, px, quad, size, transparent_black,
};

use crate::app::PrismApp;
use crate::components::ai_dock::{AiGlowAnimState, AiGlowMode, render_ai_bottom_glow};
use crate::components::text_input::TextInput;
use crate::models::{AiProvider, AppSettings, PageSize, PreviewLayout, TexEngine};
use crate::render::video_player::{VideoAmbientColors, VideoPlayer};
use crate::ui::anim;
use crate::ui::assets::{icon, provider_color_image};
use crate::ui::morph_text::MorphingText;
use crate::ui::squircle::{
    Spring1D, SquircleButtonStyle, paint_squircle_button_styled, paint_squircle_tile,
    provider_active_tile_style, render_squircle_segmented_track,
};
use crate::ui::theme::{
    BRAND_BLUE, FONT_MONO, N50, N200, N300, N700, N750, ONBOARDING_BG, ONBOARDING_CARD_BG,
    ONBOARDING_CARD_BORDER, ONBOARDING_CARD_HOVER, ONBOARDING_MUTED, ONBOARDING_STAGE_BG,
    TEXT_PRIMARY, color, color_alpha, onboarding_card_shadow, radius_pill,
};

const H1_FONT_SIZE_PX: f32 = 44.0;
const H1_LINE_HEIGHT_PX: f32 = H1_FONT_SIZE_PX * 0.85;
const H1_TRACKING_RATIO: f32 = -0.03;
const CTA_HEIGHT_PX: f32 = 36.0;
const CTA_FONT_SIZE_PX: f32 = 13.5;
const CTA_TRACKING_RATIO: f32 = -0.03;

const SPRING_STIFFNESS: f32 = 360.0;
const SPRING_DAMPING: f32 = 26.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnboardingStep {
    #[default]
    Welcome,
    Workspace,
    AiSetup,
    Ready,
}

impl OnboardingStep {
    pub fn all() -> [Self; 4] {
        [Self::Welcome, Self::Workspace, Self::AiSetup, Self::Ready]
    }

    pub fn index(self) -> usize {
        match self {
            Self::Welcome => 0,
            Self::Workspace => 1,
            Self::AiSetup => 2,
            Self::Ready => 3,
        }
    }

    #[cfg(test)]
    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Welcome,
            1 => Self::Workspace,
            2 => Self::AiSetup,
            _ => Self::Ready,
        }
    }

    pub fn next(self) -> Option<Self> {
        match self {
            Self::Welcome => Some(Self::Workspace),
            Self::Workspace => Some(Self::AiSetup),
            Self::AiSetup => Some(Self::Ready),
            Self::Ready => None,
        }
    }

    pub fn prev(self) -> Option<Self> {
        match self {
            Self::Welcome => None,
            Self::Workspace => Some(Self::Welcome),
            Self::AiSetup => Some(Self::Workspace),
            Self::Ready => Some(Self::AiSetup),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnboardingStartAction {
    #[default]
    OpenSampleProject,
    OpenDashboard,
}

pub fn page_size_index(ps: PageSize) -> usize {
    match ps {
        PageSize::A4 | PageSize::A3 | PageSize::A5 => 1,
        PageSize::Letter | PageSize::Legal => 0,
    }
}

pub fn engine_index(eng: TexEngine) -> usize {
    match eng {
        TexEngine::PdfLaTeX => 0,
        TexEngine::XeLaTeX => 1,
        TexEngine::LuaLaTeX => 2,
    }
}

pub struct OnboardingAnimState {
    #[cfg(test)]
    pub start: Instant,
    pub last_tick: Instant,
    pub phase: f32,
    pub dot_spring: Spring1D,
}

impl Default for OnboardingAnimState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            #[cfg(test)]
            start: now,
            last_tick: now,
            phase: 0.0,
            dot_spring: Spring1D::new(0.0),
        }
    }
}

impl OnboardingAnimState {
    pub fn step_frame(&mut self, now: Instant, active_step_idx: usize) -> f32 {
        let dt = (now.duration_since(self.last_tick).as_secs_f32()).clamp(1.0 / 240.0, 0.033);
        self.last_tick = now;
        self.phase = (self.phase + dt) % 10_000.0;

        self.dot_spring
            .step(active_step_idx as f32, dt, SPRING_STIFFNESS, SPRING_DAMPING);
        self.dot_spring.pos
    }
}

pub struct OnboardingState {
    pub step: OnboardingStep,
    pub transition_seq: u64,
    pub layout_anim_seq: u64,
    pub direction: i8,
    pub start_action: OnboardingStartAction,
    pub api_key_input: Entity<TextInput>,
    pub show_api_key: bool,
    pub cta_hovered: bool,
    pub anim: Rc<RefCell<OnboardingAnimState>>,
    pub ready_glow: Rc<RefCell<AiGlowAnimState>>,
    pub video: Option<VideoPlayer>,
    pub current_frame: Option<Arc<RenderImage>>,
    pub current_blurred_frame: Option<Arc<RenderImage>>,
    pub ambient_colors: VideoAmbientColors,
}

impl OnboardingState {
    pub fn new(_settings: &AppSettings, cx: &mut Context<PrismApp>) -> Self {
        let api_key_input = cx.new(|cx| {
            TextInput::new(cx, "Paste API key (optional)...")
                .with_font_size(13.0)
                .with_masked(true)
        });
        Self {
            step: OnboardingStep::Welcome,
            transition_seq: 0,
            layout_anim_seq: 0,
            direction: 1,
            start_action: OnboardingStartAction::OpenSampleProject,
            api_key_input,
            show_api_key: false,
            cta_hovered: false,
            anim: Rc::new(RefCell::new(OnboardingAnimState::default())),
            ready_glow: Rc::new(RefCell::new(AiGlowAnimState::default())),
            video: VideoPlayer::start_onboarding_video(),
            current_frame: None,
            current_blurred_frame: None,
            ambient_colors: VideoAmbientColors::default(),
        }
    }

    pub fn poll_video_frame(&mut self, pending_drops: &mut Vec<Arc<RenderImage>>) {
        if let Some(player) = &mut self.video {
            let (frame, blurred_frame, ambient) = player.poll_frame(pending_drops);
            self.current_frame = frame;
            self.current_blurred_frame = blurred_frame;
            self.ambient_colors = ambient;
        }
    }

    pub fn stop_video(&mut self, pending_drops: &mut Vec<Arc<RenderImage>>) {
        if let Some(mut player) = self.video.take() {
            player.stop_and_drain(pending_drops);
        }
        if let Some(old) = self.current_frame.take() {
            pending_drops.push(old);
        }
        if let Some(old) = self.current_blurred_frame.take() {
            pending_drops.push(old);
        }
    }
}

pub fn render_onboarding(
    app: &PrismApp,
    state: &OnboardingState,
    window_width: f32,
    window_height: f32,
    cx: &mut Context<PrismApp>,
) -> Div {
    let step = state.step;
    let content_max_w = (window_width - 64.0).clamp(560.0, 960.0);
    let slide_from_x = if state.direction >= 0 { 24.0 } else { -24.0 };
    let seq = state.transition_seq;

    // Pixel-locked video dimensions & position across ALL 4 steps.
    let video_h = (window_height - 320.0).clamp(240.0, 510.0);
    let video_w = (video_h * 1.6).min((window_width - 80.0).max(360.0));
    let is_welcome = step == OnboardingStep::Welcome;

    // Step 0 keeps the sharp video cleanly above the text (zero overlap, zero blur).
    // Steps 1–3 overlap their H1 text cleanly over the transparent-faded blurred bottom.
    let body_top_margin = match step {
        OnboardingStep::Welcome => 20.0,
        OnboardingStep::Workspace => -((video_h * 0.36).clamp(100.0, 184.0)),
        OnboardingStep::AiSetup | OnboardingStep::Ready => -((video_h * 0.34).clamp(95.0, 174.0)),
    };

    // On Step 3 (`Ready`), play the same iridescent aurora bottom gradient as AI voice speaking.
    let ready_glow_mode = if step == OnboardingStep::Ready {
        let phase = state.anim.borrow().phase;
        let level = (0.42 + 0.24 * (phase * 1.9).sin() + 0.12 * (phase * 3.3).cos())
            .clamp(0.18, 0.85);
        AiGlowMode::Voice {
            level,
            live_transcribing: true,
        }
    } else {
        AiGlowMode::Inactive
    };

    let body_content = match step {
        OnboardingStep::Welcome => render_welcome_body(),
        OnboardingStep::Workspace => render_workspace_body(app, state, window_width, window_height, cx),
        OnboardingStep::AiSetup => render_ai_body(app, state, cx),
        OnboardingStep::Ready => render_ready_body(app, state, cx),
    };

    div()
        .relative()
        .size_full()
        // Flat neutral brand black background — zero gradients
        .bg(color(ONBOARDING_BG))
        .overflow_hidden()
        .flex()
        .flex_col()
        // Full-bleed non-occluding AI voice gradient glow along the bottom on Step 3 (`Ready`)
        .child(render_ai_bottom_glow(
            ready_glow_mode,
            state.ready_glow.clone(),
            None,
        ))
        // Top minimal chrome bar (draggable, clears floating window controls on right)
        .child(render_top_bar(step, cx))
        // Main top-anchored vertical flow so the video never jumps between steps
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(28.0))
                .pt(px(12.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_start()
                // Pixel-locked looping launch video + live frame-colored ambient glow.
                // Steps 1–3 swap in the full-frame blurred version whose bottom fades to alpha 0.
                .child(render_video_hero_stage(
                    state.current_frame.clone(),
                    state.current_blurred_frame.clone(),
                    state.ambient_colors,
                    state.anim.clone(),
                    step.index(),
                    video_w,
                    video_h,
                    !is_welcome,
                ))
                // Step body (spaced cleanly below video on Step 0; overlapped on Steps 1–3)
                .child(
                    div()
                        .relative()
                        .mt(px(body_top_margin))
                        .w_full()
                        .max_w(px(content_max_w))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(anim::slide_horizontal_fade(
                            ("onb-step-body", seq),
                            340,
                            slide_from_x,
                            body_content,
                        )),
                ),
        )
        // Bottom footer: Back | Spring-Animated Pagination Dots | Reusable GPU Squircle CTA
        .child(render_footer(state, cx))
}

fn render_top_bar(step: OnboardingStep, cx: &mut Context<PrismApp>) -> Div {
    div()
        .relative()
        .h(px(52.0))
        .w_full()
        .flex_shrink_0()
        .pl(px(24.0))
        .pr(px(152.0))
        .pt(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        // Brand mark in a true GPU squircle + "Folio" wordmark
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .relative()
                        .size(px(28.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    |bounds, (), window, _| {
                                        paint_squircle_tile(
                                            window,
                                            bounds,
                                            9.5,
                                            color_alpha(0xffffff0f),
                                            Some(color_alpha(0xffffff1c)),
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
                                .child(icon("prism_logo", 16.0, color(TEXT_PRIMARY))),
                        ),
                )
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child("Folio"),
                ),
        )
        // Drag handle region across the top
        .child(
            div()
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        )
        // Subtle Skip button on steps 0-2
        .when(step != OnboardingStep::Ready, |d| {
            d.child(
                div()
                    .id("onb-skip-btn")
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(radius_pill())
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(ONBOARDING_MUTED))
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(TEXT_PRIMARY)).bg(color_alpha(0xffffff0f)))
                    .active(|s| s.opacity(0.78))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.complete_onboarding(true, window, cx);
                        }),
                    )
                    .child("Skip"),
            )
        })
}

// =============================================================================
// CONSTANT-SIZE VIDEO HERO STAGE (GPU progressive blur & fade at bottom)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn render_video_hero_stage(
    sharp_frame: Option<Arc<RenderImage>>,
    blurred_frame: Option<Arc<RenderImage>>,
    ambient: VideoAmbientColors,
    anim_state: Rc<RefCell<OnboardingAnimState>>,
    step_idx: usize,
    video_w: f32,
    video_h: f32,
    show_blur_veil: bool,
) -> Div {
    let display_frame = if show_blur_veil {
        blurred_frame.or(sharp_frame)
    } else {
        sharp_frame
    };

    div()
        .relative()
        .w(px(video_w))
        .h(px(video_h))
        .flex_shrink_0()
        // Subtle live GPU ambient glow driven directly by the sampled edge colors
        // of the currently playing video frame (zero banding, zero hard edges).
        .child(
            div().absolute().inset_0().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        let _ = anim_state
                            .borrow_mut()
                            .step_frame(Instant::now(), step_idx);
                        window.request_animation_frame();

                        let bw = f32::from(bounds.size.width);
                        let bh = f32::from(bounds.size.height);
                        if bw < 32.0 || bh < 32.0 {
                            return;
                        }

                        // On Steps 1–3, skip bottom pods (4, 5, 6) and lift side pods upward so
                        // nothing illuminates the transparent bottom edge.
                        let anchors: [(f32, f32, f32, f32, f32); 8] = if show_blur_veil {
                            [
                                (0.14, 0.08, bw * 0.34, bh * 0.24, 0.30),
                                (0.50, 0.06, bw * 0.38, bh * 0.22, 0.30),
                                (0.86, 0.08, bw * 0.34, bh * 0.24, 0.30),
                                (0.95, 0.30, bw * 0.20, bh * 0.34, 0.22),
                                (0.86, 0.84, bw * 0.30, bh * 0.18, 0.0),
                                (0.50, 0.88, bw * 0.34, bh * 0.16, 0.0),
                                (0.14, 0.84, bw * 0.30, bh * 0.18, 0.0),
                                (0.05, 0.30, bw * 0.20, bh * 0.34, 0.22),
                            ]
                        } else {
                            [
                                (0.14, 0.08, bw * 0.34, bh * 0.24, 0.30),
                                (0.50, 0.06, bw * 0.38, bh * 0.22, 0.30),
                                (0.86, 0.08, bw * 0.34, bh * 0.24, 0.30),
                                (0.95, 0.44, bw * 0.20, bh * 0.46, 0.24),
                                (0.86, 0.84, bw * 0.30, bh * 0.18, 0.24),
                                (0.50, 0.88, bw * 0.34, bh * 0.16, 0.24),
                                (0.14, 0.84, bw * 0.30, bh * 0.18, 0.24),
                                (0.05, 0.44, bw * 0.20, bh * 0.46, 0.24),
                            ]
                        };

                        for (idx, (ux, uy, pw, ph, alpha)) in anchors.into_iter().enumerate() {
                            if alpha <= 0.001 {
                                continue;
                            }
                            let col = ambient.pods[idx].opacity(alpha);
                            let cx_p = f32::from(bounds.left()) + ux * bw;
                            let cy_p = f32::from(bounds.top()) + uy * bh;
                            let pod_bounds = Bounds::new(
                                point(px(cx_p - pw * 0.5), px(cy_p - ph * 0.5)),
                                size(px(pw), px(ph)),
                            );
                            window.paint_shadows(
                                pod_bounds,
                                Corners::all(px(pw.min(ph) * 0.5)),
                                &[BoxShadow {
                                    color: col,
                                    offset: point(px(0.0), px(0.0)),
                                    blur_radius: px(72.0),
                                    spread_radius: px(12.0),
                                }],
                            );
                        }
                    },
                )
                .size_full(),
            ),
        )
        // Video frame container — full 20px rounding & backing on sharp Step 0;
        // completely transparent container on Steps 1–3 so bottom fades cleanly to alpha 0.
        .child(
            div()
                .relative()
                .size_full()
                .map(|d| {
                    if show_blur_veil {
                        d.rounded_t(px(20.0))
                    } else {
                        d.rounded(px(20.0)).bg(color(ONBOARDING_STAGE_BG))
                    }
                })
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .map(|d| match display_frame {
                    Some(render_img) => d.child(
                        img(render_img)
                            .size_full()
                            .map(|im| {
                                if show_blur_veil {
                                    im.rounded_t(px(20.0))
                                } else {
                                    im.rounded(px(20.0))
                                }
                            })
                            .object_fit(ObjectFit::Cover),
                    ),
                    None => d.child(
                        div()
                            .relative()
                            .size(px(56.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div().absolute().inset_0().child(
                                    canvas(
                                        |_, _, _| {},
                                        |bounds, (), window, _| {
                                            paint_squircle_tile(
                                                window,
                                                bounds,
                                                18.0,
                                                color_alpha(0xffffff0a),
                                                Some(color_alpha(0xffffff14)),
                                            );
                                        },
                                    )
                                    .size_full(),
                                ),
                            )
                            .child(
                                div()
                                    .relative()
                                    .child(icon("prism_logo", 28.0, color(ONBOARDING_MUTED))),
                            ),
                    ),
                }),
        )
}

// =============================================================================
// STEP 0 — WELCOME (No feature pills)
// =============================================================================

fn render_welcome_body() -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(14.0))
        .child(render_two_tone_heading(
            "Welcome to Folio.",
            "Typeset at the speed of thought.",
        ))
        .child(
            div()
                .max_w(px(560.0))
                .text_size(px(14.5))
                .line_height(px(22.0))
                .text_center()
                .text_color(color(ONBOARDING_MUTED))
                .child(
                    "A local-first LaTeX studio built for Windows — pairing instant HiDPI PDF previews, inline AI diffs, and offline GPU voice dictation.",
                ),
        )
}

// =============================================================================
// STEP 1 — WORKSPACE CUSTOMIZATION (Settings-style animated wireframes + squircle controls)
// =============================================================================

fn render_workspace_body(
    app: &PrismApp,
    state: &OnboardingState,
    window_width: f32,
    window_height: f32,
    cx: &mut Context<PrismApp>,
) -> Div {
    let layouts = [
        (PreviewLayout::Segmented, "Pages", "Distinct page sheets."),
        (
            PreviewLayout::Continuous,
            "Continuous",
            "Seamless vertical scroll.",
        ),
    ];

    let page_size_idx = page_size_index(app.settings.default_page_size);
    let eng_idx = engine_index(app.settings.default_tex_engine);

    // Wide card pair extending clearly beyond the `Page size` + `Engine` options row below,
    // with minimal padding between the outer card border and the looping animation viewport.
    let pair_w = (window_width - 120.0).clamp(500.0, 650.0);
    let card_gap = 16.0_f32;
    let card_w = (pair_w - card_gap) * 0.5;
    let card_h = (window_height - 640.0).clamp(192.0, 238.0);
    let vp_h = (card_h - 62.0).clamp(124.0, 176.0);

    let ps_cells = ["US Letter", "A4"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let active = i == page_size_idx;
            div()
                .id(("onb-ps-seg", i))
                .size_full()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(color(if active { N50 } else { ONBOARDING_MUTED }))
                .when(!active, |d| d.hover(|s| s.text_color(color(TEXT_PRIMARY))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.settings.default_page_size = if i == 0 {
                            PageSize::Letter
                        } else {
                            PageSize::A4
                        };
                        this.persist_settings_live(cx);
                        cx.notify();
                    }),
                )
                .child(label)
                .into_any_element()
        })
        .collect::<Vec<_>>();

    let eng_cells = ["pdfLaTeX", "XeLaTeX", "LuaLaTeX"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let active = i == eng_idx;
            div()
                .id(("onb-eng-seg", i))
                .size_full()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(color(if active { N50 } else { ONBOARDING_MUTED }))
                .when(!active, |d| d.hover(|s| s.text_color(color(TEXT_PRIMARY))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.settings.default_tex_engine = match i {
                            0 => TexEngine::PdfLaTeX,
                            1 => TexEngine::XeLaTeX,
                            _ => TexEngine::LuaLaTeX,
                        };
                        this.persist_settings_live(cx);
                        cx.notify();
                    }),
                )
                .child(label)
                .into_any_element()
        })
        .collect::<Vec<_>>();

    div()
        .w_full()
        .max_w(px(760.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(16.0))
        .child(render_two_tone_heading(
            "Tailor your studio.",
            "Change anything anytime.",
        ))
        // Wide preview layout cards with tight border-to-viewport padding and looping GPU animation
        .child(
            div()
                .w(px(pair_w))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(card_gap))
                .children(layouts.into_iter().enumerate().map(|(idx, (layout, title, desc))| {
                    let active = app.settings.default_preview_layout == layout;
                    div()
                        .id(("onb-layout-card", idx))
                        .w(px(card_w))
                        .h(px(card_h))
                        .flex_shrink_0()
                        .p(px(5.0))
                        .rounded(px(16.0))
                        .bg(color(if active {
                            N750
                        } else {
                            ONBOARDING_CARD_BG
                        }))
                        .border_1()
                        .border_color(if active {
                            color_alpha(0x0485f788)
                        } else {
                            color(ONBOARDING_CARD_BORDER)
                        })
                        .shadow(onboarding_card_shadow(false))
                        .cursor_pointer()
                        .when(!active, |d| {
                            d.hover(|s| s.bg(color(ONBOARDING_CARD_HOVER)))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.onboarding_select_layout(layout, cx);
                            }),
                        )
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(render_looping_layout_wireframe(
                            layout,
                            active,
                            vp_h,
                            state.anim.clone(),
                        ))
                        .child(
                            div()
                                .px(px(9.0))
                                .pt(px(8.0))
                                .pb(px(5.0))
                                .flex()
                                .flex_col()
                                .gap(px(1.5))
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
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child(title),
                                        )
                                        .child(render_check_circle(active)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(color(ONBOARDING_MUTED))
                                        .child(desc),
                                ),
                        )
                })),
        )
        // Reusable borderless darker-track squircle segmented controls with short vertical
        // separators and spring-animated active squircle thumb
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(22.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(ONBOARDING_MUTED))
                                .child("Page size"),
                        )
                        .child(render_squircle_segmented_track(
                            "onb-ps-seg",
                            page_size_idx,
                            84.0,
                            34.0,
                            3.0,
                            0x0c0d0e,
                            SquircleButtonStyle::segment_active(),
                            ps_cells,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(ONBOARDING_MUTED))
                                .child("Engine"),
                        )
                        .child(render_squircle_segmented_track(
                            "onb-eng-seg",
                            eng_idx,
                            78.0,
                            34.0,
                            3.0,
                            0x0c0d0e,
                            SquircleButtonStyle::segment_active(),
                            eng_cells,
                        )),
                ),
        )
}

/// Continuously looping 60fps GPU wireframe preview for `Pages` / `Continuous` cards.
/// Active card highlights lines in brand cyan-blue (`#0485f7`); inactive card stays neutral gray.
fn render_looping_layout_wireframe(
    layout: PreviewLayout,
    active: bool,
    vp_h: f32,
    anim_state: Rc<RefCell<OnboardingAnimState>>,
) -> Div {
    div()
        .w_full()
        .h(px(vp_h))
        .rounded(px(11.0))
        .bg(color(0x101113))
        .border_1()
        .border_color(if active {
            color_alpha(0x0485f738)
        } else {
            color_alpha(0xffffff10)
        })
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let phase = anim_state.borrow().phase;
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    if bw < 24.0 || bh < 24.0 {
                        return;
                    }

                    let sheet_bg = color(if active { 0x0f1a29 } else { 0x16171a });
                    let sheet_border = if active {
                        color_alpha(0x0485f766)
                    } else {
                        color_alpha(0xffffff18)
                    };
                    let lead_bar = color(if active { 0x3aa0ff } else { 0x4b4f58 });
                    let body_bar = color(if active { BRAND_BLUE } else { 0x3b3e45 });
                    let sub_bar = if active {
                        color_alpha(0x0485f7b8)
                    } else {
                        color_alpha(0x3b3e45cc)
                    };

                    let sheet_w = (bw * 0.62).clamp(110.0, 210.0);
                    let sheet_x = f32::from(bounds.left()) + (bw - sheet_w) * 0.5;
                    let top_edge = f32::from(bounds.top());
                    let inner_pad = 12.0_f32;
                    let content_w = (sheet_w - inner_pad * 2.0).max(20.0);

                    window.with_content_mask(Some(ContentMask { bounds }), |window| match layout {
                        PreviewLayout::Segmented => {
                            const SHEET_H: f32 = 84.0;
                            const GAP: f32 = 12.0;
                            const PITCH: f32 = SHEET_H + GAP;
                            let speed = if active { 26.0 } else { 14.0 };
                            let scroll = (phase * speed).rem_euclid(PITCH);

                            for copy in -1..=3 {
                                let sy = top_edge + (copy as f32) * PITCH - scroll;
                                if sy + SHEET_H < top_edge - 2.0 || sy > top_edge + bh + 2.0 {
                                    continue;
                                }
                                window.paint_quad(quad(
                                    Bounds::new(
                                        point(px(sheet_x), px(sy)),
                                        size(px(sheet_w), px(SHEET_H)),
                                    ),
                                    Corners::all(px(6.0)),
                                    sheet_bg,
                                    Edges::all(px(1.0)),
                                    sheet_border,
                                    BorderStyle::Solid,
                                ));
                                let rows: [(f32, f32, u8); 5] = [
                                    (0.46, 12.0, 0),
                                    (0.84, 24.0, 1),
                                    (0.72, 36.0, 1),
                                    (0.80, 48.0, 2),
                                    (0.56, 60.0, 2),
                                ];
                                for (frac, ry, kind) in rows {
                                    let bar_col = match kind {
                                        0 => lead_bar,
                                        1 => body_bar,
                                        _ => sub_bar,
                                    };
                                    window.paint_quad(quad(
                                        Bounds::new(
                                            point(px(sheet_x + inner_pad), px(sy + ry)),
                                            size(px(content_w * frac), px(4.5)),
                                        ),
                                        Corners::all(px(2.5)),
                                        bar_col,
                                        Edges::all(px(0.0)),
                                        transparent_black(),
                                        BorderStyle::Solid,
                                    ));
                                }
                            }
                        }
                        PreviewLayout::Continuous => {
                            // Unbroken vertical document column with seamlessly looping text lines
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(px(sheet_x), px(top_edge - 6.0)),
                                    size(px(sheet_w), px(bh + 12.0)),
                                ),
                                Corners::all(px(0.0)),
                                sheet_bg,
                                Edges {
                                    top: px(0.0),
                                    right: px(1.0),
                                    bottom: px(0.0),
                                    left: px(1.0),
                                },
                                sheet_border,
                                BorderStyle::Solid,
                            ));

                            let pattern: [(f32, f32, u8); 10] = [
                                (0.48, 0.0, 0),
                                (0.86, 12.0, 1),
                                (0.76, 24.0, 1),
                                (0.82, 36.0, 2),
                                (0.58, 48.0, 2),
                                (0.42, 68.0, 0),
                                (0.84, 80.0, 1),
                                (0.68, 92.0, 1),
                                (0.80, 104.0, 2),
                                (0.52, 116.0, 2),
                            ];
                            const BLOCK_H: f32 = 136.0;
                            let speed = if active { 26.0 } else { 14.0 };
                            let scroll = (phase * speed).rem_euclid(BLOCK_H);

                            for copy in -1..=2 {
                                let base_y = top_edge + (copy as f32) * BLOCK_H - scroll;
                                for (frac, ry, kind) in pattern {
                                    let y = base_y + ry;
                                    if y + 5.0 < top_edge - 2.0 || y > top_edge + bh + 2.0 {
                                        continue;
                                    }
                                    let bar_col = match kind {
                                        0 => lead_bar,
                                        1 => body_bar,
                                        _ => sub_bar,
                                    };
                                    window.paint_quad(quad(
                                        Bounds::new(
                                            point(px(sheet_x + inner_pad), px(y)),
                                            size(px(content_w * frac), px(4.5)),
                                        ),
                                        Corners::all(px(2.5)),
                                        bar_col,
                                        Edges::all(px(0.0)),
                                        transparent_black(),
                                        BorderStyle::Solid,
                                    ));
                                }
                            }
                        }
                    });
                },
            )
            .size_full(),
        )
}

// =============================================================================
// STEP 2 — AI & VOICE SETUP (Logo-only GPU squircles + monochrome black & white)
// =============================================================================

fn render_ai_body(
    app: &PrismApp,
    state: &OnboardingState,
    cx: &mut Context<PrismApp>,
) -> Div {
    let selected = app.settings.ai_provider;
    let has_saved_key =
        selected.requires_api_key() && app.storage.secure_store().has_api_key(selected);
    let key_input_focus = state.api_key_input.focus_handle(cx);

    div()
        .w_full()
        .max_w(px(740.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(18.0))
        .child(render_two_tone_heading(
            "Bring your own AI.",
            "Keys stay encrypted locally.",
        ))
        // Logo-only GPU squircle provider tiles matching Settings
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .children(AiProvider::all().into_iter().enumerate().map(|(idx, p)| {
                    let active = selected == p;
                    let tile_sz = 60.0_f32;
                    let (active_bg, logo_scale) = provider_active_tile_style(p);
                    let logo_sz = tile_sz * logo_scale;

                    div()
                        .id(("onb-provider", idx))
                        .relative()
                        .size(px(tile_sz))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .active(|s| s.opacity(0.84))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.onboarding_select_provider(p, cx);
                            }),
                        )
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, (), window, _| {
                                        paint_squircle_tile(
                                            window,
                                            bounds,
                                            20.0,
                                            color(if active { active_bg } else { 0x1b1d22 }),
                                            if active {
                                                None
                                            } else {
                                                Some(color_alpha(0xffffff12))
                                            },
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
                                    if active {
                                        d.child(
                                            img(provider_color_image(p))
                                                .size(px(logo_sz))
                                                .object_fit(ObjectFit::Contain),
                                        )
                                    } else {
                                        d.child(icon(p.logo_icon(), 30.0, color(N300)))
                                    }
                                }),
                        )
                })),
        )
        // Optional API key field (strict monochrome black & white Lock + Saved)
        .child(if selected.requires_api_key() {
            div()
                .w_full()
                .max_w(px(540.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
                        .h(px(44.0))
                        .px(px(14.0))
                        .rounded(px(12.0))
                        .bg(color(ONBOARDING_CARD_BG))
                        .border_1()
                        .border_color(color(ONBOARDING_CARD_BORDER))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, window, _| {
                                window.focus(&key_input_focus);
                            }),
                        )
                        .child(icon("lock", 14.0, color(N200)))
                        .child(div().flex_1().min_w_0().child(state.api_key_input.clone()))
                        .when(has_saved_key, |d| {
                            d.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(radius_pill())
                                    .bg(color(N700))
                                    .border_1()
                                    .border_color(color_alpha(0xffffff24))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(N50))
                                    .child("Saved"),
                            )
                        })
                        .child(
                            div()
                                .id("onb-toggle-key-eye")
                                .size(px(26.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color_alpha(0xffffff12)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.onboarding_toggle_show_key(cx);
                                    }),
                                )
                                .child(icon(
                                    if state.show_api_key { "eye_off" } else { "eye" },
                                    14.0,
                                    color(ONBOARDING_MUTED),
                                )),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(px(11.0))
                        .text_center()
                        .text_color(color(ONBOARDING_MUTED))
                        .child("Protected by Windows DPAPI. Leave blank to configure later in Settings."),
                )
        } else {
            div()
                .w_full()
                .max_w(px(540.0))
                .h(px(44.0))
                .px(px(14.0))
                .rounded(px(12.0))
                .bg(color(ONBOARDING_CARD_BG))
                .border_1()
                .border_color(color(ONBOARDING_CARD_BORDER))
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
                        .child(icon("check", 14.0, color(N200)))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(color(TEXT_PRIMARY))
                                .child("No API key required — runs against local Ollama"),
                        ),
                )
                .child(
                    div()
                        .px(px(9.0))
                        .py(px(3.0))
                        .rounded(px(6.0))
                        .bg(color_alpha(0xffffff0f))
                        .font_family(FONT_MONO)
                        .text_size(px(11.0))
                        .text_color(color(ONBOARDING_MUTED))
                        .child(selected.default_base_url()),
                )
        })
}

// =============================================================================
// STEP 3 — READY (Monochrome cards + destination selector + shortcuts)
// =============================================================================

fn render_ready_body(
    app: &PrismApp,
    state: &OnboardingState,
    cx: &mut Context<PrismApp>,
) -> Div {
    let sample_name = app
        .projects
        .first()
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Sample Paper".to_string());

    let summary = format!(
        "{}  ·  {}  ·  {}  ·  {}",
        app.settings.default_preview_layout.short_label(),
        app.settings.default_page_size.short_label(),
        app.settings.default_tex_engine.label(),
        app.settings.ai_provider.short_label(),
    );

    let options = [
        (
            OnboardingStartAction::OpenSampleProject,
            "file_tex",
            "Open Sample Paper",
            sample_name,
        ),
        (
            OnboardingStartAction::OpenDashboard,
            "grid_view",
            "Go to Dashboard",
            "Browse or import projects".to_string(),
        ),
    ];

    div()
        .w_full()
        .max_w(px(640.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(16.0))
        .child(render_two_tone_heading(
            "Everything is ready.",
            "Start your first document.",
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .children(options.into_iter().enumerate().map(|(i, (action, ic, title, sub))| {
                    let active = state.start_action == action;
                    div()
                        .id(("onb-start-action", i))
                        .flex_1()
                        .min_w_0()
                        .p(px(13.0))
                        .rounded(px(14.0))
                        .bg(color(if active {
                            N750
                        } else {
                            ONBOARDING_CARD_BG
                        }))
                        .border_1()
                        .border_color(if active {
                            color_alpha(0xffffff42)
                        } else {
                            color(ONBOARDING_CARD_BORDER)
                        })
                        .shadow(onboarding_card_shadow(false))
                        .cursor_pointer()
                        .when(!active, |d| d.hover(|s| s.bg(color(ONBOARDING_CARD_HOVER))))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.onboarding_select_start_action(action, cx);
                            }),
                        )
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .relative()
                                .size(px(34.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div().absolute().inset_0().child(
                                        canvas(
                                            |_, _, _| {},
                                            move |bounds, (), window, _| {
                                                paint_squircle_tile(
                                                    window,
                                                    bounds,
                                                    11.0,
                                                    color_alpha(if active {
                                                        0xffffff1a
                                                    } else {
                                                        0xffffff0e
                                                    }),
                                                    None,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                                )
                                .child(
                                    div()
                                        .relative()
                                        .child(icon(
                                            ic,
                                            16.0,
                                            color(if active { N50 } else { ONBOARDING_MUTED }),
                                        )),
                                ),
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
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(color(ONBOARDING_MUTED))
                                        .child(sub),
                                ),
                        )
                        .child(render_check_circle(active))
                })),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(radius_pill())
                        .bg(color(ONBOARDING_CARD_BG))
                        .border_1()
                        .border_color(color(ONBOARDING_CARD_BORDER))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(icon("check", 12.0, color(N200)))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child(summary),
                        ),
                )
                .child(shortcut_keycap("Ctrl+K", "AI"))
                .child(shortcut_keycap("Ctrl+S", "Save"))
                .child(shortcut_keycap("F11", "Fullscreen")),
        )
}

fn shortcut_keycap(keys: &'static str, label: &'static str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .bg(color_alpha(0xffffff10))
                .border_1()
                .border_color(color_alpha(0xffffff1c))
                .font_family(FONT_MONO)
                .text_size(px(10.0))
                .text_color(color(TEXT_PRIMARY))
                .child(keys),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(color(ONBOARDING_MUTED))
                .child(label),
        )
}

// =============================================================================
// GPU-TRACKED H1 & TEXT (-3% letter spacing, Medium/Semibold weight)
// =============================================================================

fn render_two_tone_heading(primary: &'static str, secondary: &'static str) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(0.0))
        .child(
            MorphingText::new("onb-h1-primary", primary)
                .font_size(H1_FONT_SIZE_PX)
                .line_height(H1_LINE_HEIGHT_PX)
                .tracking(H1_TRACKING_RATIO)
                .weight(FontWeight::MEDIUM)
                .color(color(TEXT_PRIMARY))
                .centered(true)
                .fill_width(true),
        )
        .child(
            MorphingText::new("onb-h1-secondary", secondary)
                .font_size(H1_FONT_SIZE_PX)
                .line_height(H1_LINE_HEIGHT_PX)
                .tracking(H1_TRACKING_RATIO)
                .weight(FontWeight::MEDIUM)
                .color(color(ONBOARDING_MUTED))
                .centered(true)
                .fill_width(true),
        )
}

/// Brand cyan-blue selection checkmark circle.
fn render_check_circle(active: bool) -> Div {
    div()
        .size(px(18.0))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if active {
            color(BRAND_BLUE)
        } else {
            color(ONBOARDING_CARD_BORDER)
        })
        .bg(if active {
            color(BRAND_BLUE)
        } else {
            color_alpha(0x00000000)
        })
        .flex()
        .items_center()
        .justify_center()
        .when(active, |d| d.child(icon("check", 11.0, color(N50))))
}

fn render_animated_dots(
    anim_state: Rc<RefCell<OnboardingAnimState>>,
    cx: &mut Context<PrismApp>,
) -> Div {
    const COUNT: usize = 4;
    const DOT_H: f32 = 7.0;
    const INACTIVE_W: f32 = 7.0;
    const ACTIVE_W: f32 = 22.0;
    const GAP: f32 = 5.0;
    // Exact total width is invariant regardless of which dot is active:
    // (COUNT - 1) * INACTIVE_W + ACTIVE_W + (COUNT - 1) * GAP
    let total_w = (COUNT - 1) as f32 * INACTIVE_W + ACTIVE_W + (COUNT - 1) as f32 * GAP;

    div()
        .relative()
        .w(px(total_w))
        .h(px(24.0))
        .flex()
        .flex_row()
        .items_center()
        // Spring-animated dots painted smoothly at 60fps
        .child(
            div().absolute().inset_0().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        let pos = anim_state.borrow().dot_spring.pos;
                        let cy = f32::from(bounds.top()) + f32::from(bounds.size.height) * 0.5;
                        let mut weights = [0.0_f32; COUNT];
                        let mut sum_w = 0.0_f32;
                        for (i, slot) in weights.iter_mut().enumerate() {
                            let closeness = (1.0 - (i as f32 - pos).abs()).clamp(0.0, 1.0);
                            *slot = INACTIVE_W + (ACTIVE_W - INACTIVE_W) * closeness;
                            sum_w += *slot;
                        }
                        let drawn_total = sum_w + (COUNT - 1) as f32 * GAP;
                        let mut x = f32::from(bounds.left())
                            + (f32::from(bounds.size.width) - drawn_total) * 0.5;
                        for (i, w) in weights.into_iter().enumerate() {
                            let closeness = (1.0 - (i as f32 - pos).abs()).clamp(0.0, 1.0);
                            // Smooth neutral-to-brand-blue blend (`#0485f7` = 0.016, 0.522, 0.969)
                            let r = 0.46 + (0.016 - 0.46) * closeness;
                            let g = 0.48 + (0.522 - 0.48) * closeness;
                            let b = 0.52 + (0.969 - 0.52) * closeness;
                            let a = 0.34 + (1.0 - 0.34) * closeness;
                            window.paint_quad(gpui::quad(
                                Bounds::new(point(px(x), px(cy - DOT_H * 0.5)), size(px(w), px(DOT_H))),
                                Corners::all(px(DOT_H * 0.5)),
                                gpui::Rgba { r, g, b, a },
                                gpui::Edges::all(px(0.0)),
                                gpui::transparent_black(),
                                gpui::BorderStyle::Solid,
                            ));
                            x += w + GAP;
                        }
                    },
                )
                .size_full(),
            ),
        )
        // Invisible click hit targets evenly spanning the compact dot cluster
        .children(OnboardingStep::all().into_iter().map(|s| {
            let i = s.index();
            div()
                .id(("onb-dot", i))
                .flex_1()
                .h_full()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.onboarding_set_step(s, cx);
                    }),
                )
        }))
}

fn render_footer(state: &OnboardingState, cx: &mut Context<PrismApp>) -> Div {
    let step = state.step;
    let cta_hovered = state.cta_hovered;
    let cta_label = match step {
        OnboardingStep::Welcome => "Get started",
        OnboardingStep::Workspace | OnboardingStep::AiSetup => "Continue",
        OnboardingStep::Ready => match state.start_action {
            OnboardingStartAction::OpenSampleProject => "Open Sample Paper",
            OnboardingStartAction::OpenDashboard => "Go to Dashboard",
        },
    };
    let cta_style = SquircleButtonStyle::primary(cta_hovered);

    div()
        .relative()
        .h(px(66.0))
        .w_full()
        .flex_shrink_0()
        .px(px(28.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        // Left slot: Back button
        .child(
            div()
                .w(px(200.0))
                .flex()
                .flex_row()
                .items_center()
                .when(step.prev().is_some(), |d| {
                    d.child(
                        div()
                            .id("onb-back-btn")
                            .px(px(14.0))
                            .py(px(9.0))
                            .rounded(radius_pill())
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(ONBOARDING_MUTED))
                            .cursor_pointer()
                            .hover(|s| {
                                s.text_color(color(TEXT_PRIMARY))
                                    .bg(color_alpha(0xffffff0f))
                            })
                            .active(|s| s.opacity(0.75))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.onboarding_prev_step(cx);
                                }),
                            )
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon("chevron_left", 14.0, color(ONBOARDING_MUTED)))
                            .child("Back"),
                    )
                }),
        )
        // Center slot: spring-animated pagination dots with tight spacing
        .child(render_animated_dots(state.anim.clone(), cx))
        // Right slot: reusable GPU CSS superellipse squircle CTA
        .child(
            div()
                .w(px(200.0))
                .flex()
                .flex_row()
                .justify_end()
                .child(
                    div()
                        .id("onb-cta-btn")
                        .relative()
                        .px(px(13.0))
                        .h(px(CTA_HEIGHT_PX))
                        .cursor_pointer()
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            this.onboarding_set_cta_hovered(*hovered, cx);
                        }))
                        .active(|s| s.opacity(0.88))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.onboarding_next_step(window, cx);
                            }),
                        )
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(5.0))
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, (), window, _| {
                                        paint_squircle_button_styled(window, bounds, cta_style);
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
                                .child(
                                    MorphingText::new("onb-cta-label", cta_label)
                                        .font_size(CTA_FONT_SIZE_PX)
                                        .tracking(CTA_TRACKING_RATIO)
                                        .weight(FontWeight::SEMIBOLD)
                                        .color(color(N50)),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .flex()
                                .items_center()
                                .child(icon("chevron_right", 13.0, color(N50))),
                        ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_step_navigation_and_indexing_roundtrip() {
        let all = OnboardingStep::all();
        assert_eq!(all.len(), 4);
        for (idx, step) in all.iter().enumerate() {
            assert_eq!(step.index(), idx);
            assert_eq!(OnboardingStep::from_index(idx), *step);
        }
        assert_eq!(OnboardingStep::from_index(99), OnboardingStep::Ready);

        assert_eq!(OnboardingStep::Welcome.prev(), None);
        assert_eq!(OnboardingStep::Welcome.next(), Some(OnboardingStep::Workspace));
        assert_eq!(OnboardingStep::Workspace.next(), Some(OnboardingStep::AiSetup));
        assert_eq!(OnboardingStep::AiSetup.next(), Some(OnboardingStep::Ready));
        assert_eq!(OnboardingStep::Ready.next(), None);
        assert_eq!(OnboardingStep::Ready.prev(), Some(OnboardingStep::AiSetup));
    }

    #[test]
    fn onboarding_anim_state_converges_springs() {
        let mut st = OnboardingAnimState::default();
        let mut t = st.start;
        for _ in 0..120 {
            t += std::time::Duration::from_millis(16);
            let _ = st.step_frame(t, 2);
        }
        assert!((st.dot_spring.pos - 2.0).abs() < 0.01);
    }
}
