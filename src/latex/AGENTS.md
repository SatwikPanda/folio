# `src/latex/` — LaTeX Engine, Highlighting, Sync & Export

Handles everything related to LaTeX parsing, syntax highlighting, linting, compilation (built-in AST + external TeX engines), built-in PDF binary generation, AI line diffs, and preview-to-source synchronization.

## Files

- **`mod.rs`**: Exports `ats`, `compiler`, `diff`, `highlight`, `packages`, `parser`, `pdf_export`, `source_sync`.
- **`ats.rs`**: Simulated ATS resume scorer (`compute_ats_report`, `AtsReport`, `AtsCategoryScore`, `AtsCheckItem`, `AtsSeverity`) evaluating LaTeX parsing/formatting, sections/contact info, bullet impact & Google XYZ formula, length/readability, and synonym-aware job description keyword matching.
- **`parser.rs`**: Core LaTeX parser and analyzer:
  - AST types: `LatexDoc`, `DocBlock` (including `SplitRow` for `\hfill` left/right rows and `PageBreak` for `\newpage`/`\clearpage`/`\pagebreak`), `DocStyle` (colors, `colorlinks`, `parskip_pt`, `section_before_pt`/`section_after_pt`, list defaults), `InlineSpan`, `ListBullet`, `ListItem`, `ColAlign`, `TableRow`.
  - Document parsing (`parse_document`, `parse_inline_spans`, `parse_inline_spans_with_scope`, `spans_plain_text`), preamble extraction (`\definecolor`, `\color`, `\hypersetup`, `\setlength{\parskip}`, `\titlespacing`, `\titleformat` color, `\setlist`), `\fontsize{size}{leading}\selectfont`, macro-expanded `\par`/`\hfill`/`\vspace`, math Unicode prettification (`pretty_math`), section outline (`parse_outline`), word/math/figure statistics (`compute_stats`), and diagnostics (`lint_latex`).
- **`compiler.rs`**: Project compilation orchestrator (`compile_project`, `compile_project_with_reason`, `CompileResult`, `CompileStatus`). Collects cached on-demand package macros (`packages`), injects safe preamble definitions for live AST parsing without altering source line numbers, runs `lint_latex`, and optionally invokes external `pdflatex`/`xelatex`/`lualatex` with `TEXINPUTS` pointing at the downloaded package cache.
- **`packages.rs`**: Per-file TeX engine auto-detection (`detect_tex_engine_for_source`, `% !TEX program`, `fontspec`/`unicode-math`/`luacode` heuristics), `\usepackage`/`\RequirePackage` extraction, built-in vs unsupported package detection (`find_unsupported_packages`), and on-demand CTAN WinHTTP package downloader (`download_package_on_demand`, `load_cached_package`, `build_texinputs_env`).
- **`highlight.rs`**: Real-time single-line tokenizer (`highlight_latex_line_rgb` returning contiguous `(Range<usize>, u32)` spans with `crate::ui::theme::SYNTAX_*` RGB constants, and `highlight_latex_line` wrapping it into GPUI `TextRun`s) shared by GPUI shaping and Win32 GDI editor blur rasterization.
  - **Invariant**: Spans/runs cover `0..line.len()` (bytes) seamlessly with no gaps/overlaps, every boundary lands on valid UTF-8 char boundaries, and adjacent spans with identical RGB color are coalesced.
- **`pdf_export.rs`**: Built-in pure-Rust PDF generator (`generate_builtin_pdf_bytes`, `generate_builtin_pdf_bytes_with_page_size`) and `export_project_pdf` (writes `.pdf` using built-in generator or external TeX engine output).
- **`source_sync.rs`**: Preview-to-source bidirectional mapping (`build_source_text_map`, `find_editable_latex_range`, `build_safe_latex_replacement`, `PreviewEditTarget`).
  - **Invariant**: Preserves consecutive spaces, leading/trailing spaces, `\textbf`/`\textit`/`\href` wrappers, and brace balance when editing selected PDF preview text back into `.tex` source.
- **`diff.rs`**: AI edit response parser, line-level diff engine, and hunk-editing helpers (`compute_line_diff`, `compute_diff_hunks`, `reject_hunk_in_text`, `accept_hunk_in_hunks`, `reject_all_remaining_hunks`, `diff_stats`, `parse_ai_latex_edit_response`, `format_change_log_message`, `DiffHunk`, `DiffLine`, `DiffLineKind`, `ParsedAiEdit`).

## Maintenance Rule

Update this `AGENTS.md` (and `src/AGENTS.md` if modules change) whenever files or major LaTeX pipeline responsibilities change in `src/latex/`.
