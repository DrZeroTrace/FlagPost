//! IMAP-Überwachung: ein Hintergrund-Thread mit Tokio-Laufzeit, darin eine Aufgabe pro Konto.
//!
//! Jede Aufgabe hält eine TLS-Verbindung, wartet per IDLE auf Änderungen (Fallback:
//! Abfrage alle 60 s) und meldet die Zahl ungelesener bzw. noch nicht „gesehener“ Mails.

use crate::config::{self, Account};
use crate::secret;
use crate::{tr, trf};
use async_imap::types::Uid;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(45);
/// RFC 2177: IDLE spätestens alle 29 Minuten erneuern.
const IDLE_REFRESH: Duration = Duration::from_secs(25 * 60);
const POLL_INTERVAL: Duration = Duration::from_secs(60);
const BACKOFF_MIN: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(300);

type Tls = tokio_rustls::client::TlsStream<TcpStream>;
type Session = async_imap::Session<Tls>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountState {
    Connecting,
    Online {
        unseen: usize,
        fresh: usize,
    },
    Offline(String),
    /// Anmeldung abgelehnt – es wird nicht automatisch erneut versucht (Kontosperre vermeiden).
    AuthFailed(String),
}

#[derive(Clone, Debug)]
pub struct AccountInfo {
    pub id: String,
    pub name: String,
    pub open: String,
}

#[derive(Debug)]
pub enum Event {
    /// Kontenliste wurde (neu) geladen.
    Accounts(Vec<AccountInfo>),
    ConfigError(String),
    State {
        id: String,
        state: AccountState,
    },
    /// Die neuesten ungelesenen Mails eines Kontos (für das Menü), neueste zuerst.
    Recent {
        id: String,
        items: Vec<MailPreview>,
    },
    /// Neue Mail ist eingetroffen, während FlagPost läuft.
    NewMail {
        id: String,
        name: String,
        count: usize,
        previews: Vec<MailPreview>,
    },
}

/// Absender und Betreff einer Mail (Benachrichtigung und Menü).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailPreview {
    pub from: String,
    pub subject: String,
}

/// Wie viele Mails mit Absender/Betreff gezeigt werden – je Benachrichtigung und je Konto im Menü.
pub const PREVIEW_MAX: usize = 3;
/// Wie oft geprüft wird, ob die Kontenliste geändert wurde.
const CONFIG_WATCH: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub enum Command {
    CheckNow,
    /// `None` = alle Konten.
    Acknowledge(Option<String>),
    Reload,
    Quit,
}

#[derive(Clone, Copy, Debug)]
enum AccountCmd {
    CheckNow,
    Acknowledge,
    Quit,
}

type Notify = Arc<dyn Fn(Event) + Send + Sync>;

/// Startet die Überwachung. Befehle gehen über den zurückgegebenen Sender.
pub fn spawn<F>(notify: F) -> Result<UnboundedSender<Command>, String>
where
    F: Fn(Event) + Send + Sync + 'static,
{
    let (tx, rx) = mpsc::unbounded_channel();
    let notify: Notify = Arc::new(notify);
    std::thread::Builder::new()
        .name("mail".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    notify(Event::ConfigError(trf!(
                        "Laufzeit konnte nicht starten: {e}",
                        "Runtime failed to start: {e}"
                    )));
                    return;
                }
            };
            rt.block_on(manager(rx, notify));
        })
        .map_err(|e| {
            trf!(
                "Hintergrund-Thread konnte nicht starten: {e}",
                "Background thread failed to start: {e}"
            )
        })?;
    Ok(tx)
}

struct Worker {
    tx: UnboundedSender<AccountCmd>,
    handle: JoinHandle<()>,
}

