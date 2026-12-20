use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::models::{AiProvider, AiReasoningLevel, ChatRole};

const MAX_DOC_CONTEXT_BYTES: usize = 48_000;
const MAX_ATTACHMENT_TEXT_BYTES: usize = 24_000;
const MAX_CHUNK_LOG_ENTRIES: usize = 64;
const MAX_RAW_EXCERPT_BYTES: usize = 4096;
const MAX_STREAM_PREVIEW_BYTES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpTimeouts {
    pub resolve_ms: i32,
    pub connect_ms: i32,
    pub send_ms: i32,
    pub receive_ms: i32,
}

const TIMEOUTS_PROBE: HttpTimeouts = HttpTimeouts {
    resolve_ms: 10_000,
    connect_ms: 10_000,
    send_ms: 15_000,
    receive_ms: 25_000,
};

const TIMEOUTS_CHAT: HttpTimeouts = HttpTimeouts {
    resolve_ms: 15_000,
    connect_ms: 15_000,
    send_ms: 30_000,
    receive_ms: 180_000,
};

pub fn format_winhttp_code(code: i32) -> Option<&'static str> {
    match code {
        12002 => Some(
            "Request timed out waiting for server response (WinHTTP 12002). Check your network/proxy or try a faster model.",
        ),
        12007 => Some(
            "Could not resolve server hostname (WinHTTP 12007). Check your internet connection and endpoint URL.",
        ),
        12029 => Some(
            "Could not connect to server (WinHTTP 12029). Check that the endpoint is reachable.",
        ),
        12030 => Some("Connection was closed unexpectedly by the server (WinHTTP 12030)."),
        12031 => Some("Connection was reset by the server (WinHTTP 12031)."),
        12175 => Some("TLS/SSL handshake failed (WinHTTP 12175)."),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn format_winhttp_error(context: &str, err: std::io::Error) -> anyhow::Error {
    if let Some(code) = err.raw_os_error() {
        if let Some(friendly) = format_winhttp_code(code) {
            return anyhow::anyhow!("{context}: {friendly}");
        }
        if (12000..=12199).contains(&code) {
            return anyhow::anyhow!("{context}: WinHTTP error {code}");
        }
    }
    anyhow::anyhow!("{context}: {err}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredModel {
    pub id: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AiDocumentContext {
    pub file_name: String,
    pub latex_source: String,
    pub diagnostics: Vec<String>,
    /// Optional 1-based `(start_line, end_line, selected_text)` attached from editor selection.
    pub selection_context: Option<(usize, usize, String)>,
}

#[derive(Debug, Clone)]
pub enum AiAttachmentContent {
    Text(String),
    Binary {
        mime_type: String,
        base64_data: String,
    },
}

#[derive(Debug, Clone)]
pub struct AiRequestAttachment {
    pub name: String,
    pub content: AiAttachmentContent,
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0usize;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

#[derive(Debug, Clone)]
pub struct AiChatRequest {
    pub provider: AiProvider,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: Option<u32>,
    pub system_prompt: String,
    pub document_context: Option<AiDocumentContext>,
    pub history: Vec<(ChatRole, String)>,
    pub reasoning_level: AiReasoningLevel,
    pub attachments: Vec<AiRequestAttachment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiRequestPhase {
    Connecting,
    Sending,
    WaitingHeaders,
    Thinking,
    Streaming,
    Completed,
    Cancelled,
    Failed,
}

impl AiRequestPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Connecting => "Connecting",
            Self::Sending => "Sending",
            Self::WaitingHeaders => "Waiting for model",
            Self::Thinking => "Thinking",
            Self::Streaming => "Streaming",
            Self::Completed => "Completed",
            Self::Cancelled => "Cancelled",
            Self::Failed => "Failed",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Connecting
                | Self::Sending
                | Self::WaitingHeaders
                | Self::Thinking
                | Self::Streaming
        )
    }
}

#[derive(Debug, Clone)]
pub struct AiChunkLogEntry {
    pub at_ms: u64,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct AiDebugTrace {
    pub id: u64,
    pub timestamp: String,
    pub source: String,
    pub provider: AiProvider,
    pub model: String,
    /// Full endpoint URL WITHOUT any API key or secret query params.
    pub endpoint_url: String,
    pub http_protocol: String,
    pub reasoning_level: AiReasoningLevel,
    pub streaming: bool,
    pub request_bytes: usize,
    pub prompt_preview: String,
    /// Sanitized JSON request body (never contains API keys).
    pub request_payload_sanitized: String,
    pub phase: AiRequestPhase,
    pub http_status: Option<u32>,
    pub connect_ms: Option<u64>,
    pub send_ms: Option<u64>,
    pub headers_ms: Option<u64>,
    pub first_chunk_ms: Option<u64>,
    pub first_thought_ms: Option<u64>,
    pub ttft_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub raw_bytes_received: usize,
    pub sse_events_received: usize,
    pub thought_chars: usize,
    pub output_chars: usize,
    pub chars_per_sec: f32,
    pub stream_preview: String,
    pub chunk_log: Vec<AiChunkLogEntry>,
    pub raw_response_excerpt: String,
    pub error: Option<String>,
    pub hunks_produced: Option<usize>,
}

impl AiDebugTrace {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        source: impl Into<String>,
        provider: AiProvider,
        model: impl Into<String>,
        endpoint_url: impl Into<String>,
        http_protocol: impl Into<String>,
        reasoning_level: AiReasoningLevel,
        streaming: bool,
        prompt_preview: impl Into<String>,
        request_bytes: usize,
        request_payload_sanitized: impl Into<String>,
    ) -> Self {
        let prompt_raw = prompt_preview.into();
        let prompt_short = truncate_utf8_prefix(prompt_raw.trim(), 160).to_string();
        let ts = chrono::Local::now().format("%H:%M:%S").to_string();
        Self {
            id,
            timestamp: ts,
            source: source.into(),
            provider,
            model: model.into(),
            endpoint_url: endpoint_url.into(),
            http_protocol: http_protocol.into(),
            reasoning_level,
            streaming,
            request_bytes,
            prompt_preview: prompt_short,
            request_payload_sanitized: request_payload_sanitized.into(),
            phase: AiRequestPhase::Connecting,
            http_status: None,
            connect_ms: None,
            send_ms: None,
            headers_ms: None,
            first_chunk_ms: None,
            first_thought_ms: None,
            ttft_ms: None,
            total_ms: None,
            raw_bytes_received: 0,
            sse_events_received: 0,
            thought_chars: 0,
            output_chars: 0,
            chars_per_sec: 0.0,
            stream_preview: String::new(),
            chunk_log: Vec::new(),
            raw_response_excerpt: String::new(),
            error: None,
            hunks_produced: None,
        }
    }

    pub fn push_chunk_log(&mut self, at_ms: u64, summary: impl Into<String>) {
        if self.chunk_log.len() >= MAX_CHUNK_LOG_ENTRIES {
            // Keep first 16 + most recent entries for compact timeline.
            self.chunk_log.remove(16);
        }
        self.chunk_log.push(AiChunkLogEntry {
            at_ms,
            summary: summary.into(),
        });
    }

    pub fn append_raw_excerpt(&mut self, text: &str) {
        if self.raw_response_excerpt.len() >= MAX_RAW_EXCERPT_BYTES {
            return;
        }
        let remain = MAX_RAW_EXCERPT_BYTES - self.raw_response_excerpt.len();
        self.raw_response_excerpt
            .push_str(truncate_utf8_prefix(text, remain));
    }

    pub fn update_stream_preview(&mut self, full_output: &str) {
        if full_output.len() <= MAX_STREAM_PREVIEW_BYTES {
            self.stream_preview = full_output.to_string();
        } else {
            let mut start = full_output.len() - MAX_STREAM_PREVIEW_BYTES;
            while start < full_output.len() && !full_output.is_char_boundary(start) {
                start += 1;
            }
            self.stream_preview = format!("...{}", &full_output[start..]);
        }
    }

    pub fn recompute_speed(&mut self, elapsed_ms: u64) {
        let base_ms = self.ttft_ms.unwrap_or(0);
        let raw_stream_ms = elapsed_ms.saturating_sub(base_ms);
        // When all SSE events arrive in one burst (<50ms after TTFT), use total elapsed time
        // so we show realistic end-to-end throughput instead of dividing by 1ms.
        let denom_ms = if raw_stream_ms >= 50 {
            raw_stream_ms
        } else {
            elapsed_ms.max(1)
        };
        if self.output_chars > 0 {
            self.chars_per_sec = (self.output_chars as f32 * 1000.0) / denom_ms as f32;
        }
    }

    pub fn status_summary(&self, elapsed_ms: u64) -> String {
        let secs = elapsed_ms as f32 / 1000.0;
        match self.phase {
            AiRequestPhase::Connecting => format!("Connecting... {secs:.1}s"),
            AiRequestPhase::Sending => format!("Sending prompt... {secs:.1}s"),
            AiRequestPhase::WaitingHeaders => {
                if elapsed_ms >= 12_000 {
                    format!("Slow response from {} · {secs:.1}s", self.model)
                } else {
                    format!("Waiting for {}... {secs:.1}s", self.model)
                }
            }
            AiRequestPhase::Thinking => {
                if self.thought_chars > 0 {
                    format!("Thinking... {secs:.1}s · {} thought chars", self.thought_chars)
                } else if let Some(st) = self.http_status {
                    format!("Thinking... {secs:.1}s (HTTP {st})")
                } else {
                    format!("Thinking... {secs:.1}s")
                }
            }
            AiRequestPhase::Streaming => {
                let ttft_part = self
                    .ttft_ms
                    .map(|t| format!(" · TTFT {:.1}s", t as f32 / 1000.0))
                    .unwrap_or_default();
                let cps = if self.chars_per_sec >= 1.0 {
                    format!(" ({:.0} c/s)", self.chars_per_sec)
                } else {
                    String::new()
                };
                format!("Streaming... {secs:.1}s · {} chars{cps}{ttft_part}", self.output_chars)
            }
            AiRequestPhase::Completed => {
                let total = self.total_ms.unwrap_or(elapsed_ms) as f32 / 1000.0;
                let ttft = self
                    .ttft_ms
                    .map(|t| format!("TTFT {:.2}s · ", t as f32 / 1000.0))
                    .unwrap_or_default();
                format!("Done · {ttft}{total:.2}s · {} chars", self.output_chars)
            }
            AiRequestPhase::Cancelled => format!("Cancelled after {secs:.1}s"),
            AiRequestPhase::Failed => format!(
                "Failed ({secs:.1}s): {}",
                self.error.as_deref().unwrap_or("unknown error")
            ),
        }
    }

    pub fn format_report(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "=== Prism Local AI Debug Trace #{} ({}) ===\n",
            self.id, self.timestamp
        ));
        out.push_str(&format!("Source: {}\n", self.source));
        out.push_str(&format!(
            "Provider: {} | Model: {} | Reasoning: {}\n",
            self.provider.label(),
            self.model,
            self.reasoning_level.label()
        ));
        out.push_str(&format!(
            "Endpoint: {} ({}, streaming={})\n",
            self.endpoint_url, self.http_protocol, self.streaming
        ));
        out.push_str(&format!(
            "Phase: {} | HTTP Status: {}\n",
            self.phase.label(),
            self.http_status
                .map(|s| s.to_string())
                .unwrap_or_else(|| "-".to_string())
        ));
        out.push_str(&format!(
            "Timings: connect={}ms send={}ms headers={}ms first_chunk={}ms first_thought={}ms ttft={}ms total={}ms\n",
            opt_ms(self.connect_ms),
            opt_ms(self.send_ms),
            opt_ms(self.headers_ms),
            opt_ms(self.first_chunk_ms),
            opt_ms(self.first_thought_ms),
            opt_ms(self.ttft_ms),
            opt_ms(self.total_ms),
        ));
        out.push_str(&format!(
            "Volume: req_bytes={} raw_rx={} sse_events={} thought_chars={} output_chars={} speed={:.1} c/s hunks={}\n",
            self.request_bytes,
            self.raw_bytes_received,
            self.sse_events_received,
            self.thought_chars,
            self.output_chars,
            self.chars_per_sec,
            self.hunks_produced
                .map(|h| h.to_string())
                .unwrap_or_else(|| "-".to_string()),
        ));
        if let Some(err) = &self.error {
            out.push_str(&format!("Error: {err}\n"));
        }
        if !self.prompt_preview.is_empty() {
            out.push_str(&format!("Prompt: {}\n", self.prompt_preview));
        }
        if !self.chunk_log.is_empty() {
            out.push_str("\n--- Timeline ---\n");
            for ev in &self.chunk_log {
                out.push_str(&format!("  +{:>5}ms  {}\n", ev.at_ms, ev.summary));
            }
        }
        if !self.request_payload_sanitized.is_empty() {
            out.push_str("\n--- Request Payload (sanitized) ---\n");
            out.push_str(truncate_utf8_prefix(&self.request_payload_sanitized, 2000));
            out.push('\n');
        }
        if !self.raw_response_excerpt.is_empty() {
            out.push_str("\n--- Raw Response Excerpt ---\n");
            out.push_str(&self.raw_response_excerpt);
            out.push('\n');
        }
        out
    }
}

fn opt_ms(v: Option<u64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "-".to_string())
}

#[derive(Debug, Clone)]
pub struct AiModelBenchmarkRow {
    pub model: String,
    pub ok: bool,
    pub http_status: Option<u32>,
    pub headers_ms: Option<u64>,
    pub ttft_ms: Option<u64>,
    pub total_ms: u64,
    pub chars: usize,
    pub error: Option<String>,
}

