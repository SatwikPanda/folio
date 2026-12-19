# `src/components/` — Reusable GPUI Widgets & Panels

Contains stateful GPUI entities (`LatexCodeEditor`, `TextInput`) and stateless render components wired via `*Actions` callback structs.

## Files

- **`mod.rs`**: Exports `ai_dock`, `code_editor`, `pdf_preview`, `settings_panel`, `text_input`, `titlebar`, `tools_panel`.
- **`code_editor.rs`**: Custom GPUI LaTeX code editor entity (`LatexCodeEditor`, `CodeEditorEvent`, `EditorInlineDiff`, `bind_code_editor_keys`):
  - Full text editing, undo/redo stack, clipboard copy/cut/paste, mouse selection, and `Ctrl+Backspace` / `Alt+Backspace` word deletion (`prev_word_boundary`).
  - Toggleable visual word wrap (`Alt+Z`) with wrapped-row navigation, mouse hit-testing, and primary-line gutter numbers.
  - Per-line syntax highlighting via `crate::latex::highlight::highlight_latex_line`, Lenis smooth vertical scrolling, and toggleable top/bottom progressive Gaussian blur (`EditorBlurCache`).
  - Seamless inline AI diff mode directly inside the live buffer: word-wrapped red ghost `DiffRemoved` rows, green added `BufferRow`s with live syntax highlighting, hunk navigation, auto-accept on overlapping edits, and floating per-hunk Accept/Reject pills.
- **`text_input.rs`**: Single-line reusable GPUI input (`TextInput`, `TextInputEvent`, `bind_text_input_keys`) supporting masked password display (`masked_offset_roundtrip`), horizontal scroll, IME/UTF-16 selection, and clipboard/word-delete bindings.
- **`pdf_preview.rs`**: Live HiDPI PDF preview viewport (`render_pdf_preview`, `PdfPreviewViewState`, `PdfPreviewActions`, `PreviewInlineEditView`):
  - Renders rasterized page images from `RenderedDocumentSnapshot`, progressive Gaussian blur behind floating top/bottom toolbars (`PreviewBlurCache`), search match counting/highlighting (`apply_search_highlights`), and pagination helpers (`paginate_blocks`, `page_scroll_y_offset`, `page_for_scroll_y`, `preview_content_height`).
  - Supports text drag/word/line selection overlays and the floating inline edit popover synced back to `.tex` source.
- **`ai_dock.rs`**: OpenAI ChatGPT-inspired floating bottom AI composer (`render_floating_ai_dock`, `AiComposerState`, `AiDockPopover`, `AiDockActions`) with context attachment chips (active `.tex`, live editor selection `Lines X–Y`, diagnostics), `+` Tools/Quick-Prompts popover, Fast/Reason toggle, inline Model Switcher popover, telemetry pill, live streaming status bar, and circular Send/Stop button; also renders the full Chat Tab view (`render_chat_tab_view`, `ChatTabActions`) with live streaming assistant bubbles and per-message Copy.
- **`tools_panel.rs`**: Right/sidebar tools drawer (`render_tools_panel`, `ToolsPanelActions`, `AiDebugViewState`) covering compact tabs for `Info`, `ATS`, `Versions`, `Comments`, `Logs`, and **`AI Debug`** (`render_ai_debug` with Test Stream, Benchmark Models table + 1-click Use, segmented waterfall timing bar, wire event timeline, collapsible sanitized payload/raw inspector, and recent traces).
- **`settings_panel.rs`**: Centered overlay settings modal (`render_settings_modal`, `SettingsTab`) over a blurred darkened window backdrop (`capture_blurred_window_backdrop`), using the Antigravity-structured left sidebar search/navigation (`Global Settings` + `Projects`), cross-tab search results, toggle switches, visual Preview Layout wireframe cards, sticky save/discard footer, and tabs for General (including Editor Progressive Blur), Models (Gemini, OpenAI, Anthropic, Ollama), Export & Paths, and Active Project.
- **`titlebar.rs`**: Floating custom window controls (`render_floating_window_controls`: minimize, maximize/restore, close) adapting to light or dark surfaces.

## Conventions & Gotchas

- **Keybinding Contexts**: Both `LatexCodeEditor` and `TextInput` register GPUI `actions!` and `bind_*_keys(cx)` functions that must remain called from `src/main.rs`.
- **Stateless Renderers**: `ai_dock`, `pdf_preview`, `settings_panel`, `titlebar`, and `tools_panel` take view structs + `Rc<dyn Fn(...)>` action callbacks rather than owning app state.

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever files or major component boundaries change in `src/components/`.
