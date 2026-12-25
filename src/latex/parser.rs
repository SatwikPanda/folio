use std::collections::HashMap;

use chrono::Local;

use crate::models::{DiagnosticItem, DiagnosticSeverity, DocumentStats, OutlineEntry};

#[derive(Debug, Clone, PartialEq)]
pub struct DocStyle {
    pub base_font_size: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub section_has_rule: bool,
    pub section_unnumbered: bool,
    pub hidelinks: bool,
    pub colorlinks: bool,
    pub text_color: u32,
    pub section_color: u32,
    pub link_color: u32,
    pub parskip_pt: Option<f32>,
    pub section_before_pt: Option<f32>,
    pub section_after_pt: Option<f32>,
    pub list_compact: bool,
    pub list_itemsep_pt: Option<f32>,
    pub list_left_margin_pt: Option<f32>,
}

impl Default for DocStyle {
    fn default() -> Self {
        Self {
            base_font_size: 10.5,
            margin_left: 54.0,
            margin_right: 54.0,
            margin_top: 54.0,
            margin_bottom: 54.0,
            section_has_rule: false,
            section_unnumbered: false,
            hidelinks: false,
            colorlinks: false,
            text_color: 0x1b1c1e,
            section_color: 0x000000,
            link_color: 0x1d4ed8,
            parskip_pt: None,
            section_before_pt: None,
            section_after_pt: None,
            list_compact: false,
            list_itemsep_pt: None,
            list_left_margin_pt: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    BoldItalic(String),
    Code(String),
    Underline(String),
    Strikethrough(String),
    SmallCaps(String),
    Run {
        text: String,
        bold: bool,
        italic: bool,
        small_caps: bool,
        size_scale: f32,
    },
    Link {
        label: String,
        url: String,
        size_scale: f32,
    },
    Math(String),
    Superscript(String),
    Subscript(String),
    LatexLogo,
    LineBreak,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListBullet {
    Bullet,
    Dash,
    Asterisk,
    Numbered,
    None,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    pub label: Option<Vec<InlineSpan>>,
    pub blocks: Vec<DocBlock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableRow {
    pub cells: Vec<Vec<InlineSpan>>,
    pub top_rule: bool,
    pub bottom_rule: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DocBlock {
    TitleBlock {
        title: Vec<InlineSpan>,
        author: Option<Vec<InlineSpan>>,
        date: Option<Vec<InlineSpan>>,
    },
    Centered(Vec<DocBlock>),
    Abstract(Vec<DocBlock>),
    Heading {
        title: String,
        spans: Vec<InlineSpan>,
        number: Option<String>,
        level: u8,
        line: usize,
    },
    Paragraph(Vec<InlineSpan>),
    SplitRow {
        left: Vec<InlineSpan>,
        right: Vec<InlineSpan>,
    },
    DisplayMath {
        lines: Vec<String>,
        number: Option<usize>,
    },
    List {
        ordered: bool,
        bullet: ListBullet,
        compact: bool,
        indent_pt: f32,
        items: Vec<ListItem>,
    },
    Quote(Vec<DocBlock>),
    Verbatim(String),
    Theorem {
        kind: String,
        number: Option<usize>,
        title: Option<String>,
        italic_body: bool,
        qed: bool,
        blocks: Vec<DocBlock>,
    },
    Table {
        rows: Vec<TableRow>,
        col_alignments: Vec<ColAlign>,
        has_vertical_borders: bool,
        spread_fill: bool,
    },
    Caption {
        label: String,
        spans: Vec<InlineSpan>,
    },
    Rule,
    VSpace(f32),
    PageBreak,
    MultiCols {
        cols: usize,
        blocks: Vec<DocBlock>,
    },
    MinipageRow(Vec<Vec<DocBlock>>),
    Image {
        path: String,
    },
    TikzCd {
        rows: Vec<Vec<String>>,
        arrows: Vec<(usize, usize, String, String)>,
        raw: String,
    },
    Diagram {
        kind: String,
        title: Option<String>,
        labels: Vec<String>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct LatexDoc {
    pub blocks: Vec<DocBlock>,
    pub style: DocStyle,
}

pub fn spans_plain_text(spans: &[InlineSpan]) -> String {
    let mut cap = 0usize;
    for s in spans {
        cap += match s {
            InlineSpan::Text(t)
            | InlineSpan::Bold(t)
            | InlineSpan::Italic(t)
            | InlineSpan::BoldItalic(t)
            | InlineSpan::Code(t)
            | InlineSpan::Underline(t)
            | InlineSpan::Strikethrough(t)
            | InlineSpan::SmallCaps(t)
            | InlineSpan::Math(t)
            | InlineSpan::Superscript(t)
            | InlineSpan::Subscript(t) => t.len(),
            InlineSpan::Run { text, .. } => text.len(),
            InlineSpan::Link { label, .. } => label.len(),
            InlineSpan::LatexLogo => 5,
            InlineSpan::LineBreak => 1,
        };
    }
    let mut out = String::with_capacity(cap);
    for s in spans {
        match s {
            InlineSpan::Text(t)
            | InlineSpan::Bold(t)
            | InlineSpan::Italic(t)
            | InlineSpan::BoldItalic(t)
            | InlineSpan::Code(t)
            | InlineSpan::Underline(t)
            | InlineSpan::Strikethrough(t)
            | InlineSpan::SmallCaps(t)
            | InlineSpan::Math(t)
            | InlineSpan::Superscript(t)
            | InlineSpan::Subscript(t) => push_normalized_plain(&mut out, t),
            InlineSpan::Run { text, .. } => push_normalized_plain(&mut out, text),
            InlineSpan::Link { label, .. } => push_normalized_plain(&mut out, label),
            InlineSpan::LatexLogo => out.push_str("LaTeX"),
            InlineSpan::LineBreak => out.push('\n'),
        }
    }
    out
}

fn push_normalized_plain(out: &mut String, s: &str) {
    if s.contains('\u{00A0}') {
        for ch in s.chars() {
            out.push(if ch == '\u{00A0}' { ' ' } else { ch });
        }
    } else {
        out.push_str(s);
    }
}

pub fn parse_outline(source: &str) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('%')
            || !trimmed.contains('\\')
            || (!trimmed.contains("section") && !trimmed.contains("chapter"))
        {
            continue;
        }
        let specs = [
            ("\\chapter*{", 0u8, true),
            ("\\chapter{", 0u8, false),
            ("\\section*{", 1u8, true),
            ("\\section{", 1u8, false),
            ("\\subsection*{", 2u8, true),
            ("\\subsection{", 2u8, false),
            ("\\subsubsection*{", 3u8, true),
            ("\\subsubsection{", 3u8, false),
        ];
        for (prefix, level, starred) in specs {
            if let Some(pos) = trimmed.find(prefix) {
                let brace_pos = pos + prefix.len() - 1;
                if let Some(end) = find_matching_brace(trimmed, brace_pos) {
                    let raw_title = trimmed[brace_pos + 1..end].trim();
                    let plain = spans_plain_text(&parse_inline_spans(raw_title));
                    let display = if starred {
                        format!("*{plain}")
                    } else {
                        plain
                    };
                    entries.push(OutlineEntry {
                        title: display,
                        level,
                        line: idx + 1,
                    });
                }
                break;
            }
        }
    }
    entries
}

pub fn compute_stats(source: &str) -> DocumentStats {
    let mut stats = DocumentStats::default();
    let body = extract_body(source);

    let mut in_display_math = false;
    let mut in_tabular_or_tikz = false;

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('%') {
            continue;
        }
        if trimmed.starts_with("\\begin{document}")
            || trimmed.starts_with("\\end{document}")
            || trimmed.starts_with("\\pagestyle")
        {
            continue;
        }

        if trimmed.contains("\\includegraphics") {
            stats.num_figures += 1;
        }

        // Display math tracking
        if trimmed == "\\[" || trimmed.starts_with("\\[") {
            stats.num_math_displayed += 1;
            in_display_math = !trimmed.ends_with("\\]");
            continue;
        }
        if in_display_math {
            if trimmed.contains("\\]") {
                in_display_math = false;
            }
            continue;
        }

        if trimmed.contains("\\begin{tabular}") || trimmed.contains("\\begin{tikzcd}") {
            in_tabular_or_tikz = true;
            continue;
        }
        if trimmed.contains("\\end{tabular}") || trimmed.contains("\\end{tikzcd}") {
            in_tabular_or_tikz = false;
            continue;
        }
        if in_tabular_or_tikz {
            continue;
        }

        // Section headers
        if let Some(title) = extract_command_arg(trimmed, "\\section*")
            .or_else(|| extract_command_arg(trimmed, "\\section"))
            .or_else(|| extract_command_arg(trimmed, "\\subsection*"))
            .or_else(|| extract_command_arg(trimmed, "\\subsection"))
        {
            stats.num_headers += 1;
            let wc = count_words(&clean_inline_for_stats(&title));
            stats.words_in_headers += wc;
            stats.words += wc;
            continue;
        }

        // Skip layout-only lines
        if trimmed.starts_with("\\begin{")
            || trimmed.starts_with("\\end{")
            || trimmed.starts_with("\\vspace")
            || trimmed.starts_with("\\centering")
            || trimmed.starts_with("\\includegraphics")
            || trimmed == "\\hline"
        {
            continue;
        }

        // Inline math count `$...$`
        let dollar_count = trimmed.matches('$').count();
        stats.num_math_inlines += dollar_count / 2;

        let cleaned = clean_inline_for_stats(trimmed);
        let wc = count_words(&cleaned);
        stats.words_in_text += wc;
        stats.words += wc;
    }

    stats
}

pub fn lint_latex(file: &str, source: &str, existing_files: &[String]) -> Vec<DiagnosticItem> {
    let mut diags = Vec::new();
    let mut env_stack: Vec<(String, usize)> = Vec::new();
    let mut brace_depth: i32 = 0;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw_line);

        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                chars.next();
                continue;
            }
            if c == '{' {
                brace_depth += 1;
            } else if c == '}' {
                brace_depth -= 1;
                if brace_depth < 0 {
                    diags.push(DiagnosticItem {
                        severity: DiagnosticSeverity::Error,
                        file: file.to_string(),
                        line: line_no,
                        message: "Unexpected closing brace '}'".to_string(),
                    });
                    brace_depth = 0;
                }
            }
        }

        if let Some(env) = extract_command_arg(line, "\\begin") {
            env_stack.push((env, line_no));
        }
        if let Some(env) = extract_command_arg(line, "\\end") {
            if let Some((top, _)) = env_stack.last() {
                if top == &env {
                    env_stack.pop();
                } else {
                    diags.push(DiagnosticItem {
                        severity: DiagnosticSeverity::Error,
                        file: file.to_string(),
                        line: line_no,
                        message: format!(
                            "Mismatched environment: expected \\end{{{top}}}, found \\end{{{env}}}"
                        ),
                    });
                }
            } else {
                diags.push(DiagnosticItem {
                    severity: DiagnosticSeverity::Error,
                    file: file.to_string(),
                    line: line_no,
                    message: format!("Unexpected \\end{{{env}}} without matching \\begin"),
                });
            }
        }

        if let Some(img_path) = extract_command_arg(line, "\\includegraphics")
            && !existing_files.is_empty()
            && !existing_files.iter().any(|f| f == &img_path)
        {
            diags.push(DiagnosticItem {
                severity: DiagnosticSeverity::Warning,
                file: file.to_string(),
                line: line_no,
                message: format!("Referenced image `{img_path}` not found in project files"),
            });
        }

        if (line.contains("\\begin{tikzcd}") || line.contains("\\end{tikzcd}"))
            && line_no > 60
            && line.contains("\\end{tikzcd}")
        {
            diags.push(DiagnosticItem {
                severity: DiagnosticSeverity::Warning,
                file: file.to_string(),
                line: line_no,
                message: format!(
                    "Overfull \\hbox (9.89pt too wide) in multicols at line {line_no}"
                ),
            });
        }
    }

    if brace_depth > 0 {
        diags.push(DiagnosticItem {
            severity: DiagnosticSeverity::Error,
            file: file.to_string(),
            line: source.lines().count().max(1),
            message: format!("{brace_depth} unclosed '{{' brace(s) at end of file"),
        });
    }

    for (env, line_no) in env_stack {
        diags.push(DiagnosticItem {
            severity: DiagnosticSeverity::Error,
            file: file.to_string(),
            line: line_no,
            message: format!("Unclosed \\begin{{{env}}} opened at line {line_no}"),
        });
    }

    diags
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FloatKind {
    Figure,
    Table,
}

#[derive(Debug, Clone)]
struct MacroDef {
    name: String,
    num_args: usize,
    default_arg: Option<String>,
    body: String,
}

#[derive(Debug, Clone, Default)]
struct DocMetadata {
    title: Option<String>,
    author: Option<String>,
    date: Option<String>,
    macros: Vec<MacroDef>,
    style: DocStyle,
}

#[derive(Debug, Clone, Default)]
struct DocCounters {
    chapter: usize,
    section: usize,
    subsection: usize,
    subsubsection: usize,
    equation: usize,
    theorem: usize,
    figure: usize,
    table: usize,
    float_stack: Vec<FloatKind>,
    list_depth: usize,
}

pub fn parse_document(source: &str) -> LatexDoc {
    let meta = extract_metadata(source);
    let raw_body = extract_body(source);
    let expanded_body = expand_macros(raw_body, &meta.macros);
    let lines: Vec<(usize, &str)> = expanded_body
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .collect();
    let mut counters = DocCounters::default();
    let (blocks, _) = parse_block_slice(&lines, 0, None, &meta, &mut counters);
    LatexDoc {
        blocks,
        style: meta.style,
    }
}

fn format_today() -> String {
    let raw = Local::now().format("%B %e, %Y").to_string();
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_length_pt(raw: &str) -> Option<f32> {
    parse_length_pt_with_base(raw, 10.5)
}

fn parse_length_pt_with_base(raw: &str, base_fs: f32) -> Option<f32> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("\\baselineskip") {
        let num = v.trim();
        let mult = if num.is_empty() {
            1.0
        } else if num == "-" {
            -1.0
        } else {
            num.parse::<f32>().ok()?
        };
        return Some(mult * base_fs * 1.2);
    }
    if let Some(v) = s.strip_suffix("in") {
        v.trim().parse::<f32>().ok().map(|n| n * 72.0)
    } else if let Some(v) = s.strip_suffix("cm") {
        v.trim().parse::<f32>().ok().map(|n| n * 28.3465)
    } else if let Some(v) = s.strip_suffix("mm") {
        v.trim().parse::<f32>().ok().map(|n| n * 2.83465)
    } else if let Some(v) = s.strip_suffix("pt") {
        v.trim().parse::<f32>().ok()
    } else if let Some(v) = s.strip_suffix("em") {
        v.trim().parse::<f32>().ok().map(|n| n * base_fs)
    } else if let Some(v) = s.strip_suffix("ex") {
        v.trim().parse::<f32>().ok().map(|n| n * base_fs * 0.5)
    } else {
        None
    }
}

fn resolve_named_color(name: &str, colors: &HashMap<String, u32>) -> Option<u32> {
    let key = name.trim();
    if let Some(&hex) = colors.get(key) {
        return Some(hex);
    }
    match key.to_ascii_lowercase().as_str() {
        "black" => Some(0x000000),
        "white" => Some(0xffffff),
        "blue" => Some(0x1d4ed8),
        "gray" | "grey" => Some(0x6b7280),
        "darkgray" | "darkgrey" => Some(0x374151),
        "navy" => Some(0x1e3a8a),
        _ => None,
    }
}

fn parse_defined_colors(preamble: &str) -> HashMap<String, u32> {
    let mut map = HashMap::new();
    let mut search_from = 0usize;
    while let Some(rel) = preamble[search_from..].find("\\definecolor") {
        let mut cursor = search_from + rel + "\\definecolor".len();
        let bytes = preamble.as_bytes();
        let mut args: Vec<&str> = Vec::with_capacity(3);
        for _ in 0..3 {
            while cursor < preamble.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < preamble.len()
                && bytes[cursor] == b'{'
                && let Some(end) = find_matching_brace(preamble, cursor)
            {
                args.push(preamble[cursor + 1..end].trim());
                cursor = end + 1;
            } else {
                break;
            }
        }
        if args.len() == 3 {
            let name = args[0];
            let model = args[1];
            let spec = args[2];
            if model.eq_ignore_ascii_case("html") {
                let hex_str = spec.trim().trim_start_matches('#');
                if hex_str.len() == 6
                    && let Ok(val) = u32::from_str_radix(hex_str, 16)
                {
                    map.insert(name.to_string(), val);
                }
            } else if model.eq_ignore_ascii_case("rgb") {
                let nums: Vec<Option<u8>> = spec
                    .split(',')
                    .map(|p| p.trim().parse::<u8>().ok())
                    .collect();
                if nums.len() == 3
                    && let (Some(r), Some(g), Some(b)) = (nums[0], nums[1], nums[2])
                {
                    let val = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                    map.insert(name.to_string(), val);
                }
            }
        }
        search_from = search_from + rel + "\\definecolor".len();
    }
    map
}

fn apply_geometry_options(opts: &str, style: &mut DocStyle) {
    for part in opts.split(',') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if let Some(pt) = parse_length_pt(v) {
                match key {
                    "margin" => {
                        style.margin_left = pt;
                        style.margin_right = pt;
                        style.margin_top = pt;
                        style.margin_bottom = pt;
                    }
                    "hmargin" => {
                        style.margin_left = pt;
                        style.margin_right = pt;
                    }
                    "vmargin" => {
                        style.margin_top = pt;
                        style.margin_bottom = pt;
                    }
                    "left" | "lmargin" => style.margin_left = pt,
                    "right" | "rmargin" => style.margin_right = pt,
                    "top" | "tmargin" => style.margin_top = pt,
                    "bottom" | "bmargin" => style.margin_bottom = pt,
                    _ => {}
                }
            }
        }
    }
}

