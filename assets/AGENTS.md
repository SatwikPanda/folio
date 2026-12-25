# `assets/` — Fonts, Icons & Application Branding

All binary/vector assets bundled into `prism-local.exe` at compile time.

## Structure

- **Root branding**:
  - `prism_logo.ico`: Multi-size Windows icon embedded into `prism-local.exe` by `build.rs` (`rc.exe`) and used by the Inno Setup installer (`packaging/prism-local.iss`).
  - `prism_logo.png`: Raster app logo (used in `README.md`).
  - `prism_logo_app.svg`: Vector app logo.
- **`fonts/`**:
  - `DMSans-VariableFont_opsz,wght.ttf`
  - `DMSans-Italic-VariableFont_opsz,wght.ttf`
  - Embedded in `src/ui/assets.rs` and registered on startup in `src/main.rs`.
- **`icons/`**:
  - Monochrome UI SVGs (`arrow_up.svg`, `chat_agent.svg`, `check.svg`, `chevron_*.svg`, `close.svg`, `copy.svg`, `download.svg`, `drop_files.svg`, `error.svg`, `external_link.svg`, `eye*.svg`, `file_doc.svg`, `file_image.svg`, `file_pdf.svg`, `file_tex.svg`, `folder.svg`, `folder_plus.svg`, `fullscreen_*.svg`, `grid_view.svg`, `info.svg`, `list_view.svg`, `lock.svg`, `mic.svg`, `minus.svg`, `more_horizontal.svg`, `page_layout.svg`, `pencil.svg`, `plus*.svg`, `prism_logo.svg`, `reasoning_sliders.svg`, `refresh.svg`, `rotate_*.svg`, `search.svg`, `settings.svg`, `sidebar_toggle.svg`, `sort.svg`, `sparkles.svg`, `tools_grid.svg`, `trash.svg`, `warning.svg`, `waveform.svg`, `window_*.svg`, `zoom_fit.svg`).
  - AI provider icons: monochrome SVGs (`provider_*.svg`) and color PNG badges (`provider_*_color.png` for Gemini, OpenAI, Anthropic, Ollama).
  - `logo/`: Folio logomark master (`logo-mark@3x.png`, 2567×2567 transparent ARGB) and premultiplied-alpha mip PNGs (`logo-mark-32.png`, `logo-mark-64.png`, `logo-mark-128.png`, `logo-mark-256.png`) embedded via `src/ui/assets.rs::folio_logo_image`. Multi-size Windows `prism_logo.ico` (`16, 24, 32, 48, 64, 128, 256` px) is generated from this master.
- **`screenshots/`**:
  - `workspace.png`: Release screenshot of the 3-pane workspace (file sidebar, syntax-highlighted LaTeX editor, AI dock, and 2× HiDPI PDF preview).
  - `package-downloads.png`: Release screenshot of `examples/maths-book-200p.tex` showing sandboxed on-demand CTAN downloads, the circular progress ring, and its hover tooltip.
  - `onboarding.png`: Release screenshot of the first-run onboarding welcome screen with launch video.
  - `settings.png`: Release screenshot of the Settings panel (`General` tab with automatic LaTeX provider toggle and `Changelog` tab).
- **`videos/`**:
  - `local-prism-launch.mp4`: 1920×1200 60fps H.264 onboarding launch showcase video (Steps 1, 3, 4) decoded natively via Windows Media Foundation (`src/render/video_player.rs`).
  - `folio-pages-onboarding.mp4`: Step 2 (`Workspace`) onboarding video. Both MP4s are bundled into `{app}\assets\videos\` by `packaging/prism-local.iss` and `packaging/build-release.ps1`.

## Adding or Replacing Assets

1. Place the `.svg`, `.png`, or `.ttf` file in the appropriate `assets/` subfolder.
2. Register it in `src/ui/assets.rs` (`PrismAssets::get_bytes`, `embedded_fonts`, or `provider_color_image`).
3. If `prism_logo.ico` changes, `build.rs` tracks `cargo:rerun-if-changed=assets/prism_logo.ico` automatically.

## Maintenance Rule

Update this `AGENTS.md` when adding subdirectories or changing asset embedding conventions.
