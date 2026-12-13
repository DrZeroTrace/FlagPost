//! Tray-Symbol, Kontextmenü, Sprachauswahl und Ereignisschleife.

use crate::i18n::{self, Lang};
use crate::icon::{self, Look};
use crate::mail::{self, AccountInfo, AccountState, Command, Event};
use crate::picker::{Outcome, Picker};
use crate::{config, notify, platform, tr, trf};
use std::collections::HashMap;
use tokio::sync::mpsc::UnboundedSender;
use tray_icon::menu::{
    CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

/// Windows begrenzt Tooltips auf 127 Zeichen.
const TOOLTIP_MAX: usize = 127;

#[derive(Debug)]
pub enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    Mail(Event),
    SetupClosed,
    /// Klick auf eine Benachrichtigung: Posteingang dieses Kontos öffnen.
    OpenAccount(String),
}

pub fn run() -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| trf!("Ereignisschleife: {e}", "Event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();

    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = p.send_event(UserEvent::Tray(e));
    }));
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = p.send_event(UserEvent::Menu(e));
    })));

    platform::follow_system_menu_theme();

    let mut app = App { proxy, tray: None, picker: None };
    event_loop.run_app(&mut app).map_err(|e| trf!("Ereignisschleife: {e}", "Event loop: {e}"))
}

/// Oberste Ebene: erst Sprachauswahl (falls nötig), dann das Tray-Programm.
struct App {
    proxy: EventLoopProxy<UserEvent>,
    tray: Option<TrayApp>,
    picker: Option<Picker>,
}

impl App {
    fn start_tray(&mut self) {
        match TrayApp::start(self.proxy.clone()) {
            Ok(t) => self.tray = Some(t),
            Err(e) => platform::error_box(&trf!("FlagPost konnte nicht starten:\n{e}", "FlagPost failed to start:\n{e}")),
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if cause != StartCause::Init || self.tray.is_some() || self.picker.is_some() {
            return;
        }
        let saved = config::load().ok().and_then(|c| c.lang());
        match saved {
            Some(lang) => {
                i18n::set(lang);
                self.start_tray();
            }
            None => match Picker::open(el, Lang::De) {
                Ok(p) => self.picker = Some(p),
                Err(_) => {
                    // Ohne Fenster nicht blockieren: Deutsch annehmen und weitermachen.
                    i18n::set(Lang::De);
                    self.start_tray();
                }
            },
        }
        if self.tray.is_none() && self.picker.is_none() {
            el.exit();
        }
    }

    fn resumed(&mut self, _el: &ActiveEventLoop) {}

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(picker) = self.picker.as_mut() else { return };
        if picker.id() != id {
            return;
        }
        match picker.handle(event) {
            None => {}
            Some(Outcome::Closed) => {
                self.picker = None;
                el.exit();
            }
            Some(Outcome::Chosen { lang, autostart }) => {
                self.picker = None;
                i18n::set(lang);
                if let Err(e) = config::save_language(lang) {
                    platform::error_box(&e);
                }
                if autostart {
                    if let Err(e) = platform::set_autostart(true) {
                        platform::error_box(&e);
                    }
                }
                self.start_tray();
                if self.tray.is_none() {
                    el.exit();
                }
            }
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        if let Some(tray) = self.tray.as_mut() {
            if tray.handle(el, event) {
                self.tray = None;
                el.exit();
            }
        }
    }
}

// ------------------------------------------------------------------ Tray-Programm

struct AccountRow {
    info: AccountInfo,
    state: AccountState,
    item: IconMenuItem,
}

struct Fixed {
    ack_all: MenuItem,
    check: MenuItem,
    manage: MenuItem,
    autostart: CheckMenuItem,
    notifications: CheckMenuItem,
    sound: CheckMenuItem,
    language: Submenu,
    lang_de: CheckMenuItem,
    lang_en: CheckMenuItem,
    quit: MenuItem,
}

impl Fixed {
    fn new(notifications: bool, sound: bool) -> Fixed {
        let lang_de = CheckMenuItem::new(Lang::De.native_name(), true, i18n::get() == Lang::De, None);
        let lang_en = CheckMenuItem::new(Lang::En.native_name(), true, i18n::get() == Lang::En, None);
        let language = Submenu::new("Sprache / Language", true);
        let _ = language.append_items(&[&lang_de, &lang_en]);
        let f = Fixed {
            ack_all: MenuItem::new("", false, None),
            check: MenuItem::new("", true, None),
            manage: MenuItem::new("", true, None),
            autostart: CheckMenuItem::new("", true, platform::autostart_enabled(), None),
            notifications: CheckMenuItem::new("", true, notifications, None),
            sound: CheckMenuItem::new("", true, sound, None),
            language,
            lang_de,
            lang_en,
            quit: MenuItem::new("", true, None),
        };
        f.apply_texts();
        f
    }

