//! Exports to JSON, readable by anyone or encrypted with a passphrase, and reads that back.

use std::fmt;
use std::fs::{OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use zeroize::Zeroizing;

use crate::crypto::{Cipher, Key};
use crate::env_file::Entry;
use crate::error::{Error, Result};

const APP: &str = "Environment Manager";
/// What version 0.1.0 wrote into its exports.
const OLD_APP: &str = "Env Manager";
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

#[derive(Serialize, Deserialize)]
pub struct ExportProject {
    pub name: String,
    pub repository: Option<String>,
    pub folder: String,
    pub files: Vec<ExportFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub path: String,
    pub updated_at: String,
    /// Made in the app, without a file in the project's folder. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copy: bool,
    #[serde(serialize_with = "in_file_order", deserialize_with = "from_file_order")]
    pub values: Vec<Entry>,
    /// The file as it was written, with its comments. The first exports didn't have this.
    pub text: Option<String>,
}

/// Enough to tell what kind of file this is.
#[derive(Deserialize)]
struct Header {
    app: String,
    format: u32,
    #[serde(default)]
    encrypted: bool,
}

#[derive(Deserialize)]
struct Projects {
    projects: Vec<ExportProject>,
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

fn from_file_order<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<Entry>, D::Error> {
    struct Values;
    impl<'de> Visitor<'de> for Values {
        type Value = Vec<Entry>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("keys with their values")
        }
        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Vec<Entry>, M::Error> {
            let mut entries = Vec::new();
            while let Some((key, value)) = map.next_entry()? {
                entries.push(Entry { key, value });
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(Values)
}

pub fn from_date(text: &str) -> Result<i64> {
    let date = OffsetDateTime::parse(text, &Rfc3339).map_err(|_| Error::NotAnExport)?;
    Ok(date.unix_timestamp() * 1000)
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

/// Whether an exported file needs its passphrase. Fails for any other kind of file.
pub fn is_encrypted(file: &[u8]) -> Result<bool> {
    let header: Header = serde_json::from_slice(file).map_err(|_| Error::NotAnExport)?;
    if ![APP, OLD_APP].contains(&header.app.as_str()) || header.format != FORMAT {
        return Err(Error::NotAnExport);
    }
    Ok(header.encrypted)
}

/// What is in an export that isn't encrypted, or isn't any more.
pub fn read(json: &[u8]) -> Result<Vec<ExportProject>> {
    let contents: Projects = serde_json::from_slice(json).map_err(|_| Error::NotAnExport)?;
    Ok(contents.projects)
}

pub fn decrypt(file: &[u8], passphrase: &str) -> Result<Zeroizing<Vec<u8>>> {
    if !is_encrypted(file)? {
        return Err(Error::NotAnExport);
    }
    let envelope: Envelope = serde_json::from_slice(file).map_err(|_| Error::NotAnExport)?;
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
            text: Some("# note\nZ_FIRST='a \"quoted\" ☕'\nA_SECOND=\n".into()),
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
    fn reads_back_what_was_exported_now_and_by_the_first_version() {
        let json = sample();
        assert!(!is_encrypted(&json).unwrap());
        let file = &read(&json).unwrap()[0].files[0];
        let keys: Vec<_> = file.values.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["Z_FIRST", "A_SECOND"]);
        assert_eq!(from_date(&file.updated_at).unwrap(), 1_798_165_320_000);
        assert!(file.text.as_ref().unwrap().starts_with("# note"));

        let first = br#"{"app":"Env Manager","format":1,"exportedAt":"2026-12-25T02:22:00Z",
            "projects":[{"name":"shop","repository":null,"folder":"~/shop","files":[
            {"path":".env","updatedAt":"2026-12-25T02:22:00Z","values":{"A":"1"}}]}]}"#;
        assert!(!is_encrypted(first).unwrap());
        let file = &read(first).unwrap()[0].files[0];
        assert!(file.text.is_none() && !file.copy && file.values[0].value == "1");
    }

    #[test]
    fn encrypted_export_opens_only_with_its_passphrase() {
        let json = sample();
        let file = encrypt(&json, "correct horse").unwrap();
        let text = String::from_utf8(file.clone()).unwrap();
        for hidden in ["Z_FIRST", "quoted", "shop", "acme"] {
            assert!(!text.contains(hidden), "{hidden}");
        }
        assert!(is_encrypted(&file).unwrap());
        assert_eq!(*decrypt(&file, "correct horse").unwrap(), *json);
        let wrong = decrypt(&file, "correct hors");
        assert!(matches!(wrong, Err(Error::WrongPassphrase)));
        let old = text.replacen(APP, OLD_APP, 1);
        assert_eq!(*decrypt(old.as_bytes(), "correct horse").unwrap(), *json);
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
