use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui::{App, Bounds, Pixels, RenderImage, Window};
use image::{Frame, RgbaImage};
use rayon::prelude::*;

/// Which viewport edge carries maximum blur strength for a progressive blur strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlurEdge {
    /// Sharp/feathered at the top (`y = 0`), maximum blur at the bottom (`y = out_h - 1`).
    #[default]
    Bottom,
    /// Maximum blur at the top (`y = 0`), sharp/feathered at the bottom (`y = out_h - 1`).
    Top,
}

/// User-configurable settings for progressive Gaussian blur overlays.
///
/// Adjust these fields (or start from [`Self::pure_optical`], [`Self::subtle`], or
/// [`Self::strong`]) to tune the blur height, radius ramp, quality, performance, and frost tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressiveBlurConfig {
    /// Master toggle for the progressive blur overlay.
    pub enabled: bool,
    /// Height of the blur region anchored to the viewport edge (logical px).
    pub height_px: f32,
    /// Minimum Gaussian blur sigma (px) at the feathered/sharp edge of the blur region.
    pub min_sigma: f32,
    /// Maximum Gaussian blur sigma (px) at the anchored maximum-blur edge.
    pub max_sigma: f32,
    /// Nonlinear ramp exponent for sigma growth from sharp edge (`t=0`) to blur edge (`t=1`).
    /// `1.0` is linear; `> 1.0` keeps the sharp side gentle and accelerates blur toward the edge.
    pub curve_exponent: f32,
    /// Number of separable box-blur passes per Gaussian approximation (3 gives <1% Gaussian error).
    pub box_passes: usize,
    /// Number of discrete Gaussian scale-space pyramid levels interpolated per row (`2..=8`).
    pub pyramid_levels: usize,
    /// Integer downsampling factor for the blur pyramid (`1` = full 1x logical res, `2` = half res).
    pub downsample: u32,
    /// Soft alpha feather height (logical px) along the sharp edge of the blur region.
    pub edge_feather_px: f32,
    /// Optional subtle frost tint color (`0xRRGGBB`) blended progressively toward the blur edge.
    pub tint_rgb: u32,
    /// Maximum opacity of `tint_rgb` at the blur edge (`0.0` = pure optical blur, no tint).
    pub tint_opacity: f32,
    /// Anchored edge orientation (`Bottom` for bottom overlays, `Top` for top overlays).
    pub edge: BlurEdge,
}

impl Default for ProgressiveBlurConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            height_px: 132.0,
            min_sigma: 0.4,
            max_sigma: 12.0,
            curve_exponent: 1.8,
            box_passes: 3,
            pyramid_levels: 5,
            downsample: 1,
            edge_feather_px: 26.0,
            tint_rgb: 0xf5f5f7,
            tint_opacity: 0.14,
            edge: BlurEdge::Bottom,
        }
    }
}

#[allow(dead_code)]
impl ProgressiveBlurConfig {
    /// Pure optical progressive Gaussian blur with zero color tint overlay.
    pub fn pure_optical() -> Self {
        Self {
            max_sigma: 12.0,
            tint_opacity: 0.0,
            ..Self::default()
        }
    }

    /// Subtle, compact progressive blur suitable for tighter viewports.
    pub fn subtle() -> Self {
        Self {
            height_px: 100.0,
            max_sigma: 6.5,
            tint_opacity: 0.08,
            ..Self::default()
        }
    }

    /// Strong, tall progressive frosted blur for heavy visual separation under floating controls.
    pub fn strong() -> Self {
        Self {
            height_px: 156.0,
            max_sigma: 18.0,
            tint_opacity: 0.22,
            ..Self::default()
        }
    }

    /// Feeds every configuration parameter into `hasher` for deterministic cache invalidation.
    pub fn hash_into(&self, hasher: &mut impl Hasher) {
        self.enabled.hash(hasher);
        self.height_px.to_bits().hash(hasher);
        self.min_sigma.to_bits().hash(hasher);
        self.max_sigma.to_bits().hash(hasher);
        self.curve_exponent.to_bits().hash(hasher);
        self.box_passes.hash(hasher);
        self.pyramid_levels.hash(hasher);
        self.downsample.hash(hasher);
        self.edge_feather_px.to_bits().hash(hasher);
        self.tint_rgb.hash(hasher);
        self.tint_opacity.to_bits().hash(hasher);
        self.edge.hash(hasher);
    }

    /// Returns a 64-bit hash representing this configuration.
    pub fn config_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash_into(&mut h);
        h.finish()
    }
}

/// Downsampled (typically 1x logical resolution) BGRA page bitmap used to build full-page
/// Gaussian pyramids lazily or composite exact visible bottom strips during live editing.
#[derive(Debug, Clone)]
pub struct PageBaseBitmap {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

/// Pre-computed multi-level Gaussian scale-space pyramid for a rendered page.
#[derive(Debug, Clone)]
pub struct GaussianPyramid {
    pub width: usize,
    pub height: usize,
    pub content_w: usize,
    pub content_h: usize,
    pub pad_x: usize,
    pub pad_y: usize,
    pub level_sigmas: Vec<f32>,
    pub levels: Vec<Vec<u8>>, // BGRA per level
}

/// Screen-space placement of a rendered page tile in logical window coordinates.
#[derive(Debug, Clone, Copy)]
pub struct PagePlacement {
    pub page_index: usize,
    pub bounds: [f32; 4], // [x, y, w, h]
}

struct PreviewGpuRollingState {
    band_key: u64,
    band_top_doc: f32,
    band_h_rows: usize,
    band_w_rows: usize,
    pad_rows: usize,
    ds: f32,
}

/// Frame-to-frame cache for the composited blurred bottom strip `RenderImage`.
pub struct PreviewBlurCache {
    last_key: u64,
    cached_image: Option<Arc<RenderImage>>,
    gpu_rolling: Option<PreviewGpuRollingState>,
}

impl Default for PreviewBlurCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewBlurCache {
    pub fn new() -> Self {
        Self {
            last_key: 0,
            cached_image: None,
            gpu_rolling: None,
        }
    }

    #[allow(dead_code)]
    pub fn clear(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(old) = self.cached_image.take() {
            cx.drop_image(old, Some(window));
        }
        self.last_key = 0;
        self.gpu_rolling = None;
    }

    /// Composites the progressive blur strip using the VRAM-resident D3D11 rolling pyramid
    /// whenever hardware GPU blur is available (zero CPU pyramid caching; instant slicing during
    /// scrolling and continuous zoom). Falls back to CPU pyramids or base strip blurring if GPU is
    /// unavailable.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_from_snapshot(
        &mut self,
        blur_bounds: Bounds<Pixels>,
        placements: &[PagePlacement],
        snapshot_id: u64,
        pyramids: &[Option<&GaussianPyramid>],
        bases: &[Option<&PageBaseBitmap>],
        bg_rgb: u32,
        config: &ProgressiveBlurConfig,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        if !config.enabled {
            if let Some(old) = self.cached_image.take() {
                cx.drop_image(old, Some(window));
                self.last_key = 0;
            }
            self.gpu_rolling = None;
            return None;
        }

        let bx = f32::from(blur_bounds.origin.x);
        let by = f32::from(blur_bounds.origin.y);
        let bw = f32::from(blur_bounds.size.width);
        let bh = f32::from(blur_bounds.size.height);
        if bw < 2.0 || bh < 2.0 {
            return None;
        }

        let blur_arr = [bx, by, bw, bh];
        let mut hasher = DefaultHasher::new();
        snapshot_id.hash(&mut hasher);
        bg_rgb.hash(&mut hasher);
        config.hash_into(&mut hasher);
        (bx.round() as i32).hash(&mut hasher);
        (by.round() as i32).hash(&mut hasher);
        (bw.round() as i32).hash(&mut hasher);
        (bh.round() as i32).hash(&mut hasher);
        for p in placements {
            p.page_index.hash(&mut hasher);
            ((p.bounds[0] - bx).round() as i32).hash(&mut hasher);
            ((p.bounds[1] - by).round() as i32).hash(&mut hasher);
            (p.bounds[2].round() as i32).hash(&mut hasher);
            (p.bounds[3].round() as i32).hash(&mut hasher);
        }

        let key = hasher.finish();
        if key == self.last_key
            && let Some(cached) = &self.cached_image
        {
            return Some(cached.clone());
        }

