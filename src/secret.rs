//! Passwortspeicher des Systems (über `keyring`): Windows-Anmeldeinformationsverwaltung
//! bzw. Secret Service unter Linux (GNOME-Schlüsselbund, KWallet).

#[cfg(windows)]
pub const STORE_NAME: &str = "Windows Credential Manager";
#[cfg(not(windows))]
pub const STORE_NAME: &str = "system keyring (Secret Service)";

use crate::{tr, trf};

const SERVICE: &str = "DrZeroTrace.FlagPost";

fn entry(account_id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, account_id).map_err(|e| trf!("Passwortspeicher: {e}", "Credential store: {e}"))
}

pub fn get(account_id: &str) -> Result<String, String> {
    entry(account_id)?.get_password().map_err(|e| match e {
        keyring::Error::NoEntry => tr!(
            "Kein Passwort gespeichert – bitte unter „Konten verwalten“ eintragen",
            "No password stored – please enter it under “Manage accounts”"
        )
        .to_owned(),
        other => trf!("Passwortspeicher: {other}", "Credential store: {other}"),
    })
}

pub fn set(account_id: &str, password: &str) -> Result<(), String> {
    entry(account_id)?.set_password(password).map_err(|e| {
        trf!(
            "Passwort konnte nicht gespeichert werden: {e}",
            "Could not save password: {e}"
        )
    })
}

pub fn delete(account_id: &str) -> Result<(), String> {
    match entry(account_id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(trf!(
            "Passwort konnte nicht gelöscht werden: {e}",
            "Could not delete password: {e}"
        )),
    }
}
