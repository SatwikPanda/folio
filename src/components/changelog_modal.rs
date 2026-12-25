use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, ObjectFit, RenderImage, canvas, div, img,
    prelude::*, px,
};

use crate::app::PrismApp;
use crate::render::video_player::{LAUNCH_VIDEO_FILE, VideoAmbientColors, VideoPlayer};
use crate::ui::anim;
use crate::ui::assets::icon;
use crate::ui::smooth_scroll::smooth_scroll_y;
use crate::ui::theme::{
    TEXT_PRIMARY, TEXT_SECONDARY, color, color_alpha, menu_shadow, radius_pill,
};

const EMBEDDED_CHANGELOG_MD: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/changelog/changelog.md"));

const MODAL_BG: u32 = 0x111215;
const MODAL_BORDER: u32 = 0x22242a;
const HAIRLINE: u32 = 0x1e2026;
const VIDEO_BG: u32 = 0x07080a;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogGroup {
    pub title: Option<String>,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogSection {
    pub heading: String,
    pub is_unreleased: bool,
    pub groups: Vec<ChangelogGroup>,
}

pub struct ChangelogPopupState {
    pub open: bool,
    pub video: Option<VideoPlayer>,
    pub current_frame: Option<Arc<RenderImage>>,
    pub ambient_colors: VideoAmbientColors,
    pub sections: Vec<ChangelogSection>,
}

impl Default for ChangelogPopupState {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangelogPopupState {
    pub fn new() -> Self {
        let md = load_changelog_markdown();
        Self {
            open: false,
            video: None,
            current_frame: None,
            ambient_colors: VideoAmbientColors::default(),
            sections: parse_changelog_markdown(&md),
        }
    }

    pub fn reload_sections(&mut self) {
        let md = load_changelog_markdown();
        self.sections = parse_changelog_markdown(&md);
    }

    pub fn open_with_video(&mut self) {
        self.reload_sections();
        self.open = true;
        if self.video.is_none() {
            self.video = VideoPlayer::start_onboarding_video_named(LAUNCH_VIDEO_FILE);
        }
    }

    pub fn close_and_stop(&mut self, pending_drops: &mut Vec<Arc<RenderImage>>) {
        self.open = false;
        if let Some(mut player) = self.video.take() {
            player.stop_and_drain(pending_drops);
        }
        if let Some(old) = self.current_frame.take() {
            pending_drops.push(old);
        }
    }

    pub fn poll_video_frame(&mut self, pending_drops: &mut Vec<Arc<RenderImage>>) {
        if !self.open {
            return;
        }
        if let Some(player) = &mut self.video {
            let (frame, ambient) = player.poll_frame(pending_drops);
            self.current_frame = frame;
            self.ambient_colors = ambient;
        }
    }
}

/// Loads `changelog/changelog.md` from alongside the executable, the repo root, or the
/// compile-time embedded fallback.
pub fn load_changelog_markdown() -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("changelog").join("changelog.md"));
        candidates.push(dir.join("changelog.md"));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("changelog")
            .join("changelog.md"),
    );

    for path in candidates {
        if path.is_file()
            && let Ok(text) = std::fs::read_to_string(&path)
            && !text.trim().is_empty()
        {
            return text;
        }
    }
    EMBEDDED_CHANGELOG_MD.to_string()
}

pub fn parse_changelog_markdown(md: &str) -> Vec<ChangelogSection> {
    let mut sections: Vec<ChangelogSection> = Vec::new();
    let mut cur_section: Option<ChangelogSection> = None;
    let mut cur_group: Option<ChangelogGroup> = None;

    let flush_group = |sec: &mut Option<ChangelogSection>, grp: &mut Option<ChangelogGroup>| {
        if let (Some(s), Some(g)) = (sec.as_mut(), grp.take())
            && !g.items.is_empty()
        {
            s.groups.push(g);
        }
    };
    let flush_section = |out: &mut Vec<ChangelogSection>,
                         sec: &mut Option<ChangelogSection>,
                         grp: &mut Option<ChangelogGroup>| {
        flush_group(sec, grp);
        if let Some(s) = sec.take() {
            out.push(s);
        }
    };

    for raw_line in md.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("# ") {
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ") {
            flush_section(&mut sections, &mut cur_section, &mut cur_group);
            let h = heading.trim().to_string();
            let is_unreleased = h.to_ascii_lowercase().contains("unreleased");
            cur_section = Some(ChangelogSection {
                heading: h,
                is_unreleased,
                groups: Vec::new(),
            });
            continue;
        }
        if let Some(group_title) = line.strip_prefix("### ") {
            flush_group(&mut cur_section, &mut cur_group);
            cur_group = Some(ChangelogGroup {
                title: Some(group_title.trim().to_string()),
                items: Vec::new(),
            });
            continue;
        }
        if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            if cur_section.is_none() {
                cur_section = Some(ChangelogSection {
                    heading: "Changes".to_string(),
                    is_unreleased: false,
                    groups: Vec::new(),
                });
            }
            if cur_group.is_none() {
                cur_group = Some(ChangelogGroup {
                    title: None,
                    items: Vec::new(),
                });
            }
            if let Some(g) = cur_group.as_mut() {
                g.items.push(item.trim().to_string());
            }
        }
    }

    flush_section(&mut sections, &mut cur_section, &mut cur_group);
    sections
}

fn strip_inline_md(s: &str) -> String {
    s.replace("**", "").replace('*', "").replace('`', "")
}