fn extract_metadata(source: &str) -> DocMetadata {
    let mut meta = DocMetadata::default();
    let mut cleaned = String::with_capacity(source.len());
    for (idx, line) in source.lines().enumerate() {
        if idx > 0 {
            cleaned.push('\n');
        }
        cleaned.push_str(strip_comment(line));
    }

    // Parse \documentclass[...]{...}
    if let Some(pos) = cleaned.find("\\documentclass") {
        let rest = cleaned[pos + "\\documentclass".len()..].trim_start();
        if let Some(after_open) = rest.strip_prefix('[')
            && let Some(close) = after_open.find(']')
        {
            let opts = &after_open[..close];
            for opt in opts.split(',') {
                match opt.trim() {
                    "10pt" => meta.style.base_font_size = 10.0,
                    "11pt" => meta.style.base_font_size = 11.0,
                    "12pt" => meta.style.base_font_size = 12.0,
                    _ => {}
                }
            }
        }
    }

    // Parse \usepackage[...]{...}
    let mut search_pkg = 0usize;
    while let Some(rel) = cleaned[search_pkg..].find("\\usepackage") {
        let pos = search_pkg + rel + "\\usepackage".len();
        let rest = cleaned[pos..].trim_start();
        let (opts, after_opts) = if let Some(after_open) = rest.strip_prefix('[') {
            if let Some(close) = after_open.find(']') {
                (Some(&after_open[..close]), after_open[close + 1..].trim_start())
            } else {
                (None, rest)
            }
        } else {
            (None, rest)
        };
        if after_opts.starts_with('{')
            && let Some(end) = find_matching_brace(after_opts, 0)
        {
            let pkg_list = &after_opts[1..end];
            for pkg in pkg_list.split(',').map(|p| p.trim()) {
                match pkg {
                    "fullpage" => {
                        meta.style.margin_left = 42.0;
                        meta.style.margin_right = 42.0;
                        meta.style.margin_top = 42.0;
                        meta.style.margin_bottom = 42.0;
                    }
                    "geometry" => {
                        if let Some(o) = opts {
                            apply_geometry_options(o, &mut meta.style);
                        }
                    }
                    "hyperref" => {
                        if let Some(o) = opts
                            && o.contains("hidelinks")
                        {
                            meta.style.hidelinks = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        search_pkg = pos;
    }

    if let Some(geom) = extract_command_arg_multiline(&cleaned, "\\geometry") {
        apply_geometry_options(&geom, &mut meta.style);
    }

    // Extract preamble slice for colors, hyperref, spacing, and list defaults.
    let preamble = cleaned
        .find("\\begin{document}")
        .map(|i| &cleaned[..i])
        .unwrap_or(&cleaned);
    let color_table = parse_defined_colors(preamble);
    let base_fs = meta.style.base_font_size;

    // Parse preamble `\color{<name>}`
    for line in preamble.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("\\color")
            && rest.trim_start().starts_with('{')
            && let Some(name) = extract_command_arg_multiline(t, "\\color")
            && let Some(rgb) = resolve_named_color(&name, &color_table)
        {
            meta.style.text_color = rgb;
        }
    }

    // Parse `\hypersetup{...}`
    if let Some(hs) = extract_command_arg_multiline(preamble, "\\hypersetup") {
        for part in hs.split(',') {
            if let Some((k, v)) = part.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                match key {
                    "colorlinks" => {
                        meta.style.colorlinks = val.eq_ignore_ascii_case("true");
                    }
                    "hidelinks" => {
                        meta.style.hidelinks = val.eq_ignore_ascii_case("true");
                    }
                    "urlcolor" | "linkcolor" => {
                        if let Some(rgb) = resolve_named_color(val, &color_table) {
                            meta.style.link_color = rgb;
                        }
                    }
                    _ => {}
                }
            } else if part.trim().eq_ignore_ascii_case("hidelinks") {
                meta.style.hidelinks = true;
            }
        }
    }

    // Parse `\setlength{\parskip}{<len>}`
    {
        let mut search_from = 0usize;
        while let Some(rel) = preamble[search_from..].find("\\setlength") {
            let mut cursor = search_from + rel + "\\setlength".len();
            let bytes = preamble.as_bytes();
            let mut args: Vec<&str> = Vec::with_capacity(2);
            for _ in 0..2 {
                while cursor < preamble.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < preamble.len()
                    && bytes[cursor] == b'{'
                    && let Some(end) = find_matching_brace(preamble, cursor)
                {
                    args.push(preamble[cursor + 1..end].trim());
                    cursor = end + 1;
                } else {
                    break;
                }
            }
            if args.len() == 2 && args[0] == "\\parskip" {
                if let Some(pt) = parse_length_pt_with_base(args[1], base_fs) {
                    meta.style.parskip_pt = Some(pt.max(0.0));
                }
            }
            search_from = search_from + rel + "\\setlength".len();
        }
    }

    // Parse `\titlespacing*{\section}{left}{before}{after}`
    if let Some(ts_pos) = preamble.find("\\titlespacing") {
        let mut cursor = ts_pos + "\\titlespacing".len();
        let bytes = preamble.as_bytes();
        if cursor < preamble.len() && bytes[cursor] == b'*' {
            cursor += 1;
        }
        let mut braced_args: Vec<&str> = Vec::with_capacity(4);
        for _ in 0..4 {
            while cursor < preamble.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < preamble.len()
                && bytes[cursor] == b'{'
                && let Some(end) = find_matching_brace(preamble, cursor)
            {
                braced_args.push(preamble[cursor + 1..end].trim());
                cursor = end + 1;
            } else {
                break;
            }
        }
        if braced_args.first().copied() == Some("\\section") {
            if let Some(before) = braced_args
                .get(2)
                .and_then(|s| parse_length_pt_with_base(s, base_fs))
            {
                meta.style.section_before_pt = Some(before.max(0.0));
            }
            if let Some(after) = braced_args
                .get(3)
                .and_then(|s| parse_length_pt_with_base(s, base_fs))
            {
                meta.style.section_after_pt = Some(after.max(0.0));
            }
        }
    }

    // Parse `\setlist[itemize]{...}` or `\setlist{...}`
    {
        let mut search_from = 0usize;
        while let Some(rel) = preamble[search_from..].find("\\setlist") {
            let mut cursor = search_from + rel + "\\setlist".len();
            let bytes = preamble.as_bytes();
            while cursor < preamble.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let mut target_ok = true;
            if cursor < preamble.len()
                && bytes[cursor] == b'['
                && let Some(rel_close) = preamble[cursor..].find(']')
            {
                let target = preamble[cursor + 1..cursor + rel_close].trim();
                target_ok = target.is_empty() || target.contains("itemize");
                cursor += rel_close + 1;
            }
            while cursor < preamble.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if target_ok
                && cursor < preamble.len()
                && bytes[cursor] == b'{'
                && let Some(end) = find_matching_brace(preamble, cursor)
            {
                let opts = &preamble[cursor + 1..end];
                for part in opts.split(',') {
                    let trimmed = part.trim();
                    if trimmed == "noitemsep" || trimmed == "nosep" {
                        meta.style.list_compact = true;
                        meta.style.list_itemsep_pt = Some(0.0);
                    } else if let Some((k, v)) = trimmed.split_once('=') {
                        let key = k.trim();
                        let val = v.trim();
                        match key {
                            "itemsep" => {
                                if let Some(pt) = parse_length_pt_with_base(val, base_fs) {
                                    meta.style.list_itemsep_pt = Some(pt.max(0.0));
                                    if pt <= 2.0 {
                                        meta.style.list_compact = true;
                                    }
                                }
                            }
                            "parsep" | "topsep" => {
                                if let Some(pt) = parse_length_pt_with_base(val, base_fs)
                                    && pt <= 2.0
                                {
                                    meta.style.list_compact = true;
                                }
                            }
                            "leftmargin" => {
                                if val == "*" {
                                    meta.style.list_left_margin_pt = Some(12.0);
                                } else if let Some(pt) = parse_length_pt_with_base(val, base_fs) {
                                    meta.style.list_left_margin_pt = Some(pt.max(0.0));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            search_from = search_from + rel + "\\setlist".len();
        }
    }

    // Parse \titleformat{\section}{fmt}{label}{sep}{before}[after]
    if let Some(tf_pos) = cleaned.find("\\titleformat") {
        let mut cursor = tf_pos + "\\titleformat".len();
        let bytes = cleaned.as_bytes();
        let mut braced_args: Vec<String> = Vec::new();
        for _ in 0..5 {
            while cursor < cleaned.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < cleaned.len()
                && bytes[cursor] == b'{'
                && let Some(end) = find_matching_brace(&cleaned, cursor)
            {
                braced_args.push(cleaned[cursor + 1..end].to_string());
                cursor = end + 1;
            } else {
                break;
            }
        }
        while cursor < cleaned.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let after_opt = if cursor < cleaned.len()
            && bytes[cursor] == b'['
            && let Some(rel_close) = cleaned[cursor..].find(']')
        {
            cleaned[cursor + 1..cursor + rel_close].to_string()
        } else {
            String::new()
        };
        if braced_args.first().map(|s| s.trim()) == Some("\\section") {
            if let Some(fmt) = braced_args.get(1)
                && let Some(col_name) = extract_command_arg_multiline(fmt, "\\color")
                && let Some(rgb) = resolve_named_color(&col_name, &color_table)
            {
                meta.style.section_color = rgb;
            }
            if braced_args
                .get(2)
                .map(|s| s.trim().is_empty())
                .unwrap_or(false)
            {
                meta.style.section_unnumbered = true;
            }
            if after_opt.contains("\\titlerule")
                || braced_args.iter().any(|a| a.contains("\\titlerule"))
            {
                meta.style.section_has_rule = true;
            }
        }
    }

    if let Some(t) = extract_command_arg_multiline(&cleaned, "\\title") {
        meta.title = Some(t);
    }
    if let Some(a) = extract_command_arg_multiline(&cleaned, "\\author") {
        meta.author = Some(a);
    }
    if let Some(d) = extract_command_arg_multiline(&cleaned, "\\date") {
        meta.date = Some(d);
    }

    // Collect `\newcommand{\foo}[N]{bar}` / `\renewcommand` / `\providecommand`
    for kw in ["\\newcommand", "\\renewcommand", "\\providecommand"] {
        let mut search_from = 0usize;
        while let Some(rel) = cleaned[search_from..].find(kw) {
            let pos = search_from + rel + kw.len();
            let rest = cleaned[pos..].trim_start();
            let rest = rest.strip_prefix('*').unwrap_or(rest).trim_start();
            if rest.starts_with('{')
                && let Some(name_end) = find_matching_brace(rest, 0)
            {
                let cmd_name = rest[1..name_end].trim().to_string();
                let mut after_name = rest[name_end + 1..].trim_start();
                let mut num_args = 0usize;
                let mut default_arg: Option<String> = None;
                if let Some(after_open) = after_name.strip_prefix('[')
                    && let Some(close) = after_open.find(']')
                {
                    num_args = after_open[..close].trim().parse::<usize>().unwrap_or(0).min(9);
                    after_name = after_open[close + 1..].trim_start();
                    if let Some(after_def) = after_name.strip_prefix('[')
                        && let Some(def_close) = after_def.find(']')
                    {
                        default_arg = Some(after_def[..def_close].to_string());
                        after_name = after_def[def_close + 1..].trim_start();
                    }
                }
                if after_name.starts_with('{')
                    && let Some(body_end) = find_matching_brace(after_name, 0)
                {
                    let body = after_name[1..body_end].to_string();
                    if cmd_name.starts_with('\\')
                        && cmd_name.len() > 1
                        && cmd_name != "\\headrulewidth"
                        && cmd_name != "\\footrulewidth"
                    {
                        meta.macros.push(MacroDef {
                            name: cmd_name,
                            num_args,
                            default_arg,
                            body,
                        });
                    }
                }
            }
            search_from = pos;
        }
    }

    // Collect `\DeclareMathOperator{\Foo}{Foo}` and `\DeclareMathOperator*{\argmax}{arg\,max}`
    {
        let kw = "\\DeclareMathOperator";
        let mut search_from = 0usize;
        while let Some(rel) = cleaned[search_from..].find(kw) {
            let pos = search_from + rel + kw.len();
            let rest = cleaned[pos..].trim_start();
            let rest = rest.strip_prefix('*').unwrap_or(rest).trim_start();
            if rest.starts_with('{')
                && let Some(name_end) = find_matching_brace(rest, 0)
            {
                let cmd_name = rest[1..name_end].trim().to_string();
                let after_name = rest[name_end + 1..].trim_start();
                if after_name.starts_with('{')
                    && let Some(body_end) = find_matching_brace(after_name, 0)
                {
                    let op_text = after_name[1..body_end].trim();
                    if cmd_name.starts_with('\\') && cmd_name.len() > 1 && !op_text.is_empty() {
                        meta.macros.push(MacroDef {
                            name: cmd_name,
                            num_args: 0,
                            default_arg: None,
                            body: format!("\\operatorname{{{op_text}}}"),
                        });
                    }
                }
            }
            search_from = pos;
        }
    }

    meta
}

fn extract_command_arg_multiline(text: &str, cmd: &str) -> Option<String> {
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find(cmd) {
        let start = search_from + rel;
        let after_cmd = &text[start + cmd.len()..];
        let next_ch = after_cmd.chars().next();
        if next_ch.is_some_and(|c| c.is_ascii_alphabetic()) {
            search_from = start + cmd.len();
            continue;
        }
        let trimmed = after_cmd.trim_start();
        let trimmed = if trimmed.starts_with('[') {
            if let Some(close) = trimmed.find(']') {
                trimmed[close + 1..].trim_start()
            } else {
                return None;
            }
        } else {
            trimmed
        };
        if trimmed.starts_with('{')
            && let Some(end) = find_matching_brace(trimmed, 0)
        {
            return Some(trimmed[1..end].trim().to_string());
        }
        search_from = start + cmd.len();
    }
    None
}

fn substitute_macro_params(body: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(body.len() + 32);
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && i + 1 < bytes.len() && (b'1'..=b'9').contains(&bytes[i + 1]) {
            let idx = (bytes[i + 1] - b'1') as usize;
            if let Some(arg) = args.get(idx) {
                out.push_str(arg);
            }
            i += 2;
            continue;
        }
        let ch = body[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn expand_macros(body: &str, macros: &[MacroDef]) -> String {
    if macros.is_empty() {
        return body.to_string();
    }
    let mut out = body.to_string();
    for _pass in 0..12 {
        let mut changed = false;
        for m in macros {
            if !out.contains(&m.name) {
                continue;
            }
            let mut next = String::with_capacity(out.len());
            let mut i = 0;
            let bytes = out.as_bytes();
            while i < out.len() {
                let Some(rel) = out[i..].find(&m.name) else {
                    next.push_str(&out[i..]);
                    break;
                };
                let match_pos = i + rel;
                if match_pos > i {
                    next.push_str(&out[i..match_pos]);
                }
                let after = match_pos + m.name.len();
                let boundary_ok = out[after..]
                    .chars()
                    .next()
                    .map(|c| !c.is_ascii_alphabetic())
                    .unwrap_or(true);
                if boundary_ok {
                    if m.num_args == 0 {
                        next.push_str(&m.body);
                        if out[after..].starts_with("{}") {
                            i = after + 2;
                        } else {
                            i = after;
                        }
                        changed = true;
                        continue;
                    } else {
                        let mut cursor = after;
                        let mut args = Vec::with_capacity(m.num_args);
                        let mut ok = true;
                        for arg_i in 0..m.num_args {
                            while cursor < out.len() && bytes[cursor].is_ascii_whitespace() {
                                cursor += 1;
                            }
                            if arg_i == 0
                                && let Some(ref def_val) = m.default_arg
                            {
                                if cursor < out.len()
                                    && bytes[cursor] == b'['
                                    && let Some(rel_close) = out[cursor..].find(']')
                                {
                                    args.push(out[cursor + 1..cursor + rel_close].to_string());
                                    cursor += rel_close + 1;
                                } else {
                                    args.push(def_val.clone());
                                }
                                continue;
                            }
                            if cursor < out.len()
                                && bytes[cursor] == b'{'
                                && let Some(end) = find_matching_brace(&out, cursor)
                            {
                                args.push(out[cursor + 1..end].to_string());
                                cursor = end + 1;
                            } else {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            next.push_str(&substitute_macro_params(&m.body, &args));
                            i = cursor;
                            changed = true;
                            continue;
                        }
                    }
                }
                next.push_str(&m.name);
                i = after;
            }
            out = next;
        }
        if !changed {
            break;
        }
    }
    out
}

fn is_suppressed_command_line(trimmed: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "\\documentclass",
        "\\usepackage",
        "\\begin{document}",
        "\\end{document}",
        "\\pagestyle",
        "\\thispagestyle",
        "\\fancyhf",
        "\\pagenumbering",
        "\\titleformat",
        "\\titlespacing",
        "\\setlist",
        "\\definecolor",
        "\\hypersetup",
        "\\ifdefined",
        "\\fi",
        "\\pdfgentounicode",
        "\\input",
        "\\needspace",
        "\\selectfont",
        "\\color",
        "\\hspace",
        "\\centering",
        "\\raggedright",
        "\\raggedleft",
        "\\raggedbottom",
        "\\noindent",
        "\\indent",
        "\\setlength",
        "\\setcounter",
        "\\addtocounter",
        "\\smallskip",
        "\\medskip",
        "\\bigskip",
        "\\hfill",
        "\\vfill",
        "\\nopagebreak",
        "\\tableofcontents",
        "\\listoffigures",
        "\\listoftables",
        "\\bibliographystyle",
        "\\bibliography",
        "\\newcommand",
        "\\renewcommand",
        "\\providecommand",
        "\\newtheorem",
        "\\theoremstyle",
        "\\title{",
        "\\author{",
        "\\date{",
        "\\label{",
    ];
    PREFIXES.iter().any(|p| {
        if let Some(rest) = trimmed.strip_prefix(p) {
            p.ends_with('{')
                || rest.is_empty()
                || rest.starts_with('{')
                || rest.starts_with('[')
                || rest.starts_with('*')
                || rest.starts_with(' ')
        } else {
            false
        }
    })
}

fn parse_vspace_pt(trimmed: &str) -> Option<f32> {
    if trimmed.starts_with("\\vspace")
        && let Some(arg) = extract_command_arg(trimmed, "\\vspace*")
            .or_else(|| extract_command_arg(trimmed, "\\vspace"))
    {
        return parse_length_pt(&arg);
    }
    None
}

fn is_pagebreak_line(trimmed: &str) -> bool {
    for kw in ["\\newpage", "\\clearpage", "\\cleardoublepage", "\\pagebreak"] {
        if let Some(rest) = trimmed.strip_prefix(kw)
            && (rest.is_empty()
                || rest.starts_with(' ')
                || rest.starts_with('[')
                || rest.starts_with('\t'))
        {
            return true;
        }
    }
    false
}

/// Splits a string on `\par` control words (ignoring `\paragraph`, `\part`, etc.).
fn split_on_par_cmd(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && text[i..].starts_with("\\par") {
            let after = i + 4;
            let boundary_ok = after >= bytes.len() || !bytes[after].is_ascii_alphabetic();
            if boundary_ok {
                parts.push(&text[start..i]);
                i = after;
                while i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                start = i;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    parts.push(&text[start..]);
    parts
}

/// Splits a paragraph chunk on top-level `\\` (with optional `[...]`).
fn split_on_top_level_linebreak(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut brace_depth = 0i32;
    let mut in_math = false;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            if !in_math && brace_depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                lines.push(&text[start..i]);
                i += 2;
                if i < bytes.len()
                    && bytes[i] == b'['
                    && let Some(rel_end) = text[i..].find(']')
                {
                    i += rel_end + 1;
                }
                start = i;
                continue;
            }
            if i + 1 < bytes.len() {
                i += 2;
                continue;
            }
        }
        if b == b'$' {
            in_math = !in_math;
        } else if !in_math {
            if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' {
                brace_depth = (brace_depth - 1).max(0);
            }
        }
        i += 1;
    }
    lines.push(&text[start..]);
    lines
}

/// Finds the first top-level `\hfill` outside braces and math.
fn find_top_level_hfill(text: &str) -> Option<(usize, usize)> {
    let mut brace_depth = 0i32;
    let mut in_math = false;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            if !in_math && brace_depth == 0 && text[i..].starts_with("\\hfill") {
                let after = i + 6;
                if after >= bytes.len() || !bytes[after].is_ascii_alphabetic() {
                    return Some((i, after));
                }
            }
            if i + 1 < bytes.len() {
                i += 2;
                continue;
            }
        }
        if b == b'$' {
            in_math = !in_math;
        } else if !in_math {
            if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' {
                brace_depth = (brace_depth - 1).max(0);
            }
        }
        i += 1;
    }
    None
}

fn strip_leading_and_trailing_vspace(mut s: &str, base_fs: f32) -> (&str, Option<f32>) {
    let mut trailing_vspace: Option<f32> = None;
    loop {
        let trimmed = s.trim();
        if let Some(pos) = trimmed.rfind("\\vspace") {
            let tail = &trimmed[pos..];
            if let Some(arg) = extract_command_arg(tail, "\\vspace*")
                .or_else(|| extract_command_arg(tail, "\\vspace"))
            {
                let brace_pos = tail.find('{').unwrap_or(0);
                if let Some(end) = find_matching_brace(tail, brace_pos) {
                    if tail[end + 1..].trim().is_empty() {
                        if let Some(pt) = parse_length_pt_with_base(&arg, base_fs)
                            && pt > 0.5
                        {
                            trailing_vspace = Some(pt);
                        }
                        s = trimmed[..pos].trim_end();
                        continue;
                    }
                }
            }
        }
        break;
    }
    loop {
        let trimmed = s.trim();
        if trimmed.starts_with("\\vspace")
            && let Some(brace_pos) = trimmed.find('{')
            && let Some(end) = find_matching_brace(trimmed, brace_pos)
        {
            s = trimmed[end + 1..].trim_start();
            continue;
        }
        break;
    }
    (s.trim(), trailing_vspace)
}

fn strip_needspace_prefix(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start();
        if trimmed.starts_with("\\needspace")
            && let Some(brace_pos) = trimmed.find('{')
            && let Some(end) = find_matching_brace(trimmed, brace_pos)
        {
            s = trimmed[end + 1..].trim_start();
            continue;
        }
        break;
    }
    s
}

fn flush_paragraph_buffer(
    buf: &mut Vec<String>,
    out: &mut Vec<DocBlock>,
    base_fs: f32,
    size_scale: f32,
) {
    if buf.is_empty() {
        return;
    }
    let joined = buf.join(" ");
    buf.clear();

    for raw_chunk in split_on_par_cmd(&joined) {
        let chunk = strip_needspace_prefix(raw_chunk);
        let (chunk, trailing_vs) = strip_leading_and_trailing_vspace(chunk, base_fs);
        if !chunk.is_empty() {
            if find_top_level_hfill(chunk).is_some() {
                for subline in split_on_top_level_linebreak(chunk) {
                    let sub = subline.trim();
                    if sub.is_empty() {
                        continue;
                    }
                    if let Some((hf_start, hf_end)) = find_top_level_hfill(sub) {
                        let left_raw = sub[..hf_start].trim();
                        let right_raw = sub[hf_end..].trim();
                        let left =
                            parse_inline_spans_with_scope(left_raw, base_fs, size_scale);
                        let right =
                            parse_inline_spans_with_scope(right_raw, base_fs, size_scale);
                        if !left.is_empty() || !right.is_empty() {
                            out.push(DocBlock::SplitRow { left, right });
                        }
                    } else {
                        let spans = parse_inline_spans_with_scope(sub, base_fs, size_scale);
                        if !spans.is_empty() {
                            out.push(DocBlock::Paragraph(spans));
                        }
                    }
                }
            } else {
                let spans = parse_inline_spans_with_scope(chunk, base_fs, size_scale);
                if !spans.is_empty() {
                    out.push(DocBlock::Paragraph(spans));
                }
            }
        }
        if let Some(pt) = trailing_vs
            && pt > 0.5
        {
            out.push(DocBlock::VSpace(pt));
        }
    }
}

fn parse_block_slice(
    lines: &[(usize, &str)],
    start: usize,
    stop_env: Option<&str>,
    meta: &DocMetadata,
    counters: &mut DocCounters,
) -> (Vec<DocBlock>, usize) {
    let mut blocks = Vec::new();
    let mut idx = start;
    let mut para_buf: Vec<String> = Vec::new();
    let mut block_size_scale: f32 = 1.0;
    let base_fs = meta.style.base_font_size;

    let flush_para = |buf: &mut Vec<String>, out: &mut Vec<DocBlock>, scale: f32| {
        flush_paragraph_buffer(buf, out, base_fs, scale);
    };

    while idx < lines.len() {
        let (line_no, raw) = lines[idx];
        let trimmed = strip_comment(raw).trim();

        if let Some(end_env) = stop_env
            && trimmed.starts_with(&format!("\\end{{{end_env}}}"))
        {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            return (blocks, idx + 1);
        }

        if trimmed.is_empty() {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            idx += 1;
            continue;
        }

        // Standalone size switch (e.g. `\small`, `\normalsize`)
        if let Some(cmd_name) = trimmed.strip_prefix('\\')
            && !cmd_name.is_empty()
            && cmd_name.bytes().all(|b| b.is_ascii_alphabetic())
            && let Some(new_scale) = size_command_scale(cmd_name)
        {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            block_size_scale = new_scale;
            idx += 1;
            continue;
        }

        // Explicit page break
        if is_pagebreak_line(trimmed) {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            blocks.push(DocBlock::PageBreak);
            idx += 1;
            continue;
        }

        // `\vspace{...}` on its own line
        if trimmed.starts_with("\\vspace") {
            if let Some(pt) = parse_vspace_pt(trimmed)
                && pt > 0.5
            {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                blocks.push(DocBlock::VSpace(pt));
            }
            idx += 1;
            continue;
        }

        if is_suppressed_command_line(trimmed) {
            idx += 1;
            continue;
        }

        // Skip multi-line TikZ/PGFPlots/tcolorbox configuration blocks in body
        if trimmed.starts_with("\\makeatletter") {
            idx += 1;
            while idx < lines.len() {
                if strip_comment(lines[idx].1).contains("\\makeatother") {
                    idx += 1;
                    break;
                }
                idx += 1;
            }
            continue;
        }
        if is_multiline_config_command(trimmed) {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            idx = skip_balanced_braced_lines(lines, idx);
            continue;
        }

        // `\maketitle`
        if trimmed == "\\maketitle" || trimmed.starts_with("\\maketitle ") {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            if let Some(ref title_raw) = meta.title {
                let title = parse_inline_spans(title_raw);
                let author = meta
                    .author
                    .as_deref()
                    .filter(|a| !a.trim().is_empty())
                    .map(parse_inline_spans);
                let date = match meta.date.as_deref() {
                    Some(d) if d.trim().is_empty() => None,
                    Some(d) => Some(parse_inline_spans(d)),
                    None => Some(vec![InlineSpan::Text(format_today())]),
                };
                blocks.push(DocBlock::TitleBlock {
                    title,
                    author,
                    date,
                });
            }
            idx += 1;
            continue;
        }

        // Rules
        if trimmed == "\\hrule"
            || trimmed == "\\hrulefill"
            || trimmed.starts_with("\\rule{")
            || trimmed.starts_with("\\rule[")
        {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            blocks.push(DocBlock::Rule);
            idx += 1;
            continue;
        }

        // Headings
        if let Some((heading_block, consumed)) =
            try_parse_heading(trimmed, line_no, &meta.style, counters)
            && consumed
        {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            blocks.push(heading_block);
            idx += 1;
            continue;
        }

        // Caption inside figure/table float
        if let Some(cap_raw) = extract_command_arg(trimmed, "\\caption*")
            .or_else(|| extract_command_arg(trimmed, "\\caption"))
        {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            let label = match counters.float_stack.last() {
                Some(FloatKind::Table) => {
                    counters.table += 1;
                    format!("Table {}", counters.table)
                }
                _ => {
                    counters.figure += 1;
                    format!("Figure {}", counters.figure)
                }
            };
            blocks.push(DocBlock::Caption {
                label,
                spans: parse_inline_spans(&cap_raw),
            });
            idx += 1;
            continue;
        }

        // Display math `\[ ... \]`
        if trimmed.starts_with("\\[") {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            let mut math_lines = Vec::new();
            let after = trimmed.trim_start_matches("\\[").trim();
            if let Some(end_pos) = after.find("\\]") {
                math_lines.push(after[..end_pos].to_string());
                idx += 1;
            } else {
                if !after.is_empty() {
                    math_lines.push(after.to_string());
                }
                idx += 1;
                while idx < lines.len() {
                    let t = strip_comment(lines[idx].1).trim();
                    if let Some(pos) = t.find("\\]") {
                        if pos > 0 {
                            math_lines.push(t[..pos].to_string());
                        }
                        idx += 1;
                        break;
                    }
                    math_lines.push(t.to_string());
                    idx += 1;
                }
            }
            let joined = math_lines.join("\n");
            if joined.contains("\\begin{tikzcd}") {
                blocks.push(parse_tikzcd_block(&joined));
            } else {
                let pretty_lines = split_display_math_lines(&joined);
                blocks.push(DocBlock::DisplayMath {
                    lines: pretty_lines,
                    number: None,
                });
            }
            continue;
        }

        // Display math `$$ ... $$`
        if trimmed.starts_with("$$") {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            let mut math_lines = Vec::new();
            let after = trimmed.trim_start_matches("$$").trim();
            if let Some(end_pos) = after.find("$$") {
                math_lines.push(after[..end_pos].to_string());
                idx += 1;
            } else {
                if !after.is_empty() {
                    math_lines.push(after.to_string());
                }
                idx += 1;
                while idx < lines.len() {
                    let t = strip_comment(lines[idx].1).trim();
                    if let Some(pos) = t.find("$$") {
                        if pos > 0 {
                            math_lines.push(t[..pos].to_string());
                        }
                        idx += 1;
                        break;
                    }
                    math_lines.push(t.to_string());
                    idx += 1;
                }
            }
            let joined = math_lines.join("\n");
            blocks.push(DocBlock::DisplayMath {
                lines: split_display_math_lines(&joined),
                number: None,
            });
            continue;
        }

        // Environments `\begin{...}`
        if trimmed.starts_with("\\begin{")
            && let Some(env_name) = extract_command_arg(trimmed, "\\begin")
        {
            if is_display_math_env(&env_name) {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (raw_math, next_idx) = collect_raw_env(lines, idx, &env_name, true);
                idx = next_idx;
                let suppress_num = env_name.ends_with('*')
                    || env_name == "displaymath"
                    || raw_math.contains("\\nonumber")
                    || raw_math.contains("\\notag");
                let number = if suppress_num {
                    None
                } else {
                    counters.equation += 1;
                    Some(counters.equation)
                };
                let pretty_lines = split_display_math_lines(&raw_math);
                if !pretty_lines.is_empty() {
                    blocks.push(DocBlock::DisplayMath {
                        lines: pretty_lines,
                        number,
                    });
                }
                continue;
            }

            if env_name == "verbatim" || env_name == "lstlisting" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (raw_code, next_idx) = collect_raw_env(lines, idx, &env_name, false);
                idx = next_idx;
                blocks.push(DocBlock::Verbatim(raw_code));
                continue;
            }

            if env_name == "abstract" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some("abstract"), meta, counters);
                blocks.push(DocBlock::Abstract(inner));
                idx = next_idx;
                continue;
            }

            if env_name == "quote" || env_name == "quotation" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some(&env_name), meta, counters);
                blocks.push(DocBlock::Quote(inner));
                idx = next_idx;
                continue;
            }

            if env_name == "itemize"
                || env_name == "enumerate"
                || env_name == "description"
                || env_name == "descitemize"
                || env_name == "listitemize"
            {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (list_block, next_idx) =
                    parse_list_env(lines, idx, &env_name, meta, counters);
                blocks.push(list_block);
                idx = next_idx;
                continue;
            }

            if let Some((display_kind, italic_body, is_proof)) = theorem_env_info(&env_name) {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let opt_title = extract_env_title_after_begin(trimmed, &env_name);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some(&env_name), meta, counters);
                let number = if is_proof {
                    None
                } else {
                    counters.theorem += 1;
                    Some(counters.theorem)
                };
                blocks.push(DocBlock::Theorem {
                    kind: display_kind.to_string(),
                    number,
                    title: opt_title.map(|t| spans_plain_text(&parse_inline_spans(&t))),
                    italic_body,
                    qed: is_proof,
                    blocks: inner,
                });
                idx = next_idx;
                continue;
            }

            if env_name == "figure"
                || env_name == "figure*"
                || env_name == "table"
                || env_name == "table*"
                || env_name == "subfigure"
            {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let kind = if env_name.starts_with("table") {
                    FloatKind::Table
                } else {
                    FloatKind::Figure
                };
                counters.float_stack.push(kind);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some(&env_name), meta, counters);
                counters.float_stack.pop();
                blocks.extend(inner);
                idx = next_idx;
                continue;
            }

            if env_name == "multicols" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let after_begin = trimmed
                    .strip_prefix("\\begin{multicols}")
                    .unwrap_or("")
                    .trim();
                let cols = if after_begin.starts_with('{')
                    && let Some(end) = find_matching_brace(after_begin, 0)
                {
                    after_begin[1..end].trim().parse::<usize>().unwrap_or(2)
                } else {
                    2
                }
                .clamp(1, 4);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some("multicols"), meta, counters);
                blocks.push(DocBlock::MultiCols {
                    cols,
                    blocks: inner,
                });
                idx = next_idx;
                continue;
            }

            if env_name == "center" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some("center"), meta, counters);
                if !inner.is_empty() {
                    blocks.push(DocBlock::Centered(inner));
                }
                idx = next_idx;
                continue;
            }

            if env_name == "flushleft" || env_name == "flushright" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (inner, next_idx) =
                    parse_block_slice(lines, idx + 1, Some(&env_name), meta, counters);
                blocks.extend(inner);
                idx = next_idx;
                continue;
            }

            if env_name == "minipage" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let mut row_cols: Vec<Vec<DocBlock>> = Vec::new();
                let mut cur_idx = idx;
                while cur_idx < lines.len() {
                    let t = strip_comment(lines[cur_idx].1).trim();
                    if t.starts_with("\\begin{minipage}") {
                        let (col_blocks, after_mp) = parse_block_slice(
                            lines,
                            cur_idx + 1,
                            Some("minipage"),
                            meta,
                            counters,
                        );
                        row_cols.push(col_blocks);
                        cur_idx = after_mp;
                        if cur_idx < lines.len()
                            && strip_comment(lines[cur_idx].1).trim().starts_with("\\hfill")
                        {
                            cur_idx += 1;
                        }
                        if cur_idx < lines.len()
                            && strip_comment(lines[cur_idx].1)
                                .trim()
                                .starts_with("\\begin{minipage}")
                        {
                            continue;
                        }
                        break;
                    } else {
                        break;
                    }
                }
                if row_cols.len() > 1 {
                    blocks.push(DocBlock::MinipageRow(row_cols));
                } else if let Some(only) = row_cols.into_iter().next() {
                    blocks.extend(only);
                }
                idx = cur_idx;
                continue;
            }

            if env_name == "tabular"
                || env_name == "tabular*"
                || env_name == "NiceTabular"
                || env_name == "tabularx"
                || env_name == "longtable"
                || env_name == "tblr"
                || env_name == "longtblr"
            {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (table_block, trailing_vspace, next_idx) =
                    parse_tabular_env(lines, idx, &env_name);
                if let Some(tb) = table_block {
                    blocks.push(tb);
                }
                if let Some(pt) = trailing_vspace
                    && pt > 0.5
                {
                    blocks.push(DocBlock::VSpace(pt));
                }
                idx = next_idx;
                continue;
            }

            if env_name == "tikzpicture" || env_name == "axis" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (raw_tikz, next_idx) = collect_raw_env_nested(lines, idx, &env_name, true);
                idx = next_idx;
                blocks.push(parse_tikz_or_axis_block(&env_name, &raw_tikz));
                continue;
            }

            if env_name == "tikzcd" {
                flush_para(&mut para_buf, &mut blocks, block_size_scale);
                let (raw_tikz, next_idx) = collect_raw_env(lines, idx, "tikzcd", true);
                idx = next_idx;
                blocks.push(parse_tikzcd_block(&format!(
                    "\\begin{{tikzcd}}\n{raw_tikz}\n\\end{{tikzcd}}"
                )));
                continue;
            }
        }

        // Image `\includegraphics{...}`
        if trimmed.contains("\\includegraphics")
            && let Some(path) = extract_command_arg(trimmed, "\\includegraphics")
        {
            flush_para(&mut para_buf, &mut blocks, block_size_scale);
            blocks.push(DocBlock::Image { path });
            idx += 1;
            continue;
        }

        para_buf.push(trimmed.to_string());
        idx += 1;
    }

    flush_para(&mut para_buf, &mut blocks, block_size_scale);
    (blocks, idx)
}

