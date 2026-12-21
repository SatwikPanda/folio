use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::time::Instant;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, ContentMask, Corners, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, Style,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill,
    point, prelude::*, px, relative, size,
};
use crate::ui::squircle::Spring1D;
use crate::ui::theme::{TEXT_PLACEHOLDER, TEXT_PRIMARY, color, color_alpha};

actions!(
    prism_text_input,
    [
        TiBackspace,
        TiBackspaceWord,
        TiDelete,
        TiLeft,
        TiRight,
        TiUp,
        TiDown,
        TiSelectLeft,
        TiSelectRight,
        TiSelectAll,
        TiHome,
        TiEnd,
        TiPaste,
        TiCut,
        TiCopy,
        TiNewline,
        TiSubmit,
        TiCancel,
    ]
);

pub fn bind_text_input_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", TiBackspace, Some("PrismTextInput")),
        KeyBinding::new("ctrl-backspace", TiBackspaceWord, Some("PrismTextInput")),
        KeyBinding::new("alt-backspace", TiBackspaceWord, Some("PrismTextInput")),
        KeyBinding::new("delete", TiDelete, Some("PrismTextInput")),
        KeyBinding::new("left", TiLeft, Some("PrismTextInput")),
        KeyBinding::new("right", TiRight, Some("PrismTextInput")),
        KeyBinding::new("up", TiUp, Some("PrismTextInput")),
        KeyBinding::new("down", TiDown, Some("PrismTextInput")),
        KeyBinding::new("shift-left", TiSelectLeft, Some("PrismTextInput")),
        KeyBinding::new("shift-right", TiSelectRight, Some("PrismTextInput")),
        KeyBinding::new("ctrl-a", TiSelectAll, Some("PrismTextInput")),
        KeyBinding::new("cmd-a", TiSelectAll, Some("PrismTextInput")),
        KeyBinding::new("ctrl-v", TiPaste, Some("PrismTextInput")),
        KeyBinding::new("cmd-v", TiPaste, Some("PrismTextInput")),
        KeyBinding::new("ctrl-c", TiCopy, Some("PrismTextInput")),
        KeyBinding::new("cmd-c", TiCopy, Some("PrismTextInput")),
        KeyBinding::new("ctrl-x", TiCut, Some("PrismTextInput")),
        KeyBinding::new("cmd-x", TiCut, Some("PrismTextInput")),
        KeyBinding::new("home", TiHome, Some("PrismTextInput")),
        KeyBinding::new("end", TiEnd, Some("PrismTextInput")),
        KeyBinding::new("shift-enter", TiNewline, Some("PrismTextInput")),
        KeyBinding::new("enter", TiSubmit, Some("PrismTextInput")),
        KeyBinding::new("escape", TiCancel, Some("PrismTextInput")),
    ]);
}

#[derive(Debug, Clone)]
pub enum TextInputEvent {
    Change,
    Submit(String),
    Cancel,
}

struct WrappedLineEntry {
    line: WrappedLine,
    para_start: usize,
    y_offset: Pixels,
    height: Pixels,
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_wrapped: Vec<WrappedLineEntry>,
    last_line_height: Pixels,
    last_bounds: Option<Bounds<Pixels>>,
    last_content_height: Pixels,
    scrollbar_dragging: bool,
    scrollbar_drag_grab_y: f32,
    is_selecting: bool,
    scroll_x: Pixels,
    scroll_y: Pixels,
    max_lines: usize,
    text_color: Hsla,
    placeholder_color: Hsla,
    font_size: f32,
    masked: bool,
    last_activity_at: Instant,
    smooth_caret: bool,
    caret_x_spring: RefCell<Spring1D>,
    caret_y_spring: RefCell<Spring1D>,
    caret_spring_init: Cell<bool>,
    caret_last_tick: Cell<Instant>,
    height_spring: RefCell<Spring1D>,
    height_spring_init: Cell<bool>,
    height_last_tick: Cell<Instant>,
    recent_insert: Option<(usize, usize, Instant)>,
    disabled: bool,
}

