//! Konfiguration: Liste der E-Mail-Konten als TOML in %APPDATA%\Dr.ZeroTrace\FlagPost
//! bzw. ~/.config/Dr.ZeroTrace/FlagPost unter Linux.
//! Passwörter stehen NICHT hier, sondern im Passwortspeicher des Systems.

use crate::i18n::Lang;
use crate::trf;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_PORT: u16 = 993;
pub const DEFAULT_MAILBOX: &str = "INBOX";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// Stabile, interne Kennung (Schlüssel für den Passwortspeicher).
    pub id: String,
    /// Anzeigename im Menü, z. B. „Privat (IONOS)“.
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    #[serde(default = "default_mailbox")]
    pub mailbox: String,
    /// Was ein Klick öffnet: Webmail-URL oder Pfad zu einem Mailprogramm. Leer = nichts.
    #[serde(default)]
    pub open: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Oberflächensprache („de“ oder „en“). Fehlt sie, fragt FlagPost beim Start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Benachrichtigung bei neuer Mail (Absender und Betreff).
    #[serde(default = "yes")]
    pub notifications: bool,
    /// Hinweiston bei neuer Mail.
    #[serde(default = "yes")]
    pub sound: bool,
    /// Absender und Betreff ungelesener Mails im Rechtsklick-Menü.
    #[serde(default = "yes")]
    pub menu_preview: bool,
    #[serde(default, rename = "account")]
    pub accounts: Vec<Account>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            language: None,
            notifications: true,
            sound: true,
            menu_preview: true,
            accounts: Vec::new(),
        }
    }
}

fn yes() -> bool {
    true
}

impl Config {
    pub fn lang(&self) -> Option<Lang> {
        self.language.as_deref().and_then(Lang::from_code)
    }
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_mailbox() -> String {
    DEFAULT_MAILBOX.to_owned()
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        })
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Dr.ZeroTrace").join("FlagPost")
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

/// Lädt die Konfiguration. Fehlt die Datei, gibt es eine leere Konfiguration.
pub fn load() -> Result<Config, String> {
    let p = path();
    let raw = match fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => {
            return Err(trf!(
                "{} kann nicht gelesen werden: {}",
                "Cannot read {}: {}",
                p.display(),
                e
            ))
        }
    };
    let cfg: Config =
        toml::from_str(&raw).map_err(|e| trf!("{} ist fehlerhaft: {}", "{} is invalid: {}", p.display(), e))?;
    for acc in &cfg.accounts {
        acc.validate()?;
    }
    Ok(cfg)
}

/// Ändert einzelne Einstellungen und lässt den Rest unverändert.
/// Ist die vorhandene Datei fehlerhaft, wird sie nicht überschrieben.
pub fn update(change: impl FnOnce(&mut Config)) -> Result<(), String> {
    let mut cfg = load()?;
    change(&mut cfg);
    save(&cfg)
}

pub fn save_language(lang: Lang) -> Result<(), String> {
    update(|c| c.language = Some(lang.code().to_owned()))
}

/// Änderungszeitpunkt der Konfigurationsdatei (für das automatische Neuladen).
pub fn modified() -> Option<std::time::SystemTime> {
    fs::metadata(path()).and_then(|m| m.modified()).ok()
}

/// Speichert atomar (erst temporäre Datei, dann umbenennen).
pub fn save(cfg: &Config) -> Result<(), String> {
    for acc in &cfg.accounts {
        acc.validate()?;
    }
    let d = dir();
    fs::create_dir_all(&d).map_err(|e| {
        trf!(
            "{} kann nicht angelegt werden: {}",
            "Cannot create {}: {}",
            d.display(),
            e
        )
    })?;
    let body = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let content = format!(
        "# FlagPost – accounts / Konten\n# Passwords are stored in the {}, not in this file.\n\n{body}",
        crate::secret::STORE_NAME
    );
    let tmp = d.join("config.toml.tmp");
    fs::write(&tmp, content).map_err(|e| trf!("Speichern fehlgeschlagen: {e}", "Saving failed: {e}"))?;
    fs::rename(&tmp, path()).map_err(|e| trf!("Speichern fehlgeschlagen: {e}", "Saving failed: {e}"))
}

/// Erzeugt eine neue, praktisch eindeutige Konto-ID.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}{:04x}{:04x}", nanos, std::process::id() & 0xFFFF, n & 0xFFFF)
}

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

impl Account {
    pub fn validate(&self) -> Result<(), String> {
        let ctx = if self.name.is_empty() {
            &self.username
        } else {
            &self.name
        };
        if self.id.is_empty() || !self.id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(trf!("Konto „{ctx}“: ungültige ID", "Account “{ctx}”: invalid ID"));
        }
        if self.name.trim().is_empty() || has_control(&self.name) {
            return Err(trf!("Konto „{ctx}“: ungültiger Name", "Account “{ctx}”: invalid name"));
        }
        let host_ok = !self.host.is_empty()
            && self.host.len() <= 253
            && self
                .host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
        if !host_ok {
            return Err(trf!(
                "Konto „{}“: ungültiger Servername „{}“",
                "Account “{}”: invalid server name “{}”",
                ctx,
                self.host
            ));
        }
        if self.port == 0 {
            return Err(trf!("Konto „{ctx}“: ungültiger Port", "Account “{ctx}”: invalid port"));
        }
        if self.username.trim().is_empty() || has_control(&self.username) {
            return Err(trf!(
                "Konto „{ctx}“: ungültiger Benutzername",
                "Account “{ctx}”: invalid user name"
            ));
        }
        if self.mailbox.trim().is_empty() || has_control(&self.mailbox) {
            return Err(trf!(
                "Konto „{ctx}“: ungültiger Ordnername",
                "Account “{ctx}”: invalid folder name"
            ));
        }
        if has_control(&self.open) {
            return Err(trf!(
                "Konto „{ctx}“: ungültiges Öffnen-Ziel",
                "Account “{ctx}”: invalid open target"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Account {
        Account {
            id: new_id(),
            name: "Privat (IONOS)".into(),
            host: "imap.ionos.de".into(),
            port: 993,
            username: "max@example.org".into(),
            mailbox: "INBOX".into(),
            open: "https://mail.ionos.de".into(),
        }
    }

    #[test]
    fn roundtrip() {
        let cfg = Config {
            language: Some("en".into()),
            accounts: vec![sample(), sample()],
            ..Config::default()
        };
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(cfg, back);
        // ältere Dateien ohne die neuen Schalter: beide standardmäßig an
        let old: Config = toml::from_str("language = \"de\"").unwrap();
        assert!(old.notifications && old.sound && old.menu_preview);
        assert_ne!(cfg.accounts[0].id, cfg.accounts[1].id);
    }

    #[test]
    fn rejects_bad_input() {
        let mut a = sample();
        a.host = "imap.ionos.de\r\nX".into();
        assert!(a.validate().is_err());
        let mut a = sample();
        a.mailbox = "INBOX\r\nA1 LOGOUT".into();
        assert!(a.validate().is_err());
        assert!(sample().validate().is_ok());
    }
}
