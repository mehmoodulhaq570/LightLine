//! Secrets kept in the system's own store, never in LightLine's files:
//! Windows Credential Manager (Control Panel > Credential Manager > Windows
//! Credentials), the Secret Service on Linux, the Keychain on macOS. Each is
//! kept under a target name; the system encrypts it for the signed-in user.

#[cfg(windows)]
#[path = "credentials/windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "credentials/macos.rs"]
mod platform;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "credentials/linux.rs"]
mod platform;

use std::io;

/// What the store is called, for the user.
pub const STORE: &str = if cfg!(windows) {
    "Windows Credential Manager"
} else if cfg!(target_os = "macos") {
    "the Keychain"
} else {
    "your desktop's keyring"
};

/// The user name each secret is stored with.
const USER: &str = "LightLine";

/// The secret stored under `target`, if any.
pub fn read(target: &str) -> Option<String> {
    platform::read(target, USER)
}

/// Stores `secret` under `target`, replacing what was there.
pub fn write(target: &str, secret: &str) -> io::Result<()> {
    platform::write(target, USER, secret)
}

/// Removes the secret under `target`. False when there was none.
pub fn delete(target: &str) -> io::Result<bool> {
    platform::delete(target, USER)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Uses the real store of whoever runs it, cleaning up after itself.
    #[test]
    #[ignore = "writes to the system's store of secrets"]
    fn a_secret_is_written_read_and_deleted() {
        let target = format!("LightLine test credential {}", std::process::id());
        assert_eq!(read(&target), None);
        write(&target, "s3cret value").unwrap();
        assert_eq!(read(&target).as_deref(), Some("s3cret value"));
        write(&target, "replaced").unwrap();
        assert_eq!(read(&target).as_deref(), Some("replaced"));
        assert!(delete(&target).unwrap());
        assert_eq!(read(&target), None);
        assert!(!delete(&target).unwrap());
    }
}
