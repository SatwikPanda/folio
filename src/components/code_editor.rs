use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, Corners, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, RenderImage, ScrollWheelEvent, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, Window, actions, div, fill, font, point,
    prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::latex::diff::DiffHunk;
use crate::latex::highlight::highlight_latex_line;
use crate::render::editor_blur::{
    EditorBlurCache, EditorBlurMetrics, EditorBlurRow, blend_rgb, editor_bottom_blur_config,
    editor_top_blur_config,
};
use crate::ui::assets::icon;
use crate::ui::theme::{
    BG_CODE, BG_PANEL, BORDER_INPUT, FONT_MONO, N450, TEXT_EDITOR_HINT, TEXT_PRIMARY,
    TEXT_SECONDARY, color, color_alpha, menu_shadow, radius_pill, ui_font_family,
};

actions!(
    prism_code_editor,
    [
        CeBackspace,
        CeBackspaceWord,
        CeDelete,
        CeLeft,
        CeRight,
        CeUp,
        CeDown,
        CeSelectLeft,
        CeSelectRight,
        CeSelectUp,
        CeSelectDown,
        CeSelectAll,
        CeHome,
        CeEnd,
        CeEnter,
        CeTab,
        CePaste,
        CeCopy,
        CeCut,
        CeUndo,
        CeRedo,
        CePageUp,
        CePageDown,
        CeToggleWordWrap,
    ]
);