        let ds = config.downsample.max(1) as f32;
        let out_w = (bw / ds).round().max(1.0) as usize;
        let out_h = (bh / ds).round().max(1.0) as usize;
        let pad_rows = ((config.max_sigma * 2.5) / ds).ceil().clamp(8.0, 48.0) as usize;
        let pad_logical = (pad_rows as f32) * ds;

        let gpu_strip = if crate::render::gpu_blur::gpu_available() && !placements.is_empty() {
            let anchor_y = placements.first().map(|p| p.bounds[1]).unwrap_or(by);
            let doc_strip_top = by - anchor_y;

            let mut band_hasher = DefaultHasher::new();
            snapshot_id.hash(&mut band_hasher);
            bg_rgb.hash(&mut band_hasher);
            config.hash_into(&mut band_hasher);
            out_w.hash(&mut band_hasher);
            for p in placements {
                p.page_index.hash(&mut band_hasher);
                ((p.bounds[0] - bx).round() as i32).hash(&mut band_hasher);
                ((p.bounds[1] - anchor_y).round() as i32).hash(&mut band_hasher);
                (p.bounds[2].round() as i32).hash(&mut band_hasher);
                (p.bounds[3].round() as i32).hash(&mut band_hasher);
            }
            let band_key = band_hasher.finish();

            let cache_hit = self.gpu_rolling.as_ref().is_some_and(|st| {
                let band_h_logical = (st.band_h_rows as f32) * st.ds;
                st.band_key == band_key
                    && st.band_w_rows == out_w
                    && doc_strip_top >= st.band_top_doc + (st.pad_rows as f32) * st.ds
                    && doc_strip_top + bh <= st.band_top_doc + band_h_logical - (st.pad_rows as f32) * st.ds
            });

            if !cache_hit {
                let band_h = (out_h * 4 + pad_rows * 2).min(2048).max(out_h + pad_rows * 2);
                let band_h_logical = (band_h as f32) * ds;
                let band_top_doc = doc_strip_top - (band_h_logical - bh) * 0.5;
                let band_top_screen = anchor_y + band_top_doc;
                let band_bgra = blit_preview_band_from_bases(
                    bx,
                    band_top_screen,
                    out_w,
                    band_h,
                    ds,
                    placements,
                    bases,
                    bg_rgb,
                );
                if crate::render::gpu_blur::gpu_build_rolling_pyramid(
                    crate::render::gpu_blur::PREVIEW_BLUR_GPU_SLOT,
                    &band_bgra,
                    out_w,
                    band_h,
                    config,
                ) {
                    self.gpu_rolling = Some(PreviewGpuRollingState {
                        band_key,
                        band_top_doc,
                        band_h_rows: band_h,
                        band_w_rows: out_w,
                        pad_rows,
                        ds,
                    });
                } else {
                    self.gpu_rolling = None;
                }
            }

            if let Some(st) = &self.gpu_rolling
                && st.band_key == band_key
            {
                let max_y_off = st.band_h_rows.saturating_sub(out_h);
                let y_off = (((doc_strip_top - st.band_top_doc) / st.ds).round() as isize)
                    .clamp(0, max_y_off as isize) as usize;
                crate::render::gpu_blur::gpu_slice_rolling_progressive_strip(
                    crate::render::gpu_blur::PREVIEW_BLUR_GPU_SLOT,
                    y_off,
                    out_h,
                    config,
                )
            } else {
                None
            }
        } else {
            self.gpu_rolling = None;
            None
        };

        let (out_w, out_h, strip_bgra) = if let Some(gpu_buf) = gpu_strip {
            (out_w, out_h, gpu_buf)
        } else {
            let all_intersecting_have_pyramids = placements.iter().all(|pl| {
                let py0 = pl.bounds[1];
                let py1 = py0 + pl.bounds[3];
                let intersects = py1 >= (by - pad_logical) && py0 <= (by + bh + pad_logical);
                !intersects
                    || pyramids
                        .get(pl.page_index)
                        .and_then(|opt| *opt)
                        .is_some()
            });
            if all_intersecting_have_pyramids {
                composite_progressive_blur_strip_opt(blur_arr, placements, pyramids, bg_rgb, config)
            } else {
                composite_progressive_blur_strip_from_bases(
                    blur_arr, placements, bases, bg_rgb, config,
                )
            }
        };
        if out_w == 0 || out_h == 0 || strip_bgra.len() != out_w * out_h * 4 {
            return None;
        }

        let img_buf = RgbaImage::from_raw(out_w as u32, out_h as u32, strip_bgra)?;
        let render_img = Arc::new(RenderImage::new(vec![Frame::new(img_buf)]));

        if let Some(old) = self.cached_image.replace(render_img.clone()) {
            cx.drop_image(old, Some(window));
        }
        self.last_key = key;
        Some(render_img)
    }
}

/// Computes odd box widths `[w_0, ..., w_{n-1}]` whose iterated convolution matches a Gaussian
/// with standard deviation `sigma` (Peter Kovesi, "Fast Almost-Gaussian Filtering", 2010).
pub fn boxes_for_gauss(sigma: f32, n: usize) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    if sigma <= 0.0 {
        return vec![1; n];
    }

    let w_ideal = ((12.0 * sigma * sigma) / (n as f32) + 1.0).sqrt();
    let mut wl = w_ideal.floor() as usize;
    if wl.is_multiple_of(2) {
        wl = wl.saturating_sub(1);
    }
    let wl = wl.max(1);
    let wu = wl + 2;

    let nf = n as f32;
    let wlf = wl as f32;
    let m_ideal = (12.0 * sigma * sigma - nf * wlf * wlf - 4.0 * nf * wlf - 3.0 * nf)
        / (-4.0 * wlf - 4.0);
    let m = (m_ideal.round() as isize).clamp(0, n as isize) as usize;

    (0..n).map(|i| if i < m { wl } else { wu }).collect()
}

/// O(1)-per-pixel 1D horizontal sliding-window box blur over BGRA pixels (RGB channels; preserves A=255).
fn box_blur_h_bgra(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 {
        return;
    }
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }

    let diameter = (radius * 2 + 1) as u32;
    let inv: u64 = ((1u64 << 24) + (diameter as u64 / 2)) / (diameter as u64);
    let max_x = w - 1;
    let row_bytes = w * 4;

    let process_row = |y: usize, dst_row: &mut [u8]| {
        let row_off = y * row_bytes;
        let first_idx = row_off;
        let last_idx = row_off + max_x * 4;

        let fb = src[first_idx] as u32;
        let fg = src[first_idx + 1] as u32;
        let fr = src[first_idx + 2] as u32;

        let mut acc_b = fb * (radius as u32 + 1);
        let mut acc_g = fg * (radius as u32 + 1);
        let mut acc_r = fr * (radius as u32 + 1);

        for j in 1..=radius {
            let sx = j.min(max_x);
            let idx = row_off + sx * 4;
            acc_b += src[idx] as u32;
            acc_g += src[idx + 1] as u32;
            acc_r += src[idx + 2] as u32;
        }

        for x in 0..w {
            let out_idx = x * 4;
            dst_row[out_idx] = (((acc_b as u64 * inv + (1u64 << 23)) >> 24).min(255)) as u8;
            dst_row[out_idx + 1] = (((acc_g as u64 * inv + (1u64 << 23)) >> 24).min(255)) as u8;
            dst_row[out_idx + 2] = (((acc_r as u64 * inv + (1u64 << 23)) >> 24).min(255)) as u8;
            dst_row[out_idx + 3] = 255;

            let add_x = x + radius + 1;
            let (ab, ag, ar) = if add_x <= max_x {
                let idx = row_off + add_x * 4;
                (src[idx] as u32, src[idx + 1] as u32, src[idx + 2] as u32)
            } else {
                (
                    src[last_idx] as u32,
                    src[last_idx + 1] as u32,
                    src[last_idx + 2] as u32,
                )
            };

            let (rb, rg, rr) = if x >= radius {
                let sub_x = x - radius;
                let idx = row_off + sub_x * 4;
                (src[idx] as u32, src[idx + 1] as u32, src[idx + 2] as u32)
            } else {
                (fb, fg, fr)
            };

            acc_b = acc_b + ab - rb;
            acc_g = acc_g + ag - rg;
            acc_r = acc_r + ar - rr;
        }
    };

    if h >= 16 && w.saturating_mul(h) >= 4096 {
        dst.par_chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(y, dst_row)| process_row(y, dst_row));
    } else {
        dst.chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(y, dst_row)| process_row(y, dst_row));
    }
}