    /// Setzt alle Menütexte in der aktiven Sprache.
    fn apply_texts(&self) {
        self.ack_all.set_text(tr!("Alle als gesehen markieren", "Mark all as seen"));
        self.check.set_text(tr!("Jetzt prüfen", "Check now"));
        self.manage.set_text(tr!("Konten verwalten …", "Manage accounts …"));
        self.autostart.set_text(tr!("Mit Windows starten", "Start with Windows"));
        self.notifications.set_text(tr!("Benachrichtigungen", "Notifications"));
        self.sound.set_text(tr!("Ton bei neuer Mail", "Sound on new mail"));
        self.quit.set_text(tr!("Beenden", "Quit"));
        self.lang_de.set_checked(i18n::get() == Lang::De);
        self.lang_en.set_checked(i18n::get() == Lang::En);
    }
}

struct TrayApp {
    proxy: EventLoopProxy<UserEvent>,
    cmds: UnboundedSender<Command>,
    tray: Option<TrayIcon>,
    fixed: Fixed,
    accounts: Vec<AccountRow>,
    by_menu_id: HashMap<MenuId, usize>,
    config_error: Option<String>,
    setup_running: bool,
    current_look: Option<Look>,
    notifications: bool,
    sound: bool,
}

fn menu_icon(look: Look) -> Option<MenuIcon> {
    const SIZE: u32 = 16;
    MenuIcon::from_rgba(icon::render_rgba(look, SIZE), SIZE, SIZE).ok()
}

/// `&` würde im Windows-Menü als Tastenkürzel-Markierung gelten.
fn menu_escape(s: &str) -> String {
    s.replace('&', "&&")
}

fn mails(n: usize) -> String {
    match (i18n::get(), n) {
        (Lang::De, 1) => "1 neue E-Mail".into(),
        (Lang::De, n) => format!("{n} neue E-Mails"),
        (Lang::En, 1) => "1 new message".into(),
        (Lang::En, n) => format!("{n} new messages"),
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

impl AccountRow {
    fn fresh(&self) -> usize {
        match self.state {
            AccountState::Online { fresh, .. } => fresh,
            _ => 0,
        }
    }

    /// Text der rechten Spalte im Menü (per Tabulator rechtsbündig).
    fn right_label(&self) -> String {
        match &self.state {
            AccountState::Connecting => tr!("verbinde …", "connecting …").into(),
            AccountState::Online { fresh, .. } if *fresh > 0 => trf!("{fresh} neu", "{fresh} new"),
            AccountState::Online { unseen, .. } if *unseen > 0 => trf!("{unseen} ungelesen", "{unseen} unread"),
            AccountState::Online { .. } => tr!("keine", "none").into(),
            AccountState::Offline(_) => tr!("offline", "offline").into(),
            AccountState::AuthFailed(_) => tr!("Anmeldung fehlgeschlagen", "login failed").into(),
        }
    }

    fn look(&self) -> Look {
        match self.state {
            AccountState::Online { fresh, .. } if fresh > 0 => Look::NewMail,
            AccountState::Online { .. } => Look::Idle,
            _ => Look::Offline,
        }
    }

    fn refresh_item(&self) {
        self.item
            .set_text(format!("{}\t{}", menu_escape(&self.info.name), self.right_label()));
        self.item.set_icon(menu_icon(self.look()));
    }
}

impl TrayApp {
    fn start(proxy: EventLoopProxy<UserEvent>) -> Result<TrayApp, String> {
        let p = proxy.clone();
        let cmds = mail::spawn(move |e| {
            let _ = p.send_event(UserEvent::Mail(e));
        })?;
        notify::init();
        let settings = config::load().unwrap_or_default();
        let mut app = TrayApp {
            proxy,
            cmds,
            tray: None,
            fixed: Fixed::new(settings.notifications, settings.sound),
            notifications: settings.notifications,
            sound: settings.sound,
            accounts: Vec::new(),
            by_menu_id: HashMap::new(),
            config_error: None,
            setup_running: false,
            current_look: None,
        };
        app.create_tray()?;
        Ok(app)
    }

    fn build_menu(&mut self) -> Menu {
        let menu = Menu::new();
        self.by_menu_id.clear();

        if self.accounts.is_empty() {
            let hint = match self.config_error.as_deref() {
                Some(e) => truncate_chars(&trf!("Fehler: {e}", "Error: {e}"), 80),
                None => tr!("Noch kein Konto eingerichtet", "No account set up yet").into(),
            };
            let _ = menu.append(&MenuItem::new(menu_escape(&hint), false, None));
        } else {
            for (i, row) in self.accounts.iter().enumerate() {
                row.refresh_item();
                let _ = menu.append(&row.item);
                self.by_menu_id.insert(row.item.id().clone(), i);
            }
        }

        let _ = menu.append_items(&[
            &PredefinedMenuItem::separator(),
            &self.fixed.ack_all,
            &self.fixed.check,
            &PredefinedMenuItem::separator(),
            &self.fixed.manage,
            &self.fixed.autostart,
            &self.fixed.notifications,
            &self.fixed.sound,
            &self.fixed.language,
            &PredefinedMenuItem::separator(),
            &self.fixed.quit,
        ]);
        menu
    }

    fn total_fresh(&self) -> usize {
        self.accounts.iter().map(AccountRow::fresh).sum()
    }

    fn overall_look(&self) -> Look {
        if self.total_fresh() > 0 {
            Look::NewMail
        } else if !self.accounts.is_empty()
            && self.accounts.iter().any(|a| matches!(a.state, AccountState::Online { .. }))
        {
            Look::Idle
        } else {
            Look::Offline
        }
    }

    fn tooltip(&self) -> String {
        if self.accounts.is_empty() {
            return tr!(
                "FlagPost – kein Konto eingerichtet (Rechtsklick → Konten verwalten)",
                "FlagPost – no account set up (right-click → Manage accounts)"
            )
            .into();
        }
        let total = self.total_fresh();
        let text = if total > 0 {
            let parts: Vec<String> = self
                .accounts
                .iter()
                .filter(|a| a.fresh() > 0)
                .map(|a| format!("{} {}", a.info.name, a.fresh()))
                .collect();
            format!("FlagPost – {} ({})", mails(total), parts.join(" · "))
        } else {
            let problems: Vec<&str> = self
                .accounts
                .iter()
                .filter(|a| matches!(a.state, AccountState::Offline(_) | AccountState::AuthFailed(_)))
                .map(|a| a.info.name.as_str())
                .collect();
            let none = tr!("FlagPost – keine neuen E-Mails", "FlagPost – no new mail");
            if problems.is_empty() {
                none.into()
            } else {
                format!("{none} · {} {}", tr!("Problem:", "Problem:"), problems.join(", "))
            }
        };
        truncate_chars(&text, TOOLTIP_MAX)
    }

    fn refresh_tray(&mut self) {
        let look = self.overall_look();
        let tooltip = self.tooltip();
        self.fixed.ack_all.set_enabled(self.total_fresh() > 0);
        if let Some(tray) = &self.tray {
            if self.current_look != Some(look) {
                let _ = tray.set_icon(Some(icon::tray_icon(look)));
                self.current_look = Some(look);
            }
            let _ = tray.set_tooltip(Some(tooltip));
        }
    }

    fn rebuild(&mut self) {
        let menu = self.build_menu();
        if let Some(tray) = &self.tray {
            tray.set_menu(Some(Box::new(menu)));
        }
        self.refresh_tray();
    }

    fn create_tray(&mut self) -> Result<(), String> {
        let menu = self.build_menu();
        let tray = TrayIconBuilder::new()
            .with_icon(icon::tray_icon(Look::Offline))
            .with_tooltip(tr!("FlagPost – startet …", "FlagPost – starting …"))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| trf!("Tray-Symbol konnte nicht erstellt werden: {e}", "Could not create tray icon: {e}"))?;
        self.tray = Some(tray);
        self.current_look = Some(Look::Offline);
        self.refresh_tray();
        Ok(())
    }

    fn send(&self, cmd: Command) {
        let _ = self.cmds.send(cmd);
    }

    fn open_account(&self, idx: usize) {
        let Some(row) = self.accounts.get(idx) else { return };
        if !row.info.open.trim().is_empty() {
            if let Err(e) = platform::open_target(&row.info.open) {
                platform::error_box(&e);
            }
        }
        self.send(Command::Acknowledge(Some(row.info.id.clone())));
    }

    /// Linksklick: Konten mit neuer Post öffnen, sonst das erste Konto.
    fn on_left_click(&mut self) {
        if self.accounts.is_empty() {
            self.launch_setup();
            return;
        }
        let with_new: Vec<usize> = (0..self.accounts.len())
            .filter(|&i| self.accounts[i].fresh() > 0)
            .collect();
        if with_new.is_empty() {
            self.open_account(0);
        } else {
            for i in with_new {
                self.open_account(i);
            }
        }
    }

    fn launch_setup(&mut self) {
        if self.setup_running {
            return;
        }
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => return platform::error_box(&trf!("Programmpfad unbekannt: {e}", "Unknown program path: {e}")),
        };
        match std::process::Command::new(exe).arg("--setup").spawn() {
            Ok(mut child) => {
                self.setup_running = true;
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let _ = child.wait();
                    let _ = proxy.send_event(UserEvent::SetupClosed);
                });
            }
            Err(e) => platform::error_box(&trf!(
                "Kontoverwaltung konnte nicht starten: {e}",
                "Could not open account manager: {e}"
            )),
        }
    }

    fn switch_language(&mut self, lang: Lang) {
        if i18n::get() != lang {
            i18n::set(lang);
            if let Err(e) = config::save_language(lang) {
                platform::error_box(&e);
            }
        }
        self.fixed.apply_texts();
        self.rebuild();
    }

    fn on_mail_event(&mut self, ev: Event) {
        match ev {
            Event::ConfigError(e) => {
                self.config_error = Some(e);
                self.rebuild();
            }
            Event::Accounts(list) => {
                if !list.is_empty() {
                    self.config_error = None;
                }
                self.accounts = list
                    .into_iter()
                    .map(|info| AccountRow {
                        item: IconMenuItem::new(menu_escape(&info.name), true, menu_icon(Look::Offline), None),
                        info,
                        state: AccountState::Connecting,
                    })
                    .collect();
                self.rebuild();
            }
            Event::NewMail { id, name, count, previews } => {
                if self.notifications {
                    let msg = notify::compose(&name, count, &previews);
                    let proxy = self.proxy.clone();
                    notify::show(&msg, self.sound, move || {
                        let _ = proxy.send_event(UserEvent::OpenAccount(id.clone()));
                    });
                } else if self.sound {
                    notify::play_sound();
                }
            }
            Event::State { id, state } => {
                if let Some(row) = self.accounts.iter_mut().find(|r| r.info.id == id) {
                    if row.state != state {
                        row.state = state;
                        row.refresh_item();
                    }
                }
                self.refresh_tray();
            }
        }
    }

    /// Menüauswahl. Rückgabe `true` = Programm beenden.
    fn on_menu(&mut self, id: MenuId) -> bool {
        if let Some(&idx) = self.by_menu_id.get(&id) {
            self.open_account(idx);
        } else if id == *self.fixed.ack_all.id() {
            self.send(Command::Acknowledge(None));
        } else if id == *self.fixed.check.id() {
            self.send(Command::CheckNow);
        } else if id == *self.fixed.manage.id() {
            self.launch_setup();
        } else if id == *self.fixed.autostart.id() {
            let want = self.fixed.autostart.is_checked();
            if let Err(e) = platform::set_autostart(want) {
                platform::error_box(&e);
            }
            self.fixed.autostart.set_checked(platform::autostart_enabled());
        } else if id == *self.fixed.notifications.id() {
            self.notifications = self.fixed.notifications.is_checked();
            let on = self.notifications;
            if let Err(e) = config::update(|c| c.notifications = on) {
                platform::error_box(&e);
            }
        } else if id == *self.fixed.sound.id() {
            self.sound = self.fixed.sound.is_checked();
            let on = self.sound;
            if let Err(e) = config::update(|c| c.sound = on) {
                platform::error_box(&e);
            }
        } else if id == *self.fixed.lang_de.id() {
            self.switch_language(Lang::De);
        } else if id == *self.fixed.lang_en.id() {
            self.switch_language(Lang::En);
        } else if id == *self.fixed.quit.id() {
            self.send(Command::Quit);
            self.tray = None;
            return true;
        }
        false
    }

    /// Rückgabe `true` = Programm beenden.
    fn handle(&mut self, _el: &ActiveEventLoop, event: UserEvent) -> bool {
        match event {
            UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }) => self.on_left_click(),
            // Vor dem Öffnen des Menüs: hell/dunkel neu prüfen, falls das System umgestellt wurde.
            UserEvent::Tray(_) => platform::refresh_menu_theme(),
            UserEvent::Menu(e) => return self.on_menu(e.id),
            UserEvent::Mail(e) => self.on_mail_event(e),
            UserEvent::OpenAccount(id) => {
                if let Some(idx) = self.accounts.iter().position(|a| a.info.id == id) {
                    self.open_account(idx);
                }
            }
            UserEvent::SetupClosed => {
                self.setup_running = false;
                self.send(Command::Reload);
            }
        }
        false
    }
}
