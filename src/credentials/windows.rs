//! Windows Credential Manager: each secret is a generic credential.

use std::io;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(super) fn read(target: &str, _user: &str) -> Option<String> {
    let target = wide(target);
    let mut found: *mut CREDENTIALW = null_mut();
    unsafe {
        if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 || found.is_null() {
            return None;
        }
        let credential = &*found;
        let bytes = if credential.CredentialBlob.is_null() {
            &[][..]
        } else {
            std::slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
        };
        let secret = String::from_utf8(bytes.to_vec()).ok();
        CredFree(found.cast());
        secret.filter(|secret| !secret.is_empty())
    }
}

pub(super) fn write(target: &str, user: &str, secret: &str) -> io::Result<()> {
    let target = wide(target);
    let user = wide(user);
    let mut blob = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_ptr() as *mut u16,
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: user.as_ptr() as *mut u16,
        ..unsafe { std::mem::zeroed() }
    };
    let written = unsafe { CredWriteW(&credential, 0) } != 0;
    blob.fill(0);
    if written {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(super) fn delete(target: &str, _user: &str) -> io::Result<bool> {
    let target = wide(target);
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
        return Ok(true);
    }
    if unsafe { GetLastError() } == ERROR_NOT_FOUND {
        Ok(false)
    } else {
        Err(io::Error::last_os_error())
    }
}