async fn manager(mut rx: UnboundedReceiver<Command>, notify: Notify) {
    let mut workers: HashMap<String, Worker> = HashMap::new();
    let mut current = start_all(&mut workers, &notify);
    let mut seen_config = config::modified();
    let mut watch = tokio::time::interval(CONFIG_WATCH);
    watch.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        let cmd = tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(c) => c,
                None => break,
            },
            _ = watch.tick() => {
                // Konten wurden in der Kontoverwaltung gespeichert → sofort neu laden.
                // Reine Einstellungen (Sprache, Ton …) unterbrechen keine Verbindung.
                let now = config::modified();
                if now == seen_config {
                    continue;
                }
                seen_config = now;
                match config::load() {
                    Ok(cfg) if cfg.accounts != current => Command::Reload,
                    _ => continue,
                }
            }
        };
        match cmd {
            Command::CheckNow => {
                for w in workers.values() {
                    let _ = w.tx.send(AccountCmd::CheckNow);
                }
            }
            Command::Acknowledge(None) => {
                for w in workers.values() {
                    let _ = w.tx.send(AccountCmd::Acknowledge);
                }
            }
            Command::Acknowledge(Some(id)) => {
                if let Some(w) = workers.get(&id) {
                    let _ = w.tx.send(AccountCmd::Acknowledge);
                }
            }
            Command::Reload => {
                for (_, w) in workers.drain() {
                    w.handle.abort();
                }
                seen_config = config::modified();
                current = start_all(&mut workers, &notify);
            }
            Command::Quit => break,
        }
    }

    // Sauber abmelden, aber nicht ewig darauf warten.
    let handles: Vec<_> = workers
        .into_values()
        .map(|w| {
            let _ = w.tx.send(AccountCmd::Quit);
            w.handle
        })
        .collect();
    let _ = timeout(Duration::from_secs(3), futures::future::join_all(handles)).await;
}

/// Startet alle Konten und liefert die geladene Kontenliste zurück.
fn start_all(workers: &mut HashMap<String, Worker>, notify: &Notify) -> Vec<Account> {
    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            notify(Event::ConfigError(e));
            notify(Event::Accounts(Vec::new()));
            return Vec::new();
        }
    };
    let loaded = cfg.accounts.clone();
    notify(Event::Accounts(
        cfg.accounts
            .iter()
            .map(|a| AccountInfo {
                id: a.id.clone(),
                name: a.name.clone(),
                open: a.open.clone(),
            })
            .collect(),
    ));
    for acc in cfg.accounts {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = acc.id.clone();
        let handle = tokio::spawn(account_loop(acc, rx, notify.clone()));
        workers.insert(id, Worker { tx, handle });
    }
    loaded
}

enum SessionEnd {
    Quit,
}

enum SessionError {
    Auth(String),
    Other(String),
}

async fn account_loop(acc: Account, mut cmds: UnboundedReceiver<AccountCmd>, notify: Notify) {
    let report = |state: AccountState| {
        notify(Event::State {
            id: acc.id.clone(),
            state,
        })
    };
    let recent = |items: Vec<MailPreview>| {
        notify(Event::Recent {
            id: acc.id.clone(),
            items,
        })
    };
    let announce = |count: usize, previews: Vec<MailPreview>| {
        notify(Event::NewMail {
            id: acc.id.clone(),
            name: acc.name.clone(),
            count,
            previews,
        })
    };
    let mut acknowledged: HashSet<Uid> = HashSet::new();
    // Bereits bekannte ungelesene Mails – beim ersten Abruf wird nichts gemeldet.
    let mut known: Option<HashSet<Uid>> = None;
    let mut backoff = BACKOFF_MIN;

    loop {
        report(AccountState::Connecting);

        let result = match secret::get(&acc.id) {
            Ok(pw) => {
                let out = Outputs {
                    report: &report,
                    announce: &announce,
                    recent: &recent,
                };
                run_session(&acc, &pw, &mut cmds, &out, &mut acknowledged, &mut known).await
            }
            Err(e) => Err(SessionError::Auth(e)),
        };

        let retry_after = match result {
            Ok(SessionEnd::Quit) => return,
            Err(SessionError::Auth(msg)) => {
                report(AccountState::AuthFailed(msg));
                None
            }
            Err(SessionError::Other(msg)) => {
                report(AccountState::Offline(msg));
                Some(backoff)
            }
        };

        // Warten bis zum nächsten Versuch – oder bis der Nutzer „Jetzt prüfen“ wählt.
        let woke = wait_for_command(&mut cmds, retry_after).await;
        match woke {
            Some(AccountCmd::Quit) => return,
            Some(AccountCmd::CheckNow) => backoff = BACKOFF_MIN,
            Some(AccountCmd::Acknowledge) | None => backoff = (backoff * 2).min(BACKOFF_MAX),
        }
    }
}

