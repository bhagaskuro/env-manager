//! Finds editors in the list of installed apps, which Settings shows too.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use crate::editors::{Installed, Product, is_known};

const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// Where 32-bit installers end up, also when they install a 64-bit app.
const APPS_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

pub fn find() -> Vec<Installed> {
    let lists = [
        (CURRENT_USER, APPS),
        (LOCAL_MACHINE, APPS),
        (LOCAL_MACHINE, APPS_32),
    ];
    let lists = lists.iter().filter_map(|(root, path)| root.open(path).ok());
    let mut found: Vec<Installed> = lists.flat_map(|list| look_in(&list)).collect();
    found.sort_by(|a, b| a.app.cmp(&b.app));
    found.dedup_by(|a, b| a.app == b.app);
    found
}

fn look_in(list: &Key) -> Vec<Installed> {
    let names = list.keys().into_iter().flatten();
    let entries = names.filter_map(|name| list.open(name).ok());
    let editors = entries.filter_map(|entry| {
        let text = |name| entry.get_string(name).unwrap_or_default();
        look_at(
            &text("DisplayName"),
            &text("InstallLocation"),
            &text("DisplayIcon"),
        )
    });
    editors.collect()
}

/// One installed app, as its installer describes it.
fn look_at(name: &str, folder: &str, icon: &str) -> Option<Installed> {
    // `"C:\Apps\Editor\editor.exe",0`
    let icon = icon.rsplit_once(',').map_or(icon, |(path, _)| path);
    let program = PathBuf::from(icon.trim_matches('"'));
    let folder = match folder.trim_matches('"') {
        "" => program.parent()?.to_path_buf(),
        folder => PathBuf::from(folder),
    };
    if let Some(product) = product(&folder) {
        let command = folder
            .join("bin")
            .join(format!("{}.cmd", product.application_name));
        let app = folder.join(format!("{}.exe", product.name_short));
        if command.is_file()
            && let Ok(app) = dunce::canonicalize(app)
        {
            return Some(Installed {
                app,
                name: product.name_long,
                command: Some(command),
            });
        }
    }
    is_known(name).then(|| Installed {
        app: dunce::canonicalize(&program).unwrap_or(folder),
        name: name.to_string(),
        command: None,
    })
}

/// VS Code and its relatives keep this next to their program, or in a folder for each version.
fn product(folder: &Path) -> Option<Product> {
    let here = Product::read(&folder.join(r"resources\app"));
    here.or_else(|| {
        let versions = fs::read_dir(folder).ok()?.flatten();
        let mut products =
            versions.map(|entry| Product::read(&entry.path().join(r"resources\app")));
        products.find_map(|product| product)
    })
}

/// The name of an editor that has connected: what it calls itself, or else its program.
pub fn name(app: &Path) -> String {
    let product = app.parent().and_then(product);
    let own_program = |p: &Product| app.file_stem().is_some_and(|stem| *stem == *p.name_short);
    match product.filter(own_program) {
        Some(product) => product.name_long,
        None => app
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    }
}

/// Without a console window flashing by.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW.0);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editors::install_extension;

    #[test]
    fn recognises_editors_and_passes_on_why_an_install_failed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("New Editor");
        // Newer versions of VS Code keep each version apart.
        for resources in [r"resources\app", r"0a1b2c3d4e\resources\app"] {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join(resources)).unwrap();
            fs::create_dir_all(folder.join("bin")).unwrap();
            fs::write(
                folder.join(resources).join("product.json"),
                r#"{"applicationName":"newed","nameShort":"NewEd","nameLong":"New Editor"}"#,
            )
            .unwrap();
            let program = folder.join("NewEd.exe");
            fs::write(&program, "").unwrap();
            let script = folder.join(r"bin\newed.cmd");
            fs::write(
                &script,
                "@echo off\r\necho %1 1>&2\r\necho Not compatible 1>&2\r\nexit /b 1\r\n",
            )
            .unwrap();

            let location = folder.to_str().unwrap();
            let icon = format!("\"{}\",0", program.display());
            let found = look_at("New Editor (User)", location, "").unwrap();
            assert_eq!(found.name, "New Editor");
            assert_eq!(found.app, dunce::canonicalize(&program).unwrap());
            assert_eq!(
                look_at("New Editor (User)", "", &icon).unwrap().app,
                found.app
            );
            assert_eq!(name(&found.app), "New Editor");

            let failure = install_extension(&found, Path::new(r"C:\a b\x.vsix")).unwrap_err();
            assert_eq!(
                failure.to_string(),
                "New Editor didn’t accept the extension: Not compatible"
            );
            fs::write(&script, "@exit /b 0\r\n").unwrap();
            install_extension(&found, Path::new(r"C:\a b\x.vsix")).unwrap();
        }

        let other = dir.path().to_str().unwrap();
        let known = look_at("IntelliJ IDEA 2026.3", other, "").unwrap();
        assert!(known.command.is_none() && known.name == "IntelliJ IDEA 2026.3");
        assert!(look_at("Music", other, "").is_none());
        // Whatever is installed here, looking through it has to work.
        find();
    }
}
