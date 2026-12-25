use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Corners, CursorStyle, Div, ElementId, Entity, FontStyle, FontWeight,
    HighlightStyle, Hsla, MouseButton, MouseDownEvent, Pixels, ScrollWheelEvent, StrikethroughStyle,
    StyledText, UnderlineStyle, WindowControlArea, canvas, div, fill, font, img, point,
    prelude::*, px, size,
};

use crate::ui::anim;
use crate::ui::assets::icon;
use crate::render::blur::{
    GaussianPyramid, PageBaseBitmap, PagePlacement, PreviewBlurCache, ProgressiveBlurConfig,
};
use crate::components::text_input::TextInput;
use crate::latex::compiler::CompileResult;
use crate::latex::parser::{
    ColAlign, DocBlock, DocStyle, InlineSpan, ListBullet, ListItem, TableRow, spans_plain_text,
};
use crate::models::{PageSize, PreviewLayout, ZoomLevel};
use crate::render::pdf_raster::RenderedDocumentSnapshot;
use crate::ui::theme::{
    BG_APP, BG_PREVIEW, BG_PREVIEW_SURROUND, BORDER_PREVIEW, FONT_MONO, FONT_SERIF, N200, N300,
    N450, N50, N600, N700, N800, N900, N950, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, color,
    color_alpha, paper_shadow, radius_pill,
};

pub struct PreviewInlineEditView<'a> {
    pub page_idx: usize,
    pub anchor_rect_logical: [f32; 4],
    pub input: &'a Entity<TextInput>,
}

pub struct PdfPreviewViewState<'a> {
    pub zoom: ZoomLevel,
    pub rotation_deg: i32,
    pub current_page: usize,
    pub highlighted_heading: Option<&'a str>,
    pub pane_width: f32,
    pub preview_fullscreen: bool,
    pub page_size: PageSize,
    pub preview_layout: PreviewLayout,
    pub cached_pages: &'a [Vec<DocBlock>],
    pub search_open: bool,
    pub search_input: &'a Entity<TextInput>,
    pub search_query: &'a str,
    pub search_match_idx: usize,
    pub cached_total_matches: Option<usize>,
    pub blur_config: ProgressiveBlurConfig,
    pub blur_cache: &'a Rc<RefCell<PreviewBlurCache>>,
    pub rendered_snapshot: Option<Arc<RenderedDocumentSnapshot>>,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub viewport_size: Rc<Cell<[f32; 2]>>,
    pub zoom_slider_bounds: Rc<Cell<[f32; 2]>>,
    pub effective_zoom_pct: u32,
    pub scrollbar_track_bounds: Rc<Cell<[f32; 2]>>,
    pub dragging_scrollbar: bool,
    pub page_placements: Rc<RefCell<Vec<PagePlacement>>>,
    pub selection_highlights: Option<(usize, &'a [[f32; 4]])>,
    pub inline_edit: Option<PreviewInlineEditView<'a>>,
    pub fast_scroll_active: bool,
}

pub struct PdfPreviewActions {
    pub on_toggle_page_style_menu: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_toggle_fullscreen: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_refresh_pdf: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_download_pdf: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_toggle_more_menu: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_rotate_ccw: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_rotate_cw: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_zoom_out: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_zoom_slider_down: Rc<dyn Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
    pub on_zoom_reset: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_zoom_in: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_toggle_search: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_search_prev: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_search_next: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_search_close: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_prev_page: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_next_page: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_go_to_pdf: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_scroll_wheel_preview: Rc<dyn Fn(&ScrollWheelEvent, &mut gpui::Window, &mut gpui::App)>,
    pub on_pdf_scrollbar_mouse_down:
        Rc<dyn Fn(&MouseDownEvent, f32, f32, &mut gpui::Window, &mut gpui::App)>,
    pub on_preview_page_mouse_down:
        Rc<dyn Fn(usize, &MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
    pub on_commit_preview_edit: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
    pub on_cancel_preview_edit: Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>,
}

/// Maps a horizontal pointer coordinate onto the continuous PDF zoom range (`50..=400%`).
pub fn zoom_percent_from_slider_x(mouse_x: f32, track_x: f32, track_w: f32) -> u32 {
    if track_w <= 1.0 {
        return 100;
    }
    let t = ((mouse_x - track_x) / track_w).clamp(0.0, 1.0);
    (50.0 + t * 350.0).round().clamp(50.0, 400.0) as u32
}

/// Computes `(thumb_top, thumb_height)` in pixels inside a PDF preview scrollbar track.
pub fn compute_pdf_scrollbar_geometry(
    track_h: f32,
    viewport_h: f32,
    content_h: f32,
    scroll_y: f32,
) -> Option<(f32, f32)> {
    if track_h <= 16.0 || viewport_h <= 16.0 || content_h <= viewport_h + 1.0 {
        return None;
    }
    let min_thumb = 32.0_f32.min(track_h);
    let thumb_h = ((viewport_h / content_h) * track_h).clamp(min_thumb, track_h);
    let max_scroll = (content_h - viewport_h).max(1.0);
    let t = (scroll_y / max_scroll).clamp(0.0, 1.0);
    let thumb_top = t * (track_h - thumb_h);
    Some((thumb_top, thumb_h))
}

/// Maps a pointer Y coordinate inside the PDF scrollbar track to a vertical scroll offset.
pub fn pdf_scroll_y_for_thumb_drag(
    local_y_in_track: f32,
    grab_offset_y: f32,
    track_h: f32,
    max_scroll_y: f32,
    thumb_h: f32,
) -> f32 {
    if max_scroll_y <= 0.0 || track_h <= 1.0 {
        return 0.0;
    }
    let usable = (track_h - thumb_h).max(1.0);
    let desired_top = (local_y_in_track - grab_offset_y).clamp(0.0, usable);
    ((desired_top / usable) * max_scroll_y).clamp(0.0, max_scroll_y)
}

/// Computes the vertical scroll offset (logical px) needed to bring `page_1based` to the top
/// of the preview scroll viewport, accounting for each page's height and the inter-page `page_gap`.
pub fn page_scroll_y_offset(page_heights: &[f32], page_1based: usize, page_gap: f32) -> f32 {
    if page_1based <= 1 || page_heights.is_empty() {
        return 0.0;
    }
    let count = (page_1based - 1).min(page_heights.len().saturating_sub(1));
    page_heights[..count]
        .iter()
        .map(|h| h + page_gap)
        .sum::<f32>()
        .max(0.0)
}

/// Returns the 1-based page index most centered/active at vertical scroll offset `scroll_y`.
pub fn page_for_scroll_y(page_heights: &[f32], scroll_y: f32, page_gap: f32) -> usize {
    if page_heights.is_empty() {
        return 1;
    }
    let anchor = (scroll_y + 120.0).max(0.0);
    let mut top = 0.0f32;
    for (idx, h) in page_heights.iter().enumerate() {
        let bottom = top + *h;
        if anchor < bottom + page_gap * 0.5 || idx + 1 == page_heights.len() {
            return idx + 1;
        }
        top = bottom + page_gap;
    }
    page_heights.len()
}

/// Returns the inclusive 0-based page range `(first_visible, last_visible)` intersecting the
/// scroll viewport `[scroll_y, scroll_y + viewport_h]`.
pub fn visible_page_range(
    page_heights: &[f32],
    scroll_y: f32,
    viewport_h: f32,
    page_gap: f32,
) -> (usize, usize) {
    if page_heights.is_empty() {
        return (0, 0);
    }
    let vp_top = scroll_y.max(0.0);
    let vp_bottom = vp_top + viewport_h.max(100.0);
    let mut top = 18.0f32;
    let mut first: Option<usize> = None;
    let mut last = page_heights.len() - 1;
    for (idx, h) in page_heights.iter().enumerate() {
        let bottom = top + *h;
        if first.is_none() && bottom >= vp_top {
            first = Some(idx);
        }
        if first.is_some() && top > vp_bottom {
            last = idx.saturating_sub(1);
            break;
        }
        top = bottom + page_gap;
    }
    let first_idx = first.unwrap_or(page_heights.len() - 1);
    (first_idx, last.max(first_idx).min(page_heights.len() - 1))
}

/// Computes total scrollable content height (logical px) for the preview viewport.
pub fn preview_content_height(
    page_heights: &[f32],
    page_gap: f32,
    bottom_scroll_pad: f32,
) -> f32 {
    if page_heights.is_empty() {
        return 18.0 + bottom_scroll_pad;
    }
    let pages_sum: f32 = page_heights.iter().sum();
    let gaps = page_gap * (page_heights.len().saturating_sub(1) as f32);
    18.0 + pages_sum + gaps + bottom_scroll_pad
}

struct SearchHighlightState {
    query_lower: String,
    active_idx: usize,
    seen: usize,
}

pub fn count_pdf_search_matches_in_pages(pages: &[Vec<DocBlock>], query: &str) -> usize {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return 0;
    }
    pages
        .iter()
        .map(|page| page.iter().map(|b| count_matches_in_block(b, &q)).sum::<usize>())
        .sum()
}

pub fn count_pdf_search_matches_in_blocks(blocks: &[DocBlock], query: &str) -> usize {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return 0;
    }
    blocks.iter().map(|b| count_matches_in_block(b, &q)).sum()
}

#[allow(dead_code)]
pub fn count_pdf_search_matches(
    blocks: &[DocBlock],
    doc_style: &DocStyle,
    page_size: PageSize,
    rotation_deg: i32,
    preview_layout: PreviewLayout,
    query: &str,
) -> usize {
    match preview_layout {
        PreviewLayout::Continuous => count_pdf_search_matches_in_blocks(blocks, query),
        PreviewLayout::Segmented => {
            let pages = paginate_blocks(blocks, doc_style, page_size, rotation_deg);
            count_pdf_search_matches_in_pages(&pages, query)
        }
    }
}

fn count_matches_in_str(text: &str, query_lower: &str) -> usize {
    if query_lower.is_empty() || text.is_empty() {
        return 0;
    }
    text.to_ascii_lowercase().matches(query_lower).count()
}

fn count_matches_in_spans(spans: &[InlineSpan], query_lower: &str) -> usize {
    let text = spans_plain_text(spans);
    count_matches_in_str(&text, query_lower)
}

fn count_matches_in_block(block: &DocBlock, q: &str) -> usize {
    match block {
        DocBlock::TitleBlock {
            title,
            author,
            date,
        } => {
            count_matches_in_spans(title, q)
                + author.as_deref().map(|a| count_matches_in_spans(a, q)).unwrap_or(0)
                + date.as_deref().map(|d| count_matches_in_spans(d, q)).unwrap_or(0)
        }
        DocBlock::Centered(inner) | DocBlock::Abstract(inner) | DocBlock::Quote(inner) => {
            inner.iter().map(|b| count_matches_in_block(b, q)).sum()
        }
        DocBlock::Heading { spans, number, .. } => {
            let mut full = Vec::new();
            if let Some(n) = number {
                full.push(InlineSpan::Text(format!("{n}  ")));
            }
            full.extend(spans.iter().cloned());
            count_matches_in_spans(&full, q)
        }
        DocBlock::Paragraph(spans) => count_matches_in_spans(spans, q),
        DocBlock::SplitRow { left, right } => {
            count_matches_in_spans(left, q) + count_matches_in_spans(right, q)
        }
        DocBlock::DisplayMath { lines, .. } => {
            lines.iter().map(|l| count_matches_in_str(l, q)).sum()
        }
        DocBlock::List { items, .. } => items
            .iter()
            .map(|it| {
                it.label.as_deref().map(|l| count_matches_in_spans(l, q)).unwrap_or(0)
                    + it.blocks
                        .iter()
                        .map(|b| count_matches_in_block(b, q))
                        .sum::<usize>()
            })
            .sum(),
        DocBlock::Verbatim(raw) => count_matches_in_str(raw, q),
        DocBlock::Theorem { blocks, .. } => {
            blocks.iter().map(|b| count_matches_in_block(b, q)).sum()
        }
        DocBlock::Table { rows, .. } => rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| count_matches_in_spans(c, q))
                    .sum::<usize>()
            })
            .sum(),
        DocBlock::Caption { label, spans } => {
            let mut full = vec![InlineSpan::Bold(format!("{label}: "))];
            full.extend(spans.iter().cloned());
            count_matches_in_spans(&full, q)
        }
        DocBlock::MultiCols { blocks, .. } => {
            blocks.iter().map(|b| count_matches_in_block(b, q)).sum()
        }
        DocBlock::MinipageRow(cols) => cols
            .iter()
            .flat_map(|c| c.iter())
            .map(|b| count_matches_in_block(b, q))
            .sum(),
        DocBlock::Rule
        | DocBlock::VSpace(_)
        | DocBlock::PageBreak
        | DocBlock::Image { .. }
        | DocBlock::TikzCd { .. }
        | DocBlock::Diagram { .. } => 0,
    }
}

