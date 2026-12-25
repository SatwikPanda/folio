use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use gpui::{
    AnyElement, App, Context, Entity, Focusable, FontWeight, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, RenderImage, ScrollWheelEvent, Subscription,
    Task, Window, actions, div, prelude::*, px,
};
use uuid::Uuid;

use crate::services::ai::{
    AiAttachmentContent, AiCancelToken, AiChatRequest, AiDebugTrace, AiDocumentContext,
    AiModelBenchmarkRow, AiRequestAttachment, AiRequestPhase, DiscoveredModel, base64_encode,
    fetch_available_models, next_ai_trace_id, parse_http_url, probe_model_stream_benchmark,
    send_ai_chat_streaming_traced, send_ai_latex_edit_streaming_traced, test_ai_connection,
    validate_model_name,
};
use crate::components::ai_dock::{AiComposerState, AiDockPopover, AiModelOption};
use crate::ui::anim;
use crate::render::blur::{PagePlacement, PreviewBlurCache, ProgressiveBlurConfig};
use crate::render::pdf_raster::{
    PreviewRenderCache, PreviewZoomKey, compute_cull_window, quantize_paper_width,
    render_document_snapshot_windowed,
};
use crate::ui::smooth_scroll::SmoothScrollRegistry;

use crate::components::changelog_modal::{ChangelogPopupState, render_changelog_popup};
use crate::components::code_editor::{CodeEditorEvent, LatexCodeEditor};
use crate::components::pdf_preview::{
    count_pdf_search_matches_in_blocks, count_pdf_search_matches_in_pages, page_for_scroll_y,
    page_scroll_y_offset, paginate_blocks, preview_content_height, visible_page_range,
};
use crate::components::settings_panel::{SettingsTab, render_settings_modal};
use crate::components::text_input::{TextInput, TextInputEvent};
use crate::components::titlebar::render_floating_window_controls;
use crate::latex::compiler::{CompileResult, CompileStatus, compile_project_with_reason};
use crate::latex::packages::{detect_tex_engine_for_source, download_package_on_demand};
use crate::latex::diff::{
    DiffHunk, accept_hunk_in_hunks, compute_diff_hunks, format_change_log_message,
    parse_ai_latex_edit_response, reject_all_remaining_hunks, reject_hunk_in_text,
};
use crate::latex::parser::{DocBlock, compute_stats, lint_latex, parse_outline};
use crate::latex::source_sync::{build_safe_latex_replacement, find_editable_latex_range};
use crate::models::{
    AiContextAttachment, AiProvider, AiReasoningLevel, AppSettings, AttachmentKind, ChatMessage,
    ChatRole, ChatThread, CommentFilter, CommentItem, DiagnosticItem, DiagnosticSeverity,
    DocumentStats, OpenTab, OutlineEntry, PageSize, PreviewLayout, ProjectData, ProjectSummary,
    SidebarTab, SortField, TexEngine, ToolsTab, ViewMode, ZoomLevel, is_image_file,
};
use crate::services::storage::LocalStorage;
use crate::services::updater::{self, UpdateState};
use crate::ui::theme::{
    BG_ACTIVE, BG_APP, BG_PANEL, BORDER_DIVIDER, BORDER_INPUT, N50, N150, N900, TEXT_PRIMARY,
    TEXT_SECONDARY, color, color_alpha, menu_shadow, radius_pill, ui_font_family,
};
use crate::views::dashboard::{render_dashboard, render_dashboard_overlays};
use crate::views::onboarding::{
    OnboardingStartAction, OnboardingState, OnboardingStep, render_onboarding,
};
use crate::views::workspace::{render_workspace, render_workspace_overlays, zoom_step};

actions!(
    prism_app,
    [
        AppCloseOverlay,
        AppSave,
        AppFocusAiDock,
        AppOpenSettings,
        AppZoomFit,
        AppZoomIn,
        AppZoomOut,
        AppToggleFullscreenPreview,
        AppAiNextHunk,
        AppAiPrevHunk,
        AppAiAcceptAllDiff,
        AppAiRejectAllDiff,
    ]
);

pub fn bind_app_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", AppCloseOverlay, None),
        KeyBinding::new("ctrl-s", AppSave, None),
        KeyBinding::new("cmd-s", AppSave, None),
        KeyBinding::new("ctrl-k", AppFocusAiDock, None),
        KeyBinding::new("cmd-k", AppFocusAiDock, None),
        KeyBinding::new("ctrl-,", AppOpenSettings, None),
        KeyBinding::new("cmd-,", AppOpenSettings, None),
        KeyBinding::new("ctrl-0", AppZoomFit, None),
        KeyBinding::new("ctrl-=", AppZoomIn, None),
        KeyBinding::new("ctrl--", AppZoomOut, None),
        KeyBinding::new("f11", AppToggleFullscreenPreview, None),
        KeyBinding::new("f7", AppAiNextHunk, None),
        KeyBinding::new("alt-down", AppAiNextHunk, None),
        KeyBinding::new("shift-f7", AppAiPrevHunk, None),
        KeyBinding::new("alt-up", AppAiPrevHunk, None),
        KeyBinding::new("ctrl-shift-enter", AppAiAcceptAllDiff, None),
        KeyBinding::new("cmd-shift-enter", AppAiAcceptAllDiff, None),
        KeyBinding::new("ctrl-shift-backspace", AppAiRejectAllDiff, None),
        KeyBinding::new("cmd-shift-backspace", AppAiRejectAllDiff, None),
    ]);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarDragItem {
    File(String),
    Folder(String),
}

pub struct SidebarDragGhost {
    pub label: String,
    pub is_folder: bool,
}

impl Render for SidebarDragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(color(BG_PANEL))
            .border_1()
            .border_color(color(BORDER_INPUT))
            .shadow(menu_shadow())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(crate::ui::assets::icon(
                if self.is_folder { "folder" } else { "file_tex" },
                13.0,
                color(TEXT_PRIMARY),
            ))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(TEXT_PRIMARY))
                    .child(self.label.clone()),
            )
    }
}