/// Computes the opacity (`0.0..=1.0`) of the blinking ("beeping") text caret from elapsed
/// seconds since the last edit/click/cursor move. Holds solid briefly while actively typing,
/// then pulses smoothly every `1.06s`.
pub fn caret_blink_opacity(elapsed_secs: f32) -> f32 {
    if elapsed_secs < 0.45 {
        return 1.0;
    }
    let u = (elapsed_secs - 0.45).rem_euclid(1.06) / 1.06;
    if u < 0.18 {
        1.0
    } else if u < 0.42 {
        1.0 - (u - 0.18) / 0.24
    } else if u < 0.72 {
        0.0
    } else {
        (u - 0.72) / 0.28
    }
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub fn new(cx: &mut gpui::Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        let now = Instant::now();
        Self {
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_wrapped: Vec::new(),
            last_line_height: px(20.0),
            last_bounds: None,
            last_content_height: px(0.0),
            scrollbar_dragging: false,
            scrollbar_drag_grab_y: 0.0,
            is_selecting: false,
            scroll_x: px(0.0),
            scroll_y: px(0.0),
            max_lines: 1,
            text_color: color(TEXT_PRIMARY),
            placeholder_color: color(TEXT_PLACEHOLDER),
            font_size: 14.0,
            masked: false,
            last_activity_at: now,
            smooth_caret: false,
            caret_x_spring: RefCell::new(Spring1D::new(0.0)),
            caret_y_spring: RefCell::new(Spring1D::new(0.0)),
            caret_spring_init: Cell::new(false),
            caret_last_tick: Cell::new(now),
            height_spring: RefCell::new(Spring1D::new(20.0)),
            height_spring_init: Cell::new(false),
            height_last_tick: Cell::new(now),
            recent_insert: None,
            disabled: false,
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut gpui::Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    /// Enables Skiper106-style spring-gliding caret, smooth height spring, and fade-in text layout.
    pub fn with_smooth_caret(mut self, enabled: bool) -> Self {
        self.smooth_caret = enabled;
        self
    }

    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Enables auto-growing word-wrapped multiline mode up to `max_lines` visible rows.
    pub fn with_multiline(mut self, max_lines: usize) -> Self {
        self.max_lines = max_lines.max(1);
        self
    }

    pub fn with_masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut gpui::Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            self.last_layout = None;
            self.last_wrapped.clear();
            self.scroll_y = px(0.0);
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub fn is_masked(&self) -> bool {
        self.masked
    }

    pub fn text(&self) -> &str {
        self.content.as_ref()
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut gpui::Context<Self>) {
        let s: SharedString = text.into();
        let len = s.len();
        self.content = s;
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_x = px(0.0);
        self.scroll_y = px(0.0);
        self.last_wrapped.clear();
        self.last_activity_at = Instant::now();
        self.recent_insert = None;
        if self.content.is_empty() {
            self.caret_spring_init.set(false);
        }
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut gpui::Context<Self>) {
        self.set_text("", cx);
    }

    pub fn select_all_text(&mut self, cx: &mut gpui::Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn left(&mut self, _: &TiLeft, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &TiRight, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn up(&mut self, _: &TiUp, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.max_lines <= 1 || self.last_wrapped.is_empty() {
            return;
        }
        let disp = content_offset_to_display_offset(&self.content, self.cursor_offset(), self.masked);
        let pos = position_for_display_offset(&self.last_wrapped, disp, self.last_line_height);
        if pos.y < self.last_line_height * 0.5 {
            self.move_to(0, cx);
            return;
        }
        let target_pt = point(pos.x, (pos.y - self.last_line_height * 0.5).max(px(0.0)));
        let new_disp =
            display_offset_for_local_point(&self.last_wrapped, target_pt, self.last_line_height);
        let new_off = display_offset_to_content_offset(&self.content, new_disp, self.masked);
        self.move_to(new_off, cx);
    }

    fn down(&mut self, _: &TiDown, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.max_lines <= 1 || self.last_wrapped.is_empty() {
            return;
        }
        let disp = content_offset_to_display_offset(&self.content, self.cursor_offset(), self.masked);
        let pos = position_for_display_offset(&self.last_wrapped, disp, self.last_line_height);
        let total_h = self
            .last_wrapped
            .last()
            .map(|e| e.y_offset + e.height)
            .unwrap_or(self.last_line_height);
        if pos.y + self.last_line_height * 1.5 > total_h {
            self.move_to(self.content.len(), cx);
            return;
        }
        let target_pt = point(pos.x, pos.y + self.last_line_height * 1.5);
        let new_disp =
            display_offset_for_local_point(&self.last_wrapped, target_pt, self.last_line_height);
        let new_off = display_offset_to_content_offset(&self.content, new_disp, self.masked);
        self.move_to(new_off, cx);
    }

    fn select_left(&mut self, _: &TiSelectLeft, _: &mut Window, cx: &mut gpui::Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &TiSelectRight, _: &mut Window, cx: &mut gpui::Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &TiSelectAll, _: &mut Window, cx: &mut gpui::Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &TiHome, _: &mut Window, cx: &mut gpui::Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &TiEnd, _: &mut Window, cx: &mut gpui::Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn newline(&mut self, _: &TiNewline, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.disabled {
            return;
        }
        if self.max_lines > 1 {
            self.replace_text_in_range(None, "\n", window, cx);
        } else {
            self.submit(&TiSubmit, window, cx);
        }
    }

    fn submit(&mut self, _: &TiSubmit, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.disabled {
            return;
        }
        cx.emit(TextInputEvent::Submit(self.content.to_string()));
    }

    fn cancel(&mut self, _: &TiCancel, _: &mut Window, cx: &mut gpui::Context<Self>) {
        cx.emit(TextInputEvent::Cancel);
    }

    fn backspace(&mut self, _: &TiBackspace, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.disabled {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn backspace_word(
        &mut self,
        _: &TiBackspaceWord,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            let prev = crate::components::code_editor::prev_word_boundary(&self.content, cursor);
            if prev == cursor {
                return;
            }
            self.selected_range = prev..cursor;
        }
        self.selection_reversed = false;
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &TiDelete, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.disabled {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &TiPaste, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.disabled {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let normalized = if self.max_lines > 1 {
                text.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                text.replace(['\r', '\n'], " ")
            };
            self.replace_text_in_range(None, &normalized, window, cx);
        }
    }

    fn copy(&mut self, _: &TiCopy, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.masked {
            return;
        }
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &TiCut, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.masked || self.disabled {
            return;
        }
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.max_lines <= 1 || self.last_wrapped.is_empty() {
            return;
        }
        let Some(bounds) = self.last_bounds else {
            return;
        };
        let total_h = self
            .last_wrapped
            .last()
            .map(|e| e.y_offset + e.height)
            .unwrap_or(px(0.0));
        let max_scroll_y = (total_h - bounds.size.height).max(px(0.0));
        if max_scroll_y <= px(0.0) {
            return;
        }
        cx.stop_propagation();
        let dy = event.delta.pixel_delta(self.last_line_height).y;
        self.scroll_y = (self.scroll_y - dy).clamp(px(0.0), max_scroll_y);
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        cx.stop_propagation();
        if self.disabled {
            return;
        }
        window.focus(&self.focus_handle);
        self.last_activity_at = Instant::now();
        if self.max_lines > 1
            && let Some(bounds) = self.last_bounds
            && let Some((thumb_y, thumb_h)) = compute_scrollbar_geometry(
                f32::from(bounds.size.height),
                f32::from(self.last_content_height),
                f32::from(self.scroll_y),
            )
            && event.position.x >= bounds.right() - px(10.0)
        {
            let local_y = f32::from(event.position.y - bounds.top());
            self.scrollbar_dragging = true;
            self.is_selecting = false;
            if local_y >= thumb_y && local_y <= thumb_y + thumb_h {
                self.scrollbar_drag_grab_y = local_y - thumb_y;
            } else {
                self.scrollbar_drag_grab_y = thumb_h * 0.5;
                self.update_scroll_from_scrollbar_y(local_y, bounds, thumb_h);
            }
            cx.notify();
            return;
        }
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn update_scroll_from_scrollbar_y(
        &mut self,
        local_y: f32,
        bounds: Bounds<Pixels>,
        thumb_h: f32,
    ) {
        let viewport_h = f32::from(bounds.size.height);
        let content_h = f32::from(self.last_content_height);
        let max_scroll = (content_h - viewport_h).max(0.0);
        let track_h = (viewport_h - 4.0).max(16.0);
        let usable = (track_h - thumb_h).max(1.0);
        let desired_thumb_top = (local_y - self.scrollbar_drag_grab_y - 2.0).clamp(0.0, usable);
        self.scroll_y = px((desired_thumb_top / usable) * max_scroll);
    }

    fn on_mouse_up(
        &mut self,
        _: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.is_selecting || self.scrollbar_dragging {
            cx.stop_propagation();
        }
        self.is_selecting = false;
        self.scrollbar_dragging = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.scrollbar_dragging
            && let Some(bounds) = self.last_bounds
            && let Some((_, thumb_h)) = compute_scrollbar_geometry(
                f32::from(bounds.size.height),
                f32::from(self.last_content_height),
                f32::from(self.scroll_y),
            )
        {
            let local_y = f32::from(event.position.y - bounds.top());
            self.update_scroll_from_scrollbar_y(local_y, bounds, thumb_h);
            cx.notify();
            return;
        }
        if self.is_selecting {
            let target = self.index_for_mouse_position(event.position);
            if target != self.cursor_offset() {
                self.select_to(target, cx);
            }
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut gpui::Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.last_activity_at = Instant::now();
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let Some(bounds) = self.last_bounds.as_ref() else {
            return 0;
        };
        if self.max_lines > 1 && !self.last_wrapped.is_empty() {
            let local = point(
                position.x - bounds.left(),
                position.y - bounds.top() + self.scroll_y,
            );
            let disp_idx =
                display_offset_for_local_point(&self.last_wrapped, local, self.last_line_height);
            return display_offset_to_content_offset(&self.content, disp_idx, self.masked);
        }
        let Some(line) = self.last_layout.as_ref() else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll_x)
            .min(content_offset_to_display_offset(&self.content, self.content.len(), self.masked))
            .pipe(|disp_idx| display_offset_to_content_offset(&self.content, disp_idx, self.masked))
    }

    fn select_to(&mut self, offset: usize, cx: &mut gpui::Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.last_activity_at = Instant::now();
        cx.notify();
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        if self.content.is_ascii() {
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
        if self.content.is_ascii() {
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

    fn previous_boundary(&self, offset: usize) -> usize {
        crate::components::code_editor::prev_grapheme_boundary(&self.content, offset)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        crate::components::code_editor::next_grapheme_boundary(&self.content, offset)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut gpui::Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut gpui::Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut gpui::Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let clean: Cow<'_, str> = if self.max_lines > 1 {
            if new_text.contains('\r') {
                Cow::Owned(new_text.replace("\r\n", "\n").replace('\r', "\n"))
            } else {
                Cow::Borrowed(new_text)
            }
        } else if new_text.contains(['\r', '\n']) {
            Cow::Owned(new_text.replace(['\r', '\n'], ""))
        } else {
            Cow::Borrowed(new_text)
        };
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + &clean + &self.content[range.end..]).into();
        let caret = range.start + clean.len();
        self.selected_range = caret..caret;
        self.marked_range.take();
        let now = Instant::now();
        self.last_activity_at = now;
        if !clean.is_empty() && self.smooth_caret {
            self.recent_insert = Some((range.start, caret, now));
        } else {
            self.recent_insert = None;
        }
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .map(|new_range| new_range.start + range.start..new_range.end + range.end)
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());

        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut gpui::Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let disp_start = content_offset_to_display_offset(&self.content, range.start, self.masked);
        let disp_end = content_offset_to_display_offset(&self.content, range.end, self.masked);
        if self.max_lines > 1 && !self.last_wrapped.is_empty() {
            let p0 =
                position_for_display_offset(&self.last_wrapped, disp_start, self.last_line_height);
            let p1 =
                position_for_display_offset(&self.last_wrapped, disp_end, self.last_line_height);
            return Some(Bounds::from_corners(
                point(bounds.left() + p0.x, bounds.top() + p0.y - self.scroll_y),
                point(
                    bounds.left() + p1.x,
                    bounds.top() + p1.y + self.last_line_height - self.scroll_y,
                ),
            ));
        }
        let last_layout = self.last_layout.as_ref()?;
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(disp_start) - self.scroll_x,
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(disp_end) - self.scroll_x,
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point_in_win: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut gpui::Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point_in_win)?;
        if self.max_lines > 1 && !self.last_wrapped.is_empty() {
            let local = point(line_point.x, line_point.y + self.scroll_y);
            let disp_idx =
                display_offset_for_local_point(&self.last_wrapped, local, self.last_line_height);
            let utf8_index =
                display_offset_to_content_offset(&self.content, disp_idx, self.masked);
            return Some(self.offset_to_utf16(utf8_index));
        }
        let last_layout = self.last_layout.as_ref()?;
        let disp_idx = last_layout.index_for_x(line_point.x + self.scroll_x)?;
        let utf8_index = display_offset_to_content_offset(&self.content, disp_idx, self.masked);
        Some(self.offset_to_utf16(utf8_index))
    }
}

pub(crate) fn content_offset_to_display_offset(
    content: &str,
    byte_offset: usize,
    masked: bool,
) -> usize {
    let clamped = byte_offset.min(content.len());
    if !masked {
        return clamped;
    }
    let prefix = content.get(..clamped).unwrap_or_else(|| {
        let mut end = clamped;
        while end > 0 && !content.is_char_boundary(end) {
            end -= 1;
        }
        &content[..end]
    });
    prefix.chars().count() * '•'.len_utf8()
}

pub(crate) fn display_offset_to_content_offset(
    content: &str,
    display_offset: usize,
    masked: bool,
) -> usize {
    if !masked {
        return display_offset.min(content.len());
    }
    let bullet_len = '•'.len_utf8();
    let char_idx = display_offset / bullet_len;
    content
        .char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(content.len())
}

trait PipeExt: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}

impl<T> PipeExt for T {}

fn wrapped_row_byte_ranges(line: &WrappedLine) -> Vec<Range<usize>> {
    if line.wrap_boundaries.is_empty() {
        return vec![0..line.len()];
    }
    let mut ranges = Vec::with_capacity(line.wrap_boundaries.len() + 1);
    let mut start = 0usize;
    for b in &line.wrap_boundaries {
        let end = line
            .unwrapped_layout
            .runs
            .get(b.run_ix)
            .and_then(|r| r.glyphs.get(b.glyph_ix))
            .map(|g| g.index)
            .unwrap_or(line.len())
            .clamp(start, line.len());
        ranges.push(start..end);
        start = end;
    }
    ranges.push(start..line.len());
    ranges
}

pub(crate) fn compute_wrapped_row_selection_x(
    row_start_x: f32,
    sel_start_x: f32,
    sel_end_x: f32,
    row_end_x: f32,
    extends_past_row: bool,
    max_w: f32,
) -> Option<(f32, f32)> {
    let x0 = (sel_start_x - row_start_x).max(0.0);
    let x1 = if extends_past_row {
        ((row_end_x - row_start_x).max(0.0) + 6.0).min(max_w.max(0.0))
    } else {
        (sel_end_x - row_start_x).max(0.0).min(max_w.max(0.0))
    };
    if x1 > x0 { Some((x0, x1)) } else { None }
}

fn position_for_display_offset(
    entries: &[WrappedLineEntry],
    disp_offset: usize,
    line_height: Pixels,
) -> Point<Pixels> {
    if entries.is_empty() {
        return point(px(0.0), px(0.0));
    }
    for (idx, entry) in entries.iter().enumerate() {
        let para_end = entry.para_start + entry.line.len();
        let is_last = idx + 1 == entries.len();
        if disp_offset <= para_end || is_last {
            let local = disp_offset
                .saturating_sub(entry.para_start)
                .min(entry.line.len());
            let pt = entry
                .line
                .position_for_index(local, line_height)
                .unwrap_or_else(|| point(px(0.0), px(0.0)));
            return point(pt.x, entry.y_offset + pt.y);
        }
    }
    point(px(0.0), px(0.0))
}

fn display_offset_for_local_point(
    entries: &[WrappedLineEntry],
    local_pt: Point<Pixels>,
    line_height: Pixels,
) -> usize {
    let Some(last) = entries.last() else {
        return 0;
    };
    let total_h = (last.y_offset + last.height).max(line_height);
    let clamped_y = local_pt.y.clamp(px(0.0), (total_h - px(0.5)).max(px(0.0)));
    let target = entries
        .iter()
        .find(|e| clamped_y < e.y_offset + e.height)
        .unwrap_or(last);
    let rel_pt = point(
        local_pt.x.max(px(0.0)),
        (clamped_y - target.y_offset).max(px(0.0)),
    );
    let local_ix = target
        .line
        .closest_index_for_position(rel_pt, line_height)
        .unwrap_or_else(|i| i)
        .min(target.line.len());
    target.para_start + local_ix
}

fn build_display_and_runs(
    content: &SharedString,
    placeholder: &SharedString,
    masked: bool,
    marked_range: Option<&Range<usize>>,
    recent_insert_fade: Option<(usize, usize, f32)>,
    text_color: Hsla,
    placeholder_color: Hsla,
    font: gpui::Font,
) -> (SharedString, Vec<TextRun>, bool) {
    let is_empty = content.is_empty();
    let (display_text, color_used): (SharedString, Hsla) = if is_empty {
        (placeholder.clone(), placeholder_color)
    } else if masked {
        let bullets = "•".repeat(content.chars().count());
        (bullets.into(), text_color)
    } else {
        (content.clone(), text_color)
    };

    let run = TextRun {
        len: display_text.len(),
        font,
        color: color_used,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs = if !is_empty
        && !masked
        && let Some(mr) = marked_range
    {
        let s = mr.start.min(display_text.len());
        let e = mr.end.min(display_text.len()).max(s);
        vec![
            TextRun {
                len: s,
                ..run.clone()
            },
            TextRun {
                len: e - s,
                underline: Some(UnderlineStyle {
                    color: Some(run.color),
                    thickness: px(1.0),
                    wavy: false,
                }),
                ..run.clone()
            },
            TextRun {
                len: display_text.len() - e,
                ..run
            },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect()
    } else if !is_empty
        && !masked
        && let Some((ins_s, ins_e, alpha)) = recent_insert_fade
    {
        let total = display_text.len();
        let mut s = ins_s.min(total);
        let mut e = ins_e.min(total).max(s);
        while s > 0 && !display_text.is_char_boundary(s) {
            s -= 1;
        }
        while e < total && !display_text.is_char_boundary(e) {
            e += 1;
        }
        if s < e && alpha < 0.999 {
            vec![
                TextRun {
                    len: s,
                    ..run.clone()
                },
                TextRun {
                    len: e - s,
                    color: run.color.opacity(alpha.clamp(0.0, 1.0)),
                    ..run.clone()
                },
                TextRun {
                    len: total - e,
                    ..run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        } else {
            vec![run]
        }
    } else {
        vec![run]
    };
    (display_text, runs, is_empty)
}

struct TextInputElement {
    input: Entity<TextInput>,
}

pub(crate) fn compute_scrollbar_geometry(
    viewport_h: f32,
    content_h: f32,
    scroll_y: f32,
) -> Option<(f32, f32)> {
    if viewport_h <= 4.0 || content_h <= viewport_h + 1.0 {
        return None;
    }
    let track_h = (viewport_h - 4.0).max(16.0);
    let min_thumb = 20.0_f32.min(track_h);
    let thumb_h = ((viewport_h / content_h) * track_h).clamp(min_thumb, track_h);
    let max_scroll = (content_h - viewport_h).max(1.0);
    let t = (scroll_y / max_scroll).clamp(0.0, 1.0);
    let thumb_y = 2.0 + t * (track_h - thumb_h);
    Some((thumb_y, thumb_h))
}

struct PrepaintState {
    single_line: Option<ShapedLine>,
    wrapped_lines: Vec<WrappedLineEntry>,
    line_height: Pixels,
    total_height: Pixels,
    cursor_target: Option<(f32, f32, f32)>,
    caret_opacity: f32,
    smooth_caret: bool,
    selections: Vec<PaintQuad>,
    scroll_x: Pixels,
    scroll_y: Pixels,
}

impl IntoElement for TextInputElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextInputElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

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
        let (max_lines, cached_bounds_w) = {
            let input = self.input.read(cx);
            (
                input.max_lines,
                input.last_bounds.map(|b| b.size.width).filter(|w| *w > px(40.0)),
            )
        };
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if max_lines <= 1 {
            style.size.height = window.line_height().into();
            return (window.request_layout(style, [], cx), ());
        }

        // Capture text style metrics BEFORE request_measured_layout: during Taffy's
        // compute_layout pass window.text_style_stack is empty, so reading it inside
        // the closure falls back to default 16px/phi line height.
        let text_style = window.text_style();
        let font = text_style.font();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let max_h = line_height * (max_lines as f32);

        // When we already know the rendered width from last paint, compute and set a
        // DEFINITE height right here so Taffy's ComputeSize and PerformLayout passes
        // agree identically — locking bottom-anchored composers strictly in place.
        if let Some(w) = cached_bounds_w {
            let wrap_width = (w - px(10.0)).max(px(40.0));
            let (display_text, runs, _) = {
                let input = self.input.read(cx);
                build_display_and_runs(
                    &input.content,
                    &input.placeholder,
                    input.masked,
                    input.marked_range.as_ref(),
                    None,
                    input.text_color,
                    input.placeholder_color,
                    font,
                )
            };
            let total_h = window
                .text_system()
                .shape_text(display_text, font_size, &runs, Some(wrap_width), None)
                .map(|lines| {
                    let sum = lines
                        .iter()
                        .fold(px(0.0), |acc, l| acc + l.size(line_height).height);
                    sum.max(line_height)
                })
                .unwrap_or(line_height);
            let target_h = f32::from(total_h.clamp(line_height, max_h));
            let final_h = {
                let input = self.input.read(cx);
                if input.smooth_caret {
                    let now = Instant::now();
                    if !input.height_spring_init.get() {
                        *input.height_spring.borrow_mut() = Spring1D::new(target_h);
                        input.height_spring_init.set(true);
                        input.height_last_tick.set(now);
                        target_h
                    } else {
                        let dt = now
                            .duration_since(input.height_last_tick.get())
                            .as_secs_f32()
                            .clamp(1.0 / 240.0, 0.033);
                        input.height_last_tick.set(now);
                        input.height_spring.borrow_mut().step(target_h, dt, 800.0, 40.0)
                    }
                } else {
                    target_h
                }
            };
            style.size.height = px(final_h.max(f32::from(line_height))).into();
            return (window.request_layout(style, [], cx), ());
        }

        let input_entity = self.input.clone();
        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, cx| {
                let resolved_w = known_dimensions.width.or(match available_space.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let wrap_width = resolved_w.map(|w| (w - px(10.0)).max(px(40.0)));

                let (display_text, runs, _) = {
                    let input = input_entity.read(cx);
                    build_display_and_runs(
                        &input.content,
                        &input.placeholder,
                        input.masked,
                        input.marked_range.as_ref(),
                        None,
                        input.text_color,
                        input.placeholder_color,
                        font.clone(),
                    )
                };

                let total_h = window
                    .text_system()
                    .shape_text(display_text, font_size, &runs, wrap_width, None)
                    .map(|lines| {
                        let sum = lines
                            .iter()
                            .fold(px(0.0), |acc, l| acc + l.size(line_height).height);
                        sum.max(line_height)
                    })
                    .unwrap_or(line_height);

                let clamped_h = total_h.clamp(line_height, max_h);
                let out_w = resolved_w.unwrap_or(px(200.0));
                size(out_w, clamped_h)
            },
        );
        (layout_id, ())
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
        let input = self.input.read(cx);
        let content = input.content.clone();
        let masked = input.masked;
        let max_lines = input.max_lines;
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let prev_scroll_x = input.scroll_x;
        let prev_scroll_y = input.scroll_y;
        let smooth_caret = input.smooth_caret;
        let now = Instant::now();
        let caret_opacity = caret_blink_opacity(now.duration_since(input.last_activity_at).as_secs_f32());
        let recent_insert_fade = if smooth_caret {
            input.recent_insert.and_then(|(s, e, ts)| {
                let elapsed = now.duration_since(ts).as_secs_f32();
                if elapsed < 0.075 {
                    let u = (elapsed / 0.075).clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - u).powi(3);
                    Some((s, e, 0.35 + 0.65 * eased))
                } else {
                    None
                }
            })
        } else {
            None
        };
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();

        let (display_text, runs, is_empty) = build_display_and_runs(
            &content,
            &input.placeholder,
            masked,
            input.marked_range.as_ref(),
            recent_insert_fade,
            input.text_color,
            input.placeholder_color,
            style.font(),
        );

        if max_lines > 1 {
            let wrap_width = (bounds.size.width - px(10.0)).max(px(40.0));
            let shaped_lines = window
                .text_system()
                .shape_text(display_text, font_size, &runs, Some(wrap_width), None)
                .unwrap_or_default();

            let mut entries = Vec::with_capacity(shaped_lines.len());
            let mut para_start = 0usize;
            let mut y_off = px(0.0);
            for line in shaped_lines {
                let h = line.size(line_height).height.max(line_height);
                let len = line.len();
                entries.push(WrappedLineEntry {
                    line,
                    para_start,
                    y_offset: y_off,
                    height: h,
                });
                y_off += h;
                para_start = para_start.saturating_add(len).saturating_add(1);
            }
            let total_h = y_off.max(line_height);

            let disp_cursor = if is_empty {
                0
            } else {
                content_offset_to_display_offset(&content, cursor, masked)
            };
            let cursor_pt = position_for_display_offset(&entries, disp_cursor, line_height);

            let max_scroll_y = (total_h - bounds.size.height).max(px(0.0));
            let mut next_scroll_y = prev_scroll_y.clamp(px(0.0), max_scroll_y);
            if cursor_pt.y + line_height - next_scroll_y > bounds.size.height {
                next_scroll_y = (cursor_pt.y + line_height - bounds.size.height)
                    .clamp(px(0.0), max_scroll_y);
            } else if cursor_pt.y < next_scroll_y {
                next_scroll_y = cursor_pt.y.clamp(px(0.0), max_scroll_y);
            }

            let mut selections = Vec::new();
            let cursor_target = if is_empty || selected_range.is_empty() {
                let lx = f32::from(cursor_pt.x.clamp(px(0.0), bounds.size.width - px(2.0)));
                let ly = f32::from(cursor_pt.y - next_scroll_y + px(1.0));
                let lh_c = f32::from((line_height - px(2.0)).max(px(12.0)));
                Some((lx, ly, lh_c))
            } else {
                let disp_start =
                    content_offset_to_display_offset(&content, selected_range.start, masked);
                let disp_end =
                    content_offset_to_display_offset(&content, selected_range.end, masked);
                for entry in &entries {
                    let row_ranges = wrapped_row_byte_ranges(&entry.line);
                    let row_count = row_ranges.len();
                    for (r_idx, rr) in row_ranges.into_iter().enumerate() {
                        let abs_s = entry.para_start + rr.start;
                        let abs_e = entry.para_start + rr.end;
                        let is_last_row_in_para = r_idx + 1 == row_count;
                        let sel_s = disp_start.max(abs_s);
                        let sel_e = disp_end.min(if is_last_row_in_para {
                            abs_e.saturating_add(1)
                        } else {
                            abs_e
                        });
                        if sel_s < sel_e && sel_s <= abs_e {
                            let local_s = sel_s.saturating_sub(entry.para_start).min(rr.end);
                            let local_e = sel_e.saturating_sub(entry.para_start).min(rr.end);
                            let row_start_x =
                                f32::from(entry.line.unwrapped_layout.x_for_index(rr.start));
                            let row_end_x =
                                f32::from(entry.line.unwrapped_layout.x_for_index(rr.end));
                            let sel_start_x =
                                f32::from(entry.line.unwrapped_layout.x_for_index(local_s));
                            let sel_end_x =
                                f32::from(entry.line.unwrapped_layout.x_for_index(local_e));
                            if let Some((x0, x1)) = compute_wrapped_row_selection_x(
                                row_start_x,
                                sel_start_x,
                                sel_end_x,
                                row_end_x,
                                sel_e > abs_e,
                                f32::from(bounds.size.width),
                            ) {
                                let ry = bounds.top()
                                    + entry.y_offset
                                    + line_height * (r_idx as f32)
                                    - next_scroll_y;
                                selections.push(fill(
                                    Bounds::new(
                                        point(bounds.left() + px(x0), ry),
                                        size(px(x1 - x0), line_height),
                                    ),
                                    color_alpha(0x3f79ba66),
                                ));
                            }
                        }
                    }
                }
                None
            };

            return PrepaintState {
                single_line: None,
                wrapped_lines: entries,
                line_height,
                total_height: total_h,
                cursor_target,
                caret_opacity,
                smooth_caret,
                selections,
                scroll_x: px(0.0),
                scroll_y: next_scroll_y,
            };
        }

        let shaped = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let disp_cursor = if is_empty {
            0
        } else {
            content_offset_to_display_offset(&content, cursor, masked).min(shaped.text.len())
        };
        let cursor_pos = if is_empty {
            px(0.0)
        } else {
            shaped.x_for_index(disp_cursor)
        };

        let avail_w = (bounds.size.width - px(4.0)).max(px(12.0));
        let max_scroll_x = (shaped.width - avail_w).max(px(0.0));
        let mut next_scroll_x = prev_scroll_x.clamp(px(0.0), max_scroll_x);
        if cursor_pos - next_scroll_x > avail_w {
            next_scroll_x = (cursor_pos - avail_w).clamp(px(0.0), max_scroll_x);
        } else if cursor_pos < next_scroll_x {
            next_scroll_x = cursor_pos.clamp(px(0.0), max_scroll_x);
        }

        let (selections, cursor_target) = if is_empty || selected_range.is_empty() {
            let lx = f32::from(cursor_pos - next_scroll_x);
            let lh_c = f32::from((bounds.bottom() - bounds.top() - px(2.0)).max(px(12.0)));
            (Vec::new(), Some((lx, 1.0, lh_c)))
        } else {
            let disp_start =
                content_offset_to_display_offset(&content, selected_range.start, masked)
                    .min(shaped.text.len());
            let disp_end = content_offset_to_display_offset(&content, selected_range.end, masked)
                .min(shaped.text.len());
            let sel_x0 = (bounds.left() + shaped.x_for_index(disp_start) - next_scroll_x)
                .clamp(bounds.left(), bounds.right());
            let sel_x1 = (bounds.left() + shaped.x_for_index(disp_end) - next_scroll_x)
                .clamp(bounds.left(), bounds.right());
            (
                if sel_x1 > sel_x0 {
                    vec![fill(
                        Bounds::from_corners(
                            point(sel_x0, bounds.top()),
                            point(sel_x1, bounds.bottom()),
                        ),
                        color_alpha(0x3f79ba66),
                    )]
                } else {
                    Vec::new()
                },
                None,
            )
        };

        PrepaintState {
            single_line: Some(shaped),
            wrapped_lines: Vec::new(),
            line_height,
            total_height: line_height,
            cursor_target,
            caret_opacity,
            smooth_caret,
            selections,
            scroll_x: next_scroll_x,
            scroll_y: px(0.0),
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
        let (focus_handle, max_lines, sb_dragging, prev_w) = {
            let input = self.input.read(cx);
            (
                input.focus_handle.clone(),
                input.max_lines,
                input.scrollbar_dragging,
                input.last_bounds.map(|b| b.size.width),
            )
        };
        if max_lines > 1
            && let Some(pw) = prev_w
            && (pw - bounds.size.width).abs() > px(1.0)
        {
            window.request_animation_frame();
        }
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let is_disabled = self.input.read(cx).disabled;
        let is_focused = focus_handle.is_focused(window) && !is_disabled;
        let lh = prepaint.line_height;

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for selection in prepaint.selections.drain(..) {
                window.paint_quad(selection);
            }
            if !prepaint.wrapped_lines.is_empty() {
                for entry in &prepaint.wrapped_lines {
                    let _ = entry.line.paint(
                        point(bounds.left(), bounds.top() + entry.y_offset - prepaint.scroll_y),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            } else if let Some(line) = prepaint.single_line.as_ref() {
                let _ = line.paint(
                    point(bounds.left() - prepaint.scroll_x, bounds.top()),
                    lh,
                    window,
                    cx,
                );
            }
            if is_focused {
                window.request_animation_frame();
            }
            if is_focused && let Some((tx, ty, th)) = prepaint.cursor_target {
                let (cx_local, cy_local, caret_w) = if prepaint.smooth_caret {
                    let input = self.input.read(cx);
                    let now = Instant::now();
                    if !input.caret_spring_init.get() {
                        *input.caret_x_spring.borrow_mut() = Spring1D::new(tx);
                        *input.caret_y_spring.borrow_mut() = Spring1D::new(ty);
                        input.caret_spring_init.set(true);
                        input.caret_last_tick.set(now);
                        (tx, ty, 2.0_f32)
                    } else {
                        let dt = now
                            .duration_since(input.caret_last_tick.get())
                            .as_secs_f32()
                            .clamp(1.0 / 240.0, 0.033);
                        input.caret_last_tick.set(now);
                        let mut xs = input.caret_x_spring.borrow_mut();
                        let mut ys = input.caret_y_spring.borrow_mut();
                        let x = xs.step(tx, dt, 1150.0, 48.0);
                        let y = ys.step(ty, dt, 1150.0, 48.0);
                        let vel_boost = (xs.vel.abs() / 1150.0).clamp(0.0, 0.9);
                        (x, y, 2.0 + vel_boost)
                    }
                } else {
                    (tx, ty, 1.5_f32)
                };

                let blink_alpha = prepaint.caret_opacity.clamp(0.0, 1.0);
                if blink_alpha > 0.01 {
                    let radius = if prepaint.smooth_caret { 1.0 } else { 0.0 };
                    window.paint_quad(gpui::PaintQuad {
                        bounds: Bounds::new(
                            point(bounds.left() + px(cx_local), bounds.top() + px(cy_local)),
                            size(px(caret_w), px(th)),
                        ),
                        corner_radii: Corners::all(px(radius)),
                        background: color(TEXT_PRIMARY).opacity(blink_alpha).into(),
                        border_widths: Default::default(),
                        border_color: Default::default(),
                        border_style: Default::default(),
                    });
                }
            }
            if max_lines > 1
                && let Some((thumb_y, thumb_h)) = compute_scrollbar_geometry(
                    f32::from(bounds.size.height),
                    f32::from(prepaint.total_height),
                    f32::from(prepaint.scroll_y),
                )
            {
                let bar_x = bounds.right() - px(5.0);
                window.paint_quad(gpui::PaintQuad {
                    bounds: Bounds::new(
                        point(bar_x, bounds.top() + px(2.0)),
                        size(px(4.0), (bounds.size.height - px(4.0)).max(px(16.0))),
                    ),
                    corner_radii: Corners::all(px(2.0)),
                    background: color_alpha(0xffffff18).into(),
                    border_widths: Default::default(),
                    border_color: Default::default(),
                    border_style: Default::default(),
                });
                window.paint_quad(gpui::PaintQuad {
                    bounds: Bounds::new(
                        point(bar_x, bounds.top() + px(thumb_y)),
                        size(px(4.0), px(thumb_h)),
                    ),
                    corner_radii: Corners::all(px(2.0)),
                    background: color_alpha(if sb_dragging { 0xffffff99 } else { 0xffffff5c }).into(),
                    border_widths: Default::default(),
                    border_color: Default::default(),
                    border_style: Default::default(),
                });
            }
        });

        let single = prepaint.single_line.take();
        let wrapped = std::mem::take(&mut prepaint.wrapped_lines);
        self.input.update(cx, |input, _cx| {
            input.last_layout = single;
            input.last_wrapped = wrapped;
            input.last_line_height = lh;
            input.last_content_height = prepaint.total_height;
            input.last_bounds = Some(bounds);
            input.scroll_x = prepaint.scroll_x;
            input.scroll_y = prepaint.scroll_y;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        crate::hot_reload::call(|| self.render_inner(window, cx))
    }
}

impl TextInput {
    fn render_inner(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let lh = (self.font_size * 1.4).round();
        let max_lines = self.max_lines;
        div()
            .key_context("PrismTextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(max_lines > 1, |d| d.max_h(px(lh * (max_lines as f32))))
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
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .text_size(px(self.font_size))
            .line_height(px(lh))
            .child(TextInputElement { input: cx.entity() })
            .into_any_element()
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masked_offset_roundtrip_ascii_and_utf8() {
        let s = "a•éZ";
        // byte offsets: 0 ('a'), 1 ('•' = 3 bytes), 4 ('é' = 2 bytes), 6 ('Z' = 1 byte), 7 (end)
        let bullet_len = '•'.len_utf8();
        assert_eq!(content_offset_to_display_offset(s, 0, true), 0);
        assert_eq!(content_offset_to_display_offset(s, 1, true), bullet_len);
        assert_eq!(content_offset_to_display_offset(s, 4, true), 2 * bullet_len);
        assert_eq!(content_offset_to_display_offset(s, 6, true), 3 * bullet_len);
        assert_eq!(content_offset_to_display_offset(s, 7, true), 4 * bullet_len);

        assert_eq!(display_offset_to_content_offset(s, 0, true), 0);
        assert_eq!(display_offset_to_content_offset(s, bullet_len, true), 1);
        assert_eq!(display_offset_to_content_offset(s, 2 * bullet_len, true), 4);
        assert_eq!(display_offset_to_content_offset(s, 3 * bullet_len, true), 6);
        assert_eq!(display_offset_to_content_offset(s, 4 * bullet_len, true), 7);
    }

    #[test]
    fn multiline_unmasked_offsets_preserve_newlines() {
        let s = "hello\nworld\n!";
        assert_eq!(content_offset_to_display_offset(s, 0, false), 0);
        assert_eq!(content_offset_to_display_offset(s, 5, false), 5);
        assert_eq!(content_offset_to_display_offset(s, 6, false), 6);
        assert_eq!(content_offset_to_display_offset(s, 13, false), 13);
        assert_eq!(display_offset_to_content_offset(s, 6, false), 6);
        assert_eq!(display_offset_to_content_offset(s, 99, false), s.len());
    }

    #[test]
    fn wrapped_row_selection_highlights_every_selected_row() {
        // Simulates a 4-row wrapped paragraph where selection spans backward from row 3
        // (ending at x=680 on unwrapped line) back to row 0 (starting at x=40).
        let row_bounds: [(f32, f32); 4] =
            [(0.0, 200.0), (200.0, 400.0), (400.0, 600.0), (600.0, 750.0)];
        let sel_abs: (f32, f32) = (40.0, 680.0);
        let max_w: f32 = 240.0;

        let mut spans = Vec::new();
        for &(r_start, r_end) in &row_bounds {
            let s = sel_abs.0.max(r_start);
            let e = sel_abs.1.min(r_end);
            let extends = sel_abs.1 > r_end;
            let span = compute_wrapped_row_selection_x(r_start, s, e, r_end, extends, max_w);
            spans.push(span);
        }

        assert_eq!(spans[0], Some((40.0, 206.0)));
        assert_eq!(spans[1], Some((0.0, 206.0)));
        assert_eq!(spans[2], Some((0.0, 206.0)));
        assert_eq!(spans[3], Some((0.0, 80.0)));
    }

    #[test]
    fn scrollbar_geometry_scales_and_clamps_thumb() {
        assert_eq!(compute_scrollbar_geometry(120.0, 120.0, 0.0), None);
        assert_eq!(compute_scrollbar_geometry(120.0, 80.0, 0.0), None);
        let (y_top, h) = compute_scrollbar_geometry(120.0, 360.0, 0.0).unwrap();
        assert!((y_top - 2.0).abs() < 1e-4);
        assert!(h >= 20.0 && h < 116.0);
        let (y_bot, h_bot) = compute_scrollbar_geometry(120.0, 360.0, 999.0).unwrap();
        assert!((h - h_bot).abs() < 1e-4);
        assert!((y_bot + h_bot - 118.0).abs() < 1e-4);
        // Tiny minimum thumb clamping for very long prompts
        let (_, h_min) = compute_scrollbar_geometry(100.0, 10_000.0, 50.0).unwrap();
        assert_eq!(h_min, 20.0);
        // Short viewport during spring expansion must never panic with min > max
        let (_, h_short) = compute_scrollbar_geometry(18.0, 60.0, 0.0).unwrap();
        assert_eq!(h_short, 16.0);
    }

    #[test]
    fn caret_blink_opacity_holds_solid_then_pulses() {
        assert_eq!(caret_blink_opacity(0.0), 1.0);
        assert_eq!(caret_blink_opacity(0.40), 1.0);
        let mid_off = caret_blink_opacity(0.45 + 1.06 * 0.55);
        assert!(mid_off < 0.05, "expected off phase, got {mid_off}");
        let back_on = caret_blink_opacity(0.45 + 1.06 * 1.05);
        assert!(back_on > 0.90, "expected back on phase, got {back_on}");
    }

    #[test]
    fn smooth_caret_spring_converges_cleanly() {
        let mut s = Spring1D::new(0.0);
        for _ in 0..120 {
            s.step(140.0, 1.0 / 60.0, 1150.0, 48.0);
        }
        assert!((s.pos - 140.0).abs() < 0.05, "pos={}", s.pos);
    }
}