pub fn render_pdf_preview(
    project_dir: &Path,
    compile: &CompileResult,
    state: PdfPreviewViewState<'_>,
    actions: PdfPreviewActions,
) -> Div {
    let (raw_pt_w, raw_pt_h) = state.page_size.dimensions_pt();
    let (pt_w, pt_h) = if state.rotation_deg % 180 == 0 {
        (raw_pt_w, raw_pt_h)
    } else {
        (raw_pt_h, raw_pt_w)
    };

    let base_paper_w = (pt_w * 0.85).clamp(360.0, 820.0);
    let aspect = pt_h / pt_w;
    let avail_w = (state.pane_width - 36.0).max(220.0);
    let (paper_w, scale) = match state.zoom {
        ZoomLevel::Fit => {
            let max_fit = if state.preview_fullscreen {
                base_paper_w * 1.45
            } else {
                base_paper_w * 1.25
            };
            let w = avail_w.min(max_fit);
            let s = (w / base_paper_w).clamp(0.42, 2.2);
            (w, s)
        }
        ZoomLevel::Percent(_) => {
            let s = state.zoom.scale_factor();
            let w = (base_paper_w * s).clamp(220.0, 2200.0);
            (w, s)
        }
    };
    let paper_min_h = paper_w * aspect;

    let doc_style = &compile.doc.style;
    let pad_x = ((doc_style.margin_left / pt_w) * base_paper_w).clamp(10.0, 72.0) * scale;
    let pad_y = ((doc_style.margin_top / pt_h) * (base_paper_w * aspect).max(200.0))
        .clamp(10.0, 72.0)
        * scale;

    let continuous_slice: [&[DocBlock]; 1];
    let fallback_pages: Vec<Vec<DocBlock>>;
    let segmented_slices: Vec<&[DocBlock]>;
    let page_slices: &[&[DocBlock]] = match state.preview_layout {
        PreviewLayout::Continuous => {
            continuous_slice = [compile.doc.blocks.as_slice()];
            &continuous_slice
        }
        PreviewLayout::Segmented => {
            if !state.cached_pages.is_empty() || compile.doc.blocks.is_empty() {
                segmented_slices = state.cached_pages.iter().map(Vec::as_slice).collect();
            } else {
                fallback_pages = paginate_blocks(
                    &compile.doc.blocks,
                    doc_style,
                    state.page_size,
                    state.rotation_deg,
                );
                segmented_slices = fallback_pages.iter().map(Vec::as_slice).collect();
            }
            &segmented_slices
        }
    };
    let total_pages = page_slices.len().max(1);
    let active_page = state.current_page.clamp(1, total_pages);

    let query_lower = if state.search_open {
        state.search_query.trim().to_ascii_lowercase()
    } else {
        String::new()
    };
    let total_matches: usize = if query_lower.is_empty() {
        0
    } else if let Some(cached) = state.cached_total_matches {
        cached
    } else {
        page_slices
            .iter()
            .map(|p| p.iter().map(|b| count_matches_in_block(b, &query_lower)).sum::<usize>())
            .sum()
    };
    let active_match_idx = if total_matches > 0 {
        state.search_match_idx % total_matches
    } else {
        0
    };
    let mut search_state = SearchHighlightState {
        query_lower: query_lower.clone(),
        active_idx: active_match_idx,
        seen: 0,
    };
    let mut next_heading_id = 0usize;

    let page_style_label = format!(
        "{} · {}",
        state.page_size.short_label(),
        state.preview_layout.short_label()
    );
    let zoom_label = match state.zoom {
        ZoomLevel::Fit => "Fit".to_string(),
        ZoomLevel::Percent(p) => format!("{p}%"),
    };

    let show_page_footer = state.preview_layout == PreviewLayout::Segmented && total_pages > 1;
    let placements = state.page_placements.clone();
    placements.borrow_mut().clear();

    let footer_h_est = if show_page_footer { 24.0 } else { 0.0 };
    let est_page_h = paper_min_h + footer_h_est;
    let page_gap = 20.0f32;
    let page_heights: Vec<f32> = if let Some(ref snapshot) = state.rendered_snapshot
        && snapshot.page_sizes.len() == page_slices.len()
        && !snapshot.page_sizes.is_empty()
    {
        snapshot
            .page_sizes
            .iter()
            .map(|&(lw, lh)| {
                let ratio = if lw > 0.0 { paper_w / lw } else { 1.0 };
                lh * ratio
            })
            .collect()
    } else {
        vec![est_page_h; page_slices.len().max(1)]
    };

    let [_, vp_h_raw] = state.viewport_size.get();
    let vp_h = if vp_h_raw > 20.0 { vp_h_raw } else { 800.0 };
    let (vis_start, vis_end) = visible_page_range(&page_heights, state.scroll_y, vp_h, page_gap);
    let cull_range = crate::render::pdf_raster::compute_cull_window(
        vis_start,
        vis_end,
        page_slices.len().max(1),
    );
    let mount_start = *cull_range.start();
    let mount_end = *cull_range.end();

    let top_spacer_h: f32 = if mount_start > 0 {
        page_heights[..mount_start.min(page_heights.len())]
            .iter()
            .map(|h| h + page_gap)
            .sum::<f32>()
    } else {
        0.0
    };
    let bottom_spacer_h: f32 = if mount_end + 1 < page_heights.len() {
        page_heights[mount_end + 1..]
            .iter()
            .map(|h| h + page_gap)
            .sum::<f32>()
    } else {
        0.0
    };

    let mut page_cards: Vec<AnyElement> = Vec::with_capacity((mount_end - mount_start + 3).max(1));
    if top_spacer_h > 0.5 {
        page_cards.push(div().w(px(paper_w)).h(px(top_spacer_h - page_gap.min(top_spacer_h))).flex_shrink_0().into_any_element());
    }

    if let Some(snapshot) = state.rendered_snapshot.clone() {
        let count = page_slices.len().max(snapshot.pages.len());
        let clamped_end = mount_end.min(count.saturating_sub(1));
        for p_idx in mount_start..=clamped_end {
            let Some(page_asset) = snapshot.page(p_idx).cloned() else {
                let ph = page_heights.get(p_idx).copied().unwrap_or(est_page_h);
                page_cards.push(render_placeholder_page_card(
                    paper_w,
                    ph,
                    show_page_footer,
                    p_idx + 1,
                    total_pages,
                ));
                continue;
            };
            let display_w = paper_w;
            let ratio = if page_asset.logical_w > 0.0 {
                display_w / page_asset.logical_w
            } else {
                1.0
            };
            let display_h = page_asset.logical_h * ratio;
            let sharp_img = page_asset.sharp_image.clone();
            let placements_ref = placements.clone();
            let on_page_down = actions.on_preview_page_mouse_down.clone();
            let page_sel_rects: Vec<[f32; 4]> = match state.selection_highlights {
                Some((sel_page, rects)) if sel_page == p_idx => rects.to_vec(),
                _ => Vec::new(),
            };

            let inline_popover = match &state.inline_edit {
                Some(edit) if edit.page_idx == p_idx => {
                    let popover_w = 290.0f32.min((display_w - 16.0).max(180.0));
                    let popover_h = 38.0f32;
                    let raw_x = edit.anchor_rect_logical[0] * ratio;
                    let pop_x = raw_x.clamp(8.0, (display_w - popover_w - 8.0).max(8.0));
                    let anchor_top = edit.anchor_rect_logical[1] * ratio;
                    let anchor_bottom =
                        (edit.anchor_rect_logical[1] + edit.anchor_rect_logical[3]) * ratio;
                    let pop_y = if anchor_bottom + 6.0 + popover_h <= display_h - 8.0 {
                        anchor_bottom + 6.0
                    } else {
                        (anchor_top - popover_h - 6.0).max(8.0)
                    };
                    let on_commit = actions.on_commit_preview_edit.clone();
                    let on_cancel = actions.on_cancel_preview_edit.clone();

                    Some(
                        div()
                            .id(("preview-inline-edit-popover", p_idx))
                            .absolute()
                            .left(px(pop_x))
                            .top(px(pop_y))
                            .w(px(popover_w))
                            .h(px(popover_h))
                            .px(px(10.0))
                            .rounded(px(10.0))
                            .bg(color(BG_APP))
                            .border_1()
                            .border_color(color(N700))
                            .shadow(paper_shadow())
                            .occlude()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(icon("pencil", 13.0, color(TEXT_TERTIARY)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(edit.input.clone()),
                            )
                            .child(
                                div()
                                    .id("preview-inline-commit")
                                    .size(px(24.0))
                                    .rounded(radius_pill())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(N800)))
                                    .active(|s| s.opacity(0.72))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_commit(w, cx);
                                    })
                                    .child(icon("check", 13.0, color(TEXT_PRIMARY))),
                            )
                            .child(
                                div()
                                    .id("preview-inline-cancel")
                                    .size(px(24.0))
                                    .rounded(radius_pill())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(N800)))
                                    .active(|s| s.opacity(0.72))
                                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                        cx.stop_propagation();
                                        on_cancel(w, cx);
                                    })
                                    .child(icon("close", 12.0, color(TEXT_SECONDARY))),
                            ),
                    )
                }
                _ => None,
            };

            let tile = div()
                .id(("pdf-page-tile", p_idx))
                .relative()
                .w(px(display_w))
                .h(px(display_h))
                .flex_shrink_0()
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                    cx.stop_propagation();
                    on_page_down(p_idx, ev, w, cx);
                })
                .child(
                    canvas(
                        move |bounds, _, _| {
                            placements_ref.borrow_mut().push(PagePlacement {
                                page_index: p_idx,
                                bounds: bounds_to_array(bounds),
                            });
                        },
                        move |bounds, (), window, _| {
                            let _ = window.paint_image(
                                bounds,
                                Corners::all(px(0.0)),
                                sharp_img.clone(),
                                0,
                                false,
                            );
                            for &[rx, ry, rw, rh] in &page_sel_rects {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            bounds.origin.x + px(rx * ratio),
                                            bounds.origin.y + px(ry * ratio),
                                        ),
                                        size(px(rw * ratio), px(rh * ratio)),
                                    ),
                                    color_alpha(0x3b82f650),
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .when_some(inline_popover, |d, pop| d.child(pop))
                .into_any_element();
            page_cards.push(tile);
        }
    } else if page_slices.len() > 8 {
        let clamped_end = mount_end.min(page_slices.len().saturating_sub(1));
        for p_idx in mount_start..=clamped_end {
            let ph = page_heights.get(p_idx).copied().unwrap_or(est_page_h);
            page_cards.push(render_placeholder_page_card(
                paper_w,
                ph,
                show_page_footer,
                p_idx + 1,
                total_pages,
            ));
        }
    } else {
        let mut doc_ctx = DocRenderCtx {
            project_dir,
            doc_style,
            existing_images: &compile.existing_images,
            highlighted_heading: state.highlighted_heading,
            search: &mut search_state,
            next_heading_id: &mut next_heading_id,
        };
        let clamped_end = mount_end.min(page_slices.len().saturating_sub(1));
        for (p_idx, page_blocks) in page_slices.iter().enumerate() {
            if p_idx < mount_start || p_idx > clamped_end {
                continue;
            }
            let page_num = p_idx + 1;
            let mut rendered_blocks: Vec<AnyElement> = Vec::with_capacity(page_blocks.len());
            for b in *page_blocks {
                rendered_blocks.push(render_doc_block(&mut doc_ctx, b, scale, false, false, 0));
            }
            page_cards.push(render_preview_page_card(
                paper_w,
                paper_min_h,
                pad_x,
                pad_y,
                scale,
                show_page_footer,
                page_num,
                total_pages,
                rendered_blocks,
            ));
        }
    }

    if bottom_spacer_h > 0.5 {
        page_cards.push(div().w(px(paper_w)).h(px(bottom_spacer_h - page_gap.min(bottom_spacer_h))).flex_shrink_0().into_any_element());
    }

    let layout_anim_key = (state.page_size as usize) * 16
        + (state.preview_layout as usize) * 8
        + ((state.rotation_deg.rem_euclid(360) / 90) as usize);
    let cards_wrap = div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(20.0))
        .children(page_cards);

    let toolbar = render_preview_toolbar(page_style_label, state.preview_fullscreen, &actions);
    let search_bar = if state.search_open {
        Some(render_preview_search_bar(
            state.search_input,
            &query_lower,
            active_match_idx,
            total_matches,
            &actions,
        ))
    } else {
        None
    };
    let bottom_island = render_preview_bottom_island(
        zoom_label,
        state.effective_zoom_pct,
        state.zoom_slider_bounds.clone(),
        state.search_open,
        active_page,
        total_pages,
        &actions,
    );

    let bottom_scroll_pad = if state.blur_config.enabled {
        state.blur_config.height_px.max(96.0)
    } else {
        96.0
    };
    let blur_overlay = if state.blur_config.enabled && state.blur_config.height_px > 1.0 {
        state.rendered_snapshot.as_ref().map(|snapshot| {
            render_preview_bottom_progressive_blur(
                state.blur_config,
                state.blur_cache.clone(),
                snapshot.clone(),
                placements.clone(),
            )
        })
    } else {
        None
    };

    let on_scroll_wheel_preview = actions.on_scroll_wheel_preview.clone();
    let total_content_h = preview_content_height(&page_heights, page_gap, bottom_scroll_pad);
    let scrollbar_track_h = (vp_h - 16.0).max(24.0);
    let scrollbar_geom = compute_pdf_scrollbar_geometry(
        scrollbar_track_h,
        vp_h,
        total_content_h,
        state.scroll_y,
    );
    let scrollbar_overlay = scrollbar_geom.map(|(thumb_top, thumb_h)| {
        let track_probe = state.scrollbar_track_bounds.clone();
        let on_sb_down = actions.on_pdf_scrollbar_mouse_down.clone();
        let dragging = state.dragging_scrollbar;
        div()
            .id("pdf-vertical-scrollbar")
            .absolute()
            .top(px(54.0))
            .bottom(px(10.0))
            .right(px(4.0))
            .w(px(14.0))
            .cursor(CursorStyle::PointingHand)
            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                cx.stop_propagation();
                on_sb_down(ev, thumb_top, thumb_h, w, cx);
            })
            .child(
                canvas(
                    move |bounds, _, _| {
                        track_probe.set([
                            f32::from(bounds.origin.y),
                            f32::from(bounds.size.height),
                        ]);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            // Track pill
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(3.0))
                    .w(px(6.0))
                    .rounded(radius_pill())
                    .bg(color_alpha(if dragging { 0x00000022 } else { 0x00000012 })),
            )
            // Thumb pill
            .child(
                div()
                    .absolute()
                    .top(px(thumb_top))
                    .right(px(3.0))
                    .w(px(6.0))
                    .h(px(thumb_h))
                    .rounded(radius_pill())
                    .bg(color_alpha(if dragging { 0x00000099 } else { 0x00000058 }))
                    .border_1()
                    .border_color(color_alpha(0xffffff40)),
            )
    });
    let viewport_size_probe = state.viewport_size.clone();
    let content_w_px = if paper_w > avail_w {
        Some(paper_w + 32.0)
    } else {
        None
    };
    div()
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .bg(color(BG_PREVIEW))
        .rounded(px(16.0))
        .border_1()
        .border_color(color(BORDER_PREVIEW))
        .overflow_hidden()
        .child(toolbar)
        // Paper canvas (direct Lenis-controlled viewport matching code editor reliability)
        .child(
            div()
                .id("pdf-paper-scroll")
                .relative()
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .rounded_b(px(15.0))
                .bg(color(BG_PREVIEW_SURROUND))
                .on_scroll_wheel(move |event, w, cx| {
                    on_scroll_wheel_preview(event, w, cx);
                })
                .child(
                    canvas(
                        move |bounds, _, _| {
                            viewport_size_probe.set([
                                f32::from(bounds.size.width),
                                f32::from(bounds.size.height),
                            ]);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(-state.scroll_y))
                        .left(px(-state.scroll_x))
                        .when_some(content_w_px, |d, w| d.w(px(w)))
                        .when(content_w_px.is_none(), |d| d.w_full())
                        .py(px(18.0))
                        .px(px(16.0))
                        .pb(px(bottom_scroll_pad))
                        .flex()
                        .flex_col()
                        .child(anim::slide_up_fade(
                            ("pdf-canvas-anim", layout_anim_key),
                            180,
                            6.0,
                            cards_wrap,
                        )),
                ),
        )
        // Floating fast-scroll page badge on long documents
        .when(state.fast_scroll_active && total_pages > 5, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(68.0))
                    .right(px(26.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(radius_pill())
                    .bg(color_alpha(0x111216e0))
                    .border_1()
                    .border_color(color(N700))
                    .shadow(paper_shadow())
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(TEXT_PRIMARY))
                    .child(format!("Page {active_page} / {total_pages}")),
            )
        })
        // Bottom progressive Gaussian blur behind floating controls (scroll-through)
        .when_some(blur_overlay, |d, blur_el| d.child(blur_el))
        // Interactive vertical scrollbar (above bottom blur so dragging works end-to-end)
        .when_some(scrollbar_overlay, |d, sb| d.child(sb))
        // Floating PDF Search Bar (when search is active)
        .when_some(search_bar, |d, bar| d.child(bar))
        // Bottom floating dark pill controls: Rotate | Zoom - / Reset / + | Search | Prev / Page / Next
        .child(bottom_island)
}

