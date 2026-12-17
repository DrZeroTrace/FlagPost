//! Eingebaute Serverdaten der gängigsten E-Mail-Anbieter.
//!
//! Erkennung in zwei Stufen:
//! 1. über die Domain der E-Mail-Adresse (gmx.de, web.de, t-online.de …)
//! 2. bei eigenen Domains über den MX-Eintrag im DNS (z. B. mx00.ionos.de → IONOS)

use hickory_resolver::proto::rr::RData;
use hickory_resolver::TokioResolver;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    /// Normales Passwort.
    Password,
    /// Eigenes App-Passwort nötig (bei aktivierter Zwei-Faktor-Anmeldung).
    AppPassword,
    /// Nur OAuth2 – mit Passwort nicht möglich.
    OAuthOnly,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Provider {
    pub name: &'static str,
    pub domains: &'static [&'static str],
    /// Endungen von MX-Servern, an denen der Anbieter bei eigenen Domains erkannt wird.
    pub mx: &'static [&'static str],
    pub imap: (&'static str, u16),
    pub smtp: (&'static str, u16),
    pub webmail: &'static str,
    pub login: Login,
    note: &'static str,
    note_en: &'static str,
    /// Seite, auf der man das nötige App-Passwort bzw. die IMAP-Freigabe einstellt.
    pub help_url: &'static str,
}

impl Provider {
    /// Hinweis in der aktiven Sprache (leer, wenn es nichts zu beachten gibt).
    pub fn note(&self) -> &'static str {
        if crate::i18n::is_en() {
            self.note_en
        } else {
            self.note
        }
    }
}

/// Wie ein Anbieter für eine Adresse gefunden wurde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detection {
    Known(&'static Provider),
    /// Eigene Domain bei einem bekannten Anbieter (über MX erkannt).
    ViaMx {
        provider: &'static Provider,
        mx_host: String,
    },
    /// Hoster, bei dem der IMAP-Server dem MX-Server entspricht (z. B. ALL-INKL, netcup).
    MxHost {
        hoster: &'static str,
        host: String,
    },
    Unknown,
}

