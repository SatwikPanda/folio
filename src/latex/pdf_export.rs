use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;

use crate::latex::parser::{
    ColAlign, DocBlock, DocStyle, InlineSpan, ListBullet, TableRow, parse_document,
    spans_plain_text,
};
use crate::models::{PageSize, TexEngine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PdfFont {
    TimesRoman,      // /F1
    TimesBold,       // /F2
    TimesItalic,     // /F3
    TimesBoldItalic, // /F4
    Courier,         // /F5
    Symbol,          // /F6
}

impl PdfFont {
    fn resource_name(self) -> &'static str {
        match self {
            Self::TimesRoman => "F1",
            Self::TimesBold => "F2",
            Self::TimesItalic => "F3",
            Self::TimesBoldItalic => "F4",
            Self::Courier => "F5",
            Self::Symbol => "F6",
        }
    }

    fn avg_char_factor(self) -> f32 {
        match self {
            Self::TimesRoman => 0.45,
            Self::TimesBold => 0.48,
            Self::TimesItalic => 0.44,
            Self::TimesBoldItalic => 0.47,
            Self::Courier => 0.60,
            Self::Symbol => 0.52,
        }
    }
}

struct PdfImageAsset {
    name: String,
    width: u32,
    height: u32,
    jpeg_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
struct LinkAnnot {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    url: String,
}

struct PdfDocBuilder {
    pages: Vec<Vec<u8>>,
    page_annots: Vec<Vec<LinkAnnot>>,
    cur_stream: Vec<u8>,
    cur_annots: Vec<LinkAnnot>,
    y: f32,
    page_w: f32,
    page_h: f32,
    margin_top: f32,
    margin_bottom: f32,
    images: Vec<PdfImageAsset>,
}

impl PdfDocBuilder {
    fn new(style: &DocStyle, page_size: PageSize) -> Self {
        let (page_w, page_h) = page_size.dimensions_pt();
        Self {
            pages: Vec::new(),
            page_annots: Vec::new(),
            cur_stream: Vec::new(),
            cur_annots: Vec::new(),
            y: page_h - style.margin_top,
            page_w,
            page_h,
            margin_top: style.margin_top,
            margin_bottom: style.margin_bottom,
            images: Vec::new(),
        }
    }

    fn new_page(&mut self) {
        if !self.cur_stream.is_empty() {
            self.pages.push(std::mem::take(&mut self.cur_stream));
            self.page_annots.push(std::mem::take(&mut self.cur_annots));
        }
        self.y = self.page_h - self.margin_top;
    }

    fn ensure_space(&mut self, needed_h: f32) {
        if self.y - needed_h < self.margin_bottom && self.y < self.page_h - self.margin_top - 1.0 {
            self.new_page();
        }
    }

    fn push_cmd(&mut self, s: &str) {
        self.cur_stream.extend_from_slice(s.as_bytes());
        self.cur_stream.push(b'\n');
    }

    fn add_image(&mut self, path: &Path) -> Option<(String, u32, u32)> {
        let img = image::open(path).ok()?;
        let rgb = img.to_rgb8();
        let (w, h) = (rgb.width(), rgb.height());
        if w == 0 || h == 0 {
            return None;
        }
        let mut jpeg_bytes = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_bytes, 90);
        encoder.encode_image(&rgb).ok()?;
        let name = format!("Im{}", self.images.len() + 1);
        self.images.push(PdfImageAsset {
            name: name.clone(),
            width: w,
            height: h,
            jpeg_bytes,
        });
        Some((name, w, h))
    }

    fn draw_rect_fill(&mut self, x: f32, y_bottom: f32, w: f32, h: f32, r: f32, g: f32, b: f32) {
        let mut cmd = String::new();
        let _ = writeln!(
            cmd,
            "q {r:.3} {g:.3} {b:.3} rg {x:.2} {y_bottom:.2} {w:.2} {h:.2} re f Q"
        );
        self.cur_stream.extend_from_slice(cmd.as_bytes());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        r: f32,
        g: f32,
        b: f32,
    ) {
        let mut cmd = String::new();
        let _ = writeln!(
            cmd,
            "q {width:.2} w {r:.3} {g:.3} {b:.3} RG {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S Q"
        );
        self.cur_stream.extend_from_slice(cmd.as_bytes());
    }

    fn draw_styled_runs(&mut self, x: f32, baseline_y: f32, runs: &[StyledRun]) {
        if runs.is_empty() {
            return;
        }
        let mut cur_x = x;
        for run in runs {
            if run.bytes.is_empty() {
                continue;
            }
            let run_w = estimate_bytes_width(&run.bytes, run.font, run.font_size);
            if run.code_bg {
                self.draw_rect_fill(
                    cur_x - 1.5,
                    baseline_y - run.font_size * 0.22,
                    run_w + 3.0,
                    run.font_size * 1.15,
                    0.93,
                    0.94,
                    0.96,
                );
            }
            let (r, g, b) = run.color;
            let escaped = escape_pdf_bytes(&run.bytes);
            let mut cmd = String::new();
            let _ = write!(
                cmd,
                "BT /{font} {fs:.2} Tf {r:.3} {g:.3} {b:.3} rg 1 0 0 1 {cur_x:.2} {baseline_y:.2} Tm (",
                font = run.font.resource_name(),
                fs = run.font_size
            );
            self.cur_stream.extend_from_slice(cmd.as_bytes());
            self.cur_stream.extend_from_slice(&escaped);
            self.cur_stream.extend_from_slice(b") Tj ET\n");

            if run.underline {
                self.draw_line(
                    cur_x,
                    baseline_y - 1.5,
                    cur_x + run_w,
                    baseline_y - 1.5,
                    0.6,
                    r,
                    g,
                    b,
                );
            }
            if run.strike {
                self.draw_line(
                    cur_x,
                    baseline_y + run.font_size * 0.3,
                    cur_x + run_w,
                    baseline_y + run.font_size * 0.3,
                    0.6,
                    r,
                    g,
                    b,
                );
            }
            if let Some(ref url) = run.link_url {
                self.cur_annots.push(LinkAnnot {
                    x1: cur_x,
                    y1: baseline_y - run.font_size * 0.25,
                    x2: cur_x + run_w,
                    y2: baseline_y + run.font_size * 0.95,
                    url: url.clone(),
                });
            }
            cur_x += run_w;
        }
    }

    fn finalize_bytes(mut self) -> Vec<u8> {
        if !self.cur_stream.is_empty() || self.pages.is_empty() {
            self.pages.push(std::mem::take(&mut self.cur_stream));
            self.page_annots.push(std::mem::take(&mut self.cur_annots));
        }

        let num_fonts = 6usize;
        let first_img_obj = 3 + num_fonts;
        let mut next_obj_id = first_img_obj + self.images.len();

        let mut objects: Vec<(usize, Vec<u8>)> = Vec::new();
        objects.push((1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));

        let font_specs = [
            (3, "Times-Roman", Some("WinAnsiEncoding")),
            (4, "Times-Bold", Some("WinAnsiEncoding")),
            (5, "Times-Italic", Some("WinAnsiEncoding")),
            (6, "Times-BoldItalic", Some("WinAnsiEncoding")),
            (7, "Courier", Some("WinAnsiEncoding")),
            (8, "Symbol", None),
        ];
        for (obj_id, base_font, enc) in font_specs {
            let dict = if let Some(e) = enc {
                format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /Encoding /{e} >>")
            } else {
                format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} >>")
            };
            objects.push((obj_id, dict.into_bytes()));
        }