/// Cache-blocked 4-byte BGRA pixel matrix transpose `(w x h) -> (h x w)`.
fn transpose_bgra(src: &[u8], dst: &mut [u8], w: usize, h: usize) {
    const TILE: usize = 32;
    for y0 in (0..h).step_by(TILE) {
        let y_end = (y0 + TILE).min(h);
        for x0 in (0..w).step_by(TILE) {
            let x_end = (x0 + TILE).min(w);
            for y in y0..y_end {
                let src_row = y * w * 4;
                for x in x0..x_end {
                    let s = src_row + x * 4;
                    let d = (x * h + y) * 4;
                    dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
                }
            }
        }
    }
}

/// Fast separable Gaussian blur over BGRA pixels using Kovesi/Kutskir sliding-window passes.
pub fn fast_gaussian_blur_bgra(
    src: &[u8],
    w: usize,
    h: usize,
    sigma: f32,
    passes: usize,
) -> Vec<u8> {
    let expected_len = w.saturating_mul(h).saturating_mul(4);
    if w == 0 || h == 0 || src.len() < expected_len {
        return Vec::new();
    }
    if sigma <= 0.15 || passes == 0 {
        return src[..expected_len].to_vec();
    }

    if w.saturating_mul(h) >= 4096
        && sigma >= 0.25
        && let Some(gpu_out) =
            crate::render::gpu_blur::gpu_gaussian_blur_bgra(&src[..expected_len], w, h, sigma, 1.0)
    {
        return gpu_out;
    }

    let boxes = boxes_for_gauss(sigma, passes);
    let mut buf_a = src[..expected_len].to_vec();
    let mut buf_b = vec![0u8; expected_len];

    for &box_w in &boxes {
        let radius = (box_w.saturating_sub(1)) / 2;
        if radius > 0 {
            box_blur_h_bgra(&buf_a, &mut buf_b, w, h, radius);
            std::mem::swap(&mut buf_a, &mut buf_b);
        }
    }

    transpose_bgra(&buf_a, &mut buf_b, w, h);
    std::mem::swap(&mut buf_a, &mut buf_b);

    for &box_w in &boxes {
        let radius = (box_w.saturating_sub(1)) / 2;
        if radius > 0 {
            box_blur_h_bgra(&buf_a, &mut buf_b, h, w, radius);
            std::mem::swap(&mut buf_a, &mut buf_b);
        }
    }

    transpose_bgra(&buf_a, &mut buf_b, h, w);
    buf_b
}

/// Cleanly box-area downsamples `src_bgra` (`src_w x src_h`) by integer `step` into `(dst_w, dst_h)`
/// and places it inside a `(dst_w + pad_x*2) x (dst_h + pad_y*2)` buffer filled with `bg_rgb`.
fn downsample_and_pad_bgra(
    src_bgra: &[u8],
    src_w: usize,
    src_h: usize,
    step: usize,
    pad_x: usize,
    pad_y: usize,
    bg_rgb: u32,
) -> (usize, usize, usize, usize, Vec<u8>) {
    let step = step.max(1);
    let content_w = (src_w / step).max(1);
    let content_h = (src_h / step).max(1);
    let full_w = content_w + pad_x * 2;
    let full_h = content_h + pad_y * 2;

    let bg_b = (bg_rgb & 0xff) as u8;
    let bg_g = ((bg_rgb >> 8) & 0xff) as u8;
    let bg_r = ((bg_rgb >> 16) & 0xff) as u8;
    let mut out = vec![0u8; full_w * full_h * 4];
    for px in out.chunks_exact_mut(4) {
        px[0] = bg_b;
        px[1] = bg_g;
        px[2] = bg_r;
        px[3] = 255;
    }

    if src_w == 0 || src_h == 0 || src_bgra.len() < src_w * src_h * 4 {
        return (content_w, content_h, full_w, full_h, out);
    }

    let area = (step * step) as u32;
    let half = area / 2;
    let full_row_bytes = full_w * 4;
    let fill_row = |cy: usize, dst_row: &mut [u8]| {
        let sy0 = cy * step;
        for cx in 0..content_w {
            let sx0 = cx * step;
            let (mut sb, mut sg, mut sr) = (0u32, 0u32, 0u32);
            for dy in 0..step {
                let sy = (sy0 + dy).min(src_h - 1);
                let srow = sy * src_w * 4;
                for dx in 0..step {
                    let sx = (sx0 + dx).min(src_w - 1);
                    let idx = srow + sx * 4;
                    sb += src_bgra[idx] as u32;
                    sg += src_bgra[idx + 1] as u32;
                    sr += src_bgra[idx + 2] as u32;
                }
            }
            let d = (cx + pad_x) * 4;
            dst_row[d] = ((sb + half) / area).min(255) as u8;
            dst_row[d + 1] = ((sg + half) / area).min(255) as u8;
            dst_row[d + 2] = ((sr + half) / area).min(255) as u8;
            dst_row[d + 3] = 255;
        }
    };

    let body = &mut out[pad_y * full_row_bytes..(pad_y + content_h) * full_row_bytes];
    if content_h >= 16 && content_w.saturating_mul(content_h) >= 4096 {
        body.par_chunks_exact_mut(full_row_bytes)
            .enumerate()
            .for_each(|(cy, dst_row)| fill_row(cy, dst_row));
    } else {
        body.chunks_exact_mut(full_row_bytes)
            .enumerate()
            .for_each(|(cy, dst_row)| fill_row(cy, dst_row));
    }

    (content_w, content_h, full_w, full_h, out)
}

/// Cleanly box-area downsamples a HiDPI (`supersample`x) BGRA page into a `downsample`x
/// unpadded `PageBaseBitmap` suitable for both instant bottom-strip blurring and lazy
/// full-page `GaussianPyramid` construction.
pub fn downsample_page_base_bgra(
    sharp_bgra: &[u8],
    sharp_w: usize,
    sharp_h: usize,
    supersample: u32,
    downsample: u32,
    bg_rgb: u32,
) -> PageBaseBitmap {
    let ds = downsample.max(1);
    let step = (supersample.max(1) * ds) as usize;
    let (_, _, width, height, bgra) =
        downsample_and_pad_bgra(sharp_bgra, sharp_w, sharp_h, step, 0, 0, bg_rgb);
    PageBaseBitmap {
        width,
        height,
        bgra,
    }
}

/// Builds a pre-computed `GaussianPyramid` directly from an already-downsampled [`PageBaseBitmap`].
pub fn build_page_gaussian_pyramid_from_base(
    base: &PageBaseBitmap,
    bg_rgb: u32,
    config: &ProgressiveBlurConfig,
) -> GaussianPyramid {
    let ds = config.downsample.max(1);
    let pad = ((config.max_sigma * 2.5) / (ds as f32))
        .ceil()
        .clamp(8.0, 48.0) as usize;

    let content_w = base.width.max(1);
    let content_h = base.height.max(1);
    let full_w = content_w + pad * 2;
    let full_h = content_h + pad * 2;

    let bg_b = (bg_rgb & 0xff) as u8;
    let bg_g = ((bg_rgb >> 8) & 0xff) as u8;
    let bg_r = ((bg_rgb >> 16) & 0xff) as u8;
    let mut padded_base = vec![0u8; full_w * full_h * 4];
    for px in padded_base.chunks_exact_mut(4) {
        px[0] = bg_b;
        px[1] = bg_g;
        px[2] = bg_r;
        px[3] = 255;
    }
    if base.bgra.len() >= base.width.saturating_mul(base.height).saturating_mul(4)
        && base.width > 0
        && base.height > 0
    {
        let src_row_bytes = base.width * 4;
        for y in 0..base.height {
            let s0 = y * src_row_bytes;
            let d0 = ((y + pad) * full_w + pad) * 4;
            padded_base[d0..d0 + src_row_bytes].copy_from_slice(&base.bgra[s0..s0 + src_row_bytes]);
        }
    }

    let min_sigma = (config.min_sigma.max(0.0)) / (ds as f32);
    let max_sigma = (config.max_sigma.max(config.min_sigma)) / (ds as f32);
    let level_count = config.pyramid_levels.clamp(2, 8);
    let passes = config.box_passes.clamp(1, 5);
    let curve = config.curve_exponent.clamp(0.25, 6.0);

    let mut level_sigmas = Vec::with_capacity(level_count);
    let mut levels = Vec::with_capacity(level_count);

    for idx in 0..level_count {
        let u = (idx as f32) / ((level_count - 1) as f32);
        let target_sigma = min_sigma + (max_sigma - min_sigma) * u.powf(curve);
        level_sigmas.push(target_sigma);
        if idx == 0 {
            levels.push(fast_gaussian_blur_bgra(
                &padded_base,
                full_w,
                full_h,
                target_sigma,
                passes,
            ));
        } else {
            let prev_sigma = level_sigmas[idx - 1];
            let delta_sigma = (target_sigma * target_sigma - prev_sigma * prev_sigma)
                .max(0.0)
                .sqrt();
            levels.push(fast_gaussian_blur_bgra(
                &levels[idx - 1],
                full_w,
                full_h,
                delta_sigma,
                passes,
            ));
        }
    }

    GaussianPyramid {
        width: full_w,
        height: full_h,
        content_w,
        content_h,
        pad_x: pad,
        pad_y: pad,
        level_sigmas,
        levels,
    }
}