/// Thread-safe cancellation token that immediately closes an active WinHTTP request handle
/// (safe against double-close) so blocked `WinHttpReceiveResponse`/`WinHttpReadData` abort at once.
#[derive(Clone, Default)]
pub struct AiCancelToken {
    cancelled: Arc<AtomicBool>,
    active_handle: Arc<Mutex<Option<usize>>>,
}

impl AiCancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    fn set_handle(&self, handle: *mut std::ffi::c_void) -> bool {
        let mut guard = match self.active_handle.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };
        if self.cancelled.load(Ordering::SeqCst) {
            return false;
        }
        *guard = Some(handle as usize);
        true
    }

    #[cfg(target_os = "windows")]
    fn take_handle(&self) -> Option<*mut std::ffi::c_void> {
        let mut guard = match self.active_handle.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };
        guard.take().map(|v| v as *mut std::ffi::c_void)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        #[cfg(target_os = "windows")]
        if let Some(h) = self.take_handle() {
            unsafe {
                winhttp_close_raw(h);
            }
        }
    }
}

#[cfg(target_os = "windows")]
#[link(name = "winhttp")]
unsafe extern "system" {
    #[link_name = "WinHttpCloseHandle"]
    fn winhttp_close_raw(h_internet: *mut std::ffi::c_void) -> i32;
}

static NEXT_TRACE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn next_ai_trace_id() -> u64 {
    NEXT_TRACE_ID.fetch_add(1, Ordering::Relaxed)
}

fn redact_large_payload_fields(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                if matches!(k.as_str(), "data" | "url" | "file_data")
                    && let Value::String(s) = val
                    && s.len() > 256
                {
                    *s = format!("<base64 omitted ({} chars)>", s.len());
                    continue;
                }
                redact_large_payload_fields(val);
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                redact_large_payload_fields(item);
            }
        }
        _ => {}
    }
}

fn sanitize_payload_for_debug(payload: &Value) -> String {
    let mut cloned = payload.clone();
    redact_large_payload_fields(&mut cloned);
    let pretty = serde_json::to_string_pretty(&cloned).unwrap_or_default();
    truncate_utf8_prefix(&pretty, 3000).to_string()
}

fn format_endpoint_url(parsed: &ParsedUrl, path: &str) -> String {
    let scheme = if parsed.is_https { "https" } else { "http" };
    let default_port = if parsed.is_https { 443 } else { 80 };
    let port_part = if parsed.port == default_port {
        String::new()
    } else {
        format!(":{}", parsed.port)
    };
    let clean_path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    format!("{scheme}://{}{port_part}{clean_path}", parsed.host)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub is_https: bool,
    pub host: String,
    pub port: u16,
    pub path_prefix: String,
}

pub fn parse_http_url(raw: &str) -> Result<ParsedUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Endpoint URL cannot be empty");
    }
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        bail!("Endpoint URL must start with https:// or http://");
    };

    let (authority, raw_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        bail!("Invalid endpoint host in '{trimmed}'");
    }

    let (host, port) = if let Some(bracket_end) = authority.starts_with('[').then(|| authority.find(']')).flatten() {
        let host_part = &authority[1..bracket_end];
        let after = &authority[bracket_end + 1..];
        let port = if let Some(p_str) = after.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .with_context(|| format!("Invalid port '{p_str}' in endpoint URL"))?
        } else if after.is_empty() {
            if is_https { 443 } else { 80 }
        } else {
            bail!("Invalid endpoint host in '{trimmed}'");
        };
        (host_part.to_string(), port)
    } else if let Some(colon) = authority.rfind(':') {
        let host_part = &authority[..colon];
        let port_str = &authority[colon + 1..];
        let port = port_str
            .parse::<u16>()
            .with_context(|| format!("Invalid port '{port_str}' in endpoint URL"))?;
        (host_part.to_string(), port)
    } else {
        (authority.to_string(), if is_https { 443 } else { 80 })
    };

    if host.is_empty() || host.chars().any(char::is_whitespace) {
        bail!("Invalid endpoint host in '{trimmed}'");
    }

    let clean_path = raw_path.split(['?', '#']).next().unwrap_or("");
    let path_prefix = clean_path.trim_end_matches('/').to_string();

    Ok(ParsedUrl {
        is_https,
        host,
        port,
        path_prefix,
    })
}

pub fn validate_model_name(provider: AiProvider, model: &str) -> Result<String> {
    let mut trimmed = model.trim();
    if provider == AiProvider::Gemini {
        trimmed = trimmed.strip_prefix("models/").unwrap_or(trimmed).trim();
    }
    if trimmed.is_empty() {
        bail!("Model name cannot be empty");
    }
    if trimmed.len() > 200
        || trimmed.contains("..")
        || trimmed.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\')
        })
    {
        bail!("Model ID '{trimmed}' contains invalid characters");
    }
    Ok(trimmed.to_string())
}

fn truncate_utf8_prefix(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn build_system_instruction(req: &AiChatRequest) -> String {
    let mut sections = vec![
        "You are Prism AI, an expert scientific writing and LaTeX assistant inside Prism. Give clear, accurate, concise guidance and valid LaTeX snippets when requested.".to_string(),
    ];

    let custom = req.system_prompt.trim();
    if !custom.is_empty() {
        sections.push(format!("User instructions:\n{custom}"));
    }

    if let Some(doc) = &req.document_context {
        let mut ctx = format!("Active LaTeX file: {}\n", doc.file_name);
        if !doc.diagnostics.is_empty() {
            ctx.push_str("Compiler diagnostics:\n");
            for d in doc.diagnostics.iter().take(20) {
                ctx.push_str("- ");
                ctx.push_str(d);
                ctx.push('\n');
            }
        }
        if let Some((s_line, e_line, sel_text)) = &doc.selection_context
            && !sel_text.trim().is_empty()
        {
            let clipped_sel = truncate_utf8_prefix(sel_text, 8_000);
            ctx.push_str(&format!(
                "User-selected lines (L{s_line}–L{e_line}) — prioritize editing/answering about this selection:\n```latex\n{clipped_sel}\n```\n"
            ));
        }
        let clipped = truncate_utf8_prefix(&doc.latex_source, MAX_DOC_CONTEXT_BYTES);
        ctx.push_str("```latex\n");
        ctx.push_str(clipped);
        if clipped.len() < doc.latex_source.len() {
            ctx.push_str("\n% ... (truncated)");
        }
        ctx.push_str("\n```");
        sections.push(ctx);
    }

    for att in &req.attachments {
        if let AiAttachmentContent::Text(text) = &att.content {
            let clipped = truncate_utf8_prefix(text, MAX_ATTACHMENT_TEXT_BYTES);
            let mut block = format!("Attached context file: {}\n```\n{clipped}", att.name);
            if clipped.len() < text.len() {
                block.push_str("\n% ... (truncated)");
            }
            block.push_str("\n```");
            sections.push(block);
        }
    }

    sections.join("\n\n")
}

fn apply_gemini_thinking_config(model: &str, level: AiReasoningLevel, gen_cfg: &mut Value) {
    let lower = model.trim().to_ascii_lowercase();
    if lower.starts_with("gemini-2.5-") {
        let budget = match level {
            AiReasoningLevel::Low => {
                if lower.contains("pro") {
                    128
                } else {
                    0
                }
            }
            AiReasoningLevel::Medium => 1024,
            AiReasoningLevel::High => 4096,
            AiReasoningLevel::ExtraHigh => 12288,
        };
        gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": budget });
    } else if lower.starts_with("gemini-3") || lower.starts_with("gemini-4") {
        // Note: Do NOT send `thinkingConfig: { "thinkingLevel": "low" }` on Gemini 3/4 Low;
        // live wire diagnostics showed Google's v1beta backend stalls/times out (WinHTTP 12002)
        // when `thinkingLevel: "low"` is forced, whereas omitting it streams HTTP 200 quickly.
        match level {
            AiReasoningLevel::Low => {}
            AiReasoningLevel::Medium => {
                gen_cfg["thinkingConfig"] = json!({ "thinkingLevel": "medium" });
            }
            AiReasoningLevel::High | AiReasoningLevel::ExtraHigh => {
                gen_cfg["thinkingConfig"] = json!({ "thinkingLevel": "high" });
            }
        }
    }
}

pub fn build_gemini_request_body_ex(req: &AiChatRequest, json_mode: bool) -> Value {
    let mut contents: Vec<Value> = req
        .history
        .iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(role, text)| {
            let api_role = match role {
                ChatRole::User => "user",
                ChatRole::Assistant => "model",
            };
            json!({
                "role": api_role,
                "parts": [{ "text": text }]
            })
        })
        .collect();

    let binary_atts: Vec<(&str, &str, &str)> = req
        .attachments
        .iter()
        .filter_map(|att| match &att.content {
            AiAttachmentContent::Binary {
                mime_type,
                base64_data,
            } => Some((att.name.as_str(), mime_type.as_str(), base64_data.as_str())),
            AiAttachmentContent::Text(_) => None,
        })
        .collect();
    if !binary_atts.is_empty()
        && let Some(last_user) = contents.iter_mut().rev().find(|c| c["role"] == "user")
        && let Some(parts) = last_user["parts"].as_array_mut()
    {
        for (_name, mime_type, base64_data) in binary_atts {
            parts.push(json!({
                "inline_data": {
                    "mime_type": mime_type,
                    "data": base64_data
                }
            }));
        }
    }

    let sys_text = build_system_instruction(req);
    let mut gen_cfg = json!({
        "temperature": req.temperature.clamp(0.0, 2.0)
    });
    if let Some(max_tok) = req.max_tokens {
        gen_cfg["maxOutputTokens"] = json!(max_tok);
    }
    apply_gemini_thinking_config(&req.model, req.reasoning_level, &mut gen_cfg);
    if json_mode {
        gen_cfg["responseMimeType"] = json!("application/json");
    }

    json!({
        "systemInstruction": {
            "parts": [{ "text": sys_text }]
        },
        "contents": contents,
        "generationConfig": gen_cfg
    })
}

pub fn build_gemini_request_body(req: &AiChatRequest) -> Value {
    build_gemini_request_body_ex(req, false)
}

fn is_openai_reasoning_model(model: &str) -> bool {
    let bare = model.rsplit('/').next().unwrap_or(model).to_ascii_lowercase();
    bare.starts_with("o1")
        || bare.starts_with("o3")
        || bare.starts_with("o4")
        || bare.starts_with("gpt-5")
}

fn anthropic_supports_temperature(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    !(lower.contains("4-7")
        || lower.contains("4.7")
        || lower.contains("-5-")
        || lower.contains("5.5")
        || lower.contains("5-5")
        || lower.contains("5-2"))
}

pub fn build_openai_request_body_ex(req: &AiChatRequest, model: &str, json_mode: bool) -> Value {
    let sys_text = build_system_instruction(req);
    let mut messages = vec![json!({
        "role": "system",
        "content": sys_text
    })];
    for (role, text) in &req.history {
        if text.trim().is_empty() {
            continue;
        }
        let api_role = match role {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        };
        messages.push(json!({
            "role": api_role,
            "content": text
        }));
    }

    let binary_atts: Vec<(&str, &str, &str)> = req
        .attachments
        .iter()
        .filter_map(|att| match &att.content {
            AiAttachmentContent::Binary {
                mime_type,
                base64_data,
            } => Some((att.name.as_str(), mime_type.as_str(), base64_data.as_str())),
            AiAttachmentContent::Text(_) => None,
        })
        .collect();
    if !binary_atts.is_empty()
        && let Some(last_user) = messages.iter_mut().rev().find(|m| m["role"] == "user")
    {
        let text = last_user["content"].as_str().unwrap_or_default().to_string();
        let mut content_blocks = vec![json!({ "type": "text", "text": text })];
        for (name, mime_type, base64_data) in binary_atts {
            if mime_type.starts_with("image/") {
                content_blocks.push(json!({
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:{mime_type};base64,{base64_data}")
                    }
                }));
            } else if mime_type == "application/pdf" {
                content_blocks.push(json!({
                    "type": "file",
                    "file": {
                        "filename": name,
                        "file_data": format!("data:{mime_type};base64,{base64_data}")
                    }
                }));
            }
        }
        last_user["content"] = Value::Array(content_blocks);
    }

    let mut body = json!({
        "model": model,
        "messages": messages,
    });
    if is_openai_reasoning_model(model) {
        let effort = match req.reasoning_level {
            AiReasoningLevel::Low => "low",
            AiReasoningLevel::Medium => "medium",
            AiReasoningLevel::High | AiReasoningLevel::ExtraHigh => "high",
        };
        body["reasoning_effort"] = json!(effort);
        if let Some(max_tok) = req.max_tokens {
            body["max_completion_tokens"] = json!(max_tok);
        }
    } else {
        body["temperature"] = json!(req.temperature.clamp(0.0, 2.0));
        if let Some(max_tok) = req.max_tokens {
            body["max_tokens"] = json!(max_tok);
        }
    }
    if json_mode && req.provider == AiProvider::OpenAiCompatible {
        body["response_format"] = json!({ "type": "json_object" });
    }
    body
}

pub fn build_openai_request_body(req: &AiChatRequest, model: &str) -> Value {
    build_openai_request_body_ex(req, model, false)
}

