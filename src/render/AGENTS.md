# `src/render/` — Off-Thread PDF Rasterization & Progressive Blur

Renders compiled `LatexDoc` pages into 2x supersampled HiDPI BGRA/RGBA textures off the UI thread, extracts selectable text line geometry, and generates progressive Gaussian blur strips for floating preview overlays.

## Files

- **`mod.rs`**: Exports `blur`, `editor_blur`, `gpu_blur`, `pdf_raster`, and `video_player`.
- **`gpu_blur.rs`**: Zero-dependency Direct3D 11 hardware compute blur engine (`#[cfg(target_os = "windows")]`, raw COM vtables linking `d3d11.lib` and `d3dcompiler.lib`) with compiled `cs_5_0` shaders (`HLSL_BLUR_H`, `HLSL_BLUR_V`, `HLSL_PROGRESSIVE_STRIP`), pooled VRAM textures, `gpu_available()`, and a 3-slot VRAM-resident rolling band pyramid (slots 0–1 for editor blur, `PREVIEW_BLUR_GPU_SLOT = 2` for PDF preview blur: `gpu_build_rolling_pyramid`, `gpu_slice_rolling_progressive_strip`, `gpu_gaussian_blur_bgra`, `gpu_progressive_blur_strip`).
- **`pdf_raster.rs`**: HiDPI page rasterizer & snapshot cache:
  - Constants & keys: `RENDER_SUPERSAMPLE` (2x), `PreviewZoomKey`, `quantize_paper_width` (`PREWARM_ZOOM_PERCENTS` retained only for tests; live app renders active zoom on demand with `build_pyramids = false` and relies on GPU rolling blur).
  - Snapshot & cache: `RenderedDocumentSnapshot`, `RenderedPageAsset`, `PreviewRenderCache` (multi-zoom cache with closest-fallback lookup and GPU texture pending-drop queue).
  - Text geometry & selection: `RenderedTextLine`, `ExtractedSelection` supporting click-drag, word, and line hit-testing on rendered pages.
  - Off-thread API: `render_document_snapshot`, `render_document_snapshot_incremental` (reuses unchanged pages and skips CPU pyramids when GPU blur is active), `upgrade_snapshot_pyramids`.
  - Platform backend: `mod win32_raster` uses Win32 GDI (`CreateCompatibleDC`, `CreateDIBSection`, `ExtTextOutW`) for crisp subpixel-aligned text and metrics.
- **`blur.rs`**: Fast box-approximated Gaussian blur, GPU rolling preview strip cache, and multi-level pyramids:
  - Types: `BlurEdge` (`Bottom` | `Top`), `ProgressiveBlurConfig` (includes `edge: BlurEdge`), `PageBaseBitmap`, `GaussianPyramid`, `PagePlacement`, `PreviewBlurCache` (uses `PREVIEW_BLUR_GPU_SLOT` VRAM rolling band when hardware D3D11 is available, with CPU fallback and `clear()`).
  - Operations: `boxes_for_gauss`, `fast_gaussian_blur_bgra`, `downsample_page_base_bgra`, `blit_preview_band_from_bases`, `build_page_gaussian_pyramid_from_base`, `build_page_gaussian_pyramid`, `composite_progressive_blur_strip`, `composite_progressive_blur_strip_from_bases`, `apply_progressive_gaussian_blur`, `capture_blurred_window_backdrop`.
- **`editor_blur.rs`**: Win32 GDI strip rasterizer and dual-edge cache for code editor progressive Gaussian blur overlays:
  - Types & presets: `EditorBlurRow`, `EditorBlurMetrics`, `EditorBlurCache` (separate `Top`/`Bottom` slots, `clear`, `take_cached_images`), `editor_bottom_blur_config` (1x logical, `ANTIALIASED_QUALITY`, `ExtTextOutW` `lp_dx` grid lock), `editor_top_blur_config` (scroll-gated), `blend_rgb`.
  - Uses `crate::latex::highlight::highlight_latex_line_rgb` for single-source syntax colors and forces opaque alpha (`255`) after `GdiFlush()` before running `apply_progressive_gaussian_blur`.
- **`video_player.rs`**: Zero-dependency native Windows Media Foundation looping video decoder & live perimeter color sampler (`VideoPlayer`, `VideoAmbientColors`, `resolve_onboarding_video_path`, `downscale_2x_bgra`, `sample_ambient_colors_bgra`, `compute_video_bottom_transparent_blur_bgra`, `build_video_bottom_transparent_blur`, `ema_blend_colors`):
  - Decodes `assets/videos/local-prism-launch.mp4` on a background COM thread via `IMFSourceReader` (`RGB32`), downscales >1200px frames 2×2 on the fly, loops seamlessly at EOS, keeps `current_frame` 100% sharp (for Step 0), builds a separate full-frame blurred version whose bottom 62% smoothly fades to `alpha = 0` transparent (for Steps 1–3), samples 8 perimeter edge colors with EMA smoothing for live frame-matched GPU glow, and queues retired `Arc<RenderImage>` textures for safe `cx.drop_image` cleanup.

## Invariants & Gotchas

- **GPUI Texture Lifecycle**: Never drop `Arc<RenderImage>` textures synchronously without queuing/removing through `PreviewRenderCache`'s pending drop mechanism (`window.drop_image`) or GPUI GPU texture leaks/panics can occur.
- **Coordinate Space**: `RenderedTextLine` bounds are stored in logical page points while bitmaps are `RENDER_SUPERSAMPLE`× scaled; keep hit-testing and `RenderedPageAsset` scale conversions consistent.

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever files or rendering invariants change in `src/render/`.
