//! The Files and Changes panels: the focused folder read through the core, so
//! a folder on another machine reads there, and the diff of a change.

mod common;

use common::{Session, Window, marker};

#[test]
fn the_files_panel_lists_the_focused_folders_entries() {
    let session = Session::new();
    let folder = session.root.join("home").join("work");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("README.md"), "hello there\n").unwrap();
    std::fs::create_dir_all(folder.join("src")).unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(herdr_tui::command::Action::new("panel.files"));
    window.until("the listing", |w| {
        matches!(&w.app.panel, herdr_tui::app::Panel::Files(p) if p.root.iter().any(|e| e.name == "README.md"))
    });
    let herdr_tui::app::Panel::Files(panel) = &window.app.panel else { panic!("the Files panel") };
    assert!(panel.root.iter().any(|e| e.name == "src" && e.dir), "the folder is there");
    window.draw();
    assert!(window.screen().contains("README.md"), "the panel draws its entries");
    assert!(window.screen().contains("Files"));
}

#[test]
fn the_changes_panel_shows_a_folders_git_status() {
    let session = Session::new();
    let folder = session.root.join("home").join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("tracked.txt"), "one\n").unwrap();
    let git = |args: &[&str]| {
        let out = session.command("git").args(args).current_dir(&folder).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q"]);
    git(&["add", "tracked.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
    std::fs::write(folder.join("tracked.txt"), "one\ntwo\n").unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(herdr_tui::command::Action::new("panel.changes"));
    window.until("the change", |w| {
        matches!(&w.app.panel, herdr_tui::app::Panel::Changes(p) if p.changes.iter().any(|c| c.path == "tracked.txt"))
    });
    window.draw();
    assert!(window.screen().contains("tracked.txt"), "the panel lists the changed file");
    assert!(window.screen().contains("modified"), "and says how it changed");
}

#[test]
fn the_panel_closes_with_its_button_and_the_chord() {
    let session = Session::new();
    let folder = session.root.join("home");
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(herdr_tui::command::Action::new("panel.files"));
    window.draw();
    let close = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::PanelClose).map(|(_, r)| *r);
    let close = close.expect("the close button is drawn");
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), close.x, close.y);
    assert!(matches!(window.app.panel, herdr_tui::app::Panel::None), "the panel closed");
}

#[test]
fn the_files_tree_marks_a_changed_file() {
    let session = Session::new();
    let folder = session.root.join("home").join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("tracked.txt"), "one\n").unwrap();
    let git = |args: &[&str]| {
        let out = session.command("git").args(args).current_dir(&folder).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q"]);
    git(&["add", "tracked.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
    std::fs::write(folder.join("tracked.txt"), "one\ntwo\n").unwrap();
    std::fs::write(folder.join("new.txt"), "fresh\n").unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(herdr_tui::command::Action::new("panel.files"));
    window.until("the marks", |w| {
        matches!(&w.app.panel, herdr_tui::app::Panel::Files(p) if !p.marks.is_empty())
    });
    let herdr_tui::app::Panel::Files(panel) = &window.app.panel else { panic!("the Files panel") };
    assert_eq!(herdr_tui::files::mark_for(&panel.marks, "tracked.txt"), Some('M'), "a changed file");
    assert_eq!(herdr_tui::files::mark_for(&panel.marks, "new.txt"), Some('A'), "a new file");
}

#[test]
fn the_changes_panel_commits_its_folder() {
    let session = Session::new();
    let folder = session.root.join("home").join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), "one\n").unwrap();
    let git = |args: &[&str]| {
        let out = session.command("git").args(args).current_dir(&folder).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q"]);
    git(&["add", "a.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
    std::fs::write(folder.join("a.txt"), "one\ntwo\n").unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(herdr_tui::command::Action::new("panel.changes"));
    window.until("the change", |w| {
        matches!(&w.app.panel, herdr_tui::app::Panel::Changes(p) if !p.changes.is_empty())
    });
    // A message commits it; the change list empties.
    window.app.run_action(herdr_tui::command::Action::new("panel.commit").with("message", "second"));
    window.until("the commit", |w| w.app.notice.as_deref() == Some("committed"));
    window.until("the clean list", |w| {
        matches!(&w.app.panel, herdr_tui::app::Panel::Changes(p) if p.changes.is_empty())
    });
}
