use gpui::{
    AnyElement, Context, Corners, Div, Focusable, FontWeight, MouseButton, canvas, div, img,
    prelude::*, px,
};

use crate::app::{AppScreen, PrismApp, SettingsFolderField};
use crate::models::{AiProvider, PageSize, PreviewLayout, TexEngine, is_image_file};
use crate::services::ai::parse_http_url;
use crate::services::updater::{self, UpdateInstallMode, UpdateState};
use crate::services::voice::format_bytes;
use crate::ui::anim;
use crate::ui::assets::{icon, provider_color_image};
use crate::ui::morph_text::MorphingText;
use crate::ui::smooth_scroll::smooth_scroll_y;
use crate::ui::squircle::{
    SquircleButtonStyle, paint_squircle_button_styled, render_squircle_segmented_track,
};
use crate::ui::theme::{
    ACCENT_ERROR, ACCENT_SUCCESS, ACCENT_WARNING, BRAND_BLUE, N50, N150, TEXT_PRIMARY,
    TEXT_SECONDARY, TEXT_TERTIARY, color, color_alpha, menu_shadow, radius_pill,
};

const RAIL_BG: u32 = 0x141518;
const BODY_BG: u32 = 0x0b0c0e;
const CARD_BG: u32 = 0x101114;
const CARD_BORDER: u32 = 0x22242a;
const ROW_DIVIDER: u32 = 0x1d1f24;
const INPUT_BG: u32 = 0x14161a;
const INPUT_BORDER: u32 = 0x292c34;
const NAV_ACTIVE_BG: u32 = 0x26282e;
const NAV_HOVER_BG: u32 = 0x1c1e23;
const SEGMENT_TRACK_BG: u32 = 0x16181c;
const SEGMENT_ACTIVE_BG: u32 = 0x2d313b;
const SETTINGS_SEG_TRACK_BG: u32 = 0x08090b;
const CARD_ACTIVE_BG: u32 = 0x0c1b2e;
const CARD_ACTIVE_BORDER: u32 = BRAND_BLUE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Models,
    Voice,
    Export,
    Changelog,
    Project,
}

impl SettingsTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Models => "Models",
            Self::Voice => "Voice",
            Self::Export => "Export & Paths",
            Self::Changelog => "Changelog",
            Self::Project => "Active Project",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::General => {
                "Configure LaTeX compilation defaults, preview layout, and editor behavior."
            }
            Self::Models => "Connect any AI provider, custom endpoint, or local model server.",
            Self::Voice => {
                "Offline GPU speech-to-text powered by Google AI Edge LiteRT-LM & Gemma 4 E2B."
            }
            Self::Export => {
                "Configure default folders for exported project files and compiled PDFs."
            }
            Self::Changelog => {
                "All changes from the current version through upcoming releases."
            }
            Self::Project => {
                "Manage compiler settings, main file, and exports for the open project."
            }
        }
    }

    fn search_keywords(self) -> &'static str {
        match self {
            Self::General => {
                if crate::models::is_dev_build() {
                    "general app defaults auto select latex provider tex engine pdflatex xelatex lualatex page size letter a4 a3 a5 legal layout segmented continuous word wrap progressive blur fade editor diagnostics ai debug stream debugger storage local data directory software update updates version check release download restart upgrade current welcome onboarding guide replay"
                } else {
                    "general app defaults auto select latex provider tex engine pdflatex xelatex lualatex page size letter a4 a3 a5 legal layout segmented continuous word wrap progressive blur fade editor storage local data directory software update updates version check release download restart upgrade current"
                }
            }
            Self::Models => {
                "models ai provider gemini openai openrouter groq deepseek anthropic claude ollama local api key endpoint base url verify test connection temperature max output tokens context system prompt"
            }
            Self::Voice => {
                "voice eloquent gemma audio mic microphone speech dictation offline gpu download model litert"
            }
            Self::Export => "export paths folder directory pdf download save output locations",
            Self::Changelog => {
                "changelog release notes history whats new updates changes video version"
            }
            Self::Project => "project active main file engine compile export pdf download",
        }
    }

    fn icon_name(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Models => "sparkles",
            Self::Voice => "mic",
            Self::Export => "download",
            Self::Changelog => "info",
            Self::Project => "folder",
        }
    }

    fn scope_label(self) -> &'static str {
        match self {
            Self::Project => "Project Settings",
            Self::General | Self::Models | Self::Voice | Self::Export | Self::Changelog => {
                "Global Settings"
            }
        }
    }
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

#[derive(Clone, Copy)]
struct SearchFlags {
    // General
    layout: bool,
    engine: bool,
    wrap: bool,
    blur: bool,
    diagnostics: bool,
    page_size: bool,
    storage: bool,
    updates: bool,
    onboarding: bool,
    // Models
    provider: bool,
    base_url: bool,
    api_key: bool,
    models: bool,
    verify: bool,
    temperature: bool,
    max_tokens: bool,
    doc_context: bool,
    system_prompt: bool,
    // Voice
    voice: bool,
    // Export
    export_dir: bool,
    pdf_dir: bool,
    // Changelog
    changelog: bool,
    // Project
    project: bool,
}

impl SearchFlags {
    fn from_query(q: &str, active_project_name: Option<&str>) -> Self {
        let is_dev = crate::models::is_dev_build();
        let project_name_match = active_project_name
            .map(|n| contains_ci(n, q))
            .unwrap_or(false);
        Self {
            layout: contains_ci(
                "preview layout default pages continuous segmented paginated reading",
                q,
            ),
            engine: contains_ci(
                "auto select latex provider default tex engine pdflatex xelatex lualatex compiler ctan package download",
                q,
            ),
            wrap: contains_ci("word wrap alt+z editor lines automatic", q),
            blur: contains_ci(
                "editor progressive blur fade top bottom bars visual",
                q,
            ),
            diagnostics: is_dev
                && contains_ci(
                    "diagnostics ai debug issues compiler stream debugger",
                    q,
                ),
            page_size: contains_ci(
                "default pdf page size letter a4 a3 a5 legal paper geometry",
                q,
            ),
            storage: contains_ci("workspace storage local data directory path", q),
            updates: contains_ci(
                "software update updates version check release download restart upgrade current",
                q,
            ),
            onboarding: is_dev
                && contains_ci(
                    "welcome guide onboarding replay intro setup tour first run",
                    q,
                ),
            provider: contains_ci(
                "provider ai gemini openai openrouter groq deepseek anthropic claude ollama local model",
                q,
            ),
            base_url: contains_ci(
                "api endpoint base url override proxy openrouter groq ollama local server",
                q,
            ),
            api_key: contains_ci("api key secret credentials token", q),
            models: contains_ci(
                "available models fetch live discovery custom model id",
                q,
            ),
            verify: contains_ci("verify connection test request health", q),
            temperature: contains_ci(
                "temperature creativity lower higher latex syntax",
                q,
            ),
            max_tokens: contains_ci("max output tokens length cap auto 2048 4096 8192", q),
            doc_context: contains_ci(
                "latex document context attach active tex diagnostics prompts",
                q,
            ),
            system_prompt: contains_ci(
                "custom system prompt instructions conversation",
                q,
            ),
            voice: contains_ci(
                "voice eloquent gemma audio mic microphone speech dictation offline gpu download model litert",
                q,
            ),
            export_dir: contains_ci(
                "default project export folder directory path output locations tex asset files",
                q,
            ),
            pdf_dir: contains_ci(
                "pdf download folder directory path output locations destination preview",
                q,
            ),
            changelog: contains_ci(
                "changelog release notes history whats new changes video version",
                q,
            ),
            project: project_name_match
                || contains_ci(
                    "active project settings tex engine compiler main latex file export pdf download",
                    q,
                ),
        }
    }

    fn any_general_editor(&self) -> bool {
        self.engine || self.wrap || self.blur || self.diagnostics || self.page_size
    }

    fn any_general(&self) -> bool {
        self.layout || self.any_general_editor() || self.storage || self.updates || self.onboarding
    }

    fn any_connection(&self) -> bool {
        self.base_url || self.api_key || self.models || self.verify
    }

    fn any_generation(&self) -> bool {
        self.temperature || self.max_tokens || self.doc_context || self.system_prompt
    }

    fn any_models(&self) -> bool {
        self.provider || self.any_connection() || self.any_generation()
    }

    fn any_export(&self) -> bool {
        self.export_dir || self.pdf_dir
    }

    fn any_match(&self) -> bool {
        self.any_general()
            || self.any_models()
            || self.voice
            || self.any_export()
            || self.changelog
            || self.project
    }
}

fn section_heading(title: &'static str, subtitle: Option<&'static str>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(14.5))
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

fn grouped_card() -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded(px(12.0))
        .bg(color(CARD_BG))
        .border_1()
        .border_color(color(CARD_BORDER))
        .overflow_hidden()
        .flex()
        .flex_col()
}

fn grouped_row(with_bottom_border: bool) -> Div {
    div()
        .w_full()
        .min_w_0()
        .px(px(16.0))
        .py(px(13.0))
        .when(with_bottom_border, |d| {
            d.border_b_1().border_color(color(ROW_DIVIDER))
        })
        .flex()
        .flex_col()
        .gap(px(10.0))
}