pub static PROVIDERS: &[Provider] = &[
    Provider {
        name: "GMX",
        domains: &["gmx.de", "gmx.net", "gmx.at", "gmx.ch", "gmx.eu", "gmx.info", "gmx.biz", "gmx.org"],
        mx: &["gmx.net"],
        imap: ("imap.gmx.net", 993),
        smtp: ("mail.gmx.net", 587),
        webmail: "https://www.gmx.net",
        login: Login::Password,
        note: "IMAP muss einmalig freigeschaltet werden: GMX → Einstellungen → POP3/IMAP Abruf → „POP3 und IMAP Zugriff erlauben“.",
        note_en: "IMAP must be enabled once: GMX → Settings → POP3/IMAP → “Allow POP3 and IMAP access”.",
        help_url: "https://www.gmx.net/mail/pop3-imap/",
    },
    Provider {
        name: "GMX (international)",
        domains: &["gmx.com", "gmx.us", "gmx.co.uk", "gmx.fr", "gmx.es"],
        mx: &["gmx.com"],
        imap: ("imap.gmx.com", 993),
        smtp: ("mail.gmx.com", 587),
        webmail: "https://www.gmx.com",
        login: Login::Password,
        note: "IMAP muss in den GMX-Einstellungen unter „POP3 & IMAP“ freigeschaltet werden.",
        note_en: "IMAP must be enabled in the GMX settings under “POP3 & IMAP”.",
        help_url: "https://www.gmx.com",
    },
    Provider {
        name: "WEB.DE",
        domains: &["web.de"],
        mx: &["web.de"],
        imap: ("imap.web.de", 993),
        smtp: ("smtp.web.de", 587),
        webmail: "https://web.de",
        login: Login::Password,
        note: "IMAP muss einmalig freigeschaltet werden: WEB.DE → Einstellungen → POP3/IMAP Abruf.",
        note_en: "IMAP must be enabled once: WEB.DE → Settings → POP3/IMAP.",
        help_url: "https://web.de/email/",
    },
    Provider {
        name: "IONOS",
        domains: &["ionos.de", "ionos.com"],
        mx: &["ionos.de", "ionos.com", "ionos.co.uk", "ionos.es", "ionos.fr", "kundenserver.de", "schlund.de"],
        imap: ("imap.ionos.de", 993),
        smtp: ("smtp.ionos.de", 465),
        webmail: "https://mail.ionos.de",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "1&1",
        domains: &["1und1.de", "online.de", "onlinehome.de", "sofortstart.de", "sofort-start.de", "sofortsurf.de", "go4more.de"],
        mx: &["1und1.de"],
        imap: ("imap.1und1.de", 993),
        smtp: ("smtp.1und1.de", 465),
        webmail: "https://email.1und1.de",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "Telekom (T-Online)",
        domains: &["t-online.de", "magenta.de"],
        mx: &["t-online.de"],
        imap: ("secureimap.t-online.de", 993),
        smtp: ("securesmtp.t-online.de", 465),
        webmail: "https://email.t-online.de",
        login: Login::AppPassword,
        note: "Benötigt das „Passwort für E-Mail-Programme“ (E-Mail Center → Einstellungen → Passwörter), nicht das Login-Passwort.",
        note_en: "Requires the “password for e-mail programs” (E-Mail Center → Settings → Passwords), not your login password.",
        help_url: "https://email.t-online.de",
    },
    Provider {
        name: "Gmail",
        domains: &["gmail.com", "googlemail.com"],
        mx: &["google.com", "googlemail.com"],
        imap: ("imap.gmail.com", 993),
        smtp: ("smtp.gmail.com", 465),
        webmail: "https://mail.google.com",
        login: Login::AppPassword,
        note: "Benötigt ein App-Passwort: Google-Konto → Sicherheit → Bestätigung in zwei Schritten → App-Passwörter.",
        note_en: "Requires an app password: Google Account → Security → 2-Step Verification → App passwords.",
        help_url: "https://myaccount.google.com/apppasswords",
    },
    Provider {
        name: "Outlook.com / Hotmail",
        domains: &[
            "outlook.com", "outlook.de", "hotmail.com", "hotmail.de", "live.com", "live.de", "msn.com",
        ],
        mx: &["outlook.com", "olc.protection.outlook.com"],
        imap: ("outlook.office365.com", 993),
        smtp: ("smtp-mail.outlook.com", 587),
        webmail: "https://outlook.live.com/mail",
        login: Login::OAuthOnly,
        note: "Microsoft erlaubt seit September 2024 keine Anmeldung mit Passwort mehr (nur OAuth2). Dieses Konto kann FlagPost derzeit nicht überwachen.",
        note_en: "Since September 2024 Microsoft no longer allows password sign-in (OAuth2 only). FlagPost cannot monitor this account yet.",
        help_url: "",
    },
    Provider {
        name: "Yahoo Mail",
        domains: &["yahoo.com", "yahoo.de", "ymail.com", "rocketmail.com"],
        mx: &["yahoodns.net"],
        imap: ("imap.mail.yahoo.com", 993),
        smtp: ("smtp.mail.yahoo.com", 465),
        webmail: "https://mail.yahoo.com",
        login: Login::AppPassword,
        note: "Benötigt ein App-Passwort: Yahoo-Kontosicherheit → App-Passwort generieren.",
        note_en: "Requires an app password: Yahoo Account Security → Generate app password.",
        help_url: "https://login.yahoo.com/account/security",
    },
    Provider {
        name: "iCloud",
        domains: &["icloud.com", "me.com", "mac.com"],
        mx: &["icloud.com"],
        imap: ("imap.mail.me.com", 993),
        smtp: ("smtp.mail.me.com", 587),
        webmail: "https://www.icloud.com/mail",
        login: Login::AppPassword,
        note: "Benötigt ein app-spezifisches Passwort: account.apple.com → Anmeldung und Sicherheit → App-spezifische Passwörter.",
        note_en: "Requires an app-specific password: account.apple.com → Sign-In and Security → App-Specific Passwords.",
        help_url: "https://account.apple.com",
    },
    Provider {
        name: "AOL",
        domains: &["aol.com", "aol.de", "aim.com"],
        mx: &["aol.com"],
        imap: ("imap.aol.com", 993),
        smtp: ("smtp.aol.com", 465),
        webmail: "https://mail.aol.com",
        login: Login::AppPassword,
        note: "Benötigt ein App-Passwort aus den AOL-Kontosicherheitseinstellungen.",
        note_en: "Requires an app password from your AOL account security settings.",
        help_url: "https://login.aol.com/account/security",
    },
    Provider {
        name: "Vodafone",
        domains: &["vodafone.de", "vodafonemail.de", "arcor.de", "kabelmail.de", "unitybox.de", "kabelbw.de"],
        mx: &["vodafonemail.de", "arcor.de"],
        imap: ("imap.vodafonemail.de", 993),
        smtp: ("smtp.vodafonemail.de", 465),
        webmail: "https://mail.vodafone.de",
        login: Login::Password,
        note: "Benötigt das E-Mail-/IMAP-Passwort.",
        note_en: "Requires your e-mail/IMAP password.",
        help_url: "",
    },
    Provider {
        name: "freenet",
        domains: &["freenet.de"],
        mx: &["freenet.de"],
        imap: ("mx.freenet.de", 993),
        smtp: ("mx.freenet.de", 587),
        webmail: "https://webmail.freenet.de",
        login: Login::Password,
        note: "Der Zugriff für E-Mail-Programme muss bei freenet einmalig freigeschaltet werden.",
        note_en: "Access for e-mail programs must be enabled once in your freenet account.",
        help_url: "https://webmail.freenet.de",
    },
    Provider {
        name: "Posteo",
        domains: &["posteo.de", "posteo.net", "posteo.eu", "posteo.at", "posteo.ch", "posteo.org"],
        mx: &["posteo.de"],
        imap: ("posteo.de", 993),
        smtp: ("posteo.de", 465),
        webmail: "https://posteo.de/webmail",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "mailbox.org",
        domains: &["mailbox.org"],
        mx: &["mailbox.org"],
        imap: ("imap.mailbox.org", 993),
        smtp: ("smtp.mailbox.org", 465),
        webmail: "https://login.mailbox.org",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "mail.de",
        domains: &["mail.de"],
        mx: &["mail.de"],
        imap: ("imap.mail.de", 993),
        smtp: ("smtp.mail.de", 465),
        webmail: "https://mail.de",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "o2",
        domains: &["o2online.de"],
        mx: &["o2online.de"],
        imap: ("mail.o2online.de", 993),
        smtp: ("smtp.o2online.de", 465),
        webmail: "https://email.o2online.de",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "STRATO",
        domains: &["strato.de"],
        mx: &["rzone.de", "strato.de"],
        imap: ("imap.strato.de", 993),
        smtp: ("smtp.strato.de", 465),
        webmail: "https://webmail.strato.de",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "NetCologne",
        domains: &["netcologne.de"],
        mx: &["netcologne.de"],
        imap: ("imap.netcologne.de", 993),
        smtp: ("smtp.netcologne.de", 465),
        webmail: "https://webmail.netcologne.de",
        login: Login::Password,
        note: "",
        note_en: "",
        help_url: "",
    },
    Provider {
        name: "Zoho Mail (EU)",
        domains: &["zohomail.eu"],
        mx: &["zoho.eu"],
        imap: ("imap.zoho.eu", 993),
        smtp: ("smtp.zoho.eu", 465),
        webmail: "https://mail.zoho.eu",
        login: Login::AppPassword,
        note: "IMAP muss in den Zoho-Einstellungen aktiviert sein; bei Zwei-Faktor-Anmeldung App-Passwort verwenden.",
        note_en: "IMAP must be enabled in the Zoho settings; with two-factor sign-in, use an app password.",
        help_url: "https://accounts.zoho.eu",
    },
    Provider {
        name: "Zoho Mail",
        domains: &["zohomail.com", "zoho.com"],
        mx: &["zoho.com"],
        imap: ("imap.zoho.com", 993),
        smtp: ("smtp.zoho.com", 465),
        webmail: "https://mail.zoho.com",
        login: Login::AppPassword,
        note: "IMAP muss in den Zoho-Einstellungen aktiviert sein; bei Zwei-Faktor-Anmeldung App-Passwort verwenden.",
        note_en: "IMAP must be enabled in the Zoho settings; with two-factor sign-in, use an app password.",
        help_url: "https://accounts.zoho.com",
    },
    Provider {
        name: "Microsoft 365",
        domains: &[],
        mx: &["mail.protection.outlook.com"],
        imap: ("outlook.office365.com", 993),
        smtp: ("smtp.office365.com", 587),
        webmail: "https://outlook.office.com/mail",
        login: Login::OAuthOnly,
        note: "Microsoft 365 erlaubt keine Anmeldung mit Passwort (nur OAuth2). Dieses Konto kann FlagPost derzeit nicht überwachen.",
        note_en: "Microsoft 365 does not allow password sign-in (OAuth2 only). FlagPost cannot monitor this account yet.",
        help_url: "",
    },
    Provider {
        name: "Google Workspace",
        domains: &[],
        mx: &["aspmx.l.google.com", "googlemail.com", "google.com"],
        imap: ("imap.gmail.com", 993),
        smtp: ("smtp.gmail.com", 465),
        webmail: "https://mail.google.com",
        login: Login::AppPassword,
        note: "Benötigt ein App-Passwort (Google-Konto → Sicherheit → App-Passwörter). IMAP muss vom Administrator erlaubt sein.",
        note_en: "Requires an app password (Google Account → Security → App passwords). IMAP must be allowed by your administrator.",
        help_url: "https://myaccount.google.com/apppasswords",
    },
    Provider {
        name: "Proton Mail",
        domains: &["proton.me", "protonmail.com", "protonmail.ch", "pm.me"],
        mx: &["protonmail.ch"],
        imap: ("127.0.0.1", 1143),
        smtp: ("127.0.0.1", 1025),
        webmail: "https://mail.proton.me",
        login: Login::OAuthOnly,
        note: "Proton bietet IMAP nur über die lokale „Proton Mail Bridge“ ohne TLS-Zertifikat. Das unterstützt FlagPost derzeit nicht.",
        note_en: "Proton offers IMAP only through the local “Proton Mail Bridge” without a TLS certificate. FlagPost does not support this yet.",
        help_url: "",
    },
];

