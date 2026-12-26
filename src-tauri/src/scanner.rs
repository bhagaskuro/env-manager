//! Walks a code folder and groups the env files in it by project.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use zeroize::Zeroizing;

use crate::env_file::{EnvKind, classify};
use crate::git::{Remote, remote_of};

const MAX_DEPTH: usize = 12;
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Dependencies and build output. They can hold copies of env files, but never the original.
const SKIPPED_DIRS: [&str; 13] = [
    "node_modules",
    "bower_components",
    "vendor",
    "target",
    "dist",
    "build",
    "out",
    "coverage",
    "Pods",
    "DerivedData",
    "Library",
    "__pycache__",
    "venv",
];

/// Outside git, the topmost folder with one of these is taken as the project.
const PROJECT_FILES: [&str; 15] = [
    "package.json",
    "composer.json",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "requirements.txt",
    "Gemfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "pubspec.yaml",
    "mix.exs",
    "docker-compose.yml",
    "compose.yml",
    "compose.yaml",
];

pub struct FoundFile {
    /// Path inside the project, with `/` separators.
    pub rel_path: String,
    pub kind: EnvKind,
    pub content: Zeroizing<Vec<u8>>,
    pub modified_ms: i64,
}

pub struct FoundProject {
    pub path: PathBuf,
    pub remote: Option<Remote>,
    pub files: Vec<FoundFile>,
}

pub fn is_skipped_dir(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}

/// True when `path` lies inside a folder that a scan of `root` never enters.
pub fn is_inside_skipped_dir(root: &Path, path: &Path) -> bool {
    let Some(parent) = path.strip_prefix(root).ok().and_then(Path::parent) else {
        return false;
    };
    parent.components().any(|c| match c {
        Component::Normal(name) => name.to_str().is_none_or(is_skipped_dir),
        _ => false,
    })
}

/// True when a scan of `root` reaches the folder `path`.
pub fn covers(root: &Path, path: &Path) -> bool {
    path.starts_with(root) && !is_inside_skipped_dir(root, &path.join("_"))
}

/// The project a folder belongs to: its repository, or the folder itself if it looks like a
/// project. A folder that only holds other projects gives nothing.
pub fn project_root(folder: &Path, is_too_broad: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let candidates = || folder.ancestors().take_while(|dir| !is_too_broad(dir));
    if let Some(repo) = candidates().find(|dir| dir.join(".git").exists()) {
        return Some(repo.to_path_buf());
    }
    let is_project = fs::read_dir(candidates().next()?)
        .ok()?
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let name = name.to_str().unwrap_or_default();
            PROJECT_FILES.contains(&name) || classify(name).is_some()
        });
    is_project.then(|| folder.to_path_buf())
}

/// Finds every project below `root`, also those without an env file.
pub fn scan(root: &Path, excluded: &[PathBuf]) -> Vec<FoundProject> {
    let mut projects = BTreeMap::new();
    if !excluded.iter().any(|e| root.starts_with(e)) {
        visit(root, None, 0, excluded, &mut projects);
    }
    projects.into_values().collect()
}

fn visit(
    dir: &Path,
    owner: Option<&Path>,
    depth: usize,
    excluded: &[PathBuf],
    projects: &mut BTreeMap<PathBuf, FoundProject>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut env_files = Vec::new();
    let mut subdirs = Vec::new();
    let (mut is_repo, mut has_project_file) = (false, false);

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let (Some(name), Ok(file_type)) = (file_name.to_str(), entry.file_type()) else {
            continue;
        };
        if name == ".git" {
            is_repo = true;
        } else if file_type.is_dir() {
            let path = entry.path();
            if !is_skipped_dir(name) && !excluded.contains(&path) {
                subdirs.push(path);
            }
        } else if let Some(kind) = classify(name) {
            env_files.push((entry.path(), kind));
        } else if PROJECT_FILES.contains(&name) {
            has_project_file = true;
        }
    }

    let starts_project =
        is_repo || (owner.is_none() && (has_project_file || !env_files.is_empty()));
    let owner = if starts_project { Some(dir) } else { owner };

    if starts_project {
        projects.insert(
            dir.to_path_buf(),
            FoundProject {
                path: dir.to_path_buf(),
                remote: remote_of(dir),
                files: Vec::new(),
            },
        );
    }
    if let Some(project) = owner
        && let Some(found) = projects.get_mut(project)
    {
        let files = env_files.iter();
        let files = files.filter_map(|(path, kind)| read(path, project, *kind));
        found.files.extend(files);
    }

    if depth == MAX_DEPTH {
        return;
    }
    // A stray package.json in the code folder itself must not swallow every project below it.
    let inherited = if depth == 0 && !is_repo { None } else { owner };
    for subdir in subdirs {
        visit(&subdir, inherited, depth + 1, excluded, projects);
    }
}