pub fn bind_code_editor_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", CeBackspace, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-backspace", CeBackspaceWord, Some("LatexCodeEditor")),
        KeyBinding::new("alt-backspace", CeBackspaceWord, Some("LatexCodeEditor")),
        KeyBinding::new("delete", CeDelete, Some("LatexCodeEditor")),
        KeyBinding::new("left", CeLeft, Some("LatexCodeEditor")),
        KeyBinding::new("right", CeRight, Some("LatexCodeEditor")),
        KeyBinding::new("up", CeUp, Some("LatexCodeEditor")),
        KeyBinding::new("down", CeDown, Some("LatexCodeEditor")),
        KeyBinding::new("shift-left", CeSelectLeft, Some("LatexCodeEditor")),
        KeyBinding::new("shift-right", CeSelectRight, Some("LatexCodeEditor")),
        KeyBinding::new("shift-up", CeSelectUp, Some("LatexCodeEditor")),
        KeyBinding::new("shift-down", CeSelectDown, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-a", CeSelectAll, Some("LatexCodeEditor")),
        KeyBinding::new("cmd-a", CeSelectAll, Some("LatexCodeEditor")),
        KeyBinding::new("home", CeHome, Some("LatexCodeEditor")),
        KeyBinding::new("end", CeEnd, Some("LatexCodeEditor")),
        KeyBinding::new("enter", CeEnter, Some("LatexCodeEditor")),
        KeyBinding::new("tab", CeTab, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-v", CePaste, Some("LatexCodeEditor")),
        KeyBinding::new("cmd-v", CePaste, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-c", CeCopy, Some("LatexCodeEditor")),
        KeyBinding::new("cmd-c", CeCopy, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-x", CeCut, Some("LatexCodeEditor")),
        KeyBinding::new("cmd-x", CeCut, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-z", CeUndo, Some("LatexCodeEditor")),
        KeyBinding::new("cmd-z", CeUndo, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-y", CeRedo, Some("LatexCodeEditor")),
        KeyBinding::new("ctrl-shift-z", CeRedo, Some("LatexCodeEditor")),
        KeyBinding::new("cmd-shift-z", CeRedo, Some("LatexCodeEditor")),
        KeyBinding::new("pageup", CePageUp, Some("LatexCodeEditor")),
        KeyBinding::new("pagedown", CePageDown, Some("LatexCodeEditor")),
        KeyBinding::new("alt-z", CeToggleWordWrap, Some("LatexCodeEditor")),
    ]);
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum CodeEditorEvent {
    Changed,
    CursorMoved,
    AcceptDiffHunk(usize),
    RejectDiffHunk(usize),
    AcceptAllDiffHunks,
    RejectAllDiffHunks,
    FocusDiffHunk(usize),
}

#[derive(Debug, Clone)]
pub struct EditorInlineDiff {
    pub hunks: Vec<DiffHunk>,
    pub active_hunk_id: Option<usize>,
}

#[derive(Debug, Clone)]
enum DisplayRow {
    /// Ghost removed line rendered inline above its hunk's added lines (not in `self.content`).
    DiffRemoved {
        hunk_id: usize,
        old_line_num: usize,
        seg_text: String,
        is_first_of_line: bool,
        #[allow(dead_code)]
        is_first_row_of_hunk: bool,
    },
    /// Real line segment from `self.visual_rows[visual_row_idx]` (or `self.line_ranges[visual_row_idx]` when wrap is off).
    BufferRow {
        visual_row_idx: usize,
        hunk_id: Option<usize>,
        #[allow(dead_code)]
        is_first_row_of_hunk: bool,
    },
}

#[derive(Debug, Clone)]
struct DisplayRowLayout {
    display_rows: Vec<DisplayRow>,
    vis_to_display: Vec<usize>,
    hunk_first_display_row: Vec<(usize, usize)>,
}

use crate::ui::anim::{SCROLL_SETTLE_EPSILON, lenis_damp_step};

#[derive(Clone, Debug, PartialEq, Eq)]
struct LineRange {
    start: usize,
    end: usize, // excludes trailing '\n'
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VisualRow {
    line_idx: usize,
    seg_idx: usize,
    start: usize, // byte offset in self.content
    end: usize,   // byte offset in self.content
    is_first_of_line: bool,
    is_last_of_line: bool,
}

pub struct LatexCodeEditor {
    focus_handle: FocusHandle,
    content: String,
    all_ascii: bool,
    line_ranges: Vec<LineRange>,
    line_versions: Vec<u64>,
    next_line_version: u64,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    undo_stack: VecDeque<(String, Range<usize>)>,
    redo_stack: Vec<(String, Range<usize>)>,
    scroll_y: f32,
    target_scroll_y: f32,
    scroll_velocity: f32,
    last_scroll_frame: Option<Instant>,
    scroll_frame_scheduled: bool,
    line_height: f32,
    font_size: f32,
    gutter_width: f32,
    mono_font: gpui::Font,
    ui_font: gpui::Font,
    last_bounds: Option<Bounds<Pixels>>,
    last_shaped_lines: Vec<(usize, ShapedLine)>, // (visual_row_index, shaped)
    shaped_code_cache: HashMap<(usize, usize), (u64, ShapedLine)>,
    shaped_num_cache: HashMap<(usize, bool), ShapedLine>,
    cached_hint_line: Option<ShapedLine>,
    is_selecting: bool,
    scrollbar_dragging: bool,
    scrollbar_drag_grab_y: f32,
    scrollbar_hovered: bool,
    bottom_padding_px: f32,
    word_wrap: bool,
    visual_rows: Vec<VisualRow>,
    visual_rows_dirty: bool,
    cached_wrap_cols: usize,
    measured_char_width: Option<f32>,
    inline_diff: Option<EditorInlineDiff>,
    display_rows: Vec<DisplayRow>,
    vis_to_display: Vec<usize>,
    display_rows_dirty: bool,
    hunk_first_display_row: Vec<(usize, usize)>,
    cached_plus_marker: Option<ShapedLine>,
    cached_minus_marker: Option<ShapedLine>,
    progressive_blur_enabled: bool,
    blur_cache: EditorBlurCache,
}

impl EventEmitter<CodeEditorEvent> for LatexCodeEditor {}

impl LatexCodeEditor {
    pub fn new(cx: &mut Context<Self>, initial: &str) -> Self {
        let normalized = initial.replace("\r\n", "\n");
        let all_ascii = normalized.is_ascii();
        let line_ranges = compute_line_ranges(&normalized);
        let line_versions = vec![1; line_ranges.len()];
        Self {
            focus_handle: cx.focus_handle(),
            content: normalized,
            all_ascii,
            line_ranges,
            line_versions,
            next_line_version: 1,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            scroll_y: 0.0,
            target_scroll_y: 0.0,
            scroll_velocity: 0.0,
            last_scroll_frame: None,
            scroll_frame_scheduled: false,
            line_height: 22.0,
            font_size: 13.5,
            gutter_width: 48.0,
            mono_font: font(FONT_MONO),
            ui_font: font(ui_font_family()),
            last_bounds: None,
            last_shaped_lines: Vec::new(),
            shaped_code_cache: HashMap::new(),
            shaped_num_cache: HashMap::new(),
            cached_hint_line: None,
            is_selecting: false,
            scrollbar_dragging: false,
            scrollbar_drag_grab_y: 0.0,
            scrollbar_hovered: false,
            bottom_padding_px: 190.0,
            word_wrap: false,
            visual_rows: Vec::new(),
            visual_rows_dirty: true,
            cached_wrap_cols: 0,
            measured_char_width: None,
            inline_diff: None,
            display_rows: Vec::new(),
            vis_to_display: Vec::new(),
            display_rows_dirty: false,
            hunk_first_display_row: Vec::new(),
            cached_plus_marker: None,
            cached_minus_marker: None,
            progressive_blur_enabled: true,
            blur_cache: EditorBlurCache::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Returns 1-based `(start_line, end_line)` when the user has a non-empty selection,
    /// without allocating a copy of the selected text.
    pub fn selected_line_range(&self) -> Option<(usize, usize)> {
        let start = self.selected_range.start.min(self.selected_range.end);
        let end = self.selected_range.start.max(self.selected_range.end);
        if start >= end || end > self.content.len() {
            return None;
        }
        let slice = self.content.get(start..end)?;
        if slice.trim().is_empty() {
            return None;
        }
        let (s_line, _) = find_line_col(&self.line_ranges, self.content.len(), start);
        let (e_line, _) =
            find_line_col(&self.line_ranges, self.content.len(), end.saturating_sub(1));
        Some((s_line + 1, e_line + 1))
    }

    /// Returns 1-based `(start_line, end_line, selected_text)` when the user has a non-empty selection.
    pub fn selected_line_context(&self) -> Option<(usize, usize, String)> {
        let start = self.selected_range.start.min(self.selected_range.end);
        let end = self.selected_range.start.max(self.selected_range.end);
        if start >= end || end > self.content.len() {
            return None;
        }
        let slice = self.content.get(start..end)?;
        if slice.trim().is_empty() {
            return None;
        }
        let (s_line, _) = find_line_col(&self.line_ranges, self.content.len(), start);
        let (e_line, _) =
            find_line_col(&self.line_ranges, self.content.len(), end.saturating_sub(1));
        Some((s_line + 1, e_line + 1, slice.to_string()))
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let caret = self.cursor_offset();
            self.selected_range = caret..caret;
            self.selection_reversed = false;
            cx.emit(CodeEditorEvent::CursorMoved);
            cx.notify();
        }
    }

    pub fn selection_byte_range(&self) -> (usize, usize) {
        let len = self.content.len();
        let s = self.selected_range.start.min(self.selected_range.end).min(len);
        let e = self.selected_range.start.max(self.selected_range.end).min(len);
        (s, e)
    }

    #[allow(dead_code)]
    pub fn word_wrap_enabled(&self) -> bool {
        self.word_wrap
    }

    pub fn with_word_wrap(mut self, enabled: bool) -> Self {
        self.word_wrap = enabled;
        self.visual_rows_dirty = true;
        self
    }

    pub fn set_word_wrap(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.word_wrap != enabled {
            self.word_wrap = enabled;
            self.visual_rows_dirty = true;
            self.display_rows_dirty = self.inline_diff.is_some();
            self.shaped_code_cache.clear();
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub fn inline_diff_hunks(&self) -> &[DiffHunk] {
        self.inline_diff
            .as_ref()
            .map(|d| d.hunks.as_slice())
            .unwrap_or(&[])
    }

    pub fn active_hunk_id(&self) -> Option<usize> {
        self.inline_diff.as_ref().and_then(|d| d.active_hunk_id)
    }

    pub fn set_inline_diff(&mut self, hunks: Vec<DiffHunk>, cx: &mut Context<Self>) {
        if hunks.is_empty() {
            self.clear_inline_diff(cx);
            return;
        }
        let prev_active = self.inline_diff.as_ref().and_then(|d| d.active_hunk_id);
        let active_hunk_id = prev_active
            .filter(|id| hunks.iter().any(|h| h.id == *id))
            .or_else(|| hunks.first().map(|h| h.id));
        self.inline_diff = Some(EditorInlineDiff {
            hunks,
            active_hunk_id,
        });
        self.display_rows_dirty = true;
        self.bottom_padding_px = 248.0;
        self.ensure_layout_if_known();

        let viewport_h = self
            .last_bounds
            .map(|b| f32::from(b.size.height))
            .unwrap_or(500.0);
        let any_visible = self.hunk_first_display_row.iter().any(|&(_, disp_idx)| {
            let raw_y = disp_idx as f32 * self.line_height - self.scroll_y;
            raw_y >= 0.0 && raw_y < viewport_h - self.line_height
        });
        if any_visible {
            self.clamp_scroll();
        } else if let Some(&(_, first_disp)) = self
            .active_hunk_id()
            .and_then(|id| self.hunk_first_display_row.iter().find(|&&(hid, _)| hid == id))
            .or_else(|| self.hunk_first_display_row.first())
        {
            let target_y = (first_disp as f32 * self.line_height - viewport_h * 0.25)
                .max(0.0)
                .min(self.max_scroll_y());
            self.target_scroll_y = target_y;
        }
        cx.notify();
    }

    pub fn clear_inline_diff(&mut self, cx: &mut Context<Self>) {
        self.inline_diff = None;
        self.display_rows.clear();
        self.vis_to_display.clear();
        self.hunk_first_display_row.clear();
        self.display_rows_dirty = false;
        self.bottom_padding_px = 190.0;
        self.clamp_scroll();
        cx.notify();
    }

    pub fn set_progressive_blur_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.progressive_blur_enabled != enabled {
            self.progressive_blur_enabled = enabled;
            cx.notify();
        }
    }

    pub fn drain_blur_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.blur_cache.take_cached_images()
    }

    /// Replaces the full buffer text without resetting scroll, wiping undo history, or selecting all.
    pub fn replace_text_preserving_view(
        &mut self,
        new_text: &str,
        push_undo: bool,
        emit_changed: bool,
        cx: &mut Context<Self>,
    ) {
        if push_undo {
            self.push_undo();
        }
        let normalized: String = if new_text.contains('\r') {
            new_text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            new_text.to_string()
        };
        let new_ranges = compute_line_ranges(&normalized);
        self.update_line_caches_diff(&normalized, &new_ranges);

        let caret = clamp_char_boundary(&normalized, self.cursor_offset());
        self.all_ascii = normalized.is_ascii();
        self.content = normalized;
        self.line_ranges = new_ranges;
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.marked_range = None;
        self.visual_rows_dirty = true;
        self.display_rows_dirty = self.inline_diff.is_some();
        self.ensure_layout_if_known();
        self.clamp_scroll();

        if emit_changed {
            cx.emit(CodeEditorEvent::Changed);
        }
        cx.notify();
    }

    pub fn scroll_to_hunk(&mut self, hunk_id: usize, cx: &mut Context<Self>) {
        let Some(diff) = self.inline_diff.as_mut() else {
            return;
        };
        if !diff.hunks.iter().any(|h| h.id == hunk_id) {
            return;
        }
        diff.active_hunk_id = Some(hunk_id);
        self.ensure_layout_if_known();
        if let Some(&(_, disp_idx)) = self
            .hunk_first_display_row
            .iter()
            .find(|&&(id, _)| id == hunk_id)
        {
            let viewport_h = self
                .last_bounds
                .map(|b| f32::from(b.size.height))
                .unwrap_or(500.0);
            let usable_h = (viewport_h - 140.0).max(self.line_height * 3.0);
            let target_y = (disp_idx as f32 * self.line_height - usable_h * 0.5
                + self.line_height * 0.5)
                .max(0.0)
                .min(self.max_scroll_y());
            self.target_scroll_y = target_y;
        }
        cx.emit(CodeEditorEvent::FocusDiffHunk(hunk_id));
        cx.notify();
    }

    pub fn navigate_hunk(&mut self, delta: isize, cx: &mut Context<Self>) -> Option<usize> {
        let next_id = {
            let diff = self.inline_diff.as_ref()?;
            if diff.hunks.is_empty() {
                return None;
            }
            let len = diff.hunks.len() as isize;
            let cur = diff
                .active_hunk_id
                .and_then(|id| diff.hunks.iter().position(|h| h.id == id))
                .unwrap_or(0) as isize;
            let next_idx = (cur + delta).rem_euclid(len) as usize;
            diff.hunks[next_idx].id
        };
        self.scroll_to_hunk(next_id, cx);
        Some(next_id)
    }

    fn update_line_caches_diff(&mut self, new_text: &str, new_ranges: &[LineRange]) {
        let next_ver = self.next_line_version.wrapping_add(1);
        let mut bumped_any = false;
        let mut next_versions = Vec::with_capacity(new_ranges.len());

        for (idx, new_lr) in new_ranges.iter().enumerate() {
            let unchanged = self.line_ranges.get(idx).is_some_and(|old_lr| {
                self.content.get(old_lr.start..old_lr.end)
                    == new_text.get(new_lr.start..new_lr.end)
            });
            if unchanged && let Some(&old_ver) = self.line_versions.get(idx) {
                next_versions.push(old_ver);
            } else {
                next_versions.push(next_ver);
                bumped_any = true;
            }
        }

        if bumped_any {
            self.next_line_version = next_ver;
        }
        self.line_versions = next_versions;
        let new_len = new_ranges.len();
        self.shaped_code_cache.retain(|(l, _), (ver, _)| {
            *l < new_len && self.line_versions.get(*l).copied() == Some(*ver)
        });
    }

    pub fn replace_byte_range(
        &mut self,
        range: Range<usize>,
        replacement: &str,
        push_undo: bool,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_internal(range, replacement, push_undo, true, false, cx);
    }

    fn reset_line_caches(&mut self) {
        self.next_line_version = self.next_line_version.wrapping_add(1);
        self.line_versions
            .resize(self.line_ranges.len(), self.next_line_version);
        self.line_versions.fill(self.next_line_version);
        self.shaped_code_cache.clear();
    }

    pub fn set_text(&mut self, new_text: &str, cx: &mut Context<Self>) {
        let normalized = new_text.replace("\r\n", "\n");
        self.all_ascii = normalized.is_ascii();
        self.content = normalized;
        self.line_ranges = compute_line_ranges(&self.content);
        self.reset_line_caches();
        self.visual_rows_dirty = true;
        self.inline_diff = None;
        self.display_rows.clear();
        self.vis_to_display.clear();
        self.hunk_first_display_row.clear();
        self.display_rows_dirty = false;
        self.bottom_padding_px = 190.0;
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_y = 0.0;
        self.target_scroll_y = 0.0;
        self.scroll_velocity = 0.0;
        self.last_scroll_frame = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        cx.notify();
    }

    pub fn current_line_1based(&self) -> usize {
        self.line_col_for_offset(self.cursor_offset()).0 + 1
    }

    pub fn jump_to_line(&mut self, line_1based: usize, cx: &mut Context<Self>) {
        let idx = line_1based
            .saturating_sub(1)
            .min(self.line_ranges.len().saturating_sub(1));
        if let Some(lr) = self.line_ranges.get(idx) {
            let target_offset = lr.start;
            self.selected_range = target_offset..target_offset;
            self.selection_reversed = false;
            self.ensure_layout_if_known();
            let vis_idx = self.visual_row_for_offset(target_offset);
            let disp_idx = self.display_row_for_visual_row(vis_idx);
            let target_y = (disp_idx as f32 * self.line_height - 100.0).max(0.0);
            self.target_scroll_y = target_y.min(self.max_scroll_y());
            cx.emit(CodeEditorEvent::CursorMoved);
            cx.notify();
        }
    }

    fn current_wrap_cols(&self) -> Option<usize> {
        let bounds = self.last_bounds?;
        let char_w = self.measured_char_width.unwrap_or(self.font_size * 0.6);
        Some(compute_wrap_cols(
            f32::from(bounds.size.width),
            self.gutter_width,
            char_w,
        ))
    }

    fn ensure_visual_rows_if_known(&mut self) {
        if !self.word_wrap {
            return;
        }
        let Some(wrap_cols) = self.current_wrap_cols() else {
            return;
        };
        if self.visual_rows_dirty || self.cached_wrap_cols != wrap_cols {
            if self.cached_wrap_cols != wrap_cols {
                self.shaped_code_cache.clear();
            }
            self.visual_rows = compute_visual_rows(&self.content, &self.line_ranges, wrap_cols);
            self.cached_wrap_cols = wrap_cols;
            self.visual_rows_dirty = false;
            if self.inline_diff.is_some() {
                self.display_rows_dirty = true;
            }
        }
    }

    fn ensure_layout_if_known(&mut self) {
        self.ensure_visual_rows_if_known();
        if self.display_rows_dirty {
            if let Some(diff) = &self.inline_diff {
                let wrap_cols = self
                    .current_wrap_cols()
                    .unwrap_or_else(|| self.cached_wrap_cols.max(80));
                let use_wrap = self.word_wrap && !self.visual_rows.is_empty();
                let layout = compute_display_rows(
                    self.line_ranges.len(),
                    &self.visual_rows,
                    use_wrap,
                    diff,
                    wrap_cols,
                );
                self.display_rows = layout.display_rows;
                self.vis_to_display = layout.vis_to_display;
                self.hunk_first_display_row = layout.hunk_first_display_row;
            } else {
                self.display_rows.clear();
                self.vis_to_display.clear();
                self.hunk_first_display_row.clear();
            }
            self.display_rows_dirty = false;
        }
    }

    fn total_visual_rows(&self) -> usize {
        if self.word_wrap && !self.visual_rows.is_empty() {
            self.visual_rows.len().max(1)
        } else {
            self.line_ranges.len().max(1)
        }
    }

    fn total_display_rows(&self) -> usize {
        if self.inline_diff.is_some() && !self.display_rows.is_empty() {
            self.display_rows.len().max(1)
        } else {
            self.total_visual_rows()
        }
    }

    fn display_row_for_visual_row(&self, vis_idx: usize) -> usize {
        if self.inline_diff.is_some() && !self.vis_to_display.is_empty() {
            self.vis_to_display
                .get(vis_idx)
                .copied()
                .unwrap_or_else(|| self.display_rows.len().saturating_sub(1))
        } else {
            vis_idx
        }
    }

    fn visual_row_for_offset(&self, offset: usize) -> usize {
        if !self.word_wrap || self.visual_rows.is_empty() {
            return self.line_col_for_offset(offset).0;
        }
        find_visual_row_for_offset(
            &self.visual_rows,
            &self.line_ranges,
            self.content.len(),
            offset,
        )
    }

    fn offset_in_visual_row(&self, vis_idx: usize, col_chars: usize) -> usize {
        let row = &self.visual_rows[vis_idx];
        let seg = &self.content[row.start..row.end];
        let rel_byte = seg
            .char_indices()
            .nth(col_chars)
            .map(|(b, _)| b)
            .unwrap_or(seg.len());
        row.start + rel_byte
    }

    fn total_content_height(&self) -> f32 {
        self.total_display_rows() as f32 * self.line_height + self.bottom_padding_px
    }

    fn max_scroll_y(&self) -> f32 {
        let viewport_h = self
            .last_bounds
            .map(|b| f32::from(b.size.height))
            .unwrap_or(500.0);
        (self.total_content_height() - viewport_h).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let max_y = self.max_scroll_y();
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        self.target_scroll_y = self.target_scroll_y.clamp(0.0, max_y);
    }

    fn stop_smooth_scroll(&mut self) {
        self.target_scroll_y = self.scroll_y;
        self.scroll_velocity = 0.0;
        self.last_scroll_frame = None;
    }

    fn schedule_smooth_scroll_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.scroll_frame_scheduled {
            return;
        }
        self.scroll_frame_scheduled = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.scroll_frame_scheduled = false;
                this.tick_smooth_scroll(window, cx);
            });
        });
    }

    fn tick_smooth_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let max_y = self.max_scroll_y();
        self.target_scroll_y = self.target_scroll_y.clamp(0.0, max_y);
        let now = Instant::now();
        let dt = self
            .last_scroll_frame
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(1.0 / 60.0);
        self.last_scroll_frame = Some(now);

        let (next_y, velocity, settled) = lenis_damp_step(self.scroll_y, self.target_scroll_y, dt);
        self.scroll_y = next_y.clamp(0.0, max_y);
        self.scroll_velocity = velocity;
        cx.notify();

        if settled {
            self.last_scroll_frame = None;
            self.scroll_velocity = 0.0;
        } else {
            self.schedule_smooth_scroll_frame(window, cx);
        }
    }

    fn ensure_cursor_visible(&mut self) {
        self.ensure_layout_if_known();
        let vis_idx = self.visual_row_for_offset(self.cursor_offset());
        let disp_idx = self.display_row_for_visual_row(vis_idx);
        let line_top = disp_idx as f32 * self.line_height;
        let line_bottom = line_top + self.line_height;
        let viewport_h = self
            .last_bounds
            .map(|b| f32::from(b.size.height))
            .unwrap_or(500.0);
        let usable_h = (viewport_h - 140.0).max(self.line_height * 3.0);
        if line_top < self.target_scroll_y {
            self.target_scroll_y = line_top;
        } else if line_bottom > self.target_scroll_y + usable_h {
            self.target_scroll_y = line_bottom - usable_h;
        }
        self.clamp_scroll();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn line_col_for_offset(&self, offset: usize) -> (usize, usize) {
        find_line_col(&self.line_ranges, self.content.len(), offset)
    }

    fn offset_for_line_col(&self, line_idx: usize, col_bytes: usize) -> usize {
        let idx = line_idx.min(self.line_ranges.len().saturating_sub(1));
        let lr = &self.line_ranges[idx];
        let line_str = &self.content[lr.start..lr.end];
        let mut clamped = col_bytes.min(line_str.len());
        while clamped > 0 && !line_str.is_char_boundary(clamped) {
            clamped -= 1;
        }
        lr.start + clamped
    }

    fn push_undo(&mut self) {
        self.undo_stack
            .push_back((self.content.clone(), self.selected_range.clone()));
        if self.undo_stack.len() > 200 {
            self.undo_stack.pop_front();
        }
        self.redo_stack.clear();
    }

    fn apply_edit(&mut self, range: Range<usize>, insert: &str, cx: &mut Context<Self>) {
        self.apply_edit_internal(range, insert, true, false, true, cx);
    }

    fn apply_edit_internal(
        &mut self,
        range: Range<usize>,
        insert: &str,
        push_undo: bool,
        select_replacement: bool,
        scroll_to_cursor: bool,
        cx: &mut Context<Self>,
    ) {
        if push_undo {
            self.push_undo();
        }
        let clean: Cow<'_, str> = if insert.contains('\r') {
            Cow::Owned(insert.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            Cow::Borrowed(insert)
        };
        let clamped = clamp_char_range(&self.content, range);
        let start = clamped.start;
        let end = clamped.end;
        let edit_start_line = self.line_col_for_offset(start).0;
        let edit_end_line = self.line_col_for_offset(end).0;
        let old_newlines = self.content[start..end]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        let new_newlines = clean.bytes().filter(|&b| b == b'\n').count();
        let line_delta = new_newlines as isize - old_newlines as isize;
        let had_newline_removed = old_newlines > 0;
        let has_newline_inserted = new_newlines > 0;
        let removed_non_ascii = !self.content[start..end].is_ascii();

        self.content.replace_range(start..end, &clean);
        if self.all_ascii && !clean.is_ascii() {
            self.all_ascii = false;
        } else if !self.all_ascii && removed_non_ascii {
            self.all_ascii = self.content.is_ascii();
        }

        if !had_newline_removed && !has_newline_inserted {
            let (line_idx, _) = self.line_col_for_offset(start);
            let delta = clean.len() as isize - (end - start) as isize;
            let new_end = (self.line_ranges[line_idx].end as isize + delta) as usize;
            apply_single_line_range_update(&mut self.line_ranges, line_idx, new_end, delta);
            self.next_line_version = self.next_line_version.wrapping_add(1);
            if let Some(v) = self.line_versions.get_mut(line_idx) {
                *v = self.next_line_version;
            }
            self.shaped_code_cache.retain(|(l, _), _| *l != line_idx);
        } else {
            self.line_ranges = compute_line_ranges(&self.content);
            self.reset_line_caches();
        }

        self.visual_rows_dirty = true;
        let mut accepted_hunk_ids = Vec::new();
        if let Some(diff) = self.inline_diff.as_mut() {
            let mut remaining = Vec::with_capacity(diff.hunks.len());
            for mut h in diff.hunks.drain(..) {
                let overlaps = if h.new_start_line == h.new_end_line {
                    edit_start_line <= h.new_start_line && h.new_start_line <= edit_end_line
                } else {
                    h.new_start_line <= edit_end_line && edit_start_line < h.new_end_line
                };
                if overlaps {
                    accepted_hunk_ids.push(h.id);
                } else {
                    if h.new_start_line > edit_end_line {
                        h.new_start_line =
                            (h.new_start_line as isize + line_delta).max(0) as usize;
                        h.new_end_line = (h.new_end_line as isize + line_delta).max(0) as usize;
                    }
                    remaining.push(h);
                }
            }
            if remaining.is_empty() {
                self.inline_diff = None;
                self.display_rows.clear();
                self.vis_to_display.clear();
                self.hunk_first_display_row.clear();
                self.display_rows_dirty = false;
                self.bottom_padding_px = 190.0;
            } else {
                if let Some(active) = diff.active_hunk_id
                    && !remaining.iter().any(|h| h.id == active)
                {
                    diff.active_hunk_id = Some(remaining[0].id);
                }
                diff.hunks = remaining;
                self.display_rows_dirty = true;
            }
        }

        let new_end = start + clean.len();
        self.selected_range = if select_replacement {
            start..new_end
        } else {
            new_end..new_end
        };
        self.selection_reversed = false;
        self.marked_range = None;
        if scroll_to_cursor {
            self.ensure_cursor_visible();
        } else if self.display_rows_dirty {
            self.ensure_layout_if_known();
        }
        for id in accepted_hunk_ids {
            cx.emit(CodeEditorEvent::AcceptDiffHunk(id));
        }
        cx.emit(CodeEditorEvent::Changed);
        cx.emit(CodeEditorEvent::CursorMoved);
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = offset.min(self.content.len());
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        self.ensure_cursor_visible();
        cx.emit(CodeEditorEvent::CursorMoved);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = offset.min(self.content.len());
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        prev_grapheme_boundary(&self.content, offset)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        next_grapheme_boundary(&self.content, offset)
    }

    fn left(&mut self, _: &CeLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &CeRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn up(&mut self, _: &CeUp, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            if vis_idx > 0 {
                let row = &self.visual_rows[vis_idx];
                let col_chars = self.content[row.start..cursor.clamp(row.start, row.end)]
                    .chars()
                    .count();
                self.move_to(self.offset_in_visual_row(vis_idx - 1, col_chars), cx);
            } else {
                self.move_to(0, cx);
            }
            return;
        }
        let (line, col) = self.line_col_for_offset(cursor);
        if line > 0 {
            self.move_to(self.offset_for_line_col(line - 1, col), cx);
        } else {
            self.move_to(0, cx);
        }
    }

    fn down(&mut self, _: &CeDown, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            if vis_idx + 1 < self.visual_rows.len() {
                let row = &self.visual_rows[vis_idx];
                let col_chars = self.content[row.start..cursor.clamp(row.start, row.end)]
                    .chars()
                    .count();
                self.move_to(self.offset_in_visual_row(vis_idx + 1, col_chars), cx);
            } else {
                self.move_to(self.content.len(), cx);
            }
            return;
        }
        let (line, col) = self.line_col_for_offset(cursor);
        if line + 1 < self.line_ranges.len() {
            self.move_to(self.offset_for_line_col(line + 1, col), cx);
        } else {
            self.move_to(self.content.len(), cx);
        }
    }

    fn select_left(&mut self, _: &CeSelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &CeSelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_up(&mut self, _: &CeSelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            let target = if vis_idx > 0 {
                let row = &self.visual_rows[vis_idx];
                let col_chars = self.content[row.start..cursor.clamp(row.start, row.end)]
                    .chars()
                    .count();
                self.offset_in_visual_row(vis_idx - 1, col_chars)
            } else {
                0
            };
            self.select_to(target, cx);
            return;
        }
        let (line, col) = self.line_col_for_offset(cursor);
        let target = if line > 0 {
            self.offset_for_line_col(line - 1, col)
        } else {
            0
        };
        self.select_to(target, cx);
    }

    fn select_down(&mut self, _: &CeSelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            let target = if vis_idx + 1 < self.visual_rows.len() {
                let row = &self.visual_rows[vis_idx];
                let col_chars = self.content[row.start..cursor.clamp(row.start, row.end)]
                    .chars()
                    .count();
                self.offset_in_visual_row(vis_idx + 1, col_chars)
            } else {
                self.content.len()
            };
            self.select_to(target, cx);
            return;
        }
        let (line, col) = self.line_col_for_offset(cursor);
        let target = if line + 1 < self.line_ranges.len() {
            self.offset_for_line_col(line + 1, col)
        } else {
            self.content.len()
        };
        self.select_to(target, cx);
    }

    fn select_all(&mut self, _: &CeSelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn home(&mut self, _: &CeHome, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            let row = &self.visual_rows[vis_idx];
            let lr = &self.line_ranges[row.line_idx];
            let target = if cursor == row.start {
                lr.start
            } else {
                row.start
            };
            self.move_to(target, cx);
            return;
        }
        let (line, _) = self.line_col_for_offset(cursor);
        self.move_to(self.line_ranges[line].start, cx);
    }

    fn end(&mut self, _: &CeEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            let row = &self.visual_rows[vis_idx];
            let lr = &self.line_ranges[row.line_idx];
            let target = if cursor == row.end { lr.end } else { row.end };
            self.move_to(target, cx);
            return;
        }
        let (line, _) = self.line_col_for_offset(cursor);
        self.move_to(self.line_ranges[line].end, cx);
    }

    fn page_up(&mut self, _: &CePageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            let row = &self.visual_rows[vis_idx];
            let col_chars = self.content[row.start..cursor.clamp(row.start, row.end)]
                .chars()
                .count();
            let target_vis = vis_idx.saturating_sub(20);
            self.move_to(self.offset_in_visual_row(target_vis, col_chars), cx);
            return;
        }
        let (line, col) = self.line_col_for_offset(cursor);
        let target_line = line.saturating_sub(20);
        self.move_to(self.offset_for_line_col(target_line, col), cx);
    }

    fn page_down(&mut self, _: &CePageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.ensure_visual_rows_if_known();
        let cursor = self.cursor_offset();
        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = self.visual_row_for_offset(cursor);
            let row = &self.visual_rows[vis_idx];
            let col_chars = self.content[row.start..cursor.clamp(row.start, row.end)]
                .chars()
                .count();
            let target_vis = (vis_idx + 20).min(self.visual_rows.len().saturating_sub(1));
            self.move_to(self.offset_in_visual_row(target_vis, col_chars), cx);
            return;
        }
        let (line, col) = self.line_col_for_offset(cursor);
        let target_line = (line + 20).min(self.line_ranges.len().saturating_sub(1));
        self.move_to(self.offset_for_line_col(target_line, col), cx);
    }

    fn enter(&mut self, _: &CeEnter, _: &mut Window, cx: &mut Context<Self>) {
        let (line_idx, _) = self.line_col_for_offset(self.selected_range.start);
        let lr = &self.line_ranges[line_idx];
        let indent: String = self.content[lr.start..lr.end]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let insert = format!("\n{indent}");
        self.apply_edit(self.selected_range.clone(), &insert, cx);
    }

    fn tab(&mut self, _: &CeTab, _: &mut Window, cx: &mut Context<Self>) {
        self.apply_edit(self.selected_range.clone(), "  ", cx);
    }

    fn backspace(&mut self, _: &CeBackspace, _: &mut Window, cx: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            prev..self.cursor_offset()
        } else {
            self.selected_range.clone()
        };
        if !range.is_empty() {
            self.apply_edit(range, "", cx);
        }
    }

    fn backspace_word(&mut self, _: &CeBackspaceWord, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            self.apply_edit(self.selected_range.clone(), "", cx);
            return;
        }
        let cursor = self.cursor_offset();
        let prev = prev_word_boundary(&self.content, cursor);
        if prev < cursor {
            self.apply_edit(prev..cursor, "", cx);
        }
    }

    fn toggle_word_wrap(&mut self, _: &CeToggleWordWrap, _: &mut Window, cx: &mut Context<Self>) {
        self.word_wrap = !self.word_wrap;
        self.visual_rows_dirty = true;
        self.display_rows_dirty = self.inline_diff.is_some();
        self.shaped_code_cache.clear();
        self.ensure_cursor_visible();
        self.clamp_scroll();
        cx.notify();
    }

    fn delete(&mut self, _: &CeDelete, _: &mut Window, cx: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            self.cursor_offset()..next
        } else {
            self.selected_range.clone()
        };
        if !range.is_empty() {
            self.apply_edit(range, "", cx);
        }
    }

    fn paste(&mut self, _: &CePaste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.apply_edit(self.selected_range.clone(), &text, cx);
        }
    }

    fn copy(&mut self, _: &CeCopy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &CeCut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.apply_edit(self.selected_range.clone(), "", cx);
        }
    }

    fn undo(&mut self, _: &CeUndo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((prev_text, prev_sel)) = self.undo_stack.pop_back() {
            self.redo_stack
                .push((self.content.clone(), self.selected_range.clone()));
            self.all_ascii = prev_text.is_ascii();
            self.content = prev_text;
            self.line_ranges = compute_line_ranges(&self.content);
            self.reset_line_caches();
            self.visual_rows_dirty = true;
            self.display_rows_dirty = self.inline_diff.is_some();
            self.selected_range = prev_sel;
            self.selection_reversed = false;
            self.ensure_cursor_visible();
            cx.emit(CodeEditorEvent::Changed);
            cx.notify();
        }
    }

    fn redo(&mut self, _: &CeRedo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((next_text, next_sel)) = self.redo_stack.pop() {
            self.undo_stack
                .push_back((self.content.clone(), self.selected_range.clone()));
            self.all_ascii = next_text.is_ascii();
            self.content = next_text;
            self.line_ranges = compute_line_ranges(&self.content);
            self.reset_line_caches();
            self.visual_rows_dirty = true;
            self.display_rows_dirty = self.inline_diff.is_some();
            self.selected_range = next_sel;
            self.selection_reversed = false;
            self.ensure_cursor_visible();
            cx.emit(CodeEditorEvent::Changed);
            cx.notify();
        }
    }

    fn offset_for_mouse_position(&self, pos: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        let rel_y = f32::from(pos.y - bounds.top()) + self.scroll_y;
        let text_left = bounds.left() + px(self.gutter_width + 12.0);
        let rel_x = (pos.x - text_left).max(px(0.0));

        if self.inline_diff.is_some() && !self.display_rows.is_empty() {
            let disp_idx = ((rel_y / self.line_height).floor() as isize)
                .clamp(0, self.display_rows.len().saturating_sub(1) as isize)
                as usize;
            return match &self.display_rows[disp_idx] {
                DisplayRow::DiffRemoved { hunk_id, .. } => {
                    let line_idx = self
                        .inline_diff
                        .as_ref()
                        .and_then(|d| d.hunks.iter().find(|h| h.id == *hunk_id))
                        .map(|h| h.new_start_line)
                        .unwrap_or(0);
                    if let Some(lr) = self.line_ranges.get(line_idx) {
                        lr.start.min(self.content.len())
                    } else {
                        self.content.len()
                    }
                }
                DisplayRow::BufferRow { visual_row_idx, .. } => {
                    let vis_idx = *visual_row_idx;
                    if self.word_wrap && !self.visual_rows.is_empty() {
                        let Some(row) = self.visual_rows.get(vis_idx) else {
                            return 0;
                        };
                        if let Some((_, shaped)) = self
                            .last_shaped_lines
                            .iter()
                            .find(|(idx, _)| *idx == disp_idx)
                        {
                            let col = shaped.closest_index_for_x(rel_x).min(row.end - row.start);
                            return row.start + col;
                        }
                        return row.start;
                    }
                    let Some(lr) = self.line_ranges.get(vis_idx) else {
                        return 0;
                    };
                    if let Some((_, shaped)) = self
                        .last_shaped_lines
                        .iter()
                        .find(|(idx, _)| *idx == disp_idx)
                    {
                        let col = shaped.closest_index_for_x(rel_x).min(lr.end - lr.start);
                        return lr.start + col;
                    }
                    lr.start
                }
            };
        }

        if self.word_wrap && !self.visual_rows.is_empty() {
            let vis_idx = ((rel_y / self.line_height).floor() as isize)
                .clamp(0, self.visual_rows.len().saturating_sub(1) as isize)
                as usize;
            let row = &self.visual_rows[vis_idx];
            if let Some((_, shaped)) = self
                .last_shaped_lines
                .iter()
                .find(|(idx, _)| *idx == vis_idx)
            {
                let col = shaped.closest_index_for_x(rel_x).min(row.end - row.start);
                return row.start + col;
            }
            return row.start;
        }

        let line_idx = ((rel_y / self.line_height).floor() as isize)
            .clamp(0, self.line_ranges.len().saturating_sub(1) as isize)
            as usize;
        let lr = &self.line_ranges[line_idx];
        if let Some((_, shaped)) = self
            .last_shaped_lines
            .iter()
            .find(|(idx, _)| *idx == line_idx)
        {
            let col = shaped.closest_index_for_x(rel_x).min(lr.end - lr.start);
            return lr.start + col;
        }
        lr.start
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        self.stop_smooth_scroll();
        if let Some(bounds) = self.last_bounds {
            let viewport_h = f32::from(bounds.size.height);
            let content_h = self.total_content_height();
            if event.position.x >= bounds.right() - px(16.0)
                && let Some((thumb_y, thumb_h)) =
                    compute_editor_scrollbar_geometry(viewport_h, content_h, self.scroll_y)
            {
                let local_y = f32::from(event.position.y - bounds.top());
                self.scrollbar_dragging = true;
                self.is_selecting = false;
                cx.stop_propagation();
                if local_y >= thumb_y && local_y <= thumb_y + thumb_h {
                    self.scrollbar_drag_grab_y = local_y - thumb_y;
                } else {
                    self.scrollbar_drag_grab_y = thumb_h * 0.5;
                    let next_y = editor_scroll_y_for_thumb_drag(
                        local_y,
                        self.scrollbar_drag_grab_y,
                        viewport_h,
                        content_h,
                        thumb_h,
                    );
                    self.scroll_y = next_y;
                    self.target_scroll_y = next_y;
                }
                cx.notify();
                return;
            }
        }
        self.is_selecting = true;
        let offset = self.offset_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.scrollbar_dragging {
            self.scrollbar_dragging = false;
            cx.notify();
        }
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.scrollbar_dragging
            && let Some(bounds) = self.last_bounds
        {
            let viewport_h = f32::from(bounds.size.height);
            let content_h = self.total_content_height();
            if let Some((_, thumb_h)) =
                compute_editor_scrollbar_geometry(viewport_h, content_h, self.scroll_y)
            {
                let local_y = f32::from(event.position.y - bounds.top());
                let next_y = editor_scroll_y_for_thumb_drag(
                    local_y,
                    self.scrollbar_drag_grab_y,
                    viewport_h,
                    content_h,
                    thumb_h,
                );
                self.scroll_y = next_y;
                self.target_scroll_y = next_y;
                cx.notify();
            }
            return;
        }
        let hovered = self.last_bounds.is_some_and(|b| {
            event.position.x >= b.right() - px(16.0)
                && event.position.x <= b.right()
                && compute_editor_scrollbar_geometry(
                    f32::from(b.size.height),
                    self.total_content_height(),
                    self.scroll_y,
                )
                .is_some()
        });
        if hovered != self.scrollbar_hovered {
            self.scrollbar_hovered = hovered;
            cx.notify();
        }
        if self.is_selecting {
            let offset = self.offset_for_mouse_position(event.position);
            if offset != self.cursor_offset() {
                self.select_to(offset, cx);
            }
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta_px = match event.delta {
            gpui::ScrollDelta::Lines(p) => -p.y * self.line_height * 2.5,
            gpui::ScrollDelta::Pixels(p) => -f32::from(p.y),
        };
        self.target_scroll_y = (self.target_scroll_y + delta_px).clamp(0.0, self.max_scroll_y());
        if (self.target_scroll_y - self.scroll_y).abs() > SCROLL_SETTLE_EPSILON {
            if self.last_scroll_frame.is_none() {
                self.last_scroll_frame = Some(Instant::now());
            }
            self.schedule_smooth_scroll_frame(window, cx);
            cx.notify();
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        if self.all_ascii {
            return offset.min(self.content.len());
        }
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        if self.all_ascii {
            return offset.min(self.content.len());
        }
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }
}

impl EntityInputHandler for LatexCodeEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.apply_edit(range, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.apply_edit(range.clone(), new_text, cx);
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        }
        if let Some(sel_u16) = new_selected_range_utf16 {
            let new_r = self.range_from_utf16(&sel_u16);
            self.selected_range = (new_r.start + range.start)..(new_r.end + range.start);
        }
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(bounds.origin, size(px(80.0), px(self.line_height))))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let off = self.offset_for_mouse_position(point);
        Some(self.offset_to_utf16(off))
    }
}