/// Hoster, deren IMAP-Server identisch mit dem MX-Server der Domain ist.
static MX_IS_IMAP: &[(&str, &str)] = &[("kasserver.com", "ALL-INKL"), ("netcup.net", "netcup")];

fn domain_of(email: &str) -> Option<String> {
    let (_, domain) = email.trim().rsplit_once('@')?;
    let d = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    (!d.is_empty() && d.contains('.')).then_some(d)
}

fn host_matches(host: &str, suffix: &str) -> bool {
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

pub fn by_domain(domain: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.domains.contains(&domain))
}

/// Ordnet MX-Server (nach Priorität sortiert) einem Anbieter zu.
pub fn by_mx(mx_hosts: &[String]) -> Detection {
    for host in mx_hosts {
        // Längste passende Endung gewinnt (Microsoft 365 vor Outlook.com usw.).
        let best = PROVIDERS
            .iter()
            .flat_map(|p| p.mx.iter().map(move |s| (p, *s)))
            .filter(|(_, suffix)| host_matches(host, suffix))
            .max_by_key(|(_, suffix)| suffix.len());
        if let Some((provider, _)) = best {
            return Detection::ViaMx {
                provider,
                mx_host: host.clone(),
            };
        }
        if let Some((_, hoster)) = MX_IS_IMAP.iter().find(|(s, _)| host_matches(host, s)) {
            return Detection::MxHost {
                hoster,
                host: host.clone(),
            };
        }
    }
    Detection::Unknown
}