/// Pre-computes a Gaussian scale-space pyramid for a HiDPI (`supersample`x) rendered page.
///
/// The resulting pyramid is padded with `bg_rgb` so page edges blur seamlessly into the surround,
/// and each level builds incrementally via the Gaussian semigroup property.
#[allow(dead_code)]
pub fn build_page_gaussian_pyramid(
    sharp_bgra: &[u8],
    sharp_w: usize,
    sharp_h: usize,
    supersample: u32,
    bg_rgb: u32,
    config: &ProgressiveBlurConfig,
) -> GaussianPyramid {
    let base = downsample_page_base_bgra(
        sharp_bgra,
        sharp_w,
        sharp_h,
        supersample,
        config.downsample,
        bg_rgb,
    );
    build_page_gaussian_pyramid_from_base(&base, bg_rgb, config)
}

/// Composites a bottom progressive Gaussian blur strip directly from pre-computed page pyramids.
///
/// Runs zero blur convolutions at scroll time—only per-row pyramid level interpolation and
/// smoothstep top-edge feathering.
#[allow(dead_code)]
pub fn composite_progressive_blur_strip(
    blur_bounds: [f32; 4],
    placements: &[PagePlacement],
    pyramids: &[&GaussianPyramid],
    bg_rgb: u32,
    config: &ProgressiveBlurConfig,
) -> (usize, usize, Vec<u8>) {
    let opts: Vec<Option<&GaussianPyramid>> = pyramids.iter().copied().map(Some).collect();
    composite_progressive_blur_strip_opt(blur_bounds, placements, &opts, bg_rgb, config)
}

