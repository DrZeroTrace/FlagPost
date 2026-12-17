//! Kontoverwaltung im Konsolenfenster (`FlagPost.exe --setup`).

use crate::config::{self, Account, Config, DEFAULT_MAILBOX, DEFAULT_PORT};
use crate::providers::{self, Detection, Login, Provider};
use crate::{mail, secret, tr, trf};
use std::io::{self, BufRead, Write};

pub fn run() -> i32 {
    match menu_loop() {
        Ok(()) => 0,
        Err(e) => {
            println!("\n{} {e}", tr!("Fehler:", "Error:"));
            wait_enter();
            1
        }
    }
}

fn menu_loop() -> Result<(), String> {
    let mut cfg = config::load()?;
    loop {
        clear();
        println!("{}", tr!("FlagPost – Konten verwalten", "FlagPost – Manage accounts"));
        println!("=============================\n");
        if cfg.accounts.is_empty() {
            println!("  {}", tr!("(noch kein Konto eingerichtet)", "(no account set up yet)"));
        }
        for (i, a) in cfg.accounts.iter().enumerate() {
            println!("  {}) {}  –  {} @ {}", i + 1, a.name, a.username, a.host);
        }
        println!(
            "\n  {}\n",
            tr!(
                "[N] Neues Konto   [B] Bearbeiten   [L] Löschen   [T] Testen   [Q] Fertig",
                "[N] New account   [E] Edit   [D] Delete   [T] Test   [Q] Done"
            )
        );

        let Some(choice) = prompt(tr!("Auswahl", "Choice"), "")? else {
            return Ok(());
        };
        // Beide Tastenbelegungen funktionieren immer, egal welche Sprache aktiv ist.
        match choice.to_ascii_lowercase().as_str() {
            "n" => add_account(&mut cfg)?,
            "b" | "e" => {
                if let Some(i) = pick(&cfg)? {
                    edit_account(&mut cfg, i)?;
                }
            }
            "l" | "d" => {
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
        .map_err(|e| trf!("Laufzeit: {e}", "Runtime: {e}"))
}

fn print_provider(p: &Provider, via_mx: Option<&str>) {
    let name = p.name;
    match via_mx {
        Some(mx) => println!(
            "\n  {}",
            trf!(
                "Erkannt: {name} (eigene Domain, Mailserver {mx})",
                "Detected: {name} (custom domain, mail server {mx})"
            )
        ),
        None => println!("\n  {}", trf!("Erkannt: {name}", "Detected: {name}")),
    }
    println!(
        "  {}  {}:{}  SSL/TLS",
        tr!("Posteingang (IMAP):", "Incoming (IMAP):  "),
        p.imap.0,
        p.imap.1
    );
    println!(
        "  {}  {}:{}  {}",
        tr!("Postausgang (SMTP):", "Outgoing (SMTP):  "),
        p.smtp.0,
        p.smtp.1,
        tr!(
            "(nur zur Info – FlagPost sendet keine E-Mails)",
            "(for reference only – FlagPost never sends mail)"
        )
    );
    println!("  {}  {}", tr!("Webmail:           ", "Webmail:          "), p.webmail);
    if !p.note().is_empty() {
        println!("\n  {} {}", tr!("Hinweis:", "Note:"), p.note());
    }
}

fn add_account(cfg: &mut Config) -> Result<(), String> {
    clear();
    println!("{}\n-----------\n", tr!("Neues Konto", "New account"));
    let Some(username) = prompt_required(tr!("E-Mail-Adresse", "E-mail address"), "")? else {
        return Ok(());
    };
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

    print!(
        "{} ",
        tr!("Suche Servereinstellungen …", "Looking up server settings …")
    );
    let _ = io::stdout().flush();
    let detection = runtime()?.block_on(providers::detect(&acc.username));
    println!("{}", tr!("fertig.", "done."));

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
            if p.login == Login::OAuthOnly
                && !confirm(tr!("\nTrotzdem manuell einrichten?", "\nSet up manually anyway?"))?
            {
                return Ok(());
            }
            acc.host = p.imap.0.to_owned();
            acc.port = p.imap.1;
            acc.open = p.webmail.to_owned();
            acc.name = p.name.to_owned();
            quick = p.login != Login::OAuthOnly
                && confirm_yes(tr!("\nEinstellungen übernehmen?", "\nUse these settings?"))?;
        }
        Detection::MxHost { hoster, host } => {
            println!(
                "\n  {}",
                trf!(
                    "Erkannt: {hoster} (eigene Domain)",
                    "Detected: {hoster} (custom domain)"
                )
            );
            println!(
                "  {}  {host}:{DEFAULT_PORT}  SSL/TLS",
                tr!("Posteingang (IMAP):", "Incoming (IMAP):  ")
            );
            acc.host = host;
            acc.name = hoster.to_owned();
            quick = confirm_yes(tr!("\nEinstellungen übernehmen?", "\nUse these settings?"))?;
        }
        Detection::Unknown => {
            println!(
                "\n  {}",
                tr!(
                    "Anbieter nicht erkannt – bitte die Serverdaten eingeben.",
                    "Provider not recognized – please enter the server details."
                )
            );
            if let Some((_, domain)) = acc.username.rsplit_once('@') {
                acc.host = format!("imap.{}", domain.to_ascii_lowercase());
            }
        }
    }

    println!();
    if quick {
        let Some(name) = prompt_required(tr!("Anzeigename im Menü", "Display name in menu"), &acc.name)? else {
            return Ok(());
        };
        acc.name = name;
        if let Err(e) = acc.validate() {
            println!("\n{e}");
            wait_enter();
            return Ok(());
        }
    } else if !ask_fields(&mut acc, cfg.accounts.len() + 1)? {
        return Ok(());
    }

    if login == Login::AppPassword {
        println!(
            "\n  {}",
            tr!(
                "Für diesen Anbieter wird ein App-Passwort benötigt (siehe Hinweis oben).",
                "This provider requires an app password (see note above)."
            )
        );
    }
    let Some(password) = prompt_password(false)? else {
        return Ok(());
    };

    if !report_test(&acc, &password) && !confirm(tr!("Trotzdem speichern?", "Save anyway?"))? {
        return Ok(());
    }
    secret::set(&acc.id, &password)?;
    cfg.accounts.push(acc);
    if let Err(e) = config::save(cfg) {
        let id = cfg.accounts.pop().map(|a| a.id).unwrap_or_default();
        let _ = secret::delete(&id);
        return Err(e);
    }
    println!("\n{}", tr!("Gespeichert.", "Saved."));
    wait_enter();
    Ok(())
}

fn edit_account(cfg: &mut Config, idx: usize) -> Result<(), String> {
    clear();
    println!(
        "{}\n",
        tr!(
            "Konto bearbeiten – Enter übernimmt den Wert in Klammern",
            "Edit account – press Enter to keep the value in brackets"
        )
    );
    let mut acc = cfg.accounts[idx].clone();
    let Some(username) = prompt_required(
        tr!("E-Mail-Adresse / Benutzername", "E-mail address / user name"),
        &acc.username,
    )?
    else {
        return Ok(());
    };
    acc.username = username;
    if !ask_fields(&mut acc, idx + 1)? {
        return Ok(());
    }
    let new_password = prompt_password(true)?;
    let password = match new_password.as_deref() {
        Some(p) if !p.is_empty() => p.to_owned(),
        _ => secret::get(&acc.id).unwrap_or_default(),
    };

    if !report_test(&acc, &password) && !confirm(tr!("Trotzdem speichern?", "Save anyway?"))? {
        return Ok(());
    }
    if let Some(p) = new_password.filter(|p| !p.is_empty()) {
        secret::set(&acc.id, &p)?;
    }
    cfg.accounts[idx] = acc;
    config::save(cfg)?;
    println!("\n{}", tr!("Gespeichert.", "Saved."));
    wait_enter();
    Ok(())
}

fn delete_account(cfg: &mut Config, idx: usize) -> Result<(), String> {
    let name = cfg.accounts[idx].name.clone();
    if !confirm(&trf!(
        "Konto „{name}“ wirklich entfernen?",
        "Really remove account “{name}”?"
    ))? {
        return Ok(());
    }
    let acc = cfg.accounts.remove(idx);
    config::save(cfg)?;
    secret::delete(&acc.id)?;
    println!("\n{}", tr!("Entfernt.", "Removed."));
    wait_enter();
    Ok(())
}

/// Fragt Server, Port, Ordner, Anzeigename und Öffnen-Ziel ab. `false` = abgebrochen.
fn ask_fields(acc: &mut Account, number: usize) -> Result<bool, String> {
    let Some(host) = prompt_required(tr!("IMAP-Server", "IMAP server"), &acc.host)? else {
        return Ok(false);
    };
    acc.host = host
        .trim()
        .trim_start_matches("imaps://")
        .trim_start_matches("imap://")
        .trim_end_matches('/')
        .to_ascii_lowercase();

    loop {
        let Some(port) = prompt("Port (SSL/TLS)", &acc.port.to_string())? else {
            return Ok(false);
        };
        match port.parse::<u16>() {
            Ok(p) if p > 0 => {
                acc.port = p;
                break;
            }
            _ => println!(
                "  {}",
                tr!(
                    "Bitte eine Zahl zwischen 1 und 65535 eingeben.",
                    "Please enter a number between 1 and 65535."
                )
            ),
        }
    }

    let Some(mailbox) = prompt_required(tr!("Ordner", "Folder"), &acc.mailbox)? else {
        return Ok(false);
    };
    acc.mailbox = mailbox;

    let default_name = if acc.name.is_empty() {
        default_name(acc, number)
    } else {
        acc.name.clone()
    };
    let Some(name) = prompt_required(tr!("Anzeigename im Menü", "Display name in menu"), &default_name)? else {
        return Ok(false);
    };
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
    println!(
        "  {}",
        tr!(
            "Klick auf das Konto öffnet: Webmail-Adresse oder Pfad zum Mailprogramm (leer = nichts)",
            "Clicking the account opens: webmail address or path to your mail program (empty = nothing)"
        )
    );
    loop {
        let Some(open) = prompt(tr!("Öffnen", "Open"), &default_open)? else {
            return Ok(false);
        };
        if open.is_empty() || crate::platform::is_safe_open_target(&open) {
            acc.open = open;
            break;
        }
        println!(
            "  {}",
            tr!(
                "Bitte eine https://-Adresse oder einen vorhandenen Dateipfad angeben.",
                "Please enter an https:// address or an existing file path."
            )
        );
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
    provider.unwrap_or_else(|| trf!("Konto {number}", "Account {number}"))
}

/// Führt den Verbindungstest aus und gibt das Ergebnis aus. `true` = erfolgreich.
fn report_test(acc: &Account, password: &str) -> bool {
    let (host, port) = (&acc.host, acc.port);
    print!(
        "\n{} ",
        trf!(
            "Teste Verbindung zu {host}:{port} …",
            "Testing connection to {host}:{port} …"
        )
    );
    let _ = io::stdout().flush();
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => {
            println!("{} ({e})", tr!("fehlgeschlagen", "failed"));
            return false;
        }
    };
    match rt.block_on(mail::test_account(acc, password)) {
        Ok(n) => {
            let mailbox = &acc.mailbox;
            println!(
                "{}",
                trf!(
                    "OK – {n} ungelesene E-Mail(s) in „{mailbox}“.",
                    "OK – {n} unread message(s) in “{mailbox}”."
                )
            );
            true
        }
        Err(e) => {
            println!("{}\n  {e}", tr!("fehlgeschlagen.", "failed."));
            if let Some(p) = providers::PROVIDERS
                .iter()
                .find(|p| p.imap.0 == acc.host && !p.note().is_empty())
            {
                println!("  {} {}", tr!("Hinweis:", "Note:"), p.note());
            }
            false
        }
    }
}

fn pick(cfg: &Config) -> Result<Option<usize>, String> {
    match cfg.accounts.len() {
        0 => {
            println!("{}", tr!("Es gibt noch kein Konto.", "There is no account yet."));
            wait_enter();
            Ok(None)
        }
        1 => Ok(Some(0)),
        n => {
            let Some(s) = prompt(&trf!("Nummer (1–{n})", "Number (1–{n})"), "")? else {
                return Ok(None);
            };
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
            Some(_) => println!("  {}", tr!("Pflichtfeld.", "Required.")),
        }
    }
}

/// `optional = true`: leere Eingabe bedeutet „Passwort beibehalten“.
fn prompt_password(optional: bool) -> Result<Option<String>, String> {
    let label = if optional {
        tr!(
            "Neues Passwort (Enter = unverändert, Eingabe unsichtbar): ",
            "New password (Enter = keep current, input hidden): "
        )
    } else {
        tr!("Passwort (Eingabe unsichtbar): ", "Password (input hidden): ")
    };
    loop {
        let pw = rpassword::prompt_password(label).map_err(|e| e.to_string())?;
        if optional || !pw.is_empty() {
            return Ok(Some(pw));
        }
        println!("  {}", tr!("Pflichtfeld.", "Required."));
    }
}

/// Ja/Nein-Frage mit „Nein“ als Vorgabe. Akzeptiert deutsche und englische Antworten.
fn confirm(question: &str) -> Result<bool, String> {
    Ok(matches!(
        prompt(&format!("{question} {}", tr!("(j/N)", "(y/N)")), "")?
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("j" | "ja" | "y" | "yes")
    ))
}

/// Ja/Nein-Frage mit „Ja“ als Vorgabe.
fn confirm_yes(question: &str) -> Result<bool, String> {
    Ok(!matches!(
        prompt(&format!("{question} {}", tr!("(J/n)", "(Y/n)")), "")?
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("n" | "nein" | "no") | None
    ))
}

fn wait_enter() {
    print!("\n{}", tr!("Weiter mit Enter …", "Press Enter to continue …"));
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().lock().read_line(&mut s);
}

fn clear() {
    // ANSI: Bildschirm löschen, Cursor nach oben links (Windows 10+ Konsole unterstützt das).
    print!("\x1B[2J\x1B[H");
    let _ = io::stdout().flush();
}
