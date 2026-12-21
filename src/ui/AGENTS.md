# `src/ui/` — Theme Tokens, Embedded Assets, Animations & Scroll

Shared visual design tokens, compile-time embedded assets, easing/damping math, and smooth scroll state used across `views/` and `components/`.

## Files

- **`mod.rs`**: Exports `anim`, `assets`, `morph_text`, `smooth_scroll`, `squircle`, and `theme`.
- **`theme.rs`**: Design system tokens and helpers:
  - Font selection: `FONT_UI_DEFAULT` (`"DM Sans"`), `FONT_MONO` (`"Consolas"`), `FONT_SERIF` (`"Georgia"`), `resolve_ui_font_family`, `init_ui_font_family`, `ui_font_family`.
  - Neutral ramp (`N50`..`N950`), primary brand blue (`BRAND_BLUE = 0x0485f7`, `BRAND_BLUE_HOVER = 0x1e96ff`), semantic surface/text/border/syntax/accent constants (`BG_*`, `BORDER_*`, `TEXT_*`, `SYNTAX_*`, `ACCENT_*`, `TOOLS_*`, `ONBOARDING_*`, `AI_DOCK_*`).
  - Helpers: `color`, `color_alpha`, `provider_accent_color`, `menu_shadow`, `dock_shadow`, `composer_shadow`, `popover_shadow`, `active_tab_shadow`, `paper_shadow`, `radius_pill`.
- **`assets.rs`**: GPUI `AssetSource` implementation (`PrismAssets`) embedding fonts, SVG icons, and provider PNGs at compile time via `include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/..."))`:
  - `PrismAssets::embedded_fonts()` -> DM Sans regular & italic variable TTFs.
  - `icon(name, size_px, color)` -> themed `Svg` element.
  - `provider_color_image(provider)` -> cached `Arc<Image>` for AI provider badges.
  - `folio_logo_image(target_logical_px)` / `folio_logo_mip_px(target_logical_px)` -> cached mip-selected Folio logomark PNG (`32/64/128/256`) for 2× HiDPI sharpness.
- **`anim.rs`**: Motion primitives (`lerp`, `pulse_wave_opacity`, `underdamped_spring`, `LENIS_LERP`, `SCROLL_SETTLE_EPSILON`, `lenis_damp_step`, `accumulate_smooth_scroll_target`) and GPUI transition wrappers (`fade_in`, `slide_up_fade`, `slide_down_fade`, `slide_from_top_abs`, `slide_from_bottom_abs`, `expand_width_fade`, `pulse_opacity`, `pop_up_fade`, `stagger_slide_up_fade`).
- **`smooth_scroll.rs`**: Frame-rate-independent Lenis-damped vertical scroll container (`SmoothScrollHandle`, `SmoothScrollRegistry`, `compute_wheel_delta_y`, `smooth_scroll_y`).
- **`morph_text.rs`**: GPU-rendered tracked text elements with blur-morphing transitions (`MorphingText`, `BlurRevealText`, `morph_out_params`, `morph_in_params`). Old text blurs out (`0 -> 4.8px`, 9-tap two-ring Gaussian optical glyph blur via `window.paint_glyph`) while layout width springs simultaneously (`Spring1D`) and new text unblurs into focus; `BlurRevealText` exposes the same GPU blur pass for externally animated reveals.
- **`squircle.rs`**: 100%-GPU CSS `corner-shape: squircle` (`superellipse(2)`) path builder, button renderer, named spring registry, and reusable borderless segmented control (`Spring1D`, `step_named_spring`, `SquircleButtonStyle` with `primary`, `segment_active`, and `send_button`, `render_squircle_segmented_track`, `squircle_corner_points`, `build_squircle_fill`, `build_squircle_border`, `build_squircle_top_rim`, `paint_squircle_button_styled`, `paint_squircle_tile`, `provider_active_tile_style`).

## Gotchas

- Adding a new icon or font file in `assets/` is **not** automatic: you MUST register its path in `PrismAssets::get_bytes` (or provider PNG constants) in `src/ui/assets.rs`.
- `assets.rs` uses `env!("CARGO_MANIFEST_DIR")` so `include_bytes!` paths stay resilient regardless of module nesting.

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever UI primitives or asset registration conventions change in `src/ui/`.
