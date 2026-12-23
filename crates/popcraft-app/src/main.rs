#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

//! Native cross-platform desktop entry point for PopCraft (Windows, macOS, Linux).
//!
//! Uses `eframe` 0.37 with its default `wgpu` GPU backend (DirectX 12 on Windows,
//! Metal on macOS, Vulkan on Linux).

mod app;

use eframe::egui;

use crate::app::PopCraftApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PopCraft — 180° Paper Engineering")
            .with_inner_size(egui::vec2(1400.0, 860.0))
            .with_min_inner_size(egui::vec2(860.0, 520.0)),
        ..Default::default()
    };

    eframe::run_native(
        "PopCraft",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            Ok(Box::new(PopCraftApp::new()))
        }),
    )
}