/// Wartet auf einen relevanten Befehl; `limit = None` heißt ohne Zeitlimit.
async fn wait_for_command(cmds: &mut UnboundedReceiver<AccountCmd>, limit: Option<Duration>) -> Option<AccountCmd> {
    let wait = async {
        loop {
            match cmds.recv().await {
                Some(AccountCmd::Acknowledge) => continue, // offline ohne Wirkung
                Some(c) => return Some(c),
                None => return Some(AccountCmd::Quit),
            }
        }
    };
    match limit {
        Some(d) => timeout(d, wait).await.unwrap_or(None),
        None => wait.await,
    }
}

async fn with_timeout<T, E: std::fmt::Display>(
    what: &str,
    fut: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, SessionError> {
    match timeout(COMMAND_TIMEOUT, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(SessionError::Other(format!("{what}: {e}"))),
        Err(_) => Err(SessionError::Other(trf!(
            "{what}: Zeitüberschreitung",
            "{what}: timed out"
        ))),
    }
}

fn tls_connector() -> Result<TlsConnector, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // „ring“ baut unter Windows ohne zusätzliche Werkzeuge (CMake/NASM).
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| trf!("TLS-Konfiguration: {e}", "TLS configuration: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(cfg)))
}

/// Baut die Verbindung auf und meldet sich an. Nur TLS (Port 993) – nie Klartext.
async fn connect(acc: &Account, password: &str) -> Result<Session, SessionError> {
    let tcp = match timeout(CONNECT_TIMEOUT, TcpStream::connect((acc.host.as_str(), acc.port))).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            return Err(SessionError::Other(trf!(
                "{} nicht erreichbar: {}",
                "{} unreachable: {}",
                acc.host,
                e
            )))
        }
        Err(_) => {
            return Err(SessionError::Other(trf!(
                "{} antwortet nicht",
                "{} is not responding",
                acc.host
            )))
        }
    };
    let _ = tcp.set_nodelay(true);

    let server = ServerName::try_from(acc.host.clone())
        .map_err(|_| SessionError::Other(trf!("ungültiger Servername {}", "invalid server name {}", acc.host)))?;
    let connector = tls_connector().map_err(SessionError::Other)?;
    let tls = with_timeout("TLS", connector.connect(server, tcp)).await?;

    let mut client = async_imap::Client::new(tls);
    match timeout(COMMAND_TIMEOUT, client.read_response()).await {
        Ok(Ok(Some(_))) => {}
        Ok(Ok(None)) => {
            return Err(SessionError::Other(
                tr!("Server hat die Verbindung geschlossen", "Server closed the connection").into(),
            ))
        }
        Ok(Err(e)) => return Err(SessionError::Other(trf!("Begrüßung: {e}", "Greeting: {e}"))),
        Err(_) => {
            return Err(SessionError::Other(
                tr!("Begrüßung: Zeitüberschreitung", "Greeting: timed out").into(),
            ))
        }
    }

    match timeout(COMMAND_TIMEOUT, client.login(&acc.username, password)).await {
        Ok(Ok(session)) => Ok(session),
        Ok(Err((async_imap::error::Error::No(msg), _))) => Err(SessionError::Auth(trf!(
            "Anmeldung abgelehnt ({})",
            "Login rejected ({})",
            msg.trim()
        ))),
        Ok(Err((e, _))) => Err(SessionError::Other(trf!("Anmeldung: {e}", "Login: {e}"))),
        Err(_) => Err(SessionError::Other(
            tr!("Anmeldung: Zeitüberschreitung", "Login: timed out").into(),
        )),
    }
}

