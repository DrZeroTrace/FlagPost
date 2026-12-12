//! Kontoverwaltung im Konsolenfenster (`FlagPost.exe --setup`).

use crate::config::{self, Account, Config, DEFAULT_MAILBOX, DEFAULT_PORT};
use crate::providers::{self, Detection, Login, Provider};
use crate::{mail, secret};
use std::io::{self, BufRead, Write};

pub fn run() -> i32 {
    match menu_loop() {
        Ok(()) => 0,
        Err(e) => {
            println!("\nFehler: {e}");
            wait_enter();
            1
        }
    }
}

fn menu_loop() -> Result<(), String> {
    let mut cfg = config::load()?;
    loop {
        clear();
        println!("FlagPost – Konten verwalten");
        println!("=============================\n");
        if cfg.accounts.is_empty() {
            println!("  (noch kein Konto eingerichtet)");
        }
        for (i, a) in cfg.accounts.iter().enumerate() {
            println!("  {}) {}  –  {} @ {}", i + 1, a.name, a.username, a.host);
        }
        println!("\n  [N] Neues Konto   [B] Bearbeiten   [L] Löschen   [T] Testen   [Q] Fertig\n");

        let Some(choice) = prompt("Auswahl", "")? else { return Ok(()) };
        match choice.to_ascii_lowercase().as_str() {
            "n" => add_account(&mut cfg)?,
            "b" => {
                if let Some(i) = pick(&cfg)? {
                    edit_account(&mut cfg, i)?;
                }
            }
            "l" => {
                if let Some(i) = pick(&cfg)? {
                    delete_account(&mut cfg, i)?;
                }
            }
            "t" => {
                if let Some(i) = pick(&cfg)? {
                    let acc = cfg.accounts[i].clone();
                    match secret::get(&acc.id) {
                        Ok(pw) => {
                            report_test(&acc, &pw);
                        }
                        Err(e) => println!("\n{e}"),
                    }
                    wait_enter();
                }
            }
            "q" | "" => return Ok(()),
            _ => {}
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Laufzeit: {e}"))
}

fn print_provider(p: &Provider, via_mx: Option<&str>) {
    match via_mx {
        Some(mx) => println!("\n  Erkannt: {} (eigene Domain, Mailserver {mx})", p.name),
        None => println!("\n  Erkannt: {}", p.name),
    }
    println!("  Posteingang (IMAP):  {}:{}  SSL/TLS", p.imap.0, p.imap.1);
    println!("  Postausgang (SMTP):  {}:{}  (nur zur Info – FlagPost sendet keine E-Mails)", p.smtp.0, p.smtp.1);
    println!("  Webmail:             {}", p.webmail);
    if !p.note.is_empty() {
        println!("\n  Hinweis: {}", p.note);
    }
}

fn add_account(cfg: &mut Config) -> Result<(), String> {
    clear();
    println!("Neues Konto\n-----------\n");
    let Some(username) = prompt_required("E-Mail-Adresse", "")? else { return Ok(()) };
    let username = username.trim().to_owned();

    let mut acc = Account {
        id: config::new_id(),
        name: String::new(),
        host: String::new(),
        port: DEFAULT_PORT,
        username,
        mailbox: DEFAULT_MAILBOX.to_owned(),
        open: String::new(),
    };

    print!("Suche Servereinstellungen … ");
    let _ = io::stdout().flush();
    let detection = runtime()?.block_on(providers::detect(&acc.username));
    println!("fertig.");

    let mut login = Login::Password;
    let mut quick = false;
    match detection {
        Detection::Known(p) | Detection::ViaMx { provider: p, .. } => {
            let via = match &detection {
                Detection::ViaMx { mx_host, .. } => Some(mx_host.as_str()),
                _ => None,
            };
            print_provider(p, via);
            login = p.login;
            if p.login == Login::OAuthOnly && !confirm("\nTrotzdem manuell einrichten?")? {
                return Ok(());
            }
            acc.host = p.imap.0.to_owned();
            acc.port = p.imap.1;
            acc.open = p.webmail.to_owned();
            acc.name = p.name.to_owned();
            quick = p.login != Login::OAuthOnly && confirm_yes("\nEinstellungen übernehmen?")?;
        }
        Detection::MxHost { hoster, host } => {
            println!("\n  Erkannt: {hoster} (eigene Domain)");
            println!("  Posteingang (IMAP):  {host}:{DEFAULT_PORT}  SSL/TLS");
            acc.host = host;
            acc.name = hoster.to_owned();
            quick = confirm_yes("\nEinstellungen übernehmen?")?;
        }
        Detection::Unknown => {
            println!("\n  Anbieter nicht erkannt – bitte die Serverdaten eingeben.");
            if let Some((_, domain)) = acc.username.rsplit_once('@') {
                acc.host = format!("imap.{}", domain.to_ascii_lowercase());
            }
        }
    }

    if quick {
        println!();
        let Some(name) = prompt_required("Anzeigename im Menü", &acc.name)? else { return Ok(()) };
        acc.name = name;
        if let Err(e) = acc.validate() {
            println!("\n{e}");
            wait_enter();
            return Ok(());
        }
    } else {
        println!();
        if !ask_fields(&mut acc, cfg.accounts.len() + 1)? {
            return Ok(());
        }
    }

    if login == Login::AppPassword {
        println!("\n  Für diesen Anbieter wird ein App-Passwort benötigt (siehe Hinweis oben).");
    }
    let Some(password) = prompt_password(false)? else { return Ok(()) };

    if !report_test(&acc, &password) && !confirm("Trotzdem speichern?")? {
        return Ok(());
    }
    secret::set(&acc.id, &password)?;
    cfg.accounts.push(acc);
    if let Err(e) = config::save(cfg) {
        let id = cfg.accounts.pop().map(|a| a.id).unwrap_or_default();
        let _ = secret::delete(&id);
        return Err(e);
    }
    println!("\nGespeichert.");
    wait_enter();
    Ok(())
}

fn edit_account(cfg: &mut Config, idx: usize) -> Result<(), String> {
    clear();
    println!("Konto bearbeiten – Enter übernimmt den Wert in Klammern\n");
    let mut acc = cfg.accounts[idx].clone();
    let Some(username) = prompt_required("E-Mail-Adresse / Benutzername", &acc.username)? else { return Ok(()) };
    acc.username = username;
    if !ask_fields(&mut acc, idx + 1)? {
        return Ok(());
    }
    let new_password = prompt_password(true)?;
    let password = match new_password.as_deref() {
        Some(p) if !p.is_empty() => p.to_owned(),
        _ => secret::get(&acc.id).unwrap_or_default(),
    };

    if !report_test(&acc, &password) && !confirm("Trotzdem speichern?")? {
        return Ok(());
    }
    if let Some(p) = new_password.filter(|p| !p.is_empty()) {
        secret::set(&acc.id, &p)?;
    }
    cfg.accounts[idx] = acc;
    config::save(cfg)?;
    println!("\nGespeichert.");
    wait_enter();
    Ok(())
}

fn delete_account(cfg: &mut Config, idx: usize) -> Result<(), String> {
    let name = cfg.accounts[idx].name.clone();
    if !confirm(&format!("Konto „{name}“ wirklich entfernen?"))? {
        return Ok(());
    }
    let acc = cfg.accounts.remove(idx);
    config::save(cfg)?;
    secret::delete(&acc.id)?;
    println!("\nEntfernt.");
    wait_enter();
    Ok(())
}

/// Fragt Server, Port, Ordner, Anzeigename und Öffnen-Ziel ab. `false` = abgebrochen.
fn ask_fields(acc: &mut Account, number: usize) -> Result<bool, String> {
    let Some(host) = prompt_required("IMAP-Server", &acc.host)? else { return Ok(false) };
    acc.host = host
        .trim()
        .trim_start_matches("imaps://")
        .trim_start_matches("imap://")
        .trim_end_matches('/')
        .to_ascii_lowercase();

    loop {
        let Some(port) = prompt("Port (SSL/TLS)", &acc.port.to_string())? else { return Ok(false) };
        match port.parse::<u16>() {
            Ok(p) if p > 0 => {
                acc.port = p;
                break;
            }
            _ => println!("  Bitte eine Zahl zwischen 1 und 65535 eingeben."),
        }
    }

    let Some(mailbox) = prompt_required("Ordner", &acc.mailbox)? else { return Ok(false) };
    acc.mailbox = mailbox;

    let default_name = if acc.name.is_empty() { default_name(acc, number) } else { acc.name.clone() };
    let Some(name) = prompt_required("Anzeigename im Menü", &default_name)? else { return Ok(false) };
    acc.name = name;

    let default_open = if acc.open.is_empty() {
        providers::PROVIDERS
            .iter()
            .find(|p| p.imap.0 == acc.host)
            .map(|p| p.webmail.to_owned())
            .unwrap_or_default()
    } else {
        acc.open.clone()
    };
    println!("  Klick auf das Konto öffnet: Webmail-Adresse oder Pfad zum Mailprogramm (leer = nichts)");
    loop {
        let Some(open) = prompt("Öffnen", &default_open)? else { return Ok(false) };
        if open.is_empty() || crate::platform::is_safe_open_target(&open) {
            acc.open = open;
            break;
        }
        println!("  Bitte eine https://-Adresse oder einen vorhandenen Dateipfad angeben.");
    }

    if let Err(e) = acc.validate() {
        println!("\n{e}");
        wait_enter();
        return Ok(false);
    }
    Ok(true)
}

fn default_name(acc: &Account, number: usize) -> String {
    let provider = acc
        .host
        .split('.')
        .rev()
        .nth(1)
        .map(|s| {
            let mut c = s.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .filter(|s| !s.is_empty());
    provider.unwrap_or_else(|| format!("Konto {number}"))
}

/// Führt den Verbindungstest aus und gibt das Ergebnis aus. `true` = erfolgreich.
fn report_test(acc: &Account, password: &str) -> bool {
    print!("\nTeste Verbindung zu {}:{} … ", acc.host, acc.port);
    let _ = io::stdout().flush();
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => {
            println!("fehlgeschlagen ({e})");
            return false;
        }
    };
    match rt.block_on(mail::test_account(acc, password)) {
        Ok(n) => {
            println!("OK – {n} ungelesene E-Mail(s) in „{}“.", acc.mailbox);
            true
        }
        Err(e) => {
            println!("fehlgeschlagen.\n  {e}");
            if let Some(p) = providers::PROVIDERS.iter().find(|p| p.imap.0 == acc.host && !p.note.is_empty()) {
                println!("  Hinweis: {}", p.note);
            }
            false
        }
    }
}

fn pick(cfg: &Config) -> Result<Option<usize>, String> {
    match cfg.accounts.len() {
        0 => {
            println!("Es gibt noch kein Konto.");
            wait_enter();
            Ok(None)
        }
        1 => Ok(Some(0)),
        n => {
            let Some(s) = prompt(&format!("Nummer (1–{n})"), "")? else { return Ok(None) };
            Ok(s.parse::<usize>().ok().filter(|i| (1..=n).contains(i)).map(|i| i - 1))
        }
    }
}

/// Liest eine Zeile. `Ok(None)` bei Dateiende (Fenster geschlossen).
fn prompt(label: &str, default: &str) -> Result<Option<String>, String> {
    if default.is_empty() {
        print!("{label}: ");
    } else {
        print!("{label} [{default}]: ");
    }
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    let n = io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(None);
    }
    let v = line.trim();
    Ok(Some(if v.is_empty() { default.to_owned() } else { v.to_owned() }))
}

fn prompt_required(label: &str, default: &str) -> Result<Option<String>, String> {
    loop {
        match prompt(label, default)? {
            None => return Ok(None),
            Some(v) if !v.trim().is_empty() => return Ok(Some(v)),
            Some(_) => println!("  Pflichtfeld."),
        }
    }
}

/// `optional = true`: leere Eingabe bedeutet „Passwort beibehalten“.
fn prompt_password(optional: bool) -> Result<Option<String>, String> {
    let label = if optional {
        "Neues Passwort (Enter = unverändert, Eingabe unsichtbar): "
    } else {
        "Passwort (Eingabe unsichtbar): "
    };
    loop {
        let pw = rpassword::prompt_password(label).map_err(|e| e.to_string())?;
        if optional || !pw.is_empty() {
            return Ok(Some(pw));
        }
        println!("  Pflichtfeld.");
    }
}

fn confirm(question: &str) -> Result<bool, String> {
    Ok(matches!(
        prompt(&format!("{question} (j/N)"), "")?.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("j" | "ja" | "y" | "yes")
    ))
}

/// Ja/Nein-Frage mit „Ja“ als Vorgabe.
fn confirm_yes(question: &str) -> Result<bool, String> {
    Ok(!matches!(
        prompt(&format!("{question} (J/n)"), "")?.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("n" | "nein" | "no") | None
    ))
}

fn wait_enter() {
    print!("\nWeiter mit Enter …");
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().lock().read_line(&mut s);
}

fn clear() {
    // ANSI: Bildschirm löschen, Cursor nach oben links (Windows 10+ Konsole unterstützt das).
    print!("\x1B[2J\x1B[H");
    let _ = io::stdout().flush();
}