pub fn remap_path_prefix(
    path: &str,
    old_prefix: &str,
    new_prefix: &str,
    is_folder: bool,
) -> Option<String> {
    if !is_folder {
        if path == old_prefix {
            return Some(new_prefix.to_string());
        }
        return None;
    }
    if path == old_prefix {
        return Some(new_prefix.to_string());
    }
    let with_slash = format!("{old_prefix}/");
    path.strip_prefix(&with_slash)
        .map(|rest| format!("{new_prefix}/{rest}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveMenu {
    DashboardNew,
    DashboardImport,
    ProjectRow(String),
    #[allow(dead_code)]
    ProjectMenu,
    PageStyleOptions,
    PreviewMoreOptions,
    SidebarFileMenu(String),
    SidebarFolderMenu(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    RenameProject(String),
    RenameSidebarItem { rel_path: String, is_folder: bool },
    ExportProject(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFolderField {
    ExportDir,
    PdfDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitterKind {
    Left,
    Right,
}

pub const MIN_SIDEBAR_WIDTH: f32 = 200.0;
pub const MAX_SIDEBAR_WIDTH: f32 = 420.0;
pub const MIN_EDITOR_WIDTH: f32 = 320.0;
pub const MIN_RIGHT_PANE_WIDTH: f32 = 520.0;
pub const MAX_RIGHT_PANE_WIDTH: f32 = 760.0;
pub const DEFAULT_RIGHT_PANE_WIDTH: f32 = 520.0;
pub const FAST_SCROLL_VELOCITY_PX_S: f32 = 2200.0;
pub const FAST_SCROLL_RESUME_VELOCITY_PX_S: f32 = 1100.0;
pub const FAST_SCROLL_DISTANCE_PAGES: f32 = 2.5;

/// Returns `true` when scrolling is fast enough or jumping far enough that intermediate PDF
/// page rasterization should be deferred until scrolling slows down or settles.
pub fn is_fast_scrolling(velocity_px_s: f32, target_delta_px: f32, avg_page_h: f32) -> bool {
    let page_h = avg_page_h.max(200.0);
    velocity_px_s >= FAST_SCROLL_VELOCITY_PX_S
        || target_delta_px >= page_h * FAST_SCROLL_DISTANCE_PAGES
}

fn resolve_effective_engine_for_file(
    settings: &AppSettings,
    meta: &mut crate::models::ProjectMeta,
    summary: &mut ProjectSummary,
    file_name: &str,
    source: &str,
) -> (TexEngine, String) {
    if settings.auto_select_tex_engine {
        let detected = detect_tex_engine_for_source(source);
        meta.file_tex_engines
            .insert(file_name.to_string(), detected.engine);
        if file_name == summary.active_main_file {
            summary.tex_engine = detected.engine;
        }
        (detected.engine, detected.reason)
    } else {
        let eng = meta
            .file_tex_engines
            .get(file_name)
            .copied()
            .unwrap_or(summary.tex_engine);
        (eng, "Manual selection".to_string())
    }
}

pub fn clamp_right_pane_width(
    desired: f32,
    window_width: f32,
    sidebar_open: bool,
    sidebar_width: f32,
) -> f32 {
    let left_occupied = if sidebar_open {
        sidebar_width + 8.0
    } else {
        0.0
    };
    let max_for_window = (window_width - 16.0 - 8.0 - left_occupied - MIN_EDITOR_WIDTH)
        .clamp(MIN_RIGHT_PANE_WIDTH, MAX_RIGHT_PANE_WIDTH);
    desired.clamp(MIN_RIGHT_PANE_WIDTH, max_for_window)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationCacheKey {
    pub compile_revision: u64,
    pub page_size: PageSize,
    pub rotation_deg: i32,
    pub preview_layout: PreviewLayout,
}

pub enum AppScreen {
    Onboarding(Box<OnboardingState>),
    Dashboard,
    Workspace(Box<WorkspaceState>),
}

#[derive(Debug, Clone)]
pub struct PdfSelectionDrag {
    pub page_idx: usize,
    pub anchor: (usize, usize),
    pub focus: (usize, usize),
}

#[derive(Debug, Clone)]
pub struct PreviewInlineEdit {
    pub page_idx: usize,
    pub anchor_rect_logical: [f32; 4],
    pub selection_rects_logical: Vec<[f32; 4]>,
    pub latex_file: String,
    pub latex_range: Range<usize>,
    pub original_latex: String,
    pub has_pushed_undo: bool,
}

#[derive(Debug, Clone)]
pub struct PendingAiDiff {
    pub file_name: String,
    pub prompt: String,
    pub summary: String,
    #[allow(dead_code)]
    pub raw_response: String,
    #[allow(dead_code)]
    pub original_text: String,
    pub hunks: Vec<DiffHunk>,
    #[allow(dead_code)]
    pub total_hunks: usize,
    pub accepted_added: usize,
    pub accepted_removed: usize,
    pub rejected_hunks: usize,
    pub source_chat_id: Option<String>,
}

impl PendingAiDiff {
    pub fn pending_added_lines(&self) -> usize {
        self.hunks.iter().map(|h| h.added_lines.len()).sum()
    }

    pub fn pending_removed_lines(&self) -> usize {
        self.hunks.iter().map(|h| h.removed_lines.len()).sum()
    }
}

pub struct WorkspaceState {
    pub project: ProjectData,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub right_pane_width: f32,
    pub sidebar_tab: SidebarTab,
    pub outline_open: bool,
    pub open_tabs: Vec<OpenTab>,
    pub active_tab: usize,
    pub file_buffers: BTreeMap<String, String>,
    pub editor: Entity<LatexCodeEditor>,
    pub file_search_open: bool,
    pub file_search_input: Entity<TextInput>,
    pub new_file_open: bool,
    pub new_file_input: Entity<TextInput>,
    pub new_folder_open: bool,
    pub new_folder_input: Entity<TextInput>,
    pub create_target_folder: Option<String>,
    pub expanded_folders: BTreeSet<String>,
    pub outline: Vec<OutlineEntry>,
    pub stats: DocumentStats,
    pub compile_result: CompileResult,
    pub compile_revision: u64,
    pub edit_revision: u64,
    pub dirty_file: Option<String>,
    pub tools_open: bool,
    pub tools_tab: ToolsTab,
    pub zoom: ZoomLevel,
    pub page_size: PageSize,
    pub preview_layout: PreviewLayout,
    pub cached_pages: Vec<Vec<DocBlock>>,
    pub cached_pages_key: PaginationCacheKey,
    pub pdf_search_open: bool,
    pub pdf_search_input: Entity<TextInput>,
    pub pdf_search_match_idx: usize,
    pub cached_search_key: (u64, PageSize, i32, PreviewLayout, String),
    pub cached_search_matches: usize,
    pub rotation_deg: i32,
    pub current_page: usize,
    pub highlighted_heading: Option<String>,
    pub preview_fullscreen: bool,
    pub ai_pending_chat_id: Option<String>,
    pub ai_dock_busy: bool,
    pub ai_dock_status: Option<String>,
    pub ai_streaming_chat_preview: String,
    pub ai_request_started_at: Option<Instant>,
    pub ai_cancel_token: Option<AiCancelToken>,
    pub ai_reasoning_level: AiReasoningLevel,
    pub ai_reasoning_prev_frac: f32,
    pub ai_reasoning_drag_frac: Option<f32>,
    pub ai_reasoning_anim_seq: u64,
    pub ai_reasoning_slider_bounds: Rc<Cell<[f32; 2]>>,
    pub dragging_reasoning_slider: bool,
    pub ai_attached_files: Vec<AiContextAttachment>,
    pub ai_dock_bounds: Rc<Cell<gpui::Bounds<gpui::Pixels>>>,
    pub ai_dock_drag_hover: bool,
    pub ai_dock_drag_count: usize,
    pub ai_dock_drag_blur: Option<Arc<RenderImage>>,
    pub _ai_dock_drag_blur_task: Option<Task<()>>,
    pub _ai_attach_picker_task: Option<Task<()>>,
    pub ai_attach_file: bool,
    pub ai_attach_diagnostics: bool,
    pub ai_dock_popover: Option<AiDockPopover>,
    pub ai_last_selection_lines: Option<(usize, usize)>,
    pub ai_copied_key: Option<String>,
    pub _ai_copied_clear_task: Option<Task<()>>,
    pub ai_debug_traces: Vec<Arc<std::sync::Mutex<AiDebugTrace>>>,
    pub ai_debug_selected_id: Option<u64>,
    pub ai_debug_show_raw: bool,
    pub ai_debug_benchmarks: Vec<AiModelBenchmarkRow>,
    pub ai_debug_benchmark_busy: bool,
    pub ai_debug_test_busy: bool,
    pub _ai_debug_task: Option<Task<()>>,
    pub pending_ai_diff: Option<PendingAiDiff>,
    pub dock_input: Entity<TextInput>,
    pub chat_tab_input: Entity<TextInput>,
    pub comment_filter: CommentFilter,
    pub comment_search_input: Entity<TextInput>,
    pub comment_draft_input: Entity<TextInput>,
    pub ats_jd_input: Entity<TextInput>,
    pub cached_ats_key: (u64, String, usize),
    pub cached_ats_report: crate::latex::ats::AtsReport,
    pub ats_compute_inflight: bool,
    pub _ats_task: Option<Task<()>>,
    pub preview_blur_config: ProgressiveBlurConfig,
    pub preview_blur_cache: Rc<RefCell<PreviewBlurCache>>,
    pub preview_render_cache: PreviewRenderCache,
    pub preview_render_inflight: Option<PreviewZoomKey>,
    pub pdf_page_placements: Rc<RefCell<Vec<PagePlacement>>>,
    pub pdf_selection_drag: Option<PdfSelectionDrag>,
    pub pdf_selection_rects: Option<(usize, Vec<[f32; 4]>)>,
    pub active_preview_edit: Option<PreviewInlineEdit>,
    pub preview_edit_input: Entity<TextInput>,
    pub applying_preview_edit: bool,
    pub pdf_scroll_x: f32,
    pub pdf_scroll_y: f32,
    pub pdf_viewport_size: Rc<Cell<[f32; 2]>>,
    pub pdf_zoom_slider_bounds: Rc<Cell<[f32; 2]>>,
    pub dragging_zoom_slider: bool,
    pub pdf_scrollbar_track_bounds: Rc<Cell<[f32; 2]>>,
    pub dragging_pdf_scrollbar: bool,
    pub pdf_scrollbar_grab_offset_y: f32,
    pub pdf_scrollbar_thumb_h: f32,
    pub preview_zoom_debounce_active: bool,
    pub pdf_scroll_target_x: Option<f32>,
    pub pdf_scroll_target_y: Option<f32>,
    pub pdf_scroll_from_page_jump: bool,
    pub pdf_scroll_last_frame: Option<Instant>,
    pub pdf_scroll_frame_scheduled: bool,
    pub pdf_scroll_velocity_px_s: f32,
    pub pdf_fast_scroll_active: bool,
    pub _pdf_scroll_settle_task: Option<Task<()>>,
    pub preview_render_inflight_window: Option<std::ops::RangeInclusive<usize>>,
    pub active_file_engine: TexEngine,
    pub active_file_engine_reason: String,
    pub downloading_packages: BTreeSet<String>,
    pub failed_packages: BTreeSet<String>,
    pub pkg_download_progress: Option<PackageDownloadProgress>,
    pub pkg_download_hovered: bool,
    pub _pkg_download_task: Option<Task<()>>,
    pub _pkg_download_done_clear_task: Option<Task<()>>,
    pub last_window_width: f32,
    pub live_compile_inflight: bool,
    pub live_compile_pending: bool,
    pub dragging_splitter: Option<SplitterKind>,
    pub _compile_task: Option<Task<()>>,
    pub _save_task: Option<Task<()>>,
    pub _preview_render_task: Option<Task<()>>,
    pub _preview_idle_task: Option<Task<()>>,
    pub _preview_zoom_debounce_task: Option<Task<()>>,
    pub _ai_chat_task: Option<Task<()>>,
    pub _ai_edit_task: Option<Task<()>>,
    pub voice_state: crate::components::ai_dock::VoiceInputState,
    pub voice_target_is_chat_tab: bool,
    pub ai_glow_state: Rc<RefCell<crate::components::ai_dock::AiGlowAnimState>>,
    pub voice_recorder: Option<Arc<crate::services::voice::AudioRecorder>>,
    pub voice_live_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub voice_live_session: Option<Arc<std::sync::Mutex<LiveVoiceSession>>>,
    pub _voice_poll_task: Option<Task<()>>,
    pub _voice_live_task: Option<Task<()>>,
    pub _voice_transcribe_task: Option<Task<()>>,
    pub _subscriptions: Vec<Subscription>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDownloadProgress {
    pub total: usize,
    pub completed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub current_package: Option<String>,
    pub packages: Vec<String>,
    pub completed_status: Vec<(String, bool)>,
    pub active: bool,
}

impl PackageDownloadProgress {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        (self.completed as f32 / self.total as f32).clamp(0.0, 1.0)
    }

    #[allow(dead_code)]
    pub fn percent(&self) -> u32 {
        (self.fraction() * 100.0).round() as u32
    }
}

#[derive(Debug, Clone)]
pub struct LiveVoiceSession {
    pub base_text: String,
    pub committed_text: String,
    pub partial_text: String,
    pub committed_offset: usize,
    pub last_transcribed_total: usize,
    pub gpu_ready: bool,
    pub pass_inflight: bool,
}

impl WorkspaceState {
    pub fn ensure_preview_caches(&mut self, cx: &App) {
        let page_key = PaginationCacheKey {
            compile_revision: self.compile_revision,
            page_size: self.page_size,
            rotation_deg: self.rotation_deg,
            preview_layout: self.preview_layout,
        };
        if self.cached_pages_key != page_key {
            self.cached_pages = match self.preview_layout {
                PreviewLayout::Continuous => Vec::new(),
                PreviewLayout::Segmented => paginate_blocks(
                    &self.compile_result.doc.blocks,
                    &self.compile_result.doc.style,
                    self.page_size,
                    self.rotation_deg,
                ),
            };
            self.cached_pages_key = page_key;
        }

        if self.pdf_search_open {
            let q_lower = self.pdf_search_input.read(cx).text().trim().to_ascii_lowercase();
            if q_lower.is_empty() {
                if !self.cached_search_key.4.is_empty() || self.cached_search_matches != 0 {
                    self.cached_search_matches = 0;
                    self.cached_search_key = (
                        self.compile_revision,
                        self.page_size,
                        self.rotation_deg,
                        self.preview_layout,
                        String::new(),
                    );
                }
            } else {
                let search_key = (
                    self.compile_revision,
                    self.page_size,
                    self.rotation_deg,
                    self.preview_layout,
                    q_lower,
                );
                if self.cached_search_key != search_key {
                    self.cached_search_matches = match self.preview_layout {
                        PreviewLayout::Continuous => count_pdf_search_matches_in_blocks(
                            &self.compile_result.doc.blocks,
                            &search_key.4,
                        ),
                        PreviewLayout::Segmented => {
                            count_pdf_search_matches_in_pages(&self.cached_pages, &search_key.4)
                        }
                    };
                    self.cached_search_key = search_key;
                }
            }
        }
    }

    pub fn total_preview_pages(&self) -> usize {
        match self.preview_layout {
            PreviewLayout::Continuous => 1,
            PreviewLayout::Segmented => self.cached_pages.len().max(1),
        }
    }

    pub fn compute_preview_zoom_key(
        &self,
        window_width: f32,
        cx: &App,
    ) -> (PreviewZoomKey, f32) {
        let pane_width = if self.preview_fullscreen {
            (window_width - 16.0).max(MIN_RIGHT_PANE_WIDTH)
        } else {
            clamp_right_pane_width(
                self.right_pane_width,
                window_width,
                self.sidebar_open,
                self.sidebar_width,
            )
        };
        let (raw_pt_w, raw_pt_h) = self.page_size.dimensions_pt();
        let pt_w = if self.rotation_deg % 180 == 0 {
            raw_pt_w
        } else {
            raw_pt_h
        };
        let base_paper_w = (pt_w * 0.85).clamp(360.0, 820.0);
        let avail_w = (pane_width - 36.0).max(220.0);
        let paper_w = match self.zoom {
            ZoomLevel::Fit => {
                let max_fit = if self.preview_fullscreen {
                    base_paper_w * 1.45
                } else {
                    base_paper_w * 1.25
                };
                avail_w.min(max_fit)
            }
            ZoomLevel::Percent(_) => (base_paper_w * self.zoom.scale_factor()).clamp(220.0, 2200.0),
        };
        let search_query = if self.pdf_search_open {
            self.pdf_search_input
                .read(cx)
                .text()
                .trim()
                .to_ascii_lowercase()
        } else {
            String::new()
        };
        let search_match_idx = if !search_query.is_empty() && self.cached_search_matches > 0 {
            self.pdf_search_match_idx % self.cached_search_matches
        } else {
            0
        };

        let key = PreviewZoomKey {
            compile_revision: self.compile_revision,
            page_size: self.page_size,
            rotation_deg: self.rotation_deg,
            preview_layout: self.preview_layout,
            paper_w_bucket: quantize_paper_width(paper_w),
            search_query,
            search_match_idx,
            highlighted_heading: self.highlighted_heading.clone(),
            blur_config_hash: self.preview_blur_config.config_hash(),
        };
        (key, paper_w)
    }

    pub fn preview_page_heights(&self, window_width: f32, cx: &App) -> Vec<f32> {
        let max_pages = self.total_preview_pages();
        let (desired_key, paper_w) = self.compute_preview_zoom_key(window_width, cx);
        if let Some(snap) = self.preview_render_cache.find_best_for_display(&desired_key)
            && snap.page_sizes.len() == max_pages
        {
            return snap
                .page_sizes
                .iter()
                .map(|&(lw, lh)| {
                    let ratio = if lw > 0.0 { paper_w / lw } else { 1.0 };
                    lh * ratio
                })
                .collect();
        }
        let (raw_pt_w, raw_pt_h) = self.page_size.dimensions_pt();
        let (pt_w, pt_h) = if self.rotation_deg % 180 == 0 {
            (raw_pt_w, raw_pt_h)
        } else {
            (raw_pt_h, raw_pt_w)
        };
        let paper_min_h = paper_w * (pt_h / pt_w);
        let footer_h = if self.preview_layout == PreviewLayout::Segmented && max_pages > 1 {
            24.0
        } else {
            0.0
        };
        vec![paper_min_h + footer_h; max_pages]
    }

    pub fn effective_zoom_percent(&self, window_width: f32) -> u32 {
        match self.zoom {
            ZoomLevel::Percent(p) => p.clamp(50, 400),
            ZoomLevel::Fit => {
                let (raw_pt_w, raw_pt_h) = self.page_size.dimensions_pt();
                let pt_w = if self.rotation_deg % 180 == 0 {
                    raw_pt_w
                } else {
                    raw_pt_h
                };
                let base_paper_w = (pt_w * 0.85).clamp(360.0, 820.0);
                let pane_w = if self.preview_fullscreen {
                    (window_width - 16.0).max(MIN_RIGHT_PANE_WIDTH)
                } else {
                    clamp_right_pane_width(
                        self.right_pane_width,
                        window_width,
                        self.sidebar_open,
                        self.sidebar_width,
                    )
                };
                let avail_w = (pane_w - 36.0).max(220.0);
                let max_fit = if self.preview_fullscreen {
                    base_paper_w * 1.45
                } else {
                    base_paper_w * 1.25
                };
                let w = avail_w.min(max_fit);
                ((w / base_paper_w) * 100.0).round().clamp(50.0, 400.0) as u32
            }
        }
    }

    pub fn preview_scroll_bounds(&self, window: &Window, cx: &App) -> (f32, f32) {
        let win_w = f32::from(window.bounds().size.width).max(900.0);
        let win_h = f32::from(window.bounds().size.height).max(400.0);
        let [vp_w_raw, vp_h_raw] = self.pdf_viewport_size.get();
        let pane_w = if self.preview_fullscreen {
            (win_w - 16.0).max(MIN_RIGHT_PANE_WIDTH)
        } else {
            clamp_right_pane_width(
                self.right_pane_width,
                win_w,
                self.sidebar_open,
                self.sidebar_width,
            )
        };
        let vp_w = if vp_w_raw > 10.0 { vp_w_raw } else { pane_w };
        let vp_h = if vp_h_raw > 10.0 {
            vp_h_raw
        } else {
            (win_h - 96.0).max(200.0)
        };

        let (_, paper_w) = self.compute_preview_zoom_key(win_w, cx);
        let avail_w = (pane_w - 36.0).max(220.0);
        let content_w = if paper_w > avail_w {
            paper_w + 32.0
        } else {
            vp_w
        };

        let page_heights = self.preview_page_heights(win_w, cx);
        let bottom_scroll_pad = if self.preview_blur_config.enabled {
            self.preview_blur_config.height_px.max(96.0)
        } else {
            96.0
        };
        let content_h = preview_content_height(&page_heights, 20.0, bottom_scroll_pad);
        ((content_w - vp_w).max(0.0), (content_h - vp_h).max(0.0))
    }
}

pub struct PrismApp {
    pub storage: LocalStorage,
    pub settings: AppSettings,
    pub ai_configured: bool,
    pub settings_open: bool,
    pub settings_backdrop_blur: Option<Arc<RenderImage>>,
    pub settings_tab: SettingsTab,
    pub settings_show_api_key: bool,
    pub settings_search_input: Entity<TextInput>,
    pub settings_api_key_input: Entity<TextInput>,
    pub settings_custom_model_input: Entity<TextInput>,
    pub settings_base_url_input: Entity<TextInput>,
    pub settings_system_prompt_input: Entity<TextInput>,
    pub settings_export_dir_input: Entity<TextInput>,
    pub settings_pdf_dir_input: Entity<TextInput>,
    pub settings_draft_keys: BTreeMap<AiProvider, String>,
    pub settings_models_loading: bool,
    pub settings_discovered_models: BTreeMap<AiProvider, Vec<DiscoveredModel>>,
    pub settings_models_error: Option<String>,
    settings_models_req_seq: u64,
    pub settings_testing_ai: bool,
    pub settings_test_result: Option<(bool, String)>,
    pub voice_install_status: crate::services::voice::EloquentInstallStatus,
    pub voice_download_active: bool,
    pub voice_download_progress: Option<crate::services::voice::EloquentDownloadProgress>,
    pub voice_download_error: Option<String>,
    pub voice_prewarming: bool,
    voice_download_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub update_state: UpdateState,
    pub update_manual_check: bool,
    _update_task: Option<Task<()>>,
    _update_poll_task: Option<Task<()>>,
    pub changelog_popup: ChangelogPopupState,
    pub root_focus: gpui::FocusHandle,
    pub projects: Vec<ProjectSummary>,
    pub screen: AppScreen,
    pub dashboard_view: ViewMode,
    pub sort_field: SortField,
    pub sort_asc: bool,
    pub search_input: Entity<TextInput>,
    pub open_menu: Option<ActiveMenu>,
    pub modal: Option<ActiveModal>,
    pub modal_input: Entity<TextInput>,
    pub toast: Option<String>,
    pub screen_transition_seq: u64,
    pub toast_seq: u64,
    pub smooth_scrolls: SmoothScrollRegistry,
    pub external_drag_active: bool,
    pub external_drag_file_count: usize,
    pub external_drag_backdrop_blur: Option<Arc<RenderImage>>,
    pending_dropped_images: Vec<Arc<RenderImage>>,
    _toast_task: Option<Task<()>>,
    _ai_test_task: Option<Task<()>>,
    _ai_models_task: Option<Task<()>>,
    _folder_picker_task: Option<Task<()>>,
    _settings_backdrop_task: Option<Task<()>>,
    _drag_backdrop_task: Option<Task<()>>,
    _io_task: Option<Task<()>>,
    _voice_download_task: Option<Task<()>>,
    _voice_download_poll_task: Option<Task<()>>,
    _voice_settings_prewarm_task: Option<Task<()>>,
    _onboarding_subscription: Option<Subscription>,
    _app_subscriptions: Vec<Subscription>,
}

fn refresh_live_diagnostics_for_file(w: &mut WorkspaceState, file_name: &str, text: &str) {
    let is_tex = file_name == w.project.summary.active_main_file || file_name.ends_with(".tex");
    if !is_tex {
        return;
    }
    let diags = lint_latex(file_name, text, &w.project.files);
    let has_err = diags.iter().any(|d| d.severity == DiagnosticSeverity::Error);
    let has_warn = diags.iter().any(|d| d.severity == DiagnosticSeverity::Warning);
    w.compile_result.diagnostics = diags;
    w.compile_result.status = if has_err {
        CompileStatus::Error
    } else if has_warn {
        CompileStatus::Warning
    } else {
        CompileStatus::CompiledLivePreview
    };
}

impl PrismApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let storage = LocalStorage::open_default().expect("failed to initialize local storage");
        let settings = storage.load_settings();
        let ai_configured = !settings.ai_provider.requires_api_key()
            || storage.secure_store().has_api_key(settings.ai_provider);
        let projects = storage
            .load_or_seed_projects()
            .expect("failed to load or seed projects");

        let search_input = cx.new(|cx| TextInput::new(cx, "Search").with_font_size(13.5));
        let modal_input = cx.new(|cx| TextInput::new(cx, "Enter value...").with_font_size(14.0));
        let settings_search_input =
            cx.new(|cx| TextInput::new(cx, "Search settings").with_font_size(12.5));
        let settings_api_key_input = cx.new(|cx| {
            TextInput::new(cx, "Paste API key...")
                .with_font_size(13.0)
                .with_masked(true)
        });
        let settings_custom_model_input =
            cx.new(|cx| TextInput::new(cx, "Type or select a model ID below").with_font_size(13.0));
        let settings_base_url_input =
            cx.new(|cx| TextInput::new(cx, "https://...").with_font_size(13.0));
        let settings_system_prompt_input = cx.new(|cx| {
            TextInput::new(cx, "Optional instructions for LaTeX style or tone...")
                .with_font_size(13.0)
        });
        let settings_export_dir_input =
            cx.new(|cx| TextInput::new(cx, "Default: Downloads folder").with_font_size(13.0));
        let settings_pdf_dir_input =
            cx.new(|cx| TextInput::new(cx, "Default: Downloads folder").with_font_size(13.0));

        let sub_search = cx.subscribe(&search_input, |_, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                cx.notify();
            }
        });
        let sub_modal = cx.subscribe(&modal_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit(_) => this.confirm_modal(cx),
            TextInputEvent::Cancel => {
                this.modal = None;
                cx.notify();
            }
            _ => {}
        });
        let sub_settings_search =
            cx.subscribe(&settings_search_input, |_, _, ev: &TextInputEvent, cx| {
                if matches!(ev, TextInputEvent::Change) {
                    cx.notify();
                }
            });
        let sub_model_in =
            cx.subscribe(&settings_custom_model_input, |_, _, ev: &TextInputEvent, cx| {
                if matches!(ev, TextInputEvent::Change) {
                    cx.notify();
                }
            });
        let sub_key_in =
            cx.subscribe(&settings_api_key_input, |this, _, ev: &TextInputEvent, cx| {
                match ev {
                    TextInputEvent::Change => cx.notify(),
                    TextInputEvent::Submit(_) => this.fetch_models_for_settings(cx),
                    TextInputEvent::Cancel => {}
                }
            });
        let sub_url_in =
            cx.subscribe(&settings_base_url_input, |this, _, ev: &TextInputEvent, cx| {
                match ev {
                    TextInputEvent::Change => cx.notify(),
                    TextInputEvent::Submit(_) => this.fetch_models_for_settings(cx),
                    TextInputEvent::Cancel => {}
                }
            });

        let force_onboarding = crate::models::is_dev_build()
            && (std::env::args().any(|a| a == "--onboarding")
                || std::env::var("PRISM_FORCE_ONBOARDING").ok().as_deref() == Some("1"));
        let (initial_screen, onboarding_sub) =
            if force_onboarding || !settings.onboarding_completed {
                let (state, sub) = Self::create_onboarding_screen(&settings, cx);
                (AppScreen::Onboarding(Box::new(state)), Some(sub))
            } else {
                (AppScreen::Dashboard, None)
            };

        let mut changelog_popup = ChangelogPopupState::new();
        let current_ver = updater::current_app_version();
        if settings.onboarding_completed
            && !force_onboarding
            && settings.last_seen_changelog_version != current_ver
        {
            changelog_popup.open_with_video();
        }

        updater::cleanup_stale_old_exe();
        let update_boot_task = cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                this.check_for_updates(false, cx);
            });
        });

        Self {
            storage,
            settings,
            ai_configured,
            settings_open: false,
            settings_backdrop_blur: None,
            settings_tab: SettingsTab::General,
            settings_show_api_key: false,
            settings_search_input,
            settings_api_key_input,
            settings_custom_model_input,
            settings_base_url_input,
            settings_system_prompt_input,
            settings_export_dir_input,
            settings_pdf_dir_input,
            settings_draft_keys: BTreeMap::new(),
            settings_models_loading: false,
            settings_discovered_models: BTreeMap::new(),
            settings_models_error: None,
            settings_models_req_seq: 0,
            settings_testing_ai: false,
            settings_test_result: None,
            voice_install_status: crate::services::voice::eloquent_install_status(),
            voice_download_active: false,
            voice_download_progress: None,
            voice_download_error: None,
            voice_prewarming: false,
            voice_download_cancel: None,
            update_state: UpdateState::Idle,
            update_manual_check: false,
            _update_task: Some(update_boot_task),
            _update_poll_task: None,
            changelog_popup,
            root_focus: cx.focus_handle(),
            projects,
            screen: initial_screen,
            dashboard_view: ViewMode::List,
            sort_field: SortField::Created,
            sort_asc: false,
            search_input,
            open_menu: None,
            modal: None,
            modal_input,
            toast: None,
            screen_transition_seq: 0,
            toast_seq: 0,
            smooth_scrolls: SmoothScrollRegistry::default(),
            external_drag_active: false,
            external_drag_file_count: 0,
            external_drag_backdrop_blur: None,
            pending_dropped_images: Vec::new(),
            _toast_task: None,
            _ai_test_task: None,
            _ai_models_task: None,
            _folder_picker_task: None,
            _settings_backdrop_task: None,
            _drag_backdrop_task: None,
            _io_task: None,
            _voice_download_task: None,
            _voice_download_poll_task: None,
            _voice_settings_prewarm_task: None,
            _onboarding_subscription: onboarding_sub,
            _app_subscriptions: vec![
                sub_search,
                sub_modal,
                sub_settings_search,
                sub_model_in,
                sub_key_in,
                sub_url_in,
            ],
        }
    }

    fn create_onboarding_screen(
        settings: &AppSettings,
        cx: &mut Context<Self>,
    ) -> (OnboardingState, Subscription) {
        let state = OnboardingState::new(settings, cx);
        let sub = cx.subscribe(&state.api_key_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change => cx.notify(),
                TextInputEvent::Submit(_) => {
                    this.save_onboarding_api_key_if_present(cx);
                    this.onboarding_set_step(OnboardingStep::Ready, cx);
                }
                TextInputEvent::Cancel => {}
            }
        });
        (state, sub)
    }

    pub fn start_onboarding(&mut self, cx: &mut Context<Self>) {
        if !crate::models::is_dev_build() {
            return;
        }
        self.open_menu = None;
        self.modal = None;
        self.settings_open = false;
        self.changelog_popup
            .close_and_stop(&mut self.pending_dropped_images);
        self.voice_install_status = crate::services::voice::eloquent_install_status();
        let (state, sub) = Self::create_onboarding_screen(&self.settings, cx);
        self._onboarding_subscription = Some(sub);
        self.screen = AppScreen::Onboarding(Box::new(state));
        self.screen_transition_seq = self.screen_transition_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn open_changelog_popup(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.settings_open = false;
        if let Some(old) = self.settings_backdrop_blur.take() {
            self.pending_dropped_images.push(old);
        }
        self.changelog_popup.open_with_video();
        cx.notify();
    }

    pub fn close_changelog_popup(&mut self, cx: &mut Context<Self>) {
        if !self.changelog_popup.open {
            return;
        }
        self.changelog_popup
            .close_and_stop(&mut self.pending_dropped_images);
        let current_ver = updater::current_app_version();
        if self.settings.last_seen_changelog_version != current_ver {
            self.settings.last_seen_changelog_version = current_ver;
            self.persist_settings_live(cx);
        }
        cx.notify();
    }

    fn save_onboarding_api_key_if_present(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        if !provider.requires_api_key() {
            self.ai_configured = true;
            return;
        }
        let entered = match &self.screen {
            AppScreen::Onboarding(onb) => onb.api_key_input.read(cx).text().trim().to_string(),
            _ => String::new(),
        };
        if !entered.is_empty() {
            if let Err(err) = self
                .storage
                .secure_store()
                .set_api_key(provider, Some(&entered))
            {
                self.show_toast(format!("Failed to save API key: {err}"), cx);
                return;
            }
            if let AppScreen::Onboarding(onb) = &mut self.screen {
                onb.api_key_input.update(cx, |ti, cx| ti.clear(cx));
            }
        }
        self.ai_configured = self.storage.secure_store().has_api_key(provider);
    }

    pub fn onboarding_set_step(&mut self, next: OnboardingStep, cx: &mut Context<Self>) {
        let current = match &self.screen {
            AppScreen::Onboarding(onb) => onb.step,
            _ => return,
        };
        if current == next {
            return;
        }
        if current == OnboardingStep::AiSetup {
            self.save_onboarding_api_key_if_present(cx);
        }
        if let AppScreen::Onboarding(onb) = &mut self.screen {
            onb.direction = if next.index() >= current.index() { 1 } else { -1 };
            onb.step = next;
            onb.transition_seq = onb.transition_seq.wrapping_add(1);
            onb.switch_video_if_needed(next, &mut self.pending_dropped_images);
        }
        cx.notify();
    }

    pub fn onboarding_prev_step(&mut self, cx: &mut Context<Self>) {
        let prev = match &self.screen {
            AppScreen::Onboarding(onb) => onb.step.prev(),
            _ => None,
        };
        if let Some(p) = prev {
            self.onboarding_set_step(p, cx);
        }
    }

    pub fn onboarding_next_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match &self.screen {
            AppScreen::Onboarding(onb) => onb.step.next(),
            _ => return,
        };
        if let Some(n) = next {
            self.onboarding_set_step(n, cx);
        } else {
            self.complete_onboarding(false, window, cx);
        }
    }

    pub fn onboarding_select_provider(&mut self, provider: AiProvider, cx: &mut Context<Self>) {
        if self.settings.ai_provider != provider {
            self.settings.ai_provider = provider;
            self.settings.ai_base_url.clear();
            self.settings.ai_model.clear();
            self.ai_configured = !provider.requires_api_key()
                || self.storage.secure_store().has_api_key(provider);
            self.persist_settings_live(cx);
        }
        if let AppScreen::Onboarding(onb) = &mut self.screen {
            onb.api_key_input.update(cx, |ti, cx| ti.clear(cx));
        }
        cx.notify();
    }

    pub fn onboarding_toggle_show_key(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Onboarding(onb) = &mut self.screen {
            onb.show_api_key = !onb.show_api_key;
            let show = onb.show_api_key;
            onb.api_key_input
                .update(cx, |ti, cx| ti.set_masked(!show, cx));
        }
        cx.notify();
    }

    pub fn onboarding_select_start_action(
        &mut self,
        action: OnboardingStartAction,
        cx: &mut Context<Self>,
    ) {
        if let AppScreen::Onboarding(onb) = &mut self.screen {
            onb.start_action = action;
        }
        cx.notify();
    }

    pub fn onboarding_set_cta_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if let AppScreen::Onboarding(onb) = &mut self.screen
            && onb.cta_hovered != hovered
        {
            onb.cta_hovered = hovered;
            cx.notify();
        }
    }

    pub fn onboarding_select_layout(&mut self, layout: PreviewLayout, cx: &mut Context<Self>) {
        self.settings.default_preview_layout = layout;
        if let AppScreen::Onboarding(onb) = &mut self.screen {
            onb.layout_anim_seq = onb.layout_anim_seq.wrapping_add(1);
        }
        self.persist_settings_live(cx);
        cx.notify();
    }

    pub fn complete_onboarding(&mut self, skip: bool, window: &mut Window, cx: &mut Context<Self>) {
        let start_action = match &mut self.screen {
            AppScreen::Onboarding(onb) => {
                onb.stop_video(&mut self.pending_dropped_images);
                onb.start_action
            }
            _ => OnboardingStartAction::OpenDashboard,
        };
        if !skip {
            self.save_onboarding_api_key_if_present(cx);
        }
        self.settings.onboarding_completed = true;
        self.persist_settings_live(cx);
        self._onboarding_subscription = None;
        self.screen_transition_seq = self.screen_transition_seq.wrapping_add(1);

        if !skip && start_action == OnboardingStartAction::OpenSampleProject {
            if let Some(first_id) = self.projects.first().map(|p| p.id.clone()) {
                self.open_project(&first_id, window, cx);
                if self.settings.last_seen_changelog_version != updater::current_app_version() {
                    self.changelog_popup.open_with_video();
                }
                return;
            }
        }
        self.screen = AppScreen::Dashboard;
        if self.settings.last_seen_changelog_version != updater::current_app_version() {
            self.changelog_popup.open_with_video();
        }
        cx.notify();
    }

    pub fn refresh_projects(&mut self) {
        if let Ok(list) = self.storage.load_index() {
            self.projects = list;
        }
    }

    pub fn toggle_menu(&mut self, menu: ActiveMenu, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.open_menu.as_ref() == Some(&menu) {
            self.open_menu = None;
        } else {
            self.open_menu = Some(menu);
        }
        cx.notify();
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some(msg.into());
        self._toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3200))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.toast_seq == seq {
                    this.toast = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub fn open_modal(
        &mut self,
        modal: ActiveModal,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        let initial = initial.to_string();
        self.modal_input.update(cx, |ti, cx| ti.set_text(initial, cx));
        window.focus(&self.modal_input.focus_handle(cx));
        self.modal = Some(modal);
        cx.notify();
    }

    pub fn open_export_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pid = match &self.screen {
            AppScreen::Workspace(w) => w.project.summary.id.clone(),
            AppScreen::Onboarding(_) | AppScreen::Dashboard => return,
        };
        let default_dir = self
            .settings
            .resolved_export_dir()
            .to_string_lossy()
            .to_string();
        self.open_modal(ActiveModal::ExportProject(pid), &default_dir, window, cx);
    }

    pub fn open_settings(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.settings_tab = tab;
        self.settings_show_api_key = false;
        self.settings_testing_ai = false;
        self.settings_test_result = None;
        self._ai_test_task = None;
        self.voice_install_status = crate::services::voice::eloquent_install_status();

        let keys_map = self.storage.secure_store().load_all_provider_keys();
        let active_provider = self.settings.ai_provider;
        let saved_key = keys_map
            .get(&active_provider)
            .cloned()
            .unwrap_or_default();
        self.ai_configured = !active_provider.requires_api_key() || !saved_key.is_empty();
        self.settings_draft_keys = keys_map;

        self.settings_search_input.update(cx, |ti, cx| ti.clear(cx));
        self.settings_api_key_input.update(cx, |ti, cx| {
            ti.set_masked(true, cx);
            ti.set_text(saved_key, cx);
        });
        let model = self.settings.resolved_ai_model();
        self.settings_custom_model_input
            .update(cx, |ti, cx| ti.set_text(model, cx));
        let base_url = self.settings.resolved_ai_base_url();
        self.settings_base_url_input
            .update(cx, |ti, cx| ti.set_text(base_url, cx));
        let sys_prompt = self.settings.ai_system_prompt.clone();
        self.settings_system_prompt_input
            .update(cx, |ti, cx| ti.set_text(sys_prompt, cx));
        let export_dir = self.settings.default_export_dir.clone();
        self.settings_export_dir_input
            .update(cx, |ti, cx| ti.set_text(export_dir, cx));
        let pdf_dir = self.settings.pdf_download_dir.clone();
        self.settings_pdf_dir_input
            .update(cx, |ti, cx| ti.set_text(pdf_dir, cx));

        if tab == SettingsTab::Models && !self.ai_configured {
            window.focus(&self.settings_api_key_input.focus_handle(cx));
        }

        if !self.settings_open {
            if let Some(old) = self.settings_backdrop_blur.take() {
                self.pending_dropped_images.push(old);
            }
            if let Some(raw) = crate::render::blur::capture_raw_window_backdrop() {
                let task = cx.spawn(async move |this, cx| {
                    let blurred = cx
                        .background_executor()
                        .spawn(async move {
                            crate::render::blur::blur_captured_window_backdrop(raw, 3.2, 0.42)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.settings_open
                            && let Some(img) = blurred
                        {
                            if let Some(old) = this.settings_backdrop_blur.replace(img) {
                                this.pending_dropped_images.push(old);
                            }
                            cx.notify();
                        }
                    });
                });
                self._settings_backdrop_task = Some(task);
            }
        }
        self.settings_open = true;
        if tab == SettingsTab::Models {
            self.fetch_models_for_settings(cx);
        }
        cx.notify();
    }

    pub fn select_settings_ai_provider(&mut self, next: AiProvider, cx: &mut Context<Self>) {
        let old = self.settings.ai_provider;
        if old == next {
            return;
        }

        let current_key = self.settings_api_key_input.read(cx).text().trim().to_string();
        if current_key.is_empty() {
            self.settings_draft_keys.remove(&old);
        } else {
            self.settings_draft_keys.insert(old, current_key);
        }

        self.settings.ai_provider = next;

        let cur_url = self.settings_base_url_input.read(cx).text().trim().to_string();
        if cur_url.is_empty()
            || AiProvider::all()
                .iter()
                .any(|p| p.default_base_url() == cur_url)
        {
            self.settings.ai_base_url.clear();
            self.settings_base_url_input
                .update(cx, |ti, cx| ti.set_text(next.default_base_url().to_string(), cx));
        }

        let cur_model = self
            .settings_custom_model_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        let matches_old_discovered = self
            .settings_discovered_models
            .get(&old)
            .map(|list| list.iter().any(|m| m.id == cur_model))
            .unwrap_or(false);
        if cur_model.is_empty() || cur_model == old.default_model() || matches_old_discovered {
            let next_first = self
                .settings_discovered_models
                .get(&next)
                .and_then(|list| list.first().map(|m| m.id.clone()))
                .unwrap_or_default();
            self.settings.ai_model = next_first.clone();
            self.settings_custom_model_input
                .update(cx, |ti, cx| ti.set_text(next_first, cx));
        }

        let next_key = self
            .settings_draft_keys
            .get(&next)
            .cloned()
            .unwrap_or_default();
        self.settings_api_key_input
            .update(cx, |ti, cx| ti.set_text(next_key, cx));
        self.settings_test_result = None;
        self.settings_models_error = None;
        self.fetch_models_for_settings(cx);
        cx.notify();
    }

    pub fn fetch_models_for_settings(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let base_url_raw = self.settings_base_url_input.read(cx).text().trim().to_string();
        let base_url = if base_url_raw.is_empty() {
            provider.default_base_url().to_string()
        } else {
            base_url_raw
        };
        let api_key_raw = self.settings_api_key_input.read(cx).text().trim().to_string();
        let api_key = (!api_key_raw.is_empty()).then_some(api_key_raw);

        let is_local_host = parse_http_url(&base_url)
            .map(|p| {
                matches!(
                    p.host.to_ascii_lowercase().as_str(),
                    "localhost" | "127.0.0.1" | "::1"
                )
            })
            .unwrap_or(false);

        if provider.requires_api_key() && api_key.is_none() && !is_local_host {
            self.settings_models_req_seq = self.settings_models_req_seq.wrapping_add(1);
            self.settings_models_loading = false;
            self.settings_models_error = None;
            self._ai_models_task = None;
            cx.notify();
            return;
        }

        self.settings_models_req_seq = self.settings_models_req_seq.wrapping_add(1);
        let seq = self.settings_models_req_seq;
        self.settings_models_loading = true;
        self.settings_models_error = None;
        cx.notify();

        self._ai_models_task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    fetch_available_models(provider, &base_url, api_key.as_deref())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.settings_open || this.settings_models_req_seq != seq {
                    return;
                }
                this.settings_models_loading = false;
                match res {
                    Ok(models) => {
                        this.settings_models_error = None;
                        let current_model = this
                            .settings_custom_model_input
                            .read(cx)
                            .text()
                            .trim()
                            .to_string();
                        if current_model.is_empty() && let Some(first) = models.first() {
                            this.settings.ai_model = first.id.clone();
                            this.settings_custom_model_input
                                .update(cx, |ti, cx| ti.set_text(first.id.clone(), cx));
                        }
                        this.settings_discovered_models.insert(provider, models);
                    }
                    Err(e) => {
                        this.settings_models_error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        if let Some(old) = self.settings_backdrop_blur.take() {
            self.pending_dropped_images.push(old);
        }
        self.settings_show_api_key = false;
        self.settings_testing_ai = false;
        self.settings_test_result = None;
        self.settings_models_loading = false;
        self.settings_models_error = None;
        self.settings_models_req_seq = self.settings_models_req_seq.wrapping_add(1);
        self._ai_test_task = None;
        self._ai_models_task = None;
        self.settings_draft_keys.clear();
        self.settings = self.storage.load_settings();
        self.ai_configured = !self.settings.ai_provider.requires_api_key()
            || self
                .storage
                .secure_store()
                .has_api_key(self.settings.ai_provider);
        self.settings_search_input.update(cx, |ti, cx| ti.clear(cx));
        self.settings_api_key_input.update(cx, |ti, cx| {
            ti.set_masked(true, cx);
            ti.clear(cx);
        });
        cx.notify();
    }

    pub fn persist_settings_live(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.storage.save_settings(&self.settings) {
            self.show_toast(format!("Failed to save settings: {e}"), cx);
            return;
        }
        let wrap_default = self.settings.default_word_wrap;
        let blur_default = self.settings.editor_progressive_blur;
        let show_diag = self.settings.effective_show_diagnostics();
        if let AppScreen::Workspace(w) = &mut self.screen {
            if !show_diag && w.tools_tab == ToolsTab::AiDebug {
                w.tools_tab = ToolsTab::ProjectInfo;
            }
            w.editor.update(cx, |ed, cx| {
                ed.set_word_wrap(wrap_default, cx);
                ed.set_progressive_blur_enabled(blur_default, cx);
            });
        }
        cx.notify();
    }

    pub fn save_settings_from_modal(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let model_raw = self.settings_custom_model_input.read(cx).text().trim().to_string();
        let validated_model = if model_raw.is_empty() {
            String::new()
        } else {
            match validate_model_name(provider, &model_raw) {
                Ok(m) => m,
                Err(e) => {
                    self.settings_test_result = Some((false, e.to_string()));
                    self.settings_tab = SettingsTab::Models;
                    cx.notify();
                    return;
                }
            }
        };

        let base_url_raw = self
            .settings_base_url_input
            .read(cx)
            .text()
            .trim()
            .trim_end_matches('/')
            .to_string();
        let stored_base_url = if base_url_raw.is_empty() || base_url_raw == provider.default_base_url()
        {
            String::new()
        } else {
            if let Err(e) = parse_http_url(&base_url_raw) {
                self.settings_test_result = Some((false, e.to_string()));
                self.settings_tab = SettingsTab::Models;
                cx.notify();
                return;
            }
            base_url_raw
        };

        self.settings.ai_model = validated_model;
        self.settings.ai_base_url = stored_base_url;
        self.settings.ai_system_prompt = self
            .settings_system_prompt_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        self.settings.default_export_dir = self
            .settings_export_dir_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        self.settings.pdf_download_dir = self
            .settings_pdf_dir_input
            .read(cx)
            .text()
            .trim()
            .to_string();

        if let Err(e) = self.storage.save_settings(&self.settings) {
            self.show_toast(format!("Failed to save settings: {e}"), cx);
            return;
        }

        let active_key_raw = self.settings_api_key_input.read(cx).text().trim().to_string();
        if active_key_raw.is_empty() {
            self.settings_draft_keys.remove(&provider);
        } else {
            self.settings_draft_keys.insert(provider, active_key_raw);
        }

        let store = self.storage.secure_store();
        for p in AiProvider::all() {
            let key_opt = self
                .settings_draft_keys
                .get(&p)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            if let Err(e) = store.set_api_key(p, key_opt) {
                self.show_toast(format!("Failed to save credentials: {e}"), cx);
                return;
            }
        }
        self.ai_configured = !provider.requires_api_key() || store.has_api_key(provider);

        let wrap_default = self.settings.default_word_wrap;
        let blur_default = self.settings.editor_progressive_blur;
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.editor.update(cx, |ed, cx| {
                ed.set_word_wrap(wrap_default, cx);
                ed.set_progressive_blur_enabled(blur_default, cx);
            });
        }

        self.settings_open = false;
        if let Some(old) = self.settings_backdrop_blur.take() {
            self.pending_dropped_images.push(old);
        }
        self.settings_show_api_key = false;
        self.settings_testing_ai = false;
        self.settings_test_result = None;
        self.settings_models_loading = false;
        self.settings_models_error = None;
        self.settings_models_req_seq = self.settings_models_req_seq.wrapping_add(1);
        self._ai_test_task = None;
        self._ai_models_task = None;
        self.settings_draft_keys.clear();
        self.settings_search_input.update(cx, |ti, cx| ti.clear(cx));
        self.settings_api_key_input.update(cx, |ti, cx| {
            ti.set_masked(true, cx);
            ti.clear(cx);
        });
        self.show_toast("Settings saved", cx);
        cx.notify();
    }

    pub fn clear_saved_api_key(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        if let Err(e) = self.storage.secure_store().set_api_key(provider, None) {
            self.show_toast(format!("Failed to clear API key: {e}"), cx);
            return;
        }
        self.settings_draft_keys.remove(&provider);
        self.ai_configured = !provider.requires_api_key();
        self.settings_test_result = None;
        self.settings_api_key_input.update(cx, |ti, cx| ti.clear(cx));
        self.show_toast(format!("Cleared API key for {}", provider.label()), cx);
        cx.notify();
    }

    pub fn browse_settings_folder(
        &mut self,
        field: SettingsFolderField,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select folder".into()),
        });
        self._folder_picker_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let chosen = dir.to_string_lossy().to_string();
            let _ = this.update(cx, |this, cx| {
                match field {
                    SettingsFolderField::ExportDir => {
                        this.settings_export_dir_input
                            .update(cx, |ti, cx| ti.set_text(chosen.clone(), cx));
                        this.settings.default_export_dir = chosen;
                        this.persist_settings_live(cx);
                        this.show_toast("Default project export folder updated", cx);
                    }
                    SettingsFolderField::PdfDir => {
                        this.settings_pdf_dir_input
                            .update(cx, |ti, cx| ti.set_text(chosen.clone(), cx));
                        this.settings.pdf_download_dir = chosen;
                        this.persist_settings_live(cx);
                        this.show_toast("PDF download folder updated", cx);
                    }
                }
                this._folder_picker_task = None;
                cx.notify();
            });
        }));
    }

    pub fn test_ai_settings_connection(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let api_key = self.settings_api_key_input.read(cx).text().trim().to_string();
        let key_opt = (!api_key.is_empty()).then_some(api_key);
        let base_url_raw = self.settings_base_url_input.read(cx).text().trim().to_string();
        let base_url = if base_url_raw.is_empty() {
            provider.default_base_url().to_string()
        } else {
            base_url_raw
        };
        let model = self
            .settings_custom_model_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        if model.is_empty() {
            self.settings_test_result = Some((
                false,
                "Select or type a model ID first (or click Fetch models).".to_string(),
            ));
            cx.notify();
            return;
        }

        self.settings_testing_ai = true;
        self.settings_test_result = None;
        cx.notify();

        self._ai_test_task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    test_ai_connection(provider, &base_url, key_opt.as_deref(), &model)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings_testing_ai = false;
                this.settings_test_result = Some(match res {
                    Ok(ok_msg) => (true, ok_msg),
                    Err(e) => (false, e.to_string()),
                });
                cx.notify();
            });
        }));
    }

    pub fn set_project_main_file(&mut self, file_name: String, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.project.summary.active_main_file = file_name;
            let _ = self.storage.save_project_summary(&w.project.summary);
        }
        self.run_compile(cx);
    }

    pub fn confirm_modal(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        let val = self.modal_input.read(cx).text().trim().to_string();
        match modal {
            ActiveModal::RenameProject(pid) => {
                if let Err(e) = self.storage.rename_project(&pid, &val) {
                    self.show_toast(format!("Rename failed: {e}"), cx);
                } else {
                    self.refresh_projects();
                    if let AppScreen::Workspace(w) = &mut self.screen
                        && w.project.summary.id == pid
                    {
                        w.project.summary.name = val;
                    }
                    self.show_toast("Project renamed", cx);
                }
            }
            ActiveModal::ExportProject(pid) => {
                if val.is_empty() {
                    return;
                }
                let storage = self.storage.clone();
                let path = PathBuf::from(&val);
                let task = cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { storage.export_project_to_dir(&pid, &path) })
                        .await;
                    let _ = this.update(cx, |this, cx| match res {
                        Ok(out) => this.show_toast(format!("Exported to {}", out.display()), cx),
                        Err(e) => this.show_toast(format!("Export failed: {e}"), cx),
                    });
                });
                self._io_task = Some(task);
            }
            ActiveModal::RenameSidebarItem {
                rel_path,
                is_folder,
            } => {
                if val.is_empty() {
                    return;
                }
                self.rename_sidebar_item(&rel_path, is_folder, &val, cx);
                return;
            }
        }
        cx.notify();
    }

    pub fn create_and_open_blank(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let idx = self.projects.len() + 1;
        match self.storage.create_blank_project(&format!("Untitled {idx}")) {
            Ok(mut data) => {
                if data.summary.tex_engine != self.settings.default_tex_engine {
                    data.summary.tex_engine = self.settings.default_tex_engine;
                    let _ = self.storage.save_project_summary(&data.summary);
                }
                self.refresh_projects();
                self.open_project(&data.summary.id, window, cx);
            }
            Err(e) => self.show_toast(format!("Failed to create project: {e}"), cx),
        }
    }

    pub fn create_and_open_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = if self.projects.iter().any(|p| p.name == "New Project") {
            format!("Example Project {}", self.projects.len() + 1)
        } else {
            "New Project".to_string()
        };
        match self.storage.create_example_project(&name) {
            Ok(mut data) => {
                if data.summary.tex_engine != self.settings.default_tex_engine {
                    data.summary.tex_engine = self.settings.default_tex_engine;
                    let _ = self.storage.save_project_summary(&data.summary);
                }
                self.refresh_projects();
                self.open_project(&data.summary.id, window, cx);
            }
            Err(e) => self.show_toast(format!("Failed to create example: {e}"), cx),
        }
    }

    pub fn import_tex_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = None;
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        let storage = self.storage.clone();
        let win_handle = window.window_handle();
        let entity = cx.entity().clone();
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move {
                    if path.is_dir() {
                        storage.import_folder(&path)
                    } else {
                        storage.import_tex_file(&path)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(data) => {
                    this.refresh_projects();
                    let pid = data.summary.id.clone();
                    let name = data.summary.name.clone();
                    this.show_toast(format!("Imported \"{name}\""), cx);
                    let _ = cx.update_window(win_handle, |_, w, app_cx| {
                        let _ = entity.update(app_cx, |this, cx| {
                            this.open_project(&pid, w, cx);
                        });
                    });
                }
                Err(e) => this.show_toast(format!("Import failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn import_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = None;
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import Folder".into()),
        });
        let storage = self.storage.clone();
        let win_handle = window.window_handle();
        let entity = cx.entity().clone();
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move { storage.import_folder(&path) })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(data) => {
                    this.refresh_projects();
                    let pid = data.summary.id.clone();
                    let name = data.summary.name.clone();
                    this.show_toast(format!("Imported \"{name}\""), cx);
                    let _ = cx.update_window(win_handle, |_, w, app_cx| {
                        let _ = entity.update(app_cx, |this, cx| {
                            this.open_project(&pid, w, cx);
                        });
                    });
                }
                Err(e) => this.show_toast(format!("Import failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn duplicate_project(&mut self, pid: &str, cx: &mut Context<Self>) {
        let storage = self.storage.clone();
        let pid = pid.to_string();
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { storage.duplicate_project(&pid) })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(data) => {
                    this.refresh_projects();
                    this.show_toast(format!("Duplicated as \"{}\"", data.summary.name), cx);
                }
                Err(e) => this.show_toast(format!("Duplicate failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn duplicate_current_project(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let pid = match &self.screen {
            AppScreen::Workspace(w) => w.project.summary.id.clone(),
            _ => return,
        };
        let storage = self.storage.clone();
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { storage.duplicate_project(&pid) })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(data) => {
                    this.refresh_projects();
                    this.show_toast(
                        format!(
                            "Duplicated as \"{}\" — open it from the dashboard",
                            data.summary.name
                        ),
                        cx,
                    );
                }
                Err(e) => this.show_toast(format!("Duplicate failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn delete_project(&mut self, pid: &str, cx: &mut Context<Self>) {
        let was_open = matches!(&self.screen, AppScreen::Workspace(w) if w.project.summary.id == pid);
        if let Err(e) = self.storage.delete_project(pid) {
            self.show_toast(format!("Delete failed: {e}"), cx);
            return;
        }
        self.refresh_projects();
        if was_open {
            self.queue_workspace_blur_drops(cx);
            self.screen = AppScreen::Dashboard;
            self.screen_transition_seq = self.screen_transition_seq.wrapping_add(1);
        }
        self.show_toast("Project deleted", cx);
    }

    fn queue_workspace_blur_drops(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            let imgs = w.editor.update(cx, |ed, _| ed.drain_blur_images());
            self.pending_dropped_images.extend(imgs);
        }
    }

    pub fn go_to_dashboard(&mut self, cx: &mut Context<Self>) {
        self.save_active_buffer(cx);
        self.open_menu = None;
        self.refresh_projects();
        self.queue_workspace_blur_drops(cx);
        self.screen = AppScreen::Dashboard;
        self.screen_transition_seq = self.screen_transition_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading(_) | UpdateState::Verifying { .. }
        ) {
            return;
        }
        self.update_manual_check = manual;
        self._update_poll_task = None;
        self.update_state = UpdateState::Checking;
        cx.notify();

        let task = cx.spawn(async move |this, cx| {
            let check = cx
                .background_executor()
                .spawn(async { updater::check_for_update() })
                .await;
            let info = match check {
                Ok(Some(info)) => info,
                Ok(None) => {
                    let _ = this.update(cx, |this, cx| {
                        this.update_state = if manual {
                            UpdateState::UpToDate {
                                checked_version: updater::current_app_version(),
                            }
                        } else {
                            UpdateState::Idle
                        };
                        this._update_task = None;
                        cx.notify();
                    });
                    return;
                }
                Err(err) => {
                    let msg = err.to_string();
                    eprintln!("update check failed: {msg}");
                    let _ = this.update(cx, |this, cx| {
                        this.update_state = UpdateState::Failed { message: msg };
                        this._update_task = None;
                        cx.notify();
                    });
                    return;
                }
            };

            let initial_progress = updater::UpdateDownloadProgress {
                tag: info.tag.clone(),
                asset_name: info.asset_name.clone(),
                downloaded_bytes: 0,
                total_bytes: info.asset_size.unwrap_or(0),
                speed_bps: 0.0,
                overall_fraction: 0.0,
                attempt: 1,
                verifying: false,
            };
            let shared_progress = Arc::new(std::sync::Mutex::new(initial_progress.clone()));
            let progress_poll = shared_progress.clone();
            let progress_worker = shared_progress.clone();

            let start_ok = this
                .update(cx, |this, cx| {
                    this.update_state = UpdateState::Downloading(initial_progress);
                    let poll_task = cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                            let snap = progress_poll.lock().ok().map(|p| p.clone());
                            let keep_going = this
                                .update(cx, |this, cx| {
                                    if !matches!(
                                        this.update_state,
                                        UpdateState::Downloading(_) | UpdateState::Verifying { .. }
                                    ) {
                                        return false;
                                    }
                                    if let Some(p) = snap {
                                        if p.verifying {
                                            this.update_state = UpdateState::Verifying {
                                                tag: p.tag,
                                                asset_name: p.asset_name,
                                            };
                                        } else {
                                            this.update_state = UpdateState::Downloading(p);
                                        }
                                        cx.notify();
                                    }
                                    true
                                })
                                .unwrap_or(false);
                            if !keep_going {
                                break;
                            }
                        }
                    });
                    this._update_poll_task = Some(poll_task);
                    cx.notify();
                })
                .is_ok();
            if !start_ok {
                return;
            }

            let staged_res = cx
                .background_executor()
                .spawn(async move {
                    updater::download_and_verify_update_with_progress(&info, Some(progress_worker))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this._update_poll_task = None;
                this._update_task = None;
                match staged_res {
                    Ok(staged) => {
                        this.update_state = UpdateState::ReadyToRestart(staged);
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        eprintln!("update download/verify failed: {msg}");
                        this.update_state = UpdateState::Failed { message: msg };
                    }
                }
                cx.notify();
            });
        });

        self._update_task = Some(task);
    }

    pub fn apply_staged_update_and_restart(&mut self, cx: &mut Context<Self>) {
        let staged = match &self.update_state {
            UpdateState::ReadyToRestart(s) => s.clone(),
            _ => return,
        };
        self.save_active_buffer(cx);
        match updater::launch_apply_update_helper(&staged) {
            Ok(()) => {
                cx.quit();
            }
            Err(e) => {
                self.show_toast(format!("Failed to launch update: {e}"), cx);
            }
        }
    }

    pub fn open_project(&mut self, project_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(project) = self.storage.load_project(project_id) else {
            self.show_toast("Could not load project", cx);
            return;
        };

        let main_file = if project.files.contains(&project.summary.active_main_file) {
            project.summary.active_main_file.clone()
        } else {
            project
                .files
                .iter()
                .find(|f| !is_image_file(f))
                .cloned()
                .unwrap_or_else(|| "main.tex".to_string())
        };

        let mut file_buffers = BTreeMap::new();
        let main_text = if !is_image_file(&main_file) {
            self.storage
                .load_file_text(project_id, &main_file)
                .unwrap_or_default()
        } else {
            String::new()
        };
        file_buffers.insert(main_file.clone(), main_text.clone());

        let secondary_files: Vec<String> = project
            .files
            .iter()
            .filter(|f| *f != &main_file && !is_image_file(f))
            .cloned()
            .collect();
        let project_files = project.files.clone();
        let mut project_meta_mut = project.meta.clone();
        let mut project_summary_mut = project.summary.clone();
        let (project_engine, project_engine_reason) = resolve_effective_engine_for_file(
            &self.settings,
            &mut project_meta_mut,
            &mut project_summary_mut,
            &main_file,
            &main_text,
        );
        let mut project = project;
        project.meta = project_meta_mut;
        project.summary = project_summary_mut;
        let _ = self
            .storage
            .save_project_meta(&project.summary.id, &project.meta);
        let project_id_owned = project_id.to_string();
        let init_pid_check = project_id.to_string();

        let outline = Vec::new();
        let stats = DocumentStats {
            words: 0,
            words_in_text: 0,
            words_in_headers: 0,
            words_outside_text: 0,
            num_headers: 0,
            num_figures: 0,
            num_math_inlines: 0,
            num_math_displayed: 0,
        };
        let compile_result = CompileResult {
            status: CompileStatus::CompiledLivePreview,
            engine_label: "Preparing preview...".to_string(),
            resolved_engine: project_engine,
            engine_reason: project_engine_reason.clone(),
            downloaded_packages: Vec::new(),
            missing_packages: Vec::new(),
            package_audit: Vec::new(),
            diagnostics: Vec::new(),
            doc: crate::latex::parser::LatexDoc::default(),
            existing_images: std::collections::HashSet::new(),
        };

        let blur_default = self.settings.editor_progressive_blur;
        let editor = cx.new(|cx| {
            let mut ed = LatexCodeEditor::new(cx, &main_text)
                .with_word_wrap(self.settings.default_word_wrap);
            ed.set_progressive_blur_enabled(blur_default, cx);
            ed
        });
        let file_search_input =
            cx.new(|cx| TextInput::new(cx, "Filter files or chats...").with_font_size(12.5));
        let new_file_input =
            cx.new(|cx| TextInput::new(cx, "filename.tex (Enter)").with_font_size(12.5));
        let new_folder_input =
            cx.new(|cx| TextInput::new(cx, "folder name (Enter)").with_font_size(12.5));
        let dock_input = cx.new(|cx| {
            TextInput::new(cx, "Ask anything")
                .with_font_size(14.5)
                .with_multiline(6)
                .with_smooth_caret(true)
        });
        let chat_tab_input = cx.new(|cx| {
            TextInput::new(cx, "Ask anything")
                .with_font_size(14.5)
                .with_multiline(6)
                .with_smooth_caret(true)
        });
        let comment_search_input = cx.new(|cx| TextInput::new(cx, "Search").with_font_size(12.5));
        let comment_draft_input = cx.new(|cx| {
            TextInput::new(cx, "Add a comment on current line (Enter)...").with_font_size(12.5)
        });
        let ats_jd_input = cx.new(|cx| {
            TextInput::new(cx, "Paste job description or keywords...").with_font_size(12.5)
        });
        let pdf_search_input = cx.new(|cx| TextInput::new(cx, "Find in PDF...").with_font_size(12.5));
        let preview_edit_input = cx.new(|cx| TextInput::new(cx, "Edit text...").with_font_size(13.0));

        let sub_ed = cx.subscribe(&editor, |this, _, ev: &CodeEditorEvent, cx| match ev {
            CodeEditorEvent::Changed => this.on_editor_text_changed(cx),
            CodeEditorEvent::CursorMoved => {
                let AppScreen::Workspace(w) = &mut this.screen else {
                    return;
                };
                let new_sel = w.editor.read(cx).selected_line_context().map(|(s, e, _)| (s, e));
                if new_sel != w.ai_last_selection_lines {
                    w.ai_last_selection_lines = new_sel;
                    cx.notify();
                }
            }
            CodeEditorEvent::AcceptDiffHunk(id) => this.accept_diff_hunk(*id, cx),
            CodeEditorEvent::RejectDiffHunk(id) => this.reject_diff_hunk(*id, cx),
            CodeEditorEvent::AcceptAllDiffHunks => this.accept_pending_ai_diff(cx),
            CodeEditorEvent::RejectAllDiffHunks => this.reject_pending_ai_diff(cx),
            CodeEditorEvent::FocusDiffHunk(_) => cx.notify(),
        });
        let sub_fs = cx.subscribe(&file_search_input, |_, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                cx.notify();
            }
        });
        let sub_nf = cx.subscribe(&new_file_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit(name) => this.create_workspace_file(name.clone(), cx),
            TextInputEvent::Cancel => {
                if let AppScreen::Workspace(w) = &mut this.screen {
                    w.new_file_open = false;
                    w.create_target_folder = None;
                }
                cx.notify();
            }
            _ => {}
        });
        let sub_nfo = cx.subscribe(&new_folder_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit(name) => this.create_workspace_folder(name.clone(), cx),
            TextInputEvent::Cancel => {
                if let AppScreen::Workspace(w) = &mut this.screen {
                    w.new_folder_open = false;
                    w.create_target_folder = None;
                }
                cx.notify();
            }
            _ => {}
        });
        let sub_dock = cx.subscribe(&dock_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Change => {
                cx.notify();
            }
            TextInputEvent::Submit(prompt) => {
                if !prompt.trim().is_empty() {
                    let p = prompt.clone();
                    if let AppScreen::Workspace(w) = &mut this.screen {
                        w.dock_input.update(cx, |ti, cx| ti.clear(cx));
                    }
                    this.submit_inline_latex_edit(&p, None, cx);
                }
            }
            TextInputEvent::Cancel => {
                let mut closed_pop = false;
                let mut was_busy = false;
                if let AppScreen::Workspace(w) = &mut this.screen {
                    if w.ai_dock_popover.is_some() {
                        w.ai_dock_popover = None;
                        closed_pop = true;
                    } else if w.ai_dock_busy {
                        was_busy = true;
                    } else {
                        w.dock_input.update(cx, |ti, cx| ti.clear(cx));
                    }
                }
                if was_busy {
                    this.cancel_ai_edit(cx);
                } else if closed_pop {
                    cx.notify();
                } else {
                    cx.notify();
                }
            }
        });
        let sub_chat = cx.subscribe(&chat_tab_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Change => {
                cx.notify();
            }
            TextInputEvent::Submit(_) => {
                if let AppScreen::Workspace(w) = &this.screen
                    && let Some(OpenTab::Chat(cid)) = w.open_tabs.get(w.active_tab).cloned()
                {
                    this.submit_active_chat_tab(&cid, cx);
                }
            }
            TextInputEvent::Cancel => {
                let mut closed_pop = false;
                let mut was_busy = false;
                if let AppScreen::Workspace(w) = &mut this.screen {
                    if w.ai_dock_popover.is_some() {
                        w.ai_dock_popover = None;
                        closed_pop = true;
                    } else if w.ai_pending_chat_id.is_some() {
                        was_busy = true;
                    }
                }
                if was_busy {
                    this.cancel_ai_edit(cx);
                } else if closed_pop {
                    cx.notify();
                }
            }
        });
        let sub_cs = cx.subscribe(&comment_search_input, |_, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                cx.notify();
            }
        });
        let sub_cd = cx.subscribe(&comment_draft_input, |this, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Submit(_) = ev {
                this.add_workspace_comment(cx);
            }
        });
        let sub_ats = cx.subscribe(&ats_jd_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                this.ensure_ats_report_computed(cx);
                cx.notify();
            }
        });
        let sub_ps = cx.subscribe(&pdf_search_input, |this, _, ev: &TextInputEvent, cx| {
            if let AppScreen::Workspace(w) = &mut this.screen {
                match ev {
                    TextInputEvent::Change => {
                        w.pdf_search_match_idx = 0;
                        cx.notify();
                    }
                    TextInputEvent::Submit(_) => {
                        w.pdf_search_match_idx = w.pdf_search_match_idx.wrapping_add(1);
                        cx.notify();
                    }
                    TextInputEvent::Cancel => {
                        w.pdf_search_open = false;
                        cx.notify();
                    }
                }
            }
        });
        let sub_pe = cx.subscribe(&preview_edit_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Change => this.on_preview_edit_changed(cx),
            TextInputEvent::Submit(_) => this.commit_preview_edit(cx),
            TextInputEvent::Cancel => this.cancel_preview_edit(cx),
        });

        let initial_page_size = self.settings.default_page_size;
        let initial_preview_layout = self.settings.default_preview_layout;
        let initial_pages = Vec::new();
        let initial_pages_key = PaginationCacheKey {
            compile_revision: 0,
            page_size: initial_page_size,
            rotation_deg: 0,
            preview_layout: initial_preview_layout,
        };

        let blur_config = ProgressiveBlurConfig::default();
        let initial_win_w = f32::from(window.bounds().size.width).max(900.0);
        let expanded_folders: BTreeSet<String> = project.folders.iter().cloned().collect();
        let ws_state = WorkspaceState {
            project,
            sidebar_open: true,
            sidebar_width: 280.0,
            right_pane_width: DEFAULT_RIGHT_PANE_WIDTH,
            sidebar_tab: SidebarTab::Files,
            outline_open: true,
            open_tabs: vec![OpenTab::File(main_file.clone())],
            active_tab: 0,
            file_buffers,
            editor,
            file_search_open: false,
            file_search_input,
            new_file_open: false,
            new_file_input,
            new_folder_open: false,
            new_folder_input,
            create_target_folder: None,
            expanded_folders,
            outline,
            stats,
            compile_result,
            compile_revision: 1,
            edit_revision: 0,
            dirty_file: None,
            tools_open: false,
            tools_tab: ToolsTab::ProjectInfo,
            zoom: ZoomLevel::Fit,
            page_size: initial_page_size,
            preview_layout: initial_preview_layout,
            cached_pages: initial_pages,
            cached_pages_key: initial_pages_key,
            pdf_search_open: false,
            pdf_search_input,
            pdf_search_match_idx: 0,
            cached_search_key: (0, initial_page_size, 0, initial_preview_layout, String::new()),
            cached_search_matches: 0,
            rotation_deg: 0,
            current_page: 1,
            highlighted_heading: None,
            preview_fullscreen: false,
            ai_pending_chat_id: None,
            ai_dock_busy: false,
            ai_dock_status: None,
            ai_streaming_chat_preview: String::new(),
            ai_request_started_at: None,
            ai_cancel_token: None,
            ai_reasoning_level: AiReasoningLevel::Medium,
            ai_reasoning_prev_frac: 1.0 / 3.0,
            ai_reasoning_drag_frac: None,
            ai_reasoning_anim_seq: 0,
            ai_reasoning_slider_bounds: Rc::new(Cell::new([0.0, 0.0])),
            dragging_reasoning_slider: false,
            ai_attached_files: Vec::new(),
            ai_dock_bounds: Rc::new(Cell::new(gpui::Bounds::default())),
            ai_dock_drag_hover: false,
            ai_dock_drag_count: 0,
            ai_dock_drag_blur: None,
            _ai_dock_drag_blur_task: None,
            _ai_attach_picker_task: None,
            ai_attach_file: true,
            ai_attach_diagnostics: true,
            ai_dock_popover: None,
            ai_last_selection_lines: None,
            ai_copied_key: None,
            _ai_copied_clear_task: None,
            ai_debug_traces: Vec::new(),
            ai_debug_selected_id: None,
            ai_debug_show_raw: false,
            ai_debug_benchmarks: Vec::new(),
            ai_debug_benchmark_busy: false,
            ai_debug_test_busy: false,
            _ai_debug_task: None,
            pending_ai_diff: None,
            dock_input,
            chat_tab_input,
            comment_filter: CommentFilter::All,
            comment_search_input,
            comment_draft_input,
            ats_jd_input,
            cached_ats_key: (0, String::new(), 0),
            cached_ats_report: crate::latex::ats::AtsReport {
                overall_score: 0,
                grade_label: "",
                has_job_description: false,
                word_count: 0,
                estimated_pages: 1,
                bullet_count: 0,
                quantified_bullets: 0,
                action_verb_bullets: 0,
                categories: Vec::new(),
                matched_keywords: Vec::new(),
                missing_keywords: Vec::new(),
                top_suggestions: Vec::new(),
            },
            ats_compute_inflight: false,
            _ats_task: None,
            preview_blur_config: blur_config,
            preview_blur_cache: Rc::new(RefCell::new(PreviewBlurCache::new())),
            preview_render_cache: PreviewRenderCache::new(),
            preview_render_inflight: None,
            pdf_page_placements: Rc::new(RefCell::new(Vec::new())),
            pdf_selection_drag: None,
            pdf_selection_rects: None,
            active_preview_edit: None,
            preview_edit_input,
            applying_preview_edit: false,
            pdf_scroll_x: 0.0,
            pdf_scroll_y: 0.0,
            pdf_viewport_size: Rc::new(Cell::new([0.0, 0.0])),
            pdf_zoom_slider_bounds: Rc::new(Cell::new([0.0, 0.0])),
            dragging_zoom_slider: false,
            pdf_scrollbar_track_bounds: Rc::new(Cell::new([0.0, 0.0])),
            dragging_pdf_scrollbar: false,
            pdf_scrollbar_grab_offset_y: 0.0,
            pdf_scrollbar_thumb_h: 32.0,
            preview_zoom_debounce_active: false,
            pdf_scroll_target_x: None,
            pdf_scroll_target_y: None,
            pdf_scroll_from_page_jump: false,
            pdf_scroll_last_frame: None,
            pdf_scroll_frame_scheduled: false,
            pdf_scroll_velocity_px_s: 0.0,
            pdf_fast_scroll_active: false,
            _pdf_scroll_settle_task: None,
            preview_render_inflight_window: None,
            active_file_engine: project_engine,
            active_file_engine_reason: project_engine_reason.clone(),
            downloading_packages: BTreeSet::new(),
            failed_packages: BTreeSet::new(),
            pkg_download_progress: None,
            pkg_download_hovered: false,
            _pkg_download_task: None,
            _pkg_download_done_clear_task: None,
            last_window_width: initial_win_w,
            live_compile_inflight: false,
            live_compile_pending: false,
            dragging_splitter: None,
            _compile_task: None,
            _save_task: None,
            _preview_render_task: None,
            _preview_idle_task: None,
            _preview_zoom_debounce_task: None,
            _ai_chat_task: None,
            _ai_edit_task: None,
            voice_state: crate::components::ai_dock::VoiceInputState::Idle,
            voice_target_is_chat_tab: false,
            ai_glow_state: Rc::new(RefCell::new(Default::default())),
            voice_recorder: None,
            voice_live_stop: None,
            voice_live_session: None,
            _voice_poll_task: None,
            _voice_live_task: None,
            _voice_transcribe_task: None,
            _subscriptions: vec![
                sub_ed, sub_fs, sub_nf, sub_nfo, sub_dock, sub_chat, sub_cs, sub_cd, sub_ats,
                sub_ps, sub_pe,
            ],
        };

        let (initial_zoom_key, _) = ws_state.compute_preview_zoom_key(initial_win_w, cx);
        let focus_ed = ws_state.editor.focus_handle(cx);
        let storage_bg = self.storage.clone();
        let project_dir_bg = self.storage.project_dir(project_id);
        let main_file_bg = main_file;
        let main_text_bg = main_text;
        let blur_config_bg = ws_state.preview_blur_config;

        self.open_menu = None;
        self.queue_workspace_blur_drops(cx);
        self.screen_transition_seq = self.screen_transition_seq.wrapping_add(1);
        self.screen = AppScreen::Workspace(Box::new(ws_state));

        let init_task = cx.spawn(async move |this, cx| {
            let (loaded_secondary, outline, stats, compile_result, pages, snapshot) = cx
                .background_executor()
                .spawn(async move {
                    use rayon::prelude::*;
                    let loaded_secondary: Vec<(String, String)> = secondary_files
                        .par_iter()
                        .filter_map(|f| {
                            storage_bg
                                .load_file_text(&project_id_owned, f)
                                .ok()
                                .map(|txt| (f.clone(), txt))
                        })
                        .collect();
                    let outline = parse_outline(&main_text_bg);
                    let stats = compute_stats(&main_text_bg);
                    let compile_result = compile_project_with_reason(
                        &project_dir_bg,
                        &main_file_bg,
                        &main_text_bg,
                        &project_files,
                        project_engine,
                        project_engine_reason,
                        false,
                    );
                    let pages = match initial_preview_layout {
                        PreviewLayout::Continuous => Vec::new(),
                        PreviewLayout::Segmented => paginate_blocks(
                            &compile_result.doc.blocks,
                            &compile_result.doc.style,
                            initial_page_size,
                            0,
                        ),
                    };
                    let pages_for_render = match initial_preview_layout {
                        PreviewLayout::Continuous => vec![compile_result.doc.blocks.clone()],
                        PreviewLayout::Segmented => {
                            if pages.is_empty() {
                                vec![Vec::new()]
                            } else {
                                pages.clone()
                            }
                        }
                    };
                    let init_window = compute_cull_window(0, 0, pages_for_render.len());
                    let snapshot = render_document_snapshot_windowed(
                        &project_dir_bg,
                        &compile_result,
                        &pages_for_render,
                        initial_zoom_key,
                        &blur_config_bg,
                        None,
                        false,
                        Some(init_window),
                    );
                    (
                        loaded_secondary,
                        outline,
                        stats,
                        compile_result,
                        pages,
                        snapshot,
                    )
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let mut should_compute_ats = false;
                if let AppScreen::Workspace(w) = &mut this.screen
                    && w.project.summary.id == init_pid_check
                {
                    for (fname, txt) in loaded_secondary {
                        w.file_buffers.entry(fname).or_insert(txt);
                    }
                    if w.edit_revision == 0 {
                        w.outline = outline;
                        w.stats = stats;
                        w.compile_result = compile_result;
                        w.compile_revision = w.compile_revision.wrapping_add(1);
                        let geometry_matches = w.page_size == initial_page_size
                            && w.rotation_deg == 0
                            && w.preview_layout == initial_preview_layout;
                        if geometry_matches {
                            w.cached_pages = pages;
                            w.cached_pages_key = PaginationCacheKey {
                                compile_revision: w.compile_revision,
                                page_size: initial_page_size,
                                rotation_deg: 0,
                                preview_layout: initial_preview_layout,
                            };
                            let mut snap = snapshot;
                            snap.key.compile_revision = w.compile_revision;
                            w.preview_render_cache.insert(Arc::new(snap));
                        }
                        should_compute_ats = w.tools_tab == ToolsTab::AtsScore;
                    }
                    cx.notify();
                }
                if should_compute_ats {
                    this.ensure_ats_report_computed(cx);
                }
                this.maybe_download_missing_packages(cx);
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._compile_task = Some(init_task);
        }

        window.focus(&focus_ed);
        cx.notify();
    }

    fn on_editor_text_changed(&mut self, cx: &mut Context<Self>) {
        let (project_id, active_file, new_text, rev, main_file, should_dispatch_live, skip_disk_save) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let active_file = match w.open_tabs.get(w.active_tab) {
                Some(OpenTab::File(f)) => f.clone(),
                _ => return,
            };
            let new_text = w.editor.read(cx).text().to_string();
            w.file_buffers.insert(active_file.clone(), new_text.clone());
            w.edit_revision = w.edit_revision.wrapping_add(1);
            let has_pending_diff_on_active = w
                .pending_ai_diff
                .as_ref()
                .is_some_and(|d| d.file_name == active_file && !d.hunks.is_empty());
            w.dirty_file = if has_pending_diff_on_active {
                None
            } else {
                Some(active_file.clone())
            };
            if w.applying_preview_edit {
                w.applying_preview_edit = false;
            } else {
                w.active_preview_edit = None;
                w.pdf_selection_rects = None;
            }

            let is_tex = active_file == w.project.summary.active_main_file
                || active_file.ends_with(".tex");
            let mut dispatch = false;
            if is_tex {
                w._preview_idle_task = None;
                w._preview_render_task = None;
                w.preview_render_inflight = None;
                if !w.live_compile_inflight {
                    w.live_compile_inflight = true;
                    w.live_compile_pending = false;
                    dispatch = true;
                } else {
                    w.live_compile_pending = true;
                }
            }

            (
                w.project.summary.id.clone(),
                active_file,
                new_text,
                w.edit_revision,
                w.project.summary.active_main_file.clone(),
                dispatch,
                has_pending_diff_on_active,
            )
        };

        if !skip_disk_save {
            let storage = self.storage.clone();
            let save_pid = project_id;
            let save_file = active_file.clone();
            let save_text = new_text;
            let save_task = cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(450))
                    .await;
                let _ = cx
                    .background_executor()
                    .spawn(async move {
                        storage.save_file_content_only(&save_pid, &save_file, &save_text)
                    })
                    .await;
                let _ = this.update(cx, |this, _| {
                    if let AppScreen::Workspace(w) = &mut this.screen
                        && w.edit_revision == rev
                    {
                        w.dirty_file = None;
                    }
                });
            });
            if let AppScreen::Workspace(w) = &mut self.screen {
                w._save_task = Some(save_task);
            }
        }

        let _ = main_file;
        cx.notify();
        if should_dispatch_live {
            self.dispatch_live_compile_and_render(cx);
        }
    }

    fn dispatch_live_compile_and_render(&mut self, cx: &mut Context<Self>) {
        let (
            comp_pid,
            comp_file,
            comp_text,
            existing_files,
            engine,
            engine_reason,
            page_size,
            rotation_deg,
            preview_layout,
            blur_config,
            desired_key,
            prev_snapshot,
            render_preview_live,
            scroll_y,
            viewport_h,
            win_w,
        ) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let active_file = match w.open_tabs.get(w.active_tab) {
                Some(OpenTab::File(f))
                    if *f == w.project.summary.active_main_file || f.ends_with(".tex") =>
                {
                    f.clone()
                }
                _ => w.project.summary.active_main_file.clone(),
            };
            let comp_text = w
                .file_buffers
                .get(&active_file)
                .cloned()
                .unwrap_or_else(|| w.editor.read(cx).text().to_string());
            let (engine, engine_reason) = resolve_effective_engine_for_file(
                &self.settings,
                &mut w.project.meta,
                &mut w.project.summary,
                &active_file,
                &comp_text,
            );
            w.active_file_engine = engine;
            w.active_file_engine_reason = engine_reason.clone();
            let (desired_key, _) = w.compute_preview_zoom_key(w.last_window_width, cx);
            let prev_snapshot = w.preview_render_cache.find_best_for_display(&desired_key);
            let render_preview_live = !(w.tools_open && !w.preview_fullscreen);
            let [_, vp_h_raw] = w.pdf_viewport_size.get();
            (
                w.project.summary.id.clone(),
                active_file,
                comp_text,
                w.project.files.clone(),
                engine,
                engine_reason,
                w.page_size,
                w.rotation_deg,
                w.preview_layout,
                w.preview_blur_config,
                desired_key,
                prev_snapshot,
                render_preview_live,
                w.pdf_scroll_y,
                if vp_h_raw > 20.0 { vp_h_raw } else { 800.0 },
                w.last_window_width,
            )
        };

        let project_dir = self.storage.project_dir(&comp_pid);
        let compile_task = cx.spawn(async move |this, cx| {
            let (outline, stats, compile_result, pages, live_snapshot) = cx
                .background_executor()
                .spawn(async move {
                    let outline = parse_outline(&comp_text);
                    let stats = compute_stats(&comp_text);
                    let compile_result = compile_project_with_reason(
                        &project_dir,
                        &comp_file,
                        &comp_text,
                        &existing_files,
                        engine,
                        engine_reason,
                        false,
                    );
                    let pages = match preview_layout {
                        PreviewLayout::Continuous => Vec::new(),
                        PreviewLayout::Segmented => paginate_blocks(
                            &compile_result.doc.blocks,
                            &compile_result.doc.style,
                            page_size,
                            rotation_deg,
                        ),
                    };

                    let live_snapshot = if render_preview_live {
                        let pages_for_render = match preview_layout {
                            PreviewLayout::Continuous => vec![compile_result.doc.blocks.clone()],
                            PreviewLayout::Segmented => {
                                if pages.is_empty() {
                                    vec![Vec::new()]
                                } else {
                                    pages.clone()
                                }
                            }
                        };
                        let (raw_pt_w, raw_pt_h) = page_size.dimensions_pt();
                        let (pt_w, pt_h) = if rotation_deg % 180 == 0 {
                            (raw_pt_w, raw_pt_h)
                        } else {
                            (raw_pt_h, raw_pt_w)
                        };
                        let est_h = (win_w.clamp(360.0, 820.0) * (pt_h / pt_w))
                            + if preview_layout == PreviewLayout::Segmented
                                && pages_for_render.len() > 1
                            {
                                24.0
                            } else {
                                0.0
                            };
                        let heights = vec![est_h; pages_for_render.len()];
                        let (vs, ve) = visible_page_range(&heights, scroll_y, viewport_h, 20.0);
                        let cull_win = compute_cull_window(vs, ve, pages_for_render.len());
                        Some(render_document_snapshot_windowed(
                            &project_dir,
                            &compile_result,
                            &pages_for_render,
                            desired_key,
                            &blur_config,
                            prev_snapshot.as_deref(),
                            false,
                            Some(cull_win),
                        ))
                    } else {
                        None
                    };

                    (outline, stats, compile_result, pages, live_snapshot)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let mut run_next = false;
                let mut schedule_idle = false;
                if let AppScreen::Workspace(w) = &mut this.screen
                    && w.project.summary.id == comp_pid
                {
                    w.outline = outline;
                    w.stats = stats;
                    w.compile_result = compile_result;
                    w.compile_revision = w.compile_revision.wrapping_add(1);
                    let geometry_matches = w.page_size == page_size
                        && w.rotation_deg == rotation_deg
                        && w.preview_layout == preview_layout;
                    if geometry_matches {
                        w.cached_pages = pages;
                        w.cached_pages_key = PaginationCacheKey {
                            compile_revision: w.compile_revision,
                            page_size,
                            rotation_deg,
                            preview_layout,
                        };
                        if let Some(mut snap) = live_snapshot {
                            snap.key.compile_revision = w.compile_revision;
                            w.preview_render_cache.insert(Arc::new(snap));
                        }
                    }

                    w.live_compile_inflight = false;
                    if w.live_compile_pending {
                        w.live_compile_pending = false;
                        w.live_compile_inflight = true;
                        run_next = true;
                    } else {
                        schedule_idle = true;
                    }
                    cx.notify();
                }

                if run_next {
                    this.dispatch_live_compile_and_render(cx);
                } else if schedule_idle {
                    this.schedule_preview_idle_upgrade(cx);
                }
                this.ensure_ats_report_computed(cx);
                this.maybe_download_missing_packages(cx);
            });
        });

        if let AppScreen::Workspace(w) = &mut self.screen {
            w._compile_task = Some(compile_task);
        }
    }

    fn schedule_preview_idle_upgrade(&mut self, _cx: &mut Context<Self>) {
        // GPU VRAM rolling pyramid handles progressive blur across all zooms directly;
        // CPU pyramid upgrades and preset zoom mip prewarming are no longer needed.
    }

    pub fn set_preview_zoom_percent(&mut self, pct: u32, cx: &mut Context<Self>) {
        let clamped = pct.clamp(50, 400);
        let changed = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let next = ZoomLevel::Percent(clamped);
            if w.zoom == next {
                false
            } else {
                w.zoom = next;
                w.preview_zoom_debounce_active = true;
                true
            }
        };
        if !changed {
            return;
        }
        cx.notify();
        self.schedule_preview_zoom_settle(cx);
    }

    fn schedule_preview_zoom_settle(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let AppScreen::Workspace(w) = &mut this.screen {
                    w.preview_zoom_debounce_active = false;
                }
                cx.notify();
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._preview_zoom_debounce_task = Some(task);
        }
    }

    pub fn start_zoom_slider_drag(&mut self, mouse_x: f32, cx: &mut Context<Self>) {
        let target_pct = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            w.dragging_zoom_slider = true;
            let [track_x, track_w] = w.pdf_zoom_slider_bounds.get();
            crate::components::pdf_preview::zoom_percent_from_slider_x(mouse_x, track_x, track_w)
        };
        self.set_preview_zoom_percent(target_pct, cx);
    }

    pub fn start_pdf_scrollbar_drag(
        &mut self,
        event: &MouseDownEvent,
        thumb_top: f32,
        thumb_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let (_, max_y) = w.preview_scroll_bounds(window, cx);
        let [track_top, track_h] = w.pdf_scrollbar_track_bounds.get();
        let local_y = f32::from(event.position.y) - track_top;
        w.pdf_scroll_target_y = None;
        w.pdf_scroll_from_page_jump = false;
        w.pdf_scroll_velocity_px_s = 0.0;
        w.dragging_pdf_scrollbar = true;
        w.pdf_scrollbar_thumb_h = thumb_h;
        if local_y >= thumb_top && local_y <= thumb_top + thumb_h {
            w.pdf_scrollbar_grab_offset_y = local_y - thumb_top;
        } else {
            w.pdf_scrollbar_grab_offset_y = thumb_h * 0.5;
            let next_y = crate::components::pdf_preview::pdf_scroll_y_for_thumb_drag(
                local_y,
                w.pdf_scrollbar_grab_offset_y,
                track_h,
                max_y,
                thumb_h,
            );
            w.pdf_scroll_y = next_y;
            let win_w = f32::from(window.bounds().size.width).max(900.0);
            let heights = w.preview_page_heights(win_w, cx);
            w.current_page = page_for_scroll_y(&heights, next_y, 20.0);
            // Single track-click jumps directly and settles immediately so the target page renders crisp.
            w.pdf_fast_scroll_active = false;
        }
        cx.notify();
    }

    fn save_active_buffer(&mut self, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        w._save_task = None;
        w.dirty_file = None;
        if let Some(OpenTab::File(f)) = w.open_tabs.get(w.active_tab).cloned()
            && !is_image_file(&f)
        {
            let has_pending_diff = w
                .pending_ai_diff
                .as_ref()
                .is_some_and(|d| d.file_name == f && !d.hunks.is_empty());
            let text = w.editor.read(cx).text().to_string();
            w.file_buffers.insert(f.clone(), text.clone());
            if !has_pending_diff {
                let _ = self
                    .storage
                    .save_file_text(&w.project.summary.id, &f, &text);
            }
        }
    }

    pub fn open_file_tab(&mut self, file_name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_preview_edit(cx);
        self.save_active_buffer(cx);
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if let Some(idx) = w
            .open_tabs
            .iter()
            .position(|t| matches!(t, OpenTab::File(f) if f == file_name))
        {
            w.active_tab = idx;
        } else {
            w.open_tabs.push(OpenTab::File(file_name.to_string()));
            w.active_tab = w.open_tabs.len() - 1;
        }

        if !is_image_file(file_name) {
            let text = w
                .file_buffers
                .get(file_name)
                .cloned()
                .or_else(|| {
                    self.storage
                        .load_file_text(&w.project.summary.id, file_name)
                        .ok()
                })
                .unwrap_or_default();
            w.file_buffers.insert(file_name.to_string(), text.clone());
            let pending_hunks = w
                .pending_ai_diff
                .as_ref()
                .filter(|d| d.file_name == file_name && !d.hunks.is_empty())
                .map(|d| d.hunks.clone());
            w.editor.update(cx, |ed, cx| {
                ed.set_text(&text, cx);
                if let Some(hunks) = pending_hunks {
                    ed.set_inline_diff(hunks, cx);
                } else {
                    ed.clear_inline_diff(cx);
                }
            });
            w.outline = parse_outline(&text);
            w.stats = compute_stats(&text);
            refresh_live_diagnostics_for_file(w, file_name, &text);
            if file_name.ends_with(".tex") {
                let (eng, reason) = resolve_effective_engine_for_file(
                    &self.settings,
                    &mut w.project.meta,
                    &mut w.project.summary,
                    file_name,
                    &text,
                );
                w.active_file_engine = eng;
                w.active_file_engine_reason = reason;
            }
            window.focus(&w.editor.focus_handle(cx));
        }
        cx.notify();
    }

    pub fn activate_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_preview_edit(cx);
        self.save_active_buffer(cx);
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if idx >= w.open_tabs.len() {
            return;
        }
        w.active_tab = idx;
        match w.open_tabs[idx].clone() {
            OpenTab::File(fname) => {
                if !is_image_file(&fname) {
                    let text = w.file_buffers.get(&fname).cloned().unwrap_or_default();
                    let pending_hunks = w
                        .pending_ai_diff
                        .as_ref()
                        .filter(|d| d.file_name == fname && !d.hunks.is_empty())
                        .map(|d| d.hunks.clone());
                    w.editor.update(cx, |ed, cx| {
                        ed.set_text(&text, cx);
                        if let Some(hunks) = pending_hunks {
                            ed.set_inline_diff(hunks, cx);
                        } else {
                            ed.clear_inline_diff(cx);
                        }
                    });
                    w.outline = parse_outline(&text);
                    w.stats = compute_stats(&text);
                    refresh_live_diagnostics_for_file(w, &fname, &text);
                    if fname.ends_with(".tex") {
                        let (eng, reason) = resolve_effective_engine_for_file(
                            &self.settings,
                            &mut w.project.meta,
                            &mut w.project.summary,
                            &fname,
                            &text,
                        );
                        w.active_file_engine = eng;
                        w.active_file_engine_reason = reason;
                    }
                    window.focus(&w.editor.focus_handle(cx));
                }
            }
            OpenTab::Chat(_) => {
                window.focus(&w.chat_tab_input.focus_handle(cx));
            }
        }
        cx.notify();
    }

    pub fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let closing_diff_file = match &self.screen {
            AppScreen::Workspace(w) if w.open_tabs.len() > 1 && idx < w.open_tabs.len() => {
                match (&w.open_tabs[idx], &w.pending_ai_diff) {
                    (OpenTab::File(f), Some(d)) if f == &d.file_name => Some(f.clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        if closing_diff_file.is_some() {
            self.reject_pending_ai_diff(cx);
        }
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if w.open_tabs.len() <= 1 || idx >= w.open_tabs.len() {
            return;
        }
        w.open_tabs.remove(idx);
        if w.active_tab >= w.open_tabs.len() {
            w.active_tab = w.open_tabs.len() - 1;
        }
        let active = w.active_tab;
        self.activate_tab(active, window, cx);
    }

    pub fn open_new_chat_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let thread = ChatThread {
            id: Uuid::new_v4().to_string(),
            title: "New chat".to_string(),
            created_at: Utc::now(),
            messages: Vec::new(),
        };
        let tid = thread.id.clone();
        w.project.meta.chats.insert(0, thread);
        let _ = self
            .storage
            .save_project_meta(&w.project.summary.id, &w.project.meta);
        w.open_tabs.push(OpenTab::Chat(tid));
        w.active_tab = w.open_tabs.len() - 1;
        window.focus(&w.chat_tab_input.focus_handle(cx));
        cx.notify();
    }

    pub fn open_existing_chat_tab(
        &mut self,
        chat_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if let Some(idx) = w
            .open_tabs
            .iter()
            .position(|t| matches!(t, OpenTab::Chat(id) if id == chat_id))
        {
            w.active_tab = idx;
        } else {
            w.open_tabs.push(OpenTab::Chat(chat_id.to_string()));
            w.active_tab = w.open_tabs.len() - 1;
        }
        window.focus(&w.chat_tab_input.focus_handle(cx));
        cx.notify();
    }

    pub fn submit_dock_prompt(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let (prompt, has_atts) = match &self.screen {
            AppScreen::Workspace(w) => (
                w.dock_input.read(cx).text().trim().to_string(),
                !w.ai_attached_files.is_empty(),
            ),
            _ => return,
        };
        if prompt.is_empty() && !has_atts {
            return;
        }
        let effective_prompt = if prompt.is_empty() {
            "Use the attached files as context and propose helpful edits.".to_string()
        } else {
            prompt
        };
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.dock_input.update(cx, |ti, cx| ti.clear(cx));
        }
        self.submit_inline_latex_edit(&effective_prompt, None, cx);
    }

    pub fn begin_reasoning_slider_drag(&mut self, mouse_x: f32, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let [track_x, track_w] = w.ai_reasoning_slider_bounds.get();
        let frac = crate::components::ai_dock::reasoning_slider_frac_from_x(
            mouse_x, track_x, track_w,
        );
        w.dragging_reasoning_slider = true;
        w.ai_reasoning_drag_frac = Some(frac);
        w.ai_reasoning_level = AiReasoningLevel::from_index((frac * 3.0).round() as usize);
        cx.notify();
    }

    pub fn drag_reasoning_slider(&mut self, mouse_x: f32, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if !w.dragging_reasoning_slider {
            return;
        }
        let [track_x, track_w] = w.ai_reasoning_slider_bounds.get();
        let frac = crate::components::ai_dock::reasoning_slider_frac_from_x(
            mouse_x, track_x, track_w,
        );
        w.ai_reasoning_drag_frac = Some(frac);
        w.ai_reasoning_level = AiReasoningLevel::from_index((frac * 3.0).round() as usize);
        cx.notify();
    }

    pub fn end_reasoning_slider_drag(&mut self, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if !w.dragging_reasoning_slider {
            return;
        }
        w.dragging_reasoning_slider = false;
        w.ai_reasoning_prev_frac = w
            .ai_reasoning_drag_frac
            .take()
            .unwrap_or_else(|| w.ai_reasoning_level.index() as f32 / 3.0);
        w.ai_reasoning_anim_seq = w.ai_reasoning_anim_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn pick_ai_context_files(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select files for AI context".into()),
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.attach_external_files_to_ai(&paths, cx);
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._ai_attach_picker_task = Some(task);
        }
    }

    pub fn attach_external_files_to_ai(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        const MAX_AI_ATTACHMENTS: usize = 12;
        let mut added = 0usize;
        let mut skipped_limit = false;
        if let AppScreen::Workspace(w) = &mut self.screen {
            for p in paths {
                if !p.is_file() {
                    continue;
                }
                if w.ai_attached_files.len() >= MAX_AI_ATTACHMENTS {
                    skipped_limit = true;
                    break;
                }
                let id = format!("ext:{}", p.to_string_lossy().to_ascii_lowercase());
                if w.ai_attached_files.iter().any(|a| a.id == id) {
                    continue;
                }
                let display_name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("attachment")
                    .to_string();
                let (kind, mime) = AttachmentKind::from_path(p);
                w.ai_attached_files.push(AiContextAttachment {
                    id,
                    display_name,
                    path: p.clone(),
                    project_rel_path: None,
                    kind,
                    mime_type: mime.to_string(),
                });
                added += 1;
            }
        }
        if added > 0 {
            let msg = if added == 1 {
                "Attached 1 file as AI context".to_string()
            } else {
                format!("Attached {added} files as AI context")
            };
            self.show_toast(msg, cx);
            cx.notify();
        } else if skipped_limit {
            self.show_toast("Maximum 12 context files attached", cx);
        }
    }

    pub fn attach_project_file_to_ai(&mut self, rel_path: String, cx: &mut Context<Self>) {
        const MAX_AI_ATTACHMENTS: usize = 12;
        let pid = match &self.screen {
            AppScreen::Workspace(w) => w.project.summary.id.clone(),
            _ => return,
        };
        let full_path = self.storage.project_dir(&pid).join(&rel_path);
        let mut added = false;
        if let AppScreen::Workspace(w) = &mut self.screen {
            let id = format!("proj:{rel_path}");
            if w.ai_attached_files.iter().any(|a| a.id == id) {
                return;
            }
            if w.ai_attached_files.len() >= MAX_AI_ATTACHMENTS {
                self.show_toast("Maximum 12 context files attached", cx);
                return;
            }
            let display_name = std::path::Path::new(&rel_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&rel_path)
                .to_string();
            let (kind, mime) = AttachmentKind::from_path(&full_path);
            w.ai_attached_files.push(AiContextAttachment {
                id,
                display_name,
                path: full_path,
                project_rel_path: Some(rel_path),
                kind,
                mime_type: mime.to_string(),
            });
            added = true;
        }
        if added {
            self.show_toast("Added project file to AI context", cx);
            cx.notify();
        }
    }

    pub fn toggle_project_file_ai_context(&mut self, rel_path: String, cx: &mut Context<Self>) {
        let already = match &self.screen {
            AppScreen::Workspace(w) => w
                .ai_attached_files
                .iter()
                .any(|a| a.project_rel_path.as_deref() == Some(rel_path.as_str())),
            _ => return,
        };
        if already {
            self.remove_ai_attachment(format!("proj:{rel_path}"), cx);
        } else {
            self.attach_project_file_to_ai(rel_path, cx);
        }
    }

    pub fn remove_ai_attachment(&mut self, id: String, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.ai_attached_files.retain(|a| a.id != id);
        }
        cx.notify();
    }

    fn load_ai_request_attachments(w: &WorkspaceState) -> Vec<AiRequestAttachment> {
        const MAX_BINARY_BYTES: u64 = 10 * 1024 * 1024;
        let mut out = Vec::with_capacity(w.ai_attached_files.len());
        for att in &w.ai_attached_files {
            match att.kind {
                AttachmentKind::Image | AttachmentKind::Pdf => {
                    if let Ok(meta) = std::fs::metadata(&att.path)
                        && meta.len() <= MAX_BINARY_BYTES
                        && let Ok(bytes) = std::fs::read(&att.path)
                    {
                        out.push(AiRequestAttachment {
                            name: att.display_name.clone(),
                            content: AiAttachmentContent::Binary {
                                mime_type: att.mime_type.clone(),
                                base64_data: base64_encode(&bytes),
                            },
                        });
                    }
                }
                AttachmentKind::Latex | AttachmentKind::Document | AttachmentKind::Other => {
                    let text_opt = att
                        .project_rel_path
                        .as_ref()
                        .and_then(|rel| w.file_buffers.get(rel).cloned())
                        .or_else(|| std::fs::read_to_string(&att.path).ok());
                    if let Some(text) = text_opt {
                        out.push(AiRequestAttachment {
                            name: att.display_name.clone(),
                            content: AiAttachmentContent::Text(text),
                        });
                    }
                }
            }
        }
        out
    }

    fn start_ai_dock_drag_hover(
        &mut self,
        file_count: usize,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if w.ai_dock_drag_hover {
            if w.ai_dock_drag_count != file_count {
                w.ai_dock_drag_count = file_count;
                cx.notify();
            }
            return;
        }
        let b = w.ai_dock_bounds.get();
        w.ai_dock_drag_hover = true;
        w.ai_dock_drag_count = file_count;
        if let Some(old) = w.ai_dock_drag_blur.take() {
            self.pending_dropped_images.push(old);
        }
        let sf = scale_factor.max(1.0);
        let x0 = (f32::from(b.left()).max(0.0) * sf).round() as usize;
        let y0 = (f32::from(b.top()).max(0.0) * sf).round() as usize;
        let x1 = (f32::from(b.right()).max(0.0) * sf).round() as usize;
        let y1 = (f32::from(b.bottom()).max(0.0) * sf).round() as usize;
        if x1 > x0 + 16
            && y1 > y0 + 16
            && let Some(raw) = crate::render::blur::capture_raw_window_backdrop()
        {
            let task = cx.spawn(async move |this, cx| {
                let blurred = cx
                    .background_executor()
                    .spawn(async move {
                        crate::render::blur::crop_and_blur_window_region(
                            raw,
                            [x0, y0, x1, y1],
                            5.0,
                            0.28,
                        )
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let AppScreen::Workspace(w) = &mut this.screen
                        && w.ai_dock_drag_hover
                    {
                        if let Some(old) = w.ai_dock_drag_blur.take() {
                            this.pending_dropped_images.push(old);
                        }
                        w.ai_dock_drag_blur = blurred;
                        cx.notify();
                    } else if let Some(img) = blurred {
                        this.pending_dropped_images.push(img);
                    }
                });
            });
            w._ai_dock_drag_blur_task = Some(task);
        }
        cx.notify();
    }

    pub fn clear_ai_dock_drag_hover(&mut self, cx: &mut Context<Self>) {
        let old = if let AppScreen::Workspace(w) = &mut self.screen {
            if !w.ai_dock_drag_hover && w.ai_dock_drag_blur.is_none() {
                return;
            }
            w.ai_dock_drag_hover = false;
            w.ai_dock_drag_count = 0;
            w._ai_dock_drag_blur_task = None;
            w.ai_dock_drag_blur.take()
        } else {
            return;
        };
        if let Some(img) = old {
            self.pending_dropped_images.push(img);
        }
        cx.notify();
    }

    fn resolve_target_tex_file(w: &mut WorkspaceState, storage: &LocalStorage) -> String {
        if let Some(OpenTab::File(f)) = w.open_tabs.get(w.active_tab)
            && !is_image_file(f)
        {
            return f.clone();
        }
        let target = if !w.project.summary.active_main_file.is_empty()
            && !is_image_file(&w.project.summary.active_main_file)
        {
            w.project.summary.active_main_file.clone()
        } else {
            w.project
                .files
                .iter()
                .find(|f| !is_image_file(f))
                .cloned()
                .unwrap_or_else(|| "main.tex".to_string())
        };
        if !w.file_buffers.contains_key(&target)
            && let Ok(disk_text) = storage.load_file_text(&w.project.summary.id, &target)
        {
            w.file_buffers.insert(target.clone(), disk_text);
        }
        target
    }

    fn record_change_log_entry(
        &mut self,
        source_chat_id: Option<&str>,
        prompt: &str,
        entry_text: &str,
    ) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };

        if let Some(cid) = source_chat_id
            && let Some(thread) = w.project.meta.chats.iter_mut().find(|c| c.id == cid)
        {
            thread.messages.push(ChatMessage {
                role: ChatRole::Assistant,
                content: entry_text.to_string(),
                timestamp: Utc::now(),
            });
            let _ = self
                .storage
                .save_project_meta(&w.project.summary.id, &w.project.meta);
            return;
        }

        let thread = if let Some(existing) = w
            .project
            .meta
            .chats
            .iter_mut()
            .find(|c| c.title == "Changes")
        {
            existing
        } else {
            w.project.meta.chats.insert(
                0,
                ChatThread {
                    id: Uuid::new_v4().to_string(),
                    title: "Changes".to_string(),
                    created_at: Utc::now(),
                    messages: Vec::new(),
                },
            );
            &mut w.project.meta.chats[0]
        };

        thread.messages.push(ChatMessage {
            role: ChatRole::User,
            content: prompt.to_string(),
            timestamp: Utc::now(),
        });
        thread.messages.push(ChatMessage {
            role: ChatRole::Assistant,
            content: entry_text.to_string(),
            timestamp: Utc::now(),
        });
        let _ = self
            .storage
            .save_project_meta(&w.project.summary.id, &w.project.meta);
    }

    pub fn submit_inline_latex_edit(
        &mut self,
        prompt: &str,
        source_chat_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return;
        }
        {
            let AppScreen::Workspace(w) = &self.screen else {
                return;
            };
            if w.ai_dock_busy {
                self.show_toast("AI is already generating changes...", cx);
                return;
            }
            if w.pending_ai_diff.is_some() {
                self.show_toast("Please accept (Yes) or decline (No) the current diff first", cx);
                return;
            }
        }

        let provider = self.settings.ai_provider;
        let base_url = self.settings.resolved_ai_base_url();
        let model = self.settings.resolved_ai_model();
        if model.is_empty() {
            if let AppScreen::Workspace(w) = &mut self.screen {
                w.ai_dock_status = Some(
                    "No AI model is selected yet. Open Settings -> Models in the left sidebar."
                        .to_string(),
                );
            }
            cx.notify();
            return;
        }

        let api_key = match self.storage.secure_store().get_api_key(provider) {
            Ok(Some(k)) => {
                self.ai_configured = true;
                Some(k)
            }
            Ok(None) => {
                self.ai_configured = !provider.requires_api_key();
                if provider.requires_api_key() {
                    if let AppScreen::Workspace(w) = &mut self.screen {
                        w.ai_dock_status = Some(format!(
                            "No API key is configured for {}. Open Settings -> Models in the left sidebar.",
                            provider.label()
                        ));
                    }
                    cx.notify();
                    return;
                }
                None
            }
            Err(e) => {
                if let AppScreen::Workspace(w) = &mut self.screen {
                    w.ai_dock_status = Some(format!(
                        "Could not unlock saved credentials: {e}. Re-enter your API key in Settings -> Models."
                    ));
                }
                cx.notify();
                return;
            }
        };

        let settings = self.settings.clone();
        let (
            project_id,
            target_file,
            original_text,
            base_revision,
            request,
            started_at,
            cancel_token,
            trace,
        ) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let target_file = Self::resolve_target_tex_file(w, &self.storage);
            let active_is_target = matches!(
                w.open_tabs.get(w.active_tab),
                Some(OpenTab::File(f)) if f == &target_file
            );
            let original_text = if active_is_target {
                let text = w.editor.read(cx).text().to_string();
                w.file_buffers.insert(target_file.clone(), text.clone());
                text
            } else {
                let text = w
                    .file_buffers
                    .get(&target_file)
                    .cloned()
                    .unwrap_or_default();
                if let Some(idx) = w
                    .open_tabs
                    .iter()
                    .position(|t| matches!(t, OpenTab::File(f) if f == &target_file))
                {
                    w.active_tab = idx;
                } else {
                    w.open_tabs.push(OpenTab::File(target_file.clone()));
                    w.active_tab = w.open_tabs.len() - 1;
                }
                w.editor.update(cx, |ed, cx| ed.set_text(&text, cx));
                w.outline = parse_outline(&text);
                w.stats = compute_stats(&text);
                text
            };

            let diags = if settings.effective_show_diagnostics() && w.ai_attach_diagnostics {
                w.compile_result
                    .diagnostics
                    .iter()
                    .map(|d| format!("{}:{} — {}", d.file, d.line, d.message))
                    .collect()
            } else {
                Vec::new()
            };
            let selection_context = w.editor.read(cx).selected_line_context();
            let doc_ctx = if w.ai_attach_file || selection_context.is_some() {
                Some(AiDocumentContext {
                    file_name: target_file.clone(),
                    latex_source: if w.ai_attach_file {
                        original_text.clone()
                    } else {
                        String::new()
                    },
                    diagnostics: diags,
                    selection_context,
                })
            } else {
                None
            };
            let reasoning_level = w.ai_reasoning_level;
            let attachments = Self::load_ai_request_attachments(w);
            w.ai_attached_files.clear();
            let started_at = Instant::now();
            let cancel_token = AiCancelToken::new();
            let trace_id = next_ai_trace_id();
            let trace = Arc::new(std::sync::Mutex::new(AiDebugTrace::new(
                trace_id,
                "Editor Dock",
                provider,
                model.clone(),
                "",
                "HTTP/2",
                reasoning_level,
                true,
                trimmed,
                0,
                "",
            )));
            w.ai_debug_traces.insert(0, trace.clone());
            w.ai_debug_traces.truncate(12);
            w.ai_debug_selected_id = Some(trace_id);
            w.ai_dock_busy = true;
            w.ai_dock_popover = None;
            w.ai_request_started_at = Some(started_at);
            w.ai_cancel_token = Some(cancel_token.clone());
            w.ai_dock_status = Some("Connecting... 0.0s".to_string());
            let dock_ti = w.dock_input.clone();
            dock_ti.update(cx, |ti, cx| ti.set_disabled(true, cx));

            let req = AiChatRequest {
                provider,
                base_url,
                api_key,
                model,
                temperature: settings.ai_temperature,
                max_tokens: settings.ai_max_tokens,
                system_prompt: settings.ai_system_prompt,
                document_context: doc_ctx,
                history: vec![(ChatRole::User, trimmed.to_string())],
                reasoning_level,
                attachments,
            };
            (
                w.project.summary.id.clone(),
                target_file,
                original_text,
                w.edit_revision,
                req,
                started_at,
                cancel_token,
                trace,
            )
        };

        cx.notify();
        let prompt_owned = trimmed.to_string();

        let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_bg = done_flag.clone();
        let cancel_bg = cancel_token.clone();
        let trace_bg = trace.clone();
        let req_bg = cx.background_executor().spawn(async move {
            let res = send_ai_latex_edit_streaming_traced(
                &request,
                Some(&cancel_bg),
                Some(&trace_bg),
                false,
                &mut |_, _| {},
            );
            done_bg.store(true, std::sync::atomic::Ordering::SeqCst);
            res
        });

        // Wall-clock 100ms ticker so the timer NEVER freezes at 0.0s while waiting for headers/TTFT.
        let poll_pid = project_id.clone();
        let poll_done = done_flag.clone();
        let poll_trace = trace.clone();
        let _poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if poll_done.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                let elapsed_ms = started_at.elapsed().as_millis() as u64;
                let status_line = poll_trace
                    .lock()
                    .ok()
                    .map(|t| t.status_summary(elapsed_ms))
                    .unwrap_or_else(|| format!("Waiting... {:.1}s", elapsed_ms as f32 / 1000.0));
                let ok = this.update(cx, |this, cx| {
                    let AppScreen::Workspace(w) = &mut this.screen else {
                        return false;
                    };
                    if w.project.summary.id != poll_pid || !w.ai_dock_busy {
                        return false;
                    }
                    w.ai_dock_status = Some(status_line);
                    cx.notify();
                    true
                });
                if !matches!(ok, Ok(true)) {
                    break;
                }
            }
        });

        let task = cx.spawn(async move |this, cx| {
            let _keep_poll = _poll_task;
            let res = req_bg.await;

            let _ = this.update(cx, |this, cx| {
                let AppScreen::Workspace(w) = &mut this.screen else {
                    return;
                };
                if w.project.summary.id != project_id {
                    return;
                }
                let cancelled = cancel_token.is_cancelled();
                w.ai_dock_busy = false;
                w.ai_request_started_at = None;
                w.ai_cancel_token = None;
                w._ai_edit_task = None;
                let dock_ti = w.dock_input.clone();
                dock_ti.update(cx, |ti, cx| ti.set_disabled(false, cx));

                if cancelled {
                    w.ai_dock_status = Some("Cancelled".to_string());
                    cx.notify();
                    return;
                }

                match res {
                    Ok(raw) => {
                        let applied = this.enter_inline_ai_diff(
                            &target_file,
                            &prompt_owned,
                            &original_text,
                            base_revision,
                            &raw,
                            source_chat_id.clone(),
                            cx,
                        );
                        if applied {
                            if let AppScreen::Workspace(w) = &mut this.screen {
                                let count = w
                                    .pending_ai_diff
                                    .as_ref()
                                    .map(|d| d.hunks.len())
                                    .unwrap_or(0);
                                if let Ok(mut t) = trace.lock() {
                                    t.hunks_produced = Some(count);
                                }
                                let summary = trace
                                    .lock()
                                    .ok()
                                    .map(|t| t.status_summary(started_at.elapsed().as_millis() as u64));
                                w.ai_dock_status = summary;
                            }
                        } else {
                            let parsed = parse_ai_latex_edit_response(&original_text, &raw);
                            let reply = parsed.reply_only.unwrap_or(parsed.summary);
                            if let AppScreen::Workspace(w) = &mut this.screen {
                                w.ai_dock_status = Some(reply.clone());
                            }
                            this.record_change_log_entry(
                                source_chat_id.as_deref(),
                                &prompt_owned,
                                &reply,
                            );
                        }
                    }
                    Err(e) => {
                        let msg = format!("AI request failed: {e}");
                        w.ai_dock_status = Some(msg.clone());
                        this.show_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        });

        if let AppScreen::Workspace(w) = &mut self.screen {
            w._ai_edit_task = Some(task);
        }
    }

    pub fn cancel_ai_edit(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            if let Some(tok) = w.ai_cancel_token.take() {
                tok.cancel();
            }
            w._ai_edit_task = None;
            w._ai_chat_task = None;
            w._ai_debug_task = None;
            w.ai_dock_busy = false;
            w.ai_pending_chat_id = None;
            w.ai_debug_test_busy = false;
            w.ai_request_started_at = None;
            w.ai_streaming_chat_preview.clear();
            w.ai_dock_status = None;
            let dock_ti = w.dock_input.clone();
            let chat_ti = w.chat_tab_input.clone();
            dock_ti.update(cx, |ti, cx| ti.set_disabled(false, cx));
            chat_ti.update(cx, |ti, cx| ti.set_disabled(false, cx));
        }
        self.show_toast("Stopped AI request", cx);
        cx.notify();
    }

    pub fn open_ai_debug_tab(&mut self, cx: &mut Context<Self>) {
        if !self.settings.effective_show_diagnostics() {
            return;
        }
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.tools_open = true;
            w.tools_tab = ToolsTab::AiDebug;
            w.preview_fullscreen = false;
            w.ai_dock_popover = None;
        }
        cx.notify();
    }

    pub fn clear_ai_debug_traces(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.ai_debug_traces.clear();
            w.ai_debug_selected_id = None;
            w.ai_debug_benchmarks.clear();
        }
        cx.notify();
    }

    pub fn copy_ai_debug_report(&mut self, cx: &mut Context<Self>) {
        let report = {
            let AppScreen::Workspace(w) = &self.screen else {
                return;
            };
            let selected = w
                .ai_debug_selected_id
                .and_then(|id| {
                    w.ai_debug_traces
                        .iter()
                        .find(|t| t.lock().ok().is_some_and(|g| g.id == id))
                })
                .or_else(|| w.ai_debug_traces.first());
            selected.and_then(|t| t.lock().ok().map(|g| g.format_report()))
        };
        if let Some(text) = report {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.show_toast("Copied AI debug report (no API keys included)", cx);
        }
    }

    pub fn quick_select_ai_model(&mut self, model_id: String, cx: &mut Context<Self>) {
        let clean = model_id.trim().to_string();
        if clean.is_empty() {
            return;
        }
        self.settings.ai_model = clean.clone();
        self.settings_custom_model_input
            .update(cx, |ti, cx| ti.set_text(clean.clone(), cx));
        self.persist_settings_live(cx);
        self.show_toast(format!("Switched model to {clean}"), cx);
        cx.notify();
    }

    pub fn quick_select_ai_provider(&mut self, provider: AiProvider, cx: &mut Context<Self>) {
        self.settings.ai_provider = provider;
        self.settings.ai_base_url.clear();
        let next_model = self
            .settings_discovered_models
            .get(&provider)
            .and_then(|list| list.first().map(|m| m.id.clone()))
            .unwrap_or_else(|| provider.default_model().to_string());
        self.settings.ai_model = next_model.clone();
        self.settings_custom_model_input
            .update(cx, |ti, cx| ti.set_text(next_model, cx));
        let default_url = provider.default_base_url().to_string();
        self.settings_base_url_input
            .update(cx, |ti, cx| ti.set_text(default_url, cx));
        self.ai_configured =
            !provider.requires_api_key() || self.storage.secure_store().has_api_key(provider);
        self.smooth_scrolls.get("ai-model-picker-scroll").reset();
        self.ensure_composer_models_loaded(cx);
        self.persist_settings_live(cx);
        self.show_toast(format!("Switched provider to {}", provider.label()), cx);
        cx.notify();
    }

    pub fn clear_editor_selection(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.editor.update(cx, |ed, cx| ed.clear_selection(cx));
            w.ai_last_selection_lines = None;
        }
        cx.notify();
    }

    pub fn copy_with_feedback(
        &mut self,
        key: String,
        text: String,
        toast: &str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.ai_copied_key = Some(key.clone());
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1800))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let AppScreen::Workspace(w) = &mut this.screen
                        && w.ai_copied_key.as_deref() == Some(key.as_str())
                    {
                        w.ai_copied_key = None;
                        cx.notify();
                    }
                });
            });
            w._ai_copied_clear_task = Some(task);
        }
        self.show_toast(toast, cx);
        cx.notify();
    }

    pub fn regenerate_chat_reply(
        &mut self,
        chat_id: &str,
        assistant_msg_idx: usize,
        cx: &mut Context<Self>,
    ) {
        let is_busy = match &self.screen {
            AppScreen::Workspace(w) => w.ai_pending_chat_id.is_some(),
            _ => return,
        };
        if is_busy {
            self.show_toast("Please wait for the current AI reply to finish", cx);
            return;
        }
        let truncated = if let AppScreen::Workspace(w) = &mut self.screen {
            if let Some(thread) = w.project.meta.chats.iter_mut().find(|c| c.id == chat_id) {
                if assistant_msg_idx > 0 && assistant_msg_idx <= thread.messages.len() {
                    thread.messages.truncate(assistant_msg_idx);
                    let _ = self
                        .storage
                        .save_project_meta(&w.project.summary.id, &w.project.meta);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if truncated {
            cx.notify();
            self.dispatch_ai_reply(chat_id.to_string(), cx);
        }
    }

    pub fn reuse_chat_prompt(
        &mut self,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.chat_tab_input
                .update(cx, |ti, cx| ti.set_text(prompt, cx));
            window.focus(&w.chat_tab_input.focus_handle(cx));
        }
        cx.notify();
    }

    pub fn clear_chat_thread(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            if w.ai_pending_chat_id.as_deref() == Some(chat_id) {
                self.cancel_ai_edit(cx);
            }
        }
        if let AppScreen::Workspace(w) = &mut self.screen
            && let Some(thread) = w.project.meta.chats.iter_mut().find(|c| c.id == chat_id)
        {
            thread.messages.clear();
            thread.title = "New chat".to_string();
            let _ = self
                .storage
                .save_project_meta(&w.project.summary.id, &w.project.meta);
        }
        self.show_toast("Cleared conversation", cx);
        cx.notify();
    }

    pub fn delete_chat_thread(
        &mut self,
        chat_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_pending = match &self.screen {
            AppScreen::Workspace(w) => w.ai_pending_chat_id.as_deref() == Some(chat_id),
            _ => return,
        };
        if was_pending {
            self.cancel_ai_edit(cx);
        }
        let next_tab_idx = if let AppScreen::Workspace(w) = &mut self.screen {
            w.project.meta.chats.retain(|c| c.id != chat_id);
            let _ = self
                .storage
                .save_project_meta(&w.project.summary.id, &w.project.meta);
            let mut removed_active = false;
            if let Some(pos) = w
                .open_tabs
                .iter()
                .position(|t| matches!(t, OpenTab::Chat(id) if id == chat_id))
            {
                if pos == w.active_tab {
                    removed_active = true;
                }
                if w.open_tabs.len() > 1 {
                    w.open_tabs.remove(pos);
                    if w.active_tab >= w.open_tabs.len() {
                        w.active_tab = w.open_tabs.len() - 1;
                    } else if pos < w.active_tab {
                        w.active_tab = w.active_tab.saturating_sub(1);
                    }
                } else {
                    let main = w.project.summary.active_main_file.clone();
                    w.open_tabs[0] = OpenTab::File(main);
                    w.active_tab = 0;
                    removed_active = true;
                }
            }
            if removed_active {
                Some(w.active_tab)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(idx) = next_tab_idx {
            self.activate_tab(idx, window, cx);
        }
        self.show_toast("Deleted chat", cx);
        cx.notify();
    }

    pub fn switch_to_active_editor_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target_idx = match &self.screen {
            AppScreen::Workspace(w) => w
                .open_tabs
                .iter()
                .position(|t| matches!(t, OpenTab::File(f) if !is_image_file(f)))
                .or_else(|| w.open_tabs.iter().position(|t| matches!(t, OpenTab::File(_)))),
            _ => return,
        };
        if let Some(idx) = target_idx {
            self.activate_tab(idx, window, cx);
        } else {
            let main = match &self.screen {
                AppScreen::Workspace(w) => w.project.summary.active_main_file.clone(),
                _ => return,
            };
            self.open_file_tab(&main, window, cx);
        }
    }

    pub fn apply_chat_code_to_editor(
        &mut self,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return;
        }
        let (target_file, original_text, base_revision) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let target_file = Self::resolve_target_tex_file(w, &self.storage);
            let latest = w
                .file_buffers
                .get(&target_file)
                .cloned()
                .unwrap_or_else(|| w.editor.read(cx).text().to_string());
            let rev = w.edit_revision;
            (target_file, latest, rev)
        };
        let norm_orig = original_text.replace("\r\n", "\n");
        let proposed = if trimmed.contains("\\documentclass") {
            trimmed.replace("\r\n", "\n")
        } else {
            let (sel_start, sel_end) = match &self.screen {
                AppScreen::Workspace(w) => {
                    let active_is_target = matches!(
                        w.open_tabs.get(w.active_tab),
                        Some(OpenTab::File(f)) if f == &target_file
                    );
                    if active_is_target {
                        w.editor.read(cx).selection_byte_range()
                    } else {
                        (0, 0)
                    }
                }
                _ => (0, 0),
            };
            if sel_start < sel_end && sel_end <= norm_orig.len() {
                format!(
                    "{}{}{}",
                    &norm_orig[..sel_start],
                    trimmed,
                    &norm_orig[sel_end..]
                )
            } else if let Some(end_doc) = norm_orig.rfind("\\end{document}") {
                let before = norm_orig[..end_doc].trim_end();
                format!("{before}\n\n{trimmed}\n\n{}", &norm_orig[end_doc..])
            } else if norm_orig.trim().is_empty() {
                trimmed.to_string()
            } else {
                format!("{}\n\n{trimmed}\n", norm_orig.trim_end())
            }
        };
        let wrapped = format!("```latex\n{proposed}\n```");
        let applied = self.enter_inline_ai_diff(
            &target_file,
            "Apply snippet from AI Chat",
            &original_text,
            base_revision,
            &wrapped,
            None,
            cx,
        );
        if applied {
            self.open_file_tab(&target_file, window, cx);
            self.show_toast("Staged code diff for review", cx);
        } else {
            self.show_toast("No changes to apply (snippet matches file)", cx);
        }
        cx.notify();
    }

    pub fn refresh_composer_models(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let base_url = self.settings.resolved_ai_base_url();
        let api_key = match self.storage.secure_store().get_api_key(provider) {
            Ok(k) => k,
            Err(e) => {
                self.show_toast(format!("Could not read API key: {e}"), cx);
                return;
            }
        };
        self.show_toast(format!("Refreshing {} models...", provider.short_label()), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_available_models(provider, &base_url, api_key.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(models) => {
                        let count = models.len();
                        this.settings_discovered_models.insert(provider, models);
                        this.show_toast(format!("Loaded {count} models"), cx);
                    }
                    Err(e) => {
                        this.show_toast(format!("Model refresh failed: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ensure_composer_models_loaded(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        if self.settings_discovered_models.contains_key(&provider) || self.settings_models_loading {
            return;
        }
        let api_key = self
            .storage
            .secure_store()
            .get_api_key(provider)
            .ok()
            .flatten();
        if provider.requires_api_key() && api_key.is_none() {
            return;
        }
        let base_url = self.settings.resolved_ai_base_url();
        self.settings_models_loading = true;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_available_models(provider, &base_url, api_key.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings_models_loading = false;
                if let Ok(models) = res
                    && !models.is_empty()
                {
                    this.settings_discovered_models.insert(provider, models);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn build_composer_model_options(&self) -> Vec<AiModelOption> {
        let provider = self.settings.ai_provider;
        let mut out: Vec<AiModelOption> = Vec::new();
        fn push_unique_model(out: &mut Vec<AiModelOption>, id: String) {
            if !id.is_empty() && !out.iter().any(|m| m.id == id) {
                out.push(AiModelOption { id });
            }
        }
        let active = self.settings.resolved_ai_model();
        push_unique_model(&mut out, active);
        if let Some(list) = self.settings_discovered_models.get(&provider) {
            // Surface fast flash / lite models first for quick switching.
            for m in list.iter().filter(|m| {
                let l = m.id.to_ascii_lowercase();
                l.contains("flash-lite") || l.contains("mini") || l.contains("haiku")
            }) {
                push_unique_model(&mut out, m.id.clone());
            }
            for m in list {
                push_unique_model(&mut out, m.id.clone());
            }
        } else {
            let defaults: &[&str] = match provider {
                AiProvider::Gemini => &[
                    "gemini-3.5-flash-lite",
                    "gemini-3.5-flash",
                    "gemini-flash-lite-latest",
                    "gemini-2.5-flash-lite",
                    "gemini-2.5-flash",
                    "gemini-2.5-pro",
                ],
                AiProvider::OpenAiCompatible => &[
                    "gpt-4o-mini",
                    "gpt-4.1-mini",
                    "gpt-4.1",
                    "gpt-4o",
                    "o4-mini",
                    "o3-mini",
                ],
                AiProvider::Anthropic => &[
                    "claude-3-5-haiku-latest",
                    "claude-sonnet-4-20250514",
                    "claude-3-7-sonnet-latest",
                    "claude-3-5-sonnet-latest",
                    "claude-opus-4-20250514",
                    "claude-3-opus-latest",
                ],
                AiProvider::Ollama => &[
                    "llama3.2",
                    "qwen2.5-coder",
                    "deepseek-r1",
                    "mistral",
                    "gemma3",
                    "codellama",
                ],
            };
            for id in defaults {
                push_unique_model(&mut out, (*id).to_string());
            }
        }
        out
    }

    pub fn build_ai_composer_state(
        &self,
        ws: &WorkspaceState,
        active_file: &str,
        cx: &App,
    ) -> AiComposerState {
        let selection_lines = ws.editor.read(cx).selected_line_range();
        let busy = ws.ai_dock_busy || ws.ai_pending_chat_id.is_some();
        let elapsed_ms = ws
            .ai_request_started_at
            .map(|st| st.elapsed().as_millis() as u64)
            .unwrap_or(0);
        let slow_warning = busy && elapsed_ms >= 12_000 && {
            ws.ai_debug_traces
                .first()
                .and_then(|t| t.lock().ok())
                .is_some_and(|t| t.ttft_ms.is_none())
        };
        let (telemetry_pill, has_error) = if !self.settings.effective_show_diagnostics() {
            (None, false)
        } else if let Some(first) = ws.ai_debug_traces.first()
            && let Ok(t) = first.lock()
        {
            if t.phase.is_active() {
                (Some(format!("{:.1}s", elapsed_ms as f32 / 1000.0)), false)
            } else if t.phase == AiRequestPhase::Failed {
                (Some("Err · Debug".to_string()), true)
            } else if let Some(ttft) = t.ttft_ms {
                let total = t.total_ms.unwrap_or(ttft);
                (
                    Some(format!(
                        "{:.1}s / {:.1}s",
                        ttft as f32 / 1000.0,
                        total as f32 / 1000.0
                    )),
                    false,
                )
            } else {
                (None, false)
            }
        } else {
            (None, false)
        };
        let live_status_text = if busy {
            ws.ai_debug_traces
                .first()
                .and_then(|t| t.lock().ok())
                .map(|t| t.status_summary(elapsed_ms))
                .or_else(|| ws.ai_dock_status.clone())
        } else {
            ws.ai_dock_status.clone()
        };

        AiComposerState {
            active_file: active_file.to_string(),
            selection_lines,
            diagnostics_count: ws.compile_result.diagnostics.len(),
            show_diagnostics: self.settings.effective_show_diagnostics(),
            attach_file: ws.ai_attach_file,
            attach_diagnostics: ws.ai_attach_diagnostics,
            reasoning_level: ws.ai_reasoning_level,
            reasoning_prev_frac: ws.ai_reasoning_prev_frac,
            reasoning_drag_frac: ws.ai_reasoning_drag_frac,
            dragging_reasoning_slider: ws.dragging_reasoning_slider,
            reasoning_anim_seq: ws.ai_reasoning_anim_seq,
            reasoning_slider_bounds: ws.ai_reasoning_slider_bounds.clone(),
            attachments: ws.ai_attached_files.clone(),
            project_files: if ws.ai_dock_popover == Some(AiDockPopover::ProjectFilePicker) {
                ws.project.files.clone()
            } else {
                Vec::new()
            },
            dock_bounds: ws.ai_dock_bounds.clone(),
            is_drag_over: ws.ai_dock_drag_hover,
            drag_over_count: ws.ai_dock_drag_count,
            drag_blur_image: ws.ai_dock_drag_blur.clone(),
            popover: ws.ai_dock_popover,
            provider: self.settings.ai_provider,
            provider_label: self.settings.ai_provider.short_label(),
            model_badge: self.settings.active_model_label(),
            active_model_id: self.settings.resolved_ai_model(),
            model_options: if ws.ai_dock_popover == Some(AiDockPopover::ModelPicker) {
                self.build_composer_model_options()
            } else {
                Vec::new()
            },
            model_picker_scroller: self.smooth_scrolls.get("ai-model-picker-scroll"),
            has_api_key: self.ai_configured,
            is_busy: busy,
            live_status_text,
            telemetry_pill,
            slow_warning,
            has_error,
            copied_key: ws.ai_copied_key.clone(),
            voice_state: ws.voice_state,
            voice_active_here: false,
            pkg_download_progress: ws.pkg_download_progress.clone(),
            pkg_download_hovered: ws.pkg_download_hovered,
        }
    }

    pub fn start_voice_model_download(&mut self, cx: &mut Context<Self>) {
        if self.voice_download_active {
            return;
        }
        use std::sync::atomic::{AtomicBool, Ordering};
        use crate::services::voice::{
            ELOQUENT_MODEL_EXPECTED_BYTES, EloquentDownloadProgress, default_eloquent_install_dir,
            download_eloquent_runtime, eloquent_install_status,
        };

        let target_dir = default_eloquent_install_dir();
        let initial_progress = EloquentDownloadProgress {
            stage: "Preparing download...".to_string(),
            downloaded_bytes: 0,
            total_bytes: ELOQUENT_MODEL_EXPECTED_BYTES,
            speed_bps: 0.0,
            eta_secs: None,
            overall_fraction: 0.0,
        };
        let progress = Arc::new(std::sync::Mutex::new(initial_progress.clone()));
        let cancel = Arc::new(AtomicBool::new(false));

        self.voice_download_active = true;
        self.voice_download_error = None;
        self.voice_download_progress = Some(initial_progress);
        self.voice_download_cancel = Some(cancel.clone());

        let progress_poll = progress.clone();
        let poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let snap = progress_poll.lock().ok().map(|p| p.clone());
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !this.voice_download_active {
                            return false;
                        }
                        if let Some(s) = snap {
                            this.voice_download_progress = Some(s);
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });

        let dl_task = cx.spawn(async move |this, cx| {
            let cancel_chk = cancel.clone();
            let res = cx
                .background_executor()
                .spawn(async move { download_eloquent_runtime(&target_dir, progress, cancel) })
                .await;
            let was_cancelled = cancel_chk.load(Ordering::Acquire);
            let _ = this.update(cx, |this, cx| {
                this.voice_download_active = false;
                this.voice_download_cancel = None;
                this._voice_download_poll_task = None;
                this._voice_download_task = None;
                this.voice_install_status = eloquent_install_status();
                match res {
                    Ok(_) => {
                        this.voice_download_progress = None;
                        this.voice_download_error = None;
                        this.show_toast("Offline GPU voice model ready (Gemma 4 E2B)", cx);
                    }
                    Err(e) => {
                        this.voice_download_progress = None;
                        if was_cancelled {
                            this.voice_download_error = None;
                            this.show_toast(
                                "Download paused — resume anytime in Settings → Voice",
                                cx,
                            );
                        } else {
                            let msg = format!("{e}");
                            this.voice_download_error = Some(msg.clone());
                            this.show_toast(format!("Voice model download failed: {msg}"), cx);
                        }
                    }
                }
                cx.notify();
            });
        });

        self._voice_download_poll_task = Some(poll_task);
        self._voice_download_task = Some(dl_task);
        cx.notify();
    }

    pub fn cancel_voice_model_download(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.voice_download_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
            if let Some(p) = &mut self.voice_download_progress {
                p.stage = "Cancelling download...".to_string();
            }
            cx.notify();
        }
    }

    pub fn remove_voice_model(&mut self, cx: &mut Context<Self>) {
        use crate::services::voice::{EloquentInstallStatus, eloquent_install_status, remove_eloquent_runtime};
        let target_dir = match &self.voice_install_status {
            EloquentInstallStatus::Installed { dir, .. } => dir.clone(),
            EloquentInstallStatus::NotInstalled { install_dir, .. } => install_dir.clone(),
        };
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { remove_eloquent_runtime(&target_dir) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.voice_install_status = eloquent_install_status();
                match res {
                    Ok(()) => this.show_toast("Removed offline GPU voice model", cx),
                    Err(e) => this.show_toast(format!("Failed to remove voice model: {e}"), cx),
                }
                cx.notify();
            });
        });
        self._io_task = Some(task);
    }

    pub fn prewarm_voice_gpu_from_settings(&mut self, cx: &mut Context<Self>) {
        if self.voice_prewarming {
            return;
        }
        self.voice_prewarming = true;
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { crate::services::voice::EloquentGpuEngine::global().prewarm_gpu() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.voice_prewarming = false;
                this._voice_settings_prewarm_task = None;
                match res {
                    Ok(()) => this.show_toast("GPU voice engine loaded and ready", cx),
                    Err(e) => this.show_toast(format!("GPU voice init failed: {e}"), cx),
                }
                cx.notify();
            });
        });
        self._voice_settings_prewarm_task = Some(task);
    }

    pub fn toggle_voice_dictation(
        &mut self,
        for_chat_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use std::sync::atomic::{AtomicBool, Ordering};
        use crate::components::ai_dock::VoiceInputState;
        use crate::services::voice::{
            AudioRecorder, EloquentGpuEngine, compose_live_dictation, encode_pcm16_wav,
            has_speech_energy, resolve_eloquent_paths, trailing_silence_secs,
        };

        enum Action {
            Busy,
            Stop {
                recorder: Arc<AudioRecorder>,
                live_stop: Option<Arc<AtomicBool>>,
                session: Option<Arc<std::sync::Mutex<LiveVoiceSession>>>,
                target_chat: bool,
            },
            Start,
        }

        let action = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            match w.voice_state {
                VoiceInputState::Transcribing => Action::Busy,
                VoiceInputState::Recording { .. } => {
                    if let Some(recorder) = w.voice_recorder.take() {
                        let live_stop = w.voice_live_stop.take();
                        if let Some(flag) = &live_stop {
                            flag.store(true, Ordering::Release);
                        }
                        let session = w.voice_live_session.take();
                        w._voice_poll_task = None;
                        w._voice_live_task = None;
                        w.voice_state = VoiceInputState::Transcribing;
                        Action::Stop {
                            recorder,
                            live_stop,
                            session,
                            target_chat: w.voice_target_is_chat_tab,
                        }
                    } else {
                        w.voice_state = VoiceInputState::Idle;
                        Action::Start
                    }
                }
                VoiceInputState::Idle => Action::Start,
            }
        };

        match action {
            Action::Busy => {
                self.show_toast("Offline GPU voice transcription is finishing...", cx);
            }
            Action::Stop {
                recorder,
                live_stop,
                session,
                target_chat,
            } => {
                if let Some(flag) = live_stop {
                    flag.store(true, Ordering::Release);
                }
                cx.notify();
                let task = cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            let all_samples = recorder.stop()?;
                            let snap = session.as_ref().and_then(|s| s.lock().ok().map(|g| g.clone()));
                            let Some(mut s) = snap else {
                                if !has_speech_energy(&all_samples, 0.008) {
                                    return Ok(String::new());
                                }
                                let wav = encode_pcm16_wav(&all_samples, 16_000);
                                return EloquentGpuEngine::global().transcribe_wav_gpu(wav);
                            };

                            let tail_start = s.committed_offset.min(all_samples.len());
                            let tail = &all_samples[tail_start..];
                            let needs_final = all_samples.len() > s.last_transcribed_total + 1600
                                && tail.len() >= 4800
                                && has_speech_energy(tail, 0.008);
                            if needs_final {
                                let wav = encode_pcm16_wav(tail, 16_000);
                                if let Ok(text) = EloquentGpuEngine::global().transcribe_wav_gpu(wav)
                                {
                                    let trimmed = text.trim();
                                    if !trimmed.is_empty() {
                                        s.partial_text = trimmed.to_string();
                                    }
                                }
                            }
                            Ok::<_, anyhow::Error>(compose_live_dictation(
                                &s.base_text,
                                &s.committed_text,
                                &s.partial_text,
                            ))
                        })
                        .await;

                    let _ = this.update(cx, |this, cx| {
                        let mut toast_msg: Option<String> = None;
                        if let AppScreen::Workspace(w) = &mut this.screen {
                            w.voice_state = VoiceInputState::Idle;
                            w._voice_transcribe_task = None;
                            match res {
                                Ok(final_text) => {
                                    if !final_text.trim().is_empty() {
                                        let target_input = if target_chat {
                                            w.chat_tab_input.clone()
                                        } else {
                                            w.dock_input.clone()
                                        };
                                        target_input.update(cx, |ti, cx| {
                                            ti.set_text(final_text, cx);
                                        });
                                    } else {
                                        toast_msg =
                                            Some("No speech detected in recording".to_string());
                                    }
                                }
                                Err(e) => {
                                    toast_msg = Some(format!("Voice dictation failed: {e}"));
                                }
                            }
                        }
                        if let Some(msg) = toast_msg {
                            this.show_toast(msg, cx);
                        } else {
                            cx.notify();
                        }
                    });
                });
                if let AppScreen::Workspace(w) = &mut self.screen {
                    w._voice_transcribe_task = Some(task);
                }
            }
            Action::Start => {
                if resolve_eloquent_paths().is_none() {
                    self.voice_install_status = crate::services::voice::eloquent_install_status();
                    self.open_settings(SettingsTab::Voice, window, cx);
                    self.show_toast(
                        "Voice model not installed — download it in Settings → Voice",
                        cx,
                    );
                    return;
                }
                let recorder = match AudioRecorder::start() {
                    Ok(r) => Arc::new(r),
                    Err(e) => {
                        self.show_toast(format!("Microphone error: {e}"), cx);
                        return;
                    }
                };
                let (target_input, base_text) = {
                    let AppScreen::Workspace(w) = &self.screen else {
                        recorder.cancel();
                        return;
                    };
                    let ti = if for_chat_tab {
                        w.chat_tab_input.clone()
                    } else {
                        w.dock_input.clone()
                    };
                    let base = ti.read(cx).text().to_string();
                    (ti, base)
                };
                window.focus(&target_input.focus_handle(cx));

                let already_warm = EloquentGpuEngine::global().is_loaded();
                let live_stop = Arc::new(AtomicBool::new(false));
                let session = Arc::new(std::sync::Mutex::new(LiveVoiceSession {
                    base_text,
                    committed_text: String::new(),
                    partial_text: String::new(),
                    committed_offset: 0,
                    last_transcribed_total: 0,
                    gpu_ready: already_warm,
                    pass_inflight: false,
                }));

                if let AppScreen::Workspace(w) = &mut self.screen {
                    w.voice_recorder = Some(recorder.clone());
                    w.voice_target_is_chat_tab = for_chat_tab;
                    w.voice_live_stop = Some(live_stop.clone());
                    w.voice_live_session = Some(session.clone());
                    w.voice_state = VoiceInputState::Recording {
                        elapsed_secs: 0.0,
                        level: 0.0,
                        gpu_ready: already_warm,
                        live_transcribing: false,
                        paused: false,
                    };
                }

                // Live rolling GPU transcription loop (prewarms first, then streams utterances live).
                let rec_live = recorder.clone();
                let stop_live = live_stop.clone();
                let sess_live = session.clone();
                let live_task = cx.spawn(async move |this, cx| {
                    if !already_warm {
                        let prewarm = cx
                            .background_executor()
                            .spawn(async move { EloquentGpuEngine::global().prewarm_gpu() })
                            .await;
                        match prewarm {
                            Ok(()) => {
                                if let Ok(mut s) = sess_live.lock() {
                                    s.gpu_ready = true;
                                }
                            }
                            Err(e) => {
                                let _ = this.update(cx, |this, cx| {
                                    let mut show_err = false;
                                    if let AppScreen::Workspace(w) = &mut this.screen {
                                        w._voice_live_task = None;
                                        if let Some(rec) = w.voice_recorder.take() {
                                            rec.cancel();
                                            w.voice_live_stop = None;
                                            w.voice_live_session = None;
                                            w._voice_poll_task = None;
                                            w.voice_state = VoiceInputState::Idle;
                                            show_err = true;
                                        }
                                    }
                                    if show_err {
                                        this.show_toast(
                                            format!("Eloquent GPU init failed: {e}"),
                                            cx,
                                        );
                                    }
                                });
                                return;
                            }
                        }
                    }

                    loop {
                        // Sleep ~850ms in short slices so Stop reacts promptly.
                        for _ in 0..6 {
                            if stop_live.load(Ordering::Acquire) {
                                return;
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(140))
                                .await;
                        }
                        if stop_live.load(Ordering::Acquire) {
                            return;
                        }
                        if rec_live.is_paused() {
                            continue;
                        }

                        let (committed_offset, last_total, has_partial) = {
                            let Ok(s) = sess_live.lock() else {
                                return;
                            };
                            (
                                s.committed_offset,
                                s.last_transcribed_total,
                                !s.partial_text.is_empty(),
                            )
                        };

                        let (window_samples, total_samples) =
                            rec_live.snapshot_from(committed_offset);
                        if window_samples.len() < 9_600 || total_samples < last_total + 5_600 {
                            continue;
                        }
                        if !has_speech_energy(&window_samples, 0.008) {
                            continue;
                        }
                        let new_rel_start = last_total.saturating_sub(committed_offset);
                        if has_partial
                            && new_rel_start < window_samples.len()
                            && !has_speech_energy(&window_samples[new_rel_start..], 0.007)
                        {
                            continue;
                        }

                        if let Ok(mut s) = sess_live.lock() {
                            s.pass_inflight = true;
                        }
                        let wav = encode_pcm16_wav(&window_samples, 16_000);
                        let res = cx
                            .background_executor()
                            .spawn(async move {
                                EloquentGpuEngine::global().transcribe_wav_gpu(wav)
                            })
                            .await;
                        if let Ok(mut s) = sess_live.lock() {
                            s.pass_inflight = false;
                        }
                        if stop_live.load(Ordering::Acquire) {
                            return;
                        }
                        if rec_live.is_paused() {
                            continue;
                        }

                        if let Ok(raw_text) = res {
                            let trimmed = raw_text.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            let should_commit = window_samples.len() >= 16_000 * 14
                                || (window_samples.len() >= 16_000 * 4
                                    && trailing_silence_secs(&window_samples, 16_000, 0.006) >= 1.1);
                            let live_combined = {
                                let Ok(mut s) = sess_live.lock() else {
                                    return;
                                };
                                s.last_transcribed_total = total_samples;
                                if should_commit {
                                    if !s.committed_text.is_empty() {
                                        s.committed_text.push(' ');
                                    }
                                    s.committed_text.push_str(trimmed);
                                    s.partial_text.clear();
                                    s.committed_offset = total_samples;
                                } else {
                                    s.partial_text = trimmed.to_string();
                                }
                                compose_live_dictation(
                                    &s.base_text,
                                    &s.committed_text,
                                    &s.partial_text,
                                )
                            };

                            let _ = this.update(cx, |this, cx| {
                                if stop_live.load(Ordering::Acquire) {
                                    return;
                                }
                                if let AppScreen::Workspace(w) = &this.screen {
                                    let ti = if for_chat_tab {
                                        w.chat_tab_input.clone()
                                    } else {
                                        w.dock_input.clone()
                                    };
                                    ti.update(cx, |ti, cx| ti.set_text(live_combined, cx));
                                }
                                cx.notify();
                            });
                        }
                    }
                });

                // 120ms UI poll for live elapsed timer, GPU-ready status, and mic RMS bar.
                let poll_sess = session.clone();
                let poll_task = cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(120))
                            .await;
                        let (gpu_ready, live_transcribing) = poll_sess
                            .lock()
                            .map(|s| (s.gpu_ready, s.pass_inflight))
                            .unwrap_or((false, false));
                        let keep_going = this
                            .update(cx, |this, cx| {
                                let AppScreen::Workspace(w) = &mut this.screen else {
                                    return false;
                                };
                                if let Some(rec) = &w.voice_recorder {
                                    w.voice_state = VoiceInputState::Recording {
                                        elapsed_secs: rec.elapsed_secs(),
                                        level: rec.level(),
                                        gpu_ready,
                                        live_transcribing,
                                        paused: rec.is_paused(),
                                    };
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                });

                if let AppScreen::Workspace(w) = &mut self.screen {
                    w._voice_live_task = Some(live_task);
                    w._voice_poll_task = Some(poll_task);
                }
                cx.notify();
            }
        }
    }

    pub fn toggle_voice_pause(&mut self, cx: &mut Context<Self>) {
        use crate::components::ai_dock::VoiceInputState;
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let Some(rec) = w.voice_recorder.as_ref() else {
            return;
        };
        let paused = rec.toggle_pause();
        if let VoiceInputState::Recording {
            elapsed_secs,
            gpu_ready,
            live_transcribing,
            ..
        } = w.voice_state
        {
            w.voice_state = VoiceInputState::Recording {
                elapsed_secs,
                level: if paused { 0.0 } else { rec.level() },
                gpu_ready,
                live_transcribing,
                paused,
            };
        }
        cx.notify();
    }

    #[allow(dead_code)]
    pub fn cancel_voice_dictation(&mut self, cx: &mut Context<Self>) {
        use std::sync::atomic::Ordering;
        use crate::components::ai_dock::VoiceInputState;
        let (target_input, restore_text) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            if let Some(flag) = w.voice_live_stop.take() {
                flag.store(true, Ordering::Release);
            }
            let base = w
                .voice_live_session
                .take()
                .and_then(|s| s.lock().ok().map(|g| g.base_text.clone()));
            w._voice_live_task = None;
            w._voice_poll_task = None;
            if let Some(rec) = w.voice_recorder.take() {
                rec.cancel();
            }
            w.voice_state = VoiceInputState::Idle;
            let ti = if w.voice_target_is_chat_tab {
                w.chat_tab_input.clone()
            } else {
                w.dock_input.clone()
            };
            (ti, base)
        };
        if let Some(text) = restore_text {
            target_input.update(cx, |ti, cx| ti.set_text(text, cx));
        }
        cx.notify();
    }

    pub fn run_ai_debug_test_stream(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let model = self.settings.resolved_ai_model();
        let base_url = self.settings.resolved_ai_base_url();
        let api_key = match self.storage.secure_store().get_api_key(provider) {
            Ok(k) => k,
            Err(e) => {
                self.show_toast(format!("Could not read API key: {e}"), cx);
                return;
            }
        };
        if provider.requires_api_key() && api_key.is_none() {
            self.show_toast("Configure an API key in Settings -> Models first", cx);
            return;
        }
        let (project_id, reasoning_level, started_at, cancel_token, trace) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            if w.ai_debug_test_busy {
                return;
            }
            let started_at = Instant::now();
            let cancel_token = AiCancelToken::new();
            let trace_id = next_ai_trace_id();
            let trace = Arc::new(std::sync::Mutex::new(AiDebugTrace::new(
                trace_id,
                "Debug Test",
                provider,
                model.clone(),
                "",
                "HTTP/2",
                w.ai_reasoning_level,
                true,
                "Reply with a single short sentence confirming streaming works.",
                0,
                "",
            )));
            w.ai_debug_traces.insert(0, trace.clone());
            w.ai_debug_traces.truncate(12);
            w.ai_debug_selected_id = Some(trace_id);
            w.ai_debug_test_busy = true;
            w.ai_request_started_at = Some(started_at);
            w.ai_cancel_token = Some(cancel_token.clone());
            (
                w.project.summary.id.clone(),
                w.ai_reasoning_level,
                started_at,
                cancel_token,
                trace,
            )
        };
        cx.notify();

        let req = AiChatRequest {
            provider,
            base_url,
            api_key,
            model,
            temperature: 0.2,
            max_tokens: None,
            system_prompt: String::new(),
            document_context: None,
            history: vec![(
                ChatRole::User,
                "Reply with a single short sentence confirming streaming works.".to_string(),
            )],
            reasoning_level,
            attachments: Vec::new(),
        };
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_bg = done.clone();
        let cancel_bg = cancel_token.clone();
        let trace_bg = trace.clone();
        let bg = cx.background_executor().spawn(async move {
            let res = send_ai_chat_streaming_traced(
                &req,
                Some(&cancel_bg),
                Some(&trace_bg),
                false,
                &mut |_, _| {},
            );
            done_bg.store(true, std::sync::atomic::Ordering::SeqCst);
            res
        });
        let poll_pid = project_id.clone();
        let poll_done = done.clone();
        let _poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if poll_done.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                let ok = this.update(cx, |this, cx| {
                    let AppScreen::Workspace(w) = &mut this.screen else {
                        return false;
                    };
                    if w.project.summary.id != poll_pid || !w.ai_debug_test_busy {
                        return false;
                    }
                    cx.notify();
                    true
                });
                if !matches!(ok, Ok(true)) {
                    break;
                }
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let _keep_poll = _poll;
            let res = bg.await;
            let _ = this.update(cx, |this, cx| {
                let AppScreen::Workspace(w) = &mut this.screen else {
                    return;
                };
                if w.project.summary.id != project_id {
                    return;
                }
                w.ai_debug_test_busy = false;
                w.ai_request_started_at = None;
                w.ai_cancel_token = None;
                w._ai_debug_task = None;
                let elapsed = started_at.elapsed().as_millis();
                match res {
                    Ok(txt) => this.show_toast(
                        format!("Stream test OK in {}ms ({} chars)", elapsed, txt.len()),
                        cx,
                    ),
                    Err(e) => {
                        if !cancel_token.is_cancelled() {
                            this.show_toast(format!("Stream test failed: {e}"), cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._ai_debug_task = Some(task);
        }
    }

    pub fn run_ai_debug_benchmark_models(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let base_url = self.settings.resolved_ai_base_url();
        let api_key = match self.storage.secure_store().get_api_key(provider) {
            Ok(k) => k,
            Err(e) => {
                self.show_toast(format!("Could not read API key: {e}"), cx);
                return;
            }
        };
        if provider.requires_api_key() && api_key.is_none() {
            self.show_toast("Configure an API key in Settings -> Models first", cx);
            return;
        }
        let candidates: Vec<String> = {
            let mut list = vec![self.settings.resolved_ai_model()];
            if let Some(disc) = self.settings_discovered_models.get(&provider) {
                for m in disc {
                    let l = m.id.to_ascii_lowercase();
                    if (l.contains("flash") || l.contains("mini") || l.contains("haiku"))
                        && !list.contains(&m.id)
                    {
                        list.push(m.id.clone());
                    }
                    if list.len() >= 5 {
                        break;
                    }
                }
            } else {
                let fallback: &[&str] = match provider {
                    AiProvider::Gemini => &[
                        "gemini-3.5-flash-lite",
                        "gemini-3.5-flash",
                        "gemini-3.6-flash",
                        "gemini-flash-lite-latest",
                    ],
                    AiProvider::OpenAiCompatible => &["gpt-4o-mini", "gpt-4.1-mini", "gpt-4o"],
                    AiProvider::Anthropic => &["claude-3-5-haiku-latest", "claude-sonnet-4-20250514"],
                    AiProvider::Ollama => &["llama3.2"],
                };
                for f in fallback {
                    let s = (*f).to_string();
                    if !list.contains(&s) {
                        list.push(s);
                    }
                    if list.len() >= 5 {
                        break;
                    }
                }
            }
            list
        };
        let project_id = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            if w.ai_debug_benchmark_busy {
                return;
            }
            w.ai_debug_benchmark_busy = true;
            w.ai_debug_benchmarks.clear();
            w.project.summary.id.clone()
        };
        cx.notify();

        let (tx, rx) = std::sync::mpsc::channel::<AiModelBenchmarkRow>();
        cx.background_executor()
            .spawn(async move {
                // Also try discovering live models if list was small.
                let mut probe_list = candidates;
                if probe_list.len() < 4
                    && let Ok(found) =
                        fetch_available_models(provider, &base_url, api_key.as_deref())
                {
                    for m in found {
                        let l = m.id.to_ascii_lowercase();
                        if (l.contains("flash") || l.contains("mini") || l.contains("haiku"))
                            && !probe_list.contains(&m.id)
                        {
                            probe_list.push(m.id);
                        }
                        if probe_list.len() >= 5 {
                            break;
                        }
                    }
                }
                for m in probe_list {
                    let row = probe_model_stream_benchmark(
                        provider,
                        &base_url,
                        api_key.as_deref(),
                        &m,
                        false,
                    );
                    if tx.send(row).is_err() {
                        break;
                    }
                }
            })
            .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let mut batch = Vec::new();
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(row) => batch.push(row),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                let ok = this.update(cx, |this, cx| {
                    let AppScreen::Workspace(w) = &mut this.screen else {
                        return false;
                    };
                    if w.project.summary.id != project_id {
                        return false;
                    }
                    let mut changed = !batch.is_empty();
                    w.ai_debug_benchmarks.extend(batch);
                    if disconnected {
                        w.ai_debug_benchmark_busy = false;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                    !disconnected
                });
                if !matches!(ok, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn enter_inline_ai_diff(
        &mut self,
        target_file: &str,
        prompt: &str,
        original_snapshot: &str,
        base_revision: u64,
        raw_response: &str,
        source_chat_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (latest_text, active_is_target) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return false;
            };
            let active_is_target = matches!(
                w.open_tabs.get(w.active_tab),
                Some(OpenTab::File(f)) if f == target_file
            );
            let latest = if w.edit_revision != base_revision {
                if active_is_target {
                    let t = w.editor.read(cx).text().to_string();
                    w.file_buffers.insert(target_file.to_string(), t.clone());
                    t
                } else {
                    w.file_buffers
                        .get(target_file)
                        .cloned()
                        .unwrap_or_else(|| original_snapshot.to_string())
                }
            } else {
                original_snapshot.to_string()
            };
            (latest, active_is_target)
        };

        let parsed = parse_ai_latex_edit_response(&latest_text, raw_response);
        let Some(proposed) = parsed.updated_latex else {
            return false;
        };
        let norm_latest = latest_text.replace("\r\n", "\n");
        let norm_proposed = proposed.replace("\r\n", "\n");
        if norm_proposed == norm_latest {
            return false;
        }
        let hunks = compute_diff_hunks(&norm_latest, &norm_proposed);
        if hunks.is_empty() {
            return false;
        }
        let total_hunks = hunks.len();

        let should_compile = if let AppScreen::Workspace(w) = &mut self.screen {
            let tab_idx = if let Some(idx) = w
                .open_tabs
                .iter()
                .position(|t| matches!(t, OpenTab::File(f) if f == target_file))
            {
                idx
            } else {
                w.open_tabs.push(OpenTab::File(target_file.to_string()));
                w.open_tabs.len() - 1
            };
            let switching_tab = !active_is_target;
            w.active_tab = tab_idx;
            w.file_buffers
                .insert(target_file.to_string(), norm_proposed.clone());
            refresh_live_diagnostics_for_file(w, target_file, &norm_proposed);
            w.outline = parse_outline(&norm_proposed);
            w.stats = compute_stats(&norm_proposed);
            w.ai_dock_status = None;
            w.pending_ai_diff = Some(PendingAiDiff {
                file_name: target_file.to_string(),
                prompt: prompt.to_string(),
                summary: parsed.summary,
                raw_response: raw_response.to_string(),
                original_text: norm_latest.clone(),
                hunks: hunks.clone(),
                total_hunks,
                accepted_added: 0,
                accepted_removed: 0,
                rejected_hunks: 0,
                source_chat_id,
            });
            w.editor.update(cx, |ed, cx| {
                if switching_tab {
                    ed.set_text(&norm_proposed, cx);
                } else {
                    ed.replace_text_preserving_view(&norm_proposed, true, false, cx);
                }
                ed.set_inline_diff(hunks, cx);
            });
            target_file.ends_with(".tex") || target_file == w.project.summary.active_main_file
        } else {
            false
        };

        if should_compile {
            self.trigger_workspace_live_compile(cx);
        }
        true
    }

    fn ensure_diff_file_active(&mut self, file_name: &str, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let active_is_target = matches!(
            w.open_tabs.get(w.active_tab),
            Some(OpenTab::File(f)) if f == file_name
        );
        if active_is_target {
            return;
        }
        if let Some(OpenTab::File(cur_f)) = w.open_tabs.get(w.active_tab).cloned()
            && !is_image_file(&cur_f)
        {
            let cur_text = w.editor.read(cx).text().to_string();
            w.file_buffers.insert(cur_f.clone(), cur_text.clone());
            let _ = self
                .storage
                .save_file_text(&w.project.summary.id, &cur_f, &cur_text);
        }
        if let Some(idx) = w
            .open_tabs
            .iter()
            .position(|t| matches!(t, OpenTab::File(f) if f == file_name))
        {
            w.active_tab = idx;
        } else {
            w.open_tabs.push(OpenTab::File(file_name.to_string()));
            w.active_tab = w.open_tabs.len() - 1;
        }
        let target_text = w.file_buffers.get(file_name).cloned().unwrap_or_default();
        let pending_hunks = w
            .pending_ai_diff
            .as_ref()
            .filter(|d| d.file_name == file_name && !d.hunks.is_empty())
            .map(|d| d.hunks.clone());
        w.editor.update(cx, |ed, cx| {
            ed.set_text(&target_text, cx);
            if let Some(hunks) = pending_hunks {
                ed.set_inline_diff(hunks, cx);
            } else {
                ed.clear_inline_diff(cx);
            }
        });
        w.outline = parse_outline(&target_text);
        w.stats = compute_stats(&target_text);
    }

    fn trigger_workspace_live_compile(&mut self, cx: &mut Context<Self>) {
        let should_dispatch = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            w._preview_idle_task = None;
            w._preview_render_task = None;
            w.preview_render_inflight = None;
            if !w.live_compile_inflight {
                w.live_compile_inflight = true;
                w.live_compile_pending = false;
                true
            } else {
                w.live_compile_pending = true;
                false
            }
        };
        if should_dispatch {
            self.dispatch_live_compile_and_render(cx);
        }
    }

    pub fn navigate_diff_hunk(&mut self, delta: isize, cx: &mut Context<Self>) {
        let target_file = match &self.screen {
            AppScreen::Workspace(w) => w.pending_ai_diff.as_ref().map(|d| d.file_name.clone()),
            _ => None,
        };
        let Some(file_name) = target_file else {
            return;
        };
        self.ensure_diff_file_active(&file_name, cx);
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.editor.update(cx, |ed, cx| {
                let _ = ed.navigate_hunk(delta, cx);
            });
        }
        cx.notify();
    }

    pub fn accept_diff_hunk(&mut self, hunk_id: usize, cx: &mut Context<Self>) {
        let (finished, should_compile) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let Some(diff) = w.pending_ai_diff.as_mut() else {
                return;
            };
            if let Some(h) = diff.hunks.iter().find(|h| h.id == hunk_id) {
                diff.accepted_added += h.added_lines.len();
                diff.accepted_removed += h.removed_lines.len();
            } else {
                return;
            }
            let diff_file = diff.file_name.clone();
            let remaining = accept_hunk_in_hunks(&diff.hunks, hunk_id);
            diff.hunks = remaining.clone();
            let finished = if diff.hunks.is_empty() {
                w.pending_ai_diff.take()
            } else {
                None
            };
            let cur_text = w
                .file_buffers
                .get(&diff_file)
                .cloned()
                .unwrap_or_else(|| w.editor.read(cx).text().to_string());
            refresh_live_diagnostics_for_file(w, &diff_file, &cur_text);
            let is_tex =
                diff_file.ends_with(".tex") || diff_file == w.project.summary.active_main_file;
            w.editor.update(cx, |ed, cx| {
                if remaining.is_empty() {
                    ed.clear_inline_diff(cx);
                } else {
                    ed.set_inline_diff(remaining, cx);
                }
            });
            (finished, is_tex)
        };

        if should_compile {
            self.trigger_workspace_live_compile(cx);
        }

        if let Some(diff) = finished {
            self.save_active_buffer(cx);
            let accepted_any = diff.accepted_added > 0 || diff.accepted_removed > 0 || diff.rejected_hunks == 0;
            let log_entry = format_change_log_message(
                &diff.file_name,
                accepted_any,
                diff.accepted_added,
                diff.accepted_removed,
                &diff.summary,
            );
            self.record_change_log_entry(
                diff.source_chat_id.as_deref(),
                &diff.prompt,
                &log_entry,
            );
            self.show_toast(
                format!(
                    "Finished reviewing {} (+{} / -{})",
                    diff.file_name, diff.accepted_added, diff.accepted_removed
                ),
                cx,
            );
        }
        cx.notify();
    }

    pub fn reject_diff_hunk(&mut self, hunk_id: usize, cx: &mut Context<Self>) {
        let target_file = match &self.screen {
            AppScreen::Workspace(w) => w.pending_ai_diff.as_ref().map(|d| d.file_name.clone()),
            _ => None,
        };
        let Some(file_name) = target_file else {
            return;
        };
        self.ensure_diff_file_active(&file_name, cx);

        let (finished, should_compile) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let Some(diff) = w.pending_ai_diff.as_mut() else {
                return;
            };
            let cur_text = w.editor.read(cx).text().to_string();
            let Some((reverted, remaining)) = reject_hunk_in_text(&cur_text, &diff.hunks, hunk_id)
            else {
                return;
            };
            diff.rejected_hunks += 1;
            diff.hunks = remaining.clone();
            let done = if diff.hunks.is_empty() {
                w.pending_ai_diff.take()
            } else {
                None
            };
            w.file_buffers.insert(file_name.clone(), reverted.clone());
            refresh_live_diagnostics_for_file(w, &file_name, &reverted);
            w.outline = parse_outline(&reverted);
            w.stats = compute_stats(&reverted);
            w.edit_revision = w.edit_revision.wrapping_add(1);
            w.editor.update(cx, |ed, cx| {
                ed.replace_text_preserving_view(&reverted, false, false, cx);
                if remaining.is_empty() {
                    ed.clear_inline_diff(cx);
                } else {
                    ed.set_inline_diff(remaining, cx);
                }
            });
            let is_tex = file_name.ends_with(".tex") || file_name == w.project.summary.active_main_file;
            (done, is_tex)
        };

        if should_compile {
            self.trigger_workspace_live_compile(cx);
        }

        if let Some(diff) = finished {
            self.save_active_buffer(cx);
            let accepted_any = diff.accepted_added > 0 || diff.accepted_removed > 0;
            let log_entry = format_change_log_message(
                &diff.file_name,
                accepted_any,
                diff.accepted_added,
                diff.accepted_removed,
                &diff.summary,
            );
            self.record_change_log_entry(
                diff.source_chat_id.as_deref(),
                &diff.prompt,
                &log_entry,
            );
            let msg = if accepted_any {
                format!(
                    "Finished reviewing {} (+{} / -{}, {} rejected)",
                    diff.file_name, diff.accepted_added, diff.accepted_removed, diff.rejected_hunks
                )
            } else {
                "Discarded proposed changes".to_string()
            };
            self.show_toast(msg, cx);
        }
        cx.notify();
    }

    pub fn accept_pending_ai_diff(&mut self, cx: &mut Context<Self>) {
        let target_file = match &self.screen {
            AppScreen::Workspace(w) => w.pending_ai_diff.as_ref().map(|d| d.file_name.clone()),
            _ => None,
        };
        let Some(file_name) = target_file else {
            return;
        };
        self.ensure_diff_file_active(&file_name, cx);

        let (diff, should_compile) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let Some(mut d) = w.pending_ai_diff.take() else {
                return;
            };
            d.accepted_added += d.pending_added_lines();
            d.accepted_removed += d.pending_removed_lines();
            d.hunks.clear();
            let cur_text = w.editor.read(cx).text().to_string();
            w.file_buffers.insert(file_name.clone(), cur_text.clone());
            refresh_live_diagnostics_for_file(w, &file_name, &cur_text);
            let is_tex =
                file_name.ends_with(".tex") || file_name == w.project.summary.active_main_file;
            w.editor.update(cx, |ed, cx| {
                ed.clear_inline_diff(cx);
            });
            w.ai_dock_status = None;
            (d, is_tex)
        };

        if should_compile {
            self.trigger_workspace_live_compile(cx);
        }

        self.save_active_buffer(cx);
        let log_entry = format_change_log_message(
            &diff.file_name,
            true,
            diff.accepted_added,
            diff.accepted_removed,
            &diff.summary,
        );
        self.record_change_log_entry(
            diff.source_chat_id.as_deref(),
            &diff.prompt,
            &log_entry,
        );
        self.show_toast(
            format!(
                "Applied changes to {} (+{} / -{})",
                diff.file_name, diff.accepted_added, diff.accepted_removed
            ),
            cx,
        );
        cx.notify();
    }

    pub fn reject_pending_ai_diff(&mut self, cx: &mut Context<Self>) {
        let target_file = match &self.screen {
            AppScreen::Workspace(w) => w.pending_ai_diff.as_ref().map(|d| d.file_name.clone()),
            _ => None,
        };
        let Some(file_name) = target_file else {
            return;
        };
        self.ensure_diff_file_active(&file_name, cx);

        let (diff, should_compile) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let Some(mut d) = w.pending_ai_diff.take() else {
                return;
            };
            let cur_text = w.editor.read(cx).text().to_string();
            let reverted = reject_all_remaining_hunks(&cur_text, &d.hunks);
            d.rejected_hunks += d.hunks.len();
            d.hunks.clear();
            w.file_buffers.insert(file_name.clone(), reverted.clone());
            refresh_live_diagnostics_for_file(w, &file_name, &reverted);
            w.outline = parse_outline(&reverted);
            w.stats = compute_stats(&reverted);
            w.edit_revision = w.edit_revision.wrapping_add(1);
            w.editor.update(cx, |ed, cx| {
                ed.replace_text_preserving_view(&reverted, false, false, cx);
                ed.clear_inline_diff(cx);
            });
            w.ai_dock_status = None;
            let is_tex = file_name.ends_with(".tex") || file_name == w.project.summary.active_main_file;
            (d, is_tex)
        };

        self.save_active_buffer(cx);
        if should_compile {
            self.trigger_workspace_live_compile(cx);
        }
        let accepted_any = diff.accepted_added > 0 || diff.accepted_removed > 0;
        let log_entry = format_change_log_message(
            &diff.file_name,
            accepted_any,
            diff.accepted_added,
            diff.accepted_removed,
            &diff.summary,
        );
        self.record_change_log_entry(
            diff.source_chat_id.as_deref(),
            &diff.prompt,
            &log_entry,
        );
        let msg = if accepted_any {
            format!(
                "Kept accepted hunks in {} (+{} / -{}, rejected rest)",
                diff.file_name, diff.accepted_added, diff.accepted_removed
            )
        } else {
            "Discarded proposed changes".to_string()
        };
        self.show_toast(msg, cx);
        cx.notify();
    }

    pub fn dismiss_ai_dock_status(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.ai_dock_status = None;
        }
        cx.notify();
    }

    pub fn submit_active_chat_tab(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        let prompt = match &self.screen {
            AppScreen::Workspace(w) => w.chat_tab_input.read(cx).text().trim().to_string(),
            _ => return,
        };
        if prompt.is_empty() {
            return;
        }
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.chat_tab_input.update(cx, |ti, cx| ti.clear(cx));
        }
        self.send_chat_message(chat_id, &prompt, cx);
    }

    pub fn send_chat_message(&mut self, chat_id: &str, prompt: &str, cx: &mut Context<Self>) {
        let is_busy = match &self.screen {
            AppScreen::Workspace(w) => w.ai_pending_chat_id.is_some(),
            _ => return,
        };
        if is_busy {
            self.show_toast("Please wait for the current AI reply to finish", cx);
            return;
        }
        if let AppScreen::Workspace(w) = &mut self.screen {
            if let Some(thread) = w.project.meta.chats.iter_mut().find(|c| c.id == chat_id) {
                if thread.messages.is_empty() {
                    let short: String = prompt.chars().take(24).collect();
                    if !short.is_empty() {
                        thread.title = short;
                    }
                }
                thread.messages.push(ChatMessage {
                    role: ChatRole::User,
                    content: prompt.to_string(),
                    timestamp: Utc::now(),
                });
                let _ = self
                    .storage
                    .save_project_meta(&w.project.summary.id, &w.project.meta);
            }
        }
        cx.notify();
        self.dispatch_ai_reply(chat_id.to_string(), cx);
    }

    fn dispatch_ai_reply(&mut self, chat_id: String, cx: &mut Context<Self>) {
        let provider = self.settings.ai_provider;
        let base_url = self.settings.resolved_ai_base_url();
        let model = self.settings.resolved_ai_model();
        if model.is_empty() {
            if let AppScreen::Workspace(w) = &mut self.screen
                && let Some(thread) = w.project.meta.chats.iter_mut().find(|c| c.id == chat_id)
            {
                thread.messages.push(ChatMessage {
                    role: ChatRole::Assistant,
                    content: "No AI model is selected yet. Open Settings -> Models in the left sidebar to fetch and select a model.".to_string(),
                    timestamp: Utc::now(),
                });
                let _ = self
                    .storage
                    .save_project_meta(&w.project.summary.id, &w.project.meta);
            }
            cx.notify();
            return;
        }

        let api_key = match self.storage.secure_store().get_api_key(provider) {
            Ok(Some(k)) => {
                self.ai_configured = true;
                Some(k)
            }
            Ok(None) => {
                self.ai_configured = !provider.requires_api_key();
                if provider.requires_api_key() {
                    if let AppScreen::Workspace(w) = &mut self.screen
                        && let Some(thread) =
                            w.project.meta.chats.iter_mut().find(|c| c.id == chat_id)
                    {
                        thread.messages.push(ChatMessage {
                            role: ChatRole::Assistant,
                            content: format!(
                                "No API key is configured for {}. Open Settings -> Models in the left sidebar to configure your model and credentials.",
                                provider.label()
                            ),
                            timestamp: Utc::now(),
                        });
                        let _ = self
                            .storage
                            .save_project_meta(&w.project.summary.id, &w.project.meta);
                    }
                    cx.notify();
                    return;
                }
                None
            }
            Err(e) => {
                if let AppScreen::Workspace(w) = &mut self.screen
                    && let Some(thread) =
                        w.project.meta.chats.iter_mut().find(|c| c.id == chat_id)
                {
                    thread.messages.push(ChatMessage {
                        role: ChatRole::Assistant,
                        content: format!(
                            "Could not unlock saved credentials: {e}. Re-enter your API key in Settings -> Models."
                        ),
                        timestamp: Utc::now(),
                    });
                    let _ = self
                        .storage
                        .save_project_meta(&w.project.summary.id, &w.project.meta);
                }
                cx.notify();
                return;
            }
        };

        let settings = self.settings.clone();
        let (
            project_id,
            target_file,
            original_text,
            base_revision,
            last_prompt,
            request,
            started_at,
            cancel_token,
            trace,
        ) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let Some(thread) = w.project.meta.chats.iter().find(|c| c.id == chat_id) else {
                return;
            };
            let history: Vec<(ChatRole, String)> = thread
                .messages
                .iter()
                .map(|m| (m.role, m.content.clone()))
                .collect();
            let last_prompt = thread
                .messages
                .iter()
                .rev()
                .find(|m| m.role == ChatRole::User)
                .map(|m| m.content.clone())
                .unwrap_or_default();

            let target_file = Self::resolve_target_tex_file(w, &self.storage);
            let source = w
                .file_buffers
                .get(&target_file)
                .cloned()
                .unwrap_or_else(|| w.editor.read(cx).text().to_string());
            let diags = if settings.effective_show_diagnostics() && w.ai_attach_diagnostics {
                w.compile_result
                    .diagnostics
                    .iter()
                    .map(|d| format!("{}:{} — {}", d.file, d.line, d.message))
                    .collect()
            } else {
                Vec::new()
            };
            let selection_context = w.editor.read(cx).selected_line_context();
            let document_context = if w.ai_attach_file
                || (settings.effective_show_diagnostics() && w.ai_attach_diagnostics)
                || selection_context.is_some()
            {
                Some(AiDocumentContext {
                    file_name: target_file.clone(),
                    latex_source: if w.ai_attach_file {
                        source.clone()
                    } else {
                        String::new()
                    },
                    diagnostics: diags,
                    selection_context,
                })
            } else {
                None
            };

            let started_at = Instant::now();
            let cancel_token = AiCancelToken::new();
            let trace_id = next_ai_trace_id();
            let trace = Arc::new(std::sync::Mutex::new(AiDebugTrace::new(
                trace_id,
                "Chat Tab",
                provider,
                model.clone(),
                "",
                "HTTP/2",
                w.ai_reasoning_level,
                true,
                &last_prompt,
                0,
                "",
            )));
            w.ai_debug_traces.insert(0, trace.clone());
            w.ai_debug_traces.truncate(12);
            w.ai_debug_selected_id = Some(trace_id);
            w.ai_pending_chat_id = Some(chat_id.clone());
            w.ai_request_started_at = Some(started_at);
            w.ai_cancel_token = Some(cancel_token.clone());
            w.ai_streaming_chat_preview.clear();
            let chat_ti = w.chat_tab_input.clone();
            chat_ti.update(cx, |ti, cx| ti.set_disabled(true, cx));
            let pid = w.project.summary.id.clone();
            let base_revision = w.edit_revision;
            let reasoning_level = w.ai_reasoning_level;
            let attachments = Self::load_ai_request_attachments(w);
            w.ai_attached_files.clear();
            let req = AiChatRequest {
                provider,
                base_url,
                api_key,
                model,
                temperature: settings.ai_temperature,
                max_tokens: settings.ai_max_tokens,
                system_prompt: settings.ai_system_prompt,
                document_context,
                history,
                reasoning_level,
                attachments,
            };
            (
                pid,
                target_file,
                source,
                base_revision,
                last_prompt,
                req,
                started_at,
                cancel_token,
                trace,
            )
        };

        cx.notify();

        let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_bg = done_flag.clone();
        let cancel_bg = cancel_token.clone();
        let trace_bg = trace.clone();
        let stream_buf = Arc::new(std::sync::Mutex::new(String::new()));
        let stream_bg = stream_buf.clone();
        let bg_req = cx.background_executor().spawn(async move {
            let res = send_ai_chat_streaming_traced(
                &request,
                Some(&cancel_bg),
                Some(&trace_bg),
                false,
                &mut |_, text| {
                    if let Ok(mut b) = stream_bg.lock() {
                        b.clear();
                        b.push_str(text);
                    }
                },
            );
            done_bg.store(true, std::sync::atomic::Ordering::SeqCst);
            res
        });

        let poll_pid = project_id.clone();
        let poll_cid = chat_id.clone();
        let poll_done = done_flag.clone();
        let poll_stream = stream_buf.clone();
        let _poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if poll_done.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                let snap = poll_stream.lock().ok().map(|b| b.clone()).unwrap_or_default();
                let ok = this.update(cx, |this, cx| {
                    let AppScreen::Workspace(w) = &mut this.screen else {
                        return false;
                    };
                    if w.project.summary.id != poll_pid
                        || w.ai_pending_chat_id.as_deref() != Some(poll_cid.as_str())
                    {
                        return false;
                    }
                    w.ai_streaming_chat_preview = snap;
                    cx.notify();
                    true
                });
                if !matches!(ok, Ok(true)) {
                    break;
                }
            }
        });

        let task = cx.spawn(async move |this, cx| {
            let _keep_poll = _poll;
            let res = bg_req.await;

            let _ = this.update(cx, |this, cx| {
                let AppScreen::Workspace(w) = &mut this.screen else {
                    return;
                };
                if w.project.summary.id != project_id {
                    return;
                }
                let cancelled = cancel_token.is_cancelled();
                if w.ai_pending_chat_id.as_deref() == Some(chat_id.as_str()) {
                    w.ai_pending_chat_id = None;
                    let chat_ti = w.chat_tab_input.clone();
                    chat_ti.update(cx, |ti, cx| ti.set_disabled(false, cx));
                }
                w.ai_request_started_at = None;
                w.ai_cancel_token = None;
                w.ai_streaming_chat_preview.clear();
                let _ = (started_at, &trace);
                if cancelled {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(raw) => {
                        let applied = this.enter_inline_ai_diff(
                            &target_file,
                            &last_prompt,
                            &original_text,
                            base_revision,
                            &raw,
                            Some(chat_id.clone()),
                            cx,
                        );
                        if !applied {
                            let parsed = parse_ai_latex_edit_response(&original_text, &raw);
                            let reply_text = parsed.reply_only.unwrap_or(parsed.summary);
                            if let AppScreen::Workspace(w) = &mut this.screen
                                && let Some(thread) =
                                    w.project.meta.chats.iter_mut().find(|c| c.id == chat_id)
                            {
                                thread.messages.push(ChatMessage {
                                    role: ChatRole::Assistant,
                                    content: reply_text,
                                    timestamp: Utc::now(),
                                });
                                let _ = this
                                    .storage
                                    .save_project_meta(&w.project.summary.id, &w.project.meta);
                            }
                        }
                    }
                    Err(e) => {
                        if let Some(thread) =
                            w.project.meta.chats.iter_mut().find(|c| c.id == chat_id)
                        {
                            thread.messages.push(ChatMessage {
                                role: ChatRole::Assistant,
                                content: format!("AI request failed: {e}"),
                                timestamp: Utc::now(),
                            });
                            let _ = this
                                .storage
                                .save_project_meta(&w.project.summary.id, &w.project.meta);
                        }
                    }
                }
                cx.notify();
            });
        });

        if let AppScreen::Workspace(w) = &mut self.screen {
            w._ai_chat_task = Some(task);
        }
    }

    pub fn open_new_file_input(
        &mut self,
        target_folder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.sidebar_open = true;
            w.sidebar_tab = SidebarTab::Files;
            if let Some(ref f) = target_folder {
                let mut cur = String::new();
                for seg in f.split('/') {
                    if !cur.is_empty() {
                        cur.push('/');
                    }
                    cur.push_str(seg);
                    w.expanded_folders.insert(cur.clone());
                }
            }
            let same_target = w.new_file_open && w.create_target_folder == target_folder;
            if same_target {
                w.new_file_open = false;
                w.create_target_folder = None;
            } else {
                w.new_folder_open = false;
                w.new_file_open = true;
                w.create_target_folder = target_folder;
                w.new_file_input.update(cx, |ti, cx| ti.clear(cx));
                window.focus(&w.new_file_input.focus_handle(cx));
            }
        }
        cx.notify();
    }

    pub fn open_new_folder_input(
        &mut self,
        target_folder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.sidebar_open = true;
            w.sidebar_tab = SidebarTab::Files;
            if let Some(ref f) = target_folder {
                let mut cur = String::new();
                for seg in f.split('/') {
                    if !cur.is_empty() {
                        cur.push('/');
                    }
                    cur.push_str(seg);
                    w.expanded_folders.insert(cur.clone());
                }
            }
            let same_target = w.new_folder_open && w.create_target_folder == target_folder;
            if same_target {
                w.new_folder_open = false;
                w.create_target_folder = None;
            } else {
                w.new_file_open = false;
                w.new_folder_open = true;
                w.create_target_folder = target_folder;
                w.new_folder_input.update(cx, |ti, cx| ti.clear(cx));
                window.focus(&w.new_folder_input.focus_handle(cx));
            }
        }
        cx.notify();
    }

    fn expand_folder_ancestors(expanded: &mut BTreeSet<String>, rel_path: &str, include_self: bool) {
        let mut parts: Vec<&str> = rel_path.split('/').collect();
        if !include_self && !parts.is_empty() {
            parts.pop();
        }
        let mut cur = String::new();
        for seg in parts {
            if seg.is_empty() {
                continue;
            }
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(seg);
            expanded.insert(cur.clone());
        }
    }

    pub fn create_workspace_file(&mut self, name: String, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            w.new_file_open = false;
            w.create_target_folder = None;
            cx.notify();
            return;
        }
        let rel_path = if trimmed.contains('/') || trimmed.contains('\\') {
            trimmed
        } else if let Some(ref folder) = w.create_target_folder {
            format!("{folder}/{trimmed}")
        } else {
            trimmed
        };
        match self.storage.create_file(&w.project.summary.id, &rel_path) {
            Ok(created) => {
                if let Ok(reloaded) = self.storage.load_project(&w.project.summary.id) {
                    w.project.files = reloaded.files;
                    w.project.folders = reloaded.folders;
                }
                Self::expand_folder_ancestors(&mut w.expanded_folders, &created, false);
                let active_tex = match w.open_tabs.get(w.active_tab) {
                    Some(OpenTab::File(f))
                        if *f == w.project.summary.active_main_file || f.ends_with(".tex") =>
                    {
                        f.clone()
                    }
                    _ => w.project.summary.active_main_file.clone(),
                };
                if let Some(tex_src) = w.file_buffers.get(&active_tex).cloned() {
                    refresh_live_diagnostics_for_file(w, &active_tex, &tex_src);
                }
                w.new_file_open = false;
                w.create_target_folder = None;
                w.new_file_input.update(cx, |ti, cx| ti.clear(cx));
                self.show_toast(format!("Created {created}"), cx);
            }
            Err(e) => self.show_toast(format!("Create file failed: {e}"), cx),
        }
        cx.notify();
    }

    pub fn create_workspace_folder(&mut self, name: String, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            w.new_folder_open = false;
            w.create_target_folder = None;
            cx.notify();
            return;
        }
        let rel_path = if trimmed.contains('/') || trimmed.contains('\\') {
            trimmed
        } else if let Some(ref folder) = w.create_target_folder {
            format!("{folder}/{trimmed}")
        } else {
            trimmed
        };
        match self.storage.create_folder(&w.project.summary.id, &rel_path) {
            Ok(created) => {
                if let Ok(reloaded) = self.storage.load_project(&w.project.summary.id) {
                    w.project.files = reloaded.files;
                    w.project.folders = reloaded.folders;
                }
                Self::expand_folder_ancestors(&mut w.expanded_folders, &created, true);
                w.new_folder_open = false;
                w.create_target_folder = None;
                w.new_folder_input.update(cx, |ti, cx| ti.clear(cx));
                self.show_toast(format!("Created folder {created}"), cx);
            }
            Err(e) => self.show_toast(format!("Create folder failed: {e}"), cx),
        }
        cx.notify();
    }

    fn apply_path_remap(
        w: &mut WorkspaceState,
        old_prefix: &str,
        new_prefix: &str,
        is_folder: bool,
    ) {
        for tab in &mut w.open_tabs {
            if let OpenTab::File(f) = tab
                && let Some(remapped) = remap_path_prefix(f, old_prefix, new_prefix, is_folder)
            {
                *f = remapped;
            }
        }
        let mut updated_buffers = BTreeMap::new();
        for (k, v) in std::mem::take(&mut w.file_buffers) {
            let new_k = remap_path_prefix(&k, old_prefix, new_prefix, is_folder).unwrap_or(k);
            updated_buffers.insert(new_k, v);
        }
        w.file_buffers = updated_buffers;
        if let Some(remapped_main) =
            remap_path_prefix(&w.project.summary.active_main_file, old_prefix, new_prefix, is_folder)
        {
            w.project.summary.active_main_file = remapped_main;
        }
        if let Some(dirty) = w.dirty_file.take() {
            w.dirty_file = Some(
                remap_path_prefix(&dirty, old_prefix, new_prefix, is_folder).unwrap_or(dirty),
            );
        }
        if let Some(diff) = &mut w.pending_ai_diff
            && let Some(remapped) =
                remap_path_prefix(&diff.file_name, old_prefix, new_prefix, is_folder)
        {
            diff.file_name = remapped;
        }
        if is_folder {
            let mut next_expanded = BTreeSet::new();
            for f in std::mem::take(&mut w.expanded_folders) {
                next_expanded.insert(
                    remap_path_prefix(&f, old_prefix, new_prefix, true).unwrap_or(f),
                );
            }
            w.expanded_folders = next_expanded;
        }
    }

    pub fn move_sidebar_item(
        &mut self,
        item: SidebarDragItem,
        dest_folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.save_active_buffer(cx);
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let pid = w.project.summary.id.clone();
        let (old_rel, is_folder, result) = match item {
            SidebarDragItem::File(src) => {
                let res = self.storage.move_file(&pid, &src, dest_folder.as_deref());
                (src, false, res)
            }
            SidebarDragItem::Folder(src) => {
                let res = self.storage.move_folder(&pid, &src, dest_folder.as_deref());
                (src, true, res)
            }
        };
        match result {
            Ok(new_rel) => {
                if new_rel == old_rel {
                    return;
                }
                Self::apply_path_remap(w, &old_rel, &new_rel, is_folder);
                let _ = self.storage.save_project_summary(&w.project.summary);
                if let Ok(reloaded) = self.storage.load_project(&pid) {
                    w.project.files = reloaded.files;
                    w.project.folders = reloaded.folders;
                }
                if let Some(ref dest) = dest_folder {
                    Self::expand_folder_ancestors(&mut w.expanded_folders, dest, true);
                }
                self.show_toast(
                    match dest_folder {
                        Some(ref d) => format!("Moved to {d}/"),
                        None => "Moved to project root".to_string(),
                    },
                    cx,
                );
            }
            Err(e) => self.show_toast(format!("Move failed: {e}"), cx),
        }
        cx.notify();
    }

    pub fn rename_sidebar_item(
        &mut self,
        old_rel: &str,
        is_folder: bool,
        new_name: &str,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.save_active_buffer(cx);
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let pid = w.project.summary.id.clone();
        match self.storage.rename_item(&pid, old_rel, new_name) {
            Ok(new_rel) => {
                if new_rel != old_rel {
                    Self::apply_path_remap(w, old_rel, &new_rel, is_folder);
                    let _ = self.storage.save_project_summary(&w.project.summary);
                    if let Ok(reloaded) = self.storage.load_project(&pid) {
                        w.project.files = reloaded.files;
                        w.project.folders = reloaded.folders;
                    }
                }
                self.show_toast(format!("Renamed to {new_rel}"), cx);
            }
            Err(e) => self.show_toast(format!("Rename failed: {e}"), cx),
        }
        cx.notify();
    }

    pub fn delete_sidebar_file(
        &mut self,
        file_rel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        let (pid, can_delete, tab_idx) = match &self.screen {
            AppScreen::Workspace(w) => (
                w.project.summary.id.clone(),
                w.project.files.len() > 1,
                w.open_tabs
                    .iter()
                    .position(|t| matches!(t, OpenTab::File(f) if f == file_rel)),
            ),
            _ => return,
        };
        if !can_delete {
            self.show_toast("Cannot delete the last file in the project", cx);
            return;
        }
        if let Err(e) = self.storage.delete_file(&pid, file_rel) {
            self.show_toast(format!("Delete failed: {e}"), cx);
            return;
        }
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.file_buffers.remove(file_rel);
            if let Ok(reloaded) = self.storage.load_project(&pid) {
                w.project.files = reloaded.files;
                w.project.folders = reloaded.folders;
            }
            if w.project.summary.active_main_file == file_rel
                && let Some(next_main) = w
                    .project
                    .files
                    .iter()
                    .find(|f| !is_image_file(f))
                    .cloned()
                    .or_else(|| w.project.files.first().cloned())
            {
                w.project.summary.active_main_file = next_main;
                let _ = self.storage.save_project_summary(&w.project.summary);
            }
            if let Some(idx) = tab_idx {
                if w.open_tabs.len() == 1 {
                    let replacement = w.project.summary.active_main_file.clone();
                    w.open_tabs[0] = OpenTab::File(replacement.clone());
                    w.active_tab = 0;
                    self.open_file_tab(&replacement, window, cx);
                } else {
                    self.close_tab(idx, window, cx);
                }
            }
        }
        self.show_toast(format!("Deleted {file_rel}"), cx);
        cx.notify();
    }

    pub fn delete_sidebar_folder(
        &mut self,
        folder_rel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        let prefix = format!("{folder_rel}/");
        let (pid, remaining_files) = match &self.screen {
            AppScreen::Workspace(w) => {
                let rem = w
                    .project
                    .files
                    .iter()
                    .filter(|f| !f.starts_with(&prefix))
                    .count();
                (w.project.summary.id.clone(), rem)
            }
            _ => return,
        };
        if remaining_files == 0 {
            self.show_toast("Cannot delete folder containing the last project file", cx);
            return;
        }
        if let Err(e) = self.storage.delete_folder(&pid, folder_rel) {
            self.show_toast(format!("Delete folder failed: {e}"), cx);
            return;
        }
        let mut need_open_file = None;
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.file_buffers.retain(|k, _| !k.starts_with(&prefix));
            w.expanded_folders
                .retain(|f| f != folder_rel && !f.starts_with(&prefix));
            w.open_tabs
                .retain(|t| !matches!(t, OpenTab::File(f) if f.starts_with(&prefix)));
            if let Ok(reloaded) = self.storage.load_project(&pid) {
                w.project.files = reloaded.files;
                w.project.folders = reloaded.folders;
            }
            if w.project.summary.active_main_file.starts_with(&prefix)
                && let Some(next_main) = w
                    .project
                    .files
                    .iter()
                    .find(|f| !is_image_file(f))
                    .cloned()
                    .or_else(|| w.project.files.first().cloned())
            {
                w.project.summary.active_main_file = next_main;
                let _ = self.storage.save_project_summary(&w.project.summary);
            }
            if w.open_tabs.is_empty() {
                let fallback = w.project.summary.active_main_file.clone();
                w.open_tabs.push(OpenTab::File(fallback.clone()));
                w.active_tab = 0;
                need_open_file = Some(fallback);
            } else if w.active_tab >= w.open_tabs.len() {
                w.active_tab = w.open_tabs.len() - 1;
                if let Some(OpenTab::File(f)) = w.open_tabs.get(w.active_tab).cloned() {
                    need_open_file = Some(f);
                }
            }
        }
        if let Some(f) = need_open_file {
            self.open_file_tab(&f, window, cx);
        }
        self.show_toast(format!("Deleted folder {folder_rel}"), cx);
        cx.notify();
    }

    pub fn jump_editor_to_line(
        &mut self,
        line_1based: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let main_file = match &self.screen {
            AppScreen::Workspace(w) => w.project.summary.active_main_file.clone(),
            _ => return,
        };
        self.open_file_tab(&main_file, window, cx);
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.editor.update(cx, |ed, cx| ed.jump_to_line(line_1based, cx));
            window.focus(&w.editor.focus_handle(cx));
        }
        cx.notify();
    }

    pub fn ensure_ats_report_computed(&mut self, cx: &mut Context<Self>) {
        let (pid, key, source, jd, pages) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            if w.tools_tab != ToolsTab::AtsScore {
                return;
            }
            let active_file = match w.open_tabs.get(w.active_tab) {
                Some(OpenTab::File(f)) if !is_image_file(f) => f.clone(),
                _ => w.project.summary.active_main_file.clone(),
            };
            let source = w.file_buffers.get(&active_file).cloned().unwrap_or_default();
            let jd = w.ats_jd_input.read(cx).text().to_string();
            let pages = w.cached_pages.len().max(1);
            let key = (w.compile_revision, jd.clone(), pages);
            if w.cached_ats_key == key && !w.ats_compute_inflight {
                return;
            }
            w.ats_compute_inflight = true;
            (w.project.summary.id.clone(), key, source, jd, pages)
        };
        let task = cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { crate::latex::ats::compute_ats_report(&source, &jd, pages) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let AppScreen::Workspace(w) = &mut this.screen
                    && w.project.summary.id == pid
                {
                    w.cached_ats_key = key;
                    w.cached_ats_report = report;
                    w.ats_compute_inflight = false;
                    cx.notify();
                }
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._ats_task = Some(task);
        }
    }

    pub fn run_compile(&mut self, cx: &mut Context<Self>) {
        self.save_active_buffer(cx);
        let (
            pid,
            main,
            source,
            existing_files,
            engine,
            engine_reason,
            page_size,
            rotation_deg,
            preview_layout,
            blur_config,
            desired_key,
            prev_snapshot,
            scroll_y,
            vp_h,
            win_w,
        ) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let main = w.project.summary.active_main_file.clone();
            let source = w.file_buffers.get(&main).cloned().unwrap_or_default();
            let (desired_key, _) = w.compute_preview_zoom_key(w.last_window_width, cx);
            let prev_snapshot = w.preview_render_cache.find_best_for_display(&desired_key);
            w._preview_idle_task = None;
            w._preview_render_task = None;
            w.preview_render_inflight = None;
            w.live_compile_inflight = true;
            w.live_compile_pending = false;
            let (engine, engine_reason) = resolve_effective_engine_for_file(
                &self.settings,
                &mut w.project.meta,
                &mut w.project.summary,
                &main,
                &source,
            );
            w.active_file_engine = engine;
            w.active_file_engine_reason = engine_reason.clone();
            let [_, vp_h_raw] = w.pdf_viewport_size.get();
            let scroll_y = w.pdf_scroll_y;
            let vp_h = if vp_h_raw > 20.0 { vp_h_raw } else { 800.0 };
            let win_w = w.last_window_width;
            (
                w.project.summary.id.clone(),
                main,
                source,
                w.project.files.clone(),
                engine,
                engine_reason,
                w.page_size,
                w.rotation_deg,
                w.preview_layout,
                w.preview_blur_config,
                desired_key,
                prev_snapshot,
                scroll_y,
                vp_h,
                win_w,
            )
        };
        let project_dir = self.storage.project_dir(&pid);
        let task = cx.spawn(async move |this, cx| {
            let (compile_result, pages, snapshot) = cx
                .background_executor()
                .spawn(async move {
                    let compile_result = compile_project_with_reason(
                        &project_dir,
                        &main,
                        &source,
                        &existing_files,
                        engine,
                        engine_reason,
                        true,
                    );
                    let pages = match preview_layout {
                        PreviewLayout::Continuous => Vec::new(),
                        PreviewLayout::Segmented => paginate_blocks(
                            &compile_result.doc.blocks,
                            &compile_result.doc.style,
                            page_size,
                            rotation_deg,
                        ),
                    };
                    let pages_for_render = match preview_layout {
                        PreviewLayout::Continuous => vec![compile_result.doc.blocks.clone()],
                        PreviewLayout::Segmented => {
                            if pages.is_empty() {
                                vec![Vec::new()]
                            } else {
                                pages.clone()
                            }
                        }
                    };
                    let (raw_pt_w, raw_pt_h) = page_size.dimensions_pt();
                    let (pt_w, pt_h) = if rotation_deg % 180 == 0 {
                        (raw_pt_w, raw_pt_h)
                    } else {
                        (raw_pt_h, raw_pt_w)
                    };
                    let est_h = (win_w.clamp(360.0, 820.0) * (pt_h / pt_w))
                        + if preview_layout == PreviewLayout::Segmented
                            && pages_for_render.len() > 1
                        {
                            24.0
                        } else {
                            0.0
                        };
                    let heights = vec![est_h; pages_for_render.len()];
                    let (vs, ve) = visible_page_range(&heights, scroll_y, vp_h, 20.0);
                    let cull_win = compute_cull_window(vs, ve, pages_for_render.len());
                    let snapshot = render_document_snapshot_windowed(
                        &project_dir,
                        &compile_result,
                        &pages_for_render,
                        desired_key,
                        &blur_config,
                        prev_snapshot.as_deref(),
                        false,
                        Some(cull_win),
                    );
                    (compile_result, pages, snapshot)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let mut label = None;
                if let AppScreen::Workspace(w) = &mut this.screen
                    && w.project.summary.id == pid
                {
                    label = Some(compile_result.engine_label.clone());
                    w.compile_result = compile_result;
                    w.compile_revision = w.compile_revision.wrapping_add(1);
                    let geometry_matches = w.page_size == page_size
                        && w.rotation_deg == rotation_deg
                        && w.preview_layout == preview_layout;
                    if geometry_matches {
                        w.cached_pages = pages;
                        w.cached_pages_key = PaginationCacheKey {
                            compile_revision: w.compile_revision,
                            page_size,
                            rotation_deg,
                            preview_layout,
                        };
                        let mut snap = snapshot;
                        snap.key.compile_revision = w.compile_revision;
                        w.preview_render_cache.insert(Arc::new(snap));
                    }
                    w.live_compile_inflight = false;
                }
                if let Some(l) = label {
                    this.show_toast(format!("Compiled with {l}"), cx);
                }
                this.maybe_download_missing_packages(cx);
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._compile_task = Some(task);
        }
    }

    pub fn download_current_pdf(&mut self, cx: &mut Context<Self>) {
        self.save_active_buffer(cx);
        let AppScreen::Workspace(w) = &self.screen else {
            return;
        };
        let project_id = w.project.summary.id.clone();
        let project_name = w.project.summary.name.clone();
        let main_file = w.project.summary.active_main_file.clone();
        let source = w.file_buffers.get(&main_file).cloned().unwrap_or_default();
        let engine = w.project.summary.tex_engine;
        let page_size = w.page_size;

        let sanitized: String = project_name
            .chars()
            .map(|c| {
                if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let stem = sanitized.trim();
        let file_stem = if stem.is_empty() {
            "prism-document"
        } else {
            stem
        };

        let download_dir = self.settings.resolved_pdf_dir();
        let suggested_name = format!("{file_stem}.pdf");
        let _ = std::fs::create_dir_all(&download_dir);
        let project_dir = self.storage.project_dir(&project_id);
        let prompt_rx = cx.prompt_for_new_path(&download_dir, Some(&suggested_name));
        let task = cx.spawn(async move |this, cx| {
            let chosen = match prompt_rx.await {
                Ok(Ok(Some(p))) => p,
                _ => return,
            };
            let out_path = if chosen.extension().is_none() {
                chosen.with_extension("pdf")
            } else {
                chosen
            };
            let res = cx
                .background_executor()
                .spawn(async move {
                    if let Some(parent) = out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    crate::latex::pdf_export::export_project_pdf(
                        &project_dir,
                        &main_file,
                        &source,
                        engine,
                        page_size,
                        &out_path,
                    )
                    .map(|_| out_path)
                })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(p) => this.show_toast(format!("Saved PDF to {}", p.display()), cx),
                Err(e) => this.show_toast(format!("PDF export failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn set_engine(&mut self, engine: TexEngine, cx: &mut Context<Self>) {
        self.open_menu = None;
        if let AppScreen::Workspace(w) = &mut self.screen {
            let active_file = match w.open_tabs.get(w.active_tab) {
                Some(OpenTab::File(f)) if f.ends_with(".tex") => f.clone(),
                _ => w.project.summary.active_main_file.clone(),
            };
            w.project
                .meta
                .file_tex_engines
                .insert(active_file, engine);
            w.project.summary.tex_engine = engine;
            w.active_file_engine = engine;
            w.active_file_engine_reason = "Manual selection".to_string();
            let _ = self.storage.save_project_summary(&w.project.summary);
            let _ = self
                .storage
                .save_project_meta(&w.project.summary.id, &w.project.meta);
        }
        self.run_compile(cx);
    }

    pub fn refresh_active_file_engine(&mut self, cx: &mut Context<Self>) {
        let should_compile = if let AppScreen::Workspace(w) = &mut self.screen {
            let active_file = match w.open_tabs.get(w.active_tab) {
                Some(OpenTab::File(f)) if f.ends_with(".tex") => f.clone(),
                _ => w.project.summary.active_main_file.clone(),
            };
            let source = w
                .file_buffers
                .get(&active_file)
                .cloned()
                .unwrap_or_default();
            let (eng, reason) = resolve_effective_engine_for_file(
                &self.settings,
                &mut w.project.meta,
                &mut w.project.summary,
                &active_file,
                &source,
            );
            w.active_file_engine = eng;
            w.active_file_engine_reason = reason;
            let _ = self
                .storage
                .save_project_meta(&w.project.summary.id, &w.project.meta);
            let _ = self.storage.save_project_summary(&w.project.summary);
            true
        } else {
            false
        };
        if should_compile {
            self.dispatch_live_compile_and_render(cx);
        }
    }

    pub fn maybe_download_missing_packages(&mut self, cx: &mut Context<Self>) {
        let (pid, to_download) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            if w._pkg_download_task.is_some() {
                return;
            }
            let pending: Vec<String> = w
                .compile_result
                .missing_packages
                .iter()
                .filter(|pkg| {
                    !w.downloading_packages.contains(*pkg) && !w.failed_packages.contains(*pkg)
                })
                .cloned()
                .collect();
            if pending.is_empty() {
                return;
            }
            w._pkg_download_done_clear_task = None;
            for pkg in &pending {
                w.downloading_packages.insert(pkg.clone());
            }
            w.pkg_download_progress = Some(PackageDownloadProgress {
                total: pending.len(),
                completed: 0,
                succeeded: 0,
                failed: 0,
                current_package: pending.first().cloned(),
                packages: pending.clone(),
                completed_status: Vec::new(),
                active: true,
            });
            (w.project.summary.id.clone(), pending)
        };

        cx.notify();

        let task = cx.spawn(async move |this, cx| {
            let mut succeeded_count = 0usize;
            for pkg in to_download {
                let _ = this.update(cx, |this, cx| {
                    if let AppScreen::Workspace(w) = &mut this.screen
                        && w.project.summary.id == pid
                        && let Some(prog) = w.pkg_download_progress.as_mut()
                    {
                        prog.current_package = Some(pkg.clone());
                    }
                    cx.notify();
                });

                let pkg_bg = pkg.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move { download_package_on_demand(&pkg_bg).map(|_| ()) })
                    .await;

                let ok = res.is_ok();
                if ok {
                    succeeded_count += 1;
                }
                let _ = this.update(cx, |this, cx| {
                    if let AppScreen::Workspace(w) = &mut this.screen
                        && w.project.summary.id == pid
                    {
                        w.downloading_packages.remove(&pkg);
                        if !ok {
                            w.failed_packages.insert(pkg.clone());
                        }
                        if let Some(prog) = w.pkg_download_progress.as_mut() {
                            prog.completed += 1;
                            if ok {
                                prog.succeeded += 1;
                            } else {
                                prog.failed += 1;
                            }
                            prog.completed_status.push((pkg.clone(), ok));
                        }
                    }
                    cx.notify();
                });
            }

            let _ = this.update(cx, |this, cx| {
                let mut recompile = false;
                if let AppScreen::Workspace(w) = &mut this.screen
                    && w.project.summary.id == pid
                {
                    w._pkg_download_task = None;
                    if let Some(prog) = w.pkg_download_progress.as_mut() {
                        prog.active = false;
                        prog.current_package = None;
                    }
                    recompile = succeeded_count > 0;
                    let clear_pid = pid.clone();
                    let clear_task = cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_secs(2))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let AppScreen::Workspace(w) = &mut this.screen
                                && w.project.summary.id == clear_pid
                                && w.pkg_download_progress.as_ref().is_some_and(|p| !p.active)
                            {
                                w.pkg_download_progress = None;
                                w.pkg_download_hovered = false;
                                w._pkg_download_done_clear_task = None;
                                cx.notify();
                            }
                        });
                    });
                    w._pkg_download_done_clear_task = Some(clear_task);
                }
                if recompile {
                    this.dispatch_live_compile_and_render(cx);
                }
                cx.notify();
            });
        });

        if let AppScreen::Workspace(w) = &mut self.screen {
            w._pkg_download_task = Some(task);
        }
    }

    pub fn create_workspace_snapshot(&mut self, cx: &mut Context<Self>) {
        self.save_active_buffer(cx);
        let pid = match &self.screen {
            AppScreen::Workspace(w) => w.project.summary.id.clone(),
            _ => return,
        };
        let storage = self.storage.clone();
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { storage.create_snapshot(&pid, "Edited workspace") })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(meta) => {
                    if let AppScreen::Workspace(w) = &mut this.screen {
                        w.project.meta = meta;
                    }
                    this.show_toast("Version snapshot saved", cx);
                }
                Err(e) => this.show_toast(format!("Snapshot failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn restore_workspace_snapshot(
        &mut self,
        version_id: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pid = match &self.screen {
            AppScreen::Workspace(w) => w.project.summary.id.clone(),
            _ => return,
        };
        let storage = self.storage.clone();
        let vid = version_id.to_string();
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    storage.restore_snapshot(&pid, &vid)?;
                    let reloaded = storage.load_project(&pid)?;
                    let mut buffers = BTreeMap::new();
                    for f in &reloaded.files {
                        if !is_image_file(f)
                            && let Ok(txt) = storage.load_file_text(&pid, f)
                        {
                            buffers.insert(f.clone(), txt);
                        }
                    }
                    Ok::<_, anyhow::Error>((pid, reloaded, buffers))
                })
                .await;
            let _ = this.update(cx, |this, cx| match res {
                Ok((pid, reloaded, buffers)) => {
                    if let AppScreen::Workspace(w) = &mut this.screen
                        && w.project.summary.id == pid
                    {
                        let active_main = reloaded.summary.active_main_file.clone();
                        w.project = reloaded;
                        w.file_buffers = buffers;
                        if let Some(OpenTab::File(f)) = w.open_tabs.get(w.active_tab).cloned() {
                            if let Some(txt) = w.file_buffers.get(&f).cloned() {
                                w.editor.update(cx, |ed, cx| ed.set_text(&txt, cx));
                            }
                        } else if let Some(txt) = w.file_buffers.get(&active_main).cloned() {
                            w.editor.update(cx, |ed, cx| ed.set_text(&txt, cx));
                        }
                        w.edit_revision = 0;
                        w.dirty_file = None;
                    }
                    this.dispatch_live_compile_and_render(cx);
                    this.show_toast("Restored version snapshot", cx);
                }
                Err(e) => this.show_toast(format!("Restore failed: {e}"), cx),
            });
        });
        self._io_task = Some(task);
    }

    pub fn improve_resume_ats_with_ai(&mut self, cx: &mut Context<Self>) {
        let prompt = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            w.ai_attach_file = true;
            let target_file = match w.open_tabs.get(w.active_tab) {
                Some(OpenTab::File(f)) if !is_image_file(f) => f.clone(),
                _ => w.project.summary.active_main_file.clone(),
            };
            let source = w
                .file_buffers
                .get(&target_file)
                .cloned()
                .unwrap_or_else(|| w.editor.read(cx).text().to_string());
            let jd = w.ats_jd_input.read(cx).text().to_string();
            let pages = w.cached_pages.len().max(1);
            let report = crate::latex::ats::compute_ats_report(&source, &jd, pages);

            let mut lines = vec![
                format!(
                    "Improve this LaTeX resume to maximize its ATS score (currently {}/100 - {}).",
                    report.overall_score, report.grade_label
                ),
                "Rewrite weak or passive bullets using Google's XYZ formula (Accomplished X as measured by Y by doing Z) without inventing fake metrics—use concise placeholders like [X%] only where metrics are completely missing.".to_string(),
                "Ensure clean single-column ATS-safe formatting, standard headings, and strong action verbs.".to_string(),
                "Return compact targeted edits only for the bullets/sections being improved (1-3 changed lines per edit), without repeating unchanged blocks.".to_string(),
            ];
            if !report.top_suggestions.is_empty() {
                lines.push("Prioritized fixes:".to_string());
                for s in &report.top_suggestions {
                    lines.push(format!("- {s}"));
                }
            }
            if !report.missing_keywords.is_empty() {
                let miss: Vec<&str> = report
                    .missing_keywords
                    .iter()
                    .take(10)
                    .map(String::as_str)
                    .collect();
                lines.push(format!(
                    "Naturally integrate relevant missing job description keywords where truthful: {}.",
                    miss.join(", ")
                ));
            }
            lines.join("\n")
        };

        self.submit_inline_latex_edit(&prompt, None, cx);
    }

    pub fn add_workspace_comment(&mut self, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let body = w.comment_draft_input.read(cx).text().trim().to_string();
        if body.is_empty() {
            return;
        }
        let line = w.editor.read(cx).current_line_1based();
        let file = match w.open_tabs.get(w.active_tab) {
            Some(OpenTab::File(f)) => f.clone(),
            _ => w.project.summary.active_main_file.clone(),
        };
        w.project.meta.comments.insert(
            0,
            CommentItem {
                id: Uuid::new_v4().to_string(),
                file,
                line,
                author: "You".to_string(),
                body,
                resolved: false,
                created_at: Utc::now(),
            },
        );
        w.comment_draft_input.update(cx, |ti, cx| ti.clear(cx));
        let _ = self
            .storage
            .save_project_meta(&w.project.summary.id, &w.project.meta);
        cx.notify();
    }

    pub fn toggle_comment_resolved(&mut self, cid: &str, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if let Some(c) = w.project.meta.comments.iter_mut().find(|c| c.id == cid) {
            c.resolved = !c.resolved;
        }
        let _ = self
            .storage
            .save_project_meta(&w.project.summary.id, &w.project.meta);
        cx.notify();
    }

    pub fn sync_editor_to_pdf(&mut self, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let cur_line = w.editor.read(cx).current_line_1based();
        let heading = w
            .outline
            .iter()
            .rfind(|e| e.line <= cur_line)
            .or_else(|| w.outline.first())
            .map(|e| e.title.clone());
        w.highlighted_heading = heading.clone();
        if let Some(h) = heading {
            self.show_toast(format!("Synced preview to {h}"), cx);
        }
    }

    pub fn trigger_ai_fix_all(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let summary = match &self.screen {
            AppScreen::Workspace(w) => {
                if w.compile_result.diagnostics.is_empty() {
                    "Check my LaTeX document for any formatting issues.".to_string()
                } else {
                    let list: Vec<String> = w
                        .compile_result
                        .diagnostics
                        .iter()
                        .map(|d| format!("- {}:{} — {}", d.file, d.line, d.message))
                        .collect();
                    format!("Fix all warnings and errors:\n{}", list.join("\n"))
                }
            }
            _ => return,
        };
        self.submit_inline_latex_edit(&summary, None, cx);
    }

    pub fn trigger_ai_fix_one(
        &mut self,
        diag: &DiagnosticItem,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = format!("Fix {} at {}:{}: {}", "issue", diag.file, diag.line, diag.message);
        self.submit_inline_latex_edit(&prompt, None, cx);
    }

    fn on_close_overlay(&mut self, _: &AppCloseOverlay, _: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.modal = None;
        self.toast = None;
        if self.changelog_popup.open {
            self.close_changelog_popup(cx);
            return;
        }
        if self.settings_open {
            self.close_settings(cx);
            return;
        }
        if let AppScreen::Workspace(w) = &self.screen
            && w.active_preview_edit.is_some()
        {
            self.cancel_preview_edit(cx);
            return;
        }
        if let AppScreen::Workspace(w) = &mut self.screen {
            if w.ai_dock_popover.is_some() {
                w.ai_dock_popover = None;
            } else if w.pdf_search_open {
                w.pdf_search_open = false;
            } else {
                w.preview_fullscreen = false;
            }
        }
        cx.notify();
    }

    fn on_save_shortcut(&mut self, _: &AppSave, _: &mut Window, cx: &mut Context<Self>) {
        self.save_active_buffer(cx);
        if matches!(self.screen, AppScreen::Workspace(_)) {
            self.run_compile(cx);
        }
    }

    fn on_focus_ai_dock(&mut self, _: &AppFocusAiDock, window: &mut Window, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &self.screen {
            window.focus(&w.dock_input.focus_handle(cx));
        }
    }

    fn on_open_settings(&mut self, _: &AppOpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, AppScreen::Onboarding(_)) {
            return;
        }
        if self.settings_open {
            self.close_settings(cx);
        } else {
            self.open_settings(SettingsTab::General, window, cx);
        }
    }

    fn on_ai_next_hunk(&mut self, _: &AppAiNextHunk, _: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            self.navigate_diff_hunk(1, cx);
        }
    }

    fn on_ai_prev_hunk(&mut self, _: &AppAiPrevHunk, _: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            self.navigate_diff_hunk(-1, cx);
        }
    }

    fn on_ai_accept_all_diff(
        &mut self,
        _: &AppAiAcceptAllDiff,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_open {
            self.accept_pending_ai_diff(cx);
        }
    }

    fn on_ai_reject_all_diff(
        &mut self,
        _: &AppAiRejectAllDiff,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_open {
            self.reject_pending_ai_diff(cx);
        }
    }

    fn on_zoom_fit(&mut self, _: &AppZoomFit, _: &mut Window, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.zoom = ZoomLevel::Fit;
            cx.notify();
        }
    }

    fn on_zoom_in(&mut self, _: &AppZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.zoom = zoom_step(w.zoom, true);
            cx.notify();
        }
    }

    fn on_zoom_out(&mut self, _: &AppZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.zoom = zoom_step(w.zoom, false);
            cx.notify();
        }
    }

    fn on_toggle_fullscreen(
        &mut self,
        _: &AppToggleFullscreenPreview,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.preview_fullscreen = !w.preview_fullscreen;
            cx.notify();
        }
    }

    fn on_root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(&self.screen, AppScreen::Workspace(w) if w.dragging_reasoning_slider) {
            self.drag_reasoning_slider(f32::from(event.position.x), cx);
            return;
        }
        if let AppScreen::Workspace(w) = &self.screen
            && w.dragging_zoom_slider
        {
            let [track_x, track_w] = w.pdf_zoom_slider_bounds.get();
            let target_pct = crate::components::pdf_preview::zoom_percent_from_slider_x(
                f32::from(event.position.x),
                track_x,
                track_w,
            );
            self.set_preview_zoom_percent(target_pct, cx);
            return;
        }
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if w.dragging_pdf_scrollbar {
            let (_, max_y) = w.preview_scroll_bounds(window, cx);
            let [track_top, track_h] = w.pdf_scrollbar_track_bounds.get();
            let local_y = f32::from(event.position.y) - track_top;
            let next_y = crate::components::pdf_preview::pdf_scroll_y_for_thumb_drag(
                local_y,
                w.pdf_scrollbar_grab_offset_y,
                track_h,
                max_y,
                w.pdf_scrollbar_thumb_h,
            );
            w.pdf_scroll_y = next_y;
            w.pdf_scroll_target_y = None;
            w.pdf_scroll_from_page_jump = false;
            let win_w = f32::from(window.bounds().size.width).max(900.0);
            let heights = w.preview_page_heights(win_w, cx);
            w.current_page = page_for_scroll_y(&heights, next_y, 20.0);
            if w.cached_pages.len() > 8 {
                w.pdf_fast_scroll_active = true;
                w._preview_render_task = None;
                w.preview_render_inflight = None;
                w.preview_render_inflight_window = None;
            }
            cx.notify();
            return;
        }
        if let Some(drag) = w.pdf_selection_drag.clone() {
            let win_w = f32::from(window.bounds().size.width);
            if let Some(hit) =
                Self::hit_test_preview_page_pos(w, drag.page_idx, event.position, win_w, cx)
            {
                let (desired_key, _) = w.compute_preview_zoom_key(win_w, cx);
                let rects = w
                    .preview_render_cache
                    .find_best_for_display(&desired_key)
                    .and_then(|snap| snap.page(drag.page_idx).cloned())
                    .and_then(|page| page.extract_selection(drag.anchor, hit))
                    .map(|sel| sel.rects_logical);
                if let Some(d) = w.pdf_selection_drag.as_mut() {
                    d.focus = hit;
                }
                w.pdf_selection_rects = rects.map(|r| (drag.page_idx, r));
                cx.notify();
            }
            return;
        }
        let Some(splitter) = w.dragging_splitter else {
            return;
        };
        let win_w = f32::from(window.bounds().size.width).max(900.0);
        let mx = f32::from(event.position.x);
        match splitter {
            SplitterKind::Left => {
                let max_sidebar = (win_w
                    - 16.0
                    - 16.0
                    - MIN_EDITOR_WIDTH
                    - w.right_pane_width.max(MIN_RIGHT_PANE_WIDTH))
                .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
                let next = (mx - 10.0).clamp(MIN_SIDEBAR_WIDTH, max_sidebar);
                if (w.sidebar_width - next).abs() < 0.5 {
                    return;
                }
                w.sidebar_width = next;
            }
            SplitterKind::Right => {
                let next = clamp_right_pane_width(
                    win_w - mx - 10.0,
                    win_w,
                    w.sidebar_open,
                    w.sidebar_width,
                );
                if (w.right_pane_width - next).abs() < 0.5 {
                    return;
                }
                w.right_pane_width = next;
            }
        }
        cx.notify();
    }

    fn on_root_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (had_dock_drag_hover, ended_pdf_sb) = if let AppScreen::Workspace(w) = &mut self.screen {
            w.dragging_splitter = None;
            w.dragging_zoom_slider = false;
            let ended_sb = w.dragging_pdf_scrollbar;
            if ended_sb {
                w.dragging_pdf_scrollbar = false;
                w.pdf_fast_scroll_active = false;
                w.pdf_scroll_velocity_px_s = 0.0;
            }
            (w.ai_dock_drag_hover, ended_sb)
        } else {
            (false, false)
        };
        if ended_pdf_sb {
            cx.notify();
        }
        self.end_reasoning_slider_drag(cx);
        if had_dock_drag_hover {
            self.clear_ai_dock_drag_hover(cx);
        }
        let finished_drag = if let AppScreen::Workspace(w) = &mut self.screen {
            if let Some(drag) = w.pdf_selection_drag.as_ref() {
                let win_w = f32::from(window.bounds().size.width);
                if let Some(hit) =
                    Self::hit_test_preview_page_pos(w, drag.page_idx, event.position, win_w, cx)
                    && let Some(d) = w.pdf_selection_drag.as_mut()
                {
                    d.focus = hit;
                }
            }
            w.pdf_selection_drag.take()
        } else {
            None
        };
        if let Some(drag) = finished_drag
            && drag.anchor != drag.focus
        {
            self.open_preview_inline_edit(drag.page_idx, drag.anchor, drag.focus, window, cx);
        }
    }

    pub fn refresh_pdf_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_preview_edit(cx);
        if let AppScreen::Workspace(w) = &mut self.screen {
            w.pdf_selection_drag = None;
            w.pdf_selection_rects = None;
        }
        self.save_active_buffer(cx);

        let window_width = f32::from(window.bounds().size.width).max(900.0);
        let (pid, main_file) = match &self.screen {
            AppScreen::Workspace(w) => (
                w.project.summary.id.clone(),
                w.project.summary.active_main_file.clone(),
            ),
            AppScreen::Onboarding(_) | AppScreen::Dashboard => return,
        };
        let reloaded_files = self
            .storage
            .load_project(&pid)
            .ok()
            .map(|p| p.files);
        let disk_main = self.storage.load_file_text(&pid, &main_file).ok();
        let project_dir = self.storage.project_dir(&pid);

        if let AppScreen::Workspace(w) = &mut self.screen {
            if let Some(files) = reloaded_files {
                w.project.files = files;
            }
            let source = disk_main
                .or_else(|| w.file_buffers.get(&main_file).cloned())
                .unwrap_or_default();
            w.file_buffers.insert(main_file.clone(), source.clone());
            w.outline = parse_outline(&source);
            w.stats = compute_stats(&source);
            let (eng, reason) = resolve_effective_engine_for_file(
                &self.settings,
                &mut w.project.meta,
                &mut w.project.summary,
                &main_file,
                &source,
            );
            w.active_file_engine = eng;
            w.active_file_engine_reason = reason.clone();
            w.compile_result = compile_project_with_reason(
                &project_dir,
                &main_file,
                &source,
                &w.project.files,
                eng,
                reason,
                true,
            );
            w.compile_revision = w.compile_revision.wrapping_add(1);
            w.preview_render_cache.clear();
            w.preview_render_cache.drain_dropped_images(window, cx);
            w.preview_blur_cache.replace(PreviewBlurCache::new());
            w._compile_task = None;
            w._preview_idle_task = None;
            w._preview_render_task = None;
            w.preview_render_inflight = None;
            w.preview_render_inflight_window = None;
            w.live_compile_inflight = false;
            w.live_compile_pending = false;
            w.last_window_width = window_width;
            w.ensure_preview_caches(cx);

            let (desired_key, _) = w.compute_preview_zoom_key(window_width, cx);
            let pages_for_render: Vec<Vec<DocBlock>> = match w.preview_layout {
                PreviewLayout::Continuous => vec![w.compile_result.doc.blocks.clone()],
                PreviewLayout::Segmented => {
                    if w.cached_pages.is_empty() {
                        vec![Vec::new()]
                    } else {
                        w.cached_pages.clone()
                    }
                }
            };
            let [_, vp_h_raw] = w.pdf_viewport_size.get();
            let vp_h = if vp_h_raw > 20.0 { vp_h_raw } else { 800.0 };
            let heights = w.preview_page_heights(window_width, cx);
            let (vs, ve) = visible_page_range(&heights, w.pdf_scroll_y, vp_h, 20.0);
            let cull_win = compute_cull_window(vs, ve, pages_for_render.len());
            let fresh_snapshot = Arc::new(render_document_snapshot_windowed(
                &project_dir,
                &w.compile_result,
                &pages_for_render,
                desired_key,
                &w.preview_blur_config,
                None,
                false,
                Some(cull_win),
            ));
            w.preview_render_cache.insert(fresh_snapshot);
        }

        self.show_toast("Preview refreshed", cx);
        self.maybe_download_missing_packages(cx);
        cx.notify();
    }

    fn hit_test_preview_page_pos(
        ws: &WorkspaceState,
        page_idx: usize,
        pos: gpui::Point<gpui::Pixels>,
        window_width: f32,
        cx: &App,
    ) -> Option<(usize, usize)> {
        let placements = ws.pdf_page_placements.borrow();
        let placement = placements.iter().find(|p| p.page_index == page_idx)?;
        if placement.bounds[2] <= 0.0 {
            return None;
        }
        let (desired_key, _) = ws.compute_preview_zoom_key(window_width, cx);
        let snapshot = ws.preview_render_cache.find_best_for_display(&desired_key)?;
        let page_asset = snapshot.page(page_idx)?;
        if page_asset.logical_w <= 0.0 {
            return None;
        }
        let ratio = placement.bounds[2] / page_asset.logical_w;
        let logical_x = (f32::from(pos.x) - placement.bounds[0]) / ratio;
        let logical_y = (f32::from(pos.y) - placement.bounds[1]) / ratio;
        page_asset.hit_test_char(logical_x, logical_y)
    }

    pub fn on_preview_page_mouse_down(
        &mut self,
        page_idx: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.commit_preview_edit(cx);

        let win_w = f32::from(window.bounds().size.width);
        enum DownAction {
            OpenRange((usize, usize), (usize, usize)),
            StartDrag((usize, usize)),
        }

        let action = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            w.pdf_selection_drag = None;
            w.pdf_selection_rects = None;
            let Some(hit) = Self::hit_test_preview_page_pos(w, page_idx, event.position, win_w, cx)
            else {
                cx.notify();
                return;
            };

            let (desired_key, _) = w.compute_preview_zoom_key(win_w, cx);
            let page_opt = w
                .preview_render_cache
                .find_best_for_display(&desired_key)
                .and_then(|snap| snap.page(page_idx).cloned());

            if event.click_count >= 3 {
                let line_len = page_opt
                    .as_ref()
                    .and_then(|p| p.text_lines.get(hit.0))
                    .map(|l| l.char_bytes.len().saturating_sub(1))
                    .unwrap_or(0);
                if line_len > 0 {
                    Some(DownAction::OpenRange((hit.0, 0), (hit.0, line_len)))
                } else {
                    None
                }
            } else if event.click_count == 2 {
                if let Some((ws_c, we_c)) = page_opt
                    .as_ref()
                    .and_then(|p| p.word_range_at(hit.0, hit.1))
                    && ws_c < we_c
                {
                    Some(DownAction::OpenRange((hit.0, ws_c), (hit.0, we_c)))
                } else {
                    None
                }
            } else {
                Some(DownAction::StartDrag(hit))
            }
        };

        match action {
            Some(DownAction::OpenRange(a, b)) => {
                self.open_preview_inline_edit(page_idx, a, b, window, cx);
            }
            Some(DownAction::StartDrag(hit)) => {
                if let AppScreen::Workspace(w) = &mut self.screen {
                    w.pdf_selection_drag = Some(PdfSelectionDrag {
                        page_idx,
                        anchor: hit,
                        focus: hit,
                    });
                }
                cx.notify();
            }
            None => cx.notify(),
        }
    }

    fn open_preview_inline_edit(
        &mut self,
        page_idx: usize,
        a: (usize, usize),
        b: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let win_w = f32::from(window.bounds().size.width);
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        let (desired_key, _) = w.compute_preview_zoom_key(win_w, cx);
        let Some(snapshot) = w.preview_render_cache.find_best_for_display(&desired_key) else {
            w.pdf_selection_rects = None;
            cx.notify();
            return;
        };
        let Some(page_asset) = snapshot.page(page_idx) else {
            w.pdf_selection_rects = None;
            cx.notify();
            return;
        };
        let Some(sel) = page_asset.extract_selection(a, b) else {
            w.pdf_selection_rects = None;
            cx.notify();
            return;
        };

        let start = if a <= b { a } else { b };
        let sel_lower: String = sel
            .selected_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let mut prefix_text = String::new();
        for p in 0..page_idx {
            if let Some(prev_page) = snapshot.page(p) {
                for line in prev_page.text_lines.iter() {
                    if !prefix_text.is_empty() && !line.text.is_empty() {
                        prefix_text.push(' ');
                    }
                    prefix_text.push_str(&line.text);
                }
            }
        }
        for (li, line) in page_asset.text_lines.iter().enumerate() {
            if li < start.0 {
                if !prefix_text.is_empty() && !line.text.is_empty() {
                    prefix_text.push(' ');
                }
                prefix_text.push_str(&line.text);
            } else if li == start.0 {
                let n = line.char_bytes.len().saturating_sub(1);
                let c0 = start.1.min(n);
                if c0 > 0 {
                    if !prefix_text.is_empty() {
                        prefix_text.push(' ');
                    }
                    prefix_text.push_str(&line.text[..line.char_bytes[c0]]);
                }
                break;
            }
        }
        let prefix_lower: String = prefix_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let occurrence_hint = if sel_lower.is_empty() {
            0
        } else {
            prefix_lower.matches(&sel_lower).count()
        };

        let latex_file = match w.open_tabs.get(w.active_tab) {
            Some(OpenTab::File(f))
                if *f == w.project.summary.active_main_file || f.ends_with(".tex") =>
            {
                f.clone()
            }
            _ => w.project.summary.active_main_file.clone(),
        };
        let source = w.file_buffers.get(&latex_file).cloned().unwrap_or_default();

        if let Some(target) = find_editable_latex_range(
            &source,
            &sel.selected_text,
            &sel.context_before,
            &sel.context_after,
            occurrence_hint,
        ) {
            w.active_preview_edit = Some(PreviewInlineEdit {
                page_idx,
                anchor_rect_logical: sel.anchor_rect_logical,
                selection_rects_logical: sel.rects_logical.clone(),
                latex_file,
                latex_range: target.range,
                original_latex: target.original_latex,
                has_pushed_undo: false,
            });
            w.pdf_selection_rects = Some((page_idx, sel.rects_logical));
            w.preview_edit_input.update(cx, |ti, cx| {
                ti.set_text(target.editable_plain, cx);
                ti.select_all_text(cx);
            });
            let focus_handle = w.preview_edit_input.focus_handle(cx);
            window.focus(&focus_handle);
            cx.notify();
        } else {
            w.pdf_selection_rects = None;
            self.show_toast("Selected text is generated and cannot be edited directly", cx);
        }
    }

    pub fn on_preview_edit_changed(&mut self, cx: &mut Context<Self>) {
        let (new_val, latex_file, old_range, original_latex, push_done, is_open_tab) = {
            let AppScreen::Workspace(w) = &self.screen else {
                return;
            };
            let Some(edit) = &w.active_preview_edit else {
                return;
            };
            let new_val = w.preview_edit_input.read(cx).text().to_string();
            let is_open_tab = matches!(
                w.open_tabs.get(w.active_tab),
                Some(OpenTab::File(f)) if f == &edit.latex_file
            );
            (
                new_val,
                edit.latex_file.clone(),
                edit.latex_range.clone(),
                edit.original_latex.clone(),
                edit.has_pushed_undo,
                is_open_tab,
            )
        };

        let replacement = build_safe_latex_replacement(&original_latex, &new_val);
        let new_end = old_range.start + replacement.len();
        let mut dispatch_inactive = false;

        if let AppScreen::Workspace(w) = &mut self.screen {
            if is_open_tab {
                let already_equal = w
                    .editor
                    .read(cx)
                    .text()
                    .get(old_range.clone())
                    .is_some_and(|s| s == replacement);
                if already_equal {
                    return;
                }
                w.applying_preview_edit = true;
                w.editor.update(cx, |ed, cx| {
                    ed.replace_byte_range(old_range.clone(), &replacement, !push_done, cx);
                });
            } else if let Some(buf) = w.file_buffers.get_mut(&latex_file)
                && old_range.start <= old_range.end
                && old_range.end <= buf.len()
                && buf.is_char_boundary(old_range.start)
                && buf.is_char_boundary(old_range.end)
            {
                if &buf[old_range.clone()] == replacement {
                    return;
                }
                buf.replace_range(old_range.clone(), &replacement);
                let updated = buf.clone();
                let _ = self
                    .storage
                    .save_file_content_only(&w.project.summary.id, &latex_file, &updated);
                w.edit_revision = w.edit_revision.wrapping_add(1);
                w._preview_idle_task = None;
                w._preview_render_task = None;
                w.preview_render_inflight = None;
                if !w.live_compile_inflight {
                    w.live_compile_inflight = true;
                    w.live_compile_pending = false;
                    dispatch_inactive = true;
                } else {
                    w.live_compile_pending = true;
                }
            }

            if let Some(edit) = w.active_preview_edit.as_mut() {
                edit.latex_range = old_range.start..new_end;
                edit.has_pushed_undo = true;
            }
        }

        if dispatch_inactive {
            self.dispatch_live_compile_and_render(cx);
        }
    }

    pub fn commit_preview_edit(&mut self, cx: &mut Context<Self>) {
        if let AppScreen::Workspace(w) = &mut self.screen
            && (w.active_preview_edit.is_some() || w.pdf_selection_rects.is_some())
        {
            w.active_preview_edit = None;
            w.pdf_selection_rects = None;
            cx.notify();
        }
    }

    pub fn cancel_preview_edit(&mut self, cx: &mut Context<Self>) {
        let taken = if let AppScreen::Workspace(w) = &mut self.screen {
            w.pdf_selection_rects = None;
            w.active_preview_edit.take()
        } else {
            None
        };
        let Some(edit) = taken else {
            cx.notify();
            return;
        };

        let mut dispatch_inactive = false;
        if edit.has_pushed_undo
            && let AppScreen::Workspace(w) = &mut self.screen
        {
            let is_open_tab = matches!(
                w.open_tabs.get(w.active_tab),
                Some(OpenTab::File(f)) if f == &edit.latex_file
            );
            if is_open_tab {
                let already_equal = w
                    .editor
                    .read(cx)
                    .text()
                    .get(edit.latex_range.clone())
                    .is_some_and(|s| s == edit.original_latex);
                if !already_equal {
                    w.applying_preview_edit = true;
                    w.editor.update(cx, |ed, cx| {
                        ed.replace_byte_range(
                            edit.latex_range.clone(),
                            &edit.original_latex,
                            false,
                            cx,
                        );
                    });
                }
            } else if let Some(buf) = w.file_buffers.get_mut(&edit.latex_file)
                && edit.latex_range.start <= edit.latex_range.end
                && edit.latex_range.end <= buf.len()
                && buf.is_char_boundary(edit.latex_range.start)
                && buf.is_char_boundary(edit.latex_range.end)
                && &buf[edit.latex_range.clone()] != edit.original_latex
            {
                buf.replace_range(edit.latex_range.clone(), &edit.original_latex);
                let updated = buf.clone();
                let _ = self.storage.save_file_content_only(
                    &w.project.summary.id,
                    &edit.latex_file,
                    &updated,
                );
                w.edit_revision = w.edit_revision.wrapping_add(1);
                w._preview_idle_task = None;
                w._preview_render_task = None;
                w.preview_render_inflight = None;
                if !w.live_compile_inflight {
                    w.live_compile_inflight = true;
                    w.live_compile_pending = false;
                    dispatch_inactive = true;
                } else {
                    w.live_compile_pending = true;
                }
            }
        }

        if dispatch_inactive {
            self.dispatch_live_compile_and_render(cx);
        }
        cx.notify();
    }

    pub fn on_preview_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.control || event.modifiers.platform {
            let dy = match event.delta {
                gpui::ScrollDelta::Lines(p) => p.y,
                gpui::ScrollDelta::Pixels(p) => f32::from(p.y) / 24.0,
            };
            if dy.abs() > 0.01 {
                let win_w = f32::from(window.bounds().size.width).max(900.0);
                let cur_pct = match &self.screen {
                    AppScreen::Workspace(w) => w.effective_zoom_percent(win_w),
                    _ => return,
                };
                let step = if dy > 0.0 { 10i32 } else { -10i32 };
                let next_pct = (cur_pct as i32 + step).clamp(50, 400) as u32;
                self.set_preview_zoom_percent(next_pct, cx);
            }
            return;
        }
        let mut entered_fast_scroll = false;
        let should_schedule = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            let (dx, dy) = match event.delta {
                gpui::ScrollDelta::Lines(p) => {
                    let scale = 52.0;
                    if event.modifiers.shift && p.x.abs() < 0.01 {
                        (-p.y * scale, 0.0)
                    } else {
                        (-p.x * scale, -p.y * scale)
                    }
                }
                gpui::ScrollDelta::Pixels(p) => (-f32::from(p.x), -f32::from(p.y)),
            };

            let (max_x, max_y) = w.preview_scroll_bounds(window, cx);
            w.pdf_scroll_x = w.pdf_scroll_x.clamp(0.0, max_x);
            w.pdf_scroll_y = w.pdf_scroll_y.clamp(0.0, max_y);
            let cur_x = w.pdf_scroll_x;
            let cur_y = w.pdf_scroll_y;

            let mut moved = false;
            if dy.abs() > 0.001 && max_y > 0.0 {
                let next_target_y =
                    anim::accumulate_smooth_scroll_target(cur_y, w.pdf_scroll_target_y, dy, max_y);
                let delta_y = (next_target_y - cur_y).abs();
                if delta_y > anim::SCROLL_SETTLE_EPSILON {
                    w.pdf_scroll_target_y = Some(next_target_y);
                    moved = true;
                    let win_w = f32::from(window.bounds().size.width).max(900.0);
                    let heights = w.preview_page_heights(win_w, cx);
                    let avg_h = heights.first().copied().unwrap_or(720.0);
                    if is_fast_scrolling(w.pdf_scroll_velocity_px_s, delta_y, avg_h) {
                        w.pdf_fast_scroll_active = true;
                        w._preview_render_task = None;
                        w.preview_render_inflight = None;
                        w.preview_render_inflight_window = None;
                        entered_fast_scroll = true;
                    }
                }
            }
            if dx.abs() > 0.001 && max_x > 0.0 {
                let next_target_x =
                    anim::accumulate_smooth_scroll_target(cur_x, w.pdf_scroll_target_x, dx, max_x);
                if (next_target_x - cur_x).abs() > anim::SCROLL_SETTLE_EPSILON {
                    w.pdf_scroll_target_x = Some(next_target_x);
                    moved = true;
                }
            }

            if !moved {
                return;
            }
            w.pdf_scroll_from_page_jump = false;
            if w.pdf_scroll_last_frame.is_none() {
                w.pdf_scroll_last_frame = Some(Instant::now());
            }
            !w.pdf_scroll_frame_scheduled
        };
        if entered_fast_scroll {
            self.schedule_preview_scroll_settle(cx);
        }
        if should_schedule {
            self.schedule_preview_scroll_frame(window, cx);
        }
        cx.notify();
    }

    pub fn step_preview_page(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let window_width = f32::from(window.bounds().size.width);
        let should_schedule = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            w.ensure_preview_caches(cx);
            let max_pages = w.total_preview_pages();
            let next_page = ((w.current_page as isize) + delta).clamp(1, max_pages as isize) as usize;
            w.current_page = next_page;

            let page_heights = w.preview_page_heights(window_width, cx);
            let raw_target_y = page_scroll_y_offset(&page_heights, w.current_page, 20.0);
            let (_, max_y) = w.preview_scroll_bounds(window, cx);
            let target_y = if max_y > 0.0 {
                raw_target_y.clamp(0.0, max_y)
            } else {
                raw_target_y.max(0.0)
            };
            w.pdf_scroll_target_y = Some(target_y);
            w.pdf_scroll_from_page_jump = true;
            if w.pdf_scroll_last_frame.is_none() {
                w.pdf_scroll_last_frame = Some(Instant::now());
            }
            !w.pdf_scroll_frame_scheduled
        };
        if should_schedule {
            self.schedule_preview_scroll_frame(window, cx);
        }
        cx.notify();
    }

    fn schedule_preview_scroll_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        let AppScreen::Workspace(w) = &mut self.screen else {
            return;
        };
        if w.pdf_scroll_frame_scheduled {
            return;
        }
        w.pdf_scroll_frame_scheduled = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |this, cx| {
                if let AppScreen::Workspace(w) = &mut this.screen {
                    w.pdf_scroll_frame_scheduled = false;
                }
                this.tick_preview_scroll(window, cx);
            });
        });
    }

    fn schedule_preview_scroll_settle(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(90))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let AppScreen::Workspace(w) = &mut this.screen {
                    w._pdf_scroll_settle_task = None;
                    if w.pdf_fast_scroll_active
                        && w.pdf_scroll_velocity_px_s < FAST_SCROLL_VELOCITY_PX_S
                    {
                        w.pdf_fast_scroll_active = false;
                        cx.notify();
                    }
                }
            });
        });
        if let AppScreen::Workspace(w) = &mut self.screen {
            w._pdf_scroll_settle_task = Some(task);
        }
    }

    fn tick_preview_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_width = f32::from(window.bounds().size.width);
        let mut entered_fast_scroll = false;
        let reschedule = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            if w.pdf_scroll_target_x.is_none() && w.pdf_scroll_target_y.is_none() {
                w.pdf_scroll_last_frame = None;
                w.pdf_scroll_from_page_jump = false;
                w.pdf_scroll_velocity_px_s = 0.0;
                w.pdf_fast_scroll_active = false;
                return;
            }
            let (max_x, max_y) = w.preview_scroll_bounds(window, cx);
            let cur_x = w.pdf_scroll_x.clamp(0.0, max_x);
            let cur_y = w.pdf_scroll_y.clamp(0.0, max_y);

            let now = Instant::now();
            let dt = w
                .pdf_scroll_last_frame
                .map(|prev| now.duration_since(prev).as_secs_f32())
                .unwrap_or(1.0 / 60.0)
                .clamp(1.0 / 240.0, 0.05);
            w.pdf_scroll_last_frame = Some(now);

            let mut any_active = false;
            let next_x = if let Some(raw_tx) = w.pdf_scroll_target_x {
                let tx = raw_tx.clamp(0.0, max_x);
                let (nx, _, settled) = anim::lenis_damp_step(cur_x, tx, dt);
                if settled {
                    w.pdf_scroll_target_x = None;
                } else {
                    w.pdf_scroll_target_x = Some(tx);
                    any_active = true;
                }
                nx
            } else {
                cur_x
            };

            let next_y = if let Some(raw_ty) = w.pdf_scroll_target_y {
                let ty = raw_ty.clamp(0.0, max_y);
                let (ny, _, settled) = anim::lenis_damp_step(cur_y, ty, dt);
                if settled {
                    w.pdf_scroll_target_y = None;
                } else {
                    w.pdf_scroll_target_y = Some(ty);
                    any_active = true;
                }
                ny
            } else {
                cur_y
            };

            let inst_vel = (next_y - cur_y).abs() / dt;
            w.pdf_scroll_velocity_px_s = w.pdf_scroll_velocity_px_s * 0.65 + inst_vel * 0.35;
            let page_heights = w.preview_page_heights(window_width, cx);
            let avg_h = page_heights.first().copied().unwrap_or(720.0);
            let rem_dist = w
                .pdf_scroll_target_y
                .map(|ty| (ty - next_y).abs())
                .unwrap_or(0.0);
            if is_fast_scrolling(w.pdf_scroll_velocity_px_s, rem_dist, avg_h) {
                if !w.pdf_fast_scroll_active {
                    entered_fast_scroll = true;
                }
                w.pdf_fast_scroll_active = true;
                w._preview_render_task = None;
                w.preview_render_inflight = None;
                w.preview_render_inflight_window = None;
            } else if w.pdf_scroll_velocity_px_s < FAST_SCROLL_RESUME_VELOCITY_PX_S {
                w.pdf_fast_scroll_active = false;
            }

            w.pdf_scroll_x = next_x;
            w.pdf_scroll_y = next_y;
            if !w.pdf_scroll_from_page_jump && w.preview_layout == PreviewLayout::Segmented {
                w.current_page = page_for_scroll_y(&page_heights, next_y, 20.0);
            }

            if !any_active {
                w.pdf_scroll_last_frame = None;
                w.pdf_scroll_from_page_jump = false;
                w.pdf_scroll_velocity_px_s = 0.0;
                w.pdf_fast_scroll_active = false;
            }
            any_active
        };
        if entered_fast_scroll {
            self.schedule_preview_scroll_settle(cx);
        }
        cx.notify();
        if reschedule {
            self.schedule_preview_scroll_frame(window, cx);
        }
    }

    fn start_external_drag_overlay(&mut self, file_count: usize, cx: &mut Context<Self>) {
        if !self.external_drag_active {
            self.external_drag_active = true;
            self.external_drag_file_count = file_count;
            if let Some(old) = self.external_drag_backdrop_blur.take() {
                self.pending_dropped_images.push(old);
            }
            if let Some(raw) = crate::render::blur::capture_raw_window_backdrop() {
                let task = cx.spawn(async move |this, cx| {
                    let blurred = cx
                        .background_executor()
                        .spawn(async move {
                            crate::render::blur::blur_captured_window_backdrop(raw, 3.8, 0.48)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.external_drag_active
                            && let Some(img) = blurred
                        {
                            if let Some(old) = this.external_drag_backdrop_blur.replace(img) {
                                this.pending_dropped_images.push(old);
                            }
                            cx.notify();
                        }
                    });
                });
                self._drag_backdrop_task = Some(task);
            }
            cx.notify();
        } else if self.external_drag_file_count != file_count {
            self.external_drag_file_count = file_count;
            cx.notify();
        }
    }

    pub fn clear_external_drag_overlay(&mut self, cx: &mut Context<Self>) {
        if !self.external_drag_active && self.external_drag_backdrop_blur.is_none() {
            return;
        }
        self.external_drag_active = false;
        self.external_drag_file_count = 0;
        if let Some(old) = self.external_drag_backdrop_blur.take() {
            self.pending_dropped_images.push(old);
        }
        cx.notify();
    }

    fn handle_external_paths_drop(
        &mut self,
        paths: &[PathBuf],
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_dock_hover = matches!(&self.screen, AppScreen::Workspace(w) if w.ai_dock_drag_hover);
        self.clear_external_drag_overlay(cx);
        self.clear_ai_dock_drag_hover(cx);
        if paths.is_empty() {
            return;
        }
        if was_dock_hover {
            self.attach_external_files_to_ai(paths, cx);
            return;
        }
        let owned_paths = paths.to_vec();
        match &self.screen {
            AppScreen::Workspace(_) => {
                self.save_active_buffer(cx);
                let pid = match &self.screen {
                    AppScreen::Workspace(w) => w.project.summary.id.clone(),
                    _ => return,
                };
                let storage = self.storage.clone();
                let task = cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            let added = storage.import_external_paths_into_project(
                                &pid,
                                &owned_paths,
                                None,
                            )?;
                            let reloaded = storage.load_project(&pid).ok();
                            let mut loaded_texts = Vec::new();
                            for rel in &added {
                                if !is_image_file(rel)
                                    && let Ok(txt) = storage.load_file_text(&pid, rel)
                                {
                                    loaded_texts.push((rel.clone(), txt));
                                }
                            }
                            Ok::<_, anyhow::Error>((pid, added, reloaded, loaded_texts))
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| match res {
                        Ok((pid, added, reloaded, loaded_texts)) => {
                            let mut need_compile = false;
                            if let AppScreen::Workspace(w) = &mut this.screen
                                && w.project.summary.id == pid
                            {
                                if let Some(rel) = reloaded {
                                    w.project.files = rel.files;
                                    w.project.folders = rel.folders;
                                }
                                for (rel, txt) in loaded_texts {
                                    w.file_buffers.insert(rel, txt);
                                }
                                for rel in &added {
                                    Self::expand_folder_ancestors(
                                        &mut w.expanded_folders,
                                        rel,
                                        false,
                                    );
                                }
                                w.sidebar_open = true;
                                w.sidebar_tab = SidebarTab::Files;
                                need_compile = !added.is_empty();
                            }
                            if need_compile {
                                this.dispatch_live_compile_and_render(cx);
                            }
                            let msg = if added.len() == 1 {
                                format!("Added {}", added[0])
                            } else if added.is_empty() {
                                "No new files added".to_string()
                            } else {
                                format!("Added {} items to project", added.len())
                            };
                            this.show_toast(msg, cx);
                        }
                        Err(e) => this.show_toast(format!("Drop import failed: {e}"), cx),
                    });
                });
                self._io_task = Some(task);
            }
            AppScreen::Onboarding(_) => return,
            AppScreen::Dashboard => {
                if owned_paths.len() == 1 && (owned_paths[0].is_dir() || owned_paths[0].is_file()) {
                    let is_dir = owned_paths[0].is_dir();
                    let target = owned_paths[0].clone();
                    let storage = self.storage.clone();
                    let task = cx.spawn(async move |this, cx| {
                        let res = cx
                            .background_executor()
                            .spawn(async move {
                                if is_dir {
                                    storage.import_folder(&target)
                                } else {
                                    storage.import_tex_file(&target)
                                }
                            })
                            .await;
                        let _ = this.update(cx, |this, cx| match res {
                            Ok(data) => {
                                this.refresh_projects();
                                this.show_toast(
                                    format!("Imported \"{}\"", data.summary.name),
                                    cx,
                                );
                            }
                            Err(e) => this.show_toast(format!("Import failed: {e}"), cx),
                        });
                    });
                    self._io_task = Some(task);
                } else {
                    self.show_toast("Open a project to drop files into it", cx);
                }
            }
        }
        cx.notify();
    }

    fn ensure_preview_rendered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_width = f32::from(window.bounds().size.width);
        let (
            project_id,
            desired_key,
            vis_window,
            cull_window,
            needs_visible_first,
            compile_result,
            pages_to_render,
            blur_config,
            prev_snapshot,
        ) = {
            let AppScreen::Workspace(w) = &mut self.screen else {
                return;
            };
            w.last_window_width = window_width;
            w.preview_render_cache.drain_dropped_images(window, cx);
            if w.tools_open && !w.preview_fullscreen {
                return;
            }
            if w.pdf_fast_scroll_active {
                return;
            }
            if w.live_compile_inflight || w.live_compile_pending || w.preview_zoom_debounce_active {
                return;
            }

            let pages_to_render: Vec<Vec<DocBlock>> = match w.preview_layout {
                PreviewLayout::Continuous => vec![w.compile_result.doc.blocks.clone()],
                PreviewLayout::Segmented => {
                    if w.cached_pages.is_empty() {
                        vec![Vec::new()]
                    } else {
                        w.cached_pages.clone()
                    }
                }
            };
            let total_pages = pages_to_render.len().max(1);
            let heights = w.preview_page_heights(window_width, cx);
            let [_, vp_h_raw] = w.pdf_viewport_size.get();
            let vp_h = if vp_h_raw > 20.0 { vp_h_raw } else { 800.0 };
            let (vis_start, vis_end) = visible_page_range(&heights, w.pdf_scroll_y, vp_h, 20.0);
            let vis_window = vis_start..=vis_end.min(total_pages - 1);
            let cull_window = compute_cull_window(vis_start, vis_end, total_pages);
            let max_allowed_loaded = cull_window.end() - cull_window.start() + 1;

            let (desired_key, _) = w.compute_preview_zoom_key(window_width, cx);
            let exact = w.preview_render_cache.get(&desired_key);
            if let Some(ref snap) = exact
                && snap.pages.len() == total_pages
                && snap.covers_window(cull_window.clone())
                && snap.loaded_count() <= max_allowed_loaded
            {
                return;
            }

            if w.preview_render_inflight.as_ref() == Some(&desired_key)
                && w.preview_render_inflight_window.as_ref() == Some(&cull_window)
            {
                return;
            }
            w.preview_render_inflight = Some(desired_key.clone());
            w.preview_render_inflight_window = Some(cull_window.clone());

            let needs_visible_first = !exact
                .as_ref()
                .is_some_and(|s| s.covers_window(vis_window.clone()))
                && total_pages > max_allowed_loaded.min(vis_window.end() - vis_window.start() + 1);
            let prev_snapshot = exact.or_else(|| w.preview_render_cache.find_best_for_display(&desired_key));

            (
                w.project.summary.id.clone(),
                desired_key,
                vis_window,
                cull_window,
                needs_visible_first,
                w.compile_result.clone(),
                pages_to_render,
                w.preview_blur_config,
                prev_snapshot,
            )
        };

        let project_dir = self.storage.project_dir(&project_id);
        let task = cx.spawn(async move |this, cx| {
            let mut latest_reuse = prev_snapshot;
            let stages: Vec<std::ops::RangeInclusive<usize>> = if needs_visible_first {
                vec![vis_window, cull_window.clone()]
            } else {
                vec![cull_window.clone()]
            };
            let stage_count = stages.len();

            for (stage_idx, stage_win) in stages.into_iter().enumerate() {
                let dir = project_dir.clone();
                let comp = compile_result.clone();
                let pages = pages_to_render.clone();
                let k = desired_key.clone();
                let reuse = latest_reuse.clone();
                let win_for_render = stage_win.clone();
                let snap = cx
                    .background_executor()
                    .spawn(async move {
                        Arc::new(render_document_snapshot_windowed(
                            &dir,
                            &comp,
                            &pages,
                            k,
                            &blur_config,
                            reuse.as_deref(),
                            false,
                            Some(win_for_render),
                        ))
                    })
                    .await;
                latest_reuse = Some(snap.clone());
                let is_last_stage = stage_idx + 1 == stage_count;

                let mut should_continue = true;
                let _ = this.update(cx, |this, cx| {
                    let AppScreen::Workspace(w) = &mut this.screen else {
                        should_continue = false;
                        return;
                    };
                    if w.project.summary.id != project_id
                        || w.compile_revision != desired_key.compile_revision
                        || w.live_compile_inflight
                        || w.live_compile_pending
                        || w.pdf_fast_scroll_active
                    {
                        if w.preview_render_inflight.as_ref() == Some(&desired_key) {
                            w.preview_render_inflight = None;
                            w.preview_render_inflight_window = None;
                        }
                        should_continue = false;
                        return;
                    }
                    w.preview_render_cache.insert(snap);
                    if is_last_stage && w.preview_render_inflight.as_ref() == Some(&desired_key) {
                        w.preview_render_inflight = None;
                        w.preview_render_inflight_window = None;
                    }
                    cx.notify();
                });
                if !should_continue {
                    break;
                }
            }
        });

        if let AppScreen::Workspace(w) = &mut self.screen {
            w._preview_render_task = Some(task);
        }
    }
}