struct CodeEditorElement {
    editor: Entity<LatexCodeEditor>,
}

struct PaintedLine {
    display_idx: usize,
    is_buffer_row: bool,
    diff_marker_shaped: Option<ShapedLine>,
    line_num_shaped: Option<ShapedLine>,
    y: Pixels,
    code_shaped: Option<ShapedLine>,
    hint_shaped: Option<ShapedLine>,
}

struct CodePrepaintState {
    lines: Vec<PaintedLine>,
    quads: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    has_diff: bool,
    new_num_shapes: Vec<((usize, bool), ShapedLine)>,
    new_code_shapes: Vec<((usize, usize), u64, ShapedLine)>,
    new_hint_line: Option<ShapedLine>,
    new_plus_marker: Option<ShapedLine>,
    new_minus_marker: Option<ShapedLine>,
    new_char_width: Option<f32>,
    new_visual_rows: Option<(Vec<VisualRow>, usize)>,
    new_display_layout: Option<DisplayRowLayout>,
}

impl IntoElement for CodeEditorElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CodeEditorElement {
    type RequestLayoutState = ();
    type PrepaintState = CodePrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let ed = self.editor.read(cx);
        let lh = ed.line_height;
        let font_sz = px(ed.font_size);
        let gutter_w = ed.gutter_width;