        let mut xobject_entries = Vec::new();
        for (idx, img) in self.images.iter().enumerate() {
            let obj_id = first_img_obj + idx;
            xobject_entries.push(format!("/{} {} 0 R", img.name, obj_id));
            let header = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                img.width,
                img.height,
                img.jpeg_bytes.len()
            );
            let mut body = header.into_bytes();
            body.extend_from_slice(&img.jpeg_bytes);
            body.extend_from_slice(b"\nendstream");
            objects.push((obj_id, body));
        }

        let xobject_res = if xobject_entries.is_empty() {
            String::new()
        } else {
            format!(" /XObject << {} >>", xobject_entries.join(" "))
        };
        let resources_str = format!(
            "<< /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R /F5 7 0 R /F6 8 0 R >>{xobject_res} >>"
        );

        let mut page_ids = Vec::with_capacity(self.pages.len());
        for (i, stream) in self.pages.iter().enumerate() {
            let page_id = next_obj_id;
            next_obj_id += 1;
            let content_id = next_obj_id;
            next_obj_id += 1;
            page_ids.push(page_id);

            let mut annot_refs = Vec::new();
            if let Some(annots) = self.page_annots.get(i) {
                for annot in annots {
                    let annot_id = next_obj_id;
                    next_obj_id += 1;
                    annot_refs.push(format!("{annot_id} 0 R"));
                    let esc_url = escape_pdf_bytes(annot.url.as_bytes());
                    let mut dict = format!(
                        "<< /Type /Annot /Subtype /Link /Rect [{:.2} {:.2} {:.2} {:.2}] /Border [0 0 0] /A << /Type /Action /S /URI /URI (",
                        annot.x1, annot.y1, annot.x2, annot.y2
                    )
                    .into_bytes();
                    dict.extend_from_slice(&esc_url);
                    dict.extend_from_slice(b") >> >>");
                    objects.push((annot_id, dict));
                }
            }

            let annots_entry = if annot_refs.is_empty() {
                String::new()
            } else {
                format!(" /Annots [{}]", annot_refs.join(" "))
            };

            let page_dict = format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.0} {:.0}] /Resources {resources_str}{annots_entry} /Contents {content_id} 0 R >>",
                self.page_w, self.page_h
            );
            objects.push((page_id, page_dict.into_bytes()));

            let mut content_obj = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
            content_obj.extend_from_slice(stream);
            content_obj.extend_from_slice(b"endstream");
            objects.push((content_id, content_obj));
        }

        let page_refs: Vec<String> = page_ids.iter().map(|id| format!("{id} 0 R")).collect();
        let pages_dict = format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            page_refs.join(" "),
            page_ids.len()
        );
        objects.push((2, pages_dict.into_bytes()));

        objects.sort_by_key(|(id, _)| *id);
        let max_id = objects.last().map(|(id, _)| *id).unwrap_or(0);

        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

        let mut offsets = vec![0usize; max_id + 1];
        for (id, body) in &objects {
            offsets[*id] = pdf.len();
            let header = format!("{id} 0 obj\n");
            pdf.extend_from_slice(header.as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }

        let xref_offset = pdf.len();
        let mut xref = String::new();
        let _ = writeln!(xref, "xref");
        let _ = writeln!(xref, "0 {}", max_id + 1);
        let _ = writeln!(xref, "0000000000 65535 f ");
        for offset in offsets.iter().skip(1) {
            let _ = writeln!(xref, "{offset:010} 00000 n ");
        }
        let _ = writeln!(xref, "trailer");
        let _ = writeln!(xref, "<< /Size {} /Root 1 0 R >>", max_id + 1);
        let _ = writeln!(xref, "startxref");
        let _ = writeln!(xref, "{xref_offset}");
        let _ = write!(xref, "%%EOF");
        pdf.extend_from_slice(xref.as_bytes());

        pdf
    }
}

#[derive(Debug, Clone)]
struct StyledRun {
    font: PdfFont,
    font_size: f32,
    color: (f32, f32, f32),
    underline: bool,
    strike: bool,
    code_bg: bool,
    link_url: Option<String>,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
struct StyledAtom {
    font: PdfFont,
    font_size: f32,
    color: (f32, f32, f32),
    underline: bool,
    strike: bool,
    code_bg: bool,
    small_caps: bool,
    link_url: Option<String>,
    text: String,
    is_newline: bool,
}

fn rgb_u32_to_pdf(rgb: u32) -> (f32, f32, f32) {
    let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb & 0xff) as f32 / 255.0;
    (r, g, b)
}

fn spans_to_atoms(
    spans: &[InlineSpan],
    base_font_size: f32,
    base_color: (f32, f32, f32),
    force_italic: bool,
    force_bold: bool,
    hidelinks: bool,
) -> Vec<StyledAtom> {
    spans_to_atoms_styled(
        spans,
        base_font_size,
        base_color,
        force_italic,
        force_bold,
        if hidelinks {
            base_color
        } else {
            (0.11, 0.30, 0.85)
        },
        !hidelinks,
    )
}

