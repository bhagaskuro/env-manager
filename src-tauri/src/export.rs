//! Exports to JSON, readable by anyone or encrypted with a passphrase.

use std::fs::{OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use zeroize::Zeroizing;

use crate::crypto::{Cipher, Key};
use crate::env_file::Entry;
use crate::error::{Error, Result};

const APP: &str = "Env Manager";
const FORMAT: u32 = 1;
const KDF: &str = "argon2id v19, 64 MiB, 3 passes, 1 lane";
const CIPHER: &str = "xchacha20-poly1305; data = 1 version byte, 24 nonce bytes, ciphertext";
const CONTEXT: &str = "env-manager-export:1";
const MIN_PASSPHRASE: usize = 8;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    app: &'static str,
    format: u32,
    exported_at: String,
    projects: Vec<ExportProject>,
}

#[derive(Serialize)]
pub struct ExportProject {
    pub name: String,
    pub repository: Option<String>,
    pub folder: String,
    pub files: Vec<ExportFile>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub path: String,
    pub updated_at: String,
    /// Made in the app, without a file in the project's folder. Left out when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub copy: bool,
    #[serde(serialize_with = "in_file_order")]
    pub values: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    app: String,
    format: u32,
    encrypted: bool,
    kdf: String,
    cipher: String,
    salt: String,
    data: String,
}

fn in_file_order<S: Serializer>(
    values: &[Entry],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(values.len()))?;
    for entry in values {
        map.serialize_entry(&entry.key, &entry.value)?;
    }
    map.end()
}

pub fn date(ms: i64) -> String {
    OffsetDateTime::from_unix_timestamp(ms / 1000)
        .ok()
        .and_then(|date| date.format(&Rfc3339).ok())
        .unwrap_or_default()
}

pub fn to_json(projects: Vec<ExportProject>, now_ms: i64) -> Result<Zeroizing<Vec<u8>>> {
    if projects.is_empty() {
        return Err(Error::NothingToExport);
    }
    Ok(Zeroizing::new(serde_json::to_vec_pretty(&Document {
        app: APP,
        format: FORMAT,
        exported_at: date(now_ms),
        projects,
    })?))
}

pub fn check_passphrase(passphrase: &str) -> Result<()> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(Error::ShortPassphrase);
    }
    Ok(())
}

pub fn encrypt(json: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    check_passphrase(passphrase)?;
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| Error::Random)?;
    let cipher = Cipher::new(&derive_key(passphrase, &salt)?);
    Ok(serde_json::to_vec_pretty(&Envelope {
        app: APP.into(),
        format: FORMAT,
        encrypted: true,
        kdf: KDF.into(),
        cipher: CIPHER.into(),
        salt: BASE64.encode(salt),
        data: BASE64.encode(cipher.seal(json, CONTEXT)?),
    })?)
}

pub fn decrypt(file: &[u8], passphrase: &str) -> Result<Zeroizing<Vec<u8>>> {
    let envelope: Envelope = serde_json::from_slice(file).map_err(|_| Error::NotAnExport)?;
    if envelope.app != APP || envelope.format != FORMAT || !envelope.encrypted {
        return Err(Error::NotAnExport);
    }
    let decode = |text: &str| BASE64.decode(text).map_err(|_| Error::NotAnExport);
    let key = derive_key(passphrase, &decode(&envelope.salt)?)?;
    let json = Cipher::new(&key).open(&decode(&envelope.data)?, CONTEXT);
    json.map_err(|_| Error::WrongPassphrase)
}

fn derive_key(passphrase: &str, salt: &[u8]) -> Result<Key> {
    let mut key: Key = Zeroizing::new([0u8; 32]);
    Params::new(64 * 1024, 3, 1, Some(32))
        .map(|params| Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
        .and_then(|argon2| argon2.hash_password_into(passphrase.as_bytes(), salt, key.as_mut()))
        .map_err(|_| Error::NotAnExport)?;
    Ok(key)
}

/// Writes a file that only its owner can read, also when it replaces an older one.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Zeroizing<Vec<u8>> {
        let entry = |key: &str, value: &str| Entry {
            key: key.into(),
            value: value.into(),
        };
        let file = ExportFile {
            path: ".env".into(),
            updated_at: date(1_798_165_320_000),
            copy: false,
            values: vec![entry("Z_FIRST", "a \"quoted\" ☕"), entry("A_SECOND", "")],
        };
        let project = ExportProject {
            name: "shop".into(),
            repository: Some("https://github.com/acme/shop".into()),
            folder: "~/code/shop".into(),
            files: vec![file],
        };
        to_json(vec![project], 0).unwrap()
    }

    #[test]
    fn plain_export_is_valid_json_in_file_order() {
        let json = sample();
        let text = std::str::from_utf8(&json).unwrap();
        assert!(text.find("Z_FIRST").unwrap() < text.find("A_SECOND").unwrap());
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        let file = &value["projects"][0]["files"][0];
        assert_eq!(file["values"]["Z_FIRST"], "a \"quoted\" ☕");
        assert_eq!(file["updatedAt"], "2026-12-25T02:22:00Z");
        assert!(matches!(to_json(vec![], 0), Err(Error::NothingToExport)));
    }

    #[test]
    fn encrypted_export_opens_only_with_its_passphrase() {
        let json = sample();
        let file = encrypt(&json, "correct horse").unwrap();
        let text = String::from_utf8(file.clone()).unwrap();
        for hidden in ["Z_FIRST", "quoted", "shop", "acme"] {
            assert!(!text.contains(hidden), "{hidden}");
        }
        assert_eq!(*decrypt(&file, "correct horse").unwrap(), *json);
        let wrong = decrypt(&file, "correct hors");
        assert!(matches!(wrong, Err(Error::WrongPassphrase)));
        assert!(matches!(
            encrypt(&json, "short"),
            Err(Error::ShortPassphrase)
        ));
    }

    #[test]
    fn rejects_files_that_are_not_encrypted_exports() {
        for file in [&b"{}"[..], b"not json", b"", &sample()] {
            assert!(matches!(
                decrypt(file, "whatever1"),
                Err(Error::NotAnExport)
            ));
        }
    }

    #[test]
    fn written_files_are_private_even_when_replacing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export.json");
        std::fs::write(&path, "a longer old file").unwrap();
        std::fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
        write_private(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
