//! Benachrichtigungen und Hinweiston bei neuer Mail (Windows-Toasts bzw. freedesktop-Benachrichtigungen).

#[cfg(test)]
use crate::icon::{self, Look};
use crate::mail::MailPreview;
use crate::{tr, trf};
use std::path::PathBuf;

/// Kennung, unter der Windows die Benachrichtigungen von FlagPost gruppiert.
#[cfg_attr(not(windows), allow(dead_code))]
pub const APP_ID: &str = "DrZeroTrace.FlagPost";

/// Inhalt einer Benachrichtigung – plattformunabhängig, damit testbar.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub line1: String,
    pub line2: String,
}

/// Baut Titel und Text aus den neuen Mails eines Kontos.
pub fn compose(account: &str, count: usize, previews: &[MailPreview]) -> Message {
    let title = if count == 1 {
        trf!("Neue E-Mail · {account}", "New message · {account}")
    } else {
        trf!("{count} neue E-Mails · {account}", "{count} new messages · {account}")
    };
    let no_subject = tr!("(kein Betreff)", "(no subject)");
    match previews {
        [] => Message {
            title,
            line1: String::new(),
            line2: String::new(),
        },
        [one] if count == 1 => Message {
            title,
            line1: one.from.clone(),
            line2: if one.subject.is_empty() {
                no_subject.into()
            } else {
                one.subject.clone()
            },
        },
        many => {
            let line = |p: &MailPreview| {
                let subject = if p.subject.is_empty() {
                    no_subject
                } else {
                    p.subject.as_str()
                };
                if p.from.is_empty() {
                    subject.to_owned()
                } else {
                    format!("{}: {subject}", p.from)
                }
            };
            let line1 = line(&many[0]);
            let rest = count.saturating_sub(1);
            let line2 = match many.get(1) {
                Some(p) if rest == 1 => line(p),
                Some(p) => {
                    let more = rest - 1;
                    format!("{} {}", line(p), trf!("(+{more} weitere)", "(+{more} more)"))
                }
                None => String::new(),
            };
            Message { title, line1, line2 }
        }
    }
}

/// Pfad des Benachrichtigungs-Symbols (wird bei Bedarf erzeugt).
fn icon_path() -> PathBuf {
    crate::platform::data_dir().join("flagpost.png")
}

/// Minimaler PNG-Schreiber (unkomprimiert) für das Symbol – spart eine Bildbibliothek.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in data {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }

    let mut raw = Vec::with_capacity((width * height * 4 + height) as usize);
    for row in rgba.chunks_exact((width * 4) as usize) {
        raw.push(0); // Filter: keiner
        raw.extend_from_slice(row);
    }
    // zlib-Datenstrom mit unkomprimierten Blöcken
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        z.push(if blocks.peek().is_none() { 1 } else { 0 });
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bit, RGBA
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(windows)]
mod imp {
    use super::{icon_path, Message, APP_ID};
    use crate::platform;
    use tauri_winrt_notification::{IconCrop, Sound, Toast};
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    /// Einmal beim Start: Symbol ablegen und FlagPost als Absender bei Windows anmelden.
    pub fn init() {
        let path = icon_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let png = super::encode_png(&crate::icon::render_rgba(crate::icon::Look::NewMail, 128), 128, 128);
        let _ = std::fs::write(&path, png);
        platform::register_app_id(APP_ID, "FlagPost", &path);
        let id: Vec<u16> = APP_ID.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    }

    /// Zeigt eine Benachrichtigung. `on_click` läuft, wenn der Nutzer darauf klickt.
    pub fn show(msg: &Message, sound: bool, on_click: impl Fn() + Send + 'static) {
        let mut toast = Toast::new(APP_ID)
            .title(&msg.title)
            .sound(if sound { Some(Sound::Mail) } else { None })
            .on_activated(move |_| {
                on_click();
                Ok(())
            });
        if !msg.line1.is_empty() {
            toast = toast.text1(&msg.line1);
        }
        if !msg.line2.is_empty() {
            toast = toast.text2(&msg.line2);
        }
        let path = icon_path();
        if path.is_file() {
            toast = toast.icon(&path, IconCrop::Square, "FlagPost");
        }
        let _ = toast.show();
    }

    /// Nur der Ton (wenn Benachrichtigungen aus sind): Windows-Systemklang „Neue E-Mail“.
    pub fn play_sound() {
        let alias: Vec<u16> = "MailBeep".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            PlaySoundW(
                alias.as_ptr(),
                std::ptr::null_mut(),
                SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
            )
        };
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{icon_path, Message};
    use std::process::{Command, Stdio};
    use std::sync::OnceLock;

    /// Wie lange eine Benachrichtigung sichtbar bleibt.
    const DISPLAY_MS: u32 = 5_000;