pub fn build_anthropic_request_body(req: &AiChatRequest, model: &str) -> Value {
    let sys_text = build_system_instruction(req);
    let mut normalized: Vec<(&'static str, String)> = Vec::new();
    for (role, text) in &req.history {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let api_role = match role {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        };
        if normalized.is_empty() && api_role != "user" {
            continue;
        }
        if let Some((last_role, last_text)) = normalized.last_mut()
            && *last_role == api_role
        {
            last_text.push_str("\n\n");
            last_text.push_str(trimmed);
            continue;
        }
        normalized.push((api_role, trimmed.to_string()));
    }

    let binary_atts: Vec<(&str, &str, &str)> = req
        .attachments
        .iter()
        .filter_map(|att| match &att.content {
            AiAttachmentContent::Binary {
                mime_type,
                base64_data,
            } => Some((att.name.as_str(), mime_type.as_str(), base64_data.as_str())),
            AiAttachmentContent::Text(_) => None,
        })
        .collect();

    let last_user_idx = normalized.iter().rposition(|(role, _)| *role == "user");
    let messages: Vec<Value> = normalized
        .into_iter()
        .enumerate()
        .map(|(idx, (role, content))| {
            if !binary_atts.is_empty() && Some(idx) == last_user_idx {
                let mut blocks: Vec<Value> = Vec::with_capacity(binary_atts.len() + 1);
                for (_name, mime_type, base64_data) in &binary_atts {
                    if mime_type.starts_with("image/") {
                        blocks.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": mime_type,
                                "data": base64_data
                            }
                        }));
                    } else if *mime_type == "application/pdf" {
                        blocks.push(json!({
                            "type": "document",
                            "source": {
                                "type": "base64",
                                "media_type": "application/pdf",
                                "data": base64_data
                            }
                        }));
                    }
                }
                blocks.push(json!({ "type": "text", "text": content }));
                json!({ "role": role, "content": blocks })
            } else {
                json!({ "role": role, "content": content })
            }
        })
        .collect();

    let mut body = json!({
        "model": model,
        "max_tokens": req.max_tokens.unwrap_or(4096),
        "messages": messages
    });
    if !sys_text.trim().is_empty() {
        body["system"] = json!(sys_text);
    }
    if anthropic_supports_temperature(model) {
        body["temperature"] = json!(req.temperature.clamp(0.0, 1.0));
    }
    body
}

fn extract_error_detail(status: u32, body: &str, provider_label: &str) -> anyhow::Error {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let detail = parsed
        .as_ref()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.pointer("/error"))
                .or_else(|| v.pointer("/message"))
                .and_then(|x| x.as_str())
        })
        .map(str::to_string)
        .unwrap_or_else(|| {
            let snippet = truncate_utf8_prefix(body.trim(), 240);
            if snippet.is_empty() {
                "empty response".to_string()
            } else {
                snippet.to_string()
            }
        });
    anyhow::anyhow!("{provider_label} API error (HTTP {status}): {detail}")
}

pub fn parse_gemini_response(status: u32, body: &str) -> Result<String> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "Gemini"));
    }

    let json: Value = serde_json::from_str(body).context("Gemini API returned invalid JSON")?;
    let mut reply_parts = Vec::new();
    let mut thought_fallback = Vec::new();
    if let Some(parts) = json
        .pointer("/candidates/0/content/parts")
        .and_then(|v| v.as_array())
    {
        for part in parts {
            let is_thought = part.get("thought").and_then(|v| v.as_bool()) == Some(true);
            if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                if is_thought {
                    thought_fallback.push(t);
                } else {
                    reply_parts.push(t);
                }
            }
        }
    }

    let joined = reply_parts.join("");
    if !joined.trim().is_empty() {
        return Ok(joined.trim().to_string());
    }
    let fallback_joined = thought_fallback.join("");
    if !fallback_joined.trim().is_empty() {
        return Ok(fallback_joined.trim().to_string());
    }

    if let Some(reason) = json
        .pointer("/promptFeedback/blockReason")
        .and_then(|v| v.as_str())
    {
        bail!("Gemini blocked the prompt ({reason})");
    }

    if let Some(finish) = json
        .pointer("/candidates/0/finishReason")
        .and_then(|v| v.as_str())
    {
        bail!("Gemini returned no text output (finishReason: {finish})");
    }

    bail!("Gemini returned an empty response");
}

pub fn parse_openai_response(status: u32, body: &str) -> Result<String> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "OpenAI-compatible"));
    }

    let json: Value =
        serde_json::from_str(body).context("Endpoint returned invalid JSON")?;

    let content_val = json.pointer("/choices/0/message/content");
    if let Some(text) = content_val.and_then(|v| v.as_str()) {
        if !text.trim().is_empty() {
            return Ok(text.trim().to_string());
        }
    } else if let Some(blocks) = content_val.and_then(|v| v.as_array()) {
        let mut parts = Vec::new();
        for blk in blocks {
            if let Some(t) = blk.get("text").and_then(|v| v.as_str()) {
                parts.push(t);
            }
        }
        let joined = parts.join("");
        if !joined.trim().is_empty() {
            return Ok(joined.trim().to_string());
        }
    }

    bail!("Model returned an empty response");
}

pub fn parse_anthropic_response(status: u32, body: &str) -> Result<String> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "Anthropic"));
    }

    let json: Value =
        serde_json::from_str(body).context("Anthropic API returned invalid JSON")?;
    let mut parts = Vec::new();
    if let Some(blocks) = json.get("content").and_then(|v| v.as_array()) {
        for blk in blocks {
            if blk.get("type").and_then(|v| v.as_str()) == Some("text")
                && let Some(t) = blk.get("text").and_then(|v| v.as_str())
            {
                parts.push(t);
            }
        }
    }
    let joined = parts.join("");
    if !joined.trim().is_empty() {
        return Ok(joined.trim().to_string());
    }
    bail!("Anthropic returned an empty response");
}

fn resolve_endpoint_and_headers(
    provider: AiProvider,
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
) -> Result<(ParsedUrl, String, Vec<(String, String)>)> {
    let effective_base = if base_url.trim().is_empty() {
        provider.default_base_url()
    } else {
        base_url.trim()
    };
    let parsed = parse_http_url(effective_base)?;
    let prefix = parsed.path_prefix.clone();

    let key = api_key.map(str::trim).filter(|k| !k.is_empty());
    let is_local_host = matches!(
        parsed.host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    );
    if provider.requires_api_key() && key.is_none() && !is_local_host {
        bail!(
            "No API key configured for {}. Add one in Settings -> Models.",
            provider.label()
        );
    }

    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    let full_path = match provider {
        AiProvider::Gemini => {
            if let Some(k) = key {
                headers.push(("x-goog-api-key".to_string(), k.to_string()));
            }
            headers.push(("Accept-Encoding".to_string(), "identity".to_string()));
            if prefix.ends_with(":generateContent") {
                prefix
            } else {
                format!("{prefix}/models/{model}:generateContent")
            }
        }
        AiProvider::OpenAiCompatible | AiProvider::Ollama => {
            if let Some(k) = key {
                headers.push(("Authorization".to_string(), format!("Bearer {k}")));
            }
            if prefix.ends_with("/chat/completions") {
                prefix
            } else {
                format!("{prefix}/chat/completions")
            }
        }
        AiProvider::Anthropic => {
            if let Some(k) = key {
                headers.push(("x-api-key".to_string(), k.to_string()));
            }
            headers.push(("anthropic-version".to_string(), "2023-06-01".to_string()));
            if prefix.ends_with("/messages") {
                prefix
            } else {
                format!("{prefix}/messages")
            }
        }
    };

    Ok((parsed, full_path, headers))
}

fn is_transient_http_status(status: u32) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}

fn http_request_with_retry(
    method: &str,
    parsed: &ParsedUrl,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeouts: HttpTimeouts,
    max_retries: usize,
) -> Result<(u32, String)> {
    const BACKOFF_MS: [u64; 2] = [900, 2000];
    let limit = max_retries.min(BACKOFF_MS.len());
    let mut attempt = 0usize;
    loop {
        let (status, resp_body) = http_request(method, parsed, path, headers, body, timeouts)?;
        if !is_transient_http_status(status) || attempt >= limit {
            return Ok((status, resp_body));
        }
        std::thread::sleep(std::time::Duration::from_millis(BACKOFF_MS[attempt]));
        attempt += 1;
    }
}

fn dispatch_ai_chat_with_timeouts(req: &AiChatRequest, timeouts: HttpTimeouts) -> Result<String> {
    if req.history.is_empty() {
        bail!("Chat history is empty");
    }
    let model = validate_model_name(req.provider, &req.model)?;
    let (parsed, full_path, headers) = resolve_endpoint_and_headers(
        req.provider,
        &req.base_url,
        &model,
        req.api_key.as_deref(),
    )?;

    let payload = match req.provider {
        AiProvider::Gemini => build_gemini_request_body(req),
        AiProvider::OpenAiCompatible | AiProvider::Ollama => build_openai_request_body(req, &model),
        AiProvider::Anthropic => build_anthropic_request_body(req, &model),
    };
    let body_bytes = serde_json::to_vec(&payload)?;
    let (status, resp_body) = http_request_with_retry(
        "POST",
        &parsed,
        &full_path,
        &headers,
        Some(&body_bytes),
        timeouts,
        2,
    )?;

    match req.provider {
        AiProvider::Gemini => parse_gemini_response(status, &resp_body),
        AiProvider::OpenAiCompatible | AiProvider::Ollama => parse_openai_response(status, &resp_body),
        AiProvider::Anthropic => parse_anthropic_response(status, &resp_body),
    }
}

#[allow(dead_code)]
pub fn send_ai_chat(req: &AiChatRequest) -> Result<String> {
    dispatch_ai_chat_with_timeouts(req, TIMEOUTS_CHAT)
}

const EDIT_GUIDANCE: &str = concat!(
    "You are editing the active LaTeX file directly inside Prism. ",
    "Respond FAST with ONLY a single JSON object (no markdown outside JSON):\n",
    "- STRONGLY prefer compact targeted patches: {\"summary\": \"1 short sentence\", \"edits\": [{\"search\": \"exact minimal verbatim snippet\", \"replace\": \"replacement LaTeX\"}]}\n",
    "- Include ONLY changed lines in `edits` (with minimal unique context) — do NOT repeat unchanged sections.\n",
    "- Keep each edit object small (1-3 changed lines/bullets) so multi-edit responses stay fast and complete.\n",
    "- All backslashes inside JSON strings MUST be double-escaped (e.g. `\\\\item`, `\\\\textbf`, `\\\\section`, `\\\\%`) for valid JSON.\n",
    "- Use {\"summary\": \"1 short sentence\", \"updated_latex\": \"...\"} ONLY when rewriting >60% of the entire file.\n",
    "- If the user only asked a question without edits: {\"summary\": \"concise answer\", \"no_changes\": true}\n",
    "Ensure LaTeX compiles cleanly and keep `search` snippets exact and unambiguous."
);

fn prepare_edit_request(req: &AiChatRequest) -> AiChatRequest {
    let mut edit_req = req.clone();
    if edit_req.system_prompt.trim().is_empty() {
        edit_req.system_prompt = EDIT_GUIDANCE.to_string();
    } else {
        edit_req.system_prompt = format!("{EDIT_GUIDANCE}\n\n{}", edit_req.system_prompt.trim());
    }
    edit_req
}

#[allow(dead_code)]
pub fn send_ai_latex_edit(req: &AiChatRequest) -> Result<String> {
    let edit_req = prepare_edit_request(req);
    send_ai_latex_edit_streaming(&edit_req, &mut |_, _| {})
}

fn extract_sse_chunk_text(provider: AiProvider, data_json: &str) -> (String, bool) {
    let Ok(val) = serde_json::from_str::<Value>(data_json) else {
        return (String::new(), false);
    };
    let mut out = String::new();
    let mut is_thought = false;
    match provider {
        AiProvider::Gemini => {
            if let Some(parts) = val
                .pointer("/candidates/0/content/parts")
                .and_then(|v| v.as_array())
            {
                for part in parts {
                    let thought = part.get("thought").and_then(|v| v.as_bool()) == Some(true);
                    if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                        if thought {
                            is_thought = true;
                        } else {
                            out.push_str(t);
                        }
                    }
                }
            }
        }
        AiProvider::OpenAiCompatible | AiProvider::Ollama => {
            if let Some(t) = val
                .pointer("/choices/0/delta/content")
                .and_then(|v| v.as_str())
            {
                out.push_str(t);
            } else if let Some(t) = val
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
            {
                out.push_str(t);
            }
        }
        AiProvider::Anthropic => {
            if val.get("type").and_then(|v| v.as_str()) == Some("content_block_delta")
                && let Some(t) = val.pointer("/delta/text").and_then(|v| v.as_str())
            {
                out.push_str(t);
            }
        }
    }
    (out, is_thought)
}

fn push_streaming_headers(headers: &mut Vec<(String, String)>) {
    headers.retain(|(k, _)| {
        !k.eq_ignore_ascii_case("Accept")
            && !k.eq_ignore_ascii_case("Cache-Control")
            && !k.eq_ignore_ascii_case("Accept-Encoding")
    });
    headers.push(("Accept".to_string(), "text/event-stream".to_string()));
    headers.push(("Cache-Control".to_string(), "no-cache".to_string()));
    headers.push(("Accept-Encoding".to_string(), "identity".to_string()));
}

/// Fast streaming AI LaTeX edit call using persistent WinHTTP,
/// fast thinking config, JSON mode, and incremental SSE parsing.
///
/// `on_progress` receives `(elapsed_ms, chars_received)` as chunks arrive.
pub fn send_ai_latex_edit_streaming(
    req: &AiChatRequest,
    on_progress: &mut dyn FnMut(u64, usize),
) -> Result<String> {
    send_ai_latex_edit_streaming_traced(req, None, None, false, on_progress)
}

