//! Worktrees, as the app's `worktree` mod makes them: a git checkout of a
//! branch beside the repo's main one, opened as a space. This module is the
//! pure half: where a worktree lands, what a branch is called as a folder,
//! and reading `git worktree list`. The dialogs run the git commands.

use serde_json::Value;

/// Where worktrees go when `settings.json` says nothing: `~/.herdr/worktrees`,
/// as the app's mod does.
pub const DEFAULT_DIRECTORY: &str = "~/.herdr/worktrees";

/// The folder a branch's worktree gets under `root`: the branch made safe for
/// a path (letters, marks, numbers and `._-` kept, runs of anything else a
/// dash), or a hash when nothing is left, so symbol-only branches don't share.
pub fn slug(branch: &str) -> String {
    let mut name = String::new();
    let mut last_dash = false;
    for c in branch.chars() {
        if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') {
            name.push(c);
            last_dash = false;
        } else if !last_dash && !name.is_empty() {
            name.push('-');
            last_dash = true;
        }
    }
    let name = name.trim_matches('-').to_string();
    if !name.is_empty() {
        return name;
    }
    // A symbol-only branch: a stable hash of the original, so two of them
    // don't collide.
    let mut hash: u32 = 2_166_136_261;
    for c in branch.chars() {
        hash = (hash ^ c as u32).wrapping_mul(16_777_619);
    }
    format!("branch-{hash:08x}")
}

/// The folder a new worktree of `branch` in the repo called `repo` gets:
/// `<root>/<repo>/<slug>`.
pub fn path(root: &str, repo: &str, branch: &str) -> String {
    format!("{}/{}/{}", root.trim_end_matches('/'), repo, slug(branch))
}

/// `~` in a configured directory becomes the home folder.
pub fn expand(directory: &str, home: &str) -> String {
    if directory == "~" {
        return home.trim_end_matches('/').to_string();
    }
    if let Some(rest) = directory.strip_prefix("~/") {
        return format!("{}/{rest}", home.trim_end_matches('/'));
    }
    directory.trim_end_matches('/').to_string()
}

/// The main checkout of a linked worktree, from its `.git` file's text: a
/// worktree's `.git` is a file saying `gitdir: <main>/.git/worktrees/<name>`.
/// None for a folder that isn't a linked worktree (its `.git` is a folder).
pub fn main_checkout_of(gitfile: &str) -> Option<String> {
    let path = gitfile.trim().strip_prefix("gitdir:")?.trim();
    let (main, _) = path.split_once("/.git/worktrees/")?;
    Some(main.trim_end_matches('/').to_string())
}

/// One checkout `git worktree list --porcelain` names: where it is, its
/// branch, whether it is the main checkout, and when its branch last
/// committed (seconds since the epoch; 0 when unknown).
#[derive(Clone, Debug, PartialEq)]
pub struct Checkout {
    pub path: String,
    pub branch: Option<String>,
    pub main: bool,
    pub at: u64,
}

/// Reads `git worktree list --porcelain`: blocks separated by blank lines,
/// each with `worktree <path>` and maybe `branch <ref>`. Bare and prunable
/// checkouts are skipped. The first is the main one.
pub fn parse_list(text: &str, committed: &[(String, u64)]) -> Vec<Checkout> {
    let when: std::collections::BTreeMap<&str, u64> =
        committed.iter().map(|(b, at)| (b.as_str(), *at)).collect();
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(path) = lines.iter().find_map(|l| l.strip_prefix("worktree ")) else { continue };
        if lines.iter().any(|l| *l == "bare" || l.starts_with("prunable")) {
            continue;
        }
        let branch = lines
            .iter()
            .find_map(|l| l.strip_prefix("branch "))
            .map(|b| b.trim_start_matches("refs/heads/").to_string());
        let at = branch.as_deref().and_then(|b| when.get(b).copied()).unwrap_or(0);
        out.push(Checkout { path: path.to_string(), branch, main: out.is_empty(), at });
    }
    out
}

