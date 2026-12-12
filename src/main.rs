//! FlagPost – zeigt neue E-Mails als Fahne im Infobereich der Taskleiste.
//! Copyright (c) 2026 Dr.ZeroTrace

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod config;
mod icon;
mod mail;
mod platform;
mod providers;
mod secret;
mod setup;

fn main() {
    if std::env::args().skip(1).any(|a| a == "--setup") {
        platform::open_console();
        std::process::exit(setup::run());
    }

    let Some(_instance) = platform::single_instance() else {
        // Läuft bereits – Symbol ist schon in der Taskleiste.
        return;
    };

    if let Err(e) = app::run() {
        platform::error_box(&format!("FlagPost konnte nicht starten:\n{e}"));
    }
}