fn grouped_card_from_rows(rows: Vec<Div>) -> Div {
    let last_idx = rows.len().saturating_sub(1);
    let mut card = grouped_card();
    for (idx, row) in rows.into_iter().enumerate() {
        card = card.child(
            div()
                .w_full()
                .min_w_0()
                .when(idx < last_idx, |d| {
                    d.border_b_1().border_color(color(ROW_DIVIDER))
                })
                .child(row),
        );
    }
    card
}

fn row_header_between(title: &'static str, desc: impl Into<String>) -> Div {
    let desc_str: String = desc.into();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child(desc_str),
                ),
        )
}

fn toggle_switch(id: impl Into<gpui::ElementId>, checked: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w(px(36.0))
        .h(px(20.0))
        .flex_shrink_0()
        .rounded(radius_pill())
        .p(px(2.0))
        .bg(color(if checked {
            CARD_ACTIVE_BORDER
        } else {
            SEGMENT_ACTIVE_BG
        }))
        .flex()
        .flex_row()
        .items_center()
        .when(checked, |d| d.justify_end())
        .when(!checked, |d| d.justify_start())
        .cursor_pointer()
        .child(
            div()
                .size(px(16.0))
                .rounded(radius_pill())
                .bg(color(if checked { N50 } else { TEXT_TERTIARY })),
        )
}