/// MX-Einträge einer Domain, sortiert nach Priorität. Leer bei Fehler.
pub async fn mx_hosts(domain: &str) -> Vec<String> {
    let Ok(builder) = TokioResolver::builder_tokio() else {
        return Vec::new();
    };
    let Ok(resolver) = builder.build() else {
        return Vec::new();
    };
    let Ok(Ok(lookup)) = tokio::time::timeout(Duration::from_secs(6), resolver.mx_lookup(domain)).await else {
        return Vec::new();
    };
    let mut records: Vec<(u16, String)> = lookup
        .answers()
        .iter()
        .filter_map(|r| match &r.data {
            RData::MX(mx) => Some((
                mx.preference,
                mx.exchange.to_utf8().trim_end_matches('.').to_ascii_lowercase(),
            )),
            _ => None,
        })
        .filter(|(_, h)| !h.is_empty())
        .collect();
    records.sort();
    records.into_iter().map(|(_, h)| h).collect()
}

/// Vollständige Erkennung für eine E-Mail-Adresse.
pub async fn detect(email: &str) -> Detection {
    let Some(domain) = domain_of(email) else {
        return Detection::Unknown;
    };
    if let Some(p) = by_domain(&domain) {
        return Detection::Known(p);
    }
    by_mx(&mx_hosts(&domain).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(d: &Detection) -> &str {
        match d {
            Detection::Known(p) | Detection::ViaMx { provider: p, .. } => p.name,
            Detection::MxHost { hoster, .. } => hoster,
            Detection::Unknown => "",
        }
    }

    #[test]
    fn known_domains() {
        assert_eq!(by_domain("gmx.de").unwrap().imap.0, "imap.gmx.net");
        assert_eq!(by_domain("t-online.de").unwrap().imap.0, "secureimap.t-online.de");
        assert_eq!(by_domain("arcor.de").unwrap().imap.0, "imap.vodafonemail.de");
        assert_eq!(by_domain("hotmail.de").unwrap().login, Login::OAuthOnly);
        assert!(by_domain("example.org").is_none());
    }

    #[test]
    fn mx_matching() {
        let d = by_mx(&["mx00.ionos.de".into()]);
        assert_eq!(name(&d), "IONOS");
        let d = by_mx(&["mx01.kundenserver.de".into()]);
        assert_eq!(name(&d), "IONOS");
        let d = by_mx(&["firma-de.mail.protection.outlook.com".into()]);
        assert_eq!(name(&d), "Microsoft 365");
        let d = by_mx(&["aspmx.l.google.com".into()]);
        assert_eq!(name(&d), "Google Workspace");
        let d = by_mx(&["smtpin.rzone.de".into()]);
        assert_eq!(name(&d), "STRATO");
        let d = by_mx(&["w0123456.kasserver.com".into()]);
        assert_eq!(
            d,
            Detection::MxHost {
                hoster: "ALL-INKL",
                host: "w0123456.kasserver.com".into()
            }
        );
        assert_eq!(by_mx(&["mail.example.org".into()]), Detection::Unknown);
        // keine Teilwort-Treffer
        assert_eq!(by_mx(&["notionos.de".into()]), Detection::Unknown);
    }

    #[test]
    fn domain_parsing() {
        assert_eq!(domain_of(" Max@Donkload.ORG "), Some("donkload.org".into()));
        assert_eq!(domain_of("kein-at"), None);
        assert_eq!(domain_of("a@localhost"), None);
    }

    #[test]
    fn table_is_consistent() {
        let mut seen = std::collections::HashSet::new();
        for p in PROVIDERS {
            for d in p.domains {
                assert!(seen.insert(*d), "Domain doppelt: {d}");
            }
            assert!(p.webmail.starts_with("https://"), "{}", p.name);
        }
    }
}

#[cfg(test)]
mod live {
    #[test]
    #[ignore = "benötigt Internet"]
    fn live_mx() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for email in [
            "x@donkload.org",
            "x@gmx.de",
            "x@posteo.de",
            "x@heise.de",
            "x@spiegel.de",
        ] {
            let d = rt.block_on(super::detect(email));
            let hosts = rt.block_on(super::mx_hosts(email.split('@').nth(1).unwrap()));
            println!("{email:20} → {d:?}  MX={hosts:?}");
        }
    }
}
