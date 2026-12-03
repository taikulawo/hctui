//! Spaces, tabs and splits as every Herdr client sees them: the shared
//! document in the core, the keys that change it, and what another screen
//! reading the same core gets.

mod common;

use common::{Session, Window, agent_line, marker};
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use hctui::app::Focus;
use serde_json::json;

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const SHIFT_CTRL: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::SHIFT);

fn chord(window: &mut Window, c: char, mods: KeyModifiers) {
    window.press(KeyCode::Char(c), mods);
}

#[test]
fn a_split_lands_in_the_shared_document_and_shows_beside_the_pane() {
    let session = Session::new();
    let address = session.run_showing(&["--name", "left", "sh", "-c", &marker("left screen")], "left screen");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("left screen"));
    // ^N asks what the new pane runs; Enter alone starts a shell beside it.
    chord(&mut window, 'n', CTRL);
    assert!(window.app.prompt.is_some(), "the split dialog is open");
    window.type_text("printf 'right screen\\n'; cat");
    window.press(KeyCode::Enter, NONE);
    window.until("both panes", |w| w.screen().contains("right screen"));
    // Both are on screen at once: the panes are side by side.
    assert!(window.screen().contains("left screen"), "the left pane is still drawn");
    let tab = window.app.ws.space().and_then(|s| s.tab()).expect("a tab");
    assert_eq!(tab.root.panes().len(), 2, "the tab has two panes");
    assert!(tab.addresses().contains(&address));
    // The split is structure every client shares: it is in the core's document.
    let doc = session.document()["value"].clone();
    let tabs = doc["spaces"][0]["tabs"].as_array().expect("the space's tabs");
    let root = &tabs[0]["root"];
    assert_eq!(root["type"], "row", "the split is a row in the document: {doc}");
    assert_eq!(root["children"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_split_starts_in_the_pane_it_splits_folder() {
    let session = Session::new();
    let folder = session.root.join("home").join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let address =
        session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("left screen")], "left screen");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("left screen"));
    chord(&mut window, 'n', CTRL);
    window.type_text("printf 'right screen\\n'; cat");
    window.press(KeyCode::Enter, NONE);
    window.until("both panes", |w| {
        w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 2)
    });
    let split = window
        .app
        .ws
        .space()
        .and_then(|s| s.tab())
        .and_then(|t| t.root.panes().into_iter().find(|p| p.terminal != address))
        .map(|p| p.terminal.clone())
        .expect("the split pane's terminal");
    // Compare the real paths: on macOS `/var` is a symlink, so the core
    // answers `/private/var/tmp/...` for a folder the test made as `/var/tmp/...`.
    let want = std::fs::canonicalize(&folder).expect("the folder resolves");
    common::wait_until("the split's folder", || {
        session.json(&["get", &split])["cwd"].as_str().and_then(|cwd| std::fs::canonicalize(cwd).ok())
            == Some(want.clone())
    });
}

#[test]
fn another_screen_reading_the_same_core_sees_the_splits() {
    let session = Session::new();
    session.run_showing(&["--name", "one", "sh", "-c", &marker("one screen")], "one screen");
    let mut first = Window::open(&session);
    first.until("the pane", |w| w.screen().contains("one screen"));
    chord(&mut first, 'n', CTRL);
    first.type_text("printf 'second pane\\n'; cat");
    first.press(KeyCode::Enter, NONE);
    first.until("the split", |w| w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 2));
    // A second window on the same core reads the document and draws the same
    // two panes.
    let mut second = Window::open(&session);
    second.until("both panes", |w| w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 2));
    assert!(second.screen().contains("second pane"), "the other screen's split shows here too");
}

#[test]
fn closing_a_pane_ends_its_terminal_and_leaves_the_other() {
    let session = Session::new();
    let one = session.run_showing(&["--name", "keep", "sh", "-c", &marker("stays")], "stays");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("stays"));
    chord(&mut window, 'n', CTRL);
    window.type_text("printf 'goes\\n'; cat");
    window.press(KeyCode::Enter, NONE);
    window.until("the split", |w| w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 2));
    // The new pane has the keys; ⇧^X closes it.
    chord(&mut window, 'x', SHIFT_CTRL);
    window.until("one pane", |w| w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 1));
    // The core ends the closed terminal, and the other keeps running.
    common::wait_until("the closed terminal to finish", || {
        session.json(&["get", "t1"])["state"] != "live"
            || session.json(&["ls"])["terminals"].as_array().map(Vec::len) == Some(1)
    });
    session.wait_live(&one);
    assert!(session.text(&one).contains("stays"));
}

#[test]
fn a_pane_closes_when_its_program_exits() {
    // The app closes a pane whose program ended (a kept shell is the only one
    // that stays): the pane is gone, not left drawing "starting…" forever.
    let session = Session::new();
    session.run_showing(&["--name", "first", "sh", "-c", &marker("first")], "first");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("first"));
    chord(&mut window, 'n', CTRL);
    window.type_text("printf 'brief\\n'; sleep 0.4");
    window.press(KeyCode::Enter, NONE);
    window.until("the split", |w| w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 2));
    window.until("the brief program to end and its pane to close", |w| {
        w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 1)
    });
    window.draw();
    assert!(!window.screen().contains("starting…"), "no dead pane is left:\n{}", window.screen());
}

#[test]
fn a_pane_whose_terminal_the_core_lost_does_not_stay_starting() {
    // A document another client wrote may name a terminal this core never had
    // (a screen that outlived a restart, a hand-edited document). That pane is
    // dropped, not drawn as "starting…" forever.
    let session = Session::new();
    session.run_showing(&["--name", "real", "sh", "-c", &marker("real")], "real");
    session.rpc(
        "doc.set",
        serde_json::json!({"name": "herdr-app", "version": 0, "value": {
            "spaces": [{
                "id": "sp1", "folder": "/tmp", "name": "",
                "tabs": [{"id": "tb1", "name": "", "root": {
                    "id": "p1", "type": "block", "content": {"terminal": "t9"}
                }}]
            }]
        }}),
    );
    let mut window = Window::open(&session);
    window.settle(std::time::Duration::from_millis(2500));
    window.draw();
    assert!(!window.screen().contains("starting…"), "a pane with no terminal is dropped:\n{}", window.screen());
}

#[test]
fn reading_another_screens_document_does_not_write_it_back() {
    // Two screens share this document. A pane naming a terminal this screen
    // doesn't know may be live for the other one; this screen drops it from
    // its own view but must not write the "cleaned" document back. Writing it
    // makes the other screen adopt the pane again, and the two trade documents
    // every tick — the desktop app's tab bar flickers.
    let session = Session::new();
    let live = session.run_showing(&["--name", "real", "sh", "-c", &marker("real")], "real");
    let seeded = json!({"spaces": [
        {"id": "sp1", "folder": "/tmp", "name": "", "tabs": [
            {"id": "tb1", "name": "", "root": {"id": "p1", "type": "block", "content": {"terminal": live}}}
        ]},
        {"id": "sp2", "folder": "/tmp", "name": "elsewhere", "tabs": [
            {"id": "tb2", "name": "", "root": {"id": "p2", "type": "block", "content": {"terminal": "t99"}}}
        ]}
    ]});
    session.rpc("doc.set", json!({"name": "herdr-app", "version": 0, "value": seeded.clone()}));
    let mut window = Window::open(&session);
    window.settle(std::time::Duration::from_millis(2000));
    assert_eq!(session.document()["value"], seeded, "another screen's document is left as it was");
}