fn chip_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
    active: bool,
) -> gpui::Stateful<Div> {
    let label_str: String = label.into();
    div()
        .id(id)
        .h(px(28.0))
        .px(px(11.0))
        .rounded(radius_pill())
        .border_1()
        .border_color(color(if active {
            CARD_ACTIVE_BORDER
        } else {
            INPUT_BORDER
        }))
        .bg(color(if active {
            CARD_ACTIVE_BG
        } else {
            SEGMENT_TRACK_BG
        }))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(!active, |d| d.hover(|s| s.bg(color(NAV_HOVER_BG))))
        .text_size(px(12.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(color(if active {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        }))
        .child(label_str)
}

fn wireframe_bar(width: f32, active: bool) -> Div {
    div()
        .w(px(width))
        .h(px(3.0))
        .rounded(radius_pill())
        .bg(color(if active { BRAND_BLUE } else { 0x353945 }))
}

fn render_layout_wireframe(layout: PreviewLayout, active: bool) -> Div {
    let sheet_bg = color(if active { 0x0e1d30 } else { 0x17191f });
    let sheet_border = color(if active {
        CARD_ACTIVE_BORDER
    } else {
        INPUT_BORDER
    });

    let viewport = div()
        .w_full()
        .h(px(90.0))
        .rounded(px(8.0))
        .bg(color(BODY_BG))
        .border_1()
        .border_color(color(ROW_DIVIDER))
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .justify_start()
        .pt(px(10.0));

    match layout {
        PreviewLayout::Segmented => viewport
            .gap(px(6.0))
            .child(
                div()
                    .w(px(86.0))
                    .h(px(46.0))
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .bg(sheet_bg)
                    .border_1()
                    .border_color(sheet_border)
                    .p(px(7.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.5))
                    .child(wireframe_bar(42.0, active))
                    .child(wireframe_bar(66.0, active))
                    .child(wireframe_bar(58.0, active))
                    .child(wireframe_bar(46.0, active)),
            )
            .child(
                div()
                    .w(px(86.0))
                    .h(px(38.0))
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .bg(sheet_bg)
                    .border_1()
                    .border_color(sheet_border)
                    .p(px(7.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.5))
                    .child(wireframe_bar(62.0, active))
                    .child(wireframe_bar(50.0, active)),
            ),
        PreviewLayout::Continuous => viewport.child(
            div()
                .w(px(86.0))
                .h(px(84.0))
                .flex_shrink_0()
                .rounded_t(px(4.0))
                .bg(sheet_bg)
                .border_t_1()
                .border_l_1()
                .border_r_1()
                .border_color(sheet_border)
                .p(px(7.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(wireframe_bar(42.0, active))
                .child(wireframe_bar(66.0, active))
                .child(wireframe_bar(58.0, active))
                .child(wireframe_bar(64.0, active))
                .child(wireframe_bar(52.0, active))
                .child(wireframe_bar(66.0, active))
                .child(wireframe_bar(44.0, active)),
        ),
    }
}

pub fn render_settings_modal(
    app: &PrismApp,
    window_width: f32,
    window_height: f32,
    cx: &mut Context<PrismApp>,
) -> Option<AnyElement> {
    if !app.settings_open {
        return None;
    }

    let modal_w = (window_width - 72.0).clamp(720.0, 960.0);
    let modal_h = (window_height - 64.0).clamp(500.0, 680.0);

    let search_q = app.settings_search_input.read(cx).text().trim().to_string();
    let is_searching = !search_q.is_empty();
    let search_focus = app.settings_search_input.focus_handle(cx);

    let (active_pid, active_project_name) = match &app.screen {
        AppScreen::Workspace(w) => (
            Some(w.project.summary.id.as_str()),
            Some(w.project.summary.name.as_str()),
        ),
        AppScreen::Onboarding(_) | AppScreen::Dashboard => (None, None),
    };

    let flags = SearchFlags::from_query(&search_q, active_project_name);

    let nav_tabs = [
        SettingsTab::General,
        SettingsTab::Models,
        SettingsTab::Voice,
        SettingsTab::Export,
        SettingsTab::Changelog,
    ];
    let visible_tabs: Vec<SettingsTab> = nav_tabs
        .into_iter()
        .filter(|t| {
            !is_searching
                || contains_ci(t.label(), &search_q)
                || contains_ci(t.search_keywords(), &search_q)
                || match t {
                    SettingsTab::General => flags.any_general(),
                    SettingsTab::Models => flags.any_models(),
                    SettingsTab::Voice => flags.voice,
                    SettingsTab::Export => flags.any_export(),
                    SettingsTab::Changelog => flags.changelog,
                    SettingsTab::Project => flags.project,
                }
        })
        .collect();

    let visible_projects: Vec<_> = app
        .projects
        .iter()
        .filter(|p| !is_searching || contains_ci(&p.name, &search_q))
        .take(8)
        .collect();

    // Left settings sidebar (236px fixed)
    let sidebar = div()
        .w(px(236.0))
        .flex_shrink_0()
        .h_full()
        .bg(color(RAIL_BG))
        .border_r_1()
        .border_color(color(CARD_BORDER))
        .pt(px(14.0))
        .flex()
        .flex_col()
        // Search box
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .px(px(14.0))
                .pb(px(14.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(34.0))
                        .px(px(10.0))
                        .rounded(px(9.0))
                        .bg(color(BODY_BG))
                        .border_1()
                        .border_color(color(CARD_BORDER))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.focus(&search_focus);
                        })
                        .child(icon("search", 13.0, color(TEXT_TERTIARY)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(app.settings_search_input.clone()),
                        )
                        .when(is_searching, |d| {
                            d.child(
                                div()
                                    .id("settings-search-clear")
                                    .flex_shrink_0()
                                    .size(px(20.0))
                                    .rounded(radius_pill())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.settings_search_input
                                                .update(cx, |ti, cx| ti.set_text("", cx));
                                            cx.notify();
                                        }),
                                    )
                                    .child(icon("close", 11.0, color(TEXT_TERTIARY))),
                            )
                        }),
                ),
        )
        // Grouped navigation sections
        .child(
            smooth_scroll_y(
                "settings-nav-scroll",
                app.smooth_scrolls.get("settings-nav-scroll"),
                div()
                    .px(px(14.0))
                    .pb(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .when(!visible_tabs.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .children(visible_tabs.into_iter().enumerate().map(|(idx, tab)| {
                                    let active = !is_searching && app.settings_tab == tab;
                                    div()
                                        .id(("settings-nav-tab", idx))
                                        .h(px(34.0))
                                        .px(px(10.0))
                                        .rounded(px(8.0))
                                        .when(active, |d| d.bg(color(NAV_ACTIVE_BG)))
                                        .when(!active, |d| d.hover(|s| s.bg(color(NAV_HOVER_BG))))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.settings_tab = tab;
                                                if !this
                                                    .settings_search_input
                                                    .read(cx)
                                                    .text()
                                                    .is_empty()
                                                {
                                                    this.settings_search_input
                                                        .update(cx, |ti, cx| ti.set_text("", cx));
                                                }
                                                if tab == SettingsTab::Models
                                                    && !this
                                                        .settings_discovered_models
                                                        .contains_key(&this.settings.ai_provider)
                                                {
                                                    this.fetch_models_for_settings(cx);
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(9.0))
                                                .child(icon(
                                                    tab.icon_name(),
                                                    14.0,
                                                    color(if active {
                                                        TEXT_PRIMARY
                                                    } else {
                                                        TEXT_TERTIARY
                                                    }),
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(color(if active {
                                                            TEXT_PRIMARY
                                                        } else {
                                                            TEXT_SECONDARY
                                                        }))
                                                        .child(tab.label()),
                                                ),
                                        )
                                        .when(tab == SettingsTab::Models, |d| {
                                            d.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .size(px(6.0))
                                                    .rounded(radius_pill())
                                                    .bg(color(if app.ai_configured {
                                                        ACCENT_SUCCESS
                                                    } else {
                                                        ACCENT_WARNING
                                                    })),
                                            )
                                        })
                                        .when(tab == SettingsTab::Voice, |d| {
                                            let dot_hex = if app.voice_download_active {
                                                0x4b8df8
                                            } else if matches!(
                                                app.voice_install_status,
                                                crate::services::voice::EloquentInstallStatus::Installed { .. }
                                            ) {
                                                ACCENT_SUCCESS
                                            } else {
                                                0x525663
                                            };
                                            d.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .size(px(6.0))
                                                    .rounded(radius_pill())
                                                    .bg(color(dot_hex)),
                                            )
                                        })
                                })),
                        )
                    })
                    .when(!visible_projects.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .pb(px(4.0))
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_TERTIARY))
                                        .child("PROJECTS"),
                                )
                                .children(visible_projects.into_iter().enumerate().map(
                                    |(idx, p)| {
                                        let is_open = active_pid == Some(p.id.as_str());
                                        let active = !is_searching
                                            && is_open
                                            && app.settings_tab == SettingsTab::Project;
                                        let pid = p.id.clone();
                                        div()
                                            .id(("settings-nav-proj", idx))
                                            .h(px(33.0))
                                            .px(px(10.0))
                                            .rounded(px(8.0))
                                            .when(active, |d| d.bg(color(NAV_ACTIVE_BG)))
                                            .when(!active, |d| {
                                                d.hover(|s| s.bg(color(NAV_HOVER_BG)))
                                            })
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    if !is_open {
                                                        this.open_project(&pid, window, cx);
                                                    }
                                                    this.settings_tab = SettingsTab::Project;
                                                    if !this
                                                        .settings_search_input
                                                        .read(cx)
                                                        .text()
                                                        .is_empty()
                                                    {
                                                        this.settings_search_input.update(
                                                            cx,
                                                            |ti, cx| ti.set_text("", cx),
                                                        );
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(icon(
                                                        "folder",
                                                        14.0,
                                                        color(if active {
                                                            TEXT_PRIMARY
                                                        } else {
                                                            TEXT_TERTIARY
                                                        }),
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .text_ellipsis()
                                                            .text_size(px(12.5))
                                                            .font_weight(if active {
                                                                FontWeight::MEDIUM
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .text_color(color(if is_open {
                                                                TEXT_PRIMARY
                                                            } else {
                                                                TEXT_SECONDARY
                                                            }))
                                                            .child(p.name.clone()),
                                                    ),
                                            )
                                            .when(is_open, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .h(px(18.0))
                                                        .px(px(6.0))
                                                        .rounded(radius_pill())
                                                        .bg(color(SEGMENT_TRACK_BG))
                                                        .border_1()
                                                        .border_color(color(CARD_BORDER))
                                                        .flex()
                                                        .items_center()
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(color(TEXT_SECONDARY))
                                                        .child("Active"),
                                                )
                                            })
                                    },
                                )),
                        )
                    }),
            )
            .flex_1()
            .min_w_0(),
        )
        // Sidebar footer
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .border_t_1()
                .border_color(color(ROW_DIVIDER))
                .pt(px(10.0))
                .pb(px(14.0))
                .px(px(18.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child("Ctrl+,  ·  Esc"),
                ),
        );

    // Page header content
    let (_scope_label, page_title, page_subtitle) = if is_searching {
        (
            "Search",
            "Search Results",
            format!("Showing settings matching \"{search_q}\""),
        )
    } else {
        (
            app.settings_tab.scope_label(),
            app.settings_tab.label(),
            app.settings_tab.subtitle().to_string(),
        )
    };

    let body = if is_searching {
        render_search_results(app, &search_q, flags, cx)
    } else {
        match app.settings_tab {
            SettingsTab::General => render_general_tab(app, cx),
            SettingsTab::Models => render_models_tab(app, cx),
            SettingsTab::Voice => render_voice_tab(app, cx),
            SettingsTab::Export => render_export_tab(app, cx),
            SettingsTab::Changelog => render_changelog_tab(app, cx),
            SettingsTab::Project => render_project_tab(app, cx),
        }
    };

    let right_pane = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(color(BODY_BG))
        .flex()
        .flex_col()
        .overflow_hidden()
        // Fixed non-scrolling page header with pinned close button
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .bg(color(BODY_BG))
                .child(
                    div()
                        .w_full()
                        .max_w(px(740.0))
                        .mx_auto()
                        .px(px(28.0))
                        .pt(px(20.0))
                        .pb(px(14.0))
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            MorphingText::new("settings-page-title", page_title)
                                                .font_size(21.0)
                                                .line_height(26.0)
                                                .tracking(-0.02)
                                                .weight(FontWeight::SEMIBOLD)
                                                .color(color(TEXT_PRIMARY))
                                                .fill_width(true),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(color(TEXT_TERTIARY))
                                                .child(page_subtitle),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("settings-close-x")
                                .flex_shrink_0()
                                .size(px(30.0))
                                .rounded(radius_pill())
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.close_settings(cx);
                                    }),
                                )
                                .child(icon("close", 15.0, color(TEXT_SECONDARY))),
                        ),
                ),
        )
        // Scrollable reading column
        .child(
            smooth_scroll_y(
                "settings-scroll-body",
                app.smooth_scrolls.get("settings-scroll-body"),
                div()
                    .w_full()
                    .max_w(px(740.0))
                    .mx_auto()
                    .px(px(28.0))
                    .pt(px(18.0))
                    .pb(px(36.0))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(body),
            )
            .flex_1()
            .min_w_0()
            .w_full(),
        )
        // Compact sticky bottom bar
        .child(
            div()
                .w_full()
                .h(px(56.0))
                .flex_shrink_0()
                .border_t_1()
                .border_color(color(ROW_DIVIDER))
                .bg(color(BODY_BG))
                .child(
                    div()
                        .w_full()
                        .max_w(px(740.0))
                        .mx_auto()
                        .h_full()
                        .px(px(28.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(12.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Toggles save automatically · Save to apply API keys & paths"),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .id("settings-cancel-btn")
                                        .h(px(32.0))
                                        .px(px(14.0))
                                        .rounded(radius_pill())
                                        .bg(color(SEGMENT_TRACK_BG))
                                        .border_1()
                                        .border_color(color(INPUT_BORDER))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_settings(cx);
                                            }),
                                        )
                                        .text_size(px(12.5))
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Discard"),
                                )
                                .child(
                                    div()
                                        .id("settings-save-btn")
                                        .h(px(32.0))
                                        .px(px(16.0))
                                        .rounded(radius_pill())
                                        .bg(color(N50))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(color(N150)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.save_settings_from_modal(cx);
                                            }),
                                        )
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(0x0b0c0e))
                                        .child("Save changes"),
                                ),
                        ),
                ),
        );

    let backdrop_visual = if let Some(blur_img) = app.settings_backdrop_blur.clone() {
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
                            Corners::default(),
                            blur_img.clone(),
                            0,
                            false,
                        );
                    },
                )
                .size_full(),
            )
    } else {
        div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(color_alpha(0x000000b8))
    };

    let modal_card = div()
        .w(px(modal_w))
        .h(px(modal_h))
        .rounded(px(16.0))
        .bg(color(BODY_BG))
        .border_1()
        .border_color(color(CARD_BORDER))
        .shadow(menu_shadow())
        .flex()
        .flex_row()
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(sidebar)
        .child(right_pane);

    let overlay = div()
        .absolute()
        .inset_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_settings(cx);
            }),
        )
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(anim::fade_in("settings-backdrop-anim", 160, backdrop_visual))
        .child(anim::slide_up_fade(
            "settings-card-anim",
            180,
            10.0,
            modal_card,
        ));

    Some(overlay.into_any_element())
}

fn render_search_results(
    app: &PrismApp,
    search_q: &str,
    flags: SearchFlags,
    cx: &mut Context<PrismApp>,
) -> Div {
    let mut container = div().w_full().min_w_0().flex().flex_col().gap(px(26.0));

    if !flags.any_match() {
        return container.child(
            grouped_card().child(
                div()
                    .w_full()
                    .py(px(36.0))
                    .px(px(20.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(icon("search", 22.0, color(TEXT_TERTIARY)))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_SECONDARY))
                            .child(format!("No settings matching \"{search_q}\"")),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(color(TEXT_TERTIARY))
                            .child("Try searching for \"engine\", \"blur\", \"API key\", \"Ollama\", or \"PDF\"."),
                    ),
            ),
        );
    }

    if flags.layout {
        container = container.child(render_general_preview_layout_section(app, cx));
    }
    if flags.any_general_editor() {
        container = container.child(render_general_editor_section(
            app,
            flags.engine,
            flags.wrap,
            flags.blur,
            flags.diagnostics,
            flags.page_size,
            cx,
        ));
    }
    if flags.storage {
        container = container.child(render_general_storage_section(app));
    }
    if flags.updates {
        container = container.child(render_general_updates_section(app, cx));
    }
    if flags.onboarding && crate::models::is_dev_build() {
        container = container.child(render_general_onboarding_section(cx));
    }
    if flags.provider {
        container = container.child(render_models_provider_section(app, cx));
    }
    if flags.any_connection() {
        container = container.child(render_models_connection_section(
            app,
            flags.base_url,
            flags.api_key,
            flags.models,
            flags.verify,
            cx,
        ));
    }
    if flags.any_generation() {
        container = container.child(render_models_generation_section(
            app,
            flags.temperature,
            flags.max_tokens,
            flags.doc_context,
            flags.system_prompt,
            cx,
        ));
    }
    if flags.voice {
        container = container.child(render_voice_model_section(app, cx));
    }
    if flags.any_export() {
        container = container.child(render_export_locations_section(
            app,
            flags.export_dir,
            flags.pdf_dir,
            cx,
        ));
    }
    if flags.changelog {
        container = container.child(render_changelog_tab(app, cx));
    }
    if flags.project {
        container = container.child(render_project_tab(app, cx));
    }

    container
}

