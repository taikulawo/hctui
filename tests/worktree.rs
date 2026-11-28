//! Worktrees: a git checkout of a branch beside the repo's main one, opened as
//! a space. The git runs on the core's machine, so a test drives a real repo.

mod common;

use common::{Session, Window};
use herdr_tui::command::Action;

/// A repo with one commit, in `home/repo`, and a terminal there.
fn repo(session: &Session) -> (std::path::PathBuf, String) {
    let folder = session.root.join("home").join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("tracked.txt"), "one\n").unwrap();
    let git = |args: &[&str]| {
        let out = session.command("git").args(args).current_dir(&folder).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "tracked.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
    let address = session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", "printf 'ready\\n'; cat"], "ready");
    (folder, address)
}

#[test]
fn a_new_worktree_is_made_on_a_branch_and_opened_as_a_space() {
    let session = Session::new();
    let (repo, _address) = repo(&session);
    let mut window = Window::open(&session);
    window.until("the space", |w| w.app.ws.spaces.len() == 1);
    // The worktree goes under the session's home, so nothing lands outside it.
    window.app.worktree_dir = Some(session.root.join("home").join("worktrees").to_str().unwrap().to_string());
    window.app.run_action(Action::new("worktree.new").with("branch", "fix/login"));
    window.until("the worktree's space", |w| w.app.ws.spaces.len() == 2);
    let space = window.app.ws.spaces.iter().find(|s| s.folder.contains("fix-login")).expect("the worktree space");
    let path = std::path::PathBuf::from(&space.folder);
    assert!(path.join("tracked.txt").exists(), "the worktree has the repo's files");
    assert!(path.starts_with(&session.root), "under the configured root: {}", path.display());
    // It is a linked worktree, on the branch it was made for.
    let out = session.command("git").args(["-C", path.to_str().unwrap(), "rev-parse", "--abbrev-ref", "HEAD"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "fix/login");
    let _ = repo;
}

#[test]
fn the_open_dialog_lists_a_repos_worktrees() {
    let session = Session::new();
    let (repo, _address) = repo(&session);
    // A second checkout to find.
    let wt = session.root.join("home").join("other");
    let out = session.command("git").args(["-C", repo.to_str().unwrap(), "worktree", "add", "-b", "other", wt.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut window = Window::open(&session);
    window.until("the space", |w| w.app.ws.spaces.len() == 1);
    window.app.run_action(Action::new("worktree.open"));
    window.until("the worktree menu", |w| w.app.menu.is_some());
    let menu = window.app.menu.as_ref().expect("the menu");
    assert!(menu.items.iter().any(|(label, _)| label.contains("other")), "the branch is listed: {:?}", menu.items.iter().map(|(l, _)| l).collect::<Vec<_>>());
    assert!(menu.items.iter().any(|(label, _)| label.contains("main checkout")), "and the main one");
}

#[test]
fn removing_a_worktree_closes_its_space_and_deletes_the_folder() {
    let session = Session::new();
    let (repo, _address) = repo(&session);
    let mut window = Window::open(&session);
    window.until("the space", |w| w.app.ws.spaces.len() == 1);
    window.app.worktree_dir = Some(session.root.join("home").join("worktrees").to_str().unwrap().to_string());
    window.app.run_action(Action::new("worktree.new").with("branch", "gone"));
    window.until("the worktree's space", |w| w.app.ws.spaces.len() == 2);
    let space = window.app.ws.spaces.iter().find(|s| s.folder.contains("gone")).expect("the worktree space").clone();
    let path = std::path::PathBuf::from(&space.folder);
    assert!(path.exists());
    // It asks first; confirming removes the folder and closes the space.
    window.app.run_action(Action::new("worktree.remove").with("space", space.id.clone()));
    assert!(window.app.confirm.is_some(), "it asks first");
    window.app.run_action(Action::new("worktree.remove").with("space", space.id.clone()).with("confirmed", true));
    window.until("the space to close", |w| w.app.ws.spaces.iter().all(|s| s.id != space.id));
    common::wait_until("the folder to go", || !path.exists());
    let _ = repo;
}
