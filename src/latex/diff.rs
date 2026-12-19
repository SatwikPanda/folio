use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Removed,
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub id: usize,
    /// 0-based line index range `[new_start_line..new_end_line)` in the current (proposed/live) buffer.
    /// For pure deletions, `new_start_line == new_end_line`.
    pub new_start_line: usize,
    pub new_end_line: usize,
    /// 1-based starting line number in the original document (for ghost gutter display).
    pub old_start_line_1based: usize,
    pub removed_lines: Vec<String>,
    pub added_lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAiEdit {
    pub summary: String,
    pub updated_latex: Option<String>,
    pub reply_only: Option<String>,
}

fn split_normalized_lines(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split('\n').collect()
}

/// Computes a line-by-line unified diff between `old` and `new` with 1-based line numbers.
pub fn compute_line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    let old_norm = old.replace("\r\n", "\n");
    let new_norm = new.replace("\r\n", "\n");
    let a = split_normalized_lines(&old_norm);
    let b = split_normalized_lines(&new_norm);

    let mut prefix = 0usize;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix + prefix < a.len()
        && suffix + prefix < b.len()
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut out = Vec::with_capacity(a.len().max(b.len()) + 16);

    for idx in 0..prefix {
        out.push(DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(idx + 1),
            new_line: Some(idx + 1),
            text: a[idx].to_string(),
        });
    }

    let a_mid = &a[prefix..(a.len() - suffix)];
    let b_mid = &b[prefix..(b.len() - suffix)];

    if a_mid.len().saturating_mul(b_mid.len()) > 2_000_000 {
        for (offset, line) in a_mid.iter().enumerate() {
            out.push(DiffLine {
                kind: DiffLineKind::Removed,
                old_line: Some(prefix + offset + 1),
                new_line: None,
                text: (*line).to_string(),
            });
        }
        for (offset, line) in b_mid.iter().enumerate() {
            out.push(DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(prefix + offset + 1),
                text: (*line).to_string(),
            });
        }
    } else if !a_mid.is_empty() || !b_mid.is_empty() {
        let m = a_mid.len();
        let n = b_mid.len();
        let cols = n + 1;
        let mut dp = vec![0u32; (m + 1) * cols];

        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * cols + j] = if a_mid[i] == b_mid[j] {
                    1 + dp[(i + 1) * cols + (j + 1)]
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
                };
            }
        }

        let mut i = 0usize;
        let mut j = 0usize;
        while i < m || j < n {
            if i < m && j < n && a_mid[i] == b_mid[j] {
                out.push(DiffLine {
                    kind: DiffLineKind::Context,
                    old_line: Some(prefix + i + 1),
                    new_line: Some(prefix + j + 1),
                    text: a_mid[i].to_string(),
                });
                i += 1;
                j += 1;
            } else if j < n && (i == m || dp[i * cols + (j + 1)] >= dp[(i + 1) * cols + j]) {
                out.push(DiffLine {
                    kind: DiffLineKind::Added,
                    old_line: None,
                    new_line: Some(prefix + j + 1),
                    text: b_mid[j].to_string(),
                });
                j += 1;
            } else {
                out.push(DiffLine {
                    kind: DiffLineKind::Removed,
                    old_line: Some(prefix + i + 1),
                    new_line: None,
                    text: a_mid[i].to_string(),
                });
                i += 1;
            }
        }
    }

    let a_suf_start = a.len() - suffix;
    let b_suf_start = b.len() - suffix;
    for k in 0..suffix {
        out.push(DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(a_suf_start + k + 1),
            new_line: Some(b_suf_start + k + 1),
            text: a[a_suf_start + k].to_string(),
        });
    }

    out
}

/// Returns `(added_lines, removed_lines)`.
#[allow(dead_code)]
pub fn diff_stats(lines: &[DiffLine]) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for l in lines {
        match l.kind {
            DiffLineKind::Added => added += 1,
            DiffLineKind::Removed => removed += 1,
            DiffLineKind::Context => {}
        }
    }
    (added, removed)
}

