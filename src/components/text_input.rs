use std::borrow::Cow;
use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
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
        TiSelectLeft,
        TiSelectRight,
        TiSelectAll,
        TiHome,
        TiEnd,
        TiPaste,
        TiCut,
        TiCopy,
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

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    scroll_x: Pixels,
    text_color: Hsla,
    placeholder_color: Hsla,
    font_size: f32,
    masked: bool,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            scroll_x: px(0.0),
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

    pub fn with_masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            self.last_layout = None;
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

    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let s: SharedString = text.into();
        let len = s.len();
        self.content = s;
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_x = px(0.0);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_text("", cx);
    }

    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn left(&mut self, _: &TiLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &TiRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &TiSelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &TiSelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &TiSelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &TiHome, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &TiEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn submit(&mut self, _: &TiSubmit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submit(self.content.to_string()));
    }

    fn cancel(&mut self, _: &TiCancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Cancel);
    }

    fn backspace(&mut self, _: &TiBackspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn backspace_word(&mut self, _: &TiBackspaceWord, window: &mut Window, cx: &mut Context<Self>) {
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

    fn delete(&mut self, _: &TiDelete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &TiPaste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace(['\r', '\n'], " "), window, cx);
        }
    }

    fn copy(&mut self, _: &TiCopy, _: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &TiCut, window: &mut Window, cx: &mut Context<Self>) {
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

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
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

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            cx.stop_propagation();
        }
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            let target = self.index_for_mouse_position(event.position);
            if target != self.cursor_offset() {
                self.select_to(target, cx);
            }
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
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
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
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

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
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
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clean: Cow<'_, str> = if new_text.contains(['\r', '\n']) {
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
        cx: &mut Context<Self>,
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
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let disp_start = content_offset_to_display_offset(&self.content, range.start, self.masked);
        let disp_end = content_offset_to_display_offset(&self.content, range.end, self.masked);
        Some(Bounds::from_corners(
            point(bounds.left() + last_layout.x_for_index(disp_start), bounds.top()),
            point(bounds.left() + last_layout.x_for_index(disp_end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let disp_idx = last_layout.index_for_x(point.x - line_point.x)?;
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

struct SingleLineTextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_x: Pixels,
}

impl IntoElement for SingleLineTextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SingleLineTextElement {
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
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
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
        let input = self.input.read(cx);
        let content = input.content.clone();
        let masked = input.masked;
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();
        let is_empty = content.is_empty();

        let (display_text, text_color): (SharedString, Hsla) = if is_empty {
            (input.placeholder.clone(), input.placeholder_color)
        } else if masked {
            let bullets = "•".repeat(content.chars().count());
            (bullets.into(), input.text_color)
        } else {
            (content.clone(), input.text_color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if !is_empty
            && !masked
            && let Some(marked_range) = input.marked_range.as_ref()
        {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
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
        let mut next_scroll_x = input.scroll_x.clamp(px(0.0), max_scroll_x);
        if cursor_pos - next_scroll_x > avail_w {
            next_scroll_x = (cursor_pos - avail_w).clamp(px(0.0), max_scroll_x);
        } else if cursor_pos < next_scroll_x {
            next_scroll_x = cursor_pos.clamp(px(0.0), max_scroll_x);
        }

        let (selection, cursor_quad) = if is_empty || selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_pos - next_scroll_x, bounds.top() + px(1.0)),
                        size(px(1.5), (bounds.bottom() - bounds.top() - px(2.0)).max(px(12.0))),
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
                    Some(fill(
                        Bounds::from_corners(
                            point(sel_x0, bounds.top()),
                            point(sel_x1, bounds.bottom()),
                        ),
                        color_alpha(0x3f79ba66),
                    ))
                } else {
                    None
                },
                None,
            )
        };

        PrepaintState {
            line: Some(shaped),
            cursor: cursor_quad,
            selection,
            scroll_x: next_scroll_x,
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
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        if let Some(line) = prepaint.line.take() {
            let _ = line.paint(
                point(bounds.left() - prepaint.scroll_x, bounds.top()),
                window.line_height(),
                window,
                cx,
            );
            let is_focused = focus_handle.is_focused(window);
            if is_focused && let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
            self.input.update(cx, |input, _cx| {
                input.last_layout = Some(line);
                input.last_bounds = Some(bounds);
                input.scroll_x = prepaint.scroll_x;
            });
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::hot_reload::call(|| self.render_inner(window, cx))
    }
}

impl TextInput {
    fn render_inner(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let lh = (self.font_size * 1.4).round();
        div()
            .key_context("PrismTextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::backspace_word))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .text_size(px(self.font_size))
            .line_height(px(lh))
            .child(SingleLineTextElement { input: cx.entity() })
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
}
