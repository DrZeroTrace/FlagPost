//! Kontoverwaltung als Fenster (`FlagPost.exe --setup`).
//!
//! Läuft als eigener Prozess. Nach dem Speichern erkennt das Tray-Programm die
//! geänderte Konfiguration selbst und verbindet die Konten neu.

use crate::config::{self, Account, Config, DEFAULT_MAILBOX, DEFAULT_PORT};
use crate::icon::{self, Look};
use crate::providers::{self, Detection, Login};
use crate::{mail, platform, secret, tr, trf};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, TextureHandle, Vec2};
use std::sync::mpsc::{self, Receiver, Sender};

const BG: Color32 = Color32::from_rgb(0x0F, 0x11, 0x15);
const CARD: Color32 = Color32::from_rgb(0x18, 0x1C, 0x22);
const CARD_HOVER: Color32 = Color32::from_rgb(0x1E, 0x24, 0x2B);
const FIELD: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x10);
const BORDER: Color32 = Color32::from_rgb(0x2A, 0x30, 0x38);
const ACCENT: Color32 = Color32::from_rgb(0x00, 0xF5, 0xA0);
const ACCENT_DARK: Color32 = Color32::from_rgb(0x00, 0x3D, 0x29);
const TEXT: Color32 = Color32::from_rgb(0xF2, 0xF5, 0xF8);
const MUTED: Color32 = Color32::from_rgb(0x9A, 0xA6, 0xB4);
const DIM: Color32 = Color32::from_rgb(0x66, 0x71, 0x7F);
const OK: Color32 = Color32::from_rgb(0x43, 0xA0, 0x47);
const WARN: Color32 = Color32::from_rgb(0xF5, 0xB7, 0x31);
const ERR: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x5F);

pub const WIDTH: f32 = 780.0;
pub const HEIGHT: f32 = 660.0;

/// Ergebnis einer Hintergrundaufgabe (Anbieter-Erkennung oder Verbindungstest).
enum JobResult {
    Detected {
        email: String,
        detection: Detection,
    },
    Tested {
        result: Result<usize, String>,
        then_save: bool,
    },
}

#[derive(Clone, PartialEq)]
enum Status {
    Idle,
    Busy(String),
    Ok(String),
    Error(String),
}

/// Formularinhalt.
#[derive(Clone, Default)]
struct Form {
    /// `None` = neues Konto.
    editing: Option<String>,
    email: String,
    name: String,
    password: String,
    host: String,
    port: String,
    mailbox: String,
    open: String,
    detected_for: String,
    provider: Option<&'static providers::Provider>,
    hoster: Option<String>,
    name_touched: bool,
}

impl Form {
    fn new_account() -> Form {
        Form {
            port: DEFAULT_PORT.to_string(),
            mailbox: DEFAULT_MAILBOX.into(),
            ..Form::default()
        }
    }

    fn from_account(acc: &Account) -> Form {
        let provider = providers::PROVIDERS.iter().find(|p| p.imap.0 == acc.host);
        Form {
            editing: Some(acc.id.clone()),
            email: acc.username.clone(),
            name: acc.name.clone(),
            password: String::new(),
            host: acc.host.clone(),
            port: acc.port.to_string(),
            mailbox: acc.mailbox.clone(),
            open: acc.open.clone(),
            detected_for: acc.username.clone(),
            provider,
            hoster: None,
            name_touched: true,
        }
    }

    fn to_account(&self) -> Result<Account, String> {
        let port = self
            .port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .ok_or_else(|| tr!("Ungültiger Port", "Invalid port").to_owned())?;
        let acc = Account {
            id: self.editing.clone().unwrap_or_else(config::new_id),
            name: self.name.trim().to_owned(),
            host: self
                .host
                .trim()
                .trim_start_matches("imaps://")
                .trim_start_matches("imap://")
                .trim_end_matches('/')
                .to_ascii_lowercase(),
            port,
            username: self.email.trim().to_owned(),
            mailbox: self.mailbox.trim().to_owned(),
            open: self.open.trim().to_owned(),
        };
        if !acc.open.is_empty() && !platform::is_safe_open_target(&acc.open) {
            return Err(tr!(
                "„Öffnen“ muss eine https://-Adresse oder eine vorhandene Datei sein",
                "“Open” must be an https:// address or an existing file"
            )
            .into());
        }
        acc.validate()?;
        Ok(acc)
    }

