use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use gpui::{App, RenderImage, Window};
#[cfg(target_os = "windows")]
use image::{Frame, RgbaImage};

use crate::render::blur::{BlurEdge, ProgressiveBlurConfig};
#[cfg(target_os = "windows")]
use crate::render::blur::apply_progressive_gaussian_blur;

/// Describes a single visual editor row to be rasterized into the progressive blur strip.
#[derive(Debug, Clone)]
pub struct EditorBlurRow<'a> {
    pub display_row_idx: usize,
    /// Row top Y relative to the editor viewport top (may be negative or past `viewport_height` in the blur pad band).
    pub y_px: f32,
    /// Optional 1-based line number rendered right-aligned in the gutter.
    pub line_number: Option<usize>,
    /// Optional gutter diff marker (e.g. `'+'` or `'-'` for inline AI diff rows).
    pub gutter_marker: Option<char>,
    pub is_active: bool,
    /// Optional pre-blended opaque RGB background for the full row (e.g. diff tint).
    pub row_bg_rgb: Option<u32>,
    /// Optional 3px left accent bar RGB for inline AI diff rows.
    pub accent_bar_rgb: Option<u32>,
    /// Visible text slice for this visual row.
    pub text: &'a str,
    /// When `true`, syntax-highlighted text is dimmed toward the row background (removed diff ghost lines).
    pub text_dimmed: bool,
    /// Optional selection range in UTF-8 byte offsets relative to `self.text`.
    pub selection_bytes: Option<Range<usize>>,
    /// Monotonic version or hash for fast cache invalidation.
    pub content_version: u64,
}

/// Geometry and styling metrics describing the editor viewport for blur strip rasterization.
#[derive(Debug, Clone, Copy)]
pub struct EditorBlurMetrics {
    pub viewport_width: f32,
    #[allow(dead_code)]
    pub viewport_height: f32,
    pub line_height: f32,
    pub font_size: f32,
    pub gutter_width: f32,
    pub char_width: f32,
    pub bg_rgb: u32,
    pub scroll_y: f32,
    pub word_wrap: bool,
    pub wrap_cols: usize,
    /// Revision hash covering document contents, selection, active line, diff hunks, and layout metrics.
    pub doc_revision: u64,
}

/// Progressive Gaussian blur preset for the bottom overlay of the code editor.
pub fn editor_bottom_blur_config(height_px: f32) -> ProgressiveBlurConfig {
    ProgressiveBlurConfig {
        enabled: true,
        height_px,
        min_sigma: 0.15,
        max_sigma: 16.0,
        curve_exponent: 1.85,
        box_passes: 3,
        pyramid_levels: 7,
        downsample: 1,
        edge_feather_px: 24.0,
        tint_rgb: 0x000000,
        tint_opacity: 0.12,
        edge: BlurEdge::Bottom,
    }
}

/// Scroll-gated progressive Gaussian blur preset for the top edge of the code editor.
///
/// Returns `None` when `scroll_y <= 0.5`, then smoothly ramps blur strength and tint
/// across the first 28px of scrolling.
pub fn editor_top_blur_config(scroll_y: f32) -> Option<ProgressiveBlurConfig> {
    if scroll_y <= 0.5 {
        return None;
    }
    let factor = ((scroll_y - 0.5) / 27.5).clamp(0.0, 1.0);
    Some(ProgressiveBlurConfig {
        enabled: true,
        height_px: 56.0,
        min_sigma: 0.15,
        max_sigma: 8.5 * factor,
        curve_exponent: 1.75,
        box_passes: 3,
        pyramid_levels: 5,
        downsample: 1,
        edge_feather_px: 14.0,
        tint_rgb: 0x000000,
        tint_opacity: 0.12 * factor,
        edge: BlurEdge::Top,
    })
}

/// Alpha-blends foreground `fg` (`0xRRGGBB`) over opaque background `bg` (`0xRRGGBB`).
#[inline]
pub fn blend_rgb(bg: u32, fg: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let bg_r = ((bg >> 16) & 0xff) as f32;
    let bg_g = ((bg >> 8) & 0xff) as f32;
    let bg_b = (bg & 0xff) as f32;
    let fg_r = ((fg >> 16) & 0xff) as f32;
    let fg_g = ((fg >> 8) & 0xff) as f32;
    let fg_b = (fg & 0xff) as f32;
    let r = (bg_r * inv + fg_r * a).round().clamp(0.0, 255.0) as u32;
    let g = (bg_g * inv + fg_g * a).round().clamp(0.0, 255.0) as u32;
    let b = (bg_b * inv + fg_b * a).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | b
}

#[inline]
fn strip_pad_rows(config: &ProgressiveBlurConfig) -> usize {
    let ds = config.downsample.max(1) as f32;
    ((config.max_sigma * 2.5) / ds).ceil().clamp(8.0, 48.0) as usize
}

#[inline]
fn strip_dimensions(
    config: &ProgressiveBlurConfig,
    viewport_width: f32,
) -> (usize, usize, usize, usize) {
    let ds = config.downsample.max(1) as f32;
    let out_w = (viewport_width / ds).round().max(1.0) as usize;
    let out_h = (config.height_px / ds).round().max(1.0) as usize;
    let pad_rows = strip_pad_rows(config);
    let full_h = out_h + pad_rows * 2;
    (out_w, out_h, pad_rows, full_h)
}

#[inline]
fn row_intersects_band(row_y_px: f32, line_height: f32, band_top: f32, band_bottom: f32) -> bool {
    row_y_px + line_height >= band_top && row_y_px <= band_bottom
}

#[inline]
fn hash_f32_bits(value: f32, hasher: &mut impl Hasher) {
    let bits = if value == 0.0 { 0.0f32.to_bits() } else { value.to_bits() };
    bits.hash(hasher);
}