        let mut new_char_width = None;
        let char_w = if let Some(cw) = ed.measured_char_width {
            cw
        } else {
            let sample: SharedString = "MMMMMMMMMM".into();
            let runs = [TextRun {
                len: sample.len(),
                font: ed.mono_font.clone(),
                color: color(TEXT_PRIMARY),
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
            let shaped = window
                .text_system()
                .shape_line(sample, font_sz, &runs, None);
            let measured = f32::from(shaped.width) / 10.0;
            let cw = if measured > 1.0 {
                measured
            } else {
                ed.font_size * 0.6
            };
            new_char_width = Some(cw);
            cw
        };

        let mut fresh_visual_rows: Option<Vec<VisualRow>> = None;
        let mut new_visual_rows: Option<(Vec<VisualRow>, usize)> = None;
        let mut wrap_cache_valid = true;
        let wrap_cols = compute_wrap_cols(f32::from(bounds.size.width), gutter_w, char_w);

        if ed.word_wrap {
            if ed.cached_wrap_cols != wrap_cols {
                wrap_cache_valid = false;
            }
            if ed.visual_rows_dirty || ed.cached_wrap_cols != wrap_cols {
                let rows = compute_visual_rows(&ed.content, &ed.line_ranges, wrap_cols);
                new_visual_rows = Some((rows.clone(), wrap_cols));
                fresh_visual_rows = Some(rows);
            }
        }

        let active_visual_rows: &[VisualRow] = if ed.word_wrap {
            fresh_visual_rows
                .as_deref()
                .unwrap_or(ed.visual_rows.as_slice())
        } else {
            &[]
        };
        let use_wrap = ed.word_wrap && !active_visual_rows.is_empty();

        let active_diff = ed.inline_diff.as_ref().filter(|d| !d.hunks.is_empty());
        let has_diff = active_diff.is_some();
        let active_hunk_id = active_diff.and_then(|d| d.active_hunk_id);

        let mut fresh_display_layout: Option<DisplayRowLayout> = None;
        let mut new_display_layout: Option<DisplayRowLayout> = None;
        if let Some(diff) = active_diff {
            if ed.display_rows_dirty
                || ed.display_rows.is_empty()
                || new_visual_rows.is_some()
                || (ed.word_wrap && !wrap_cache_valid)
            {
                let layout = compute_display_rows(
                    ed.line_ranges.len(),
                    active_visual_rows,
                    use_wrap,
                    diff,
                    wrap_cols,
                );
                new_display_layout = Some(layout.clone());
                fresh_display_layout = Some(layout);
            }
        }

        let active_display_rows: Option<&[DisplayRow]> = if has_diff {
            Some(
                fresh_display_layout
                    .as_ref()
                    .map(|l| l.display_rows.as_slice())
                    .unwrap_or(ed.display_rows.as_slice()),
            )
        } else {
            None
        };

        let row_count = if let Some(drows) = active_display_rows {
            drows.len()
        } else if use_wrap {
            active_visual_rows.len()
        } else {
            ed.line_ranges.len()
        };
        let _total_rows = row_count.max(1);

        let viewport_h = f32::from(bounds.size.height).max(1.0);
        let first_row = (ed.scroll_y / lh).floor().max(0.0) as usize;
        let visible_count = ((viewport_h / lh).ceil() as usize) + 2;
        let last_row = (first_row + visible_count).min(row_count);
        let first_row = first_row.min(last_row);

        let cursor_offset = ed.cursor_offset();
        let (active_line_idx, _) = ed.line_col_for_offset(cursor_offset);
        let cursor_vis_row = if use_wrap {
            find_visual_row_for_offset(
                active_visual_rows,
                &ed.line_ranges,
                ed.content.len(),
                cursor_offset,
            )
        } else {
            active_line_idx
        };
        let is_focused = ed.focus_handle.is_focused(window);
        let sel = ed.selected_range.clone();

        let mut quads = Vec::new();
        let mut painted_lines = Vec::with_capacity(last_row.saturating_sub(first_row));
        let mut cursor_quad = None;
        let mut new_num_shapes = Vec::new();
        let mut new_code_shapes = Vec::new();
        let mut new_hint_line = None;
        let mut new_plus_marker = None;
        let mut new_minus_marker = None;
        let mut cached_plus = ed.cached_plus_marker.clone();
        let mut cached_minus = ed.cached_minus_marker.clone();
        let mut last_highlighted: Option<(usize, Vec<TextRun>)> = None;

        for disp_idx in first_row..last_row {
            let y = bounds.top() + px(disp_idx as f32 * lh - ed.scroll_y);

            let (vis_idx, hunk_id) = if let Some(drows) = active_display_rows {
                match &drows[disp_idx] {
                    DisplayRow::DiffRemoved {
                        old_line_num,
                        seg_text,
                        is_first_of_line,
                        ..
                    } => {
                        // Full-row removed tint + left accent bar
                        quads.push(fill(
                            Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(lh))),
                            color_alpha(0xff3d2f22),
                        ));
                        quads.push(fill(
                            Bounds::new(point(bounds.left(), y), size(px(3.0), px(lh))),
                            color(0xff3d2f),
                        ));

                        let diff_marker_shaped = if *is_first_of_line {
                            if let Some(m) = &cached_minus {
                                Some(m.clone())
                            } else {
                                let txt: SharedString = "-".into();
                                let runs = [TextRun {
                                    len: txt.len(),
                                    font: ed.mono_font.clone(),
                                    color: color(0xff7b72),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                }];
                                let shaped = window
                                    .text_system()
                                    .shape_line(txt, px(12.5), &runs, None);
                                new_minus_marker = Some(shaped.clone());
                                cached_minus = Some(shaped.clone());
                                Some(shaped)
                            }
                        } else {
                            None
                        };

                        let line_num_shaped = if *is_first_of_line {
                            let num_text: SharedString = format!("{old_line_num}").into();
                            let num_runs = [TextRun {
                                len: num_text.len(),
                                font: ed.mono_font.clone(),
                                color: color(N450),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }];
                            Some(window.text_system().shape_line(
                                num_text,
                                px(12.5),
                                &num_runs,
                                None,
                            ))
                        } else {
                            None
                        };

                        let code_shaped = if !seg_text.is_empty() {
                            let mut runs = highlight_latex_line(seg_text, &ed.mono_font);
                            for run in &mut runs {
                                run.color.a *= 0.68;
                            }
                            let shared: SharedString = seg_text.clone().into();
                            Some(
                                window
                                    .text_system()
                                    .shape_line(shared, font_sz, &runs, None),
                            )
                        } else {
                            None
                        };

                        painted_lines.push(PaintedLine {
                            display_idx: disp_idx,
                            is_buffer_row: false,
                            diff_marker_shaped,
                            line_num_shaped,
                            y,
                            code_shaped,
                            hint_shaped: None,
                        });
                        continue;
                    }
                    DisplayRow::BufferRow {
                        visual_row_idx,
                        hunk_id,
                        ..
                    } => (*visual_row_idx, *hunk_id),
                }
            } else {
                (disp_idx, None)
            };

            let row = if use_wrap {
                active_visual_rows[vis_idx].clone()
            } else {
                let lr = &ed.line_ranges[vis_idx];
                VisualRow {
                    line_idx: vis_idx,
                    seg_idx: 0,
                    start: lr.start,
                    end: lr.end,
                    is_first_of_line: true,
                    is_last_of_line: true,
                }
            };
            let line_idx = row.line_idx;
            let lr = &ed.line_ranges[line_idx];
            let full_line_str = &ed.content[lr.start..lr.end];
            let seg_str = &ed.content[row.start..row.end];
            let is_active_line = line_idx == active_line_idx;

            let diff_marker_shaped = if let Some(id) = hunk_id {
                let tint = if active_hunk_id == Some(id) {
                    0x22c55e2e
                } else {
                    0x22c55e1e
                };
                quads.push(fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(lh))),
                    color_alpha(tint),
                ));
                quads.push(fill(
                    Bounds::new(point(bounds.left(), y), size(px(3.0), px(lh))),
                    color(0x22c55e),
                ));

                if row.is_first_of_line {
                    if let Some(m) = &cached_plus {
                        Some(m.clone())
                    } else {
                        let txt: SharedString = "+".into();
                        let runs = [TextRun {
                            len: txt.len(),
                            font: ed.mono_font.clone(),
                            color: color(0x4ade80),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }];
                        let shaped = window
                            .text_system()
                            .shape_line(txt, px(12.5), &runs, None);
                        new_plus_marker = Some(shaped.clone());
                        cached_plus = Some(shaped.clone());
                        Some(shaped)
                    }
                } else {
                    None
                }
            } else {
                if is_active_line {
                    quads.push(fill(
                        Bounds::new(
                            point(bounds.left() + px(gutter_w + 6.0), y),
                            size(bounds.size.width - px(gutter_w + 14.0), px(lh)),
                        ),
                        color_alpha(0xffffff0a),
                    ));
                }
                None
            };

            let line_num_shaped = if row.is_first_of_line {
                if let Some(cached) = ed.shaped_num_cache.get(&(line_idx, is_active_line)) {
                    Some(cached.clone())
                } else {
                    let num_text: SharedString = format!("{}", line_idx + 1).into();
                    let num_color = if is_active_line {
                        color(TEXT_SECONDARY)
                    } else {
                        color(N450)
                    };
                    let num_runs = [TextRun {
                        len: num_text.len(),
                        font: ed.mono_font.clone(),
                        color: num_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }];
                    let shaped = window
                        .text_system()
                        .shape_line(num_text, px(12.5), &num_runs, None);
                    new_num_shapes.push(((line_idx, is_active_line), shaped.clone()));
                    Some(shaped)
                }
            } else {
                None
            };

            let line_ver = ed.line_versions.get(line_idx).copied().unwrap_or(0);
            let code_shaped = if !seg_str.is_empty() {
                if wrap_cache_valid
                    && let Some((ver, cached)) = ed.shaped_code_cache.get(&(line_idx, row.seg_idx))
                    && *ver == line_ver
                {
                    Some(cached.clone())
                } else {
                    let full_runs = match &last_highlighted {
                        Some((cached_idx, runs)) if *cached_idx == line_idx => runs.as_slice(),
                        _ => {
                            let runs = highlight_latex_line(full_line_str, &ed.mono_font);
                            last_highlighted = Some((line_idx, runs));
                            &last_highlighted.as_ref().unwrap().1
                        }
                    };
                    let seg_runs = if row.start == lr.start && row.end == lr.end {
                        full_runs.to_vec()
                    } else {
                        slice_text_runs(full_runs, row.start - lr.start, row.end - lr.start)
                    };
                    let shared: SharedString = seg_str.to_string().into();
                    let shaped = window
                        .text_system()
                        .shape_line(shared, font_sz, &seg_runs, None);
                    new_code_shapes.push(((line_idx, row.seg_idx), line_ver, shaped.clone()));
                    Some(shaped)
                }
            } else {
                None
            };

            // Selection highlight on this visual row
            if !sel.is_empty() && sel.end > row.start && sel.start <= row.end {
                let seg_len = row.end - row.start;
                let s_start = sel.start.saturating_sub(row.start).min(seg_len);
                let s_end = (sel.end - row.start).min(seg_len);
                let x0 = code_shaped
                    .as_ref()
                    .map(|s| s.x_for_index(s_start))
                    .unwrap_or(px(0.0));
                let x1 = if row.is_last_of_line && sel.end > lr.end {
                    code_shaped
                        .as_ref()
                        .map(|s| s.x_for_index(seg_len) + px(8.0))
                        .unwrap_or(px(10.0))
                } else {
                    code_shaped
                        .as_ref()
                        .map(|s| s.x_for_index(s_end))
                        .unwrap_or(px(0.0))
                };
                if x1 > x0 {
                    quads.push(fill(
                        Bounds::new(
                            point(bounds.left() + px(gutter_w + 12.0) + x0, y),
                            size(x1 - x0, px(lh)),
                        ),
                        color_alpha(0x3f79ba55),
                    ));
                }
            }

            // Inline hint "press ctrl K to ask AI" on empty active line
            let hint_shaped = if is_active_line && full_line_str.is_empty() && row.is_first_of_line {
                if let Some(cached) = &ed.cached_hint_line {
                    Some(cached.clone())
                } else {
                    let hint: SharedString = "press ctrl K to ask AI".into();
                    let runs = [TextRun {
                        len: hint.len(),
                        font: ed.ui_font.clone(),
                        color: color(TEXT_EDITOR_HINT),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }];
                    let shaped = window
                        .text_system()
                        .shape_line(hint, px(13.0), &runs, None);
                    new_hint_line = Some(shaped.clone());
                    Some(shaped)
                }
            } else {
                None
            };

            // Cursor quad on the exact visual row
            if is_focused && vis_idx == cursor_vis_row && sel.is_empty() {
                let local_col = cursor_offset.saturating_sub(row.start).min(seg_str.len());
                let cx_pos = code_shaped
                    .as_ref()
                    .map(|s| s.x_for_index(local_col))
                    .unwrap_or(px(0.0));
                cursor_quad = Some(fill(
                    Bounds::new(
                        point(bounds.left() + px(gutter_w + 12.0) + cx_pos, y + px(2.0)),
                        size(px(1.8), px(lh - 4.0)),
                    ),
                    color(TEXT_PRIMARY),
                ));
            }

            painted_lines.push(PaintedLine {
                display_idx: disp_idx,
                is_buffer_row: true,
                diff_marker_shaped,
                y,
                line_num_shaped,
                code_shaped,
                hint_shaped,
            });
        }

        CodePrepaintState {
            lines: painted_lines,
            quads,
            cursor: cursor_quad,
            has_diff,
            new_num_shapes,
            new_code_shapes,
            new_hint_line,
            new_plus_marker,
            new_minus_marker,
            new_char_width,
            new_visual_rows,
            new_display_layout,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ed_read = self.editor.read(cx);
        let focus_handle = ed_read.focus_handle.clone();
        let gutter_w = ed_read.gutter_width;
        let lh = px(ed_read.line_height);

        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        let mut cached_shapes = Vec::with_capacity(prepaint.lines.len());
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for q in prepaint.quads.drain(..) {
                window.paint_quad(q);
            }

            let num_min_x = if prepaint.has_diff {
                bounds.left() + px(15.0)
            } else {
                bounds.left() + px(4.0)
            };
            for pl in prepaint.lines.drain(..) {
                if let Some(marker) = pl.diff_marker_shaped {
                    let _ = marker.paint(
                        point(bounds.left() + px(6.0), pl.y + px(2.0)),
                        lh,
                        window,
                        cx,
                    );
                }
                if let Some(line_num_shaped) = pl.line_num_shaped {
                    let num_w = line_num_shaped.width;
                    let num_x = (bounds.left() + px(gutter_w) - num_w).max(num_min_x);
                    let _ = line_num_shaped.paint(point(num_x, pl.y + px(2.0)), lh, window, cx);
                }

                let text_origin = point(bounds.left() + px(gutter_w + 12.0), pl.y);
                if let Some(hint) = pl.hint_shaped {
                    let _ = hint.paint(text_origin + point(px(2.0), px(1.0)), lh, window, cx);
                }
                if let Some(code) = pl.code_shaped {
                    let _ = code.paint(text_origin, lh, window, cx);
                    if pl.is_buffer_row {
                        cached_shapes.push((pl.display_idx, code));
                    }
                }
            }

            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });

        self.editor.update(cx, |ed, _| {
            ed.last_bounds = Some(bounds);
            ed.last_shaped_lines = cached_shapes;
            if let Some(cw) = prepaint.new_char_width {
                ed.measured_char_width = Some(cw);
            }
            if let Some((rows, wrap_cols)) = prepaint.new_visual_rows.take() {
                if ed.cached_wrap_cols != wrap_cols {
                    ed.shaped_code_cache.clear();
                }
                ed.visual_rows = rows;
                ed.cached_wrap_cols = wrap_cols;
                ed.visual_rows_dirty = false;
            }
            if let Some(layout) = prepaint.new_display_layout.take() {
                ed.display_rows = layout.display_rows;
                ed.vis_to_display = layout.vis_to_display;
                ed.hunk_first_display_row = layout.hunk_first_display_row;
                ed.display_rows_dirty = false;
            }
            if ed.shaped_num_cache.len() > 1024 {
                ed.shaped_num_cache.clear();
            }
            for (k, v) in prepaint.new_num_shapes.drain(..) {
                ed.shaped_num_cache.insert(k, v);
            }
            if ed.shaped_code_cache.len() > 512 {
                ed.shaped_code_cache.clear();
            }
            for (key, ver, v) in prepaint.new_code_shapes.drain(..) {
                ed.shaped_code_cache.insert(key, (ver, v));
            }
            if let Some(hint) = prepaint.new_hint_line.take() {
                ed.cached_hint_line = Some(hint);
            }
            if let Some(plus) = prepaint.new_plus_marker.take() {
                ed.cached_plus_marker = Some(plus);
            }
            if let Some(minus) = prepaint.new_minus_marker.take() {
                ed.cached_minus_marker = Some(minus);
            }
        });

        // Stage 2: Overlay EditorBlurCache top & bottom progressive blur strips here.
        let (blur_enabled, has_diff, scroll_y, viewport_w, viewport_h, sb_content_h, sb_dragging, sb_hovered) = {
            let ed = self.editor.read(cx);
            (
                ed.progressive_blur_enabled,
                ed.inline_diff.is_some(),
                ed.scroll_y,
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
                ed.total_content_height(),
                ed.scrollbar_dragging,
                ed.scrollbar_hovered,
            )
        };

        if !blur_enabled {
            let mut cache = self.editor.update(cx, |ed, _| std::mem::take(&mut ed.blur_cache));
            cache.clear(window, cx);
            self.editor.update(cx, |ed, _| ed.blur_cache = cache);
        } else if viewport_w >= 16.0 && viewport_h >= 16.0 {

        let bottom_h = if has_diff { 242.0_f32 } else { 206.0_f32 }.min(viewport_h);
        let bottom_cfg = editor_bottom_blur_config(bottom_h);
        let top_cfg = editor_top_blur_config(scroll_y).map(|mut cfg| {
            cfg.height_px = cfg.height_px.min(viewport_h * 0.5);
            cfg
        });

        let bottom_top = viewport_h - bottom_cfg.height_px;
        let max_pad = ((bottom_cfg.max_sigma * 2.5).ceil() + 240.0 + 64.0).max(360.0);
        let top_limit = top_cfg.as_ref().map(|c| c.height_px + max_pad);

        // Snapshot only rows intersecting either blur band (typically ~10-14 lines total).
        let (metrics, owned_rows) = {
            let ed = self.editor.read(cx);
            let char_w = ed.measured_char_width.unwrap_or(ed.font_size * 0.6);
            let lh = ed.line_height;
            let sel = ed.selected_range.start.min(ed.selected_range.end)
                ..ed.selected_range.start.max(ed.selected_range.end);
            let (active_line_idx, _) =
                find_line_col(&ed.line_ranges, ed.content.len(), sel.end);
            let active_hunk_id = ed.inline_diff.as_ref().and_then(|d| d.active_hunk_id);
            let total_rows = if ed.inline_diff.is_some() {
                ed.display_rows.len()
            } else if ed.word_wrap {
                ed.visual_rows.len()
            } else {
                ed.line_ranges.len()
            };

            let last_needed = total_rows;
            let mut rows_out: Vec<OwnedBlurRow> = Vec::with_capacity(24);
            let mut disp_idx = if top_limit.is_some() {
                0usize
            } else {
                ((bottom_top - max_pad + scroll_y) / lh).floor().max(0.0) as usize
            };
            while disp_idx < last_needed {
                let y_px = disp_idx as f32 * lh - scroll_y;
                if y_px > viewport_h + max_pad {
                    break;
                }
                let in_top = top_limit.is_some_and(|lim| y_px + lh >= -max_pad && y_px <= lim);
                let in_bottom = y_px + lh >= bottom_top - max_pad && y_px <= viewport_h + max_pad;
                if !in_top && !in_bottom {
                    if let Some(lim) = top_limit
                        && y_px > lim
                    {
                        let jump = ((bottom_top - max_pad + scroll_y) / lh).floor().max(0.0) as usize;
                        if jump > disp_idx {
                            disp_idx = jump;
                            continue;
                        }
                    }
                    disp_idx += 1;
                    continue;
                }

                if ed.inline_diff.is_some() {
                    if let Some(dr) = ed.display_rows.get(disp_idx) {
                        match dr {
                            DisplayRow::DiffRemoved {
                                old_line_num,
                                seg_text,
                                is_first_of_line,
                                ..
                            } => {
                                let row_bg = blend_rgb(BG_CODE, 0xff3d2f, 0x22 as f32 / 255.0);
                                rows_out.push(OwnedBlurRow {
                                    display_row_idx: disp_idx,
                                    y_px,
                                    line_number: if *is_first_of_line {
                                        Some(*old_line_num)
                                    } else {
                                        None
                                    },
                                    gutter_marker: if *is_first_of_line { Some('-') } else { None },
                                    is_active: false,
                                    row_bg_rgb: Some(row_bg),
                                    accent_bar_rgb: Some(0xff3d2f),
                                    text: seg_text.clone(),
                                    text_dimmed: true,
                                    selection_bytes: None,
                                    content_version: (*old_line_num as u64) ^ 0xD1FF_0001,
                                });
                            }
                            DisplayRow::BufferRow {
                                visual_row_idx,
                                hunk_id,
                                ..
                            } => {
                                if let Some(row_data) = build_owned_buffer_blur_row(
                                    ed,
                                    disp_idx,
                                    y_px,
                                    *visual_row_idx,
                                    *hunk_id,
                                    active_hunk_id,
                                    active_line_idx,
                                    &sel,
                                ) {
                                    rows_out.push(row_data);
                                }
                            }
                        }
                    }
                } else if let Some(row_data) = build_owned_buffer_blur_row(
                    ed,
                    disp_idx,
                    y_px,
                    disp_idx,
                    None,
                    active_hunk_id,
                    active_line_idx,
                    &sel,
                ) {
                    rows_out.push(row_data);
                }

                disp_idx += 1;
            }

            let doc_revision = {
                use std::collections::hash_map::DefaultHasher;
                use std::hash::{Hash, Hasher};
                let mut h = DefaultHasher::new();
                ed.next_line_version.hash(&mut h);
                ed.content.len().hash(&mut h);
                ed.line_ranges.len().hash(&mut h);
                ed.display_rows.len().hash(&mut h);
                sel.start.hash(&mut h);
                sel.end.hash(&mut h);
                active_line_idx.hash(&mut h);
                ed.word_wrap.hash(&mut h);
                ed.cached_wrap_cols.hash(&mut h);
                ed.font_size.to_bits().hash(&mut h);
                ed.line_height.to_bits().hash(&mut h);
                ed.gutter_width.to_bits().hash(&mut h);
                BG_CODE.hash(&mut h);
                if let Some(diff) = ed.inline_diff.as_ref() {
                    true.hash(&mut h);
                    diff.hunks.len().hash(&mut h);
                    diff.active_hunk_id.hash(&mut h);
                    for hunk in &diff.hunks {
                        hunk.id.hash(&mut h);
                        hunk.new_start_line.hash(&mut h);
                        hunk.new_end_line.hash(&mut h);
                        hunk.old_start_line_1based.hash(&mut h);
                    }
                } else {
                    false.hash(&mut h);
                }
                h.finish()
            };

            let metrics = EditorBlurMetrics {
                viewport_width: viewport_w,
                viewport_height: viewport_h,
                line_height: lh,
                font_size: ed.font_size,
                gutter_width: ed.gutter_width,
                char_width: char_w,
                bg_rgb: BG_CODE,
                scroll_y,
                word_wrap: ed.word_wrap,
                wrap_cols: ed.cached_wrap_cols,
                doc_revision,
            };
            (metrics, rows_out)
        };

        let borrowed_rows: Vec<EditorBlurRow<'_>> = owned_rows
            .iter()
            .map(|r| EditorBlurRow {
                display_row_idx: r.display_row_idx,
                y_px: r.y_px,
                line_number: r.line_number,
                gutter_marker: r.gutter_marker,
                is_active: r.is_active,
                row_bg_rgb: r.row_bg_rgb,
                accent_bar_rgb: r.accent_bar_rgb,
                text: r.text.as_str(),
                text_dimmed: r.text_dimmed,
                selection_bytes: r.selection_bytes.clone(),
                content_version: r.content_version,
            })
            .collect();

        let mut cache = self.editor.update(cx, |ed, _| std::mem::take(&mut ed.blur_cache));

        let bottom_img =
            cache.render_strip(&bottom_cfg, bottom_top, &metrics, &borrowed_rows, window, cx);
        let top_img = if let Some(cfg) = &top_cfg {
            cache.render_strip(cfg, 0.0, &metrics, &borrowed_rows, window, cx)
        } else {
            None
        };

        self.editor.update(cx, |ed, _| {
            ed.blur_cache = cache;
        });

        if let Some(img) = bottom_img {
            let strip_bounds = Bounds::new(
                point(bounds.left(), bounds.bottom() - px(bottom_cfg.height_px)),
                size(bounds.size.width, px(bottom_cfg.height_px)),
            );
            let _ = window.paint_image(
                strip_bounds,
                Corners {
                    top_left: px(0.0),
                    top_right: px(0.0),
                    bottom_right: px(15.0),
                    bottom_left: px(15.0),
                },
                img,
                0,
                false,
            );
        }

        if let (Some(cfg), Some(img)) = (top_cfg, top_img) {
            let strip_bounds = Bounds::new(
                bounds.origin,
                size(bounds.size.width, px(cfg.height_px)),
            );
            let _ = window.paint_image(strip_bounds, Corners::default(), img, 0, false);
        }
        }

        // Paint crisp interactive vertical scrollbar above blur strips.
        if let Some((thumb_y, thumb_h)) =
            compute_editor_scrollbar_geometry(viewport_h, sb_content_h, scroll_y)
        {
            let active = sb_dragging || sb_hovered;
            let bar_w = if active { 6.0 } else { 5.0 };
            let bar_x = bounds.right() - px(bar_w + 4.0);
            let track_h = (viewport_h - 12.0).max(20.0);
            let corner_r = Corners::all(px(bar_w * 0.5));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_quad(gpui::PaintQuad {
                    bounds: Bounds::new(
                        point(bar_x, bounds.top() + px(6.0)),
                        size(px(bar_w), px(track_h)),
                    ),
                    corner_radii: corner_r,
                    background: color_alpha(if active { 0xffffff1c } else { 0xffffff0e }).into(),
                    border_widths: Default::default(),
                    border_color: Default::default(),
                    border_style: Default::default(),
                });
                window.paint_quad(gpui::PaintQuad {
                    bounds: Bounds::new(
                        point(bar_x, bounds.top() + px(thumb_y)),
                        size(px(bar_w), px(thumb_h)),
                    ),
                    corner_radii: corner_r,
                    background: color_alpha(if sb_dragging {
                        0xffffffa8
                    } else if sb_hovered {
                        0xffffff78
                    } else {
                        0xffffff4c
                    })
                    .into(),
                    border_widths: Default::default(),
                    border_color: Default::default(),
                    border_style: Default::default(),
                });
            });
        }
    }
}

