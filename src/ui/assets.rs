use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use anyhow::Result;
use gpui::{AssetSource, Hsla, Image, ImageFormat, SharedString, Styled, Svg, px, svg};

use crate::models::AiProvider;

macro_rules! include_icon {
    ($name:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/icons/",
            $name,
            ".svg"
        ))
    };
}

const DM_SANS_REGULAR_TTF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/DMSans-VariableFont_opsz,wght.ttf"
));
const DM_SANS_ITALIC_TTF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/DMSans-Italic-VariableFont_opsz,wght.ttf"
));

const PROVIDER_GEMINI_COLOR_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/provider_gemini_color.png"
));
const PROVIDER_OPENAI_COLOR_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/provider_openai_color.png"
));
const PROVIDER_ANTHROPIC_COLOR_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/provider_anthropic_color.png"
));
const PROVIDER_OLLAMA_COLOR_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/provider_ollama_color.png"
));

const FOLIO_LOGO_32_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/logo/logo-mark-32.png"
));
const FOLIO_LOGO_64_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/logo/logo-mark-64.png"
));
const FOLIO_LOGO_128_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/logo/logo-mark-128.png"
));
const FOLIO_LOGO_256_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/icons/logo/logo-mark-256.png"
));

pub struct PrismAssets;

impl PrismAssets {
    pub fn embedded_fonts() -> Vec<Cow<'static, [u8]>> {
        vec![
            Cow::Borrowed(DM_SANS_REGULAR_TTF),
            Cow::Borrowed(DM_SANS_ITALIC_TTF),
        ]
    }

    fn get_bytes(path: &str) -> Option<&'static [u8]> {
        match path {
            "icons/prism_logo.svg" => Some(include_icon!("prism_logo")),
            "icons/sidebar_toggle.svg" => Some(include_icon!("sidebar_toggle")),
            "icons/search.svg" => Some(include_icon!("search")),
            "icons/list_view.svg" => Some(include_icon!("list_view")),
            "icons/grid_view.svg" => Some(include_icon!("grid_view")),
            "icons/chevron_down.svg" => Some(include_icon!("chevron_down")),
            "icons/chevron_up.svg" => Some(include_icon!("chevron_up")),
            "icons/chevron_left.svg" => Some(include_icon!("chevron_left")),
            "icons/chevron_right.svg" => Some(include_icon!("chevron_right")),
            "icons/plus.svg" => Some(include_icon!("plus")),
            "icons/plus_circle.svg" => Some(include_icon!("plus_circle")),
            "icons/file_tex.svg" => Some(include_icon!("file_tex")),
            "icons/file_image.svg" => Some(include_icon!("file_image")),
            "icons/file_pdf.svg" => Some(include_icon!("file_pdf")),
            "icons/file_doc.svg" => Some(include_icon!("file_doc")),
            "icons/reasoning_sliders.svg" => Some(include_icon!("reasoning_sliders")),
            "icons/tools_grid.svg" => Some(include_icon!("tools_grid")),
            "icons/close.svg" => Some(include_icon!("close")),
            "icons/check.svg" => Some(include_icon!("check")),
            "icons/download.svg" => Some(include_icon!("download")),
            "icons/refresh.svg" => Some(include_icon!("refresh")),
            "icons/more_horizontal.svg" => Some(include_icon!("more_horizontal")),
            "icons/rotate_ccw.svg" => Some(include_icon!("rotate_ccw")),
            "icons/rotate_cw.svg" => Some(include_icon!("rotate_cw")),
            "icons/zoom_fit.svg" => Some(include_icon!("zoom_fit")),
            "icons/sparkles.svg" => Some(include_icon!("sparkles")),
            "icons/arrow_up.svg" => Some(include_icon!("arrow_up")),
            "icons/waveform.svg" => Some(include_icon!("waveform")),
            "icons/mic.svg" => Some(include_icon!("mic")),
            "icons/warning.svg" => Some(include_icon!("warning")),
            "icons/error.svg" => Some(include_icon!("error")),
            "icons/info.svg" => Some(include_icon!("info")),
            "icons/trash.svg" => Some(include_icon!("trash")),
            "icons/pencil.svg" => Some(include_icon!("pencil")),
            "icons/copy.svg" => Some(include_icon!("copy")),
            "icons/chat_agent.svg" => Some(include_icon!("chat_agent")),
            "icons/sort.svg" => Some(include_icon!("sort")),
            "icons/folder.svg" => Some(include_icon!("folder")),
            "icons/folder_plus.svg" => Some(include_icon!("folder_plus")),
            "icons/drop_files.svg" => Some(include_icon!("drop_files")),
            "icons/external_link.svg" => Some(include_icon!("external_link")),
            "icons/window_minimize.svg" => Some(include_icon!("window_minimize")),
            "icons/window_maximize.svg" => Some(include_icon!("window_maximize")),
            "icons/window_restore.svg" => Some(include_icon!("window_restore")),
            "icons/window_close.svg" => Some(include_icon!("window_close")),
            "icons/minus.svg" => Some(include_icon!("minus")),
            "icons/fullscreen_enter.svg" => Some(include_icon!("fullscreen_enter")),
            "icons/fullscreen_exit.svg" => Some(include_icon!("fullscreen_exit")),
            "icons/page_layout.svg" => Some(include_icon!("page_layout")),
            "icons/settings.svg" => Some(include_icon!("settings")),
            "icons/lock.svg" => Some(include_icon!("lock")),
            "icons/eye.svg" => Some(include_icon!("eye")),
            "icons/eye_off.svg" => Some(include_icon!("eye_off")),
            "icons/provider_gemini.svg" => Some(include_icon!("provider_gemini")),
            "icons/provider_openai.svg" => Some(include_icon!("provider_openai")),
            "icons/provider_anthropic.svg" => Some(include_icon!("provider_anthropic")),
            "icons/provider_ollama.svg" => Some(include_icon!("provider_ollama")),
            "fonts/DMSans-VariableFont_opsz,wght.ttf" => Some(DM_SANS_REGULAR_TTF),
            "fonts/DMSans-Italic-VariableFont_opsz,wght.ttf" => Some(DM_SANS_ITALIC_TTF),
            _ => None,
        }
    }
}