/// Sorts the checkouts as the app's dialog shows them: the main one first,
/// then the most recently committed.
pub fn ordered(mut checkouts: Vec<Checkout>) -> Vec<Checkout> {
    checkouts.sort_by(|a, b| b.main.cmp(&a.main).then(b.at.cmp(&a.at)));
    checkouts
}

/// The `machine.exec` argv that lists a repo's worktrees, at `folder`.
pub fn list_argv(folder: &str) -> Value {
    serde_json::json!(["git", "-C", folder, "worktree", "list", "--porcelain"])
}

/// The `machine.exec` argv that lists branch names with their last commit
/// time, for ordering the dialog.
pub fn refs_argv(folder: &str) -> Value {
    serde_json::json!(["git", "-C", folder, "for-each-ref", "--format=%(refname:short)%09%(committerdate:unix)", "refs/heads"])
}

/// The `machine.exec` argv that makes a worktree: `git worktree add` on a new
/// or existing branch, at `path`, from `folder`.
pub fn add_argv(folder: &str, path: &str, branch: &str, exists: bool) -> Value {
    if exists {
        serde_json::json!(["git", "-C", folder, "worktree", "add", path, branch])
    } else {
        serde_json::json!(["git", "-C", folder, "worktree", "add", "-b", branch, path, "HEAD"])
    }
}

/// The `machine.exec` argv that removes a worktree, forced when it has
/// changes or submodules.
pub fn remove_argv(folder: &str, path: &str, force: bool) -> Value {
    let mut argv = vec!["git", "-C", folder, "worktree", "remove"];
    if force {
        argv.push("--force");
    }
    argv.push(path);
    serde_json::json!(argv)
}

/// The `machine.exec` argv that asks whether a branch already exists.
pub fn exists_argv(folder: &str, branch: &str) -> Value {
    serde_json::json!(["git", "-C", folder, "show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")])
}

/// The `machine.exec` argv that finds a folder's repo: its top level and its
/// git common dir, so a worktree is told from the main checkout.
pub fn repo_argv(folder: &str) -> Value {
    serde_json::json!(["git", "-C", folder, "rev-parse", "--show-toplevel", "--git-common-dir"])
}

/// A folder's repo from `git rev-parse --show-toplevel --git-common-dir`:
/// the main checkout's path and the repo's name, and whether `folder` is a
/// linked worktree of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    pub top: String,
    pub main: String,
    pub name: String,
    pub linked: bool,
}

impl Repo {
    /// Two lines: the top level, then the common dir (absolute or relative to
    /// the top). A common dir of `<top>/.git` is the main checkout.
    pub fn parse(text: &str) -> Option<Repo> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        let top = lines.next()?.to_string();
        let common = lines.next()?.to_string();
        let main = if let Some(rel) = common.strip_suffix("/.git") {
            rel.to_string()
        } else if common == ".git" {
            top.clone()
        } else if let Some(abs) = common.strip_suffix(".git").map(|s| s.trim_end_matches('/')) {
            abs.to_string()
        } else {
            common.clone()
        };
        let name = main.trim_end_matches('/').rsplit('/').next().unwrap_or(&main).to_string();
        let name = if name == ".bare" {
            main.trim_end_matches('/').trim_end_matches("/.bare").rsplit('/').next().unwrap_or("repo").to_string()
        } else {
            name.trim_end_matches(".git").to_string()
        };
        Some(Repo { linked: main != top, top, main, name })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_becomes_a_safe_folder_name() {
        assert_eq!(slug("fix/login"), "fix-login");
        assert_eq!(slug("  spaced  out "), "spaced-out");
        assert_eq!(slug("feat/a__b.c-d"), "feat-a__b.c-d");
        // A symbol-only branch gets a stable hash, so two don't collide.
        let a = slug("!!!");
        let b = slug("???");
        assert!(a.starts_with("branch-"));
        assert_ne!(a, b);
        assert_eq!(a, slug("!!!"), "the same branch always hashes the same");
    }