/// Holt Absender und Betreff der neuesten Mails (höchstens `PREVIEW_MAX`).
/// `BODY.PEEK`/`ENVELOPE` setzen das „Gelesen“-Flag nicht.
async fn fetch_previews(session: &mut Session, uids: &[Uid]) -> Result<Vec<MailPreview>, SessionError> {
    use futures::TryStreamExt;
    let mut newest: Vec<Uid> = uids.to_vec();
    newest.sort_unstable_by(|a, b| b.cmp(a));
    newest.truncate(PREVIEW_MAX);
    let set = newest.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");

    let fetches: Vec<async_imap::types::Fetch> = match timeout(COMMAND_TIMEOUT, async {
        session.uid_fetch(&set, "ENVELOPE").await?.try_collect().await
    })
    .await
    {
        Ok(Ok(f)) => f,
        Ok(Err(e)) => return Err(SessionError::Other(e.to_string())),
        Err(_) => return Err(SessionError::Other("ENVELOPE timeout".into())),
    };

    let mut previews: Vec<(Uid, MailPreview)> = fetches
        .iter()
        .filter_map(|f| {
            let env = f.envelope()?;
            let from = env
                .from
                .as_ref()
                .and_then(|list| list.first())
                .map(|a| match (&a.name, &a.mailbox, &a.host) {
                    (Some(name), _, _) if !name.is_empty() => decode_header(name),
                    (_, Some(m), Some(h)) => format!("{}@{}", String::from_utf8_lossy(m), String::from_utf8_lossy(h)),
                    _ => String::new(),
                })
                .unwrap_or_default();
            let subject = env.subject.as_ref().map(|s| decode_header(s)).unwrap_or_default();
            Some((
                f.uid.unwrap_or(0),
                MailPreview {
                    from: clean(&from, 60),
                    subject: clean(&subject, 120),
                },
            ))
        })
        .collect();
    previews.sort_by_key(|p| std::cmp::Reverse(p.0));
    Ok(previews.into_iter().map(|(_, p)| p).collect())
}

/// Dekodiert MIME-kodierte Kopfzeilen (=?UTF-8?B?…?=) – fällt bei Fehlern auf Rohtext zurück.
fn decode_header(raw: &[u8]) -> String {
    rfc2047_decoder::decode(raw).unwrap_or_else(|_| String::from_utf8_lossy(raw).into_owned())
}

/// Steuerzeichen entfernen und Länge begrenzen (Inhalte kommen von fremden Absendern).
fn clean(s: &str, max: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() > max {
        let mut t: String = flat.chars().take(max - 1).collect();
        t.push('…');
        t
    } else {
        flat
    }
}

/// Verbindungstest für die Kontoeinrichtung. Liefert die Zahl ungelesener Mails.
pub async fn test_account(acc: &Account, password: &str) -> Result<usize, String> {
    let err = |e: SessionError| match e {
        SessionError::Auth(m) | SessionError::Other(m) => m,
    };
    let mut session = connect(acc, password).await.map_err(err)?;
    with_timeout(tr!("Ordner öffnen", "Open folder"), session.select(&acc.mailbox))
        .await
        .map_err(err)?;
    let unseen = with_timeout(tr!("Suche", "Search"), session.uid_search("UNSEEN"))
        .await
        .map_err(err)?;
    let _ = timeout(Duration::from_secs(5), session.logout()).await;
    Ok(unseen.len())
}

/// Rückmeldungen einer Sitzung an die Oberfläche.
struct Outputs<'a, R, A, P>
where
    R: Fn(AccountState),
    A: Fn(usize, Vec<MailPreview>),
    P: Fn(Vec<MailPreview>),
{
    report: &'a R,
    announce: &'a A,
    recent: &'a P,
}

/// Die neuesten `PREVIEW_MAX` UIDs, neueste zuerst.
fn newest(uids: &HashSet<Uid>) -> Vec<Uid> {
    let mut v: Vec<Uid> = uids.iter().copied().collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    v.truncate(PREVIEW_MAX);
    v
}

