use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TexEngine {
    #[default]
    PdfLaTeX,
    XeLaTeX,
    LuaLaTeX,
}

impl TexEngine {
    pub fn label(self) -> &'static str {
        match self {
            Self::PdfLaTeX => "pdfLaTeX",
            Self::XeLaTeX => "XeLaTeX",
            Self::LuaLaTeX => "LuaLaTeX",
        }
    }

    pub fn command_name(self) -> &'static str {
        match self {
            Self::PdfLaTeX => "pdflatex",
            Self::XeLaTeX => "xelatex",
            Self::LuaLaTeX => "lualatex",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    List,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    Name,
    Created,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Files,
    Chats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolsTab {
    ProjectInfo,
    AtsScore,
    Versions,
    Comments,
    Logs,
    AiDebug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentFilter {
    All,
    Open,
    Resolved,
}

impl CommentFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Comments",
            Self::Open => "Open Comments",
            Self::Resolved => "Resolved Comments",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoomLevel {
    Fit,
    Percent(u32),
}

impl ZoomLevel {
    #[allow(dead_code)]
    pub fn label(self) -> String {
        match self {
            Self::Fit => "Zoom to fit".to_string(),
            Self::Percent(p) => format!("{p}%"),
        }
    }

    pub fn scale_factor(self) -> f32 {
        match self {
            Self::Fit => 1.0,
            Self::Percent(p) => (p as f32) / 100.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PageSize {
    #[default]
    Letter,
    A4,
    A3,
    A5,
    Legal,
}

impl PageSize {
    pub fn label(self) -> &'static str {
        match self {
            Self::Letter => "US Letter",
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A5 => "A5",
            Self::Legal => "US Legal",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Letter => "Letter",
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A5 => "A5",
            Self::Legal => "Legal",
        }
    }

    /// Physical dimensions in PDF points (1/72 inch): (width_pt, height_pt).
    pub fn dimensions_pt(self) -> (f32, f32) {
        match self {
            Self::Letter => (612.0, 792.0),
            Self::A4 => (595.3, 841.9),
            Self::A3 => (841.9, 1190.6),
            Self::A5 => (419.5, 595.3),
            Self::Legal => (612.0, 1008.0),
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Letter => "8.5 × 11 in",
            Self::A4 => "210 × 297 mm",
            Self::A3 => "297 × 420 mm",
            Self::A5 => "148 × 210 mm",
            Self::Legal => "8.5 × 14 in",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PreviewLayout {
    #[default]
    Segmented,
    Continuous,
}

impl PreviewLayout {
    pub fn label(self) -> &'static str {
        match self {
            Self::Segmented => "Segmented pages",
            Self::Continuous => "Continuous",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Segmented => "Pages",
            Self::Continuous => "Continuous",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTab {
    File(String),
    Chat(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatThread {
    pub id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionSnapshot {
    pub id: String,
    pub number: usize,
    pub label: String,
    pub created_at: DateTime<Utc>,
    pub author: String,
    pub files_snapshot: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommentItem {
    pub id: String,
    pub file: String,
    pub line: usize,
    pub author: String,
    pub body: String,
    pub resolved: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticItem {
    pub severity: DiagnosticSeverity,
    pub file: String,
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentStats {
    pub words: usize,
    pub words_in_text: usize,
    pub words_in_headers: usize,
    pub words_outside_text: usize,
    pub num_headers: usize,
    pub num_figures: usize,
    pub num_math_inlines: usize,
    pub num_math_displayed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub title: String,
    pub level: u8,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub tex_engine: TexEngine,
    pub active_main_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub versions: Vec<VersionSnapshot>,
    pub comments: Vec<CommentItem>,
    pub chats: Vec<ChatThread>,
    #[serde(default)]
    pub file_tex_engines: BTreeMap<String, TexEngine>,
}

impl Default for ProjectMeta {
    fn default() -> Self {
        Self {
            versions: Vec::new(),
            comments: Vec::new(),
            chats: Vec::new(),
            file_tex_engines: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProjectData {
    pub summary: ProjectSummary,
    pub files: Vec<String>,
    pub folders: Vec<String>,
    pub meta: ProjectMeta,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
pub enum AiProvider {
    #[default]
    Gemini,
    OpenAiCompatible,
    Anthropic,
    Ollama,
}

impl AiProvider {
    pub fn all() -> [Self; 4] {
        [
            Self::Gemini,
            Self::OpenAiCompatible,
            Self::Anthropic,
            Self::Ollama,
        ]
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::OpenAiCompatible => "openai_compatible",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gemini => "Google Gemini",
            Self::OpenAiCompatible => "OpenAI Compatible",
            Self::Anthropic => "Anthropic Claude",
            Self::Ollama => "Local / Ollama",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Gemini => "Gemini",
            Self::OpenAiCompatible => "OpenAI",
            Self::Anthropic => "Claude",
            Self::Ollama => "Local",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::OpenAiCompatible => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Ollama => "http://localhost:11434/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::Gemini => "gemini-2.5-flash",
            Self::OpenAiCompatible => "gpt-4o",
            Self::Anthropic => "claude-sonnet-4-20250514",
            Self::Ollama => "llama3.2",
        }
    }

    pub fn requires_api_key(self) -> bool {
        !matches!(self, Self::Ollama)
    }

    pub fn logo_icon(self) -> &'static str {
        match self {
            Self::Gemini => "provider_gemini",
            Self::OpenAiCompatible => "provider_openai",
            Self::Anthropic => "provider_anthropic",
            Self::Ollama => "provider_ollama",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiReasoningLevel {
    Low,
    #[default]
    Medium,
    High,
    ExtraHigh,
}

impl AiReasoningLevel {
    pub fn all() -> [Self; 4] {
        [Self::Low, Self::Medium, Self::High, Self::ExtraHigh]
    }

    pub fn index(self) -> usize {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
            Self::ExtraHigh => 3,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Low,
            1 => Self::Medium,
            2 => Self::High,
            _ => Self::ExtraHigh,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::ExtraHigh => "Extra High",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Image,
    Pdf,
    Latex,
    Document,
    Other,
}

impl AttachmentKind {
    pub fn from_path(path: &std::path::Path) -> (Self, &'static str) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" => (Self::Image, "image/png"),
            "jpg" | "jpeg" => (Self::Image, "image/jpeg"),
            "webp" => (Self::Image, "image/webp"),
            "gif" => (Self::Image, "image/gif"),
            "bmp" => (Self::Image, "image/bmp"),
            "pdf" => (Self::Pdf, "application/pdf"),
            "tex" | "bib" | "sty" | "cls" => (Self::Latex, "text/plain"),
            "txt" | "md" | "csv" | "json" | "yaml" | "yml" | "toml" | "xml" | "py" | "rs"
            | "js" | "ts" | "html" | "css" | "c" | "cpp" | "h" | "java" | "sh" | "ps1" => {
                (Self::Document, "text/plain")
            }
            _ => (Self::Other, "application/octet-stream"),
        }
    }

    pub fn badge_label(self, name: &str) -> String {
        match self {
            Self::Image => "IMG".to_string(),
            Self::Pdf => "PDF".to_string(),
            Self::Latex => std::path::Path::new(name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_else(|| "TEX".to_string()),
            Self::Document | Self::Other => std::path::Path::new(name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_uppercase())
                .filter(|s| !s.is_empty() && s.len() <= 5)
                .unwrap_or_else(|| "FILE".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiContextAttachment {
    pub id: String,
    pub display_name: String,
    pub path: std::path::PathBuf,
    pub project_rel_path: Option<String>,
    pub kind: AttachmentKind,
    pub mime_type: String,
}

pub fn truncate_attachment_name(name: &str, max_chars: usize) -> String {
    let char_count = name.chars().count();
    if char_count <= max_chars || max_chars < 5 {
        return name.to_string();
    }
    let ext_part = match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => {
            let ext = &name[dot..];
            if ext.chars().count() <= 8 {
                Some((&name[..dot], ext))
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some((stem, ext)) = ext_part {
        let ext_len = ext.chars().count();
        let avail = max_chars.saturating_sub(ext_len + 1);
        if avail >= 3 {
            let prefix: String = stem.chars().take(avail).collect();
            return format!("{prefix}…{ext}");
        }
    }
    let prefix: String = name.chars().take(max_chars - 1).collect();
    format!("{prefix}…")
}

fn default_true() -> bool {
    true
}

/// Returns `true` for development builds (`debug_assertions` or `dev-tools` feature).
/// Release builds hide debug options and the Replay Onboarding control.
pub const fn is_dev_build() -> bool {
    cfg!(any(debug_assertions, feature = "dev-tools"))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // App defaults
    #[serde(default = "default_true")]
    pub auto_select_tex_engine: bool,
    pub default_tex_engine: TexEngine,
    pub default_page_size: PageSize,
    pub default_preview_layout: PreviewLayout,
    pub default_word_wrap: bool,
    #[serde(default = "default_true")]
    pub editor_progressive_blur: bool,
    #[serde(default = "default_true")]
    pub show_diagnostics: bool,

    // AI settings (API keys are NEVER stored in AppSettings / settings.json)
    pub ai_provider: AiProvider,
    #[serde(alias = "gemini_model")]
    pub ai_model: String,
    pub ai_base_url: String,
    pub ai_temperature: f32,
    pub ai_max_tokens: Option<u32>,
    pub ai_include_document_context: bool,
    pub ai_system_prompt: String,

    // Project & export paths
    pub default_export_dir: String,
    pub pdf_download_dir: String,

    // First-run onboarding & changelog state
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub last_seen_changelog_version: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_select_tex_engine: true,
            default_tex_engine: TexEngine::PdfLaTeX,
            default_page_size: PageSize::Letter,
            default_preview_layout: PreviewLayout::Segmented,
            default_word_wrap: false,
            editor_progressive_blur: true,
            show_diagnostics: true,
            ai_provider: AiProvider::Gemini,
            ai_model: String::new(),
            ai_base_url: String::new(),
            ai_temperature: 0.4,
            ai_max_tokens: None,
            ai_include_document_context: true,
            ai_system_prompt: String::new(),
            default_export_dir: String::new(),
            pdf_download_dir: String::new(),
            onboarding_completed: false,
            last_seen_changelog_version: String::new(),
        }
    }
}

impl AppSettings {
    pub fn effective_show_diagnostics(&self) -> bool {
        is_dev_build() && self.show_diagnostics
    }
    fn default_user_output_dir() -> std::path::PathBuf {
        dirs::download_dir()
            .or_else(dirs::desktop_dir)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    }

    pub fn resolved_export_dir(&self) -> std::path::PathBuf {
        let trimmed = self.default_export_dir.trim();
        if trimmed.is_empty() {
            Self::default_user_output_dir()
        } else {
            std::path::PathBuf::from(trimmed)
        }
    }

    pub fn resolved_pdf_dir(&self) -> std::path::PathBuf {
        let trimmed = self.pdf_download_dir.trim();
        if trimmed.is_empty() {
            Self::default_user_output_dir()
        } else {
            std::path::PathBuf::from(trimmed)
        }
    }

    pub fn resolved_ai_base_url(&self) -> String {
        let trimmed = self.ai_base_url.trim();
        if trimmed.is_empty() {
            self.ai_provider.default_base_url().to_string()
        } else {
            trimmed.trim_end_matches('/').to_string()
        }
    }

    pub fn resolved_ai_model(&self) -> String {
        let trimmed = self.ai_model.trim();
        if trimmed.is_empty() {
            String::new()
        } else {
            trimmed.to_string()
        }
    }

    pub fn active_model_label(&self) -> String {
        let m = self.resolved_ai_model();
        if m.is_empty() {
            self.ai_provider.short_label().to_string()
        } else {
            format!("{} · {m}", self.ai_provider.short_label())
        }
    }
}

pub fn format_relative_time(dt: DateTime<Utc>) -> String {
    let secs = (Utc::now() - dt).num_seconds().max(0);
    if secs < 60 {
        "Just now".to_string()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else if secs < 86_400 * 30 {
        format!("{}d", secs / 86_400)
    } else {
        dt.format("%b %-d, %Y").to_string()
    }
}

pub fn format_relative_long(dt: DateTime<Utc>) -> String {
    let secs = (Utc::now() - dt).num_seconds().max(0);
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        let m = secs / 60;
        if m == 1 {
            "1 minute ago".to_string()
        } else {
            format!("{m} minutes ago")
        }
    } else if secs < 86_400 {
        let h = secs / 3600;
        if h == 1 {
            "1 hour ago".to_string()
        } else {
            format!("{h} hours ago")
        }
    } else {
        dt.format("%b %-d, %Y").to_string()
    }
}

pub fn is_image_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_attachment_name_preserves_extension() {
        assert_eq!(truncate_attachment_name("short.pdf", 20), "short.pdf");
        let truncated = truncate_attachment_name("very_long_research_paper_2026.pdf", 18);
        assert!(truncated.ends_with(".pdf"), "got {truncated}");
        assert!(truncated.contains('…'), "got {truncated}");
        assert!(truncated.chars().count() <= 18, "got {truncated}");

        let no_ext = truncate_attachment_name("abcdefghijklmnopqrstuvwxyz", 12);
        assert_eq!(no_ext, "abcdefghijk…");
    }

    #[test]
    fn attachment_kind_classifies_common_types() {
        assert_eq!(
            AttachmentKind::from_path(std::path::Path::new("fig.PNG")),
            (AttachmentKind::Image, "image/png")
        );
        assert_eq!(
            AttachmentKind::from_path(std::path::Path::new("paper.pdf")),
            (AttachmentKind::Pdf, "application/pdf")
        );
        assert_eq!(
            AttachmentKind::from_path(std::path::Path::new("main.tex")),
            (AttachmentKind::Latex, "text/plain")
        );
        assert_eq!(
            AttachmentKind::from_path(std::path::Path::new("notes.md")),
            (AttachmentKind::Document, "text/plain")
        );
        assert_eq!(
            AttachmentKind::from_path(std::path::Path::new("archive.bin")),
            (AttachmentKind::Other, "application/octet-stream")
        );
    }

    #[test]
    fn reasoning_level_roundtrips_indices() {
        for level in AiReasoningLevel::all() {
            assert_eq!(AiReasoningLevel::from_index(level.index()), level);
        }
        assert_eq!(AiReasoningLevel::from_index(99), AiReasoningLevel::ExtraHigh);
    }

    #[test]
    fn onboarding_completed_defaults_false_for_legacy_settings_json() {
        let legacy = r#"{
            "default_tex_engine": "PdfLaTeX",
            "default_page_size": "Letter",
            "ai_provider": "Gemini"
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy).expect("legacy json should parse");
        assert!(!parsed.onboarding_completed);

        let mut updated = parsed;
        updated.onboarding_completed = true;
        let json = serde_json::to_string(&updated).expect("serialize settings");
        let roundtrip: AppSettings = serde_json::from_str(&json).expect("deserialize roundtrip");
        assert!(roundtrip.onboarding_completed);
    }

    #[test]
    fn dev_build_and_new_settings_defaults_behave_correctly() {
        assert!(is_dev_build(), "unit tests run with debug_assertions enabled");
        let mut s = AppSettings::default();
        assert!(s.auto_select_tex_engine);
        assert!(s.last_seen_changelog_version.is_empty());
        assert!(s.effective_show_diagnostics());
        s.show_diagnostics = false;
        assert!(!s.effective_show_diagnostics());

        let legacy = r#"{"default_tex_engine":"PdfLaTeX"}"#;
        let parsed: AppSettings = serde_json::from_str(legacy).expect("legacy json should parse");
        assert!(parsed.auto_select_tex_engine);
        assert_eq!(parsed.last_seen_changelog_version, "");

        let mut updated = parsed;
        updated.last_seen_changelog_version = "0.0.7".to_string();
        updated.auto_select_tex_engine = false;
        let json = serde_json::to_string(&updated).expect("serialize");
        let rt: AppSettings = serde_json::from_str(&json).expect("roundtrip");
        assert_eq!(rt.last_seen_changelog_version, "0.0.7");
        assert!(!rt.auto_select_tex_engine);
    }
}
