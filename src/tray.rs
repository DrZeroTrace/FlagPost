//! Symbol im Infobereich – eine Oberfläche, zwei Umsetzungen:
//! Windows über `tray-icon`, Linux über StatusNotifierItem (D-Bus, `ksni`).
//! Die Programmlogik sieht nur [`Model`] (was angezeigt wird) und [`Action`] (was angeklickt wurde).

use crate::i18n::{self, Lang};
use crate::icon::Look;
use crate::tr;

/// Windows begrenzt Tooltips auf 127 Zeichen; unter Linux halten wir uns an dieselbe Länge.
pub const TOOLTIP_MAX: usize = 127;

/// Eine Zeile pro Konto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub right: String,
    pub look: Look,
    /// „Absender — Betreff“ der neuesten ungelesenen Mails (leer = keine Vorschau).
    pub previews: Vec<String>,
    /// Weitere ungelesene Mails, die nicht einzeln gezeigt werden.
    pub more: usize,
}

/// Alles, was Symbol und Menü zeigen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub look: Look,
    pub tooltip: String,
    pub rows: Vec<Row>,
    /// Hinweis statt Kontenliste (kein Konto / Fehler in der Konfiguration).
    pub hint: Option<String>,
    pub ack_enabled: bool,
    pub autostart: bool,
    pub notifications: bool,
    pub sound: bool,
    pub menu_preview: bool,
    pub lang: Lang,
}

/// Was der Nutzer am Symbol getan hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Linksklick auf das Symbol.
    Activate,
    Account(usize),
    AckAll,
    Check,
    Manage,
    ToggleAutostart,
    ToggleNotifications,
    ToggleSound,
    ToggleMenuPreview,
    Language(Lang),
    Quit,
}

pub type Handler = std::sync::Arc<dyn Fn(Action) + Send + Sync>;

struct Texts {
    ack_all: &'static str,
    check: &'static str,
    manage: &'static str,
    autostart: &'static str,
    notifications: &'static str,
    sound: &'static str,
    menu_preview: &'static str,
    language: &'static str,
    quit: &'static str,
}

fn texts() -> Texts {
    Texts {
        ack_all: tr!("Alle als gesehen markieren", "Mark all as seen"),
        check: tr!("Jetzt prüfen", "Check now"),
        manage: tr!("Konten verwalten …", "Manage accounts …"),
        autostart: crate::platform::autostart_label(),
        notifications: tr!("Benachrichtigungen", "Notifications"),
        sound: tr!("Ton bei neuer Mail", "Sound on new mail"),
        menu_preview: tr!("Vorschau im Menü", "Preview in menu"),
        language: "Sprache / Language",
        quit: tr!("Beenden", "Quit"),
    }
}

/// Einrückung der Vorschauzeilen unter ihrem Konto.
const INDENT: &str = "      ";

fn preview_label(line: &str) -> String {
    format!("{INDENT}{line}")
}

fn more_label(n: usize) -> String {
    match (i18n::get(), n) {
        (Lang::De, 1) => format!("{INDENT}… und 1 weitere"),
        (Lang::De, n) => format!("{INDENT}… und {n} weitere"),
        (Lang::En, 1) => format!("{INDENT}… and 1 more"),
        (Lang::En, n) => format!("{INDENT}… and {n} more"),
    }
}

// ------------------------------------------------------------------ Windows

#[cfg(any(windows, mf_win_check))]
mod imp {
    use super::{more_label, preview_label, texts, Action, Handler, Model};
    use crate::i18n::Lang;
    use crate::icon::{self, Look};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tray_icon::menu::{
        CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
    };
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    fn menu_icon(look: Look) -> Option<MenuIcon> {
        const SIZE: u32 = 16;
        MenuIcon::from_rgba(icon::render_rgba(look, SIZE), SIZE, SIZE).ok()
    }

    /// `&` würde im Windows-Menü als Tastenkürzel-Markierung gelten.
    fn escape(s: &str) -> String {
        s.replace('&', "&&")
    }

    fn row_text(r: &super::Row) -> String {
        format!("{}\t{}", escape(&r.name), r.right)
    }