#[allow(clippy::too_many_arguments)]
fn execute_streaming_ai_request(
    req: &AiChatRequest,
    json_mode: bool,
    source_label: &str,
    timeouts: HttpTimeouts,
    cancel: Option<&AiCancelToken>,
    trace: Option<&Arc<Mutex<AiDebugTrace>>>,
    prefer_http1: bool,
    on_progress: &mut dyn FnMut(u64, usize, &str),
) -> Result<String> {
    if req.history.is_empty() {
        bail!("Chat history is empty");
    }
    if cancel.is_some_and(AiCancelToken::is_cancelled) {
        if let Some(tr) = trace
            && let Ok(mut t) = tr.lock()
        {
            t.phase = AiRequestPhase::Cancelled;
            t.error = Some("Cancelled before sending".to_string());
        }
        bail!("Cancelled");
    }

    let model = validate_model_name(req.provider, &req.model)?;
    let (parsed, base_path, mut headers) = resolve_endpoint_and_headers(
        req.provider,
        &req.base_url,
        &model,
        req.api_key.as_deref(),
    )?;
    push_streaming_headers(&mut headers);

    let (stream_path, payload) = match req.provider {
        AiProvider::Gemini => {
            let sp = if let Some(stripped) = base_path.strip_suffix(":generateContent") {
                format!("{stripped}:streamGenerateContent?alt=sse")
            } else {
                format!("{base_path}:streamGenerateContent?alt=sse")
            };
            (sp, build_gemini_request_body_ex(req, json_mode))
        }
        AiProvider::OpenAiCompatible | AiProvider::Ollama => {
            let mut body = build_openai_request_body_ex(req, &model, json_mode);
            body["stream"] = json!(true);
            (base_path.clone(), body)
        }
        AiProvider::Anthropic => {
            let mut body = build_anthropic_request_body(req, &model);
            body["stream"] = json!(true);
            (base_path.clone(), body)
        }
    };

    let body_bytes = serde_json::to_vec(&payload)?;
    let endpoint_url = format_endpoint_url(&parsed, &stream_path);
    let sanitized_payload = sanitize_payload_for_debug(&payload);
    if let Some(tr) = trace
        && let Ok(mut t) = tr.lock()
    {
        t.source = source_label.to_string();
        t.provider = req.provider;
        t.model = model.clone();
        t.endpoint_url = endpoint_url.clone();
        t.http_protocol = if prefer_http1 {
            "HTTP/1.1".to_string()
        } else {
            "HTTP/2".to_string()
        };
        t.reasoning_level = req.reasoning_level;
        t.streaming = true;
        t.request_bytes = body_bytes.len();
        t.request_payload_sanitized = sanitized_payload;
        t.phase = AiRequestPhase::Connecting;
        t.push_chunk_log(0, format!("POST {} ({} bytes)", stream_path, body_bytes.len()));
    }

    let start = std::time::Instant::now();
    let mut accumulated = String::new();
    let mut thought_chars = 0usize;
    let mut raw_fallback = String::new();
    let mut saw_sse_data = false;
    let mut line_buf = String::new();
    let mut notified_first_chunk = false;
    let mut notified_first_thought = false;
    let mut notified_first_token = false;
    let mut last_cb = std::time::Instant::now();

    let res = http_request_streaming_ex(
        "POST",
        &parsed,
        &stream_path,
        &headers,
        Some(&body_bytes),
        timeouts,
        cancel,
        trace,
        prefer_http1,
        &mut |chunk| {
            let now_ms = start.elapsed().as_millis() as u64;
            let chunk_str = String::from_utf8_lossy(chunk);
            raw_fallback.push_str(&chunk_str);
            line_buf.push_str(&chunk_str);

            let mut got_new_output = false;
            let mut got_new_thought = false;
            let mut chunk_events = 0usize;
            while let Some(nl) = line_buf.find('\n') {
                let line = line_buf[..nl].trim().to_string();
                line_buf.drain(..=nl);
                if let Some(data) = line.strip_prefix("data:") {
                    let data = data.trim();
                    if data.is_empty() || data == "[DONE]" {
                        continue;
                    }
                    saw_sse_data = true;
                    chunk_events += 1;
                    let (delta, is_thought) = extract_sse_chunk_text(req.provider, data);
                    if is_thought {
                        thought_chars = thought_chars.saturating_add(data.len().min(128));
                        got_new_thought = true;
                    }
                    if !delta.is_empty() {
                        accumulated.push_str(&delta);
                        got_new_output = true;
                    }
                }
            }

            if let Some(tr) = trace
                && let Ok(mut t) = tr.lock()
            {
                t.raw_bytes_received = t.raw_bytes_received.saturating_add(chunk.len());
                t.sse_events_received = t.sse_events_received.saturating_add(chunk_events);
                t.append_raw_excerpt(&chunk_str);
                if t.first_chunk_ms.is_none() {
                    t.first_chunk_ms = Some(now_ms);
                    t.push_chunk_log(now_ms, format!("first wire chunk ({} B)", chunk.len()));
                }
                if got_new_thought {
                    t.thought_chars = thought_chars;
                    if t.first_thought_ms.is_none() {
                        t.first_thought_ms = Some(now_ms);
                        t.push_chunk_log(now_ms, "first thought chunk received");
                    }
                    if t.ttft_ms.is_none() {
                        t.phase = AiRequestPhase::Thinking;
                    }
                }
                if got_new_output {
                    t.output_chars = accumulated.len();
                    if t.ttft_ms.is_none() {
                        t.ttft_ms = Some(now_ms);
                        t.push_chunk_log(now_ms, format!("TTFT ({} chars)", accumulated.len()));
                    } else if t.chunk_log.len() < 48 && chunk_events > 0 {
                        t.push_chunk_log(
                            now_ms,
                            format!("SSE +{} ev (total {} chars)", chunk_events, accumulated.len()),
                        );
                    }
                    t.phase = AiRequestPhase::Streaming;
                    t.recompute_speed(now_ms);
                    t.update_stream_preview(&accumulated);
                }
            }

            let urgent = (!notified_first_chunk)
                || (got_new_thought && !notified_first_thought)
                || (got_new_output && !notified_first_token);
            if urgent || last_cb.elapsed() >= std::time::Duration::from_millis(60) {
                notified_first_chunk = true;
                if got_new_thought {
                    notified_first_thought = true;
                }
                if got_new_output {
                    notified_first_token = true;
                }
                last_cb = std::time::Instant::now();
                on_progress(now_ms, accumulated.len(), &accumulated);
            }
        },
    );

    let (status, _) = match res {
        Ok(ok) => ok,
        Err(err) => {
            let total_ms = start.elapsed().as_millis() as u64;
            let is_cancel = cancel.is_some_and(AiCancelToken::is_cancelled);
            if let Some(tr) = trace
                && let Ok(mut t) = tr.lock()
            {
                t.total_ms = Some(total_ms);
                if is_cancel {
                    t.phase = AiRequestPhase::Cancelled;
                    t.error = Some("Cancelled by user".to_string());
                    t.push_chunk_log(total_ms, "cancelled");
                } else {
                    t.phase = AiRequestPhase::Failed;
                    t.error = Some(err.to_string());
                    t.push_chunk_log(total_ms, format!("error: {err}"));
                }
            }
            if is_cancel {
                bail!("Cancelled");
            }
            return Err(err);
        }
    };

    // Flush trailing buffered line
    let trailing = line_buf.trim();
    if let Some(data) = trailing.strip_prefix("data:") {
        let data = data.trim();
        if !data.is_empty() && data != "[DONE]" {
            saw_sse_data = true;
            let (delta, _) = extract_sse_chunk_text(req.provider, data);
            if !delta.is_empty() {
                accumulated.push_str(&delta);
            }
        }
    }

    if !(200..=299).contains(&status) {
        let err_detail = extract_error_detail(
            status,
            &raw_fallback,
            match req.provider {
                AiProvider::Gemini => "Gemini",
                AiProvider::OpenAiCompatible | AiProvider::Ollama => "OpenAI-compatible",
                AiProvider::Anthropic => "Anthropic",
            },
        );
        if matches!(status, 400 | 404) && json_mode {
            if let Some(tr) = trace
                && let Ok(mut t) = tr.lock()
            {
                t.push_chunk_log(
                    start.elapsed().as_millis() as u64,
                    format!("HTTP {status}, retrying non-JSON fallback"),
                );
            }
            let fallback_res = dispatch_ai_chat_with_timeouts(req, timeouts);
            let total_ms = start.elapsed().as_millis() as u64;
            if let Some(tr) = trace
                && let Ok(mut t) = tr.lock()
            {
                t.total_ms = Some(total_ms);
                match &fallback_res {
                    Ok(txt) => {
                        t.phase = AiRequestPhase::Completed;
                        t.output_chars = txt.len();
                        t.update_stream_preview(txt);
                        t.recompute_speed(total_ms);
                        t.push_chunk_log(total_ms, format!("fallback completed ({} chars)", txt.len()));
                    }
                    Err(e) => {
                        t.phase = AiRequestPhase::Failed;
                        t.error = Some(e.to_string());
                        t.push_chunk_log(total_ms, format!("fallback failed: {e}"));
                    }
                }
            }
            return fallback_res;
        }
        let total_ms = start.elapsed().as_millis() as u64;
        if let Some(tr) = trace
            && let Ok(mut t) = tr.lock()
        {
            t.total_ms = Some(total_ms);
            t.phase = AiRequestPhase::Failed;
            t.error = Some(err_detail.to_string());
            t.push_chunk_log(total_ms, format!("HTTP {status} error"));
        }
        return Err(err_detail);
    }

    let final_result = if saw_sse_data && !accumulated.trim().is_empty() {
        Ok(accumulated.trim().to_string())
    } else {
        // Endpoint responded with standard non-SSE JSON body
        match req.provider {
            AiProvider::Gemini => parse_gemini_response(status, &raw_fallback),
            AiProvider::OpenAiCompatible | AiProvider::Ollama => {
                parse_openai_response(status, &raw_fallback)
            }
            AiProvider::Anthropic => parse_anthropic_response(status, &raw_fallback),
        }
    };

    let total_ms = start.elapsed().as_millis() as u64;
    if let Some(tr) = trace
        && let Ok(mut t) = tr.lock()
    {
        t.total_ms = Some(total_ms);
        match &final_result {
            Ok(txt) => {
                t.phase = AiRequestPhase::Completed;
                t.output_chars = txt.len();
                if t.ttft_ms.is_none() {
                    t.ttft_ms = Some(total_ms);
                }
                t.recompute_speed(total_ms);
                t.update_stream_preview(txt);
                t.push_chunk_log(total_ms, format!("completed ({} chars)", txt.len()));
            }
            Err(e) => {
                t.phase = AiRequestPhase::Failed;
                t.error = Some(e.to_string());
                t.push_chunk_log(total_ms, format!("parse error: {e}"));
            }
        }
    }
    if let Ok(txt) = &final_result {
        on_progress(total_ms, txt.len(), txt);
    }
    final_result
}

/// Fast traced streaming LaTeX edit request supporting instant WinHTTP cancellation and wire telemetry.
pub fn send_ai_latex_edit_streaming_traced(
    req: &AiChatRequest,
    cancel: Option<&AiCancelToken>,
    trace: Option<&Arc<Mutex<AiDebugTrace>>>,
    prefer_http1: bool,
    on_progress: &mut dyn FnMut(u64, usize),
) -> Result<String> {
    let edit_req = prepare_edit_request(req);
    execute_streaming_ai_request(
        &edit_req,
        true,
        "Editor Dock",
        TIMEOUTS_CHAT,
        cancel,
        trace,
        prefer_http1,
        &mut |elapsed_ms, chars, _| on_progress(elapsed_ms, chars),
    )
}

/// Fast traced streaming Chat Tab request emitting live accumulated assistant text.
pub fn send_ai_chat_streaming_traced(
    req: &AiChatRequest,
    cancel: Option<&AiCancelToken>,
    trace: Option<&Arc<Mutex<AiDebugTrace>>>,
    prefer_http1: bool,
    on_progress: &mut dyn FnMut(u64, &str),
) -> Result<String> {
    execute_streaming_ai_request(
        req,
        false,
        "Chat Tab",
        TIMEOUTS_CHAT,
        cancel,
        trace,
        prefer_http1,
        &mut |elapsed_ms, _, text| on_progress(elapsed_ms, text),
    )
}

/// Runs a short (8s) streaming latency probe against `model` for the AI Debug Benchmark table.
pub fn probe_model_stream_benchmark(
    provider: AiProvider,
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    prefer_http1: bool,
) -> AiModelBenchmarkRow {
    let req = AiChatRequest {
        provider,
        base_url: base_url.to_string(),
        api_key: api_key.map(str::to_string),
        model: model.to_string(),
        temperature: 0.0,
        max_tokens: None,
        system_prompt: String::new(),
        document_context: None,
        history: vec![(ChatRole::User, "Reply with OK in one word.".to_string())],
        reasoning_level: AiReasoningLevel::Low,
        attachments: Vec::new(),
    };
    let trace = Arc::new(Mutex::new(AiDebugTrace::new(
        next_ai_trace_id(),
        "Benchmark",
        provider,
        model,
        "",
        if prefer_http1 { "HTTP/1.1" } else { "HTTP/2" },
        AiReasoningLevel::Low,
        true,
        "Reply with OK in one word.",
        0,
        "",
    )));
    let timeouts = HttpTimeouts {
        resolve_ms: 5_000,
        connect_ms: 5_000,
        send_ms: 6_000,
        receive_ms: 8_000,
    };
    let start = std::time::Instant::now();
    let res = execute_streaming_ai_request(
        &req,
        false,
        "Benchmark",
        timeouts,
        None,
        Some(&trace),
        prefer_http1,
        &mut |_, _, _| {},
    );
    let total_ms = start.elapsed().as_millis() as u64;
    let snap = trace.lock().ok();
    AiModelBenchmarkRow {
        model: model.to_string(),
        ok: res.is_ok(),
        http_status: snap.as_ref().and_then(|t| t.http_status),
        headers_ms: snap.as_ref().and_then(|t| t.headers_ms),
        ttft_ms: snap.as_ref().and_then(|t| t.ttft_ms),
        total_ms,
        chars: res.as_ref().map(String::len).unwrap_or(0),
        error: res.err().map(|e| e.to_string()),
    }
}

