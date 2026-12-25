<div align="center">
  <img src="assets/icons/logo/logo-mark-256.png" alt="Folio Logo" width="96" height="96" />
  <h1>Folio</h1>
  <p>A local-first Windows desktop LaTeX editor and live 2× HiDPI PDF preview workspace built with <strong>Rust</strong> and <strong>GPUI</strong>.</p>
  <p>
    <a href="https://github.com/SatwikPanda/folio/actions/workflows/ci.yml"><img src="https://github.com/SatwikPanda/folio/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="https://github.com/SatwikPanda/folio/releases"><img src="https://img.shields.io/github/v/release/SatwikPanda/folio?label=Release" alt="Latest Release" /></a>
    <img src="https://img.shields.io/badge/Platform-Windows%20x64%20%7C%20ARM64-0078D6" alt="Windows Platform" />
    <img src="https://img.shields.io/badge/Rust-Edition%202024-orange" alt="Rust Edition 2024" />
  </p>
</div>

Folio runs completely locally on Windows without requiring a cloud editor or a preinstalled TeX distribution. It parses and rasterizes LaTeX directly to crisp 2× HiDPI pages on background threads, supports large 175–200+ page documents via `±2` page virtualization, audits and downloads missing CTAN packages silently inside an isolated app cache, and optionally delegates final PDF builds to `pdflatex`, `xelatex`, or `lualatex` if installed on `PATH`.

---

## Screenshots & Showcase Videos

| Workspace (Editor + Live 2× HiDPI Preview) | Sandboxed On-Demand CTAN Downloads |
| --- | --- |
| ![Folio Workspace](assets/screenshots/workspace.png) | ![Folio CTAN Package Downloads](assets/screenshots/package-downloads.png) |

| First-Run Onboarding | Settings & Automatic Engine Detection |
| --- | --- |
| ![Folio Onboarding](assets/screenshots/onboarding.png) | ![Folio Settings](assets/screenshots/settings.png) |