#[inline(never)]
fn render_placeholder_page_card(
    sheet_w: f32,
    total_h: f32,
    show_page_footer: bool,
    page_num: usize,
    total_pages: usize,
) -> AnyElement {
    let footer_h = if show_page_footer { 24.0 } else { 0.0 };
    let sheet_h = (total_h - footer_h).max(160.0);
    let sheet = div()
        .w(px(sheet_w))
        .h(px(sheet_h))
        .flex_shrink_0()
        .bg(color(N50))
        .px(px((sheet_w * 0.1).clamp(18.0, 56.0)))
        .py(px((sheet_w * 0.09).clamp(18.0, 52.0)))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(div().w(px(sheet_w * 0.42)).h(px(12.0)).rounded(px(4.0)).bg(color(N200)))
        .child(div().w(px(sheet_w * 0.78)).h(px(7.0)).rounded(px(3.0)).bg(color(0xededf0)))
        .child(div().w(px(sheet_w * 0.74)).h(px(7.0)).rounded(px(3.0)).bg(color(0xededf0)))
        .child(div().w(px(sheet_w * 0.68)).h(px(7.0)).rounded(px(3.0)).bg(color(0xededf0)))
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(color(N450))
                .child(format!("Page {page_num}")),
        );

    if show_page_footer {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(sheet)
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(color(N450))
                    .child(format!("Page {page_num} of {total_pages}")),
            )
            .into_any_element()
    } else {
        sheet.into_any_element()
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_preview_page_card(
    sheet_w: f32,
    sheet_min_h: f32,
    pad_x: f32,
    pad_y: f32,
    scale: f32,
    show_page_footer: bool,
    page_num: usize,
    total_pages: usize,
    rendered_blocks: Vec<AnyElement>,
) -> AnyElement {
    let sheet = div()
        .w(px(sheet_w))
        .min_h(px(sheet_min_h))
        .flex_shrink_0()
        .overflow_hidden()
        .px(px(pad_x))
        .py(px(pad_y))
        .bg(color(N50))
        .flex()
        .flex_col()
        .gap(px(5.0 * scale))
        .children(rendered_blocks);

    if show_page_footer {
        let footer_text = format!("Page {page_num} of {total_pages}");
        let footer = div()
            .text_size(px(11.0))
            .text_color(color(N450))
            .child(footer_text);
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(sheet)
            .child(footer)
            .into_any_element()
    } else {
        sheet.into_any_element()
    }
}

#[inline(never)]
fn render_preview_toolbar(
    page_style_label: String,
    preview_fullscreen: bool,
    actions: &PdfPreviewActions,
) -> Div {
    let on_toggle_page_style_menu = actions.on_toggle_page_style_menu.clone();
    let on_toggle_fullscreen = actions.on_toggle_fullscreen.clone();
    let on_refresh_pdf = actions.on_refresh_pdf.clone();
    let on_download_pdf = actions.on_download_pdf.clone();
    let on_toggle_more_menu = actions.on_toggle_more_menu.clone();

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(56.0))
        .pl(px(14.0))
        .pr(px(126.0))
        .border_b_1()
        .border_color(color(BORDER_PREVIEW))
        .child(
            div()
                .id("page-style-btn")
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(px(6.0))
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .hover(|s| s.bg(color(BORDER_PREVIEW)))
                .active(|s| s.opacity(0.72))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on_toggle_page_style_menu(w, cx);
                })
                .child(icon("page_layout", 14.0, color(N450)))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(N900))
                        .child(page_style_label),
                )
                .child(icon("chevron_down", 13.0, color(N450))),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(8.0))
                .h_full()
                .window_control_area(WindowControlArea::Drag)
                .occlude(),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(px(6.0))
                .child(
                    div()
                        .id("preview-fullscreen-btn")
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_shrink_0()
                        .gap(px(6.0))
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .when(preview_fullscreen, |d| d.bg(color(BORDER_PREVIEW)))
                        .hover(|s| s.bg(color(BORDER_PREVIEW)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_toggle_fullscreen(w, cx);
                        })
                        .child(icon(
                            if preview_fullscreen {
                                "fullscreen_exit"
                            } else {
                                "fullscreen_enter"
                            },
                            14.0,
                            color(N900),
                        ))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(N900))
                                .child(if preview_fullscreen {
                                    "Exit reader"
                                } else {
                                    "Fullscreen"
                                }),
                        ),
                )
                .child(
                    div()
                        .id("refresh-pdf-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(BORDER_PREVIEW)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_refresh_pdf(w, cx);
                        })
                        .child(icon("refresh", 15.0, color(N900))),
                )
                .child(
                    div()
                        .id("download-pdf-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(BORDER_PREVIEW)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_download_pdf(w, cx);
                        })
                        .child(icon("download", 16.0, color(N900))),
                )
                .child(
                    div()
                        .id("preview-more-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(BORDER_PREVIEW)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            on_toggle_more_menu(w, cx);
                        })
                        .child(icon("more_horizontal", 16.0, color(N900))),
                ),
        )
}