#[test]
fn zoom_shows_one_pane_of_a_split() {
    let session = Session::new();
    session.run_showing(&["--name", "a", "sh", "-c", &marker("alpha")], "alpha");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("alpha"));
    chord(&mut window, 'n', CTRL);
    window.type_text("printf 'beta\\n'; cat");
    window.press(KeyCode::Enter, NONE);
    window.until("the split", |w| w.screen().contains("beta") && w.screen().contains("alpha"));
    chord(&mut window, 'z', SHIFT_CTRL);
    let zoomed = window.app.ws.space().and_then(|s| s.tab()).and_then(|t| t.zoomed.clone());
    assert!(zoomed.is_some(), "the pane is zoomed");
    // Only the zoomed pane is drawn.
    let screen = window.screen();
    assert!(screen.contains("beta"), "the zoomed pane is drawn");
    assert!(!screen.contains("alpha"), "the other pane is hidden: {screen}");
    chord(&mut window, 'z', SHIFT_CTRL);
    window.until("both panes again", |w| w.screen().contains("alpha"));
}

#[test]
fn a_new_tab_and_a_new_space_are_written_to_the_document() {
    let session = Session::new();
    session.run_showing(&["--name", "first", "sh", "-c", &marker("first")], "first");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("first"));
    // ⇧^T asks for a command for a new tab.
    chord(&mut window, 't', SHIFT_CTRL);
    window.type_text("printf 'tab two\\n'; cat");
    window.press(KeyCode::Enter, NONE);
    window.until("the new tab", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));
    let doc = session.document();
    assert_eq!(doc["value"]["spaces"][0]["tabs"].as_array().map(Vec::len), Some(2), "{doc}");
}

#[test]
fn the_palette_lists_every_command_and_runs_one() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("here")], "here");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("here"));
    chord(&mut window, 'k', CTRL);
    assert!(window.app.palette.is_some(), "the picker is open");
    // Tab switches the picker to every command by name.
    window.press(KeyCode::Tab, NONE);
    assert!(window.app.palette.as_ref().is_some_and(|p| p.commands), "the command list is showing");
    window.type_text("app.help");
    window.press(KeyCode::Enter, NONE);
    assert!(window.app.help, "the command ran: the keys sheet is open");
}

#[test]
fn an_agent_that_finished_is_seen_once_a_person_looks_at_it() {
    let session = Session::new();
    // A program that reports it is done, then waits.
    let line = "printf '\\033]7501;state=done:app=claude\\033\\\\'; cat";
    let address = session.run(&["sh", "-c", line]);
    common::wait_until("the core to record done", || session.json(&["get", &address])["status"]["state"] == "done");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    // The window shows the agent, so it marks the turn seen, as every client
    // does: the label lands on the terminal.
    common::wait_until("the seen label", || {
        session.json(&["get", &address])["labels"]["herdr.seen"].as_str().is_some()
    });
    let record = session.json(&["get", &address]);
    assert_eq!(record["labels"]["herdr.seen"].as_str(), Some("0"), "the first turn is seen");
    window.until("the agent to read idle", |w| {
        w.app.model.terminals.get(&address).is_some_and(|t| t.attention() == "idle")
    });
}

#[test]
fn a_pinned_agent_goes_first_in_the_sidebar() {
    let session = Session::new();
    let one = session.run(&["sh", "-c", &agent_line("claude")]);
    let two = session.run(&["sh", "-c", &agent_line("codex")]);
    common::wait_until("both agents to report", || {
        session.json(&["get", &one])["status"]["state"] == "working"
            && session.json(&["get", &two])["status"]["state"] == "working"
    });
    let mut window = Window::open(&session);
    window.until("both agents", |w| w.app.model.agents(&w.app.ws).len() == 2);
    window
        .app
        .run_action(hctui::command::Action::new("terminal.pin").with("terminal", two.clone()).with("pinned", true));
    common::wait_until("the pin label", || {
        session.json(&["get", &two])["labels"]["herdr.pinned"].as_str() == Some("1")
    });
    window.settle(std::time::Duration::from_millis(400));
    let first = window.app.model.agents(&window.app.ws).first().map(|t| t.address.clone());
    assert_eq!(first.as_deref(), Some(two.as_str()), "the pinned agent is first");
}

#[test]
fn a_click_on_a_pane_header_button_splits_it() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("pane")], "pane");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("pane"));
    let split = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::SplitRight).map(|(_, r)| *r);
    let split = split.expect("the split button is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), split.x, split.y);
    window.mouse(MouseEventKind::Up(MouseButton::Left), split.x, split.y);
    assert!(window.app.prompt.is_some(), "the split asks for a command");
    window.press(KeyCode::Enter, NONE);
    window.until("two panes", |w| w.app.ws.space().and_then(|s| s.tab()).is_some_and(|t| t.root.panes().len() == 2));
}

#[test]
fn the_sidebar_hides_and_shows_with_the_shared_chord() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("This computer"));
    chord(&mut window, 'b', SHIFT_CTRL);
    assert!(!window.app.sidebar_open, "the sidebar is hidden");
    assert!(!window.screen().contains("▤ Herdr"), "and not drawn");
    chord(&mut window, 'b', SHIFT_CTRL);
    assert!(window.app.sidebar_open, "and back");
}

#[test]
fn a_space_rename_reaches_the_document_and_the_sidebar() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    let id = window.app.ws.active.clone().expect("a space");
    window.app.run_action(hctui::command::Action::new("space.rename").with("id", id).with("name", "api"));
    window.until("the new name", |w| w.screen().contains("api"));
    let doc = session.document();
    assert_eq!(doc["value"]["spaces"][0]["name"], "api", "{doc}");
}

#[test]
fn searching_a_terminal_finds_text_and_marks_it() {
    let session = Session::new();
    let address = session.run_showing(&["sh", "-c", &marker("needle here")], "needle here");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("needle here"));
    chord(&mut window, 'f', SHIFT_CTRL);
    assert!(window.app.find.is_some(), "the find bar is open");
    window.type_text("needle");
    let (_, find) = window.app.find.as_ref().expect("the bar");
    assert!(!find.matches.is_empty(), "the query found the text");
    let marked = window.app.views[&address].selection_text(((0, 0), (80, 40)));
    assert!(marked.contains("needle"), "the match is marked: {marked:?}");
    window.press(KeyCode::Esc, NONE);
    assert!(window.app.find.is_none(), "Esc closes the bar");
}

#[test]
fn a_sub_agent_without_a_pane_peeks_over_the_tab() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("parent")], "parent");
    // A child the core records, started elsewhere.
    let child = session.run(&["sh", "-c", &agent_line("claude")]);
    common::wait_until("the child to report", || session.json(&["get", &child])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("the agent list", |w| !w.app.model.all_agents().is_empty());
    window.app.run_action(hctui::command::Action::new("terminal.peek").with("terminal", child.clone()));
    window.draw();
    assert!(window.app.peek.is_some(), "the child is peeked");
    assert!(window.screen().contains("peek"), "the peek bar is drawn");
    window.press(KeyCode::Esc, NONE);
    assert!(window.app.peek.is_none(), "Esc closes it");
}