impl Render for LatexCodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::hot_reload::call(|| self.render_inner(window, cx))
    }
}

impl LatexCodeEditor {
    fn render_inner(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let max_y = self.max_scroll_y();
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        self.target_scroll_y = self.target_scroll_y.clamp(0.0, max_y);
        if !self.scroll_frame_scheduled
            && (self.target_scroll_y - self.scroll_y).abs() > SCROLL_SETTLE_EPSILON
        {
            if self.last_scroll_frame.is_none() {
                self.last_scroll_frame = Some(Instant::now());
            }
            self.schedule_smooth_scroll_frame(window, cx);
        }

        let viewport_h = self
            .last_bounds
            .map(|b| f32::from(b.size.height))
            .unwrap_or(500.0);
        let visible_hunk_pills: Vec<(usize, f32, f32)> = if self.inline_diff.is_some() {
            self.hunk_first_display_row
                .iter()
                .filter_map(|&(hunk_id, display_idx)| {
                    let raw_y = display_idx as f32 * self.line_height - self.scroll_y;
                    if raw_y > -self.line_height && raw_y < viewport_h {
                        let top_y = raw_y.max(4.0);
                        let right_offset = if self.word_wrap && top_y < 36.0 {
                            74.0
                        } else {
                            14.0
                        };
                        Some((hunk_id, top_y, right_offset))
                    } else {
                        None
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        div()
            .relative()
            .key_context("LatexCodeEditor")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .size_full()
            .bg(color(BG_CODE))
            .rounded_b(px(15.0))
            .overflow_hidden()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::backspace_word))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::toggle_word_wrap))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .child(CodeEditorElement {
                editor: cx.entity(),
            })
            .when(self.word_wrap, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(8.0))
                        .right(px(20.0))
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(radius_pill())
                        .bg(color_alpha(0x28292acc))
                        .border_1()
                        .border_color(color(BORDER_INPUT))
                        .text_size(px(11.0))
                        .text_color(color(TEXT_SECONDARY))
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(color(BG_PANEL)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.toggle_word_wrap(&CeToggleWordWrap, window, cx);
                            }),
                        )
                        .on_mouse_up(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child("Wrap"),
                )
            })
            .children(visible_hunk_pills.into_iter().map(|(hunk_id, top_y, right_offset)| {
                div()
                    .id(("diff-hunk-pill", hunk_id))
                    .absolute()
                    .top(px(top_y))
                    .right(px(right_offset))
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .bg(color(0x16181c))
                    .border_1()
                    .border_color(color(0x2b2e37))
                    .rounded(px(8.0))
                    .shadow(menu_shadow())
                    .cursor(CursorStyle::Arrow)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_up(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .id(("diff-hunk-accept", hunk_id))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .text_size(px(11.0))
                            .text_color(color(TEXT_PRIMARY))
                            .cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(color(0x28292a)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(CodeEditorEvent::AcceptDiffHunk(hunk_id));
                                }),
                            )
                            .on_mouse_up(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(icon("check", 11.0, color(TEXT_PRIMARY)))
                            .child("Accept"),
                    )
                    .child(
                        div()
                            .id(("diff-hunk-reject", hunk_id))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .text_size(px(11.0))
                            .text_color(color(TEXT_PRIMARY))
                            .cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(color(0x28292a)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(CodeEditorEvent::RejectDiffHunk(hunk_id));
                                }),
                            )
                            .on_mouse_up(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(icon("close", 11.0, color(TEXT_PRIMARY)))
                            .child("Reject"),
                    )
            }))
            .into_any_element()
    }
}