    /// Ob der Benachrichtigungsdienst HTML-Auszeichnung im Text auswertet.
    static MARKUP: OnceLock<bool> = OnceLock::new();

    /// Einmal beim Start: Symbol ablegen und Fähigkeiten des Dienstes abfragen.
    pub fn init() {
        let path = icon_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let png = super::encode_png(&crate::icon::render_rgba(crate::icon::Look::NewMail, 128), 128, 128);
        let _ = std::fs::write(&path, png);
        std::thread::spawn(|| {
            let markup = notify_rust::get_capabilities()
                .map(|caps| caps.iter().any(|c| c == "body-markup"))
                .unwrap_or(false);
            let _ = MARKUP.set(markup);
        });
    }

    /// Betreff und Absender stammen aus fremden Mails – nie als Auszeichnung auswerten lassen.
    fn escape(s: &str) -> String {
        if !MARKUP.get().copied().unwrap_or(true) {
            return s.to_owned();
        }
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }

    /// Zeigt eine Benachrichtigung. `on_click` läuft, wenn der Nutzer darauf klickt.
    pub fn show(msg: &Message, sound: bool, on_click: impl Fn() + Send + 'static) {
        let body = [msg.line1.as_str(), msg.line2.as_str()]
            .iter()
            .filter(|l| !l.is_empty())
            .map(|l| escape(l))
            .collect::<Vec<_>>()
            .join("\n");
        let title = msg.title.clone();
        let icon = icon_path();
        if sound {
            play_sound();
        }
        // Warten auf den Klick blockiert – eigener Faden je Benachrichtigung.
        std::thread::spawn(move || {
            let mut n = notify_rust::Notification::new();
            n.appname("FlagPost")
                .summary(&title)
                .body(&body)
                .hint(notify_rust::Hint::Category("email.arrived".into()))
                .hint(notify_rust::Hint::DesktopEntry("flagpost".into()))
                // Ton spielt FlagPost selbst – sonst käme er bei manchen Diensten doppelt.
                .hint(notify_rust::Hint::SuppressSound(true))
                .action("default", crate::tr!("Öffnen", "Open"))
                // Kurz einblenden und von selbst verschwinden – die Fahne bleibt ja rot.
                .timeout(notify_rust::Timeout::Milliseconds(DISPLAY_MS));
            match icon.to_str() {
                Some(p) if icon.is_file() => n.icon(p),
                _ => n.icon("mail-unread"),
            };
            match n.show() {
                Ok(handle) => handle.wait_for_action(|action| {
                    if action == "default" {
                        on_click();
                    }
                }),
                Err(e) => eprintln!("FlagPost: {e}"),
            }
        });
    }

    /// Ton „Neue E-Mail“ aus dem Klangthema des Systems; sonst die freedesktop-Datei.
    pub fn play_sound() {
        std::thread::spawn(|| {
            let quiet = |cmd: &mut Command| {
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
            };
            if quiet(Command::new("canberra-gtk-play").args(["-i", "message-new-email", "-d", "FlagPost"]))
                .unwrap_or(false)
            {
                return;
            }
            let file = ["message-new-email.oga", "message-new-instant.oga", "message.oga"]
                .iter()
                .map(|f| std::path::Path::new("/usr/share/sounds/freedesktop/stereo").join(f))
                .find(|p| p.is_file());
            if let Some(file) = file {
                for player in ["pw-play", "paplay"] {
                    if quiet(Command::new(player).arg(&file)).unwrap_or(false) {
                        return;
                    }
                }
            }
        });
    }
}

pub use imp::{init, play_sound, show};

/// Symbol für Tests.
#[cfg(test)]
fn icon_rgba() -> Vec<u8> {
    icon::render_rgba(Look::NewMail, 128)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};

    fn p(from: &str, subject: &str) -> MailPreview {
        MailPreview {
            from: from.into(),
            subject: subject.into(),
        }
    }

    #[test]
    fn single_and_multiple() {
        i18n::set(Lang::En);
        let m = compose("Gmail", 1, &[p("Jane Doe", "Invoice")]);
        assert_eq!(m.title, "New message · Gmail");
        assert_eq!((m.line1.as_str(), m.line2.as_str()), ("Jane Doe", "Invoice"));

        let m = compose("Gmail", 4, &[p("A", "One"), p("B", "")]);
        assert_eq!(m.title, "4 new messages · Gmail");
        assert_eq!(m.line1, "A: One");
        assert_eq!(m.line2, "B: (no subject) (+2 more)");

        i18n::set(Lang::De);
        let m = compose("Privat", 2, &[]);
        assert_eq!(m.title, "2 neue E-Mails · Privat");
    }

    #[test]
    fn png_is_valid() {
        let png = encode_png(&icon_rgba(), 128, 128);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png.ends_with(&[0xAE, 0x42, 0x60, 0x82])); // CRC von IEND
    }
}
