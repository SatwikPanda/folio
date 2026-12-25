use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use gpui::{Hsla, RenderImage, Rgba};

/// 8 perimeter edge colors sampled directly from the active video frame to drive
/// the subtle live ambient glow behind the video.
///
/// Order: top-left, top-mid, top-right, right-mid, bottom-right, bottom-mid,
/// bottom-left, left-mid.
#[derive(Debug, Clone, Copy)]
pub struct VideoAmbientColors {
    pub pods: [Hsla; 8],
}

impl Default for VideoAmbientColors {
    fn default() -> Self {
        let base: Hsla = Rgba {
            r: 0.08,
            g: 0.34,
            b: 0.72,
            a: 1.0,
        }
        .into();
        Self { pods: [base; 8] }
    }
}

pub const LAUNCH_VIDEO_FILE: &str = "local-prism-launch.mp4";
pub const PAGES_VIDEO_FILE: &str = "folio-pages-onboarding.mp4";
pub const MIN_PUBLISH_STEP_100NS: i64 = 120_000;
pub const MAX_LATE_FRAME_TOLERANCE_MS: u64 = 36;
pub const MAX_CONSECUTIVE_LATE_SKIPS: u8 = 2;
pub const MAX_DECODE_OUT_WIDTH: usize = 880;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoPacingDecision {
    Publish { reanchor: bool },
    SleepUntilAndPublish(std::time::Instant),
    SkipIntermediate,
    SkipLate,
}

/// Freeze-proof real-time pacing decision for decoded video frames.
///
/// - Frame 0 (`!published_first`) always publishes immediately and triggers re-anchoring *after*
///   first-frame processing completes so D3D11/shader init latency never counts as lag.
/// - Frames closer than `MIN_PUBLISH_STEP_100NS` (12ms) are skipped cheaply while preserving full
///   60fps playback (`16.67ms` frame step).
/// - Late frames beyond `MAX_LATE_FRAME_TOLERANCE_MS` allow at most `MAX_CONSECUTIVE_LATE_SKIPS`
///   consecutive skips before re-anchoring, making permanent freeze mathematically impossible.
pub fn compute_video_frame_pacing(
    published_first: bool,
    last_published_ts: Option<i64>,
    loop_anchor: Option<(std::time::Instant, i64)>,
    ts_100ns: i64,
    now: std::time::Instant,
    consecutive_late_skips: u8,
) -> VideoPacingDecision {
    use std::time::Duration;

    if !published_first {
        return VideoPacingDecision::Publish { reanchor: true };
    }
    if let Some(last_ts) = last_published_ts
        && ts_100ns >= last_ts
        && (ts_100ns - last_ts) < MIN_PUBLISH_STEP_100NS
    {
        return VideoPacingDecision::SkipIntermediate;
    }
    let Some((anchor_time, anchor_ts)) = loop_anchor else {
        return VideoPacingDecision::Publish { reanchor: true };
    };
    let target_elapsed_ns = (ts_100ns - anchor_ts).max(0).saturating_mul(100) as u64;
    let target_time = anchor_time + Duration::from_nanos(target_elapsed_ns);
    if target_time > now {
        VideoPacingDecision::SleepUntilAndPublish(target_time)
    } else if now.duration_since(target_time) > Duration::from_millis(MAX_LATE_FRAME_TOLERANCE_MS) {
        if consecutive_late_skips >= MAX_CONSECUTIVE_LATE_SKIPS {
            VideoPacingDecision::Publish { reanchor: true }
        } else {
            VideoPacingDecision::SkipLate
        }
    } else {
        VideoPacingDecision::Publish { reanchor: false }
    }
}

/// Normalizes a filesystem path for Windows Media Foundation `MFCreateSourceReaderFromURL`:
/// strips any extended-length `\\?\` prefix and ensures native backslash separators on Windows.
pub fn normalize_windows_media_path(path: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let raw = path.to_string_lossy();
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        PathBuf::from(stripped.replace('/', r"\"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        path.to_path_buf()
    }
}

/// Resolves an onboarding video file across installed, portable, dev workspace, and LocalAppData layouts.
pub fn resolve_video_path_with_exe_dir(exe_dir: Option<&Path>, filename: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::with_capacity(5);
    if let Some(dir) = exe_dir {
        candidates.push(dir.join("assets").join("videos").join(filename));
        candidates.push(dir.join("videos").join(filename));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("videos")
            .join(filename),
    );
    candidates.push(PathBuf::from("assets").join("videos").join(filename));
    if let Some(local_dir) = dirs::data_local_dir() {
        candidates.push(
            local_dir
                .join("prism-local")
                .join("assets")
                .join("videos")
                .join(filename),
        );
    }

    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| normalize_windows_media_path(&p))
}

/// Resolves an onboarding video filename relative to the running executable and fallbacks.
pub fn resolve_video_path(filename: &str) -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    resolve_video_path_with_exe_dir(exe_dir.as_deref(), filename)
}

/// Resolves `assets/videos/local-prism-launch.mp4` across dev and packaged layouts.
#[cfg(test)]
pub fn resolve_onboarding_video_path() -> Option<PathBuf> {
    resolve_video_path(LAUNCH_VIDEO_FILE)
}

/// Fast 2×2 box-filter downscale of a BGRA buffer (writes opaque alpha = 255).
#[cfg(test)]
pub fn downscale_2x_bgra(src: &[u8], src_w: usize, src_h: usize) -> (Vec<u8>, usize, usize) {
    let dst_w = (src_w / 2).max(1);
    let dst_h = (src_h / 2).max(1);
    let mut dst = vec![0u8; dst_w * dst_h * 4];
    for y in 0..dst_h {
        let sy0 = (y * 2).min(src_h - 1);
        let sy1 = (sy0 + 1).min(src_h - 1);
        let row0 = sy0 * src_w * 4;
        let row1 = sy1 * src_w * 4;
        let drow = y * dst_w * 4;
        for x in 0..dst_w {
            let sx0 = (x * 2).min(src_w - 1) * 4;
            let sx1 = (x * 2 + 1).min(src_w - 1) * 4;
            let p00 = row0 + sx0;
            let p01 = row0 + sx1;
            let p10 = row1 + sx0;
            let p11 = row1 + sx1;
            let d = drow + x * 4;
            dst[d] = ((src[p00] as u32 + src[p01] as u32 + src[p10] as u32 + src[p11] as u32) / 4)
                as u8;
            dst[d + 1] = ((src[p00 + 1] as u32
                + src[p01 + 1] as u32
                + src[p10 + 1] as u32
                + src[p11 + 1] as u32)
                / 4) as u8;
            dst[d + 2] = ((src[p00 + 2] as u32
                + src[p01 + 2] as u32
                + src[p10 + 2] as u32
                + src[p11 + 2] as u32)
                / 4) as u8;
            dst[d + 3] = 255;
        }
    }
    (dst, dst_w, dst_h)
}