impl AssetSource for PrismAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        #[cfg(feature = "hot-reload")]
        {
            let disk_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join(path);
            if let Ok(bytes) = std::fs::read(disk_path) {
                return Ok(Some(Cow::Owned(bytes)));
            }
        }
        Ok(Self::get_bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path == "icons" || path == "icons/" {
            Ok(vec![
                "prism_logo.svg".into(),
                "sidebar_toggle.svg".into(),
                "search.svg".into(),
                "list_view.svg".into(),
                "grid_view.svg".into(),
                "chevron_down.svg".into(),
                "chevron_up.svg".into(),
                "chevron_left.svg".into(),
                "chevron_right.svg".into(),
                "plus.svg".into(),
                "plus_circle.svg".into(),
                "file_tex.svg".into(),
                "file_image.svg".into(),
                "file_pdf.svg".into(),
                "file_doc.svg".into(),
                "reasoning_sliders.svg".into(),
                "tools_grid.svg".into(),
                "close.svg".into(),
                "check.svg".into(),
                "download.svg".into(),
                "refresh.svg".into(),
                "more_horizontal.svg".into(),
                "rotate_ccw.svg".into(),
                "rotate_cw.svg".into(),
                "zoom_fit.svg".into(),
                "sparkles.svg".into(),
                "arrow_up.svg".into(),
                "waveform.svg".into(),
                "mic.svg".into(),
                "warning.svg".into(),
                "error.svg".into(),
                "info.svg".into(),
                "trash.svg".into(),
                "pencil.svg".into(),
                "copy.svg".into(),
                "chat_agent.svg".into(),
                "sort.svg".into(),
                "folder.svg".into(),
                "folder_plus.svg".into(),
                "drop_files.svg".into(),
                "external_link.svg".into(),
                "window_minimize.svg".into(),
                "window_maximize.svg".into(),
                "window_restore.svg".into(),
                "window_close.svg".into(),
                "minus.svg".into(),
                "fullscreen_enter.svg".into(),
                "fullscreen_exit.svg".into(),
                "page_layout.svg".into(),
                "settings.svg".into(),
                "lock.svg".into(),
                "eye.svg".into(),
                "eye_off.svg".into(),
                "provider_gemini.svg".into(),
                "provider_openai.svg".into(),
                "provider_anthropic.svg".into(),
                "provider_ollama.svg".into(),
            ])
        } else if path == "fonts" || path == "fonts/" {
            Ok(vec![
                "DMSans-VariableFont_opsz,wght.ttf".into(),
                "DMSans-Italic-VariableFont_opsz,wght.ttf".into(),
            ])
        } else {
            Ok(Vec::new())
        }
    }
}