fn composite_progressive_blur_strip_opt(
    blur_bounds: [f32; 4],
    placements: &[PagePlacement],
    pyramids: &[Option<&GaussianPyramid>],
    bg_rgb: u32,
    config: &ProgressiveBlurConfig,
) -> (usize, usize, Vec<u8>) {
    let [bx, by, bw, bh] = blur_bounds;
    let ds = config.downsample.max(1) as f32;
    let out_w = (bw / ds).round().max(1.0) as usize;
    let out_h = (bh / ds).round().max(1.0) as usize;

    let mut out = vec![0u8; out_w * out_h * 4];
    let bg_b = (bg_rgb & 0xff) as f32;
    let bg_g = ((bg_rgb >> 8) & 0xff) as f32;
    let bg_r = ((bg_rgb >> 16) & 0xff) as f32;

    let tint_b = (config.tint_rgb & 0xff) as f32;
    let tint_g = ((config.tint_rgb >> 8) & 0xff) as f32;
    let tint_r = ((config.tint_rgb >> 16) & 0xff) as f32;
    let tint_max_a = config.tint_opacity.clamp(0.0, 1.0);

    let min_sigma = (config.min_sigma.max(0.0)) / ds;
    let max_sigma = (config.max_sigma.max(config.min_sigma)) / ds;
    let curve = config.curve_exponent.clamp(0.25, 6.0);
    let feather_rows = (config.edge_feather_px.max(0.0)) / ds;
    let row_bytes = out_w * 4;
    let fill_row = |oy: usize, dst_row: &mut [u8]| {
        let (t, alpha_u8) = progressive_ramp_and_alpha(oy, out_h, feather_rows, config.edge);
        let target_sigma = min_sigma + (max_sigma - min_sigma) * t.powf(curve);
        let tint_a = tint_max_a * t.powf(curve);
        let inv_tint_a = 1.0 - tint_a;

        let base_b = (bg_b * inv_tint_a + tint_b * tint_a).round().clamp(0.0, 255.0) as u8;
        let base_g = (bg_g * inv_tint_a + tint_g * tint_a).round().clamp(0.0, 255.0) as u8;
        let base_r = (bg_r * inv_tint_a + tint_r * tint_a).round().clamp(0.0, 255.0) as u8;

        for px in dst_row.chunks_exact_mut(4) {
            px[0] = base_b;
            px[1] = base_g;
            px[2] = base_r;
            px[3] = alpha_u8;
        }

        let screen_y = by + ((oy as f32) + 0.5) * ds;

        for pl in placements {
            let Some(Some(pyr)) = pyramids.get(pl.page_index) else {
                continue;
            };
            if pyr.levels.is_empty() || pyr.content_w == 0 || pyr.content_h == 0 {
                continue;
            }
            let [px_x, px_y, px_w, px_h] = pl.bounds;
            if px_w < 1.0 || px_h < 1.0 {
                continue;
            }

            let sx_scale = (pyr.content_w as f32) / px_w;
            let sy_scale = (pyr.content_h as f32) / px_h;
            let py_in_pyr = (screen_y - px_y) * sy_scale + (pyr.pad_y as f32);
            if py_in_pyr < 0.0 || py_in_pyr >= (pyr.height as f32) {
                continue;
            }
            let v = (py_in_pyr.floor() as usize).min(pyr.height - 1);

            let pad_logical_x = (pyr.pad_x as f32) / sx_scale;
            let start_ox = (((px_x - pad_logical_x - bx) / ds).floor() as isize)
                .clamp(0, out_w as isize) as usize;
            let end_ox = (((px_x + px_w + pad_logical_x - bx) / ds).ceil() as isize)
                .clamp(0, out_w as isize) as usize;
            if start_ox >= end_ox {
                continue;
            }

            let level_count = pyr.levels.len();
            let mut lo = 0usize;
            while lo + 1 < level_count && pyr.level_sigmas[lo + 1] < target_sigma {
                lo += 1;
            }
            let hi = (lo + 1).min(level_count - 1);
            let span = pyr.level_sigmas[hi] - pyr.level_sigmas[lo];
            let blend = if span > 1e-5 {
                ((target_sigma - pyr.level_sigmas[lo]) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let w_hi = (blend * 256.0).round() as u32;
            let w_lo = 256 - w_hi;

            let lo_row = &pyr.levels[lo][v * pyr.width * 4..(v + 1) * pyr.width * 4];
            let hi_row = &pyr.levels[hi][v * pyr.width * 4..(v + 1) * pyr.width * 4];

            for ox in start_ox..end_ox {
                let screen_x = bx + ((ox as f32) + 0.5) * ds;
                let u_f = (screen_x - px_x) * sx_scale + (pyr.pad_x as f32);
                if u_f < 0.0 || u_f >= (pyr.width as f32) {
                    continue;
                }
                let u = (u_f.floor() as usize).min(pyr.width - 1);
                let si = u * 4;
                let b = ((lo_row[si] as u32 * w_lo + hi_row[si] as u32 * w_hi + 128) >> 8) as f32;
                let g = ((lo_row[si + 1] as u32 * w_lo + hi_row[si + 1] as u32 * w_hi + 128)
                    >> 8) as f32;
                let r = ((lo_row[si + 2] as u32 * w_lo + hi_row[si + 2] as u32 * w_hi + 128)
                    >> 8) as f32;

                let di = ox * 4;
                dst_row[di] = (b * inv_tint_a + tint_b * tint_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                dst_row[di + 1] = (g * inv_tint_a + tint_g * tint_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                dst_row[di + 2] = (r * inv_tint_a + tint_r * tint_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                dst_row[di + 3] = alpha_u8;
            }
        }
    };

    if out_h >= 16 && out_w.saturating_mul(out_h) >= 4096 {
        out.par_chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(oy, dst_row)| fill_row(oy, dst_row));
    } else {
        out.chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(oy, dst_row)| fill_row(oy, dst_row));
    }

    (out_w, out_h, out)
}

/// Blits a horizontal band of arbitrary height from `PageBaseBitmap`s into a BGRA buffer
/// aligned to `(bx, band_top_screen)` at resolution step `ds` logical pixels per row/col.
#[allow(clippy::too_many_arguments)]
pub fn blit_preview_band_from_bases(
    bx: f32,
    band_top_screen: f32,
    band_w: usize,
    band_h: usize,
    ds: f32,
    placements: &[PagePlacement],
    bases: &[Option<&PageBaseBitmap>],
    bg_rgb: u32,
) -> Vec<u8> {
    let bg_b = (bg_rgb & 0xff) as u8;
    let bg_g = ((bg_rgb >> 8) & 0xff) as u8;
    let bg_r = ((bg_rgb >> 16) & 0xff) as u8;
    let mut band = vec![0u8; band_w * band_h * 4];
    for px in band.chunks_exact_mut(4) {
        px[0] = bg_b;
        px[1] = bg_g;
        px[2] = bg_r;
        px[3] = 255;
    }

    let row_bytes = band_w * 4;
    let fill_row = |sy: usize, dst_row: &mut [u8]| {
        let screen_y = band_top_screen + ((sy as f32) + 0.5) * ds;

        for pl in placements {
            let Some(Some(base)) = bases.get(pl.page_index) else {
                continue;
            };
            if base.width == 0
                || base.height == 0
                || base.bgra.len() < base.width * base.height * 4
            {
                continue;
            }
            let [px_x, px_y, px_w, px_h] = pl.bounds;
            if px_w < 1.0 || px_h < 1.0 {
                continue;
            }
            let sx_scale = (base.width as f32) / px_w;
            let sy_scale = (base.height as f32) / px_h;
            let py_in_base = (screen_y - px_y) * sy_scale;
            if py_in_base < 0.0 || py_in_base >= (base.height as f32) {
                continue;
            }
            let v = (py_in_base.floor() as usize).min(base.height - 1);
            let base_row = &base.bgra[v * base.width * 4..(v + 1) * base.width * 4];

            let start_ox =
                (((px_x - bx) / ds).floor() as isize).clamp(0, band_w as isize) as usize;
            let end_ox =
                (((px_x + px_w - bx) / ds).ceil() as isize).clamp(0, band_w as isize) as usize;
            if start_ox >= end_ox {
                continue;
            }

            for ox in start_ox..end_ox {
                let screen_x = bx + ((ox as f32) + 0.5) * ds;
                let u_f = (screen_x - px_x) * sx_scale;
                if u_f < 0.0 || u_f >= (base.width as f32) {
                    continue;
                }
                let u = (u_f.floor() as usize).min(base.width - 1);
                let si = u * 4;
                let di = ox * 4;
                dst_row[di..di + 4].copy_from_slice(&base_row[si..si + 4]);
            }
        }
    };

    if band_h >= 16 && band_w.saturating_mul(band_h) >= 4096 {
        band.par_chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(sy, dst_row)| fill_row(sy, dst_row));
    } else {
        band.chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(sy, dst_row)| fill_row(sy, dst_row));
    }
    band
}

/// Blits the visible bottom strip (+ vertical Gaussian kernel padding) from `PageBaseBitmap`s
/// and runs [`apply_progressive_gaussian_blur`] at full configured resolution (`config.downsample`),
/// producing pixel-equivalent progressive blur output for live updates before idle pyramids finish.
pub fn composite_progressive_blur_strip_from_bases(
    blur_bounds: [f32; 4],
    placements: &[PagePlacement],
    bases: &[Option<&PageBaseBitmap>],
    bg_rgb: u32,
    config: &ProgressiveBlurConfig,
) -> (usize, usize, Vec<u8>) {
    let [bx, by, bw, bh] = blur_bounds;
    let ds = config.downsample.max(1) as f32;
    let out_w = (bw / ds).round().max(1.0) as usize;
    let out_h = (bh / ds).round().max(1.0) as usize;
    let pad_rows = ((config.max_sigma * 2.5) / ds).ceil().clamp(8.0, 48.0) as usize;
    let full_h = out_h + pad_rows * 2;

    let bg_b = (bg_rgb & 0xff) as u8;
    let bg_g = ((bg_rgb >> 8) & 0xff) as u8;
    let bg_r = ((bg_rgb >> 16) & 0xff) as u8;
    let mut strip_src = vec![0u8; out_w * full_h * 4];
    for px in strip_src.chunks_exact_mut(4) {
        px[0] = bg_b;
        px[1] = bg_g;
        px[2] = bg_r;
        px[3] = 255;
    }

    let row_bytes = out_w * 4;
    let fill_row = |sy: usize, dst_row: &mut [u8]| {
        let rel_oy = (sy as isize) - (pad_rows as isize);
        let screen_y = by + ((rel_oy as f32) + 0.5) * ds;

        for pl in placements {
            let Some(Some(base)) = bases.get(pl.page_index) else {
                continue;
            };
            if base.width == 0 || base.height == 0 || base.bgra.len() < base.width * base.height * 4 {
                continue;
            }
            let [px_x, px_y, px_w, px_h] = pl.bounds;
            if px_w < 1.0 || px_h < 1.0 {
                continue;
            }
            let sx_scale = (base.width as f32) / px_w;
            let sy_scale = (base.height as f32) / px_h;
            let py_in_base = (screen_y - px_y) * sy_scale;
            if py_in_base < 0.0 || py_in_base >= (base.height as f32) {
                continue;
            }
            let v = (py_in_base.floor() as usize).min(base.height - 1);
            let base_row = &base.bgra[v * base.width * 4..(v + 1) * base.width * 4];

            let start_ox = (((px_x - bx) / ds).floor() as isize).clamp(0, out_w as isize) as usize;
            let end_ox = (((px_x + px_w - bx) / ds).ceil() as isize).clamp(0, out_w as isize) as usize;
            if start_ox >= end_ox {
                continue;
            }

            for ox in start_ox..end_ox {
                let screen_x = bx + ((ox as f32) + 0.5) * ds;
                let u_f = (screen_x - px_x) * sx_scale;
                if u_f < 0.0 || u_f >= (base.width as f32) {
                    continue;
                }
                let u = (u_f.floor() as usize).min(base.width - 1);
                let si = u * 4;
                let di = ox * 4;
                dst_row[di..di + 4].copy_from_slice(&base_row[si..si + 4]);
            }
        }
    };

    if full_h >= 16 && out_w.saturating_mul(full_h) >= 4096 {
        strip_src
            .par_chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(sy, dst_row)| fill_row(sy, dst_row));
    } else {
        strip_src
            .chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(sy, dst_row)| fill_row(sy, dst_row));
    }

    let blurred = apply_progressive_gaussian_blur(&strip_src, out_w, full_h, pad_rows, out_h, config);
    (out_w, out_h, blurred)
}

#[inline]
fn progressive_ramp_and_alpha(
    oy: usize,
    out_h: usize,
    feather_rows: f32,
    edge: BlurEdge,
) -> (f32, u8) {
    let denom = (out_h.saturating_sub(1)).max(1) as f32;
    let (t, dist_from_sharp_edge) = match edge {
        BlurEdge::Bottom => {
            let t = if out_h <= 1 { 1.0 } else { oy as f32 / denom };
            (t, oy as f32)
        }
        BlurEdge::Top => {
            let t = if out_h <= 1 {
                1.0
            } else {
                1.0 - (oy as f32 / denom)
            };
            (t, (out_h - 1 - oy) as f32)
        }
    };
    let alpha_norm = if feather_rows <= 0.5 {
        1.0
    } else {
        let u = (dist_from_sharp_edge / feather_rows).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    };
    let alpha_u8 = (alpha_norm * 255.0).round().clamp(0.0, 255.0) as u8;
    (t, alpha_u8)
}