fn render_general_tab(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(26.0))
        .child(render_general_preview_layout_section(app, cx))
        .child(render_general_editor_section(
            app, true, true, true, crate::models::is_dev_build(), true, cx,
        ))
        .child(render_general_storage_section(app))
        .child(render_general_updates_section(app, cx))
        .when(crate::models::is_dev_build(), |d| {
            d.child(render_general_onboarding_section(cx))
        })
}

fn render_general_preview_layout_section(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    let layouts = [
        (
            PreviewLayout::Segmented,
            "Distinct page sheets with clear breaks between pages.",
        ),
        (
            PreviewLayout::Continuous,
            "Seamless vertical stream for uninterrupted reading.",
        ),
    ];

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading(
            "Preview Layout",
            Some("Choose how compiled PDF pages are presented in the workspace preview."),
        ))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .children(layouts.into_iter().enumerate().map(|(idx, (layout, desc))| {
                    let active = app.settings.default_preview_layout == layout;
                    div()
                        .id(("set-def-layout", idx))
                        .flex_1()
                        .min_w_0()
                        .rounded(px(12.0))
                        .p(px(14.0))
                        .border_1()
                        .border_color(color(if active {
                            CARD_ACTIVE_BORDER
                        } else {
                            CARD_BORDER
                        }))
                        .bg(color(if active {
                            CARD_ACTIVE_BG
                        } else {
                            CARD_BG
                        }))
                        .when(!active, |d| d.hover(|s| s.bg(color(NAV_HOVER_BG))))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.settings.default_preview_layout = layout;
                                this.persist_settings_live(cx);
                                cx.notify();
                            }),
                        )
                        .child(render_layout_wireframe(layout, active))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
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
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(color(TEXT_PRIMARY))
                                                .child(layout.short_label()),
                                        )
                                        .child(
                                            div()
                                                .size(px(16.0))
                                                .flex_shrink_0()
                                                .rounded(radius_pill())
                                                .border_1()
                                                .border_color(color(if active {
                                                    CARD_ACTIVE_BORDER
                                                } else {
                                                    INPUT_BORDER
                                                }))
                                                .when(active, |d| {
                                                    d.bg(color(CARD_ACTIVE_BORDER))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(icon("check", 10.0, color(N50)))
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(desc),
                                ),
                        )
                })),
        )
}

fn render_general_editor_section(
    app: &PrismApp,
    show_engine: bool,
    show_wrap: bool,
    show_blur: bool,
    show_diagnostics: bool,
    show_page_size: bool,
    cx: &mut Context<PrismApp>,
) -> Div {
    let engines = [TexEngine::PdfLaTeX, TexEngine::XeLaTeX, TexEngine::LuaLaTeX];
    let page_sizes = [
        PageSize::Letter,
        PageSize::A4,
        PageSize::A3,
        PageSize::A5,
        PageSize::Legal,
    ];

    let mut rows: Vec<Div> = Vec::new();

    if show_engine {
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "Automatically select LaTeX provider",
                    "Detect pdfLaTeX, XeLaTeX, or LuaLaTeX per file and download missing CTAN packages on demand.",
                )
                .child(
                    toggle_switch(
                        "set-auto-tex-engine-toggle",
                        app.settings.auto_select_tex_engine,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.auto_select_tex_engine =
                                !this.settings.auto_select_tex_engine;
                            this.persist_settings_live(cx);
                            if this.settings.auto_select_tex_engine {
                                this.refresh_active_file_engine(cx);
                            }
                            cx.notify();
                        }),
                    ),
                ),
            ),
        );

        if !app.settings.auto_select_tex_engine {
            let active_idx = engines
                .iter()
                .position(|e| *e == app.settings.default_tex_engine)
                .unwrap_or(0);
            let cells = engines
                .into_iter()
                .enumerate()
                .map(|(idx, eng)| {
                    let active = idx == active_idx;
                    div()
                        .id(("set-def-eng", idx))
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
                        .text_color(color(if active { N50 } else { TEXT_TERTIARY }))
                        .when(!active, |d| d.hover(|s| s.text_color(color(TEXT_PRIMARY))))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.settings.default_tex_engine = eng;
                                this.persist_settings_live(cx);
                                cx.notify();
                            }),
                        )
                        .child(eng.label())
                        .into_any_element()
                })
                .collect();
            rows.push(
                grouped_row(false).child(
                    row_header_between(
                        "Default TeX engine",
                        "Manual compiler selected when automatic provider detection is turned off.",
                    )
                    .child(render_squircle_segmented_track(
                        "set-def-eng-track",
                        active_idx,
                        78.0,
                        34.0,
                        3.0,
                        SETTINGS_SEG_TRACK_BG,
                        SquircleButtonStyle::segment_active(),
                        cells,
                    )),
                ),
            );
        }
    }

    if show_wrap {
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "Word wrap (Alt+Z)",
                    "Automatically wrap long LaTeX lines in the code editor.",
                )
                .child(
                    toggle_switch("set-word-wrap-toggle", app.settings.default_word_wrap)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.settings.default_word_wrap = !this.settings.default_word_wrap;
                                this.persist_settings_live(cx);
                                cx.notify();
                            }),
                        ),
                ),
            ),
        );
    }

    if show_blur {
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "Editor progressive blur",
                    "Softly fade editor content beneath the floating top and bottom bars.",
                )
                .child(
                    toggle_switch(
                        "set-editor-blur-toggle",
                        app.settings.editor_progressive_blur,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.editor_progressive_blur =
                                !this.settings.editor_progressive_blur;
                            this.persist_settings_live(cx);
                            cx.notify();
                        }),
                    ),
                ),
            ),
        );
    }

    if show_diagnostics && crate::models::is_dev_build() {
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "Diagnostics & AI Debug",
                    "Show diagnostics controls in the AI dock and the AI Debug tab in Tools.",
                )
                .child(
                    toggle_switch("set-diagnostics-toggle", app.settings.show_diagnostics)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.settings.show_diagnostics = !this.settings.show_diagnostics;
                                this.persist_settings_live(cx);
                                cx.notify();
                            }),
                        ),
                ),
            ),
        );
    }

    if show_page_size {
        let active_ps_idx = page_sizes
            .iter()
            .position(|sz| *sz == app.settings.default_page_size)
            .unwrap_or(0);
        let ps_cells = page_sizes
            .into_iter()
            .enumerate()
            .map(|(idx, sz)| {
                let active = idx == active_ps_idx;
                div()
                    .id(("set-def-ps", idx))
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
                    .text_color(color(if active { N50 } else { TEXT_TERTIARY }))
                    .when(!active, |d| d.hover(|s| s.text_color(color(TEXT_PRIMARY))))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.default_page_size = sz;
                            this.persist_settings_live(cx);
                            cx.notify();
                        }),
                    )
                    .child(sz.label())
                    .into_any_element()
            })
            .collect();
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child("Default PDF page size"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Paper geometry applied when opening projects."),
                        ),
                )
                .child(render_squircle_segmented_track(
                    "set-def-ps-track",
                    active_ps_idx,
                    64.0,
                    34.0,
                    3.0,
                    SETTINGS_SEG_TRACK_BG,
                    SquircleButtonStyle::segment_active(),
                    ps_cells,
                )),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Editor & Compilation", None))
        .child(grouped_card_from_rows(rows))
}

fn render_general_storage_section(app: &PrismApp) -> Div {
    let data_root = app.storage.root_dir().display().to_string();

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Workspace Storage", None))
        .child(
            grouped_card().child(
                grouped_row(false)
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_PRIMARY))
                            .child("Local data directory"),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(color(TEXT_TERTIARY))
                            .child(data_root),
                    ),
            ),
        )
}