fn compute_strip_cache_key(
    config: &ProgressiveBlurConfig,
    strip_top_in_viewport: f32,
    metrics: &EditorBlurMetrics,
    rows: &[EditorBlurRow<'_>],
) -> u64 {
    let ds = config.downsample.max(1) as f32;
    let (out_w, out_h, pad_rows, _full_h) = strip_dimensions(config, metrics.viewport_width);
    let pad_logical = pad_rows as f32 * ds;
    let band_top = strip_top_in_viewport - pad_logical;
    let band_bottom = strip_top_in_viewport + config.height_px + pad_logical;

    let mut hasher = DefaultHasher::new();
    config.config_hash().hash(&mut hasher);
    ((strip_top_in_viewport * 2.0).round() as i32).hash(&mut hasher);
    out_w.hash(&mut hasher);
    out_h.hash(&mut hasher);
    pad_rows.hash(&mut hasher);
    (metrics.scroll_y.round() as i32).hash(&mut hasher);
    metrics.word_wrap.hash(&mut hasher);
    metrics.wrap_cols.hash(&mut hasher);
    metrics.bg_rgb.hash(&mut hasher);
    hash_f32_bits(metrics.gutter_width, &mut hasher);
    hash_f32_bits(metrics.font_size, &mut hasher);
    hash_f32_bits(metrics.line_height, &mut hasher);

    for row in rows {
        if !row_intersects_band(row.y_px, metrics.line_height, band_top, band_bottom) {
            continue;
        }
        row.display_row_idx.hash(&mut hasher);
        ((row.y_px + metrics.scroll_y).round() as i32).hash(&mut hasher);
        row.line_number.hash(&mut hasher);
        row.gutter_marker.hash(&mut hasher);
        row.is_active.hash(&mut hasher);
        row.row_bg_rgb.hash(&mut hasher);
        row.accent_bar_rgb.hash(&mut hasher);
        row.text_dimmed.hash(&mut hasher);
        row.selection_bytes
            .as_ref()
            .map(|r| (r.start, r.end))
            .hash(&mut hasher);
        row.content_version.hash(&mut hasher);
        row.text.hash(&mut hasher);
    }

    hasher.finish()
}

#[cfg(target_os = "windows")]
fn compute_rolling_band_key(metrics: &EditorBlurMetrics) -> u64 {
    let mut hasher = DefaultHasher::new();
    metrics.doc_revision.hash(&mut hasher);
    metrics.word_wrap.hash(&mut hasher);
    metrics.wrap_cols.hash(&mut hasher);
    metrics.bg_rgb.hash(&mut hasher);
    hash_f32_bits(metrics.gutter_width, &mut hasher);
    hash_f32_bits(metrics.font_size, &mut hasher);
    hash_f32_bits(metrics.line_height, &mut hasher);
    hasher.finish()
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, Default)]
struct RollingBandMeta {
    valid: bool,
    band_doc_top: f32,
    band_h: usize,
    width: usize,
    cfg_key: u64,
    content_hash: u64,
}

#[cfg(target_os = "windows")]
fn rolling_cfg_key(config: &ProgressiveBlurConfig) -> u64 {
    let mut h = DefaultHasher::new();
    config.downsample.max(1).hash(&mut h);
    config.pyramid_levels.clamp(2, 7).hash(&mut h);
    hash_f32_bits(config.min_sigma, &mut h);
    hash_f32_bits(config.max_sigma, &mut h);
    hash_f32_bits(config.curve_exponent, &mut h);
    h.finish()
}

/// Frame-to-frame cache and Win32 GDI rasterizer for the code editor's top and bottom
/// progressive Gaussian blur overlays, accelerated by a VRAM-resident GPU rolling band pyramid.
pub struct EditorBlurCache {
    bottom_key: u64,
    bottom_image: Option<Arc<RenderImage>>,
    top_key: u64,
    top_image: Option<Arc<RenderImage>>,
    #[cfg(target_os = "windows")]
    rolling_meta: [RollingBandMeta; 2],
    #[cfg(target_os = "windows")]
    rasterizer: win32::Win32EditorStripRasterizer,
}

impl Default for EditorBlurCache {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorBlurCache {
    pub fn new() -> Self {
        Self {
            bottom_key: 0,
            bottom_image: None,
            top_key: 0,
            top_image: None,
            #[cfg(target_os = "windows")]
            rolling_meta: [RollingBandMeta::default(); 2],
            #[cfg(target_os = "windows")]
            rasterizer: win32::Win32EditorStripRasterizer::new(),
        }
    }

    fn slot_mut(&mut self, edge: BlurEdge) -> (&mut u64, &mut Option<Arc<RenderImage>>) {
        match edge {
            BlurEdge::Bottom => (&mut self.bottom_key, &mut self.bottom_image),
            BlurEdge::Top => (&mut self.top_key, &mut self.top_image),
        }
    }