/// Groups contiguous runs of `Removed` and/or `Added` lines from `compute_line_diff`
/// into ordered `DiffHunk`s with sequential IDs `0, 1, 2, ...` and 0-based line ranges
/// `[new_start_line..new_end_line)` in `proposed`.
pub fn compute_diff_hunks(original: &str, proposed: &str) -> Vec<DiffHunk> {
    let diff = compute_line_diff(original, proposed);
    let mut hunks = Vec::new();
    let mut old_cursor = 0usize;
    let mut new_cursor = 0usize;

    let mut active_new_start: Option<usize> = None;
    let mut active_old_start_1based: Option<usize> = None;
    let mut removed_lines: Vec<String> = Vec::new();
    let mut added_lines: Vec<String> = Vec::new();

    let flush = |hunks: &mut Vec<DiffHunk>,
                 active_new_start: &mut Option<usize>,
                 active_old_start_1based: &mut Option<usize>,
                 removed_lines: &mut Vec<String>,
                 added_lines: &mut Vec<String>,
                 new_cursor: usize| {
        if let Some(new_start_line) = active_new_start.take() {
            let old_start_line_1based = active_old_start_1based.take().unwrap_or(1);
            let id = hunks.len();
            hunks.push(DiffHunk {
                id,
                new_start_line,
                new_end_line: new_cursor,
                old_start_line_1based,
                removed_lines: std::mem::take(removed_lines),
                added_lines: std::mem::take(added_lines),
            });
        }
    };

    for line in diff {
        match line.kind {
            DiffLineKind::Context => {
                flush(
                    &mut hunks,
                    &mut active_new_start,
                    &mut active_old_start_1based,
                    &mut removed_lines,
                    &mut added_lines,
                    new_cursor,
                );
                old_cursor += 1;
                new_cursor += 1;
            }
            DiffLineKind::Removed => {
                if active_new_start.is_none() {
                    active_new_start = Some(new_cursor);
                    active_old_start_1based = Some(line.old_line.unwrap_or(old_cursor + 1));
                } else if removed_lines.is_empty() {
                    active_old_start_1based = Some(line.old_line.unwrap_or(old_cursor + 1));
                }
                removed_lines.push(line.text);
                old_cursor += 1;
            }
            DiffLineKind::Added => {
                if active_new_start.is_none() {
                    active_new_start = Some(new_cursor);
                    active_old_start_1based = Some(old_cursor + 1);
                }
                added_lines.push(line.text);
                new_cursor += 1;
            }
        }
    }

    flush(
        &mut hunks,
        &mut active_new_start,
        &mut active_old_start_1based,
        &mut removed_lines,
        &mut added_lines,
        new_cursor,
    );

    hunks
}

/// Replaces lines `[hunk.new_start_line..hunk.new_end_line)` in `current_text` with
/// `hunk.removed_lines`, removes `hunk_id`, and shifts subsequent hunks by
/// `removed_lines.len() as isize - added_lines.len() as isize`.
pub fn reject_hunk_in_text(
    current_text: &str,
    hunks: &[DiffHunk],
    hunk_id: usize,
) -> Option<(String, Vec<DiffHunk>)> {
    let pos = hunks.iter().position(|h| h.id == hunk_id)?;
    let target = &hunks[pos];
    let norm = current_text.replace("\r\n", "\n");
    let mut lines: Vec<String> = split_normalized_lines(&norm)
        .into_iter()
        .map(str::to_string)
        .collect();

    let start = target.new_start_line.min(lines.len());
    let end = target.new_end_line.clamp(start, lines.len());
    lines.splice(start..end, target.removed_lines.iter().cloned());
    let updated_text = lines.join("\n");

    let delta = target.removed_lines.len() as isize - target.added_lines.len() as isize;
    let mut remaining = Vec::with_capacity(hunks.len().saturating_sub(1));
    for (idx, h) in hunks.iter().enumerate() {
        if idx == pos {
            continue;
        }
        let mut next = h.clone();
        let is_after = next.new_start_line > target.new_start_line
            || (next.new_start_line == target.new_start_line && idx > pos);
        if is_after {
            next.new_start_line = (next.new_start_line as isize + delta).max(0) as usize;
            next.new_end_line = (next.new_end_line as isize + delta).max(0) as usize;
        }
        remaining.push(next);
    }

    Some((updated_text, remaining))
}

/// Accepts a single hunk by removing it from the pending hunk list (its added lines
/// are already present in the live buffer).
pub fn accept_hunk_in_hunks(hunks: &[DiffHunk], hunk_id: usize) -> Vec<DiffHunk> {
    hunks.iter().filter(|h| h.id != hunk_id).cloned().collect()
}

/// Reverts all remaining pending hunks in reverse line order, preserving any hunks
/// that were already individually accepted and removed from `hunks`.
pub fn reject_all_remaining_hunks(current_text: &str, hunks: &[DiffHunk]) -> String {
    let mut text = current_text.replace("\r\n", "\n");
    let mut remaining = hunks.to_vec();
    let mut order: Vec<(usize, usize, usize)> = remaining
        .iter()
        .enumerate()
        .map(|(idx, h)| (h.new_start_line, idx, h.id))
        .collect();
    order.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    for (_, _, hunk_id) in order {
        if let Some((next_text, next_remaining)) = reject_hunk_in_text(&text, &remaining, hunk_id) {
            text = next_text;
            remaining = next_remaining;
        }
    }

    text
}

fn strip_leading_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after_ticks) = trimmed.strip_prefix("```") {
        if let Some(nl) = after_ticks.find('\n') {
            return after_ticks[nl + 1..].trim_start();
        }
    }
    trimmed
}