#[test]
fn a_sub_agent_shows_under_its_parent_and_folds_away() {
    let session = Session::new();
    let parent = session.run(&[
        "sh",
        "-c",
        "printf '\\033]7501;state=blocked:app=claude\\033\\\\'; cat",
    ]);
    common::wait_until("the parent to report", || session.json(&["get", &parent])["status"]["state"] == "blocked");
    // A child started from that terminal: the core records its parent.
    let child = session.run(&["--parent", &parent, "sh", "-c", &agent_line("codex")]);
    common::wait_until("the child to report", || session.json(&["get", &child])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("the tree", |w| w.app.model.children(&parent).iter().any(|(k, _)| k.address == child));
    window
        .until("the child's row", |w| w.app.hits.iter().any(|(h, _)| *h == hctui::app::Hit::SubRow(child.clone())));
    // The chevron folds it away, and the row goes.
    let fold = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::FoldAgent(parent.clone()))
        .map(|(_, r)| *r)
        .expect("the fold chevron is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), fold.x, fold.y);
    window.mouse(MouseEventKind::Up(MouseButton::Left), fold.x, fold.y);
    assert!(window.app.folded_agents.contains(&parent));
    window.draw();
    assert!(
        !window.app.hits.iter().any(|(h, _)| *h == hctui::app::Hit::SubRow(child.clone())),
        "the folded tree draws no child"
    );
    // Clicking again brings it back.
    let fold = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::FoldAgent(parent.clone()))
        .map(|(_, r)| *r)
        .unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), fold.x, fold.y);
    window.mouse(MouseEventKind::Up(MouseButton::Left), fold.x, fold.y);
    window.draw();
    assert!(window.app.hits.iter().any(|(h, _)| *h == hctui::app::Hit::SubRow(child.clone())));
}

#[test]
fn a_right_click_on_a_machine_offers_its_own_actions() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("This computer"));
    // A machine the core reports: the sidebar groups by it, and its header
    // carries the actions that only apply there.
    window.app.model.machines.insert(
        "box".into(),
        hctui::model::Machine { name: "box".into(), state: "unreachable".into(), ..Default::default() },
    );
    window.draw();
    let header = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::MachineHeader(Some("box".into())))
        .map(|(_, r)| *r)
        .expect("the machine's header is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Right), header.x + 2, header.y);
    let menu = window.app.menu.as_ref().expect("the machine's menu");
    assert_eq!(menu.title, "box");
    let names: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["machine.connect", "machine.mosh", "machine.rename", "machine.rm"]);
    window.press(KeyCode::Esc, NONE);
    assert!(window.app.menu.is_none(), "Esc closes it");

    // A machine connected via a custom `--via` command omits `machine.mosh`.
    window.app.model.machines.insert(
        "tunnel".into(),
        hctui::model::Machine {
            name: "tunnel".into(),
            target: "sh -c".into(),
            via: true,
            state: "connected".into(),
            ..Default::default()
        },
    );
    window.draw();
    let header = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::MachineHeader(Some("tunnel".into())))
        .map(|(_, r)| *r)
        .expect("the via machine's header is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Right), header.x + 2, header.y);
    let menu = window.app.menu.as_ref().expect("the via machine's menu");
    let names: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["machine.connect", "machine.rename", "machine.rm"]);
}

#[test]
fn a_right_click_on_a_tab_or_a_space_offers_its_own_actions() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the tab", |w| w.app.hits.iter().any(|(h, _)| matches!(h, hctui::app::Hit::Tab(_))));
    let tab = window.app.hits.iter().find(|(h, _)| matches!(h, hctui::app::Hit::Tab(_))).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Right), tab.x + 1, tab.y);
    let menu = window.app.menu.as_ref().expect("the tab's menu");
    let names: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["tab.rename", "tab.new", "tab.close"]);
    window.press(KeyCode::Esc, NONE);
    // A space's row: rename or close.
    let space =
        window.app.hits.iter().find(|(h, _)| matches!(h, hctui::app::Hit::Space(_))).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Right), space.x + 1, space.y);
    let menu = window.app.menu.as_ref().expect("the space's menu");
    let names: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
    // A space's menu: rename, the worktree actions, and close.
    assert_eq!(names[0], "space.rename");
    assert!(names.contains(&"worktree.new"), "it offers a new worktree: {names:?}");
    assert_eq!(names.last(), Some(&"space.close"));
}

#[test]
fn the_windows_menu_offers_herdrs_global_items() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    // A right-click on nothing (the status line's empty stretch) is the
    // window's own menu, which carries the app's global items.
    window.mouse(MouseEventKind::Down(MouseButton::Right), 3, 33);
    let menu = window.app.menu.as_ref().expect("the window's menu");
    let names: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
    for wanted in ["app.settings", "app.help", "app.reload_config", "app.detach", "space.new", "__machine.add_menu"] {
        assert!(names.contains(&wanted), "the menu offers {wanted}: {names:?}");
    }
    assert!(!names.contains(&"app.theme"), "theme items were removed from the context menu: {names:?}");
    // In the app's global order: settings, keybinds, reload config, detach.
    let at = |name: &str| names.iter().position(|n| *n == name).expect(name);
    assert!(at("app.settings") < at("app.help"));
    assert!(at("app.help") < at("app.reload_config"));
    assert!(at("app.reload_config") < at("app.detach"));
    window.draw();
    let screen = window.screen();
    for label in ["Settings", "Keybinds", "Reload config", "Detach", "New space", "Add machine"] {
        assert!(screen.contains(label), "the row says {label}: {screen}");
    }
    assert!(!screen.contains("Theme:"), "context menu omits Theme rows: {screen}");
}

#[test]
fn the_terminal_find_and_peek_do_not_reach_the_program() {
    let session = Session::new();
    let address = session.run_showing(&["sh", "-c", &marker("quiet")], "quiet");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("quiet"));
    chord(&mut window, 'f', SHIFT_CTRL);
    window.type_text("zzz");
    window.press(KeyCode::Esc, NONE);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let text = session.text(&address);
    assert!(!text.contains("zzz"), "the query never reached the program: {text:?}");
    assert_eq!(window.app.focus, Focus::Pane);
    let _ = json!(null);
}

#[test]
fn a_space_row_marks_an_agent_that_needs_you() {
    let session = Session::new();
    // A program that reports a block: the space it lives in says so.
    let address = session.run(&["sh", "-c", "printf '\\033]7501;state=blocked:app=claude\\033\\\\'; sleep 60"]);
    common::wait_until("the block to report", || session.json(&["get", &address])["status"]["state"] == "blocked");
    let mut window = Window::open(&session);
    window.until("the block to reach the window", |w| {
        w.app.model.terminals.get(&address).is_some_and(|t| t.attention() == "blocked")
    });
    window.draw();
    let space = window.app.ws.spaces.first().expect("a space");
    assert_eq!(window.app.model.space_status(space), Some("blocked"));
    // The row draws its status dot at the right, not the agent's row only.
    let row = window.row(0);
    let _ = row;
    let space_row = window
        .app
        .hits
        .iter()
        .find(|(h, _)| matches!(h, hctui::app::Hit::Space(_)))
        .map(|(_, r)| r.y)
        .expect("the space row");
    // The sidebar's width, not the whole window row: the pane beside it is
    // drawn on the same line.
    let sidebar: String = window.row(space_row).chars().take(window.app.sidebar_width as usize).collect();
    assert!(sidebar.trim_end().ends_with('●'), "the space row has its status mark: {sidebar:?}");
}

