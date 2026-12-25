//! Reads a repository's remote straight from its git config, without running git.

use std::fs;
use std::path::{Path, PathBuf};

/// `host/owner/repo`, without scheme, credentials or `.git`. Safe to store and show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote(String);

impl Remote {
    pub fn from_stored(value: String) -> Self {
        Remote(value)
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn web_url(&self) -> String {
        format!("https://{}", self.0)
    }
    pub fn host(&self) -> &str {
        self.0.split('/').next().unwrap_or_default()
    }

    pub fn parse(url: &str) -> Option<Remote> {
        let url = url.trim();
        let (authority, path) = if let Some((scheme, rest)) = url.split_once("://") {
            if !matches!(scheme, "http" | "https" | "ssh" | "git" | "git+ssh") {
                return None;
            }
            rest.split_once('/')?
        } else {
            // scp style: git@host:owner/repo. A slash before the colon means a local path.
            let (authority, path) = url.split_once(':')?;
            if authority.contains('/') || authority.len() < 2 {
                return None;
            }
            (authority, path)
        };

        // Everything before the last `@` is a user name or a token.
        let host = authority.rsplit('@').next()?;
        let host = host.split(':').next()?.to_ascii_lowercase();
        let path = path.split(['?', '#']).next()?.trim_matches('/');
        let path = path
            .strip_suffix(".git")
            .unwrap_or(path)
            .trim_end_matches('/');
        if host.is_empty() || path.is_empty() {
            return None;
        }
        Some(Remote(format!("{}/{}", expand_ssh_alias(&host), path)))
    }
}

/// People with two accounts often use ssh aliases such as `github-work`.
fn expand_ssh_alias(host: &str) -> &str {
    if host.contains('.') {
        host
    } else if host.contains("github") {
        "github.com"
    } else if host.contains("gitlab") {
        "gitlab.com"
    } else {
        host
    }
}

/// The remote of the repository whose working tree is `repo`: `origin`, or else the first one.
pub fn remote_of(repo: &Path) -> Option<Remote> {
    let config = fs::read_to_string(git_dir(repo)?.join("config")).ok()?;
    let mut section: Option<String> = None;
    let mut first = None;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line
                .strip_prefix("[remote \"")
                .and_then(|s| s.strip_suffix("\"]"))
                .map(str::to_string);
            continue;
        }
        let (Some(name), Some((key, value))) = (&section, line.split_once('=')) else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("url") {
            continue;
        }
        let remote = Remote::parse(value.trim().trim_matches('"'));
        if name == "origin" && remote.is_some() {
            return remote;
        }
        first = first.or(remote);
    }
    first
}

/// False while git is still filling a fresh clone. Git writes the index last.
pub fn is_checked_out(folder: &Path) -> bool {
    !folder.join(".git").exists()
        || own_git_dir(folder).is_some_and(|dir| dir.join("index").exists())
}

/// `.git` is a folder in a normal clone, and a pointer file in worktrees and submodules.
fn own_git_dir(repo: &Path) -> Option<PathBuf> {
    let dot_git = repo.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let pointer = fs::read_to_string(&dot_git).ok()?;
    Some(repo.join(pointer.trim().strip_prefix("gitdir:")?.trim()))
}

/// The git folder with the config. Worktrees share the one of their main clone.
fn git_dir(repo: &Path) -> Option<PathBuf> {
    let dir = own_git_dir(repo)?;
    match fs::read_to_string(dir.join("commondir")) {
        Ok(common) => Some(dir.join(common.trim())),
        Err(_) => Some(dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(url: &str) -> Option<String> {
        Remote::parse(url).map(|r| r.0)
    }

    #[test]
    fn normalises_every_common_url_form() {
        for url in [
            "https://github.com/acme/shop.git",
            "https://github.com/acme/shop/",
            "git@github.com:acme/shop.git",
            "ssh://git@github.com:22/acme/shop.git",
            "git@github-work:acme/shop.git",
        ] {
            assert_eq!(
                parsed(url).as_deref(),
                Some("github.com/acme/shop"),
                "{url}"
            );
        }
        assert_eq!(
            parsed("https://git.corp.test:8443/team/sub/app").as_deref(),
            Some("git.corp.test/team/sub/app")
        );
    }

    #[test]
    fn never_keeps_credentials() {
        for url in [
            "https://ghp_faketoken@github.com/acme/shop.git",
            "https://user:p@ss@github.com/acme/shop.git",
            "https://oauth2:glpat-fake@gitlab.com/acme/shop.git?private_token=fake",
        ] {
            let remote = parsed(url).unwrap();
            assert!(remote.ends_with("/acme/shop"), "{remote}");
            assert!(
                !remote.contains('@') && !remote.contains("fake"),
                "{remote}"
            );
        }
    }

    #[test]
    fn ignores_local_remotes() {
        for url in [
            "/Users/me/repo",
            "../repo",
            "file:///tmp/repo",
            "C:\\repo",
            "",
        ] {
            assert_eq!(parsed(url), None, "{url}");
        }
    }

    #[test]
    fn reads_origin_first_and_follows_worktree_pointers() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("shop");
        fs::create_dir_all(repo.join(".git/worktrees/feature")).unwrap();
        fs::write(
            repo.join(".git/config"),
            "[core]\n\tbare = false\n[remote \"fork\"]\n\turl = git@github.com:me/shop.git\n\
             [remote \"origin\"]\n\turl = https://github.com/acme/shop.git\n",
        )
        .unwrap();
        assert_eq!(remote_of(&repo).unwrap().as_str(), "github.com/acme/shop");

        let tree = dir.path().join("shop-feature");
        fs::create_dir_all(&tree).unwrap();
        let pointer = repo.join(".git/worktrees/feature");
        fs::write(
            tree.join(".git"),
            format!("gitdir: {}\n", pointer.display()),
        )
        .unwrap();
        fs::write(pointer.join("commondir"), "../..\n").unwrap();
        assert_eq!(remote_of(&tree).unwrap().as_str(), "github.com/acme/shop");

        assert_eq!(remote_of(dir.path()), None);
    }
}