#[inline(never)]
fn render_preview_search_bar(
    search_input: &Entity<TextInput>,
    query_lower: &str,
    active_match_idx: usize,
    total_matches: usize,
    actions: &PdfPreviewActions,
) -> AnyElement {
    let on_search_prev = actions.on_search_prev.clone();
    let on_search_next = actions.on_search_next.clone();
    let on_search_close = actions.on_search_close.clone();

    let match_badge = if query_lower.is_empty() || total_matches == 0 {
        "0 / 0".to_string()
    } else {
        format!("{} / {}", active_match_idx + 1, total_matches)
    };

    let bar = div()
        .absolute()
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .w(px(340.0))
                .h(px(38.0))
                .px(px(12.0))
                .rounded(radius_pill())
                .bg(color(BG_APP))
                .border_1()
                .border_color(color(N700))
                .shadow(paper_shadow())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon("search", 14.0, color(TEXT_TERTIARY)))
                .child(div().flex_1().min_w_0().child(search_input.clone()))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(color(TEXT_SECONDARY))
                        .child(match_badge),
                )
                .child(
                    div()
                        .id("pdf-search-prev")
                        .size(px(24.0))
                        .rounded(radius_pill())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_search_prev(w, cx);
                        })
                        .child(icon("chevron_up", 13.0, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("pdf-search-next")
                        .size(px(24.0))
                        .rounded(radius_pill())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_search_next(w, cx);
                        })
                        .child(icon("chevron_down", 13.0, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("pdf-search-close")
                        .size(px(24.0))
                        .rounded(radius_pill())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_search_close(w, cx);
                        })
                        .child(icon("close", 12.0, color(TEXT_SECONDARY))),
                ),
        );
    anim::slide_from_bottom_abs("pdf-search-bar-anim", 180, 66.0, 12.0, bar)
}

#[inline(never)]
fn render_preview_bottom_island(
    zoom_label: String,
    effective_zoom_pct: u32,
    zoom_slider_bounds: Rc<Cell<[f32; 2]>>,
    search_open: bool,
    active_page: usize,
    total_pages: usize,
    actions: &PdfPreviewActions,
) -> AnyElement {
    let on_rotate_ccw = actions.on_rotate_ccw.clone();
    let on_rotate_cw = actions.on_rotate_cw.clone();
    let on_zoom_out = actions.on_zoom_out.clone();
    let on_zoom_slider_down = actions.on_zoom_slider_down.clone();
    let on_zoom_reset = actions.on_zoom_reset.clone();
    let on_zoom_in = actions.on_zoom_in.clone();
    let on_toggle_search = actions.on_toggle_search.clone();
    let on_prev_page = actions.on_prev_page.clone();
    let on_next_page = actions.on_next_page.clone();
    let on_go_to_pdf = actions.on_go_to_pdf.clone();
    let slider_frac = (((effective_zoom_pct.clamp(50, 400) as f32) - 50.0) / 350.0).clamp(0.0, 1.0);

    let island = div()
        .absolute()
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .h(px(40.0))
                .px(px(10.0))
                .bg(color(BG_APP))
                .border_1()
                .border_color(color(N700))
                .rounded(radius_pill())
                .shadow(paper_shadow())
                .child(
                    div()
                        .id("rotate-ccw")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_rotate_ccw(w, cx);
                        })
                        .child(icon("rotate_ccw", 14.5, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("rotate-cw")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_rotate_cw(w, cx);
                        })
                        .child(icon("rotate_cw", 14.5, color(TEXT_SECONDARY))),
                )
                .child(div().w(px(1.0)).h(px(16.0)).mx(px(2.0)).bg(color(N700)))
                .child(
                    div()
                        .id("pdf-zoom-out")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_zoom_out(w, cx);
                        })
                        .child(icon("minus", 13.0, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("pdf-zoom-slider")
                        .w(px(76.0))
                        .h(px(24.0))
                        .mx(px(2.0))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                            cx.stop_propagation();
                            on_zoom_slider_down(ev, w, cx);
                        })
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    zoom_slider_bounds.set([
                                        f32::from(bounds.origin.x),
                                        f32::from(bounds.size.width),
                                    ]);
                                },
                                move |bounds, (), window, _| {
                                    let track_h = 3.0f32;
                                    let w = f32::from(bounds.size.width);
                                    let cy = f32::from(bounds.origin.y)
                                        + f32::from(bounds.size.height) * 0.5;
                                    let ox = f32::from(bounds.origin.x);
                                    // Background track
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(px(ox), px(cy - track_h * 0.5)),
                                            size(px(w), px(track_h)),
                                        ),
                                        color(N700),
                                    ));
                                    // Active filled segment
                                    let fill_w = (w * slider_frac).max(0.0);
                                    if fill_w > 0.5 {
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(px(ox), px(cy - track_h * 0.5)),
                                                size(px(fill_w), px(track_h)),
                                            ),
                                            color(TEXT_PRIMARY),
                                        ));
                                    }
                                    // Circular thumb (10px)
                                    let thumb_d = 10.0f32;
                                    let tx = (ox + w * slider_frac - thumb_d * 0.5)
                                        .clamp(ox, (ox + w - thumb_d).max(ox));
                                    let mut thumb = fill(
                                        Bounds::new(
                                            point(px(tx), px(cy - thumb_d * 0.5)),
                                            size(px(thumb_d), px(thumb_d)),
                                        ),
                                        color(TEXT_PRIMARY),
                                    );
                                    thumb.corner_radii = Corners::all(px(thumb_d * 0.5));
                                    window.paint_quad(thumb);
                                },
                            )
                            .w_full()
                            .h_full(),
                        ),
                )
                .child(
                    div()
                        .id("pdf-zoom-in")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_zoom_in(w, cx);
                        })
                        .child(icon("plus", 13.0, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("pdf-zoom-reset")
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_zoom_reset(w, cx);
                        })
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child(zoom_label),
                )
                .child(div().w(px(1.0)).h(px(16.0)).mx(px(2.0)).bg(color(N700)))
                .child(
                    div()
                        .id("pdf-search-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .when(search_open, |d| d.bg(color(N700)))
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_toggle_search(w, cx);
                        })
                        .child(icon(
                            "search",
                            14.0,
                            if search_open {
                                color(TEXT_PRIMARY)
                            } else {
                                color(TEXT_SECONDARY)
                            },
                        )),
                )
                .child(div().w(px(1.0)).h(px(16.0)).mx(px(2.0)).bg(color(N700)))
                .child(
                    div()
                        .id("pdf-prev-page")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_prev_page(w, cx);
                        })
                        .child(icon("chevron_left", 14.0, color(TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("go-to-pdf-btn")
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_go_to_pdf(w, cx);
                        })
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child(if total_pages > 1 {
                            format!("{active_page}/{total_pages}")
                        } else {
                            "Go to PDF".to_string()
                        }),
                )
                .child(
                    div()
                        .id("pdf-next-page")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.0))
                        .rounded(radius_pill())
                        .cursor_pointer()
                        .hover(|s| s.bg(color(N800)))
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            on_next_page(w, cx);
                        })
                        .child(icon("chevron_right", 14.0, color(TEXT_SECONDARY))),
                ),
        );
    anim::slide_from_bottom_abs("pdf-bottom-island-anim", 220, 18.0, 12.0, island)
}