/// Splits a bullet like `**Title**: description` into `(Some(title), body)` with inline markdown
/// markers stripped so only clean plain text is rendered.
fn split_bullet_lead(item: &str) -> (Option<String>, String) {
    if let Some(rest) = item.strip_prefix("**")
        && let Some(end) = rest.find("**")
    {
        let lead = strip_inline_md(rest[..end].trim());
        let tail = strip_inline_md(
            rest[end + 2..]
                .trim()
                .trim_start_matches(':')
                .trim_start_matches('—')
                .trim_start_matches('-')
                .trim(),
        );
        return (Some(lead), tail);
    }
    (None, strip_inline_md(item))
}

/// Minimal borderless changelog renderer shared between the startup popup and Settings → Changelog.
/// Renders plain typography separated only by whitespace and subtle hairline dividers.
pub fn render_changelog_content(sections: &[ChangelogSection]) -> Div {
    let total = sections.len();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(26.0))
        .children(sections.iter().enumerate().map(|(sec_idx, sec)| {
            let heading = if sec.is_unreleased {
                "Next Version".to_string()
            } else {
                sec.heading.clone()
            };
            let items: Vec<&String> = sec.groups.iter().flat_map(|g| &g.items).collect();

            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(TEXT_PRIMARY))
                        .child(heading),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .children(items.into_iter().map(|item| {
                            let (lead, body) = split_bullet_lead(item);
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .when_some(lead, |d, l| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(color(TEXT_PRIMARY))
                                            .child(l),
                                    )
                                })
                                .when(!body.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .line_height(px(19.0))
                                            .text_color(color(TEXT_SECONDARY))
                                            .child(body),
                                    )
                                })
                        })),
                )
                .when(sec_idx + 1 < total, |d| {
                    d.child(
                        div()
                            .w_full()
                            .h(px(1.0))
                            .mt(px(12.0))
                            .bg(color(HAIRLINE)),
                    )
                })
        }))
}

pub fn render_changelog_popup(
    app: &PrismApp,
    window_width: f32,
    window_height: f32,
    cx: &mut Context<PrismApp>,
) -> Option<AnyElement> {
    if !app.changelog_popup.open {
        return None;
    }

    let modal_w = (window_width - 80.0).clamp(520.0, 640.0);
    let modal_h = (window_height - 72.0).clamp(480.0, 660.0);
    let video_h = (modal_h * 0.38).clamp(200.0, 250.0);

    let video_box = div()
        .w_full()
        .h(px(video_h))
        .rounded(px(12.0))
        .bg(color(VIDEO_BG))
        .overflow_hidden()
        .relative()
        .when_some(app.changelog_popup.current_frame.clone(), |d, frame| {
            d.child(img(frame).size_full().object_fit(ObjectFit::Cover))
        })
        .child(
            canvas(
                |_, _, _| {},
                |_, (), window, _| {
                    window.request_animation_frame();
                },
            )
            .absolute()
            .inset_0(),
        );

    let card = div()
        .relative()
        .w(px(modal_w))
        .h(px(modal_h))
        .rounded(px(16.0))
        .bg(color(MODAL_BG))
        .border_1()
        .border_color(color(MODAL_BORDER))
        .shadow(menu_shadow())
        .overflow_hidden()
        .flex()
        .flex_col()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            smooth_scroll_y(
                "changelog-popup-scroll",
                app.smooth_scrolls.get("changelog-popup-scroll"),
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().w_full().px(px(20.0)).pt(px(20.0)).child(video_box))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .px(px(26.0))
                            .pt(px(22.0))
                            .pb(px(32.0))
                            .child(render_changelog_content(&app.changelog_popup.sections)),
                    ),
            )
            .flex_1()
            .min_h_0()
            .w_full(),
        )
        // Single minimal close button pinned at top-right (no bottom footer or duplicate Close button)
        .child(
            div()
                .id("changelog-popup-x-btn")
                .absolute()
                .top(px(14.0))
                .right(px(14.0))
                .size(px(30.0))
                .rounded(radius_pill())
                .bg(color_alpha(0x16181de0))
                .border_1()
                .border_color(color_alpha(0xffffff1f))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(color_alpha(0x282b33f0)))
                .active(|s| s.opacity(0.8))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_changelog_popup(cx);
                    }),
                )
                .child(icon("close", 14.0, color(TEXT_PRIMARY))),
        );

    let backdrop = div()
        .absolute()
        .inset_0()
        .size_full()
        .bg(color_alpha(0x000000c8))
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_changelog_popup(cx);
            }),
        )
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(anim::slide_up_fade(
            "changelog-card-anim",
            200,
            12.0,
            card,
        ));

    Some(anim::fade_in("changelog-backdrop-anim", 160, backdrop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_parses_real_changelog_markdown() {
        let md = load_changelog_markdown();
        let sections = parse_changelog_markdown(&md);
        assert!(!sections.is_empty(), "expected at least one changelog section");
        assert!(
            sections[0].heading.contains("v0.1.1"),
            "expected v0.1.1 heading, got: {}",
            sections[0].heading
        );
        assert!(
            sections[0].groups.iter().flat_map(|g| &g.items).count() >= 1,
            "expected v0.1.1 changelog items to be parsed"
        );
        let v010 = sections
            .iter()
            .find(|s| s.heading.contains("v0.1.0"))
            .expect("expected v0.1.0 section to remain in changelog");
        assert!(
            v010.groups.iter().flat_map(|g| &g.items).count() >= 4,
            "expected v0.1.0 changelog items to be parsed"
        );
    }

    #[test]
    fn split_bullet_lead_strips_bold_italic_and_backticks() {
        let (lead, body) =
            split_bullet_lead("**Example**: Added `maths-book-200p.tex` (*Maths Book Project*).");
        assert_eq!(lead.as_deref(), Some("Example"));
        assert_eq!(body, "Added maths-book-200p.tex (Maths Book Project).");
        assert!(!body.contains('*'));
        assert!(!body.contains('`'));
    }
}
