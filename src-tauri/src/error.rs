use serde::{Serialize, Serializer};

use crate::system::{COMPUTER, KEY_STORE, SYSTEM};

pub type Result<T> = std::result::Result<T, Error>;

/// Messages reach the user, so they say what happened and what to do.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The encryption key for your saved env files is missing from {KEY_STORE}.")]
    KeyMissing,
    #[error("The encryption key couldn’t be read from {KEY_STORE}: {0}")]
    KeyStore(String),
    #[error("This {COMPUTER} couldn’t generate random data for encryption.")]
    Random,
    #[error("A saved env file couldn’t be decrypted.")]
    Decrypt,
    #[error("Choose the folder that holds your projects, not your whole home folder or disk.")]
    FolderTooBroad,
    #[error("That project or key is no longer saved.")]
    NotFound,
    #[error("Environment Manager is locked.")]
    Locked,
    /// The vault didn't open when the app started. Holds the reason.
    #[error("{0}")]
    Unavailable(String),
    #[error("Your {COMPUTER} couldn’t check who you are: {0}")]
    Identity(String),
    #[error("The clipboard didn’t accept the value.")]
    Clipboard,
    #[error("There is nothing left to restore. The folder already has these files.")]
    NothingToRestore,
    #[error(
        "Give the copy a plain name, like Production. It can’t start with a dot or contain a slash or colon."
    )]
    CopyName,
    #[error("There is already a {0} here. Choose another name.")]
    CopyExists(String),
    #[error(
        "Environment Manager still reads this folder, so it would come right back. Exclude it instead."
    )]
    StillWatched,
    #[error("{SYSTEM} didn’t change what opens at login: {0}")]
    LoginItem(String),
    #[error("That is too much text for one env file.")]
    CopyTooLarge,
    #[error("{editor} didn’t accept the extension: {reason}")]
    Extension { editor: String, reason: String },
    #[error("There is no env file to export yet.")]
    NothingToExport,
    #[error("Use a passphrase of at least 8 characters.")]
    ShortPassphrase,
    #[error("That passphrase doesn’t open this file, or the file is damaged.")]
    WrongPassphrase,
    #[error("That file isn’t an Environment Manager export, or it is damaged.")]
    NotAnExport,
    #[error("The database couldn’t be read: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("Folder watching stopped: {0}")]
    Watch(#[from] notify::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Open(#[from] tauri_plugin_opener::Error),
    #[error("{0}")]
    Tauri(#[from] tauri::Error),
    #[error("That place can’t be used. Pick a folder or file on this {COMPUTER}.")]
    NotLocal,
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