fn bounds_to_array(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

#[inline(never)]
fn render_preview_bottom_progressive_blur(
    config: ProgressiveBlurConfig,
    blur_cache: Rc<RefCell<PreviewBlurCache>>,
    snapshot: Arc<RenderedDocumentSnapshot>,
    placements: Rc<RefCell<Vec<PagePlacement>>>,
) -> AnyElement {
    canvas(
        |_bounds, _, _| {},
        move |bounds, (), window, cx| {
            let pyramids: Vec<Option<&GaussianPyramid>> = snapshot
                .pages
                .iter()
                .map(|p| p.as_ref().and_then(|asset| asset.blur_pyramid.as_deref()))
                .collect();
            let bases: Vec<Option<&PageBaseBitmap>> = snapshot
                .pages
                .iter()
                .map(|p| p.as_ref().map(|asset| asset.base_bitmap.as_ref()))
                .collect();
            if let Some(img) = blur_cache.borrow_mut().composite_from_snapshot(
                bounds,
                &placements.borrow(),
                snapshot.id,
                &pyramids,
                &bases,
                BG_PREVIEW_SURROUND,
                &config,
                window,
                cx,
            ) {
                let _ = window.paint_image(
                    bounds,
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
        },
    )
    .absolute()
    .left_0()
    .right_0()
    .bottom_0()
    .h(px(config.height_px))
    .into_any_element()
}

pub fn paginate_blocks(
    blocks: &[DocBlock],
    doc_style: &DocStyle,
    page_size: PageSize,
    rotation_deg: i32,
) -> Vec<Vec<DocBlock>> {
    let (raw_w, raw_h) = page_size.dimensions_pt();
    let (pt_w, pt_h) = if rotation_deg % 180 == 0 {
        (raw_w, raw_h)
    } else {
        (raw_h, raw_w)
    };
    let content_w = (pt_w - doc_style.margin_left - doc_style.margin_right).max(140.0);
    let usable_h = (pt_h - doc_style.margin_top - doc_style.margin_bottom).max(160.0);
    let base_fs = doc_style.base_font_size;

    let mut pages: Vec<Vec<DocBlock>> = Vec::new();
    let mut cur_page: Vec<DocBlock> = Vec::new();
    let mut cur_y = 0.0f32;

    for block in blocks {
        match block {
            DocBlock::PageBreak => {
                if !cur_page.is_empty() {
                    pages.push(std::mem::take(&mut cur_page));
                    cur_y = 0.0;
                }
            }
            DocBlock::List {
                ordered,
                bullet,
                compact,
                indent_pt,
                items,
            } => {
                let mut cur_items: Vec<ListItem> = Vec::new();
                let item_w = (content_w - indent_pt.max(15.0)).max(80.0);
                for item in items {
                    let item_h = estimate_list_item_height(item, base_fs, item_w, *compact);
                    if !cur_items.is_empty() && cur_y + item_h > usable_h {
                        cur_page.push(DocBlock::List {
                            ordered: *ordered,
                            bullet: bullet.clone(),
                            compact: *compact,
                            indent_pt: *indent_pt,
                            items: std::mem::take(&mut cur_items),
                        });
                        pages.push(std::mem::take(&mut cur_page));
                        cur_y = 0.0;
                    } else if cur_items.is_empty() && !cur_page.is_empty() && cur_y + item_h > usable_h
                    {
                        pages.push(std::mem::take(&mut cur_page));
                        cur_y = 0.0;
                    }
                    cur_items.push(item.clone());
                    cur_y += item_h;
                }
                if !cur_items.is_empty() {
                    cur_page.push(DocBlock::List {
                        ordered: *ordered,
                        bullet: bullet.clone(),
                        compact: *compact,
                        indent_pt: *indent_pt,
                        items: cur_items,
                    });
                }
            }
            _ => {
                let est_h = estimate_block_height(block, doc_style, content_w, false);
                let orphan_guard = if matches!(block, DocBlock::Heading { .. }) {
                    24.0
                } else {
                    0.0
                };
                if !cur_page.is_empty() && cur_y + est_h + orphan_guard > usable_h {
                    pages.push(std::mem::take(&mut cur_page));
                    cur_y = 0.0;
                }
                cur_page.push(block.clone());
                cur_y += est_h;
            }
        }
    }

    if !cur_page.is_empty() || pages.is_empty() {
        pages.push(cur_page);
    }
    pages
}

fn estimate_spans_wrapped_lines(spans: &[InlineSpan], fs: f32, max_w: f32) -> usize {
    let chars_per_line = (max_w / (fs * 0.48)).max(12.0);
    let mut total = 0usize;
    let mut cur_line_chars = 0usize;
    for span in spans {
        match span {
            InlineSpan::LineBreak => {
                let len = cur_line_chars.max(1);
                total += ((len as f32) / chars_per_line).ceil() as usize;
                cur_line_chars = 0;
            }
            _ => {
                let s = match span {
                    InlineSpan::Text(t)
                    | InlineSpan::Bold(t)
                    | InlineSpan::Italic(t)
                    | InlineSpan::BoldItalic(t)
                    | InlineSpan::Code(t)
                    | InlineSpan::Underline(t)
                    | InlineSpan::Strikethrough(t)
                    | InlineSpan::SmallCaps(t)
                    | InlineSpan::Math(t)
                    | InlineSpan::Superscript(t)
                    | InlineSpan::Subscript(t) => t.as_str(),
                    InlineSpan::Run { text, .. } => text.as_str(),
                    InlineSpan::Link { label, .. } => label.as_str(),
                    InlineSpan::LatexLogo => "LaTeX",
                    InlineSpan::LineBreak => "",
                };
                let mut parts = s.split('\n');
                if let Some(first) = parts.next() {
                    cur_line_chars += first.chars().count();
                }
                for part in parts {
                    let len = cur_line_chars.max(1);
                    total += ((len as f32) / chars_per_line).ceil() as usize;
                    cur_line_chars = part.chars().count();
                }
            }
        }
    }
    let len = cur_line_chars.max(1);
    total += ((len as f32) / chars_per_line).ceil() as usize;
    total.max(1)
}

fn estimate_list_item_height(item: &ListItem, base_fs: f32, item_w: f32, compact: bool) -> f32 {
    let dummy_style = DocStyle {
        base_font_size: base_fs,
        ..Default::default()
    };
    let body_h: f32 = item
        .blocks
        .iter()
        .map(|b| estimate_block_height(b, &dummy_style, item_w, compact))
        .sum();
    body_h.max(base_fs * 1.24)
}

fn estimate_block_height(
    block: &DocBlock,
    style: &DocStyle,
    avail_w: f32,
    compact_parent: bool,
) -> f32 {
    let fs = style.base_font_size;
    match block {
        DocBlock::TitleBlock {
            title,
            author,
            date,
        } => {
            let mut h = estimate_spans_wrapped_lines(title, 18.0, avail_w) as f32 * 22.0;
            if let Some(a) = author {
                h += estimate_spans_wrapped_lines(a, 11.5, avail_w) as f32 * 15.0;
            }
            if let Some(d) = date {
                h += estimate_spans_wrapped_lines(d, 10.5, avail_w) as f32 * 14.0;
            }
            h + 8.0
        }
        DocBlock::Centered(inner) | DocBlock::Abstract(inner) | DocBlock::Quote(inner) => {
            inner
                .iter()
                .map(|b| estimate_block_height(b, style, avail_w, false))
                .sum::<f32>()
                + 4.0
        }
        DocBlock::Heading { spans, level, .. } => {
            let (h_fs, lh, gap) = match *level {
                0 => (fs * 1.6, fs * 1.9, 7.0),
                1 => (fs * 1.18, fs * 1.35, 4.5),
                2 => (fs * 1.08, fs * 1.28, 3.5),
                _ => (fs * 1.02, fs * 1.22, 2.5),
            };
            let lines = estimate_spans_wrapped_lines(spans, h_fs, avail_w) as f32;
            let rule_extra = if style.section_has_rule && *level == 1 {
                3.8
            } else {
                2.5
            };
            gap + lines * lh + rule_extra
        }
        DocBlock::Paragraph(spans) => {
            let max_scale = spans
                .iter()
                .map(span_size_scale)
                .fold(1.0f32, f32::max);
            let eff_fs = fs * max_scale;
            let lines = estimate_spans_wrapped_lines(spans, eff_fs, avail_w) as f32;
            lines * (eff_fs * 1.24) + if compact_parent { 1.0 } else { 3.5 }
        }
        DocBlock::SplitRow { left, right } => {
            let max_scale = left
                .iter()
                .chain(right.iter())
                .map(span_size_scale)
                .fold(1.0f32, f32::max)
                .clamp(0.6, 2.0);
            fs * max_scale * 1.28 + 1.0
        }
        DocBlock::DisplayMath { lines, .. } => lines.len().max(1) as f32 * 15.0 + 5.0,
        DocBlock::List {
            compact,
            indent_pt,
            items,
            ..
        } => {
            let item_w = (avail_w - indent_pt.max(15.0)).max(60.0);
            items
                .iter()
                .map(|it| estimate_list_item_height(it, fs, item_w, *compact))
                .sum::<f32>()
                + if *compact { 0.0 } else { 2.0 }
        }
        DocBlock::Verbatim(raw) => raw.lines().count().max(1) as f32 * (fs * 1.15) + 14.0,
        DocBlock::Theorem { qed, blocks, .. } => {
            let inner_h: f32 = blocks
                .iter()
                .map(|b| estimate_block_height(b, style, (avail_w - 12.0).max(60.0), false))
                .sum();
            fs * 1.3 + inner_h + if *qed { 14.0 } else { 4.0 }
        }
        DocBlock::Table {
            rows,
            spread_fill,
            has_vertical_borders,
            ..
        } => {
            if *spread_fill && !*has_vertical_borders {
                rows.len().max(1) as f32 * (fs * 1.20) + 1.5
            } else {
                rows.len().max(1) as f32 * (fs * 1.45 + 5.0) + 8.0
            }
        }
        DocBlock::Caption { .. } => 17.0,
        DocBlock::Rule => 10.0,
        DocBlock::VSpace(pt) => (*pt * 0.75).clamp(0.0, 36.0),
        DocBlock::PageBreak => 0.0,
        DocBlock::MultiCols { cols, blocks } => {
            let col_count = (*cols).max(1);
            let col_w = (avail_w / col_count as f32).max(60.0);
            let split = blocks.len().div_ceil(col_count);
            let mut max_h = 0.0f32;
            for chunk in blocks.chunks(split.max(1)) {
                let h: f32 = chunk
                    .iter()
                    .map(|b| estimate_block_height(b, style, col_w, false))
                    .sum();
                max_h = max_h.max(h);
            }
            max_h + 4.0
        }
        DocBlock::MinipageRow(cols) => {
            let col_count = cols.len().max(1);
            let col_w = (avail_w / col_count as f32).max(60.0);
            let max_h = cols
                .iter()
                .map(|col| {
                    col.iter()
                        .map(|b| estimate_block_height(b, style, col_w, false))
                        .sum::<f32>()
                })
                .fold(0.0f32, f32::max);
            max_h + 4.0
        }
        DocBlock::Image { .. } => 140.0,
        DocBlock::TikzCd { rows, .. } => rows.len().max(1) as f32 * 16.0 + 8.0,
        DocBlock::Diagram { title, labels, .. } => {
            34.0 + if title.is_some() { 18.0 } else { 0.0 } + labels.len() as f32 * 14.0
        }
    }
}

fn span_size_scale(span: &InlineSpan) -> f32 {
    match span {
        InlineSpan::Run { size_scale, .. } => *size_scale,
        InlineSpan::Link { size_scale, .. } => *size_scale,
        _ => 1.0,
    }
}

fn merge_highlight_styles(
    base: Option<&HighlightStyle>,
    search: Option<&HighlightStyle>,
) -> HighlightStyle {
    match (base, search) {
        (Some(b), Some(s)) => HighlightStyle {
            color: s.color.or(b.color),
            font_weight: b.font_weight,
            font_style: b.font_style,
            background_color: s.background_color.or(b.background_color),
            underline: b.underline,
            strikethrough: b.strikethrough,
            fade_out: b.fade_out,
        },
        (Some(b), None) => *b,
        (None, Some(s)) => *s,
        (None, None) => HighlightStyle::default(),
    }
}

/// Applies case-insensitive search highlights over `base_highlights`, returning strictly sorted,
/// non-overlapping byte ranges so `gpui::StyledText` never panics on overlapping runs.
pub fn apply_search_highlights(
    full_text: &str,
    base_highlights: Vec<(Range<usize>, HighlightStyle)>,
    query_lower: &str,
    active_idx: usize,
    seen: &mut usize,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if query_lower.is_empty() || full_text.is_empty() {
        return base_highlights;
    }

    let lower = full_text.to_ascii_lowercase();
    let mut matches: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (m_start, m_slice) in lower.match_indices(query_lower) {
        let m_end = m_start + m_slice.len();
        if m_start < m_end
            && full_text.is_char_boundary(m_start)
            && full_text.is_char_boundary(m_end)
        {
            let is_active = *seen == active_idx;
            *seen += 1;
            let bg = if is_active {
                color(0xfb923c)
            } else {
                color(0xfef08a)
            };
            matches.push((
                m_start..m_end,
                HighlightStyle {
                    background_color: Some(bg),
                    color: Some(color(N950)),
                    ..Default::default()
                },
            ));
        }
    }

    if matches.is_empty() {
        return base_highlights;
    }

    let mut bounds: Vec<usize> = Vec::with_capacity(base_highlights.len() * 2 + matches.len() * 2 + 2);
    bounds.push(0);
    bounds.push(full_text.len());
    for (r, _) in &base_highlights {
        if r.start <= full_text.len() && r.end <= full_text.len() {
            bounds.push(r.start);
            bounds.push(r.end);
        }
    }
    for (r, _) in &matches {
        bounds.push(r.start);
        bounds.push(r.end);
    }
    bounds.sort_unstable();
    bounds.dedup();

    let mut result = Vec::with_capacity(bounds.len());
    let mut bi = 0usize;
    let mut mi = 0usize;
    for pair in bounds.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if a >= b {
            continue;
        }
        while bi < base_highlights.len() && base_highlights[bi].0.end <= a {
            bi += 1;
        }
        while mi < matches.len() && matches[mi].0.end <= a {
            mi += 1;
        }
        let base_st = base_highlights
            .get(bi)
            .filter(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, st)| st);
        let search_st = matches
            .get(mi)
            .filter(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, st)| st);
        if base_st.is_some() || search_st.is_some() {
            result.push((a..b, merge_highlight_styles(base_st, search_st)));
        }
    }
    result
}

fn render_plain_with_search(
    text: &str,
    search: &mut SearchHighlightState,
) -> StyledText {
    let hl = apply_search_highlights(
        text,
        Vec::new(),
        &search.query_lower,
        search.active_idx,
        &mut search.seen,
    );
    StyledText::new(text.to_string()).with_highlights(hl)
}

