//! The Secret Service on Linux (GNOME Keyring, KWallet) and the Keychain on
//! macOS.

use std::io;

fn entry(target: &str, user: &str) -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new(target, user)
}

pub(super) fn read(target: &str, user: &str) -> Option<String> {
    let secret = entry(target, user).ok()?.get_password().ok()?;
    (!secret.is_empty()).then_some(secret)
}

pub(super) fn write(target: &str, user: &str, secret: &str) -> io::Result<()> {
    entry(target, user)
        .and_then(|entry| entry.set_password(secret))
        .map_err(io::Error::other)
}

pub(super) fn delete(target: &str, user: &str) -> io::Result<bool> {
    match entry(target, user).and_then(|entry| entry.delete_credential()) {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(error) => Err(io::Error::other(error)),
    }
}