    struct Fixed {
        ack_all: MenuItem,
        check: MenuItem,
        manage: MenuItem,
        autostart: CheckMenuItem,
        notifications: CheckMenuItem,
        sound: CheckMenuItem,
        menu_preview: CheckMenuItem,
        language: Submenu,
        lang_de: CheckMenuItem,
        lang_en: CheckMenuItem,
        quit: MenuItem,
    }

    impl Fixed {
        fn new() -> Fixed {
            let lang_de = CheckMenuItem::new(Lang::De.native_name(), true, false, None);
            let lang_en = CheckMenuItem::new(Lang::En.native_name(), true, false, None);
            let language = Submenu::new("", true);
            let _ = language.append_items(&[&lang_de, &lang_en]);
            Fixed {
                ack_all: MenuItem::new("", false, None),
                check: MenuItem::new("", true, None),
                manage: MenuItem::new("", true, None),
                autostart: CheckMenuItem::new("", true, false, None),
                notifications: CheckMenuItem::new("", true, false, None),
                sound: CheckMenuItem::new("", true, false, None),
                menu_preview: CheckMenuItem::new("", true, false, None),
                language,
                lang_de,
                lang_en,
                quit: MenuItem::new("", true, None),
            }
        }

        fn apply(&self, m: &Model) {
            let t = texts();
            self.ack_all.set_text(t.ack_all);
            self.ack_all.set_enabled(m.ack_enabled);
            self.check.set_text(t.check);
            self.manage.set_text(t.manage);
            self.autostart.set_text(t.autostart);
            self.autostart.set_checked(m.autostart);
            self.notifications.set_text(t.notifications);
            self.notifications.set_checked(m.notifications);
            self.sound.set_text(t.sound);
            self.sound.set_checked(m.sound);
            self.menu_preview.set_text(t.menu_preview);
            self.menu_preview.set_checked(m.menu_preview);
            self.language.set_text(t.language);
            self.lang_de.set_checked(m.lang == Lang::De);
            self.lang_en.set_checked(m.lang == Lang::En);
            self.quit.set_text(t.quit);
        }

        fn actions(&self) -> Vec<(MenuId, Action)> {
            vec![
                (self.ack_all.id().clone(), Action::AckAll),
                (self.check.id().clone(), Action::Check),
                (self.manage.id().clone(), Action::Manage),
                (self.autostart.id().clone(), Action::ToggleAutostart),
                (self.notifications.id().clone(), Action::ToggleNotifications),
                (self.sound.id().clone(), Action::ToggleSound),
                (self.menu_preview.id().clone(), Action::ToggleMenuPreview),
                (self.lang_de.id().clone(), Action::Language(Lang::De)),
                (self.lang_en.id().clone(), Action::Language(Lang::En)),
                (self.quit.id().clone(), Action::Quit),
            ]
        }
    }

    pub struct Tray {
        icon: Option<tray_icon::TrayIcon>,
        fixed: Fixed,
        rows: Vec<IconMenuItem>,
        ids: Arc<Mutex<HashMap<MenuId, Action>>>,
        shown: Option<Model>,
    }