fn is_latex_n_command(rest: &str) -> bool {
    const STEMS: &[&str] = &[
        "ewpage",
        "ormalsize",
        "eedspace",
        "oindent",
        "ewcommand",
        "ewenvironment",
        "ewline",
        "ewlength",
        "ewcounter",
        "umbering",
        "otag",
        "ocite",
    ];
    for stem in STEMS {
        if let Some(tail) = rest.strip_prefix(stem) {
            if tail
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphabetic())
            {
                return true;
            }
        }
    }
    false
}

/// Repairs common single-backslash LaTeX escapes inside JSON string literals
/// (e.g. `\item`, `\textbf`, `\begin`, `\%`, `\newpage`) without disturbing
/// already-escaped `\\command` pairs or genuine JSON `\n`/`\r`/`\t`/`\uXXXX` escapes.
fn repair_latex_json_escapes(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    let mut in_string = false;
    let mut iter = input.char_indices().peekable();

    while let Some((_, ch)) = iter.next() {
        if !in_string {
            if ch == '"' {
                in_string = true;
            }
            out.push(ch);
            continue;
        }

        match ch {
            '"' => {
                in_string = false;
                out.push('"');
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => match iter.next() {
                None => out.push_str("\\\\"),
                Some((_, next @ ('"' | '\\' | '/'))) => {
                    out.push('\\');
                    out.push(next);
                }
                Some((next_idx, 'n')) => {
                    let after_n = &input[next_idx + 1..];
                    if is_latex_n_command(after_n) {
                        out.push_str("\\\\n");
                    } else {
                        out.push_str("\\n");
                    }
                }
                Some((_, next @ ('b' | 'f' | 't'))) => {
                    let next_is_alpha = iter
                        .peek()
                        .is_some_and(|&(_, c)| c.is_ascii_alphabetic());
                    if next_is_alpha {
                        out.push_str("\\\\");
                        out.push(next);
                    } else {
                        out.push('\\');
                        out.push(next);
                    }
                }
                Some((_, 'r')) => {
                    let next_is_alpha = iter
                        .peek()
                        .is_some_and(|&(_, c)| c.is_ascii_alphabetic());
                    if next_is_alpha {
                        out.push_str("\\\\r");
                    } else {
                        out.push_str("\\r");
                    }
                }
                Some((u_idx, 'u')) => {
                    let after_u = &input[u_idx + 1..];
                    let valid_unicode = after_u.len() >= 4
                        && after_u.as_bytes()[..4]
                            .iter()
                            .all(u8::is_ascii_hexdigit);
                    if valid_unicode {
                        out.push_str("\\u");
                    } else {
                        out.push_str("\\\\u");
                    }
                }
                Some((_, other)) => {
                    out.push_str("\\\\");
                    out.push(other);
                }
            },
            _ => out.push(ch),
        }
    }

    out
}

fn try_parse_json_object(candidate: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(candidate)
        && v.is_object()
    {
        return Some(v);
    }
    let repaired = repair_latex_json_escapes(candidate);
    if let Ok(v) = serde_json::from_str::<Value>(&repaired)
        && v.is_object()
    {
        return Some(v);
    }
    None
}

fn extract_json_string_field(raw: &str, key: &str) -> Option<String> {
    let stripped = strip_leading_fence(raw);
    let start = stripped.find('{')?;
    let repaired = repair_latex_json_escapes(&stripped[start..]);
    let pattern = format!("\"{key}\"");

    let mut search_from = 0usize;
    while let Some(rel) = repaired[search_from..].find(&pattern) {
        let after_key = search_from + rel + pattern.len();
        let bytes = repaired.as_bytes();
        let mut i = after_key;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            search_from = after_key;
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            search_from = after_key;
            continue;
        }
        let str_start = i;
        i += 1;
        let mut escaped = false;
        while i < bytes.len() {
            let b = bytes[i];
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                return serde_json::from_str::<String>(&repaired[str_start..=i]).ok();
            }
            i += 1;
        }
        return None;
    }
    None
}

fn extract_partial_edit_object(raw: &str) -> Option<Value> {
    let stripped = strip_leading_fence(raw);
    let start = stripped.find('{')?;
    let repaired = repair_latex_json_escapes(&stripped[start..]);
    let bytes = repaired.as_bytes();

    let key = "\"edits\"";
    let mut search_from = 0usize;
    let mut array_start = None;
    while let Some(rel) = repaired[search_from..].find(key) {
        let after_key = search_from + rel + key.len();
        let mut i = after_key;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b':' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'[' {
                array_start = Some(i + 1);
                break;
            }
        }
        search_from = after_key;
    }

    let mut i = array_start?;
    let mut in_string = false;
    let mut escaped = false;
    let mut depth = 0usize;
    let mut obj_start: Option<usize> = None;
    let mut recovered_edits: Vec<Value> = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => in_string = true,
                b'{' => {
                    if depth == 0 {
                        obj_start = Some(i);
                    }
                    depth += 1;
                }
                b'}' => {
                    if depth > 0 {
                        depth -= 1;
                        if depth == 0
                            && let Some(os) = obj_start.take()
                            && let Some(obj) = try_parse_json_object(&repaired[os..=i])
                            && obj.get("search").is_some_and(Value::is_string)
                            && obj.get("replace").is_some_and(Value::is_string)
                        {
                            recovered_edits.push(obj);
                        }
                    }
                }
                b']' if depth == 0 => break,
                _ => {}
            }
        }
        i += 1;
    }

    if recovered_edits.is_empty() {
        return None;
    }

    let summary = extract_json_string_field(raw, "summary")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Proposed LaTeX changes".to_string());

    Some(serde_json::json!({
        "summary": summary,
        "edits": recovered_edits,
    }))
}

