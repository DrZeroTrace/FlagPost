//! Passwortspeicher: Windows-Anmeldeinformationsverwaltung (über `keyring`).

const SERVICE: &str = "DrZeroTrace.FlagPost";

fn entry(account_id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, account_id).map_err(|e| format!("Passwortspeicher: {e}"))
}

pub fn get(account_id: &str) -> Result<String, String> {
    entry(account_id)?.get_password().map_err(|e| match e {
        keyring::Error::NoEntry => "Kein Passwort gespeichert – bitte unter „Konten verwalten“ eintragen".to_owned(),
        other => format!("Passwortspeicher: {other}"),
    })
}

pub fn set(account_id: &str, password: &str) -> Result<(), String> {
    entry(account_id)?
        .set_password(password)
        .map_err(|e| format!("Passwort konnte nicht gespeichert werden: {e}"))
}

pub fn delete(account_id: &str) -> Result<(), String> {
    match entry(account_id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Passwort konnte nicht gelöscht werden: {e}")),
    }
}
