//! Tray-Symbol, Kontextmenü und Ereignisschleife.

use crate::icon::{self, Look};
use crate::mail::{self, AccountInfo, AccountState, Command, Event};
use crate::platform;
use std::collections::HashMap;
use tokio::sync::mpsc::UnboundedSender;
use tray_icon::menu::{
    CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem,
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
}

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
    quit: MenuItem,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    cmds: UnboundedSender<Command>,
    tray: Option<TrayIcon>,
    fixed: Fixed,
    accounts: Vec<AccountRow>,
    by_menu_id: HashMap<MenuId, usize>,
    config_error: Option<String>,
    setup_running: bool,
    current_look: Option<Look>,
}

pub fn run() -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| format!("Ereignisschleife: {e}"))?;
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

    let p = proxy.clone();
    let cmds = mail::spawn(move |e| {
        let _ = p.send_event(UserEvent::Mail(e));
    })?;

    let fixed = Fixed {
        ack_all: MenuItem::new("Alle als gesehen markieren", false, None),
        check: MenuItem::new("Jetzt prüfen", true, None),
        manage: MenuItem::new("Konten verwalten …", true, None),
        autostart: CheckMenuItem::new("Mit Windows starten", true, platform::autostart_enabled(), None),
        quit: MenuItem::new("Beenden", true, None),
    };

    let mut app = App {
        proxy,
        cmds,
        tray: None,
        fixed,
        accounts: Vec::new(),
        by_menu_id: HashMap::new(),
        config_error: None,
        setup_running: false,
        current_look: None,
    };
    event_loop.run_app(&mut app).map_err(|e| format!("Ereignisschleife: {e}"))
}

fn menu_icon(look: Look) -> Option<MenuIcon> {
    const SIZE: u32 = 16;
    MenuIcon::from_rgba(icon::render_rgba(look, SIZE), SIZE, SIZE).ok()
}

/// `&` würde im Windows-Menü als Tastenkürzel-Markierung gelten.
fn menu_escape(s: &str) -> String {
    s.replace('&', "&&")
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        "E-Mail"
    } else {
        "E-Mails"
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
            AccountState::Connecting => "verbinde …".into(),
            AccountState::Online { fresh, .. } if *fresh > 0 => format!("{fresh} neu"),
            AccountState::Online { unseen, .. } if *unseen > 0 => format!("{unseen} ungelesen"),
            AccountState::Online { .. } => "keine".into(),
            AccountState::Offline(_) => "offline".into(),
            AccountState::AuthFailed(_) => "Anmeldung fehlgeschlagen".into(),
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

impl App {
    fn build_menu(&mut self) -> Menu {
        let menu = Menu::new();
        self.by_menu_id.clear();

        if self.accounts.is_empty() {
            let hint = self
                .config_error
                .as_deref()
                .map(|e| truncate_chars(&format!("Fehler: {e}"), 80))
                .unwrap_or_else(|| "Noch kein Konto eingerichtet".into());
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
            return "FlagPost – kein Konto eingerichtet (Rechtsklick → Konten verwalten)".into();
        }
        let total = self.total_fresh();
        let text = if total > 0 {
            let parts: Vec<String> = self
                .accounts
                .iter()
                .filter(|a| a.fresh() > 0)
                .map(|a| format!("{} {}", a.info.name, a.fresh()))
                .collect();
            format!("FlagPost – {total} neue {} ({})", plural(total), parts.join(" · "))
        } else {
            let problems: Vec<&str> = self
                .accounts
                .iter()
                .filter(|a| matches!(a.state, AccountState::Offline(_) | AccountState::AuthFailed(_)))
                .map(|a| a.info.name.as_str())
                .collect();
            if problems.is_empty() {
                "FlagPost – keine neuen E-Mails".into()
            } else {
                format!("FlagPost – keine neuen E-Mails · Problem: {}", problems.join(", "))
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

    fn create_tray(&mut self) {
        let menu = self.build_menu();
        match TrayIconBuilder::new()
            .with_icon(icon::tray_icon(Look::Offline))
            .with_tooltip("FlagPost – startet …")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
        {
            Ok(t) => {
                self.tray = Some(t);
                self.current_look = Some(Look::Offline);
                self.refresh_tray();
            }
            Err(e) => platform::error_box(&format!("Tray-Symbol konnte nicht erstellt werden:\n{e}")),
        }
    }

    fn open_account(&self, idx: usize) {
        let Some(row) = self.accounts.get(idx) else { return };
        if !row.info.open.trim().is_empty() {
            if let Err(e) = platform::open_target(&row.info.open) {
                platform::error_box(&e);
            }
        }
        let _ = self.cmds.send(Command::Acknowledge(Some(row.info.id.clone())));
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
            Err(e) => return platform::error_box(&format!("Programmpfad unbekannt: {e}")),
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
            Err(e) => platform::error_box(&format!("Kontoverwaltung konnte nicht starten: {e}")),
        }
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

    fn on_menu(&mut self, el: &ActiveEventLoop, id: MenuId) {
        if let Some(&idx) = self.by_menu_id.get(&id) {
            self.open_account(idx);
        } else if id == *self.fixed.ack_all.id() {
            let _ = self.cmds.send(Command::Acknowledge(None));
        } else if id == *self.fixed.check.id() {
            let _ = self.cmds.send(Command::CheckNow);
        } else if id == *self.fixed.manage.id() {
            self.launch_setup();
        } else if id == *self.fixed.autostart.id() {
            let want = self.fixed.autostart.is_checked();
            if let Err(e) = platform::set_autostart(want) {
                platform::error_box(&e);
            }
            self.fixed.autostart.set_checked(platform::autostart_enabled());
        } else if id == *self.fixed.quit.id() {
            let _ = self.cmds.send(Command::Quit);
            self.tray = None;
            el.exit();
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::Init && self.tray.is_none() {
            self.create_tray();
        }
    }

    fn resumed(&mut self, _el: &ActiveEventLoop) {}

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }) => self.on_left_click(),
            UserEvent::Tray(_) => {}
            UserEvent::Menu(e) => self.on_menu(el, e.id),
            UserEvent::Mail(e) => self.on_mail_event(e),
            UserEvent::SetupClosed => {
                self.setup_running = false;
                let _ = self.cmds.send(Command::Reload);
            }
        }
    }
}