impl Render for PrismApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::hot_reload::call(|| self.render_inner(window, cx))
    }
}

impl PrismApp {
    fn render_inner(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.external_drag_active && !cx.has_active_drag() {
            self.external_drag_active = false;
            self.external_drag_file_count = 0;
            if let Some(old) = self.external_drag_backdrop_blur.take() {
                self.pending_dropped_images.push(old);
            }
        }
        if let AppScreen::Onboarding(onb) = &mut self.screen {
            onb.poll_video_frame(&mut self.pending_dropped_images);
        }
        self.changelog_popup
            .poll_video_frame(&mut self.pending_dropped_images);
        if !self.pending_dropped_images.is_empty() {
            for img in self.pending_dropped_images.drain(..) {
                cx.drop_image(img, Some(window));
            }
        }
        if let AppScreen::Workspace(ws) = &mut self.screen {
            ws.ensure_preview_caches(cx);
            let (max_x, max_y) = ws.preview_scroll_bounds(window, cx);
            ws.pdf_scroll_x = ws.pdf_scroll_x.clamp(0.0, max_x);
            ws.pdf_scroll_y = ws.pdf_scroll_y.clamp(0.0, max_y);
        }
        self.ensure_preview_rendered(window, cx);
        let window_width = f32::from(window.bounds().size.width);
        let window_height = f32::from(window.bounds().size.height);
        let main_view = match &self.screen {
            AppScreen::Onboarding(onb) => {
                render_onboarding(self, onb, window_width, window_height, cx)
            }
            AppScreen::Dashboard => render_dashboard(self, cx),
            AppScreen::Workspace(ws) => render_workspace(self, ws, window, window_width, cx),
        };

        let overlay = match &self.screen {
            AppScreen::Onboarding(_) => None,
            AppScreen::Dashboard => render_dashboard_overlays(self, cx),
            AppScreen::Workspace(ws) => render_workspace_overlays(self, ws, window_width, cx),
        };

        let modal_el = render_modal(self, cx);
        let settings_el = render_settings_modal(self, window_width, window_height, cx);
        let changelog_el = render_changelog_popup(self, window_width, window_height, cx);
        let drop_overlay_el = render_external_drop_overlay(self, cx);
        let toast_text = self.toast.clone();
        let (light_top_right, controls_top, controls_right) = if self.settings_open || self.changelog_popup.open {
            (false, 18.0, 16.0)
        } else {
            match &self.screen {
                AppScreen::Onboarding(_) => (false, 14.0, 18.0),
                AppScreen::Dashboard => (false, 26.0, 20.0),
                AppScreen::Workspace(ws) => {
                    let is_pdf_top_right = !ws.tools_open || ws.preview_fullscreen;
                    (is_pdf_top_right, 20.0, 16.0)
                }
            }
        };

        if window.focused(cx).is_none() {
            window.focus(&self.root_focus);
        }

        div()
            .track_focus(&self.root_focus)
            .font_family(ui_font_family())
            .relative()
            .size_full()
            .bg(color(BG_APP))
            .on_action(cx.listener(Self::on_close_overlay))
            .on_action(cx.listener(Self::on_save_shortcut))
            .on_action(cx.listener(Self::on_focus_ai_dock))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_ai_next_hunk))
            .on_action(cx.listener(Self::on_ai_prev_hunk))
            .on_action(cx.listener(Self::on_ai_accept_all_diff))
            .on_action(cx.listener(Self::on_ai_reject_all_diff))
            .on_action(cx.listener(Self::on_zoom_fit))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_toggle_fullscreen))
            .on_drag_move::<SidebarDragItem>(cx.listener(
                |this, ev: &gpui::DragMoveEvent<SidebarDragItem>, window, cx| {
                    if let SidebarDragItem::File(_) = ev.drag(cx) {
                        let over_dock = matches!(
                            &this.screen,
                            AppScreen::Workspace(w)
                                if w.ai_dock_bounds.get().contains(&ev.event.position)
                        );
                        if over_dock {
                            this.start_ai_dock_drag_hover(1, window.scale_factor(), cx);
                        } else {
                            this.clear_ai_dock_drag_hover(cx);
                        }
                    }
                },
            ))
            .on_drag_move::<gpui::ExternalPaths>(cx.listener(
                |this, ev: &gpui::DragMoveEvent<gpui::ExternalPaths>, window, cx| {
                    let n = ev.drag(cx).paths().len();
                    let over_dock = matches!(
                        &this.screen,
                        AppScreen::Workspace(w)
                            if w.ai_dock_bounds.get().contains(&ev.event.position)
                    );
                    if over_dock {
                        this.clear_external_drag_overlay(cx);
                        this.start_ai_dock_drag_hover(n, window.scale_factor(), cx);
                    } else {
                        this.clear_ai_dock_drag_hover(cx);
                        this.start_external_drag_overlay(n, cx);
                    }
                },
            ))
            .on_drop::<gpui::ExternalPaths>(cx.listener(
                |this, paths: &gpui::ExternalPaths, window, cx| {
                    this.handle_external_paths_drop(paths.paths(), window, cx);
                },
            ))
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.open_menu.is_some() {
                        this.open_menu = None;
                        cx.notify();
                    }
                    this.commit_preview_edit(cx);
                }),
            )
            .child(anim::fade_in(
                ("screen-view", self.screen_transition_seq),
                180,
                main_view,
            ))
            .when_some(overlay, |d, ov| d.child(ov))
            .when_some(modal_el, |d, m| d.child(m))
            .when_some(settings_el, |d, s| d.child(s))
            .when_some(changelog_el, |d, c| d.child(c))
            .when_some(drop_overlay_el, |d, drop_el| d.child(drop_el))
            .when(
                matches!(&self.screen, AppScreen::Workspace(w) if w.ai_dock_drag_hover),
                |d| {
                    let e = cx.entity().clone();
                    d.child(
                        gpui::canvas(
                            |_, _, _| {},
                            move |_, (), window, _| {
                                let e_exit = e.clone();
                                window.on_mouse_event::<gpui::FileDropEvent>(move |ev, _, _, cx| {
                                    if matches!(ev, gpui::FileDropEvent::Exited) {
                                        e_exit.update(cx, |this, cx| {
                                            this.clear_ai_dock_drag_hover(cx);
                                        });
                                    }
                                });
                            },
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    )
                },
            )
            .when_some(toast_text, |d, msg| {
                let toast_el = div()
                    .absolute()
                    .right(px(18.0))
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(12.0))
                    .bg(color(BG_PANEL))
                    .border_1()
                    .border_color(color(BORDER_INPUT))
                    .shadow(menu_shadow())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(color(TEXT_PRIMARY))
                            .child(msg),
                    )
                    .child(
                        div()
                            .id("dismiss-toast")
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.toast = None;
                                    cx.notify();
                                }),
                            )
                            .text_size(px(12.0))
                            .text_color(color(TEXT_SECONDARY))
                            .child("×"),
                    );
                d.child(anim::slide_from_bottom_abs(
                    ("toast-anim", self.toast_seq),
                    220,
                    18.0,
                    14.0,
                    toast_el,
                ))
            })
            .child(render_floating_window_controls(
                window,
                light_top_right,
                controls_top,
                controls_right,
            ))
            .into_any_element()
    }
}

