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
    Online { unseen: usize, fresh: usize },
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
    State { id: String, state: AccountState },
}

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
                    notify(Event::ConfigError(trf!("Laufzeit konnte nicht starten: {e}", "Runtime failed to start: {e}")));
                    return;
                }
            };
            rt.block_on(manager(rx, notify));
        })
        .map_err(|e| trf!("Hintergrund-Thread konnte nicht starten: {e}", "Background thread failed to start: {e}"))?;
    Ok(tx)
}

struct Worker {
    tx: UnboundedSender<AccountCmd>,
    handle: JoinHandle<()>,
}

async fn manager(mut rx: UnboundedReceiver<Command>, notify: Notify) {
    let mut workers: HashMap<String, Worker> = HashMap::new();
    start_all(&mut workers, &notify);

    while let Some(cmd) = rx.recv().await {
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
                start_all(&mut workers, &notify);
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

fn start_all(workers: &mut HashMap<String, Worker>, notify: &Notify) {
    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            notify(Event::ConfigError(e));
            notify(Event::Accounts(Vec::new()));
            return;
        }
    };
    notify(Event::Accounts(
        cfg.accounts
            .iter()
            .map(|a| AccountInfo { id: a.id.clone(), name: a.name.clone(), open: a.open.clone() })
            .collect(),
    ));
    for acc in cfg.accounts {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = acc.id.clone();
        let handle = tokio::spawn(account_loop(acc, rx, notify.clone()));
        workers.insert(id, Worker { tx, handle });
    }
}

enum SessionEnd {
    Quit,
}

enum SessionError {
    Auth(String),
    Other(String),
}

async fn account_loop(acc: Account, mut cmds: UnboundedReceiver<AccountCmd>, notify: Notify) {
    let report = |state: AccountState| notify(Event::State { id: acc.id.clone(), state });
    let mut acknowledged: HashSet<Uid> = HashSet::new();
    let mut backoff = BACKOFF_MIN;

    loop {
        report(AccountState::Connecting);

        let result = match secret::get(&acc.id) {
            Ok(pw) => run_session(&acc, &pw, &mut cmds, &report, &mut acknowledged).await,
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
async fn wait_for_command(
    cmds: &mut UnboundedReceiver<AccountCmd>,
    limit: Option<Duration>,
) -> Option<AccountCmd> {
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
        Err(_) => Err(SessionError::Other(trf!("{what}: Zeitüberschreitung", "{what}: timed out"))),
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
            return Err(SessionError::Other(trf!("{} nicht erreichbar: {}", "{} unreachable: {}", acc.host, e)))
        }
        Err(_) => return Err(SessionError::Other(trf!("{} antwortet nicht", "{} is not responding", acc.host))),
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
        Err(_) => return Err(SessionError::Other(tr!("Begrüßung: Zeitüberschreitung", "Greeting: timed out").into())),
    }

    match timeout(COMMAND_TIMEOUT, client.login(&acc.username, password)).await {
        Ok(Ok(session)) => Ok(session),
        Ok(Err((async_imap::error::Error::No(msg), _))) => Err(SessionError::Auth(trf!(
            "Anmeldung abgelehnt ({})",
            "Login rejected ({})",
            msg.trim()
        ))),
        Ok(Err((e, _))) => Err(SessionError::Other(trf!("Anmeldung: {e}", "Login: {e}"))),
        Err(_) => Err(SessionError::Other(tr!("Anmeldung: Zeitüberschreitung", "Login: timed out").into())),
    }
}

/// Verbindungstest für die Kontoeinrichtung. Liefert die Zahl ungelesener Mails.
pub async fn test_account(acc: &Account, password: &str) -> Result<usize, String> {
    let err = |e: SessionError| match e {
        SessionError::Auth(m) | SessionError::Other(m) => m,
    };
    let mut session = connect(acc, password).await.map_err(err)?;
    with_timeout(tr!("Ordner öffnen", "Open folder"), session.select(&acc.mailbox)).await.map_err(err)?;
    let unseen = with_timeout(tr!("Suche", "Search"), session.uid_search("UNSEEN")).await.map_err(err)?;
    let _ = timeout(Duration::from_secs(5), session.logout()).await;
    Ok(unseen.len())
}

async fn run_session(
    acc: &Account,
    password: &str,
    cmds: &mut UnboundedReceiver<AccountCmd>,
    report: &impl Fn(AccountState),
    acknowledged: &mut HashSet<Uid>,
) -> Result<SessionEnd, SessionError> {
    let mut session = connect(acc, password).await?;
    with_timeout(tr!("Ordner öffnen", "Open folder"), session.select(&acc.mailbox)).await?;
    let caps = with_timeout(tr!("Fähigkeiten", "Capabilities"), session.capabilities()).await?;
    let can_idle = caps.has_str("IDLE");

    let mut unseen: HashSet<Uid>;
    loop {
        unseen = with_timeout(tr!("Suche", "Search"), session.uid_search("UNSEEN")).await?;
        // Gelesene oder gelöschte Mails aus der „gesehen“-Liste entfernen.
        acknowledged.retain(|uid| unseen.contains(uid));
        let fresh = unseen.iter().filter(|uid| !acknowledged.contains(uid)).count();
        report(AccountState::Online { unseen: unseen.len(), fresh });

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