    /// Renders or returns the cached progressive blur strip `RenderImage` for `config.edge`.
    pub fn render_strip(
        &mut self,
        config: &ProgressiveBlurConfig,
        strip_top_in_viewport: f32,
        metrics: &EditorBlurMetrics,
        rows: &[EditorBlurRow<'_>],
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        if !config.enabled || metrics.viewport_width < 2.0 || config.height_px < 2.0 {
            let (slot_key, slot_img) = self.slot_mut(config.edge);
            if let Some(old) = slot_img.take() {
                cx.drop_image(old, Some(window));
            }
            *slot_key = 0;
            #[cfg(target_os = "windows")]
            {
                let slot_idx = if config.edge == BlurEdge::Top { 1 } else { 0 };
                self.rolling_meta[slot_idx].valid = false;
            }
            return None;
        }

        let key = compute_strip_cache_key(config, strip_top_in_viewport, metrics, rows);
        {
            let (slot_key, slot_img) = self.slot_mut(config.edge);
            if *slot_key == key
                && let Some(cached) = slot_img.as_ref()
            {
                return Some(cached.clone());
            }
        }

        #[cfg(target_os = "windows")]
        {
            let (out_w, out_h, pad_rows, full_h) =
                strip_dimensions(config, metrics.viewport_width);
            if out_w == 0 || out_h == 0 || full_h < pad_rows + out_h {
                return None;
            }

            let slot_idx: usize = if config.edge == BlurEdge::Top { 1 } else { 0 };
            let slot_id = slot_idx as u8;
            let ds = config.downsample.max(1) as f32;
            let strip_doc_top = metrics.scroll_y + strip_top_in_viewport;
            let need_doc_top = strip_doc_top - pad_rows as f32 * ds;
            let need_doc_bottom = strip_doc_top + (out_h + pad_rows) as f32 * ds;
            let cfg_key = rolling_cfg_key(config);

            let rolling_key = compute_rolling_band_key(metrics);

            // Fast path: slice straight out of the VRAM-resident GPU rolling band pyramid (~0.27ms).
            let blurred = if crate::render::gpu_blur::gpu_available() {
                let meta = self.rolling_meta[slot_idx];
                let can_reuse = meta.valid
                    && meta.width == out_w
                    && meta.cfg_key == cfg_key
                    && meta.content_hash == rolling_key
                    && need_doc_top >= meta.band_doc_top
                    && need_doc_bottom <= meta.band_doc_top + meta.band_h as f32 * ds;

                if can_reuse {
                    let y_off = ((strip_doc_top - meta.band_doc_top) / ds)
                        .round()
                        .clamp(0.0, meta.band_h.saturating_sub(out_h) as f32)
                        as usize;
                    crate::render::gpu_blur::gpu_slice_rolling_progressive_strip(
                        slot_id, y_off, out_h, config,
                    )
                } else {
                    // Rebuild rolling band (~240px scroll headroom above and below the strip).
                    let extra_margin = 240usize;
                    let band_h = out_h + pad_rows * 2 + extra_margin * 2;
                    let band_doc_top =
                        (strip_doc_top - (pad_rows + extra_margin) as f32 * ds).round();
                    let band_top_vp = band_doc_top - metrics.scroll_y;
                    let content_hash = rolling_key;
                    if let Some(band_bgra) = self.rasterizer.rasterize_band_raw(
                        config,
                        band_top_vp,
                        metrics,
                        rows,
                        out_w,
                        band_h,
                    ) && crate::render::gpu_blur::gpu_build_rolling_pyramid(
                        slot_id, &band_bgra, out_w, band_h, config,
                    ) {
                        self.rolling_meta[slot_idx] = RollingBandMeta {
                            valid: true,
                            band_doc_top,
                            band_h,
                            width: out_w,
                            cfg_key,
                            content_hash,
                        };
                        let y_off = ((strip_doc_top - band_doc_top) / ds)
                            .round()
                            .clamp(0.0, band_h.saturating_sub(out_h) as f32)
                            as usize;
                        crate::render::gpu_blur::gpu_slice_rolling_progressive_strip(
                            slot_id, y_off, out_h, config,
                        )
                    } else {
                        self.rolling_meta[slot_idx].valid = false;
                        self.rasterizer.rasterize_and_blur(
                            config,
                            strip_top_in_viewport,
                            metrics,
                            rows,
                            out_w,
                            out_h,
                            pad_rows,
                            full_h,
                        )
                    }
                }
            } else {
                self.rasterizer.rasterize_and_blur(
                    config,
                    strip_top_in_viewport,
                    metrics,
                    rows,
                    out_w,
                    out_h,
                    pad_rows,
                    full_h,
                )
            }?;

            let img_buf = RgbaImage::from_raw(out_w as u32, out_h as u32, blurred)?;
            let render_img = Arc::new(RenderImage::new(vec![Frame::new(img_buf)]));

            let (slot_key, slot_img) = self.slot_mut(config.edge);
            if let Some(old) = slot_img.replace(render_img.clone()) {
                cx.drop_image(old, Some(window));
            }
            *slot_key = key;
            Some(render_img)
        }

        #[cfg(not(target_os = "windows"))]
        {
            let _ = (strip_top_in_viewport, metrics, rows, window, cx, key);
            None
        }
    }

    /// Drops both cached GPU blur textures immediately through GPUI's image lifecycle.
    pub fn clear(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(old) = self.bottom_image.take() {
            cx.drop_image(old, Some(window));
        }
        if let Some(old) = self.top_image.take() {
            cx.drop_image(old, Some(window));
        }
        self.bottom_key = 0;
        self.top_key = 0;
        #[cfg(target_os = "windows")]
        {
            self.rolling_meta = [RollingBandMeta::default(); 2];
        }
    }

    /// Detaches and returns both cached images so callers can queue deferred drops on teardown.
    pub fn take_cached_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut images = Vec::with_capacity(2);
        if let Some(img) = self.bottom_image.take() {
            images.push(img);
        }
        if let Some(img) = self.top_image.take() {
            images.push(img);
        }
        self.bottom_key = 0;
        self.top_key = 0;
        #[cfg(target_os = "windows")]
        {
            self.rolling_meta = [RollingBandMeta::default(); 2];
        }
        images
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    use super::{
        EditorBlurMetrics, EditorBlurRow, apply_progressive_gaussian_blur, blend_rgb,
        row_intersects_band,
    };
    use crate::latex::highlight::highlight_latex_line_rgb;
    use crate::render::blur::ProgressiveBlurConfig;
    use crate::ui::theme::{ACCENT_ERROR, ACCENT_SUCCESS, N450, TEXT_SECONDARY};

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

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const TRANSPARENT: i32 = 1;
    const FW_NORMAL: i32 = 400;
    const DEFAULT_CHARSET: u32 = 1;
    const OUT_DEFAULT_PRECIS: u32 = 0;
    const CLIP_DEFAULT_PRECIS: u32 = 0;
    const ANTIALIASED_QUALITY: u32 = 4;
    const DEFAULT_PITCH: u32 = 0;
    const CONSOLAS: &[u16] = &[67, 111, 110, 115, 111, 108, 97, 115, 0];
    const SELECTION_TINT_RGB: u32 = 0x3f79ba;
    const SELECTION_TINT_ALPHA: f32 = 0.333;
    const ACTIVE_LINE_ALPHA: f32 = 10.0 / 255.0; // yields 0x0a0a0a over BG_CODE (0x000000)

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
        fn TextOutW(hdc: Hdc, x: i32, y: i32, lp_string: *const u16, c: i32) -> i32;
        fn ExtTextOutW(
            hdc: Hdc,
            x: i32,
            y: i32,
            options: u32,
            lprect: *const c_void,
            lp_string: *const u16,
            c: u32,
            lp_dx: *const i32,
        ) -> i32;
        fn GdiFlush() -> i32;
    }

    #[inline]
    fn rgb_to_colorref(rgb: u32) -> u32 {
        let r = (rgb >> 16) & 0xff;
        let g = (rgb >> 8) & 0xff;
        let b = rgb & 0xff;
        r | (g << 8) | (b << 16)
    }