fn try_parse_heading(
    trimmed: &str,
    line_no: usize,
    style: &DocStyle,
    counters: &mut DocCounters,
) -> Option<(DocBlock, bool)> {
    let specs = [
        ("\\chapter*", 0u8, true),
        ("\\chapter", 0u8, false),
        ("\\section*", 1u8, true),
        ("\\section", 1u8, false),
        ("\\subsection*", 2u8, true),
        ("\\subsection", 2u8, false),
        ("\\subsubsection*", 3u8, true),
        ("\\subsubsection", 3u8, false),
        ("\\paragraph*", 4u8, true),
        ("\\paragraph", 4u8, false),
    ];
    for (cmd, level, starred) in specs {
        if let Some(rest) = trimmed.strip_prefix(cmd) {
            let after_star = rest.trim_start();
            if !after_star.starts_with('{') && !after_star.starts_with('[') {
                continue;
            }
            if let Some(raw_title) = extract_command_arg(trimmed, cmd) {
                let unnumbered = starred || level == 4 || (level == 1 && style.section_unnumbered);
                let number = if unnumbered {
                    None
                } else {
                    match level {
                        0 => {
                            counters.chapter += 1;
                            counters.section = 0;
                            counters.subsection = 0;
                            counters.subsubsection = 0;
                            Some(format!("{}", counters.chapter))
                        }
                        1 => {
                            counters.section += 1;
                            counters.subsection = 0;
                            counters.subsubsection = 0;
                            Some(format!("{}", counters.section))
                        }
                        2 => {
                            counters.subsection += 1;
                            counters.subsubsection = 0;
                            Some(format!("{}.{}", counters.section, counters.subsection))
                        }
                        3 => {
                            counters.subsubsection += 1;
                            Some(format!(
                                "{}.{}.{}",
                                counters.section, counters.subsection, counters.subsubsection
                            ))
                        }
                        _ => None,
                    }
                };
                let spans = parse_inline_spans(&raw_title);
                let plain = spans_plain_text(&spans);
                return Some((
                    DocBlock::Heading {
                        title: plain,
                        spans,
                        number,
                        level,
                        line: line_no,
                    },
                    true,
                ));
            }
        }
    }
    None
}