#[test]
fn a_remote_agents_row_names_its_machine() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    // A terminal the model records as living on a machine: its agent row
    // shows the machine's name where there is room.
    let address = "vps/t7".to_string();
    let t = hctui::model::Terminal {
        address: address.clone(),
        agent: "claude".into(),
        state: "working".into(),
        live: true,
        ..Default::default()
    };
    window.app.model.terminals.insert(address.clone(), t);
    // The machine the core knows, so its group is drawn.
    window.app.model.machines.insert(
        "vps".into(),
        hctui::model::Machine {
            name: "vps".into(),
            state: "connected".into(),
            host: "vps.example".into(),
            version: String::new(),
            target: "vps".into(),
            via: false,
            temporary: false,
            keeps_running_after_logout: None,
            why: None,
        },
    );
    // A space on that machine, with the agent in it.
    let pane = hctui::layout::Pane {
        id: "p9".into(),
        terminal: address.clone(),
        size: Default::default(),
        name: String::new(),
    };
    let space = hctui::workspace::Space::new(
        "sp9",
        "remote",
        "/repo",
        Some("vps".into()),
        hctui::workspace::Tab::new("tb9", "", pane),
    );
    window.app.ws.add_space(space);
    let mut agents = hctui::app::App::new();
    agents.model = window.app.model.clone();
    agents.ws = window.app.ws.clone();
    // A wide sidebar, as a person's is when the labels fit.
    agents.sidebar_width = 60;
    let backend = ratatui::backend::TestBackend::new(140, 40);
    let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
    terminal.draw(|f| hctui::ui::draw(f, &mut agents)).expect("draws");
    let buffer = terminal.backend().buffer();
    let screen: String = (0..40)
        .map(|y| (0..140).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(screen.contains("vps"), "the machine is named on the row: {screen}");
    assert!(screen.contains("remote"), "and the space above it: {screen}");
}

#[test]
fn a_zoomed_tab_says_so_on_its_pill() {
    let session = Session::new();
    session.run_showing(&["--name", "a", "sh", "-c", &marker("alpha")], "alpha");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("alpha"));
    let tab_row = window
        .app
        .hits
        .iter()
        .find(|(h, _)| matches!(h, hctui::app::Hit::Tab(_)))
        .map(|(_, r)| r.y)
        .expect("the tab");
    assert!(!window.row(tab_row).contains('Z'), "not zoomed at first");
    chord(&mut window, 'z', SHIFT_CTRL);
    window.draw();
    assert!(window.row(tab_row).contains('Z'), "the pill says it is zoomed: {:?}", window.row(tab_row));
}

#[test]
fn enter_on_a_peeked_terminal_with_a_pane_goes_to_it() {
    let session = Session::new();
    let parent = session.run_showing(&["--name", "parent", "sh", "-c", &marker("parent")], "parent");
    let child = session.run(&["--parent", &parent, "sh", "-c", &agent_line("claude")]);
    common::wait_until("the child to report", || session.json(&["get", &child])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("the child in the tree", |w| w.app.model.children(&parent).iter().any(|(k, _)| k.address == child));
    // Peek the child, which has a pane; Enter goes to that pane.
    window.app.run_action(hctui::command::Action::new("terminal.peek").with("terminal", child.clone()));
    window.draw();
    window.press(KeyCode::Enter, NONE);
    assert!(window.app.peek.is_none(), "the peek closed");
    assert_eq!(window.app.ws.focused_address(), Some(child.as_str()), "its pane is focused");
}

#[test]
fn the_context_menu_opens_the_settings_sheet() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    window.draw();
    assert!(!window.screen().contains("⚙ Settings"), "sidebar footer no longer draws Settings");
    assert!(!window.screen().contains("+ Add machine"), "sidebar footer no longer draws Add machine");
    window.mouse(MouseEventKind::Down(MouseButton::Right), 3, 33);
    let idx = window
        .app
        .menu
        .as_ref()
        .expect("the window's menu")
        .items
        .iter()
        .position(|(_, a)| a.name == "app.settings")
        .expect("Settings row in context menu");
    window.draw();
    let row = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::Menu(idx))
        .map(|(_, r)| *r)
        .expect("the Settings menu row");
    window.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 1, row.y);
    assert!(window.app.settings_open, "the settings sheet opened");
}

#[test]
fn keeping_a_sub_agent_lands_it_in_its_parents_space() {
    let session = Session::new();
    // The parent has a pane in the shown space; the child, started from it,
    // has none. Keeping the child puts it in the parent's space.
    let parent = session.run(&["sh", "-c", &agent_line("claude")]);
    common::wait_until("the parent to report", || session.json(&["get", &parent])["status"]["state"] == "working");
    let child = session.run(&["--parent", &parent, "sh", "-c", &agent_line("codex")]);
    common::wait_until("the child to report", || session.json(&["get", &child])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("the parent's space", |w| {
        w.app.ws.spaces.len() == 1
            && w.app.ws.space().is_some_and(|s| s.tabs.iter().any(|t| t.addresses().iter().any(|a| a == &parent)))
    });
    let space = window.app.ws.space().map(|s| s.id.clone()).expect("the space");
    window.app.run_action(hctui::command::Action::new("terminal.keep").with("terminal", child.clone()));
    window.until("the child kept", |w| w.app.ws.pane_of(&child).is_some());
    assert_eq!(window.app.ws.space_of_address(&child).map(|s| s.id.clone()), Some(space), "in its parent's space");
}

#[test]
fn a_machine_that_is_down_offers_to_reconnect() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    // A machine the core reports as unreachable: its header draws `↻`.
    window.app.model.machines.insert(
        "vps".into(),
        hctui::model::Machine {
            name: "vps".into(),
            state: "unreachable".into(),
            host: "vps.example".into(),
            version: String::new(),
            target: "vps".into(),
            via: false,
            temporary: false,
            keeps_running_after_logout: None,
            why: Some("connection refused".into()),
        },
    );
    window.app.ws.add_space(hctui::workspace::Space::new(
        "sp9",
        "remote",
        "/repo",
        Some("vps".into()),
        hctui::workspace::Tab::new(
            "tb9",
            "",
            hctui::layout::Pane {
                id: "p9".into(),
                terminal: String::new(),
                size: Default::default(),
                name: String::new(),
            },
        ),
    ));
    window.draw();
    let button =
        window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::MachineConnect("vps".into())).map(|(_, r)| *r);
    assert!(button.is_some(), "the reconnect button is drawn: {}", window.screen());
}

#[test]
fn the_open_space_stays_in_view_on_a_short_sidebar() {
    let session = Session::new();
    // Many spaces, each with a shell: the last is opened.
    let mut addresses = Vec::new();
    for n in 0..16 {
        let folder = session.root.join("home").join(format!("space{n}"));
        std::fs::create_dir_all(&folder).unwrap();
        addresses.push(session.run_showing(
            &["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker(&format!("marker{n}"))],
            &format!("marker{n}"),
        ));
    }
    let mut window = Window::open(&session);
    window.until("the spaces", |w| w.app.ws.spaces.len() == 16);
    // A short window: only a few sidebar rows fit.
    window.resize(110, 14);
    // Open the last space: its row must come into view.
    let last = window.app.ws.spaces.last().map(|s| s.id.clone()).expect("a space");
    window.app.run_action(hctui::command::Action::new("space.select").with("id", last.clone()));
    window.draw();
    let row = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::Space(last.clone())).map(|(_, r)| *r);
    let hits: Vec<String> = window.app.hits.iter().map(|(h, _)| format!("{h:?}")).collect();
    let row = row.unwrap_or_else(|| {
        panic!("the open space is drawn; hits: {hits:?}\nscroll {}\n{}", window.app.sidebar_scroll, window.screen())
    });
    assert!(row.y < 14, "its row is inside the window: {row:?}");
    assert!(row.height > 0, "and it is not scrolled away");
    assert!(window.app.sidebar_scroll > 0, "the list scrolled to it: {}", window.screen());
    let _ = addresses;
}