fn render_external_drop_overlay(app: &PrismApp, cx: &mut Context<PrismApp>) -> Option<AnyElement> {
    if !app.external_drag_active {
        return None;
    }
    let app_entity = cx.entity().clone();
    let is_workspace = matches!(&app.screen, AppScreen::Workspace(_));
    let count = app.external_drag_file_count;
    let headline = if is_workspace {
        if count > 1 {
            format!("Drop {count} items to add")
        } else {
            "Drop to add to project".to_string()
        }
    } else {
        "Drop to import project".to_string()
    };
    let subtitle = if is_workspace {
        "Release anywhere to add them to the Files sidebar"
    } else {
        "Release anywhere to import a folder or .tex file"
    };

    let backdrop_visual = if let Some(blur_img) = app.external_drag_backdrop_blur.clone() {
        div()
            .absolute()
            .inset_0()
            .size_full()
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        let _ = window.paint_image(
                            bounds,
                            gpui::Corners::default(),
                            blur_img.clone(),
                            0,
                            false,
                        );
                    },
                )
                .size_full(),
            )
            .child(div().absolute().inset_0().bg(color_alpha(0x00000048)))
    } else {
        div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(color_alpha(0x000000c2))
    };

    let exit_watcher = gpui::canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let e = app_entity.clone();
            window.on_mouse_event::<gpui::FileDropEvent>(move |ev, _, _, cx| {
                if matches!(ev, gpui::FileDropEvent::Exited) {
                    e.update(cx, |this, cx| {
                        this.clear_external_drag_overlay(cx);
                    });
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    let center_card = div()
        .px(px(44.0))
        .py(px(34.0))
        .rounded(px(22.0))
        .bg(color_alpha(0x15161ae8))
        .border_1()
        .border_color(color_alpha(0xade8f066))
        .shadow(menu_shadow())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.0))
        .child(crate::ui::assets::icon(
            "drop_files",
            64.0,
            color(crate::ui::theme::TOOLS_TEXT),
        ))
        .child(
            div()
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(TEXT_PRIMARY))
                .child(headline),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(color(TEXT_SECONDARY))
                .child(subtitle),
        );

    Some(
        div()
            .id("external-file-drop-overlay")
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_drag_move::<gpui::ExternalPaths>(cx.listener(
                |this, ev: &gpui::DragMoveEvent<gpui::ExternalPaths>, window, cx| {
                    let n = ev.drag(cx).paths().len();
                    let over_dock = matches!(
                        &this.screen,
                        AppScreen::Workspace(w)
                            if w.ai_dock_bounds.get().contains(&ev.event.position)
                    );
                    if over_dock {
                        this.clear_external_drag_overlay(cx);
                        this.start_ai_dock_drag_hover(n, window.scale_factor(), cx);
                    }
                },
            ))
            .on_drop::<gpui::ExternalPaths>(cx.listener(
                |this, paths: &gpui::ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    this.handle_external_paths_drop(paths.paths(), window, cx);
                },
            ))
            .child(backdrop_visual)
            .child(exit_watcher)
            .child(anim::pop_up_fade("drop-card-anim", 150, 8.0, center_card))
            .into_any_element(),
    )
}

