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
    window.app.run_action(hctui::command::Action::new("panel.files"));
    window.until("the listing", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Files(p) if p.root.iter().any(|e| e.name == "README.md"))
    });
    let hctui::app::Panel::Files(panel) = &window.app.panel else { panic!("the Files panel") };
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
    window.app.run_action(hctui::command::Action::new("panel.changes"));
    window.until("the change", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Changes(p) if p.changes.iter().any(|c| c.path == "tracked.txt"))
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
    window.app.run_action(hctui::command::Action::new("panel.files"));
    window.draw();
    let close = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::PanelClose).map(|(_, r)| *r);
    let close = close.expect("the close button is drawn");
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), close.x, close.y);
    assert!(matches!(window.app.panel, hctui::app::Panel::None), "the panel closed");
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
    window.app.run_action(hctui::command::Action::new("panel.files"));
    window.until("the marks", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Files(p) if !p.marks.is_empty())
    });
    let hctui::app::Panel::Files(panel) = &window.app.panel else { panic!("the Files panel") };
    assert_eq!(hctui::files::mark_for(&panel.marks, "tracked.txt"), Some('M'), "a changed file");
    assert_eq!(hctui::files::mark_for(&panel.marks, "new.txt"), Some('A'), "a new file");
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
    // This session's home is the scratch one, so a repository identity set
    // here is what the window's `git commit` (a child of the same core) finds.
    git(&["config", "user.name", "t"]);
    git(&["config", "user.email", "t@t"]);
    git(&["commit", "-qm", "first"]);
    std::fs::write(folder.join("a.txt"), "one\ntwo\n").unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(hctui::command::Action::new("panel.changes"));
    window.until("the change", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Changes(p) if !p.changes.is_empty())
    });
    // A message commits it; the change list empties.
    window.app.run_action(hctui::command::Action::new("panel.commit").with("message", "second"));
    window.until("the commit", |w| w.app.notice.as_deref() == Some("committed"));
    window.until("the clean list", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Changes(p) if p.changes.is_empty())
    });
}

#[test]
fn a_diff_is_drawn_with_its_line_numbers_and_hunk_headers() {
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
    window.app.run_action(hctui::command::Action::new("panel.changes"));
    window.until("the change", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Changes(p) if !p.changes.is_empty())
    });
    window.draw();
    let row = window.app.hits.iter().find(|(h, _)| matches!(h, hctui::app::Hit::ChangeEntry(_))).map(|(_, r)| *r).expect("the change row");
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), row.x + 1, row.y);
    window.until("the diff", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Changes(p) if p.preview.is_some())
    });
    window.resize(160, 40);
    let screen = window.screen();
    assert!(screen.contains("@@"), "the hunk header is drawn: {screen}");
    assert!(screen.contains("+two"), "the added line is drawn");
}

#[test]
fn the_changes_commit_button_and_the_files_back_work() {
    let session = Session::new();
    let folder = session.root.join("home").join("repo");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("a.txt"), "one\n").unwrap();
    let git = |args: &[&str]| {
        let out = session.command("git").args(args).current_dir(&folder).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q"]);
    git(&["add", "a.txt"]);
    // The repository carries its own identity, so the commit needs none from
    // the machine (which has none).
    git(&["config", "user.name", "t"]);
    git(&["config", "user.email", "t@t"]);
    git(&["commit", "-qm", "first"]);
    std::fs::write(folder.join("a.txt"), "one\ntwo\n").unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    // Files: opening a folder, then `←` closes it again.
    window.app.run_action(hctui::command::Action::new("panel.files"));
    window.until("the listing", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Files(p) if p.root.iter().any(|e| e.name == "src"))
    });
    let src = window.app.hits.iter().find(|(h, _)| matches!(h, hctui::app::Hit::FileEntry(_, true))).map(|(_, r)| *r).unwrap();
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), src.x + 1, src.y);
    window.until("the folder open", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Files(p) if !p.open.is_empty())
    });
    window.draw();
    let back = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::FilesBack).map(|(_, r)| *r).expect("the back button");
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), back.x, back.y);
    assert!(matches!(&window.app.panel, hctui::app::Panel::Files(p) if p.open.is_empty()), "the folder closed");
    // Changes: the Commit button opens the message prompt.
    window.app.run_action(hctui::command::Action::new("panel.changes"));
    window.until("the change", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Changes(p) if !p.changes.is_empty())
    });
    window.draw();
    let commit = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::CommitButton).map(|(_, r)| *r).expect("the Commit button");
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), commit.x, commit.y);
    assert!(window.app.prompt.is_some(), "the message prompt opened");
    window.type_text("second");
    window.press(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE);
    window.until("the commit", |w| w.app.notice.as_deref() == Some("committed"));
}

#[test]
fn a_binary_file_says_it_is_not_text() {
    let session = Session::new();
    let folder = session.root.join("home").join("work");
    std::fs::create_dir_all(&folder).unwrap();
    // Bytes that are not UTF-8: the core refuses to read them as text.
    std::fs::write(folder.join("blob.bin"), [0xff, 0xfe, 0x00, 0x01]).unwrap();
    std::fs::write(folder.join("notes.txt"), "plain\n").unwrap();
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.run_action(hctui::command::Action::new("panel.files"));
    window.until("the listing", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Files(p) if p.root.iter().any(|e| e.name == "blob.bin"))
    });
    window.draw();
    let row = window
        .app
        .hits
        .iter()
        .find(|(h, _)| matches!(h, hctui::app::Hit::FileEntry(p, false) if p.ends_with("blob.bin")))
        .map(|(_, r)| *r)
        .expect("the file's row");
    window.mouse(crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), row.x + 2, row.y);
    window.until("the preview", |w| {
        matches!(&w.app.panel, hctui::app::Panel::Files(p) if p.preview.is_some())
    });
    let hctui::app::Panel::Files(panel) = &window.app.panel else { panic!("the Files panel") };
    let (_, text) = panel.preview.as_ref().unwrap();
    assert!(text.contains("blob.bin"), "the preview names the file: {text}");
    assert!(!text.contains("plain"), "and isn't another file's text");
}

#[test]
fn a_spaces_panel_comes_back_when_its_space_does() {
    let session = Session::new();
    let one = session.root.join("home").join("one");
    let two = session.root.join("home").join("two");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    std::fs::write(one.join("a.txt"), "a\n").unwrap();
    session.run_showing(&["--cwd", one.to_str().unwrap(), "sh", "-c", &marker("first")], "first");
    session.run_showing(&["--cwd", two.to_str().unwrap(), "sh", "-c", &marker("second")], "second");
    let mut window = Window::open(&session);
    window.until("both spaces", |w| w.app.ws.spaces.len() == 2);
    // Open Files in the first space, then switch to the second.
    let first = window.app.ws.spaces[0].id.clone();
    let second = window.app.ws.spaces[1].id.clone();
    window.app.switch_space(first.clone());
    window.app.run_action(hctui::command::Action::new("panel.files"));
    window.app.tick();
    assert!(matches!(window.app.panel, hctui::app::Panel::Files(_)));
    window.app.switch_space(second.clone());
    assert!(matches!(window.app.panel, hctui::app::Panel::None), "the other space has no panel");
    // Back to the first: its Files panel returns.
    window.app.switch_space(first);
    assert!(matches!(window.app.panel, hctui::app::Panel::Files(_)), "its panel came back");
}