#[test]
fn adding_a_machine_offers_the_ssh_configs_hosts() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    // A config with two hosts, one of them a pattern.
    std::fs::create_dir_all(session.root.join("home/.ssh")).unwrap();
    std::fs::write(
        session.root.join("home/.ssh/config"),
        "Host vps\n  HostName 10.0.0.2\nHost box\nHost *\n  ForwardAgent yes\n",
    )
    .unwrap();
    let mut window = Window::open(&session);
    window.app.ssh_config = Some(session.root.join("home/.ssh/config"));
    window.until("the space", |w| w.screen().contains("x"));
    window.mouse(MouseEventKind::Down(MouseButton::Right), 3, 33);
    let add_idx = window
        .app
        .menu
        .as_ref()
        .expect("the window's menu")
        .items
        .iter()
        .position(|(_, a)| a.name == "__machine.add_menu")
        .expect("Add machine row in context menu");
    window.draw();
    let add = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::Menu(add_idx))
        .map(|(_, r)| *r)
        .expect("the add-machine menu row");
    window.mouse(MouseEventKind::Down(MouseButton::Left), add.x + 1, add.y);
    let menu = window.app.menu.as_ref().expect("the hosts menu");
    assert!(menu.items.iter().any(|(label, _)| label.contains("vps")), "the config's host is offered");
    assert!(menu.items.iter().any(|(label, _)| label.contains("box")));
    assert!(!menu.items.iter().any(|(label, _)| label.contains('*')), "a pattern is not");
}

#[test]
fn a_closed_space_can_be_reopened() {
    let session = Session::new();
    let folder = session.root.join("home").join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let address = session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")], "ready");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("ready"));
    let id = window.app.ws.space().map(|s| s.id.clone()).expect("a space");
    window.app.run_action(hctui::command::Action::new("space.close").with("id", id).with("confirmed", true));
    window.until("it closed", |w| w.app.ws.spaces.is_empty());
    assert_eq!(window.app.recent_spaces.len(), 1, "it is remembered");
    window.app.run_action(hctui::command::Action::new("space.reopen"));
    window.until("it opened again", |w| w.app.ws.spaces.len() == 1);
    let space = window.app.ws.space().expect("a space");
    // The core reports the real path (`/private/var/...` on macOS), so compare
    // resolved folders rather than the `/var/tmp/...` the test made.
    assert_eq!(
        std::fs::canonicalize(&space.folder).ok(),
        std::fs::canonicalize(&folder).ok(),
        "in the same folder"
    );
    let _ = address;
}

#[test]
fn a_context_menu_shows_each_rows_key() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    window.app.palette = None;
    window.app.menu = Some(hctui::app::Menu {
        title: "Herdr".into(),
        items: vec![("Command palette".into(), hctui::command::Action::new("app.palette"))],
        pick: 0,
        at: ratatui::layout::Rect { x: 2, y: 2, width: 24, height: 3 },
    });
    window.draw();
    let row =
        window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::Menu(0)).map(|(_, r)| *r).expect("the row");
    let text = window.row(row.y);
    assert!(text.contains("ctrl-shift-p") || text.contains("ctrl-p"), "the key is shown: {text}");
}

#[test]
fn closing_or_reconciling_a_gone_terminal_never_shows_no_terminal_error() {
    let session = Session::new();
    let live = session.run_showing(&["sh", "-c", &marker("alive")], "alive");
    let folder = session.root.join("home");
    // Seed a shared document with both the real terminal and a ghost "t26".
    let doc = serde_json::json!({
        "spaces": [{
            "id": "sp1",
            "name": "repo",
            "folder": folder.to_str().unwrap(),
            "tabs": [
                {"id": "tb1", "name": "ok", "root": {"type": "block", "id": "p1", "content": {"terminal": live}}},
                {"id": "tb2", "name": "ghost", "root": {"type": "block", "id": "p2", "content": {"terminal": "t26"}}}
            ]
        }]
    });
    let current = session.document();
    let version = current["version"].as_u64().unwrap_or(0);
    session.rpc("doc.set", serde_json::json!({"name": "herdr-app", "version": version, "value": doc}));

    let mut window = Window::open(&session);
    window.until("live screen shown", |w| w.screen().contains("alive"));
    window.settle(std::time::Duration::from_millis(300));
    assert!(window.app.ws.pane_of("t26").is_none(), "ghost terminal t26 was reconciled away");
    assert!(
        window.app.notice.is_none(),
        "stale terminal t26 must never flash an error in the status bar: {:?}",
        window.app.notice
    );

    // Also test killing a terminal that is already gone on the core.
    window.app.run_action(hctui::command::Action::new("terminal.kill").with("terminal", "t26"));
    window.settle(std::time::Duration::from_millis(300));
    assert!(
        window.app.notice.is_none(),
        "killing an already-gone terminal must not show 'no terminal \"t26\"': {:?}",
        window.app.notice
    );
}

#[test]
fn settings_sheet_switches_theme_and_sounds_and_closes_on_outside_click() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("cfg")], "cfg");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("cfg"));

    window.mouse(MouseEventKind::Down(MouseButton::Right), 3, 33);
    let idx = window
        .app
        .menu
        .as_ref()
        .expect("the window's menu")
        .items
        .iter()
        .position(|(_, a)| a.name == "app.settings")
        .expect("Settings row in context menu");
    window.draw();
    let row = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::Menu(idx)).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 1, row.y);
    window.draw();
    assert!(window.app.settings_open);

    // Click the "ink" theme pill.
    let ink = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::SettingsTheme("ink".into()))
        .map(|(_, r)| *r)
        .expect("ink theme button drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), ink.x + 1, ink.y);
    window.draw();
    assert_eq!(window.app.theme, "ink", "clicking theme pill switches theme immediately");

    // Click the "Alerts" tab, then toggle sounds.
    let alerts = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::SettingsTab("alerts".into()))
        .map(|(_, r)| *r)
        .expect("Alerts tab drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), alerts.x + 1, alerts.y);
    window.draw();
    assert_eq!(window.app.settings_section, "alerts");

    let before = window.app.sounds;
    let sounds = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::SettingsSounds)
        .map(|(_, r)| *r)
        .expect("Sounds row drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), sounds.x + 2, sounds.y);
    assert_eq!(window.app.sounds, !before, "clicking sounds toggles it");

    // Clicking outside the settings sheet dismisses it.
    window.mouse(MouseEventKind::Down(MouseButton::Left), 0, 0);
    assert!(!window.app.settings_open, "clicking outside closes settings");
}

#[test]
fn palette_hover_and_click_activates_item_and_outside_click_closes() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("pal")], "pal");
    let mut window = Window::open(&session);
    window.until("the screen", |w| w.screen().contains("pal"));

    // Open command palette with ^P and filter for `app.settings`.
    window.chord(KeyCode::Char('p'), CTRL);
    for ch in "app.settings".chars() {
        window.press(KeyCode::Char(ch), NONE);
    }
    window.draw();
    assert!(window.app.palette.is_some());

    let row0 = window.app.hits.iter().find(|(h, _)| *h == hctui::app::Hit::Menu(0)).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), row0.x + 2, row0.y);
    assert!(window.app.palette.is_none(), "clicking palette row closes palette");
    assert!(window.app.settings_open, "clicking palette row ran app.settings");

    // Re-open palette and dismiss by clicking outside.
    window.press(KeyCode::Esc, NONE);
    window.chord(KeyCode::Char('p'), CTRL);
    window.draw();
    assert!(window.app.palette.is_some());
    window.mouse(MouseEventKind::Down(MouseButton::Left), 0, 0);
    assert!(window.app.palette.is_none(), "clicking outside closes palette");
}

