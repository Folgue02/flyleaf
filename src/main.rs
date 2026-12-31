//! Flyleaf: collaborative, serverless whiteboard books.
//!
//! Module map:
//! - `book`     the CRDT document (chapters, pages, elements, versions) and storage
//! - `canvas`   the page surface: painting, tools, selection, text editing
//! - `editor`   the editor screen around the canvas (outline, tools, chat)
//! - `flood`    the flood fill behind the paint bucket
//! - `render`   pictures of pages, drawn without a window
//! - `mcp`      `flyleaf mcp`: lets AI assistants read books
//! - `handover` lets a running `flyleaf mcp` follow updates
//! - `assistants` connecting Claude's apps, and disconnecting them
//! - `connections` the buttons for that
//! - `export`   pages, sections and books described in Markdown, for `mcp`
//! - `fit`      what bars leave out when the window is small
//! - `grid`     the cells of grids
//! - `finder`   the box that finds pages and actions as you type
//! - `fuzzy`    the matching behind it
//! - `commands` the actions it offers
//! - `app`      screen routing (library / editor) and dialogs
//! - `i18n`     the languages of the interface
//! - `library`  folders for the books on this computer
//! - `keys`     tool shortcuts and keyboard layouts
//! - `net`      peer-to-peer sessions over iroh
//! - `pen`      how hard the pens of tablets are pressed
//! - `picker`   file pickers that do not hold up the window
//! - `table`    cells copied in a spreadsheet
//! - `theme`    the Windows 7 flavoured light/dark skin and custom widgets
//! - `settings` user preferences and data locations
//! - `settings_dialog` the Settings window
//! - `sound`    synthesized notification sounds

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assistants;
mod book;
mod canvas;
mod clip;
mod commands;
mod connections;
mod editor;
mod export;
mod finder;
mod fit;
mod flood;
mod fuzzy;
mod grid;
mod handover;
mod i18n;
mod keys;
mod library;
mod markdown;
mod mcp;
mod net;
mod pen;
mod picker;
mod render;
mod settings;
mod settings_dialog;
mod sound;
mod table;
mod theme;
mod welcome;

fn main() -> eframe::Result {
    // Started by an AI assistant rather than by the user: serve it and exit,
    // without opening a window.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        mcp::run();
        return Ok(());
    }
    // Run by the uninstallers, with the program to forget if it is another.
    if std::env::args().nth(1).as_deref() == Some("disconnect") {
        assistants::forget_program(std::env::args().nth(2));
        return Ok(());
    }
    // The window and taskbar icon. Installed copies also get one from the
    // desktop entry (Linux), the executable (Windows) or the bundle (macOS).
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../packaging/icons/flyleaf-256.png"))
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Flyleaf")
            .with_app_id("flyleaf")
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([420.0, 360.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native("Flyleaf", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