fn repair_control_char_latex_escapes(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let mut iter = s.chars().peekable();
    while let Some(ch) = iter.next() {
        match ch {
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\t' if iter.peek().is_some_and(|c| c.is_ascii_alphabetic()) => {
                out.push_str("\\t");
            }
            '\r' if !matches!(iter.peek(), Some('\n')) => {
                out.push_str("\\r");
            }
            _ => out.push(ch),
        }
    }
    out
}

fn looks_like_edit_json(raw: &str) -> bool {
    let trimmed = strip_leading_fence(raw).trim();
    if !trimmed.starts_with('{') {
        return false;
    }
    trimmed.contains("\"edits\"")
        || trimmed.contains("\"updated_latex\"")
        || trimmed.contains("\"no_changes\"")
        || (trimmed.contains("\"summary\"") && trimmed.contains("\"search\""))
}

fn extract_json_object(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if let Some(v) = try_parse_json_object(trimmed) {
        return Some(v);
    }

    // Look for fenced ```json ... ``` or ``` ... ``` block.
    let mut search_from = 0usize;
    while let Some(rel_start) = trimmed[search_from..].find("```") {
        let fence_start = search_from + rel_start + 3;
        let after_lang = match trimmed[fence_start..].find('\n') {
            Some(nl) => fence_start + nl + 1,
            None => break,
        };
        if let Some(rel_end) = trimmed[after_lang..].find("```") {
            let block = trimmed[after_lang..(after_lang + rel_end)].trim();
            if let Some(v) = try_parse_json_object(block) {
                return Some(v);
            }
            search_from = after_lang + rel_end + 3;
        } else {
            break;
        }
    }

    // Fallback to outermost { ... }.
    if let (Some(first), Some(last)) = (trimmed.find('{'), trimmed.rfind('}'))
        && last > first
        && let Some(v) = try_parse_json_object(&trimmed[first..=last])
    {
        return Some(v);
    }

    // Fallback: recover completed { "search": ..., "replace": ... } entries from truncated JSON.
    extract_partial_edit_object(trimmed)
}

fn apply_search_replace_once(doc: &str, search: &str, replace: &str) -> Option<String> {
    let search_norm = search.replace("\r\n", "\n");
    let replace_norm = replace.replace("\r\n", "\n");

    if search_norm.is_empty() {
        return None;
    }

    if let Some(idx) = doc.find(&search_norm) {
        let mut out = String::with_capacity(doc.len() + replace_norm.len());
        out.push_str(&doc[..idx]);
        out.push_str(&replace_norm);
        out.push_str(&doc[idx + search_norm.len()..]);
        return Some(out);
    }

    // Fallback: match trimmed lines line-by-line across the document.
    let search_lines: Vec<&str> = search_norm.lines().map(str::trim).collect();
    if search_lines.is_empty() {
        return None;
    }
    let doc_lines: Vec<&str> = doc.split('\n').collect();
    if search_lines.len() > doc_lines.len() {
        return None;
    }

    let mut byte_starts = Vec::with_capacity(doc_lines.len() + 1);
    let mut pos = 0usize;
    for l in &doc_lines {
        byte_starts.push(pos);
        pos += l.len() + 1;
    }

    for i in 0..=(doc_lines.len() - search_lines.len()) {
        let matched = (0..search_lines.len()).all(|k| doc_lines[i + k].trim() == search_lines[k]);
        if matched {
            let start_byte = byte_starts[i];
            let end_line = i + search_lines.len() - 1;
            let end_byte = byte_starts[end_line] + doc_lines[end_line].len();
            let mut out = String::with_capacity(doc.len() + replace_norm.len());
            out.push_str(&doc[..start_byte]);
            out.push_str(&replace_norm);
            out.push_str(&doc[end_byte..]);
            return Some(out);
        }
    }

    None
}

fn extract_fenced_latex(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    for tag in ["```latex", "```tex"] {
        if let Some(start) = trimmed.find(tag) {
            let after_tag = &trimmed[start + tag.len()..];
            let content_start_offset = after_tag.find('\n').map(|n| n + 1).unwrap_or(0);
            let body = &after_tag[content_start_offset..];
            if let Some(end) = body.find("```") {
                let code = body[..end].trim().replace("\r\n", "\n");
                let prose_before = trimmed[..start].trim();
                let prose_after = body[end + 3..].trim();
                let summary = if !prose_before.is_empty() {
                    prose_before.to_string()
                } else if !prose_after.is_empty() {
                    prose_after.to_string()
                } else {
                    "Proposed LaTeX changes".to_string()
                };
                return Some((summary, code));
            }
        }
    }
    None
}

