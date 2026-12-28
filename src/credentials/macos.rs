//! macOS: the Keychain, a generic password for each secret.

use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::io;

/// errSecItemNotFound
const NOT_FOUND: i32 = -25300;

pub(super) fn read(target: &str, user: &str) -> Option<String> {
    let secret = get_generic_password(target, user).ok()?;
    String::from_utf8(secret)
        .ok()
        .filter(|secret| !secret.is_empty())
}

pub(super) fn write(target: &str, user: &str, secret: &str) -> io::Result<()> {
    set_generic_password(target, user, secret.as_bytes()).map_err(io::Error::other)
}

pub(super) fn delete(target: &str, user: &str) -> io::Result<bool> {
    match delete_generic_password(target, user) {
        Ok(()) => Ok(true),
        Err(error) if error.code() == NOT_FOUND => Ok(false),
        Err(error) => Err(io::Error::other(error)),
    }
}
