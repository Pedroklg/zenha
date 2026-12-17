//! Persisting the server password in Windows Credential Manager.

#[cfg(windows)]
const SERVICE: &str = "zenha";
#[cfg(windows)]
const IDENTITY_SERVICE: &str = "zenha-identity";
#[cfg(windows)]
const IDENTITY_USER: &str = "client_id";
#[cfg(windows)]
const DEVICE_SERVICE: &str = "zenha-device";

/// Loads the saved password for `server` from Windows Credential Manager.
/// Returns `None` if there is no saved entry, if `server` is empty, or on
/// non-Windows platforms; access failures are only logged.
#[cfg(windows)]
pub fn load(server: &str) -> Option<String> {
    let user = server.trim();
    if user.is_empty() {
        return None;
    }
    match zenha_core::win_platform::credentials::read_password(SERVICE, user) {
        Ok(Some(password)) if !password.is_empty() => Some(password),
        Ok(_) => None,
        Err(err) => {
            tracing::warn!(%err, server = %user, "failed to load server password");
            None
        }
    }
}

#[cfg(not(windows))]
pub fn load(_server: &str) -> Option<String> {
    None
}

/// Saves the password for `server` in Windows Credential Manager synchronously.
#[cfg(windows)]
pub fn store(server: &str, password: &str) {
    let user = server.trim();
    if user.is_empty() || password.is_empty() {
        return;
    }
    if let Err(err) = zenha_core::win_platform::credentials::write_password(SERVICE, user, password)
    {
        tracing::warn!(%err, server = %user, "failed to save server password");
    }
}

#[cfg(not(windows))]
pub fn store(_server: &str, _password: &str) {}

/// Removes the saved password for `server` from Windows Credential Manager synchronously.
#[cfg(windows)]
pub fn forget(server: &str) {
    let user = server.trim();
    if user.is_empty() {
        return;
    }
    if let Err(err) = zenha_core::win_platform::credentials::delete_password(SERVICE, user) {
        tracing::warn!(%err, server = %user, "failed to delete server password");
    }
}

#[cfg(not(windows))]
pub fn forget(_server: &str) {}

/// Saves the password on a short-lived thread so the GUI is not blocked.
pub fn store_in_background(server: String, password: String) {
    if server.trim().is_empty() || password.is_empty() {
        return;
    }
    std::thread::spawn(move || store(&server, &password));
}

/// Removes the password on a short-lived thread so the GUI is not blocked.
pub fn forget_in_background(server: String) {
    if server.trim().is_empty() {
        return;
    }
    std::thread::spawn(move || forget(&server));
}

/// Loads the saved `client_id` from Windows Credential Manager.
#[cfg(windows)]
pub fn load_identity() -> Option<String> {
    match zenha_core::win_platform::credentials::read_password(IDENTITY_SERVICE, IDENTITY_USER) {
        Ok(Some(id)) if !id.is_empty() => Some(id),
        Ok(_) => None,
        Err(err) => {
            tracing::warn!(%err, "failed to load client id");
            None
        }
    }
}

#[cfg(not(windows))]
pub fn load_identity() -> Option<String> {
    None
}

/// Saves the `client_id` in Windows Credential Manager synchronously.
#[cfg(windows)]
pub fn store_identity(client_id: &str) {
    let id = client_id.trim();
    if id.is_empty() {
        return;
    }
    if let Err(err) =
        zenha_core::win_platform::credentials::write_password(IDENTITY_SERVICE, IDENTITY_USER, id)
    {
        tracing::warn!(%err, "failed to save client id");
    }
}

#[cfg(not(windows))]
pub fn store_identity(_client_id: &str) {}

/// Loads the saved per-server device secret from Windows Credential Manager.
#[cfg(windows)]
pub fn load_device_secret(server: &str) -> Option<String> {
    let user = server.trim();
    if user.is_empty() {
        return None;
    }
    match zenha_core::win_platform::credentials::read_password(DEVICE_SERVICE, user) {
        Ok(Some(secret)) if !secret.is_empty() => Some(secret),
        Ok(_) => None,
        Err(err) => {
            tracing::warn!(%err, server = %user, "failed to load device secret");
            None
        }
    }
}

#[cfg(not(windows))]
pub fn load_device_secret(_server: &str) -> Option<String> {
    None
}

/// Saves the per-server device secret in Windows Credential Manager synchronously.
#[cfg(windows)]
pub fn store_device_secret(server: &str, secret: &str) {
    let user = server.trim();
    if user.is_empty() || secret.is_empty() {
        return;
    }
    if let Err(err) =
        zenha_core::win_platform::credentials::write_password(DEVICE_SERVICE, user, secret)
    {
        tracing::warn!(%err, server = %user, "failed to save device secret");
    }
}

#[cfg(not(windows))]
pub fn store_device_secret(_server: &str, _secret: &str) {}

/// Saves the per-server device secret on a short-lived thread so the GUI is not blocked.
pub fn store_device_secret_in_background(server: String, secret: String) {
    if server.trim().is_empty() || secret.is_empty() {
        return;
    }
    std::thread::spawn(move || store_device_secret(&server, &secret));
}

#[cfg(windows)]
const RECOVERY_SERVICE: &str = "Zenha.RecoveryCode";

pub fn load_recovery_code(_server: &str) -> Option<String> {
    #[cfg(windows)]
    if !_server.is_empty() {
        return zenha_core::win_platform::credentials::read_password(RECOVERY_SERVICE, _server)
            .ok()
            .flatten();
    }
    None
}

pub fn store_recovery_code(_server: String, _code: String) {
    #[cfg(windows)]
    if !_server.is_empty() {
        std::thread::spawn(move || {
            if let Err(err) = zenha_core::win_platform::credentials::write_password(
                RECOVERY_SERVICE,
                &_server,
                &_code,
            ) {
                tracing::warn!(%err,"failed to save recovery code");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_server_does_not_hit_keyring() {
        assert_eq!(load(""), None);
        assert_eq!(load("   "), None);
        store("", "segredo");
        store("   ", "segredo");
        store("https://voz.exemplo", "");
        forget("");
        forget("   ");
        store_identity("");
        store_identity("   ");
        assert_eq!(load_device_secret(""), None);
        assert_eq!(load_device_secret("   "), None);
        store_device_secret("", "segredo");
        store_device_secret("   ", "segredo");
        store_device_secret("https://voz.exemplo", "");
    }
}