fn render_general_updates_section(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    let current_ver = updater::current_app_version();
    let mode_label = std::env::current_exe()
        .map(|p| updater::detect_install_mode_for_exe(&p))
        .unwrap_or(UpdateInstallMode::PortableExe);
    let mode_text = match mode_label {
        UpdateInstallMode::InnoSetupInstaller => "Installer",
        UpdateInstallMode::PortableExe => "Portable",
    };

    let (badge_text, badge_fg, badge_bg) = match &app.update_state {
        UpdateState::Idle => (format!("v{current_ver}"), TEXT_TERTIARY, color_alpha(0xffffff12)),
        UpdateState::Checking => (
            "Checking…".to_string(),
            0x6ea8fe,
            color_alpha(0x4b8df826),
        ),
        UpdateState::UpToDate { .. } => (
            "Up to date".to_string(),
            ACCENT_SUCCESS,
            color_alpha(0x28c76f26),
        ),
        UpdateState::Downloading(_) => (
            "Downloading".to_string(),
            0x6ea8fe,
            color_alpha(0x4b8df826),
        ),
        UpdateState::Verifying { .. } => (
            "Verifying".to_string(),
            0x6ea8fe,
            color_alpha(0x4b8df826),
        ),
        UpdateState::ReadyToRestart(staged) => (
            format!("Ready ({})", staged.tag),
            ACCENT_SUCCESS,
            color_alpha(0x28c76f26),
        ),
        UpdateState::Failed { .. } => (
            "Update failed".to_string(),
            ACCENT_ERROR,
            color_alpha(0xf8717126),
        ),
    };

    let header_row = div()
        .w_full()
        .px(px(16.0))
        .py(px(14.0))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child(if crate::models::is_dev_build() {
                            format!("Folio v{current_ver} (Dev)")
                        } else {
                            format!("Folio v{current_ver}")
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child(format!(
                            "Automatic updates via GitHub Releases · {mode_text}"
                        )),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .h(px(24.0))
                .px(px(10.0))
                .rounded(radius_pill())
                .bg(badge_bg)
                .flex()
                .items_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(badge_fg))
                .child(badge_text),
        );

    let body = match &app.update_state {
        UpdateState::Downloading(p) => {
            let frac = p.overall_fraction.clamp(0.0, 1.0);
            let pct = (frac * 100.0).round().clamp(0.0, 100.0) as u32;
            let stage = if p.attempt > 1 {
                format!(
                    "Downloading {} ({}) · Retry {}",
                    p.tag, p.asset_name, p.attempt
                )
            } else {
                format!("Downloading {} ({})", p.tag, p.asset_name)
            };
            let bytes_label = if p.total_bytes > 0 {
                format!(
                    "{} / {}",
                    format_bytes(p.downloaded_bytes),
                    format_bytes(p.total_bytes)
                )
            } else if p.downloaded_bytes > 0 {
                format_bytes(p.downloaded_bytes)
            } else {
                "Starting…".to_string()
            };
            let speed_label = if p.speed_bps > 1024.0 {
                format!("{}/s", format_bytes(p.speed_bps as u64))
            } else {
                "Connecting…".to_string()
            };

            div()
                .w_full()
                .px(px(16.0))
                .py(px(15.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child(stage),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(0x6ea8fe))
                                .child(format!("{pct}%")),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(8.0))
                        .rounded(radius_pill())
                        .bg(color(SEGMENT_TRACK_BG))
                        .border_1()
                        .border_color(color(INPUT_BORDER))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(frac.clamp(0.02, 1.0)))
                                .rounded(radius_pill())
                                .bg(color(BRAND_BLUE)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(bytes_label),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(speed_label),
                        ),
                )
        }
        UpdateState::Verifying { tag, asset_name } => div()
            .w_full()
            .px(px(16.0))
            .py(px(15.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_PRIMARY))
                            .child(format!(
                                "Verifying SHA-256 signature for {tag} ({asset_name})…"
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(0x6ea8fe))
                            .child("100%"),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(8.0))
                    .rounded(radius_pill())
                    .bg(color(SEGMENT_TRACK_BG))
                    .border_1()
                    .border_color(color(INPUT_BORDER))
                    .overflow_hidden()
                    .child(div().h_full().w_full().rounded(radius_pill()).bg(color(BRAND_BLUE))),
            ),
        UpdateState::ReadyToRestart(staged) => {
            let tag = staged.tag.clone();
            grouped_row(false).child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(format!("Folio {tag} is ready to install")),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child("Downloaded and SHA-256 verified. Restart Folio to finish updating."),
                            ),
                    )
                    .child(
                    div()
                        .id("set-restart-update-btn")
                        .relative()
                        .flex_shrink_0()
                        .h(px(34.0))
                        .px(px(14.0))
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
                                this.apply_staged_update_and_restart(cx);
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
                                .child(icon("refresh", 13.0, color(N50))),
                        )
                        .child(
                            div()
                                .relative()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(N50))
                                .child("Restart to update"),
                        ),
                ),
            )
        }
        state @ (UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate { .. }
        | UpdateState::Failed { .. }) => {
            let is_checking = matches!(state, UpdateState::Checking);
            let (title, subtitle, sub_color, btn_label) = match state {
                UpdateState::Checking => (
                    "Checking for updates",
                    "Contacting GitHub Releases for the latest version…".to_string(),
                    TEXT_TERTIARY,
                    "Checking…",
                ),
                UpdateState::UpToDate { checked_version } => (
                    "You're up to date",
                    format!("Folio v{checked_version} is the latest available release."),
                    ACCENT_SUCCESS,
                    "Check for updates",
                ),
                UpdateState::Failed { message } => (
                    "Could not complete update",
                    message.clone(),
                    ACCENT_ERROR,
                    "Retry check",
                ),
                _ => (
                    "Check for updates",
                    "Check GitHub Releases and download verified updates in the background."
                        .to_string(),
                    TEXT_TERTIARY,
                    "Check for updates",
                ),
            };

            div()
                .w_full()
                .px(px(16.0))
                .py(px(14.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child(title),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(12.0))
                                .text_color(color(sub_color))
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .id("set-check-updates-btn")
                        .flex_shrink_0()
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(color(CARD_BG))
                        .border_1()
                        .border_color(color(CARD_BORDER))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(if is_checking {
                            TEXT_TERTIARY
                        } else {
                            TEXT_PRIMARY
                        }))
                        .when(!is_checking, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .active(|s| s.opacity(0.8))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.check_for_updates(true, cx);
                                    }),
                                )
                        })
                        .child(btn_label),
                )
        }
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Software Updates", None))
        .child(grouped_card().child(header_row).child(body))
}

fn render_general_onboarding_section(cx: &mut Context<PrismApp>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Welcome Guide", None))
        .child(
            grouped_card().child(
                grouped_row(false).child(
                    row_header_between(
                        "First-run onboarding",
                        "Revisit the setup tour to adjust workspace defaults or configure AI.",
                    )
                    .child(
                        div()
                            .id("set-replay-onboarding-btn")
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(color(CARD_BG))
                            .border_1()
                            .border_color(color(CARD_BORDER))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_PRIMARY))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(NAV_HOVER_BG)))
                            .active(|s| s.opacity(0.8))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.start_onboarding(cx);
                                }),
                            )
                            .child("Replay Onboarding"),
                    ),
                ),
            ),
        )
}

fn render_voice_tab(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(26.0))
        .child(render_voice_model_section(app, cx))
}

