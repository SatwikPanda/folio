# Folio Changelog

## v0.1.1

### Fixed
- **Windows Window Control Buttons**: Fixed Minimize, Maximize/Restore, and Close buttons not responding after `v0.1.0` due to root focus tracking intercepting non-client mouse-down events and underlying drag areas winning hit-testing.
- **Window Titlebar Dragging & Double-Click Maximize**: Fixed titlebar drag regions and double-click maximize/restore across Onboarding, Dashboard, and Workspace headers.

## v0.1.0

### Added
- **Per-File Automatic LaTeX Provider Selection**: Automatically detects whether each `.tex` file targets `pdfLaTeX`, `XeLaTeX`, or `LuaLaTeX` (checking `% !TEX program`, package imports such as `fontspec`/`unicode-math`/`luacode`, and engine-specific commands). Controlled by **Automatically select LaTeX provider** in **Settings → General** (enabled by default); manual engine selectors appear when turned off.
- **Sandboxed On-Demand CTAN Package Downloading**: Audits both explicit `\usepackage`/`\RequirePackage` imports and implicit body environments/macros (`pgfplots`, `pgf`, `nicematrix`, `tcolorbox`, `physics`, `siunitx`, `cancel`, `mhchem`, `nth`), downloads missing packages silently with zero terminal flash into Folio's isolated app cache (`tex-packages/`), filters extracted archives to safe `.sty`/`.cls`/`.def` files inside a temporary staging directory, injects safe macro definitions into live preview, and forwards `TEXINPUTS` for external TeX compilation.
- **Chatbox Circular Progress Ring & Hover Tooltip**: Shows a compact circular progress ring and `downloaded/total` counter on the right side of the chatbox context bar while packages download; hovering opens a tooltip listing the active download, completed packages, and remaining queue.
- **TikZ, PGFPlots, NiceMatrix & Callout Box Live Rendering**: Renders `tikzpicture`/`axis` blocks as clean framed `PGFPlots Graph` / `TikZ Diagram` cards instead of raw coordinate text, handles `nicematrix` (`bNiceMatrix`, `bNiceMatrixAug`, `NiceTabular`), `tcolorbox`/`note`/`example`/`challenge` boxes, optional default `\newcommand` arguments, `\DeclareMathOperator`, and `physics`/`siunitx`/`cancel`/`mhchem`/`nth` commands.
- **Interactive Editor & PDF Preview Scrollbars**: Adds draggable vertical scrollbars with track-click jumping and hover states to both the code editor (rendered above progressive blur strips) and the PDF preview viewer (integrated with fast-scroll scrubbing on long documents).
- **Native File Explorer Import**: Clicking **Import** on the Dashboard opens the native Windows File Explorer dialog for `.tex` files, with a chevron menu for importing an entire folder.
- **200-Page Example Document**: Added `examples/maths-book-200p.tex` (*Maths Book Project* by Peleg Sapir, CC0 1.0 Public Domain) for large-document stress testing.
- **Changelog Popup & Settings Tab**: Added this changelog (`changelog/changelog.md`), a minimal first-startup popup with the launch video, and a dedicated **Settings → Changelog** tab with a **Watch Launch Video** button.

### Performance
- **Virtualized PDF Preview (`±2` Page Culling)**: Stores sparse page assets and pre-measured `page_sizes`, keeping only the visible pages plus 2 pages before and 2 pages after rendered in memory and mounted in the DOM. Evicted page textures are returned to GPUI's GPU drop queue.
- **Fast-Scroll Adaptive Rendering**: Defers intermediate page rasterization during rapid scrolling and long jumps while displaying a floating `Page X / Y` badge and placeholder sheets, then restores the landed page(s) first before filling the surrounding `±2` buffer window once scrolling settles.
