use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{App, RenderImage, Window};
use image::{Frame, RgbaImage};
use rayon::prelude::*;

use crate::render::blur::{
    GaussianPyramid, PageBaseBitmap, ProgressiveBlurConfig, build_page_gaussian_pyramid_from_base,
    downsample_page_base_bgra,
};
use crate::latex::compiler::CompileResult;
use crate::latex::parser::{ColAlign, DocBlock, DocStyle, InlineSpan, ListBullet, TableRow};
use crate::models::{PageSize, PreviewLayout};
use crate::ui::theme::{BG_PREVIEW_SURROUND, N50, N200, N300, N600, N950};

pub const RENDER_SUPERSAMPLE: u32 = 2;
/// Number of extra pages kept rendered before the first visible page and after the last visible page.
pub const PAGE_CULL_MARGIN: usize = 2;
#[allow(dead_code)]
pub const PREWARM_ZOOM_PERCENTS: [u32; 4] = [75, 100, 150, 200];
const MAX_CACHED_ZOOM_SNAPSHOTS: usize = 8;

/// Computes the inclusive 0-based page window to keep rendered around `first_visible..=last_visible`,
/// retaining [`PAGE_CULL_MARGIN`] pages before and after.
pub fn compute_cull_window(
    first_visible: usize,
    last_visible: usize,
    total_pages: usize,
) -> std::ops::RangeInclusive<usize> {
    if total_pages == 0 {
        return 0..=0;
    }
    let last_valid = total_pages - 1;
    let first = first_visible.min(last_valid);
    let last = last_visible.max(first).min(last_valid);
    first.saturating_sub(PAGE_CULL_MARGIN)..=(last + PAGE_CULL_MARGIN).min(last_valid)
}

static NEXT_SNAPSHOT_ID: AtomicU64 = AtomicU64::new(1);