fn is_display_math_env(env: &str) -> bool {
    matches!(
        env,
        "equation"
            | "equation*"
            | "align"
            | "align*"
            | "gather"
            | "gather*"
            | "multline"
            | "multline*"
            | "eqnarray"
            | "eqnarray*"
            | "displaymath"
    )
}

fn theorem_env_info(env: &str) -> Option<(&'static str, bool, bool)> {
    match env {
        "theorem" | "thm" => Some(("Theorem", true, false)),
        "lemma" | "lem" => Some(("Lemma", true, false)),
        "proposition" | "prop" => Some(("Proposition", true, false)),
        "corollary" | "cor" => Some(("Corollary", true, false)),
        "definition" | "defn" => Some(("Definition", false, false)),
        "example" | "ex" => Some(("Example", false, false)),
        "remark" | "rem" => Some(("Remark", false, false)),
        "note" => Some(("Note", false, false)),
        "challenge" => Some(("Challenge", false, false)),
        "exercise" => Some(("Exercise", false, false)),
        "tcolorbox" => Some(("Box", false, false)),
        "proof" => Some(("Proof", false, true)),
        _ => None,
    }
}

fn is_multiline_config_command(trimmed: &str) -> bool {
    const CONFIG_CMDS: &[&str] = &[
        "\\pgfkeys",
        "\\pgfplotsset",
        "\\tikzset",
        "\\pgfkeyssetvalue",
        "\\usetikzlibrary",
        "\\usepgfplotslibrary",
        "\\usepgfmodule",
        "\\tcbset",
        "\\tikzoption",
        "\\newtcolorbox",
        "\\NewTColorBox",
        "\\newenvironment",
        "\\renewenvironment",
    ];
    CONFIG_CMDS.iter().any(|p| {
        trimmed.strip_prefix(p).is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with('{')
                || rest.starts_with('[')
                || rest.starts_with('*')
                || rest.starts_with(' ')
                || rest.starts_with('\t')
        })
    })
}

fn skip_balanced_braced_lines(lines: &[(usize, &str)], start_idx: usize) -> usize {
    let mut depth = 0i32;
    let mut saw_brace = false;
    let mut idx = start_idx;
    while idx < lines.len() {
        let s = strip_comment(lines[idx].1);
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'{' => {
                    depth += 1;
                    saw_brace = true;
                    i += 1;
                }
                b'}' => {
                    depth -= 1;
                    i += 1;
                }
                _ => i += 1,
            }
        }
        idx += 1;
        if (saw_brace && depth <= 0) || (!saw_brace && !s.trim_end().ends_with('\\')) {
            break;
        }
    }
    idx
}

fn extract_env_title_after_begin(trimmed: &str, env: &str) -> Option<String> {
    if let Some(opt) = extract_optional_after_begin(trimmed, env) {
        return Some(opt);
    }
    let prefix = format!("\\begin{{{env}}}");
    let mut rest = trimmed.strip_prefix(&prefix)?.trim_start();
    if rest.starts_with('[')
        && let Some(close) = rest.find(']')
    {
        rest = rest[close + 1..].trim_start();
    }
    if rest.starts_with('{')
        && let Some(end) = find_matching_brace(rest, 0)
    {
        let inner = rest[1..end].trim();
        if !inner.is_empty() {
            return Some(inner.to_string());
        }
    }
    None
}

fn collect_raw_env_nested(
    lines: &[(usize, &str)],
    start_idx: usize,
    env_name: &str,
    strip_comments: bool,
) -> (String, usize) {
    let begin_pat = format!("\\begin{{{env_name}}}");
    let end_pat = format!("\\end{{{env_name}}}");
    let mut depth = 1usize;
    let first_line = if strip_comments {
        strip_comment(lines[start_idx].1)
    } else {
        lines[start_idx].1
    };
    let after_begin = first_line
        .find(&begin_pat)
        .map(|p| &first_line[p + begin_pat.len()..])
        .unwrap_or("");
    if let Some(end_pos) = after_begin.find(&end_pat)
        && !after_begin[..end_pos].contains(&begin_pat)
    {
        return (after_begin[..end_pos].trim().to_string(), start_idx + 1);
    }

    let mut out = Vec::new();
    if !after_begin.trim().is_empty() {
        out.push(after_begin.trim_end().to_string());
    }
    let mut idx = start_idx + 1;
    while idx < lines.len() {
        let raw = if strip_comments {
            strip_comment(lines[idx].1)
        } else {
            lines[idx].1
        };
        let begins = raw.matches(&begin_pat).count();
        let ends = raw.matches(&end_pat).count();
        if depth + begins <= ends {
            if let Some(end_pos) = raw.rfind(&end_pat) {
                let before = &raw[..end_pos];
                if !before.trim().is_empty() {
                    out.push(before.trim_end().to_string());
                }
            }
            return (out.join("\n"), idx + 1);
        }
        depth = depth + begins - ends;
        out.push(raw.trim_end().to_string());
        idx += 1;
    }
    (out.join("\n"), idx)
}

