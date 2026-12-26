//! The encryption key lives in the Keychain.

use security_framework::passwords::{get_generic_password, set_generic_password};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

const ACCOUNT: &str = "vault-key";
const NOT_FOUND: i32 = -25300;

pub fn read(service: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
    match get_generic_password(service, ACCOUNT) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(Error::KeyStore(e.to_string())),
    }
}

pub fn write(service: &str, key: &[u8]) -> Result<()> {
    set_generic_password(service, ACCOUNT, key).map_err(|e| Error::KeyStore(e.to_string()))
}

#[cfg(test)]
pub fn delete(service: &str) {
    security_framework::passwords::delete_generic_password(service, ACCOUNT).unwrap();
}
