#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod components;
mod hot_reload;
mod latex;
mod models;
mod render;
mod services;
mod ui;
mod views;

use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, prelude::*, px, size,
};

use crate::app::{PrismApp, bind_app_keys};
use crate::components::code_editor::bind_code_editor_keys;
use crate::components::text_input::bind_text_input_keys;
use crate::ui::assets::PrismAssets;

fn main() {
    Application::new()
        .with_assets(PrismAssets)
        .run(|cx: &mut App| {
            if let Err(err) = cx.text_system().add_fonts(PrismAssets::embedded_fonts()) {
                eprintln!("failed to load bundled fonts: {err:#}");
            }
            let available_fonts = cx.text_system().all_font_names();
            crate::ui::theme::init_ui_font_family(&available_fonts);

            bind_app_keys(cx);
            bind_text_input_keys(cx);
            bind_code_editor_keys(cx);
            hot_reload::init(cx);

            let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(900.0), px(600.0))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Folio".into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    window_background: WindowBackgroundAppearance::Opaque,
                    ..Default::default()
                },
                |_, cx| cx.new(PrismApp::new),
            )
            .expect("failed to open Folio window");

            cx.activate(true);
        });
}