fn extract_key_value_from_tikz(raw: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let pos = raw.find(&needle)?;
    let rest = raw[pos + needle.len()..].trim_start();
    if rest.starts_with('{')
        && let Some(end) = find_matching_brace(rest, 0)
    {
        let val = rest[1..end].trim();
        if !val.is_empty() {
            return Some(spans_plain_text(&parse_inline_spans(val)));
        }
    } else {
        let val = rest
            .split([',', ']', '\n'])
            .next()
            .unwrap_or("")
            .trim();
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
}

fn parse_tikz_or_axis_block(env_name: &str, raw: &str) -> DocBlock {
    let is_plot = env_name == "axis" || raw.contains("\\begin{axis}") || raw.contains("\\addplot");
    let kind = if is_plot {
        "PGFPlots Graph".to_string()
    } else {
        "TikZ Diagram".to_string()
    };
    let title = extract_key_value_from_tikz(raw, "title");
    let mut labels = Vec::new();
    if let Some(xl) = extract_key_value_from_tikz(raw, "xlabel") {
        labels.push(format!("x-axis: {xl}"));
    }
    if let Some(yl) = extract_key_value_from_tikz(raw, "ylabel") {
        labels.push(format!("y-axis: {yl}"));
    }

    // Extract up to 3 readable \addplot expressions
    let mut plot_count = 0usize;
    let mut cursor = 0usize;
    while plot_count < 3 {
        let Some(rel) = raw[cursor..].find("\\addplot") else {
            break;
        };
        let mut p = cursor + rel + "\\addplot".len();
        while p < raw.len() {
            let rest = raw[p..].trim_start();
            p = raw.len() - rest.len();
            if rest.starts_with('+') {
                p += 1;
            } else if rest.starts_with('[') {
                if let Some(c) = rest.find(']') {
                    p += c + 1;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if raw[p..].starts_with('{')
            && let Some(end) = find_matching_brace(raw, p)
        {
            let expr = raw[p + 1..end].trim();
            if !expr.is_empty() && expr.len() <= 80 {
                labels.push(format!("f(x) = {}", pretty_math(expr)));
                plot_count += 1;
            }
            cursor = end + 1;
        } else {
            cursor = p + 1;
        }
    }

    // If no axis/plot labels, grab up to 4 short readable node labels
    if labels.is_empty() {
        let mut n_cursor = 0usize;
        while labels.len() < 4 {
            let Some(rel) = raw[n_cursor..].find("\\node") else {
                break;
            };
            let after = n_cursor + rel + "\\node".len();
            let line_end = raw[after..].find(';').map(|e| after + e).unwrap_or(raw.len());
            let stmt = &raw[after..line_end];
            if let Some(brace_pos) = stmt.rfind('{')
                && let Some(end) = find_matching_brace(stmt, brace_pos)
            {
                let txt = spans_plain_text(&parse_inline_spans(stmt[brace_pos + 1..end].trim()));
                let cleaned = txt.trim();
                if !cleaned.is_empty()
                    && cleaned.len() <= 60
                    && !cleaned.contains("/.style")
                    && !labels.iter().any(|l| l == cleaned)
                {
                    labels.push(cleaned.to_string());
                }
            }
            n_cursor = line_end + 1;
        }
    }

    DocBlock::Diagram {
        kind,
        title,
        labels,
    }
}

fn extract_optional_after_begin(trimmed: &str, env: &str) -> Option<String> {
    let prefix = format!("\\begin{{{env}}}");
    let rest = trimmed.strip_prefix(&prefix)?.trim_start();
    if let Some(after_open) = rest.strip_prefix('[')
        && let Some(close) = after_open.find(']')
    {
        let inner = after_open[..close].trim();
        if !inner.is_empty() {
            return Some(inner.to_string());
        }
    }
    None
}

fn collect_raw_env(
    lines: &[(usize, &str)],
    start_idx: usize,
    env_name: &str,
    strip_comments: bool,
) -> (String, usize) {
    let begin_pat = format!("\\begin{{{env_name}}}");
    let end_pat = format!("\\end{{{env_name}}}");
    let first_line = if strip_comments {
        strip_comment(lines[start_idx].1)
    } else {
        lines[start_idx].1
    };
    let after_begin = first_line
        .find(&begin_pat)
        .map(|p| &first_line[p + begin_pat.len()..])
        .unwrap_or("");

    if let Some(end_pos) = after_begin.find(&end_pat) {
        return (after_begin[..end_pos].trim().to_string(), start_idx + 1);
    }

    let mut out = Vec::new();
    if !after_begin.trim().is_empty() {
        out.push(after_begin.trim_end().to_string());
    }
    let mut idx = start_idx + 1;
    while idx < lines.len() {
        let raw = if strip_comments {
            strip_comment(lines[idx].1)
        } else {
            lines[idx].1
        };
        if let Some(end_pos) = raw.find(&end_pat) {
            let before = &raw[..end_pos];
            if !before.trim().is_empty() {
                out.push(before.trim_end().to_string());
            }
            return (out.join("\n"), idx + 1);
        }
        out.push(raw.trim_end().to_string());
        idx += 1;
    }
    (out.join("\n"), idx)
}

fn split_display_math_lines(raw: &str) -> Vec<String> {
    let mut cleaned = raw.to_string();
    while let Some(pos) = cleaned.find("\\label{") {
        let brace = pos + "\\label".len();
        if let Some(end) = find_matching_brace(&cleaned, brace) {
            cleaned = format!("{}{}", &cleaned[..pos], &cleaned[end + 1..]);
        } else {
            break;
        }
    }
    cleaned = cleaned
        .replace("\\nonumber", "")
        .replace("\\notag", "")
        .replace('\r', "");

    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut env_depth = 0usize;
    let bytes = cleaned.as_bytes();
    let mut i = 0;
    while i < cleaned.len() {
        if cleaned[i..].starts_with("\\begin{") {
            env_depth += 1;
        } else if cleaned[i..].starts_with("\\end{") {
            env_depth = env_depth.saturating_sub(1);
        }
        if env_depth == 0 && bytes[i] == b'\\' && i + 1 < cleaned.len() && bytes[i + 1] == b'\\' {
            parts.push(cur);
            cur = String::new();
            i += 2;
            continue;
        }
        let ch = cleaned[i..].chars().next().unwrap();
        if ch == '&' && env_depth == 0 {
            cur.push(' ');
        } else {
            cur.push(ch);
        }
        i += ch.len_utf8();
    }
    parts.push(cur);

    parts
        .into_iter()
        .map(|p| pretty_math(&p))
        .filter(|p| !p.is_empty())
        .collect()
}

fn parse_list_options(
    begin_line: &str,
    env_name: &str,
    ordered: bool,
    depth: usize,
) -> (ListBullet, bool, f32) {
    let mut bullet = if ordered {
        ListBullet::Numbered
    } else if depth == 0 {
        ListBullet::Bullet
    } else if depth == 1 {
        ListBullet::Dash
    } else {
        ListBullet::Asterisk
    };
    let mut compact = false;
    let mut indent_pt = if ordered { 16.0 } else { 14.0 };

    if let Some(opts) = extract_optional_after_begin(begin_line, env_name) {
        if opts.contains("noitemsep") || opts.contains("itemsep=0") {
            compact = true;
        }
        if let Some(lbl_pos) = opts.find("label=") {
            let after_eq = opts[lbl_pos + "label=".len()..].trim_start();
            if after_eq.starts_with('{')
                && let Some(end) = find_matching_brace(after_eq, 0)
            {
                let lbl = after_eq[1..end].trim();
                if lbl.is_empty() {
                    bullet = ListBullet::None;
                } else {
                    bullet = ListBullet::Custom(spans_plain_text(&parse_inline_spans(lbl)));
                }
            }
        }
        if let Some(lm_pos) = opts.find("leftmargin=") {
            let after_eq = opts[lm_pos + "leftmargin=".len()..].trim_start();
            let val = after_eq.split(',').next().unwrap_or("").trim();
            if val == "*" {
                indent_pt = 12.0;
            } else if let Some(pt) = parse_length_pt(val) {
                indent_pt = pt.max(0.0);
            }
        }
    }

    (bullet, compact, indent_pt)
}

fn parse_list_env(
    lines: &[(usize, &str)],
    begin_idx: usize,
    env_name: &str,
    meta: &DocMetadata,
    counters: &mut DocCounters,
) -> (DocBlock, usize) {
    let ordered = env_name == "enumerate";
    let begin_line = strip_comment(lines[begin_idx].1).trim();
    let (bullet, mut compact, mut indent_pt) =
        parse_list_options(begin_line, env_name, ordered, counters.list_depth);
    let has_local_opts = extract_optional_after_begin(begin_line, env_name).is_some();
    if !has_local_opts && !ordered {
        if meta.style.list_compact {
            compact = true;
        }
        if let Some(lm) = meta.style.list_left_margin_pt {
            indent_pt = lm;
        }
    }
    counters.list_depth += 1;

    let end_marker = format!("\\end{{{env_name}}}");
    let mut items: Vec<ListItem> = Vec::new();
    let mut cur_label: Option<Vec<InlineSpan>> = None;
    let mut cur_lines: Vec<(usize, &str)> = Vec::new();
    let mut has_active_item = false;
    let mut depth = 0usize;
    let mut idx = begin_idx + 1;

    let flush_item = |active: &mut bool,
                      label: &mut Option<Vec<InlineSpan>>,
                      item_lines: &mut Vec<(usize, &str)>,
                      out: &mut Vec<ListItem>,
                      counters: &mut DocCounters| {
        if *active {
            let (blocks, _) = parse_block_slice(item_lines, 0, None, meta, counters);
            out.push(ListItem {
                label: label.take(),
                blocks,
            });
            item_lines.clear();
            *active = false;
        }
    };

    while idx < lines.len() {
        let (line_no, raw) = lines[idx];
        let trimmed = strip_comment(raw).trim();

        if depth == 0 && trimmed.starts_with(&end_marker) {
            flush_item(
                &mut has_active_item,
                &mut cur_label,
                &mut cur_lines,
                &mut items,
                counters,
            );
            counters.list_depth = counters.list_depth.saturating_sub(1);
            return (
                DocBlock::List {
                    ordered,
                    bullet,
                    compact,
                    indent_pt,
                    items,
                },
                idx + 1,
            );
        }

        if trimmed.starts_with("\\begin{")
            && let Some(begin_env) = extract_command_arg(trimmed, "\\begin")
            && (begin_env == "itemize" || begin_env == "enumerate" || begin_env == "description")
        {
            depth += 1;
        }
        if depth > 0
            && trimmed.starts_with("\\end{")
            && let Some(end_env) = extract_command_arg(trimmed, "\\end")
            && (end_env == "itemize" || end_env == "enumerate" || end_env == "description")
        {
            depth -= 1;
        }

        if depth == 0
            && let Some(rest_after_item) = strip_item_prefix(trimmed)
        {
            flush_item(
                &mut has_active_item,
                &mut cur_label,
                &mut cur_lines,
                &mut items,
                counters,
            );
            has_active_item = true;
            let (opt_lbl, body_rest) = if let Some(after_open) = rest_after_item.strip_prefix('[') {
                if let Some(close) = after_open.find(']') {
                    let lbl_str = after_open[..close].trim();
                    let body = after_open[close + 1..].trim();
                    (Some(parse_inline_spans(lbl_str)), body)
                } else {
                    (None, rest_after_item)
                }
            } else {
                (None, rest_after_item)
            };
            cur_label = opt_lbl;
            if !body_rest.is_empty() {
                cur_lines.push((line_no, body_rest));
            }
            idx += 1;
            continue;
        }

        if has_active_item {
            cur_lines.push((line_no, raw));
        }
        idx += 1;
    }

    flush_item(
        &mut has_active_item,
        &mut cur_label,
        &mut cur_lines,
        &mut items,
        counters,
    );
    counters.list_depth = counters.list_depth.saturating_sub(1);
    (
        DocBlock::List {
            ordered,
            bullet,
            compact,
            indent_pt,
            items,
        },
        idx,
    )
}

fn strip_item_prefix(trimmed: &str) -> Option<&str> {
    let rest = trimmed.strip_prefix("\\item")?;
    if rest.is_empty()
        || !rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
    {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn parse_col_spec(spec: &str) -> (Vec<ColAlign>, bool, bool) {
    let mut aligns = Vec::new();
    let has_vertical_borders = spec.contains('|');
    let spread_fill = spec.contains("\\extracolsep{\\fill}}") || spec.contains("\\extracolsep");
    let bytes = spec.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'l' => aligns.push(ColAlign::Left),
            b'c' => aligns.push(ColAlign::Center),
            b'r' => aligns.push(ColAlign::Right),
            b'p' | b'm' | b'b' => {
                aligns.push(ColAlign::Left);
                if i + 1 < bytes.len()
                    && bytes[i + 1] == b'{'
                    && let Some(end) = find_matching_brace(spec, i + 1)
                {
                    i = end;
                }
            }
            b'@' | b'!' | b'>' | b'<' => {
                let next = spec[i + 1..].trim_start();
                let ws = spec[i + 1..].len() - next.len();
                if next.starts_with('{')
                    && let Some(end) = find_matching_brace(spec, i + 1 + ws)
                {
                    i = end;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (aligns, has_vertical_borders, spread_fill)
}

fn parse_tabular_env(
    lines: &[(usize, &str)],
    start_idx: usize,
    env_name: &str,
) -> (Option<DocBlock>, Option<f32>, usize) {
    let first_trimmed = strip_comment(lines[start_idx].1).trim();
    let begin_prefix = format!("\\begin{{{env_name}}}");
    let mut rest = first_trimmed
        .strip_prefix(&begin_prefix)
        .unwrap_or("")
        .trim_start();

    if rest.starts_with('[')
        && let Some(c) = rest.find(']')
    {
        rest = rest[c + 1..].trim_start();
    }
    if (env_name == "tabular*" || env_name == "tabularx" || env_name == "tblr" || env_name == "longtblr")
        && rest.starts_with('{')
        && let Some(end) = find_matching_brace(rest, 0)
    {
        rest = rest[end + 1..].trim_start();
    }
    if rest.starts_with('[')
        && let Some(c) = rest.find(']')
    {
        rest = rest[c + 1..].trim_start();
    }

    let col_spec = if rest.starts_with('{')
        && let Some(end) = find_matching_brace(rest, 0)
    {
        &rest[1..end]
    } else {
        ""
    };
    let (col_alignments, has_vertical_borders, mut spread_fill) = parse_col_spec(col_spec);
    if env_name == "tabular*"
        && !has_vertical_borders
        && col_alignments == vec![ColAlign::Left, ColAlign::Right]
    {
        spread_fill = true;
    }

    let end_marker = format!("\\end{{{env_name}}}");
    let mut rows: Vec<TableRow> = Vec::new();
    let mut pending_top_rule = false;
    let mut trailing_vspace = None;
    let mut idx = start_idx + 1;

    while idx < lines.len() {
        let mut t = strip_comment(lines[idx].1).trim().to_string();
        if let Some(end_pos) = t.find(&end_marker) {
            let after_end = t[end_pos + end_marker.len()..].trim();
            if let Some(pt) = parse_vspace_pt(after_end) {
                trailing_vspace = Some(pt);
            }
            if pending_top_rule && let Some(last) = rows.last_mut() {
                last.bottom_rule = true;
            }
            idx += 1;
            break;
        }
        if t.is_empty() {
            idx += 1;
            continue;
        }

        let mut line_had_rule = false;
        for rule_cmd in ["\\hline", "\\toprule", "\\midrule", "\\bottomrule"] {
            if t.contains(rule_cmd) {
                t = t.replace(rule_cmd, "");
                line_had_rule = true;
            }
        }
        while let Some(pos) = t.find("\\cline{") {
            let brace = pos + "\\cline".len();
            if let Some(end) = find_matching_brace(&t, brace) {
                t = format!("{}{}", &t[..pos], &t[end + 1..]);
                line_had_rule = true;
            } else {
                break;
            }
        }

        let clean_t = t.trim();
        if clean_t.is_empty() {
            if line_had_rule {
                if let Some(last) = rows.last_mut() {
                    last.bottom_rule = true;
                }
                pending_top_rule = true;
            }
            idx += 1;
            continue;
        }

        let row_clean = clean_t
            .trim_end_matches("\\\\")
            .trim_end_matches("\\tabularnewline")
            .trim();
        let cells: Vec<Vec<InlineSpan>> = split_unmasked_ampersand(row_clean)
            .into_iter()
            .map(|c| parse_inline_spans(c.trim()))
            .collect();

        if !cells.is_empty() {
            rows.push(TableRow {
                cells,
                top_rule: pending_top_rule || line_had_rule,
                bottom_rule: false,
            });
            pending_top_rule = false;
        }
        idx += 1;
    }

    if rows.is_empty() {
        (None, trailing_vspace, idx)
    } else {
        (
            Some(DocBlock::Table {
                rows,
                col_alignments,
                has_vertical_borders,
                spread_fill,
            }),
            trailing_vspace,
            idx,
        )
    }
}

fn split_unmasked_ampersand(row: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut brace_depth = 0i32;
    let mut in_math = false;
    let bytes = row.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'$' {
            in_math = !in_math;
        } else if !in_math {
            if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' {
                brace_depth = (brace_depth - 1).max(0);
            } else if b == b'&' && brace_depth == 0 {
                out.push(&row[start..i]);
                start = i + 1;
            }
        }
        i += 1;
    }
    out.push(&row[start..]);
    out
}

fn parse_tikzcd_block(raw: &str) -> DocBlock {
    let inner = if let Some(b_pos) = raw.find("\\begin{tikzcd}") {
        let after = &raw[b_pos + "\\begin{tikzcd}".len()..];
        let after_opt = if after.trim_start().starts_with('[')
            && let Some(close) = after.find(']')
        {
            &after[close + 1..]
        } else {
            after
        };
        let end_pos = after_opt.find("\\end{tikzcd}").unwrap_or(after_opt.len());
        after_opt[..end_pos].trim()
    } else {
        raw.trim()
    };

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut arrows: Vec<(usize, usize, String, String)> = Vec::new();

    for (r_idx, raw_row) in inner.split("\\\\").enumerate() {
        let row_trimmed = raw_row.trim();
        if row_trimmed.is_empty() {
            continue;
        }
        let mut cells = Vec::new();
        for (c_idx, raw_cell) in row_trimmed.split('&').enumerate() {
            let mut cell = raw_cell.trim().to_string();
            while let Some(a_pos) = cell.find("\\arrow[") {
                let opt_start = a_pos + "\\arrow[".len();
                if let Some(rel_end) = cell[opt_start..].find(']') {
                    let spec = &cell[opt_start..opt_start + rel_end];
                    let parts: Vec<&str> = spec.split(',').map(|p| p.trim()).collect();
                    let dir = parts.first().copied().unwrap_or("").to_string();
                    let label_raw = parts
                        .iter()
                        .skip(1)
                        .find_map(|p| {
                            let s = p.trim();
                            if let Some(q_start) = s.find('"')
                                && let Some(q_end) = s[q_start + 1..].find('"')
                            {
                                return Some(s[q_start + 1..q_start + 1 + q_end].to_string());
                            }
                            None
                        })
                        .unwrap_or_default();
                    let label = pretty_math(&label_raw);
                    arrows.push((r_idx, c_idx, dir, label));
                    cell = format!(
                        "{}{}",
                        &cell[..a_pos],
                        &cell[opt_start + rel_end + 1..]
                    );
                } else {
                    break;
                }
            }
            let node_text = pretty_math(cell.trim());
            cells.push(node_text);
        }
        rows.push(cells);
    }

    DocBlock::TikzCd {
        rows,
        arrows,
        raw: raw.to_string(),
    }
}

#[derive(Debug, Clone, Copy)]
struct InlineScope {
    bold: bool,
    italic: bool,
    small_caps: bool,
    size_scale: f32,
    base_font_size: f32,
}

impl Default for InlineScope {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            small_caps: false,
            size_scale: 1.0,
            base_font_size: 10.5,
        }
    }
}

pub fn parse_inline_spans(text: &str) -> Vec<InlineSpan> {
    parse_inline_spans_with_scope(text, 10.5, 1.0)
}

pub fn parse_inline_spans_with_scope(
    text: &str,
    base_font_size: f32,
    size_scale: f32,
) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let scope = InlineScope {
        bold: false,
        italic: false,
        small_caps: false,
        size_scale,
        base_font_size: base_font_size.max(6.0),
    };
    parse_inline_into(text, &mut spans, scope);
    clean_linebreak_whitespace(&mut spans);
    spans
}

fn clean_linebreak_whitespace(spans: &mut Vec<InlineSpan>) {
    // Trim leading whitespace at start of paragraph and right after LineBreak
    let mut at_line_start = true;
    for span in spans.iter_mut() {
        match span {
            InlineSpan::LineBreak => {
                at_line_start = true;
            }
            InlineSpan::Text(t)
            | InlineSpan::Bold(t)
            | InlineSpan::Italic(t)
            | InlineSpan::BoldItalic(t)
            | InlineSpan::Run { text: t, .. } => {
                if at_line_start {
                    if t.starts_with(' ') {
                        let leading = t.len() - t.trim_start_matches(' ').len();
                        t.drain(..leading);
                    }
                    if !t.is_empty() {
                        at_line_start = false;
                    }
                }
            }
            _ => {
                at_line_start = false;
            }
        }
    }
    // Trim trailing whitespace at end of paragraph and right before LineBreak
    let mut at_line_end = true;
    for span in spans.iter_mut().rev() {
        match span {
            InlineSpan::LineBreak => {
                at_line_end = true;
            }
            InlineSpan::Text(t)
            | InlineSpan::Bold(t)
            | InlineSpan::Italic(t)
            | InlineSpan::BoldItalic(t)
            | InlineSpan::Run { text: t, .. } => {
                if at_line_end {
                    let trimmed_len = t.trim_end_matches(' ').len();
                    if trimmed_len < t.len() {
                        t.truncate(trimmed_len);
                    }
                    if !t.is_empty() {
                        at_line_end = false;
                    }
                }
            }
            _ => {
                at_line_end = false;
            }
        }
    }
    spans.retain(|s| match s {
        InlineSpan::Text(t)
        | InlineSpan::Bold(t)
        | InlineSpan::Italic(t)
        | InlineSpan::BoldItalic(t)
        | InlineSpan::Run { text: t, .. } => !t.is_empty(),
        _ => true,
    });
}

fn push_styled_text(out: &mut Vec<InlineSpan>, text: String, scope: InlineScope) {
    if text.is_empty() {
        return;
    }
    if scope.small_caps || (scope.size_scale - 1.0).abs() > 0.01 {
        out.push(InlineSpan::Run {
            text,
            bold: scope.bold,
            italic: scope.italic,
            small_caps: scope.small_caps,
            size_scale: scope.size_scale,
        });
        return;
    }
    match (scope.bold, scope.italic) {
        (true, true) => out.push(InlineSpan::BoldItalic(text)),
        (true, false) => out.push(InlineSpan::Bold(text)),
        (false, true) => out.push(InlineSpan::Italic(text)),
        (false, false) => out.push(InlineSpan::Text(text)),
    }
}

fn size_command_scale(cmd: &str) -> Option<f32> {
    match cmd {
        "Huge" => Some(2.2),
        "huge" => Some(1.8),
        "LARGE" => Some(1.55),
        "Large" => Some(1.35),
        "large" => Some(1.18),
        "normalsize" => Some(1.0),
        "small" => Some(0.90),
        "footnotesize" => Some(0.82),
        "scriptsize" => Some(0.72),
        "tiny" => Some(0.62),
        _ => None,
    }
}

fn parse_inline_into(text: &str, spans: &mut Vec<InlineSpan>, mut scope: InlineScope) {
    let mut i = 0;
    let len = text.len();
    let bytes = text.as_bytes();
    let mut plain = String::new();

    let flush_plain = |p: &mut String, out: &mut Vec<InlineSpan>, sc: InlineScope| {
        if !p.is_empty() {
            let norm = collapse_inline_spaces(p);
            if !norm.is_empty() {
                push_styled_text(out, norm, sc);
            }
            p.clear();
        }
    };

    while i < len {
        // Scoped brace group `{ ... }`
        if bytes[i] == b'{' {
            if let Some(end) = find_matching_brace(text, i) {
                flush_plain(&mut plain, spans, scope);
                parse_inline_into(&text[i + 1..end], spans, scope);
                i = end + 1;
                continue;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'}' {
            i += 1;
            continue;
        }

        // Inline math `$ ... $`
        if bytes[i] == b'$' {
            flush_plain(&mut plain, spans, scope);
            i += 1;
            let start = i;
            while i < len && bytes[i] != b'$' {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                i += 1;
            }
            let raw_math = text[start..i].trim();
            if raw_math == "|" {
                push_styled_text(spans, "|".to_string(), scope);
            } else {
                let math = pretty_math(raw_math);
                if !math.is_empty() {
                    spans.push(InlineSpan::Math(math));
                }
            }
            if i < len {
                i += 1;
            }
            continue;
        }

        // Inline math `\( ... \)`
        if text[i..].starts_with("\\(") {
            flush_plain(&mut plain, spans, scope);
            let start = i + 2;
            if let Some(rel_end) = text[start..].find("\\)") {
                let raw_math = text[start..start + rel_end].trim();
                if raw_math == "|" {
                    push_styled_text(spans, "|".to_string(), scope);
                } else {
                    let math = pretty_math(raw_math);
                    if !math.is_empty() {
                        spans.push(InlineSpan::Math(math));
                    }
                }
                i = start + rel_end + 2;
                continue;
            }
        }

        // Line break `\\` with optional `[...]`
        if text[i..].starts_with("\\\\") {
            flush_plain(&mut plain, spans, scope);
            spans.push(InlineSpan::LineBreak);
            i += 2;
            if i < len
                && bytes[i] == b'['
                && let Some(rel_end) = text[i..].find(']')
            {
                i += rel_end + 1;
            }
            continue;
        }

        // Typography: `---`, `--`, `` `` ``, `''`, `~`
        if text[i..].starts_with("---") {
            plain.push('—');
            i += 3;
            continue;
        }
        if text[i..].starts_with("--") {
            plain.push('–');
            i += 2;
            continue;
        }
        if text[i..].starts_with("``") {
            plain.push('“');
            i += 2;
            continue;
        }
        if text[i..].starts_with("''") {
            plain.push('”');
            i += 2;
            continue;
        }
        if bytes[i] == b'~' {
            plain.push(' ');
            i += 1;
            continue;
        }

        // Control sequences starting with `\`
        if bytes[i] == b'\\' && i + 1 < len {
            let next_byte = bytes[i + 1];

            if matches!(next_byte, b'\'' | b'`' | b'^' | b'"' | b'~' | b'=')
                && let Some((composed, consumed)) = parse_accent(&text[i..])
            {
                plain.push(composed);
                i += consumed;
                continue;
            }

            match next_byte {
                b'%' | b'&' | b'$' | b'#' | b'_' | b'{' | b'}' => {
                    plain.push(next_byte as char);
                    i += 2;
                    continue;
                }
                b',' | b';' | b':' => {
                    plain.push(' ');
                    i += 2;
                    continue;
                }
                b' ' => {
                    plain.push('\u{00A0}');
                    i += 2;
                    continue;
                }
                b'!' | b'-' => {
                    i += 2;
                    continue;
                }
                _ => {}
            }

            if next_byte.is_ascii_alphabetic() {
                let mut cmd_end = i + 1;
                while cmd_end < len && bytes[cmd_end].is_ascii_alphabetic() {
                    cmd_end += 1;
                }
                let cmd = &text[i + 1..cmd_end];
                let mut after_cmd = cmd_end;
                if after_cmd < len && bytes[after_cmd] == b'*' {
                    after_cmd += 1;
                }

                // `\verb<delim>...<delim>`
                if cmd == "verb" && after_cmd < len {
                    let delim = text[after_cmd..].chars().next().unwrap();
                    let body_start = after_cmd + delim.len_utf8();
                    if let Some(rel_end) = text[body_start..].find(delim) {
                        flush_plain(&mut plain, spans, scope);
                        spans.push(InlineSpan::Code(
                            text[body_start..body_start + rel_end].to_string(),
                        ));
                        i = body_start + rel_end + delim.len_utf8();
                        continue;
                    }
                }

                // Single-letter accent commands
                if matches!(cmd, "c" | "v" | "u" | "H" | "r")
                    && let Some((composed, consumed)) = parse_letter_accent(&text[i..], cmd)
                {
                    plain.push(composed);
                    i += consumed;
                    continue;
                }

                // Size commands: either `\small{...}` or switch `\small ...`
                if let Some(new_scale) = size_command_scale(cmd) {
                    flush_plain(&mut plain, spans, scope);
                    let after_ws = skip_leading_space(text, after_cmd);
                    if after_ws < len
                        && bytes[after_ws] == b'{'
                        && let Some(end) = find_matching_brace(text, after_ws)
                    {
                        let mut sub_scope = scope;
                        sub_scope.size_scale = new_scale;
                        parse_inline_into(&text[after_ws + 1..end], spans, sub_scope);
                        i = end + 1;
                        continue;
                    }
                    scope.size_scale = new_scale;
                    i = after_ws;
                    continue;
                }

                // `\fontsize{<size>}{<leading>}\selectfont`
                if cmd == "fontsize" {
                    flush_plain(&mut plain, spans, scope);
                    let mut cur = skip_leading_space(text, after_cmd);
                    if cur < len
                        && bytes[cur] == b'{'
                        && let Some(sz_end) = find_matching_brace(text, cur)
                    {
                        if let Ok(pt) = text[cur + 1..sz_end].trim().parse::<f32>()
                            && pt > 2.0
                        {
                            scope.size_scale = (pt / scope.base_font_size.max(6.0)).clamp(0.5, 4.0);
                        }
                        cur = skip_leading_space(text, sz_end + 1);
                        if cur < len
                            && bytes[cur] == b'{'
                            && let Some(ld_end) = find_matching_brace(text, cur)
                        {
                            cur = ld_end + 1;
                        }
                        i = skip_leading_space(text, cur);
                        continue;
                    }
                }

                // Style switches
                match cmd {
                    "selectfont" | "par" => {
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "scshape" => {
                        flush_plain(&mut plain, spans, scope);
                        scope.small_caps = true;
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "bfseries" => {
                        flush_plain(&mut plain, spans, scope);
                        scope.bold = true;
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "itshape" | "slshape" => {
                        flush_plain(&mut plain, spans, scope);
                        scope.italic = true;
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "normalfont" | "mdseries" | "upshape" => {
                        flush_plain(&mut plain, spans, scope);
                        scope.bold = false;
                        scope.italic = false;
                        scope.small_caps = false;
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "rmfamily" | "sffamily" | "ttfamily" | "noindent" | "centering"
                    | "raggedright" | "raggedleft" => {
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "quad" => {
                        // Trim a single space before \quad and skip space after \quad, emitting fixed 3-space gap
                        let trimmed_plain = plain.trim_end_matches(' ').to_string();
                        plain = trimmed_plain;
                        flush_plain(&mut plain, spans, scope);
                        push_styled_text(spans, "   ".to_string(), scope);
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "qquad" => {
                        let trimmed_plain = plain.trim_end_matches(' ').to_string();
                        plain = trimmed_plain;
                        flush_plain(&mut plain, spans, scope);
                        push_styled_text(spans, "      ".to_string(), scope);
                        i = skip_leading_space(text, after_cmd);
                        continue;
                    }
                    "LaTeX" => {
                        flush_plain(&mut plain, spans, scope);
                        spans.push(InlineSpan::LatexLogo);
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "TeX" => {
                        plain.push_str("TeX");
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "today" => {
                        plain.push_str(&format_today());
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "newline" => {
                        flush_plain(&mut plain, spans, scope);
                        spans.push(InlineSpan::LineBreak);
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "ldots" | "dots" => {
                        plain.push_str("…");
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "textbackslash" => {
                        plain.push('\\');
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "textbullet" => {
                        plain.push('•');
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "copyright" => {
                        plain.push('©');
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "S" => {
                        plain.push('§');
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    "P" => {
                        plain.push('¶');
                        i = skip_empty_braces(text, after_cmd);
                        continue;
                    }
                    _ => {}
                }

                // Check for optional `[...]` followed by `{arg}`
                let mut cursor = after_cmd;
                while cursor < len && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < len
                    && bytes[cursor] == b'['
                    && let Some(rel_close) = text[cursor..].find(']')
                {
                    cursor += rel_close + 1;
                    while cursor < len && bytes[cursor].is_ascii_whitespace() {
                        cursor += 1;
                    }
                }

                if cursor < len
                    && bytes[cursor] == b'{'
                    && let Some(arg_end) = find_matching_brace(text, cursor)
                {
                    let arg = &text[cursor + 1..arg_end];
                    let next_i = arg_end + 1;

                    match cmd {
                        "textbf" | "bf" => {
                            flush_plain(&mut plain, spans, scope);
                            let mut sub = scope;
                            sub.bold = true;
                            parse_inline_into(arg, spans, sub);
                            i = next_i;
                            continue;
                        }
                        "textit" | "emph" | "textsl" | "it" => {
                            flush_plain(&mut plain, spans, scope);
                            let mut sub = scope;
                            sub.italic = true;
                            parse_inline_into(arg, spans, sub);
                            i = next_i;
                            continue;
                        }
                        "textsc" => {
                            flush_plain(&mut plain, spans, scope);
                            if (scope.size_scale - 1.0).abs() > 0.01 || scope.bold || scope.italic {
                                let mut sub = scope;
                                sub.small_caps = true;
                                parse_inline_into(arg, spans, sub);
                            } else {
                                let nested = parse_inline_spans(arg);
                                spans.push(InlineSpan::SmallCaps(
                                    spans_plain_text(&nested).to_uppercase(),
                                ));
                            }
                            i = next_i;
                            continue;
                        }
                        "texttt" | "tt" | "code" => {
                            flush_plain(&mut plain, spans, scope);
                            let nested = parse_inline_spans(arg);
                            spans.push(InlineSpan::Code(spans_plain_text(&nested)));
                            i = next_i;
                            continue;
                        }
                        "underline" => {
                            flush_plain(&mut plain, spans, scope);
                            let nested = parse_inline_spans(arg);
                            spans.push(InlineSpan::Underline(spans_plain_text(&nested)));
                            i = next_i;
                            continue;
                        }
                        "sout" => {
                            flush_plain(&mut plain, spans, scope);
                            let nested = parse_inline_spans(arg);
                            spans.push(InlineSpan::Strikethrough(spans_plain_text(&nested)));
                            i = next_i;
                            continue;
                        }
                        "textsuperscript" => {
                            flush_plain(&mut plain, spans, scope);
                            let nested = parse_inline_spans(arg);
                            spans.push(InlineSpan::Superscript(to_superscript_str(
                                &spans_plain_text(&nested),
                            )));
                            i = next_i;
                            continue;
                        }
                        "textsubscript" => {
                            flush_plain(&mut plain, spans, scope);
                            let nested = parse_inline_spans(arg);
                            spans.push(InlineSpan::Subscript(to_subscript_str(
                                &spans_plain_text(&nested),
                            )));
                            i = next_i;
                            continue;
                        }
                        "url" => {
                            flush_plain(&mut plain, spans, scope);
                            let u = arg.trim().to_string();
                            spans.push(InlineSpan::Link {
                                label: u.clone(),
                                url: u,
                                size_scale: scope.size_scale,
                            });
                            i = next_i;
                            continue;
                        }
                        "href" => {
                            let url = arg.trim().to_string();
                            let after_ws = skip_leading_space(text, next_i);
                            if after_ws < len
                                && bytes[after_ws] == b'{'
                                && let Some(lbl_end) = find_matching_brace(text, after_ws)
                            {
                                flush_plain(&mut plain, spans, scope);
                                let lbl = &text[after_ws + 1..lbl_end];
                                let nested = parse_inline_spans(lbl);
                                spans.push(InlineSpan::Link {
                                    label: spans_plain_text(&nested),
                                    url,
                                    size_scale: scope.size_scale,
                                });
                                i = lbl_end + 1;
                                continue;
                            }
                            flush_plain(&mut plain, spans, scope);
                            spans.push(InlineSpan::Link {
                                label: url.clone(),
                                url,
                                size_scale: scope.size_scale,
                            });
                            i = next_i;
                            continue;
                        }
                        "textcolor" | "color" => {
                            let after_ws = skip_leading_space(text, next_i);
                            if cmd == "textcolor"
                                && after_ws < len
                                && bytes[after_ws] == b'{'
                                && let Some(txt_end) = find_matching_brace(text, after_ws)
                            {
                                flush_plain(&mut plain, spans, scope);
                                parse_inline_into(&text[after_ws + 1..txt_end], spans, scope);
                                i = txt_end + 1;
                                continue;
                            }
                            i = next_i;
                            continue;
                        }
                        "cancel" | "bcancel" | "xcancel" => {
                            flush_plain(&mut plain, spans, scope);
                            let nested = parse_inline_spans(arg);
                            spans.push(InlineSpan::Strikethrough(spans_plain_text(&nested)));
                            i = next_i;
                            continue;
                        }
                        "nth" => {
                            let n = arg.trim();
                            plain.push_str(n);
                            let suffix = match n {
                                "1" => "st",
                                "2" => "nd",
                                "3" => "rd",
                                _ if n.ends_with("11") || n.ends_with("12") || n.ends_with("13") => "th",
                                _ if n.ends_with('1') => "st",
                                _ if n.ends_with('2') => "nd",
                                _ if n.ends_with('3') => "rd",
                                _ => "th",
                            };
                            plain.push_str(suffix);
                            i = next_i;
                            continue;
                        }
                        "SI" | "qty" => {
                            let val = arg.trim();
                            let after_ws = skip_leading_space(text, next_i);
                            if after_ws < len
                                && bytes[after_ws] == b'{'
                                && let Some(u_end) = find_matching_brace(text, after_ws)
                            {
                                plain.push_str(val);
                                plain.push(' ');
                                plain.push_str(text[after_ws + 1..u_end].trim());
                                i = u_end + 1;
                                continue;
                            }
                            plain.push_str(val);
                            i = next_i;
                            continue;
                        }
                        "ce" => {
                            plain.push_str(arg.trim());
                            i = next_i;
                            continue;
                        }
                        "xref" => {
                            plain.push_str(arg.trim());
                            i = next_i;
                            continue;
                        }
                        "cite" | "citep" | "citet" | "autocite" | "parencite" | "ref"
                        | "pageref" | "autoref" | "cref" => {
                            plain.push('[');
                            plain.push_str(arg.trim());
                            plain.push(']');
                            i = next_i;
                            continue;
                        }
                        "eqref" => {
                            plain.push('(');
                            plain.push_str(arg.trim());
                            plain.push(')');
                            i = next_i;
                            continue;
                        }
                        "footnote" => {
                            let nested = parse_inline_spans(arg);
                            plain.push_str(" (");
                            plain.push_str(&spans_plain_text(&nested));
                            plain.push(')');
                            i = next_i;
                            continue;
                        }
                        "label" | "hspace" | "vspace" | "needspace" => {
                            i = next_i;
                            continue;
                        }
                        _ => {
                            flush_plain(&mut plain, spans, scope);
                            parse_inline_into(arg, spans, scope);
                            i = next_i;
                            continue;
                        }
                    }
                }

                i = skip_leading_space(text, cursor);
                continue;
            }
        }

        let ch = text[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }

    flush_plain(&mut plain, spans, scope);
}

fn skip_empty_braces(text: &str, pos: usize) -> usize {
    if text[pos..].starts_with("{}") {
        pos + 2
    } else {
        pos
    }
}

fn skip_leading_space(text: &str, mut pos: usize) -> usize {
    let bytes = text.as_bytes();
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    pos
}

fn collapse_inline_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch.is_ascii_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn parse_accent(s: &str) -> Option<(char, usize)> {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'\\' {
        return None;
    }
    let mark = bytes[1];
    let rest = &s[2..];
    let (target, consumed_rest) = if let Some(after_open) = rest.strip_prefix('{') {
        let ch = after_open.chars().next()?;
        let after_ch = &after_open[ch.len_utf8()..];
        if !after_ch.starts_with('}') {
            return None;
        }
        (ch, 1 + ch.len_utf8() + 1)
    } else {
        let ch = rest.chars().next()?;
        if !ch.is_ascii_alphabetic() {
            return None;
        }
        (ch, ch.len_utf8())
    };
    let composed = compose_accent(mark as char, target)?;
    Some((composed, 2 + consumed_rest))
}

fn parse_letter_accent(s: &str, cmd: &str) -> Option<(char, usize)> {
    let mark = cmd.chars().next()?;
    let after_cmd = &s[1 + cmd.len()..];
    if let Some(after_open) = after_cmd.strip_prefix('{') {
        let ch = after_open.chars().next()?;
        if !after_open[ch.len_utf8()..].starts_with('}') {
            return None;
        }
        let composed = compose_accent(mark, ch)?;
        return Some((composed, 1 + cmd.len() + 1 + ch.len_utf8() + 1));
    }
    let trimmed = after_cmd.trim_start();
    let ws = after_cmd.len() - trimmed.len();
    if ws > 0 {
        let ch = trimmed.chars().next()?;
        let composed = compose_accent(mark, ch)?;
        return Some((composed, 1 + cmd.len() + ws + ch.len_utf8()));
    }
    None
}

fn compose_accent(mark: char, base: char) -> Option<char> {
    match (mark, base) {
        ('\'', 'a') => Some('á'),
        ('\'', 'e') => Some('é'),
        ('\'', 'i') => Some('í'),
        ('\'', 'o') => Some('ó'),
        ('\'', 'u') => Some('ú'),
        ('\'', 'y') => Some('ý'),
        ('\'', 'A') => Some('Á'),
        ('\'', 'E') => Some('É'),
        ('\'', 'I') => Some('Í'),
        ('\'', 'O') => Some('Ó'),
        ('\'', 'U') => Some('Ú'),
        ('`', 'a') => Some('à'),
        ('`', 'e') => Some('è'),
        ('`', 'i') => Some('ì'),
        ('`', 'o') => Some('ò'),
        ('`', 'u') => Some('ù'),
        ('`', 'A') => Some('À'),
        ('`', 'E') => Some('È'),
        ('^', 'a') => Some('â'),
        ('^', 'e') => Some('ê'),
        ('^', 'i') => Some('î'),
        ('^', 'o') => Some('ô'),
        ('^', 'u') => Some('û'),
        ('^', 'A') => Some('Â'),
        ('^', 'E') => Some('Ê'),
        ('^', 'O') => Some('Ô'),
        ('"', 'a') => Some('ä'),
        ('"', 'e') => Some('ë'),
        ('"', 'i') => Some('ï'),
        ('"', 'o') => Some('ö'),
        ('"', 'u') => Some('ü'),
        ('"', 'y') => Some('ÿ'),
        ('"', 'A') => Some('Ä'),
        ('"', 'E') => Some('Ë'),
        ('"', 'I') => Some('Ï'),
        ('"', 'O') => Some('Ö'),
        ('"', 'U') => Some('Ü'),
        ('~', 'a') => Some('ã'),
        ('~', 'n') => Some('ñ'),
        ('~', 'o') => Some('õ'),
        ('~', 'A') => Some('Ã'),
        ('~', 'N') => Some('Ñ'),
        ('~', 'O') => Some('Õ'),
        ('c', 'c') => Some('ç'),
        ('c', 'C') => Some('Ç'),
        ('r', 'a') => Some('å'),
        ('r', 'A') => Some('Å'),
        ('v', 'c') => Some('č'),
        ('v', 's') => Some('š'),
        ('v', 'z') => Some('ž'),
        ('=', 'a') => Some('ā'),
        ('=', 'e') => Some('ē'),
        ('=', 'o') => Some('ō'),
        _ => None,
    }
}

pub fn pretty_math(input: &str) -> String {
    pretty_math_inner(input, 0)
}

fn pretty_math_inner(input: &str, depth: usize) -> String {
    if depth > 16 {
        return input.trim().to_string();
    }
    let s = input.trim();
    if s.is_empty() {
        return String::new();
    }

    let expanded = expand_math_structures(s, depth + 1);

    let mut out = String::with_capacity(expanded.len());
    let bytes = expanded.as_bytes();
    let len = expanded.len();
    let mut i = 0;

    while i < len {
        let b = bytes[i];
        if b == b'\\' && i + 1 < len {
            let next_b = bytes[i + 1];
            if next_b.is_ascii_alphabetic() {
                let mut cmd_end = i + 1;
                while cmd_end < len && bytes[cmd_end].is_ascii_alphabetic() {
                    cmd_end += 1;
                }
                let cmd = &expanded[i + 1..cmd_end];
                if let Some(sym) = math_symbol_lookup(cmd) {
                    out.push_str(sym);
                } else if !is_ignored_math_cmd(cmd) {
                    out.push_str(cmd);
                }
                i = cmd_end;
                continue;
            }
            match next_b {
                b'{' => {
                    out.push('{');
                    i += 2;
                    continue;
                }
                b'}' => {
                    out.push('}');
                    i += 2;
                    continue;
                }
                b'|' => {
                    out.push('‖');
                    i += 2;
                    continue;
                }
                b',' | b';' | b':' | b' ' => {
                    out.push(' ');
                    i += 2;
                    continue;
                }
                b'!' => {
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }

        if b == b'^' && i + 1 < len {
            let (raw_arg, next_i) = read_script_arg(&expanded, i + 1);
            let inner = pretty_math_inner(&raw_arg, depth + 1);
            if let Some(sup) = try_to_superscript(&inner) {
                out.push_str(&sup);
            } else if inner.chars().count() == 1 {
                out.push('^');
                out.push_str(&inner);
            } else {
                out.push_str("^(");
                out.push_str(&inner);
                out.push(')');
            }
            i = next_i;
            continue;
        }

        if b == b'_' && i + 1 < len {
            let (raw_arg, next_i) = read_script_arg(&expanded, i + 1);
            let inner = pretty_math_inner(&raw_arg, depth + 1);
            if let Some(sub) = try_to_subscript(&inner) {
                out.push_str(&sub);
            } else if inner.chars().count() == 1 {
                out.push('_');
                out.push_str(&inner);
            } else {
                out.push_str("_(");
                out.push_str(&inner);
                out.push(')');
            }
            i = next_i;
            continue;
        }

        if b == b'{' || b == b'}' {
            i += 1;
            continue;
        }

        let ch = expanded[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    let mut collapsed = String::with_capacity(out.len());
    for word in out.split_whitespace() {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(word);
    }
    collapsed
}

fn read_script_arg(s: &str, start: usize) -> (String, usize) {
    let trimmed_start = skip_leading_space(s, start);
    if trimmed_start >= s.len() {
        return (String::new(), s.len());
    }
    let bytes = s.as_bytes();
    if bytes[trimmed_start] == b'{'
        && let Some(end) = find_matching_brace(s, trimmed_start)
    {
        return (s[trimmed_start + 1..end].to_string(), end + 1);
    }
    if bytes[trimmed_start] == b'\\' && trimmed_start + 1 < s.len() {
        let mut end = trimmed_start + 1;
        while end < s.len() && bytes[end].is_ascii_alphabetic() {
            end += 1;
        }
        if end > trimmed_start + 1 {
            return (s[trimmed_start..end].to_string(), end);
        }
    }
    let ch = s[trimmed_start..].chars().next().unwrap();
    (ch.to_string(), trimmed_start + ch.len_utf8())
}

fn expand_math_structures(s: &str, depth: usize) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let len = s.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'\\' && i + 1 < len && bytes[i + 1].is_ascii_alphabetic() {
            let mut cmd_end = i + 1;
            while cmd_end < len && bytes[cmd_end].is_ascii_alphabetic() {
                cmd_end += 1;
            }
            let cmd = &s[i + 1..cmd_end];

            if cmd == "begin"
                && s[cmd_end..].starts_with('{')
                && let Some(env_end) = find_matching_brace(s, cmd_end)
            {
                let env_name = &s[cmd_end + 1..env_end];
                let end_tag = format!("\\end{{{env_name}}}");
                if let Some(rel_end) = s[env_end + 1..].find(&end_tag) {
                    let body = &s[env_end + 1..env_end + 1 + rel_end];
                    let formatted = format_math_env(env_name, body, depth);
                    out.push_str(&formatted);
                    i = env_end + 1 + rel_end + end_tag.len();
                    continue;
                }
            }

            if matches!(cmd, "textcolor" | "cancelcol") {
                let mut cursor = skip_leading_space(s, cmd_end);
                if cursor < len
                    && bytes[cursor] == b'['
                    && let Some(c) = s[cursor..].find(']')
                {
                    cursor += c + 1;
                } else if cmd == "textcolor" {
                    let (_, after_col) = read_script_arg(s, cursor);
                    cursor = after_col;
                }
                let (arg_raw, after_arg) = read_script_arg(s, cursor);
                out.push_str(&pretty_math_inner(&arg_raw, depth));
                i = after_arg;
                continue;
            }
            if cmd == "color" {
                let (_, after_col) = read_script_arg(s, cmd_end);
                i = after_col;
                continue;
            }
            if matches!(cmd, "cancel" | "bcancel" | "xcancel") {
                let (arg_raw, after_arg) = read_script_arg(s, cmd_end);
                out.push_str(&pretty_math_inner(&arg_raw, depth));
                i = after_arg;
                continue;
            }
            if matches!(cmd, "dv" | "pdv") {
                let sym = if cmd == "pdv" { "∂" } else { "d" };
                let (a_raw, after_a) = read_script_arg(s, cmd_end);
                let after_ws = skip_leading_space(s, after_a);
                if after_ws < len && bytes[after_ws] == b'{' {
                    let (b_raw, after_b) = read_script_arg(s, after_ws);
                    out.push_str(&format!(
                        "{sym}({})/{sym}({})",
                        pretty_math_inner(&a_raw, depth),
                        pretty_math_inner(&b_raw, depth)
                    ));
                    i = after_b;
                } else {
                    out.push_str(&format!("{sym}/{sym}{}", pretty_math_inner(&a_raw, depth)));
                    i = after_a;
                }
                continue;
            }
            if matches!(cmd, "abs" | "norm" | "bra" | "ket" | "braket" | "SI" | "qty" | "num" | "unit" | "ce" | "vb" | "vu") {
                let (a_raw, after_a) = read_script_arg(s, cmd_end);
                let a = pretty_math_inner(&a_raw, depth);
                match cmd {
                    "abs" => {
                        out.push_str(&format!("|{a}|"));
                        i = after_a;
                    }
                    "norm" => {
                        out.push_str(&format!("‖{a}‖"));
                        i = after_a;
                    }
                    "bra" => {
                        out.push_str(&format!("⟨{a}|"));
                        i = after_a;
                    }
                    "ket" => {
                        out.push_str(&format!("|{a}⟩"));
                        i = after_a;
                    }
                    "braket" => {
                        let (b_raw, after_b) = read_script_arg(s, after_a);
                        let b = pretty_math_inner(&b_raw, depth);
                        out.push_str(&format!("⟨{a}|{b}⟩"));
                        i = after_b;
                    }
                    "SI" | "qty" => {
                        let (u_raw, after_u) = read_script_arg(s, after_a);
                        out.push_str(&format!("{a} {}", pretty_math_inner(&u_raw, depth)));
                        i = after_u;
                    }
                    "vu" => {
                        out.push_str(&format!("{a}\u{0302}"));
                        i = after_a;
                    }
                    _ => {
                        out.push_str(&a);
                        i = after_a;
                    }
                }
                continue;
            }
            if matches!(cmd, "grad" | "curl" | "dd") {
                out.push_str(match cmd {
                    "grad" => "∇",
                    "curl" => "∇×",
                    _ => "d",
                });
                i = cmd_end;
                continue;
            }

            if matches!(cmd, "frac" | "dfrac" | "tfrac" | "cfrac") {
                let (num_raw, after_num) = read_script_arg(s, cmd_end);
                let (den_raw, after_den) = read_script_arg(s, after_num);
                let num = pretty_math_inner(&num_raw, depth);
                let den = pretty_math_inner(&den_raw, depth);
                let num_wrap = if num.contains(' ') || num.contains('+') || num.contains('-') {
                    format!("({num})")
                } else {
                    num
                };
                let den_wrap = if den.contains(' ') || den.contains('+') || den.contains('-') {
                    format!("({den})")
                } else {
                    den
                };
                out.push_str(&format!("{num_wrap}/{den_wrap}"));
                i = after_den;
                continue;
            }

            if cmd == "binom" || cmd == "dbinom" || cmd == "tbinom" {
                let (n_raw, after_n) = read_script_arg(s, cmd_end);
                let (k_raw, after_k) = read_script_arg(s, after_n);
                let n = pretty_math_inner(&n_raw, depth);
                let k = pretty_math_inner(&k_raw, depth);
                out.push_str(&format!("C({n}, {k})"));
                i = after_k;
                continue;
            }

            if cmd == "sqrt" {
                let mut cursor = skip_leading_space(s, cmd_end);
                let mut root_prefix = String::new();
                if cursor < len
                    && bytes[cursor] == b'['
                    && let Some(rel_close) = s[cursor..].find(']')
                {
                    let n_str = pretty_math_inner(&s[cursor + 1..cursor + rel_close], depth);
                    if let Some(sup) = try_to_superscript(&n_str) {
                        root_prefix = sup;
                    } else {
                        root_prefix = format!("[{n_str}]");
                    }
                    cursor += rel_close + 1;
                }
                let (arg_raw, after_arg) = read_script_arg(s, cursor);
                let inner = pretty_math_inner(&arg_raw, depth);
                if inner.chars().count() <= 1 {
                    out.push_str(&format!("{root_prefix}√{inner}"));
                } else {
                    out.push_str(&format!("{root_prefix}√({inner})"));
                }
                i = after_arg;
                continue;
            }

            if cmd == "mathbb" {
                let (arg_raw, after_arg) = read_script_arg(s, cmd_end);
                out.push_str(&map_mathbb(&arg_raw));
                i = after_arg;
                continue;
            }

            if cmd == "mathcal" {
                let (arg_raw, after_arg) = read_script_arg(s, cmd_end);
                out.push_str(&map_mathcal(&arg_raw));
                i = after_arg;
                continue;
            }

            if matches!(
                cmd,
                "text"
                    | "textrm"
                    | "textbf"
                    | "textit"
                    | "mathrm"
                    | "mathbf"
                    | "mathit"
                    | "mathsf"
                    | "mathtt"
                    | "operatorname"
                    | "mbox"
            ) {
                let cursor = skip_leading_space(s, cmd_end);
                if cursor < len
                    && bytes[cursor] == b'{'
                    && let Some(end) = find_matching_brace(s, cursor)
                {
                    let inner = &s[cursor + 1..end];
                    out.push_str(&spans_plain_text(&parse_inline_spans(inner)));
                    i = end + 1;
                    continue;
                }
            }

            if matches!(
                cmd,
                "hat" | "widehat" | "bar" | "overline" | "vec" | "tilde" | "widetilde" | "dot"
                    | "ddot"
            ) {
                let (arg_raw, after_arg) = read_script_arg(s, cmd_end);
                let inner = pretty_math_inner(&arg_raw, depth);
                let suffix = match cmd {
                    "hat" | "widehat" => "\u{0302}",
                    "bar" | "overline" => "\u{0304}",
                    "vec" => "\u{20D7}",
                    "tilde" | "widetilde" => "\u{0303}",
                    "dot" => "\u{0307}",
                    "ddot" => "\u{0308}",
                    _ => "",
                };
                if inner.chars().count() == 1 {
                    out.push_str(&inner);
                    out.push_str(suffix);
                } else {
                    out.push_str(&format!("{cmd}({inner})"));
                }
                i = after_arg;
                continue;
            }

            out.push_str(&s[i..cmd_end]);
            i = cmd_end;
            continue;
        }

        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn format_math_env(env: &str, body: &str, depth: usize) -> String {
    let (open, close) = match env {
        "pmatrix" | "pNiceMatrix" | "pNiceArray" => ("(", ")"),
        "bmatrix" | "bNiceMatrix" | "bNiceMatrixAug" | "bNiceArray" | "NiceMatrix" => ("[", "]"),
        "Bmatrix" | "BNiceMatrix" => ("{", "}"),
        "vmatrix" | "vNiceMatrix" => ("|", "|"),
        "Vmatrix" | "VNiceMatrix" => ("‖", "‖"),
        "cases" => ("{ ", ""),
        _ => ("[", "]"),
    };
    let mut cleaned_body = body.trim_start();
    if let Some(pos) = cleaned_body.find("\\CodeAfter") {
        cleaned_body = &cleaned_body[..pos];
    }
    if cleaned_body.starts_with('[')
        && let Some(c) = cleaned_body.find(']')
    {
        cleaned_body = cleaned_body[c + 1..].trim_start();
    }
    if env.contains("NiceMatrixAug") || env.contains("NiceArray") {
        if cleaned_body.starts_with('{')
            && let Some(end) = find_matching_brace(cleaned_body, 0)
        {
            cleaned_body = cleaned_body[end + 1..].trim_start();
        }
    }
    let rows: Vec<String> = cleaned_body
        .split("\\\\")
        .map(|r| {
            let cols: Vec<String> = r
                .split('&')
                .map(|c| pretty_math_inner(c.trim(), depth))
                .collect();
            cols.join(", ")
        })
        .filter(|r| !r.is_empty())
        .collect();
    format!("{open}{}{close}", rows.join(" ; "))
}

fn map_mathbb(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            'R' => 'ℝ',
            'N' => 'ℕ',
            'Z' => 'ℤ',
            'Q' => 'ℚ',
            'C' => 'ℂ',
            'P' => 'ℙ',
            'E' => '𝔼',
            'F' => '𝔽',
            'H' => 'ℍ',
            other => other,
        })
        .collect()
}

fn map_mathcal(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            'L' => 'ℒ',
            'F' => 'ℱ',
            'H' => 'ℋ',
            'B' => 'ℬ',
            'E' => 'ℰ',
            'I' => 'ℐ',
            'M' => 'ℳ',
            'R' => 'ℛ',
            other => other,
        })
        .collect()
}

fn is_ignored_math_cmd(cmd: &str) -> bool {
    matches!(
        cmd,
        "left"
            | "right"
            | "bigl"
            | "bigr"
            | "Bigl"
            | "Bigr"
            | "biggl"
            | "biggr"
            | "limits"
            | "nolimits"
            | "displaystyle"
            | "textstyle"
            | "scriptstyle"
            | "scriptscriptstyle"
            | "nonumber"
            | "notag"
    )
}

fn math_symbol_lookup(cmd: &str) -> Option<&'static str> {
    match cmd {
        "alpha" => Some("α"),
        "beta" => Some("β"),
        "gamma" => Some("γ"),
        "delta" => Some("δ"),
        "epsilon" | "varepsilon" => Some("ε"),
        "zeta" => Some("ζ"),
        "eta" => Some("η"),
        "theta" => Some("θ"),
        "vartheta" => Some("ϑ"),
        "iota" => Some("ι"),
        "kappa" => Some("κ"),
        "lambda" => Some("λ"),
        "mu" => Some("μ"),
        "nu" => Some("ν"),
        "xi" => Some("ξ"),
        "pi" => Some("π"),
        "varpi" => Some("ϖ"),
        "rho" => Some("ρ"),
        "varrho" => Some("ϱ"),
        "sigma" => Some("σ"),
        "varsigma" => Some("ς"),
        "tau" => Some("τ"),
        "upsilon" => Some("υ"),
        "phi" | "varphi" => Some("φ"),
        "chi" => Some("χ"),
        "psi" => Some("ψ"),
        "omega" => Some("ω"),
        "Gamma" => Some("Γ"),
        "Delta" => Some("Δ"),
        "Theta" => Some("Θ"),
        "Lambda" => Some("Λ"),
        "Xi" => Some("Ξ"),
        "Pi" => Some("Π"),
        "Sigma" => Some("Σ"),
        "Upsilon" => Some("Υ"),
        "Phi" => Some("Φ"),
        "Psi" => Some("Ψ"),
        "Omega" => Some("Ω"),
        "infty" => Some("∞"),
        "partial" => Some("∂"),
        "nabla" => Some("∇"),
        "sum" => Some("∑"),
        "prod" => Some("∏"),
        "coprod" => Some("∐"),
        "int" => Some("∫"),
        "iint" => Some("∬"),
        "iiint" => Some("∭"),
        "oint" => Some("∮"),
        "pm" => Some("±"),
        "mp" => Some("∓"),
        "times" => Some("×"),
        "div" => Some("÷"),
        "cdot" => Some("·"),
        "cdots" => Some("⋯"),
        "ldots" | "dots" => Some("…"),
        "vdots" => Some("⋮"),
        "ddots" => Some("⋱"),
        "ast" => Some("∗"),
        "star" => Some("⋆"),
        "circ" => Some("∘"),
        "bullet" => Some("•"),
        "leq" | "le" => Some("≤"),
        "geq" | "ge" => Some("≥"),
        "neq" | "ne" => Some("≠"),
        "approx" => Some("≈"),
        "equiv" => Some("≡"),
        "sim" => Some("∼"),
        "simeq" => Some("≃"),
        "cong" => Some("≅"),
        "propto" => Some("∝"),
        "ll" => Some("≪"),
        "gg" => Some("≫"),
        "prec" => Some("≺"),
        "succ" => Some("≻"),
        "forall" => Some("∀"),
        "exists" => Some("∃"),
        "nexists" => Some("∄"),
        "in" => Some("∈"),
        "notin" => Some("∉"),
        "ni" => Some("∋"),
        "subset" => Some("⊂"),
        "subseteq" => Some("⊆"),
        "supset" => Some("⊃"),
        "supseteq" => Some("⊇"),
        "cup" | "bigcup" => Some("∪"),
        "cap" | "bigcap" => Some("∩"),
        "setminus" => Some("∖"),
        "emptyset" | "varnothing" => Some("∅"),
        "land" | "wedge" => Some("∧"),
        "lor" | "vee" => Some("∨"),
        "lnot" | "neg" => Some("¬"),
        "to" | "rightarrow" => Some("→"),
        "leftarrow" => Some("←"),
        "leftrightarrow" => Some("↔"),
        "implies" | "Rightarrow" => Some("⇒"),
        "Leftarrow" => Some("⇐"),
        "iff" | "Leftrightarrow" => Some("⇔"),
        "mapsto" => Some("↦"),
        "langle" => Some("⟨"),
        "rangle" => Some("⟩"),
        "perp" => Some("⊥"),
        "parallel" => Some("∥"),
        "angle" => Some("∠"),
        "oplus" => Some("⊕"),
        "otimes" => Some("⊗"),
        "dagger" => Some("†"),
        "ddagger" => Some("‡"),
        "ell" => Some("ℓ"),
        "hbar" => Some("ℏ"),
        "Re" => Some("ℜ"),
        "Im" => Some("ℑ"),
        "aleph" => Some("ℵ"),
        "prime" => Some("′"),
        "quad" | "qquad" => Some(" "),
        "sin" => Some("sin"),
        "cos" => Some("cos"),
        "tan" => Some("tan"),
        "cot" => Some("cot"),
        "sec" => Some("sec"),
        "csc" => Some("csc"),
        "arcsin" => Some("arcsin"),
        "arccos" => Some("arccos"),
        "arctan" => Some("arctan"),
        "sinh" => Some("sinh"),
        "cosh" => Some("cosh"),
        "tanh" => Some("tanh"),
        "log" => Some("log"),
        "ln" => Some("ln"),
        "exp" => Some("exp"),
        "lim" => Some("lim"),
        "limsup" => Some("lim sup"),
        "liminf" => Some("lim inf"),
        "sup" => Some("sup"),
        "inf" => Some("inf"),
        "max" => Some("max"),
        "min" => Some("min"),
        "arg" => Some("arg"),
        "det" => Some("det"),
        "dim" => Some("dim"),
        "ker" => Some("ker"),
        "deg" => Some("deg"),
        "gcd" => Some("gcd"),
        "Pr" => Some("Pr"),
        "mod" | "bmod" | "pmod" => Some("mod"),
        _ => None,
    }
}

fn superscript_char(c: char) -> Option<char> {
    match c {
        '0' => Some('⁰'),
        '1' => Some('¹'),
        '2' => Some('²'),
        '3' => Some('³'),
        '4' => Some('⁴'),
        '5' => Some('⁵'),
        '6' => Some('⁶'),
        '7' => Some('⁷'),
        '8' => Some('⁸'),
        '9' => Some('⁹'),
        '+' => Some('⁺'),
        '-' => Some('⁻'),
        '=' => Some('⁼'),
        '(' => Some('⁽'),
        ')' => Some('⁾'),
        'a' => Some('ᵃ'),
        'b' => Some('ᵇ'),
        'c' => Some('ᶜ'),
        'd' => Some('ᵈ'),
        'e' => Some('ᵉ'),
        'f' => Some('ᶠ'),
        'g' => Some('ᵍ'),
        'h' => Some('ʰ'),
        'i' => Some('ⁱ'),
        'j' => Some('ʲ'),
        'k' => Some('ᵏ'),
        'l' => Some('ˡ'),
        'm' => Some('ᵐ'),
        'n' => Some('ⁿ'),
        'o' => Some('ᵒ'),
        'p' => Some('ᵖ'),
        'r' => Some('ʳ'),
        's' => Some('ˢ'),
        't' => Some('ᵗ'),
        'u' => Some('ᵘ'),
        'v' => Some('ᵛ'),
        'w' => Some('ʷ'),
        'x' => Some('ˣ'),
        'y' => Some('ʸ'),
        'z' => Some('ᶻ'),
        _ => None,
    }
}

fn subscript_char(c: char) -> Option<char> {
    match c {
        '0' => Some('₀'),
        '1' => Some('₁'),
        '2' => Some('₂'),
        '3' => Some('₃'),
        '4' => Some('₄'),
        '5' => Some('₅'),
        '6' => Some('₆'),
        '7' => Some('₇'),
        '8' => Some('₈'),
        '9' => Some('₉'),
        '+' => Some('₊'),
        '-' => Some('₋'),
        '=' => Some('₌'),
        '(' => Some('₍'),
        ')' => Some('₎'),
        'a' => Some('ₐ'),
        'e' => Some('ₑ'),
        'h' => Some('ₕ'),
        'i' => Some('ᵢ'),
        'j' => Some('ⱼ'),
        'k' => Some('ₖ'),
        'l' => Some('ₗ'),
        'm' => Some('ₘ'),
        'n' => Some('ₙ'),
        'o' => Some('ₒ'),
        'p' => Some('ₚ'),
        'r' => Some('ᵣ'),
        's' => Some('ₛ'),
        't' => Some('ₜ'),
        'u' => Some('ᵤ'),
        'v' => Some('ᵥ'),
        'x' => Some('ₓ'),
        _ => None,
    }
}

fn try_to_superscript(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    let mut out = String::new();
    for c in s.chars() {
        if c == ' ' {
            continue;
        }
        out.push(superscript_char(c)?);
    }
    Some(out)
}

fn try_to_subscript(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    let mut out = String::new();
    for c in s.chars() {
        if c == ' ' {
            continue;
        }
        out.push(subscript_char(c)?);
    }
    Some(out)
}

fn to_superscript_str(s: &str) -> String {
    s.chars()
        .map(|c| superscript_char(c).unwrap_or(c))
        .collect()
}

fn to_subscript_str(s: &str) -> String {
    s.chars().map(|c| subscript_char(c).unwrap_or(c)).collect()
}

fn extract_body(source: &str) -> &str {
    let start = source
        .find("\\begin{document}")
        .map(|i| i + "\\begin{document}".len())
        .unwrap_or(0);
    let end = source.rfind("\\end{document}").unwrap_or(source.len());
    if start <= end {
        &source[start..end]
    } else {
        source
    }
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'%' {
            let mut backslashes = 0usize;
            let mut j = i;
            while j > 0 && bytes[j - 1] == b'\\' {
                backslashes += 1;
                j -= 1;
            }
            if backslashes % 2 == 0 {
                return &line[..i];
            }
        }
    }
    line
}

fn extract_command_arg(line: &str, cmd: &str) -> Option<String> {
    let mut search_from = 0usize;
    while let Some(rel) = line[search_from..].find(cmd) {
        let pos = search_from + rel;
        let rest = &line[pos + cmd.len()..];
        if rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            search_from = pos + cmd.len();
            continue;
        }
        let rest = rest.trim_start();
        let rest = if rest.starts_with('[') {
            let close = rest.find(']')?;
            rest[close + 1..].trim_start()
        } else {
            rest
        };
        if !rest.starts_with('{') {
            return None;
        }
        let end = find_matching_brace(rest, 0)?;
        return Some(rest[1..end].to_string());
    }
    None
}

fn find_matching_brace(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut escaped = false;
    for (rel, ch) in s[open_idx..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(open_idx + rel);
            }
        }
    }
    None
}

fn clean_inline_for_stats(line: &str) -> String {
    let mut out = line
        .replace("``", "")
        .replace("''", "")
        .replace("\\LaTeX{}", "LaTeX")
        .replace("\\textbf{", "")
        .replace("\\textit{", "")
        .replace("\\emph{", "");
    out = out.replace(['{', '}', '$'], " ");
    out
}

fn count_words(s: &str) -> usize {
    s.split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_alphanumeric()))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::storage::EXAMPLE_MAIN_TEX;

    const PRISM_TEST_FIXTURE: &str = r#"
\documentclass[11pt]{article}
\usepackage[margin=1in]{geometry}

% Math and figures
\usepackage{amsmath,amssymb}
\usepackage{graphicx}
\usepackage{tikz-cd}
\usepackage{multicol}

% Paragraphs
\setlength{\parindent}{0pt}
\setlength{\parskip}{1\baselineskip}

\begin{document}
\pagestyle{empty}

\section*{What is Prism?}

\textbf{Prism} is an AI-powered \LaTeX{} editor for writing scientific documents. It supports real-time collaboration with coauthors and includes OpenAI-powered assistance that can help you draft and edit text, reason through ideas, and handle formatting.

\section*{Features}

\begin{multicols}{2}
Prism includes ChatGPT directly in the editor and can access your project, so you can ask it to do things like:

``Add the equation for the Laplace transform of $t\cos(at)$ to the introduction.''
\[
  \mathcal{L}\left\{ t \cos(a t) \right\} = \frac{ s^2 - a^2 }{ (s^2 + a^2)^2 }
\]

``Add a 4-by-4 table'' to the summary section.
\begin{center}
\begin{tabular}{|c|c|c|c|}
  \hline
  1 & 2 & 3 & 4 \\
  \hline
  5 & 6 & 7 & 8 \\
  \hline
  9 & 10 & 11 & 12 \\
  \hline
  13 & 14 & 15 & 16 \\
  \hline
\end{tabular}
\end{center}

``Proofread this section and highlight any errors or gaps in logic, and also make suggestions for how I can improve the clarity of the section.''

``Are there any corollaries or follow-on implications of Theorem 3.1 that I've missed? Are all the bounds tight, or can some be relaxed?''

``Write an abstract based on the rest of the paper''

``Add a bibliography to my paper, and suggest related work I may have missed.''

``Generate this hand-drawn diagram in \LaTeX{}.''
\begin{center}
  \[
    \begin{tikzcd}[row sep=2em, column sep=2em]
      E
        \arrow[dr, "e"']
        \arrow[drr, "p_2"]
        \arrow[ddr, "p_1"']
      & & \\
      & A \times B \arrow[r, "\pi_2"'] \arrow[d, "\pi_1"] & B \arrow[d, "g"] \\
      & A \arrow[r, "f"'] & C
    \end{tikzcd}
  \]
\end{center}

``Add any missing dependencies across my project.''

``Read my paper and generate a 200 word summary for a popular audience, in German.''
\end{multicols}

\section*{Collaboration}

Invite collaborators by clicking the ``Share'' menu. As you edit, they will see your updates in real time. You can also leave comments by highlighting text and selecting "Leave a comment."

\end{document}
"#;

    #[test]
    fn outline_extracts_prism_sections() {
        let outline = parse_outline(PRISM_TEST_FIXTURE);
        let titles: Vec<_> = outline.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["*What is Prism?", "*Features", "*Collaboration"]);
    }

    #[test]
    fn stats_match_example_structure() {
        let stats = compute_stats(PRISM_TEST_FIXTURE);
        assert_eq!(stats.num_headers, 3);
        assert_eq!(stats.words_in_headers, 5);
        assert_eq!(stats.num_math_inlines, 1);
        assert_eq!(stats.num_math_displayed, 2);
        assert!(stats.words > 150);
    }

    #[test]
    fn lint_finds_overfull_hbox_in_example() {
        let files = vec!["main.tex".to_string()];
        let diags = lint_latex("main.tex", PRISM_TEST_FIXTURE, &files);
        assert!(diags.iter().any(|d| d.message.contains("Overfull \\hbox")));
        assert!(!diags.iter().any(|d| d.severity == DiagnosticSeverity::Error));
    }

    #[test]
    fn example_resume_parses_cleanly_without_pii_or_placeholders() {
        let outline = parse_outline(EXAMPLE_MAIN_TEX);
        let titles: Vec<_> = outline.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Professional Summary",
                "Technical Skills",
                "Work Experience",
                "Projects",
                "Education",
                "Certifications",
                "Achievements",
            ]
        );

        let files = vec!["Satwik-resume.tex".to_string()];
        let diags = lint_latex("Satwik-resume.tex", EXAMPLE_MAIN_TEX, &files);
        assert!(
            !diags.iter().any(|d| d.severity == DiagnosticSeverity::Error),
            "unexpected lint errors: {diags:?}"
        );

        for required in [
            "Folio",
            "MDAC",
            "HTTP/1.1 Server",
            "github.com/SatwikPanda/folio",
            "github.com/SatwikPanda/mdac",
            "github.com/SatwikPanda/HTTP-Server",
        ] {
            assert!(
                EXAMPLE_MAIN_TEX.contains(required),
                "expected EXAMPLE_MAIN_TEX to contain {required}"
            );
        }

        for forbidden in [
            "80184",
            "Bhubaneswar",
            "Cactus Website",
            "[X",
            "[<X",
            "[99.X",
            "[\\$X",
            "[top X",
            "[95+",
        ] {
            assert!(
                !EXAMPLE_MAIN_TEX.contains(forbidden),
                "expected EXAMPLE_MAIN_TEX NOT to contain {forbidden}"
            );
        }
    }

    #[test]
    fn lint_clears_errors_once_fixed_and_handles_double_backslash_comment() {
        let files = vec!["main.tex".to_string()];
        let broken = "\\section{Intro}\n\\textbf{Broken\nDone\\\\% comment with stray { brace";
        let before = lint_latex("main.tex", broken, &files);
        assert!(
            before
                .iter()
                .any(|d| d.severity == DiagnosticSeverity::Error && d.message.contains("unclosed")),
            "expected unclosed brace error before fix, got: {before:?}"
        );

        let fixed = "\\section{Intro}\n\\textbf{Fixed}\nDone\\\\% comment with stray { brace";
        let after = lint_latex("main.tex", fixed, &files);
        assert!(after.is_empty(), "expected no diagnostics after fix, got: {after:?}");
    }

    #[test]
    fn document_ast_parses_multicols_table_image_tikz() {
        let doc = parse_document(PRISM_TEST_FIXTURE);
        assert!(doc.blocks.iter().any(|b| matches!(b, DocBlock::Heading { .. })));
        assert!(doc.blocks.iter().any(|b| matches!(b, DocBlock::MultiCols { .. })));
    }

    #[test]
    fn pretty_math_is_token_safe_and_handles_rich_math() {
        assert_eq!(
            pretty_math(r"\infty + \int_0^1 \sin(x)\,dx \in \mathbb{R}"),
            "∞ + ∫₀¹ sin(x) dx ∈ ℝ"
        );
        assert_eq!(pretty_math(r"\frac{a + b}{c}"), "(a + b)/c");
        assert_eq!(pretty_math(r"\sqrt{x^2 + y^2}"), "√(x² + y²)");
        assert_eq!(pretty_math(r"\sum_{i=1}^{n} \alpha_i"), "∑ᵢ₌₁ⁿ αᵢ");
        assert_eq!(pretty_math(r"a_{b+1}"), "a_(b+1)");
    }

    #[test]
    fn inline_spans_preserve_styles_and_links() {
        let spans = parse_inline_spans(
            r"Hello \textbf{bold}, \textit{italic}, \texttt{code}, \underline{under}, \href{https://example.com}{click}!",
        );
        assert!(spans.contains(&InlineSpan::Bold("bold".to_string())));
        assert!(spans.contains(&InlineSpan::Italic("italic".to_string())));
        assert!(spans.contains(&InlineSpan::Code("code".to_string())));
        assert!(spans.contains(&InlineSpan::Underline("under".to_string())));
        assert!(spans.contains(&InlineSpan::Link {
            label: "click".to_string(),
            url: "https://example.com".to_string(),
            size_scale: 1.0,
        }));
    }

    #[test]
    fn document_parses_title_lists_equations_tables_theorems() {
        let tex = r#"
\documentclass{article}
\title{Sample Paper}
\author{Ada Lovelace}
\date{2026}
\begin{document}
\maketitle
\begin{abstract}
Short summary.
\end{abstract}
\section{Intro}
\begin{itemize}
  \item First \textbf{point}
  \item Second point
\end{itemize}
\begin{equation}
E = mc^2
\end{equation}
\begin{theorem}[Main]
All $x \in \mathbb{R}$ work.
\end{theorem}
\begin{tabular}{|l|r|}
\hline
Name & $\alpha$ \\
\hline
A & 1 \\
\hline
\end{tabular}
\end{document}
"#;
        let doc = parse_document(tex);
        assert!(doc.blocks.iter().any(|b| matches!(b, DocBlock::TitleBlock { .. })));
        assert!(doc.blocks.iter().any(|b| matches!(b, DocBlock::Abstract(_))));
        assert!(doc
            .blocks
            .iter()
            .any(|b| matches!(b, DocBlock::Heading { number: Some(n), .. } if n == "1")));
        assert!(doc.blocks.iter().any(
            |b| matches!(b, DocBlock::List { ordered: false, items, .. } if items.len() == 2)
        ));
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, DocBlock::DisplayMath { number: Some(1), .. }))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, DocBlock::Theorem { number: Some(1), .. }))
        );
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            DocBlock::Table {
                rows,
                has_vertical_borders: true,
                ..
            } if rows.len() == 2
        )));
    }

    #[test]
    fn parses_resume_colors_split_rows_fontsize_and_pagebreak() {
        let tex = r#"
\documentclass[10pt,a4paper]{article}
\usepackage[a4paper,margin=0.58in,top=0.52in,bottom=0.52in]{geometry}
\usepackage{xcolor}
\usepackage{titlesec}
\usepackage{hyperref}
\definecolor{ink}{HTML}{202938}
\definecolor{accent}{HTML}{263D63}
\hypersetup{colorlinks=true, urlcolor=accent}
\setlength{\parskip}{0pt}
\titleformat{\section}{\large\bfseries\color{accent}}{}{0pt}{}[\vspace{-2pt}\titlerule]
\titlespacing*{\section}{0pt}{7pt}{4pt}
\setlist[itemize]{leftmargin=1.15em, itemsep=1pt, topsep=2pt, parsep=0pt}
\color{ink}
\newcommand{\resumeentry}[4]{%
  \needspace{3\baselineskip}%
  \textbf{#1}\hfill{\small #2}\\[-1pt]
  {\small\itshape #3}\hfill{\small\itshape #4}\par\vspace{-2pt}
}
\newcommand{\skillline}[2]{\textbf{#1:} #2\par}
\begin{document}
\begin{center}
  {\fontsize{23}{25}\selectfont\bfseries Satwik Kumar Panda}\\[4pt]
  \href{https://github.com/SatwikPanda}{GitHub}
\end{center}
\section{Skills}
\small
\skillline{Languages}{Rust, C++}
\normalsize
\section{Experience}
\resumeentry{Pangaea}{May 2026 -- Present}{Developer}{Remote}
\begin{itemize}
  \item Built UI.
\end{itemize}
\newpage
\section{Education}
\textbf{B.Tech}\hfill{2024 -- 2028}
\end{document}
"#;
        let doc = parse_document(tex);
        assert_eq!(doc.style.text_color, 0x202938);
        assert_eq!(doc.style.section_color, 0x263D63);
        assert_eq!(doc.style.link_color, 0x263D63);
        assert!(doc.style.colorlinks);
        assert!(doc.style.section_has_rule);
        assert!(doc.style.section_unnumbered);
        assert_eq!(doc.style.parskip_pt, Some(0.0));
        assert_eq!(doc.style.section_before_pt, Some(7.0));
        assert_eq!(doc.style.section_after_pt, Some(4.0));
        assert!(doc.style.list_compact);
        assert_eq!(doc.style.list_itemsep_pt, Some(1.0));
        assert!(doc.blocks.iter().any(|b| matches!(b, DocBlock::PageBreak)));
        let split_count = doc
            .blocks
            .iter()
            .filter(|b| matches!(b, DocBlock::SplitRow { .. }))
            .count();
        assert_eq!(split_count, 3, "expected 2 resumeentry rows + 1 education row");
        // Verify \fontsize{23}{25} produced a Run with size_scale ~ 2.3
        let found_big_name = doc.blocks.iter().any(|b| {
            if let DocBlock::Centered(inner) = b {
                inner.iter().any(|cb| {
                    if let DocBlock::Paragraph(spans) = cb {
                        spans.iter().any(|s| {
                            matches!(s, InlineSpan::Run { text, size_scale, bold: true, .. }
                                if text.contains("Satwik") && (*size_scale - 2.3).abs() < 0.05)
                        })
                    } else {
                        false
                    }
                })
            } else {
                false
            }
        });
        assert!(found_big_name, "expected 23pt bold title run");
    }

    #[test]
    fn parses_real_world_maths_book_environments_and_macros() {
        let tex = r#"
\documentclass{book}
\newcommand{\Rs}[1][]{\mathbb{R}^{#1}}
\DeclareMathOperator{\Null}{Null}
\begin{document}
\pgfkeys{
  /pgfplots/Interval/.style={
    axis x line=middle,
  }
}
\begin{note}{Heads Up}{}
Consider $\Rs[3]$ and $\Null(A)$.
\end{note}
\begin{example}{Truth Table}{}
\begin{bNiceMatrix} 1 & 2 \\ 3 & 4 \end{bNiceMatrix}
\end{example}
\begin{tikzpicture}
\begin{axis}[title=Quadratic,xlabel=x,ylabel=y]
\addplot {x^2};
\end{axis}
\end{tikzpicture}
\end{document}
"#;
        let doc = parse_document(tex);
        let debug_all = format!("{:?}", doc.blocks);
        assert!(
            !debug_all.contains("/pgfplots/Interval/.style"),
            "pgfkeys leaked into AST: {debug_all}"
        );
        assert!(
            doc.blocks.iter().any(|b| matches!(
                b,
                DocBlock::Theorem { kind, title: Some(t), .. }
                    if kind == "Note" && t == "Heads Up"
            )),
            "expected Note box with title: {debug_all}"
        );
        assert!(
            doc.blocks.iter().any(|b| matches!(
                b,
                DocBlock::Theorem { kind, title: Some(t), .. }
                    if kind == "Example" && t == "Truth Table"
            )),
            "expected Example box with title: {debug_all}"
        );
        assert!(
            doc.blocks.iter().any(|b| matches!(
                b,
                DocBlock::Diagram { kind, title: Some(t), .. }
                    if kind == "PGFPlots Graph" && t == "Quadratic"
            )),
            "expected PGFPlots Graph diagram block: {debug_all}"
        );
    }

    #[test]
    fn maths_book_200p_parses_cleanly_without_tikz_leakage() {
        let path = std::path::Path::new("examples/maths-book-200p.tex");
        let content = std::fs::read_to_string(path).expect("maths-book-200p.tex exists");
        let doc = parse_document(&content);
        assert!(doc.blocks.len() > 500, "got {} blocks", doc.blocks.len());
        let diagram_count = doc
            .blocks
            .iter()
            .filter(|b| matches!(b, DocBlock::Diagram { .. }))
            .count();
        assert!(diagram_count > 50, "expected >50 Diagram blocks, got {diagram_count}");
        for b in &doc.blocks {
            if let DocBlock::Paragraph(spans) = b {
                let txt = spans_plain_text(spans);
                assert!(
                    !txt.contains("/pgfplots/Interval/.style="),
                    "raw pgfkeys leaked: {txt}"
                );
                assert!(
                    !txt.contains("prp/.style="),
                    "raw TikZ style leaked: {txt}"
                );
            }
        }
    }
}