fn render_styled_spans(
    spans: &[InlineSpan],
    base_color: Hsla,
    force_italic: bool,
    hidelinks: bool,
    search: &mut SearchHighlightState,
) -> StyledText {
    let mut text_cap = 0usize;
    for span in spans {
        text_cap += match span {
            InlineSpan::Text(t)
            | InlineSpan::Bold(t)
            | InlineSpan::Italic(t)
            | InlineSpan::BoldItalic(t)
            | InlineSpan::Code(t)
            | InlineSpan::Underline(t)
            | InlineSpan::Strikethrough(t)
            | InlineSpan::SmallCaps(t)
            | InlineSpan::Math(t)
            | InlineSpan::Superscript(t)
            | InlineSpan::Subscript(t) => t.len(),
            InlineSpan::Run { text, .. } => text.len(),
            InlineSpan::Link { label, .. } => label.len(),
            InlineSpan::LatexLogo => 5,
            InlineSpan::LineBreak => 1,
        };
    }
    let mut full_text = String::with_capacity(text_cap);
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();

    for span in spans {
        let start = full_text.len();
        match span {
            InlineSpan::Text(t) => {
                full_text.push_str(t);
                if force_italic && !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Bold(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_weight: Some(FontWeight::BOLD),
                            font_style: if force_italic {
                                Some(FontStyle::Italic)
                            } else {
                                None
                            },
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Italic(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::BoldItalic(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_weight: Some(FontWeight::BOLD),
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Run {
                text,
                bold,
                italic,
                small_caps,
                ..
            } => {
                let display = if *small_caps {
                    text.to_uppercase()
                } else {
                    text.clone()
                };
                full_text.push_str(&display);
                let effective_italic = *italic || force_italic;
                if !display.is_empty() && (*bold || effective_italic) {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_weight: if *bold { Some(FontWeight::BOLD) } else { None },
                            font_style: if effective_italic {
                                Some(FontStyle::Italic)
                            } else {
                                None
                            },
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Code(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            background_color: Some(color_alpha(0x00000012)),
                            color: Some(color(0x1e293b)),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Underline(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            underline: Some(UnderlineStyle {
                                thickness: px(1.0),
                                color: Some(base_color),
                                wavy: false,
                            }),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Strikethrough(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            strikethrough: Some(StrikethroughStyle {
                                thickness: px(1.0),
                                color: Some(base_color),
                            }),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::SmallCaps(t) => {
                full_text.push_str(t);
                if !t.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_weight: Some(FontWeight::MEDIUM),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Link { label, .. } => {
                full_text.push_str(label);
                if !label.is_empty() && !hidelinks {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            color: Some(color(0x1d4ed8)),
                            underline: Some(UnderlineStyle {
                                thickness: px(1.0),
                                color: Some(color(0x1d4ed8)),
                                wavy: false,
                            }),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Math(m) => {
                full_text.push_str(m);
                if !m.is_empty() {
                    highlights.push((
                        start..full_text.len(),
                        HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            color: Some(color(N950)),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Superscript(t) | InlineSpan::Subscript(t) => {
                full_text.push_str(t);
            }
            InlineSpan::LatexLogo => {
                full_text.push_str("LaTeX");
            }
            InlineSpan::LineBreak => {
                full_text.push('\n');
            }
        }
    }

    let merged = apply_search_highlights(
        &full_text,
        highlights,
        &search.query_lower,
        search.active_idx,
        &mut search.seen,
    );
    StyledText::new(full_text).with_highlights(merged)
}

fn split_spans_by_line(spans: &[InlineSpan]) -> Vec<Vec<InlineSpan>> {
    let mut lines = Vec::new();
    let mut cur = Vec::new();
    for s in spans {
        if matches!(s, InlineSpan::LineBreak) {
            lines.push(std::mem::take(&mut cur));
        } else {
            cur.push(s.clone());
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

struct DocRenderCtx<'a> {
    project_dir: &'a Path,
    doc_style: &'a DocStyle,
    existing_images: &'a HashSet<String>,
    highlighted_heading: Option<&'a str>,
    search: &'a mut SearchHighlightState,
    next_heading_id: &'a mut usize,
}

#[inline(never)]
fn render_doc_block(
    ctx: &mut DocRenderCtx<'_>,
    block: &DocBlock,
    scale: f32,
    force_italic: bool,
    centered: bool,
    depth: usize,
) -> AnyElement {
    if depth > 32 {
        return div().into_any_element();
    }
    let body_fs = (ctx.doc_style.base_font_size * 0.92 * scale).clamp(6.8, 20.0);
    let body_color = color(0x1b1c1e);

    match block {
        DocBlock::TitleBlock {
            title,
            author,
            date,
        } => render_block_title(ctx, title, author.as_deref(), date.as_deref(), scale),
        DocBlock::Centered(inner) => {
            render_block_centered(ctx, inner, scale, force_italic, depth)
        }
        DocBlock::Abstract(inner) => render_block_abstract(ctx, inner, scale, body_fs, depth),
        DocBlock::Heading {
            title,
            spans,
            number,
            level,
            ..
        } => render_block_heading(ctx, title, spans, number.as_deref(), *level, scale, body_fs),
        DocBlock::Paragraph(spans) => {
            render_block_paragraph(ctx, spans, scale, body_fs, body_color, force_italic, centered)
        }
        DocBlock::SplitRow { left, right } => div()
            .w_full()
            .flex()
            .flex_row()
            .items_baseline()
            .justify_between()
            .gap(px(8.0 * scale))
            .child(render_block_paragraph(
                ctx,
                left,
                scale,
                body_fs,
                body_color,
                force_italic,
                false,
            ))
            .child(div().flex_shrink_0().child(render_block_paragraph(
                ctx,
                right,
                scale,
                body_fs,
                body_color,
                force_italic,
                false,
            )))
            .into_any_element(),
        DocBlock::DisplayMath { lines, number } => {
            render_block_display_math(ctx, lines, *number, scale, body_fs)
        }
        DocBlock::List {
            bullet,
            compact,
            indent_pt,
            items,
            ..
        } => render_block_list(
            ctx,
            bullet,
            *compact,
            *indent_pt,
            items,
            scale,
            body_fs,
            body_color,
            force_italic,
            depth,
        ),
        DocBlock::Quote(inner) => render_block_quote(ctx, inner, scale, depth),
        DocBlock::Verbatim(raw) => render_block_verbatim(ctx, raw, scale, body_fs),
        DocBlock::Theorem {
            kind,
            number,
            title,
            italic_body,
            qed,
            blocks,
        } => render_block_theorem(
            ctx,
            kind,
            *number,
            title.as_deref(),
            *italic_body,
            *qed,
            blocks,
            scale,
            body_fs,
            depth,
        ),
        DocBlock::Table {
            rows,
            col_alignments,
            has_vertical_borders,
            spread_fill,
        } => render_block_table(
            ctx,
            rows,
            col_alignments,
            *has_vertical_borders,
            *spread_fill,
            scale,
            body_fs,
        ),
        DocBlock::Caption { label, spans } => {
            render_block_caption(ctx, label, spans, scale, body_fs)
        }
        DocBlock::Rule => div()
            .w_full()
            .h(px(1.0))
            .my(px(4.0 * scale))
            .bg(color(N300))
            .into_any_element(),
        DocBlock::VSpace(pt) => div()
            .w_full()
            .h(px((*pt * 0.7 * scale).clamp(1.0, 24.0)))
            .into_any_element(),
        DocBlock::PageBreak => div().w_full().h(px(0.0)).into_any_element(),
        DocBlock::MultiCols { cols, blocks } => {
            render_block_multicols(ctx, *cols, blocks, scale, force_italic, depth)
        }
        DocBlock::MinipageRow(cols) => {
            render_block_minipage_row(ctx, cols, scale, force_italic, depth)
        }
        DocBlock::Image { path } => {
            render_block_image(ctx.project_dir, ctx.existing_images, path, scale, body_fs)
        }
        DocBlock::TikzCd { rows, arrows, .. } => {
            render_tikzcd_preview(rows, arrows, scale).into_any_element()
        }
        DocBlock::Diagram {
            kind,
            title,
            labels,
        } => div()
            .w_full()
            .my(px(4.0 * scale))
            .px(px(12.0 * scale))
            .py(px(9.0 * scale))
            .rounded(px(4.0 * scale))
            .bg(color(0xf6f7f9))
            .border_1()
            .border_color(color(0xd0d5dd))
            .flex()
            .flex_col()
            .gap(px(3.0 * scale))
            .child(
                div()
                    .text_size(px((7.2 * scale).clamp(5.8, 12.0)))
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(0x475467))
                    .child(kind.to_uppercase()),
            )
            .when_some(title.clone(), |d, t| {
                d.child(
                    div()
                        .text_size(px((8.8 * scale).clamp(6.8, 15.0)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(N950))
                        .child(t),
                )
            })
            .children(labels.iter().map(|lbl| {
                div()
                    .font_family(FONT_MONO)
                    .text_size(px((7.6 * scale).clamp(6.0, 13.0)))
                    .text_color(color(N600))
                    .child(lbl.clone())
            }))
            .into_any_element(),
    }
}

#[inline(never)]
fn render_block_title(
    ctx: &mut DocRenderCtx<'_>,
    title: &[InlineSpan],
    author: Option<&[InlineSpan]>,
    date: Option<&[InlineSpan]>,
    scale: f32,
) -> AnyElement {
    let title_fs = (15.5 * scale).clamp(11.0, 32.0);
    let sub_fs = (10.0 * scale).clamp(7.5, 20.0);
    let hidelinks = ctx.doc_style.hidelinks;
    let title_st = render_styled_spans(title, color(N950), false, hidelinks, ctx.search);
    let author_st = author.map(|a| render_styled_spans(a, color(0x2d2f33), false, hidelinks, ctx.search));
    let date_st = date.map(|dt| render_styled_spans(dt, color(N600), false, hidelinks, ctx.search));

    div()
        .w_full()
        .min_w_0()
        .py(px(6.0 * scale))
        .mb(px(4.0 * scale))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0 * scale))
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_center()
                .font(font(FONT_SERIF))
                .text_size(px(title_fs))
                .font_weight(FontWeight::BOLD)
                .text_color(color(N950))
                .child(title_st),
        )
        .when_some(author_st, |d, st| {
            d.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_center()
                    .font(font(FONT_SERIF))
                    .text_size(px(sub_fs))
                    .text_color(color(0x2d2f33))
                    .child(st),
            )
        })
        .when_some(date_st, |d, st| {
            d.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_center()
                    .font(font(FONT_SERIF))
                    .text_size(px(sub_fs * 0.92))
                    .text_color(color(N600))
                    .child(st),
            )
        })
        .into_any_element()
}

#[inline(never)]
fn render_block_centered(
    ctx: &mut DocRenderCtx<'_>,
    inner: &[DocBlock],
    scale: f32,
    force_italic: bool,
    depth: usize,
) -> AnyElement {
    let mut children = Vec::with_capacity(inner.len());
    for b in inner {
        children.push(render_doc_block(ctx, b, scale, force_italic, true, depth + 1));
    }
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(3.0 * scale))
        .children(children)
        .into_any_element()
}

#[inline(never)]
fn render_block_abstract(
    ctx: &mut DocRenderCtx<'_>,
    inner: &[DocBlock],
    scale: f32,
    body_fs: f32,
    depth: usize,
) -> AnyElement {
    let mut children = Vec::with_capacity(inner.len());
    for b in inner {
        children.push(render_doc_block(
            ctx,
            b,
            scale * 0.95,
            false,
            false,
            depth + 1,
        ));
    }
    div()
        .w_full()
        .min_w_0()
        .px(px(18.0 * scale))
        .py(px(6.0 * scale))
        .flex()
        .flex_col()
        .gap(px(5.0 * scale))
        .child(
            div()
                .w_full()
                .text_center()
                .font(font(FONT_SERIF))
                .text_size(px(body_fs * 0.98))
                .font_weight(FontWeight::BOLD)
                .text_color(color(N950))
                .child("Abstract"),
        )
        .children(children)
        .into_any_element()
}

#[inline(never)]
fn render_block_heading(
    ctx: &mut DocRenderCtx<'_>,
    title: &str,
    spans: &[InlineSpan],
    number: Option<&str>,
    level: u8,
    scale: f32,
    body_fs: f32,
) -> AnyElement {
    let fs = match level {
        0 => (body_fs * 1.55).clamp(11.0, 30.0),
        1 => (body_fs * 1.25).clamp(9.5, 24.0),
        2 => (body_fs * 1.12).clamp(8.5, 22.0),
        _ => (body_fs * 1.02).clamp(8.0, 20.0),
    };
    let is_highlighted = ctx
        .highlighted_heading
        .map(|h| h.trim_start_matches('*').eq_ignore_ascii_case(title.trim()))
        .unwrap_or(false);

    let mut display_spans = Vec::new();
    if let Some(num) = number {
        display_spans.push(InlineSpan::Text(format!("{num}  ")));
    }
    display_spans.extend(spans.iter().cloned());

    let has_rule = ctx.doc_style.section_has_rule && level == 1;
    let heading_id = *ctx.next_heading_id;
    *ctx.next_heading_id += 1;
    let heading_st = render_styled_spans(
        &display_spans,
        color(N950),
        false,
        ctx.doc_style.hidelinks,
        ctx.search,
    );

    div()
        .id(ElementId::Name(format!("doc-h-{heading_id}").into()))
        .w_full()
        .min_w_0()
        .mt(px(4.0 * scale))
        .px(if is_highlighted { px(4.0) } else { px(0.0) })
        .rounded(px(4.0))
        .when(is_highlighted, |d| d.bg(color(0xfff4cc)))
        .flex()
        .flex_col()
        .gap(px(2.0 * scale))
        .child(
            div()
                .w_full()
                .min_w_0()
                .font(font(FONT_SERIF))
                .text_size(px(fs))
                .font_weight(FontWeight::BOLD)
                .text_color(color(N950))
                .child(heading_st),
        )
        .when(has_rule, |d| d.child(div().w_full().h(px(1.0)).bg(color(N950))))
        .into_any_element()
}

#[inline(never)]
fn render_block_paragraph(
    ctx: &mut DocRenderCtx<'_>,
    spans: &[InlineSpan],
    scale: f32,
    body_fs: f32,
    body_color: Hsla,
    force_italic: bool,
    centered: bool,
) -> AnyElement {
    let has_mixed_sizes = spans
        .iter()
        .any(|s| (span_size_scale(s) - 1.0).abs() > 0.01);
    let hidelinks = ctx.doc_style.hidelinks;

    if has_mixed_sizes || centered {
        let lines = split_spans_by_line(spans);
        let mut line_els = Vec::with_capacity(lines.len());
        for line_spans in lines {
            let line_scale = line_spans
                .iter()
                .map(span_size_scale)
                .fold(1.0f32, |acc, s| {
                    if (s - 1.0).abs() > 0.01 { s.max(acc) } else { acc }
                });
            let all_smaller =
                !line_spans.is_empty() && line_spans.iter().all(|s| span_size_scale(s) < 1.0);
            let effective_scale = if all_smaller {
                line_spans
                    .iter()
                    .map(span_size_scale)
                    .fold(0.0f32, f32::max)
            } else {
                line_scale
            };
            let fs = (body_fs * effective_scale).clamp(6.2, 34.0);
            let st = render_styled_spans(&line_spans, body_color, force_italic, hidelinks, ctx.search);
            line_els.push(
                div()
                    .w_full()
                    .min_w_0()
                    .when(centered, |d| d.text_center())
                    .font(font(FONT_SERIF))
                    .text_size(px(fs))
                    .line_height(px(fs * 1.32))
                    .text_color(body_color)
                    .child(st),
            );
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.0 * scale))
            .children(line_els)
            .into_any_element()
    } else {
        let st = render_styled_spans(spans, body_color, force_italic, hidelinks, ctx.search);
        div()
            .w_full()
            .min_w_0()
            .font(font(FONT_SERIF))
            .text_size(px(body_fs))
            .line_height(px(body_fs * 1.38))
            .text_color(body_color)
            .child(st)
            .into_any_element()
    }
}

#[inline(never)]
fn render_block_display_math(
    ctx: &mut DocRenderCtx<'_>,
    lines: &[String],
    number: Option<usize>,
    scale: f32,
    body_fs: f32,
) -> AnyElement {
    let math_fs = body_fs * 1.05;
    let mut line_els = Vec::with_capacity(lines.len());
    for line in lines {
        let st = render_plain_with_search(line, ctx.search);
        line_els.push(
            div()
                .max_w_full()
                .min_w_0()
                .font(font(FONT_SERIF))
                .text_size(px(math_fs))
                .text_color(color(N950))
                .child(st),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .py(px(4.0 * scale))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0 * scale))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.0 * scale))
                .children(line_els),
        )
        .when_some(number, |d, num| {
            d.child(
                div()
                    .flex_shrink_0()
                    .font(font(FONT_SERIF))
                    .text_size(px(body_fs * 0.95))
                    .text_color(color(N600))
                    .child(format!("({num})")),
            )
        })
        .into_any_element()
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_block_list(
    ctx: &mut DocRenderCtx<'_>,
    bullet: &ListBullet,
    compact: bool,
    indent_pt: f32,
    items: &[ListItem],
    scale: f32,
    body_fs: f32,
    body_color: Hsla,
    force_italic: bool,
    depth: usize,
) -> AnyElement {
    let pad_left = (indent_pt * 0.7 * scale).clamp(0.0, 28.0);
    let item_gap = if compact { 1.5 * scale } else { 3.5 * scale };
    let hidelinks = ctx.doc_style.hidelinks;

    let mut item_els = Vec::with_capacity(items.len());
    for (item_idx, item) in items.iter().enumerate() {
        let marker_el = if let Some(lbl) = &item.label {
            let lbl_st = render_styled_spans(lbl, body_color, false, hidelinks, ctx.search);
            Some(
                div()
                    .flex_shrink_0()
                    .font(font(FONT_SERIF))
                    .text_size(px(body_fs))
                    .font_weight(FontWeight::BOLD)
                    .text_color(body_color)
                    .child(lbl_st),
            )
        } else {
            match bullet {
                ListBullet::None => None,
                ListBullet::Bullet => Some(
                    div()
                        .flex_shrink_0()
                        .min_w(px(10.0 * scale))
                        .font(font(FONT_SERIF))
                        .text_size(px(body_fs))
                        .text_color(body_color)
                        .child("•"),
                ),
                ListBullet::Dash => Some(
                    div()
                        .flex_shrink_0()
                        .min_w(px(10.0 * scale))
                        .font(font(FONT_SERIF))
                        .text_size(px(body_fs))
                        .text_color(body_color)
                        .child("–"),
                ),
                ListBullet::Asterisk => Some(
                    div()
                        .flex_shrink_0()
                        .min_w(px(10.0 * scale))
                        .font(font(FONT_SERIF))
                        .text_size(px(body_fs))
                        .text_color(body_color)
                        .child("*"),
                ),
                ListBullet::Numbered => Some(
                    div()
                        .flex_shrink_0()
                        .min_w(px(14.0 * scale))
                        .font(font(FONT_SERIF))
                        .text_size(px(body_fs))
                        .text_color(body_color)
                        .child(format!("{}.", item_idx + 1)),
                ),
                ListBullet::Custom(s) => Some(
                    div()
                        .flex_shrink_0()
                        .font(font(FONT_SERIF))
                        .text_size(px(body_fs))
                        .text_color(body_color)
                        .child(s.clone()),
                ),
            }
        };

        let mut item_blocks = Vec::with_capacity(item.blocks.len());
        for b in &item.blocks {
            item_blocks.push(render_doc_block(
                ctx,
                b,
                scale,
                force_italic,
                false,
                depth + 1,
            ));
        }

        item_els.push(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .items_start()
                .when(marker_el.is_some(), |d| d.gap(px(5.0 * scale)))
                .when_some(marker_el, |d, m| d.child(m))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(if compact { 1.5 * scale } else { 3.0 * scale }))
                        .children(item_blocks),
                ),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .pl(px(pad_left))
        .flex()
        .flex_col()
        .gap(px(item_gap))
        .children(item_els)
        .into_any_element()
}

#[inline(never)]
fn render_block_quote(
    ctx: &mut DocRenderCtx<'_>,
    inner: &[DocBlock],
    scale: f32,
    depth: usize,
) -> AnyElement {
    let mut children = Vec::with_capacity(inner.len());
    for b in inner {
        children.push(render_doc_block(ctx, b, scale, true, false, depth + 1));
    }
    div()
        .w_full()
        .min_w_0()
        .pl(px(12.0 * scale))
        .pr(px(8.0 * scale))
        .py(px(3.0 * scale))
        .border_l_2()
        .border_color(color(N300))
        .flex()
        .flex_col()
        .gap(px(4.0 * scale))
        .children(children)
        .into_any_element()
}

#[inline(never)]
fn render_block_verbatim(
    ctx: &mut DocRenderCtx<'_>,
    raw: &str,
    scale: f32,
    body_fs: f32,
) -> AnyElement {
    let mono_fs = (body_fs * 0.88).clamp(6.5, 16.0);
    let st = render_plain_with_search(raw, ctx.search);
    div()
        .w_full()
        .min_w_0()
        .p(px(8.0 * scale))
        .rounded(px(4.0))
        .bg(color(0xf4f4f5))
        .border_1()
        .border_color(color(0xe4e4e7))
        .overflow_hidden()
        .font(font(FONT_MONO))
        .text_size(px(mono_fs))
        .line_height(px(body_fs * 1.35))
        .text_color(color(0x18181b))
        .child(st)
        .into_any_element()
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_block_theorem(
    ctx: &mut DocRenderCtx<'_>,
    kind: &str,
    number: Option<usize>,
    title: Option<&str>,
    italic_body: bool,
    qed: bool,
    blocks: &[DocBlock],
    scale: f32,
    body_fs: f32,
    depth: usize,
) -> AnyElement {
    let mut header = kind.to_string();
    if let Some(n) = number {
        header.push_str(&format!(" {n}"));
    }
    if let Some(t) = title
        && !t.is_empty()
    {
        header.push_str(&format!(" ({t})"));
    }
    header.push('.');

    let mut children = Vec::with_capacity(blocks.len());
    for b in blocks {
        children.push(render_doc_block(
            ctx,
            b,
            scale,
            italic_body,
            false,
            depth + 1,
        ));
    }

    div()
        .w_full()
        .min_w_0()
        .my(px(2.0 * scale))
        .pl(px(10.0 * scale))
        .py(px(4.0 * scale))
        .border_l_2()
        .border_color(color(N600))
        .flex()
        .flex_col()
        .gap(px(4.0 * scale))
        .child(
            div()
                .w_full()
                .min_w_0()
                .font(font(FONT_SERIF))
                .text_size(px(body_fs))
                .font_weight(FontWeight::BOLD)
                .text_color(color(N950))
                .child(header),
        )
        .children(children)
        .when(qed, |d| {
            d.child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .font(font(FONT_SERIF))
                    .text_size(px(body_fs))
                    .text_color(color(N950))
                    .child("□"),
            )
        })
        .into_any_element()
}

#[inline(never)]
fn render_block_table(
    ctx: &mut DocRenderCtx<'_>,
    rows: &[TableRow],
    col_alignments: &[ColAlign],
    has_vertical_borders: bool,
    spread_fill: bool,
    scale: f32,
    body_fs: f32,
) -> AnyElement {
    let col_count = rows
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or(1)
        .max(col_alignments.len())
        .max(1);
    let hidelinks = ctx.doc_style.hidelinks;

    if spread_fill && !has_vertical_borders && col_count == 2 {
        let mut row_els = Vec::with_capacity(rows.len());
        for row in rows {
            let left_spans = row.cells.first().cloned().unwrap_or_default();
            let right_spans = row.cells.get(1).cloned().unwrap_or_default();
            let left_scale = left_spans
                .iter()
                .map(span_size_scale)
                .fold(1.0f32, f32::min);
            let right_scale = right_spans
                .iter()
                .map(span_size_scale)
                .fold(1.0f32, f32::min);
            let left_fs = (body_fs * left_scale).clamp(6.2, 20.0);
            let right_fs = (body_fs * right_scale).clamp(6.2, 20.0);
            let left_st =
                render_styled_spans(&left_spans, color(N950), false, hidelinks, ctx.search);
            let right_st =
                render_styled_spans(&right_spans, color(N950), false, hidelinks, ctx.search);

            row_els.push(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .justify_between()
                    .gap(px(8.0 * scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font(font(FONT_SERIF))
                            .text_size(px(left_fs))
                            .text_color(color(N950))
                            .child(left_st),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font(font(FONT_SERIF))
                            .text_size(px(right_fs))
                            .text_color(color(N950))
                            .child(right_st),
                    ),
            );
        }
        return div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.5 * scale))
            .children(row_els)
            .into_any_element();
    }

    let mut row_els = Vec::with_capacity(rows.len());
    for (r_i, row) in rows.iter().enumerate() {
        let mut cell_els = Vec::with_capacity(col_count);
        for c_i in 0..col_count {
            let cell_spans = row.cells.get(c_i).cloned().unwrap_or_default();
            let align = col_alignments
                .get(c_i)
                .copied()
                .unwrap_or(ColAlign::Center);
            let cell_fs = body_fs * 0.9;
            let cell_st =
                render_styled_spans(&cell_spans, color(N950), false, hidelinks, ctx.search);
            cell_els.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(5.0 * scale))
                    .py(px(3.5 * scale))
                    .flex()
                    .items_center()
                    .when(align == ColAlign::Left, |d| d.justify_start())
                    .when(align == ColAlign::Center, |d| d.justify_center())
                    .when(align == ColAlign::Right, |d| d.justify_end())
                    .when(has_vertical_borders && c_i > 0, |d| {
                        d.border_l_1().border_color(color(N950))
                    })
                    .font(font(FONT_SERIF))
                    .text_size(px(cell_fs))
                    .text_color(color(N950))
                    .child(cell_st),
            );
        }
        row_els.push(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .when(row.top_rule || (r_i == 0 && has_vertical_borders), |d| {
                    d.border_t_1().border_color(color(N950))
                })
                .when(row.bottom_rule, |d| {
                    d.border_b_1().border_color(color(N950))
                })
                .children(cell_els),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .py(px(4.0 * scale))
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .min_w_0()
                .when(has_vertical_borders, |d| {
                    d.border_l_1().border_r_1().border_color(color(N950))
                })
                .flex()
                .flex_col()
                .children(row_els),
        )
        .into_any_element()
}

#[inline(never)]
fn render_block_caption(
    ctx: &mut DocRenderCtx<'_>,
    label: &str,
    spans: &[InlineSpan],
    scale: f32,
    body_fs: f32,
) -> AnyElement {
    let mut full = vec![InlineSpan::Bold(format!("{label}: "))];
    full.extend(spans.iter().cloned());
    let cap_fs = body_fs * 0.9;
    let st = render_styled_spans(&full, color(N600), false, ctx.doc_style.hidelinks, ctx.search);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .justify_center()
        .px(px(12.0 * scale))
        .font(font(FONT_SERIF))
        .text_size(px(cap_fs))
        .text_color(color(N600))
        .child(st)
        .into_any_element()
}

#[inline(never)]
fn render_block_multicols(
    ctx: &mut DocRenderCtx<'_>,
    cols: usize,
    blocks: &[DocBlock],
    scale: f32,
    force_italic: bool,
    depth: usize,
) -> AnyElement {
    let col_count = cols.max(1);
    let split = blocks.len().div_ceil(col_count);
    let mut col_els = Vec::with_capacity(col_count);
    let mut offset = 0;
    for _ in 0..col_count {
        let end = (offset + split).min(blocks.len());
        let slice = &blocks[offset..end];
        offset = end;
        let mut children = Vec::with_capacity(slice.len());
        for b in slice {
            children.push(render_doc_block(
                ctx,
                b,
                scale,
                force_italic,
                false,
                depth + 1,
            ));
        }
        col_els.push(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.5 * scale))
                .children(children),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(14.0 * scale))
        .children(col_els)
        .into_any_element()
}

#[inline(never)]
fn render_block_minipage_row(
    ctx: &mut DocRenderCtx<'_>,
    cols: &[Vec<DocBlock>],
    scale: f32,
    force_italic: bool,
    depth: usize,
) -> AnyElement {
    let mut col_els = Vec::with_capacity(cols.len());
    for col_blocks in cols {
        let mut children = Vec::with_capacity(col_blocks.len());
        for b in col_blocks {
            children.push(render_doc_block(
                ctx,
                b,
                scale,
                force_italic,
                false,
                depth + 1,
            ));
        }
        col_els.push(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0 * scale))
                .children(children),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0 * scale))
        .children(col_els)
        .into_any_element()
}

#[inline(never)]
fn render_block_image(
    project_dir: &Path,
    existing_images: &HashSet<String>,
    path: &str,
    scale: f32,
    body_fs: f32,
) -> AnyElement {
    if existing_images.contains(path) {
        let full = project_dir.join(path);
        div()
            .w_full()
            .min_w_0()
            .max_w(px(260.0 * scale))
            .max_h(px(200.0 * scale))
            .flex()
            .justify_center()
            .border_1()
            .border_color(color(N200))
            .overflow_hidden()
            .child(img(full).max_w_full().max_h(px(198.0 * scale)))
            .into_any_element()
    } else {
        div()
            .w_full()
            .min_w_0()
            .px(px(8.0))
            .py(px(6.0))
            .border_1()
            .border_color(color(N300))
            .text_size(px(body_fs * 0.85))
            .text_color(color(N600))
            .child(format!("[Image: {path}]"))
            .into_any_element()
    }
}

fn dir_to_arrow_glyph(dir: &str) -> &'static str {
    match dir.trim() {
        "r" | "rr" => "→",
        "l" | "ll" => "←",
        "d" | "dd" => "↓",
        "u" | "uu" => "↑",
        "dr" | "drr" | "ddr" => "↘",
        "dl" | "dll" | "ddl" => "↙",
        "ur" | "urr" | "uur" => "↗",
        "ul" | "ull" | "uul" => "↖",
        _ => "→",
    }
}

fn render_tikzcd_preview(
    rows: &[Vec<String>],
    arrows: &[(usize, usize, String, String)],
    scale: f32,
) -> Div {
    let fs = (7.8 * scale).clamp(6.0, 15.0);
    if rows.is_empty() {
        return div()
            .w_full()
            .min_w_0()
            .p(px(4.0 * scale))
            .font(font(FONT_SERIF))
            .text_size(px(fs))
            .text_color(color(N600))
            .child("[tikzcd diagram]");
    }

    let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    div()
        .w_full()
        .min_w_0()
        .p(px(4.0 * scale))
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(3.0 * scale))
        .font(font(FONT_SERIF))
        .text_size(px(fs))
        .text_color(color(N950))
        .children(rows.iter().enumerate().map(|(r_i, row)| {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(2.0 * scale))
                .children((0..max_cols).map(|c_i| {
                    let node_txt = row.get(c_i).map(String::as_str).unwrap_or("");
                    let cell_arrows: Vec<String> = arrows
                        .iter()
                        .filter(|(ar, ac, _, _)| *ar == r_i && *ac == c_i)
                        .map(|(_, _, dir, lbl)| {
                            let glyph = dir_to_arrow_glyph(dir);
                            if lbl.is_empty() {
                                glyph.to_string()
                            } else {
                                format!("{glyph}{lbl}")
                            }
                        })
                        .collect();
                    let label = if cell_arrows.is_empty() {
                        node_txt.to_string()
                    } else if node_txt.is_empty() {
                        cell_arrows.join(" ")
                    } else {
                        format!("{node_txt} {}", cell_arrows.join(" "))
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_center()
                        .child(label)
                }))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::latex::parser::parse_document;

    #[test]
    fn paginate_blocks_splits_long_document_into_multiple_pages() {
        let mut tex = String::from("\\documentclass[10pt]{article}\n\\begin{document}\n");
        tex.push_str("\\begin{itemize}\n");
        for i in 0..70 {
            tex.push_str(&format!(
                "\\item Item {i}: This is a sample paragraph inside a list item to test multi-page segmentation cleanly.\n"
            ));
        }
        tex.push_str("\\end{itemize}\n\\end{document}\n");
        let doc = parse_document(&tex);
        let pages = paginate_blocks(&doc.blocks, &doc.style, PageSize::A4, 0);
        assert!(pages.len() >= 2, "expected >= 2 segmented pages, got {}", pages.len());
    }

    #[test]
    fn apply_search_highlights_never_overlaps_with_styled_ranges() {
        let text = "Hello bold world bold!";
        let base = vec![(
            6..16,
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
        )];
        let mut seen = 0;
        let out = apply_search_highlights(text, base, "bold", 0, &mut seen);
        assert_eq!(seen, 2);
        for w in out.windows(2) {
            assert!(w[0].0.end <= w[1].0.start, "ranges overlapped: {:?}", out);
        }
        assert!(out.iter().any(|(r, st)| r == &(6..10) && st.font_weight.is_some() && st.background_color.is_some()));
    }

    #[test]
    fn render_doc_block_caps_deep_nesting() {
        let mut nested = DocBlock::Heading {
            title: "Deep".to_string(),
            spans: vec![InlineSpan::Text("Deep".to_string())],
            number: Some("1".to_string()),
            level: 1,
            line: 1,
        };
        for _ in 0..40 {
            nested = DocBlock::Quote(vec![nested]);
        }
        let style = DocStyle::default();
        let existing_images = HashSet::new();
        let mut search = SearchHighlightState {
            query_lower: String::new(),
            active_idx: 0,
            seen: 0,
        };
        let mut next_heading_id = 0;
        let mut ctx = DocRenderCtx {
            project_dir: Path::new("."),
            doc_style: &style,
            existing_images: &existing_images,
            highlighted_heading: None,
            search: &mut search,
            next_heading_id: &mut next_heading_id,
        };
        let _ = render_doc_block(&mut ctx, &nested, 1.0, false, false, 0);
        // Stopped before reaching the Heading at depth 40 (> 32).
        assert_eq!(next_heading_id, 0);
    }

    #[test]
    fn page_scroll_y_offset_targets_each_page_top() {
        let heights = [700.0f32, 700.0, 500.0];
        assert_eq!(page_scroll_y_offset(&heights, 1, 20.0), 0.0);
        assert_eq!(page_scroll_y_offset(&heights, 2, 20.0), 720.0);
        assert_eq!(page_scroll_y_offset(&heights, 3, 20.0), 1440.0);
        assert_eq!(page_scroll_y_offset(&heights, 10, 20.0), 1440.0);
    }

    #[test]
    fn page_for_scroll_y_tracks_multi_page_offsets() {
        let heights = [700.0f32, 700.0, 500.0];
        assert_eq!(page_for_scroll_y(&heights, 0.0, 20.0), 1);
        assert_eq!(page_for_scroll_y(&heights, 500.0, 20.0), 1);
        assert_eq!(page_for_scroll_y(&heights, 720.0, 20.0), 2);
        assert_eq!(page_for_scroll_y(&heights, 1440.0, 20.0), 3);
    }

    #[test]
    fn preview_content_height_sums_pages_gaps_and_padding() {
        let heights = [700.0f32, 700.0, 500.0];
        // 18 top pad + (700 + 700 + 500) + 2 * 20 gaps + 132 bottom pad = 2090
        assert_eq!(preview_content_height(&heights, 20.0, 132.0), 2090.0);
        assert_eq!(preview_content_height(&[], 20.0, 96.0), 114.0);
    }

    #[test]
    fn zoom_percent_from_slider_x_maps_and_clamps_range() {
        assert_eq!(zoom_percent_from_slider_x(100.0, 100.0, 100.0), 50);
        assert_eq!(zoom_percent_from_slider_x(150.0, 100.0, 100.0), 225);
        assert_eq!(zoom_percent_from_slider_x(200.0, 100.0, 100.0), 400);
        assert_eq!(zoom_percent_from_slider_x(20.0, 100.0, 100.0), 50);
        assert_eq!(zoom_percent_from_slider_x(400.0, 100.0, 100.0), 400);
        assert_eq!(zoom_percent_from_slider_x(50.0, 100.0, 0.0), 100);
    }

    #[test]
    fn visible_page_range_handles_200_page_document() {
        let heights = vec![700.0f32; 200];
        assert_eq!(visible_page_range(&heights, 0.0, 800.0, 20.0), (0, 1));
        let mid_scroll = 100.0 * 720.0;
        let (s, e) = visible_page_range(&heights, mid_scroll, 800.0, 20.0);
        assert!(s <= 100 && e >= 100, "got ({s}, {e})");
        let end_scroll = 199.0 * 720.0;
        let (es, ee) = visible_page_range(&heights, end_scroll, 800.0, 20.0);
        assert_eq!(ee, 199);
        assert!(es >= 198);
    }

    #[test]
    fn pdf_scrollbar_geometry_and_drag_mapping_185_pages() {
        assert_eq!(compute_pdf_scrollbar_geometry(600.0, 620.0, 500.0, 0.0), None);
        assert_eq!(compute_pdf_scrollbar_geometry(600.0, 620.0, 620.5, 0.0), None);

        let track_h = 600.0;
        let vp_h = 616.0;
        let content_h = 185.0 * 740.0;
        let max_scroll = content_h - vp_h;
        let (top0, th) = compute_pdf_scrollbar_geometry(track_h, vp_h, content_h, 0.0).unwrap();
        assert!((top0 - 0.0).abs() < 0.01);
        assert!((th - 32.0).abs() < 0.01);

        let (top_end, _) =
            compute_pdf_scrollbar_geometry(track_h, vp_h, content_h, max_scroll).unwrap();
        assert!((top_end - (track_h - th)).abs() < 0.01);

        let s0 = pdf_scroll_y_for_thumb_drag(0.0, 0.0, track_h, max_scroll, th);
        assert!(s0.abs() < 0.1);

        let usable = track_h - th;
        let smid = pdf_scroll_y_for_thumb_drag(usable * 0.5 + 16.0, 16.0, track_h, max_scroll, th);
        assert!((smid - max_scroll * 0.5).abs() < 10.0);

        let send = pdf_scroll_y_for_thumb_drag(track_h + 40.0, 0.0, track_h, max_scroll, th);
        assert!((send - max_scroll).abs() < 0.1);
    }
}