### Videos
- **[Launch Showcase Video (`local-prism-launch.mp4`)](https://github.com/SatwikPanda/folio/blob/main/assets/videos/local-prism-launch.mp4)** — 1920×1200 60 fps walkthrough played during onboarding and the Changelog popup.
- **[Workspace & Pages Video (`folio-pages-onboarding.mp4`)](https://github.com/SatwikPanda/folio/blob/main/assets/videos/folio-pages-onboarding.mp4)** — Segmented vs. continuous layout showcase played on Step 2 of onboarding.

---

## Key Capabilities

### LaTeX Code Editor
- **Syntax Highlighting**: Real-time token highlighting for commands, math expressions, options, delimiters, and comments.
- **Interactive Vertical Scrollbar**: Draggable thumb with hover state and track-click jumping, painted above the progressive blur strips so it stays legible on long files.
- **Word Wrap (`Alt+Z`)**: Visual line wrapping with wrapped-row navigation, accurate mouse hit-testing, primary-line gutter numbers, and a clickable `Wrap` badge.
- **Smart Editing**: Multi-tab file editing, undo/redo stack, auto-save, `Ctrl+Backspace` / `Alt+Backspace` word deletion, and line-jump integration from the Outline and Diagnostics panels.

### Live 2× HiDPI PDF Preview & Large-Document Virtualization
- **2× Supersampled Off-Thread Rasterization**: Incremental background page rendering via Win32 GDI with D3D11 compute progressive Gaussian blur behind floating controls.
- **`±2` Page Culling & Fast-Scroll Deferral**: Stores sparse page snapshots and exact pre-measured page sizes, keeping only visible pages plus 2 pages before and 2 pages after mounted and rendered in memory. Rapid scrolling displays placeholder sheets and a floating `Page X / Y` badge, then renders the landed page first when scrolling settles.
- **Interactive Preview Scrollbar**: Draggable thumb and track-click jumping tuned for 175–200+ page documents.
- **Direct Selection & Inline Editing**: Click/drag, double-click, or triple-click directly on rendered PDF pages to edit text in a floating popover that syncs changes back to the `.tex` source while preserving whitespace and brace balance.
- **Viewer Controls**: Segmented or Continuous layouts, Letter/A4/A3/A5/Legal page sizes, zoom (`Fit`, `50%`–`400%`), 90° rotation, in-PDF text search, manual refresh, and fullscreen mode (`F11`).

### Automatic TeX Engine Detection & Sandboxed CTAN Packages
- **Per-File Automatic Provider Selection**: Inspects `% !TEX program`, package imports (`fontspec`, `unicode-math`, `luacode`, etc.), and engine-specific commands to choose `pdfLaTeX`, `XeLaTeX`, or `LuaLaTeX` per file. Controlled by **Automatically select LaTeX provider** in **Settings → General** (on by default); manual engine selectors appear when turned off.
- **Explicit + Implicit Package Auditing**: Scans both `\usepackage`/`\RequirePackage` declarations and body environments/macros (`pgfplots`, `pgf`, `nicematrix`, `tcolorbox`, `tabularray`, `physics`, `siunitx`, `cancel`, `mhchem`, `nth`) and surfaces statuses (`Built-in`, `CTAN`, `Local`, `System TeX`, `Queued`, `Failed`) inside **Tools → Info**.
- **Sandboxed, Windowless CTAN Downloads**: Downloads missing packages into `%LOCALAPPDATA%\prism-local\tex-packages\` (no global `mpm`/`tlmgr` installs), launches all subprocesses with Windows `CREATE_NO_WINDOW` (`0x0800_0000`) and `Stdio::null()` so no terminal flashes open, stages archive extraction inside a temporary `.staging-*` directory, rejects path traversal / symlinks, keeps only `.sty`/`.cls`/`.def` files, and forwards `TEXINPUTS` to optional external TeX builds.
- **Chatbox Circular Progress Ring & Tooltip**: Displays a compact circular progress ring and `downloaded/total` counter on the right side of the chatbox context bar while packages download; hovering reveals a tooltip showing the active download, completed items, and queued packages.
- **Built-In Live Rendering for Common Packages**: Renders `tikzpicture`/`axis` blocks as clean framed `TikZ Diagram` / `PGFPlots Graph` cards (instead of raw coordinate code), handles `nicematrix` (`bNiceMatrix`, `bNiceMatrixAug`, `NiceTabular`), `tcolorbox`/`note`/`example`/`challenge` callouts, `descitemize`/`listitemize`, `subfigure`, `\newcommand` optional default arguments, `\DeclareMathOperator`, and `physics`/`siunitx`/`cancel`/`mhchem`/`nth` inline and math commands.

### AI Editing & Optional Offline GPU Voice Dictation
- **Multi-Provider AI Client**: Supports **Gemini**, **OpenAI**, **Anthropic**, and local **Ollama** over native WinHTTP.
- **Local Secret Vault**: API keys are encrypted locally using **Windows DPAPI** and never written into `settings.json`.
- **Inline Diff Review**: Accept/reject AI-proposed edits hunk by hunk directly inside the code editor.
- **Optional Offline GPU Voice**: Optional LiteRT-LM + Gemma 4 E2B runtime for local offline dictation (downloaded only on demand into `runtime/eloquent/`).

### Project Management, Changelog & Auto-Updates
- **Dashboard & Native Import**: List/grid views, search, sorting, duplication, folder organization, and native Windows File Explorer dialogs when clicking **Import** (single `.tex` file or folder).
- **Tools Panel**: Document statistics, **LaTeX Engine & Packages** audit, ATS resume scoring, version snapshots, line-anchored comments, and LaTeX diagnostics/linting.
- **Changelog & Updates**: Includes [changelog/changelog.md](changelog/changelog.md) (shown once in a minimal startup popup with the launch video, and always accessible in **Settings → Changelog**) plus background GitHub Releases update checks with HTTP `Range` resume and SHA-256 verification.

---

## How It Works (Architecture & Stack)

| Layer | Technology / Crate | Role in Folio |
| --- | --- | --- |
| **Language & UI** | Rust (Edition 2024), `gpui 0.2.2` | Hardware-accelerated desktop UI, text input, custom canvas painting, layout |
| **PDF Preview Rasterizer** | Win32 GDI + `rayon` | 2× supersampled off-thread page layout, font shaping, hit-testing, and sparse page snapshots |
| **Progressive Blur** | Direct3D 11 compute shaders | Real-time bottom/top progressive Gaussian blur behind floating editor & preview controls |
| **Networking & Secrets** | WinHTTP + Windows DPAPI | AI provider requests, CTAN package downloads, resumable updates, encrypted local API keys |
| **Video Playback** | Windows Media Foundation | Hardware-accelerated 60 fps MP4 decoding for onboarding and changelog videos |
| **LaTeX Engine** | Built-in Rust parser/AST + optional external TeX | Instant live preview, macro expansion, linting, PDF export, and `TEXINPUTS`-aware external builds |
| **Packaging** | Inno Setup 6 (`packaging/prism-local.iss`) | Per-user Windows installer, portable `.zip`, standalone `.exe`, and `SHA256SUMS.txt` |

> **Platform Note**: Folio currently targets **Windows (`x86_64` / `aarch64`)** because `pdf_raster.rs` (Win32 GDI), `ai.rs`/`updater.rs` (WinHTTP), `secure_store.rs` (DPAPI), and `video_player.rs` (Media Foundation) call native Windows APIs directly.

---

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Alt+Z` | Toggle word wrap in the code editor |
| `Ctrl+Backspace` / `Alt+Backspace` | Delete previous word |
| `Ctrl+S` / `Cmd+S` | Save active buffer and recompile |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` | Undo / Redo |
| `Ctrl+K` / `Cmd+K` | Focus the AI dock input |
| `Ctrl+,` | Open Settings |
| `Ctrl+0` / `Ctrl+=` / `Ctrl+-` | Reset zoom to Fit / Zoom In / Zoom Out |
| `F11` | Toggle fullscreen PDF preview |
| `Esc` | Dismiss modal/popup, cancel inline preview edit, close search, or exit fullscreen |

---

## Getting Started & Building from Source

### Prerequisites
- **Windows 10/11** (`x86_64` or `aarch64`)
- **Rust toolchain** (stable, Edition 2024)
- **Windows SDK** (`fxc.exe` for compiling GPUI DirectX shaders; `rc.exe` for embedding `assets/prism_logo.ico`)
- **Optional**: A TeX distribution (`pdflatex`, `xelatex`, or `lualatex`) on `PATH` for external PDF compilation

### Build, Test & Run

```powershell
# Optional: set if cargo cannot locate fxc.exe automatically
$env:GPUI_FXC_PATH = "C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64\fxc.exe"

# Run the unit test suite (locked dependencies)
cargo test --locked

# Build the release binary (target\release\prism-local.exe)
cargo build --release --locked

# Run the development watcher with hot-reload
.\dev.ps1

# Build installer + portable zip + SHA256SUMS.txt (requires Inno Setup 6)
.\packaging\build-release.ps1
```

### Large-Document Example
Open [examples/maths-book-200p.tex](examples/maths-book-200p.tex) (flattened *Maths Book Project* by Peleg Sapir, **CC0 1.0 Public Domain**, upstream: https://github.com/pelegs/maths_book) to test 177-page virtualization, fast-scroll culling, TikZ/PGFPlots diagram cards, and sandboxed CTAN package downloads.

---

## Project Structure

Each directory contains an `AGENTS.md` describing its purpose, files, and invariants (starting at [AGENTS.md](AGENTS.md)):

```text
├── AGENTS.md            # Root context guide for codebase navigation
├── .github/workflows/   # GitHub Actions CI (ci.yml) and Release (release.yml) workflows
├── assets/              # Bundled DM Sans fonts, SVG icons, logos, screenshots, and MP4 videos
├── changelog/           # Human-readable release changelog (changelog.md)
├── examples/            # Large CC0 LaTeX sample document (maths-book-200p.tex)
├── packaging/           # Inno Setup script (prism-local.iss) and release packager
├── src/
│   ├── app.rs           # Application state, shortcuts, compilation, package queue, preview sync
│   ├── models.rs        # Shared domain structs, enums, and settings models
│   ├── components/      # Code editor, text input, PDF preview, changelog modal, tools, AI dock, settings
│   ├── latex/           # Parser, highlighter, CTAN package resolver, compiler, PDF export, diff, sync
│   ├── render/          # Off-thread 2× HiDPI rasterizer, D3D11 blur pyramids, Media Foundation video
│   ├── services/        # Local storage, DPAPI secret vault, WinHTTP AI client, updater, GPU voice
│   ├── ui/              # Theme tokens, embedded assets, animations, smooth scroll, squircles
│   └── views/           # Onboarding, Dashboard, and Workspace layouts
├── dev.ps1 / dev.cmd    # Windows development hot-reload scripts
└── Cargo.toml           # Crate manifest (Rust Edition 2024)
```

---

## Contributing

Contributions, bug reports, and pull requests are welcome. Before opening a PR:
1. Ensure `cargo test --locked` and `cargo build --release --locked` pass on Windows.
2. Keep `Cargo.lock` synced whenever `Cargo.toml` changes.
3. Update the relevant folder's `AGENTS.md` if you add, move, rename, or delete modules.

---

## CI/CD & Releases

- **CI (`.github/workflows/ci.yml`)**: Runs `cargo test --locked` and `cargo build --release --locked` on `windows-latest` for every push and pull request targeting `main`.
- **Release (`.github/workflows/release.yml`)**: Runs on `v*` tag pushes, manual `workflow_dispatch`, or pushes to `main` whose `Cargo.toml` version tag does not yet exist. Publishes a GitHub Release with:
  - `prism-local-<tag>-windows-x86_64-setup.exe` (Windows installer)
  - `prism-local-<tag>-windows-x86_64.zip` (`prism-local.exe` + `README.md`)
  - `prism-local.exe` (standalone portable executable)
  - `SHA256SUMS.txt` (SHA-256 checksums for auto-update verification)

  *(Legacy `prism-local-*` artifact filenames are preserved on `SatwikPanda/folio` so existing installations auto-update seamlessly.)*
