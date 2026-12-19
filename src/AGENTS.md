# `src/` — Application Source Root

`src/` contains the entire `prism-local` binary crate, organized into root orchestration modules (`main.rs`, `app.rs`, `models.rs`) and six cohesive domain submodules.

## Child Folders

| Submodule | Responsibility | Context File |
| --- | --- | --- |
| `components/` | Reusable GPUI interactive widgets, panels, and modal UIs | [components/AGENTS.md](components/AGENTS.md) |
| `latex/` | LaTeX parser/AST, linter, highlighter, compiler, PDF export, diff, source sync | [latex/AGENTS.md](latex/AGENTS.md) |
| `render/` | Off-thread 2x HiDPI page rasterization and progressive Gaussian blur pyramids | [render/AGENTS.md](render/AGENTS.md) |
| `services/` | Local disk persistence, Windows DPAPI secret vault, and AI provider HTTP client | [services/AGENTS.md](services/AGENTS.md) |
| `ui/` | Theme tokens, embedded `PrismAssets`, animations, and Lenis smooth-scroll registry | [ui/AGENTS.md](ui/AGENTS.md) |
| `views/` | Screen-level Dashboard and Workspace layouts + overlay dispatch | [views/AGENTS.md](views/AGENTS.md) |

## Root Files in `src/`

- **`main.rs`**: Crate entrypoint. Declares top-level modules (`app`, `components`, `hot_reload`, `latex`, `models`, `render`, `services`, `ui`, `views`), registers `PrismAssets`, loads embedded DM Sans fonts, binds global/editor/input keymaps (`bind_app_keys`, `bind_text_input_keys`, `bind_code_editor_keys`), calls `hot_reload::init(cx)`, and opens the 1440×900 transparent-titlebar GPUI window.
- **`hot_reload.rs`**: True in-process hot-reload bridge (`#[cfg(feature = "hot-reload")]` via `subsecond` + `dioxus-devtools`, plus live `assets/` watcher triggering `cx.refresh_windows()`; zero-cost no-op in normal/release builds).
- **`app.rs`**: Central application state (`PrismApp`, `WorkspaceState`, `AppScreen`, `ActiveMenu`, `ActiveModal`, `SplitterKind`, `PdfSelectionDrag`, `PreviewInlineEdit`, `PendingAiDiff`) and controller logic:
  - Screen switching (`Dashboard` <-> `Workspace`), project CRUD, tab/file switching, and splitter dragging (`MIN_SIDEBAR_WIDTH`, `MIN_EDITOR_WIDTH`, `MIN_RIGHT_PANE_WIDTH`).
  - Debounced compilation, off-thread PDF rasterization (`PreviewRenderCache`), and progressive blur cache (`PreviewBlurCache`).
  - Preview text selection, live inline preview-to-source synchronization, AI chat/edit dispatch, and diff review (`accept`/`decline`).
  - Keyboard shortcuts via `bind_app_keys`.
- **`models.rs`**: Shared domain types serialized across storage, AI, and UI:
  - Enums: `TexEngine`, `ViewMode`, `SortField`, `SidebarTab`, `ToolsTab`, `CommentFilter`, `ZoomLevel`, `PageSize`, `PreviewLayout`, `OpenTab`, `ChatRole`, `DiagnosticSeverity`, `AiProvider`.
  - Structs: `ProjectSummary`, `ProjectMeta`, `ProjectData` (includes `folders: Vec<String>`), `VersionSnapshot`, `CommentItem`, `DiagnosticItem`, `DocumentStats`, `OutlineEntry`, `ChatMessage`, `ChatThread`, `AppSettings`.
  - Helpers: `format_relative_time`, `format_relative_long`, `is_image_file`.

## Dependency Flow

`views` & `components` -> `app` / `models` / `ui` / `render` / `latex` / `services`
`render` -> `latex` / `models` / `ui::theme`
`latex` -> `models` / `ui::theme`
`services` -> `models`

Avoid circular dependencies between `render/`, `latex/`, and `services/`. Views and components should stay stateless renderers driven by `PrismApp` state and `*Actions` closures.

## Maintenance Rule

When adding, moving, renaming, or removing files or submodules in `src/`, update this `AGENTS.md` and the affected child `AGENTS.md`.
