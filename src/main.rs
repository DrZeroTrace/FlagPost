//! FlagPost – zeigt neue E-Mails als Fahne im Infobereich der Taskleiste.
//! Copyright (c) 2026 Dr.ZeroTrace

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts_ui;
mod app;
mod config;
mod i18n;
mod icon;
mod mail;
mod notify;
mod picker;
mod platform;
mod providers;
mod secret;
mod setup;
mod tray;

fn main() {
    // Gespeicherte Sprache übernehmen (fehlt sie, fragt das Tray-Programm beim Start).
    if let Some(lang) = config::load().ok().and_then(|c| c.lang()) {
        i18n::set(lang);
    }

    if std::env::args().skip(1).any(|a| a == "--setup") {
        // Fenster; klappt das nicht (z. B. ohne Grafiktreiber), bleibt die Konsole als Rückfall.
        if accounts_ui::run().is_ok() {
            return;
        }
        platform::open_console();
        std::process::exit(setup::run());
    }

    let Some(_instance) = platform::single_instance() else {
        // Läuft bereits – Symbol ist schon in der Taskleiste.
        return;
    };

    if let Err(e) = app::run() {
        platform::error_box(&trf!(
            "FlagPost konnte nicht starten:\n{e}",
            "FlagPost failed to start:\n{e}"
        ));
    }
}