async fn run_session<R, A, P>(
    acc: &Account,
    password: &str,
    cmds: &mut UnboundedReceiver<AccountCmd>,
    out: &Outputs<'_, R, A, P>,
    acknowledged: &mut HashSet<Uid>,
    known: &mut Option<HashSet<Uid>>,
) -> Result<SessionEnd, SessionError>
where
    R: Fn(AccountState),
    A: Fn(usize, Vec<MailPreview>),
    P: Fn(Vec<MailPreview>),
{
    let (report, announce) = (out.report, out.announce);
    let mut session = connect(acc, password).await?;
    with_timeout(tr!("Ordner öffnen", "Open folder"), session.select(&acc.mailbox)).await?;
    let caps = with_timeout(tr!("Fähigkeiten", "Capabilities"), session.capabilities()).await?;
    let can_idle = caps.has_str("IDLE");

    let mut unseen: HashSet<Uid>;
    // Welche Mails das Menü gerade zeigt – nur bei Änderung neu abrufen.
    let mut listed: Option<Vec<Uid>> = None;
    loop {
        unseen = with_timeout(tr!("Suche", "Search"), session.uid_search("UNSEEN")).await?;
        // Gelesene oder gelöschte Mails aus der „gesehen“-Liste entfernen.
        acknowledged.retain(|uid| unseen.contains(uid));
        let fresh = unseen.iter().filter(|uid| !acknowledged.contains(uid)).count();
        report(AccountState::Online {
            unseen: unseen.len(),
            fresh,
        });

        let arrived: Vec<Uid> = match known.as_ref() {
            Some(k) => unseen.iter().copied().filter(|uid| !k.contains(uid)).collect(),
            None => Vec::new(),
        };
        *known = Some(unseen.clone());

        let top = newest(&unseen);
        if listed.as_ref() != Some(&top) {
            // Vorschau ist ein Extra: schlägt sie fehl, bleibt das Menü ohne Betreffzeilen.
            let items = if top.is_empty() {
                Vec::new()
            } else {
                fetch_previews(&mut session, &top).await.unwrap_or_default()
            };
            (out.recent)(items);
            listed = Some(top);
        }

        if !arrived.is_empty() {
            // Vorschau ist ein Extra: schlägt sie fehl, gibt es die Meldung trotzdem.
            let previews = fetch_previews(&mut session, &arrived).await.unwrap_or_default();
            announce(arrived.len(), previews);
        }

        let cmd = if can_idle {
            let mut idle = session.idle();
            with_timeout("IDLE", idle.init()).await?;
            let outcome = {
                let (fut, stop) = idle.wait_with_timeout(IDLE_REFRESH);
                tokio::pin!(fut);
                tokio::select! {
                    res = fut.as_mut() => res.map(|_| None),
                    cmd = cmds.recv() => {
                        drop(stop); // IDLE unterbrechen
                        fut.await.map(|_| Some(cmd.unwrap_or(AccountCmd::Quit)))
                    }
                }
            };
            let cmd = outcome.map_err(|e| SessionError::Other(format!("IDLE: {e}")))?;
            session = with_timeout(tr!("IDLE beenden", "End IDLE"), idle.done()).await?;
            cmd
        } else {
            tokio::select! {
                _ = sleep(POLL_INTERVAL) => None,
                cmd = cmds.recv() => Some(cmd.unwrap_or(AccountCmd::Quit)),
            }
        };

        match cmd {
            None | Some(AccountCmd::CheckNow) => {}
            Some(AccountCmd::Acknowledge) => acknowledged.extend(unseen.iter().copied()),
            Some(AccountCmd::Quit) => {
                let _ = timeout(Duration::from_secs(3), session.logout()).await;
                return Ok(SessionEnd::Quit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_unread_first() {
        let set: HashSet<Uid> = [4, 17, 9, 30, 2].into_iter().collect();
        assert_eq!(newest(&set), vec![30, 17, 9]);
        assert!(newest(&HashSet::new()).is_empty());
    }

    #[test]
    fn header_decoding_and_cleaning() {
        assert_eq!(
            decode_header(b"=?UTF-8?B?R3LDvMOfZSBhdXMgUGFzc2F1?="),
            "Grüße aus Passau"
        );
        assert_eq!(
            decode_header(b"=?ISO-8859-1?Q?Rechnung_f=FCr_Dezember?="),
            "Rechnung für Dezember"
        );
        assert_eq!(decode_header(b"plain subject"), "plain subject");
        assert_eq!(clean("a\r\nb\tc   d", 50), "a b c d");
        assert_eq!(clean("abcdef", 4), "abc…");
    }
}