fn render_voice_model_section(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    use crate::services::voice::{
        ELOQUENT_MODEL_EXPECTED_BYTES, EloquentInstallStatus, format_bytes, format_eta,
    };

    let is_downloading = app.voice_download_active;
    let status = &app.voice_install_status;
    let is_installed = matches!(status, EloquentInstallStatus::Installed { .. });

    let (badge_text, badge_fg, badge_bg) = if is_downloading {
        ("Downloading", 0x6ea8fe, color_alpha(0x4b8df826))
    } else if is_installed {
        ("Installed", ACCENT_SUCCESS, color_alpha(0x28c76f26))
    } else {
        ("Not Installed", TEXT_TERTIARY, color_alpha(0xffffff12))
    };

    let header_row = div()
        .w_full()
        .px(px(16.0))
        .py(px(14.0))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child("Eloquent Offline GPU Voice (Gemma 4 E2B)"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child("LiteRT-LM 0.21.0 · DirectX 12 GPU-only · Live rolling dictation"),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .h(px(24.0))
                .px(px(10.0))
                .rounded(radius_pill())
                .bg(badge_bg)
                .flex()
                .items_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(badge_fg))
                .child(badge_text),
        );

    let body = if is_downloading {
        let (stage, downloaded, total, speed_bps, eta_secs, frac) =
            if let Some(p) = &app.voice_download_progress {
                (
                    p.stage.clone(),
                    p.downloaded_bytes,
                    p.total_bytes,
                    p.speed_bps,
                    p.eta_secs,
                    p.overall_fraction.clamp(0.0, 1.0),
                )
            } else {
                (
                    "Preparing download...".to_string(),
                    0,
                    ELOQUENT_MODEL_EXPECTED_BYTES,
                    0.0,
                    None,
                    0.0,
                )
            };
        let pct = (frac * 100.0).round().clamp(0.0, 100.0) as u32;
        let bytes_label = if total > 0 {
            format!("{} / {}", format_bytes(downloaded), format_bytes(total))
        } else if downloaded > 0 {
            format_bytes(downloaded)
        } else {
            "Starting...".to_string()
        };
        let speed_label = if speed_bps > 1024.0 {
            let spd = format!("{}/s", format_bytes(speed_bps as u64));
            if let Some(eta) = eta_secs {
                format!("{spd} · {} left", format_eta(eta))
            } else {
                spd
            }
        } else {
            "Connecting...".to_string()
        };

        div()
            .w_full()
            .px(px(16.0))
            .py(px(15.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(TEXT_PRIMARY))
                            .child(stage),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(0x6ea8fe))
                            .child(format!("{pct}%")),
                    ),
            )
            // Progress bar track + fill
            .child(
                div()
                    .w_full()
                    .h(px(8.0))
                    .rounded(radius_pill())
                    .bg(color(SEGMENT_TRACK_BG))
                    .border_1()
                    .border_color(color(INPUT_BORDER))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(frac.clamp(0.02, 1.0)))
                            .rounded(radius_pill())
                            .bg(color(0x4b8df8)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(TEXT_SECONDARY))
                            .child(bytes_label),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(TEXT_TERTIARY))
                            .child(speed_label),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(2.0))
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(
                        div()
                            .id("voice-cancel-download-btn")
                            .h(px(32.0))
                            .px(px(14.0))
                            .rounded(radius_pill())
                            .bg(color(SEGMENT_TRACK_BG))
                            .border_1()
                            .border_color(color(INPUT_BORDER))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(NAV_HOVER_BG)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.cancel_voice_model_download(cx);
                                }),
                            )
                            .text_size(px(12.5))
                            .text_color(color(TEXT_PRIMARY))
                            .child("Cancel Download"),
                    ),
            )
    } else {
        match status {
            EloquentInstallStatus::Installed { dir, total_bytes } => {
                let dir_str = dir.display().to_string();
                let size_str = format_bytes(*total_bytes);
                let prewarming = app.voice_prewarming;
                let engine_loaded = crate::services::voice::EloquentGpuEngine::global().is_loaded();
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(15.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(color(TEXT_SECONDARY))
                                    .child(format!("Disk usage: {size_str} · GPU status: {}", if prewarming {
                                        "Loading onto GPU..."
                                    } else if engine_loaded {
                                        "Warm & ready"
                                    } else {
                                        "Loads on first dictation"
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(format!("Location: {dir_str}")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .pt(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("voice-prewarm-btn")
                                    .h(px(32.0))
                                    .px(px(14.0))
                                    .rounded(radius_pill())
                                    .bg(color(SEGMENT_TRACK_BG))
                                    .border_1()
                                    .border_color(color(INPUT_BORDER))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.prewarm_voice_gpu_from_settings(cx);
                                        }),
                                    )
                                    .text_size(px(12.5))
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(if prewarming { "Loading GPU..." } else { "Prewarm GPU" }),
                            )
                            .child(
                                div()
                                    .id("voice-remove-btn")
                                    .h(px(32.0))
                                    .px(px(14.0))
                                    .rounded(radius_pill())
                                    .bg(color_alpha(0xff3d2f1a))
                                    .border_1()
                                    .border_color(color_alpha(0xff3d2f44))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color_alpha(0xff3d2f2e)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.remove_voice_model(cx);
                                        }),
                                    )
                                    .text_size(px(12.5))
                                    .text_color(color(ACCENT_ERROR))
                                    .child("Remove Model"),
                            ),
                    )
            }
            EloquentInstallStatus::NotInstalled {
                install_dir,
                partial_bytes,
            } => {
                let btn_label = if *partial_bytes > 0 {
                    format!("Resume Download ({} saved)", format_bytes(*partial_bytes))
                } else {
                    format!(
                        "Download Model ({})",
                        format_bytes(ELOQUENT_MODEL_EXPECTED_BYTES)
                    )
                };
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(15.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(color(TEXT_SECONDARY))
                                    .child("Download the LiteRT-LM runtime DLLs and Gemma 4 E2B multimodal model to dictate directly into the AI chatbox offline on your GPU."),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(color(TEXT_TERTIARY))
                                    .child(format!(
                                        "Target folder: {} · ~{} total download (resumable)",
                                        install_dir.display(),
                                        format_bytes(ELOQUENT_MODEL_EXPECTED_BYTES)
                                    )),
                            ),
                    )
                    .when_some(app.voice_download_error.as_ref(), |d, err| {
                        d.child(
                            div()
                                .w_full()
                                .px(px(12.0))
                                .py(px(9.0))
                                .rounded(px(8.0))
                                .bg(color_alpha(0xff3d2f18))
                                .border_1()
                                .border_color(color_alpha(0xff3d2f44))
                                .text_size(px(12.0))
                                .text_color(color(ACCENT_ERROR))
                                .child(err.clone()),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .pt(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_start()
                            .child(
                                div()
                                    .id("voice-download-btn")
                                    .h(px(34.0))
                                    .px(px(16.0))
                                    .rounded(radius_pill())
                                    .bg(color(N50))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(7.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(N150)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.start_voice_model_download(cx);
                                        }),
                                    )
                                    .child(icon("download", 13.0, color(0x0b0c0e)))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(color(0x0b0c0e))
                                            .child(btn_label),
                                    ),
                            ),
                    )
            }
        }
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading(
            "Offline GPU Voice Model",
            Some("Runs 100% locally on your DirectX 12 GPU with live rolling transcription."),
        ))
        .child(grouped_card().child(header_row).child(body))
}

fn render_models_tab(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(26.0))
        .child(render_models_provider_section(app, cx))
        .child(render_models_connection_section(
            app, true, true, true, true, cx,
        ))
        .child(render_models_generation_section(
            app, true, true, true, true, cx,
        ))
}

fn render_models_provider_section(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    let provider = app.settings.ai_provider;
    let providers = AiProvider::all();

    let provider_logo_tile = |p: AiProvider, idx: usize| {
        let active = provider == p;
        let (active_bg, logo_scale) = crate::ui::squircle::provider_active_tile_style(p);
        let tile_sz = 68.0_f32;
        let logo_sz = tile_sz * logo_scale;

        div()
            .id(("set-ai-provider", idx))
            .relative()
            .size(px(tile_sz))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .active(|s| s.opacity(0.84))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select_settings_ai_provider(p, cx);
                }),
            )
            .child(
                div().absolute().inset_0().child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            crate::ui::squircle::paint_squircle_tile(
                                window,
                                bounds,
                                22.0,
                                color(if active { active_bg } else { 0x1b1d22 }),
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
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|d| {
                        if active {
                            d.child(img(provider_color_image(p)).size(px(logo_sz)))
                        } else {
                            d.child(icon(p.logo_icon(), 36.0, color(0x9ca3af)))
                        }
                    }),
            )
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Provider", None))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .children(
                    providers
                        .into_iter()
                        .enumerate()
                        .map(|(idx, p)| provider_logo_tile(p, idx)),
                ),
        )
}

