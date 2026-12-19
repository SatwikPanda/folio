use std::ops::Range;

use gpui::{Font, TextRun};

use crate::ui::theme::{
    SYNTAX_COMMAND, SYNTAX_COMMENT, SYNTAX_DELIM, SYNTAX_MATH, SYNTAX_OPTION, SYNTAX_PLAIN, color,
};

/// Tokenizes a single LaTeX line into contiguous, non-overlapping UTF-8 byte ranges paired with
/// `0xRRGGBB` theme syntax colors (`SYNTAX_*`), coalescing adjacent spans that share the same color.
/// Guarantees that the spans seamlessly cover `0..line.len()` on valid UTF-8 char boundaries.
pub fn highlight_latex_line_rgb(line: &str) -> Vec<(Range<usize>, u32)> {
    if line.is_empty() {
        return Vec::new();
    }

    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans: Vec<(Range<usize>, u32)> = Vec::with_capacity(8);
    let mut i = 0;

    while i < len {
        // 1. Comment `%` (unless escaped `\%`)
        if bytes[i] == b'%' {
            push_rgb_span(&mut spans, i, len, SYNTAX_COMMENT);
            break;
        }

        // 2. Inline math `$ ... $`
        if bytes[i] == b'$' {
            let start = i;
            i += 1;
            if i < len && bytes[i] == b'$' {
                i += 1;
            }
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'$' {
                    i += 1;
                    if i < len && bytes[i] == b'$' {
                        i += 1;
                    }
                    break;
                }
                i += 1;
            }
            push_rgb_span(&mut spans, start, i, SYNTAX_MATH);
            continue;
        }

        // 3. Backslash command `\cmd` or `\[` / `\]` / `\{` / `\}`
        if bytes[i] == b'\\' {
            let start = i;
            i += 1;
            if i < len {
                if matches!(bytes[i], b'[' | b']') {
                    i += 1;
                    push_rgb_span(&mut spans, start, i, SYNTAX_MATH);
                    continue;
                } else if bytes[i].is_ascii_alphabetic() {
                    while i < len && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'*') {
                        i += 1;
                    }
                    let cmd = &line[start..i];
                    let cmd_rgb = if is_math_command(cmd) {
                        SYNTAX_MATH
                    } else {
                        SYNTAX_COMMAND
                    };
                    push_rgb_span(&mut spans, start, i, cmd_rgb);
                    continue;
                } else {
                    // Single non-ASCII or escaped char (`\\`, `\%`, `\{`, `\}`)
                    let ch_len = if bytes[i] < 0x80 {
                        1
                    } else {
                        line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
                    };
                    i += ch_len;
                    push_rgb_span(&mut spans, start, i, SYNTAX_COMMAND);
                    continue;
                }
            } else {
                push_rgb_span(&mut spans, start, i, SYNTAX_COMMAND);
                continue;
            }
        }

        // 4. Bracketed option `[...]` on same line
        if bytes[i] == b'[' {
            push_rgb_span(&mut spans, i, i + 1, SYNTAX_DELIM);
            i += 1;
            let opt_start = i;
            while i < len && bytes[i] != b']' && bytes[i] != b'\\' && bytes[i] != b'%' {
                i += 1;
            }
            if i > opt_start {
                push_rgb_span(&mut spans, opt_start, i, SYNTAX_OPTION);
            }
            if i < len && bytes[i] == b']' {
                push_rgb_span(&mut spans, i, i + 1, SYNTAX_DELIM);
                i += 1;
            }
            continue;
        }

        // 5. Braces & brackets
        if matches!(bytes[i], b'{' | b'}' | b']') {
            push_rgb_span(&mut spans, i, i + 1, SYNTAX_DELIM);
            i += 1;
            continue;
        }

        // 6. Plain UTF-8 run up to next special delimiter (ASCII fast-path)
        let start = i;
        while i < len && !matches!(bytes[i], b'\\' | b'%' | b'$' | b'{' | b'}' | b'[' | b']') {
            if bytes[i] < 0x80 {
                i += 1;
            } else {
                let ch_len = line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                i += ch_len;
            }
        }
        push_rgb_span(&mut spans, start, i, SYNTAX_PLAIN);
    }

    spans
}