/// Parses an AI response from `send_ai_latex_edit` into proposed LaTeX changes and/or a concise summary.
pub fn parse_ai_latex_edit_response(original: &str, raw: &str) -> ParsedAiEdit {
    let orig_norm = original.replace("\r\n", "\n");
    if let Some(obj) = extract_json_object(raw) {
        let summary = obj
            .get("summary")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Proposed LaTeX changes")
            .to_string();

        if obj.get("no_changes").and_then(|v| v.as_bool()) == Some(true) {
            return ParsedAiEdit {
                summary: summary.clone(),
                updated_latex: None,
                reply_only: Some(summary),
            };
        }

        let mut had_edits = false;
        if let Some(edits) = obj.get("edits").and_then(|v| v.as_array())
            && !edits.is_empty()
        {
            had_edits = true;
            let mut working = orig_norm.clone();
            let mut applied_any = false;
            for item in edits {
                let Some(search) = item.get("search").and_then(|v| v.as_str()) else {
                    continue;
                };
                let replace = item
                    .get("replace")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if let Some(next) = apply_search_replace_once(&working, search, replace) {
                    working = next;
                    applied_any = true;
                } else if search.contains(['\x08', '\x0c', '\t', '\r'])
                    || replace.contains(['\x08', '\x0c', '\t', '\r'])
                {
                    let repaired_search = repair_control_char_latex_escapes(search);
                    let repaired_replace = repair_control_char_latex_escapes(replace);
                    if let Some(next) =
                        apply_search_replace_once(&working, &repaired_search, &repaired_replace)
                    {
                        working = next;
                        applied_any = true;
                    }
                }
            }
            if applied_any && working != orig_norm {
                return ParsedAiEdit {
                    summary,
                    updated_latex: Some(working),
                    reply_only: None,
                };
            }
        }

        if let Some(full) = obj.get("updated_latex").and_then(|v| v.as_str()) {
            let full_norm = full.replace("\r\n", "\n");
            if !full_norm.trim().is_empty() && full_norm != orig_norm {
                return ParsedAiEdit {
                    summary,
                    updated_latex: Some(full_norm),
                    reply_only: None,
                };
            }
        }

        let msg = if had_edits {
            format!(
                "{summary} (Edits did not match the current file — try again or select lines to edit.)"
            )
        } else {
            summary
        };
        return ParsedAiEdit {
            summary: msg.clone(),
            updated_latex: None,
            reply_only: Some(msg),
        };
    }

    if let Some((summary, fenced)) = extract_fenced_latex(raw) {
        let orig_has_docclass = orig_norm.contains("\\documentclass");
        let fenced_looks_full =
            fenced.contains("\\documentclass") || !orig_has_docclass;
        if fenced_looks_full && fenced != orig_norm {
            return ParsedAiEdit {
                summary,
                updated_latex: Some(fenced),
                reply_only: None,
            };
        }
    }

    let trimmed = raw.trim();
    let fallback = if trimmed.is_empty() {
        "No changes proposed.".to_string()
    } else if looks_like_edit_json(trimmed) {
        if let Some(summary) = extract_json_string_field(trimmed, "summary")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            format!(
                "{summary} (Could not apply edits automatically — response was incomplete. Try again.)"
            )
        } else {
            "AI returned an incomplete edit response. Please try again.".to_string()
        }
    } else {
        trimmed.to_string()
    };
    ParsedAiEdit {
        summary: fallback.clone(),
        updated_latex: None,
        reply_only: Some(fallback),
    }
}

