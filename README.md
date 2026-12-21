<div align="center">
  <img src="assets/icons/logo/logo-mark-256.png" alt="Folio Logo" width="96" height="96" />
  <h1>Folio</h1>
  <p>A local-first desktop LaTeX editor and live HiDPI PDF preview workspace built with <strong>Rust</strong> and <strong>GPUI</strong>.</p>
</div>

## Features

### LaTeX Code Editor
- **Syntax Highlighting**: Real-time token highlighting for LaTeX commands, math expressions, options, delimiters, and comments.
- **Word Wrap (`Alt+Z`)**: Toggle visual line wrapping on the fly with wrapped-row navigation, mouse hit-testing, gutter line numbers on primary lines, and a clickable `Wrap` indicator badge.
- **Word Deletion (`Ctrl+Backspace` / `Alt+Backspace`)**: Deletes previous words, punctuation runs, or horizontal indentation cleanly without crossing line boundaries.
- **Editor Essentials**: Multi-tab file editing, undo/redo history, auto-save, smooth scrolling, and line-jump integration from the outline and diagnostics panels.

### Live HiDPI PDF Preview
- **2x Supersampled Rasterization**: Incremental off-thread page rendering with progressive Gaussian blur behind floating controls.
- **Direct Text Selection & Live Inline Editing**:
  - Click and drag across text, double-click a word, or triple-click a line directly on the rendered PDF preview.
  - Edit selected text in the floating inline popover with live synchronization back to the `.tex` source, preserving spaces (including leading/trailing and consecutive spaces) and brace balance.
  - Press `Enter` (or click the check button) to commit, or `Esc` (or click close) to revert.
- **Refresh Button**: Manually re-saves, reloads project files, recompiles, and clears preview/blur caches for a fresh render.
- **Flexible Viewing**: Segmented or Continuous layouts, Letter/A4/A3/A5/Legal page sizes, zoom (`Fit`, `50%`–`400%`), 90° rotation, in-PDF text search, and fullscreen reader mode (`F11`).

### Project Workspace, AI & Updates
- **First-Run Onboarding**: Guided setup with live launch video preview, workspace layout selection, page size/TeX engine defaults, and optional API key setup.
- **Local Project Management**: Dashboard with list/grid views, search, sorting, project import/export, duplication, and local storage persistence.
- **Inline AI Diffs & Offline GPU Voice**: Multi-provider AI editing (Gemini, OpenAI, Anthropic, Ollama) with DPAPI-encrypted local secret storage and optional offline GPU dictation (LiteRT-LM + Gemma 4 E2B).
- **Tools Panel**: Document outline, word/math/figure statistics, LaTeX diagnostics & linting, version snapshots, and line-anchored comments.
- **PDF Export & External TeX Engines**: Built-in PDF export (native Save As dialog) plus optional external `pdflatex`, `xelatex`, or `lualatex` compilation when installed on `PATH`.
- **Automatic Updates**: Background update checks against GitHub Releases with SHA-256 verification and a one-click **Restart to update** button in the Dashboard (supports both Inno Setup installs and portable executables).

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Alt+Z` | Toggle word wrap in the code editor |
| `Ctrl+Backspace` / `Alt+Backspace` | Delete previous word |
| `Ctrl+S` / `Cmd+S` | Save buffer and compile |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` | Undo / Redo |
| `Ctrl+K` / `Cmd+K` | Focus the AI dock input |
| `Ctrl+0` / `Ctrl+=` / `Ctrl+-` | Reset zoom to Fit / Zoom In / Zoom Out |
| `F11` | Toggle fullscreen PDF preview |
| `Esc` | Cancel inline preview edit, close search, or exit fullscreen |

## Getting Started

### Prerequisites
- **Windows** (x86_64 or ARM64; uses Win32 GDI text rasterization and DirectWrite/DirectX via GPUI)
- **Rust toolchain** (stable, Edition 2024)
- **Optional**: A TeX distribution (`pdflatex`, `xelatex`, or `lualatex`) on `PATH` for external PDF compilation

### Build & Run

```powershell
# Run in release mode
cargo run --release

# Run development watcher with hot rebuild/restart
.\dev.ps1

# Run unit tests
cargo test
```

## Project Structure

Each directory contains an `AGENTS.md` context file describing its purpose, files, invariants, and child modules (starting at [AGENTS.md](AGENTS.md)).

```text
├── AGENTS.md            # Root context guide for codebase navigation
├── .github/workflows/   # GitHub Actions CI and Release workflows
├── assets/              # Embedded fonts, SVG UI icons, and Windows app icon
├── packaging/           # Windows Inno Setup script and release packager
├── src/
│   ├── app.rs           # Application state, shortcuts, compilation, and preview sync
│   ├── models.rs        # Shared domain structs, enums, and settings models
│   ├── components/      # Code editor, text input, PDF preview, titlebar, tools, AI dock, settings
│   ├── latex/           # LaTeX parser, highlighter, compiler, PDF export, diff, source sync
│   ├── render/          # Off-thread HiDPI PDF rasterizer & progressive Gaussian blur pyramids
│   ├── services/        # Local storage, Windows DPAPI secret vault, multi-provider AI client
│   ├── ui/              # Theme tokens, embedded PrismAssets, animations, smooth scroll
│   └── views/           # Dashboard and workspace layouts
├── dev.ps1 / dev.cmd    # Windows development hot-reload scripts
└── Cargo.toml           # Crate manifest (Rust 2024)
```

## CI/CD & Releases

- **CI (`.github/workflows/ci.yml`)**: Runs `cargo test --locked` and `cargo build --release --locked` on `windows-latest` for every push and pull request targeting `main`.
- **Release (`.github/workflows/release.yml`)**: Runs on `v*` tag pushes, manual `workflow_dispatch`, or pushes to `main` whose `Cargo.toml` version tag (`v<version>`) does not yet exist. Runs tests, builds the release binary, compiles the Windows installer via Inno Setup, and publishes a GitHub Release with:
  - `prism-local-<tag>-windows-x86_64-setup.exe` (Windows installer)
  - `prism-local-<tag>-windows-x86_64.zip` (`prism-local.exe` + `README.md`)
  - `prism-local.exe`
  - `SHA256SUMS.txt`

  *(Published on `SatwikPanda/folio`, keeping legacy `prism-local-*` artifact filenames for seamless auto-updates across the rename.)*