/// Builds a Gaussian scale-space pyramid and interpolates per-row to produce a continuous
/// progressive Gaussian blur over `out_h` output rows (cropping `pad_rows` from top/bottom).
pub fn apply_progressive_gaussian_blur(
    src_bgra: &[u8],
    w: usize,
    full_h: usize,
    pad_rows: usize,
    out_h: usize,
    config: &ProgressiveBlurConfig,
) -> Vec<u8> {
    if w == 0 || out_h == 0 || full_h < pad_rows + out_h {
        return Vec::new();
    }

    if w.saturating_mul(out_h) >= 4096
        && let Some(gpu_out) = crate::render::gpu_blur::gpu_progressive_blur_strip(
            src_bgra, w, full_h, pad_rows, out_h, config,
        )
    {
        return gpu_out;
    }

    let ds = config.downsample.max(1) as f32;
    let min_sigma = (config.min_sigma.max(0.0)) / ds;
    let max_sigma = (config.max_sigma.max(config.min_sigma)) / ds;
    let level_count = config.pyramid_levels.clamp(2, 8);
    let passes = config.box_passes.clamp(1, 5);
    let curve = config.curve_exponent.clamp(0.25, 6.0);

    let mut level_sigmas = Vec::with_capacity(level_count);
    let mut levels: Vec<Vec<u8>> = Vec::with_capacity(level_count);

    for idx in 0..level_count {
        let u = (idx as f32) / ((level_count - 1) as f32);
        let target_sigma = min_sigma + (max_sigma - min_sigma) * u.powf(curve);
        level_sigmas.push(target_sigma);
        if idx == 0 {
            levels.push(fast_gaussian_blur_bgra(
                src_bgra,
                w,
                full_h,
                target_sigma,
                passes,
            ));
        } else {
            let prev_sigma = level_sigmas[idx - 1];
            let delta_sigma = (target_sigma * target_sigma - prev_sigma * prev_sigma)
                .max(0.0)
                .sqrt();
            levels.push(fast_gaussian_blur_bgra(
                &levels[idx - 1],
                w,
                full_h,
                delta_sigma,
                passes,
            ));
        }
    }

    let tint_b = (config.tint_rgb & 0xff) as f32;
    let tint_g = ((config.tint_rgb >> 8) & 0xff) as f32;
    let tint_r = ((config.tint_rgb >> 16) & 0xff) as f32;
    let tint_max_a = config.tint_opacity.clamp(0.0, 1.0);
    let feather_rows = (config.edge_feather_px.max(0.0)) / ds;

    let mut out = vec![0u8; w * out_h * 4];
    let row_bytes = w * 4;

    let fill_row = |oy: usize, out_row: &mut [u8]| {
        let sy = oy + pad_rows;
        let (t, alpha_u8) = progressive_ramp_and_alpha(oy, out_h, feather_rows, config.edge);
        let target_sigma = min_sigma + (max_sigma - min_sigma) * t.powf(curve);

        let mut lo = 0usize;
        while lo + 1 < level_count && level_sigmas[lo + 1] < target_sigma {
            lo += 1;
        }
        let hi = (lo + 1).min(level_count - 1);
        let span = level_sigmas[hi] - level_sigmas[lo];
        let blend = if span > 1e-5 {
            ((target_sigma - level_sigmas[lo]) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let tint_a = tint_max_a * t.powf(curve);
        let inv_tint_a = 1.0 - tint_a;

        let src_off = sy * row_bytes;
        let lo_row = &levels[lo][src_off..src_off + row_bytes];
        let hi_row = &levels[hi][src_off..src_off + row_bytes];

        let w_hi = (blend * 256.0).round() as u32;
        let w_lo = 256 - w_hi;

        for x in 0..w {
            let i = x * 4;
            let b = ((lo_row[i] as u32 * w_lo + hi_row[i] as u32 * w_hi + 128) >> 8) as f32;
            let g = ((lo_row[i + 1] as u32 * w_lo + hi_row[i + 1] as u32 * w_hi + 128) >> 8)
                as f32;
            let r = ((lo_row[i + 2] as u32 * w_lo + hi_row[i + 2] as u32 * w_hi + 128) >> 8)
                as f32;

            out_row[i] = (b * inv_tint_a + tint_b * tint_a).round().clamp(0.0, 255.0) as u8;
            out_row[i + 1] = (g * inv_tint_a + tint_g * tint_a).round().clamp(0.0, 255.0) as u8;
            out_row[i + 2] = (r * inv_tint_a + tint_r * tint_a).round().clamp(0.0, 255.0) as u8;
            out_row[i + 3] = alpha_u8;
        }
    };

    if out_h >= 16 && w.saturating_mul(out_h) >= 4096 {
        out.par_chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(oy, out_row)| fill_row(oy, out_row));
    } else {
        out.chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(|(oy, out_row)| fill_row(oy, out_row));
    }

    out
}

/// Raw client-area window capture produced on the UI thread (fast GDI `PrintWindow` only)
/// so downsampling and Gaussian blur can run asynchronously off the UI thread.
#[derive(Clone)]
pub struct RawWindowCapture {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

/// Captures the active window's raw BGRA client pixels without blurring.
pub fn capture_raw_window_backdrop() -> Option<RawWindowCapture> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::ptr::null_mut;

        type Hwnd = *mut c_void;
        type Hdc = *mut c_void;
        type Hbitmap = *mut c_void;
        type Hgdiobj = *mut c_void;

        #[repr(C)]
        struct Rect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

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

        const BI_RGB: u32 = 0;
        const DIB_RGB_COLORS: u32 = 0;
        const PW_CLIENTONLY: u32 = 0x1;
        const PW_RENDERFULLCONTENT: u32 = 0x2;

        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetActiveWindow() -> Hwnd;
            fn GetClientRect(hwnd: Hwnd, lp_rect: *mut Rect) -> i32;
            fn PrintWindow(hwnd: Hwnd, hdc_blt: Hdc, n_flags: u32) -> i32;
            fn EnumThreadWindows(
                dw_thread_id: u32,
                lpfn: unsafe extern "system" fn(Hwnd, isize) -> i32,
                l_param: isize,
            ) -> i32;
            fn IsWindowVisible(hwnd: Hwnd) -> i32;
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThreadId() -> u32;
        }

        unsafe extern "system" fn find_visible_thread_hwnd(hwnd: Hwnd, l_param: isize) -> i32 {
            unsafe {
                if IsWindowVisible(hwnd) != 0 {
                    let mut rc = Rect {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetClientRect(hwnd, &mut rc) != 0
                        && (rc.right - rc.left) >= 16
                        && (rc.bottom - rc.top) >= 16
                    {
                        let out = l_param as *mut Hwnd;
                        *out = hwnd;
                        return 0;
                    }
                }
                1
            }
        }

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
            fn GdiFlush() -> i32;
        }

        unsafe {
            let mut hwnd = GetActiveWindow();
            if hwnd.is_null() {
                let mut found: Hwnd = null_mut();
                EnumThreadWindows(
                    GetCurrentThreadId(),
                    find_visible_thread_hwnd,
                    (&mut found as *mut Hwnd) as isize,
                );
                hwnd = found;
            }
            if hwnd.is_null() {
                return None;
            }
            let mut rc = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(hwnd, &mut rc) == 0 {
                return None;
            }
            let w = (rc.right - rc.left).max(0) as usize;
            let h = (rc.bottom - rc.top).max(0) as usize;
            if w < 16 || h < 16 {
                return None;
            }

            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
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
            let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits_void, null_mut(), 0);
            if hbmp.is_null() || bits_void.is_null() {
                DeleteDC(hdc);
                return None;
            }

            let old_bmp = SelectObject(hdc, hbmp);
            let printed = PrintWindow(hwnd, hdc, PW_CLIENTONLY | PW_RENDERFULLCONTENT);
            GdiFlush();

            let captured = if printed != 0 {
                let byte_len = w * h * 4;
                let src = std::slice::from_raw_parts(bits_void as *const u8, byte_len);
                // Reject blank captures (e.g. minimized or restricted GPU surface).
                let has_content = src
                    .chunks_exact(4)
                    .step_by(97)
                    .any(|p| p[0] != 0 || p[1] != 0 || p[2] != 0);
                if has_content {
                    Some(RawWindowCapture {
                        width: w,
                        height: h,
                        bgra: src.to_vec(),
                    })
                } else {
                    None
                }
            } else {
                None
            };

            SelectObject(hdc, old_bmp);
            DeleteObject(hbmp);
            DeleteDC(hdc);
            captured
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Downsamples a raw window capture 2x, applies a GPU or parallel CPU Gaussian blur, and darkens
/// it toward black so modal overlays float over a real frosted backdrop. Safe to run off-thread.
pub fn blur_captured_window_backdrop(
    raw: RawWindowCapture,
    sigma: f32,
    darken_alpha: f32,
) -> Option<Arc<RenderImage>> {
    let w = raw.width;
    let h = raw.height;
    let src = &raw.bgra;
    if w < 16 || h < 16 || src.len() < w.saturating_mul(h).saturating_mul(4) {
        return None;
    }

    let ds = 2usize;
    let dw = (w / ds).max(1);
    let dh = (h / ds).max(1);
    let mut down = vec![0u8; dw * dh * 4];
    let down_row_bytes = dw * 4;
    down.par_chunks_exact_mut(down_row_bytes)
        .enumerate()
        .for_each(|(dy, dst_row)| {
            let sy0 = dy * ds;
            let sy1 = (sy0 + ds).min(h);
            for dx in 0..dw {
                let sx0 = dx * ds;
                let sx1 = (sx0 + ds).min(w);
                let mut sb = 0u32;
                let mut sg = 0u32;
                let mut sr = 0u32;
                let mut cnt = 0u32;
                for sy in sy0..sy1 {
                    let row_off = sy * w * 4;
                    for sx in sx0..sx1 {
                        let idx = row_off + sx * 4;
                        sb += src[idx] as u32;
                        sg += src[idx + 1] as u32;
                        sr += src[idx + 2] as u32;
                        cnt += 1;
                    }
                }
                let cnt = cnt.max(1);
                let di = dx * 4;
                dst_row[di] = (sb / cnt) as u8;
                dst_row[di + 1] = (sg / cnt) as u8;
                dst_row[di + 2] = (sr / cnt) as u8;
                dst_row[di + 3] = 255;
            }
        });

    let keep = (1.0 - darken_alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let blurred = if let Some(gpu_out) = crate::render::gpu_blur::gpu_gaussian_blur_bgra(
        &down,
        dw,
        dh,
        sigma.max(0.5),
        keep,
    ) {
        gpu_out
    } else {
        let mut cpu_out = fast_gaussian_blur_bgra(&down, dw, dh, sigma.max(0.5), 3);
        cpu_out.par_chunks_exact_mut(4).for_each(|px| {
            px[0] = (px[0] as f32 * keep).round().clamp(0.0, 255.0) as u8;
            px[1] = (px[1] as f32 * keep).round().clamp(0.0, 255.0) as u8;
            px[2] = (px[2] as f32 * keep).round().clamp(0.0, 255.0) as u8;
            px[3] = 255;
        });
        cpu_out
    };
    RgbaImage::from_raw(dw as u32, dh as u32, blurred)
        .map(|buf| Arc::new(RenderImage::new(vec![Frame::new(buf)])))
}

/// Captures the active window's client area, downsamples it 2x, applies a smooth Gaussian
/// blur, and darkens it toward black so modal overlays float over a real frosted backdrop.
///
/// Returns `None` on non-Windows platforms or if the window capture fails/is blank.
#[allow(dead_code)]
pub fn capture_blurred_window_backdrop(sigma: f32, darken_alpha: f32) -> Option<Arc<RenderImage>> {
    let raw = capture_raw_window_backdrop()?;
    blur_captured_window_backdrop(raw, sigma, darken_alpha)
}

/// Crops `rect_phys = [x0, y0, x1, y1]` (clamped to window bounds) from a raw window capture,
/// downsamples, applies a smooth Gaussian blur, and darkens it slightly for local glass overlays.
pub fn crop_and_blur_window_region(
    raw: RawWindowCapture,
    rect_phys: [usize; 4],
    sigma: f32,
    darken_alpha: f32,
) -> Option<Arc<RenderImage>> {
    if raw.width < 16 || raw.height < 16 || raw.bgra.len() < raw.width.saturating_mul(raw.height).saturating_mul(4) {
        return None;
    }
    let x0 = rect_phys[0].min(raw.width);
    let y0 = rect_phys[1].min(raw.height);
    let x1 = rect_phys[2].min(raw.width);
    let y1 = rect_phys[3].min(raw.height);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let cw = x1 - x0;
    let ch = y1 - y0;
    if cw < 16 || ch < 16 {
        return None;
    }
    let src_stride = raw.width * 4;
    let dst_stride = cw * 4;
    let mut bgra = vec![0u8; dst_stride * ch];
    for row in 0..ch {
        let src_off = (y0 + row) * src_stride + x0 * 4;
        let dst_off = row * dst_stride;
        bgra[dst_off..dst_off + dst_stride].copy_from_slice(&raw.bgra[src_off..src_off + dst_stride]);
    }
    blur_captured_window_backdrop(
        RawWindowCapture {
            width: cw,
            height: ch,
            bgra,
        },
        sigma,
        darken_alpha,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_for_gauss_matches_target_variance() {
        for sigma in [1.0f32, 3.5, 8.0, 14.0] {
            let boxes = boxes_for_gauss(sigma, 3);
            assert_eq!(boxes.len(), 3);
            for &b in &boxes {
                assert_eq!(b % 2, 1, "box width {b} must be odd");
            }
            let variance: f32 = boxes.iter().map(|&w| ((w * w - 1) as f32) / 12.0).sum();
            let target = sigma * sigma;
            assert!(
                (variance - target).abs() <= target * 0.35 + 1.0,
                "sigma={sigma}, variance={variance}, target={target}, boxes={boxes:?}"
            );
        }
    }

    #[test]
    fn fast_gaussian_blur_preserves_constant_image_and_smooths_step_edge() {
        let (w, h) = (32, 16);
        let constant = vec![142u8; w * h * 4];
        let blurred_const = fast_gaussian_blur_bgra(&constant, w, h, 4.0, 3);
        assert_eq!(blurred_const.len(), constant.len());
        for chunk in blurred_const.chunks_exact(4) {
            assert!((chunk[0] as i32 - 142).abs() <= 1);
            assert!((chunk[1] as i32 - 142).abs() <= 1);
            assert!((chunk[2] as i32 - 142).abs() <= 1);
        }

        let mut step = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 0 } else { 255 };
                let i = (y * w + x) * 4;
                step[i] = v;
                step[i + 1] = v;
                step[i + 2] = v;
                step[i + 3] = 255;
            }
        }
        let blurred_step = fast_gaussian_blur_bgra(&step, w, h, 3.0, 3);
        let mid_row = (h / 2) * w * 4;
        let left_val = blurred_step[mid_row + (w / 2 - 4) * 4];
        let boundary_val = blurred_step[mid_row + (w / 2) * 4];
        let right_val = blurred_step[mid_row + (w / 2 + 4) * 4];
        assert!(left_val < boundary_val && boundary_val < right_val);
        assert!(left_val > 0 && right_val < 255);
    }

    #[test]
    fn crop_and_blur_window_region_clamps_bounds_and_produces_image() {
        let (w, h) = (128usize, 96usize);
        let mut bgra = vec![120u8; w * h * 4];
        for i in (0..bgra.len()).step_by(4) {
            bgra[i + 3] = 255;
        }
        let raw = RawWindowCapture {
            width: w,
            height: h,
            bgra,
        };
        // Intentionally extend past window right/bottom edges to verify clamping.
        let img = crop_and_blur_window_region(raw, [20, 16, 200, 150], 2.5, 0.35);
        assert!(img.is_some());
        let img = img.unwrap();
        let sz = img.size(0);
        assert_eq!(sz.width.0, ((128 - 20) / 2) as i32);
        assert_eq!(sz.height.0, ((96 - 16) / 2) as i32);

        // Degenerate or tiny rect returns None cleanly.
        let empty = RawWindowCapture {
            width: 64,
            height: 64,
            bgra: vec![100u8; 64 * 64 * 4],
        };
        assert!(crop_and_blur_window_region(empty, [10, 10, 15, 15], 2.0, 0.2).is_none());
    }

    #[test]
    fn progressive_gaussian_blur_increases_spread_toward_bottom_and_feathers_top() {
        let w = 48usize;
        let pad_rows = 12usize;
        let out_h = 60usize;
        let full_h = out_h + pad_rows * 2;
        let cfg = ProgressiveBlurConfig {
            downsample: 1,
            edge_feather_px: 12.0,
            tint_opacity: 0.0,
            min_sigma: 0.5,
            max_sigma: 8.0,
            ..ProgressiveBlurConfig::default()
        };

        let mut src = vec![255u8; w * full_h * 4];
        for y in 0..full_h {
            for x in 22..26 {
                let i = (y * w + x) * 4;
                src[i] = 0;
                src[i + 1] = 0;
                src[i + 2] = 0;
            }
        }

        let out = apply_progressive_gaussian_blur(&src, w, full_h, pad_rows, out_h, &cfg);
        assert_eq!(out.len(), w * out_h * 4);

        assert_eq!(out[3], 0);
        assert_eq!(out[(20 * w + 24) * 4 + 3], 255);

        let top_center = out[(2 * w + 24) * 4];
        let bottom_center = out[(58 * w + 24) * 4];
        assert!(
            bottom_center > top_center + 40,
            "expected stronger diffusion at bottom: top={top_center}, bottom={bottom_center}"
        );
    }

    #[test]
    fn blur_edge_top_and_bottom_feather_and_ramp_correctly() {
        let w = 48usize;
        let pad_rows = 12usize;
        let out_h = 60usize;
        let full_h = out_h + pad_rows * 2;
        let mut src = vec![255u8; w * full_h * 4];
        for y in 0..full_h {
            for x in 22..26 {
                let i = (y * w + x) * 4;
                src[i] = 0;
                src[i + 1] = 0;
                src[i + 2] = 0;
            }
        }

        let bottom_cfg = ProgressiveBlurConfig {
            downsample: 1,
            edge_feather_px: 12.0,
            tint_opacity: 0.0,
            min_sigma: 0.5,
            max_sigma: 8.0,
            edge: BlurEdge::Bottom,
            ..ProgressiveBlurConfig::default()
        };
        let bottom_out =
            apply_progressive_gaussian_blur(&src, w, full_h, pad_rows, out_h, &bottom_cfg);
        assert_eq!(bottom_out[3], 0);
        assert_eq!(bottom_out[((out_h - 1) * w + 24) * 4 + 3], 255);

        let top_cfg = ProgressiveBlurConfig {
            edge: BlurEdge::Top,
            ..bottom_cfg
        };
        assert_ne!(bottom_cfg.config_hash(), top_cfg.config_hash());
        let top_out = apply_progressive_gaussian_blur(&src, w, full_h, pad_rows, out_h, &top_cfg);
        assert_eq!(top_out[3], 255);
        assert_eq!(top_out[((out_h - 1) * w + 24) * 4 + 3], 0);

        let top_center = top_out[(2 * w + 24) * 4];
        let bottom_center = top_out[((out_h - 3) * w + 24) * 4];
        assert!(
            top_center > bottom_center + 40,
            "expected stronger diffusion at top: top={top_center}, bottom={bottom_center}"
        );
    }

    #[test]
    fn build_pyramid_and_composite_strip_increases_blur_without_seam() {
        let sharp_w = 120usize;
        let sharp_h = 160usize;
        let mut sharp = vec![255u8; sharp_w * sharp_h * 4];
        // Vertical black bar down center at 2x HiDPI
        for y in 0..sharp_h {
            for x in 56..64 {
                let i = (y * sharp_w + x) * 4;
                sharp[i] = 0;
                sharp[i + 1] = 0;
                sharp[i + 2] = 0;
            }
        }

        let cfg = ProgressiveBlurConfig {
            height_px: 60.0,
            min_sigma: 0.4,
            max_sigma: 8.0,
            downsample: 1,
            edge_feather_px: 12.0,
            tint_opacity: 0.0,
            ..ProgressiveBlurConfig::default()
        };
        let pyr = build_page_gaussian_pyramid(&sharp, sharp_w, sharp_h, 2, 0xf5f5f7, &cfg);
        assert_eq!(pyr.content_w, 60);
        assert_eq!(pyr.content_h, 80);

        let placements = [PagePlacement {
            page_index: 0,
            bounds: [10.0, 0.0, 60.0, 80.0],
        }];
        let (ow, oh, strip) = composite_progressive_blur_strip(
            [0.0, 20.0, 80.0, 60.0],
            &placements,
            &[&pyr],
            0xf5f5f7,
            &cfg,
        );
        assert_eq!((ow, oh), (80, 60));
        assert_eq!(strip[3], 0);
        assert_eq!(strip[(20 * ow + 40) * 4 + 3], 255);

        let top_center = strip[(2 * ow + 40) * 4];
        let bottom_center = strip[(58 * ow + 40) * 4];
        assert!(
            bottom_center > top_center + 30,
            "expected stronger diffusion at bottom of composited strip: top={top_center}, bottom={bottom_center}"
        );
    }

    #[test]
    fn progressive_blur_config_presets_are_valid() {
        for cfg in [
            ProgressiveBlurConfig::default(),
            ProgressiveBlurConfig::pure_optical(),
            ProgressiveBlurConfig::subtle(),
            ProgressiveBlurConfig::strong(),
        ] {
            assert!(cfg.enabled);
            assert!(cfg.height_px > 0.0);
            assert!(cfg.max_sigma >= cfg.min_sigma);
            assert!(cfg.downsample >= 1);
            assert!(cfg.pyramid_levels >= 2);
            assert!(cfg.box_passes >= 1);
            assert!((0.0..=1.0).contains(&cfg.tint_opacity));
        }
    }

    #[test]
    fn live_strip_blur_from_base_matches_pyramid_compositing() {
        let sharp_w = 160usize;
        let sharp_h = 200usize;
        let mut sharp = vec![255u8; sharp_w * sharp_h * 4];
        for y in 0..sharp_h {
            for x in 72..88 {
                let i = (y * sharp_w + x) * 4;
                sharp[i] = 20;
                sharp[i + 1] = 20;
                sharp[i + 2] = 20;
            }
        }

        let cfg = ProgressiveBlurConfig {
            height_px: 64.0,
            min_sigma: 0.4,
            max_sigma: 8.0,
            downsample: 1,
            edge_feather_px: 14.0,
            tint_opacity: 0.12,
            ..ProgressiveBlurConfig::default()
        };
        let base = downsample_page_base_bgra(&sharp, sharp_w, sharp_h, 2, cfg.downsample, 0xf5f5f7);
        let pyr = build_page_gaussian_pyramid_from_base(&base, 0xf5f5f7, &cfg);

        let placements = [PagePlacement {
            page_index: 0,
            bounds: [16.0, 0.0, 80.0, 100.0],
        }];
        let blur_bounds = [0.0, 36.0, 112.0, 64.0];
        let (pw, ph, pyr_strip) =
            composite_progressive_blur_strip(blur_bounds, &placements, &[&pyr], 0xf5f5f7, &cfg);
        let (bw, bh, live_strip) = composite_progressive_blur_strip_from_bases(
            blur_bounds,
            &placements,
            &[Some(&base)],
            0xf5f5f7,
            &cfg,
        );
        assert_eq!((pw, ph), (bw, bh));
        assert_eq!(pyr_strip.len(), live_strip.len());

        let mut max_interior_diff = 0i32;
        for y in 4..(ph - 4) {
            for x in 4..(pw - 4) {
                let idx = (y * pw + x) * 4;
                for c in 0..4 {
                    let d = (pyr_strip[idx + c] as i32 - live_strip[idx + c] as i32).abs();
                    max_interior_diff = max_interior_diff.max(d);
                }
            }
        }
        assert!(
            max_interior_diff <= 3,
            "live strip blur diverged from full pyramid: max_interior_diff={max_interior_diff}"
        );
    }

    #[test]
    fn blit_preview_band_and_gpu_rolling_slot_work() {
        let base = PageBaseBitmap {
            width: 80,
            height: 120,
            bgra: vec![240u8; 80 * 120 * 4],
        };
        let placements = [PagePlacement {
            page_index: 0,
            bounds: [10.0, 0.0, 80.0, 120.0],
        }];
        let band = blit_preview_band_from_bases(0.0, 0.0, 100, 128, 1.0, &placements, &[Some(&base)], 0xf5f5f7);
        assert_eq!(band.len(), 100 * 128 * 4);
        // Inside page (x=20, y=20) should be page color 240
        let inside = (20 * 100 + 20) * 4;
        assert_eq!(band[inside], 240);
        // Outside page (x=2, y=20) should be background 0xf5f5f7 (B=0xf7, G=0xf5, R=0xf5)
        let outside = (20 * 100 + 2) * 4;
        assert_eq!(&band[outside..outside + 3], &[0xf7, 0xf5, 0xf5]);

        if crate::render::gpu_blur::gpu_available() {
            let cfg = ProgressiveBlurConfig::default();
            assert!(crate::render::gpu_blur::gpu_build_rolling_pyramid(
                crate::render::gpu_blur::PREVIEW_BLUR_GPU_SLOT,
                &band,
                100,
                128,
                &cfg,
            ));
            let sliced = crate::render::gpu_blur::gpu_slice_rolling_progressive_strip(
                crate::render::gpu_blur::PREVIEW_BLUR_GPU_SLOT,
                16,
                64,
                &cfg,
            );
            assert!(sliced.is_some());
            assert_eq!(sliced.unwrap().len(), 100 * 64 * 4);
        }
    }
}