pub fn format_change_log_message(
    file_name: &str,
    accepted: bool,
    added: usize,
    removed: usize,
    summary: &str,
) -> String {
    let verb = if accepted { "Accepted" } else { "Declined" };
    let clean_summary = summary.trim();
    if clean_summary.is_empty() {
        format!("{verb} changes to {file_name} (+{added} / -{removed} lines)")
    } else {
        format!("{verb} changes to {file_name} (+{added} / -{removed} lines)\n\n{clean_summary}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_line_diff_tracks_context_removed_and_added_lines() {
        let old = "\\section{Intro}\nOld line one\nKeep me\nOld line two";
        let new = "\\section{Intro}\nNew line one\nExtra line\nKeep me\nOld line two";

        let diff = compute_line_diff(old, new);
        let (added, removed) = diff_stats(&diff);
        assert_eq!(added, 2);
        assert_eq!(removed, 1);

        assert_eq!(diff[0].kind, DiffLineKind::Context);
        assert_eq!(diff[0].old_line, Some(1));
        assert_eq!(diff[0].new_line, Some(1));

        assert!(diff.iter().any(|l| l.kind == DiffLineKind::Removed && l.text == "Old line one"));
        assert!(diff.iter().any(|l| l.kind == DiffLineKind::Added && l.text == "New line one"));
        assert!(diff.iter().any(|l| l.kind == DiffLineKind::Added && l.text == "Extra line"));
    }

    #[test]
    fn compute_line_diff_handles_identical_and_crlf() {
        let old = "a\r\nb\r\nc";
        let new = "a\nb\nc";
        let diff = compute_line_diff(old, new);
        assert_eq!(diff_stats(&diff), (0, 0));
        assert_eq!(diff.len(), 3);
    }

    #[test]
    fn parse_ai_edit_handles_targeted_edits_full_latex_fenced_and_no_changes() {
        let original = "\\documentclass{article}\n\\begin{document}\nHello world.\n\\end{document}";

        // 1. Targeted search/replace JSON inside ```json fence
        let resp_edits = r#"```json
{
  "summary": "Added an abstract section.",
  "edits": [
    {
      "search": "Hello world.",
      "replace": "\\begin{abstract}\nSummary here.\n\\end{abstract}\n\nHello world."
    }
  ]
}
```"#;
        let parsed = parse_ai_latex_edit_response(original, resp_edits);
        assert_eq!(parsed.summary, "Added an abstract section.");
        assert!(parsed.reply_only.is_none());
        let updated = parsed.updated_latex.unwrap();
        assert!(updated.contains("\\begin{abstract}"));
        assert!(updated.contains("Hello world."));

        // 2. Full updated_latex JSON
        let resp_full = r#"{"summary":"Rewrote body.","updated_latex":"\\documentclass{article}\n\\begin{document}\nUpdated!\n\\end{document}"}"#;
        let parsed_full = parse_ai_latex_edit_response(original, resp_full);
        assert!(parsed_full.updated_latex.unwrap().contains("Updated!"));

        // 3. No changes / Q&A
        let resp_qa = r#"{"summary":"Your document compiles with 0 errors.","no_changes":true}"#;
        let parsed_qa = parse_ai_latex_edit_response(original, resp_qa);
        assert!(parsed_qa.updated_latex.is_none());
        assert_eq!(
            parsed_qa.reply_only.unwrap(),
            "Your document compiles with 0 errors."
        );

        // 4. Fenced LaTeX fallback
        let resp_fence = "Added a title.\n```latex\n\\documentclass{article}\n\\title{Prism}\n\\begin{document}\nHello world.\n\\end{document}\n```";
        let parsed_fence = parse_ai_latex_edit_response(original, resp_fence);
        assert_eq!(parsed_fence.summary, "Added a title.");
        assert!(parsed_fence.updated_latex.unwrap().contains("\\title{Prism}"));
    }

    #[test]
    fn change_log_message_formats_accepted_and_declined() {
        let ok = format_change_log_message("main.tex", true, 4, 1, "Added abstract.");
        assert!(ok.starts_with("Accepted changes to main.tex (+4 / -1 lines)"));
        assert!(ok.contains("Added abstract."));

        let no = format_change_log_message("main.tex", false, 2, 0, "Added conclusion.");
        assert!(no.starts_with("Declined changes to main.tex (+2 / -0 lines)"));
    }

    #[test]
    fn compute_diff_hunks_groups_and_accept_then_reject_works() {
        let orig = "L1\nOLD_A\nL3\nL4\nOLD_B\nL6";
        let prop = "L1\nNEW_A1\nNEW_A2\nL3\nL4\nNEW_B\nL6";

        let hunks = compute_diff_hunks(orig, prop);
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].id, 0);
        assert_eq!(hunks[0].new_start_line, 1);
        assert_eq!(hunks[0].new_end_line, 3);
        assert_eq!(hunks[0].old_start_line_1based, 2);
        assert_eq!(hunks[0].removed_lines, vec!["OLD_A"]);
        assert_eq!(hunks[0].added_lines, vec!["NEW_A1", "NEW_A2"]);

        assert_eq!(hunks[1].id, 1);
        assert_eq!(hunks[1].new_start_line, 5);
        assert_eq!(hunks[1].new_end_line, 6);
        assert_eq!(hunks[1].old_start_line_1based, 5);
        assert_eq!(hunks[1].removed_lines, vec!["OLD_B"]);
        assert_eq!(hunks[1].added_lines, vec!["NEW_B"]);

        // Accept hunk 0, then reject hunk 1.
        let after_accept = accept_hunk_in_hunks(&hunks, 0);
        assert_eq!(after_accept.len(), 1);
        let (after_reject, rem) = reject_hunk_in_text(prop, &after_accept, 1).unwrap();
        assert!(rem.is_empty());
        assert_eq!(after_reject, "L1\nNEW_A1\nNEW_A2\nL3\nL4\nOLD_B\nL6");
    }

    #[test]
    fn reject_both_hunks_restores_exact_original() {
        let orig = "h1\na\nb\nmid1\nmid2\nx\nend";
        let prop = "h1\nA\nmid1\nmid2\nX1\nX2\nX3\nend";

        let hunks = compute_diff_hunks(orig, prop);
        assert_eq!(hunks.len(), 2);

        let (t1, rem1) = reject_hunk_in_text(prop, &hunks, 0).unwrap();
        assert_eq!(rem1.len(), 1);
        // Hunk 0 had delta = 2 - 1 = +1, so hunk 1 shifted from 4..7 to 5..8.
        assert_eq!(rem1[0].new_start_line, 5);
        assert_eq!(rem1[0].new_end_line, 8);

        let (t2, rem2) = reject_hunk_in_text(&t1, &rem1, 1).unwrap();
        assert!(rem2.is_empty());
        assert_eq!(t2, orig);
    }

    #[test]
    fn pure_insertion_and_deletion_hunks_reject_cleanly() {
        // Pure insertions at start, middle, end
        let orig = "a\nb\nc";
        let prop_ins = "top\na\nmid\nb\nc\nbot";
        let hunks_ins = compute_diff_hunks(orig, prop_ins);
        assert_eq!(hunks_ins.len(), 3);
        assert_eq!(reject_all_remaining_hunks(prop_ins, &hunks_ins), orig);

        // Pure deletions at start, middle, end
        let orig_del = "top\na\nmid\nb\nc\nbot";
        let prop_del = "a\nb\nc";
        let hunks_del = compute_diff_hunks(orig_del, prop_del);
        assert_eq!(hunks_del.len(), 3);
        for h in &hunks_del {
            assert_eq!(h.new_start_line, h.new_end_line);
        }
        assert_eq!(reject_all_remaining_hunks(prop_del, &hunks_del), orig_del);
    }

    #[test]
    fn eof_trailing_newline_and_empty_file_roundtrip() {
        // Add trailing newline
        let h1 = compute_diff_hunks("a\nb", "a\nb\n");
        assert_eq!(h1.len(), 1);
        assert_eq!(reject_all_remaining_hunks("a\nb\n", &h1), "a\nb");

        // Remove trailing newline
        let h2 = compute_diff_hunks("a\nb\n", "a\nb");
        assert_eq!(h2.len(), 1);
        assert_eq!(h2[0].new_start_line, 2);
        assert_eq!(h2[0].new_end_line, 2);
        assert_eq!(reject_all_remaining_hunks("a\nb", &h2), "a\nb\n");

        // Empty -> non-empty (with & without trailing newline)
        let h3 = compute_diff_hunks("", "hello\n");
        assert_eq!(h3.len(), 1);
        assert_eq!(reject_all_remaining_hunks("hello\n", &h3), "");

        let h4 = compute_diff_hunks("", "hello");
        assert_eq!(h4.len(), 1);
        assert_eq!(reject_all_remaining_hunks("hello", &h4), "");

        // Non-empty -> empty
        let h5 = compute_diff_hunks("hello\n", "");
        assert_eq!(h5.len(), 1);
        assert_eq!(h5[0].new_start_line, 0);
        assert_eq!(h5[0].new_end_line, 0);
        assert_eq!(reject_all_remaining_hunks("", &h5), "hello\n");

        let h6 = compute_diff_hunks("hello", "");
        assert_eq!(h6.len(), 1);
        assert_eq!(reject_all_remaining_hunks("", &h6), "hello");

        // Identical files produce no hunks
        assert!(compute_diff_hunks("", "").is_empty());
        assert!(compute_diff_hunks("same\n", "same\n").is_empty());
    }

    #[test]
    fn reject_all_remaining_hunks_preserves_accepted_hunks() {
        let orig = "L1\nOLD1\nL3\nOLD2\nL5\nOLD3\nL7";
        let prop = "L1\nNEW1\nNEW1b\nL3\nNEW2\nL5\nL7";
        let hunks = compute_diff_hunks(orig, prop);
        assert_eq!(hunks.len(), 3);

        // Accept middle hunk (id = 1), then reject all remaining (ids = 0 and 2).
        let remaining = accept_hunk_in_hunks(&hunks, 1);
        let reverted = reject_all_remaining_hunks(prop, &remaining);
        assert_eq!(reverted, "L1\nOLD1\nL3\nNEW2\nL5\nOLD3\nL7");
    }

    #[test]
    fn parse_ai_edit_repairs_unescaped_latex_backslashes_in_json() {
        let original = "\\begin{itemize}\n  \\item Old bullet at 10%.\n\\end{itemize}\n\\textbf{Heading}";
        let raw = concat!(
            "{\n",
            "  \"summary\": \"Improved bullet and heading.\",\n",
            "  \"edits\": [\n",
            "    {\n",
            "      \"search\": \"  \\item Old bullet at 10%.\",\n",
            "      \"replace\": \"  \\item Increased velocity by 10%.\"\n",
            "    },\n",
            "    {\n",
            "      \"search\": \"\\begin{itemize}\\n  \\item Increased velocity by 10%.\\n\\end{itemize}\\n\\textbf{Heading}\",\n",
            "      \"replace\": \"\\begin{itemize}\\n  \\item Increased velocity by 10%.\\n\\end{itemize}\\n\\textbf{Impact}\"\n",
            "    }\n",
            "  ]\n",
            "}"
        );
        let parsed = parse_ai_latex_edit_response(original, raw);
        assert_eq!(parsed.summary, "Improved bullet and heading.");
        assert!(parsed.reply_only.is_none());
        let updated = parsed.updated_latex.expect("expected repaired edits to apply");
        assert!(updated.contains("\\item Increased velocity by 10%."));
        assert!(updated.contains("\\begin{itemize}"));
        assert!(updated.contains("\\textbf{Impact}"));
    }

    #[test]
    fn parse_ai_edit_recovers_complete_edits_from_truncated_json() {
        let original = concat!(
            "\\begin{itemize}\n",
            "  \\item Architected responsive UI/UX systems across 3 platforms.\n",
            "  \\item Engineered dynamic web interfaces using Next.js.\n",
            "\\end{itemize}\n",
            "\\begin{itemize}\n",
            "  \\item Spearheaded end-to-end development for [X,000+] users.\n",
            "\\end{itemize}\n",
            "\\begin{itemize}\n",
            "  \\item Founded a web agency lifting average customer conversion.\n",
            "\\end{itemize}"
        );
        let raw = concat!(
            "{\n",
            "  \"summary\": \"Refined experience bullets using the XYZ formula.\",\n",
            "  \"edits\": [\n",
            "    {\n",
            "      \"search\": \"  \\item Architected responsive UI/UX systems across 3 platforms.\\n  \\item Engineered dynamic web interfaces using Next.js.\",\n",
            "      \"replace\": \"  \\item Boosted conversion by [X%] by architecting responsive UI/UX systems.\\n  \\item Reduced latency by [X%] using Next.js.\"\n",
            "    },\n",
            "    {\n",
            "      \"search\": \"  \\item Spearheaded end-to-end development for [X,000+] users.\",\n",
            "      \"replace\": \"  \\item Supported [X,000+] users by spearheading end-to-end development.\"\n",
            "    },\n",
            "    {\n",
            "      \"search\": \"  \\item Founded a web agency lifting average customer"
        );
        let parsed = parse_ai_latex_edit_response(original, raw);
        assert_eq!(parsed.summary, "Refined experience bullets using the XYZ formula.");
        assert!(parsed.reply_only.is_none());
        let updated = parsed.updated_latex.expect("expected first two edits to recover");
        assert!(updated.contains("\\item Boosted conversion by [X%]"));
        assert!(updated.contains("\\item Supported [X,000+] users"));
        assert!(updated.contains("\\item Founded a web agency lifting average customer conversion."));
    }

    #[test]
    fn parse_ai_edit_never_dumps_raw_json_into_reply_only() {
        let original = "\\section{Experience}\n\\item Old line.";
        let raw = concat!(
            "{\n",
            "  \"summary\": \"Refining experience bullets.\",\n",
            "  \"edits\": [\n",
            "    {\n",
            "      \"search\": \"\\item Old line."
        );
        let parsed = parse_ai_latex_edit_response(original, raw);
        assert!(parsed.updated_latex.is_none());
        let reply = parsed.reply_only.expect("expected clean fallback message");
        assert!(!reply.trim_start().starts_with('{'));
        assert!(!reply.contains("\"edits\""));
        assert!(reply.contains("Refining experience bullets."));
    }

    #[test]
    fn parse_ai_edit_rescues_control_char_corrupted_textbf_and_begin() {
        let original = "\\begin{itemize}\n\\textbf{Lead} developer\n\\end{itemize}";
        // Valid JSON where single backslashes `\b` and `\t` parse as \x08 and \x09 control chars.
        let raw = r#"{"summary":"Updated role.","edits":[{"search":"\begin{itemize}\n\textbf{Lead} developer","replace":"\begin{itemize}\n\textbf{Senior Lead} developer"}]}"#;
        // Sanity check that raw serde_json really produces \x08 and \x09 here.
        let v: Value = serde_json::from_str(raw).expect("valid JSON with \\b and \\t");
        assert!(v["edits"][0]["search"].as_str().unwrap().contains('\x08'));
        assert!(v["edits"][0]["search"].as_str().unwrap().contains('\x09'));

        let parsed = parse_ai_latex_edit_response(original, raw);
        assert!(parsed.reply_only.is_none());
        let updated = parsed.updated_latex.expect("expected control-char rescued edit to apply");
        assert!(updated.contains("\\begin{itemize}"));
        assert!(updated.contains("\\textbf{Senior Lead} developer"));
    }
}