    #[test]
    fn a_worktree_lands_under_the_root_named_for_its_repo_and_branch() {
        assert_eq!(path("/home/me/.herdr/worktrees", "api", "fix/login"), "/home/me/.herdr/worktrees/api/fix-login");
        assert_eq!(path("/root/", "api", "main"), "/root/api/main", "a trailing slash is not doubled");
    }

    #[test]
    fn a_linked_worktrees_gitfile_names_its_main_checkout() {
        assert_eq!(main_checkout_of("gitdir: /src/app/.git/worktrees/fix-login\n").as_deref(), Some("/src/app"));
        assert_eq!(main_checkout_of("gitdir: /home/me/repo/.git/worktrees/a"), Some("/home/me/repo".into()));
        // A `.git` folder's text is not this; neither is a relative gitdir.
        assert_eq!(main_checkout_of("ref: refs/heads/main"), None);
        assert_eq!(main_checkout_of("gitdir: ../elsewhere"), None);
    }

    #[test]
    fn a_tilde_directory_expands_to_home() {
        assert_eq!(expand("~/.herdr/worktrees", "/home/me"), "/home/me/.herdr/worktrees");
        assert_eq!(expand("~", "/home/me"), "/home/me");
        assert_eq!(expand("/abs/path/", "/home/me"), "/abs/path");
    }

    #[test]
    fn a_worktree_list_is_read_main_first_then_newest() {
        let text = "\
worktree /repo
HEAD abc
branch refs/heads/main

worktree /wt/old
HEAD def
branch refs/heads/old

worktree /wt/new
HEAD 123
branch refs/heads/new
";
        let committed = vec![("main".to_string(), 100u64), ("old".to_string(), 50), ("new".to_string(), 200)];
        let list = ordered(parse_list(text, &committed));
        assert_eq!(list.iter().map(|c| c.branch.clone().unwrap_or_default()).collect::<Vec<_>>(), ["main", "new", "old"]);
        assert!(list[0].main, "the first is the main checkout");
        assert_eq!(list[1].at, 200, "the newest commit comes next");
    }

    #[test]
    fn a_bare_or_prunable_checkout_is_skipped() {
        let text = "worktree /repo\nbare\n\nworktree /wt/gone\nbranch refs/heads/gone\nprunable gitdir file points to non-existent location\n";
        assert!(parse_list(text, &[]).is_empty());
    }

    #[test]
    fn a_repo_is_told_from_a_linked_worktree() {
        let main = Repo::parse("/repo\n/repo/.git\n").unwrap();
        assert!(!main.linked, "the main checkout");
        assert_eq!(main.name, "repo");
        let linked = Repo::parse("/wt/fix\n/repo/.git\n").unwrap();
        assert!(linked.linked, "a worktree's top differs from its common dir");
        assert_eq!(linked.name, "repo", "named after the repo, not the worktree");
        // A bare repo hidden beside its worktrees (<project>/.bare).
        let bare = Repo::parse("/wt/x\n/project/.bare\n").unwrap();
        assert_eq!(bare.name, "project");
    }

    #[test]
    fn the_git_calls_name_the_folder_and_the_branch() {
        // git -C <folder> worktree add -b <branch> <path> HEAD
        let new = add_argv("/repo", "/wt/x", "fix", false);
        assert_eq!(new[5], "-b");
        assert_eq!(new[6], "fix");
        assert_eq!(new[8], "HEAD");
        // An existing branch is checked out, not made.
        let existing = add_argv("/repo", "/wt/x", "fix", true);
        assert_eq!(existing[4], "add");
        assert_eq!(existing[5], "/wt/x");
        assert_eq!(existing[6], "fix");
        assert_eq!(remove_argv("/repo", "/wt/x", true)[5], "--force");
        assert_eq!(remove_argv("/repo", "/wt/x", false).as_array().unwrap().len(), 6);
    }
}
