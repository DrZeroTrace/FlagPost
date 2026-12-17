//! Tray-Symbol, Kontextmenü, Sprachauswahl und Ereignisschleife.

use crate::i18n::{self, Lang};
use crate::icon::Look;
use crate::mail::{self, AccountInfo, AccountState, Command, Event};
use crate::picker::{Outcome, Picker};
use crate::tray::{self, Action, Model, Row, Tray};
use crate::{config, notify, platform, tr, trf};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

#[derive(Debug)]
pub enum UserEvent {
    Tray(Action),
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

    let mut app = App {
        proxy,
        tray: None,
        picker: None,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| trf!("Ereignisschleife: {e}", "Event loop: {e}"))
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
            Err(e) => platform::error_box(&trf!(
                "FlagPost konnte nicht starten:\n{e}",
                "FlagPost failed to start:\n{e}"
            )),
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
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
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
            if tray.handle(event) {
                if let Some(t) = self.tray.take() {
                    t.shutdown();
                }
                el.exit();
            }
        }
    }
}

// ------------------------------------------------------------------ Tray-Programm

struct AccountRow {
    info: AccountInfo,
    state: AccountState,
    /// Neueste ungelesene Mails (Absender/Betreff) fürs Menü.
    recent: Vec<mail::MailPreview>,
}

/// Menüzeile einer Mail: „Absender — Betreff“, kurz gehalten.
fn preview_line(p: &mail::MailPreview) -> String {
    let from = tray::truncate_chars(&p.from, 24);
    let subject = if p.subject.is_empty() {
        tr!("(kein Betreff)", "(no subject)").to_owned()
    } else {
        tray::truncate_chars(&p.subject, 44)
    };
    if from.is_empty() {
        subject
    } else {
        format!("{from} — {subject}")
    }
}

fn mails(n: usize) -> String {
    match (i18n::get(), n) {
        (Lang::De, 1) => "1 neue E-Mail".into(),
        (Lang::De, n) => format!("{n} neue E-Mails"),
        (Lang::En, 1) => "1 new message".into(),
        (Lang::En, n) => format!("{n} new messages"),
    }
}

impl AccountRow {
    fn fresh(&self) -> usize {
        match self.state {
            AccountState::Online { fresh, .. } => fresh,
            _ => 0,
        }
    }

    /// Text der rechten Spalte im Menü.
    fn right_label(&self) -> String {
        match &self.state {
            AccountState::Connecting => tr!("verbinde …", "connecting …").into(),
            AccountState::Online { fresh, .. } if *fresh > 0 => trf!("{fresh} neu", "{fresh} new"),
            AccountState::Online { unseen, .. } if *unseen > 0 => {
                trf!("{unseen} ungelesen", "{unseen} unread")
            }
            AccountState::Online { .. } => tr!("keine", "none").into(),
            AccountState::Offline(_) => tr!("offline", "offline").into(),
            AccountState::AuthFailed(_) => tr!("Anmeldung fehlgeschlagen", "login failed").into(),
        }
    }

    fn unseen(&self) -> usize {
        match self.state {
            AccountState::Online { unseen, .. } => unseen,
            _ => 0,
        }
    }

    /// Vorschauzeilen und Zahl der nicht gezeigten ungelesenen Mails.
    fn previews(&self) -> (Vec<String>, usize) {
        if !matches!(self.state, AccountState::Online { .. }) || self.recent.is_empty() {
            return (Vec::new(), 0);
        }
        let lines: Vec<String> = self.recent.iter().map(preview_line).collect();
        let more = self.unseen().saturating_sub(lines.len());
        (lines, more)
    }

    fn look(&self) -> Look {
        match self.state {
            AccountState::Online { fresh, .. } if fresh > 0 => Look::NewMail,
            AccountState::Online { .. } => Look::Idle,
            _ => Look::Offline,
        }
    }
}