fn render_models_connection_section(
    app: &PrismApp,
    show_base_url: bool,
    show_api_key: bool,
    show_models: bool,
    show_verify: bool,
    cx: &mut Context<PrismApp>,
) -> Div {
    let provider = app.settings.ai_provider;
    let current_model = app
        .settings_custom_model_input
        .read(cx)
        .text()
        .trim()
        .to_string();
    let current_key = app.settings_api_key_input.read(cx).text().trim().to_string();
    let current_url_raw = app.settings_base_url_input.read(cx).text().trim().to_string();
    let effective_url = if current_url_raw.is_empty() {
        provider.default_base_url().to_string()
    } else {
        current_url_raw
    };
    let url_parsed = parse_http_url(&effective_url);
    let is_local_host = url_parsed
        .as_ref()
        .map(|p| {
            matches!(
                p.host.to_ascii_lowercase().as_str(),
                "localhost" | "127.0.0.1" | "::1"
            )
        })
        .unwrap_or(false);
    let key_satisfied = !provider.requires_api_key() || !current_key.is_empty() || is_local_host;

    let key_focus = app.settings_api_key_input.focus_handle(cx);
    let model_focus = app.settings_custom_model_input.focus_handle(cx);
    let base_url_focus = app.settings_base_url_input.focus_handle(cx);

    let discovered = app
        .settings_discovered_models
        .get(&provider)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    let exact_match = discovered.iter().any(|m| m.id == current_model);
    let filtered_models: Vec<_> = if current_model.is_empty() || exact_match {
        discovered.iter().take(60).collect()
    } else {
        let q = current_model.to_ascii_lowercase();
        discovered
            .iter()
            .filter(|m| {
                m.id.to_ascii_lowercase().contains(&q)
                    || m.display_name
                        .as_deref()
                        .map(|d| d.to_ascii_lowercase().contains(&q))
                        .unwrap_or(false)
            })
            .take(60)
            .collect()
    };

    let mut rows: Vec<Div> = Vec::new();

    if show_base_url {
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("API Endpoint (Base URL)"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child("Override to route through proxies, OpenRouter, Groq, or local servers."),
                                ),
                        )
                        .child(
                            div()
                                .id("set-reset-base-url")
                                .flex_shrink_0()
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(radius_pill())
                                .bg(color(SEGMENT_TRACK_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        let def = this
                                            .settings
                                            .ai_provider
                                            .default_base_url()
                                            .to_string();
                                        this.settings.ai_base_url.clear();
                                        this.settings_base_url_input
                                            .update(cx, |ti, cx| ti.set_text(def, cx));
                                        this.fetch_models_for_settings(cx);
                                        cx.notify();
                                    }),
                                )
                                .text_size(px(11.5))
                                .text_color(color(TEXT_SECONDARY))
                                .child("Reset"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(9.0))
                        .bg(color(INPUT_BG))
                        .border_1()
                        .border_color(color(INPUT_BORDER))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.focus(&base_url_focus);
                        })
                        .child(app.settings_base_url_input.clone()),
                ),
        );
    }

    if show_api_key {
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child("API Key"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Press Enter or click Fetch models after pasting to query live models."),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(36.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(color(INPUT_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&key_focus);
                                })
                                .child(app.settings_api_key_input.clone()),
                        )
                        .child(
                            div()
                                .id("settings-toggle-key-vis")
                                .flex_shrink_0()
                                .size(px(36.0))
                                .rounded(px(9.0))
                                .bg(color(SEGMENT_TRACK_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.settings_show_api_key = !this.settings_show_api_key;
                                        let masked = !this.settings_show_api_key;
                                        this.settings_api_key_input
                                            .update(cx, |ti, cx| ti.set_masked(masked, cx));
                                        cx.notify();
                                    }),
                                )
                                .child(icon(
                                    if app.settings_show_api_key {
                                        "eye_off"
                                    } else {
                                        "eye"
                                    },
                                    15.0,
                                    color(TEXT_SECONDARY),
                                )),
                        )
                        .child(
                            div()
                                .id("settings-clear-key")
                                .flex_shrink_0()
                                .h(px(36.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(color(SEGMENT_TRACK_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.clear_saved_api_key(cx);
                                    }),
                                )
                                .text_size(px(12.0))
                                .text_color(color(TEXT_SECONDARY))
                                .child("Clear"),
                        ),
                ),
        );
    }

    if show_models {
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Available Models"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child("Dynamically queried from the endpoint — or enter any custom model ID."),
                                ),
                        )
                        .child(
                            div()
                                .id("set-fetch-models-btn")
                                .flex_shrink_0()
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(radius_pill())
                                .bg(color(SEGMENT_TRACK_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.fetch_models_for_settings(cx);
                                    }),
                                )
                                .child(icon("refresh", 12.0, color(TEXT_SECONDARY)))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(if app.settings_models_loading {
                                            "Fetching..."
                                        } else {
                                            "Fetch models"
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(9.0))
                        .bg(color(INPUT_BG))
                        .border_1()
                        .border_color(color(INPUT_BORDER))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.focus(&model_focus);
                        })
                        .child(app.settings_custom_model_input.clone()),
                )
                .child(if app.settings_models_loading {
                    div()
                        .w_full()
                        .min_w_0()
                        .py(px(4.0))
                        .text_size(px(12.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child("Querying live models from endpoint...")
                        .into_any_element()
                } else if let Some(err) = app.settings_models_error.as_ref() {
                    div()
                        .w_full()
                        .min_w_0()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(color(BODY_BG))
                        .border_1()
                        .border_color(color(ACCENT_ERROR))
                        .text_size(px(12.0))
                        .text_color(color(ACCENT_ERROR))
                        .child(err.clone())
                        .into_any_element()
                } else if discovered.is_empty() {
                    div()
                        .w_full()
                        .min_w_0()
                        .py(px(2.0))
                        .text_size(px(12.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child(if key_satisfied {
                            "Click Fetch models to query the latest available models from this endpoint."
                        } else {
                            "Provide the required credentials above to load available models."
                        })
                        .into_any_element()
                } else {
                    let count_label = if filtered_models.len() == discovered.len() {
                        format!("{} live models found", discovered.len())
                    } else {
                        format!(
                            "Showing {} of {} live models",
                            filtered_models.len(),
                            discovered.len()
                        )
                    };
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(color(TEXT_TERTIARY))
                                .child(count_label),
                        )
                        .child(
                            smooth_scroll_y(
                                "settings-live-models-scroll",
                                app.smooth_scrolls.get("settings-live-models-scroll"),
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(filtered_models.into_iter().enumerate().map(
                                        |(idx, item)| {
                                            let active = current_model == item.id;
                                            let mid = item.id.clone();
                                            let label = item
                                                .display_name
                                                .as_ref()
                                                .filter(|d| *d != &item.id)
                                                .map(|d| format!("{d} ({})", item.id))
                                                .unwrap_or_else(|| item.id.clone());
                                            chip_button(("set-live-model", idx), label, active)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.settings.ai_model = mid.clone();
                                                        this.settings_custom_model_input.update(
                                                            cx,
                                                            |ti, cx| {
                                                                ti.set_text(mid.clone(), cx);
                                                            },
                                                        );
                                                        cx.notify();
                                                    }),
                                                )
                                        },
                                    )),
                            )
                            .w_full()
                            .min_w_0()
                            .max_h(px(144.0)),
                        )
                        .into_any_element()
                }),
        );
    }

    if show_verify {
        rows.push(
            grouped_row(false)
                .child(
                    row_header_between(
                        "Verify Connection",
                        "Send a minimal test request using the endpoint, key, and model above.",
                    )
                    .child(
                        div()
                            .id("settings-test-ai-btn")
                            .flex_shrink_0()
                            .h(px(32.0))
                            .px(px(14.0))
                            .rounded(radius_pill())
                            .bg(color(SEGMENT_TRACK_BG))
                            .border_1()
                            .border_color(color(INPUT_BORDER))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(NAV_HOVER_BG)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.test_ai_settings_connection(cx);
                                }),
                            )
                            .child(icon("sparkles", 13.0, color(TEXT_PRIMARY)))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(if app.settings_testing_ai {
                                        "Testing..."
                                    } else {
                                        "Test connection"
                                    }),
                            ),
                    ),
                )
                .when_some(app.settings_test_result.as_ref(), |d, (ok, msg)| {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(color(BODY_BG))
                            .border_1()
                            .border_color(color(if *ok { ACCENT_SUCCESS } else { ACCENT_ERROR }))
                            .text_size(px(12.0))
                            .text_color(color(if *ok { ACCENT_SUCCESS } else { ACCENT_ERROR }))
                            .child(msg.clone()),
                    )
                }),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Connection", None))
        .child(grouped_card_from_rows(rows))
}

fn render_models_generation_section(
    app: &PrismApp,
    show_temp: bool,
    show_tokens: bool,
    show_context: bool,
    show_prompt: bool,
    cx: &mut Context<PrismApp>,
) -> Div {
    let sys_focus = app.settings_system_prompt_input.focus_handle(cx);
    let temps: &[(&str, f32)] = &[("0.2", 0.2), ("0.4", 0.4), ("0.7", 0.7), ("1.0", 1.0)];
    let token_opts: &[(&str, Option<u32>)] = &[
        ("Auto", None),
        ("2048", Some(2048)),
        ("4096", Some(4096)),
        ("8192", Some(8192)),
    ];

    let mut rows: Vec<Div> = Vec::new();

    if show_temp {
        let active_temp_idx = temps
            .iter()
            .position(|(_, val)| (app.settings.ai_temperature - *val).abs() < 0.05)
            .unwrap_or(0);
        let temp_cells = temps
            .iter()
            .enumerate()
            .map(|(idx, (label, val))| {
                let active = idx == active_temp_idx;
                let v = *val;
                div()
                    .id(("set-ai-temp", idx))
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
                    .text_color(color(if active { N50 } else { TEXT_TERTIARY }))
                    .when(!active, |d| d.hover(|s| s.text_color(color(TEXT_PRIMARY))))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.ai_temperature = v;
                            this.persist_settings_live(cx);
                            cx.notify();
                        }),
                    )
                    .child(*label)
                    .into_any_element()
            })
            .collect();
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "Temperature",
                    "Lower values favor exact LaTeX syntax; higher values add creativity.",
                )
                .child(render_squircle_segmented_track(
                    "set-ai-temp-track",
                    active_temp_idx,
                    52.0,
                    34.0,
                    3.0,
                    SETTINGS_SEG_TRACK_BG,
                    SquircleButtonStyle::segment_active(),
                    temp_cells,
                )),
            ),
        );
    }

    if show_tokens {
        let active_tok_idx = token_opts
            .iter()
            .position(|(_, val)| app.settings.ai_max_tokens == *val)
            .unwrap_or(0);
        let tok_cells = token_opts
            .iter()
            .enumerate()
            .map(|(idx, (label, val))| {
                let active = idx == active_tok_idx;
                let tok = *val;
                div()
                    .id(("set-ai-tok", idx))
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
                    .text_color(color(if active { N50 } else { TEXT_TERTIARY }))
                    .when(!active, |d| d.hover(|s| s.text_color(color(TEXT_PRIMARY))))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.ai_max_tokens = tok;
                            this.persist_settings_live(cx);
                            cx.notify();
                        }),
                    )
                    .child(*label)
                    .into_any_element()
            })
            .collect();
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "Max output tokens",
                    "Optional response length cap sent to the model.",
                )
                .child(render_squircle_segmented_track(
                    "set-ai-tok-track",
                    active_tok_idx,
                    56.0,
                    34.0,
                    3.0,
                    SETTINGS_SEG_TRACK_BG,
                    SquircleButtonStyle::segment_active(),
                    tok_cells,
                )),
            ),
        );
    }

    if show_context {
        rows.push(
            grouped_row(false).child(
                row_header_between(
                    "LaTeX document context",
                    "Attach the active .tex file and compiler diagnostics to prompts.",
                )
                .child(
                    toggle_switch(
                        "set-doc-context-toggle",
                        app.settings.ai_include_document_context,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.ai_include_document_context =
                                !this.settings.ai_include_document_context;
                            this.persist_settings_live(cx);
                            cx.notify();
                        }),
                    ),
                ),
            ),
        );
    }

    if show_prompt {
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child("Custom System Prompt"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Optional extra instructions appended to every conversation."),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(9.0))
                        .bg(color(INPUT_BG))
                        .border_1()
                        .border_color(color(INPUT_BORDER))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.focus(&sys_focus);
                        })
                        .child(app.settings_system_prompt_input.clone()),
                ),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading("Generation & Context", None))
        .child(grouped_card_from_rows(rows))
}

