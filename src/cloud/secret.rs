//! The secret key of the storage. Windows keeps it for this user (Credential
//! Manager), so it is never in the settings, the log or a report.

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

/// A scripted run keeps its own.
fn name() -> HSTRING {
    HSTRING::from(if crate::scripted::alone() || cfg!(test) { "NoxClip cloud storage (test)" } else { "NoxClip cloud storage" })
}

pub fn keep_secret(key_id: &str, secret: &str) -> Result<(), String> {
    keep(&name(), key_id, secret)
}

/// `None` as well if it belongs to another access key.
pub fn secret(key_id: &str) -> Option<String> {
    read(&name()).and_then(|(owner, secret)| (owner == key_id).then_some(secret))
}

pub fn forget_secret() {
    // SAFETY: only a name goes in. Fails if there is none, which is fine.
    let _ = unsafe { CredDeleteW(&name(), CRED_TYPE_GENERIC, 0) };
}

fn keep(name: &HSTRING, owner: &str, secret: &str) -> Result<(), String> {
    let owner = HSTRING::from(owner);
    let text = |words: &HSTRING| PWSTR(words.as_ptr().cast_mut());
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: text(name),
        UserName: text(&owner),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_ptr().cast_mut(),
        // On this PC only.
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call, which only reads them.
    unsafe { CredWriteW(&entry, 0) }.map_err(|why| why.message())
}

fn read(name: &HSTRING) -> Option<(String, String)> {
    let mut entry: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: when it works, `entry` and what it points to are valid until
    // they are given back.
    unsafe {
        CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, 0, &mut entry).ok()?;
        let one = &*entry;
        let owner = if one.UserName.is_null() { String::new() } else { one.UserName.to_string().unwrap_or_default() };
        let secret = match one.CredentialBlobSize {
            0 => Vec::new(),
            size => std::slice::from_raw_parts(one.CredentialBlob, size as usize).to_vec(),
        };
        CredFree(entry.cast());
        Some((owner, String::from_utf8(secret).ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_keeps_it() {
        let name = HSTRING::from(format!("Rewarp test {}", std::process::id()));
        assert_eq!(read(&name), None);
        keep(&name, "AKIA1", "geheim/+ä").unwrap();
        assert_eq!(read(&name), Some(("AKIA1".to_owned(), "geheim/+ä".to_owned())));
        keep(&name, "AKIA2", "other").unwrap();
        assert_eq!(read(&name), Some(("AKIA2".to_owned(), "other".to_owned())));
        // SAFETY: only a name goes in.
        unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, 0) }.unwrap();
        assert_eq!(read(&name), None);
    }
}
