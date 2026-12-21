use std::path::PathBuf;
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

/// Resolves `assets/videos/local-prism-launch.mp4` across dev and packaged layouts.
pub fn resolve_onboarding_video_path() -> Option<PathBuf> {
    let rel = "assets/videos/local-prism-launch.mp4";
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside_exe = dir.join(rel);
        if beside_exe.exists() {
            return Some(beside_exe);
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    if manifest.exists() {
        return Some(manifest);
    }
    let cwd = PathBuf::from(rel);
    if cwd.exists() {
        return Some(cwd);
    }
    None
}

/// Fast 2×2 box-filter downscale of a BGRA buffer (writes opaque alpha = 255).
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

/// Computes the separate bottom-62% GPU progressive Gaussian blur & dark-fade BGRA overlay
/// for onboarding Steps 1–3 so the underlying video frame stays 100% sharp for Step 0.
///
/// Vertical profile over normalized `t ∈ [0, 1]` of the 62% bottom strip:
/// - `t ∈ [0.00, 0.15)`: alpha feathers `0 -> 255` over pure progressive blur
/// - `t ∈ [0.15, 0.50)`: opaque progressive blur fades smoothly `0.0 -> 0.92` into `bg_rgb`
/// - `t ∈ [0.50, 1.00]`: solid `bg_rgb` (`alpha = 255`, `fade -> 1.0`) so H1 text is crisp
pub fn compute_video_bottom_blur_overlay_bgra(
    sharp_bgra: &[u8],
    w: usize,
    h: usize,
    bg_rgb: u32,
) -> Option<(Vec<u8>, usize, usize)> {
    use crate::render::blur::{BlurEdge, ProgressiveBlurConfig, apply_progressive_gaussian_blur};

    if w == 0 || h < 16 || sharp_bgra.len() < w * h * 4 {
        return None;
    }

    let out_h = ((h as f32 * 0.62) as usize).clamp(16, h);
    let pad_rows = 48usize.min(h.saturating_sub(out_h));
    let start_y = h - out_h - pad_rows;
    let full_h = pad_rows + out_h;
    let row_bytes = w * 4;

    let src_slice = &sharp_bgra[start_y * row_bytes..(start_y + full_h) * row_bytes];
    let config = ProgressiveBlurConfig {
        enabled: true,
        height_px: out_h as f32,
        min_sigma: 0.0,
        max_sigma: 28.0,
        curve_exponent: 1.4,
        box_passes: 3,
        pyramid_levels: 6,
        downsample: 2,
        edge_feather_px: 48.0,
        tint_rgb: bg_rgb,
        tint_opacity: 0.0,
        edge: BlurEdge::Bottom,
    };

    let strip = apply_progressive_gaussian_blur(src_slice, w, full_h, pad_rows, out_h, &config);
    if strip.len() != out_h * row_bytes {
        return None;
    }

    let bg_r = ((bg_rgb >> 16) & 0xff) as f32;
    let bg_g = ((bg_rgb >> 8) & 0xff) as f32;
    let bg_b = (bg_rgb & 0xff) as f32;

    let out_start_y = h - out_h;
    let mut overlay = vec![0u8; out_h * row_bytes];
    let denom = (out_h.saturating_sub(1)).max(1) as f32;

    for y in 0..out_h {
        let t = y as f32 / denom;
        let (alpha_f, fade) = if t < 0.15 {
            let u = (t / 0.15).clamp(0.0, 1.0);
            (u.powf(1.2), 0.0)
        } else if t < 0.50 {
            let u = ((t - 0.15) / 0.35).clamp(0.0, 1.0);
            (1.0, u.powf(1.25) * 0.92)
        } else {
            let u = ((t - 0.50) / 0.08).clamp(0.0, 1.0);
            (1.0, 0.92 + 0.08 * u)
        };
        let alpha_u8 = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
        let inv_fade = 1.0 - fade;
        let sharp_row = (out_start_y + y) * row_bytes;
        let dst_row = y * row_bytes;

        for x in 0..w {
            let s = dst_row + x * 4;
            let o = sharp_row + x * 4;
            let blur_a = strip[s + 3] as f32 / 255.0;
            let inv_ba = 1.0 - blur_a;
            let b = strip[s] as f32 * blur_a + sharp_bgra[o] as f32 * inv_ba;
            let g = strip[s + 1] as f32 * blur_a + sharp_bgra[o + 1] as f32 * inv_ba;
            let r = strip[s + 2] as f32 * blur_a + sharp_bgra[o + 2] as f32 * inv_ba;
            overlay[s] = (b * inv_fade + bg_b * fade).round().clamp(0.0, 255.0) as u8;
            overlay[s + 1] = (g * inv_fade + bg_g * fade).round().clamp(0.0, 255.0) as u8;
            overlay[s + 2] = (r * inv_fade + bg_r * fade).round().clamp(0.0, 255.0) as u8;
            overlay[s + 3] = alpha_u8;
        }
    }

    Some((overlay, w, out_h))
}

/// Builds a GPUI [`RenderImage`] containing the bottom-62% GPU progressive blur & dark fade overlay.
#[cfg(target_os = "windows")]
pub fn build_video_bottom_blur_overlay(
    sharp_bgra: &[u8],
    w: usize,
    h: usize,
    bg_rgb: u32,
) -> Option<Arc<RenderImage>> {
    use image::{Frame, RgbaImage};

    let (overlay_bgra, ow, oh) = compute_video_bottom_blur_overlay_bgra(sharp_bgra, w, h, bg_rgb)?;
    let img_buf = RgbaImage::from_raw(ow as u32, oh as u32, overlay_bgra)?;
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
    latest: Option<Arc<RenderImage>>,
    latest_blur_overlay: Option<Arc<RenderImage>>,
    retired: Vec<Arc<RenderImage>>,
    ambient: VideoAmbientColors,
}

impl Default for SharedVideoSlot {
    fn default() -> Self {
        Self {
            latest: None,
            latest_blur_overlay: None,
            retired: Vec::new(),
            ambient: VideoAmbientColors::default(),
        }
    }
}

pub struct VideoPlayer {
    slot: Arc<Mutex<SharedVideoSlot>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    current_frame: Option<Arc<RenderImage>>,
    current_blur_overlay: Option<Arc<RenderImage>>,
    current_ambient: VideoAmbientColors,
}

impl VideoPlayer {
    /// Starts decoding `assets/videos/local-prism-launch.mp4` in a looping background thread.
    pub fn start_onboarding_video() -> Option<Self> {
        let path = resolve_onboarding_video_path()?;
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
            current_frame: None,
            current_blur_overlay: None,
            current_ambient: VideoAmbientColors::default(),
        })
    }

    /// Polls for any newly decoded sharp frame & blur overlay, queueing superseded textures
    /// into `pending_drops` so GPUI releases them safely via `cx.drop_image`.
    pub fn poll_frame(
        &mut self,
        pending_drops: &mut Vec<Arc<RenderImage>>,
    ) -> (
        Option<Arc<RenderImage>>,
        Option<Arc<RenderImage>>,
        VideoAmbientColors,
    ) {
        if let Ok(mut guard) = self.slot.lock() {
            if !guard.retired.is_empty() {
                pending_drops.append(&mut guard.retired);
            }
            if let Some(next_frame) = guard.latest.take() {
                if let Some(old) = self.current_frame.replace(next_frame) {
                    pending_drops.push(old);
                }
            }
            if let Some(next_overlay) = guard.latest_blur_overlay.take() {
                if let Some(old) = self.current_blur_overlay.replace(next_overlay) {
                    pending_drops.push(old);
                }
            }
            self.current_ambient = guard.ambient;
        }
        (
            self.current_frame.clone(),
            self.current_blur_overlay.clone(),
            self.current_ambient,
        )
    }

    /// Signals the decode thread to exit and queues all cached frames for GPU disposal.
    pub fn stop_and_drain(&mut self, pending_drops: &mut Vec<Arc<RenderImage>>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(old) = self.current_frame.take() {
            pending_drops.push(old);
        }
        if let Some(old) = self.current_blur_overlay.take() {
            pending_drops.push(old);
        }
        if let Ok(mut guard) = self.slot.lock() {
            if let Some(old) = guard.latest.take() {
                pending_drops.push(old);
            }
            if let Some(old) = guard.latest_blur_overlay.take() {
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

    use gpui::RenderImage;
    use image::{Frame, RgbaImage};

    use super::{
        SharedVideoSlot, VideoAmbientColors, build_video_bottom_blur_overlay,
        downscale_2x_bgra, ema_blend_colors, sample_ambient_colors_bgra,
    };

    type HResult = i32;
    const S_OK: HResult = 0;
    const COINIT_MULTITHREADED: u32 = 0;
    const MF_VERSION: u32 = 0x0002_0070;
    const MFSTARTUP_NOSOCKET: u32 = 1;
    const MF_SOURCE_READER_FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
    const MF_SOURCE_READERF_ENDOFSTREAM: u32 = 0x2;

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

    #[repr(C)]
    struct PropVariantI64 {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        hval: i64,
        pad: u64,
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

    fn decode_inner(
        path: &Path,
        slot: &Arc<Mutex<SharedVideoSlot>>,
        stop: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        let mut attr_ptr: *mut c_void = null_mut();
        let hr = unsafe { MFCreateAttributes(&mut attr_ptr, 1) };
        if hr < 0 || attr_ptr.is_null() {
            return Err(format!("MFCreateAttributes failed: 0x{hr:08x}"));
        }
        let _attr_guard = ComGuard(attr_ptr);
        unsafe {
            let _ = attr_set_uint32(attr_ptr, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }

        let wide_url: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut reader_ptr: *mut c_void = null_mut();
        let hr = unsafe { MFCreateSourceReaderFromURL(wide_url.as_ptr(), attr_ptr, &mut reader_ptr) };
        if hr < 0 || reader_ptr.is_null() {
            return Err(format!(
                "MFCreateSourceReaderFromURL({}) failed: 0x{hr:08x}",
                path.display()
            ));
        }
        let _reader_guard = ComGuard(reader_ptr);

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

        // Read negotiated frame size & default stride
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
        let row_bytes = src_w * 4;
        let mut linear_bgra = vec![0u8; row_bytes * src_h];
        let mut smoothed_ambient = VideoAmbientColors::default().pods;
        let mut ambient_initialized = false;

        let mut loop_anchor: Option<(Instant, i64)> = None;
        let should_downscale = src_w > 1200;

        while !stop.load(Ordering::Relaxed) {
            let (flags, ts_100ns, sample_ptr) = unsafe {
                reader_read_sample(reader_ptr, MF_SOURCE_READER_FIRST_VIDEO_STREAM)
            }
            .map_err(|e| format!("ReadSample failed: 0x{e:08x}"))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0 {
                if !sample_ptr.is_null() {
                    unsafe { com_release(sample_ptr) };
                }
                let _ = unsafe { reader_set_position_zero(reader_ptr) };
                loop_anchor = None;
                continue;
            }
            if sample_ptr.is_null() {
                continue;
            }
            let _sample_guard = ComGuard(sample_ptr);

            // Real-time pacing against wall clock
            let (anchor_time, anchor_ts) = *loop_anchor.get_or_insert_with(|| (Instant::now(), ts_100ns));
            let target_elapsed_ns = (ts_100ns - anchor_ts).max(0).saturating_mul(100) as u64;
            let target_time = anchor_time + Duration::from_nanos(target_elapsed_ns);
            let now = Instant::now();
            if target_time > now {
                let mut remaining = target_time - now;
                while !remaining.is_zero() && !stop.load(Ordering::Relaxed) {
                    let slice = remaining.min(Duration::from_millis(5));
                    std::thread::sleep(slice);
                    remaining = remaining.saturating_sub(slice);
                }
                if stop.load(Ordering::Relaxed) {
                    break;
                }
            } else if now.duration_since(target_time) > Duration::from_millis(45) {
                // Frame is far behind real time — skip copying/publishing to catch up cleanly
                continue;
            }

            let Ok(buf_ptr) = (unsafe { sample_to_contiguous_buffer(sample_ptr) }) else {
                continue;
            };
            let _buf_guard = ComGuard(buf_ptr);
            let Ok((data_ptr, cur_len)) = (unsafe { buffer_lock(buf_ptr) }) else {
                continue;
            };

            let stride_abs = default_stride.unsigned_abs() as usize;
            let needed = stride_abs.saturating_mul(src_h);
            let copied_ok = (cur_len as usize) >= needed.min(row_bytes * src_h) && stride_abs >= row_bytes;
            if copied_ok {
                let src_slice = unsafe { std::slice::from_raw_parts(data_ptr, cur_len as usize) };
                let bottom_up = default_stride < 0;
                for y in 0..src_h {
                    let src_y = if bottom_up { src_h - 1 - y } else { y };
                    let s_off = src_y * stride_abs;
                    if s_off + row_bytes <= src_slice.len() {
                        let d_off = y * row_bytes;
                        linear_bgra[d_off..d_off + row_bytes]
                            .copy_from_slice(&src_slice[s_off..s_off + row_bytes]);
                    }
                }
            }
            unsafe { buffer_unlock(buf_ptr) };

            if !copied_ok {
                continue;
            }

            let (out_bgra, out_w, out_h) = if should_downscale {
                downscale_2x_bgra(&linear_bgra, src_w, src_h)
            } else {
                let mut copy = linear_bgra.clone();
                for px in copy.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                (copy, src_w, src_h)
            };

            // Sample true un-faded perimeter colors from the sharp frame.
            let next_ambient = sample_ambient_colors_bgra(&out_bgra, out_w, out_h);
            if !ambient_initialized {
                smoothed_ambient = next_ambient;
                ambient_initialized = true;
            } else {
                ema_blend_colors(&mut smoothed_ambient, &next_ambient, 0.14);
            }

            // Build the separate bottom-62% GPU progressive blur & dark fade overlay
            // while keeping `out_bgra` 100% sharp for Step 0.
            let blur_overlay = build_video_bottom_blur_overlay(
                &out_bgra,
                out_w,
                out_h,
                crate::ui::theme::ONBOARDING_BG,
            );

            if let Some(img_buf) = RgbaImage::from_raw(out_w as u32, out_h as u32, out_bgra) {
                let render_img = Arc::new(RenderImage::new(vec![Frame::new(img_buf)]));
                if let Ok(mut guard) = slot.lock() {
                    if let Some(old_unread) = guard.latest.replace(render_img) {
                        guard.retired.push(old_unread);
                    }
                    if let Some(ov) = blur_overlay {
                        if let Some(old_ov) = guard.latest_blur_overlay.replace(ov) {
                            guard.retired.push(old_ov);
                        }
                    }
                    guard.ambient = VideoAmbientColors {
                        pods: smoothed_ambient,
                    };
                }
            }

            let _ = S_OK;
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
        assert!(p.ends_with("local-prism-launch.mp4"));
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
    fn blur_overlay_leaves_sharp_frame_untouched_and_dissolves_bottom() {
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
        let (overlay, ow, oh) =
            compute_video_bottom_blur_overlay_bgra(&bgra, w, h, 0x151617).expect("overlay");

        // Original sharp buffer is completely immutable
        assert_eq!(bgra, sharp_copy);
        assert_eq!(ow, w);
        assert_eq!(oh, ((h as f32 * 0.62) as usize).clamp(16, h));

        // Top row of overlay feathers smoothly from transparent (alpha = 0)
        assert_eq!(overlay[3], 0, "top edge should start transparent");

        // Bottom row of overlay is completely opaque solid #151617
        let last_row = (oh - 1) * ow * 4;
        assert_eq!(overlay[last_row], 0x17, "bottom B matches bg");
        assert_eq!(overlay[last_row + 1], 0x16, "bottom G matches bg");
        assert_eq!(overlay[last_row + 2], 0x15, "bottom R matches bg");
        assert_eq!(overlay[last_row + 3], 255, "bottom row opaque");
    }
}
