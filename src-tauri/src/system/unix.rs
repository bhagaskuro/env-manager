//! What macOS shares with Linux: files and sockets that only the user can open.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

/// One connection to an editor window.
pub type Stream = UnixStream;

/// Waits for editors.
pub struct Listener(UnixListener);

impl Listener {
    pub fn bind(data_dir: &Path) -> io::Result<Self> {
        let path = data_dir.join("editor.sock");
        if UnixStream::connect(&path).is_ok() {
            return Err(io::Error::other("the app is already running"));
        }
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        Ok(Listener(listener))
    }

    pub fn accept(&mut self) -> io::Result<Stream> {
        self.0.accept().map(|(stream, _)| stream)
    }
}

/// An empty file that only the user can read. With `replace` it may take the place of an older one,
/// and without it that fails, even for a broken link.
pub fn create_private(path: &Path, replace: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).mode(0o600);
    match replace {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    let file = options.open(path)?;
    if replace {
        file.set_permissions(Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_the_user_can_read_private_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export.json");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        create_private(&path, false).unwrap();
        assert_eq!(mode(&path), 0o600);
        assert!(create_private(&path, false).is_err());

        fs::write(&path, "older and longer").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
        let mut file = create_private(&path, true).unwrap();
        file.write_all(b"new").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
}
