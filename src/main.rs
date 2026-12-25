#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod auth;
mod backend;
mod bidi;
mod cf;
mod chrome;
mod cleanup;
mod config;
mod demo;
mod extensions;
mod filter;
mod functions;
mod grid;
mod home;
mod menus;
mod icon;
mod model;
mod numfmt;
mod ops;
mod raster;
mod script;
mod theme;
mod tools;
mod update;
mod visuals;

fn main() {
    let (rgba, width, height) = icon::rgba(64);
    let viewport = egui::ViewportBuilder::default()
        .with_title("Sheets")
        .with_app_id("sheets-rs")
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([640.0, 420.0])
        .with_icon(egui::IconData { rgba, width, height });
    if let Err(e) = backend::run(viewport, app::App::new) {
        eprintln!("{e}");
    }
}