fn gemini_model_is_text_chat(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    !lower.contains("-tts")
        && !lower.contains("-image")
        && !lower.contains("-audio")
        && !lower.contains("embedding")
        && !lower.starts_with("imagen-")
        && !lower.starts_with("veo-")
        && !lower.contains("robotics")
        && !lower.contains("nano-banana")
        && lower != "aqa"
}

fn gemini_model_rank(id: &str) -> (u8, String) {
    let lower = id.to_ascii_lowercase();
    let tier = if lower.starts_with("gemini-") && !lower.contains("exp") && !lower.contains("preview") && !lower.contains("latest") {
        0
    } else if lower.starts_with("gemini-") && !lower.contains("exp") {
        1
    } else if lower.starts_with("gemini-") {
        2
    } else {
        3
    };
    (tier, lower)
}

pub fn parse_gemini_models_response(status: u32, body: &str) -> Result<Vec<DiscoveredModel>> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "Gemini"));
    }
    let json: Value = serde_json::from_str(body).context("Gemini models endpoint returned invalid JSON")?;
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(arr) = json.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            let supports_gen = item
                .get("supportedGenerationMethods")
                .and_then(|v| v.as_array())
                .map(|methods| {
                    methods
                        .iter()
                        .any(|m| m.as_str() == Some("generateContent"))
                })
                .unwrap_or(true);
            if !supports_gen {
                continue;
            }
            let Some(raw_name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let id = raw_name.strip_prefix("models/").unwrap_or(raw_name).trim();
            if id.is_empty() || !gemini_model_is_text_chat(id) || !seen.insert(id.to_string()) {
                continue;
            }
            let display_name = item
                .get("displayName")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            out.push(DiscoveredModel {
                id: id.to_string(),
                display_name,
            });
        }
    }
    out.sort_by(|a, b| {
        let (ta, la) = gemini_model_rank(&a.id);
        let (tb, lb) = gemini_model_rank(&b.id);
        ta.cmp(&tb).then_with(|| lb.cmp(&la))
    });
    Ok(out)
}

fn openai_model_is_text_chat(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    !lower.contains("embedding")
        && !lower.contains("whisper")
        && !lower.contains("tts-")
        && !lower.contains("dall-e")
        && !lower.contains("moderation")
        && !lower.starts_with("davinci-")
        && !lower.starts_with("babbage-")
}

pub fn parse_openai_models_response(status: u32, body: &str) -> Result<Vec<DiscoveredModel>> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "OpenAI-compatible"));
    }
    let json: Value = serde_json::from_str(body).context("Models endpoint returned invalid JSON")?;
    let mut entries: Vec<(i64, DiscoveredModel)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(arr) = json.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(raw_id) = item.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let id = raw_id.trim();
            if id.is_empty() || !openai_model_is_text_chat(id) || !seen.insert(id.to_string()) {
                continue;
            }
            let created = item.get("created").and_then(|v| v.as_i64()).unwrap_or(0);
            let display_name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            entries.push((
                created,
                DiscoveredModel {
                    id: id.to_string(),
                    display_name,
                },
            ));
        }
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    Ok(entries.into_iter().map(|(_, m)| m).collect())
}

pub fn parse_anthropic_models_response(status: u32, body: &str) -> Result<Vec<DiscoveredModel>> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "Anthropic"));
    }
    let json: Value = serde_json::from_str(body).context("Anthropic models endpoint returned invalid JSON")?;
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(arr) = json.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(raw_id) = item.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let id = raw_id.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                continue;
            }
            let display_name = item
                .get("display_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            out.push(DiscoveredModel {
                id: id.to_string(),
                display_name,
            });
        }
    }
    Ok(out)
}

pub fn parse_ollama_tags_response(status: u32, body: &str) -> Result<Vec<DiscoveredModel>> {
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, body, "Ollama"));
    }
    let json: Value = serde_json::from_str(body).context("Ollama tags endpoint returned invalid JSON")?;
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(arr) = json.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            let raw_id = item
                .get("name")
                .or_else(|| item.get("model"))
                .and_then(|v| v.as_str());
            let Some(raw_id) = raw_id else {
                continue;
            };
            let id = raw_id.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                continue;
            }
            out.push(DiscoveredModel {
                id: id.to_string(),
                display_name: None,
            });
        }
    }
    Ok(out)
}

fn strip_endpoint_action_suffix(prefix: &str, suffixes: &[&str]) -> String {
    for suffix in suffixes {
        if let Some(stripped) = prefix.strip_suffix(suffix) {
            return stripped.trim_end_matches('/').to_string();
        }
    }
    prefix.to_string()
}

pub fn fetch_available_models(
    provider: AiProvider,
    base_url: &str,
    api_key: Option<&str>,
) -> Result<Vec<DiscoveredModel>> {
    let effective_base = if base_url.trim().is_empty() {
        provider.default_base_url()
    } else {
        base_url.trim()
    };
    let parsed = parse_http_url(effective_base)?;
    let key = api_key.map(str::trim).filter(|k| !k.is_empty());
    let is_local_host = matches!(
        parsed.host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    );
    if provider.requires_api_key() && key.is_none() && !is_local_host {
        bail!(
            "API key required to fetch {} models.",
            provider.label()
        );
    }

    match provider {
        AiProvider::Gemini => {
            let prefix = strip_endpoint_action_suffix(&parsed.path_prefix, &[":generateContent"]);
            let path = format!("{prefix}/models?pageSize=100");
            let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
            if let Some(k) = key {
                headers.push(("x-goog-api-key".to_string(), k.to_string()));
            }
            let (status, body) =
                http_request_with_retry("GET", &parsed, &path, &headers, None, TIMEOUTS_PROBE, 1)?;
            parse_gemini_models_response(status, &body)
        }
        AiProvider::OpenAiCompatible => {
            let prefix = strip_endpoint_action_suffix(&parsed.path_prefix, &["/chat/completions"]);
            let path = format!("{prefix}/models");
            let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
            if let Some(k) = key {
                headers.push(("Authorization".to_string(), format!("Bearer {k}")));
            }
            let (status, body) =
                http_request_with_retry("GET", &parsed, &path, &headers, None, TIMEOUTS_PROBE, 1)?;
            parse_openai_models_response(status, &body)
        }
        AiProvider::Anthropic => {
            let prefix = strip_endpoint_action_suffix(&parsed.path_prefix, &["/messages"]);
            let path = format!("{prefix}/models?limit=100");
            let mut headers = vec![
                ("Accept".to_string(), "application/json".to_string()),
                ("anthropic-version".to_string(), "2023-06-01".to_string()),
            ];
            if let Some(k) = key {
                headers.push(("x-api-key".to_string(), k.to_string()));
            }
            let (status, body) =
                http_request_with_retry("GET", &parsed, &path, &headers, None, TIMEOUTS_PROBE, 1)?;
            parse_anthropic_models_response(status, &body)
        }
        AiProvider::Ollama => {
            let prefix = strip_endpoint_action_suffix(&parsed.path_prefix, &["/chat/completions"]);
            let v1_path = format!("{prefix}/models");
            let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
            if let Some(k) = key {
                headers.push(("Authorization".to_string(), format!("Bearer {k}")));
            }
            if let Ok((status, body)) =
                http_request_with_retry("GET", &parsed, &v1_path, &headers, None, TIMEOUTS_PROBE, 1)
                && let Ok(models) = parse_openai_models_response(status, &body)
                && !models.is_empty()
            {
                return Ok(models);
            }
            let (status, body) = http_request_with_retry(
                "GET",
                &parsed,
                "/api/tags",
                &headers,
                None,
                TIMEOUTS_PROBE,
                1,
            )?;
            parse_ollama_tags_response(status, &body)
        }
    }
}

pub fn build_gemini_probe_body(model: &str) -> Value {
    let lower = model.trim().to_ascii_lowercase();
    let mut gen_cfg = json!({
        "temperature": 0.0
    });
    if lower.starts_with("gemini-2.5-") {
        let budget = if lower.contains("pro") { 128 } else { 0 };
        gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": budget });
    }

    json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": "Reply with OK." }]
        }],
        "generationConfig": gen_cfg
    })
}

fn verify_gemini_model_metadata(
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
) -> Result<()> {
    let effective_base = if base_url.trim().is_empty() {
        AiProvider::Gemini.default_base_url()
    } else {
        base_url.trim()
    };
    let parsed = parse_http_url(effective_base)?;
    let prefix = strip_endpoint_action_suffix(&parsed.path_prefix, &[":generateContent"]);
    let path = format!("{prefix}/models/{model}");
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    if let Some(k) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        headers.push(("x-goog-api-key".to_string(), k.to_string()));
    }
    let (status, body) =
        http_request_with_retry("GET", &parsed, &path, &headers, None, TIMEOUTS_PROBE, 1)?;
    if !(200..=299).contains(&status) {
        return Err(extract_error_detail(status, &body, "Gemini"));
    }
    Ok(())
}

pub fn test_ai_connection(
    provider: AiProvider,
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
) -> Result<String> {
    let clean_model = validate_model_name(provider, model)?;
    if provider == AiProvider::Gemini {
        verify_gemini_model_metadata(base_url, api_key, &clean_model)?;
        let (parsed, full_path, headers) =
            resolve_endpoint_and_headers(provider, base_url, &clean_model, api_key)?;
        let body_bytes = serde_json::to_vec(&build_gemini_probe_body(&clean_model))?;
        let probe_res = http_request_with_retry(
            "POST",
            &parsed,
            &full_path,
            &headers,
            Some(&body_bytes),
            TIMEOUTS_PROBE,
            1,
        )
        .and_then(|(status, resp_body)| parse_gemini_response(status, &resp_body));

        return match probe_res {
            Ok(_) => Ok(format!("Connected to {clean_model} (Gemini)")),
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("HTTP 503") || msg.contains("12002") || msg.contains("timed out") {
                    Ok(format!(
                        "API key & {clean_model} verified — Google's inference endpoint is currently slow or overloaded. Retry shortly or try a Flash / Flash-Lite model."
                    ))
                } else {
                    Err(err)
                }
            }
        };
    }

    let max_tokens = match provider {
        AiProvider::Anthropic => Some(64),
        // Do not cap output tokens on test probes for OpenAI reasoning models,
        // where thinking tokens share the completion budget.
        _ => None,
    };
    let req = AiChatRequest {
        provider,
        base_url: base_url.to_string(),
        api_key: api_key.map(str::to_string),
        model: clean_model.clone(),
        temperature: 0.2,
        max_tokens,
        system_prompt: String::new(),
        document_context: None,
        history: vec![(ChatRole::User, "Reply with OK.".to_string())],
        reasoning_level: AiReasoningLevel::Low,
        attachments: Vec::new(),
    };
    let (parsed, full_path, headers) =
        resolve_endpoint_and_headers(provider, base_url, &clean_model, api_key)?;
    let payload = match provider {
        AiProvider::OpenAiCompatible | AiProvider::Ollama => {
            build_openai_request_body(&req, &clean_model)
        }
        AiProvider::Anthropic => build_anthropic_request_body(&req, &clean_model),
        AiProvider::Gemini => unreachable!(),
    };
    let body_bytes = serde_json::to_vec(&payload)?;
    let (status, resp_body) = http_request_with_retry(
        "POST",
        &parsed,
        &full_path,
        &headers,
        Some(&body_bytes),
        TIMEOUTS_PROBE,
        1,
    )?;
    match provider {
        AiProvider::OpenAiCompatible | AiProvider::Ollama => {
            parse_openai_response(status, &resp_body)?
        }
        AiProvider::Anthropic => parse_anthropic_response(status, &resp_body)?,
        AiProvider::Gemini => unreachable!(),
    };
    Ok(format!("Connected to {clean_model} ({})", provider.label()))
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[cfg(target_os = "windows")]
fn http_request(
    method: &str,
    parsed: &ParsedUrl,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeouts: HttpTimeouts,
) -> Result<(u32, String)> {
    let mut bytes = Vec::new();
    let (status, _) = http_request_streaming_ex(
        method,
        parsed,
        path,
        headers,
        body,
        timeouts,
        None,
        None,
        false,
        &mut |chunk| bytes.extend_from_slice(chunk),
    )?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(target_os = "windows")]
#[allow(dead_code)]
fn http_request_streaming(
    method: &str,
    parsed: &ParsedUrl,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeouts: HttpTimeouts,
    on_chunk: &mut dyn FnMut(&[u8]),
) -> Result<(u32, ())> {
    http_request_streaming_ex(
        method,
        parsed,
        path,
        headers,
        body,
        timeouts,
        None,
        None,
        false,
        on_chunk,
    )
}