    impl Tray {
        pub fn new(model: &Model, on_action: Handler) -> Result<Tray, String> {
            let ids: Arc<Mutex<HashMap<MenuId, Action>>> = Arc::default();

            let h = on_action.clone();
            TrayIconEvent::set_event_handler(Some(move |e| match e {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => h(Action::Activate),
                // Vor dem Öffnen des Menüs: hell/dunkel neu prüfen, falls das System umgestellt wurde.
                _ => crate::platform::refresh_menu_theme(),
            }));
            let map = ids.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
                let action = map.lock().ok().and_then(|m| m.get(&e.id).copied());
                if let Some(a) = action {
                    on_action(a);
                }
            })));
            crate::platform::follow_system_menu_theme();

            let mut tray = Tray {
                icon: None,
                fixed: Fixed::new(),
                rows: Vec::new(),
                ids,
                shown: None,
            };
            let menu = tray.build_menu(model);
            let icon = TrayIconBuilder::new()
                .with_icon(icon::tray_icon(model.look))
                .with_tooltip(&model.tooltip)
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .build()
                .map_err(|e| {
                    crate::trf!(
                        "Tray-Symbol konnte nicht erstellt werden: {e}",
                        "Could not create tray icon: {e}"
                    )
                })?;
            tray.icon = Some(icon);
            tray.shown = Some(model.clone());
            Ok(tray)
        }

        fn build_menu(&mut self, m: &Model) -> Menu {
            let menu = Menu::new();
            let mut ids: HashMap<MenuId, Action> = self.fixed.actions().into_iter().collect();
            self.rows.clear();
            match &m.hint {
                Some(hint) => {
                    let _ = menu.append(&MenuItem::new(escape(hint), false, None));
                }
                None => {
                    for (i, r) in m.rows.iter().enumerate() {
                        let item = IconMenuItem::new(row_text(r), true, menu_icon(r.look), None);
                        let _ = menu.append(&item);
                        ids.insert(item.id().clone(), Action::Account(i));
                        self.rows.push(item);
                        for line in &r.previews {
                            let p = MenuItem::new(escape(&preview_label(line)), true, None);
                            let _ = menu.append(&p);
                            ids.insert(p.id().clone(), Action::Account(i));
                        }
                        if r.more > 0 {
                            let _ = menu.append(&MenuItem::new(more_label(r.more), false, None));
                        }
                    }
                }
            }
            self.fixed.apply(m);
            let f = &self.fixed;
            let _ = menu.append_items(&[
                &PredefinedMenuItem::separator(),
                &f.ack_all,
                &f.check,
                &PredefinedMenuItem::separator(),
                &f.manage,
                &f.autostart,
                &f.notifications,
                &f.sound,
                &f.menu_preview,
                &f.language,
                &PredefinedMenuItem::separator(),
                &f.quit,
            ]);
            if let Ok(mut map) = self.ids.lock() {
                *map = ids;
            }
            menu
        }

        pub fn update(&mut self, m: &Model) {
            let Some(icon) = &self.icon else { return };
            let Some(old) = &self.shown else { return };
            if old == m {
                return;
            }
            if old.look != m.look {
                let _ = icon.set_icon(Some(icon::tray_icon(m.look)));
            }
            if old.tooltip != m.tooltip {
                let _ = icon.set_tooltip(Some(&m.tooltip));
            }
            // Gleicher Aufbau → nur Texte/Symbole tauschen; sonst Menü neu bauen.
            let same_shape = old.hint == m.hint
                && old.lang == m.lang
                && old.rows.len() == m.rows.len()
                && old
                    .rows
                    .iter()
                    .zip(&m.rows)
                    .all(|(a, b)| a.name == b.name && a.previews == b.previews && a.more == b.more);
            if same_shape {
                for ((item, new), prev) in self.rows.iter().zip(&m.rows).zip(&old.rows) {
                    if new != prev {
                        item.set_text(row_text(new));
                        item.set_icon(menu_icon(new.look));
                    }
                }
                self.fixed.apply(m);
            } else {
                let menu = self.build_menu(m);
                if let Some(icon) = &self.icon {
                    icon.set_menu(Some(Box::new(menu)));
                }
            }
            self.shown = Some(m.clone());
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            TrayIconEvent::set_event_handler(None::<fn(TrayIconEvent)>);
            MenuEvent::set_event_handler(None);
        }
    }

    pub fn wait_for_shutdown(_t: Tray) {}
}

// ------------------------------------------------------------------ Linux