#[test]
fn peek_renders_bottom_rounded_card_with_clickable_buttons() {
    let session = Session::new();
    let parent = session.run_showing(&["sh", "-c", &marker("parent")], "parent");
    let child = session.run(&["--parent", &parent, "sh", "-c", &agent_line("claude")]);
    common::wait_until("the child to report", || session.json(&["get", &child])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("the agent list", |w| !w.app.model.all_agents().is_empty());
    // Ensure `child` has no pane yet so peeking offers "Keep as tab".
    if let Some(pid) = window.app.ws.pane_of(&child).map(|p| p.id.clone()) {
        window.app.ws.remove_pane(&pid);
    }

    window.app.run_action(hctui::command::Action::new("terminal.peek").with("terminal", child.clone()));
    window.draw();

    let screen = window.screen();
    let lines: Vec<&str> = screen.lines().collect();
    // Row 0 must NOT bleed tab bar Files/Diff buttons through the peek view.
    assert!(!lines[0].contains("Files") && !lines[0].contains("Diff"), "peek clears the tab bar cleanly: {}", lines[0]);
    // Bottom footer card uses rounded borders and sits near the bottom, not row 0.
    assert!(screen.contains('╭') && screen.contains('╰'), "peek card uses rounded border:\n{screen}");
    assert!(screen.contains("Close"), "peek card shows Close button:\n{screen}");
    assert!(screen.contains("Keep as tab"), "peek card shows Keep as tab button:\n{screen}");

    let close_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::PeekClose)
        .map(|(_, r)| *r)
        .expect("PeekClose button drawn");
    let keep_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::PeekKeep)
        .map(|(_, r)| *r)
        .expect("PeekKeep button drawn");
    assert!(close_rect.y > 10 && keep_rect.y == close_rect.y, "peek action buttons sit in the bottom card");
    assert!(close_rect.right() < keep_rect.x, "Close sits to the left of Keep as tab");

    // Hovering a peek button marks dirty for hover highlight.
    let hovered = window.app.mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Moved,
        column: keep_rect.x + 1,
        row: keep_rect.y,
        modifiers: NONE,
    });
    assert!(hovered, "hovering a peek button triggers redraw");

    // Clicking Close dismisses the peek.
    window.mouse(MouseEventKind::Down(MouseButton::Left), close_rect.x + 1, close_rect.y);
    assert!(window.app.peek.is_none(), "clicking Close closes peek");

    // Re-open peek and click Keep as tab -> keeps the child as a tab.
    window.app.run_action(hctui::command::Action::new("terminal.peek").with("terminal", child.clone()));
    window.draw();
    let keep_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::PeekKeep)
        .map(|(_, r)| *r)
        .expect("PeekKeep button drawn again");
    window.mouse(MouseEventKind::Down(MouseButton::Left), keep_rect.x + 1, keep_rect.y);
    assert!(window.app.peek.is_none(), "clicking Keep closes peek");
    assert!(window.app.ws.pane_of(&child).is_some(), "clicking Keep adds the peeked terminal as a tab");

    // Peeking a terminal that already has a pane shows "Go to pane".
    window.app.run_action(hctui::command::Action::new("terminal.peek").with("terminal", child.clone()));
    window.draw();
    assert!(window.screen().contains("Go to pane"), "peek card shows Go to pane when terminal already has a pane");
    assert!(window.app.hits.iter().any(|(h, _)| *h == hctui::app::Hit::PeekGo));
}

#[test]
fn opening_mosh_for_a_remote_machine_runs_mosh_locally_with_its_target() {
    use std::os::unix::fs::PermissionsExt;

    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("base")], "base");
    let fake_mosh = session.root.join("fake-mosh");
    std::fs::write(&fake_mosh, "#!/bin/sh\nprintf 'MOSH_OK:%s\\n' \"$*\"\nsleep 60\n").unwrap();
    std::fs::set_permissions(&fake_mosh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut window = Window::open(&session);
    window.app.mosh_bin = Some(fake_mosh.to_str().unwrap().into());
    window.until("the local space", |w| w.screen().contains("base"));

    // Register a remote SSH machine with a custom port, plus a remote space
    // focused in the workspace so we verify mosh still spawns locally.
    window.app.model.machines.insert(
        "box".into(),
        hctui::model::Machine {
            name: "box".into(),
            target: "ssh://me@10.0.0.7:2222".into(),
            state: "unreachable".into(),
            ..Default::default()
        },
    );
    let remote_pane = hctui::layout::Pane {
        id: "p-rem".into(),
        terminal: "box/t9".into(),
        size: Default::default(),
        name: String::new(),
    };
    let remote_tab = hctui::workspace::Tab::new("tb-rem", "remote", remote_pane);
    let remote_space =
        hctui::workspace::Space::new("box/sp-rem", "box-app", "/srv/app", Some("box".into()), remote_tab);
    window.app.ws.add_space(remote_space);
    window.app.ws.active = Some("box/sp-rem".into());

    window.app.run_action(hctui::command::Action::new("machine.mosh").with("target", "box"));
    window.until("the mosh terminal runs locally", |w| {
        w.screen().contains("MOSH_OK:--ssh=ssh -p 2222 -- me@10.0.0.7")
    });
    let active_space = window.app.ws.space().expect("a focused space");
    assert!(active_space.machine.is_none(), "mosh tab opens in a local space");
    let active_tab = active_space.tab().expect("a focused tab");
    assert_eq!(active_tab.name, "mosh box");
}

#[test]
fn add_machine_menu_offers_mosh_submenu_with_machines_and_ssh_hosts() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    std::fs::create_dir_all(session.root.join("home/.ssh")).unwrap();
    std::fs::write(session.root.join("home/.ssh/config"), "Host vps\nHost edge\n").unwrap();

    let mut window = Window::open(&session);
    window.app.ssh_config = Some(session.root.join("home/.ssh/config"));
    window.app.model.machines.insert(
        "vps".into(),
        hctui::model::Machine { name: "vps".into(), target: "vps".into(), state: "connected".into(), ..Default::default() },
    );
    window.app.model.machines.insert(
        "tunnel".into(),
        hctui::model::Machine {
            name: "tunnel".into(),
            target: "sh -c".into(),
            via: true,
            state: "connected".into(),
            ..Default::default()
        },
    );
    window.until("the space", |w| w.screen().contains("x"));
    window.mouse(MouseEventKind::Down(MouseButton::Right), 3, 33);
    let add_idx = window
        .app
        .menu
        .as_ref()
        .expect("the window's menu")
        .items
        .iter()
        .position(|(_, a)| a.name == "__machine.add_menu")
        .expect("Add machine row in context menu");
    window.draw();
    let add = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::Menu(add_idx))
        .map(|(_, r)| *r)
        .expect("the add-machine menu row");
    window.mouse(MouseEventKind::Down(MouseButton::Left), add.x + 1, add.y);
    let menu = window.app.menu.as_ref().expect("the add-machine menu");
    let mosh_idx = menu
        .items
        .iter()
        .position(|(_, a)| a.name == "__machine.mosh_menu")
        .expect("Connect via mosh row is offered");
    window.draw();
    let row = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::Menu(mosh_idx))
        .map(|(_, r)| *r)
        .expect("the mosh menu row is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), row.x + 1, row.y);

    let mosh_menu = window.app.menu.as_ref().expect("the mosh submenu");
    assert_eq!(mosh_menu.title, "Mosh to a machine");
    let targets: Vec<&str> = mosh_menu.items.iter().filter_map(|(_, a)| a.str("target")).collect();
    assert_eq!(targets, ["vps", "edge"], "deduplicated SSH machines + ssh config hosts, excluding --via");
    assert!(mosh_menu.items.iter().any(|(_, a)| a.name == "__machine.mosh_ask"), "typed target option stays last");
}

