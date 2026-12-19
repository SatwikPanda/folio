use std::borrow::Cow;
use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, ContentMask, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, Style,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill,
    point, prelude::*, px, relative, size,
};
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
    is_selecting: bool,
    scroll_x: Pixels,
    scroll_y: Pixels,
    max_lines: usize,
    text_color: Hsla,
    placeholder_color: Hsla,
    font_size: f32,
    masked: bool,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub fn new(cx: &mut gpui::Context<Self>, placeholder: impl Into<SharedString>) -> Self {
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
            is_selecting: false,
            scroll_x: px(0.0),
            scroll_y: px(0.0),
            max_lines: 1,
            text_color: color(TEXT_PRIMARY),
            placeholder_color: color(TEXT_PLACEHOLDER),
            font_size: 14.0,
            masked: false,
        }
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
        if self.max_lines > 1 {
            self.replace_text_in_range(None, "\n", window, cx);
        } else {
            self.submit(&TiSubmit, window, cx);
        }
    }

    fn submit(&mut self, _: &TiSubmit, _: &mut Window, cx: &mut gpui::Context<Self>) {
        cx.emit(TextInputEvent::Submit(self.content.to_string()));
    }

    fn cancel(&mut self, _: &TiCancel, _: &mut Window, cx: &mut gpui::Context<Self>) {
        cx.emit(TextInputEvent::Cancel);
    }

    fn backspace(&mut self, _: &TiBackspace, window: &mut Window, cx: &mut gpui::Context<Self>) {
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
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &TiPaste, window: &mut Window, cx: &mut gpui::Context<Self>) {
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
        if self.masked {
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
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn on_mouse_up(
        &mut self,
        _: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.is_selecting {
            cx.stop_propagation();
        }
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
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
    } else {
        vec![run]
    };
    (display_text, runs, is_empty)
}

struct TextInputElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    single_line: Option<ShapedLine>,
    wrapped_lines: Vec<WrappedLineEntry>,
    line_height: Pixels,
    cursor: Option<PaintQuad>,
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
        let max_lines = self.input.read(cx).max_lines;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if max_lines <= 1 {
            style.size.height = window.line_height().into();
            return (window.request_layout(style, [], cx), ());
        }

        let input_entity = self.input.clone();
        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, cx| {
                let text_style = window.text_style();
                let font_size = text_style.font_size.to_pixels(window.rem_size());
                let line_height = window.line_height();
                let max_h = line_height * (max_lines as f32);

                let wrap_width = known_dimensions
                    .width
                    .or(match available_space.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    })
                    .map(|w| (w - px(2.0)).max(px(40.0)));

                let (display_text, runs, _) = {
                    let input = input_entity.read(cx);
                    build_display_and_runs(
                        &input.content,
                        &input.placeholder,
                        input.masked,
                        input.marked_range.as_ref(),
                        input.text_color,
                        input.placeholder_color,
                        text_style.font(),
                    )
                };

                let total_h = window
                    .text_system()
                    .shape_text(display_text, font_size, &runs, wrap_width, None)
                    .map(|lines| {
                        let sum = lines.iter().fold(px(0.0), |acc, l| acc + l.size(line_height).height);
                        sum.max(line_height)
                    })
                    .unwrap_or(line_height);

                let clamped_h = total_h.clamp(line_height, max_h);
                let out_w = known_dimensions
                    .width
                    .or(match available_space.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    })
                    .unwrap_or(px(200.0));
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
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();

        let (display_text, runs, is_empty) = build_display_and_runs(
            &content,
            &input.placeholder,
            masked,
            input.marked_range.as_ref(),
            input.text_color,
            input.placeholder_color,
            style.font(),
        );

        if max_lines > 1 {
            let wrap_width = (bounds.size.width - px(2.0)).max(px(40.0));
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
            let cursor_quad = if is_empty || selected_range.is_empty() {
                Some(fill(
                    Bounds::new(
                        point(
                            bounds.left() + cursor_pt.x.clamp(px(0.0), bounds.size.width - px(1.5)),
                            bounds.top() + cursor_pt.y - next_scroll_y + px(1.0),
                        ),
                        size(px(1.5), (line_height - px(2.0)).max(px(12.0))),
                    ),
                    color(TEXT_PRIMARY),
                ))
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
                            let x0 = entry
                                .line
                                .position_for_index(local_s, line_height)
                                .map(|p| p.x)
                                .unwrap_or(px(0.0));
                            let x1 = if sel_e > abs_e {
                                bounds.size.width
                            } else {
                                entry
                                    .line
                                    .position_for_index(local_e, line_height)
                                    .map(|p| p.x)
                                    .unwrap_or(bounds.size.width)
                            };
                            let ry = bounds.top()
                                + entry.y_offset
                                + line_height * (r_idx as f32)
                                - next_scroll_y;
                            if x1 > x0 {
                                selections.push(fill(
                                    Bounds::new(
                                        point(bounds.left() + x0, ry),
                                        size(x1 - x0, line_height),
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
                cursor: cursor_quad,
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

        let (selections, cursor_quad) = if is_empty || selected_range.is_empty() {
            (
                Vec::new(),
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_pos - next_scroll_x, bounds.top() + px(1.0)),
                        size(
                            px(1.5),
                            (bounds.bottom() - bounds.top() - px(2.0)).max(px(12.0)),
                        ),
                    ),
                    color(TEXT_PRIMARY),
                )),
            )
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
            cursor: cursor_quad,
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
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let is_focused = focus_handle.is_focused(window);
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
            if is_focused && let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });

        let single = prepaint.single_line.take();
        let wrapped = std::mem::take(&mut prepaint.wrapped_lines);
        self.input.update(cx, |input, _cx| {
            input.last_layout = single;
            input.last_wrapped = wrapped;
            input.last_line_height = lh;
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
        div()
            .key_context("PrismTextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .min_w_0()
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
}