struct TrayApp {
    proxy: EventLoopProxy<UserEvent>,
    cmds: UnboundedSender<Command>,
    tray: Option<Tray>,
    accounts: Vec<AccountRow>,
    config_error: Option<String>,
    setup_running: bool,
    started: bool,
    autostart: bool,
    notifications: bool,
    sound: bool,
    menu_preview: bool,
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
            accounts: Vec::new(),
            config_error: None,
            setup_running: false,
            started: false,
            autostart: platform::autostart_enabled(),
            notifications: settings.notifications,
            sound: settings.sound,
            menu_preview: settings.menu_preview,
        };
        let p = app.proxy.clone();
        let handler: tray::Handler = Arc::new(move |a| {
            let _ = p.send_event(UserEvent::Tray(a));
        });
        app.tray = Some(Tray::new(&app.model(), handler)?);
        Ok(app)
    }

    fn shutdown(mut self) {
        self.send(Command::Quit);
        if let Some(t) = self.tray.take() {
            tray::wait_for_shutdown(t);
        }
    }

    fn total_fresh(&self) -> usize {
        self.accounts.iter().map(AccountRow::fresh).sum()
    }

    fn overall_look(&self) -> Look {
        if self.total_fresh() > 0 {
            Look::NewMail
        } else if !self.accounts.is_empty()
            && self
                .accounts
                .iter()
                .any(|a| matches!(a.state, AccountState::Online { .. }))
        {
            Look::Idle
        } else {
            Look::Offline
        }
    }

    fn tooltip(&self) -> String {
        if !self.started {
            return tr!("FlagPost – startet …", "FlagPost – starting …").into();
        }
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
        tray::truncate_chars(&text, tray::TOOLTIP_MAX)
    }

    fn model(&self) -> Model {
        let hint = if self.accounts.is_empty() {
            Some(match self.config_error.as_deref() {
                Some(e) => tray::truncate_chars(&trf!("Fehler: {e}", "Error: {e}"), 80),
                None => tr!("Noch kein Konto eingerichtet", "No account set up yet").into(),
            })
        } else {
            None
        };
        Model {
            look: self.overall_look(),
            tooltip: self.tooltip(),
            rows: self
                .accounts
                .iter()
                .map(|a| {
                    let (previews, more) = if self.menu_preview {
                        a.previews()
                    } else {
                        (Vec::new(), 0)
                    };
                    Row {
                        name: a.info.name.clone(),
                        right: a.right_label(),
                        look: a.look(),
                        previews,
                        more,
                    }
                })
                .collect(),
            hint,
            ack_enabled: self.total_fresh() > 0,
            autostart: self.autostart,
            notifications: self.notifications,
            sound: self.sound,
            menu_preview: self.menu_preview,
            lang: tray::lang(),
        }
    }

    fn refresh(&mut self) {
        let model = self.model();
        if let Some(t) = self.tray.as_mut() {
            t.update(&model);
        }
    }

    fn send(&self, cmd: Command) {
        let _ = self.cmds.send(cmd);
    }

    fn open_account(&self, idx: usize) {
        let Some(row) = self.accounts.get(idx) else {
            return;
        };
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
    }

    fn on_mail_event(&mut self, ev: Event) {
        match ev {
            Event::ConfigError(e) => {
                self.started = true;
                self.config_error = Some(e);
            }
            Event::Accounts(list) => {
                self.started = true;
                if !list.is_empty() {
                    self.config_error = None;
                }
                self.accounts = list
                    .into_iter()
                    .map(|info| AccountRow {
                        info,
                        state: AccountState::Connecting,
                        recent: Vec::new(),
                    })
                    .collect();
            }
            Event::NewMail {
                id,
                name,
                count,
                previews,
            } => {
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
            Event::Recent { id, items } => {
                if let Some(row) = self.accounts.iter_mut().find(|r| r.info.id == id) {
                    row.recent = items;
                }
            }
            Event::State { id, state } => {
                if let Some(row) = self.accounts.iter_mut().find(|r| r.info.id == id) {
                    row.state = state;
                }
            }
        }
    }

    /// Menüauswahl. Rückgabe `true` = Programm beenden.
    fn on_action(&mut self, action: Action) -> bool {
        match action {
            Action::Activate => self.on_left_click(),
            Action::Account(idx) => self.open_account(idx),
            Action::AckAll => self.send(Command::Acknowledge(None)),
            Action::Check => self.send(Command::CheckNow),
            Action::Manage => self.launch_setup(),
            Action::ToggleAutostart => {
                if let Err(e) = platform::set_autostart(!self.autostart) {
                    platform::error_box(&e);
                }
                self.autostart = platform::autostart_enabled();
            }
            Action::ToggleNotifications => {
                self.notifications = !self.notifications;
                let on = self.notifications;
                if let Err(e) = config::update(|c| c.notifications = on) {
                    platform::error_box(&e);
                }
            }
            Action::ToggleSound => {
                self.sound = !self.sound;
                let on = self.sound;
                if let Err(e) = config::update(|c| c.sound = on) {
                    platform::error_box(&e);
                }
            }
            Action::ToggleMenuPreview => {
                self.menu_preview = !self.menu_preview;
                let on = self.menu_preview;
                if let Err(e) = config::update(|c| c.menu_preview = on) {
                    platform::error_box(&e);
                }
            }
            Action::Language(lang) => self.switch_language(lang),
            Action::Quit => return true,
        }
        false
    }

    /// Rückgabe `true` = Programm beenden.
    fn handle(&mut self, event: UserEvent) -> bool {
        match event {
            UserEvent::Tray(a) => {
                if self.on_action(a) {
                    return true;
                }
            }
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
        self.refresh();
        false
    }
}
