use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::TexEngine;

const DEFAULT_CTAN_BASE_URL: &str = "https://ctan.org";
const DEFAULT_CTAN_MIRROR_URL: &str = "https://mirrors.ctan.org";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedTexEngine {
    pub engine: TexEngine,
    pub reason: String,
    pub packages: Vec<String>,
    pub document_class: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedPackageMetadata {
    name: String,
    version: String,
    source_url: String,
    sty_files: Vec<String>,
    #[serde(default)]
    inferred_engine: Option<TexEngine>,
}

#[derive(Debug, Clone)]
pub struct CachedTexPackage {
    #[allow(dead_code)]
    pub name: String,
    #[allow(dead_code)]
    pub version: String,
    #[allow(dead_code)]
    pub source_url: String,
    #[allow(dead_code)]
    pub sty_paths: Vec<PathBuf>,
    pub macro_preamble: String,
    pub inferred_engine: Option<TexEngine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageSupportStatus {
    BuiltIn,
    ProjectLocal,
    SystemTex,
    DownloadedCtan,
    Missing,
}

impl PackageSupportStatus {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::BuiltIn => "Built-in",
            Self::ProjectLocal => "Local",
            Self::SystemTex => "System TeX",
            Self::DownloadedCtan => "Downloaded (CTAN)",
            Self::Missing => "Missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageAuditEntry {
    pub name: String,
    pub status: PackageSupportStatus,
    pub inferred_from_body: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct CollectedPackageState {
    pub macro_preamble: String,
    pub loaded_packages: Vec<String>,
    pub missing_packages: Vec<String>,
    pub upgraded_engine: Option<TexEngine>,
    pub audit: Vec<PackageAuditEntry>,
}

/// Returns the local cache directory for on-demand downloaded LaTeX packages.
/// Respects `FOLIO_TEX_PACKAGE_CACHE_DIR` for isolated testing.
pub fn package_cache_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("FOLIO_TEX_PACKAGE_CACHE_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("prism-local")
        .join("tex-packages")
}

/// Returns a safe Windows `;`-separated `TEXINPUTS` value with `cache_root//;` prepended.
pub fn build_texinputs_env(cache_root: &Path, existing: Option<&str>) -> String {
    let prefix = format!("{}//;", cache_root.display());
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        Some(prev) => {
            if prev.contains(&prefix) {
                prev.to_string()
            } else {
                format!("{prefix}{prev}")
            }
        }
        None => format!("{prefix};"),
    }
}

/// Validates a CTAN/LaTeX package identifier so it cannot traverse directories or inject flags.
pub fn is_valid_package_name(pkg: &str) -> bool {
    !pkg.is_empty()
        && pkg.len() <= 64
        && pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn strip_comment_preserve_escaped(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'%' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn find_matching_brace(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open_idx) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 2;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn strip_comments_and_verbatim(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut in_verbatim: Option<&str> = None;
    for line in source.lines() {
        if let Some(end_tag) = in_verbatim {
            if line.contains(end_tag) {
                in_verbatim = None;
            }
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("\\begin{verbatim}") {
            if !trimmed.contains("\\end{verbatim}") {
                in_verbatim = Some("\\end{verbatim}");
            }
            continue;
        }
        if trimmed.starts_with("\\begin{lstlisting}") {
            if !trimmed.contains("\\end{lstlisting}") {
                in_verbatim = Some("\\end{lstlisting}");
            }
            continue;
        }
        if trimmed.starts_with("\\begin{comment}") {
            if !trimmed.contains("\\end{comment}") {
                in_verbatim = Some("\\end{comment}");
            }
            continue;
        }
        out.push_str(strip_comment_preserve_escaped(line));
        out.push('\n');
    }
    out
}

/// Extracts unique LaTeX package names declared via `\usepackage[...]{...}` or
/// `\RequirePackage[...]{...}`, preserving first-seen order.
pub fn extract_latex_packages(source: &str) -> Vec<String> {
    let cleaned = strip_comments_and_verbatim(source);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for cmd in ["\\usepackage", "\\RequirePackage"] {
        let mut cursor = 0usize;
        while let Some(rel) = cleaned[cursor..].find(cmd) {
            let after_cmd = cursor + rel + cmd.len();
            // Ensure we matched the full command token (not e.g. \usepackagefoo)
            if let Some(next_ch) = cleaned[after_cmd..].chars().next()
                && next_ch.is_ascii_alphabetic()
            {
                cursor = after_cmd;
                continue;
            }
            let mut rest = cleaned[after_cmd..].trim_start();
            if rest.starts_with('[')
                && let Some(close) = rest.find(']')
            {
                rest = rest[close + 1..].trim_start();
            }
            if rest.starts_with('{')
                && let Some(end) = find_matching_brace(rest, 0)
            {
                let list = &rest[1..end];
                for raw in list.split(',') {
                    let pkg = raw.trim();
                    if is_valid_package_name(pkg) && seen.insert(pkg.to_string()) {
                        out.push(pkg.to_string());
                    }
                }
            }
            cursor = after_cmd;
        }
    }

    out
}

fn extract_document_class(cleaned: &str) -> Option<String> {
    let pos = cleaned.find("\\documentclass")?;
    let mut rest = cleaned[pos + "\\documentclass".len()..].trim_start();
    if rest.starts_with('[')
        && let Some(close) = rest.find(']')
    {
        rest = rest[close + 1..].trim_start();
    }
    if rest.starts_with('{')
        && let Some(end) = find_matching_brace(rest, 0)
    {
        let cls = rest[1..end].trim();
        if !cls.is_empty() {
            return Some(cls.to_string());
        }
    }
    None
}

fn parse_magic_tex_program(source: &str) -> Option<(TexEngine, String)> {
    for line in source.lines().take(20) {
        let trimmed = line.trim();
        if !trimmed.starts_with('%') {
            continue;
        }
        let body = trimmed.trim_start_matches('%').trim();
        let lower = body.to_ascii_lowercase();
        if !lower.starts_with("!tex") {
            continue;
        }
        let after_tex = body[4..].trim();
        let after_lower = after_tex.to_ascii_lowercase();
        let key_rest = if let Some(r) = after_lower.strip_prefix("program") {
            &after_tex[7..7 + r.len()]
        } else if let Some(r) = after_lower.strip_prefix("ts-program") {
            &after_tex[10..10 + r.len()]
        } else {
            continue;
        };
        if let Some((_, val)) = key_rest.split_once('=') {
            let prog = val.trim().to_ascii_lowercase();
            let engine = match prog.as_str() {
                "xelatex" | "xetex" => Some(TexEngine::XeLaTeX),
                "lualatex" | "luatex" => Some(TexEngine::LuaLaTeX),
                "pdflatex" | "pdftex" | "latex" => Some(TexEngine::PdfLaTeX),
                _ => None,
            };
            if let Some(eng) = engine {
                return Some((eng, format!("% !TEX program = {prog}")));
            }
        }
    }
    None
}

fn has_command_token(cleaned: &str, cmd: &str) -> bool {
    let mut from = 0usize;
    while let Some(rel) = cleaned[from..].find(cmd) {
        let end = from + rel + cmd.len();
        let ok = cleaned[end..]
            .chars()
            .next()
            .map(|c| !c.is_ascii_alphabetic())
            .unwrap_or(true);
        if ok {
            return true;
        }
        from = end;
    }
    false
}

/// Automatically detects the best TeX engine (`pdfLaTeX`, `XeLaTeX`, or `LuaLaTeX`) for a file.
pub fn detect_tex_engine_for_source(source: &str) -> DetectedTexEngine {
    let packages = extract_latex_packages(source);
    let cleaned = strip_comments_and_verbatim(source);
    let document_class = extract_document_class(&cleaned);

    if let Some((engine, reason)) = parse_magic_tex_program(source) {
        return DetectedTexEngine {
            engine,
            reason,
            packages,
            document_class,
        };
    }

    const LUALATEX_PKGS: &[&str] = &[
        "luacode",
        "luatexbase",
        "luatextra",
        "luaotfload",
        "luamplib",
        "selnolig",
        "chickenize",
        "emoji",
    ];
    for pkg in &packages {
        if LUALATEX_PKGS.contains(&pkg.as_str()) {
            return DetectedTexEngine {
                engine: TexEngine::LuaLaTeX,
                reason: format!("{pkg} detected"),
                packages,
                document_class,
            };
        }
    }
    for cmd in ["\\directlua", "\\luadirect", "\\luaexec"] {
        if has_command_token(&cleaned, cmd) {
            return DetectedTexEngine {
                engine: TexEngine::LuaLaTeX,
                reason: format!("{cmd} detected"),
                packages,
                document_class,
            };
        }
    }

    const XELATEX_PKGS: &[&str] = &[
        "fontspec",
        "unicode-math",
        "polyglossia",
        "xltxtra",
        "xunicode",
        "xeCJK",
        "xepersian",
        "bidi",
        "ucharclasses",
    ];
    for pkg in &packages {
        if XELATEX_PKGS.contains(&pkg.as_str()) {
            return DetectedTexEngine {
                engine: TexEngine::XeLaTeX,
                reason: format!("{pkg} detected"),
                packages,
                document_class,
            };
        }
    }
    for cmd in [
        "\\setmainfont",
        "\\setsansfont",
        "\\setmonofont",
        "\\newfontfamily",
        "\\XeTeX",
    ] {
        if has_command_token(&cleaned, cmd) {
            return DetectedTexEngine {
                engine: TexEngine::XeLaTeX,
                reason: format!("{cmd} detected"),
                packages,
                document_class,
            };
        }
    }

    let reason = if packages.is_empty() {
        "Default (pdfLaTeX-compatible)".to_string()
    } else {
        format!("{} pdfLaTeX-compatible pkg(s)", packages.len())
    };
    DetectedTexEngine {
        engine: TexEngine::PdfLaTeX,
        reason,
        packages,
        document_class,
    }
}

/// Maps known `.sty` package names to their canonical CTAN package IDs.
pub fn resolve_ctan_package_id(pkg: &str) -> &str {
    match pkg {
        "tikz" | "pgfkeys" | "pgffor" | "pgfcore" => "pgf",
        "subcaption" => "caption",
        "amssymb" => "amsfonts",
        "amsmath" => "amsmath",
        other => other,
    }
}

/// Scans comment/verbatim-stripped document body for environments and commands that depend on
/// external LaTeX packages even when omitted from explicit `\usepackage` declarations.
pub fn infer_implicit_packages(source: &str) -> Vec<String> {
    let cleaned = strip_comments_and_verbatim(source);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |name: &str| {
        if is_valid_package_name(name) && seen.insert(name.to_string()) {
            out.push(name.to_string());
        }
    };

    if cleaned.contains("\\begin{axis}")
        || has_command_token(&cleaned, "\\pgfplotsset")
        || has_command_token(&cleaned, "\\addplot")
        || has_command_token(&cleaned, "\\usepgfplotslibrary")
    {
        push("pgfplots");
    }
    if cleaned.contains("\\begin{tikzpicture}")
        || has_command_token(&cleaned, "\\pgfkeys")
        || has_command_token(&cleaned, "\\tikzset")
        || has_command_token(&cleaned, "\\usetikzlibrary")
    {
        push("pgf");
    }
    if cleaned.contains("\\begin{bNiceMatrix}")
        || cleaned.contains("\\begin{bNiceMatrixAug}")
        || cleaned.contains("\\begin{pNiceMatrix}")
        || cleaned.contains("\\begin{vNiceMatrix}")
        || cleaned.contains("\\begin{VNiceMatrix}")
        || cleaned.contains("\\begin{NiceTabular}")
    {
        push("nicematrix");
    }
    if cleaned.contains("\\begin{tcolorbox}")
        || has_command_token(&cleaned, "\\newtcolorbox")
        || has_command_token(&cleaned, "\\NewTColorBox")
        || has_command_token(&cleaned, "\\tcbset")
    {
        push("tcolorbox");
    }
    if cleaned.contains("\\begin{tblr}") || cleaned.contains("\\begin{longtblr}") {
        push("tabularray");
    }
    if has_command_token(&cleaned, "\\cancel")
        || has_command_token(&cleaned, "\\bcancel")
        || has_command_token(&cleaned, "\\xcancel")
    {
        push("cancel");
    }
    if has_command_token(&cleaned, "\\SI")
        || has_command_token(&cleaned, "\\qty")
        || has_command_token(&cleaned, "\\unit")
    {
        push("siunitx");
    }
    if has_command_token(&cleaned, "\\dv")
        || has_command_token(&cleaned, "\\pdv")
        || has_command_token(&cleaned, "\\bra")
        || has_command_token(&cleaned, "\\ket")
        || has_command_token(&cleaned, "\\braket")
    {
        push("physics");
    }
    if has_command_token(&cleaned, "\\ce") {
        push("mhchem");
    }
    if has_command_token(&cleaned, "\\nth") {
        push("nth");
    }

    out
}

/// Builds a subprocess `Command` that never flashes a terminal window on Windows.
pub(crate) fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn has_kpsewhich() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        hidden_command("kpsewhich")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
}

fn system_tex_has_package(pkg: &str) -> bool {
    if !has_kpsewhich() || !is_valid_package_name(pkg) {
        return false;
    }
    hidden_command("kpsewhich")
        .arg(format!("{pkg}.sty"))
        .output()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false)
}

/// Returns `true` if `pkg` is already handled natively by Folio's built-in LaTeX parser.
pub fn is_builtin_supported_package(pkg: &str) -> bool {
    const BUILTIN: &[&str] = &[
        "geometry",
        "fullpage",
        "amsmath",
        "amssymb",
        "amsthm",
        "amsfonts",
        "mathtools",
        "graphicx",
        "graphics",
        "hyperref",
        "xcolor",
        "color",
        "titlesec",
        "enumitem",
        "enumerate",
        "multicol",
        "booktabs",
        "tabularx",
        "array",
        "longtable",
        "multirow",
        "caption",
        "subcaption",
        "float",
        "listings",
        "fancyvrb",
        "verbatim",
        "url",
        "ulem",
        "soul",
        "microtype",
        "parskip",
        "setspace",
        "fancyhdr",
        "fontenc",
        "inputenc",
        "lmodern",
        "helvet",
        "times",
        "mathptmx",
        "palatino",
        "babel",
        "csquotes",
        "lipsum",
        "blindtext",
        "tikz-cd",
        "fontspec",
        "unicode-math",
        "polyglossia",
        "luacode",
        "etoolbox",
        "xparse",
        "calc",
        "ifthen",
        "latexsym",
        "textcomp",
        "marvosym",
        "fontawesome",
        "fontawesome5",
        "natbib",
        "cite",
        "appendix",
        "makeidx",
        "tocbibind",
        "epigraph",
        "framed",
        "mdframed",
        "pdfpages",
        "pdflscape",
        "lscape",
        "rotating",
        "wrapfig",
        "needspace",
        "bm",
        "mathrsfs",
        "wasysym",
        "stmaryrd",
        "xspace",
        "alltt",
        "shortvrb",
        "showidx",
        "layout",
        "syntonly",
        "hhline",
        "dcolumn",
        "delarray",
        "theorem",
        "ae",
        "aecompl",
        "textcase",
        "indentfirst",
        "ragged2e",
        "changepage",
        "verbatimbox",
        "grffile",
        "epstopdf",
        "comment",
        "afterpage",
        "lastpage",
        "lineno",
        "marginnote",
        "footmisc",
        "titletoc",
        "tocloft",
        "minitoc",
        "cleveref",
        "xr",
        "subfiles",
        "import",
        "standalone",
    ];
    BUILTIN.contains(&pkg)
}

/// Audits every explicit (`\usepackage` / `\RequirePackage`) and implicit (body environment/macro)
/// LaTeX package used by `source`.
pub fn audit_document_packages(source: &str, project_dir: &Path) -> Vec<PackageAuditEntry> {
    let explicit = extract_latex_packages(source);
    let implicit = infer_implicit_packages(source);
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for (name, inferred_from_body) in explicit
        .into_iter()
        .map(|n| (n, false))
        .chain(implicit.into_iter().map(|n| (n, true)))
    {
        if !seen.insert(name.clone()) {
            continue;
        }
        let alias = resolve_ctan_package_id(&name);
        let entry = if is_builtin_supported_package(&name) {
            PackageAuditEntry {
                name,
                status: PackageSupportStatus::BuiltIn,
                inferred_from_body,
                detail: "Handled natively".to_string(),
            }
        } else if project_dir.join(format!("{name}.sty")).is_file() {
            PackageAuditEntry {
                name,
                status: PackageSupportStatus::ProjectLocal,
                inferred_from_body,
                detail: "Found in project folder".to_string(),
            }
        } else if let Some(cached) = load_cached_package(&name)
            .or_else(|| (alias != name).then(|| load_cached_package(alias)).flatten())
        {
            PackageAuditEntry {
                name,
                status: PackageSupportStatus::DownloadedCtan,
                inferred_from_body,
                detail: format!("Cached v{}", cached.version),
            }
        } else if system_tex_has_package(&name) {
            PackageAuditEntry {
                name,
                status: PackageSupportStatus::SystemTex,
                inferred_from_body,
                detail: "Installed in system TeX".to_string(),
            }
        } else {
            PackageAuditEntry {
                name,
                status: PackageSupportStatus::Missing,
                inferred_from_body,
                detail: if inferred_from_body {
                    "Inferred from document body".to_string()
                } else {
                    "Not installed locally".to_string()
                },
            }
        };
        out.push(entry);
    }

    out
}

/// Returns packages referenced by `source` (explicit or implicit) that are NOT built-in supported
/// and not present as local `<pkg>.sty` files inside `project_dir`.
pub fn find_unsupported_packages(source: &str, project_dir: &Path) -> Vec<String> {
    let explicit = extract_latex_packages(source);
    let implicit = infer_implicit_packages(source);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for pkg in explicit.into_iter().chain(implicit) {
        if !seen.insert(pkg.clone()) {
            continue;
        }
        if !is_builtin_supported_package(&pkg)
            && !project_dir.join(format!("{pkg}.sty")).is_file()
        {
            out.push(pkg);
        }
    }
    out
}

fn is_safe_sty_macro_snippet(snippet: &str) -> bool {
    if snippet.len() > 400 {
        return false;
    }
    const FORBIDDEN: &[&str] = &[
        "\\@",
        "\\csname",
        "\\endcsname",
        "\\expandafter",
        "\\catcode",
        "\\makeatletter",
        "\\def\\",
        "\\gdef",
        "\\xdef",
        "\\edef",
        "\\ifx",
        "\\if@",
        "\\DeclareOption",
        "\\ProcessOptions",
        "\\RequirePackage",
        "\\ProvidesPackage",
    ];
    !FORBIDDEN.iter().any(|tok| snippet.contains(tok))
}

/// Extracts safe preamble definitions (`\newcommand`, `\renewcommand`, `\providecommand`,
/// `\DeclareMathOperator`, `\definecolor`) across single or multiple lines from a `.sty` file
/// while skipping low-level TeX kernel internals (`\@`, `\csname`, `\expandafter`, etc.).
pub fn extract_safe_sty_macros(sty_content: &str) -> String {
    const PREFIXES: &[&str] = &[
        "\\newcommand",
        "\\renewcommand",
        "\\providecommand",
        "\\DeclareMathOperator",
        "\\definecolor",
    ];
    let cleaned: String = sty_content
        .lines()
        .map(|l| {
            let s = strip_comment_preserve_escaped(l);
            format!("{s}\n")
        })
        .collect();
    let mut out = String::new();
    let mut cursor = 0usize;
    let bytes = cleaned.as_bytes();

    while cursor < cleaned.len() {
        let mut next_match: Option<(usize, &str)> = None;
        for p in PREFIXES {
            if let Some(rel) = cleaned[cursor..].find(p) {
                let idx = cursor + rel;
                let after = idx + p.len();
                let boundary_ok = cleaned[after..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphabetic());
                if boundary_ok && next_match.is_none_or(|(best, _)| idx < best) {
                    next_match = Some((idx, *p));
                }
            }
        }
        let Some((start, prefix)) = next_match else {
            break;
        };
        let mut i = start + prefix.len();
        // Skip optional `*`
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'*' {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let end_opt = if prefix == "\\definecolor" {
            // \definecolor{name}{model}{spec}
            let mut ok = Some(i);
            for _ in 0..3 {
                if let Some(mut p) = ok {
                    while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    ok = if p < bytes.len() && bytes[p] == b'{' {
                        find_matching_brace(&cleaned, p).map(|e| e + 1)
                    } else {
                        None
                    };
                }
            }
            ok
        } else if prefix == "\\DeclareMathOperator" {
            // \DeclareMathOperator{\name}{body}
            let mut ok = Some(i);
            for _ in 0..2 {
                if let Some(mut p) = ok {
                    while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    ok = if p < bytes.len() && bytes[p] == b'{' {
                        find_matching_brace(&cleaned, p).map(|e| e + 1)
                    } else {
                        None
                    };
                }
            }
            ok
        } else {
            // \newcommand{\name}[n][default]{body}
            let name_end = if i < bytes.len() && bytes[i] == b'{' {
                find_matching_brace(&cleaned, i).map(|e| e + 1)
            } else {
                None
            };
            if let Some(mut p) = name_end {
                for _ in 0..2 {
                    while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    if p < bytes.len() && bytes[p] == b'[' {
                        if let Some(rel_close) = cleaned[p..].find(']') {
                            p += rel_close + 1;
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                    p += 1;
                }
                if p < bytes.len() && bytes[p] == b'{' {
                    find_matching_brace(&cleaned, p).map(|e| e + 1)
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(end) = end_opt {
            let snippet = cleaned[start..end].trim();
            if is_safe_sty_macro_snippet(snippet) {
                let normalized = snippet.replace('\n', " ");
                out.push_str(&normalized);
                out.push('\n');
            }
            cursor = end;
        } else {
            cursor = start + prefix.len();
        }
    }

    out
}

fn infer_engine_from_sty_text(sty_content: &str) -> Option<TexEngine> {
    let cleaned = strip_comments_and_verbatim(sty_content);
    // Multi-engine packages (pgf, pgfplots, siunitx, tcolorbox, etc.) contain conditional
    // LuaTeX/XeTeX branches guarded by engine checks and must not force an engine upgrade.
    const CONDITIONAL_GUARDS: &[&str] = &[
        "\\ifluatex",
        "\\ifLuaTeX",
        "\\sys_if_engine_luatex",
        "\\ifxetex",
        "\\ifXeTeX",
        "\\sys_if_engine_xetex",
        "iftex",
        "ifluatex",
        "ifxetex",
    ];
    if CONDITIONAL_GUARDS.iter().any(|g| cleaned.contains(g)) {
        return None;
    }
    let pkgs = extract_latex_packages(&cleaned);
    if pkgs.iter().any(|p| p == "luacode" || p == "luatexbase" || p == "luaotfload")
        || has_command_token(&cleaned, "\\directlua")
    {
        return Some(TexEngine::LuaLaTeX);
    }
    if pkgs.iter().any(|p| p == "fontspec" || p == "unicode-math" || p == "polyglossia")
        || has_command_token(&cleaned, "\\setmainfont")
    {
        return Some(TexEngine::XeLaTeX);
    }
    None
}

/// Loads a previously downloaded package from `package_cache_dir()` (if present).
pub fn load_cached_package(pkg: &str) -> Option<CachedTexPackage> {
    if !is_valid_package_name(pkg) {
        return None;
    }
    let dir = package_cache_dir().join(pkg);
    let meta_path = dir.join("metadata.json");
    let raw = fs::read_to_string(&meta_path).ok()?;
    let meta: CachedPackageMetadata = serde_json::from_str(&raw).ok()?;
    let mut sty_paths = Vec::new();
    let mut macro_preamble = String::new();
    let mut inferred = meta.inferred_engine;

    for rel in &meta.sty_files {
        let full = dir.join(rel);
        if full.is_file() {
            if let Ok(text) = fs::read_to_string(&full) {
                if inferred.is_none() {
                    inferred = infer_engine_from_sty_text(&text);
                }
                let macros = extract_safe_sty_macros(&text);
                if !macros.is_empty() {
                    macro_preamble.push_str(&macros);
                }
            }
            sty_paths.push(full);
        }
    }

    if sty_paths.is_empty() {
        return None;
    }

    Some(CachedTexPackage {
        name: meta.name,
        version: meta.version,
        source_url: meta.source_url,
        sty_paths,
        macro_preamble,
        inferred_engine: inferred,
    })
}

/// Collects cached macro preambles and separates unsupported packages into loaded vs missing.
pub fn collect_cached_preamble_for_source(
    source: &str,
    project_dir: &Path,
) -> CollectedPackageState {
    let audit = audit_document_packages(source, project_dir);
    let mut state = CollectedPackageState::default();

    for entry in &audit {
        match entry.status {
            PackageSupportStatus::DownloadedCtan => {
                let alias = resolve_ctan_package_id(&entry.name);
                if let Some(cached) = load_cached_package(&entry.name)
                    .or_else(|| (alias != entry.name).then(|| load_cached_package(alias)).flatten())
                {
                    if !cached.macro_preamble.is_empty() {
                        state.macro_preamble.push_str(&cached.macro_preamble);
                    }
                    if state.upgraded_engine.is_none() {
                        state.upgraded_engine = cached.inferred_engine;
                    }
                }
                state.loaded_packages.push(entry.name.clone());
            }
            PackageSupportStatus::Missing => {
                state.missing_packages.push(entry.name.clone());
            }
            PackageSupportStatus::BuiltIn
            | PackageSupportStatus::ProjectLocal
            | PackageSupportStatus::SystemTex => {}
        }
    }
    state.audit = audit;
    state
}

fn ctan_base_url() -> String {
    std::env::var("FOLIO_CTAN_BASE_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_CTAN_BASE_URL.to_string())
}

fn ctan_mirror_url() -> String {
    std::env::var("FOLIO_CTAN_MIRROR_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_CTAN_MIRROR_URL.to_string())
}

fn collect_safe_tex_files_recursive(
    canon_root: &Path,
    dir: &Path,
    dest_root: &Path,
    out: &mut Vec<String>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Ok(canon_dir) = fs::canonicalize(&path)
                && canon_dir.starts_with(canon_root)
            {
                collect_safe_tex_files_recursive(canon_root, &canon_dir, dest_root, out);
            }
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let lower = ext.to_ascii_lowercase();
        if !matches!(lower.as_str(), "sty" | "cls" | "def") {
            continue;
        }
        let Ok(canon_file) = fs::canonicalize(&path) else {
            continue;
        };
        // Enforce strict staging boundary (prevents zip-slip and symlink escapes).
        if !canon_file.starts_with(canon_root) {
            continue;
        }
        if let Ok(rel) = canon_file.strip_prefix(canon_root) {
            let dest_path = dest_root.join(rel);
            if let Some(parent) = dest_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::copy(&canon_file, &dest_path).is_ok() {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(rel_str);
            }
        }
    }
}

/// Copies only safe `.sty`, `.cls`, and `.def` files from `staging_root` into `dest_root`,
/// rejecting any path escaping `staging_root` and ignoring scripts/executables/other files.
fn copy_safe_extracted_tex_files(staging_root: &Path, dest_root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(canon_root) = fs::canonicalize(staging_root) else {
        return out;
    };
    let _ = fs::create_dir_all(dest_root);
    collect_safe_tex_files_recursive(&canon_root, &canon_root, dest_root, &mut out);
    out
}

fn try_extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    let _ = fs::create_dir_all(dest_dir);
    let tar_ok = hidden_command("tar.exe")
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(dest_dir)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if tar_ok {
        return Ok(());
    }
    let ps_cmd = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip_path.display().to_string().replace('\'', "''"),
        dest_dir.display().to_string().replace('\'', "''")
    );
    let ps_status = hidden_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &ps_cmd,
        ])
        .output()
        .context("Failed to invoke hidden archive extractor")?;
    if !ps_status.status.success() {
        bail!(
            "Failed to extract package archive: {}",
            String::from_utf8_lossy(&ps_status.stderr)
        );
    }
    Ok(())
}

fn fetch_ctan_pkg_json(base: &str, pkg: &str) -> Result<(String, Value)> {
    let canonical = resolve_ctan_package_id(pkg);
    let direct_url = format!("{base}/json/2.0/pkg/{canonical}");
    if let Ok(bytes) = crate::services::updater::http_get_bytes(&direct_url)
        && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
        && (val.get("ctan").is_some() || val.get("install").is_some())
    {
        return Ok((canonical.to_string(), val));
    }

    // Fallback: CTAN full-text package search to resolve .sty-name -> CTAN id.
    let search_url = format!("{base}/json/2.0/search?phrase={pkg}&sections=pkg");
    let search_bytes = crate::services::updater::http_get_bytes(&search_url)
        .with_context(|| format!("Failed to query CTAN metadata or search for '{pkg}'"))?;
    let search_json: Value = serde_json::from_slice(&search_bytes)
        .with_context(|| format!("Invalid CTAN search JSON response for '{pkg}'"))?;
    let hit_id = search_json
        .get("hits")
        .and_then(Value::as_array)
        .and_then(|hits| {
            hits.iter().find_map(|h| {
                let p = h.get("path").and_then(Value::as_str)?;
                p.strip_prefix("/pkg/").filter(|id| is_valid_package_name(id))
            })
        })
        .with_context(|| format!("Package '{pkg}' not found on CTAN"))?
        .to_string();
    let hit_url = format!("{base}/json/2.0/pkg/{hit_id}");
    let hit_bytes = crate::services::updater::http_get_bytes(&hit_url)
        .with_context(|| format!("Failed to query CTAN package '{hit_id}' (for '{pkg}')"))?;
    let hit_json: Value = serde_json::from_slice(&hit_bytes)
        .with_context(|| format!("Invalid CTAN JSON response for '{hit_id}'"))?;
    Ok((hit_id, hit_json))
}

/// Downloads an unsupported LaTeX package on demand from CTAN into `package_cache_dir()/<pkg>/`.
pub fn download_package_on_demand(pkg: &str) -> Result<CachedTexPackage> {
    if !is_valid_package_name(pkg) {
        bail!("Invalid LaTeX package name: {pkg}");
    }
    if let Some(cached) = load_cached_package(pkg) {
        return Ok(cached);
    }
    let alias = resolve_ctan_package_id(pkg);
    if alias != pkg
        && let Some(cached) = load_cached_package(alias)
    {
        return Ok(cached);
    }

    let base = ctan_base_url();
    let mirror = ctan_mirror_url();
    let (resolved_id, json) = fetch_ctan_pkg_json(&base, pkg)?;

    let ctan_path = json
        .get("ctan")
        .and_then(|c| c.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let install_path = json
        .get("install")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let version = json
        .get("version")
        .and_then(|v| v.get("number"))
        .and_then(Value::as_str)
        .unwrap_or("latest")
        .trim()
        .to_string();

    if ctan_path.is_empty() && install_path.is_empty() {
        bail!("CTAN did not provide a download path for package '{pkg}'");
    }

    let dest_dir = package_cache_dir().join(pkg);
    fs::create_dir_all(&dest_dir)
        .with_context(|| format!("Failed to create cache dir {}", dest_dir.display()))?;

    let mut source_url = String::new();
    let mut sty_files = Vec::new();

    // Fast path: direct `<pkg>.sty` from CTAN mirror (including `ctan_path` pointing to a `.sty` file).
    if !ctan_path.is_empty() {
        let direct_url = if ctan_path.to_ascii_lowercase().ends_with(".sty") {
            format!("{mirror}{ctan_path}")
        } else {
            format!("{mirror}{ctan_path}/{pkg}.sty")
        };
        if let Ok(bytes) = crate::services::updater::http_get_bytes(&direct_url)
            && !bytes.is_empty()
        {
            let sty_name = format!("{pkg}.sty");
            let sty_dest = dest_dir.join(&sty_name);
            fs::write(&sty_dest, &bytes)
                .with_context(|| format!("Failed to write {}", sty_dest.display()))?;
            source_url = direct_url;
            sty_files.push(sty_name);
        }
    }

    // Fallback 1: download `.tds.zip` or package `.zip` into an isolated staging dir and
    // copy only validated `.sty/.cls/.def` files into `dest_dir`.
    if sty_files.is_empty() {
        let mut archive_candidates = Vec::new();
        if !install_path.is_empty() {
            archive_candidates.push(format!("{mirror}{install_path}"));
        }
        if !ctan_path.is_empty() {
            archive_candidates.push(format!("{mirror}{ctan_path}.zip"));
        }
        for candidate in archive_candidates {
            if let Ok(bytes) = crate::services::updater::http_get_bytes(&candidate)
                && bytes.len() > 22
                && bytes.starts_with(b"PK")
            {
                let staging_dir = package_cache_dir()
                    .join(format!(".staging-{pkg}-{}", uuid::Uuid::new_v4()));
                let tmp_zip = staging_dir.join(format!("{pkg}.zip"));
                let extract_dir = staging_dir.join("out");
                if fs::create_dir_all(&extract_dir).is_ok()
                    && fs::write(&tmp_zip, &bytes).is_ok()
                    && try_extract_zip(&tmp_zip, &extract_dir).is_ok()
                {
                    let copied = copy_safe_extracted_tex_files(&extract_dir, &dest_dir);
                    if !copied.is_empty() {
                        sty_files = copied;
                        source_url = candidate;
                        let _ = fs::remove_dir_all(&staging_dir);
                        break;
                    }
                }
                let _ = fs::remove_dir_all(&staging_dir);
            }
        }
    }

    // Fallback 2: TeX Live tlnet prebuilt `.tar.xz` archive extracted inside an isolated staging dir.
    if sty_files.is_empty() {
        let mut tlnet_candidates = vec![format!(
            "{mirror}/systems/texlive/tlnet/archive/{resolved_id}.tar.xz"
        )];
        if resolved_id != pkg {
            tlnet_candidates.push(format!("{mirror}/systems/texlive/tlnet/archive/{pkg}.tar.xz"));
        }
        for candidate in tlnet_candidates {
            if let Ok(bytes) = crate::services::updater::http_get_bytes(&candidate)
                && bytes.len() > 16
                && bytes.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00])
            {
                let staging_dir = package_cache_dir()
                    .join(format!(".staging-{pkg}-{}", uuid::Uuid::new_v4()));
                let tmp_txz = staging_dir.join(format!("{pkg}.tar.xz"));
                let extract_dir = staging_dir.join("out");
                if fs::create_dir_all(&extract_dir).is_ok() && fs::write(&tmp_txz, &bytes).is_ok() {
                    let ok = hidden_command("tar.exe")
                        .arg("-xf")
                        .arg(&tmp_txz)
                        .arg("-C")
                        .arg(&extract_dir)
                        .output()
                        .map(|o| o.status.success())
                        .unwrap_or(false);
                    if ok {
                        let copied = copy_safe_extracted_tex_files(&extract_dir, &dest_dir);
                        if !copied.is_empty() {
                            sty_files = copied;
                            source_url = candidate;
                            let _ = fs::remove_dir_all(&staging_dir);
                            break;
                        }
                    }
                }
                let _ = fs::remove_dir_all(&staging_dir);
            }
        }
    }

    if sty_files.is_empty() {
        let _ = fs::remove_dir_all(&dest_dir);
        bail!("Could not download .sty files for package '{pkg}' from CTAN");
    }

    sty_files.sort();
    sty_files.dedup();

    let mut inferred_engine = None;
    for rel in &sty_files {
        if let Ok(text) = fs::read_to_string(dest_dir.join(rel)) {
            inferred_engine = infer_engine_from_sty_text(&text);
            if inferred_engine.is_some() {
                break;
            }
        }
    }

    let meta = CachedPackageMetadata {
        name: pkg.to_string(),
        version: version.clone(),
        source_url: source_url.clone(),
        sty_files: sty_files.clone(),
        inferred_engine,
    };
    let meta_json = serde_json::to_string_pretty(&meta)?;
    fs::write(dest_dir.join("metadata.json"), &meta_json)?;
    if resolved_id != pkg && is_valid_package_name(&resolved_id) {
        let alias_dir = package_cache_dir().join(&resolved_id);
        if !alias_dir.join("metadata.json").is_file() {
            let copied = copy_safe_extracted_tex_files(&dest_dir, &alias_dir);
            if !copied.is_empty() {
                let alias_meta = CachedPackageMetadata {
                    name: resolved_id.clone(),
                    version,
                    source_url,
                    sty_files: copied,
                    inferred_engine,
                };
                if let Ok(aj) = serde_json::to_string_pretty(&alias_meta) {
                    let _ = fs::write(alias_dir.join("metadata.json"), aj);
                }
            }
        }
    }

    // Packages stay strictly sandboxed inside Folio's app cache (no global mpm/tlmgr installs).
    load_cached_package(pkg)
        .with_context(|| format!("Failed to reload cached package '{pkg}' after download"))
}

/// Injects `extra_preamble` immediately before `\begin{document}` (or prepends if absent)
/// for live AST preview without changing user source files on disk.
pub fn inject_preamble_for_parse(source: &str, extra_preamble: &str) -> String {
    if extra_preamble.trim().is_empty() {
        return source.to_string();
    }
    if let Some(pos) = source.find("\\begin{document}") {
        let mut combined = String::with_capacity(source.len() + extra_preamble.len() + 2);
        combined.push_str(&source[..pos]);
        combined.push_str(extra_preamble);
        if !extra_preamble.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&source[pos..]);
        combined
    } else {
        format!("{extra_preamble}\n{source}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_latex_packages_handles_comments_multi_and_options() {
        let tex = r#"
% \usepackage{ignored_comment}
\documentclass[11pt]{article}
\usepackage[margin=1in]{geometry}
\usepackage{amsmath, amssymb, physics}
\RequirePackage{siunitx}
\begin{document}
\begin{verbatim}
\usepackage{inside_verbatim}
\end{verbatim}
\end{document}
"#;
        let pkgs = extract_latex_packages(tex);
        assert_eq!(pkgs, vec!["geometry", "amsmath", "amssymb", "physics", "siunitx"]);
    }

    #[test]
    fn detect_tex_engine_respects_magic_directive_and_packages() {
        let magic = "% !TEX program = xelatex\n\\documentclass{article}\n\\begin{document}Hi\\end{document}";
        let d_magic = detect_tex_engine_for_source(magic);
        assert_eq!(d_magic.engine, TexEngine::XeLaTeX);
        assert!(d_magic.reason.contains("!TEX program"));

        let lua = "\\documentclass{article}\n\\usepackage{luacode}\n\\begin{document}\\directlua{tex.print(1)}\\end{document}";
        let d_lua = detect_tex_engine_for_source(lua);
        assert_eq!(d_lua.engine, TexEngine::LuaLaTeX);

        let xe = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}Hi\\end{document}";
        let d_xe = detect_tex_engine_for_source(xe);
        assert_eq!(d_xe.engine, TexEngine::XeLaTeX);

        let pdf = "\\documentclass{article}\n\\usepackage{amsmath,graphicx}\n\\begin{document}Hi\\end{document}";
        let d_pdf = detect_tex_engine_for_source(pdf);
        assert_eq!(d_pdf.engine, TexEngine::PdfLaTeX);
    }

    #[test]
    fn unsupported_packages_skips_builtins_and_local_sty() {
        let tmp = std::env::temp_dir().join(format!("folio-pkg-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("customlocal.sty"), "\\ProvidesPackage{customlocal}\n").unwrap();

        let tex = r#"
\documentclass{article}
\usepackage{amsmath,geometry,customlocal,physics,siunitx}
\begin{document}Hi\end{document}
"#;
        let missing = find_unsupported_packages(tex, &tmp);
        assert_eq!(missing, vec!["physics", "siunitx"]);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extract_safe_sty_macros_and_inject_expands_in_parser() {
        let sty = r#"
\ProvidesPackage{mytestpkg}
% a comment
\newcommand{\mygreeting}{Hello From Downloaded Package}
\definecolor{brandblue}{HTML}{123456}
"#;
        let macros = extract_safe_sty_macros(sty);
        assert!(macros.contains("\\newcommand{\\mygreeting}"));
        assert!(macros.contains("\\definecolor{brandblue}"));

        let src = "\\documentclass{article}\n\\begin{document}\n\\mygreeting\n\\end{document}\n";
        let combined = inject_preamble_for_parse(src, &macros);
        let doc = crate::latex::parser::parse_document(&combined);
        let debug_str = format!("{:?}", doc.blocks);
        assert!(
            debug_str.contains("Hello From Downloaded Package"),
            "expected macro expansion in AST, got: {debug_str}"
        );
    }

    #[test]
    fn build_texinputs_env_prepends_cache_dir() {
        let p = Path::new("C:\\Users\\Test\\AppData\\Local\\prism-local\\tex-packages");
        let v = build_texinputs_env(p, Some("C:\\other;"));
        assert!(v.starts_with("C:\\Users\\Test\\AppData\\Local\\prism-local\\tex-packages//;"));
        assert!(v.ends_with("C:\\other;"));
    }

    #[test]
    fn valid_package_name_blocks_traversal() {
        assert!(is_valid_package_name("siunitx"));
        assert!(is_valid_package_name("tikz-cd"));
        assert!(is_valid_package_name("foo_bar2"));
        assert!(!is_valid_package_name("../evil"));
        assert!(!is_valid_package_name("a/b"));
        assert!(!is_valid_package_name(""));
        assert!(!is_valid_package_name("a b"));
    }

    #[test]
    fn infer_implicit_packages_detects_real_world_environments() {
        let tex = r#"
\documentclass{book}
\begin{document}
\begin{tikzpicture}
\begin{axis}
\addplot {x^2};
\end{axis}
\end{tikzpicture}
\begin{bNiceMatrix} 1 & 2 \\ 3 & 4 \end{bNiceMatrix}
\begin{tcolorbox}Hi\end{tcolorbox}
\cancel{x} \SI{10}{m} \dv{y}{x} \ce{H2O} \nth{3}
\end{document}
"#;
        let inferred = infer_implicit_packages(tex);
        for expected in ["pgfplots", "pgf", "nicematrix", "tcolorbox", "cancel", "siunitx", "physics", "mhchem", "nth"] {
            assert!(
                inferred.iter().any(|p| p == expected),
                "expected {expected} in {inferred:?}"
            );
        }
        assert_eq!(resolve_ctan_package_id("tikz"), "pgf");
        assert_eq!(resolve_ctan_package_id("nth"), "nth");
        assert_eq!(resolve_ctan_package_id("pgfplots"), "pgfplots");
        let guarded_sty = r#"\ifluatex \directlua{tex.print(1)} \fi"#;
        assert_eq!(infer_engine_from_sty_text(guarded_sty), None);
    }

    #[test]
    fn extract_safe_sty_macros_handles_multiline_and_skips_internals() {
        let sty = r#"
\ProvidesPackage{demo}
\newcommand{\safevec}[1]{%
  \mathbf{#1}%
}
\DeclareMathOperator{\myop}{MyOp}
\newcommand{\badcmd}{\@starttoc{lof}}
\newcommand{\alsoBad}{\expandafter\def\foo{bar}}
"#;
        let macros = extract_safe_sty_macros(sty);
        assert!(macros.contains("\\newcommand{\\safevec}[1]"), "got: {macros}");
        assert!(macros.contains("\\DeclareMathOperator{\\myop}{MyOp}"), "got: {macros}");
        assert!(!macros.contains("\\badcmd"), "should reject \\@ internal: {macros}");
        assert!(!macros.contains("\\alsoBad"), "should reject \\expandafter internal: {macros}");
    }

    #[test]
    fn audit_maths_book_flags_non_builtin_packages() {
        let path = Path::new("examples/maths-book-200p.tex");
        let content = fs::read_to_string(path).expect("examples/maths-book-200p.tex must exist");
        let tmp = std::env::temp_dir().join(format!("folio-audit-test-{}", uuid::Uuid::new_v4()));
        let _ = fs::create_dir_all(&tmp);
        let audit = audit_document_packages(&content, &tmp);
        let missing: Vec<&str> = audit
            .iter()
            .filter(|e| e.status == PackageSupportStatus::Missing)
            .map(|e| e.name.as_str())
            .collect();
        for expected in ["pgfplots", "nicematrix", "tcolorbox"] {
            assert!(
                missing.contains(&expected) || audit.iter().any(|e| e.name == expected),
                "expected {expected} in audit (missing={missing:?})"
            );
            assert!(
                !is_builtin_supported_package(expected),
                "{expected} should not be falsely marked built-in"
            );
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn copy_safe_extracted_tex_files_filters_executables_and_keeps_sty() {
        let root = std::env::temp_dir().join(format!("folio-sandbox-{}", uuid::Uuid::new_v4()));
        let staging = root.join("staging");
        let dest = root.join("dest");
        fs::create_dir_all(staging.join("sub")).unwrap();
        fs::write(staging.join("sub/good.sty"), "\\ProvidesPackage{good}").unwrap();
        fs::write(staging.join("extra.cls"), "\\ProvidesClass{extra}").unwrap();
        fs::write(staging.join("evil.bat"), "@echo off").unwrap();
        fs::write(staging.join("evil.exe"), "MZ").unwrap();
        fs::write(staging.join("script.sh"), "#!/bin/sh").unwrap();

        let copied = copy_safe_extracted_tex_files(&staging, &dest);
        assert_eq!(copied.len(), 2, "got: {copied:?}");
        assert!(dest.join("sub/good.sty").is_file());
        assert!(dest.join("extra.cls").is_file());
        assert!(!dest.join("evil.bat").exists());
        assert!(!dest.join("evil.exe").exists());
        assert!(!dest.join("script.sh").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