    #[inline]
    fn clamp_char_boundary(s: &str, idx: usize) -> usize {
        let mut i = idx.min(s.len());
        while i > 0 && !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn fill_bgra_rect(
        buf: &mut [u8],
        w: usize,
        h: usize,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        rgb: u32,
    ) {
        let left = x0.clamp(0, w as i32) as usize;
        let right = x1.clamp(0, w as i32) as usize;
        let top = y0.clamp(0, h as i32) as usize;
        let bottom = y1.clamp(0, h as i32) as usize;
        if left >= right || top >= bottom {
            return;
        }
        let b = (rgb & 0xff) as u8;
        let g = ((rgb >> 8) & 0xff) as u8;
        let r = ((rgb >> 16) & 0xff) as u8;
        for y in top..bottom {
            let row_start = y * w * 4;
            for x in left..right {
                let idx = row_start + x * 4;
                buf[idx] = b;
                buf[idx + 1] = g;
                buf[idx + 2] = r;
                buf[idx + 3] = 255;
            }
        }
    }

    pub(super) struct Win32EditorStripRasterizer {
        hdc: Hdc,
        hbmp: Hbitmap,
        old_bmp: Hgdiobj,
        bits: *mut u8,
        buf_w: usize,
        buf_h: usize,
        code_font: Hfont,
        code_font_px: i32,
        gutter_font: Hfont,
        gutter_font_px: i32,
    }

    impl Win32EditorStripRasterizer {
        pub(super) fn new() -> Self {
            let hdc = unsafe { CreateCompatibleDC(null_mut()) };
            if !hdc.is_null() {
                unsafe {
                    SetBkMode(hdc, TRANSPARENT);
                }
            }
            Self {
                hdc,
                hbmp: null_mut(),
                old_bmp: null_mut(),
                bits: null_mut(),
                buf_w: 0,
                buf_h: 0,
                code_font: null_mut(),
                code_font_px: 0,
                gutter_font: null_mut(),
                gutter_font_px: 0,
            }
        }

        fn ensure_surface(&mut self, w: usize, h: usize) -> bool {
            if self.hdc.is_null() || w == 0 || h == 0 {
                return false;
            }
            if !self.hbmp.is_null() && !self.bits.is_null() && self.buf_w == w && self.buf_h == h {
                return true;
            }

            unsafe {
                if !self.hbmp.is_null() {
                    if !self.old_bmp.is_null() {
                        SelectObject(self.hdc, self.old_bmp);
                        self.old_bmp = null_mut();
                    }
                    DeleteObject(self.hbmp);
                    self.hbmp = null_mut();
                    self.bits = null_mut();
                    self.buf_w = 0;
                    self.buf_h = 0;
                }

                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: w as i32,
                        bi_height: -(h as i32), // top-down DIB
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

                let mut bits_void: *mut c_void = null_mut();
                let hbmp =
                    CreateDIBSection(self.hdc, &bmi, DIB_RGB_COLORS, &mut bits_void, null_mut(), 0);
                if hbmp.is_null() || bits_void.is_null() {
                    return false;
                }
                self.old_bmp = SelectObject(self.hdc, hbmp);
                self.hbmp = hbmp;
                self.bits = bits_void as *mut u8;
                self.buf_w = w;
                self.buf_h = h;
                SetBkMode(self.hdc, TRANSPARENT);
            }
            true
        }

        fn create_consolas(px_height: i32) -> Hfont {
            unsafe {
                CreateFontW(
                    -px_height.max(4),
                    0,
                    0,
                    0,
                    FW_NORMAL,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    DEFAULT_PITCH,
                    CONSOLAS.as_ptr(),
                )
            }
        }

        fn ensure_fonts(&mut self, code_px: i32, gutter_px: i32) {
            let code_px = code_px.max(4);
            let gutter_px = gutter_px.max(4);
            if self.code_font.is_null() || self.code_font_px != code_px {
                if !self.code_font.is_null() {
                    unsafe {
                        DeleteObject(self.code_font);
                    }
                }
                self.code_font = Self::create_consolas(code_px);
                self.code_font_px = code_px;
            }
            if self.gutter_font.is_null() || self.gutter_font_px != gutter_px {
                if !self.gutter_font.is_null() {
                    unsafe {
                        DeleteObject(self.gutter_font);
                    }
                }
                self.gutter_font = Self::create_consolas(gutter_px);
                self.gutter_font_px = gutter_px;
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub(super) fn rasterize_band_raw(
            &mut self,
            config: &ProgressiveBlurConfig,
            band_top_in_viewport: f32,
            metrics: &EditorBlurMetrics,
            rows: &[EditorBlurRow<'_>],
            out_w: usize,
            band_h: usize,
        ) -> Option<Vec<u8>> {
            if !self.ensure_surface(out_w, band_h) {
                return None;
            }
            let raw_dib = self.paint_band_into_dib(
                config,
                band_top_in_viewport,
                metrics,
                rows,
                out_w,
                band_h,
                0,
                band_h,
            )?;
            Some(raw_dib.to_vec())
        }

        #[allow(clippy::too_many_arguments)]
        pub(super) fn rasterize_and_blur(
            &mut self,
            config: &ProgressiveBlurConfig,
            strip_top_in_viewport: f32,
            metrics: &EditorBlurMetrics,
            rows: &[EditorBlurRow<'_>],
            out_w: usize,
            out_h: usize,
            pad_rows: usize,
            full_h: usize,
        ) -> Option<Vec<u8>> {
            if !self.ensure_surface(out_w, full_h) {
                return None;
            }
            let dib = self.paint_band_into_dib(
                config,
                strip_top_in_viewport,
                metrics,
                rows,
                out_w,
                full_h,
                pad_rows,
                out_h,
            )?;
            let blurred =
                apply_progressive_gaussian_blur(dib, out_w, full_h, pad_rows, out_h, config);
            if blurred.len() == out_w * out_h * 4 {
                Some(blurred)
            } else {
                None
            }
        }

        #[allow(clippy::too_many_arguments)]
        fn paint_band_into_dib(
            &mut self,
            config: &ProgressiveBlurConfig,
            strip_top_in_viewport: f32,
            metrics: &EditorBlurMetrics,
            rows: &[EditorBlurRow<'_>],
            out_w: usize,
            full_h: usize,
            pad_rows: usize,
            out_h: usize,
        ) -> Option<&mut [u8]> {
            let _ = out_h;

            let ds = config.downsample.max(1) as f32;
            let scale = 1.0 / ds;
            let code_px = (metrics.font_size * scale).round().max(4.0) as i32;
            let gutter_px = (12.5 * scale).round().max(4.0) as i32;
            self.ensure_fonts(code_px, gutter_px);

            let byte_len = out_w.checked_mul(full_h)?.checked_mul(4)?;
            let bg_b = (metrics.bg_rgb & 0xff) as u8;
            let bg_g = ((metrics.bg_rgb >> 8) & 0xff) as u8;
            let bg_r = ((metrics.bg_rgb >> 16) & 0xff) as u8;

            unsafe {
                let dib = std::slice::from_raw_parts_mut(self.bits, byte_len);
                for px in dib.chunks_exact_mut(4) {
                    px[0] = bg_b;
                    px[1] = bg_g;
                    px[2] = bg_r;
                    px[3] = 255;
                }

                let pad_logical = pad_rows as f32 * ds;
                let band_top = strip_top_in_viewport - pad_logical;
                let band_bottom = band_top + full_h as f32 * ds;
                let code_start_x = ((metrics.gutter_width + 12.0) * scale).round() as i32;
                let gutter_right_x = (metrics.gutter_width * scale).round() as i32;
                let accent_bar_w = (3.0 * scale).round().max(1.0) as i32;
                let active_tint = blend_rgb(metrics.bg_rgb, 0xffffff, ACTIVE_LINE_ALPHA);
                let marker_x = ((accent_bar_w as f32) + (3.0 * scale)).round() as i32;

                // Query font heights once for vertical centering inside each line row.
                let mut code_line_cy = code_px;
                if !self.code_font.is_null() {
                    let old_f = SelectObject(self.hdc, self.code_font);
                    let mut sz = Size { cx: 0, cy: 0 };
                    let probe: [u16; 1] = [b'M' as u16];
                    if GetTextExtentPoint32W(self.hdc, probe.as_ptr(), 1, &mut sz) != 0 && sz.cy > 0 {
                        code_line_cy = sz.cy;
                    }
                    SelectObject(self.hdc, old_f);
                }
                let mut gutter_line_cy = gutter_px;
                if !self.gutter_font.is_null() {
                    let old_f = SelectObject(self.hdc, self.gutter_font);
                    let mut sz = Size { cx: 0, cy: 0 };
                    let probe: [u16; 1] = [b'0' as u16];
                    if GetTextExtentPoint32W(self.hdc, probe.as_ptr(), 1, &mut sz) != 0 && sz.cy > 0 {
                        gutter_line_cy = sz.cy;
                    }
                    SelectObject(self.hdc, old_f);
                }

                for row in rows {
                    if !row_intersects_band(row.y_px, metrics.line_height, band_top, band_bottom) {
                        continue;
                    }

                    let bm_y0_f = (row.y_px - strip_top_in_viewport) * scale + pad_rows as f32;
                    let bm_y1_f =
                        (row.y_px + metrics.line_height - strip_top_in_viewport) * scale
                            + pad_rows as f32;
                    let bm_y0 = bm_y0_f.round() as i32;
                    let bm_y1 = bm_y1_f.round().max((bm_y0 + 1) as f32) as i32;
                    let row_h_px = (bm_y1 - bm_y0).max(1);

                    let effective_bg = row.row_bg_rgb.unwrap_or(if row.is_active {
                        active_tint
                    } else {
                        metrics.bg_rgb
                    });

                    // Full row background for explicit row tints (e.g. AI diff), or active-line highlight.
                    if let Some(bg_rgb) = row.row_bg_rgb {
                        fill_bgra_rect(dib, out_w, full_h, 0, bm_y0, out_w as i32, bm_y1, bg_rgb);
                    } else if row.is_active {
                        let x0 = ((metrics.gutter_width + 6.0) * scale).round() as i32;
                        let x1 = ((metrics.viewport_width - 8.0) * scale).round() as i32;
                        fill_bgra_rect(dib, out_w, full_h, x0, bm_y0, x1, bm_y1, active_tint);
                    }

                    // Optional 3px left accent bar for inline AI diff rows.
                    if let Some(bar_rgb) = row.accent_bar_rgb {
                        fill_bgra_rect(dib, out_w, full_h, 0, bm_y0, accent_bar_w, bm_y1, bar_rgb);
                    }

                    // Optional selection highlight rectangle.
                    if let Some(sel) = &row.selection_bytes
                        && !self.code_font.is_null()
                    {
                        let s0 = clamp_char_boundary(row.text, sel.start);
                        let s1 = clamp_char_boundary(row.text, sel.end);
                        if s1 > s0 {
                            let old_f = SelectObject(self.hdc, self.code_font);
                            let mut sz0 = Size { cx: 0, cy: 0 };
                            let mut sz1 = Size { cx: 0, cy: 0 };
                            if s0 > 0 {
                                let u16_0: Vec<u16> = row.text[..s0].encode_utf16().collect();
                                if !u16_0.is_empty() {
                                    GetTextExtentPoint32W(
                                        self.hdc,
                                        u16_0.as_ptr(),
                                        u16_0.len() as i32,
                                        &mut sz0,
                                    );
                                }
                            }
                            let u16_1: Vec<u16> = row.text[..s1].encode_utf16().collect();
                            if !u16_1.is_empty() {
                                GetTextExtentPoint32W(
                                    self.hdc,
                                    u16_1.as_ptr(),
                                    u16_1.len() as i32,
                                    &mut sz1,
                                );
                            }
                            SelectObject(self.hdc, old_f);
                            let sel_rgb =
                                blend_rgb(effective_bg, SELECTION_TINT_RGB, SELECTION_TINT_ALPHA);
                            fill_bgra_rect(
                                dib,
                                out_w,
                                full_h,
                                code_start_x + sz0.cx,
                                bm_y0,
                                code_start_x + sz1.cx,
                                bm_y1,
                                sel_rgb,
                            );
                        }
                    }

                    // Gutter line number and optional diff marker.
                    if !self.gutter_font.is_null() {
                        let old_f = SelectObject(self.hdc, self.gutter_font);
                        let num_y =
                            ((row.y_px + 2.0 - strip_top_in_viewport) * scale + pad_rows as f32)
                                .round() as i32
                                + ((row_h_px - gutter_line_cy) / 2).max(0);

                        if let Some(marker) = row.gutter_marker {
                            let marker_rgb = match marker {
                                '+' => ACCENT_SUCCESS,
                                '-' => ACCENT_ERROR,
                                _ => N450,
                            };
                            let mut buf = [0u16; 2];
                            let u16_slice = marker.encode_utf16(&mut buf);
                            SetTextColor(self.hdc, rgb_to_colorref(marker_rgb));
                            TextOutW(
                                self.hdc,
                                marker_x,
                                num_y,
                                u16_slice.as_ptr(),
                                u16_slice.len() as i32,
                            );
                        }

                        if let Some(num) = row.line_number {
                            let num_str = num.to_string();
                            let num_u16: Vec<u16> = num_str.encode_utf16().collect();
                            let mut sz = Size { cx: 0, cy: 0 };
                            GetTextExtentPoint32W(
                                self.hdc,
                                num_u16.as_ptr(),
                                num_u16.len() as i32,
                                &mut sz,
                            );
                            let min_x = (4.0 * scale).round() as i32;
                            let num_x = (gutter_right_x - sz.cx).max(min_x);
                            let num_rgb = if row.is_active { TEXT_SECONDARY } else { N450 };
                            SetTextColor(self.hdc, rgb_to_colorref(num_rgb));
                            TextOutW(
                                self.hdc,
                                num_x,
                                num_y,
                                num_u16.as_ptr(),
                                num_u16.len() as i32,
                            );
                        }

                        SelectObject(self.hdc, old_f);
                    }

                    // Syntax-highlighted code spans.
                    if !row.text.is_empty() && !self.code_font.is_null() {
                        let old_f = SelectObject(self.hdc, self.code_font);
                        let text_y = bm_y0 + ((row_h_px - code_line_cy) / 2).max(0);
                        let mut cur_x = code_start_x;
                        let mut col_idx = 0usize;
                        let mut utf16_buf: Vec<u16> = Vec::with_capacity(row.text.len());
                        let mut dx_buf: Vec<i32> = Vec::with_capacity(row.text.len());
                        let exact_grid = (scale - 1.0).abs() < 1e-3 && metrics.char_width > 1.0;

                        for (range, fg_rgb) in highlight_latex_line_rgb(row.text) {
                            let seg = &row.text[range];
                            if seg.is_empty() {
                                continue;
                            }
                            let draw_rgb = if row.text_dimmed {
                                blend_rgb(effective_bg, fg_rgb, 0.35)
                            } else {
                                fg_rgb
                            };
                            utf16_buf.clear();
                            dx_buf.clear();
                            for ch in seg.chars() {
                                let mut enc = [0u16; 2];
                                let slice = ch.encode_utf16(&mut enc);
                                let step_px = if exact_grid {
                                    ((col_idx + 1) as f32 * metrics.char_width).round() as i32
                                        - (col_idx as f32 * metrics.char_width).round() as i32
                                } else {
                                    0
                                };
                                for (k, &u) in slice.iter().enumerate() {
                                    utf16_buf.push(u);
                                    if exact_grid {
                                        dx_buf.push(if k + 1 == slice.len() { step_px } else { 0 });
                                    }
                                }
                                col_idx += 1;
                            }
                            SetTextColor(self.hdc, rgb_to_colorref(draw_rgb));
                            if exact_grid && dx_buf.len() == utf16_buf.len() && !utf16_buf.is_empty()
                            {
                                let draw_x = code_start_x
                                    + ((col_idx - seg.chars().count()) as f32 * metrics.char_width)
                                        .round() as i32;
                                ExtTextOutW(
                                    self.hdc,
                                    draw_x,
                                    text_y,
                                    0,
                                    null_mut(),
                                    utf16_buf.as_ptr(),
                                    utf16_buf.len() as u32,
                                    dx_buf.as_ptr(),
                                );
                                cur_x = code_start_x
                                    + (col_idx as f32 * metrics.char_width).round() as i32;
                            } else {
                                TextOutW(
                                    self.hdc,
                                    cur_x,
                                    text_y,
                                    utf16_buf.as_ptr(),
                                    utf16_buf.len() as i32,
                                );
                                let mut sz = Size { cx: 0, cy: 0 };
                                if GetTextExtentPoint32W(
                                    self.hdc,
                                    utf16_buf.as_ptr(),
                                    utf16_buf.len() as i32,
                                    &mut sz,
                                ) != 0
                                {
                                    cur_x += sz.cx;
                                } else {
                                    cur_x += (seg.chars().count() as f32 * metrics.char_width * scale)
                                        .round() as i32;
                                }
                            }
                        }

                        SelectObject(self.hdc, old_f);
                    }
                }

                GdiFlush();

                // CRITICAL: TextOutW/ExtTextOutW clears the alpha byte in 32bpp DIBs. Force opaque alpha.
                for px in dib.chunks_exact_mut(4) {
                    px[3] = 255;
                }

                Some(dib)
            }
        }
    }

    impl Drop for Win32EditorStripRasterizer {
        fn drop(&mut self) {
            unsafe {
                if !self.hdc.is_null() {
                    if !self.old_bmp.is_null() {
                        SelectObject(self.hdc, self.old_bmp);
                        self.old_bmp = null_mut();
                    }
                    if !self.hbmp.is_null() {
                        DeleteObject(self.hbmp);
                        self.hbmp = null_mut();
                    }
                    if !self.code_font.is_null() {
                        DeleteObject(self.code_font);
                        self.code_font = null_mut();
                    }
                    if !self.gutter_font.is_null() {
                        DeleteObject(self.gutter_font);
                        self.gutter_font = null_mut();
                    }
                    DeleteDC(self.hdc);
                    self.hdc = null_mut();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_metrics() -> EditorBlurMetrics {
        EditorBlurMetrics {
            viewport_width: 640.0,
            viewport_height: 480.0,
            line_height: 22.0,
            font_size: 13.5,
            gutter_width: 48.0,
            char_width: 7.4,
            bg_rgb: 0x000000,
            scroll_y: 40.0,
            word_wrap: true,
            wrap_cols: 76,
            doc_revision: 0,
        }
    }

    fn sample_row(idx: usize, y_px: f32, text: &str, version: u64) -> EditorBlurRow<'_> {
        EditorBlurRow {
            display_row_idx: idx,
            y_px,
            line_number: Some(idx + 1),
            gutter_marker: None,
            is_active: false,
            row_bg_rgb: None,
            accent_bar_rgb: None,
            text,
            text_dimmed: false,
            selection_bytes: None,
            content_version: version,
        }
    }

    #[test]
    fn blend_rgb_interpolates_and_clamps_properly() {
        assert_eq!(blend_rgb(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(blend_rgb(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(blend_rgb(0x000000, 0xffffff, -0.5), 0x000000);
        assert_eq!(blend_rgb(0x000000, 0xffffff, 2.0), 0xffffff);
        assert_eq!(blend_rgb(0x000000, 0xffffff, 10.0 / 255.0), 0x0a0a0a);
        assert_eq!(blend_rgb(0x000000, 0x3f79ba, 0.333), 0x15283e);
    }

    #[test]
    fn editor_top_blur_config_is_scroll_gated() {
        assert!(editor_top_blur_config(0.0).is_none());
        assert!(editor_top_blur_config(0.5).is_none());

        let early = editor_top_blur_config(5.0).expect("expected blur config past 0.5px");
        assert!(early.enabled);
        assert_eq!(early.edge, BlurEdge::Top);
        assert_eq!(early.height_px, 56.0);
        assert_eq!(early.downsample, 1);

        let full = editor_top_blur_config(40.0).expect("expected full blur config");
        assert_eq!(full.edge, BlurEdge::Top);
        assert!((full.max_sigma - 8.5).abs() < 1e-4);
        assert!((full.tint_opacity - 0.12).abs() < 1e-4);
        assert!(early.max_sigma < full.max_sigma);
        assert!(early.tint_opacity < full.tint_opacity);
    }

    #[test]
    fn cache_key_is_deterministic_filters_outside_pad_band_and_invalidates_on_changes() {
        let cfg = editor_bottom_blur_config(100.0);
        let metrics = sample_metrics();
        let strip_top = 380.0;

        let base_rows = [
            sample_row(0, 0.0, r"\documentclass{article}", 1), // far above strip + pad band
            sample_row(18, 390.0, r"\section{Intro}", 1),
            sample_row(19, 412.0, r"Hello $x^2$", 2),
        ];

        let k1 = compute_strip_cache_key(&cfg, strip_top, &metrics, &base_rows);
        let k2 = compute_strip_cache_key(&cfg, strip_top, &metrics, &base_rows);
        assert_eq!(k1, k2);

        // Editing a row far outside the pad band MUST NOT invalidate the cache key.
        let far_edit = [
            sample_row(0, 0.0, r"\documentclass[12pt]{article}", 99),
            sample_row(18, 390.0, r"\section{Intro}", 1),
            sample_row(19, 412.0, r"Hello $x^2$", 2),
        ];
        assert_eq!(k1, compute_strip_cache_key(&cfg, strip_top, &metrics, &far_edit));

        // Editing an intersecting row version or text invalidates the key.
        let near_edit = [
            base_rows[0].clone(),
            sample_row(18, 390.0, r"\section{Overview}", 2),
            base_rows[2].clone(),
        ];
        assert_ne!(k1, compute_strip_cache_key(&cfg, strip_top, &metrics, &near_edit));

        // A row in the pad band (just above strip_top) MUST affect the cache key.
        let pad_row = [
            sample_row(17, 360.0, r"\maketitle", 1),
            base_rows[1].clone(),
            base_rows[2].clone(),
        ];
        assert_ne!(k1, compute_strip_cache_key(&cfg, strip_top, &metrics, &pad_row));

        // Changing scroll_y, row styling, or config invalidates the key.
        let scrolled = EditorBlurMetrics {
            scroll_y: metrics.scroll_y + 1.0,
            ..metrics
        };
        assert_ne!(k1, compute_strip_cache_key(&cfg, strip_top, &scrolled, &base_rows));

        let mut styled = base_rows.clone();
        styled[1].gutter_marker = Some('+');
        assert_ne!(k1, compute_strip_cache_key(&cfg, strip_top, &metrics, &styled));

        let mut selected = base_rows.clone();
        selected[1].selection_bytes = Some(0..5);
        assert_ne!(k1, compute_strip_cache_key(&cfg, strip_top, &metrics, &selected));

        let taller_cfg = editor_bottom_blur_config(110.0);
        assert_ne!(
            k1,
            compute_strip_cache_key(&taller_cfg, strip_top, &metrics, &base_rows)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn gpu_rolling_band_renders_visible_blur_and_matches_direct_strip() {
        if !crate::render::gpu_blur::gpu_available() {
            return;
        }

        let lines = [
            r"\documentclass[11pt,letterpaper]{article}",
            r"\usepackage[margin=0.6in]{geometry}",
            r"\usepackage{amsmath,enumitem,hyperref}",
            r"\section{Experience}",
            r"\textbf{Senior Software Engineer} \hfill Jan 2023 -- Present",
            r"\begin{itemize}[leftmargin=*]",
            r"  \item Architected distributed ingestion pipeline processing 4.2M events/min,",
            r"        reducing p99 latency by 41\% ($85\,\mathrm{ms} \to 50\,\mathrm{ms}$).",
            r"  \item Deployed automated CI/CD checks cutting release rollbacks by 68\%.",
            r"  \item Led migration of 14 microservices to Rust, saving \$140K/year on EC2.",
            r"\end{itemize}",
            r"\section{Projects}",
            r"\textbf{Prism Local} -- Local-first GPU LaTeX IDE built with Rust \& GPUI.",
            r"  \item Implemented progressive Gaussian blur pyramids at 60 FPS.",
            r"  \item Added inline diff hunks with live AST linting and PDF export.",
            r"\section{Education}",
            r"\textbf{B.S. in Computer Science} \hfill GPA: 3.92/4.00",
            r"\section{Technical Skills}",
            r"Languages: Rust, TypeScript, Python, SQL, C++ % ATS keywords",
            r"\begin{itemize}",
            r"  \item Systems: Linux, D3D11, HLSL, WinHTTP, GPUI, SQLite",
            r"  \item Cloud: Kubernetes, Terraform, Prometheus, OpenTelemetry",
            r"\end{itemize}",
            r"\section{Awards}",
            r"Dean's List, ACM Regional Finalist, Open Source Fellowship",
            r"\end{document}",
        ];

        let vp_w = 720usize;
        let vp_h = 440usize;
        let metrics = EditorBlurMetrics {
            viewport_width: vp_w as f32,
            viewport_height: vp_h as f32,
            line_height: 22.0,
            font_size: 13.5,
            gutter_width: 48.0,
            char_width: 7.42,
            bg_rgb: 0x000000,
            scroll_y: 66.0,
            word_wrap: false,
            wrap_cols: 120,
            doc_revision: 1,
        };

        let rows: Vec<EditorBlurRow<'_>> = lines
            .iter()
            .enumerate()
            .map(|(i, text)| EditorBlurRow {
                display_row_idx: i,
                y_px: i as f32 * metrics.line_height - metrics.scroll_y,
                line_number: Some(i + 1),
                gutter_marker: None,
                is_active: i == 10,
                row_bg_rgb: None,
                accent_bar_rgb: None,
                text,
                text_dimmed: false,
                selection_bytes: None,
                content_version: 1,
            })
            .collect();

        let mut rast = win32::Win32EditorStripRasterizer::new();

        for (slot_id, cfg, strip_top_vp) in [
            (0u8, editor_bottom_blur_config(206.0), vp_h as f32 - 206.0),
            (1u8, editor_top_blur_config(40.0).expect("top cfg"), 0.0),
        ] {
            let (out_w, out_h, pad_rows, full_h) = strip_dimensions(&cfg, vp_w as f32);
            let ds = cfg.downsample.max(1) as f32;
            let extra_margin = 240usize;
            let band_h = out_h + pad_rows * 2 + extra_margin * 2;
            let strip_doc_top = metrics.scroll_y + strip_top_vp;
            let band_doc_top = (strip_doc_top - (pad_rows + extra_margin) as f32 * ds).round();
            let band_top_vp = band_doc_top - metrics.scroll_y;

            let band_bgra = rast
                .rasterize_band_raw(&cfg, band_top_vp, &metrics, &rows, out_w, band_h)
                .expect("rasterize_band_raw");
            assert!(
                crate::render::gpu_blur::gpu_build_rolling_pyramid(
                    slot_id, &band_bgra, out_w, band_h, &cfg
                ),
                "gpu_build_rolling_pyramid failed for slot {slot_id}"
            );

            let y_off = ((strip_doc_top - band_doc_top) / ds)
                .round()
                .clamp(0.0, band_h.saturating_sub(out_h) as f32) as usize;
            let rolling = crate::render::gpu_blur::gpu_slice_rolling_progressive_strip(
                slot_id, y_off, out_h, &cfg,
            )
            .expect("gpu_slice_rolling_progressive_strip");

            let direct = rast
                .rasterize_and_blur(&cfg, strip_top_vp, &metrics, &rows, out_w, out_h, pad_rows, full_h)
                .expect("rasterize_and_blur");

            // Must contain significant non-black blurred text pixels (never solid black).
            let lit_pixels = rolling
                .chunks_exact(4)
                .filter(|px| px[3] > 20 && (px[0] > 12 || px[1] > 12 || px[2] > 12))
                .count();
            assert!(
                lit_pixels > 500,
                "slot {slot_id} rolling blur strip appears blank/black: only {lit_pixels} lit pixels"
            );

            // Rolling slice must closely match direct rasterize_and_blur on the same viewport position.
            let mut max_diff = 0u8;
            for (a, b) in rolling.iter().zip(direct.iter()) {
                let d = a.abs_diff(*b);
                if d > max_diff {
                    max_diff = d;
                }
            }
            assert!(
                max_diff <= 10,
                "slot {slot_id} rolling slice diverged from direct strip: max_diff={max_diff}"
            );

            // Shifting y_off inside the rolling band must slice shifted content.
            let shift_px = 22usize; // one full line height
            let shifted = crate::render::gpu_blur::gpu_slice_rolling_progressive_strip(
                slot_id,
                y_off + shift_px,
                out_h,
                &cfg,
            )
            .expect("shifted slice");
            let shifted_diff_count = rolling
                .chunks_exact(4)
                .zip(shifted.chunks_exact(4))
                .filter(|(a, b)| a[0].abs_diff(b[0]) > 4 || a[1].abs_diff(b[1]) > 4 || a[2].abs_diff(b[2]) > 4)
                .count();
            assert!(
                shifted_diff_count > 1000,
                "slot {slot_id} shifted slice did not move content: only {shifted_diff_count} changed pixels"
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore]
    fn write_editor_blur_preview_png_for_inspection() {
        let lines = [
            r"\documentclass[11pt,letterpaper]{article}",
            r"\usepackage[margin=0.6in]{geometry}",
            r"\usepackage{amsmath,enumitem,hyperref}",
            r"\section{Experience}",
            r"\textbf{Senior Software Engineer} \hfill Jan 2023 -- Present",
            r"\begin{itemize}[leftmargin=*]",
            r"  \item Architected distributed ingestion pipeline processing 4.2M events/min,",
            r"        reducing p99 latency by 41\% ($85\,\mathrm{ms} \to 50\,\mathrm{ms}$).",
            r"  \item Deployed automated CI/CD checks cutting release rollbacks by 68\%.",
            r"  \item Led migration of 14 microservices to Rust, saving \$140K/year on EC2.",
            r"\end{itemize}",
            r"\section{Projects}",
            r"\textbf{Prism Local} -- Local-first GPU LaTeX IDE built with Rust \& GPUI.",
            r"  \item Implemented progressive Gaussian blur pyramids at 60 FPS.",
            r"  \item Added inline diff hunks with live AST linting and PDF export.",
            r"\section{Education}",
            r"\textbf{B.S. in Computer Science} \hfill GPA: 3.92/4.00",
            r"\section{Technical Skills}",
            r"Languages: Rust, TypeScript, Python, SQL, C++ % ATS keywords",
            r"\end{document}",
        ];

        let vp_w = 860usize;
        let vp_h = 440usize;
        let metrics = EditorBlurMetrics {
            viewport_width: vp_w as f32,
            viewport_height: vp_h as f32,
            line_height: 22.0,
            font_size: 13.5,
            gutter_width: 48.0,
            char_width: 7.42,
            bg_rgb: 0x000000,
            scroll_y: 60.0,
            word_wrap: false,
            wrap_cols: 120,
            doc_revision: 0,
        };

        let rows: Vec<EditorBlurRow<'_>> = lines
            .iter()
            .enumerate()
            .map(|(i, text)| EditorBlurRow {
                display_row_idx: i,
                y_px: i as f32 * metrics.line_height,
                line_number: Some(i + 1),
                gutter_marker: None,
                is_active: i == 11,
                row_bg_rgb: None,
                accent_bar_rgb: None,
                text,
                text_dimmed: false,
                selection_bytes: None,
                content_version: 1,
            })
            .collect();

        let mut rast = win32::Win32EditorStripRasterizer::new();

        // Render sharp full-viewport base image (with zero blur / no feather / no tint).
        let sharp_cfg = ProgressiveBlurConfig {
            enabled: true,
            height_px: vp_h as f32,
            min_sigma: 0.0,
            max_sigma: 0.0,
            curve_exponent: 1.0,
            box_passes: 1,
            pyramid_levels: 2,
            downsample: 1,
            edge_feather_px: 0.0,
            tint_rgb: 0x000000,
            tint_opacity: 0.0,
            edge: BlurEdge::Bottom,
        };
        let mut canvas_bgra = rast
            .rasterize_and_blur(&sharp_cfg, 0.0, &metrics, &rows, vp_w, vp_h, 8, vp_h + 16)
            .expect("sharp rasterize");

        // Composite actual bottom blur strip.
        let bottom_cfg = editor_bottom_blur_config(206.0);
        let bottom_top = vp_h as f32 - bottom_cfg.height_px;
        let (bw, bh, bpad, bfull) = strip_dimensions(&bottom_cfg, vp_w as f32);
        let bottom_strip = rast
            .rasterize_and_blur(&bottom_cfg, bottom_top, &metrics, &rows, bw, bh, bpad, bfull)
            .expect("bottom blur rasterize");
        composite_strip_bgra(&mut canvas_bgra, vp_w, vp_h, &bottom_strip, bw, bh, bottom_top as usize);

        // Composite actual top blur strip.
        let top_cfg = editor_top_blur_config(60.0).expect("top blur config");
        let (tw, th, tpad, tfull) = strip_dimensions(&top_cfg, vp_w as f32);
        let top_strip = rast
            .rasterize_and_blur(&top_cfg, 0.0, &metrics, &rows, tw, th, tpad, tfull)
            .expect("top blur rasterize");
        composite_strip_bgra(&mut canvas_bgra, vp_w, vp_h, &top_strip, tw, th, 0);

        // Draw simulated floating AI dock card (620x106 at bottom: 12px) for visual context.
        let dock_w = 620usize;
        let dock_h = 106usize;
        let dock_x0 = (vp_w - dock_w) / 2;
        let dock_y0 = vp_h - 12 - dock_h;
        for y in dock_y0..(dock_y0 + dock_h) {
            for x in dock_x0..(dock_x0 + dock_w) {
                let border = x == dock_x0 || x == dock_x0 + dock_w - 1 || y == dock_y0 || y == dock_y0 + dock_h - 1;
                let idx = (y * vp_w + x) * 4;
                if border {
                    canvas_bgra[idx] = 0x45;
                    canvas_bgra[idx + 1] = 0x42;
                    canvas_bgra[idx + 2] = 0x40;
                    canvas_bgra[idx + 3] = 255;
                } else {
                    canvas_bgra[idx] = ((canvas_bgra[idx] as f32 * 0.14) + (0x17 as f32 * 0.86)) as u8;
                    canvas_bgra[idx + 1] = ((canvas_bgra[idx + 1] as f32 * 0.14) + (0x16 as f32 * 0.86)) as u8;
                    canvas_bgra[idx + 2] = ((canvas_bgra[idx + 2] as f32 * 0.14) + (0x15 as f32 * 0.86)) as u8;
                    canvas_bgra[idx + 3] = 255;
                }
            }
        }

        // Convert BGRA -> RGBA for PNG saving.
        let mut rgba = canvas_bgra;
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        let img = RgbaImage::from_raw(vp_w as u32, vp_h as u32, rgba).expect("rgba image");
        let out_path = r"C:\Users\PANDA\.gemini\antigravity\brain\96d213c5-70c5-4718-95cd-67472b987ee5\scratch\editor_blur_preview.png";
        if let Some(parent) = std::path::Path::new(out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        img.save(out_path).expect("save preview png");
    }

    #[cfg(target_os = "windows")]
    fn composite_strip_bgra(
        dst: &mut [u8],
        dst_w: usize,
        dst_h: usize,
        src: &[u8],
        src_w: usize,
        src_h: usize,
        dst_y0: usize,
    ) {
        for sy in 0..src_h {
            let dy = dst_y0 + sy;
            if dy >= dst_h {
                break;
            }
            for sx in 0..src_w.min(dst_w) {
                let si = (sy * src_w + sx) * 4;
                let di = (dy * dst_w + sx) * 4;
                let a = src[si + 3] as f32 / 255.0;
                let inv = 1.0 - a;
                dst[di] = (src[si] as f32 * a + dst[di] as f32 * inv).round() as u8;
                dst[di + 1] = (src[si + 1] as f32 * a + dst[di + 1] as f32 * inv).round() as u8;
                dst[di + 2] = (src[si + 2] as f32 * a + dst[di + 2] as f32 * inv).round() as u8;
                dst[di + 3] = 255;
            }
        }
    }
}