/// Produces GPUI `TextRun`s for a single LaTeX line.
/// Guarantees that the sum of `run.len` equals `line.len()` and every slice is on UTF-8 char boundaries.
pub fn highlight_latex_line(line: &str, font: &Font) -> Vec<TextRun> {
    highlight_latex_line_rgb(line)
        .into_iter()
        .map(|(range, rgb)| TextRun {
            len: range.end - range.start,
            font: font.clone(),
            color: color(rgb),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect()
}

fn push_rgb_span(spans: &mut Vec<(Range<usize>, u32)>, start: usize, end: usize, rgb: u32) {
    if end <= start {
        return;
    }
    if let Some((last_range, last_rgb)) = spans.last_mut()
        && *last_rgb == rgb
        && last_range.end == start
    {
        last_range.end = end;
        return;
    }
    spans.push((start..end, rgb));
}

fn is_math_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "\\mathcal"
            | "\\frac"
            | "\\left"
            | "\\right"
            | "\\cos"
            | "\\sin"
            | "\\tan"
            | "\\sum"
            | "\\int"
            | "\\prod"
            | "\\pi"
            | "\\alpha"
            | "\\beta"
            | "\\gamma"
            | "\\theta"
            | "\\lambda"
            | "\\times"
            | "\\cdot"
            | "\\arrow"
            | "\\sqrt"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::storage::EXAMPLE_MAIN_TEX;
    use gpui::font;

    #[test]
    fn highlight_preserves_exact_byte_lengths_for_example() {
        let f = font("Consolas");
        for (idx, line) in EXAMPLE_MAIN_TEX.lines().enumerate() {
            let runs = highlight_latex_line(line, &f);
            let sum: usize = runs.iter().map(|r| r.len).sum();
            assert_eq!(sum, line.len(), "byte length mismatch on line {}", idx + 1);
            let mut offset = 0;
            for r in &runs {
                offset += r.len;
                assert!(line.is_char_boundary(offset), "bad utf8 boundary on line {}", idx + 1);
            }
        }
    }

    #[test]
    fn highlight_handles_utf8_text() {
        let f = font("Consolas");
        let line = r"\textbf{Prism} — α + β % comment — naïve";
        let runs = highlight_latex_line(line, &f);
        let sum: usize = runs.iter().map(|r| r.len).sum();
        assert_eq!(sum, line.len());
    }

    #[test]
    fn highlight_rgb_covers_full_lines_seamlessly_and_coalesces() {
        let check_line = |line: &str, label: &str| {
            let spans = highlight_latex_line_rgb(line);
            if line.is_empty() {
                assert!(spans.is_empty(), "{label}: expected empty spans");
                return;
            }
            let mut cursor = 0usize;
            let mut prev_rgb: Option<u32> = None;
            for (range, rgb) in &spans {
                assert_eq!(range.start, cursor, "{label}: gap or overlap at {cursor}");
                assert!(range.end > range.start, "{label}: empty span at {cursor}");
                assert!(line.is_char_boundary(range.start), "{label}: bad start boundary");
                assert!(line.is_char_boundary(range.end), "{label}: bad end boundary");
                assert_ne!(prev_rgb, Some(*rgb), "{label}: adjacent spans with same color {rgb:#x}");
                prev_rgb = Some(*rgb);
                cursor = range.end;
            }
            assert_eq!(cursor, line.len(), "{label}: did not reach end of line");
        };

        check_line("", "empty");
        check_line(
            r"\textbf{Prism} — α + β [opt] $x + \alpha$ % comment — naïve",
            "utf8",
        );
        check_line(r"\\a\\b", "adjacent commands coalesce");
        for (idx, line) in EXAMPLE_MAIN_TEX.lines().enumerate() {
            check_line(line, &format!("EXAMPLE_MAIN_TEX line {}", idx + 1));
        }
    }
}