#[test]
fn settings_machines_sheet_offers_mosh_button() {
    use std::os::unix::fs::PermissionsExt;

    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let fake_mosh = session.root.join("fake-mosh");
    std::fs::write(&fake_mosh, "#!/bin/sh\nprintf 'SETTINGS_MOSH:%s\\n' \"$*\"\nsleep 60\n").unwrap();
    std::fs::set_permissions(&fake_mosh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut window = Window::open(&session);
    window.app.mosh_bin = Some(fake_mosh.to_str().unwrap().into());
    window.until("the space", |w| w.screen().contains("x"));
    window.app.model.machines.insert(
        "box".into(),
        hctui::model::Machine { name: "box".into(), target: "me@box.lan".into(), state: "connected".into(), ..Default::default() },
    );
    window.app.run_action(hctui::command::Action::new("app.settings").with("section", "machines"));
    window.draw();

    let pill = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::MachineMosh("box".into()))
        .map(|(_, r)| *r)
        .expect("the settings sheet draws a mosh pill for SSH machines");
    window.mouse(MouseEventKind::Down(MouseButton::Left), pill.x + 1, pill.y);
    assert!(!window.app.settings_open, "clicking mosh closes settings");
    window.until("mosh opens from settings", |w| w.screen().contains("SETTINGS_MOSH:-- me@box.lan"));
}

#[test]
fn bloated_document_with_duplicates_and_dead_spaces_heals_without_1mib_error() {
    let session = Session::new();
    let live = session.run_showing(&["sh", "-c", &marker("live-one")], "live-one");
    let folder = session.root.join("home").to_str().unwrap().to_string();

    // Seed a ~200 KiB corrupted document with repeated duplicate spaces and
    // dead spaces, mimicking what the old `save_document` bug produced before
    // crossing herdr-core's 1 MiB JSON limit.
    let mut spaces = Vec::new();
    for i in 0..200 {
        spaces.push(json!({
            "id": "sp1",
            "name": "dup",
            "folder": folder,
            "extra_pad": "x".repeat(400),
            "tabs": [{"id": "tb1", "name": "live", "root": {"id": "p1", "type": "block", "content": {"terminal": live}}}]
        }));
        spaces.push(json!({
            "id": format!("dead-{i}"),
            "name": format!("dead-{i}"),
            "folder": folder,
            "extra_pad": "y".repeat(400),
            "tabs": [{"id": format!("dtb-{i}"), "name": "", "root": {"id": format!("dp-{i}"), "type": "block", "content": {"terminal": format!("t9{i}")}}}]
        }));
    }
    let seeded = json!({"spaces": spaces});
    let seeded_size = serde_json::to_vec(&seeded).unwrap().len();
    assert!(seeded_size > 150_000, "seeded document should be bloated: {seeded_size}");
    session.rpc("doc.set", json!({"name": "herdr-app", "version": 0, "value": seeded}));

    let mut window = Window::open(&session);
    window.until("live pane shown", |w| w.screen().contains("live-one"));
    // Wait for the healed document to land in herdr-core.
    window.until("document heals to one clean space", |_| {
        let doc = session.document()["value"].clone();
        doc["spaces"].as_array().map(Vec::len) == Some(1)
    });
    let healed = session.document()["value"].clone();
    let healed_size = serde_json::to_vec(&healed).unwrap().len();
    assert!(healed_size < 2048, "healed document is compact: {healed_size} bytes");
    assert!(
        window.app.notice.as_deref().is_none_or(|n| !n.contains("did not save")),
        "no save error notice: {:?}",
        window.app.notice
    );
}

#[test]
fn closing_a_space_and_moving_spaces_updates_the_shared_document() {
    let session = Session::new();
    let one = session.root.join("home").join("one");
    let two = session.root.join("home").join("two");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    session.run_showing(&["--cwd", one.to_str().unwrap(), "sh", "-c", &marker("one-screen")], "one-screen");
    session.run_showing(&["--cwd", two.to_str().unwrap(), "sh", "-c", &marker("two-screen")], "two-screen");

    let mut window = Window::open(&session);
    window.until("both spaces", |w| w.app.ws.spaces.len() == 2);
    let sp0 = window.app.ws.spaces[0].id.clone();
    let sp1 = window.app.ws.spaces[1].id.clone();

    // Move second space to index 1 and confirm the shared document records the new order.
    window.app.run_action(hctui::command::Action::new("space.move").with("id", sp1.clone()).with("index", 1));
    window.until("reordered spaces saved", |_| {
        let doc = session.document()["value"].clone();
        doc["spaces"][0]["id"].as_str() == Some(sp1.as_str())
    });

    // Close the first space and confirm it is actually removed from the shared document.
    window.app.run_action(hctui::command::Action::new("space.close").with("id", sp1.clone()).with("confirmed", true));
    window.until("closed space removed from shared doc", |_| {
        let doc = session.document()["value"].clone();
        let spaces = doc["spaces"].as_array();
        spaces.map(Vec::len) == Some(1) && spaces.unwrap()[0]["id"].as_str() == Some(sp0.as_str())
    });
}

#[test]
fn split_down_go_resize_swap_rename_and_new_space_tab_name_work_together() {
    let session = Session::new();
    let dir = session.root.join("home").join("combo");
    std::fs::create_dir_all(&dir).unwrap();
    session.run_showing(&["--cwd", dir.to_str().unwrap(), "sh", "-c", &marker("top-left")], "top-left");

    let mut window = Window::open(&session);
    window.until("initial pane", |w| w.screen().contains("top-left"));

    // Split right, then split down on the right pane (2D grid).
    window.app.run_action(
        hctui::command::Action::new("pane.split")
            .with("direction", "right")
            .with("argv", json!(["sh", "-c", &marker("top-right")])),
    );
    window.until("top-right pane", |w| w.screen().contains("top-right"));
    window.app.run_action(
        hctui::command::Action::new("pane.split")
            .with("direction", "down")
            .with("argv", json!(["sh", "-c", &marker("bot-right")])),
    );
    window.until("bot-right pane", |w| w.screen().contains("bot-right"));
    assert_eq!(window.app.tab().unwrap().root.panes().len(), 3);

    // Navigate up -> top-right, left -> top-left, resize right, swap right.
    let bot_right = window.app.ws.focused().unwrap().id.clone();
    window.app.run_action(hctui::command::Action::new("pane.go").with("direction", "up"));
    let top_right = window.app.ws.focused().unwrap().id.clone();
    assert_ne!(top_right, bot_right);
    window.app.run_action(hctui::command::Action::new("pane.go").with("direction", "left"));
    let top_left = window.app.ws.focused().unwrap().id.clone();
    assert_ne!(top_left, top_right);
    window.app.run_action(hctui::command::Action::new("pane.rename").with("pane", top_left.clone()).with("name", "editor"));
    window.draw();
    assert!(window.screen().contains("editor"), "pane rename draws in header");

    let before_term = window.app.ws.pane_of_id(&top_left).unwrap().terminal.clone();
    window.app.run_action(hctui::command::Action::new("pane.swap").with("pane", top_left.clone()).with("direction", "right"));
    assert_ne!(window.app.ws.pane_of_id(&top_left).unwrap().terminal, before_term, "swap traded terminals");

    // space.new with explicit `tab` name names the first tab.
    window.app.run_action(
        hctui::command::Action::new("space.new")
            .with("folder", dir.to_str().unwrap())
            .with("name", "second-space")
            .with("tab", "build-tab")
            .with("argv", json!(["sh", "-c", &marker("in-second")])),
    );
    window.until("second space with named tab", |w| w.screen().contains("in-second"));
    assert_eq!(window.app.tab().unwrap().name, "build-tab");
}