fn read(path: &Path, project: &Path, kind: EnvKind) -> Option<FoundFile> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let rel_path = path
        .strip_prefix(project)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?
        .join("/");
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    Some(FoundFile {
        rel_path,
        kind,
        content: Zeroizing::new(fs::read(path).ok()?),
        modified_ms: modified.map_or(0, |d| d.as_millis() as i64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Written the same way on every system.
    fn inside(root: &Path, path: &Path) -> String {
        let path = path.strip_prefix(root).unwrap().display().to_string();
        path.replace('\\', "/")
    }

    fn found(root: &Path) -> Vec<(String, Vec<String>)> {
        scan(root, &[])
            .into_iter()
            .filter(|p| !p.files.is_empty())
            .map(|p| {
                let name = inside(root, &p.path);
                let mut files: Vec<_> = p.files.into_iter().map(|f| f.rel_path).collect();
                files.sort();
                (name, files)
            })
            .collect()
    }

    #[test]
    fn groups_files_by_repository_and_skips_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "shop/.git/config",
            "[remote \"origin\"]\nurl = git@github.com:acme/shop.git\n",
        );
        write(root, "shop/.env", "A=1");
        write(root, "shop/apps/web/package.json", "{}");
        write(root, "shop/apps/web/.env.local", "B=1");
        write(root, "shop/node_modules/lib/.env", "NO=1");
        write(root, "shop/.next/.env", "NO=1");
        write(root, "group/api/package.json", "{}");
        write(root, "group/api/config/.env.example", "C=");
        write(root, "empty/README.md", "");
        write(root, "package.json", "{}");

        let expected: Vec<(String, Vec<String>)> = vec![
            ("group/api".into(), vec!["config/.env.example".into()]),
            (
                "shop".into(),
                vec![".env".into(), "apps/web/.env.local".into()],
            ),
        ];
        assert_eq!(found(root), expected);
        let shop = scan(root, &[]).pop().unwrap();
        assert_eq!(shop.remote.unwrap().as_str(), "github.com/acme/shop");
    }

    #[test]
    fn nested_repository_is_its_own_project() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "app/.git/HEAD", "");
        write(dir.path(), "app/.env", "A=1");
        write(dir.path(), "app/modules/pay/.git", "gitdir: nowhere");
        write(dir.path(), "app/modules/pay/.env", "B=1");
        let names: Vec<_> = found(dir.path()).into_iter().map(|p| p.0).collect();
        assert_eq!(names, ["app", "app/modules/pay"]);
    }

    #[test]
    fn chosen_folder_can_be_a_single_project() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), ".git/HEAD", "");
        write(dir.path(), ".env", "A=1");
        write(dir.path(), "api/.env", "B=1");
        let expected = vec![(
            String::new(),
            vec![".env".to_string(), "api/.env".to_string()],
        )];
        assert_eq!(found(dir.path()), expected);
    }

    #[test]
    fn knows_which_paths_a_scan_would_never_reach() {
        let root = Path::new("/code");
        assert!(is_inside_skipped_dir(
            root,
            Path::new("/code/shop/node_modules/x/.env")
        ));
        assert!(is_inside_skipped_dir(
            root,
            Path::new("/code/shop/.git/config")
        ));
        assert!(!is_inside_skipped_dir(root, Path::new("/code/shop/.env")));
        assert!(!is_inside_skipped_dir(root, Path::new("/code/shop")));
    }

    #[test]
    fn reports_repositories_without_env_files_but_never_enters_excluded_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "fresh/.git/HEAD", "");
        write(root, "client/.git/HEAD", "");
        write(root, "client/.env", "A=1");
        write(root, "mono/.env", "A=1");
        write(root, "mono/private/.env", "B=1");
        let excluded = [root.join("client"), root.join("mono/private")];
        let projects = scan(root, &excluded);
        let files = |p: &FoundProject| p.files.len();
        let found: Vec<_> = projects
            .iter()
            .map(|p| (p.path.as_path(), files(p)))
            .collect();
        let (fresh, mono) = (root.join("fresh"), root.join("mono"));
        assert_eq!(found, [(fresh.as_path(), 0), (mono.as_path(), 1)]);
        assert!(scan(&root.join("client"), &excluded).is_empty());
    }

    #[test]
    fn finds_the_project_that_an_opened_folder_belongs_to() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "shop/.git/HEAD", "");
        write(root, "shop/web/package.json", "{}");
        write(root, "loose/package.json", "{}");
        let project = |path: &str| {
            let found = project_root(&root.join(path), |dir| root.starts_with(dir));
            found.map(|p| inside(root, &p))
        };
        assert_eq!(project("shop/web").as_deref(), Some("shop"));
        assert_eq!(project("loose").as_deref(), Some("loose"));
        assert_eq!(project(""), None);
        write(root, ".git/HEAD", "");
        assert_eq!(project("loose").as_deref(), Some("loose"));
    }
}
