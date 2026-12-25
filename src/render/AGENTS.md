# `src/render/` — Off-Thread PDF Rasterization & Progressive Blur

Renders compiled `LatexDoc` pages into 2x supersampled HiDPI BGRA/RGBA textures off the UI thread, extracts selectable text line geometry, and generates progressive Gaussian blur strips for floating preview overlays.

## Files

- **`mod.rs`**: Exports `blur`, `editor_blur`, `gpu_blur`, `pdf_raster`, and `video_player`.
- **`gpu_blur.rs`**: Zero-dependency Direct3D 11 hardware compute blur engine (`#[cfg(target_os = "windows")]`, raw COM vtables linking `d3d11.lib` and `d3dcompiler.lib`) with compiled `cs_5_0` shaders (`HLSL_BLUR_H`, `HLSL_BLUR_V`, `HLSL_PROGRESSIVE_STRIP`), pooled VRAM textures, `gpu_available()`, and a 3-slot VRAM-resident rolling band pyramid (slots 0–1 for editor blur, `PREVIEW_BLUR_GPU_SLOT = 2` for PDF preview blur: `gpu_build_rolling_pyramid`, `gpu_slice_rolling_progressive_strip`, `gpu_gaussian_blur_bgra`, `gpu_progressive_blur_strip`).
- **`pdf_raster.rs`**: HiDPI page rasterizer & snapshot cache:
  - Constants & keys: `RENDER_SUPERSAMPLE` (2x), `PAGE_CULL_MARGIN` (2 pages before/after), `compute_cull_window`, `PreviewZoomKey`, `quantize_paper_width` (`PREWARM_ZOOM_PERCENTS` retained only for tests; live app renders active zoom window on demand with `build_pyramids = false` and relies on GPU rolling blur).
  - Snapshot & cache: `RenderedDocumentSnapshot` (sparse `pages: Vec<Option<Arc<RenderedPageAsset>>>` + full `page_sizes: Vec<(f32, f32)>` with `page()`, `loaded_count()`, `covers_window()`), `RenderedPageAsset`, `PreviewRenderCache` (multi-zoom cache with closest-fallback lookup and GPU texture pending-drop queue).
  - Text geometry & selection: `RenderedTextLine`, `ExtractedSelection` supporting click-drag, word, and line hit-testing on rendered pages.
  - Off-thread API: `render_document_snapshot`, `render_document_snapshot_incremental`, `render_document_snapshot_windowed` (reuses unchanged pages, culls outside `page_window`, and skips CPU pyramids when GPU blur is active), `upgrade_snapshot_pyramids`.
  - Platform backend: `mod win32_raster` uses Win32 GDI (`CreateCompatibleDC`, `CreateDIBSection`, `ExtTextOutW`) for crisp subpixel-aligned text and metrics.
- **`blur.rs`**: Fast box-approximated Gaussian blur, GPU rolling preview strip cache, and multi-level pyramids:
  - Types: `BlurEdge` (`Bottom` | `Top`), `ProgressiveBlurConfig` (includes `edge: BlurEdge`), `PageBaseBitmap`, `GaussianPyramid`, `PagePlacement`, `PreviewBlurCache` (uses `PREVIEW_BLUR_GPU_SLOT` VRAM rolling band when hardware D3D11 is available, with CPU fallback and `clear()`).
  - Operations: `boxes_for_gauss`, `fast_gaussian_blur_bgra`, `downsample_page_base_bgra`, `blit_preview_band_from_bases`, `build_page_gaussian_pyramid_from_base`, `build_page_gaussian_pyramid`, `composite_progressive_blur_strip`, `composite_progressive_blur_strip_from_bases`, `apply_progressive_gaussian_blur`, `capture_blurred_window_backdrop`.
- **`editor_blur.rs`**: Win32 GDI strip rasterizer and dual-edge cache for code editor progressive Gaussian blur overlays:
  - Types & presets: `EditorBlurRow`, `EditorBlurMetrics`, `EditorBlurCache` (separate `Top`/`Bottom` slots, `clear`, `take_cached_images`), `editor_bottom_blur_config` (1x logical, `ANTIALIASED_QUALITY`, `ExtTextOutW` `lp_dx` grid lock), `editor_top_blur_config` (scroll-gated), `blend_rgb`.
  - Uses `crate::latex::highlight::highlight_latex_line_rgb` for single-source syntax colors and forces opaque alpha (`255`) after `GdiFlush()` before running `apply_progressive_gaussian_blur`.
- **`video_player.rs`**: Zero-dependency native Windows Media Foundation looping video decoder & live perimeter color sampler (`VideoPlayer`, `VideoAmbientColors`, `VideoBlurScratch`, `LAUNCH_VIDEO_FILE`, `PAGES_VIDEO_FILE`, `resolve_video_path`, `resolve_video_path_with_exe_dir`, `normalize_windows_media_path`, `downscale_bgra_from_strided_into`, `compute_video_frame_pacing`, `sample_ambient_colors_bgra`, `compute_video_bottom_transparent_blur_bgra_with_scratch`, `build_video_bottom_transparent_blur_with_scratch`, `ema_blend_colors`):
  - Decodes `assets/videos/local-prism-launch.mp4` (Steps 1, 3, 4) and `assets/videos/folio-pages-onboarding.mp4` (Step 2) on a background COM thread via `IMFSourceReader` (`RGB32`) with DXVA hardware transforms (`MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = 1`, `MF_LOW_LATENCY = 1`, audio streams disabled, automatic software fallback) and an RAII `winmm::timeBeginPeriod(1)` guard for 1 ms Windows timer precision.
  - Downscales strided/bottom-up samples directly into a reusable `<= 880px`-wide buffer, paces smoothly at **60 fps** (`MIN_PUBLISH_STEP_100NS = 120_000`, `SleepUntilAndPublish(target_time)` eliminating cumulative oversleep, freeze-proof re-anchoring after 2 consecutive late frames), runs the progressive Gaussian blur on a 2× downscaled visible-only strip (`t < 0.56`) with reusable `VideoBlurScratch` + pure `u32` fixed-point bilinear compositing, publishes only the single transparent-fading `Arc<RenderImage>` per frame, and queues retired textures for safe `cx.drop_image` cleanup.

## Invariants & Gotchas

- **GPUI Texture Lifecycle**: Never drop `Arc<RenderImage>` textures synchronously without queuing/removing through `PreviewRenderCache`'s pending drop mechanism (`window.drop_image`) or GPUI GPU texture leaks/panics can occur.
- **Coordinate Space**: `RenderedTextLine` bounds are stored in logical page points while bitmaps are `RENDER_SUPERSAMPLE`× scaled; keep hit-testing and `RenderedPageAsset` scale conversions consistent.

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever files or rendering invariants change in `src/render/`.
