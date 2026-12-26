//! Encryption of stored env files, and where the key lives.

use std::path::Path;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

pub type Key = Zeroizing<[u8; 32]>;

const FORMAT: u8 = 1;
const NONCE_LEN: usize = 24;

pub struct Cipher(XChaCha20Poly1305);

impl Cipher {
    pub fn new(key: &Key) -> Self {
        let key: &[u8; 32] = key;
        Cipher(XChaCha20Poly1305::new(key.into()))
    }

    /// `context` ties the result to its place in the database, so rows cannot be swapped around.
    pub fn seal(&self, plain: &[u8], context: &str) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| Error::Random)?;
        let sealed = self
            .0
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plain,
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| Error::Decrypt)?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        out.push(FORMAT);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    pub fn open(&self, sealed: &[u8], context: &str) -> Result<Zeroizing<Vec<u8>>> {
        let (&format, rest) = sealed.split_first().ok_or(Error::Decrypt)?;
        if format != FORMAT || rest.len() < NONCE_LEN {
            return Err(Error::Decrypt);
        }
        let (nonce, body) = rest.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::Decrypt)?;
        self.0
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: body,
                    aad: context.as_bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Error::Decrypt)
    }
}

pub fn random_key() -> Result<Key> {
    let mut key: Key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut_slice()).map_err(|_| Error::Random)?;
    Ok(key)
}

/// Loads the key, creating one only when nothing has been stored yet. If data exists but its key
/// is gone, a new key would make that data unreadable without anyone noticing, so that fails.
///
/// The key lives in the macOS Keychain. Debug builds use a file next to their own separate
/// database instead: each rebuild has a new signature, and the Keychain would ask for a password
/// every time.
pub fn load_or_create_key(data_dir: &Path, has_data: bool) -> Result<Key> {
    let use_file = cfg!(debug_assertions);
    let stored = if use_file {
        key_file::read(data_dir)?
    } else {
        keychain::read(keychain::SERVICE)?
    };
    if let Some(bytes) = stored {
        let key: [u8; 32] = bytes.as_slice().try_into().map_err(|_| Error::KeyMissing)?;
        return Ok(Zeroizing::new(key));
    }
    if has_data {
        return Err(Error::KeyMissing);
    }
    let key = random_key()?;
    if use_file {
        key_file::write(data_dir, key.as_slice())?;
    } else {
        keychain::write(keychain::SERVICE, key.as_slice())?;
    }
    Ok(key)
}

#[cfg(target_os = "macos")]
mod keychain {
    use super::*;
    use security_framework::passwords::{get_generic_password, set_generic_password};

    pub const SERVICE: &str = "com.bhagaskuro.envmanager";
    const ACCOUNT: &str = "vault-key";
    const NOT_FOUND: i32 = -25300;

    pub fn read(service: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match get_generic_password(service, ACCOUNT) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(Error::Keychain(e.to_string())),
        }
    }

    pub fn write(service: &str, key: &[u8]) -> Result<()> {
        set_generic_password(service, ACCOUNT, key).map_err(|e| Error::Keychain(e.to_string()))
    }
}

#[cfg(not(target_os = "macos"))]
compile_error!("Environment Manager needs a system key store, and only macOS has one so far.");

mod key_file {
    use super::*;
    use std::io::Write;

    pub fn read(data_dir: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match std::fs::read(data_dir.join("dev.key")) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn write(data_dir: &Path, key: &[u8]) -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(data_dir.join("dev.key"))?.write_all(key)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_never_repeats_output() {
        let cipher = Cipher::new(&random_key().unwrap());
        let a = cipher.seal(b"SECRET=1", "file:1").unwrap();
        let b = cipher.seal(b"SECRET=1", "file:1").unwrap();
        assert_ne!(a, b);
        assert_eq!(cipher.open(&a, "file:1").unwrap().as_slice(), b"SECRET=1");
        assert!(!a.windows(6).any(|w| w == b"SECRET"));
    }

    #[test]
    fn rejects_wrong_key_wrong_place_and_tampering() {
        let cipher = Cipher::new(&random_key().unwrap());
        let sealed = cipher.seal(b"SECRET=1", "file:1").unwrap();
        assert!(
            Cipher::new(&random_key().unwrap())
                .open(&sealed, "file:1")
                .is_err()
        );
        assert!(cipher.open(&sealed, "file:2").is_err());
        let mut broken = sealed.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert!(cipher.open(&broken, "file:1").is_err());
        assert!(cipher.open(&sealed[..10], "file:1").is_err());
        assert!(cipher.open(&[], "file:1").is_err());
    }

    #[test]
    fn key_is_stable_and_never_silently_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_create_key(dir.path(), false).unwrap();
        assert_eq!(*first, *load_or_create_key(dir.path(), true).unwrap());
        std::fs::remove_file(dir.path().join("dev.key")).unwrap();
        assert!(matches!(
            load_or_create_key(dir.path(), true),
            Err(Error::KeyMissing)
        ));
    }

    /// Debug builds never use the Keychain, so check it on request:
    /// `cargo test keychain -- --ignored`
    #[test]
    #[ignore = "adds a temporary item to your login Keychain"]
    fn keychain_round_trip() {
        let service = format!("{}.test-{}", keychain::SERVICE, std::process::id());
        assert!(keychain::read(&service).unwrap().is_none());
        let key = random_key().unwrap();
        keychain::write(&service, key.as_slice()).unwrap();
        let stored = keychain::read(&service);
        security_framework::passwords::delete_generic_password(&service, "vault-key").unwrap();
        assert_eq!(stored.unwrap().unwrap().as_slice(), key.as_slice());
        assert!(keychain::read(&service).unwrap().is_none());
    }
}