#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
fn http_request_streaming_ex(
    method: &str,
    parsed: &ParsedUrl,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeouts: HttpTimeouts,
    cancel: Option<&AiCancelToken>,
    trace: Option<&Arc<Mutex<AiDebugTrace>>>,
    prefer_http1: bool,
    on_chunk: &mut dyn FnMut(&[u8]),
) -> Result<(u32, ())> {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::OnceLock;

    type HInternet = *mut c_void;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_ACCESS_TYPE_NO_PROXY: u32 = 1;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL: u32 = 133;
    const WINHTTP_PROTOCOL_FLAG_HTTP2: u32 = 0x1;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: u32,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSetOption(
            h_internet: HInternet,
            dw_option: u32,
            lp_buffer: *mut c_void,
            dw_buffer_length: u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            h_internet: HInternet,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> i32;
        fn WinHttpConnect(
            h_session: HInternet,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            h_connect: HInternet,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSendRequest(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *mut c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(h_request: HInternet, lp_reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            h_request: HInternet,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            h_request: HInternet,
            lp_buffer: *mut c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h_internet: HInternet) -> i32;
    }

    struct WinHttpHandle(HInternet);
    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    struct CancellableWinHttpHandle<'a> {
        raw: HInternet,
        cancel: Option<&'a AiCancelToken>,
    }
    impl Drop for CancellableWinHttpHandle<'_> {
        fn drop(&mut self) {
            if let Some(tok) = self.cancel {
                if let Some(h) = tok.take_handle() {
                    unsafe {
                        WinHttpCloseHandle(h);
                    }
                }
            } else if !self.raw.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.raw);
                }
            }
        }
    }

    struct SharedWinHttpSession(HInternet);
    // WinHTTP session handles are explicitly thread-safe for concurrent WinHttpConnect calls.
    unsafe impl Send for SharedWinHttpSession {}
    unsafe impl Sync for SharedWinHttpSession {}

    fn open_session(enable_http2: bool) -> Result<SharedWinHttpSession, i32> {
        let agent_w = to_wide_null("PrismLocal/1.0");
        let mut session_raw = unsafe {
            WinHttpOpen(
                agent_w.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if session_raw.is_null() {
            session_raw = unsafe {
                WinHttpOpen(
                    agent_w.as_ptr(),
                    WINHTTP_ACCESS_TYPE_NO_PROXY,
                    ptr::null(),
                    ptr::null(),
                    0,
                )
            };
        }
        if session_raw.is_null() {
            return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(-1));
        }
        if enable_http2 {
            unsafe {
                let mut http2: u32 = WINHTTP_PROTOCOL_FLAG_HTTP2;
                let _ = WinHttpSetOption(
                    session_raw,
                    WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
                    (&mut http2 as *mut u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
        Ok(SharedWinHttpSession(session_raw))
    }

    static SHARED_SESSION_H2: OnceLock<Result<SharedWinHttpSession, i32>> = OnceLock::new();
    static SHARED_SESSION_H1: OnceLock<Result<SharedWinHttpSession, i32>> = OnceLock::new();
    let session_res = if prefer_http1 {
        SHARED_SESSION_H1.get_or_init(|| open_session(false))
    } else {
        SHARED_SESSION_H2.get_or_init(|| open_session(true))
    };
    let session_handle = match session_res {
        Ok(s) => s.0,
        Err(code) => {
            return Err(format_winhttp_error(
                "WinHTTP session initialization failed",
                std::io::Error::from_raw_os_error(*code),
            ));
        }
    };

    let t_start = std::time::Instant::now();
    let host_w = to_wide_null(&parsed.host);
    let conn_raw = unsafe { WinHttpConnect(session_handle, host_w.as_ptr(), parsed.port, 0) };
    if conn_raw.is_null() {
        return Err(format_winhttp_error(
            &format!("Connection to {} failed", parsed.host),
            std::io::Error::last_os_error(),
        ));
    }
    let conn = WinHttpHandle(conn_raw);

    let verb_w = to_wide_null(method);
    let path_str = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let path_w = to_wide_null(&path_str);
    let flags = if parsed.is_https { WINHTTP_FLAG_SECURE } else { 0 };
    let req_raw = unsafe {
        WinHttpOpenRequest(
            conn.0,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        )
    };
    if req_raw.is_null() {
        return Err(format_winhttp_error(
            &format!("Failed to open request to {}", parsed.host),
            std::io::Error::last_os_error(),
        ));
    }
    if let Some(tok) = cancel
        && !tok.set_handle(req_raw)
    {
        unsafe {
            WinHttpCloseHandle(req_raw);
        }
        bail!("Cancelled");
    }
    let request = CancellableWinHttpHandle {
        raw: req_raw,
        cancel,
    };

    let connect_ms = t_start.elapsed().as_millis() as u64;
    if let Some(tr) = trace
        && let Ok(mut t) = tr.lock()
    {
        t.connect_ms = Some(connect_ms);
        t.phase = AiRequestPhase::Sending;
    }

    unsafe {
        WinHttpSetTimeouts(
            request.raw,
            timeouts.resolve_ms,
            timeouts.connect_ms,
            timeouts.send_ms,
            timeouts.receive_ms,
        );
    }

    let mut headers_str = String::new();
    for (k, v) in headers {
        headers_str.push_str(k);
        headers_str.push_str(": ");
        headers_str.push_str(v);
        headers_str.push_str("\r\n");
    }
    let headers_w = to_wide_null(&headers_str);
    let headers_len = u32::try_from(headers_w.len().saturating_sub(1))
        .context("request headers exceed WinHTTP length limit")?;
    let body_slice = body.unwrap_or(&[]);
    let body_len = u32::try_from(body_slice.len()).context("request body too large")?;

    let sent = unsafe {
        WinHttpSendRequest(
            request.raw,
            headers_w.as_ptr(),
            headers_len,
            if body_slice.is_empty() {
                ptr::null_mut()
            } else {
                body_slice.as_ptr() as *mut c_void
            },
            body_len,
            body_len,
            0,
        )
    };
    if sent == 0 {
        if cancel.is_some_and(AiCancelToken::is_cancelled) {
            bail!("Cancelled");
        }
        return Err(format_winhttp_error(
            "Network request failed",
            std::io::Error::last_os_error(),
        ));
    }

    let send_ms = t_start.elapsed().as_millis() as u64;
    if let Some(tr) = trace
        && let Ok(mut t) = tr.lock()
    {
        t.send_ms = Some(send_ms);
        t.phase = AiRequestPhase::WaitingHeaders;
        t.push_chunk_log(send_ms, "request sent, awaiting response headers");
    }

    let recv = unsafe { WinHttpReceiveResponse(request.raw, ptr::null_mut()) };
    if recv == 0 {
        if cancel.is_some_and(AiCancelToken::is_cancelled) {
            bail!("Cancelled");
        }
        return Err(format_winhttp_error(
            "Failed receiving response",
            std::io::Error::last_os_error(),
        ));
    }

    let headers_ms = t_start.elapsed().as_millis() as u64;
    let mut status_code: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let hdr_ok = unsafe {
        WinHttpQueryHeaders(
            request.raw,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status_code as *mut u32).cast::<c_void>(),
            &mut status_size,
            ptr::null_mut(),
        )
    };
    if hdr_ok == 0 {
        if cancel.is_some_and(AiCancelToken::is_cancelled) {
            bail!("Cancelled");
        }
        return Err(format_winhttp_error(
            "Failed reading HTTP status code",
            std::io::Error::last_os_error(),
        ));
    }

    if let Some(tr) = trace
        && let Ok(mut t) = tr.lock()
    {
        t.headers_ms = Some(headers_ms);
        t.http_status = Some(status_code);
        t.phase = if (200..=299).contains(&status_code) {
            AiRequestPhase::Thinking
        } else {
            AiRequestPhase::Failed
        };
        t.push_chunk_log(headers_ms, format!("HTTP {status_code} headers received"));
    }

    // Tight fixed-buffer WinHttpReadData loop avoids an extra WinHttpQueryDataAvailable
    // wait and delivers SSE frames immediately upon TCP packet arrival.
    let mut buf = [0u8; 4096];
    loop {
        if cancel.is_some_and(AiCancelToken::is_cancelled) {
            bail!("Cancelled");
        }
        let mut read: u32 = 0;
        let read_ok = unsafe {
            WinHttpReadData(
                request.raw,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut read,
            )
        };
        if read_ok == 0 {
            if cancel.is_some_and(AiCancelToken::is_cancelled) {
                bail!("Cancelled");
            }
            return Err(format_winhttp_error(
                "Failed reading response stream",
                std::io::Error::last_os_error(),
            ));
        }
        if read == 0 {
            break;
        }
        on_chunk(&buf[..read as usize]);
    }

    Ok((status_code, ()))
}

#[cfg(not(target_os = "windows"))]
#[allow(clippy::too_many_arguments)]
fn http_request_streaming_ex(
    _method: &str,
    _parsed: &ParsedUrl,
    _path: &str,
    _headers: &[(String, String)],
    _body: Option<&[u8]>,
    _timeouts: HttpTimeouts,
    _cancel: Option<&AiCancelToken>,
    _trace: Option<&Arc<Mutex<AiDebugTrace>>>,
    _prefer_http1: bool,
    _on_chunk: &mut dyn FnMut(&[u8]),
) -> Result<(u32, ())> {
    bail!("Built-in WinHTTP AI client is currently supported on Windows")
}

#[cfg(not(target_os = "windows"))]
fn http_request(
    _method: &str,
    _parsed: &ParsedUrl,
    _path: &str,
    _headers: &[(String, String)],
    _body: Option<&[u8]>,
    _timeouts: HttpTimeouts,
) -> Result<(u32, String)> {
    bail!("Built-in WinHTTP AI client is currently supported on Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_http_url_supports_https_http_ports_and_paths() {
        let g = parse_http_url("https://generativelanguage.googleapis.com/v1beta/").unwrap();
        assert!(g.is_https);
        assert_eq!(g.host, "generativelanguage.googleapis.com");
        assert_eq!(g.port, 443);
        assert_eq!(g.path_prefix, "/v1beta");

        let o = parse_http_url("http://localhost:11434/v1").unwrap();
        assert!(!o.is_https);
        assert_eq!(o.host, "localhost");
        assert_eq!(o.port, 11434);
        assert_eq!(o.path_prefix, "/v1");

        assert!(parse_http_url("ftp://example.com").is_err());
        assert!(parse_http_url("").is_err());
    }

    #[test]
    fn validate_model_name_supports_universal_models_and_rejects_bad_chars() {
        assert_eq!(
            validate_model_name(AiProvider::Gemini, "models/gemini-2.5-pro ").unwrap(),
            "gemini-2.5-pro"
        );
        assert_eq!(
            validate_model_name(
                AiProvider::OpenAiCompatible,
                "anthropic/claude-3.7-sonnet:thinking"
            )
            .unwrap(),
            "anthropic/claude-3.7-sonnet:thinking"
        );
        assert_eq!(
            validate_model_name(AiProvider::Ollama, "qwen2.5-coder:32b").unwrap(),
            "qwen2.5-coder:32b"
        );
        assert!(validate_model_name(AiProvider::OpenAiCompatible, "").is_err());
        assert!(validate_model_name(AiProvider::Gemini, "gemini?key=abc").is_err());
        assert!(validate_model_name(AiProvider::OpenAiCompatible, "../evil").is_err());
    }

    #[test]
    fn build_gemini_request_body_maps_roles_and_context() {
        let req = AiChatRequest {
            provider: AiProvider::Gemini,
            base_url: AiProvider::Gemini.default_base_url().to_string(),
            api_key: Some("secret".to_string()),
            model: "gemini-2.5-flash".to_string(),
            temperature: 0.4,
            max_tokens: Some(2048),
            system_prompt: "Keep proofs rigorous.".to_string(),
            document_context: Some(AiDocumentContext {
                file_name: "main.tex".to_string(),
                latex_source: "\\section{Intro}\nHello $x^2$.".to_string(),
                diagnostics: vec!["main.tex:12 — Overfull \\hbox".to_string()],
                selection_context: None,
            }),
            history: vec![
                (ChatRole::User, "Check my intro".to_string()),
                (ChatRole::Assistant, "Looks clear.".to_string()),
                (ChatRole::User, "Improve flow".to_string()),
            ],
            reasoning_level: AiReasoningLevel::Low,
            attachments: Vec::new(),
        };

        let body = build_gemini_request_body(&req);
        let sys_text = body["systemInstruction"]["parts"][0]["text"]
            .as_str()
            .unwrap();
        assert!(sys_text.contains("Keep proofs rigorous."));
        assert!(sys_text.contains("Active LaTeX file: main.tex"));
        assert!(sys_text.contains("Overfull \\hbox"));

        let contents = body["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 3);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(contents[2]["role"], "user");
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 2048);
    }

    #[test]
    fn build_and_parse_openai_and_anthropic_payloads() {
        let req = AiChatRequest {
            provider: AiProvider::OpenAiCompatible,
            base_url: "https://openrouter.ai/api/v1".to_string(),
            api_key: Some("sk-or-test".to_string()),
            model: "deepseek/deepseek-chat".to_string(),
            temperature: 0.3,
            max_tokens: Some(1024),
            system_prompt: "".to_string(),
            document_context: None,
            history: vec![(ChatRole::User, "Hi".to_string())],
            reasoning_level: AiReasoningLevel::Low,
            attachments: Vec::new(),
        };
        let oa = build_openai_request_body(&req, "deepseek/deepseek-chat");
        assert_eq!(oa["model"], "deepseek/deepseek-chat");
        assert_eq!(oa["messages"][0]["role"], "system");
        assert_eq!(oa["messages"][1]["role"], "user");
        assert_eq!(oa["max_tokens"], 1024);

        let oa_resp = r#"{"choices":[{"message":{"content":"Hello from GPT/OpenRouter!"}}]}"#;
        assert_eq!(
            parse_openai_response(200, oa_resp).unwrap(),
            "Hello from GPT/OpenRouter!"
        );

        let ant = build_anthropic_request_body(&req, "claude-sonnet-4-20250514");
        assert_eq!(ant["model"], "claude-sonnet-4-20250514");
        assert_eq!(ant["max_tokens"], 1024);
        assert_eq!(ant["messages"][0]["role"], "user");

        let ant_resp = r#"{"content":[{"type":"text","text":"Hello from Claude!"}]}"#;
        assert_eq!(
            parse_anthropic_response(200, ant_resp).unwrap(),
            "Hello from Claude!"
        );
    }

    #[test]
    fn parse_gemini_response_extracts_text_parts() {
        let json = r#"{
            "candidates": [{
                "content": {
                    "parts": [
                        { "text": "Here is a cleaner equation:\n" },
                        { "text": "$$E = mc^2$$" }
                    ]
                },
                "finishReason": "STOP"
            }]
        }"#;
        let out = parse_gemini_response(200, json).unwrap();
        assert_eq!(out, "Here is a cleaner equation:\n$$E = mc^2$$");
    }

    #[test]
    fn parse_gemini_response_handles_api_error_and_blocked_prompt() {
        let err_json = r#"{
            "error": {
                "code": 400,
                "message": "API key not valid. Please pass a valid API key."
            }
        }"#;
        let err = parse_gemini_response(400, err_json).unwrap_err();
        assert!(err.to_string().contains("HTTP 400"));
        assert!(err.to_string().contains("API key not valid"));

        let blocked_json = r#"{
            "promptFeedback": { "blockReason": "SAFETY" }
        }"#;
        let err2 = parse_gemini_response(200, blocked_json).unwrap_err();
        assert!(err2.to_string().contains("SAFETY"));
    }

    #[test]
    fn live_model_parsers_extract_latest_models_for_all_providers() {
        let gem_json = r#"{
            "models": [
                {
                    "name": "models/embedding-001",
                    "supportedGenerationMethods": ["embedContent"]
                },
                {
                    "name": "models/gemini-2.0-flash",
                    "displayName": "Gemini 2.0 Flash",
                    "supportedGenerationMethods": ["generateContent"]
                },
                {
                    "name": "models/gemini-2.5-pro",
                    "displayName": "Gemini 2.5 Pro",
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                }
            ]
        }"#;
        let gem = parse_gemini_models_response(200, gem_json).unwrap();
        assert_eq!(gem.len(), 2);
        assert_eq!(gem[0].id, "gemini-2.5-pro");
        assert_eq!(gem[1].id, "gemini-2.0-flash");

        let oa_json = r#"{
            "data": [
                { "id": "gpt-4o", "created": 1715000000 },
                { "id": "gpt-4.1", "created": 1744000000 },
                { "id": "gpt-4o", "created": 1715000000 }
            ]
        }"#;
        let oa = parse_openai_models_response(200, oa_json).unwrap();
        assert_eq!(oa.len(), 2);
        assert_eq!(oa[0].id, "gpt-4.1");
        assert_eq!(oa[1].id, "gpt-4o");

        let ant_json = r#"{
            "data": [
                { "id": "claude-sonnet-4-20250514", "display_name": "Claude Sonnet 4" },
                { "id": "claude-3-7-sonnet-20250219", "display_name": "Claude 3.7 Sonnet" }
            ]
        }"#;
        let ant = parse_anthropic_models_response(200, ant_json).unwrap();
        assert_eq!(ant.len(), 2);
        assert_eq!(ant[0].id, "claude-sonnet-4-20250514");

        let ol_json = r#"{
            "models": [
                { "name": "qwen2.5-coder:32b" },
                { "name": "llama3.2:latest" }
            ]
        }"#;
        let ol = parse_ollama_tags_response(200, ol_json).unwrap();
        assert_eq!(ol.len(), 2);
        assert_eq!(ol[0].id, "qwen2.5-coder:32b");
    }

    #[test]
    fn gemini_thought_parts_and_model_filtering_work_properly() {
        let thinking_json = r#"{
            "candidates": [{
                "content": {
                    "parts": [
                        { "text": "Let me think internally...", "thought": true },
                        { "text": "Final answer: OK." }
                    ]
                }
            }]
        }"#;
        assert_eq!(
            parse_gemini_response(200, thinking_json).unwrap(),
            "Final answer: OK."
        );

        let gem_json = r#"{
            "models": [
                { "name": "models/gemini-2.5-flash-preview-tts", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/imagen-3.0-generate-002", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/gemma-3-27b-it", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/gemini-2.5-flash", "supportedGenerationMethods": ["generateContent"] }
            ]
        }"#;
        let gem = parse_gemini_models_response(200, gem_json).unwrap();
        assert_eq!(gem.len(), 2);
        assert_eq!(gem[0].id, "gemini-2.5-flash");
        assert_eq!(gem[1].id, "gemma-3-27b-it");
    }

    #[test]
    fn openai_reasoning_and_anthropic_normalization_follow_docs() {
        let req = AiChatRequest {
            provider: AiProvider::OpenAiCompatible,
            base_url: AiProvider::OpenAiCompatible.default_base_url().to_string(),
            api_key: Some("sk-test".to_string()),
            model: "o3-mini".to_string(),
            temperature: 0.4,
            max_tokens: Some(2048),
            system_prompt: String::new(),
            document_context: None,
            history: vec![
                (ChatRole::Assistant, "Orphan greeting".to_string()),
                (ChatRole::User, "Part 1".to_string()),
                (ChatRole::User, "Part 2".to_string()),
            ],
            reasoning_level: AiReasoningLevel::Low,
            attachments: Vec::new(),
        };
        let o3 = build_openai_request_body(&req, "o3-mini");
        assert!(o3.get("temperature").is_none());
        assert!(o3.get("max_tokens").is_none());
        assert_eq!(o3["max_completion_tokens"], 2048);

        let ant = build_anthropic_request_body(&req, "claude-sonnet-5-5");
        assert!(ant.get("temperature").is_none());
        let msgs = ant["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"], "Part 1\n\nPart 2");

        let oa_models = r#"{
            "data": [
                { "id": "whisper-1", "created": 100 },
                { "id": "dall-e-3", "created": 200 },
                { "id": "text-embedding-3-large", "created": 300 },
                { "id": "gpt-4.1", "created": 400 }
            ]
        }"#;
        let parsed = parse_openai_models_response(200, oa_models).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "gpt-4.1");
    }

    #[test]
    fn winhttp_error_codes_and_gemini_probe_thinking_config() {
        assert!(
            format_winhttp_code(12002)
                .unwrap()
                .contains("timed out")
        );
        assert!(
            format_winhttp_code(12007)
                .unwrap()
                .contains("hostname")
        );
        assert!(
            format_winhttp_code(12029)
                .unwrap()
                .contains("connect")
        );
        assert!(
            format_winhttp_code(12175)
                .unwrap()
                .contains("TLS/SSL")
        );
        assert!(format_winhttp_code(99999).is_none());

        let flash_probe = build_gemini_probe_body("gemini-2.5-flash");
        assert_eq!(flash_probe["generationConfig"]["thinkingConfig"]["thinkingBudget"], 0);
        assert!(flash_probe["generationConfig"].get("maxOutputTokens").is_none());

        let pro_probe = build_gemini_probe_body("gemini-2.5-pro");
        assert_eq!(pro_probe["generationConfig"]["thinkingConfig"]["thinkingBudget"], 128);

        let g3_probe = build_gemini_probe_body("gemini-3-flash-preview");
        assert!(g3_probe["generationConfig"].get("thinkingConfig").is_none());

        let g2_probe = build_gemini_probe_body("gemini-2.0-flash");
        assert!(g2_probe["generationConfig"].get("thinkingConfig").is_none());
    }

    #[test]
    fn fast_gemini_edit_body_sets_thinking_and_json_mode() {
        let req = AiChatRequest {
            provider: AiProvider::Gemini,
            base_url: AiProvider::Gemini.default_base_url().to_string(),
            api_key: None,
            model: "gemini-4-hydrogen".to_string(),
            temperature: 0.4,
            max_tokens: None,
            system_prompt: String::new(),
            document_context: None,
            history: vec![(ChatRole::User, "Fix typo".to_string())],
            reasoning_level: AiReasoningLevel::Low,
            attachments: Vec::new(),
        };
        let body = build_gemini_request_body_ex(&req, true);
        assert_eq!(body["generationConfig"]["responseMimeType"], "application/json");
        assert!(body["generationConfig"].get("thinkingConfig").is_none());
    }

    #[test]
    fn debug_trace_never_leaks_api_key_and_cancel_token_works() {
        let secret = "AIzaSy-SUPER-SECRET-KEY-987654";
        let req = AiChatRequest {
            provider: AiProvider::Gemini,
            base_url: AiProvider::Gemini.default_base_url().to_string(),
            api_key: Some(secret.to_string()),
            model: "gemini-3.5-flash-lite".to_string(),
            temperature: 0.3,
            max_tokens: None,
            system_prompt: String::new(),
            document_context: Some(AiDocumentContext {
                file_name: "resume.tex".to_string(),
                latex_source: r"\item Helped with API.".to_string(),
                diagnostics: Vec::new(),
                selection_context: Some((3, 3, r"\item Helped with API.".to_string())),
            }),
            history: vec![(ChatRole::User, "Polish selection".to_string())],
            reasoning_level: AiReasoningLevel::Low,
            attachments: Vec::new(),
        };
        let payload = build_gemini_request_body_ex(&req, true);
        let sanitized = sanitize_payload_for_debug(&payload);
        assert!(!sanitized.contains(secret));
        assert!(sanitized.contains("User-selected lines"));

        let mut trace = AiDebugTrace::new(
            1,
            "Editor Dock",
            AiProvider::Gemini,
            "gemini-3.5-flash-lite",
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:streamGenerateContent?alt=sse",
            "HTTP/2",
            AiReasoningLevel::Low,
            true,
            "Polish selection",
            128,
            sanitized,
        );
        trace.connect_ms = Some(15);
        trace.send_ms = Some(40);
        trace.headers_ms = Some(280);
        trace.http_status = Some(200);
        trace.ttft_ms = Some(420);
        trace.output_chars = 140;
        trace.recompute_speed(920);
        trace.phase = AiRequestPhase::Streaming;
        trace.push_chunk_log(420, "TTFT (12 chars)");
        let report = trace.format_report();
        assert!(!report.contains(secret));
        assert!(report.contains("TTFT"));
        assert!(trace.status_summary(920).contains("0.9s"));

        // Higher reasoning levels map to higher Gemini 2.5 thinking budgets.
        let mut reason_req = req.clone();
        reason_req.reasoning_level = AiReasoningLevel::Medium;
        reason_req.model = "gemini-2.5-flash".to_string();
        let reason_body = build_gemini_request_body_ex(&reason_req, false);
        assert_eq!(reason_body["generationConfig"]["thinkingConfig"]["thinkingBudget"], 1024);

        reason_req.reasoning_level = AiReasoningLevel::High;
        let high_body = build_gemini_request_body_ex(&reason_req, false);
        assert_eq!(high_body["generationConfig"]["thinkingConfig"]["thinkingBudget"], 4096);

        reason_req.reasoning_level = AiReasoningLevel::ExtraHigh;
        let xhigh_body = build_gemini_request_body_ex(&reason_req, false);
        assert_eq!(xhigh_body["generationConfig"]["thinkingConfig"]["thinkingBudget"], 12288);

        let token = AiCancelToken::new();
        assert!(!token.is_cancelled());
        token.cancel();
        assert!(token.is_cancelled());
    }

    #[test]
    fn base64_encode_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn multimodal_attachments_serialize_for_all_providers() {
        let req = AiChatRequest {
            provider: AiProvider::Gemini,
            base_url: AiProvider::Gemini.default_base_url().to_string(),
            api_key: None,
            model: "gemini-3-flash-preview".to_string(),
            temperature: 0.3,
            max_tokens: None,
            system_prompt: String::new(),
            document_context: None,
            history: vec![(ChatRole::User, "Summarize attachments".to_string())],
            reasoning_level: AiReasoningLevel::High,
            attachments: vec![
                AiRequestAttachment {
                    name: "notes.txt".to_string(),
                    content: AiAttachmentContent::Text("Important note".to_string()),
                },
                AiRequestAttachment {
                    name: "chart.png".to_string(),
                    content: AiAttachmentContent::Binary {
                        mime_type: "image/png".to_string(),
                        base64_data: "QUJD".to_string(),
                    },
                },
                AiRequestAttachment {
                    name: "spec.pdf".to_string(),
                    content: AiAttachmentContent::Binary {
                        mime_type: "application/pdf".to_string(),
                        base64_data: "UERG".to_string(),
                    },
                },
            ],
        };

        let gem = build_gemini_request_body(&req);
        assert!(
            gem["systemInstruction"]["parts"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Important note")
        );
        assert_eq!(gem["generationConfig"]["thinkingConfig"]["thinkingLevel"], "high");
        let gem_parts = gem["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(gem_parts.len(), 3);
        assert_eq!(gem_parts[1]["inline_data"]["mime_type"], "image/png");
        assert_eq!(gem_parts[2]["inline_data"]["mime_type"], "application/pdf");

        let oa = build_openai_request_body(&req, "gpt-5");
        assert_eq!(oa["reasoning_effort"], "high");
        let oa_blocks = oa["messages"][1]["content"].as_array().unwrap();
        assert_eq!(oa_blocks[0]["type"], "text");
        assert_eq!(oa_blocks[1]["type"], "image_url");
        assert_eq!(oa_blocks[2]["type"], "file");

        let ant = build_anthropic_request_body(&req, "claude-sonnet-4-20250514");
        let ant_blocks = ant["messages"][0]["content"].as_array().unwrap();
        assert_eq!(ant_blocks[0]["type"], "image");
        assert_eq!(ant_blocks[1]["type"], "document");
        assert_eq!(ant_blocks[2]["type"], "text");

        // Sanitizer redacts huge base64 blobs
        let big = "A".repeat(400);
        let red_req = AiChatRequest {
            attachments: vec![AiRequestAttachment {
                name: "big.png".to_string(),
                content: AiAttachmentContent::Binary {
                    mime_type: "image/png".to_string(),
                    base64_data: big.clone(),
                },
            }],
            ..req
        };
        let sanitized = sanitize_payload_for_debug(&build_gemini_request_body(&red_req));
        assert!(!sanitized.contains(&big));
        assert!(sanitized.contains("base64 omitted"));
    }

    #[test]
    fn sse_extract_chunk_text_tracks_thoughts_and_tokens() {
        let thought_ev = r#"{"candidates":[{"content":{"parts":[{"thought":true,"text":"planning"}]}}]}"#;
        let (txt, is_thought) = extract_sse_chunk_text(AiProvider::Gemini, thought_ev);
        assert!(txt.is_empty());
        assert!(is_thought);

        let text_ev = r#"{"candidates":[{"content":{"parts":[{"text":"Hello "}]}}]}"#;
        let (txt, is_thought) = extract_sse_chunk_text(AiProvider::Gemini, text_ev);
        assert_eq!(txt, "Hello ");
        assert!(!is_thought);

        let oa_ev = r#"{"choices":[{"delta":{"content":"world"}}]}"#;
        let (txt, is_thought) = extract_sse_chunk_text(AiProvider::OpenAiCompatible, oa_ev);
        assert_eq!(txt, "world");
        assert!(!is_thought);
    }

    #[test]
    #[ignore]
    fn live_wire_diagnose_gemini_protocols_and_config() {
        let storage = crate::services::storage::LocalStorage::open_default()
            .expect("open local storage");
        let settings = storage.load_settings();
        if settings.ai_provider != AiProvider::Gemini {
            return;
        }
        let base_url = settings.resolved_ai_base_url();
        let api_key = storage
            .secure_store()
            .get_api_key(AiProvider::Gemini)
            .expect("read api key");
        let (parsed, _, headers) =
            resolve_endpoint_and_headers(AiProvider::Gemini, &base_url, "x", api_key.as_deref())
                .expect("resolve");
        let mut stream_headers = headers.clone();
        push_streaming_headers(&mut stream_headers);
        let timeouts = HttpTimeouts {
            resolve_ms: 5_000,
            connect_ms: 5_000,
            send_ms: 6_000,
            receive_ms: 8_000,
        };

        let cases: &[(&str, bool, Value)] = &[
            (
                "g4h_h2_low",
                false,
                json!({"contents":[{"role":"user","parts":[{"text":"Say OK"}]}],"generationConfig":{"temperature":0.0,"thinkingConfig":{"thinkingLevel":"low"}}}),
            ),
            (
                "g4h_h1_low",
                true,
                json!({"contents":[{"role":"user","parts":[{"text":"Say OK"}]}],"generationConfig":{"temperature":0.0,"thinkingConfig":{"thinkingLevel":"low"}}}),
            ),
            (
                "g4h_h1_no_thinking",
                true,
                json!({"contents":[{"role":"user","parts":[{"text":"Say OK"}]}],"generationConfig":{"temperature":0.0}}),
            ),
            (
                "g35lite_h2_json",
                false,
                json!({"contents":[{"role":"user","parts":[{"text":"Return {\"ok\":true}"}]}],"generationConfig":{"temperature":0.0,"responseMimeType":"application/json","thinkingConfig":{"thinkingLevel":"low"}}}),
            ),
            (
                "g35lite_h1_json",
                true,
                json!({"contents":[{"role":"user","parts":[{"text":"Return {\"ok\":true}"}]}],"generationConfig":{"temperature":0.0,"responseMimeType":"application/json","thinkingConfig":{"thinkingLevel":"low"}}}),
            ),
            (
                "g25flash_h1_b0",
                true,
                json!({"contents":[{"role":"user","parts":[{"text":"Say OK"}]}],"generationConfig":{"temperature":0.0,"thinkingConfig":{"thinkingBudget":0}}}),
            ),
            (
                "g25flash_h2_b0",
                false,
                json!({"contents":[{"role":"user","parts":[{"text":"Say OK"}]}],"generationConfig":{"temperature":0.0,"thinkingConfig":{"thinkingBudget":0}}}),
            ),
        ];

        for (label, prefer_h1, body) in cases {
            let model = if label.starts_with("g4h") {
                "gemini-4-hydrogen"
            } else if label.starts_with("g35lite") {
                "gemini-3.5-flash-lite"
            } else {
                "gemini-2.5-flash"
            };
            let path = format!("{}/models/{model}:streamGenerateContent?alt=sse", parsed.path_prefix);
            let bytes = serde_json::to_vec(body).unwrap();
            let t0 = std::time::Instant::now();
            let mut rx = 0usize;
            let mut first_ms: Option<u128> = None;
            let r = http_request_streaming_ex(
                "POST",
                &parsed,
                &path,
                &stream_headers,
                Some(&bytes),
                timeouts,
                None,
                None,
                *prefer_h1,
                &mut |chunk| {
                    if first_ms.is_none() {
                        first_ms = Some(t0.elapsed().as_millis());
                    }
                    rx += chunk.len();
                },
            );
            let total = t0.elapsed().as_millis();
            match r {
                Ok((st, _)) => println!("[wire] {label:20} model={model:22} h1={prefer_h1:<5} HTTP {st} first={first_ms:?}ms total={total}ms rx={rx}B"),
                Err(e) => println!("[wire] {label:20} model={model:22} h1={prefer_h1:<5} ERR after {total}ms: {e}"),
            }
        }
    }

    #[test]
    #[ignore]
    fn live_test_ai_latex_edit_latency() {
        let storage = crate::services::storage::LocalStorage::open_default()
            .expect("open local storage");
        let settings = storage.load_settings();
        let provider = settings.ai_provider;
        let model = settings.resolved_ai_model();
        let base_url = settings.resolved_ai_base_url();
        let api_key = storage
            .secure_store()
            .get_api_key(provider)
            .expect("read api key");
        assert!(
            !provider.requires_api_key() || api_key.is_some(),
            "no API key configured for {}",
            provider.label()
        );

        let sample = r#"\documentclass{article}
\begin{document}
\section{Experience}
\begin{itemize}
  \item Responsible for working on backend API services and improving performance.
\end{itemize}
\end{document}"#;

        let req = AiChatRequest {
            provider,
            base_url: base_url.clone(),
            api_key: api_key.clone(),
            model: model.clone(),
            temperature: settings.ai_temperature,
            max_tokens: settings.ai_max_tokens,
            system_prompt: String::new(),
            document_context: Some(AiDocumentContext {
                file_name: "main.tex".to_string(),
                latex_source: sample.to_string(),
                diagnostics: Vec::new(),
                selection_context: None,
            }),
            history: vec![(
                ChatRole::User,
                "Rewrite the single bullet point to start with a strong action verb like Engineered.".to_string(),
            )],
            reasoning_level: AiReasoningLevel::Low,
            attachments: Vec::new(),
        };

        let mut ttft_ms: Option<u64> = None;
        let start = std::time::Instant::now();
        eprintln!(
            "[live] starting request: provider={} model={} base_url={}",
            provider.label(),
            model,
            base_url
        );
        // Phase 1: WinHTTP metadata baseline
        if provider == AiProvider::Gemini {
            let t_meta = std::time::Instant::now();
            let meta_res = verify_gemini_model_metadata(&base_url, api_key.as_deref(), &model);
            eprintln!(
                "[live] phase 1 GET /models/{} -> {}ms ok={} err={:?}",
                model,
                t_meta.elapsed().as_millis(),
                meta_res.is_ok(),
                meta_res.err().map(|e| e.to_string())
            );
            // Phase 2: Check non-SSE generateContent on configured model (short 15s timeout)
            if let Ok((parsed, gen_path, headers)) =
                resolve_endpoint_and_headers(provider, &base_url, &model, api_key.as_deref())
            {
                let short_t = HttpTimeouts {
                    resolve_ms: 8_000,
                    connect_ms: 8_000,
                    send_ms: 10_000,
                    receive_ms: 15_000,
                };
                let body = json!({
                    "contents": [{ "role": "user", "parts": [{ "text": "Reply OK" }] }],
                    "generationConfig": { "temperature": 0.0, "thinkingConfig": { "thinkingLevel": "low" } }
                });
                let body_bytes = serde_json::to_vec(&body).unwrap();
                let tp = std::time::Instant::now();
                let r = http_request("POST", &parsed, &gen_path, &headers, Some(&body_bytes), short_t);
                match r {
                    Ok((st, b)) => eprintln!(
                        "[live] non-SSE {model}: status={st} total={}ms bytes={}",
                        tp.elapsed().as_millis(),
                        b.len()
                    ),
                    Err(e) => eprintln!(
                        "[live] non-SSE {model}: ERR after {}ms: {e}",
                        tp.elapsed().as_millis()
                    ),
                }
            }
            // Phase 3: Probe fast discovered Gemini Flash/Lite/2.x/3.x models (8s timeout each)
            if let Ok(models) = fetch_available_models(provider, &base_url, api_key.as_deref()) {
                let candidates: Vec<String> = models
                    .iter()
                    .map(|m| m.id.clone())
                    .filter(|id| {
                        let l = id.to_ascii_lowercase();
                        (l.contains("flash") || l.contains("2.5-") || l.contains("2.0-"))
                            && !l.contains("omni")
                            && !l.contains("pro")
                            && !l.contains("3.8")
                    })
                    .take(8)
                    .collect();
                eprintln!("[live] fast candidates ({} total models): {:?}", models.len(), candidates);
                let fast_t = HttpTimeouts {
                    resolve_ms: 5_000,
                    connect_ms: 5_000,
                    send_ms: 8_000,
                    receive_ms: 10_000,
                };
                if let Ok((parsed, _, headers)) =
                    resolve_endpoint_and_headers(provider, &base_url, "x", api_key.as_deref())
                {
                    let edit_req = prepare_edit_request(&req);
                    for cand in candidates {
                        let mut creq = edit_req.clone();
                        creq.model = cand.clone();
                        let sse_path = format!(
                            "{}/models/{cand}:streamGenerateContent?alt=sse",
                            parsed.path_prefix
                        );
                        let body_bytes =
                            serde_json::to_vec(&build_gemini_request_body_ex(&creq, true)).unwrap();
                        let mut acc = String::new();
                        let mut raw_all = String::new();
                        let mut line_buf = String::new();
                        let mut ttft: Option<u128> = None;
                        let tc = std::time::Instant::now();
                        let cr = http_request_streaming(
                            "POST",
                            &parsed,
                            &sse_path,
                            &headers,
                            Some(&body_bytes),
                            fast_t,
                            &mut |chunk| {
                                let s = String::from_utf8_lossy(chunk);
                                raw_all.push_str(&s);
                                line_buf.push_str(&s);
                                while let Some(nl) = line_buf.find('\n') {
                                    let l = line_buf[..nl].trim().to_string();
                                    line_buf.drain(..=nl);
                                    if let Some(d) = l.strip_prefix("data:") {
                                        let (delta, _) =
                                            extract_sse_chunk_text(provider, d.trim());
                                        if !delta.is_empty() {
                                            if ttft.is_none() {
                                                ttft = Some(tc.elapsed().as_millis());
                                            }
                                            acc.push_str(&delta);
                                        }
                                    }
                                }
                            },
                        );
                        let total = tc.elapsed().as_millis();
                        match cr {
                            Ok((st, _)) if (200..=299).contains(&st) => {
                                let parsed_edit =
                                    crate::latex::diff::parse_ai_latex_edit_response(sample, &acc);
                                let hunks = parsed_edit
                                    .updated_latex
                                    .as_deref()
                                    .map(|p| {
                                        crate::latex::diff::compute_diff_hunks(sample, p).len()
                                    })
                                    .unwrap_or(0);
                                eprintln!(
                                    "[live] STREAM {cand}: HTTP {st} TTFT={:?}ms total={total}ms chars={} hunks={hunks}",
                                    ttft,
                                    acc.len()
                                );
                                if hunks > 0 {
                                    println!(
                                        "LIVE AI OK | provider={} | model={cand} | TTFT={:?}ms | total={total}ms | chars={} | hunks={hunks}",
                                        provider.label(),
                                        ttft,
                                        acc.len()
                                    );
                                    return;
                                }
                            }
                            Ok((st, _)) => eprintln!(
                                "[live] STREAM {cand}: HTTP {st} after {total}ms: {}",
                                truncate_utf8_prefix(&raw_all.replace('\n', " "), 140)
                            ),
                            Err(e) => eprintln!("[live] STREAM {cand}: ERR after {total}ms: {e}"),
                        }
                    }
                }
            }
            return;
        }
        let res = send_ai_latex_edit_streaming(&req, &mut |elapsed_ms, chars| {
            eprintln!("[live] progress: elapsed={}ms chars={}", elapsed_ms, chars);
            if ttft_ms.is_none() && chars > 0 {
                ttft_ms = Some(elapsed_ms);
            }
        });
        let total_ms = start.elapsed().as_millis();
        eprintln!("[live] finished in {}ms, ok={}", total_ms, res.is_ok());
        let raw = res.expect("live AI request failed");
        let parsed = crate::latex::diff::parse_ai_latex_edit_response(sample, &raw);
        let proposed = parsed.updated_latex.expect("expected updated_latex");
        let hunks = crate::latex::diff::compute_diff_hunks(sample, &proposed);
        assert!(!hunks.is_empty(), "expected non-empty diff hunks");
        println!(
            "LIVE AI OK | provider={} | model={} | TTFT={}ms | total={}ms | bytes={} | hunks={}",
            provider.label(),
            model,
            ttft_ms.unwrap_or(total_ms as u64),
            total_ms,
            raw.len(),
            hunks.len()
        );
    }
}