    fn apply_detection(&mut self, detection: &Detection) {
        self.provider = None;
        self.hoster = None;
        let (host, port, open, name) = match detection {
            Detection::Known(p) | Detection::ViaMx { provider: p, .. } => {
                self.provider = Some(p);
                (p.imap.0.to_owned(), p.imap.1, p.webmail.to_owned(), p.name.to_owned())
            }
            Detection::MxHost { hoster, host } => {
                self.hoster = Some((*hoster).to_owned());
                (host.clone(), DEFAULT_PORT, String::new(), (*hoster).to_owned())
            }
            Detection::Unknown => {
                let domain = self
                    .email
                    .rsplit_once('@')
                    .map(|(_, d)| d.to_ascii_lowercase())
                    .unwrap_or_default();
                (format!("imap.{domain}"), DEFAULT_PORT, String::new(), String::new())
            }
        };
        self.host = host;
        self.port = port.to_string();
        self.open = open;
        if !self.name_touched && !name.is_empty() {
            self.name = name;
        }
    }
}

pub struct AccountsApp {
    cfg: Config,
    form: Form,
    status: Status,
    show_password: bool,
    confirm_delete: bool,
    load_error: Option<String>,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    icons: Option<[TextureHandle; 2]>,
}

impl AccountsApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> AccountsApp {
        apply_theme(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        let (cfg, load_error) = match config::load() {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let form = cfg
            .accounts
            .first()
            .map(Form::from_account)
            .unwrap_or_else(Form::new_account);
        AccountsApp {
            cfg,
            form,
            status: Status::Idle,
            show_password: false,
            confirm_delete: false,
            load_error,
            tx,
            rx,
            icons: None,
        }
    }

    fn icons(&mut self, ctx: &egui::Context) -> [TextureHandle; 2] {
        self.icons
            .get_or_insert_with(|| {
                let load = |name: &str, look: Look| {
                    let rgba = icon::render_rgba(look, 64);
                    let img = egui::ColorImage::from_rgba_unmultiplied([64, 64], &rgba);
                    ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
                };
                [load("flag-red", Look::NewMail), load("flag-green", Look::Idle)]
            })
            .clone()
    }

    fn spawn_detect(&mut self, ctx: &egui::Context) {
        let email = self.form.email.trim().to_owned();
        if email == self.form.detected_for || !email.contains('@') {
            return;
        }
        self.form.detected_for = email.clone();
        self.status = Status::Busy(tr!("Suche Servereinstellungen …", "Looking up server settings …").into());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let detection = match runtime() {
                Ok(rt) => rt.block_on(providers::detect(&email)),
                Err(_) => Detection::Unknown,
            };
            let _ = tx.send(JobResult::Detected { email, detection });
            ctx.request_repaint();
        });
    }

    fn spawn_test(&mut self, ctx: &egui::Context, then_save: bool) {
        let acc = match self.form.to_account() {
            Ok(a) => a,
            Err(e) => {
                self.status = Status::Error(e);
                return;
            }
        };
        let password = if self.form.password.is_empty() {
            match self.form.editing.as_deref().map(secret::get) {
                Some(Ok(pw)) => pw,
                _ => {
                    self.status = Status::Error(tr!("Bitte Passwort eingeben", "Please enter a password").into());
                    return;
                }
            }
        } else {
            self.form.password.clone()
        };
        let (host, port) = (acc.host.clone(), acc.port);
        self.status = Status::Busy(trf!(
            "Teste Verbindung zu {host}:{port} …",
            "Testing connection to {host}:{port} …"
        ));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match runtime() {
                Ok(rt) => rt.block_on(mail::test_account(&acc, &password)),
                Err(e) => Err(e),
            };
            let _ = tx.send(JobResult::Tested { result, then_save });
            ctx.request_repaint();
        });
    }

    fn save(&mut self) {
        let acc = match self.form.to_account() {
            Ok(a) => a,
            Err(e) => {
                self.status = Status::Error(e);
                return;
            }
        };
        let is_new = self.form.editing.is_none();
        if is_new && self.form.password.is_empty() {
            self.status = Status::Error(tr!("Bitte Passwort eingeben", "Please enter a password").into());
            return;
        }
        if !self.form.password.is_empty() {
            if let Err(e) = secret::set(&acc.id, &self.form.password) {
                self.status = Status::Error(e);
                return;
            }
        }
        let mut cfg = self.cfg.clone();
        match cfg.accounts.iter_mut().find(|a| a.id == acc.id) {
            Some(existing) => *existing = acc.clone(),
            None => cfg.accounts.push(acc.clone()),
        }
        match config::save(&cfg) {
            Ok(()) => {
                self.cfg = cfg;
                self.form = Form::from_account(&acc);
                let name = &acc.name;
                self.status = Status::Ok(trf!(
                    "„{name}“ gespeichert – die Fahne aktualisiert sich gleich.",
                    "“{name}” saved – the flag updates in a moment."
                ));
            }
            Err(e) => {
                if is_new {
                    let _ = secret::delete(&acc.id);
                }
                self.status = Status::Error(e);
            }
        }
    }

    fn delete(&mut self) {
        let Some(id) = self.form.editing.clone() else {
            return;
        };
        let mut cfg = self.cfg.clone();
        cfg.accounts.retain(|a| a.id != id);
        match config::save(&cfg) {
            Ok(()) => {
                let _ = secret::delete(&id);
                let name = self.form.name.clone();
                self.cfg = cfg;
                self.form = self
                    .cfg
                    .accounts
                    .first()
                    .map(Form::from_account)
                    .unwrap_or_else(Form::new_account);
                self.status = Status::Ok(trf!("„{name}“ entfernt.", "“{name}” removed."));
            }
            Err(e) => self.status = Status::Error(e),
        }
        self.confirm_delete = false;
    }

    fn poll_jobs(&mut self) {
        while let Ok(job) = self.rx.try_recv() {
            match job {
                JobResult::Detected { email, detection } => {
                    if email == self.form.email.trim() {
                        self.form.apply_detection(&detection);
                        self.status = match &detection {
                            Detection::Unknown => Status::Error(
                                tr!(
                                    "Anbieter nicht erkannt – bitte unter „Erweitert“ den Server eintragen.",
                                    "Provider not recognized – please enter the server under “Advanced”."
                                )
                                .into(),
                            ),
                            _ => Status::Idle,
                        };
                    }
                }
                JobResult::Tested { result, then_save } => match result {
                    Ok(n) => {
                        if then_save {
                            self.save();
                        } else {
                            self.status = Status::Ok(trf!(
                                "Verbindung OK – {n} ungelesene E-Mail(s).",
                                "Connection OK – {n} unread message(s)."
                            ));
                        }
                    }
                    Err(e) => self.status = Status::Error(e),
                },
            }
        }
    }

    // ---------------------------------------------------------- Oberfläche

    fn header(&mut self, ui: &mut egui::Ui) {
        let [red, _] = self.icons(ui.ctx());
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&red).fit_to_exact_size(Vec2::splat(30.0)));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("FlagPost").size(21.0).strong().color(TEXT));
                ui.label(
                    RichText::new(tr!("Konten verwalten", "Manage accounts"))
                        .size(13.0)
                        .color(MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Dr.ZeroTrace").size(12.0).color(DIM));
            });
        });
    }

    fn account_list(&mut self, ui: &mut egui::Ui) {
        let [red, green] = self.icons(ui.ctx());
        ui.add_space(4.0);
        ui.label(RichText::new(tr!("KONTEN", "ACCOUNTS")).size(11.0).color(DIM).strong());
        ui.add_space(6.0);
        if let Some(e) = &self.load_error {
            ui.label(RichText::new(e).color(ERR).size(12.0));
        }
        let mut select: Option<usize> = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 52.0)
            .show(ui, |ui| {
                for (i, acc) in self.cfg.accounts.iter().enumerate() {
                    let selected = self.form.editing.as_deref() == Some(acc.id.as_str());
                    let frame = egui::Frame::new()
                        .fill(if selected { CARD_HOVER } else { CARD })
                        .stroke(Stroke::new(
                            if selected { 1.5 } else { 1.0 },
                            if selected { ACCENT } else { BORDER },
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(10, 9));
                    let resp = frame
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let tex = if selected { &red } else { &green };
                                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(22.0)));
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(RichText::new(&acc.name).color(TEXT).strong()).truncate());
                                    ui.add(
                                        egui::Label::new(RichText::new(&acc.username).color(MUTED).size(12.0))
                                            .truncate(),
                                    );
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        select = Some(i);
                    }
                    ui.add_space(6.0);
                }
                if self.cfg.accounts.is_empty() {
                    ui.label(
                        RichText::new(tr!("Noch kein Konto eingerichtet.", "No account set up yet.")).color(MUTED),
                    );
                }
            });
        if let Some(i) = select {
            self.form = Form::from_account(&self.cfg.accounts[i]);
            self.status = Status::Idle;
            self.confirm_delete = false;
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let add = egui::Button::new(
                RichText::new(tr!("+  Konto hinzufügen", "+  Add account"))
                    .color(ACCENT)
                    .strong(),
            )
            .fill(ACCENT_DARK)
            .stroke(Stroke::new(1.0, ACCENT))
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(ui.available_width(), 36.0));
            if ui.add(add).clicked() {
                self.form = Form::new_account();
                self.status = Status::Idle;
                self.confirm_delete = false;
            }
        });
    }

    fn field(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, password: bool) -> egui::Response {
        ui.label(RichText::new(label).size(12.5).color(MUTED));
        ui.add_space(2.0);
        let r = ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(RichText::new(hint).color(DIM))
                .password(password)
                .margin(Margin::symmetric(10, 8))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        r
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let title = if self.form.editing.is_some() {
            tr!("Konto bearbeiten", "Edit account")
        } else {
            tr!("Neues Konto", "New account")
        };
        ui.label(RichText::new(title).size(18.0).strong().color(TEXT));
        ui.add_space(12.0);

        let email = Self::field(
            ui,
            tr!("E-Mail-Adresse", "E-mail address"),
            &mut self.form.email,
            "name@example.com",
            false,
        );
        if email.lost_focus() || (email.changed() && self.form.email.contains('@') && self.form.email.contains('.')) {
            self.spawn_detect(&ctx);
        }

        // Erkannter Anbieter + Hinweis
        if let Some(p) = self.form.provider {
            let (color, text) = match p.login {
                Login::OAuthOnly => (ERR, trf!("{} – nicht unterstützt", "{} – not supported", p.name)),
                _ => (OK, trf!("Erkannt: {}", "Detected: {}", p.name)),
            };
            ui.label(RichText::new(text).color(color).strong());
            if !p.note().is_empty() {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0xF5, 0xB7, 0x31, 18))
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xF5, 0xB7, 0x31, 90)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(p.note()).color(WARN).size(12.5));
                        if !p.help_url.is_empty() {
                            ui.add_space(4.0);
                            let label = match p.login {
                                Login::AppPassword => {
                                    tr!("App-Passwort erstellen ↗", "Create app password ↗")
                                }
                                _ => tr!("Einstellungen öffnen ↗", "Open settings ↗"),
                            };
                            if ui.link(RichText::new(label).color(ACCENT).strong()).clicked() {
                                let _ = platform::open_target(p.help_url);
                            }
                        }
                    });
            }
            ui.add_space(10.0);
        } else if let Some(h) = &self.form.hoster {
            ui.label(
                RichText::new(trf!("Erkannt: {h} (eigene Domain)", "Detected: {h} (custom domain)"))
                    .color(OK)
                    .strong(),
            );
            ui.add_space(10.0);
        }

        if Self::field(
            ui,
            tr!("Anzeigename im Menü", "Display name in menu"),
            &mut self.form.name,
            "Gmail",
            false,
        )
        .changed()
        {
            self.form.name_touched = true;
        }

        let pw_hint = if self.form.editing.is_some() {
            tr!("unverändert lassen", "leave unchanged")
        } else if self
            .form
            .provider
            .map(|p| p.login == Login::AppPassword)
            .unwrap_or(false)
        {
            tr!("App-Passwort", "App password")
        } else {
            tr!("Passwort", "Password")
        };
        ui.label(RichText::new(tr!("Passwort", "Password")).size(12.5).color(MUTED));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let w = ui.available_width() - 96.0;
            ui.add(
                egui::TextEdit::singleline(&mut self.form.password)
                    .hint_text(RichText::new(pw_hint).color(DIM))
                    .password(!self.show_password)
                    .margin(Margin::symmetric(10, 8))
                    .desired_width(w),
            );
            let eye = if self.show_password {
                tr!("Verbergen", "Hide")
            } else {
                tr!("Anzeigen", "Show")
            };
            if ui
                .add(egui::Button::new(RichText::new(eye).color(MUTED).size(13.0)).min_size(Vec2::new(88.0, 34.0)))
                .clicked()
            {
                self.show_password = !self.show_password;
            }
        });
        ui.add_space(10.0);

        egui::CollapsingHeader::new(RichText::new(tr!("Erweitert", "Advanced")).color(MUTED))
            .default_open(self.form.provider.is_none() && !self.form.host.is_empty())
            .show(ui, |ui| {
                ui.columns(2, |c| {
                    Self::field(
                        &mut c[0],
                        tr!("IMAP-Server", "IMAP server"),
                        &mut self.form.host,
                        "imap.example.com",
                        false,
                    );
                    Self::field(&mut c[1], "Port (SSL/TLS)", &mut self.form.port, "993", false);
                });
                ui.columns(2, |c| {
                    Self::field(
                        &mut c[0],
                        tr!("Ordner", "Folder"),
                        &mut self.form.mailbox,
                        "INBOX",
                        false,
                    );
                    Self::field(
                        &mut c[1],
                        tr!("Klick öffnet", "Click opens"),
                        &mut self.form.open,
                        "https://…",
                        false,
                    );
                });
            });

        ui.add_space(8.0);
        match &self.status {
            Status::Idle => {}
            Status::Busy(t) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(t).color(MUTED));
                });
            }
            Status::Ok(t) => {
                ui.label(RichText::new(t).color(OK));
            }
            Status::Error(t) => {
                ui.label(RichText::new(t).color(ERR));
            }
        }
        ui.add_space(8.0);

        let busy = matches!(self.status, Status::Busy(_));
        ui.horizontal(|ui| {
            let save = egui::Button::new(RichText::new(tr!("Speichern", "Save")).color(BG).strong())
                .fill(ACCENT)
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(120.0, 36.0));
            if ui.add_enabled(!busy, save).clicked() {
                self.spawn_test(&ctx, true);
            }
            let test = egui::Button::new(RichText::new(tr!("Verbindung testen", "Test connection")).color(TEXT))
                .fill(CARD_HOVER)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(150.0, 36.0));
            if ui.add_enabled(!busy, test).clicked() {
                self.spawn_test(&ctx, false);
            }
            if matches!(self.status, Status::Error(_))
                && !busy
                && self.form.to_account().is_ok()
                && ui
                    .link(RichText::new(tr!("Trotzdem speichern", "Save anyway")).color(MUTED))
                    .clicked()
            {
                self.save();
            }
            if self.form.editing.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.confirm_delete {
                        tr!("Wirklich löschen?", "Really delete?")
                    } else {
                        tr!("Löschen", "Delete")
                    };
                    let del = egui::Button::new(RichText::new(label).color(ERR))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xFF, 0x5A, 0x5F, 120)))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(110.0, 36.0));
                    if ui.add_enabled(!busy, del).clicked() {
                        if self.confirm_delete {
                            self.delete();
                        } else {
                            self.confirm_delete = true;
                        }
                    }
                });
            }
        });
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        self.poll_jobs();
        egui::Panel::top("header")
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 22,
                right: 22,
                top: 18,
                bottom: 10,
            }))
            .show(ui, |ui| self.header(ui));
        egui::Panel::left("list")
            .resizable(false)
            .exact_size(250.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 22,
                right: 10,
                top: 8,
                bottom: 18,
            }))
            .show(ui, |ui| self.account_list(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 14,
                right: 22,
                top: 8,
                bottom: 18,
            }))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(ui.available_height());
                        egui::ScrollArea::vertical().show(ui, |ui| self.form(ui));
                    });
            });
    }
}