/// Builds a monochrome GPUI SVG icon element with explicit tint color.
pub fn icon(name: &'static str, size_px: f32, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

/// Returns the cached full-color 256x256 square PNG icon for an AI provider.
pub fn provider_color_image(provider: AiProvider) -> Arc<Image> {
    static GEMINI: OnceLock<Arc<Image>> = OnceLock::new();
    static OPENAI: OnceLock<Arc<Image>> = OnceLock::new();
    static ANTHROPIC: OnceLock<Arc<Image>> = OnceLock::new();
    static OLLAMA: OnceLock<Arc<Image>> = OnceLock::new();

    match provider {
        AiProvider::Gemini => GEMINI
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    PROVIDER_GEMINI_COLOR_PNG.to_vec(),
                ))
            })
            .clone(),
        AiProvider::OpenAiCompatible => OPENAI
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    PROVIDER_OPENAI_COLOR_PNG.to_vec(),
                ))
            })
            .clone(),
        AiProvider::Anthropic => ANTHROPIC
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    PROVIDER_ANTHROPIC_COLOR_PNG.to_vec(),
                ))
            })
            .clone(),
        AiProvider::Ollama => OLLAMA
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    PROVIDER_OLLAMA_COLOR_PNG.to_vec(),
                ))
            })
            .clone(),
    }
}

/// Picks the smallest embedded Folio logo mip that stays crisp at 2× HiDPI.
pub fn folio_logo_mip_px(target_logical_px: f32) -> u32 {
    let needed = target_logical_px * 2.0;
    if needed <= 32.0 {
        32
    } else if needed <= 64.0 {
        64
    } else if needed <= 128.0 {
        128
    } else {
        256
    }
}

/// Returns the cached mip-selected Folio logomark PNG for `target_logical_px`.
pub fn folio_logo_image(target_logical_px: f32) -> Arc<Image> {
    static LOGO_32: OnceLock<Arc<Image>> = OnceLock::new();
    static LOGO_64: OnceLock<Arc<Image>> = OnceLock::new();
    static LOGO_128: OnceLock<Arc<Image>> = OnceLock::new();
    static LOGO_256: OnceLock<Arc<Image>> = OnceLock::new();

    match folio_logo_mip_px(target_logical_px) {
        32 => LOGO_32
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    FOLIO_LOGO_32_PNG.to_vec(),
                ))
            })
            .clone(),
        64 => LOGO_64
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    FOLIO_LOGO_64_PNG.to_vec(),
                ))
            })
            .clone(),
        128 => LOGO_128
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    FOLIO_LOGO_128_PNG.to_vec(),
                ))
            })
            .clone(),
        _ => LOGO_256
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    FOLIO_LOGO_256_PNG.to_vec(),
                ))
            })
            .clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_dm_sans_fonts_are_valid_ttf_binaries() {
        let fonts = PrismAssets::embedded_fonts();
        assert_eq!(fonts.len(), 2);
        for bytes in &fonts {
            assert!(bytes.len() > 100_000);
            assert_eq!(&bytes[0..4], &[0x00, 0x01, 0x00, 0x00]);
        }

        let assets = PrismAssets;
        let regular = assets
            .load("fonts/DMSans-VariableFont_opsz,wght.ttf")
            .unwrap()
            .expect("regular DM Sans font asset should load");
        let italic = assets
            .load("fonts/DMSans-Italic-VariableFont_opsz,wght.ttf")
            .unwrap()
            .expect("italic DM Sans font asset should load");
        assert_eq!(regular.as_ref(), DM_SANS_REGULAR_TTF);
        assert_eq!(italic.as_ref(), DM_SANS_ITALIC_TTF);
    }

    #[test]
    fn embedded_provider_color_pngs_are_valid() {
        for bytes in [
            PROVIDER_GEMINI_COLOR_PNG,
            PROVIDER_OPENAI_COLOR_PNG,
            PROVIDER_ANTHROPIC_COLOR_PNG,
            PROVIDER_OLLAMA_COLOR_PNG,
        ] {
            assert!(bytes.len() > 100);
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        }
    }

    #[test]
    fn embedded_folio_logo_mips_are_valid() {
        let mips: [(&[u8], u32); 4] = [
            (FOLIO_LOGO_32_PNG, 32),
            (FOLIO_LOGO_64_PNG, 64),
            (FOLIO_LOGO_128_PNG, 128),
            (FOLIO_LOGO_256_PNG, 256),
        ];
        for (bytes, expected_px) in mips {
            assert!(bytes.len() > 100);
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
            let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
            let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
            assert_eq!(width, expected_px);
            assert_eq!(height, expected_px);
        }

        assert_eq!(folio_logo_mip_px(16.0), 32);
        assert_eq!(folio_logo_mip_px(24.0), 64);
        assert_eq!(folio_logo_mip_px(64.0), 128);
        assert_eq!(folio_logo_mip_px(96.0), 256);
    }
}