#[cfg(all(unix, not(mf_win_check)))]
mod imp {
    use super::{more_label, preview_label, texts, Action, Handler, Model};
    use crate::i18n::Lang;
    use crate::icon::{self, Look};
    use ksni::blocking::TrayMethods;
    use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};

    /// Größen, aus denen das Panel die passende wählt.
    const SIZES: [u32; 5] = [16, 22, 24, 32, 48];

    /// RGBA → ARGB32 in Netzwerk-Bytereihenfolge (so will es StatusNotifierItem).
    fn pixmap(look: Look, size: u32) -> ksni::Icon {
        let mut data = icon::render_rgba(look, size);
        for px in data.chunks_exact_mut(4) {
            px.rotate_right(1);
        }
        ksni::Icon {
            width: size as i32,
            height: size as i32,
            data,
        }
    }

    fn menu_png(look: Look) -> Vec<u8> {
        const SIZE: u32 = 16;
        crate::notify::encode_png(&icon::render_rgba(look, SIZE), SIZE, SIZE)
    }

    /// `_` würde in DBusMenu als Tastenkürzel-Markierung gelten.
    fn escape(s: &str) -> String {
        s.replace('_', "__")
    }

    fn is_cinnamon() -> bool {
        std::env::var("XDG_CURRENT_DESKTOP")
            .map(|d| {
                d.split(':')
                    .any(|p| p.eq_ignore_ascii_case("X-Cinnamon") || p.eq_ignore_ascii_case("Cinnamon"))
            })
            .unwrap_or(false)
    }

    struct Sni {
        model: Model,
        on_action: Handler,
        icons: [(Look, Vec<ksni::Icon>); 3],
    }

    impl Sni {
        fn item(&self, label: &str, enabled: bool, action: Action) -> MenuItem<Self> {
            StandardItem {
                label: escape(label),
                enabled,
                activate: Box::new(move |t: &mut Self| (t.on_action)(action)),
                ..Default::default()
            }
            .into()
        }

        fn check(&self, label: &str, checked: bool, action: Action) -> MenuItem<Self> {
            CheckmarkItem {
                label: escape(label),
                checked,
                activate: Box::new(move |t: &mut Self| (t.on_action)(action)),
                ..Default::default()
            }
            .into()
        }
    }

    impl ksni::Tray for Sni {
        fn id(&self) -> String {
            "flagpost".into()
        }

        fn title(&self) -> String {
            // Cinnamon ordnet die Symbole alphabetisch nach diesem Namen (der Tooltip zeigt ihn nicht).
            // Mit führender Ziffer steht die Fahne vorne in der Gruppe, z. B. vor Bluetooth.
            if is_cinnamon() {
                "0 FlagPost".into()
            } else {
                "FlagPost".into()
            }
        }

        fn category(&self) -> ksni::Category {
            ksni::Category::Communications
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icons
                .iter()
                .find(|(l, _)| *l == self.model.look)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: self.model.tooltip.clone(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            (self.on_action)(Action::Activate);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let m = &self.model;
            let t = texts();
            let mut items: Vec<MenuItem<Self>> = Vec::new();
            match &m.hint {
                Some(hint) => items.push(self.item(hint, false, Action::Manage)),
                None => {
                    for (i, r) in m.rows.iter().enumerate() {
                        items.push(
                            StandardItem {
                                label: format!("{}  ·  {}", escape(&r.name), escape(&r.right)),
                                icon_data: menu_png(r.look),
                                activate: Box::new(move |t: &mut Self| (t.on_action)(Action::Account(i))),
                                ..Default::default()
                            }
                            .into(),
                        );
                        for line in &r.previews {
                            items.push(self.item(&preview_label(line), true, Action::Account(i)));
                        }
                        if r.more > 0 {
                            items.push(self.item(&more_label(r.more), false, Action::Account(i)));
                        }
                    }
                }
            }
            items.push(MenuItem::Separator);
            items.push(self.item(t.ack_all, m.ack_enabled, Action::AckAll));
            items.push(self.item(t.check, true, Action::Check));
            items.push(MenuItem::Separator);
            items.push(self.item(t.manage, true, Action::Manage));
            items.push(self.check(t.autostart, m.autostart, Action::ToggleAutostart));
            items.push(self.check(t.notifications, m.notifications, Action::ToggleNotifications));
            items.push(self.check(t.sound, m.sound, Action::ToggleSound));
            items.push(self.check(t.menu_preview, m.menu_preview, Action::ToggleMenuPreview));
            items.push(
                SubMenu {
                    label: t.language.into(),
                    submenu: vec![
                        self.check(Lang::De.native_name(), m.lang == Lang::De, Action::Language(Lang::De)),
                        self.check(Lang::En.native_name(), m.lang == Lang::En, Action::Language(Lang::En)),
                    ],
                    ..Default::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);
            items.push(self.item(t.quit, true, Action::Quit));
            items
        }
    }

    pub struct Tray {
        handle: ksni::blocking::Handle<Sni>,
    }

    impl Tray {
        pub fn new(model: &Model, on_action: Handler) -> Result<Tray, String> {
            let icons = [Look::Idle, Look::NewMail, Look::Offline]
                .map(|l| (l, SIZES.iter().map(|&s| pixmap(l, s)).collect::<Vec<_>>()));
            let sni = Sni {
                model: model.clone(),
                on_action,
                icons,
            };
            // Beim Autostart ist die Leiste evtl. noch nicht da – dann warten statt abbrechen.
            let handle = sni.assume_sni_available(true).spawn().map_err(|e| {
                crate::trf!(
                    "Infobereich nicht erreichbar (StatusNotifierItem): {e}",
                    "System tray not reachable (StatusNotifierItem): {e}"
                )
            })?;
            Ok(Tray { handle })
        }

        pub fn update(&mut self, m: &Model) {
            let m = m.clone();
            self.handle.update(move |t: &mut Sni| {
                if t.model != m {
                    t.model = m;
                }
            });
        }
    }

    /// Symbol sauber abmelden, bevor das Programm endet.
    pub fn wait_for_shutdown(t: Tray) {
        t.handle.shutdown().wait();
    }
}

pub use imp::{wait_for_shutdown, Tray};

/// Kürzt auf `max` Zeichen (mit „…“).
pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Aktive Sprache – für das Modell.
pub fn lang() -> Lang {
    i18n::get()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zeigt Symbol, Menü und eine Benachrichtigung mit Beispieldaten (manuell, braucht eine Leiste):
    /// `FLAGPOST_PREVIEW_SECS=60 cargo test preview_tray -- --ignored`
    #[test]
    #[ignore]
    fn preview_tray() {
        let en = std::env::var("FLAGPOST_PREVIEW_LANG").as_deref() == Ok("en");
        i18n::set(if en { Lang::En } else { Lang::De });
        let row = |name: &str, right: &str, look, previews: &[&str], more| Row {
            name: name.into(),
            right: right.into(),
            look,
            previews: previews.iter().map(|p| p.to_string()).collect(),
            more,
        };
        let model = Model {
            look: Look::NewMail,
            tooltip: if en {
                "FlagPost – 4 new messages (Personal 3 · Work 1)"
            } else {
                "FlagPost – 4 neue E-Mails (Privat 3 · Arbeit 1)"
            }
            .into(),
            rows: if en {
                vec![
                    row(
                        "Personal (IONOS)",
                        "3 new",
                        Look::NewMail,
                        &[
                            "Anna Weber — Dinner on Saturday?",
                            "Amazon.de — Your order has shipped",
                            "Stadtwerke — Your December bill",
                        ],
                        2,
                    ),
                    row(
                        "Work (GMX)",
                        "1 new",
                        Look::NewMail,
                        &["Jana Becker — Quote for the January project"],
                        0,
                    ),
                    row("Gmail", "none", Look::Idle, &[], 0),
                ]
            } else {
                vec![
                    row(
                        "Privat (IONOS)",
                        "3 neu",
                        Look::NewMail,
                        &[
                            "Anna Weber — Essen am Samstag?",
                            "Amazon.de — Deine Bestellung wurde versandt",
                            "Stadtwerke — Ihre Rechnung für Dezember",
                        ],
                        2,
                    ),
                    row(
                        "Arbeit (GMX)",
                        "1 neu",
                        Look::NewMail,
                        &["Jana Becker — Angebot für das Projekt im Januar"],
                        0,
                    ),
                    row("Gmail", "keine", Look::Idle, &[], 0),
                ]
            },
            hint: None,
            ack_enabled: true,
            autostart: true,
            notifications: true,
            sound: true,
            menu_preview: true,
            lang: i18n::get(),
        };
        let tray = Tray::new(&model, std::sync::Arc::new(|a| eprintln!("action: {a:?}"))).expect("tray");
        crate::notify::init();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let previews = [crate::mail::MailPreview {
            from: "Jana Becker".into(),
            subject: if en {
                "Quote for the January project"
            } else {
                "Angebot für das Projekt im Januar"
            }
            .into(),
        }];
        let msg = crate::notify::compose("Gmail", 1, &previews);
        crate::notify::show(&msg, false, || eprintln!("clicked"));
        let secs = std::env::var("FLAGPOST_PREVIEW_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20);
        std::thread::sleep(std::time::Duration::from_secs(secs));
        wait_for_shutdown(tray);
    }

    #[test]
    fn truncates_by_chars() {
        assert_eq!(truncate_chars("äöü", 3), "äöü");
        assert_eq!(truncate_chars("äöüß", 3), "äö…");
    }
}