impl eframe::App for AccountsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

/// FlagPost-Farben und Systemschrift (Segoe UI bzw. Linux-Systemschrift) für egui.
fn apply_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let (sys_regular, sys_bold) = crate::platform::ui_fonts();
    let with_env = |var: &str, sys: Vec<std::path::PathBuf>| {
        let mut v: Vec<std::path::PathBuf> = std::env::var_os(var)
            .map(std::path::PathBuf::from)
            .into_iter()
            .collect();
        v.extend(sys);
        v
    };
    let regular = with_env("FLAGPOST_UI_FONT", sys_regular);
    let bold = with_env("FLAGPOST_UI_FONT_BOLD", sys_bold);
    let first = |paths: &[std::path::PathBuf]| paths.iter().find_map(|p| std::fs::read(p).ok());
    if let Some(bytes) = first(&regular) {
        fonts
            .font_data
            .insert("ui".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            list.insert(0, "ui".into());
        }
    }
    if let Some(bytes) = first(&bold) {
        fonts
            .font_data
            .insert("ui-bold".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.insert(
            egui::FontFamily::Name("bold".into()),
            vec!["ui-bold".into(), "ui".into()],
        );
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = CARD;
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0x00, 0xF5, 0xA0, 60);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.inactive.bg_fill = CARD_HOVER;
    v.widgets.inactive.weak_bg_fill = CARD_HOVER;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x25, 0x2C, 0x34);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x25, 0x2C, 0x34);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x3A, 0x42, 0x4C));
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(14.0, 8.0);
        for (style, size) in [
            (egui::TextStyle::Body, 14.5),
            (egui::TextStyle::Button, 14.5),
            (egui::TextStyle::Small, 12.0),
        ] {
            if let Some(f) = s.text_styles.get_mut(&style) {
                f.size = size;
            }
        }
    });
}

/// Öffnet das Fenster. Fehler (z. B. kein OpenGL) → Aufrufer fällt auf die Konsole zurück.
pub fn run() -> Result<(), String> {
    let icon = egui::IconData {
        rgba: icon::render_rgba(Look::NewMail, 64),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(trf!(
                "FlagPost – {}",
                "FlagPost – {}",
                tr!("Konten verwalten", "Manage accounts")
            ))
            .with_inner_size([WIDTH, HEIGHT])
            .with_min_inner_size([700.0, 600.0])
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("FlagPost", options, Box::new(|cc| Ok(Box::new(AccountsApp::new(cc)))))
        .map_err(|e| e.to_string())
}