/// Downscales a possibly strided / bottom-up Media Foundation BGRA sample directly into reusable
/// `dst` with opaque alpha (`255`), avoiding any full-resolution intermediate linear copy.
pub fn downscale_bgra_from_strided_into(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    default_stride: i32,
    max_out_w: usize,
    dst: &mut Vec<u8>,
) -> Option<(usize, usize)> {
    if src_w == 0 || src_h == 0 || max_out_w == 0 {
        return None;
    }
    let row_bytes = src_w * 4;
    let stride_abs = default_stride.unsigned_abs() as usize;
    if stride_abs < row_bytes {
        return None;
    }
    let required = stride_abs.saturating_mul(src_h.saturating_sub(1)) + row_bytes;
    if src.len() < required {
        return None;
    }

    let bottom_up = default_stride < 0;
    let step = src_w.div_ceil(max_out_w).max(1);
    let dst_w = (src_w / step).max(1);
    let dst_h = (src_h / step).max(1);
    let dst_len = dst_w * dst_h * 4;
    if dst.len() != dst_len {
        dst.resize(dst_len, 0);
    }

    let row_off = |y: usize| -> usize {
        let sy = if bottom_up { src_h - 1 - y } else { y };
        sy * stride_abs
    };

    if step == 1 {
        for y in 0..dst_h {
            let srow = row_off(y);
            let drow = y * dst_w * 4;
            dst[drow..drow + row_bytes].copy_from_slice(&src[srow..srow + row_bytes]);
            for px in dst[drow..drow + row_bytes].chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
    } else if step == 2 {
        for y in 0..dst_h {
            let sy0 = (y * 2).min(src_h - 1);
            let sy1 = (sy0 + 1).min(src_h - 1);
            let r0 = row_off(sy0);
            let r1 = row_off(sy1);
            let drow = y * dst_w * 4;
            for x in 0..dst_w {
                let sx0 = (x * 2).min(src_w - 1) * 4;
                let sx1 = (x * 2 + 1).min(src_w - 1) * 4;
                let p00 = r0 + sx0;
                let p01 = r0 + sx1;
                let p10 = r1 + sx0;
                let p11 = r1 + sx1;
                let d = drow + x * 4;
                dst[d] =
                    ((src[p00] as u32 + src[p01] as u32 + src[p10] as u32 + src[p11] as u32) >> 2)
                        as u8;
                dst[d + 1] = ((src[p00 + 1] as u32
                    + src[p01 + 1] as u32
                    + src[p10 + 1] as u32
                    + src[p11 + 1] as u32)
                    >> 2) as u8;
                dst[d + 2] = ((src[p00 + 2] as u32
                    + src[p01 + 2] as u32
                    + src[p10 + 2] as u32
                    + src[p11 + 2] as u32)
                    >> 2) as u8;
                dst[d + 3] = 255;
            }
        }
    } else {
        // Fast 4-corner box average inside each step×step cell
        let half = (step - 1) / 2;
        for y in 0..dst_h {
            let sy0 = (y * step).min(src_h - 1);
            let sy1 = (y * step + half).min(src_h - 1);
            let r0 = row_off(sy0);
            let r1 = row_off(sy1);
            let drow = y * dst_w * 4;
            for x in 0..dst_w {
                let sx0 = (x * step).min(src_w - 1) * 4;
                let sx1 = (x * step + half).min(src_w - 1) * 4;
                let p00 = r0 + sx0;
                let p01 = r0 + sx1;
                let p10 = r1 + sx0;
                let p11 = r1 + sx1;
                let d = drow + x * 4;
                dst[d] =
                    ((src[p00] as u32 + src[p01] as u32 + src[p10] as u32 + src[p11] as u32) >> 2)
                        as u8;
                dst[d + 1] = ((src[p00 + 1] as u32
                    + src[p01 + 1] as u32
                    + src[p10 + 1] as u32
                    + src[p11 + 1] as u32)
                    >> 2) as u8;
                dst[d + 2] = ((src[p00 + 2] as u32
                    + src[p01 + 2] as u32
                    + src[p10 + 2] as u32
                    + src[p11 + 2] as u32)
                    >> 2) as u8;
                dst[d + 3] = 255;
            }
        }
    }

    Some((dst_w, dst_h))
}

/// Samples 8 perimeter edge regions from a BGRA image (outer 14% bands) with subtle
/// saturation boost and safe luminance clamping so the glow feels organic and tasteful.
pub fn sample_ambient_colors_bgra(bgra: &[u8], w: usize, h: usize) -> [Hsla; 8] {
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        return VideoAmbientColors::default().pods;
    }

    let band_x = ((w as f32 * 0.14) as usize).max(1);
    let band_y = ((h as f32 * 0.14) as usize).max(1);
    let third_x = (w / 3).max(1);
    let third_y = (h / 3).max(1);
    let step_x = (w / 48).max(1);
    let step_y = (h / 36).max(1);

    let regions: [(usize, usize, usize, usize); 8] = [
        // 0: top-left
        (0, third_x, 0, band_y),
        // 1: top-mid
        (third_x, (third_x * 2).min(w), 0, band_y),
        // 2: top-right
        ((third_x * 2).min(w), w, 0, band_y),
        // 3: right-mid
        (w.saturating_sub(band_x), w, third_y, (third_y * 2).min(h)),
        // 4: bottom-right
        ((third_x * 2).min(w), w, h.saturating_sub(band_y), h),
        // 5: bottom-mid
        (third_x, (third_x * 2).min(w), h.saturating_sub(band_y), h),
        // 6: bottom-left
        (0, third_x, h.saturating_sub(band_y), h),
        // 7: left-mid
        (0, band_x, third_y, (third_y * 2).min(h)),
    ];

    let mut out = [Hsla::default(); 8];
    for (idx, (x0, x1, y0, y1)) in regions.into_iter().enumerate() {
        let mut sum_r = 0.0_f64;
        let mut sum_g = 0.0_f64;
        let mut sum_b = 0.0_f64;
        let mut count = 0.0_f64;
        let mut y = y0;
        while y < y1 {
            let row = y * w * 4;
            let mut x = x0;
            while x < x1 {
                let p = row + x * 4;
                // BGRA pixel order
                sum_b += bgra[p] as f64 / 255.0;
                sum_g += bgra[p + 1] as f64 / 255.0;
                sum_r += bgra[p + 2] as f64 / 255.0;
                count += 1.0;
                x += step_x;
            }
            y += step_y;
        }
        let (r, g, b) = if count > 0.0 {
            (
                (sum_r / count) as f32,
                (sum_g / count) as f32,
                (sum_b / count) as f32,
            )
        } else {
            (0.08, 0.34, 0.72)
        };
        let mut hsla: Hsla = Rgba { r, g, b, a: 1.0 }.into();
        hsla.s = (hsla.s * 1.18).clamp(0.0, 0.88);
        hsla.l = hsla.l.clamp(0.18, 0.62);
        hsla.a = 1.0;
        out[idx] = hsla;
    }
    out
}

/// Reusable scratch buffers for zero-reallocation per-frame progressive video blur compositing.
#[derive(Default)]
pub struct VideoBlurScratch {
    half_strip: Vec<u8>,
    x_lut: Vec<(usize, usize, u32, u32)>,
    lut_dims: (usize, usize),
}