fn spans_to_atoms_styled(
    spans: &[InlineSpan],
    base_font_size: f32,
    base_color: (f32, f32, f32),
    force_italic: bool,
    force_bold: bool,
    link_color: (f32, f32, f32),
    underline_links: bool,
) -> Vec<StyledAtom> {
    let mut atoms = Vec::new();
    for span in spans {
        match span {
            InlineSpan::LineBreak => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: String::new(),
                is_newline: true,
            }),
            InlineSpan::Text(t) => atoms.push(StyledAtom {
                font: match (force_bold, force_italic) {
                    (true, true) => PdfFont::TimesBoldItalic,
                    (true, false) => PdfFont::TimesBold,
                    (false, true) => PdfFont::TimesItalic,
                    (false, false) => PdfFont::TimesRoman,
                },
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Bold(t) => atoms.push(StyledAtom {
                font: if force_italic {
                    PdfFont::TimesBoldItalic
                } else {
                    PdfFont::TimesBold
                },
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Italic(t) => atoms.push(StyledAtom {
                font: if force_bold {
                    PdfFont::TimesBoldItalic
                } else {
                    PdfFont::TimesItalic
                },
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::BoldItalic(t) => atoms.push(StyledAtom {
                font: PdfFont::TimesBoldItalic,
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Run {
                text,
                bold,
                italic,
                small_caps,
                size_scale,
            } => {
                let eff_bold = *bold || force_bold;
                let eff_italic = *italic || force_italic;
                let font = match (eff_bold, eff_italic) {
                    (true, true) => PdfFont::TimesBoldItalic,
                    (true, false) => PdfFont::TimesBold,
                    (false, true) => PdfFont::TimesItalic,
                    (false, false) => PdfFont::TimesRoman,
                };
                atoms.push(StyledAtom {
                    font,
                    font_size: base_font_size * (*size_scale),
                    color: base_color,
                    underline: false,
                    strike: false,
                    code_bg: false,
                    small_caps: *small_caps,
                    link_url: None,
                    text: text.clone(),
                    is_newline: false,
                });
            }
            InlineSpan::Code(t) => atoms.push(StyledAtom {
                font: PdfFont::Courier,
                font_size: base_font_size * 0.92,
                color: (0.1, 0.12, 0.16),
                underline: false,
                strike: false,
                code_bg: true,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Underline(t) => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size,
                color: base_color,
                underline: true,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Strikethrough(t) => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: true,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::SmallCaps(t) => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: true,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Link {
                label,
                url,
                size_scale,
            } => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size * (*size_scale),
                color: link_color,
                underline: underline_links,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: Some(url.clone()),
                text: label.clone(),
                is_newline: false,
            }),
            InlineSpan::Math(t) => atoms.push(StyledAtom {
                font: PdfFont::TimesItalic,
                font_size: base_font_size,
                color: (0.05, 0.05, 0.08),
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::Superscript(t) | InlineSpan::Subscript(t) => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size * 0.78,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: t.clone(),
                is_newline: false,
            }),
            InlineSpan::LatexLogo => atoms.push(StyledAtom {
                font: PdfFont::TimesRoman,
                font_size: base_font_size,
                color: base_color,
                underline: false,
                strike: false,
                code_bg: false,
                small_caps: false,
                link_url: None,
                text: "LaTeX".to_string(),
                is_newline: false,
            }),
        }
    }
    atoms
}

#[allow(clippy::too_many_arguments)]
fn encode_text_runs(
    text: &str,
    base_font: PdfFont,
    font_size: f32,
    color: (f32, f32, f32),
    underline: bool,
    strike: bool,
    code_bg: bool,
    small_caps: bool,
    link_url: Option<&str>,
) -> Vec<StyledRun> {
    let mut runs: Vec<StyledRun> = Vec::new();

    let push_byte = |runs: &mut Vec<StyledRun>, f: PdfFont, fs: f32, b: u8| {
        if let Some(last) = runs.last_mut()
            && last.font == f
            && (last.font_size - fs).abs() < 0.01
            && last.link_url.as_deref() == link_url
        {
            last.bytes.push(b);
            return;
        }
        runs.push(StyledRun {
            font: f,
            font_size: fs,
            color,
            underline,
            strike,
            code_bg,
            link_url: link_url.map(|u| u.to_string()),
            bytes: vec![b],
        });
    };

    let push_ascii = |runs: &mut Vec<StyledRun>, f: PdfFont, fs: f32, s: &str| {
        for &b in s.as_bytes() {
            push_byte(runs, f, fs, b);
        }
    };

    for ch in text.chars() {
        if ('\u{0300}'..='\u{036F}').contains(&ch) || ('\u{20D0}'..='\u{20FF}').contains(&ch) {
            continue;
        }
        let (eff_ch, eff_fs) = if small_caps && ch.is_ascii_lowercase() {
            (ch.to_ascii_uppercase(), font_size * 0.76)
        } else {
            (ch, font_size)
        };

        if let Some(sym_byte) = unicode_to_symbol_byte(eff_ch) {
            push_byte(&mut runs, PdfFont::Symbol, eff_fs, sym_byte);
        } else if let Some(win_byte) = unicode_to_winansi_byte(eff_ch) {
            push_byte(&mut runs, base_font, eff_fs, win_byte);
        } else {
            let fallback = unicode_ascii_fallback(eff_ch);
            push_ascii(&mut runs, base_font, eff_fs, fallback);
        }
    }

    runs
}

fn trim_trailing_space_runs(line: &mut Vec<StyledRun>) {
    while let Some(last) = line.last_mut() {
        while last.bytes.last() == Some(&b' ') {
            last.bytes.pop();
        }
        if last.bytes.is_empty() {
            line.pop();
        } else {
            break;
        }
    }
}

fn wrap_atoms(atoms: &[StyledAtom], max_width: f32) -> Vec<Vec<StyledRun>> {
    let mut lines: Vec<Vec<StyledRun>> = Vec::new();
    let mut cur_line: Vec<StyledRun> = Vec::new();
    let mut cur_w = 0.0f32;

    for atom in atoms {
        if atom.is_newline {
            trim_trailing_space_runs(&mut cur_line);
            lines.push(std::mem::take(&mut cur_line));
            cur_w = 0.0;
            continue;
        }

        let mut word = String::new();
        let mut tokens: Vec<String> = Vec::new();
        let mut in_space = false;
        for ch in atom.text.chars() {
            let is_ws = ch == ' ' || ch == '\t';
            if word.is_empty() {
                in_space = is_ws;
                word.push(ch);
            } else if is_ws == in_space {
                word.push(ch);
            } else {
                tokens.push(std::mem::take(&mut word));
                in_space = is_ws;
                word.push(ch);
            }
        }
        if !word.is_empty() {
            tokens.push(word);
        }

        for tok in tokens {
            let is_ws = tok.chars().all(|c| c == ' ' || c == '\t');
            if is_ws && cur_line.is_empty() {
                continue;
            }
            let tok_runs = encode_text_runs(
                &tok,
                atom.font,
                atom.font_size,
                atom.color,
                atom.underline,
                atom.strike,
                atom.code_bg,
                atom.small_caps,
                atom.link_url.as_deref(),
            );
            let tok_w = runs_width(&tok_runs);

            if !is_ws && cur_w + tok_w > max_width && !cur_line.is_empty() {
                trim_trailing_space_runs(&mut cur_line);
                lines.push(std::mem::take(&mut cur_line));
                cur_w = 0.0;
            }
            cur_line.extend(tok_runs);
            cur_w += tok_w;
        }
    }

    trim_trailing_space_runs(&mut cur_line);
    if !cur_line.is_empty() || lines.is_empty() {
        lines.push(cur_line);
    }
    lines
}

fn runs_width(runs: &[StyledRun]) -> f32 {
    runs.iter()
        .map(|r| estimate_bytes_width(&r.bytes, r.font, r.font_size))
        .sum()
}

const TIMES_ROMAN_WIDTHS: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

const TIMES_BOLD_WIDTHS: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667,
    611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722,
    722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556,
    278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];

const TIMES_ITALIC_WIDTHS: [u16; 95] = [
    250, 333, 420, 500, 500, 833, 778, 214, 333, 333, 500, 675, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 675, 675, 675, 500, 920, 611, 611, 667, 722, 611,
    611, 722, 722, 333, 444, 667, 556, 833, 667, 722, 611, 722, 611, 500, 556, 722, 611, 833, 611,
    556, 556, 389, 278, 389, 422, 500, 333, 500, 500, 444, 500, 444, 278, 500, 500, 278, 278, 444,
    278, 722, 500, 500, 500, 500, 389, 389, 278, 500, 444, 667, 444, 444, 389, 400, 275, 400, 541,
];

const TIMES_BOLD_ITALIC_WIDTHS: [u16; 95] = [
    250, 389, 555, 500, 500, 833, 778, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 832, 667, 667, 667, 722, 667,
    667, 722, 778, 389, 500, 667, 611, 889, 722, 722, 611, 722, 667, 556, 611, 722, 667, 889, 667,
    611, 611, 333, 278, 333, 570, 500, 333, 500, 500, 444, 500, 444, 333, 500, 556, 278, 278, 500,
    278, 778, 556, 500, 500, 500, 389, 389, 278, 556, 444, 667, 500, 444, 389, 348, 220, 348, 570,
];

fn estimate_bytes_width(bytes: &[u8], font: PdfFont, font_size: f32) -> f32 {
    if font == PdfFont::Courier {
        return bytes.len() as f32 * font_size * 0.60;
    }
    let table = match font {
        PdfFont::TimesRoman => Some(&TIMES_ROMAN_WIDTHS),
        PdfFont::TimesBold => Some(&TIMES_BOLD_WIDTHS),
        PdfFont::TimesItalic => Some(&TIMES_ITALIC_WIDTHS),
        PdfFont::TimesBoldItalic => Some(&TIMES_BOLD_ITALIC_WIDTHS),
        PdfFont::Courier | PdfFont::Symbol => None,
    };
    let mut sum = 0.0f32;
    let avg = font.avg_char_factor();
    for &b in bytes {
        let w_1000 = if let Some(tbl) = table
            && (32..=126).contains(&b)
        {
            tbl[(b - 32) as usize] as f32
        } else {
            match b {
                0x85 => 1000.0, // …
                0x91 | 0x92 => 333.0,
                0x93 | 0x94 => 444.0,
                0x95 => 350.0, // •
                0x96 => 500.0, // –
                0x97 => 1000.0, // —
                _ => avg * 1000.0,
            }
        };
        sum += (w_1000 / 1000.0) * font_size;
    }
    sum
}

fn escape_pdf_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for &b in bytes {
        match b {
            b'(' => out.extend_from_slice(b"\\("),
            b')' => out.extend_from_slice(b"\\)"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            _ => out.push(b),
        }
    }
    out
}

fn unicode_to_winansi_byte(ch: char) -> Option<u8> {
    if (' '..='~').contains(&ch) {
        return Some(ch as u8);
    }
    match ch {
        '€' => Some(0x80),
        '…' => Some(0x85),
        '†' => Some(0x86),
        '‡' => Some(0x87),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' => Some(0x97),
        'š' => Some(0x9A),
        'ž' => Some(0x9E),
        '\u{00A0}'..='\u{00FF}' => Some(ch as u8),
        _ => None,
    }
}

fn unicode_to_symbol_byte(ch: char) -> Option<u8> {
    match ch {
        'α' => Some(0x61),
        'β' => Some(0x62),
        'χ' => Some(0x63),
        'δ' => Some(0x64),
        'ε' => Some(0x65),
        'φ' => Some(0x66),
        'γ' => Some(0x67),
        'η' => Some(0x68),
        'ι' => Some(0x69),
        'ϑ' => Some(0x4A),
        'κ' => Some(0x6B),
        'λ' => Some(0x6C),
        'μ' => Some(0x6D),
        'ν' => Some(0x6E),
        'π' => Some(0x70),
        'θ' => Some(0x71),
        'ρ' | 'ϱ' => Some(0x72),
        'σ' => Some(0x73),
        'τ' => Some(0x74),
        'υ' => Some(0x75),
        'ϖ' => Some(0x76),
        'ω' => Some(0x77),
        'ξ' => Some(0x78),
        'ψ' => Some(0x79),
        'ζ' => Some(0x7A),
        'ς' => Some(0x56),
        'Γ' => Some(0x47),
        'Δ' => Some(0x44),
        'Θ' => Some(0x51),
        'Λ' => Some(0x4C),
        'Ξ' => Some(0x58),
        'Π' => Some(0x50),
        'Σ' => Some(0x53),
        'Υ' => Some(0xA1),
        'Φ' => Some(0x46),
        'Ψ' => Some(0x59),
        'Ω' => Some(0x57),
        '∀' => Some(0x22),
        '∃' => Some(0x24),
        '∋' => Some(0x27),
        '∗' => Some(0x2A),
        '−' => Some(0x2D),
        '≅' => Some(0x40),
        '⊥' => Some(0x5E),
        '′' => Some(0xA2),
        '≤' => Some(0xA3),
        '∞' => Some(0xA5),
        '↔' => Some(0xAB),
        '←' => Some(0xAC),
        '↑' => Some(0xAD),
        '→' => Some(0xAE),
        '↓' => Some(0xAF),
        '≥' => Some(0xB3),
        '∝' => Some(0xB5),
        '∂' => Some(0xB6),
        '≠' => Some(0xB9),
        '≡' => Some(0xBA),
        '≈' => Some(0xBB),
        'ℵ' => Some(0xC0),
        'ℑ' => Some(0xC1),
        'ℜ' => Some(0xC2),
        '℘' => Some(0xC3),
        '⊗' => Some(0xC4),
        '⊕' => Some(0xC5),
        '∅' => Some(0xC6),
        '∩' => Some(0xC7),
        '∪' => Some(0xC8),
        '⊃' => Some(0xC9),
        '⊇' => Some(0xCA),
        '⊂' => Some(0xCC),
        '⊆' => Some(0xCD),
        '∈' => Some(0xCE),
        '∉' => Some(0xCF),
        '∠' => Some(0xD0),
        '∇' => Some(0xD1),
        '∏' => Some(0xD5),
        '√' => Some(0xD6),
        '⋅' => Some(0xD7),
        '∧' => Some(0xD9),
        '∨' => Some(0xDA),
        '⇔' => Some(0xDB),
        '⇐' => Some(0xDC),
        '⇒' => Some(0xDE),
        '⟨' => Some(0xE1),
        '∑' => Some(0xE5),
        '⟩' => Some(0xF1),
        '∫' => Some(0xF2),
        _ => None,
    }
}

fn unicode_ascii_fallback(ch: char) -> &'static str {
    match ch {
        'ℝ' => "R",
        'ℕ' => "N",
        'ℤ' => "Z",
        'ℚ' => "Q",
        'ℂ' => "C",
        'ℙ' => "P",
        '𝔼' => "E",
        '𝔽' => "F",
        'ℍ' => "H",
        'ℒ' => "L",
        'ℱ' => "F",
        'ℋ' => "H",
        'ℬ' => "B",
        'ℰ' => "E",
        'ℐ' => "I",
        'ℳ' => "M",
        'ℛ' => "R",
        'ℓ' => "l",
        'ℏ' => "h",
        '⁰' => "^0",
        '⁴' => "^4",
        '⁵' => "^5",
        '⁶' => "^6",
        '⁷' => "^7",
        '⁸' => "^8",
        '⁹' => "^9",
        '⁺' => "^+",
        '⁻' => "^-",
        'ⁿ' => "^n",
        '₀' => "0",
        '₁' => "1",
        '₂' => "2",
        '₃' => "3",
        '₄' => "4",
        '₅' => "5",
        '₆' => "6",
        '₇' => "7",
        '₈' => "8",
        '₉' => "9",
        'ᵢ' => "i",
        'ⱼ' => "j",
        'ₖ' => "k",
        'ₓ' => "x",
        '□' => "[]",
        '↘' | '↗' => "->",
        '↙' | '↖' => "<-",
        '↦' => "|->",
        '‖' => "||",
        '∼' | '≃' => "~",
        '≪' => "<<",
        '≫' => ">>",
        '∖' => "\\",
        '⋯' => "...",
        '⋮' | '⋱' => "...",
        '∘' => "o",
        '⋆' => "*",
        '∓' => "-/+",
        _ => " ",
    }
}

#[allow(clippy::too_many_arguments)]
fn render_block_into_pdf(
    pdf: &mut PdfDocBuilder,
    project_dir: &Path,
    block: &DocBlock,
    style: &DocStyle,
    x: f32,
    w: f32,
    force_italic: bool,
    centered: bool,
    compact_parent: bool,
) {
    let body_fs = style.base_font_size;
    let body_lh = body_fs * 1.24;
    let black = rgb_u32_to_pdf(style.text_color);
    let sec_col = rgb_u32_to_pdf(style.section_color);
    let lnk_col = if style.hidelinks {
        black
    } else {
        rgb_u32_to_pdf(style.link_color)
    };
    let underline_links = !style.hidelinks && !style.colorlinks;

    match block {
        DocBlock::TitleBlock {
            title,
            author,
            date,
        } => {
            pdf.ensure_space(48.0);
            let title_atoms =
                spans_to_atoms(title, 18.0, (0.0, 0.0, 0.0), false, true, style.hidelinks);
            for line in wrap_atoms(&title_atoms, w) {
                pdf.ensure_space(22.0);
                let lw = runs_width(&line);
                let lx = x + ((w - lw) / 2.0).max(0.0);
                pdf.draw_styled_runs(lx, pdf.y - 16.0, &line);
                pdf.y -= 22.0;
            }
            if let Some(a) = author {
                let a_atoms =
                    spans_to_atoms(a, 11.5, (0.15, 0.16, 0.18), false, false, style.hidelinks);
                for line in wrap_atoms(&a_atoms, w) {
                    pdf.ensure_space(16.0);
                    let lw = runs_width(&line);
                    let lx = x + ((w - lw) / 2.0).max(0.0);
                    pdf.draw_styled_runs(lx, pdf.y - 12.0, &line);
                    pdf.y -= 15.0;
                }
            }
            if let Some(d) = date {
                let d_atoms =
                    spans_to_atoms(d, 10.5, (0.35, 0.36, 0.40), false, false, style.hidelinks);
                for line in wrap_atoms(&d_atoms, w) {
                    pdf.ensure_space(15.0);
                    let lw = runs_width(&line);
                    let lx = x + ((w - lw) / 2.0).max(0.0);
                    pdf.draw_styled_runs(lx, pdf.y - 11.0, &line);
                    pdf.y -= 14.0;
                }
            }
            pdf.y -= 8.0;
        }
        DocBlock::Centered(inner) => {
            for b in inner {
                render_block_into_pdf(pdf, project_dir, b, style, x, w, force_italic, true, false);
            }
            pdf.y -= 2.0;
        }
        DocBlock::Abstract(inner) => {
            pdf.ensure_space(36.0);
            let hdr = encode_text_runs(
                "Abstract",
                PdfFont::TimesBold,
                body_fs,
                black,
                false,
                false,
                false,
                false,
                None,
            );
            let hw = runs_width(&hdr);
            pdf.draw_styled_runs(x + ((w - hw) / 2.0).max(0.0), pdf.y - 12.0, &hdr);
            pdf.y -= 16.0;
            let inset = 22.0f32.min(w * 0.12);
            for b in inner {
                render_block_into_pdf(
                    pdf,
                    project_dir,
                    b,
                    style,
                    x + inset,
                    (w - 2.0 * inset).max(60.0),
                    false,
                    false,
                    false,
                );
            }
            pdf.y -= 5.0;
        }
        DocBlock::Heading {
            spans,
            number,
            level,
            ..
        } => {
            let (fs, lh, gap_before) = match *level {
                0 => (body_fs * 1.6, body_fs * 1.9, 7.0),
                1 => (
                    body_fs * 1.18,
                    body_fs * 1.35,
                    style.section_before_pt.unwrap_or(4.5),
                ),
                2 => (body_fs * 1.08, body_fs * 1.28, 3.5),
                _ => (body_fs * 1.02, body_fs * 1.22, 2.5),
            };
            let has_rule = style.section_has_rule && *level == 1;
            let rule_extra = if has_rule { 6.0 } else { 2.5 };
            pdf.ensure_space(lh + gap_before + rule_extra + 14.0);
            pdf.y -= gap_before;

            let mut full_spans = Vec::new();
            if let Some(n) = number {
                full_spans.push(InlineSpan::Bold(format!("{n}  ")));
            }
            full_spans.extend(spans.iter().cloned());
            let atoms = spans_to_atoms_styled(
                &full_spans,
                fs,
                sec_col,
                false,
                true,
                lnk_col,
                underline_links,
            );
            for line in wrap_atoms(&atoms, w) {
                pdf.ensure_space(lh);
                pdf.draw_styled_runs(x, pdf.y - fs, &line);
                pdf.y -= lh;
            }
            if has_rule {
                let rule_y = pdf.y + (lh - fs) - 2.0;
                pdf.draw_line(
                    x,
                    rule_y,
                    x + w,
                    rule_y,
                    0.55,
                    sec_col.0,
                    sec_col.1,
                    sec_col.2,
                );
                pdf.y -= style.section_after_pt.unwrap_or(3.8);
            } else {
                pdf.y -= style.section_after_pt.unwrap_or(2.5);
            }
        }
        DocBlock::Paragraph(spans) => {
            let atoms = spans_to_atoms_styled(
                spans,
                body_fs,
                black,
                force_italic,
                false,
                lnk_col,
                underline_links,
            );
            for line in wrap_atoms(&atoms, w) {
                let line_max_fs = line
                    .iter()
                    .map(|r| r.font_size)
                    .fold(body_fs * 0.85, f32::max);
                let line_h = line_max_fs * 1.24;
                pdf.ensure_space(line_h);
                let lw = runs_width(&line);
                let draw_x = if centered {
                    x + ((w - lw) / 2.0).max(0.0)
                } else {
                    x
                };
                pdf.draw_styled_runs(draw_x, pdf.y - line_max_fs, &line);
                pdf.y -= line_h;
            }
            pdf.y -= if compact_parent {
                1.0
            } else {
                style.parskip_pt.unwrap_or(3.5)
            };
        }
        DocBlock::SplitRow { left, right } => {
            let left_atoms = spans_to_atoms_styled(
                left,
                body_fs,
                black,
                force_italic,
                false,
                lnk_col,
                underline_links,
            );
            let right_atoms = spans_to_atoms_styled(
                right,
                body_fs,
                black,
                force_italic,
                false,
                lnk_col,
                underline_links,
            );
            let right_lines = wrap_atoms(&right_atoms, (w * 0.45).max(60.0));
            let right_w = right_lines
                .first()
                .map(|r| runs_width(r))
                .unwrap_or(0.0);
            let left_max_w = (w - right_w - 8.0).max(w * 0.45);
            let left_lines = wrap_atoms(&left_atoms, left_max_w);
            let row_fs = left_lines
                .first()
                .into_iter()
                .chain(right_lines.first())
                .flatten()
                .map(|r| r.font_size)
                .fold(body_fs * 0.9, f32::max);
            let line_h = row_fs * 1.24;
            pdf.ensure_space(line_h);
            if let Some(first_left) = left_lines.first() {
                pdf.draw_styled_runs(x, pdf.y - row_fs, first_left);
            }
            if let Some(first_right) = right_lines.first() {
                let rw = runs_width(first_right);
                pdf.draw_styled_runs(x + (w - rw).max(0.0), pdf.y - row_fs, first_right);
            }
            pdf.y -= line_h;
            for extra in left_lines.iter().skip(1) {
                let e_fs = extra.iter().map(|r| r.font_size).fold(body_fs * 0.85, f32::max);
                let e_lh = e_fs * 1.24;
                pdf.ensure_space(e_lh);
                pdf.draw_styled_runs(x, pdf.y - e_fs, extra);
                pdf.y -= e_lh;
            }
            pdf.y -= 0.5;
        }
        DocBlock::DisplayMath { lines, number } => {
            pdf.y -= 2.0;
            for (idx, line) in lines.iter().enumerate() {
                pdf.ensure_space(16.0);
                let runs = encode_text_runs(
                    line,
                    PdfFont::TimesItalic,
                    body_fs * 1.05,
                    (0.0, 0.0, 0.0),
                    false,
                    false,
                    false,
                    false,
                    None,
                );
                let rw = runs_width(&runs);
                let lx = x + ((w - rw) / 2.0).max(0.0);
                let baseline = pdf.y - 11.5;
                pdf.draw_styled_runs(lx, baseline, &runs);

                if idx == lines.len() / 2
                    && let Some(num) = number
                {
                    let num_runs = encode_text_runs(
                        &format!("({num})"),
                        PdfFont::TimesRoman,
                        body_fs,
                        (0.35, 0.35, 0.38),
                        false,
                        false,
                        false,
                        false,
                        None,
                    );
                    let nw = runs_width(&num_runs);
                    pdf.draw_styled_runs(x + w - nw, baseline, &num_runs);
                }
                pdf.y -= 15.0;
            }
            pdf.y -= 3.0;
        }
        DocBlock::List {
            bullet,
            compact,
            indent_pt,
            items,
            ..
        } => {
            for (idx, item) in items.iter().enumerate() {
                pdf.ensure_space(body_lh);
                let text_offset = if item.label.is_none() && *bullet == ListBullet::None {
                    *indent_pt
                } else if *bullet == ListBullet::Dash || *bullet == ListBullet::Bullet {
                    15.0
                } else {
                    18.0
                };
                let bullet_x = x + 4.0;
                let text_x = x + text_offset;
                let item_w = (w - text_offset).max(40.0);
                let marker_y = pdf.y - body_fs;

                if let Some(lbl) = &item.label {
                    let lbl_runs = encode_text_runs(
                        &spans_plain_text(lbl),
                        PdfFont::TimesBold,
                        body_fs,
                        black,
                        false,
                        false,
                        false,
                        false,
                        None,
                    );
                    pdf.draw_styled_runs(bullet_x, marker_y, &lbl_runs);
                } else {
                    let marker_opt = match bullet {
                        ListBullet::None => None,
                        ListBullet::Bullet => Some("•".to_string()),
                        ListBullet::Dash => Some("–".to_string()),
                        ListBullet::Asterisk => Some("*".to_string()),
                        ListBullet::Numbered => Some(format!("{}.", idx + 1)),
                        ListBullet::Custom(s) => Some(s.clone()),
                    };
                    if let Some(marker) = marker_opt {
                        let m_runs = encode_text_runs(
                            &marker,
                            PdfFont::TimesRoman,
                            body_fs,
                            black,
                            false,
                            false,
                            false,
                            false,
                            None,
                        );
                        pdf.draw_styled_runs(bullet_x, marker_y, &m_runs);
                    }
                }

                if item.blocks.is_empty() {
                    pdf.y -= body_lh;
                } else {
                    for b in &item.blocks {
                        render_block_into_pdf(
                            pdf,
                            project_dir,
                            b,
                            style,
                            text_x,
                            item_w,
                            force_italic,
                            false,
                            *compact,
                        );
                    }
                }
            }
            if !*compact {
                pdf.y -= 2.0;
            }
        }
        DocBlock::Quote(inner) => {
            let start_y = pdf.y;
            let start_page_count = pdf.pages.len();
            let q_x = x + 14.0;
            let q_w = (w - 22.0).max(40.0);
            for b in inner {
                render_block_into_pdf(pdf, project_dir, b, style, q_x, q_w, true, false, false);
            }
            if pdf.pages.len() == start_page_count && pdf.y < start_y {
                pdf.draw_line(
                    x + 6.0,
                    start_y - 2.0,
                    x + 6.0,
                    pdf.y + 4.0,
                    1.5,
                    0.72,
                    0.74,
                    0.77,
                );
            }
            pdf.y -= 3.0;
        }
        DocBlock::Verbatim(raw) => {
            let code_fs = (body_fs * 0.88).max(8.0);
            let code_lh = code_fs * 1.32;
            let raw_lines: Vec<&str> = raw.lines().collect();
            let line_count = raw_lines.len().max(1);
            let box_h = line_count as f32 * code_lh + 10.0;
            if box_h < pdf.page_h - style.margin_top - style.margin_bottom {
                pdf.ensure_space(box_h);
            }
            let top_y = pdf.y;
            let start_page = pdf.pages.len();
            if pdf.y - box_h >= style.margin_bottom {
                pdf.draw_rect_fill(x, top_y - box_h, w, box_h, 0.95, 0.96, 0.97);
            }
            pdf.y -= 5.0;
            for line in raw_lines {
                pdf.ensure_space(code_lh);
                let runs = encode_text_runs(
                    line,
                    PdfFont::Courier,
                    code_fs,
                    (0.10, 0.10, 0.12),
                    false,
                    false,
                    false,
                    false,
                    None,
                );
                pdf.draw_styled_runs(x + 6.0, pdf.y - code_fs, &runs);
                pdf.y -= code_lh;
            }
            if pdf.pages.len() == start_page {
                pdf.y = (top_y - box_h).min(pdf.y);
            }
            pdf.y -= 5.0;
        }
        DocBlock::Theorem {
            kind,
            number,
            title,
            italic_body,
            qed,
            blocks,
        } => {
            pdf.ensure_space(28.0);
            let mut header = kind.clone();
            if let Some(n) = number {
                header.push_str(&format!(" {n}"));
            }
            if let Some(t) = title
                && !t.is_empty()
            {
                header.push_str(&format!(" ({t})"));
            }
            header.push('.');
            let hdr_runs = encode_text_runs(
                &header,
                PdfFont::TimesBold,
                body_fs,
                (0.0, 0.0, 0.0),
                false,
                false,
                false,
                false,
                None,
            );
            pdf.draw_styled_runs(x + 8.0, pdf.y - body_fs, &hdr_runs);
            pdf.y -= body_lh;

            for b in blocks {
                render_block_into_pdf(
                    pdf,
                    project_dir,
                    b,
                    style,
                    x + 8.0,
                    (w - 12.0).max(40.0),
                    *italic_body,
                    false,
                    false,
                );
            }
            if *qed {
                pdf.ensure_space(14.0);
                let qed_runs = encode_text_runs(
                    "[]",
                    PdfFont::TimesRoman,
                    9.5,
                    black,
                    false,
                    false,
                    false,
                    false,
                    None,
                );
                let qw = runs_width(&qed_runs);
                pdf.draw_styled_runs(x + w - qw, pdf.y - 9.0, &qed_runs);
                pdf.y -= 12.0;
            }
            pdf.y -= 3.0;
        }
        DocBlock::Table {
            rows,
            col_alignments,
            has_vertical_borders,
            spread_fill,
        } => {
            render_table_into_pdf(
                pdf,
                rows,
                col_alignments,
                *has_vertical_borders,
                *spread_fill,
                style,
                x,
                w,
            );
        }
        DocBlock::Caption { label, spans } => {
            let mut full = vec![InlineSpan::Bold(format!("{label}: "))];
            full.extend(spans.iter().cloned());
            let atoms = spans_to_atoms(
                &full,
                body_fs * 0.9,
                (0.3, 0.32, 0.36),
                false,
                false,
                style.hidelinks,
            );
            for line in wrap_atoms(&atoms, w) {
                pdf.ensure_space(13.0);
                let lw = runs_width(&line);
                pdf.draw_styled_runs(x + ((w - lw) / 2.0).max(0.0), pdf.y - 9.5, &line);
                pdf.y -= 13.0;
            }
            pdf.y -= 3.0;
        }
        DocBlock::Rule => {
            pdf.ensure_space(10.0);
            pdf.draw_line(x, pdf.y - 4.0, x + w, pdf.y - 4.0, 0.75, 0.65, 0.67, 0.70);
            pdf.y -= 10.0;
        }
        DocBlock::VSpace(pt) => {
            pdf.y -= (pt * 0.75).clamp(0.0, 36.0);
        }
        DocBlock::PageBreak => {
            pdf.new_page();
        }
        DocBlock::MultiCols { cols, blocks } => {
            let col_count = (*cols).max(1);
            let gap = 16.0f32;
            let col_w = ((w - gap * (col_count as f32 - 1.0)) / col_count as f32).max(60.0);
            let split = blocks.len().div_ceil(col_count);
            let start_y = pdf.y;
            let mut min_y = start_y;
            let mut max_page = pdf.pages.len();

            for c_idx in 0..col_count {
                let slice_start = c_idx * split;
                if slice_start >= blocks.len() {
                    break;
                }
                let slice_end = (slice_start + split).min(blocks.len());
                if c_idx > 0 && pdf.pages.len() == max_page {
                    pdf.y = start_y;
                }
                let col_x = x + c_idx as f32 * (col_w + gap);
                for b in &blocks[slice_start..slice_end] {
                    render_block_into_pdf(
                        pdf,
                        project_dir,
                        b,
                        style,
                        col_x,
                        col_w,
                        force_italic,
                        false,
                        false,
                    );
                }
                if pdf.pages.len() > max_page {
                    max_page = pdf.pages.len();
                    min_y = pdf.y;
                } else {
                    min_y = min_y.min(pdf.y);
                }
            }
            pdf.y = min_y - 4.0;
        }
        DocBlock::MinipageRow(cols) => {
            let col_count = cols.len().max(1);
            let gap = 12.0f32;
            let col_w = ((w - gap * (col_count as f32 - 1.0)) / col_count as f32).max(60.0);
            let start_y = pdf.y;
            let mut min_y = start_y;
            let start_page = pdf.pages.len();

            for (c_idx, col_blocks) in cols.iter().enumerate() {
                if pdf.pages.len() == start_page {
                    pdf.y = start_y;
                }
                let col_x = x + c_idx as f32 * (col_w + gap);
                for b in col_blocks {
                    render_block_into_pdf(
                        pdf,
                        project_dir,
                        b,
                        style,
                        col_x,
                        col_w,
                        force_italic,
                        false,
                        false,
                    );
                }
                if pdf.pages.len() == start_page {
                    min_y = min_y.min(pdf.y);
                } else {
                    min_y = pdf.y;
                }
            }
            pdf.y = min_y - 4.0;
        }
        DocBlock::Image { path } => {
            let full = project_dir.join(path);
            if let Some((img_name, iw, ih)) = pdf.add_image(&full) {
                let max_w = w.min(260.0);
                let max_h = 200.0f32;
                let ratio = (max_w / iw as f32).min(max_h / ih as f32).min(1.0);
                let draw_w = iw as f32 * ratio;
                let draw_h = ih as f32 * ratio;
                pdf.ensure_space(draw_h + 10.0);
                let draw_x = x + ((w - draw_w) / 2.0).max(0.0);
                let draw_y = pdf.y - draw_h;
                pdf.push_cmd(&format!(
                    "q {draw_w:.2} 0 0 {draw_h:.2} {draw_x:.2} {draw_y:.2} cm /{img_name} Do Q"
                ));
                pdf.y -= draw_h + 8.0;
            } else {
                pdf.ensure_space(16.0);
                let runs = encode_text_runs(
                    &format!("[Image: {path}]"),
                    PdfFont::TimesItalic,
                    body_fs * 0.92,
                    (0.4, 0.4, 0.45),
                    false,
                    false,
                    false,
                    false,
                    None,
                );
                pdf.draw_styled_runs(x, pdf.y - 10.0, &runs);
                pdf.y -= 16.0;
            }
        }
        DocBlock::TikzCd { rows, arrows, .. } => {
            if rows.is_empty() {
                return;
            }
            let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
            let col_w = w / max_cols as f32;
            pdf.y -= 4.0;
            for (r_i, row) in rows.iter().enumerate() {
                pdf.ensure_space(16.0);
                for c_i in 0..max_cols {
                    let node_txt = row.get(c_i).map(String::as_str).unwrap_or("");
                    let cell_arrows: Vec<String> = arrows
                        .iter()
                        .filter(|(ar, ac, _, _)| *ar == r_i && *ac == c_i)
                        .map(|(_, _, dir, lbl)| {
                            let g = match dir.trim() {
                                "r" | "rr" => "→",
                                "l" | "ll" => "←",
                                "d" | "dd" => "↓",
                                "u" | "uu" => "↑",
                                _ => "→",
                            };
                            if lbl.is_empty() {
                                g.to_string()
                            } else {
                                format!("{g}{lbl}")
                            }
                        })
                        .collect();
                    let text = if cell_arrows.is_empty() {
                        node_txt.to_string()
                    } else if node_txt.is_empty() {
                        cell_arrows.join(" ")
                    } else {
                        format!("{node_txt} {}", cell_arrows.join(" "))
                    };
                    let runs = encode_text_runs(
                        &text,
                        PdfFont::TimesItalic,
                        body_fs * 0.92,
                        black,
                        false,
                        false,
                        false,
                        false,
                        None,
                    );
                    let rw = runs_width(&runs);
                    let cell_x = x + c_i as f32 * col_w + ((col_w - rw) / 2.0).max(0.0);
                    pdf.draw_styled_runs(cell_x, pdf.y - 10.0, &runs);
                }
                pdf.y -= 15.0;
            }
            pdf.y -= 4.0;
        }
        DocBlock::Diagram {
            kind,
            title,
            labels,
        } => {
            let box_h = 26.0
                + if title.is_some() { 14.0 } else { 0.0 }
                + labels.len() as f32 * 12.0;
            pdf.ensure_space(box_h + 6.0);
            let y_top = pdf.y;
            pdf.draw_rect_fill(x, y_top - box_h, w, box_h, 0.965, 0.969, 0.976);
            pdf.y -= 12.0;
            let hdr_runs = encode_text_runs(
                &kind.to_uppercase(),
                PdfFont::TimesBold,
                (body_fs * 0.78).max(7.0),
                (0.28, 0.33, 0.40),
                false,
                false,
                false,
                false,
                None,
            );
            pdf.draw_styled_runs(x + 8.0, pdf.y, &hdr_runs);
            if let Some(t) = title {
                pdf.y -= 13.0;
                let t_runs = encode_text_runs(
                    t,
                    PdfFont::TimesBold,
                    body_fs * 0.94,
                    black,
                    false,
                    false,
                    false,
                    false,
                    None,
                );
                pdf.draw_styled_runs(x + 8.0, pdf.y, &t_runs);
            }
            for lbl in labels {
                pdf.y -= 12.0;
                let l_runs = encode_text_runs(
                    lbl,
                    PdfFont::Courier,
                    (body_fs * 0.80).max(7.0),
                    (0.32, 0.35, 0.40),
                    false,
                    false,
                    false,
                    false,
                    None,
                );
                pdf.draw_styled_runs(x + 8.0, pdf.y, &l_runs);
            }
            pdf.y = y_top - box_h - 6.0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_table_into_pdf(
    pdf: &mut PdfDocBuilder,
    rows: &[TableRow],
    col_alignments: &[ColAlign],
    has_vertical_borders: bool,
    spread_fill: bool,
    style: &DocStyle,
    x: f32,
    w: f32,
) {
    if rows.is_empty() {
        return;
    }
    let col_count = rows
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or(1)
        .max(col_alignments.len())
        .max(1);

    if spread_fill && !has_vertical_borders && col_count == 2 {
        let fs = style.base_font_size;
        for row in rows {
            let left_spans = row.cells.first().map(Vec::as_slice).unwrap_or(&[]);
            let right_spans = row.cells.get(1).map(Vec::as_slice).unwrap_or(&[]);

            let right_atoms =
                spans_to_atoms(right_spans, fs, (0.04, 0.04, 0.05), false, false, style.hidelinks);
            let right_lines = wrap_atoms(&right_atoms, w * 0.48);
            let right_first = right_lines.first().cloned().unwrap_or_default();
            let right_w = runs_width(&right_first);

            let left_max_w = (w - right_w - 10.0).max(w * 0.45);
            let left_atoms =
                spans_to_atoms(left_spans, fs, (0.04, 0.04, 0.05), false, false, style.hidelinks);
            let left_lines = wrap_atoms(&left_atoms, left_max_w);

            let row_lines = left_lines.len().max(right_lines.len()).max(1);
            let max_fs_in_row = left_lines
                .iter()
                .chain(right_lines.iter())
                .flatten()
                .map(|r| r.font_size)
                .fold(fs * 0.85, f32::max);
            let lh = max_fs_in_row * 1.18;
            pdf.ensure_space(row_lines as f32 * lh);

            for l_i in 0..row_lines {
                let baseline_y = pdf.y - max_fs_in_row;
                if let Some(l_runs) = left_lines.get(l_i) {
                    pdf.draw_styled_runs(x, baseline_y, l_runs);
                }
                if let Some(r_runs) = right_lines.get(l_i) {
                    let rw = runs_width(r_runs);
                    pdf.draw_styled_runs(x + w - rw, baseline_y, r_runs);
                }
                pdf.y -= lh;
            }
        }
        pdf.y -= 1.0;
        return;
    }

    let col_w = w / col_count as f32;
    let fs = (style.base_font_size * 0.92).max(8.5);
    let lh = fs * 1.32;

    pdf.y -= 4.0;
    for (r_i, row) in rows.iter().enumerate() {
        let mut cell_wrapped: Vec<Vec<Vec<StyledRun>>> = Vec::with_capacity(col_count);
        let mut max_lines = 1usize;
        for c_i in 0..col_count {
            let spans = row.cells.get(c_i).map(Vec::as_slice).unwrap_or(&[]);
            let atoms =
                spans_to_atoms(spans, fs, (0.05, 0.05, 0.08), false, false, style.hidelinks);
            let wrapped = wrap_atoms(&atoms, (col_w - 8.0).max(20.0));
            max_lines = max_lines.max(wrapped.len());
            cell_wrapped.push(wrapped);
        }
        let row_h = max_lines as f32 * lh + 6.0;
        pdf.ensure_space(row_h);

        let top_y = pdf.y;
        let bot_y = top_y - row_h;

        if row.top_rule || (r_i == 0 && has_vertical_borders) {
            pdf.draw_line(x, top_y, x + w, top_y, 0.65, 0.1, 0.1, 0.1);
        }
        if row.bottom_rule {
            pdf.draw_line(x, bot_y, x + w, bot_y, 0.65, 0.1, 0.1, 0.1);
        }
        if has_vertical_borders {
            for c_i in 0..=col_count {
                let vx = x + c_i as f32 * col_w;
                pdf.draw_line(vx, top_y, vx, bot_y, 0.65, 0.1, 0.1, 0.1);
            }
        }

        for (c_i, lines) in cell_wrapped.iter().enumerate() {
            let align = col_alignments
                .get(c_i)
                .copied()
                .unwrap_or(ColAlign::Center);
            let cell_x = x + c_i as f32 * col_w;
            for (l_i, line_runs) in lines.iter().enumerate() {
                let lw = runs_width(line_runs);
                let draw_x = match align {
                    ColAlign::Left => cell_x + 4.0,
                    ColAlign::Center => cell_x + ((col_w - lw) / 2.0).max(4.0),
                    ColAlign::Right => (cell_x + col_w - 4.0 - lw).max(cell_x + 4.0),
                };
                let baseline_y = top_y - 4.0 - fs - l_i as f32 * lh;
                pdf.draw_styled_runs(draw_x, baseline_y, line_runs);
            }
        }

        pdf.y = bot_y;
    }
    pdf.y -= 5.0;
}

#[cfg(test)]
pub fn generate_builtin_pdf_bytes(project_dir: &Path, source: &str) -> Vec<u8> {
    generate_builtin_pdf_bytes_with_page_size(project_dir, source, PageSize::Letter)
}

pub fn generate_builtin_pdf_bytes_with_page_size(
    project_dir: &Path,
    source: &str,
    page_size: PageSize,
) -> Vec<u8> {
    let doc = parse_document(source);
    let mut builder = PdfDocBuilder::new(&doc.style, page_size);
    let (page_w, _) = page_size.dimensions_pt();
    let content_w = (page_w - doc.style.margin_left - doc.style.margin_right).max(120.0);
    for block in &doc.blocks {
        render_block_into_pdf(
            &mut builder,
            project_dir,
            block,
            &doc.style,
            doc.style.margin_left,
            content_w,
            false,
            false,
            false,
        );
    }
    builder.finalize_bytes()
}

fn command_exists(cmd: &str) -> bool {
    crate::latex::packages::hidden_command(cmd)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn export_project_pdf(
    project_dir: &Path,
    main_file: &str,
    source: &str,
    engine: TexEngine,
    page_size: PageSize,
    output_pdf_path: &Path,
) -> Result<String> {
    if let Some(parent) = output_pdf_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating directory {}", parent.display()))?;
    }

    if command_exists(engine.command_name()) {
        let build_dir = project_dir.join("build");
        let _ = fs::create_dir_all(&build_dir);
        let cache_root = crate::latex::packages::package_cache_dir();
        let texinputs = crate::latex::packages::build_texinputs_env(
            &cache_root,
            std::env::var("TEXINPUTS").ok().as_deref(),
        );
        let output = crate::latex::packages::hidden_command(engine.command_name())
            .current_dir(project_dir)
            .env("TEXINPUTS", texinputs)
            .arg("-interaction=nonstopmode")
            .arg("-output-directory=build")
            .arg(main_file)
            .output();

        if let Ok(out) = output
            && out.status.success()
        {
            let stem = Path::new(main_file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("main");
            let built_pdf = build_dir.join(format!("{stem}.pdf"));
            if built_pdf.exists() {
                fs::copy(&built_pdf, output_pdf_path)
                    .with_context(|| format!("copying PDF to {}", output_pdf_path.display()))?;
                return Ok(format!("Downloaded PDF ({})", engine.label()));
            }
        }
    }

    let pdf_bytes = generate_builtin_pdf_bytes_with_page_size(project_dir, source, page_size);
    fs::write(output_pdf_path, &pdf_bytes)
        .with_context(|| format!("writing PDF to {}", output_pdf_path.display()))?;
    Ok("Downloaded PDF".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::storage::EXAMPLE_MAIN_TEX;

    const SAMPLE_RESUME_TEX: &str = r#"\documentclass[letterpaper,10pt]{article}

\usepackage{latexsym}
\usepackage[empty]{fullpage}
\usepackage{titlesec}
\usepackage{enumitem}
\usepackage[hidelinks]{hyperref}
\usepackage{fancyhdr}
\usepackage{tabularx}
\usepackage{fontawesome5}
\usepackage[margin=0.4in]{geometry}

\pagestyle{fancy}
\fancyhf{}
\renewcommand{\headrulewidth}{0pt}
\renewcommand{\footrulewidth}{0pt}
\pagenumbering{gobble}
\setlength{\parindent}{0pt}
\raggedright
\raggedbottom

\titleformat{\section}{
  \vspace{-8pt}\scshape\raggedright\large\bfseries
}{}{0em}{}[\titlerule \vspace{-5pt}]

\newcommand{\resumeItem}[1]{
\item\small{#1 \vspace{0pt}}
}

\newcommand{\resumeSubheading}[4]{
  \vspace{-2pt}
\item
  \begin{tabular*}{0.97\textwidth}[t]{l@{\extracolsep{\fill}}r}
    \textbf{#1} & #2 \\
    \textit{\small #3} & \textit{\small #4} \\
  \end{tabular*}\vspace{4pt}
}

\begin{document}

\begin{center}
  {\Huge \scshape Satwik Kumar Panda} \\ \vspace{4pt}
  \small
  Bhubaneswar, Odisha, India \quad $|$ \quad
  +91 80184 36916 \quad $|$ \quad
  \href{mailto:satwikkumarpanda@gmail.com}{satwikkumarpanda@gmail.com} \quad $|$ \quad
  \href{https://github.com/SatwikPanda}{GitHub} \quad $|$ \quad
  \href{https://www.linkedin.com/in/satwik-kumar-panda-4622b2287/}{LinkedIn} \quad
\end{center}

\section{Professional Summary}
Full Stack Developer with a strong specialization in frontend engineering, focused on building immersive and high-performance web experiences using \textbf{Three.js} and \textbf{GSAP}. Experienced in developing scalable end-to-end applications with emphasis on animation systems, interactive UI, and performance optimization. Strong foundation in software engineering, rapid prototyping, and production-grade deployments.

\section{Skills}
\small{
  \textbf{Programming Languages:} C, C++, Java, JavaScript, TypeScript \\
  \textbf{Frontend Specialization:} Three.js, GSAP, React, Next.js, WebGL, Animation Systems, Interactive UI, HTML, CSS, TailwindCSS, Framer Motion \\
  \textbf{Full Stack Development:} REST APIs, Authentication Systems, Express.js, PostgreSQL \\
  \textbf{Design Concepts:} Motion Design, Typography, Color Theory, Visual Hierarchy \\
  \textbf{Tools:} GitHub, Notion, FigJam, Docker, AWS EC2
}

\section{Experience}
\begin{itemize}[leftmargin=0.15in, label={}]

    \resumeSubheading
    {Plusone (Freelance)}{Aug 2025 -- Present}
    {Full Stack Developer (Frontend Focus)}{Remote, India}
    \begin{itemize}[leftmargin=*, noitemsep, topsep=0pt]
        \resumeItem{Led development of the complete platform with emphasis on building high-performance, interactive frontend systems.}
        \resumeItem{Engineered scalable backend using Express.js, handling authentication, APIs, and system architecture.}
        \resumeItem{Built animation-driven UI experiences using modern frontend techniques, improving engagement and usability.}
        \resumeItem{Deployed and managed production infrastructure on AWS EC2 ensuring reliability and scalability.}
    \end{itemize}
    \vspace{4pt}

    \resumeSubheading
    {Orion Tech (Founder)}{Feb 2025 -- Jun 2025}
    {Frontend-Focused Full Stack Developer}{Remote, India}
    \begin{itemize}[leftmargin=*, noitemsep, topsep=0pt]
        \resumeItem{Founded and operated a development agency specializing in visually rich, animation-heavy web experiences.}
        \resumeItem{Built and delivered multiple client projects with focus on frontend performance and interaction design.}
        \resumeItem{Implemented scalable architectures and optimized UI systems across devices and screen sizes.}
        \resumeItem{Managed full lifecycle from client acquisition to deployment and maintenance.}
    \end{itemize}
    \vspace{4pt}

    \resumeSubheading
    {Dental Clinic (Freelance)}{Oct 2024 -- Nov 2024}
    {Frontend Developer \& UI/UX Designer}{Bhubaneswar, India}
    \begin{itemize}[leftmargin=*, noitemsep, topsep=1pt]
        \resumeItem{Designed and developed a clinic management system with focus on intuitive UI and seamless workflows.}
        \resumeItem{Built responsive frontend using Next.js and Tailwind CSS with interactive components.}
        \resumeItem{Integrated backend APIs using Express.js and PostgreSQL with Docker-based deployment setup.}
        \resumeItem{Enhanced user experience using animation libraries and optimized interaction flows.}
    \end{itemize}
    \vspace{4pt}

    \resumeSubheading
    {Tech Startup (Freelance)}{Aug 2024 -- Oct 2024}
    {Frontend Developer \& UI/UX Designer}{Remote, India}
    \begin{itemize}[leftmargin=*, noitemsep, topsep=0pt]
        \resumeItem{Designed and developed frontend systems for web applications and marketing platforms.}
        \resumeItem{Built responsive landing pages with high visual fidelity and performance optimization.}
        \resumeItem{Focused on animation-driven UX and interactive components to improve engagement.}
        \resumeItem{Collaborated with stakeholders to align implementation with product goals.}
    \end{itemize}

\end{itemize}

\section{Portfolio / Selected Work}
\begin{itemize}[leftmargin=0.15in]
    \resumeItem{\textbf{Cactus Website:} Static website built using HTML and CSS.}
    \resumeItem{Designed and developed a clean, responsive layout with focus on visual hierarchy and usability.}
    \resumeItem{Implemented modern layout techniques ensuring cross-device compatibility and performance.}

    \resumeItem{\textbf{3D Model Viewer:} Responsive web application built using Next.js with Three.js integration.}
    \resumeItem{Implemented interactive 3D model rendering with dynamic texture customization for different model components.}
    \resumeItem{Enabled real-time control over lighting, materials, and scene parameters to enhance visualization and user interaction.}
\end{itemize}

\section{Education}
\begin{itemize}[leftmargin=0.15in, label={}]
    \resumeSubheading
    {Bachelor of Technology in Computer Science}{2024 -- 2028}
    {Kalinga Institute of Industrial Technology}{India}
    \resumeItem{\textbf{Relevant Coursework:} Web Development, Computer Graphics, Software Engineering.}
\end{itemize}

\section{Certifications}
\begin{itemize}[leftmargin=0.15in]
    \resumeItem{Foundations of User Experience (UX) Design — Google}
    \resumeItem{UI/UX with Figma — Udemy}
\end{itemize}

\section{Achievements}
\begin{itemize}[leftmargin=0.15in]
    \resumeItem{Selected to represent India at Enactus International Exposition; led frontend and technology execution across projects.}
\end{itemize}

\end{document}
"#;

    #[test]
    fn generates_valid_pdf_for_example_project() {
        let dir = Path::new(".");
        let bytes = generate_builtin_pdf_bytes(dir, EXAMPLE_MAIN_TEX);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/Type /Page"));
        assert!(text.contains("xref"));
        assert!(text.ends_with("%%EOF"));
    }

    #[test]
    fn generates_multipage_pdf_with_rich_constructs() {
        let mut tex = String::from(
            r#"\documentclass{article}
\title{Physics Notes}
\author{Emmy Noether}
\date{2026}
\begin{document}
\maketitle
\begin{abstract}
Conservation laws and $\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}$.
\end{abstract}
\section{Equations}
\begin{equation}
\alpha + \beta = \gamma \implies x \in \mathbb{R}
\end{equation}
\begin{itemize}
  \item \textbf{First} item with \textit{emphasis} and \texttt{code}.
  \item \underline{Second} item.
\end{itemize}
\begin{tabular}{|l|r|}
\hline
Item & Value \\
\hline
A & 42 \\
\hline
\end{tabular}
"#,
        );
        for i in 0..80 {
            tex.push_str(&format!(
                "\nParagraph {i}: Testing multi-page automatic line wrapping and pagination with $\\lambda_{i}$ and $\\frac{{1}}{{2}}$.\n"
            ));
        }
        tex.push_str("\\end{document}\n");

        let bytes = generate_builtin_pdf_bytes(Path::new("."), &tex);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 2") || text.contains("/Count 3") || text.contains("/Count 4"));
        assert!(text.ends_with("%%EOF"));
    }

    #[test]
    fn generates_resume_pdf_matching_structure_and_links() {
        let doc = parse_document(SAMPLE_RESUME_TEX);
        assert!((doc.style.margin_left - 28.8).abs() < 0.1);
        assert!(doc.style.section_has_rule);
        assert!(doc.style.section_unnumbered);
        assert!(doc.style.hidelinks);

        let bytes = generate_builtin_pdf_bytes(Path::new("."), SAMPLE_RESUME_TEX);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("resumeSubheading"));
        assert!(!text.contains("resumeItem"));
        assert!(text.contains("mailto:satwikkumarpanda@gmail.com"));
        assert!(text.contains("https://github.com/SatwikPanda"));
        assert!(text.contains("https://www.linkedin.com/in/satwik-kumar-panda-4622b2287/"));
        assert!(text.contains("/Count 2"));
        assert!(text.ends_with("%%EOF"));
    }

    #[test]
    fn generates_pdf_with_a4_and_a3_page_sizes() {
        let a4_bytes =
            generate_builtin_pdf_bytes_with_page_size(Path::new("."), SAMPLE_RESUME_TEX, PageSize::A4);
        let a4_text = String::from_utf8_lossy(&a4_bytes);
        assert!(a4_text.contains("/MediaBox [0 0 595 842]"));

        let a3_bytes =
            generate_builtin_pdf_bytes_with_page_size(Path::new("."), SAMPLE_RESUME_TEX, PageSize::A3);
        let a3_text = String::from_utf8_lossy(&a3_bytes);
        assert!(a3_text.contains("/MediaBox [0 0 842 1191]"));
    }

    #[test]
    fn generates_satwik_resume_two_pages_with_accent_and_split_rows() {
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
\section{Professional Summary}
Tech generalist building end-to-end systems.
\section{Agent Summary}
\small
\skillline{Languages}{Rust, SQL, TypeScript}
\normalsize
\section{Experience}
\resumeentry{Pangaea (Freelance)}{May 2026 -- Present}{Remote Freelance Developer}{Remote}
\begin{itemize}
  \item Built responsive e-commerce storefronts.
\end{itemize}
\newpage
\section{Education}
\textbf{B.Tech in CS}\hfill{2024 -- 2028}\\[-1pt]
{\small\itshape KIIT, India}
\end{document}
"#;
        let doc = parse_document(tex);
        let pages = crate::components::pdf_preview::paginate_blocks(
            &doc.blocks,
            &doc.style,
            PageSize::A4,
            0,
        );
        assert_eq!(pages.len(), 2, "newpage must split into 2 pages");
        let pdf_bytes = generate_builtin_pdf_bytes_with_page_size(Path::new("."), tex, PageSize::A4);
        assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
        let text = String::from_utf8_lossy(&pdf_bytes);
        assert!(text.contains("/Count 2"), "exported PDF must have 2 pages");
    }

    #[test]
    #[ignore]
    fn write_resume_pdf_to_scratch_for_visual_inspection() {
        let out_path = Path::new(
            r"C:\Users\KIIT\.gemini\antigravity\brain\311dd202-fddf-4a5b-8247-65a903365b80\scratch\resume_out.pdf",
        );
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let bytes = generate_builtin_pdf_bytes(Path::new("."), SAMPLE_RESUME_TEX);
        fs::write(out_path, bytes).unwrap();
    }
}
