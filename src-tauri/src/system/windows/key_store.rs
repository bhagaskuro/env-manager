//! The encryption key lives in the Credential Manager. It keeps the key away from other users, and
//! on this PC.

use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Error, Result};

const ACCOUNT: &str = "vault-key";

pub fn read(service: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    let result = unsafe { CredReadW(&HSTRING::from(service), CRED_TYPE_GENERIC, None, &mut found) };
    match result {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
        Err(e) => Err(Error::KeyStore(e.message())),
        // SAFETY: `found` is valid until `CredFree`.
        Ok(()) => unsafe {
            let credential = &*found;
            let size = credential.CredentialBlobSize as usize;
            let mut key = Vec::new();
            if size > 0 {
                let blob = std::slice::from_raw_parts_mut(credential.CredentialBlob, size);
                key.extend_from_slice(blob);
                blob.zeroize();
            }
            CredFree(found.cast());
            Ok(Some(Zeroizing::new(key)))
        },
    }
}

pub fn write(service: &str, key: &[u8]) -> Result<()> {
    let name = HSTRING::from(service);
    let account = HSTRING::from(ACCOUNT);
    let mut key = Zeroizing::new(key.to_vec());
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr().cast_mut()),
        UserName: PWSTR(account.as_ptr().cast_mut()),
        CredentialBlobSize: key.len() as u32,
        CredentialBlob: key.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }.map_err(|e| Error::KeyStore(e.message()))
}

#[cfg(test)]
pub fn delete(service: &str) {
    use windows::Win32::Security::Credentials::CredDeleteW;
    unsafe { CredDeleteW(&HSTRING::from(service), CRED_TYPE_GENERIC, None) }.unwrap();
}
