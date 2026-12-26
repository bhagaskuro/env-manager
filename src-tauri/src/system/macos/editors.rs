//! Finds editors in the Applications folders.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::editors::{Installed, Product, is_known};

pub fn find() -> Vec<Installed> {
    let mut places = vec![PathBuf::from("/Applications")];
    places.extend(std::env::home_dir().map(|home| home.join("Applications")));
    places.iter().flat_map(|place| look_in(place)).collect()
}

fn look_in(place: &Path) -> Vec<Installed> {
    let entries = fs::read_dir(place).into_iter().flatten().flatten();
    let apps = entries.map(|entry| entry.path());
    let apps = apps.filter(|path| path.extension().is_some_and(|e| e == "app"));
    let editors = apps.filter_map(|app| {
        let command = extension_command(&app);
        let name = name(&app);
        (command.is_some() || is_known(&name)).then_some(Installed { app, name, command })
    });
    editors.collect()
}

fn extension_command(app: &Path) -> Option<PathBuf> {
    let resources = app.join("Contents/Resources/app");
    let product = Product::read(&resources)?;
    let command = resources.join("bin").join(product.application_name);
    command.is_file().then_some(command)
}

pub fn name(app: &Path) -> String {
    let name = app.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

pub fn command(program: &Path) -> Command {
    Command::new(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editors::install_extension;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn recognises_editors_and_passes_on_why_an_install_failed() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("New Editor.app");
        let resources = app.join("Contents/Resources/app");
        fs::create_dir_all(resources.join("bin")).unwrap();
        fs::create_dir_all(dir.path().join("Xcode.app")).unwrap();
        fs::create_dir_all(dir.path().join("Music.app")).unwrap();
        fs::write(
            resources.join("product.json"),
            r#"{"applicationName":"newed"}"#,
        )
        .unwrap();
        let script = resources.join("bin/newed");
        fs::write(
            &script,
            "#!/bin/sh\necho \"$1\" >&2\necho 'Not compatible' >&2\nexit 1",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let mut found = look_in(dir.path());
        found.sort_by_key(|e| e.app.clone());
        let names: Vec<_> = found
            .iter()
            .map(|e| (e.name.as_str(), e.command.is_some()))
            .collect();
        assert_eq!(names, [("New Editor", true), ("Xcode", false)]);
        let failure = install_extension(&found[0], Path::new("x.vsix")).unwrap_err();
        assert_eq!(
            failure.to_string(),
            "New Editor didn’t accept the extension: Not compatible"
        );
        fs::write(&script, "#!/bin/sh\nexit 0").unwrap();
        install_extension(&found[0], Path::new("x.vsix")).unwrap();
    }
}