#[test]
fn settled_tab_hides_from_tab_bar_and_blocked_agent_brings_it_back() {
    let session = Session::new();
    session.run_showing(&["--name", "stay", "sh", "-c", &marker("stay-here")], "stay-here");
    let delayed_block = "printf '\\033]7501;state=working:app=claude\\033\\\\working\\n'; sleep 2; printf '\\033]7501;state=blocked:app=claude\\033\\\\'; cat";
    let agent = session.run(&["--name", "watch-me", "sh", "-c", delayed_block]);
    common::wait_until("agent working", || session.json(&["get", &agent])["status"]["state"] == "working");

    let mut window = Window::open(&session);
    window.until("two tabs", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));
    let agent_tab = window
        .app
        .ws
        .space()
        .unwrap()
        .tabs
        .iter()
        .find(|t| t.addresses().contains(&agent))
        .unwrap()
        .id
        .clone();
    window.app.run_action(hctui::command::Action::new("tab.settle").with("id", agent_tab.clone()));
    window.draw();
    assert!(window.app.ws.tab(&agent_tab).unwrap().settled.is_some());
    assert!(
        !window.app.hits.iter().any(|(h, _)| *h == hctui::app::Hit::Tab(agent_tab.clone())),
        "settled non-active tab is hidden from tab bar"
    );

    // When the agent transitions to blocked, the tab automatically unsettles and raises a toast.
    window.until("blocked agent unsettles tab", |w| w.app.ws.tab(&agent_tab).unwrap().settled.is_none());
    assert!(window.app.toast.as_ref().is_some_and(|t| t.blocked && t.address == agent));
}

#[test]
fn park_keep_right_and_peek_scroll_work_end_to_end() {
    let session = Session::new();
    let one = session.run_showing(&["--name", "one", "sh", "-c", &marker("base-one")], "base-one");
    let two = session.run_showing(&["--name", "two", "sh", "-c", "seq 1 120; cat"], "120");

    let mut window = Window::open(&session);
    window.until("two tabs", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));

    // Park `two`: pane goes away, terminal stays live in the core.
    window.app.run_action(hctui::command::Action::new("terminal.park").with("terminal", two.clone()));
    window.until("parked pane gone", |w| w.app.ws.pane_of(&two).is_none());
    session.wait_live(&two);

    // Peek `two` and scroll up with the mouse wheel inside the peek overlay.
    window.app.run_action(hctui::command::Action::new("terminal.peek").with("terminal", two.clone()));
    window.until("peek stream loaded", |w| w.app.views.get(&two).is_some_and(|v| v.screen.scroll_metrics().0 > 10));
    window.draw();
    let peek_area = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == hctui::app::Hit::Pane(String::new()))
        .map(|(_, r)| *r)
        .expect("peek pane hit area");
    window.mouse(MouseEventKind::ScrollUp, peek_area.x + 2, peek_area.y + 2);
    assert!(window.app.views[&two].offset > 0, "mouse wheel scrolls history inside peek overlay");

    // Keep `two` beside `one` (`place: right`) -> 2 panes in one tab.
    window.app.run_action(hctui::command::Action::new("terminal.keep").with("terminal", two.clone()).with("place", "right"));
    window.draw();
    assert!(window.app.peek.is_none());
    let tab = window.app.tab().expect("active tab");
    assert_eq!(tab.root.panes().len(), 2, "kept terminal split right beside focused pane");
    assert!(tab.addresses().contains(&one) && tab.addresses().contains(&two));
}

#[test]
fn ctrl_e_ctrl_t_and_shift_tab_pass_through_to_terminal_program() {
    let session = Session::new();
    // Echo received bytes in hex so we can verify exact byte sequences arrived.
    let addr = session.run(&["sh", "-c", "stty raw -echo; printf 'READY\\n'; od -An -tx1 -N5; sleep 60"]);
    session.wait_text(&addr, "READY");

    let mut window = Window::open(&session);
    window.until("pane ready", |w| w.app.views.get(&addr).is_some_and(|v| v.channel.is_some()));

    // ctrl+e (0x05), ctrl+t (0x14), Shift+Tab (ESC [ Z = 1b 5b 5a) -> 5 bytes total.
    window.press(KeyCode::Char('e'), CTRL);
    window.press(KeyCode::Char('t'), CTRL);
    window.press(KeyCode::BackTab, KeyModifiers::SHIFT);

    common::wait_until("all 5 bytes received", || {
        let txt = session.text(&addr);
        txt.contains("05") && txt.contains("14") && txt.contains("1b") && txt.contains("5b") && txt.contains("5a")
    });
}

#[test]
fn scrollback_search_and_saved_view_state_persist_across_reopen() {
    let session = Session::new();
    let addr = session.run_showing(
        &["sh", "-c", "printf 'ancient_needle\\n'; seq 1 80; printf 'recent_needle\\n'; cat"],
        "recent_needle",
    );

    let mut window = Window::open(&session);
    window.until("output rendered", |w| w.screen().contains("recent_needle"));

    // Search while viewport is at bottom: finds BOTH scrollback and live screen matches.
    chord(&mut window, 'f', SHIFT_CTRL);
    window.type_text("needle");
    let (_, find) = window.app.find.as_ref().expect("find bar open");
    assert_eq!(find.matches.len(), 2, "found scrollback + live match: {:?}", find.matches);
    assert!(find.matches[0].line < 0, "first match is in scrollback");
    // Enter advances to match #2, Shift+Enter returns to match #1.
    window.press(KeyCode::Enter, NONE);
    assert_eq!(window.app.find.as_ref().unwrap().1.at, 1);
    window.press(KeyCode::Enter, KeyModifiers::SHIFT);
    assert_eq!(window.app.find.as_ref().unwrap().1.at, 0);
    window.press(KeyCode::Esc, NONE);

    // Customize view state and save, then reopen a fresh Window on the same session.
    window.app.theme = "moss".into();
    window.app.sidebar_width = 44;
    window.app.agents_sort = hctui::agents::Sort::Grouped;
    window.app.save();
    drop(window);

    let reopened = Window::open(&session);
    assert_eq!(reopened.app.theme, "moss");
    assert_eq!(reopened.app.sidebar_width, 44);
    assert_eq!(reopened.app.agents_sort, hctui::agents::Sort::Grouped);
    assert_eq!(reopened.app.focused_address().as_deref(), Some(addr.as_str()));
}

#[test]
fn mosh_supports_split_right_extra_args_and_remote_command() {
    use std::os::unix::fs::PermissionsExt;

    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("left-pane")], "left-pane");
    let fake_mosh = session.root.join("fake-mosh-split");
    std::fs::write(&fake_mosh, "#!/bin/sh\nprintf 'MOSH_SPLIT:%s\\n' \"$*\"\nsleep 60\n").unwrap();
    std::fs::set_permissions(&fake_mosh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut window = Window::open(&session);
    window.resize(200, 34);
    window.app.mosh_bin = Some(fake_mosh.to_str().unwrap().into());
    window.until("left pane", |w| w.screen().contains("left-pane"));

    window.app.run_action(
        hctui::command::Action::new("machine.mosh")
            .with("target", "me@10.0.0.9:2222")
            .with("place", "right")
            .with("args", "--predict=never")
            .with("argv", json!(["tmux", "attach"])),
    );
    window.until("mosh split rendered", |w| {
        w.screen().contains("MOSH_SPLIT:--ssh=ssh -p 2222 --predict=never -- me@10.0.0.9 tmux attach")
    });
    assert_eq!(window.app.tab().unwrap().root.panes().len(), 2, "mosh split beside focused local pane");
}