/// Quantizes `paper_w` to 16px buckets (`240..=1800`) so resize drags reuse cached snapshots cleanly.
pub fn quantize_paper_width(paper_w: f32) -> u32 {
    let clamped = paper_w.clamp(240.0, 1800.0);
    (((clamped / 16.0).round() as u32) * 16).clamp(240, 1800)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewZoomKey {
    pub compile_revision: u64,
    pub page_size: PageSize,
    pub rotation_deg: i32,
    pub preview_layout: PreviewLayout,
    pub paper_w_bucket: u32,
    pub search_query: String,
    pub search_match_idx: usize,
    pub highlighted_heading: Option<String>,
    pub blur_config_hash: u64,
}

#[derive(Debug, Clone)]
pub struct RenderedTextLine {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[allow(dead_code)]
    pub font_size: f32,
    pub text: String,
    pub char_x: Vec<f32>,      // len == char_count + 1, offsets relative to page left (starting at x)
    pub char_bytes: Vec<usize>, // len == char_count + 1, UTF-8 byte offsets in `text`
}

#[derive(Debug, Clone)]
pub struct ExtractedSelection {
    pub selected_text: String,
    pub context_before: String,
    pub context_after: String,
    pub rects_logical: Vec<[f32; 4]>,
    pub anchor_rect_logical: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct RenderedPageAsset {
    pub content_hash: u64,
    pub search_seen_delta: usize,
    pub logical_w: f32,
    pub logical_h: f32,
    pub sharp_image: Arc<RenderImage>,
    pub base_bitmap: Arc<PageBaseBitmap>,
    pub blur_pyramid: Option<Arc<GaussianPyramid>>,
    pub text_lines: Arc<Vec<RenderedTextLine>>,
}

impl RenderedPageAsset {
    pub fn hit_test_char(&self, logical_x: f32, logical_y: f32) -> Option<(usize, usize)> {
        if self.text_lines.is_empty() {
            return None;
        }
        let mut best_line: Option<(usize, f32, f32)> = None;
        for (idx, line) in self.text_lines.iter().enumerate() {
            if line.char_x.is_empty() {
                continue;
            }
            let dist_y = if logical_y < line.y {
                line.y - logical_y
            } else if logical_y > line.y + line.h {
                logical_y - (line.y + line.h)
            } else {
                0.0
            };
            if dist_y > 24.0 {
                continue;
            }
            let dist_x = if logical_x < line.x {
                line.x - logical_x
            } else if logical_x > line.x + line.w {
                logical_x - (line.x + line.w)
            } else {
                0.0
            };
            let replace = match best_line {
                None => true,
                Some((_, best_dy, best_dx)) => {
                    dist_y + 1.0 < best_dy
                        || ((dist_y - best_dy).abs() <= 1.0 && dist_x < best_dx)
                }
            };
            if replace {
                best_line = Some((idx, dist_y, dist_x));
            }
        }
        let (line_idx, _, _) = best_line?;
        let line = &self.text_lines[line_idx];
        let mut best_c = 0usize;
        let mut best_dist = f32::MAX;
        for (c_idx, &cx) in line.char_x.iter().enumerate() {
            let d = (cx - logical_x).abs();
            if d < best_dist {
                best_dist = d;
                best_c = c_idx;
            }
        }
        Some((line_idx, best_c))
    }

    pub fn word_range_at(&self, line_idx: usize, char_idx: usize) -> Option<(usize, usize)> {
        let line = self.text_lines.get(line_idx)?;
        let n = line.char_bytes.len().saturating_sub(1);
        if n == 0 {
            return None;
        }
        let char_at = |idx: usize| -> char {
            line.text[line.char_bytes[idx]..line.char_bytes[idx + 1]]
                .chars()
                .next()
                .unwrap_or(' ')
        };
        let is_word = |c: char| c.is_alphanumeric() || c == '_';

        let probe = if char_idx < n && is_word(char_at(char_idx)) {
            char_idx
        } else if char_idx > 0 && is_word(char_at(char_idx - 1)) {
            char_idx - 1
        } else if char_idx < n {
            return Some((char_idx, char_idx + 1));
        } else {
            return Some((n - 1, n));
        };

        let mut start = probe;
        while start > 0 && is_word(char_at(start - 1)) {
            start -= 1;
        }
        let mut end = probe + 1;
        while end < n && is_word(char_at(end)) {
            end += 1;
        }
        Some((start, end))
    }

    pub fn extract_selection(
        &self,
        a: (usize, usize),
        b: (usize, usize),
    ) -> Option<ExtractedSelection> {
        if self.text_lines.is_empty() {
            return None;
        }
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        if start == end || start.0 >= self.text_lines.len() {
            return None;
        }
        let end_line = end.0.min(self.text_lines.len() - 1);

        let mut selected_text = String::new();
        let mut rects_logical: Vec<[f32; 4]> = Vec::new();
        for li in start.0..=end_line {
            let line = &self.text_lines[li];
            let n = line.char_bytes.len().saturating_sub(1);
            if n == 0 {
                continue;
            }
            let c0 = if li == start.0 { start.1.min(n) } else { 0 };
            let c1 = if li == end.0 { end.1.min(n) } else { n };
            if c0 >= c1 {
                continue;
            }
            let slice = &line.text[line.char_bytes[c0]..line.char_bytes[c1]];
            if !slice.is_empty() {
                if !selected_text.is_empty()
                    && !selected_text.ends_with(' ')
                    && !slice.starts_with(' ')
                {
                    selected_text.push(' ');
                }
                selected_text.push_str(slice);
            }
            let x0 = line.char_x[c0];
            let x1 = line.char_x[c1];
            rects_logical.push([x0, line.y, (x1 - x0).max(2.0), line.h]);
        }

        if selected_text.trim().is_empty() || rects_logical.is_empty() {
            return None;
        }

        // Gather up to ~48 chars of context before selection start
        let mut before_parts: Vec<&str> = Vec::new();
        let mut before_chars = 0usize;
        let first_line = &self.text_lines[start.0];
        let first_n = first_line.char_bytes.len().saturating_sub(1);
        let first_c0 = start.1.min(first_n);
        if first_c0 > 0 {
            let prefix = &first_line.text[..first_line.char_bytes[first_c0]];
            before_chars += prefix.chars().count();
            before_parts.push(prefix);
        }
        let mut li = start.0;
        while li > 0 && before_chars < 48 {
            li -= 1;
            let prev = &self.text_lines[li].text;
            if !prev.is_empty() {
                before_chars += prev.chars().count() + 1;
                before_parts.push(prev);
            }
        }
        before_parts.reverse();
        let joined_before = before_parts.join(" ");
        let total_b = joined_before.chars().count();
        let context_before: String = if total_b > 48 {
            joined_before.chars().skip(total_b - 48).collect()
        } else {
            joined_before
        };

        // Gather up to ~48 chars of context after selection end
        let mut after_parts: Vec<&str> = Vec::new();
        let mut after_chars = 0usize;
        let last_line = &self.text_lines[end_line];
        let last_n = last_line.char_bytes.len().saturating_sub(1);
        let last_c1 = if end.0 == end_line {
            end.1.min(last_n)
        } else {
            last_n
        };
        if last_c1 < last_n {
            let suffix = &last_line.text[last_line.char_bytes[last_c1]..];
            after_chars += suffix.chars().count();
            after_parts.push(suffix);
        }
        let mut r_li = end_line + 1;
        while r_li < self.text_lines.len() && after_chars < 48 {
            let next = &self.text_lines[r_li].text;
            if !next.is_empty() {
                after_chars += next.chars().count() + 1;
                after_parts.push(next);
            }
            r_li += 1;
        }
        let joined_after = after_parts.join(" ");
        let context_after: String = joined_after.chars().take(48).collect();

        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for &[rx, ry, rw, rh] in &rects_logical {
            min_x = min_x.min(rx);
            min_y = min_y.min(ry);
            max_x = max_x.max(rx + rw);
            max_y = max_y.max(ry + rh);
        }
        let anchor_rect_logical = [min_x, min_y, (max_x - min_x).max(2.0), (max_y - min_y).max(2.0)];

        Some(ExtractedSelection {
            selected_text,
            context_before,
            context_after,
            rects_logical,
            anchor_rect_logical,
        })
    }
}

#[derive(Debug, Clone)]
pub struct RenderedDocumentSnapshot {
    pub id: u64,
    pub key: PreviewZoomKey,
    /// Sparse page assets aligned with `0..total_pages`; pages outside the active cull window are `None`.
    pub pages: Vec<Option<Arc<RenderedPageAsset>>>,
    /// Logical `(width, height)` for every page `0..total_pages` so scroll height and spacers stay exact.
    pub page_sizes: Vec<(f32, f32)>,
}

impl RenderedDocumentSnapshot {
    pub fn page(&self, idx: usize) -> Option<&Arc<RenderedPageAsset>> {
        self.pages.get(idx).and_then(|opt| opt.as_ref())
    }

    pub fn loaded_count(&self) -> usize {
        self.pages.iter().filter(|p| p.is_some()).count()
    }

    pub fn covers_window(&self, window: std::ops::RangeInclusive<usize>) -> bool {
        if self.pages.is_empty() {
            return true;
        }
        let max_idx = self.pages.len() - 1;
        let start = (*window.start()).min(max_idx);
        let end = (*window.end()).min(max_idx);
        if start > end {
            return true;
        }
        (start..=end).all(|i| self.pages[i].is_some())
    }

    #[allow(dead_code)]
    pub fn has_missing_pyramids(&self) -> bool {
        self.pages
            .iter()
            .flatten()
            .any(|p| p.blur_pyramid.is_none())
    }
}

/// Bounded LRU cache of multi-zoom rendered document snapshots + pre-computed blur pyramids.
pub struct PreviewRenderCache {
    entries: Vec<Arc<RenderedDocumentSnapshot>>,
    pending_drop: Vec<Arc<RenderImage>>,
}

impl Default for PreviewRenderCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewRenderCache {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            pending_drop: Vec::new(),
        }
    }

    pub fn get(&self, key: &PreviewZoomKey) -> Option<Arc<RenderedDocumentSnapshot>> {
        self.entries.iter().find(|e| &e.key == key).cloned()
    }

    /// Finds an exact match first, otherwise the closest cached zoom bucket for the same
    /// document layout so zooming/resizing never flashes blank.
    pub fn find_best_for_display(
        &self,
        desired: &PreviewZoomKey,
    ) -> Option<Arc<RenderedDocumentSnapshot>> {
        if let Some(exact) = self.get(desired) {
            return Some(exact);
        }

        // Same compile revision + page geometry + search/highlight, closest paper_w_bucket
        let same_doc = self
            .entries
            .iter()
            .filter(|e| {
                e.key.compile_revision == desired.compile_revision
                    && e.key.page_size == desired.page_size
                    && e.key.rotation_deg == desired.rotation_deg
                    && e.key.preview_layout == desired.preview_layout
                    && e.key.search_query == desired.search_query
                    && e.key.highlighted_heading == desired.highlighted_heading
            })
            .min_by_key(|e| e.key.paper_w_bucket.abs_diff(desired.paper_w_bucket));
        if let Some(found) = same_doc {
            return Some(found.clone());
        }

        // Same layout (possibly slightly older compile_revision during live typing)
        let same_layout = self
            .entries
            .iter()
            .rev()
            .find(|e| {
                e.key.page_size == desired.page_size
                    && e.key.rotation_deg == desired.rotation_deg
                    && e.key.preview_layout == desired.preview_layout
            });
        same_layout
            .cloned()
            .or_else(|| self.entries.last().cloned())
    }

    pub fn insert(&mut self, snapshot: Arc<RenderedDocumentSnapshot>) {
        let rev = snapshot.key.compile_revision;
        let mut removed_snaps = Vec::new();
        let mut i = 0;
        while i < self.entries.len() {
            let stale_rev = rev.saturating_sub(self.entries[i].key.compile_revision) > 1;
            if self.entries[i].key == snapshot.key || stale_rev {
                removed_snaps.push(self.entries.remove(i));
            } else {
                i += 1;
            }
        }
        self.entries.push(snapshot);
        while self.entries.len() > MAX_CACHED_ZOOM_SNAPSHOTS {
            removed_snaps.push(self.entries.remove(0));
        }

        for removed in removed_snaps {
            for p in removed.pages.iter().flatten() {
                let still_used = self.entries.iter().any(|snap| {
                    snap.pages
                        .iter()
                        .flatten()
                        .any(|kept| Arc::ptr_eq(&kept.sharp_image, &p.sharp_image))
                });
                let already_queued = self
                    .pending_drop
                    .iter()
                    .any(|q| Arc::ptr_eq(q, &p.sharp_image));
                if !still_used && !already_queued {
                    self.pending_drop.push(p.sharp_image.clone());
                }
            }
        }
    }

    pub fn drain_dropped_images(&mut self, window: &mut Window, cx: &mut App) {
        for img in self.pending_drop.drain(..) {
            cx.drop_image(img, Some(window));
        }
    }

    pub fn clear(&mut self) {
        for snap in self.entries.drain(..) {
            for p in snap.pages.iter().flatten() {
                let already_queued = self
                    .pending_drop
                    .iter()
                    .any(|q| Arc::ptr_eq(q, &p.sharp_image));
                if !already_queued {
                    self.pending_drop.push(p.sharp_image.clone());
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RasterFontFamily {
    Serif,
    Mono,
    Sans,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
struct StyledSpanRun {
    text: String,
    font_family: RasterFontFamily,
    font_size: f32,
    bold: bool,
    italic: bool,
    rgb: u32,
    bg_rgb: Option<u32>,
    underline: bool,
    strike: bool,
}

#[derive(Debug, Clone)]
enum PageDrawCmd {
    FillRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgb: u32,
    },
    StrokeRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgb: u32,
        thickness: f32,
    },
    HLine {
        x0: f32,
        x1: f32,
        y: f32,
        thickness: f32,
        rgb: u32,
    },
    VLine {
        x: f32,
        y0: f32,
        y1: f32,
        thickness: f32,
        rgb: u32,
    },
    TextLine {
        x: f32,
        y: f32,
        runs: Vec<StyledSpanRun>,
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgba: Arc<RgbaImage>,
    },
}

struct SearchRasterState {
    query_lower: String,
    active_idx: usize,
    seen: usize,
}

struct PageLayoutCtx<'a> {
    project_dir: &'a Path,
    doc_style: &'a DocStyle,
    existing_images: &'a HashSet<String>,
    highlighted_heading: Option<&'a str>,
    search: &'a mut SearchRasterState,
    measurer: &'a mut FontMeasurer,
    image_cache: &'a mut HashMap<String, Arc<RgbaImage>>,
}

fn hash_inline_span(span: &InlineSpan, hasher: &mut impl Hasher) {
    std::mem::discriminant(span).hash(hasher);
    match span {
        InlineSpan::Text(s)
        | InlineSpan::Bold(s)
        | InlineSpan::Italic(s)
        | InlineSpan::BoldItalic(s)
        | InlineSpan::Code(s)
        | InlineSpan::Underline(s)
        | InlineSpan::Strikethrough(s)
        | InlineSpan::SmallCaps(s)
        | InlineSpan::Math(s)
        | InlineSpan::Superscript(s)
        | InlineSpan::Subscript(s) => s.hash(hasher),
        InlineSpan::Run {
            text,
            bold,
            italic,
            small_caps,
            size_scale,
        } => {
            text.hash(hasher);
            bold.hash(hasher);
            italic.hash(hasher);
            small_caps.hash(hasher);
            size_scale.to_bits().hash(hasher);
        }
        InlineSpan::Link {
            label,
            url,
            size_scale,
        } => {
            label.hash(hasher);
            url.hash(hasher);
            size_scale.to_bits().hash(hasher);
        }
        InlineSpan::LatexLogo | InlineSpan::LineBreak => {}
    }
}

fn hash_list_bullet(bullet: &ListBullet, hasher: &mut impl Hasher) {
    std::mem::discriminant(bullet).hash(hasher);
    if let ListBullet::Custom(s) = bullet {
        s.hash(hasher);
    }
}

fn hash_doc_block(
    block: &DocBlock,
    existing_images: &HashSet<String>,
    hasher: &mut impl Hasher,
) {
    std::mem::discriminant(block).hash(hasher);
    match block {
        DocBlock::TitleBlock {
            title,
            author,
            date,
        } => {
            title.len().hash(hasher);
            for s in title {
                hash_inline_span(s, hasher);
            }
            author.is_some().hash(hasher);
            if let Some(a) = author {
                a.len().hash(hasher);
                for s in a {
                    hash_inline_span(s, hasher);
                }
            }
            date.is_some().hash(hasher);
            if let Some(d) = date {
                d.len().hash(hasher);
                for s in d {
                    hash_inline_span(s, hasher);
                }
            }
        }
        DocBlock::Centered(inner) | DocBlock::Abstract(inner) | DocBlock::Quote(inner) => {
            inner.len().hash(hasher);
            for b in inner {
                hash_doc_block(b, existing_images, hasher);
            }
        }
        DocBlock::Heading {
            title,
            spans,
            number,
            level,
            line,
        } => {
            title.hash(hasher);
            spans.len().hash(hasher);
            for s in spans {
                hash_inline_span(s, hasher);
            }
            number.hash(hasher);
            level.hash(hasher);
            line.hash(hasher);
        }
        DocBlock::Paragraph(spans) => {
            spans.len().hash(hasher);
            for s in spans {
                hash_inline_span(s, hasher);
            }
        }
        DocBlock::SplitRow { left, right } => {
            left.len().hash(hasher);
            for s in left {
                hash_inline_span(s, hasher);
            }
            right.len().hash(hasher);
            for s in right {
                hash_inline_span(s, hasher);
            }
        }
        DocBlock::DisplayMath { lines, number } => {
            lines.hash(hasher);
            number.hash(hasher);
        }
        DocBlock::List {
            ordered,
            bullet,
            compact,
            indent_pt,
            items,
        } => {
            ordered.hash(hasher);
            hash_list_bullet(bullet, hasher);
            compact.hash(hasher);
            indent_pt.to_bits().hash(hasher);
            items.len().hash(hasher);
            for item in items {
                item.label.is_some().hash(hasher);
                if let Some(lbl) = &item.label {
                    lbl.len().hash(hasher);
                    for s in lbl {
                        hash_inline_span(s, hasher);
                    }
                }
                item.blocks.len().hash(hasher);
                for b in &item.blocks {
                    hash_doc_block(b, existing_images, hasher);
                }
            }
        }
        DocBlock::Verbatim(raw) => raw.hash(hasher),
        DocBlock::Theorem {
            kind,
            number,
            title,
            italic_body,
            qed,
            blocks,
        } => {
            kind.hash(hasher);
            number.hash(hasher);
            title.hash(hasher);
            italic_body.hash(hasher);
            qed.hash(hasher);
            blocks.len().hash(hasher);
            for b in blocks {
                hash_doc_block(b, existing_images, hasher);
            }
        }
        DocBlock::Table {
            rows,
            col_alignments,
            has_vertical_borders,
            spread_fill,
        } => {
            rows.len().hash(hasher);
            for row in rows {
                row.top_rule.hash(hasher);
                row.bottom_rule.hash(hasher);
                row.cells.len().hash(hasher);
                for cell in &row.cells {
                    cell.len().hash(hasher);
                    for s in cell {
                        hash_inline_span(s, hasher);
                    }
                }
            }
            col_alignments.len().hash(hasher);
            for align in col_alignments {
                std::mem::discriminant(align).hash(hasher);
            }
            has_vertical_borders.hash(hasher);
            spread_fill.hash(hasher);
        }
        DocBlock::Caption { label, spans } => {
            label.hash(hasher);
            spans.len().hash(hasher);
            for s in spans {
                hash_inline_span(s, hasher);
            }
        }
        DocBlock::Rule => {}
        DocBlock::VSpace(pt) => pt.to_bits().hash(hasher),
        DocBlock::PageBreak => {}
        DocBlock::MultiCols { cols, blocks } => {
            cols.hash(hasher);
            blocks.len().hash(hasher);
            for b in blocks {
                hash_doc_block(b, existing_images, hasher);
            }
        }
        DocBlock::MinipageRow(cols) => {
            cols.len().hash(hasher);
            for col in cols {
                col.len().hash(hasher);
                for b in col {
                    hash_doc_block(b, existing_images, hasher);
                }
            }
        }
        DocBlock::Image { path } => {
            path.hash(hasher);
            existing_images.contains(path).hash(hasher);
        }
        DocBlock::TikzCd { rows, arrows, raw } => {
            rows.hash(hasher);
            arrows.hash(hasher);
            raw.hash(hasher);
        }
        DocBlock::Diagram {
            kind,
            title,
            labels,
        } => {
            0xD1A6u16.hash(hasher);
            kind.hash(hasher);
            title.hash(hasher);
            labels.hash(hasher);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_page_content_hash(
    page_blocks: &[DocBlock],
    doc_style: &DocStyle,
    existing_images: &HashSet<String>,
    key: &PreviewZoomKey,
    footer_label: Option<&str>,
    blur_config: &ProgressiveBlurConfig,
    search_query_lower: &str,
    search_seen_before: usize,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    page_blocks.len().hash(&mut hasher);
    for block in page_blocks {
        hash_doc_block(block, existing_images, &mut hasher);
    }
    doc_style.base_font_size.to_bits().hash(&mut hasher);
    doc_style.margin_left.to_bits().hash(&mut hasher);
    doc_style.margin_right.to_bits().hash(&mut hasher);
    doc_style.margin_top.to_bits().hash(&mut hasher);
    doc_style.margin_bottom.to_bits().hash(&mut hasher);
    doc_style.section_has_rule.hash(&mut hasher);
    doc_style.section_unnumbered.hash(&mut hasher);
    doc_style.hidelinks.hash(&mut hasher);
    doc_style.colorlinks.hash(&mut hasher);
    doc_style.text_color.hash(&mut hasher);
    doc_style.section_color.hash(&mut hasher);
    doc_style.link_color.hash(&mut hasher);
    doc_style.parskip_pt.map(f32::to_bits).hash(&mut hasher);
    doc_style.section_before_pt.map(f32::to_bits).hash(&mut hasher);
    doc_style.section_after_pt.map(f32::to_bits).hash(&mut hasher);
    doc_style.list_compact.hash(&mut hasher);
    doc_style.list_itemsep_pt.map(f32::to_bits).hash(&mut hasher);
    doc_style.list_left_margin_pt.map(f32::to_bits).hash(&mut hasher);

    std::mem::discriminant(&key.page_size).hash(&mut hasher);
    key.rotation_deg.hash(&mut hasher);
    std::mem::discriminant(&key.preview_layout).hash(&mut hasher);
    key.paper_w_bucket.hash(&mut hasher);
    key.highlighted_heading.hash(&mut hasher);
    blur_config.downsample.hash(&mut hasher);
    footer_label.hash(&mut hasher);
    search_query_lower.hash(&mut hasher);
    if !search_query_lower.is_empty() {
        key.search_match_idx.hash(&mut hasher);
        search_seen_before.hash(&mut hasher);
    }
    hasher.finish()
}

/// Renders all pages of a compiled document at `RENDER_SUPERSAMPLE`x HiDPI and builds each
/// page's progressive Gaussian blur pyramid off-thread.
#[allow(dead_code)]
pub fn render_document_snapshot(
    project_dir: &Path,
    compile: &CompileResult,
    pages: &[Vec<DocBlock>],
    key: PreviewZoomKey,
    blur_config: &ProgressiveBlurConfig,
) -> RenderedDocumentSnapshot {
    render_document_snapshot_incremental(project_dir, compile, pages, key, blur_config, None, true)
}

/// Incrementally renders a document snapshot, reusing unchanged pages (`Arc<RenderedPageAsset>`)
/// from `reuse_from` via deterministic per-page content hashing, and optionally skipping eager
/// full-page `GaussianPyramid` construction (`build_pyramids = false`) for instant live updates.
#[allow(dead_code)]
pub fn render_document_snapshot_incremental(
    project_dir: &Path,
    compile: &CompileResult,
    pages: &[Vec<DocBlock>],
    key: PreviewZoomKey,
    blur_config: &ProgressiveBlurConfig,
    reuse_from: Option<&RenderedDocumentSnapshot>,
    build_pyramids: bool,
) -> RenderedDocumentSnapshot {
    render_document_snapshot_windowed(
        project_dir,
        compile,
        pages,
        key,
        blur_config,
        reuse_from,
        build_pyramids,
        None,
    )
}

/// Renders only pages inside `page_window` (or all pages when `None`), storing `None` for culled
/// pages outside the window while preserving exact `(logical_w, logical_h)` in `page_sizes` so
/// scroll height and virtual spacers remain exact even for 200+ page documents.
#[allow(clippy::too_many_arguments)]
pub fn render_document_snapshot_windowed(
    project_dir: &Path,
    compile: &CompileResult,
    pages: &[Vec<DocBlock>],
    key: PreviewZoomKey,
    blur_config: &ProgressiveBlurConfig,
    reuse_from: Option<&RenderedDocumentSnapshot>,
    build_pyramids: bool,
    page_window: Option<std::ops::RangeInclusive<usize>>,
) -> RenderedDocumentSnapshot {
    let (raw_pt_w, raw_pt_h) = key.page_size.dimensions_pt();
    let (pt_w, pt_h) = if key.rotation_deg % 180 == 0 {
        (raw_pt_w, raw_pt_h)
    } else {
        (raw_pt_h, raw_pt_w)
    };
    let base_paper_w = (pt_w * 0.85).clamp(360.0, 820.0);
    let aspect = pt_h / pt_w;
    let canon_w = base_paper_w;
    let canon_min_h = canon_w * aspect;
    let paper_w = (key.paper_w_bucket as f32).max(240.0);
    let zoom_ratio = paper_w / canon_w;

    let doc_style = &compile.doc.style;
    let canon_pad_x = ((doc_style.margin_left / pt_w) * canon_w).clamp(10.0, 72.0);
    let canon_pad_y = ((doc_style.margin_top / pt_h) * canon_min_h.max(200.0)).clamp(10.0, 72.0);

    let total_pages = pages.len().max(1);
    let show_page_footer = key.preview_layout == PreviewLayout::Segmented && total_pages > 1;
    let canon_footer_h = if show_page_footer { 24.0 } else { 0.0 };
    let default_page_size = (paper_w, (canon_min_h + canon_footer_h) * zoom_ratio);

    let mut page_sizes: Vec<(f32, f32)> = vec![default_page_size; pages.len()];
    if let Some(prev) = reuse_from
        && prev.key.page_size == key.page_size
        && prev.key.rotation_deg == key.rotation_deg
        && prev.key.preview_layout == key.preview_layout
        && prev.page_sizes.len() == pages.len()
    {
        for (i, &(pw, ph)) in prev.page_sizes.iter().enumerate() {
            if pw > 1.0 && ph > 1.0 {
                let ratio = paper_w / pw;
                page_sizes[i] = (paper_w, ph * ratio);
            }
        }
    }

    let in_window = |idx: usize| -> bool {
        match &page_window {
            Some(r) => r.contains(&idx),
            None => true,
        }
    };

    let query_lower = key.search_query.trim().to_ascii_lowercase();
    let mut search_state = SearchRasterState {
        query_lower: query_lower.clone(),
        active_idx: key.search_match_idx,
        seen: 0,
    };

    let reuse_map: HashMap<u64, Arc<RenderedPageAsset>> = reuse_from
        .filter(|prev| {
            prev.key.page_size == key.page_size
                && prev.key.rotation_deg == key.rotation_deg
                && prev.key.preview_layout == key.preview_layout
                && prev.key.paper_w_bucket == key.paper_w_bucket
                && prev.key.highlighted_heading == key.highlighted_heading
                && prev.key.blur_config_hash == key.blur_config_hash
        })
        .map(|prev| {
            prev.pages
                .iter()
                .flatten()
                .map(|p| (p.content_hash, p.clone()))
                .collect()
        })
        .unwrap_or_default();

    enum PagePlan {
        Culled,
        Ready(Arc<RenderedPageAsset>),
        NeedsPyramid(Arc<RenderedPageAsset>),
        NeedsRender {
            page_blocks: usize,
            content_hash: u64,
            footer_label: Option<String>,
            search_seen_before: usize,
        },
    }

    let render_single_page = |page_blocks: &[DocBlock],
                              content_hash: u64,
                              footer_label: Option<&str>,
                              search_seen_before: usize,
                              measurer: &mut FontMeasurer,
                              image_cache: &mut HashMap<String, Arc<RgbaImage>>|
     -> Arc<RenderedPageAsset> {
        let mut search_state = SearchRasterState {
            query_lower: query_lower.clone(),
            active_idx: key.search_match_idx,
            seen: search_seen_before,
        };
        let mut cmds: Vec<PageDrawCmd> = Vec::with_capacity(128);
        let canon_content_w = (canon_w - canon_pad_x * 2.0).max(40.0);

        let mut ctx = PageLayoutCtx {
            project_dir,
            doc_style,
            existing_images: &compile.existing_images,
            highlighted_heading: key.highlighted_heading.as_deref(),
            search: &mut search_state,
            measurer,
            image_cache,
        };

        // Lay out strictly at canonical 1.0x scale so line breaks, margins,
        // font proportions, and aspect ratio stay invariant across all zoom levels.
        let layout_scale = 1.0f32;
        let mut cur_y = canon_pad_y;
        let default_block_gap = match doc_style.parskip_pt {
            Some(p) if p <= 0.05 => 1.5 * layout_scale,
            Some(p) => p * layout_scale,
            None => 5.0 * layout_scale,
        };
        let mut prev_was_split = false;
        let mut prev_was_heading = false;
        for (idx, block) in page_blocks.iter().enumerate() {
            if idx > 0 {
                let gap = if prev_was_heading {
                    doc_style
                        .section_after_pt
                        .map(|p| p * layout_scale)
                        .unwrap_or(2.0 * layout_scale)
                } else if prev_was_split && matches!(block, DocBlock::SplitRow { .. }) {
                    0.5 * layout_scale
                } else {
                    default_block_gap
                };
                cur_y += gap;
            }
            cur_y = layout_doc_block(
                &mut ctx,
                block,
                canon_pad_x,
                cur_y,
                canon_content_w,
                layout_scale,
                false,
                false,
                0,
                &mut cmds,
            );
            prev_was_split = matches!(block, DocBlock::SplitRow { .. });
            prev_was_heading = matches!(block, DocBlock::Heading { .. });
        }
        let search_seen_delta = search_state.seen.saturating_sub(search_seen_before);

        let canon_paper_h = (cur_y + canon_pad_y).max(canon_min_h);
        let canon_footer_h = if show_page_footer { 24.0 } else { 0.0 };
        let canon_logical_h = canon_paper_h + canon_footer_h;
        let logical_h = canon_logical_h * zoom_ratio;

        let supersample = RENDER_SUPERSAMPLE as f32;
        let sharp_w = (paper_w * supersample).round().max(2.0) as usize;
        let sharp_h = (logical_h * supersample).round().max(2.0) as usize;
        let (sharp_bgra, painted_text_lines) = paint_page_bgra(
            sharp_w,
            sharp_h,
            canon_w,
            canon_paper_h,
            footer_label,
            &cmds,
            zoom_ratio,
            supersample,
        );
        let text_lines = Arc::new(
            painted_text_lines
                .unwrap_or_else(|| build_rendered_text_lines(&cmds, measurer, zoom_ratio)),
        );

        let base_bitmap = Arc::new(downsample_page_base_bgra(
            &sharp_bgra,
            sharp_w,
            sharp_h,
            RENDER_SUPERSAMPLE,
            blur_config.downsample,
            BG_PREVIEW_SURROUND,
        ));
        let blur_pyramid = if build_pyramids {
            Some(Arc::new(build_page_gaussian_pyramid_from_base(
                &base_bitmap,
                BG_PREVIEW_SURROUND,
                blur_config,
            )))
        } else {
            None
        };

        let img_buf = RgbaImage::from_raw(sharp_w as u32, sharp_h as u32, sharp_bgra)
            .expect("sharp_bgra size matches sharp_w * sharp_h * 4");
        let sharp_image = Arc::new(RenderImage::new(vec![Frame::new(img_buf)]));

        Arc::new(RenderedPageAsset {
            content_hash,
            search_seen_delta,
            logical_w: paper_w,
            logical_h,
            sharp_image,
            base_bitmap,
            blur_pyramid,
            text_lines,
        })
    };

    let rendered_pages: Vec<Option<Arc<RenderedPageAsset>>> = if query_lower.is_empty() {
        let mut plans = Vec::with_capacity(pages.len());
        for (p_idx, page_blocks) in pages.iter().enumerate() {
            if !in_window(p_idx) {
                plans.push(PagePlan::Culled);
                continue;
            }
            let page_num = p_idx + 1;
            let footer_label = if show_page_footer {
                Some(format!("Page {page_num} of {total_pages}"))
            } else {
                None
            };
            let content_hash = compute_page_content_hash(
                page_blocks,
                doc_style,
                &compile.existing_images,
                &key,
                footer_label.as_deref(),
                blur_config,
                &query_lower,
                0,
            );
            if let Some(existing) = reuse_map.get(&content_hash) {
                if !build_pyramids || existing.blur_pyramid.is_some() {
                    plans.push(PagePlan::Ready(existing.clone()));
                } else {
                    plans.push(PagePlan::NeedsPyramid(existing.clone()));
                }
            } else {
                plans.push(PagePlan::NeedsRender {
                    page_blocks: p_idx,
                    content_hash,
                    footer_label,
                    search_seen_before: 0,
                });
            }
        }

        let dirty_count = plans
            .iter()
            .filter(|p| !matches!(p, PagePlan::Ready(_) | PagePlan::Culled))
            .count();
        if dirty_count >= 2 {
            plans
                .into_par_iter()
                .map(|plan| match plan {
                    PagePlan::Culled => None,
                    PagePlan::Ready(existing) => Some(existing),
                    PagePlan::NeedsPyramid(existing) => {
                        let pyr = Arc::new(build_page_gaussian_pyramid_from_base(
                            &existing.base_bitmap,
                            BG_PREVIEW_SURROUND,
                            blur_config,
                        ));
                        Some(Arc::new(RenderedPageAsset {
                            content_hash: existing.content_hash,
                            search_seen_delta: existing.search_seen_delta,
                            logical_w: existing.logical_w,
                            logical_h: existing.logical_h,
                            sharp_image: existing.sharp_image.clone(),
                            base_bitmap: existing.base_bitmap.clone(),
                            blur_pyramid: Some(pyr),
                            text_lines: existing.text_lines.clone(),
                        }))
                    }
                    PagePlan::NeedsRender {
                        page_blocks,
                        content_hash,
                        footer_label,
                        search_seen_before,
                    } => {
                        let mut local_measurer = FontMeasurer::new();
                        let mut local_image_cache = HashMap::new();
                        Some(render_single_page(
                            &pages[page_blocks],
                            content_hash,
                            footer_label.as_deref(),
                            search_seen_before,
                            &mut local_measurer,
                            &mut local_image_cache,
                        ))
                    }
                })
                .collect()
        } else {
            let mut measurer: Option<FontMeasurer> = None;
            let mut image_cache: HashMap<String, Arc<RgbaImage>> = HashMap::new();
            plans
                .into_iter()
                .map(|plan| match plan {
                    PagePlan::Culled => None,
                    PagePlan::Ready(existing) => Some(existing),
                    PagePlan::NeedsPyramid(existing) => {
                        let pyr = Arc::new(build_page_gaussian_pyramid_from_base(
                            &existing.base_bitmap,
                            BG_PREVIEW_SURROUND,
                            blur_config,
                        ));
                        Some(Arc::new(RenderedPageAsset {
                            content_hash: existing.content_hash,
                            search_seen_delta: existing.search_seen_delta,
                            logical_w: existing.logical_w,
                            logical_h: existing.logical_h,
                            sharp_image: existing.sharp_image.clone(),
                            base_bitmap: existing.base_bitmap.clone(),
                            blur_pyramid: Some(pyr),
                            text_lines: existing.text_lines.clone(),
                        }))
                    }
                    PagePlan::NeedsRender {
                        page_blocks,
                        content_hash,
                        footer_label,
                        search_seen_before,
                    } => {
                        let fm = measurer.get_or_insert_with(FontMeasurer::new);
                        Some(render_single_page(
                            &pages[page_blocks],
                            content_hash,
                            footer_label.as_deref(),
                            search_seen_before,
                            fm,
                            &mut image_cache,
                        ))
                    }
                })
                .collect()
        }
    } else {
        let mut measurer: Option<FontMeasurer> = None;
        let mut image_cache: HashMap<String, Arc<RgbaImage>> = HashMap::new();
        let mut out = Vec::with_capacity(pages.len());
        for (p_idx, page_blocks) in pages.iter().enumerate() {
            if !in_window(p_idx) {
                search_state.seen += crate::components::pdf_preview::count_pdf_search_matches_in_blocks(
                    page_blocks,
                    &query_lower,
                );
                out.push(None);
                continue;
            }
            let page_num = p_idx + 1;
            let footer_label = if show_page_footer {
                Some(format!("Page {page_num} of {total_pages}"))
            } else {
                None
            };

            let search_seen_before = search_state.seen;
            let content_hash = compute_page_content_hash(
                page_blocks,
                doc_style,
                &compile.existing_images,
                &key,
                footer_label.as_deref(),
                blur_config,
                &query_lower,
                search_seen_before,
            );

            if let Some(existing) = reuse_map.get(&content_hash) {
                search_state.seen += existing.search_seen_delta;
                if !build_pyramids || existing.blur_pyramid.is_some() {
                    out.push(Some(existing.clone()));
                } else {
                    let pyr = Arc::new(build_page_gaussian_pyramid_from_base(
                        &existing.base_bitmap,
                        BG_PREVIEW_SURROUND,
                        blur_config,
                    ));
                    out.push(Some(Arc::new(RenderedPageAsset {
                        content_hash: existing.content_hash,
                        search_seen_delta: existing.search_seen_delta,
                        logical_w: existing.logical_w,
                        logical_h: existing.logical_h,
                        sharp_image: existing.sharp_image.clone(),
                        base_bitmap: existing.base_bitmap.clone(),
                        blur_pyramid: Some(pyr),
                        text_lines: existing.text_lines.clone(),
                    })));
                }
                continue;
            }

            let fm = measurer.get_or_insert_with(FontMeasurer::new);
            let page = render_single_page(
                page_blocks,
                content_hash,
                footer_label.as_deref(),
                search_seen_before,
                fm,
                &mut image_cache,
            );
            search_state.seen += page.search_seen_delta;
            out.push(Some(page));
        }
        out
    };

    for (i, page_opt) in rendered_pages.iter().enumerate() {
        if let Some(p) = page_opt {
            page_sizes[i] = (p.logical_w, p.logical_h);
        }
    }

    RenderedDocumentSnapshot {
        id: NEXT_SNAPSHOT_ID.fetch_add(1, Ordering::Relaxed),
        key,
        pages: rendered_pages,
        page_sizes,
    }
}

/// Builds full-page `GaussianPyramid`s for any loaded pages in `snapshot` that currently have
/// `blur_pyramid == None`, preserving every existing `sharp_image` `Arc` without GPU re-upload.
#[allow(dead_code)]
pub fn upgrade_snapshot_pyramids(
    snapshot: &RenderedDocumentSnapshot,
    blur_config: &ProgressiveBlurConfig,
) -> RenderedDocumentSnapshot {
    let pages = snapshot
        .pages
        .par_iter()
        .map(|page_opt| {
            let page = page_opt.as_ref()?;
            if page.blur_pyramid.is_some() {
                Some(page.clone())
            } else {
                let pyr = Arc::new(build_page_gaussian_pyramid_from_base(
                    &page.base_bitmap,
                    BG_PREVIEW_SURROUND,
                    blur_config,
                ));
                Some(Arc::new(RenderedPageAsset {
                    content_hash: page.content_hash,
                    search_seen_delta: page.search_seen_delta,
                    logical_w: page.logical_w,
                    logical_h: page.logical_h,
                    sharp_image: page.sharp_image.clone(),
                    base_bitmap: page.base_bitmap.clone(),
                    blur_pyramid: Some(pyr),
                    text_lines: page.text_lines.clone(),
                }))
            }
        })
        .collect();

    RenderedDocumentSnapshot {
        id: NEXT_SNAPSHOT_ID.fetch_add(1, Ordering::Relaxed),
        key: snapshot.key.clone(),
        pages,
        page_sizes: snapshot.page_sizes.clone(),
    }
}

fn span_size_scale(span: &InlineSpan) -> f32 {
    match span {
        InlineSpan::Run { size_scale, .. } | InlineSpan::Link { size_scale, .. } => *size_scale,
        InlineSpan::Superscript(_) | InlineSpan::Subscript(_) => 0.78,
        _ => 1.0,
    }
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

#[allow(clippy::too_many_arguments)]
fn spans_to_runs(
    spans: &[InlineSpan],
    font_family: RasterFontFamily,
    font_size: f32,
    base_rgb: u32,
    force_bold: bool,
    force_italic: bool,
    hidelinks: bool,
    search: &mut SearchRasterState,
) -> Vec<StyledSpanRun> {
    spans_to_runs_styled(
        spans,
        font_family,
        font_size,
        base_rgb,
        force_bold,
        force_italic,
        if hidelinks { base_rgb } else { 0x1d4ed8 },
        !hidelinks,
        search,
    )
}

#[allow(clippy::too_many_arguments)]
fn spans_to_runs_styled(
    spans: &[InlineSpan],
    font_family: RasterFontFamily,
    font_size: f32,
    base_rgb: u32,
    force_bold: bool,
    force_italic: bool,
    link_rgb: u32,
    underline_links: bool,
    search: &mut SearchRasterState,
) -> Vec<StyledSpanRun> {
    let mut raw_runs: Vec<StyledSpanRun> = Vec::with_capacity(spans.len());
    for span in spans {
        match span {
            InlineSpan::Text(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family,
                font_size,
                bold: force_bold,
                italic: force_italic,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::Bold(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family,
                font_size,
                bold: true,
                italic: force_italic,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::Italic(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family,
                font_size,
                bold: force_bold,
                italic: true,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::BoldItalic(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family,
                font_size,
                bold: true,
                italic: true,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::Run {
                text,
                bold,
                italic,
                small_caps,
                size_scale,
            } => {
                let txt = if *small_caps {
                    text.to_uppercase()
                } else {
                    text.clone()
                };
                raw_runs.push(StyledSpanRun {
                    text: txt,
                    font_family,
                    font_size: (font_size * size_scale).clamp(6.0, 72.0),
                    bold: *bold || force_bold,
                    italic: *italic || force_italic,
                    rgb: base_rgb,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                });
            }
            InlineSpan::Code(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family: RasterFontFamily::Mono,
                font_size: (font_size * 0.92).clamp(6.0, 20.0),
                bold: force_bold,
                italic: false,
                rgb: 0x1e293b,
                bg_rgb: Some(0xedeef2),
                underline: false,
                strike: false,
            }),
            InlineSpan::Underline(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family,
                font_size,
                bold: force_bold,
                italic: force_italic,
                rgb: base_rgb,
                bg_rgb: None,
                underline: true,
                strike: false,
            }),
            InlineSpan::Strikethrough(t) => raw_runs.push(StyledSpanRun {
                text: t.clone(),
                font_family,
                font_size,
                bold: force_bold,
                italic: force_italic,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: true,
            }),
            InlineSpan::SmallCaps(t) => raw_runs.push(StyledSpanRun {
                text: t.to_uppercase(),
                font_family,
                font_size: (font_size * 0.92).clamp(6.0, 30.0),
                bold: force_bold,
                italic: force_italic,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::Link {
                label, size_scale, ..
            } => raw_runs.push(StyledSpanRun {
                text: label.clone(),
                font_family,
                font_size: (font_size * size_scale).clamp(6.0, 72.0),
                bold: force_bold,
                italic: force_italic,
                rgb: link_rgb,
                bg_rgb: None,
                underline: underline_links,
                strike: false,
            }),
            InlineSpan::Math(m) => raw_runs.push(StyledSpanRun {
                text: m.clone(),
                font_family,
                font_size,
                bold: force_bold,
                italic: true,
                rgb: N950,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::Superscript(t) | InlineSpan::Subscript(t) => {
                raw_runs.push(StyledSpanRun {
                    text: t.clone(),
                    font_family,
                    font_size: (font_size * 0.78).clamp(5.5, 20.0),
                    bold: force_bold,
                    italic: force_italic,
                    rgb: base_rgb,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                });
            }
            InlineSpan::LatexLogo => raw_runs.push(StyledSpanRun {
                text: "LaTeX".to_string(),
                font_family,
                font_size,
                bold: force_bold,
                italic: force_italic,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
            InlineSpan::LineBreak => raw_runs.push(StyledSpanRun {
                text: "\n".to_string(),
                font_family,
                font_size,
                bold: false,
                italic: false,
                rgb: base_rgb,
                bg_rgb: None,
                underline: false,
                strike: false,
            }),
        }
    }

    apply_search_to_runs(raw_runs, search)
}

fn apply_search_to_runs(
    runs: Vec<StyledSpanRun>,
    search: &mut SearchRasterState,
) -> Vec<StyledSpanRun> {
    if search.query_lower.is_empty() || runs.is_empty() {
        return runs;
    }

    let full_text: String = runs.iter().map(|r| r.text.as_str()).collect();
    let lower = full_text.to_ascii_lowercase();
    let mut match_ranges: Vec<(usize, usize, bool)> = Vec::new();
    for (start, slice) in lower.match_indices(&search.query_lower) {
        let end = start + slice.len();
        if start < end && full_text.is_char_boundary(start) && full_text.is_char_boundary(end) {
            let active = search.seen == search.active_idx;
            search.seen += 1;
            match_ranges.push((start, end, active));
        }
    }
    if match_ranges.is_empty() {
        return runs;
    }

    let mut out = Vec::with_capacity(runs.len() + match_ranges.len() * 2);
    let mut global_off = 0usize;
    let mut mi = 0usize;

    for run in runs {
        let r_start = global_off;
        let r_end = global_off + run.text.len();
        global_off = r_end;
        if run.text.is_empty() {
            continue;
        }

        while mi < match_ranges.len() && match_ranges[mi].1 <= r_start {
            mi += 1;
        }

        let mut cursor = r_start;
        let mut scan_mi = mi;
        while scan_mi < match_ranges.len() && match_ranges[scan_mi].0 < r_end {
            let (ms, me, active) = match_ranges[scan_mi];
            let overlap_s = ms.max(cursor);
            let overlap_e = me.min(r_end);
            if overlap_s > cursor {
                let mut part = run.clone();
                part.text = run.text[(cursor - r_start)..(overlap_s - r_start)].to_string();
                out.push(part);
            }
            if overlap_e > overlap_s {
                let mut part = run.clone();
                part.text = run.text[(overlap_s - r_start)..(overlap_e - r_start)].to_string();
                part.bg_rgb = Some(if active { 0xfb923c } else { 0xfef08a });
                part.rgb = N950;
                out.push(part);
                cursor = overlap_e;
            }
            if me <= r_end {
                scan_mi += 1;
            } else {
                break;
            }
        }
        if cursor < r_end {
            let mut part = run;
            part.text = part.text[(cursor - r_start)..].to_string();
            out.push(part);
        }
    }
    out
}

/// Splits runs into word-wrapped visual lines fitting within `max_w`.
fn wrap_runs_into_lines(
    runs: &[StyledSpanRun],
    max_w: f32,
    measurer: &mut FontMeasurer,
) -> Vec<(Vec<StyledSpanRun>, f32)> {
    let max_w = max_w.max(24.0);
    // Tokenize into words / spaces / newlines preserving styling
    #[derive(Clone)]
    struct Token {
        run: StyledSpanRun,
        width: f32,
        is_newline: bool,
        is_space: bool,
    }

    let mut tokens: Vec<Token> = Vec::new();
    for run in runs {
        let mut i = 0usize;
        let bytes = run.text.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                let mut r = run.clone();
                r.text = String::new();
                tokens.push(Token {
                    run: r,
                    width: 0.0,
                    is_newline: true,
                    is_space: false,
                });
                i += 1;
                continue;
            }
            let is_ws = bytes[i] == b' ' || bytes[i] == b'\t';
            let start = i;
            if is_ws {
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                    i += 1;
                }
            } else {
                while i < bytes.len() && bytes[i] != b' ' && bytes[i] != b'\t' && bytes[i] != b'\n'
                {
                    i += 1;
                }
            }
            let slice = &run.text[start..i];
            let w = measurer.measure_width(
                slice,
                run.font_family,
                run.font_size,
                run.bold,
                run.italic,
            );
            let mut r = run.clone();
            r.text = slice.to_string();
            tokens.push(Token {
                run: r,
                width: w,
                is_newline: false,
                is_space: is_ws,
            });
        }
    }

    let mut lines: Vec<(Vec<StyledSpanRun>, f32)> = Vec::new();
    let mut cur_runs: Vec<StyledSpanRun> = Vec::new();
    let mut cur_w = 0.0f32;

    for tok in tokens {
        if tok.is_newline {
            lines.push((std::mem::take(&mut cur_runs), cur_w));
            cur_w = 0.0;
            continue;
        }
        if tok.is_space && cur_runs.is_empty() {
            continue;
        }
        if !tok.is_space && !cur_runs.is_empty() && cur_w + tok.width > max_w + 0.5 {
            // Trim trailing whitespace on current line
            while cur_runs
                .last()
                .map(|r| r.text.trim().is_empty())
                .unwrap_or(false)
            {
                if let Some(removed) = cur_runs.pop() {
                    let rw = measurer.measure_width(
                        &removed.text,
                        removed.font_family,
                        removed.font_size,
                        removed.bold,
                        removed.italic,
                    );
                    cur_w = (cur_w - rw).max(0.0);
                }
            }
            lines.push((std::mem::take(&mut cur_runs), cur_w));
            cur_w = 0.0;
        }

        cur_w += tok.width;
        if let Some(last) = cur_runs.last_mut()
            && last.font_family == tok.run.font_family
            && (last.font_size - tok.run.font_size).abs() < 0.05
            && last.bold == tok.run.bold
            && last.italic == tok.run.italic
            && last.rgb == tok.run.rgb
            && last.bg_rgb == tok.run.bg_rgb
            && last.underline == tok.run.underline
            && last.strike == tok.run.strike
        {
            last.text.push_str(&tok.run.text);
        } else {
            cur_runs.push(tok.run);
        }
    }
    if !cur_runs.is_empty() || lines.is_empty() {
        lines.push((cur_runs, cur_w));
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn emit_wrapped_lines(
    runs: &[StyledSpanRun],
    x: f32,
    y: f32,
    max_w: f32,
    fallback_fs: f32,
    line_height_mult: f32,
    align: TextAlign,
    measurer: &mut FontMeasurer,
    cmds: &mut Vec<PageDrawCmd>,
) -> f32 {
    let wrapped = wrap_runs_into_lines(runs, max_w, measurer);
    let mut cur_y = y;
    for (line_runs, line_w) in wrapped {
        let line_fs = if line_runs.is_empty() {
            fallback_fs
        } else {
            line_runs
                .iter()
                .map(|r| r.font_size)
                .fold(0.0f32, f32::max)
                .max(6.0)
        };
        let lx = match align {
            TextAlign::Left => x,
            TextAlign::Center => x + ((max_w - line_w) * 0.5).max(0.0),
            TextAlign::Right => x + (max_w - line_w).max(0.0),
        };
        if !line_runs.is_empty() {
            cmds.push(PageDrawCmd::TextLine {
                x: lx,
                y: cur_y,
                runs: line_runs,
            });
        }
        cur_y += line_fs * line_height_mult;
    }
    cur_y
}

#[allow(clippy::too_many_arguments)]
fn layout_doc_block(
    ctx: &mut PageLayoutCtx<'_>,
    block: &DocBlock,
    x: f32,
    y: f32,
    avail_w: f32,
    scale: f32,
    force_italic: bool,
    centered: bool,
    depth: usize,
    cmds: &mut Vec<PageDrawCmd>,
) -> f32 {
    if depth > 32 {
        return y;
    }
    let body_fs = (ctx.doc_style.base_font_size * 0.92 * scale).clamp(6.8, 20.0);
    let body_rgb = ctx.doc_style.text_color;
    let section_rgb = ctx.doc_style.section_color;
    let hidelinks = ctx.doc_style.hidelinks;
    let link_rgb = if hidelinks {
        body_rgb
    } else {
        ctx.doc_style.link_color
    };
    let underline_links = !hidelinks && !ctx.doc_style.colorlinks;

    match block {
        DocBlock::TitleBlock {
            title,
            author,
            date,
        } => {
            let title_fs = (15.5 * scale).clamp(11.0, 32.0);
            let sub_fs = (10.0 * scale).clamp(7.5, 20.0);
            let mut cy = y + 6.0 * scale;
            let title_runs = spans_to_runs(
                title,
                RasterFontFamily::Serif,
                title_fs,
                N950,
                true,
                false,
                hidelinks,
                ctx.search,
            );
            cy = emit_wrapped_lines(
                &title_runs,
                x,
                cy,
                avail_w,
                title_fs,
                1.28,
                TextAlign::Center,
                ctx.measurer,
                cmds,
            );
            if let Some(a) = author {
                cy += 4.0 * scale;
                let a_runs = spans_to_runs(
                    a,
                    RasterFontFamily::Serif,
                    sub_fs,
                    0x2d2f33,
                    false,
                    false,
                    hidelinks,
                    ctx.search,
                );
                cy = emit_wrapped_lines(
                    &a_runs,
                    x,
                    cy,
                    avail_w,
                    sub_fs,
                    1.32,
                    TextAlign::Center,
                    ctx.measurer,
                    cmds,
                );
            }
            if let Some(d) = date {
                cy += 4.0 * scale;
                let d_fs = sub_fs * 0.92;
                let d_runs = spans_to_runs(
                    d,
                    RasterFontFamily::Serif,
                    d_fs,
                    N600,
                    false,
                    false,
                    hidelinks,
                    ctx.search,
                );
                cy = emit_wrapped_lines(
                    &d_runs,
                    x,
                    cy,
                    avail_w,
                    d_fs,
                    1.32,
                    TextAlign::Center,
                    ctx.measurer,
                    cmds,
                );
            }
            cy + 10.0 * scale
        }
        DocBlock::Centered(inner) => {
            let mut cy = y;
            for (idx, b) in inner.iter().enumerate() {
                if idx > 0 {
                    cy += 3.0 * scale;
                }
                cy = layout_doc_block(
                    ctx,
                    b,
                    x,
                    cy,
                    avail_w,
                    scale,
                    force_italic,
                    true,
                    depth + 1,
                    cmds,
                );
            }
            cy
        }
        DocBlock::Abstract(inner) => {
            let pad = 18.0 * scale;
            let mut cy = y + 6.0 * scale;
            let hdr = vec![StyledSpanRun {
                text: "Abstract".to_string(),
                font_family: RasterFontFamily::Serif,
                font_size: body_fs * 0.98,
                bold: true,
                italic: false,
                rgb: N950,
                bg_rgb: None,
                underline: false,
                strike: false,
            }];
            cy = emit_wrapped_lines(
                &hdr,
                x + pad,
                cy,
                (avail_w - pad * 2.0).max(40.0),
                body_fs * 0.98,
                1.32,
                TextAlign::Center,
                ctx.measurer,
                cmds,
            );
            cy += 5.0 * scale;
            for (idx, b) in inner.iter().enumerate() {
                if idx > 0 {
                    cy += 5.0 * scale;
                }
                cy = layout_doc_block(
                    ctx,
                    b,
                    x + pad,
                    cy,
                    (avail_w - pad * 2.0).max(40.0),
                    scale * 0.95,
                    false,
                    false,
                    depth + 1,
                    cmds,
                );
            }
            cy + 6.0 * scale
        }
        DocBlock::Heading {
            title,
            spans,
            number,
            level,
            ..
        } => {
            let fs = match *level {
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

            let runs = spans_to_runs_styled(
                &display_spans,
                RasterFontFamily::Serif,
                fs,
                section_rgb,
                true,
                false,
                link_rgb,
                underline_links,
                ctx.search,
            );

            let before_pad = ctx
                .doc_style
                .section_before_pt
                .map(|p| (p * scale).clamp(2.0, 20.0))
                .unwrap_or(4.0 * scale);
            let cy_start = y + before_pad;
            let text_x = if is_highlighted { x + 4.0 } else { x };
            let text_w = if is_highlighted {
                (avail_w - 8.0).max(20.0)
            } else {
                avail_w
            };
            let hl_idx = if is_highlighted {
                let idx = cmds.len();
                cmds.push(PageDrawCmd::FillRect {
                    x,
                    y: cy_start,
                    w: avail_w,
                    h: fs * 1.3,
                    rgb: 0xfff4cc,
                });
                Some(idx)
            } else {
                None
            };

            let mut cy = emit_wrapped_lines(
                &runs,
                text_x,
                cy_start,
                text_w,
                fs,
                1.24,
                TextAlign::Left,
                ctx.measurer,
                cmds,
            );
            if let Some(idx) = hl_idx
                && let PageDrawCmd::FillRect { h, .. } = &mut cmds[idx]
            {
                *h = (cy - cy_start).max(fs * 1.2);
            }
            if ctx.doc_style.section_has_rule && *level == 1 {
                cy += 1.0 * scale;
                cmds.push(PageDrawCmd::HLine {
                    x0: x,
                    x1: x + avail_w,
                    y: cy,
                    thickness: 0.75,
                    rgb: section_rgb,
                });
                cy += 1.5 * scale;
            }
            cy
        }
        DocBlock::Paragraph(spans) => {
            let has_mixed_sizes = spans
                .iter()
                .any(|s| (span_size_scale(s) - 1.0).abs() > 0.01);
            let align = if centered {
                TextAlign::Center
            } else {
                TextAlign::Left
            };

            if has_mixed_sizes || centered {
                let lines = split_spans_by_line(spans);
                let mut cy = y;
                for (idx, line_spans) in lines.iter().enumerate() {
                    if idx > 0 {
                        cy += 2.0 * scale;
                    }
                    let runs = spans_to_runs_styled(
                        line_spans,
                        RasterFontFamily::Serif,
                        body_fs,
                        body_rgb,
                        false,
                        force_italic,
                        link_rgb,
                        underline_links,
                        ctx.search,
                    );
                    cy = emit_wrapped_lines(
                        &runs,
                        x,
                        cy,
                        avail_w,
                        body_fs,
                        1.32,
                        align,
                        ctx.measurer,
                        cmds,
                    );
                }
                cy
            } else {
                let runs = spans_to_runs_styled(
                    spans,
                    RasterFontFamily::Serif,
                    body_fs,
                    body_rgb,
                    false,
                    force_italic,
                    link_rgb,
                    underline_links,
                    ctx.search,
                );
                emit_wrapped_lines(
                    &runs,
                    x,
                    y,
                    avail_w,
                    body_fs,
                    1.34,
                    TextAlign::Left,
                    ctx.measurer,
                    cmds,
                )
            }
        }
        DocBlock::SplitRow { left, right } => {
            let right_runs = spans_to_runs_styled(
                right,
                RasterFontFamily::Serif,
                body_fs,
                body_rgb,
                false,
                force_italic,
                link_rgb,
                underline_links,
                ctx.search,
            );
            let left_runs = spans_to_runs_styled(
                left,
                RasterFontFamily::Serif,
                body_fs,
                body_rgb,
                false,
                force_italic,
                link_rgb,
                underline_links,
                ctx.search,
            );
            let right_w: f32 = right_runs
                .iter()
                .map(|r| {
                    ctx.measurer.measure_width(
                        &r.text,
                        r.font_family,
                        r.font_size,
                        r.bold,
                        r.italic,
                    )
                })
                .sum();
            let gap = 8.0 * scale;
            let left_max_w = (avail_w - right_w - gap).max(avail_w * 0.45);
            let left_y_end = if !left_runs.is_empty() {
                emit_wrapped_lines(
                    &left_runs,
                    x,
                    y,
                    left_max_w,
                    body_fs,
                    1.24,
                    TextAlign::Left,
                    ctx.measurer,
                    cmds,
                )
            } else {
                y
            };
            let right_y_end = if !right_runs.is_empty() {
                let rx = x + (avail_w - right_w).max(0.0);
                let right_fs = right_runs
                    .iter()
                    .map(|r| r.font_size)
                    .fold(0.0f32, f32::max)
                    .max(6.0);
                cmds.push(PageDrawCmd::TextLine {
                    x: rx,
                    y,
                    runs: right_runs,
                });
                y + right_fs * 1.24
            } else {
                y
            };
            left_y_end.max(right_y_end)
        }
        DocBlock::DisplayMath { lines, number } => {
            let math_fs = body_fs * 1.05;
            let mut cy = y + 4.0 * scale;
            let num_reserve = if number.is_some() { 36.0 * scale } else { 0.0 };
            let math_w = (avail_w - num_reserve).max(40.0);
            let start_y = cy;
            for (idx, line) in lines.iter().enumerate() {
                if idx > 0 {
                    cy += 2.0 * scale;
                }
                let runs = apply_search_to_runs(
                    vec![StyledSpanRun {
                        text: line.clone(),
                        font_family: RasterFontFamily::Serif,
                        font_size: math_fs,
                        bold: false,
                        italic: true,
                        rgb: N950,
                        bg_rgb: None,
                        underline: false,
                        strike: false,
                    }],
                    ctx.search,
                );
                cy = emit_wrapped_lines(
                    &runs,
                    x,
                    cy,
                    math_w,
                    math_fs,
                    1.32,
                    TextAlign::Center,
                    ctx.measurer,
                    cmds,
                );
            }
            if let Some(num) = number {
                let num_fs = body_fs * 0.95;
                let mid_y = start_y + ((cy - start_y - num_fs * 1.2) * 0.5).max(0.0);
                let num_run = vec![StyledSpanRun {
                    text: format!("({num})"),
                    font_family: RasterFontFamily::Serif,
                    font_size: num_fs,
                    bold: false,
                    italic: false,
                    rgb: N600,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                }];
                let _ = emit_wrapped_lines(
                    &num_run,
                    x,
                    mid_y,
                    avail_w,
                    num_fs,
                    1.2,
                    TextAlign::Right,
                    ctx.measurer,
                    cmds,
                );
            }
            cy + 4.0 * scale
        }
        DocBlock::List {
            bullet,
            compact,
            indent_pt,
            items,
            ..
        } => {
            let pad_left = (indent_pt * 0.7 * scale).clamp(0.0, 28.0);
            let item_gap = if let Some(isp) = ctx.doc_style.list_itemsep_pt {
                isp.max(0.5) * scale
            } else if *compact {
                1.5 * scale
            } else {
                3.5 * scale
            };
            let mut cy = y;
            for (item_idx, item) in items.iter().enumerate() {
                if item_idx > 0 {
                    cy += item_gap;
                }
                let item_x = x + pad_left;
                let item_avail = (avail_w - pad_left).max(40.0);
                let marker_gap = if *compact { 4.0 * scale } else { 5.0 * scale };

                let marker_w = if let Some(lbl) = &item.label {
                    let lbl_runs = spans_to_runs_styled(
                        lbl,
                        RasterFontFamily::Serif,
                        body_fs,
                        body_rgb,
                        true,
                        false,
                        link_rgb,
                        underline_links,
                        ctx.search,
                    );
                    let w: f32 = lbl_runs
                        .iter()
                        .map(|r| {
                            ctx.measurer.measure_width(
                                &r.text,
                                r.font_family,
                                r.font_size,
                                r.bold,
                                r.italic,
                            )
                        })
                        .sum();
                    cmds.push(PageDrawCmd::TextLine {
                        x: item_x,
                        y: cy,
                        runs: lbl_runs,
                    });
                    w + marker_gap
                } else {
                    let bullet_min = if *compact { 8.0 * scale } else { 10.0 * scale };
                    let (marker_txt, min_w) = match bullet {
                        ListBullet::None => (None, 0.0),
                        ListBullet::Bullet => (Some("•".to_string()), bullet_min),
                        ListBullet::Dash => (Some("–".to_string()), bullet_min),
                        ListBullet::Asterisk => (Some("*".to_string()), bullet_min),
                        ListBullet::Numbered => {
                            (Some(format!("{}.", item_idx + 1)), 14.0 * scale)
                        }
                        ListBullet::Custom(s) => (Some(s.clone()), 10.0 * scale),
                    };
                    if let Some(mtxt) = marker_txt {
                        let mw = ctx
                            .measurer
                            .measure_width(&mtxt, RasterFontFamily::Serif, body_fs, false, false)
                            .max(min_w);
                        cmds.push(PageDrawCmd::TextLine {
                            x: item_x,
                            y: cy,
                            runs: vec![StyledSpanRun {
                                text: mtxt,
                                font_family: RasterFontFamily::Serif,
                                font_size: body_fs,
                                bold: false,
                                italic: false,
                                rgb: body_rgb,
                                bg_rgb: None,
                                underline: false,
                                strike: false,
                            }],
                        });
                        mw + marker_gap
                    } else {
                        0.0
                    }
                };

                let body_x = item_x + marker_w;
                let body_w = (item_avail - marker_w).max(40.0);
                let inner_gap = if *compact { 1.5 * scale } else { 3.0 * scale };
                let mut iy = cy;
                for (b_i, b) in item.blocks.iter().enumerate() {
                    if b_i > 0 {
                        iy += inner_gap;
                    }
                    iy = layout_doc_block(
                        ctx,
                        b,
                        body_x,
                        iy,
                        body_w,
                        scale,
                        force_italic,
                        false,
                        depth + 1,
                        cmds,
                    );
                }
                cy = iy.max(cy + body_fs * 1.24);
            }
            cy
        }
        DocBlock::Quote(inner) => {
            let pl = 12.0 * scale;
            let pr = 8.0 * scale;
            let py = 3.0 * scale;
            let start_y = y;
            let mut cy = y + py;
            let inner_w = (avail_w - pl - pr).max(40.0);
            for (idx, b) in inner.iter().enumerate() {
                if idx > 0 {
                    cy += 4.0 * scale;
                }
                cy = layout_doc_block(
                    ctx,
                    b,
                    x + pl,
                    cy,
                    inner_w,
                    scale,
                    true,
                    false,
                    depth + 1,
                    cmds,
                );
            }
            let end_y = cy + py;
            cmds.push(PageDrawCmd::VLine {
                x,
                y0: start_y,
                y1: end_y,
                thickness: 2.0,
                rgb: N300,
            });
            end_y
        }
        DocBlock::Verbatim(raw) => {
            let mono_fs = (body_fs * 0.88).clamp(6.5, 16.0);
            let pad = 8.0 * scale;
            let bg_idx = cmds.len();
            cmds.push(PageDrawCmd::FillRect {
                x,
                y,
                w: avail_w,
                h: 20.0,
                rgb: 0xf4f4f5,
            });
            let mut cy = y + pad;
            let inner_w = (avail_w - pad * 2.0).max(40.0);
            let runs = apply_search_to_runs(
                vec![StyledSpanRun {
                    text: raw.clone(),
                    font_family: RasterFontFamily::Mono,
                    font_size: mono_fs,
                    bold: false,
                    italic: false,
                    rgb: 0x18181b,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                }],
                ctx.search,
            );
            cy = emit_wrapped_lines(
                &runs,
                x + pad,
                cy,
                inner_w,
                mono_fs,
                1.5,
                TextAlign::Left,
                ctx.measurer,
                cmds,
            );
            let total_h = (cy + pad - y).max(20.0);
            if let PageDrawCmd::FillRect { h, .. } = &mut cmds[bg_idx] {
                *h = total_h;
            }
            cmds.push(PageDrawCmd::StrokeRect {
                x,
                y,
                w: avail_w,
                h: total_h,
                rgb: 0xe4e4e7,
                thickness: 1.0,
            });
            y + total_h
        }
        DocBlock::Theorem {
            kind,
            number,
            title,
            italic_body,
            qed,
            blocks,
        } => {
            let mut header = kind.clone();
            if let Some(n) = number {
                header.push_str(&format!(" {n}"));
            }
            if let Some(t) = title
                && !t.is_empty()
            {
                header.push_str(&format!(" ({t})"));
            }
            header.push('.');

            let pl = 10.0 * scale;
            let py = 4.0 * scale;
            let start_y = y + 2.0 * scale;
            let inner_w = (avail_w - pl).max(40.0);
            let mut cy = start_y + py;
            let hdr_runs = vec![StyledSpanRun {
                text: header,
                font_family: RasterFontFamily::Serif,
                font_size: body_fs,
                bold: true,
                italic: false,
                rgb: N950,
                bg_rgb: None,
                underline: false,
                strike: false,
            }];
            cy = emit_wrapped_lines(
                &hdr_runs,
                x + pl,
                cy,
                inner_w,
                body_fs,
                1.3,
                TextAlign::Left,
                ctx.measurer,
                cmds,
            );
            for b in blocks {
                cy += 4.0 * scale;
                cy = layout_doc_block(
                    ctx,
                    b,
                    x + pl,
                    cy,
                    inner_w,
                    scale,
                    *italic_body,
                    false,
                    depth + 1,
                    cmds,
                );
            }
            if *qed {
                cy += 4.0 * scale;
                let qed_runs = vec![StyledSpanRun {
                    text: "□".to_string(),
                    font_family: RasterFontFamily::Serif,
                    font_size: body_fs,
                    bold: false,
                    italic: false,
                    rgb: N950,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                }];
                cy = emit_wrapped_lines(
                    &qed_runs,
                    x + pl,
                    cy,
                    inner_w,
                    body_fs,
                    1.25,
                    TextAlign::Right,
                    ctx.measurer,
                    cmds,
                );
            }
            let end_y = cy + py;
            cmds.push(PageDrawCmd::VLine {
                x,
                y0: start_y,
                y1: end_y,
                thickness: 2.0,
                rgb: N600,
            });
            end_y + 2.0 * scale
        }
        DocBlock::Table {
            rows,
            col_alignments,
            has_vertical_borders,
            spread_fill,
        } => layout_table_block(
            ctx,
            rows,
            col_alignments,
            *has_vertical_borders,
            *spread_fill,
            x,
            y,
            avail_w,
            scale,
            body_fs,
            cmds,
        ),
        DocBlock::Caption { label, spans } => {
            let mut full = vec![InlineSpan::Bold(format!("{label}: "))];
            full.extend(spans.iter().cloned());
            let cap_fs = body_fs * 0.9;
            let px_pad = 12.0 * scale;
            let runs = spans_to_runs(
                &full,
                RasterFontFamily::Serif,
                cap_fs,
                N600,
                false,
                false,
                hidelinks,
                ctx.search,
            );
            emit_wrapped_lines(
                &runs,
                x + px_pad,
                y,
                (avail_w - px_pad * 2.0).max(40.0),
                cap_fs,
                1.3,
                TextAlign::Center,
                ctx.measurer,
                cmds,
            )
        }
        DocBlock::Rule => {
            let ry = y + 4.0 * scale;
            cmds.push(PageDrawCmd::HLine {
                x0: x,
                x1: x + avail_w,
                y: ry,
                thickness: 1.0,
                rgb: N300,
            });
            ry + 5.0 * scale
        }
        DocBlock::VSpace(pt) => y + (*pt * 0.7 * scale).clamp(1.0, 24.0),
        DocBlock::PageBreak => y,
        DocBlock::MultiCols { cols, blocks } => {
            let col_count = (*cols).max(1);
            let gap = 14.0 * scale;
            let col_w = ((avail_w - gap * (col_count - 1) as f32) / col_count as f32).max(40.0);
            let split = blocks.len().div_ceil(col_count);
            let mut max_y = y;
            let mut offset = 0usize;
            for c_idx in 0..col_count {
                let end = (offset + split).min(blocks.len());
                let slice = &blocks[offset..end];
                offset = end;
                let col_x = x + (c_idx as f32) * (col_w + gap);
                let mut cy = y;
                for (idx, b) in slice.iter().enumerate() {
                    if idx > 0 {
                        cy += 6.5 * scale;
                    }
                    cy = layout_doc_block(
                        ctx,
                        b,
                        col_x,
                        cy,
                        col_w,
                        scale,
                        force_italic,
                        false,
                        depth + 1,
                        cmds,
                    );
                }
                max_y = max_y.max(cy);
            }
            max_y
        }
        DocBlock::MinipageRow(cols) => {
            let col_count = cols.len().max(1);
            let gap = 8.0 * scale;
            let col_w = ((avail_w - gap * (col_count - 1) as f32) / col_count as f32).max(40.0);
            let mut max_y = y;
            for (c_idx, col_blocks) in cols.iter().enumerate() {
                let col_x = x + (c_idx as f32) * (col_w + gap);
                let mut cy = y;
                for (idx, b) in col_blocks.iter().enumerate() {
                    if idx > 0 {
                        cy += 4.0 * scale;
                    }
                    cy = layout_doc_block(
                        ctx,
                        b,
                        col_x,
                        cy,
                        col_w,
                        scale,
                        force_italic,
                        false,
                        depth + 1,
                        cmds,
                    );
                }
                max_y = max_y.max(cy);
            }
            max_y
        }
        DocBlock::Image { path } => {
            if ctx.existing_images.contains(path) {
                let full_path = ctx.project_dir.join(path);
                let img_opt = if let Some(cached) = ctx.image_cache.get(path) {
                    Some(cached.clone())
                } else if let Ok(dyn_img) = image::open(&full_path) {
                    let rgba = Arc::new(dyn_img.to_rgba8());
                    ctx.image_cache.insert(path.clone(), rgba.clone());
                    Some(rgba)
                } else {
                    None
                };
                if let Some(rgba) = img_opt {
                    let max_w = avail_w.min(260.0 * scale);
                    let max_h = 198.0 * scale;
                    let iw = rgba.width().max(1) as f32;
                    let ih = rgba.height().max(1) as f32;
                    let fit = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * fit).max(16.0);
                    let dh = (ih * fit).max(16.0);
                    let dx = x + ((avail_w - dw) * 0.5).max(0.0);
                    cmds.push(PageDrawCmd::StrokeRect {
                        x: dx,
                        y,
                        w: dw,
                        h: dh,
                        rgb: N200,
                        thickness: 1.0,
                    });
                    cmds.push(PageDrawCmd::Image {
                        x: dx,
                        y,
                        w: dw,
                        h: dh,
                        rgba,
                    });
                    return y + dh;
                }
            }
            let txt_fs = body_fs * 0.85;
            let h = txt_fs * 1.4 + 12.0;
            cmds.push(PageDrawCmd::StrokeRect {
                x,
                y,
                w: avail_w,
                h,
                rgb: N300,
                thickness: 1.0,
            });
            cmds.push(PageDrawCmd::TextLine {
                x: x + 8.0,
                y: y + 6.0,
                runs: vec![StyledSpanRun {
                    text: format!("[Image: {path}]"),
                    font_family: RasterFontFamily::Sans,
                    font_size: txt_fs,
                    bold: false,
                    italic: false,
                    rgb: N600,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                }],
            });
            y + h
        }
        DocBlock::TikzCd { rows, arrows, .. } => {
            let fs = (7.8 * scale).clamp(6.0, 15.0);
            if rows.is_empty() {
                return emit_wrapped_lines(
                    &[StyledSpanRun {
                        text: "[tikzcd diagram]".to_string(),
                        font_family: RasterFontFamily::Serif,
                        font_size: fs,
                        bold: false,
                        italic: false,
                        rgb: N600,
                        bg_rgb: None,
                        underline: false,
                        strike: false,
                    }],
                    x + 4.0 * scale,
                    y + 4.0 * scale,
                    (avail_w - 8.0 * scale).max(20.0),
                    fs,
                    1.3,
                    TextAlign::Left,
                    ctx.measurer,
                    cmds,
                );
            }
            let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
            let col_w = ((avail_w - 8.0 * scale) / max_cols as f32).max(20.0);
            let mut cy = y + 4.0 * scale;
            for (r_i, row) in rows.iter().enumerate() {
                if r_i > 0 {
                    cy += 3.0 * scale;
                }
                for c_i in 0..max_cols {
                    let node_txt = row.get(c_i).map(String::as_str).unwrap_or("");
                    let cell_arrows: Vec<String> = arrows
                        .iter()
                        .filter(|(ar, ac, _, _)| *ar == r_i && *ac == c_i)
                        .map(|(_, _, dir, lbl)| {
                            let glyph = match dir.trim() {
                                "r" | "rr" => "→",
                                "l" | "ll" => "←",
                                "d" | "dd" => "↓",
                                "u" | "uu" => "↑",
                                "dr" | "drr" | "ddr" => "↘",
                                "dl" | "dll" | "ddl" => "↙",
                                "ur" | "urr" | "uur" => "↗",
                                "ul" | "ull" | "uul" => "↖",
                                _ => "→",
                            };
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
                    if !label.is_empty() {
                        let _ = emit_wrapped_lines(
                            &[StyledSpanRun {
                                text: label,
                                font_family: RasterFontFamily::Serif,
                                font_size: fs,
                                bold: false,
                                italic: false,
                                rgb: N950,
                                bg_rgb: None,
                                underline: false,
                                strike: false,
                            }],
                            x + 4.0 * scale + c_i as f32 * col_w,
                            cy,
                            col_w,
                            fs,
                            1.25,
                            TextAlign::Center,
                            ctx.measurer,
                            cmds,
                        );
                    }
                }
                cy += fs * 1.25;
            }
            cy + 4.0 * scale
        }
        DocBlock::Diagram {
            kind,
            title,
            labels,
        } => {
            let pad_x = 12.0 * scale;
            let pad_y = 9.0 * scale;
            let header_fs = (7.2 * scale).clamp(5.8, 12.0);
            let title_fs = (8.8 * scale).clamp(6.8, 15.0);
            let label_fs = (7.8 * scale).clamp(6.2, 13.0);

            let mut content_h = pad_y + header_fs * 1.4;
            if title.is_some() {
                content_h += title_fs * 1.45;
            }
            content_h += labels.len() as f32 * label_fs * 1.4;
            if labels.is_empty() && title.is_none() {
                content_h += label_fs * 1.3;
            }
            content_h += pad_y;

            let box_y = y + 3.0 * scale;
            // Subtle framed scientific figure card
            cmds.push(PageDrawCmd::FillRect {
                x,
                y: box_y,
                w: avail_w,
                h: content_h,
                rgb: 0xf6f7f9,
            });
            cmds.push(PageDrawCmd::StrokeRect {
                x,
                y: box_y,
                w: avail_w,
                h: content_h,
                rgb: 0xd0d5dd,
                thickness: 0.75 * scale,
            });

            let mut cy = box_y + pad_y;
            let inner_w = (avail_w - pad_x * 2.0).max(20.0);
            cy = emit_wrapped_lines(
                &[StyledSpanRun {
                    text: kind.to_uppercase(),
                    font_family: RasterFontFamily::Serif,
                    font_size: header_fs,
                    bold: true,
                    italic: false,
                    rgb: 0x475467,
                    bg_rgb: None,
                    underline: false,
                    strike: false,
                }],
                x + pad_x,
                cy,
                inner_w,
                header_fs,
                1.35,
                TextAlign::Left,
                ctx.measurer,
                cmds,
            );
            if let Some(t) = title {
                cy = emit_wrapped_lines(
                    &[StyledSpanRun {
                        text: t.clone(),
                        font_family: RasterFontFamily::Serif,
                        font_size: title_fs,
                        bold: true,
                        italic: false,
                        rgb: N950,
                        bg_rgb: None,
                        underline: false,
                        strike: false,
                    }],
                    x + pad_x,
                    cy,
                    inner_w,
                    title_fs,
                    1.35,
                    TextAlign::Left,
                    ctx.measurer,
                    cmds,
                );
            }
            for lbl in labels {
                cy = emit_wrapped_lines(
                    &[StyledSpanRun {
                        text: lbl.clone(),
                        font_family: RasterFontFamily::Mono,
                        font_size: label_fs,
                        bold: false,
                        italic: false,
                        rgb: N600,
                        bg_rgb: None,
                        underline: false,
                        strike: false,
                    }],
                    x + pad_x,
                    cy,
                    inner_w,
                    label_fs,
                    1.35,
                    TextAlign::Left,
                    ctx.measurer,
                    cmds,
                );
            }
            if labels.is_empty() && title.is_none() {
                let _ = emit_wrapped_lines(
                    &[StyledSpanRun {
                        text: "Vector figure rendered with external TeX engine".to_string(),
                        font_family: RasterFontFamily::Serif,
                        font_size: label_fs,
                        bold: false,
                        italic: true,
                        rgb: N600,
                        bg_rgb: None,
                        underline: false,
                        strike: false,
                    }],
                    x + pad_x,
                    cy,
                    inner_w,
                    label_fs,
                    1.3,
                    TextAlign::Left,
                    ctx.measurer,
                    cmds,
                );
            }
            box_y + content_h + 4.0 * scale
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_table_block(
    ctx: &mut PageLayoutCtx<'_>,
    rows: &[TableRow],
    col_alignments: &[ColAlign],
    has_vertical_borders: bool,
    spread_fill: bool,
    x: f32,
    y: f32,
    avail_w: f32,
    scale: f32,
    body_fs: f32,
    cmds: &mut Vec<PageDrawCmd>,
) -> f32 {
    let col_count = rows
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or(1)
        .max(col_alignments.len())
        .max(1);
    let hidelinks = ctx.doc_style.hidelinks;

    if spread_fill && !has_vertical_borders && col_count == 2 {
        let mut cy = y;
        let gap = 8.0 * scale;
        for (idx, row) in rows.iter().enumerate() {
            if idx > 0 {
                cy += 1.5 * scale;
            }
            let left_spans = row.cells.first().cloned().unwrap_or_default();
            let right_spans = row.cells.get(1).cloned().unwrap_or_default();

            let right_runs = spans_to_runs(
                &right_spans,
                RasterFontFamily::Serif,
                body_fs,
                N950,
                false,
                false,
                hidelinks,
                ctx.search,
            );
            let right_fs = right_runs
                .iter()
                .map(|r| r.font_size)
                .fold(0.0f32, f32::max)
                .max(body_fs * 0.78);
            let right_w: f32 = right_runs
                .iter()
                .map(|r| {
                    ctx.measurer.measure_width(
                        &r.text,
                        r.font_family,
                        r.font_size,
                        r.bold,
                        r.italic,
                    )
                })
                .sum();
            let left_runs = spans_to_runs(
                &left_spans,
                RasterFontFamily::Serif,
                body_fs,
                N950,
                false,
                false,
                hidelinks,
                ctx.search,
            );
            let left_fs = left_runs
                .iter()
                .map(|r| r.font_size)
                .fold(0.0f32, f32::max)
                .max(body_fs * 0.78);
            let left_max_w = (avail_w - right_w - gap).max(40.0);
            let next_left_y = emit_wrapped_lines(
                &left_runs,
                x,
                cy,
                left_max_w,
                left_fs,
                1.28,
                TextAlign::Left,
                ctx.measurer,
                cmds,
            );
            let right_y = cy + (left_fs - right_fs).max(0.0) * 0.25;
            if !right_runs.is_empty() {
                cmds.push(PageDrawCmd::TextLine {
                    x: x + (avail_w - right_w).max(0.0),
                    y: right_y,
                    runs: right_runs,
                });
            }
            cy = next_left_y.max(right_y + right_fs * 1.28);
        }
        return cy;
    }

    let start_y = y + 4.0 * scale;
    let mut cy = start_y;
    let col_w = (avail_w / col_count as f32).max(20.0);
    let cell_px = 5.0 * scale;
    let cell_py = 3.5 * scale;
    let cell_fs = body_fs * 0.9;

    for (r_i, row) in rows.iter().enumerate() {
        if row.top_rule || (r_i == 0 && has_vertical_borders) {
            cmds.push(PageDrawCmd::HLine {
                x0: x,
                x1: x + avail_w,
                y: cy,
                thickness: 1.0,
                rgb: N950,
            });
        }
        let mut row_bottom = cy + cell_py * 2.0 + cell_fs * 1.25;
        for c_i in 0..col_count {
            let cell_spans = row.cells.get(c_i).cloned().unwrap_or_default();
            let align = match col_alignments.get(c_i).copied().unwrap_or(ColAlign::Center) {
                ColAlign::Left => TextAlign::Left,
                ColAlign::Center => TextAlign::Center,
                ColAlign::Right => TextAlign::Right,
            };
            let runs = spans_to_runs(
                &cell_spans,
                RasterFontFamily::Serif,
                cell_fs,
                N950,
                false,
                false,
                hidelinks,
                ctx.search,
            );
            let cx = x + c_i as f32 * col_w;
            let cell_end = emit_wrapped_lines(
                &runs,
                cx + cell_px,
                cy + cell_py,
                (col_w - cell_px * 2.0).max(12.0),
                cell_fs,
                1.25,
                align,
                ctx.measurer,
                cmds,
            );
            row_bottom = row_bottom.max(cell_end + cell_py);
        }
        if has_vertical_borders {
            for c_i in 0..=col_count {
                let vx = x + c_i as f32 * col_w;
                cmds.push(PageDrawCmd::VLine {
                    x: vx,
                    y0: cy,
                    y1: row_bottom,
                    thickness: 1.0,
                    rgb: N950,
                });
            }
        }
        if row.bottom_rule {
            cmds.push(PageDrawCmd::HLine {
                x0: x,
                x1: x + avail_w,
                y: row_bottom,
                thickness: 1.0,
                rgb: N950,
            });
        }
        cy = row_bottom;
    }

    cy + 4.0 * scale
}

fn fill_bgra_rect(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    rgb: u32,
) {
    let cx0 = x0.max(0) as usize;
    let cy0 = y0.max(0) as usize;
    let cx1 = (x1.max(0) as usize).min(buf_w);
    let cy1 = (y1.max(0) as usize).min(buf_h);
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let b = (rgb & 0xff) as u8;
    let g = ((rgb >> 8) & 0xff) as u8;
    let r = ((rgb >> 16) & 0xff) as u8;
    let px = [b, g, r, 255u8];
    for y in cy0..cy1 {
        let row = &mut buf[y * buf_w * 4..(y + 1) * buf_w * 4];
        for x in cx0..cx1 {
            row[x * 4..x * 4 + 4].copy_from_slice(&px);
        }
    }
}

fn stroke_bgra_rect(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    rgb: u32,
    thickness: i32,
) {
    let t = thickness.max(1);
    fill_bgra_rect(buf, buf_w, buf_h, x0, y0, x1, y0 + t, rgb);
    fill_bgra_rect(buf, buf_w, buf_h, x0, y1 - t, x1, y1, rgb);
    fill_bgra_rect(buf, buf_w, buf_h, x0, y0, x0 + t, y1, rgb);
    fill_bgra_rect(buf, buf_w, buf_h, x1 - t, y0, x1, y1, rgb);
}

fn blit_rgba_image_into_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    dx: i32,
    dy: i32,
    dw: u32,
    dh: u32,
    src: &RgbaImage,
) {
    if dw == 0 || dh == 0 {
        return;
    }
    let resized = image::imageops::resize(src, dw, dh, image::imageops::FilterType::Triangle);
    for sy in 0..dh as i32 {
        let py = dy + sy;
        if py < 0 || py >= buf_h as i32 {
            continue;
        }
        for sx in 0..dw as i32 {
            let px = dx + sx;
            if px < 0 || px >= buf_w as i32 {
                continue;
            }
            let sp = resized.get_pixel(sx as u32, sy as u32).0;
            let a = sp[3] as f32 / 255.0;
            let di = (py as usize * buf_w + px as usize) * 4;
            if a >= 0.999 {
                buf[di] = sp[2];
                buf[di + 1] = sp[1];
                buf[di + 2] = sp[0];
                buf[di + 3] = 255;
            } else if a > 0.004 {
                let inv = 1.0 - a;
                buf[di] = (buf[di] as f32 * inv + sp[2] as f32 * a).round() as u8;
                buf[di + 1] = (buf[di + 1] as f32 * inv + sp[1] as f32 * a).round() as u8;
                buf[di + 2] = (buf[di + 2] as f32 * inv + sp[0] as f32 * a).round() as u8;
                buf[di + 3] = 255;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_page_bgra(
    sharp_w: usize,
    sharp_h: usize,
    canon_w: f32,
    canon_paper_h: f32,
    footer_label: Option<&str>,
    cmds: &[PageDrawCmd],
    zoom_ratio: f32,
    supersample: f32,
) -> (Vec<u8>, Option<Vec<RenderedTextLine>>) {
    let paint_ss = zoom_ratio * supersample;
    let mut buf = vec![0u8; sharp_w * sharp_h * 4];
    fill_bgra_rect(
        &mut buf,
        sharp_w,
        sharp_h,
        0,
        0,
        sharp_w as i32,
        sharp_h as i32,
        BG_PREVIEW_SURROUND,
    );

    let sheet_w_px = (canon_w * paint_ss).round() as i32;
    let sheet_h_px = (canon_paper_h * paint_ss).round() as i32;
    fill_bgra_rect(&mut buf, sharp_w, sharp_h, 0, 0, sheet_w_px, sheet_h_px, N50);

    for cmd in cmds {
        match cmd {
            PageDrawCmd::FillRect { x, y, w, h, rgb } => {
                fill_bgra_rect(
                    &mut buf,
                    sharp_w,
                    sharp_h,
                    (*x * paint_ss).round() as i32,
                    (*y * paint_ss).round() as i32,
                    ((*x + *w) * paint_ss).round() as i32,
                    ((*y + *h) * paint_ss).round() as i32,
                    *rgb,
                );
            }
            PageDrawCmd::StrokeRect {
                x,
                y,
                w,
                h,
                rgb,
                thickness,
            } => {
                stroke_bgra_rect(
                    &mut buf,
                    sharp_w,
                    sharp_h,
                    (*x * paint_ss).round() as i32,
                    (*y * paint_ss).round() as i32,
                    ((*x + *w) * paint_ss).round() as i32,
                    ((*y + *h) * paint_ss).round() as i32,
                    *rgb,
                    (*thickness * paint_ss).round() as i32,
                );
            }
            PageDrawCmd::HLine {
                x0,
                x1,
                y,
                thickness,
                rgb,
            } => {
                let py = (*y * paint_ss).round() as i32;
                let th = (*thickness * paint_ss).round().max(1.0) as i32;
                fill_bgra_rect(
                    &mut buf,
                    sharp_w,
                    sharp_h,
                    (*x0 * paint_ss).round() as i32,
                    py,
                    (*x1 * paint_ss).round() as i32,
                    py + th,
                    *rgb,
                );
            }
            PageDrawCmd::VLine {
                x,
                y0,
                y1,
                thickness,
                rgb,
            } => {
                let px = (*x * paint_ss).round() as i32;
                let th = (*thickness * paint_ss).round().max(1.0) as i32;
                fill_bgra_rect(
                    &mut buf,
                    sharp_w,
                    sharp_h,
                    px,
                    (*y0 * paint_ss).round() as i32,
                    px + th,
                    (*y1 * paint_ss).round() as i32,
                    *rgb,
                );
            }
            PageDrawCmd::Image { x, y, w, h, rgba } => {
                blit_rgba_image_into_bgra(
                    &mut buf,
                    sharp_w,
                    sharp_h,
                    (*x * paint_ss).round() as i32,
                    (*y * paint_ss).round() as i32,
                    (*w * paint_ss).round().max(1.0) as u32,
                    (*h * paint_ss).round().max(1.0) as u32,
                    rgba,
                );
            }
            PageDrawCmd::TextLine { .. } => {}
        }
    }

    #[cfg(target_os = "windows")]
    let painted_text_lines = win32_raster::paint_text_lines_into_bgra(
        &mut buf,
        sharp_w,
        sharp_h,
        canon_w,
        canon_paper_h,
        footer_label,
        cmds,
        zoom_ratio,
        supersample,
    );
    #[cfg(not(target_os = "windows"))]
    let painted_text_lines: Option<Vec<RenderedTextLine>> = {
        let _ = (canon_w, canon_paper_h, footer_label, zoom_ratio, supersample);
        None
    };

    // Ensure opaque alpha across the entire rendered page tile
    for px in buf.chunks_exact_mut(4) {
        px[3] = 255;
    }
    (buf, painted_text_lines)
}

#[allow(dead_code)]
fn build_rendered_text_lines(
    cmds: &[PageDrawCmd],
    measurer: &mut FontMeasurer,
    zoom_ratio: f32,
) -> Vec<RenderedTextLine> {
    let mut out = Vec::new();
    for cmd in cmds {
        let PageDrawCmd::TextLine { x, y, runs } = cmd else {
            continue;
        };
        let mut text = String::new();
        let mut char_x = vec![*x * zoom_ratio];
        let mut char_bytes = vec![0usize];
        let mut cur_x = *x;
        let mut max_fs = 0.0f32;

        for run in runs {
            if run.text.is_empty() {
                continue;
            }
            max_fs = max_fs.max(run.font_size);
            let run_w = measurer.measure_width(
                &run.text,
                run.font_family,
                run.font_size,
                run.bold,
                run.italic,
            );
            let mut raw_chars: Vec<(char, f32)> = Vec::with_capacity(run.text.len());
            let mut raw_sum = 0.0f32;
            for ch in run.text.chars() {
                let norm_ch = if ch == '\u{00A0}' { ' ' } else { ch };
                let cw = measurer.measure_char_width(
                    norm_ch,
                    run.font_family,
                    run.font_size,
                    run.bold,
                    run.italic,
                );
                raw_sum += cw;
                raw_chars.push((norm_ch, cw));
            }
            let scale_w = if raw_sum > 0.001 {
                run_w / raw_sum
            } else {
                1.0
            };
            for (ch, cw) in raw_chars {
                text.push(ch);
                cur_x += cw * scale_w;
                char_x.push(cur_x * zoom_ratio);
                char_bytes.push(text.len());
            }
        }

        if text.is_empty() || max_fs <= 0.0 {
            continue;
        }
        let h = max_fs * zoom_ratio * 1.28;
        let w = ((cur_x - *x) * zoom_ratio).max(0.0);
        out.push(RenderedTextLine {
            x: *x * zoom_ratio,
            y: *y * zoom_ratio,
            w,
            h,
            font_size: max_fs * zoom_ratio,
            text,
            char_x,
            char_bytes,
        });
    }
    out
}

#[cfg(target_os = "windows")]
type FontMeasurer = win32_raster::Win32FontMeasurer;

#[cfg(not(target_os = "windows"))]
struct FontMeasurer {
    char_widths: HashMap<(RasterFontFamily, u32, bool, bool, char), f32>,
}

#[cfg(not(target_os = "windows"))]
impl FontMeasurer {
    fn new() -> Self {
        Self {
            char_widths: HashMap::new(),
        }
    }
    fn measure_width(
        &mut self,
        text: &str,
        font_family: RasterFontFamily,
        font_size: f32,
        bold: bool,
        _italic: bool,
    ) -> f32 {
        let factor = match font_family {
            RasterFontFamily::Mono => 0.60,
            RasterFontFamily::Serif => {
                if bold {
                    0.50
                } else {
                    0.46
                }
            }
            RasterFontFamily::Sans => 0.48,
        };
        text.chars().count() as f32 * font_size * factor
    }
    fn measure_char_width(
        &mut self,
        ch: char,
        font_family: RasterFontFamily,
        font_size: f32,
        bold: bool,
        italic: bool,
    ) -> f32 {
        let key = (font_family, font_size.to_bits(), bold, italic, ch);
        if let Some(&w) = self.char_widths.get(&key) {
            return w;
        }
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let w = self.measure_width(s, font_family, font_size, bold, italic);
        self.char_widths.insert(key, w);
        w
    }
}

#[cfg(target_os = "windows")]
mod win32_raster {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr::null_mut;

    use super::{PageDrawCmd, RasterFontFamily, RenderedTextLine};
    use crate::ui::theme::N450;

    type Hdc = *mut c_void;
    type Hbitmap = *mut c_void;
    type Hfont = *mut c_void;
    type Hgdiobj = *mut c_void;

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const TRANSPARENT: i32 = 1;
    const FW_NORMAL: i32 = 400;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: u32 = 1;
    const OUT_DEFAULT_PRECIS: u32 = 0;
    const CLIP_DEFAULT_PRECIS: u32 = 0;
    const CLEARTYPE_QUALITY: u32 = 5;
    const ANTIALIASED_QUALITY: u32 = 4;
    const DEFAULT_PITCH: u32 = 0;
    const DT_CENTER: u32 = 0x0001;
    const DT_NOPREFIX: u32 = 0x0800;

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn CreateDIBSection(
            hdc: Hdc,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> Hbitmap;
        fn SelectObject(hdc: Hdc, h: Hgdiobj) -> Hgdiobj;
        fn DeleteObject(ho: Hgdiobj) -> i32;
        fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
        fn SetTextColor(hdc: Hdc, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> Hfont;
        fn GetTextExtentPoint32W(
            hdc: Hdc,
            lp_string: *const u16,
            c: i32,
            psize: *mut Size,
        ) -> i32;
        fn GetTextExtentExPointW(
            hdc: Hdc,
            lpsz_string: *const u16,
            cch_string: i32,
            n_max_extent: i32,
            lpn_fit: *mut i32,
            lpn_dx: *mut i32,
            lp_size: *mut Size,
        ) -> i32;
        fn TextOutW(hdc: Hdc, x: i32, y: i32, lp_string: *const u16, c: i32) -> i32;
        fn GdiFlush() -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn DrawTextW(
            hdc: Hdc,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
    }

    fn rgb_to_colorref(rgb: u32) -> u32 {
        let r = (rgb >> 16) & 0xff;
        let g = (rgb >> 8) & 0xff;
        let b = rgb & 0xff;
        r | (g << 8) | (b << 16)
    }

    fn font_face_utf16(family: RasterFontFamily) -> &'static [u16] {
        const GEORGIA: &[u16] = &[71, 101, 111, 114, 103, 105, 97, 0];
        const CONSOLAS: &[u16] = &[67, 111, 110, 115, 111, 108, 97, 115, 0];
        const SEGOE_UI: &[u16] = &[83, 101, 103, 111, 101, 32, 85, 73, 0];
        match family {
            RasterFontFamily::Serif => GEORGIA,
            RasterFontFamily::Mono => CONSOLAS,
            RasterFontFamily::Sans => SEGOE_UI,
        }
    }

    struct FontCache {
        fonts: HashMap<(RasterFontFamily, i32, bool, bool), Hfont>,
    }

    impl FontCache {
        fn new() -> Self {
            Self {
                fonts: HashMap::new(),
            }
        }

        fn get_or_create(
            &mut self,
            family: RasterFontFamily,
            px_height: i32,
            bold: bool,
            italic: bool,
            quality: u32,
        ) -> Hfont {
            let key = (family, px_height, bold, italic);
            if let Some(&hf) = self.fonts.get(&key) {
                return hf;
            }
            let face = font_face_utf16(family);
            let hf = unsafe {
                CreateFontW(
                    -px_height.max(4),
                    0,
                    0,
                    0,
                    if bold { FW_BOLD } else { FW_NORMAL },
                    u32::from(italic),
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    quality,
                    DEFAULT_PITCH,
                    face.as_ptr(),
                )
            };
            self.fonts.insert(key, hf);
            hf
        }
    }

    impl Drop for FontCache {
        fn drop(&mut self) {
            for (_, hf) in self.fonts.drain() {
                if !hf.is_null() {
                    unsafe {
                        DeleteObject(hf);
                    }
                }
            }
        }
    }

    pub struct Win32FontMeasurer {
        hdc: Hdc,
        cache: FontCache,
        #[allow(dead_code)]
        char_widths: HashMap<(RasterFontFamily, i32, bool, bool, char), f32>,
    }

    impl Win32FontMeasurer {
        pub fn new() -> Self {
            let hdc = unsafe { CreateCompatibleDC(null_mut()) };
            Self {
                hdc,
                cache: FontCache::new(),
                char_widths: HashMap::new(),
            }
        }

        #[allow(dead_code)]
        pub fn measure_char_width(
            &mut self,
            ch: char,
            font_family: RasterFontFamily,
            font_size: f32,
            bold: bool,
            italic: bool,
        ) -> f32 {
            let ch = if ch == '\u{00A0}' { ' ' } else { ch };
            let measure_scale = 4.0f32;
            let px_h = (font_size * measure_scale).round().max(8.0) as i32;
            let key = (font_family, px_h, bold, italic, ch);
            if let Some(&w) = self.char_widths.get(&key) {
                return w;
            }
            if self.hdc.is_null() {
                return font_size * 0.48;
            }
            let hf = self
                .cache
                .get_or_create(font_family, px_h, bold, italic, ANTIALIASED_QUALITY);
            if hf.is_null() {
                return font_size * 0.48;
            }
            let mut u16_buf = [0u16; 2];
            let utf16 = ch.encode_utf16(&mut u16_buf);
            let mut sz = Size { cx: 0, cy: 0 };
            unsafe {
                let old = SelectObject(self.hdc, hf);
                GetTextExtentPoint32W(self.hdc, utf16.as_ptr(), utf16.len() as i32, &mut sz);
                SelectObject(self.hdc, old);
            }
            let w = (sz.cx as f32) / measure_scale;
            self.char_widths.insert(key, w);
            w
        }

        pub fn measure_width(
            &mut self,
            text: &str,
            font_family: RasterFontFamily,
            font_size: f32,
            bold: bool,
            italic: bool,
        ) -> f32 {
            if text.is_empty() {
                return 0.0;
            }
            if self.hdc.is_null() {
                return text.chars().count() as f32 * font_size * 0.48;
            }
            // Measure at 4x scale for subpixel precision
            let measure_scale = 4.0f32;
            let px_h = (font_size * measure_scale).round().max(8.0) as i32;
            let hf = self
                .cache
                .get_or_create(font_family, px_h, bold, italic, ANTIALIASED_QUALITY);
            if hf.is_null() {
                return text.chars().count() as f32 * font_size * 0.48;
            }
            let norm;
            let measure_text = if text.contains('\u{00A0}') {
                norm = text.replace('\u{00A0}', " ");
                norm.as_str()
            } else {
                text
            };
            let utf16: Vec<u16> = measure_text.encode_utf16().collect();
            let mut sz = Size { cx: 0, cy: 0 };
            unsafe {
                let old = SelectObject(self.hdc, hf);
                GetTextExtentPoint32W(self.hdc, utf16.as_ptr(), utf16.len() as i32, &mut sz);
                SelectObject(self.hdc, old);
            }
            (sz.cx as f32) / measure_scale
        }
    }

    impl Drop for Win32FontMeasurer {
        fn drop(&mut self) {
            if !self.hdc.is_null() {
                unsafe {
                    DeleteDC(self.hdc);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_text_lines_into_bgra(
        buf: &mut [u8],
        w: usize,
        h: usize,
        canon_w: f32,
        canon_paper_h: f32,
        footer_label: Option<&str>,
        cmds: &[PageDrawCmd],
        zoom_ratio: f32,
        supersample: f32,
    ) -> Option<Vec<RenderedTextLine>> {
        let paint_ss = zoom_ratio * supersample;
        let has_text = footer_label.is_some()
            || cmds
                .iter()
                .any(|c| matches!(c, PageDrawCmd::TextLine { .. }));
        if !has_text || w == 0 || h == 0 {
            return Some(Vec::new());
        }

        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
            }

            let bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                    bi_width: w as i32,
                    bi_height: -(h as i32),
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: BI_RGB,
                    bi_size_image: 0,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                },
                bmi_colors: [0],
            };

            let mut bits: *mut c_void = null_mut();
            let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(hdc);
                return None;
            }

            let old_bmp = SelectObject(hdc, hbmp);
            let dib_slice = std::slice::from_raw_parts_mut(bits as *mut u8, buf.len());
            dib_slice.copy_from_slice(buf);

            SetBkMode(hdc, TRANSPARENT);
            let mut font_cache = FontCache::new();
            let mut rendered_lines = Vec::new();

            for cmd in cmds {
                let PageDrawCmd::TextLine { x, y, runs } = cmd else {
                    continue;
                };
                let mut cur_x = (*x * paint_ss).round() as i32;
                let line_start_logical = (cur_x as f32) / supersample;
                let line_y = (*y * paint_ss).round() as i32;
                let mut line_text = String::new();
                let mut char_x = vec![line_start_logical];
                let mut char_bytes = vec![0usize];
                let mut max_fs = 0.0f32;

                for run in runs {
                    if run.text.is_empty() {
                        continue;
                    }
                    max_fs = max_fs.max(run.font_size);
                    let px_h = (run.font_size * paint_ss).round().max(6.0) as i32;
                    let hf = font_cache.get_or_create(
                        run.font_family,
                        px_h,
                        run.bold,
                        run.italic,
                        CLEARTYPE_QUALITY,
                    );
                    if hf.is_null() {
                        continue;
                    }
                    let old_font = SelectObject(hdc, hf);
                    let norm;
                    let draw_text = if run.text.contains('\u{00A0}') {
                        norm = run.text.replace('\u{00A0}', " ");
                        norm.as_str()
                    } else {
                        run.text.as_str()
                    };
                    let utf16: Vec<u16> = draw_text.encode_utf16().collect();
                    let mut sz = Size { cx: 0, cy: 0 };
                    let mut dx_buf = vec![0i32; utf16.len()];
                    let got_extents = if utf16.is_empty() {
                        false
                    } else {
                        GetTextExtentExPointW(
                            hdc,
                            utf16.as_ptr(),
                            utf16.len() as i32,
                            i32::MAX,
                            null_mut(),
                            dx_buf.as_mut_ptr(),
                            &mut sz,
                        ) != 0
                    };
                    if !got_extents && !utf16.is_empty() {
                        GetTextExtentPoint32W(hdc, utf16.as_ptr(), utf16.len() as i32, &mut sz);
                    }

                    if let Some(bg) = run.bg_rgb {
                        super::fill_bgra_rect(
                            dib_slice,
                            w,
                            h,
                            cur_x - 2,
                            line_y,
                            cur_x + sz.cx + 2,
                            line_y + (run.font_size * paint_ss * 1.2).round() as i32,
                            bg,
                        );
                    }

                    SetTextColor(hdc, rgb_to_colorref(run.rgb));
                    TextOutW(hdc, cur_x, line_y, utf16.as_ptr(), utf16.len() as i32);

                    if run.underline {
                        let uy = line_y + (run.font_size * paint_ss * 1.05).round() as i32;
                        super::fill_bgra_rect(
                            dib_slice,
                            w,
                            h,
                            cur_x,
                            uy,
                            cur_x + sz.cx,
                            uy + paint_ss.round().max(1.0) as i32,
                            run.rgb,
                        );
                    }
                    if run.strike {
                        let sy = line_y + (run.font_size * paint_ss * 0.58).round() as i32;
                        super::fill_bgra_rect(
                            dib_slice,
                            w,
                            h,
                            cur_x,
                            sy,
                            cur_x + sz.cx,
                            sy + paint_ss.round().max(1.0) as i32,
                            run.rgb,
                        );
                    }

                    SelectObject(hdc, old_font);

                    let total_u16 = utf16.len().max(1);
                    let mut utf16_end = 0usize;
                    for ch in draw_text.chars() {
                        utf16_end += ch.len_utf16();
                        let dx_px = if got_extents {
                            dx_buf[utf16_end.saturating_sub(1).min(dx_buf.len() - 1)]
                        } else {
                            ((sz.cx as f32) * (utf16_end as f32 / total_u16 as f32)).round() as i32
                        };
                        line_text.push(ch);
                        char_x.push((cur_x + dx_px) as f32 / supersample);
                        char_bytes.push(line_text.len());
                    }

                    cur_x += sz.cx;
                }

                if !line_text.is_empty() && max_fs > 0.0 {
                    let logical_w = ((cur_x as f32) / supersample - line_start_logical).max(0.0);
                    rendered_lines.push(RenderedTextLine {
                        x: line_start_logical,
                        y: *y * zoom_ratio,
                        w: logical_w,
                        h: max_fs * zoom_ratio * 1.28,
                        font_size: max_fs * zoom_ratio,
                        text: line_text,
                        char_x,
                        char_bytes,
                    });
                }
            }

            if let Some(label) = footer_label {
                let px_h = (11.0 * paint_ss).round().max(6.0) as i32;
                let hf = font_cache.get_or_create(
                    RasterFontFamily::Sans,
                    px_h,
                    false,
                    false,
                    CLEARTYPE_QUALITY,
                );
                if !hf.is_null() {
                    let old_font = SelectObject(hdc, hf);
                    SetTextColor(hdc, rgb_to_colorref(N450));
                    let mut rect = Rect {
                        left: 0,
                        top: ((canon_paper_h + 6.0) * paint_ss).round() as i32,
                        right: (canon_w * paint_ss).round() as i32,
                        bottom: ((canon_paper_h + 24.0) * paint_ss).round() as i32,
                    };
                    let utf16: Vec<u16> = label.encode_utf16().collect();
                    DrawTextW(
                        hdc,
                        utf16.as_ptr(),
                        utf16.len() as i32,
                        &mut rect,
                        DT_CENTER | DT_NOPREFIX,
                    );
                    SelectObject(hdc, old_font);
                }
            }

            GdiFlush();
            buf.copy_from_slice(dib_slice);
            SelectObject(hdc, old_bmp);
            DeleteObject(hbmp);
            DeleteDC(hdc);
            Some(rendered_lines)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::blur::{PagePlacement, composite_progressive_blur_strip};
    use crate::latex::compiler::compile_project;
    use crate::models::TexEngine;

    #[test]
    fn render_document_snapshot_produces_hidpi_page_and_pyramid() {
        let tex = r"\documentclass{article}
\begin{document}
\section{Summary}
Hello world from \textbf{Prism} local preview!
\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let pages = vec![compile.doc.blocks.clone()];
        let snap = render_document_snapshot(Path::new("."), &compile, &pages, key, &cfg);
        assert_eq!(snap.pages.len(), 1);
        let p0 = snap.page(0).unwrap();
        assert_eq!(p0.logical_w, 512.0);
        assert!(p0.logical_h > 600.0);
        assert_eq!(p0.blur_pyramid.as_ref().unwrap().content_w, 512);
        assert_eq!(p0.blur_pyramid.as_ref().unwrap().levels.len(), cfg.pyramid_levels);
    }

    #[test]
    fn preview_render_cache_stores_multiple_zooms_and_finds_closest_fallback() {
        let tex = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let pages = vec![compile.doc.blocks.clone()];
        let mut cache = PreviewRenderCache::new();

        for w in [384u32, 512u32, 768u32] {
            let key = PreviewZoomKey {
                compile_revision: 1,
                page_size: PageSize::Letter,
                rotation_deg: 0,
                preview_layout: PreviewLayout::Segmented,
                paper_w_bucket: w,
                search_query: String::new(),
                search_match_idx: 0,
                highlighted_heading: None,
                blur_config_hash: cfg.config_hash(),
            };
            let snap = Arc::new(render_document_snapshot(
                Path::new("."),
                &compile,
                &pages,
                key,
                &cfg,
            ));
            cache.insert(snap);
        }

        let desired = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 544,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let best = cache.find_best_for_display(&desired).unwrap();
        assert_eq!(best.key.paper_w_bucket, 512);
    }

    #[test]
    fn composite_blur_from_rendered_page_is_smooth_and_progressive() {
        let tex = "\\documentclass{article}\n\\begin{document}\n\\section{Test}\nSome crisp text on page one.\n\\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 400,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap = render_document_snapshot(
            Path::new("."),
            &compile,
            &[compile.doc.blocks.clone()],
            key,
            &cfg,
        );
        let pyramids: Vec<&GaussianPyramid> = snap
            .pages
            .iter()
            .flatten()
            .map(|p| p.blur_pyramid.as_deref().unwrap())
            .collect();
        let placements = [PagePlacement {
            page_index: 0,
            bounds: [16.0, 20.0, snap.page(0).unwrap().logical_w, snap.page(0).unwrap().logical_h],
        }];
        let (ow, oh, strip) = composite_progressive_blur_strip(
            [0.0, 200.0, 432.0, cfg.height_px],
            &placements,
            &pyramids,
            BG_PREVIEW_SURROUND,
            &cfg,
        );
        assert_eq!(ow, 432);
        assert_eq!(oh, cfg.height_px as usize);
        assert_eq!(strip[3], 0);
        assert_eq!(strip[(oh - 1) * ow * 4 + 3], 255);
    }

    #[test]
    fn huge_smallcaps_title_is_not_double_scaled_or_overlapping() {
        let tex = r"\documentclass{article}
\begin{document}
\begin{center}
{\Huge \scshape Satwik Kumar Panda} \\ \vspace{4pt}
\small Bhubaneswar, Odisha, India
\end{center}
\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let mut measurer = FontMeasurer::new();
        let mut image_cache = HashMap::new();
        let mut search = SearchRasterState {
            query_lower: String::new(),
            active_idx: 0,
            seen: 0,
        };
        let mut ctx = PageLayoutCtx {
            project_dir: Path::new("."),
            doc_style: &compile.doc.style,
            existing_images: &compile.existing_images,
            highlighted_heading: None,
            search: &mut search,
            measurer: &mut measurer,
            image_cache: &mut image_cache,
        };
        let mut cmds = Vec::new();
        let _ = layout_doc_block(
            &mut ctx,
            &compile.doc.blocks[0],
            45.0,
            45.0,
            422.0,
            1.0,
            false,
            false,
            0,
            &mut cmds,
        );

        let text_lines: Vec<(f32, &Vec<StyledSpanRun>)> = cmds
            .iter()
            .filter_map(|c| match c {
                PageDrawCmd::TextLine { y, runs, .. } => Some((*y, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(text_lines.len(), 2, "title should stay on 1 line above subtitle: {:?}", text_lines);
        let title_fs = text_lines[0].1[0].font_size;
        assert!(title_fs <= 25.0, "Huge title must be single-scaled (~21px), got {title_fs}");
        assert!(
            text_lines[1].0 >= text_lines[0].0 + title_fs * 1.25,
            "subtitle y={} must clear title y={} + fs={title_fs}",
            text_lines[1].0,
            text_lines[0].0
        );

        // Verify borderless rendered sheet edge pixels are pure white (N50)
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap = render_document_snapshot(
            Path::new("."),
            &compile,
            &[compile.doc.blocks.clone()],
            key,
            &cfg,
        );
        let top_left = snap.page(0).unwrap().sharp_image.as_bytes(0).unwrap();
        assert_eq!(&top_left[0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn incremental_render_reuses_unchanged_pages_and_defers_pyramids_safely() {
        let make_doc = |p1_word: &str| {
            let mut tex = format!(
                "\\documentclass{{article}}\n\\begin{{document}}\n\\section{{First}}\nHello {p1_word}.\n\\begin{{itemize}}\n"
            );
            for i in 0..55 {
                tex.push_str(&format!(
                    "\\item Entry {i}: Sample line to force pagination onto a second page reliably.\n"
                ));
            }
            tex.push_str("\\end{itemize}\n\\end{document}");
            compile_project(
                Path::new("."),
                "main.tex",
                &tex,
                &["main.tex".to_string()],
                TexEngine::PdfLaTeX,
                false,
            )
        };

        let comp1 = make_doc("alpha");
        let pages1 = crate::components::pdf_preview::paginate_blocks(
            &comp1.doc.blocks,
            &comp1.doc.style,
            PageSize::Letter,
            0,
        );
        assert!(pages1.len() >= 2, "expected >=2 pages, got {}", pages1.len());

        let cfg = ProgressiveBlurConfig::default();
        let key1 = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap1 = Arc::new(render_document_snapshot_incremental(
            Path::new("."),
            &comp1,
            &pages1,
            key1.clone(),
            &cfg,
            None,
            true,
        ));
        assert!(snap1.pages.iter().flatten().all(|p| p.blur_pyramid.is_some()));

        let comp2 = make_doc("beta");
        let pages2 = crate::components::pdf_preview::paginate_blocks(
            &comp2.doc.blocks,
            &comp2.doc.style,
            PageSize::Letter,
            0,
        );
        assert_eq!(pages1.len(), pages2.len());

        let mut key2 = key1.clone();
        key2.compile_revision = 2;
        let snap2 = Arc::new(render_document_snapshot_incremental(
            Path::new("."),
            &comp2,
            &pages2,
            key2,
            &cfg,
            Some(&snap1),
            false,
        ));

        // Page 1 changed -> re-rendered with blur_pyramid deferred (None)
        assert!(!Arc::ptr_eq(snap1.page(0).unwrap(), snap2.page(0).unwrap()));
        assert!(snap2.page(0).unwrap().blur_pyramid.is_none());
        // Last page unchanged -> exact Arc reused (0ms, pyramid preserved)
        let last = snap1.pages.len() - 1;
        assert!(Arc::ptr_eq(snap1.page(last).unwrap(), snap2.page(last).unwrap()));

        // Idle upgrade builds missing pyramids while preserving sharp_image Arc (no GPU re-upload)
        let snap2_upgraded = Arc::new(upgrade_snapshot_pyramids(&snap2, &cfg));
        assert!(snap2_upgraded.page(0).unwrap().blur_pyramid.is_some());
        assert!(Arc::ptr_eq(
            &snap2.page(0).unwrap().sharp_image,
            &snap2_upgraded.page(0).unwrap().sharp_image
        ));

        // Cache eviction must NOT enqueue sharp_images still referenced by remaining snapshots
        let mut cache = PreviewRenderCache::new();
        cache.insert(snap1.clone());
        cache.insert(snap2_upgraded.clone());
        // Insert rev=4 to evict stale rev=1 (`snap1`), while `snap2_upgraded` (rev=2) stays?
        // Actually rev=4 makes rev=2 stale too (`4 - 2 > 1`), so test rev=3 keeping rev=2 alive.
        let mut key3 = snap2.key.clone();
        key3.compile_revision = 3;
        let snap3 = Arc::new(render_document_snapshot_incremental(
            Path::new("."),
            &comp2,
            &pages2,
            key3,
            &cfg,
            Some(&snap2_upgraded),
            true,
        ));
        let shared_last_img = snap2_upgraded.page(last).unwrap().sharp_image.clone();
        cache.insert(snap3);
        assert!(
            cache
                .pending_drop
                .iter()
                .all(|img| !Arc::ptr_eq(img, &shared_last_img)),
            "must not drop GPU image still reused by active snapshot"
        );
    }

    #[test]
    fn rendered_page_text_geometry_supports_hit_test_word_and_selection() {
        let tex = r"\documentclass{article}
\begin{document}
\section{Overview}
Hello Prism world from local editor.
Second line of text here.
\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap = render_document_snapshot(
            Path::new("."),
            &compile,
            &[compile.doc.blocks.clone()],
            key,
            &cfg,
        );
        let page = snap.page(0).unwrap();
        assert!(page.text_lines.len() >= 2);
        let body_idx = page
            .text_lines
            .iter()
            .position(|l| l.text.contains("Prism"))
            .expect("should have body line containing Prism");
        let line = &page.text_lines[body_idx];
        assert_eq!(line.char_x.len(), line.text.chars().count() + 1);
        assert_eq!(line.char_bytes.len(), line.text.chars().count() + 1);

        let prism_char = line.text.find("Prism").unwrap();
        let probe_x = (line.char_x[prism_char] + line.char_x[prism_char + 2]) * 0.5;
        let probe_y = line.y + line.h * 0.5;
        let hit = page.hit_test_char(probe_x, probe_y).expect("hit_test_char should hit line");
        assert_eq!(hit.0, body_idx);

        let (ws, we) = page.word_range_at(hit.0, hit.1).expect("word_range_at should find Prism");
        assert_eq!(&line.text[line.char_bytes[ws]..line.char_bytes[we]], "Prism");

        let sel = page
            .extract_selection((body_idx, ws), (body_idx, we))
            .expect("extract_selection should succeed");
        assert_eq!(sel.selected_text, "Prism");
        assert!(sel.context_before.contains("Hello"));
        assert!(sel.context_after.contains("world"));
        assert_eq!(sel.rects_logical.len(), 1);
    }

    #[test]
    fn preview_render_cache_clear_queues_pending_drops_and_empties_entries() {
        let tex = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap = Arc::new(render_document_snapshot(
            Path::new("."),
            &compile,
            &[compile.doc.blocks.clone()],
            key.clone(),
            &cfg,
        ));
        let mut cache = PreviewRenderCache::new();
        cache.insert(snap);
        assert!(cache.get(&key).is_some());
        cache.clear();
        assert!(cache.get(&key).is_none());
        assert_eq!(cache.pending_drop.len(), 1);
    }

    #[test]
    fn explicit_escaped_spaces_are_preserved_in_rendered_text_lines() {
        let tex = "\\documentclass{article}\n\\begin{document}\nHello \\ \\ world.\n\\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap = render_document_snapshot(
            Path::new("."),
            &compile,
            &[compile.doc.blocks.clone()],
            key,
            &cfg,
        );
        let has_three_spaces = snap
            .page(0)
            .unwrap()
            .text_lines
            .iter()
            .any(|l| l.text.contains("Hello   world."));
        assert!(
            has_three_spaces,
            "expected explicit spaces to render as three spaces, got: {:?}",
            snap.page(0)
                .unwrap()
                .text_lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn hit_test_at_exact_word_right_edge_includes_last_letter() {
        let tex = "\\documentclass{article}\n\\begin{document}\nHello Prism world.\n\\end{document}";
        let compile = compile_project(
            Path::new("."),
            "main.tex",
            tex,
            &["main.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };
        let snap = render_document_snapshot(
            Path::new("."),
            &compile,
            &[compile.doc.blocks.clone()],
            key,
            &cfg,
        );
        let page = snap.page(0).unwrap();
        let line_idx = page
            .text_lines
            .iter()
            .position(|l| l.text.contains("Prism"))
            .unwrap();
        let line = &page.text_lines[line_idx];
        for pair in line.char_x.windows(2) {
            assert!(pair[1] >= pair[0], "char_x must be monotonic: {:?}", line.char_x);
        }
        let start_c = line.text.find("Prism").unwrap();
        let end_c = start_c + "Prism".len();
        let hit_a = page.hit_test_char(line.char_x[start_c], line.y + line.h * 0.5).unwrap();
        let hit_b = page.hit_test_char(line.char_x[end_c], line.y + line.h * 0.5).unwrap();
        assert_eq!(hit_a, (line_idx, start_c));
        assert_eq!(hit_b, (line_idx, end_c));
        let sel = page.extract_selection(hit_a, hit_b).unwrap();
        assert_eq!(sel.selected_text, "Prism");
    }

    #[test]
    fn layout_is_invariant_across_zoom_levels() {
        let tex = r"\documentclass[10pt,a4paper]{article}
\usepackage[margin=0.6in]{geometry}
\begin{document}
\begin{center}
  {\fontsize{23}{25}\selectfont\bfseries Satwik Kumar Panda}\\[4pt]
  {\small Bhubaneswar, India \; $|$ \; +91 80184 36916}
\end{center}
\section{Professional Summary}
Tech generalist and computer science student with hands-on experience across frontend and backend engineering, mobile and desktop applications, cloud deployment, and CI/CD pipelines across production environments.
\section{Experience}
\textbf{Pangaea (Freelance)}\hfill{\small May 2026 -- Present}
\begin{itemize}
  \item Architected responsive UI/UX design systems and full-stack features across 3 commercial platforms.
  \item Engineered dynamic web interfaces and micro-interactions reducing average page load latency.
\end{itemize}
\end{document}";
        let compile = compile_project(
            Path::new("."),
            "resume.tex",
            tex,
            &["resume.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let cfg = ProgressiveBlurConfig::default();
        let buckets = [256u32, 512, 768, 1024, 1536];
        let mut baseline_texts: Option<Vec<String>> = None;
        let mut baseline_aspect: Option<f32> = None;
        let mut baseline_norm: Option<Vec<(f32, f32, f32)>> = None;

        for bucket in buckets {
            let key = PreviewZoomKey {
                compile_revision: 1,
                page_size: PageSize::A4,
                rotation_deg: 0,
                preview_layout: PreviewLayout::Segmented,
                paper_w_bucket: bucket,
                search_query: String::new(),
                search_match_idx: 0,
                highlighted_heading: None,
                blur_config_hash: cfg.config_hash(),
            };
            let snap = render_document_snapshot_incremental(
                Path::new("."),
                &compile,
                &[compile.doc.blocks.clone()],
                key,
                &cfg,
                None,
                false,
            );
            let p = snap.page(0).unwrap();
            let texts: Vec<String> = p.text_lines.iter().map(|l| l.text.clone()).collect();
            let aspect = p.logical_h / p.logical_w;
            let norm: Vec<(f32, f32, f32)> = p
                .text_lines
                .iter()
                .map(|l| (l.x / p.logical_w, l.y / p.logical_h, l.font_size / p.logical_w))
                .collect();

            if let Some(ref b_texts) = baseline_texts {
                assert_eq!(&texts, b_texts, "line breaks shifted at bucket {bucket}");
                assert!(
                    (aspect - baseline_aspect.unwrap()).abs() < 0.002,
                    "aspect ratio shifted at bucket {bucket}: {aspect} vs {}",
                    baseline_aspect.unwrap()
                );
                for (i, (&(nx, ny, nfs), &(bx, by, bfs))) in
                    norm.iter().zip(baseline_norm.as_ref().unwrap()).enumerate()
                {
                    assert!(
                        (nx - bx).abs() < 0.01 && (ny - by).abs() < 0.01 && (nfs - bfs).abs() < 0.01,
                        "line {i} geometry shifted at bucket {bucket}: ({nx}, {ny}, {nfs}) vs ({bx}, {by}, {bfs})"
                    );
                }
            } else {
                baseline_texts = Some(texts);
                baseline_aspect = Some(aspect);
                baseline_norm = Some(norm);
            }
        }
    }

    #[test]
    fn compute_cull_window_retains_two_pages_before_and_after() {
        assert_eq!(compute_cull_window(0, 0, 200), 0..=2);
        assert_eq!(compute_cull_window(100, 100, 200), 98..=102);
        assert_eq!(compute_cull_window(199, 199, 200), 197..=199);
        assert_eq!(compute_cull_window(0, 1, 2), 0..=1);
    }

    #[test]
    fn windowed_render_on_200_page_example_culls_and_evicts_correctly() {
        let example_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("maths-book-200p.tex");
        let tex = std::fs::read_to_string(&example_path)
            .expect("examples/maths-book-200p.tex should exist");
        let compile = compile_project(
            Path::new("."),
            "maths-book-200p.tex",
            &tex,
            &["maths-book-200p.tex".to_string()],
            TexEngine::PdfLaTeX,
            false,
        );
        let pages = crate::components::pdf_preview::paginate_blocks(
            &compile.doc.blocks,
            &compile.doc.style,
            PageSize::Letter,
            0,
        );
        println!("maths-book-200p.tex paginated to {} pages", pages.len());
        // Clean DocBlock::Diagram cards replace raw TikZ/PGFPlots lines, paginating to ~177 pages.
        assert!(
            pages.len() >= 150,
            "expected >= 150 pages from examples/maths-book-200p.tex, got {}",
            pages.len()
        );

        let cfg = ProgressiveBlurConfig::default();
        let key = PreviewZoomKey {
            compile_revision: 1,
            page_size: PageSize::Letter,
            rotation_deg: 0,
            preview_layout: PreviewLayout::Segmented,
            paper_w_bucket: 512,
            search_query: String::new(),
            search_match_idx: 0,
            highlighted_heading: None,
            blur_config_hash: cfg.config_hash(),
        };

        let win_start = compute_cull_window(0, 0, pages.len());
        let snap1 = Arc::new(render_document_snapshot_windowed(
            Path::new("."),
            &compile,
            &pages,
            key.clone(),
            &cfg,
            None,
            false,
            Some(win_start),
        ));
        assert_eq!(snap1.page_sizes.len(), pages.len());
        assert_eq!(snap1.loaded_count(), 3);
        assert!(snap1.page(0).is_some());
        assert!(snap1.page(2).is_some());
        assert!(snap1.page(3).is_none());

        let mut cache = PreviewRenderCache::new();
        cache.insert(snap1.clone());

        let mid = 100usize.min(pages.len() - 1);
        let win_mid = compute_cull_window(mid, mid, pages.len());
        let snap2 = Arc::new(render_document_snapshot_windowed(
            Path::new("."),
            &compile,
            &pages,
            key,
            &cfg,
            Some(&snap1),
            false,
            Some(win_mid.clone()),
        ));
        assert_eq!(snap2.loaded_count(), win_mid.end() - win_mid.start() + 1);
        assert!(snap2.page(0).is_none());
        assert!(snap2.page(mid).is_some());

        cache.insert(snap2);
        assert_eq!(
            cache.pending_drop.len(),
            3,
            "evicted pages 0..=2 should be queued for GPU drop"
        );
    }
}