/// Computes a full-frame BGRA copy of `sharp_bgra` whose bottom 62% is progressively
/// blurred via Direct3D 11 (with CPU fallback) and smoothly faded to **100% transparent**
/// (`alpha = 0`) so no bottom edge or corner seam can ever appear on onboarding Steps 1–3.
///
/// Reuses `scratch` buffers and uses pure `u32` fixed-point bilinear math in the inner loop
/// to stay comfortably within the 16.67 ms 60 fps frame budget.
///
/// Vertical profile over normalized `t ∈ [0, 1]` of the 62% bottom strip:
/// - `t ∈ [0.00, 0.14)`: opaque (`alpha = 255`) while progressive blur feathers in
/// - `t ∈ [0.14, 0.56)`: smoothstep alpha fade `1.0 -> 0.0` with gentle RGB darkening
/// - `t ∈ [0.56, 1.00]`: completely transparent (`b = g = r = a = 0`)
pub fn compute_video_bottom_transparent_blur_bgra_with_scratch(
    sharp_bgra: &[u8],
    w: usize,
    h: usize,
    scratch: &mut VideoBlurScratch,
) -> Option<Vec<u8>> {
    use crate::render::blur::{BlurEdge, ProgressiveBlurConfig, apply_progressive_gaussian_blur};

    if w == 0 || h < 16 || sharp_bgra.len() < w * h * 4 {
        return None;
    }

    let out_h = ((h as f32 * 0.62) as usize).clamp(16, h);
    let out_start_y = h - out_h;
    // Skip blurring rows at t >= 0.56 because they are overwritten with 100% transparent zeros.
    let visible_out_h = (((out_h.saturating_sub(1)) as f32 * 0.56).ceil() as usize + 1).min(out_h);
    let pad_rows = 32usize.min(out_start_y);
    let start_y = out_start_y - pad_rows;
    let full_h = pad_rows + visible_out_h;
    let row_bytes = w * 4;

    // Downsample ONLY the visible strip 2× before running the progressive Gaussian pyramid
    // (~7× less pixel work and far faster GPU readback than blurring full-res + dead bottom rows).
    let hw = (w / 2).max(1);
    let h_pad = (pad_rows / 2).max(if pad_rows > 0 { 1 } else { 0 });
    let h_vis = (visible_out_h / 2).max(1);
    let h_full = h_pad + h_vis;
    let half_len = hw * h_full * 4;
    if scratch.half_strip.len() != half_len {
        scratch.half_strip.resize(half_len, 0);
    }
    let half_strip = &mut scratch.half_strip;
    for hy in 0..h_full {
        let sy0 = (start_y + (hy * 2)).min(start_y + full_h - 1);
        let sy1 = (sy0 + 1).min(start_y + full_h - 1);
        let r0 = sy0 * row_bytes;
        let r1 = sy1 * row_bytes;
        let drow = hy * hw * 4;
        for hx in 0..hw {
            let sx0 = (hx * 2).min(w - 1) * 4;
            let sx1 = (hx * 2 + 1).min(w - 1) * 4;
            let p00 = r0 + sx0;
            let p01 = r0 + sx1;
            let p10 = r1 + sx0;
            let p11 = r1 + sx1;
            let d = drow + hx * 4;
            half_strip[d] = ((sharp_bgra[p00] as u32
                + sharp_bgra[p01] as u32
                + sharp_bgra[p10] as u32
                + sharp_bgra[p11] as u32)
                >> 2) as u8;
            half_strip[d + 1] = ((sharp_bgra[p00 + 1] as u32
                + sharp_bgra[p01 + 1] as u32
                + sharp_bgra[p10 + 1] as u32
                + sharp_bgra[p11 + 1] as u32)
                >> 2) as u8;
            half_strip[d + 2] = ((sharp_bgra[p00 + 2] as u32
                + sharp_bgra[p01 + 2] as u32
                + sharp_bgra[p10 + 2] as u32
                + sharp_bgra[p11 + 2] as u32)
                >> 2) as u8;
            half_strip[d + 3] = 255;
        }
    }

    let config = ProgressiveBlurConfig {
        enabled: true,
        height_px: h_vis as f32,
        min_sigma: 0.0,
        max_sigma: 14.0,
        curve_exponent: 1.35,
        box_passes: 3,
        pyramid_levels: 4,
        downsample: 1,
        edge_feather_px: 22.0,
        tint_rgb: 0,
        tint_opacity: 0.0,
        edge: BlurEdge::Bottom,
    };

    let strip = apply_progressive_gaussian_blur(half_strip, hw, h_full, h_pad, h_vis, &config);
    let h_row_bytes = hw * 4;
    if strip.len() != h_vis * h_row_bytes {
        return None;
    }

    if scratch.lut_dims != (w, hw) {
        let x_scale = if w > 1 {
            (hw.saturating_sub(1)) as f32 / (w - 1) as f32
        } else {
            0.0
        };
        scratch.x_lut.clear();
        scratch.x_lut.reserve(w);
        for x in 0..w {
            let fx = (x as f32 * x_scale).clamp(0.0, (hw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(hw - 1);
            let wx = ((fx - x0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
            let iwx = 256 - wx;
            scratch.x_lut.push((x0 * 4, x1 * 4, iwx, wx));
        }
        scratch.lut_dims = (w, hw);
    }

    let mut out = sharp_bgra.to_vec();
    let denom = (out_h.saturating_sub(1)).max(1) as f32;
    let y_scale = if visible_out_h > 1 {
        (h_vis.saturating_sub(1)) as f32 / (visible_out_h - 1) as f32
    } else {
        0.0
    };
    let x_lut = &scratch.x_lut;

    for y in 0..visible_out_h {
        let t = y as f32 / denom;
        let dst_row = (out_start_y + y) * row_bytes;
        if t >= 0.56 {
            out[dst_row..dst_row + row_bytes].fill(0);
            continue;
        }

        let (alpha_u8, rgb_scale_256) = if t < 0.14 {
            (255u8, 256u32)
        } else {
            let u = ((t - 0.14) / 0.42).clamp(0.0, 1.0);
            let s = u * u * (3.0 - 2.0 * u);
            let vis = (1.0 - s).powf(1.25);
            let scale = 0.25 + 0.75 * vis;
            (
                (vis * 255.0).round().clamp(0.0, 255.0) as u8,
                (scale * 256.0).round().clamp(0.0, 256.0) as u32,
            )
        };

        // Fixed-point bilinear row coordinates inside half-res blurred strip
        let fy = (y as f32 * y_scale).clamp(0.0, (h_vis - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(h_vis - 1);
        let wy = ((fy - y0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
        let iwy = 256 - wy;
        let sr0 = y0 * h_row_bytes;
        let sr1 = y1 * h_row_bytes;

        let out_slice = &mut out[dst_row..dst_row + row_bytes];
        let sharp_slice = &sharp_bgra[dst_row..dst_row + row_bytes];

        for (x, &(x0_off, x1_off, iwx, wx)) in x_lut.iter().enumerate() {
            let w00 = iwx * iwy;
            let w01 = wx * iwy;
            let w10 = iwx * wy;
            let w11 = wx * wy;

            let p00 = sr0 + x0_off;
            let p01 = sr0 + x1_off;
            let p10 = sr1 + x0_off;
            let p11 = sr1 + x1_off;

            let sb = (strip[p00] as u32 * w00
                + strip[p01] as u32 * w01
                + strip[p10] as u32 * w10
                + strip[p11] as u32 * w11
                + 32_768)
                >> 16;
            let sg = (strip[p00 + 1] as u32 * w00
                + strip[p01 + 1] as u32 * w01
                + strip[p10 + 1] as u32 * w10
                + strip[p11 + 1] as u32 * w11
                + 32_768)
                >> 16;
            let sr = (strip[p00 + 2] as u32 * w00
                + strip[p01 + 2] as u32 * w01
                + strip[p10 + 2] as u32 * w10
                + strip[p11 + 2] as u32 * w11
                + 32_768)
                >> 16;
            let sa = (strip[p00 + 3] as u32 * w00
                + strip[p01 + 3] as u32 * w01
                + strip[p10 + 3] as u32 * w10
                + strip[p11 + 3] as u32 * w11
                + 32_768)
                >> 16;

            let d = x * 4;
            let blur_a = sa.min(255);
            let inv_ba = 255 - blur_a;
            let b = (sb * blur_a + sharp_slice[d] as u32 * inv_ba + 127) / 255;
            let g = (sg * blur_a + sharp_slice[d + 1] as u32 * inv_ba + 127) / 255;
            let r = (sr * blur_a + sharp_slice[d + 2] as u32 * inv_ba + 127) / 255;
            out_slice[d] = ((b * rgb_scale_256 + 128) >> 8).min(255) as u8;
            out_slice[d + 1] = ((g * rgb_scale_256 + 128) >> 8).min(255) as u8;
            out_slice[d + 2] = ((r * rgb_scale_256 + 128) >> 8).min(255) as u8;
            out_slice[d + 3] = alpha_u8;
        }
    }

    if visible_out_h < out_h {
        let zero_start = (out_start_y + visible_out_h) * row_bytes;
        out[zero_start..].fill(0);
    }

    Some(out)
}

#[cfg(test)]
pub fn compute_video_bottom_transparent_blur_bgra(
    sharp_bgra: &[u8],
    w: usize,
    h: usize,
) -> Option<Vec<u8>> {
    let mut scratch = VideoBlurScratch::default();
    compute_video_bottom_transparent_blur_bgra_with_scratch(sharp_bgra, w, h, &mut scratch)
}

/// Builds a GPUI [`RenderImage`] whose bottom progressively blurs and fades to transparent,
/// reusing `scratch` buffers across frames.
#[cfg(target_os = "windows")]
pub fn build_video_bottom_transparent_blur_with_scratch(
    sharp_bgra: &[u8],
    w: usize,
    h: usize,
    scratch: &mut VideoBlurScratch,
) -> Option<Arc<RenderImage>> {
    use image::{Frame, RgbaImage};

    let blurred_bgra =
        compute_video_bottom_transparent_blur_bgra_with_scratch(sharp_bgra, w, h, scratch)?;
    let img_buf = RgbaImage::from_raw(w as u32, h as u32, blurred_bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(img_buf)])))
}

/// Exponential moving average smoothing in RGB space so ambient glow never flickers.
pub fn ema_blend_colors(prev: &mut [Hsla; 8], next: &[Hsla; 8], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    for (p, n) in prev.iter_mut().zip(next.iter()) {
        let pr: Rgba = (*p).into();
        let nr: Rgba = (*n).into();
        let blended = Rgba {
            r: pr.r + (nr.r - pr.r) * a,
            g: pr.g + (nr.g - pr.g) * a,
            b: pr.b + (nr.b - pr.b) * a,
            a: 1.0,
        };
        *p = blended.into();
    }
}

struct SharedVideoSlot {
    latest_blurred_frame: Option<Arc<RenderImage>>,
    retired: Vec<Arc<RenderImage>>,
    ambient: VideoAmbientColors,
}

impl Default for SharedVideoSlot {
    fn default() -> Self {
        Self {
            latest_blurred_frame: None,
            retired: Vec::new(),
            ambient: VideoAmbientColors::default(),
        }
    }
}

pub struct VideoPlayer {
    slot: Arc<Mutex<SharedVideoSlot>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    current_blurred_frame: Option<Arc<RenderImage>>,
    current_ambient: VideoAmbientColors,
}

impl VideoPlayer {
    /// Starts decoding the requested onboarding video filename (falling back to the launch video).
    pub fn start_onboarding_video_named(filename: &str) -> Option<Self> {
        let path = resolve_video_path(filename).or_else(|| resolve_video_path(LAUNCH_VIDEO_FILE))?;
        Self::start_path(path)
    }

    pub fn start_path(path: PathBuf) -> Option<Self> {
        let slot = Arc::new(Mutex::new(SharedVideoSlot::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let slot_bg = slot.clone();
        let stop_bg = stop.clone();

        let worker = std::thread::Builder::new()
            .name("folio-onboarding-video".to_string())
            .spawn(move || {
                #[cfg(target_os = "windows")]
                {
                    if let Err(err) = win32_mf::run_decode_loop(&path, &slot_bg, &stop_bg) {
                        eprintln!("video decode stopped: {err}");
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = (path, slot_bg, stop_bg);
                }
            })
            .ok()?;

        Some(Self {
            slot,
            stop,
            worker: Some(worker),
            current_blurred_frame: None,
            current_ambient: VideoAmbientColors::default(),
        })
    }

    /// Polls for any newly decoded transparent-blurred frame, queueing superseded
    /// textures into `pending_drops` so GPUI releases them safely via `cx.drop_image`.
    pub fn poll_frame(
        &mut self,
        pending_drops: &mut Vec<Arc<RenderImage>>,
    ) -> (Option<Arc<RenderImage>>, VideoAmbientColors) {
        if let Ok(mut guard) = self.slot.lock() {
            if !guard.retired.is_empty() {
                pending_drops.append(&mut guard.retired);
            }
            if let Some(next_blurred) = guard.latest_blurred_frame.take() {
                if let Some(old) = self.current_blurred_frame.replace(next_blurred) {
                    pending_drops.push(old);
                }
            }
            self.current_ambient = guard.ambient;
        }
        (self.current_blurred_frame.clone(), self.current_ambient)
    }

    /// Signals the decode thread to exit and queues all cached frames for GPU disposal.
    pub fn stop_and_drain(&mut self, pending_drops: &mut Vec<Arc<RenderImage>>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(old) = self.current_blurred_frame.take() {
            pending_drops.push(old);
        }
        if let Ok(mut guard) = self.slot.lock() {
            if let Some(old) = guard.latest_blurred_frame.take() {
                pending_drops.push(old);
            }
            pending_drops.append(&mut guard.retired);
        }
        let _ = self.worker.take();
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(target_os = "windows")]
mod win32_mf {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::{
        MAX_DECODE_OUT_WIDTH, SharedVideoSlot, VideoAmbientColors, VideoBlurScratch,
        VideoPacingDecision, build_video_bottom_transparent_blur_with_scratch,
        compute_video_frame_pacing, downscale_bgra_from_strided_into, ema_blend_colors,
        sample_ambient_colors_bgra,
    };

    type HResult = i32;
    const S_OK: HResult = 0;
    const COINIT_MULTITHREADED: u32 = 0;
    const MF_VERSION: u32 = 0x0002_0070;
    const MFSTARTUP_NOSOCKET: u32 = 1;
    const MF_SOURCE_READER_ALL_STREAMS: u32 = 0xFFFF_FFFE;
    const MF_SOURCE_READER_FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
    const MF_SOURCE_READERF_ENDOFSTREAM: u32 = 0x2;
    const MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED: u32 = 0x20;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const GUID_NULL: Guid = Guid {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };

    const MF_MT_MAJOR_TYPE: Guid = Guid {
        data1: 0x48eba18e,
        data2: 0xf8c9,
        data3: 0x4687,
        data4: [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f],
    };
    const MF_MT_SUBTYPE: Guid = Guid {
        data1: 0xf7e34c9a,
        data2: 0x42e8,
        data3: 0x4714,
        data4: [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
    };
    const MF_MT_FRAME_SIZE: Guid = Guid {
        data1: 0x1652c33d,
        data2: 0xd6b2,
        data3: 0x4012,
        data4: [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
    };
    const MF_MT_DEFAULT_STRIDE: Guid = Guid {
        data1: 0x644b4e48,
        data2: 0x1e02,
        data3: 0x4516,
        data4: [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6],
    };
    const MF_MEDIA_TYPE_VIDEO: Guid = Guid {
        data1: 0x73646976,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    };
    // D3DFMT_X8R8G8B8 = 22
    const MF_VIDEO_FORMAT_RGB32: Guid = Guid {
        data1: 22,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71],
    };
    const MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING: Guid = Guid {
        data1: 0xfb394f3d,
        data2: 0xccf1,
        data3: 0x42ee,
        data4: [0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d],
    };
    const MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS: Guid = Guid {
        data1: 0xa634a91c,
        data2: 0x822b,
        data3: 0x41b9,
        data4: [0xa4, 0x94, 0x4d, 0xe4, 0x64, 0x36, 0x12, 0xb0],
    };
    const MF_LOW_LATENCY: Guid = Guid {
        data1: 0x9c27891a,
        data2: 0xed7a,
        data3: 0x40e1,
        data4: [0x88, 0xe8, 0xb2, 0x27, 0x27, 0xa0, 0x24, 0xee],
    };

    #[repr(C)]
    struct PropVariantI64 {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        hval: i64,
        pad: u64,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(u_period: u32) -> u32;
        fn timeEndPeriod(u_period: u32) -> u32;
    }

    pub(super) struct TimePeriodGuard(bool);

    impl TimePeriodGuard {
        pub(super) fn enable_1ms() -> Self {
            let ok = unsafe { timeBeginPeriod(1) } == 0;
            Self(ok)
        }
    }

    impl Drop for TimePeriodGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    let _ = timeEndPeriod(1);
                }
            }
        }
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> HResult;
        fn CoUninitialize();
    }

    #[link(name = "mfplat")]
    unsafe extern "system" {
        fn MFStartup(version: u32, dw_flags: u32) -> HResult;
        fn MFShutdown() -> HResult;
        fn MFCreateAttributes(pp_attr: *mut *mut c_void, c_initial_size: u32) -> HResult;
        fn MFCreateMediaType(pp_type: *mut *mut c_void) -> HResult;
    }

    #[link(name = "mfreadwrite")]
    unsafe extern "system" {
        fn MFCreateSourceReaderFromURL(
            pwsz_url: *const u16,
            p_attributes: *mut c_void,
            pp_source_reader: *mut *mut c_void,
        ) -> HResult;
    }

    #[inline]
    unsafe fn com_vtable(obj: *mut c_void) -> *const *const c_void {
        unsafe { *(obj as *const *const *const c_void) }
    }

    #[inline]
    unsafe fn com_release(obj: *mut c_void) {
        if !obj.is_null() {
            unsafe {
                let release: extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*com_vtable(obj).add(2));
                release(obj);
            }
        }
    }

    struct ComGuard(*mut c_void);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { com_release(self.0) };
        }
    }

    unsafe fn attr_get_uint32(obj: *mut c_void, key: &Guid) -> Option<u32> {
        let mut val = 0u32;
        let get_u32: extern "system" fn(*mut c_void, *const Guid, *mut u32) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(obj).add(7)) };
        if get_u32(obj, key, &mut val) >= 0 {
            Some(val)
        } else {
            None
        }
    }

    unsafe fn attr_get_uint64(obj: *mut c_void, key: &Guid) -> Option<u64> {
        let mut val = 0u64;
        let get_u64: extern "system" fn(*mut c_void, *const Guid, *mut u64) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(obj).add(8)) };
        if get_u64(obj, key, &mut val) >= 0 {
            Some(val)
        } else {
            None
        }
    }

    unsafe fn attr_set_uint32(obj: *mut c_void, key: &Guid, val: u32) -> HResult {
        let set_u32: extern "system" fn(*mut c_void, *const Guid, u32) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(obj).add(21)) };
        set_u32(obj, key, val)
    }

    unsafe fn attr_set_guid(obj: *mut c_void, key: &Guid, val: &Guid) -> HResult {
        let set_guid: extern "system" fn(*mut c_void, *const Guid, *const Guid) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(obj).add(24)) };
        set_guid(obj, key, val)
    }

    unsafe fn reader_set_stream_selection(
        reader: *mut c_void,
        stream_idx: u32,
        selected: i32,
    ) -> HResult {
        let f: extern "system" fn(*mut c_void, u32, i32) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(reader).add(4)) };
        f(reader, stream_idx, selected)
    }

    unsafe fn reader_get_current_media_type(
        reader: *mut c_void,
        stream_idx: u32,
    ) -> Result<*mut c_void, HResult> {
        let mut mt: *mut c_void = null_mut();
        let f: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(reader).add(6)) };
        let hr = f(reader, stream_idx, &mut mt);
        if hr < 0 || mt.is_null() {
            Err(hr)
        } else {
            Ok(mt)
        }
    }

    unsafe fn reader_set_current_media_type(
        reader: *mut c_void,
        stream_idx: u32,
        mt: *mut c_void,
    ) -> HResult {
        let f: extern "system" fn(*mut c_void, u32, *mut u32, *mut c_void) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(reader).add(7)) };
        f(reader, stream_idx, null_mut(), mt)
    }

    unsafe fn reader_set_position_zero(reader: *mut c_void) -> HResult {
        let pv = PropVariantI64 {
            vt: 20, // VT_I8
            reserved1: 0,
            reserved2: 0,
            reserved3: 0,
            hval: 0,
            pad: 0,
        };
        let f: extern "system" fn(*mut c_void, *const Guid, *const PropVariantI64) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(reader).add(8)) };
        f(reader, &GUID_NULL, &pv)
    }

    unsafe fn reader_read_sample(
        reader: *mut c_void,
        stream_idx: u32,
    ) -> Result<(u32, i64, *mut c_void), HResult> {
        let mut actual_idx = 0u32;
        let mut flags = 0u32;
        let mut ts = 0i64;
        let mut sample: *mut c_void = null_mut();
        let f: extern "system" fn(
            *mut c_void,
            u32,
            u32,
            *mut u32,
            *mut u32,
            *mut i64,
            *mut *mut c_void,
        ) -> HResult = unsafe { std::mem::transmute(*com_vtable(reader).add(9)) };
        let hr = f(
            reader,
            stream_idx,
            0,
            &mut actual_idx,
            &mut flags,
            &mut ts,
            &mut sample,
        );
        if hr < 0 {
            Err(hr)
        } else {
            Ok((flags, ts, sample))
        }
    }

    unsafe fn sample_to_contiguous_buffer(sample: *mut c_void) -> Result<*mut c_void, HResult> {
        let mut buf: *mut c_void = null_mut();
        let f: extern "system" fn(*mut c_void, *mut *mut c_void) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(sample).add(41)) };
        let hr = f(sample, &mut buf);
        if hr < 0 || buf.is_null() {
            Err(hr)
        } else {
            Ok(buf)
        }
    }

    unsafe fn buffer_lock(buf: *mut c_void) -> Result<(*const u8, u32), HResult> {
        let mut ptr: *mut u8 = null_mut();
        let mut max_len = 0u32;
        let mut cur_len = 0u32;
        let f: extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(buf).add(3)) };
        let hr = f(buf, &mut ptr, &mut max_len, &mut cur_len);
        if hr < 0 || ptr.is_null() {
            Err(hr)
        } else {
            Ok((ptr, cur_len))
        }
    }

    unsafe fn buffer_unlock(buf: *mut c_void) {
        let f: extern "system" fn(*mut c_void) -> HResult =
            unsafe { std::mem::transmute(*com_vtable(buf).add(4)) };
        let _ = f(buf);
    }

    pub fn run_decode_loop(
        path: &Path,
        slot: &Arc<Mutex<SharedVideoSlot>>,
        stop: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        // Request 1 ms Windows timer resolution so 60 fps (16.67 ms) sleeps don't snap to 15.6 ms ticks.
        let _timer_guard = TimePeriodGuard::enable_1ms();

        let co_hr = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
        let co_inited = co_hr >= 0;

        let mf_hr = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
        if mf_hr < 0 {
            if co_inited {
                unsafe { CoUninitialize() };
            }
            return Err(format!("MFStartup failed: 0x{mf_hr:08x}"));
        }

        let res = decode_inner(path, slot, stop);

        unsafe {
            let _ = MFShutdown();
            if co_inited {
                CoUninitialize();
            }
        }
        res
    }

    fn open_source_reader(
        normalized_path: &Path,
        enable_hw: bool,
    ) -> Result<(ComGuard, usize, usize, i32), String> {
        let mut attr_ptr: *mut c_void = null_mut();
        let hr = unsafe { MFCreateAttributes(&mut attr_ptr, 3) };
        if hr < 0 || attr_ptr.is_null() {
            return Err(format!("MFCreateAttributes failed: 0x{hr:08x}"));
        }
        let _attr_guard = ComGuard(attr_ptr);
        unsafe {
            let _ = attr_set_uint32(attr_ptr, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
            let _ = attr_set_uint32(attr_ptr, &MF_LOW_LATENCY, 1);
            if enable_hw {
                let _ = attr_set_uint32(attr_ptr, &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            }
        }

        let wide_url: Vec<u16> = normalized_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut reader_ptr: *mut c_void = null_mut();
        let hr = unsafe { MFCreateSourceReaderFromURL(wide_url.as_ptr(), attr_ptr, &mut reader_ptr) };
        if hr < 0 || reader_ptr.is_null() {
            return Err(format!(
                "MFCreateSourceReaderFromURL({}) failed: 0x{hr:08x}",
                normalized_path.display()
            ));
        }
        let reader_guard = ComGuard(reader_ptr);

        // Disable audio/other streams so only the first video stream is demuxed.
        unsafe {
            let _ = reader_set_stream_selection(reader_ptr, MF_SOURCE_READER_ALL_STREAMS, 0);
            let _ = reader_set_stream_selection(reader_ptr, MF_SOURCE_READER_FIRST_VIDEO_STREAM, 1);
        }

        // Configure RGB32 output on first video stream
        let mut out_mt_ptr: *mut c_void = null_mut();
        let hr = unsafe { MFCreateMediaType(&mut out_mt_ptr) };
        if hr < 0 || out_mt_ptr.is_null() {
            return Err(format!("MFCreateMediaType failed: 0x{hr:08x}"));
        }
        let _out_mt_guard = ComGuard(out_mt_ptr);
        unsafe {
            let _ = attr_set_guid(out_mt_ptr, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO);
            let _ = attr_set_guid(out_mt_ptr, &MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_RGB32);
            let set_hr = reader_set_current_media_type(
                reader_ptr,
                MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                out_mt_ptr,
            );
            if set_hr < 0 {
                return Err(format!("SetCurrentMediaType(RGB32) failed: 0x{set_hr:08x}"));
            }
        }

        let (src_w, src_h, default_stride) = read_video_geometry(reader_ptr)?;
        Ok((reader_guard, src_w, src_h, default_stride))
    }

    fn read_video_geometry(reader_ptr: *mut c_void) -> Result<(usize, usize, i32), String> {
        let cur_mt = unsafe {
            reader_get_current_media_type(reader_ptr, MF_SOURCE_READER_FIRST_VIDEO_STREAM)
        }
        .map_err(|e| format!("GetCurrentMediaType failed: 0x{e:08x}"))?;
        let _cur_mt_guard = ComGuard(cur_mt);

        let frame_size = unsafe { attr_get_uint64(cur_mt, &MF_MT_FRAME_SIZE) }
            .ok_or_else(|| "MF_MT_FRAME_SIZE missing".to_string())?;
        let src_w = (frame_size >> 32) as usize;
        let src_h = (frame_size & 0xFFFF_FFFF) as usize;
        if src_w == 0 || src_h == 0 {
            return Err(format!("Invalid video frame size {src_w}x{src_h}"));
        }
        let default_stride = unsafe { attr_get_uint32(cur_mt, &MF_MT_DEFAULT_STRIDE) }
            .map(|u| u as i32)
            .unwrap_or((src_w * 4) as i32);
        Ok((src_w, src_h, default_stride))
    }

    fn decode_inner(
        path: &Path,
        slot: &Arc<Mutex<SharedVideoSlot>>,
        stop: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        let normalized_path = super::normalize_windows_media_path(path);
        let mut downscaled_bgra: Vec<u8> = Vec::new();
        let mut blur_scratch = VideoBlurScratch::default();
        let mut smoothed_ambient = VideoAmbientColors::default().pods;
        let mut ambient_initialized = false;
        let mut use_hw = true;

        while !stop.load(Ordering::Relaxed) {
            let (reader_guard, mut src_w, mut src_h, mut default_stride) =
                match open_source_reader(&normalized_path, use_hw) {
                    Ok(ok) => ok,
                    Err(_) if use_hw => {
                        use_hw = false;
                        open_source_reader(&normalized_path, false)?
                    }
                    Err(e) => return Err(e),
                };
            let reader_ptr = reader_guard.0;

            let mut loop_anchor: Option<(Instant, i64)> = None;
            let mut last_published_ts: Option<i64> = None;
            let mut published_first = false;
            let mut consecutive_late_skips: u8 = 0;

            while !stop.load(Ordering::Relaxed) {
                let (flags, ts_100ns, sample_ptr) = unsafe {
                    reader_read_sample(reader_ptr, MF_SOURCE_READER_FIRST_VIDEO_STREAM)
                }
                .map_err(|e| format!("ReadSample failed: 0x{e:08x}"))?;

                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) != 0
                    && let Ok((nw, nh, ns)) = read_video_geometry(reader_ptr)
                {
                    src_w = nw;
                    src_h = nh;
                    default_stride = ns;
                }

                if (flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0 {
                    if !sample_ptr.is_null() {
                        unsafe { com_release(sample_ptr) };
                    }
                    let seek_hr = unsafe { reader_set_position_zero(reader_ptr) };
                    loop_anchor = None;
                    last_published_ts = None;
                    consecutive_late_skips = 0;
                    if seek_hr < 0 {
                        // Break inner loop to reopen reader cleanly
                        break;
                    }
                    continue;
                }
                if sample_ptr.is_null() {
                    continue;
                }
                let _sample_guard = ComGuard(sample_ptr);

                let decision = compute_video_frame_pacing(
                    published_first,
                    last_published_ts,
                    loop_anchor,
                    ts_100ns,
                    Instant::now(),
                    consecutive_late_skips,
                );
                let mut reanchor_after_publish = false;
                match decision {
                    VideoPacingDecision::SkipIntermediate => continue,
                    VideoPacingDecision::SkipLate => {
                        consecutive_late_skips = consecutive_late_skips.saturating_add(1);
                        continue;
                    }
                    VideoPacingDecision::SleepUntilAndPublish(target_time) => {
                        while !stop.load(Ordering::Relaxed) {
                            let now = Instant::now();
                            if now >= target_time {
                                break;
                            }
                            let left = target_time.duration_since(now);
                            if left > Duration::from_millis(2) {
                                std::thread::sleep(
                                    left.saturating_sub(Duration::from_millis(1))
                                        .min(Duration::from_millis(6)),
                                );
                            } else {
                                std::thread::yield_now();
                            }
                        }
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                    }
                    VideoPacingDecision::Publish { reanchor } => {
                        reanchor_after_publish = reanchor;
                    }
                }

                let Ok(buf_ptr) = (unsafe { sample_to_contiguous_buffer(sample_ptr) }) else {
                    continue;
                };
                let _buf_guard = ComGuard(buf_ptr);
                let Ok((data_ptr, cur_len)) = (unsafe { buffer_lock(buf_ptr) }) else {
                    continue;
                };

                let src_slice = unsafe { std::slice::from_raw_parts(data_ptr, cur_len as usize) };
                let scaled = downscale_bgra_from_strided_into(
                    src_slice,
                    src_w,
                    src_h,
                    default_stride,
                    MAX_DECODE_OUT_WIDTH,
                    &mut downscaled_bgra,
                );
                unsafe { buffer_unlock(buf_ptr) };

                let Some((out_w, out_h)) = scaled else {
                    continue;
                };

                // Sample true un-faded perimeter colors from the downscaled sharp frame.
                let next_ambient = sample_ambient_colors_bgra(&downscaled_bgra, out_w, out_h);
                if !ambient_initialized {
                    smoothed_ambient = next_ambient;
                    ambient_initialized = true;
                } else {
                    ema_blend_colors(&mut smoothed_ambient, &next_ambient, 0.075);
                }

                // Publish only the single transparent-blurred frame used by all onboarding steps.
                if let Some(bf) = build_video_bottom_transparent_blur_with_scratch(
                    &downscaled_bgra,
                    out_w,
                    out_h,
                    &mut blur_scratch,
                ) && let Ok(mut guard) = slot.lock()
                {
                    if let Some(old_bf) = guard.latest_blurred_frame.replace(bf) {
                        guard.retired.push(old_bf);
                    }
                    guard.ambient = VideoAmbientColors {
                        pods: smoothed_ambient,
                    };
                }

                published_first = true;
                last_published_ts = Some(ts_100ns);
                consecutive_late_skips = 0;
                if reanchor_after_publish {
                    // Anchor AFTER processing finishes so Frame 0 D3D11 init latency never counts as lag.
                    loop_anchor = Some((Instant::now(), ts_100ns));
                }

                let _ = S_OK;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_local_prism_launch_video_in_workspace() {
        let path = resolve_onboarding_video_path();
        assert!(path.is_some(), "expected local-prism-launch.mp4 to exist");
        let p = path.unwrap();
        assert!(p.ends_with(LAUNCH_VIDEO_FILE));
    }

    #[test]
    fn resolves_folio_pages_onboarding_video_in_workspace() {
        let path = resolve_video_path(PAGES_VIDEO_FILE);
        assert!(path.is_some(), "expected folio-pages-onboarding.mp4 to exist");
        let p = path.unwrap();
        assert!(p.ends_with(PAGES_VIDEO_FILE));
    }

    #[test]
    fn resolve_video_path_prefers_installed_beside_exe_over_manifest() {
        let tmp = std::env::temp_dir().join(format!("folio_vid_test_{}", std::process::id()));
        let vid_dir = tmp.join("assets").join("videos");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&vid_dir).expect("create temp vid dir");
        let fake_mp4 = vid_dir.join(PAGES_VIDEO_FILE);
        std::fs::write(&fake_mp4, b"fake").expect("write temp mp4");

        let resolved =
            resolve_video_path_with_exe_dir(Some(&tmp), PAGES_VIDEO_FILE).expect("should resolve");
        assert_eq!(resolved, normalize_windows_media_path(&fake_mp4));
        #[cfg(target_os = "windows")]
        {
            let s = resolved.to_string_lossy();
            assert!(!s.contains('/'), "expected backslash path, got {s}");
            assert!(!s.starts_with(r"\\?\"), "expected stripped prefix, got {s}");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn downscale_2x_bgra_averages_blocks_and_forces_opaque_alpha() {
        // 4x2 BGRA image: left 2x2 is (0, 0, 200, 0), right 2x2 is (100, 50, 0, 10)
        let mut src = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            for x in 0..2 {
                let i = (y * 4 + x) * 4;
                src[i] = 0;
                src[i + 1] = 0;
                src[i + 2] = 200;
                src[i + 3] = 0;
            }
            for x in 2..4 {
                let i = (y * 4 + x) * 4;
                src[i] = 100;
                src[i + 1] = 50;
                src[i + 2] = 0;
                src[i + 3] = 10;
            }
        }
        let (dst, dw, dh) = downscale_2x_bgra(&src, 4, 2);
        assert_eq!((dw, dh), (2, 1));
        assert_eq!(&dst[0..4], &[0, 0, 200, 255]);
        assert_eq!(&dst[4..8], &[100, 50, 0, 255]);
    }

    #[test]
    fn sample_ambient_colors_bgra_tracks_perimeter_hues() {
        let (w, h) = (30usize, 20usize);
        let mut bgra = vec![0u8; w * h * 4];
        // Fill pure vivid blue (B=235, G=120, R=20)
        for px in bgra.chunks_exact_mut(4) {
            px[0] = 235;
            px[1] = 120;
            px[2] = 20;
            px[3] = 255;
        }
        let pods = sample_ambient_colors_bgra(&bgra, w, h);
        for c in pods {
            assert!(c.h > 0.50 && c.h < 0.70, "expected blue hue, got {}", c.h);
            assert!(c.l >= 0.18 && c.l <= 0.62, "l out of clamp: {}", c.l);
        }

        // Blend toward warm orange
        let mut orange_buf = vec![0u8; w * h * 4];
        for px in orange_buf.chunks_exact_mut(4) {
            px[0] = 20;
            px[1] = 120;
            px[2] = 240;
            px[3] = 255;
        }
        let orange = sample_ambient_colors_bgra(&orange_buf, w, h);
        let mut blended = pods;
        let before_rgb: Rgba = blended[0].into();
        ema_blend_colors(&mut blended, &orange, 0.5);
        let after_rgb: Rgba = blended[0].into();
        assert!(after_rgb.r > before_rgb.r, "EMA should shift red upward");
        assert!(after_rgb.b < before_rgb.b, "EMA should shift blue downward");
    }

    #[test]
    fn transparent_blur_frame_keeps_sharp_source_and_fades_bottom_to_zero_alpha() {
        let (w, h) = (64usize, 64usize);
        let mut bgra = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                bgra[i] = 250; // bright cyan/white stripes
                bgra[i + 1] = if (x / 4) % 2 == 0 { 240 } else { 40 };
                bgra[i + 2] = 200;
                bgra[i + 3] = 255;
            }
        }
        let sharp_copy = bgra.clone();
        let blurred = compute_video_bottom_transparent_blur_bgra(&bgra, w, h).expect("blurred");

        // Original sharp buffer is completely untouched
        assert_eq!(bgra, sharp_copy);
        assert_eq!(blurred.len(), bgra.len());

        // Top row stays untouched & opaque
        assert_eq!(&blurred[0..w * 4], &sharp_copy[0..w * 4]);

        // Bottom row is completely transparent (alpha = 0)
        let last_row = (h - 1) * w * 4;
        assert_eq!(blurred[last_row], 0);
        assert_eq!(blurred[last_row + 1], 0);
        assert_eq!(blurred[last_row + 2], 0);
        assert_eq!(blurred[last_row + 3], 0, "bottom row must be transparent");
    }

    #[test]
    fn downscale_bgra_from_strided_handles_bottom_up_and_multi_scale() {
        // 4x2 source with 4 extra padding bytes per row (stride = 20, negative => bottom-up)
        let src_w = 4usize;
        let src_h = 2usize;
        let stride = 20usize;
        let mut buf = vec![0u8; stride * src_h];
        // Bottom row in memory (sy=0 => visual top) filled with red (0,0,255,0)
        for x in 0..src_w {
            let p = stride + x * 4;
            buf[p] = 0;
            buf[p + 1] = 0;
            buf[p + 2] = 255;
            buf[p + 3] = 0;
        }
        // Top row in memory (sy=1 => visual bottom) filled with blue (255,0,0,0)
        for x in 0..src_w {
            let p = x * 4;
            buf[p] = 255;
            buf[p + 1] = 0;
            buf[p + 2] = 0;
            buf[p + 3] = 0;
        }

        let mut dst = Vec::new();
        let (dw, dh) =
            downscale_bgra_from_strided_into(&buf, src_w, src_h, -(stride as i32), 2, &mut dst)
                .expect("should downscale");
        assert_eq!((dw, dh), (2, 1));
        // Average of red (0,0,255) and blue (255,0,0) with alpha forced to 255
        assert_eq!(&dst[0..4], &[127, 0, 127, 255]);
        assert_eq!(&dst[4..8], &[127, 0, 127, 255]);
    }

    #[test]
    fn video_pacing_reanchors_after_consecutive_late_frames_never_freezes() {
        use std::time::{Duration, Instant};

        let t0 = Instant::now();
        // Frame 0 always publishes & reanchors
        assert_eq!(
            compute_video_frame_pacing(false, None, None, 0, t0, 0),
            VideoPacingDecision::Publish { reanchor: true }
        );
        // Sub-12ms duplicate timestamp is skipped cheaply
        assert_eq!(
            compute_video_frame_pacing(true, Some(0), Some((t0, 0)), 50_000, t0, 0),
            VideoPacingDecision::SkipIntermediate
        );
        // Standard 60fps frame (16.67ms) is NEVER skipped — paced via SleepUntilAndPublish
        let target_60fps = t0 + Duration::from_nanos(166_667 * 100);
        assert_eq!(
            compute_video_frame_pacing(true, Some(0), Some((t0, 0)), 166_667, t0, 0),
            VideoPacingDecision::SleepUntilAndPublish(target_60fps)
        );
        // Late frame skips up to MAX_CONSECUTIVE_LATE_SKIPS then re-anchors instead of freezing
        let late_now = t0 + Duration::from_millis(200);
        assert_eq!(
            compute_video_frame_pacing(true, Some(0), Some((t0, 0)), 333_333, late_now, 0),
            VideoPacingDecision::SkipLate
        );
        assert_eq!(
            compute_video_frame_pacing(true, Some(0), Some((t0, 0)), 500_000, late_now, 2),
            VideoPacingDecision::Publish { reanchor: true }
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn onboarding_videos_decode_and_blur_at_high_fps_without_stalling() {
        use std::time::{Duration, Instant};

        let _timer = win32_mf::TimePeriodGuard::enable_1ms();
        // Headless CI runners lack hardware H.264 decode and run unoptimized debug tests in
        // parallel on shared vCPUs (~17 fps software decode+blur), so enforce a continuous
        // non-stalling floor on CI while keeping strict local FPS regression checks.
        let is_ci = std::env::var_os("CI").is_some();
        let min_frames = match (cfg!(debug_assertions), is_ci) {
            (true, true) => 10,
            (true, false) => 25,
            (false, true) => 25,
            (false, false) => 50,
        };
        let boot_timeout = Duration::from_secs(if is_ci { 8 } else { 3 });

        for filename in [LAUNCH_VIDEO_FILE, PAGES_VIDEO_FILE] {
            let mut player = VideoPlayer::start_onboarding_video_named(filename)
                .expect("video player should start");
            let mut drops = Vec::new();
            let mut last_ptr: Option<usize> = None;
            let mut unique_frames = 0usize;
            // Wait for first frame so decode startup time doesn't skew steady-state FPS measurement.
            let boot = Instant::now();
            while boot.elapsed() < boot_timeout {
                let (frame, _ambient) = player.poll_frame(&mut drops);
                if let Some(f) = frame {
                    last_ptr = Some(Arc::as_ptr(&f) as usize);
                    unique_frames = 1;
                    break;
                }
                drops.clear();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(unique_frames == 1, "{filename}: first frame did not arrive");

            let measure_start = Instant::now();
            while measure_start.elapsed() < Duration::from_millis(1200) {
                let (frame, _ambient) = player.poll_frame(&mut drops);
                if let Some(f) = frame {
                    let p = Arc::as_ptr(&f) as usize;
                    if last_ptr != Some(p) {
                        last_ptr = Some(p);
                        unique_frames += 1;
                    }
                }
                drops.clear();
                std::thread::sleep(Duration::from_millis(4));
            }
            let elapsed_s = measure_start.elapsed().as_secs_f64();
            player.stop_and_drain(&mut drops);
            let measured_fps = (unique_frames.saturating_sub(1)) as f64 / elapsed_s.max(0.001);
            eprintln!("{filename}: measured {unique_frames} frames in {elapsed_s:.2}s ({measured_fps:.1} fps)");
            assert!(
                unique_frames >= min_frames,
                "{filename}: expected >= {min_frames} unique blurred frames in 1.2s, got {unique_frames} ({measured_fps:.1} fps)"
            );
        }
    }
}