impl Focusable for LatexCodeEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

struct OwnedBlurRow {
    display_row_idx: usize,
    y_px: f32,
    line_number: Option<usize>,
    gutter_marker: Option<char>,
    is_active: bool,
    row_bg_rgb: Option<u32>,
    accent_bar_rgb: Option<u32>,
    text: String,
    text_dimmed: bool,
    selection_bytes: Option<Range<usize>>,
    content_version: u64,
}

#[allow(clippy::too_many_arguments)]
fn build_owned_buffer_blur_row(
    ed: &LatexCodeEditor,
    disp_idx: usize,
    y_px: f32,
    vis_idx: usize,
    hunk_id: Option<usize>,
    active_hunk_id: Option<usize>,
    active_line_idx: usize,
    sel: &Range<usize>,
) -> Option<OwnedBlurRow> {
    let (line_idx, start, end, is_first_of_line) = if ed.word_wrap {
        let vr = ed.visual_rows.get(vis_idx)?;
        (vr.line_idx, vr.start, vr.end, vr.is_first_of_line)
    } else {
        let lr = ed.line_ranges.get(vis_idx)?;
        (vis_idx, lr.start, lr.end, true)
    };
    let text = ed.content.get(start..end)?.to_string();
    let is_active = line_idx == active_line_idx;
    let (row_bg_rgb, accent_bar_rgb, gutter_marker) = if let Some(id) = hunk_id {
        let alpha = if active_hunk_id == Some(id) {
            0x2e as f32 / 255.0
        } else {
            0x1e as f32 / 255.0
        };
        (
            Some(blend_rgb(BG_CODE, 0x22c55e, alpha)),
            Some(0x22c55e),
            if is_first_of_line { Some('+') } else { None },
        )
    } else {
        (None, None, None)
    };
    let selection_bytes = if !sel.is_empty() && sel.end > start && sel.start < end {
        let s0 = sel.start.saturating_sub(start).min(end - start);
        let s1 = (sel.end - start).min(end - start);
        if s1 > s0 { Some(s0..s1) } else { None }
    } else {
        None
    };
    let content_version = ed.line_versions.get(line_idx).copied().unwrap_or(0);
    Some(OwnedBlurRow {
        display_row_idx: disp_idx,
        y_px,
        line_number: if is_first_of_line {
            Some(line_idx + 1)
        } else {
            None
        },
        gutter_marker,
        is_active,
        row_bg_rgb,
        accent_bar_rgb,
        text,
        text_dimmed: false,
        selection_bytes,
        content_version,
    })
}

