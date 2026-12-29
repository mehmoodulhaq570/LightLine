//! Linux: the Secret Service (GNOME Keyring, KWallet, KeePassXC).

use secret_service::blocking::SecretService;
use secret_service::{EncryptionType, Error};
use std::collections::HashMap;
use std::io;

/// What an item is found by.
fn attributes<'a>(target: &'a str, user: &'a str) -> HashMap<&'a str, &'a str> {
    HashMap::from([
        ("application", "LightLine"),
        ("target", target),
        ("username", user),
    ])
}

fn connect() -> Result<SecretService<'static>, secret_service::Error> {
    SecretService::connect(EncryptionType::Dh)
}

/// Doesn't unlock the store: that asks the user for a password, and waits
/// for it, whenever LightLine only wants to know whether there is a key.
/// Saving a key unlocks it, and most desktops do when the user signs in.
pub(super) fn read(target: &str, user: &str) -> Option<String> {
    let service = connect().ok()?;
    let found = service.search_items(attributes(target, user)).ok()?;
    let secret = found.unlocked.first()?.get_secret().ok()?;
    String::from_utf8(secret)
        .ok()
        .filter(|secret| !secret.is_empty())
}

pub(super) fn write(target: &str, user: &str, secret: &str) -> io::Result<()> {
    (|| {
        let service = connect()?;
        // Only the default store lasts: without one, `get_any_collection` would
        // take "session", which is forgotten at logout. The desktop asks for a
        // password for the new one.
        let store = match service.get_default_collection() {
            Err(Error::NoResult) => service.create_collection("Default", "default")?,
            store => store?,
        };
        if store.is_locked()? {
            store.unlock()?;
        }
        let replace = true;
        store.create_item(
            target,
            attributes(target, user),
            secret.as_bytes(),
            replace,
            "text/plain",
        )?;
        Ok(())
    })()
    .map_err(|error: secret_service::Error| io::Error::other(error.to_string()))
}

pub(super) fn delete(target: &str, user: &str) -> io::Result<bool> {
    (|| {
        let service = connect()?;
        let found = service.search_items(attributes(target, user))?;
        for item in &found.locked {
            item.unlock()?;
        }
        let items = found.unlocked.iter().chain(&found.locked);
        let mut any = false;
        for item in items {
            item.delete()?;
            any = true;
        }
        Ok(any)
    })()
    .map_err(|error: secret_service::Error| io::Error::other(error.to_string()))
}
