//! Turns saved files into what the window shows, including keys that still need a value.

use std::collections::BTreeMap;

use serde::Serialize;
use zeroize::Zeroizing;

use crate::env_file::Entry;

pub struct StoredFile {
    pub id: i64,
    pub rel_path: String,
    pub template: bool,
    pub content: Zeroizing<Vec<u8>>,
    pub present: bool,
    pub updated_at: i64,
    pub earlier_versions: i64,
    /// Made in this app, see `copies`.
    pub copy: bool,
    /// A copy with edits that were never saved.
    pub unsaved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyState {
    Set,
    /// Listed in the example file, but no value anywhere.
    Missing,
    /// Would be missing, but the user said it may stay empty.
    Allowed,
    /// Empty in the env file, and nothing says it should be filled.
    Empty,
}

/// Keys that may stay empty, each with the folder of its env file.
pub type AllowedEmpty = Vec<(String, String)>;

#[derive(Debug, Serialize)]
pub struct KeyView {
    pub key: String,
    pub state: KeyState,
    /// Only for defaults from a committed example file. Real values are sent one at a time, when
    /// the user asks to see one.
    pub value: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub path: String,
    /// False when the file was deleted from the project folder.
    pub present: bool,
    /// The example file this view is based on, when the project has no env file of its own.
    pub key_source: Option<String>,
    pub earlier_versions: i64,
    /// Made in this app, so it can be edited here and isn't expected in the folder.
    pub copy: bool,
    /// A copy with edits that were never saved.
    pub unsaved: bool,
    pub keys: Vec<KeyView>,
}

pub fn missing_count(files: &[FileView]) -> usize {
    files
        .iter()
        .flat_map(|f| &f.keys)
        .filter(|k| k.state == KeyState::Missing)
        .count()
}

pub fn build(files: &[StoredFile], allowed: &AllowedEmpty) -> Vec<FileView> {
    let (copies, files): (Vec<_>, Vec<_>) = files.iter().partition(|f| f.copy);
    let mut by_dir: BTreeMap<&str, Vec<&StoredFile>> = BTreeMap::new();
    for file in files {
        by_dir
            .entry(split(&file.rel_path).0)
            .or_default()
            .push(file);
    }
    by_dir
        .into_iter()
        .flat_map(|(dir, files)| build_dir(dir, &files, allowed))
        .chain(copies.into_iter().map(build_copy))
        .collect()
}

/// A copy stands on its own: it has its own values, and nothing says which ones it needs.
fn build_copy(file: &StoredFile) -> FileView {
    let keys = file.entries().into_iter().map(|e| KeyView {
        state: match e.value.is_empty() {
            true => KeyState::Empty,
            false => KeyState::Set,
        },
        key: e.key,
        value: None,
    });
    FileView {
        path: file.rel_path.clone(),
        present: false,
        key_source: None,
        earlier_versions: file.earlier_versions,
        copy: true,
        unsaved: file.unsaved,
        keys: keys.collect(),
    }
}

/// Env files next to each other belong together: any of them may supply a key from the example.
fn build_dir(dir: &str, files: &[&StoredFile], allowed: &AllowedEmpty) -> Vec<FileView> {
    let unfilled = |key: &str| {
        if allowed.iter().any(|(d, k)| d == dir && k == key) {
            KeyState::Allowed
        } else {
            KeyState::Missing
        }
    };
    let (templates, mut real): (Vec<&StoredFile>, Vec<&StoredFile>) =
        files.iter().partition(|f| f.template);
    real.sort_by_key(|f| (rank(&f.rel_path), f.rel_path.clone()));

    let mut wanted: Vec<Entry> = Vec::new();
    for entry in templates.iter().flat_map(|f| f.entries()) {
        if !wanted.iter().any(|w| w.key == entry.key) {
            wanted.push(entry);
        }
    }

    if real.is_empty() {
        let keys = wanted.into_iter().map(|e| {
            let state = if e.value.is_empty() {
                unfilled(&e.key)
            } else {
                KeyState::Set
            };
            KeyView {
                key: e.key,
                state,
                value: Some(e.value).filter(|v| !v.is_empty()),
            }
        });
        return vec![FileView {
            path: format!("{dir}.env"),
            present: false,
            key_source: templates.first().map(|f| f.rel_path.clone()),
            earlier_versions: 0,
            copy: false,
            unsaved: false,
            keys: keys.collect(),
        }];
    }

    let parsed: Vec<Vec<Entry>> = real.iter().map(|f| f.entries()).collect();
    let has_value = |key: &str| {
        parsed
            .iter()
            .flatten()
            .any(|e| e.key == key && !e.value.is_empty())
    };
    let is_missing =
        |key: &str| !has_value(key) && wanted.iter().any(|w| w.key == key && w.value.is_empty());

    let mut views: Vec<FileView> = Vec::new();
    for (i, (file, entries)) in real.iter().zip(&parsed).enumerate() {
        let is_main = i == 0;
        let mut keys: Vec<KeyView> = entries
            .iter()
            .map(|e| KeyView {
                key: e.key.clone(),
                value: None,
                state: match e.value.is_empty() {
                    false => KeyState::Set,
                    // Count each missing key once, in the main file.
                    true if is_main && is_missing(&e.key) => unfilled(&e.key),
                    true => KeyState::Empty,
                },
            })
            .collect();
        if is_main {
            let absent = wanted.iter().filter(|w| is_missing(&w.key));
            let absent = absent.filter(|w| !entries.iter().any(|e| e.key == w.key));
            keys.extend(absent.map(|w| KeyView {
                key: w.key.clone(),
                state: unfilled(&w.key),
                value: None,
            }));
        }
        views.push(FileView {
            path: file.rel_path.clone(),
            present: file.present,
            key_source: None,
            earlier_versions: file.earlier_versions,
            copy: false,
            unsaved: false,
            keys,
        });
    }
    views
}

fn rank(rel_path: &str) -> u8 {
    match split(rel_path).1 {
        ".env" => 0,
        ".env.local" => 1,
        _ => 2,
    }
}

/// Folder with its trailing slash, and file name.
pub fn split(rel_path: &str) -> (&str, &str) {
    rel_path.split_at(rel_path.rfind('/').map_or(0, |i| i + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(rel_path: &str, template: bool, text: &str) -> StoredFile {
        StoredFile {
            id: 0,
            rel_path: rel_path.into(),
            template,
            content: Zeroizing::new(text.as_bytes().to_vec()),
            present: true,
            updated_at: 0,
            earlier_versions: 0,
            copy: false,
            unsaved: false,
        }
    }
    fn states(view: &FileView) -> Vec<(&str, KeyState)> {
        view.keys
            .iter()
            .map(|k| (k.key.as_str(), k.state))
            .collect()
    }

    #[test]
    fn clone_without_env_shows_the_example_as_a_starting_point() {
        let views = build(
            &[file(".env.example", true, "PORT=4000\nSECRET=\n")],
            &vec![],
        );
        assert_eq!(views[0].path, ".env");
        assert_eq!(views[0].key_source.as_deref(), Some(".env.example"));
        assert_eq!(
            states(&views[0]),
            [("PORT", KeyState::Set), ("SECRET", KeyState::Missing)]
        );
        assert_eq!(views[0].keys[0].value.as_deref(), Some("4000"));
        assert_eq!(missing_count(&views), 1);
    }

    #[test]
    fn real_values_are_never_part_of_the_view() {
        let views = build(&[file(".env", false, "SECRET=abc")], &vec![]);
        assert!(views[0].keys[0].value.is_none());
    }

    #[test]
    fn a_key_counts_as_missing_once_and_only_if_no_sibling_has_it() {
        let views = build(
            &[
                file(".env.example", true, "A=\nB=\nC=\nPORT=1\n"),
                file(".env", false, "A=1\nB=\nEXTRA=\n"),
                file(".env.local", false, "B=2\nC=\n"),
            ],
            &vec![],
        );
        assert_eq!(views[0].path, ".env");
        assert_eq!(
            states(&views[0]),
            [
                ("A", KeyState::Set),
                ("B", KeyState::Empty),
                ("EXTRA", KeyState::Empty),
                ("C", KeyState::Missing)
            ]
        );
        assert_eq!(
            states(&views[1]),
            [("B", KeyState::Set), ("C", KeyState::Empty)]
        );
        assert_eq!(missing_count(&views), 1);
    }

    #[test]
    fn folders_in_a_monorepo_are_judged_separately() {
        let views = build(
            &[
                file(".env", false, "A=1"),
                file("apps/web/.env.example", true, "A="),
            ],
            &vec![],
        );
        let paths: Vec<_> = views.iter().map(|v| v.path.as_str()).collect();
        assert_eq!(paths, [".env", "apps/web/.env"]);
        assert_eq!(missing_count(&views), 1);
    }

    #[test]
    fn allowed_keys_stop_counting_as_missing_only_in_their_folder() {
        let files = [
            file(".env.example", true, "A=\nB=\n"),
            file(".env", false, "A=\n"),
            file("web/.env.example", true, "A=\n"),
        ];
        let views = build(&files, &vec![("".into(), "A".into())]);
        assert_eq!(
            states(&views[0]),
            [("A", KeyState::Allowed), ("B", KeyState::Missing)]
        );
        assert_eq!(states(&views[1]), [("A", KeyState::Missing)]);
        assert_eq!(missing_count(&views), 2);
    }

    #[test]
    fn a_value_beats_being_allowed_empty() {
        let files = [file(".env.example", true, "A="), file(".env", false, "A=1")];
        let views = build(&files, &vec![("".into(), "A".into())]);
        assert_eq!(states(&views[0]), [("A", KeyState::Set)]);
    }
}