fn find_line_col(line_ranges: &[LineRange], content_len: usize, offset: usize) -> (usize, usize) {
    let clamped = offset.min(content_len);
    let idx = line_ranges
        .partition_point(|lr| lr.end < clamped)
        .min(line_ranges.len().saturating_sub(1));
    if let Some(lr) = line_ranges.get(idx) {
        (idx, clamped.saturating_sub(lr.start))
    } else {
        (0, 0)
    }
}

fn apply_single_line_range_update(
    line_ranges: &mut [LineRange],
    line_idx: usize,
    new_line_end: usize,
    delta: isize,
) {
    if let Some(lr) = line_ranges.get_mut(line_idx) {
        lr.end = new_line_end;
    }
    if delta != 0 {
        for lr in line_ranges.iter_mut().skip(line_idx + 1) {
            lr.start = (lr.start as isize + delta) as usize;
            lr.end = (lr.end as isize + delta) as usize;
        }
    }
}

pub fn prev_grapheme_boundary(content: &str, offset: usize) -> usize {
    let mut end = offset.min(content.len());
    if end == 0 {
        return 0;
    }
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    if content.as_bytes()[end - 1] == b'\n' {
        return end - 1;
    }
    let mut win_start = end.saturating_sub(64);
    while win_start < end && !content.is_char_boundary(win_start) {
        win_start += 1;
    }
    content[win_start..end]
        .grapheme_indices(true)
        .next_back()
        .map(|(rel, _)| win_start + rel)
        .unwrap_or(0)
}

pub fn next_grapheme_boundary(content: &str, offset: usize) -> usize {
    let mut start = offset.min(content.len());
    while start < content.len() && !content.is_char_boundary(start) {
        start += 1;
    }
    if start >= content.len() {
        return content.len();
    }
    if content.as_bytes()[start] == b'\n' {
        return start + 1;
    }
    let mut win_end = (start + 64).min(content.len());
    while win_end < content.len() && !content.is_char_boundary(win_end) {
        win_end += 1;
    }
    content[start..win_end]
        .grapheme_indices(true)
        .nth(1)
        .map(|(rel, _)| start + rel)
        .unwrap_or(win_end)
}

fn compute_line_ranges(text: &str) -> Vec<LineRange> {
    let mut ranges = Vec::new();
    let mut start = 0usize;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            ranges.push(LineRange { start, end: idx });
            start = idx + 1;
        }
    }
    ranges.push(LineRange {
        start,
        end: text.len(),
    });
    ranges
}

