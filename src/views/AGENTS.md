# `src/views/` — Screen-Level Layouts

Defines the two top-level application screens rendered by `PrismApp`: the project Dashboard and the split-pane LaTeX Workspace.

## Files

- **`mod.rs`**: Exports `dashboard` and `workspace`.
- **`dashboard.rs`**: Project browser screen (`render_dashboard`, `render_dashboard_overlays`, `menu_row`):
  - Renders header, search/sort/view-mode controls (list vs grid), project cards/rows, project actions (open, rename, duplicate, export, delete), and settings trigger.
  - Overlay modals/menus are rendered via `render_dashboard_overlays` above the base screen.
- **`workspace.rs`**: Active project workspace (`render_workspace`, `render_workspace_overlays`, `zoom_step`):
  - Coordinates the collapsible hierarchical file/folder/outline/AI sidebar (with drag-and-drop file/folder organization and per-item context menus), multi-tab code editor (with live inline AI diff review and editor progressive blur) + ChatGPT-inspired floating `ai_dock` (shared actions with Chat Tab) + unified AI Review Bar (`render_floating_diff_review_bar`) + instant Stop cancellation, draggable vertical splitters (`SplitterKind`), right-side PDF preview (`pdf_preview`) or `tools_panel` (including `AI Debug`), and fullscreen preview mode (`F11`).
  - Overlay popups (menus, export/new-file/rename modals, settings) are rendered via `render_workspace_overlays`.

## Conventions

- Keep heavy widget internals in `src/components/` and state mutations in `src/app.rs`; `views/` should compose layout chrome, wire closures to `PrismApp` methods, and delegate sub-panels to `components/`.

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever screen layouts or overlay routing change in `src/views/`.