fn render_modal(app: &PrismApp, cx: &mut Context<PrismApp>) -> Option<AnyElement> {
    let modal = app.modal.as_ref()?;
    let (title, hint, confirm_label) = match modal {
        ActiveModal::RenameProject(_) => ("Rename project", "Enter project name", "Rename"),
        ActiveModal::RenameSidebarItem { is_folder, .. } => {
            if *is_folder {
                ("Rename folder", "Enter new folder name", "Rename")
            } else {
                ("Rename file", "Enter new file name", "Rename")
            }
        }
        ActiveModal::ExportProject(_) => (
            "Export project files",
            "Paste destination directory path",
            "Export",
        ),
    };

    let card = div()
        .w(px(440.0))
        .p(px(20.0))
        .rounded(px(16.0))
        .bg(color(BG_PANEL))
        .border_1()
        .border_color(color(BORDER_DIVIDER))
        .shadow(menu_shadow())
        .flex()
        .flex_col()
        .gap(px(14.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(TEXT_PRIMARY))
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(color(TEXT_SECONDARY))
                .child(hint),
        )
        .child(
            div()
                .h(px(40.0))
                .px(px(12.0))
                .rounded(px(10.0))
                .bg(color(BG_APP))
                .border_1()
                .border_color(color(BORDER_INPUT))
                .flex()
                .items_center()
                .child(app.modal_input.clone()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(10.0))
                .child(
                    div()
                        .id("modal-cancel")
                        .h(px(34.0))
                        .px(px(14.0))
                        .rounded(radius_pill())
                        .bg(color(BG_ACTIVE))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .active(|s| s.opacity(0.75))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.modal = None;
                                cx.notify();
                            }),
                        )
                        .text_size(px(13.0))
                        .text_color(color(TEXT_PRIMARY))
                        .child("Cancel"),
                )
                .child(
                    div()
                        .id("modal-confirm")
                        .h(px(34.0))
                        .px(px(16.0))
                        .rounded(radius_pill())
                        .bg(color(N50))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N150)))
                        .active(|s| s.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.confirm_modal(cx);
                            }),
                        )
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(N900))
                        .child(confirm_label),
                ),
        );

    let backdrop = div()
        .absolute()
        .inset_0()
        .bg(color_alpha(0x00000099))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.modal = None;
                cx.notify();
            }),
        )
        .child(anim::slide_up_fade("modal-card-anim", 200, 14.0, card));

    Some(anim::fade_in("modal-backdrop-anim", 150, backdrop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_right_pane_width_respects_minimum_even_for_small_desired_or_narrow_window() {
        assert_eq!(clamp_right_pane_width(200.0, 1440.0, true, 280.0), MIN_RIGHT_PANE_WIDTH);
        assert_eq!(clamp_right_pane_width(300.0, 900.0, true, 280.0), MIN_RIGHT_PANE_WIDTH);
    }

    #[test]
    fn clamp_right_pane_width_caps_to_max_on_wide_window() {
        assert_eq!(
            clamp_right_pane_width(900.0, 1920.0, true, 280.0),
            MAX_RIGHT_PANE_WIDTH
        );
    }

    #[test]
    fn clamp_right_pane_width_caps_gracefully_against_window_width() {
        assert_eq!(clamp_right_pane_width(720.0, 1000.0, false, 280.0), 656.0);
    }

    #[test]
    fn default_right_pane_width_is_at_least_minimum() {
        assert!(DEFAULT_RIGHT_PANE_WIDTH >= MIN_RIGHT_PANE_WIDTH);
    }

    #[test]
    fn remap_path_prefix_handles_files_and_folders() {
        assert_eq!(
            remap_path_prefix("a.tex", "a.tex", "b.tex", false),
            Some("b.tex".to_string())
        );
        assert_eq!(remap_path_prefix("other.tex", "a.tex", "b.tex", false), None);
        assert_eq!(
            remap_path_prefix("sections", "sections", "chapters", true),
            Some("chapters".to_string())
        );
        assert_eq!(
            remap_path_prefix("sections/ch1/a.tex", "sections", "chapters", true),
            Some("chapters/ch1/a.tex".to_string())
        );
        assert_eq!(
            remap_path_prefix("sections_extra/a.tex", "sections", "chapters", true),
            None
        );
    }

    #[test]
    fn is_fast_scrolling_detects_high_velocity_and_large_jumps() {
        assert!(!is_fast_scrolling(0.0, 120.0, 720.0));
        assert!(!is_fast_scrolling(900.0, 600.0, 720.0));
        assert!(is_fast_scrolling(FAST_SCROLL_VELOCITY_PX_S, 100.0, 720.0));
        assert!(is_fast_scrolling(300.0, 720.0 * 3.0, 720.0));
    }

    #[test]
    fn package_download_progress_computes_fraction_and_percent() {
        let empty = PackageDownloadProgress {
            total: 0,
            completed: 0,
            succeeded: 0,
            failed: 0,
            current_package: None,
            packages: Vec::new(),
            completed_status: Vec::new(),
            active: false,
        };
        assert_eq!(empty.fraction(), 1.0);
        assert_eq!(empty.percent(), 100);

        let mut p = PackageDownloadProgress {
            total: 12,
            completed: 0,
            succeeded: 0,
            failed: 0,
            current_package: Some("pgfplots".to_string()),
            packages: Vec::new(),
            completed_status: Vec::new(),
            active: true,
        };
        assert_eq!(p.fraction(), 0.0);
        assert_eq!(p.percent(), 0);

        p.completed = 3;
        assert!((p.fraction() - 0.25).abs() < 0.001);
        assert_eq!(p.percent(), 25);

        p.completed = 12;
        assert_eq!(p.fraction(), 1.0);
        assert_eq!(p.percent(), 100);
    }
}