fn clamp_char_boundary(content: &str, offset: usize) -> usize {
    let mut pos = offset.min(content.len());
    while pos > 0 && !content.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn clamp_char_range(content: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start.min(content.len());
    let mut end = range.end.min(content.len());
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    while start > 0 && !content.is_char_boundary(start) {
        start -= 1;
    }
    while end < content.len() && !content.is_char_boundary(end) {
        end += 1;
    }
    start..end
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordCharClass {
    Word,
    Punct,
}

fn classify_word_char(c: char) -> Option<WordCharClass> {
    if c == '\n' || c.is_whitespace() {
        None
    } else if c.is_alphanumeric() || c == '_' {
        Some(WordCharClass::Word)
    } else {
        Some(WordCharClass::Punct)
    }
}

pub fn prev_word_boundary(content: &str, offset: usize) -> usize {
    let mut pos = offset.min(content.len());
    while pos > 0 && !content.is_char_boundary(pos) {
        pos -= 1;
    }
    if pos == 0 {
        return 0;
    }
    if content.as_bytes()[pos - 1] == b'\n' {
        return pos - 1;
    }

    while let Some(c) = content[..pos].chars().next_back() {
        if c == ' ' || c == '\t' {
            pos -= c.len_utf8();
        } else {
            break;
        }
    }
    if pos == 0 {
        return 0;
    }
    if content.as_bytes()[pos - 1] == b'\n' {
        return pos;
    }

    let Some(first) = content[..pos].chars().next_back() else {
        return 0;
    };
    let Some(target_class) = classify_word_char(first) else {
        return pos;
    };
    while let Some(c) = content[..pos].chars().next_back() {
        if classify_word_char(c) == Some(target_class) {
            pos -= c.len_utf8();
        } else {
            break;
        }
    }
    pos
}

fn wrap_line_segments(line: &str, max_cols: usize) -> Vec<Range<usize>> {
    if line.is_empty() {
        return vec![0..0];
    }
    let max_cols = max_cols.max(8);
    let mut segments = Vec::new();
    let mut seg_start = 0usize;
    let mut col = 0usize;
    let mut last_break_byte: Option<usize> = None;

    for (cur_byte, ch) in line.char_indices() {
        let ch_col = if ch == '\t' { 2 } else { 1 };
        if col >= max_cols {
            if let Some(bp) = last_break_byte.filter(|&bp| bp > seg_start) {
                segments.push(seg_start..bp);
                seg_start = bp;
                col = line[bp..cur_byte]
                    .chars()
                    .map(|c| if c == '\t' { 2 } else { 1 })
                    .sum::<usize>()
                    + ch_col;
            } else {
                segments.push(seg_start..cur_byte);
                seg_start = cur_byte;
                col = ch_col;
            }
            last_break_byte = if ch == ' ' || ch == '\t' {
                Some(cur_byte + ch.len_utf8())
            } else {
                None
            };
        } else {
            col += ch_col;
            if ch == ' ' || ch == '\t' {
                last_break_byte = Some(cur_byte + ch.len_utf8());
            }
        }
    }

    if seg_start < line.len() {
        segments.push(seg_start..line.len());
    }
    if segments.is_empty() {
        segments.push(0..line.len());
    }
    segments
}

fn compute_visual_rows(content: &str, line_ranges: &[LineRange], max_cols: usize) -> Vec<VisualRow> {
    let mut rows = Vec::with_capacity(line_ranges.len());
    for (line_idx, lr) in line_ranges.iter().enumerate() {
        let line_str = &content[lr.start..lr.end];
        let segs = wrap_line_segments(line_str, max_cols);
        let last_seg = segs.len().saturating_sub(1);
        for (seg_idx, seg) in segs.into_iter().enumerate() {
            rows.push(VisualRow {
                line_idx,
                seg_idx,
                start: lr.start + seg.start,
                end: lr.start + seg.end,
                is_first_of_line: seg_idx == 0,
                is_last_of_line: seg_idx == last_seg,
            });
        }
    }
    rows
}

fn compute_wrap_cols(viewport_width: f32, gutter_width: f32, char_w: f32) -> usize {
    let avail_w = (viewport_width - gutter_width - 28.0).max(80.0);
    (avail_w / char_w).floor().max(12.0) as usize
}

fn compute_display_rows(
    line_count: usize,
    visual_rows: &[VisualRow],
    use_wrap: bool,
    inline_diff: &EditorInlineDiff,
    wrap_cols: usize,
) -> DisplayRowLayout {
    let mut sorted_hunks: Vec<&DiffHunk> = inline_diff.hunks.iter().collect();
    sorted_hunks.sort_by_key(|h| (h.new_start_line, h.id));

    let vis_count = if use_wrap {
        visual_rows.len()
    } else {
        line_count
    };
    let mut display_rows = Vec::with_capacity(vis_count + sorted_hunks.len() * 2);
    let mut vis_to_display = Vec::with_capacity(vis_count);
    let mut hunk_first_display_row: Vec<(usize, usize)> = Vec::with_capacity(sorted_hunks.len());

    let mut vis_cursor = 0usize;
    let mut rem_hunk_cursor = 0usize;
    let mut recorded_hunk_ids: Vec<usize> = Vec::with_capacity(sorted_hunks.len());

    for line_idx in 0..=line_count {
        // Emit ghost removed rows for any hunk starting at `line_idx` (including trailing deletions at `line_count`).
        while rem_hunk_cursor < sorted_hunks.len()
            && sorted_hunks[rem_hunk_cursor].new_start_line < line_idx
        {
            rem_hunk_cursor += 1;
        }
        let mut h_idx = rem_hunk_cursor;
        while h_idx < sorted_hunks.len() && sorted_hunks[h_idx].new_start_line == line_idx {
            let h = sorted_hunks[h_idx];
            if !h.removed_lines.is_empty() {
                let mut first_for_hunk = !recorded_hunk_ids.contains(&h.id);
                for (rem_offset, rem_line) in h.removed_lines.iter().enumerate() {
                    let old_line_num = h.old_start_line_1based + rem_offset;
                    let segs = if use_wrap {
                        wrap_line_segments(rem_line, wrap_cols)
                    } else {
                        vec![0..rem_line.len()]
                    };
                    for (seg_idx, seg) in segs.into_iter().enumerate() {
                        let disp_idx = display_rows.len();
                        if first_for_hunk {
                            hunk_first_display_row.push((h.id, disp_idx));
                            recorded_hunk_ids.push(h.id);
                        }
                        display_rows.push(DisplayRow::DiffRemoved {
                            hunk_id: h.id,
                            old_line_num,
                            seg_text: rem_line[seg].to_string(),
                            is_first_of_line: seg_idx == 0,
                            is_first_row_of_hunk: first_for_hunk,
                        });
                        first_for_hunk = false;
                    }
                }
            }
            h_idx += 1;
        }

        if line_idx == line_count {
            break;
        }

        let line_hunk_id = sorted_hunks
            .iter()
            .find(|h| h.new_start_line <= line_idx && line_idx < h.new_end_line)
            .map(|h| h.id);

        if use_wrap {
            while vis_cursor < visual_rows.len() && visual_rows[vis_cursor].line_idx == line_idx {
                let disp_idx = display_rows.len();
                let is_first_row_of_hunk = if let Some(id) = line_hunk_id {
                    if !recorded_hunk_ids.contains(&id) {
                        hunk_first_display_row.push((id, disp_idx));
                        recorded_hunk_ids.push(id);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                vis_to_display.push(disp_idx);
                display_rows.push(DisplayRow::BufferRow {
                    visual_row_idx: vis_cursor,
                    hunk_id: line_hunk_id,
                    is_first_row_of_hunk,
                });
                vis_cursor += 1;
            }
        } else {
            let disp_idx = display_rows.len();
            let is_first_row_of_hunk = if let Some(id) = line_hunk_id {
                if !recorded_hunk_ids.contains(&id) {
                    hunk_first_display_row.push((id, disp_idx));
                    recorded_hunk_ids.push(id);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            vis_to_display.push(disp_idx);
            display_rows.push(DisplayRow::BufferRow {
                visual_row_idx: line_idx,
                hunk_id: line_hunk_id,
                is_first_row_of_hunk,
            });
        }
    }

    DisplayRowLayout {
        display_rows,
        vis_to_display,
        hunk_first_display_row,
    }
}

fn find_visual_row_for_offset(
    visual_rows: &[VisualRow],
    line_ranges: &[LineRange],
    content_len: usize,
    offset: usize,
) -> usize {
    if visual_rows.is_empty() {
        return find_line_col(line_ranges, content_len, offset).0;
    }
    let clamped = offset.min(content_len);
    let (line_idx, _) = find_line_col(line_ranges, content_len, clamped);
    let first = visual_rows
        .partition_point(|r| r.line_idx < line_idx)
        .min(visual_rows.len().saturating_sub(1));
    let mut best = first;
    for (idx, row) in visual_rows.iter().enumerate().skip(first) {
        if row.line_idx != line_idx {
            break;
        }
        if row.start <= clamped {
            best = idx;
        } else {
            break;
        }
    }
    best
}

fn slice_text_runs(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    if start >= end {
        return Vec::new();
    }
    let mut sliced = Vec::new();
    let mut run_start = 0usize;
    for run in runs {
        let run_end = run_start + run.len;
        let lo = run_start.max(start);
        let hi = run_end.min(end);
        if lo < hi {
            sliced.push(TextRun {
                len: hi - lo,
                ..run.clone()
            });
        }
        run_start = run_end;
        if run_start >= end {
            break;
        }
    }
    sliced
}

pub(crate) fn compute_editor_scrollbar_geometry(
    viewport_h: f32,
    content_h: f32,
    scroll_y: f32,
) -> Option<(f32, f32)> {
    if viewport_h <= 12.0 || content_h <= viewport_h + 1.0 {
        return None;
    }
    let track_h = (viewport_h - 12.0).max(20.0);
    let min_thumb = 28.0_f32.min(track_h);
    let thumb_h = ((viewport_h / content_h) * track_h).clamp(min_thumb, track_h);
    let max_scroll = (content_h - viewport_h).max(1.0);
    let t = (scroll_y / max_scroll).clamp(0.0, 1.0);
    let thumb_y = 6.0 + t * (track_h - thumb_h);
    Some((thumb_y, thumb_h))
}

pub(crate) fn editor_scroll_y_for_thumb_drag(
    local_y: f32,
    grab_offset_y: f32,
    viewport_h: f32,
    content_h: f32,
    thumb_h: f32,
) -> f32 {
    let max_scroll = (content_h - viewport_h).max(0.0);
    let track_h = (viewport_h - 12.0).max(20.0);
    let usable = (track_h - thumb_h).max(1.0);
    let desired_top = (local_y - grab_offset_y - 6.0).clamp(0.0, usable);
    ((desired_top / usable) * max_scroll).clamp(0.0, max_scroll)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_line_col_matches_line_boundaries() {
        let txt = "hello\nworld\n!";
        let ranges = compute_line_ranges(txt);
        assert_eq!(find_line_col(&ranges, txt.len(), 0), (0, 0));
        assert_eq!(find_line_col(&ranges, txt.len(), 5), (0, 5));
        assert_eq!(find_line_col(&ranges, txt.len(), 6), (1, 0));
        assert_eq!(find_line_col(&ranges, txt.len(), 11), (1, 5));
        assert_eq!(find_line_col(&ranges, txt.len(), 12), (2, 0));
        assert_eq!(find_line_col(&ranges, txt.len(), 99), (2, 1));
    }

    #[test]
    fn grapheme_boundary_handles_ascii_and_unicode() {
        let s = "ab\ncd — é";
        assert_eq!(prev_grapheme_boundary(s, 3), 2);
        assert_eq!(next_grapheme_boundary(s, 2), 3);
        let e_pos = s.len() - "é".len();
        assert_eq!(prev_grapheme_boundary(s, s.len()), e_pos);
        assert_eq!(next_grapheme_boundary(s, e_pos), s.len());
    }

    #[test]
    fn incremental_single_line_update_matches_full_recompute() {
        let mut s = "first\nsecond line\nthird".to_string();
        let mut ranges = compute_line_ranges(&s);
        // Replace "second" (bytes 6..12) with "updated"
        s.replace_range(6..12, "updated");
        let delta = "updated".len() as isize - "second".len() as isize;
        let new_end = (ranges[1].end as isize + delta) as usize;
        apply_single_line_range_update(&mut ranges, 1, new_end, delta);
        assert_eq!(ranges, compute_line_ranges(&s));
    }

    #[test]
    fn lenis_damp_step_is_framerate_independent() {
        let (one_60hz, _, _) = lenis_damp_step(0.0, 200.0, 1.0 / 60.0);
        let (half_1, _, _) = lenis_damp_step(0.0, 200.0, 1.0 / 120.0);
        let (two_120hz, _, _) = lenis_damp_step(half_1, 200.0, 1.0 / 120.0);
        assert!((one_60hz - two_120hz).abs() < 1e-4);
    }

    #[test]
    fn lenis_damp_step_converges_and_settles_both_directions() {
        let mut y = 0.0f32;
        let mut settled = false;
        for _ in 0..120 {
            let (next, _, done) = lenis_damp_step(y, 300.0, 1.0 / 60.0);
            assert!(next >= y);
            y = next;
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(y, 300.0);

        let mut settled_up = false;
        for _ in 0..120 {
            let (next, _, done) = lenis_damp_step(y, 0.0, 1.0 / 60.0);
            assert!(next <= y);
            y = next;
            if done {
                settled_up = true;
                break;
            }
        }
        assert!(settled_up);
        assert_eq!(y, 0.0);
    }

    #[test]
    fn prev_word_boundary_handles_prose_spaces_indent_newlines_latex_and_unicode() {
        // Prose
        assert_eq!(prev_word_boundary("hello world", 11), 6);
        assert_eq!(prev_word_boundary("hello world", 6), 0);
        // Trailing horizontal spaces before word
        assert_eq!(prev_word_boundary("hello   ", 8), 0);
        // Leading indentation does not cross newline
        let indented = "alpha\n    beta";
        assert_eq!(prev_word_boundary(indented, 10), 6);
        // Immediately after newline deletes just the newline
        assert_eq!(prev_word_boundary("alpha\n", 6), 5);
        assert_eq!(prev_word_boundary(indented, 6), 5);
        // LaTeX command and delimiters
        let latex = r"\textbf{hello}";
        assert_eq!(prev_word_boundary(latex, latex.len()), latex.len() - 1); // `}`
        assert_eq!(prev_word_boundary(latex, latex.len() - 1), 8); // `hello`
        assert_eq!(prev_word_boundary(latex, 8), 7); // `{`
        assert_eq!(prev_word_boundary(latex, 7), 1); // `textbf`
        assert_eq!(prev_word_boundary(latex, 1), 0); // `\`
        // Unicode words
        let uni = "café résumé";
        let space_after_cafe = "café ".len();
        assert_eq!(prev_word_boundary(uni, uni.len()), space_after_cafe);
        assert_eq!(prev_word_boundary(uni, space_after_cafe), 0);
        // Mid-char offset clamps safely
        assert_eq!(prev_word_boundary("é", 1), 0);
        assert_eq!(prev_word_boundary("", 0), 0);
    }

    #[test]
    fn wrap_line_segments_handles_empty_short_word_hard_and_utf8() {
        assert_eq!(wrap_line_segments("", 10), vec![0..0]);
        assert_eq!(wrap_line_segments("short", 10), vec![0..5]);

        // Word-boundary wrap (max_cols clamped to >= 8)
        let s = "abc defghij";
        let segs = wrap_line_segments(s, 8);
        assert_eq!(segs, vec![0..4, 4..11]);
        assert_eq!(&s[segs[0].clone()], "abc ");
        assert_eq!(&s[segs[1].clone()], "defghij");

        // Hard wrap of unbroken token
        let long = "abcdefghijklmnop";
        let hard = wrap_line_segments(long, 8);
        assert_eq!(hard, vec![0..8, 8..16]);

        // Multi-byte UTF-8 boundaries
        let utf8 = "αβγδεζηθικ";
        let utf8_segs = wrap_line_segments(utf8, 8);
        assert_eq!(utf8_segs.len(), 2);
        for seg in &utf8_segs {
            assert!(!seg.is_empty());
            assert!(utf8.is_char_boundary(seg.start));
            assert!(utf8.is_char_boundary(seg.end));
        }
        assert_eq!(&utf8[utf8_segs[0].clone()], "αβγδεζηθ");
        assert_eq!(&utf8[utf8_segs[1].clone()], "ικ");
    }

    #[test]
    fn slice_text_runs_preserves_lengths_and_colors_across_wrap_boundaries() {
        let f = font(FONT_MONO);
        let line = r"\section{Intro} % comment across wrap boundary";
        let full_runs = highlight_latex_line(line, &f);
        let segs = wrap_line_segments(line, 20);
        assert!(segs.len() >= 2);
        for seg in segs {
            let sliced = slice_text_runs(&full_runs, seg.start, seg.end);
            let sum: usize = sliced.iter().map(|r| r.len).sum();
            assert_eq!(sum, seg.end - seg.start);
        }
        // Check a slice inside the comment preserves comment color
        let comment_start = line.find('%').unwrap();
        let comment_runs = slice_text_runs(&full_runs, comment_start + 2, line.len());
        assert_eq!(comment_runs.len(), 1);
        assert_eq!(comment_runs[0].color, full_runs.last().unwrap().color);
    }

    #[test]
    fn keystroke_bindings_parse_cleanly() {
        assert!(gpui::Keystroke::parse("alt-z").is_ok());
        assert!(gpui::Keystroke::parse("ctrl-backspace").is_ok());
        assert!(gpui::Keystroke::parse("alt-backspace").is_ok());
    }

    #[test]
    fn compute_display_rows_maps_removed_added_trailing_and_wrap() {
        let orig = "keep0\nremoved line one that wraps\nkeep2\ntrailing_deleted";
        let prop = "keep0\nadded1\nkeep2";
        let hunks = crate::latex::diff::compute_diff_hunks(orig, prop);
        assert_eq!(hunks.len(), 2);

        let diff = EditorInlineDiff {
            hunks,
            active_hunk_id: Some(0),
        };
        let ranges = compute_line_ranges(prop);

        // Unwrapped layout:
        // disp 0: keep0 (vis 0)
        // disp 1: DiffRemoved "removed line one that wraps" (hunk 0, first of hunk 0)
        // disp 2: added1 (vis 1, hunk 0)
        // disp 3: keep2 (vis 2)
        // disp 4: DiffRemoved "trailing_deleted" (hunk 1, first of hunk 1)
        let unwrapped = compute_display_rows(ranges.len(), &[], false, &diff, 80);
        assert_eq!(unwrapped.display_rows.len(), 5);
        assert_eq!(unwrapped.vis_to_display, vec![0, 2, 3]);
        assert_eq!(unwrapped.hunk_first_display_row, vec![(0, 1), (1, 4)]);
        assert!(matches!(
            &unwrapped.display_rows[1],
            DisplayRow::DiffRemoved {
                hunk_id: 0,
                old_line_num: 2,
                is_first_of_line: true,
                is_first_row_of_hunk: true,
                ..
            }
        ));
        assert!(matches!(
            &unwrapped.display_rows[2],
            DisplayRow::BufferRow {
                visual_row_idx: 1,
                hunk_id: Some(0),
                is_first_row_of_hunk: false,
            }
        ));

        // Wrapped layout (max_cols = 12) splits the long removed line into multiple DiffRemoved rows.
        let vis_rows = compute_visual_rows(prop, &ranges, 12);
        let wrapped = compute_display_rows(ranges.len(), &vis_rows, true, &diff, 12);
        let removed_h0_count = wrapped
            .display_rows
            .iter()
            .filter(|r| matches!(r, DisplayRow::DiffRemoved { hunk_id: 0, .. }))
            .count();
        assert!(removed_h0_count >= 2);
        assert_eq!(wrapped.vis_to_display.len(), vis_rows.len());
        assert_eq!(wrapped.hunk_first_display_row[0], (0, 1));
    }

    #[test]
    fn editor_scrollbar_geometry_and_drag_mapping() {
        assert_eq!(compute_editor_scrollbar_geometry(500.0, 400.0, 0.0), None);
        assert_eq!(compute_editor_scrollbar_geometry(500.0, 500.5, 0.0), None);
        assert_eq!(compute_editor_scrollbar_geometry(10.0, 1000.0, 0.0), None);

        // Very tall 11,375-line file: thumb clamps to 28px min height
        let vp_h = 600.0;
        let content_h = 250_000.0;
        let (y_top, th) = compute_editor_scrollbar_geometry(vp_h, content_h, 0.0).unwrap();
        assert!((y_top - 6.0).abs() < 0.01);
        assert!((th - 28.0).abs() < 0.01);

        let (y_bot, _) =
            compute_editor_scrollbar_geometry(vp_h, content_h, content_h - vp_h).unwrap();
        assert!((y_bot - (vp_h - 6.0 - th)).abs() < 0.01);

        let track_h = vp_h - 12.0;
        let usable = track_h - th;
        let s_top = editor_scroll_y_for_thumb_drag(6.0, 0.0, vp_h, content_h, th);
        assert!(s_top.abs() < 0.1);

        let s_mid =
            editor_scroll_y_for_thumb_drag(6.0 + usable * 0.5 + 14.0, 14.0, vp_h, content_h, th);
        assert!((s_mid - (content_h - vp_h) * 0.5).abs() < 10.0);

        let s_bot = editor_scroll_y_for_thumb_drag(vp_h + 100.0, 0.0, vp_h, content_h, th);
        assert!((s_bot - (content_h - vp_h)).abs() < 0.1);
    }
}