fn render_export_tab(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(26.0))
        .child(render_export_locations_section(app, true, true, cx))
}

fn render_export_locations_section(
    app: &PrismApp,
    show_export_dir: bool,
    show_pdf_dir: bool,
    cx: &mut Context<PrismApp>,
) -> Div {
    let export_focus = app.settings_export_dir_input.focus_handle(cx);
    let pdf_focus = app.settings_pdf_dir_input.focus_handle(cx);

    let mut rows: Vec<Div> = Vec::new();

    if show_export_dir {
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child("Default project export folder"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Pre-filled when exporting project .tex and asset files."),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(36.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(color(INPUT_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&export_focus);
                                })
                                .child(app.settings_export_dir_input.clone()),
                        )
                        .child(
                            div()
                                .id("settings-browse-export-dir")
                                .flex_shrink_0()
                                .size(px(36.0))
                                .rounded(px(9.0))
                                .bg(color(SEGMENT_TRACK_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.browse_settings_folder(
                                            SettingsFolderField::ExportDir,
                                            cx,
                                        );
                                    }),
                                )
                                .child(icon("folder", 15.0, color(TEXT_SECONDARY))),
                        ),
                ),
        );
    }

    if show_pdf_dir {
        rows.push(
            grouped_row(false)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(TEXT_PRIMARY))
                                .child("PDF download folder"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(color(TEXT_TERTIARY))
                                .child("Destination used by the preview Download PDF button."),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(36.0))
                                .px(px(12.0))
                                .rounded(px(9.0))
                                .bg(color(INPUT_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&pdf_focus);
                                })
                                .child(app.settings_pdf_dir_input.clone()),
                        )
                        .child(
                            div()
                                .id("settings-browse-pdf-dir")
                                .flex_shrink_0()
                                .size(px(36.0))
                                .rounded(px(9.0))
                                .bg(color(SEGMENT_TRACK_BG))
                                .border_1()
                                .border_color(color(INPUT_BORDER))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(color(NAV_HOVER_BG)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.browse_settings_folder(
                                            SettingsFolderField::PdfDir,
                                            cx,
                                        );
                                    }),
                                )
                                .child(icon("folder", 15.0, color(TEXT_SECONDARY))),
                        ),
                ),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading(
            "Output Locations",
            Some("Leave any path empty to default to your system Downloads folder."),
        ))
        .child(grouped_card_from_rows(rows))
}

fn render_changelog_tab(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    let current_ver = updater::current_app_version();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .pb(px(14.0))
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(TEXT_TERTIARY))
                        .child(format!("Folio v{current_ver}")),
                )
                .child(
                    div()
                        .id("settings-watch-launch-video-btn")
                        .flex_shrink_0()
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(radius_pill())
                        .bg(color(SEGMENT_TRACK_BG))
                        .border_1()
                        .border_color(color(INPUT_BORDER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(NAV_HOVER_BG)))
                        .active(|s| s.opacity(0.84))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_changelog_popup(cx);
                            }),
                        )
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child("Watch Launch Video"),
                ),
        )
        .child(crate::components::changelog_modal::render_changelog_content(
            &app.changelog_popup.sections,
        ))
}

fn render_project_tab(app: &PrismApp, cx: &mut Context<PrismApp>) -> Div {
    let engines = [TexEngine::PdfLaTeX, TexEngine::XeLaTeX, TexEngine::LuaLaTeX];

    match &app.screen {
        AppScreen::Workspace(ws) => {
            let project_dir = app
                .storage
                .project_dir(&ws.project.summary.id)
                .display()
                .to_string();
            let tex_files: Vec<String> = ws
                .project
                .files
                .iter()
                .filter(|f| !is_image_file(f))
                .cloned()
                .collect();

            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(section_heading("Project Settings", None))
                .child(
                    grouped_card()
                        .child(
                            grouped_row(true)
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child(ws.project.summary.name.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(px(12.0))
                                        .text_color(color(TEXT_TERTIARY))
                                        .child(project_dir),
                                ),
                        )
                        .child(if app.settings.auto_select_tex_engine {
                            let reason = if ws.active_file_engine_reason.is_empty() {
                                "Automatically detected for active file".to_string()
                            } else {
                                ws.active_file_engine_reason.clone()
                            };
                            let mut desc = format!("{} · {reason}", ws.active_file_engine.label());
                            if !ws.downloading_packages.is_empty() {
                                let list: Vec<&str> = ws
                                    .downloading_packages
                                    .iter()
                                    .map(String::as_str)
                                    .collect();
                                desc.push_str(&format!(" · Downloading: {}", list.join(", ")));
                            } else if !ws.compile_result.downloaded_packages.is_empty() {
                                desc.push_str(&format!(
                                    " · On-demand pkgs: {}",
                                    ws.compile_result.downloaded_packages.join(", ")
                                ));
                            }
                            grouped_row(true).child(
                                row_header_between("TeX engine (Automatic)", desc).child(
                                    div()
                                        .flex_shrink_0()
                                        .h(px(26.0))
                                        .px(px(10.0))
                                        .rounded(radius_pill())
                                        .bg(color_alpha(0x4b8df826))
                                        .flex()
                                        .items_center()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(0x6ea8fe))
                                        .child(ws.active_file_engine.label()),
                                ),
                            )
                        } else {
                            grouped_row(true).child(
                                row_header_between(
                                    "TeX engine",
                                    "Compiler used for this project.",
                                )
                                .child({
                                    let active_proj_eng_idx = engines
                                        .iter()
                                        .position(|e| *e == ws.project.summary.tex_engine)
                                        .unwrap_or(0);
                                    let proj_eng_cells = engines
                                        .into_iter()
                                        .enumerate()
                                        .map(|(idx, eng)| {
                                            let active = idx == active_proj_eng_idx;
                                            div()
                                                .id(("set-proj-eng", idx))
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
                                                .text_color(color(if active {
                                                    N50
                                                } else {
                                                    TEXT_TERTIARY
                                                }))
                                                .when(!active, |d| {
                                                    d.hover(|s| s.text_color(color(TEXT_PRIMARY)))
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_engine(eng, cx);
                                                    }),
                                                )
                                                .child(eng.label())
                                                .into_any_element()
                                        })
                                        .collect();
                                    render_squircle_segmented_track(
                                        "set-proj-eng-track",
                                        active_proj_eng_idx,
                                        78.0,
                                        34.0,
                                        3.0,
                                        SETTINGS_SEG_TRACK_BG,
                                        SquircleButtonStyle::segment_active(),
                                        proj_eng_cells,
                                    )
                                }),
                            )
                        })
                        .child(
                            grouped_row(true)
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Main LaTeX file"),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .children(tex_files.into_iter().enumerate().map(
                                            |(idx, fname)| {
                                                let active =
                                                    ws.project.summary.active_main_file == fname;
                                                let fname_c = fname.clone();
                                                chip_button(
                                                    ("set-proj-main", idx),
                                                    fname,
                                                    active,
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_project_main_file(
                                                            fname_c.clone(),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                            },
                                        )),
                                ),
                        )
                        .child(
                            grouped_row(false).child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(10.0))
                                    .child(
                                        chip_button(
                                            "settings-quick-export",
                                            "Export Project Files",
                                            false,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, w, cx| {
                                                cx.stop_propagation();
                                                this.save_settings_from_modal(cx);
                                                this.open_export_modal(w, cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        chip_button(
                                            "settings-quick-pdf",
                                            "Download PDF",
                                            false,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.save_settings_from_modal(cx);
                                                this.download_current_pdf(cx);
                                            }),
                                        ),
                                    ),
                            ),
                        ),
                )
        }
        AppScreen::Onboarding(_) | AppScreen::Dashboard => div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                grouped_card().child(
                    grouped_row(false).child(
                        div()
                            .text_size(px(13.0))
                            .text_color(color(TEXT_TERTIARY))
                            .child("Select any project in the left sidebar or open a project to edit its TeX engine, main file, and exports."),
                    ),
                ),
            ),
    }
}
