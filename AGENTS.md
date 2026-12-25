# Prism Local — Agent Context Root

Prism Local is a local-first Windows desktop LaTeX editor and live HiDPI PDF preview workspace built with **Rust (Edition 2024)** and **GPUI (`gpui = 0.2.2`)**.

## How to Navigate This Codebase

Do **not** scan the entire repository up front. Follow the hierarchical `AGENTS.md` context tree:
1. Start here to pick the domain folder that matches your task.
2. Read that folder's `AGENTS.md` before opening source files.
3. Drill down into child `AGENTS.md` files if present, then read only the targeted lines/functions you need.

## Top-Level Directory Map

| Path | Purpose | Context File |
| --- | --- | --- |
| `src/` | Rust application source, GPUI views/components, LaTeX engine, PDF rasterizer, services | [src/AGENTS.md](src/AGENTS.md) |
| `assets/` | Bundled DM Sans fonts, SVG UI icons, AI provider PNGs, and Windows app `.ico` | [assets/AGENTS.md](assets/AGENTS.md) |
| `packaging/` | Windows Inno Setup script (`prism-local.iss`), release bundler (`build-release.ps1`), and Eloquent GPU voice installer (`install-eloquent.ps1`) | [packaging/AGENTS.md](packaging/AGENTS.md) |
| `changelog/` | Human-readable release changelog (`changelog.md`) shown on first startup popup and in Settings → Changelog | — |
| `examples/` | Open-source large LaTeX sample documents (`maths-book-200p.tex`) for stress-testing pagination and ±2 page culling | — |
| `runtime/` | Local offline GPU voice runtime (`eloquent/`: LiteRT-LM DLLs + Gemma 4 E2B model, gitignored) | — |
| `.github/` | GitHub Actions CI (`ci.yml`) and tag/main Release (`release.yml`) workflows | [.github/AGENTS.md](.github/AGENTS.md) |
| `.cargo/` | Cargo target flags (`config.toml`: 8 MB `/STACK:8388608` on Windows MSVC) | — |
| `target/` | Cargo build artifacts and `dev-run/` shadow binaries (gitignored) | — |
| `dist/` | Local release binaries, zip bundles, Windows installer `.exe`, and `SHA256SUMS.txt` (gitignored) | — |

## Root Files

- [Cargo.toml](Cargo.toml): Crate manifest (`prism-local`, Rust 2024, `gpui = 0.2.2`, `lto = "fat"` release profile).
- [Cargo.lock](Cargo.lock): Locked dependency graph — keep synced whenever `Cargo.toml` changes because CI/release run `--locked`.
- [build.rs](build.rs): Windows build script that locates `rc.exe` and embeds `assets/prism_logo.ico` as the executable icon.
- [dev.ps1](dev.ps1) / [dev.cmd](dev.cmd): True in-process hot-reload watcher (`dx serve --hot-patch --desktop --features hot-reload --profile hot-dev`, plus live `assets/` reload). Pass `-Restart` for full build-and-restart after structural edits (`Cargo.toml`, struct fields, enums).
- [README.md](README.md): Public feature overview, keyboard shortcuts, project tree, and release documentation.

## Task Routing Guide

- **App shell, global shortcuts, project lifecycle, compilation loop**: Start at [src/AGENTS.md](src/AGENTS.md) -> `src/app.rs`.
- **Dashboard or workspace split-pane layout & modal overlays**: Start at [src/views/AGENTS.md](src/views/AGENTS.md).
- **Code editor, text input, PDF preview UI, settings modal, tools panel, AI dock, titlebar**: Start at [src/components/AGENTS.md](src/components/AGENTS.md).
- **LaTeX parsing, AST, linting, syntax highlighting, diffing, source sync, PDF export, external TeX**: Start at [src/latex/AGENTS.md](src/latex/AGENTS.md).
- **2x HiDPI page rasterization, Win32 text shaping, hit-testing, progressive Gaussian blur**: Start at [src/render/AGENTS.md](src/render/AGENTS.md).
- **AI HTTP providers (Gemini/OpenAI/Anthropic/Ollama), DPAPI secret vault, local disk storage, offline GPU voice dictation**: Start at [src/services/AGENTS.md](src/services/AGENTS.md).
- **Colors, typography, embedded icons/fonts, animations, smooth scrolling**: Start at [src/ui/AGENTS.md](src/ui/AGENTS.md).
- **Icons, logos, or fonts**: Start at [assets/AGENTS.md](assets/AGENTS.md).
- **Windows installer or GitHub release automation**: Start at [packaging/AGENTS.md](packaging/AGENTS.md) and [.github/AGENTS.md](.github/AGENTS.md).

## Commands

```powershell
cargo test --locked                      # Run all unit tests
cargo build --release --locked           # Build release binary (target/release/prism-local.exe)
.\dev.ps1                                # True in-process hot-reload (Subsecond via dx serve --hot-patch)
.\dev.ps1 -Restart                       # Restart-based watcher for structural/Cargo.toml edits
.\packaging\build-release.ps1            # Run tests, build release, package Windows installer + zip + SHA256SUMS
```

## Repo-Wide Invariants

- **Windows-first native APIs**: `pdf_raster.rs` (Win32 GDI), `ai.rs` (WinHTTP), `secure_store.rs` (Windows DPAPI), and `build.rs` (`rc.exe`) rely on Windows APIs. Non-Windows builds are not supported for full runtime parity.
- **8 MB Stack Link Flag**: `.cargo/config.toml` sets `/STACK:8388608` for `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`; keep stack-heavy GPUI/AST code aware of this.
- **Keep `Cargo.lock` synced**: Any change to `Cargo.toml` (including `version`) must update `Cargo.lock` so `cargo test --locked` and CI pass.
- **Context Maintenance Rule**: Whenever you add, move, rename, or delete a top-level file/folder, update this `AGENTS.md` and the relevant folder's `AGENTS.md`.
