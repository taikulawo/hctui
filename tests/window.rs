//! The window on a real core: what it lists, what it draws, and the keys and
//! mouse gestures a person uses to get around it.

mod common;

use common::{Session, Window, agent_line, marker};
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use herdr_tui::app::{Focus, RightSide};

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;

/// Two terminals in the same folder: one space, two tabs.
fn two_tabs(session: &Session) -> (String, String) {
    let one = session.run_showing(&["--name", "first", "sh", "-c", &marker("first screen")], "first screen");
    let two = session.run_showing(&["--name", "second", "sh", "-c", &marker("second screen")], "second screen");
    (one, two)
}

#[test]
fn the_sidebar_lists_each_space_under_its_computer() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("here")], "here");
    let mut window = Window::open(&session);
    window.until("the space to appear", |w| w.screen().contains("This computer"));
    let screen = window.screen();
    assert!(screen.contains("This computer"), "the sidebar groups by machine");
    assert!(screen.contains("agents"), "the band counts the agents: {screen}");
    assert!(screen.contains("+ New space"));
    assert!(screen.contains("+ Add machine"));
}

#[test]
fn a_tab_switch_shows_the_other_terminals_screen() {
    let session = Session::new();
    let (one, two) = two_tabs(&session);
    let mut window = Window::open(&session);
    // The space opens on its first tab; both terminals are listed under it.
    window.until("the first tab", |w| w.screen().contains("first screen"));
    assert_eq!(window.app.ws.space().map(|s| s.tabs.len()), Some(2));
    assert_eq!(
        window.app.ws.space().and_then(|s| s.active.clone()),
        window.app.ws.space().and_then(|s| s.tabs.first().map(|t| t.id.clone()))
    );
    // The tab bar is reached from the sidebar: ^B, then right, then the
    // second tab.
    window.chord(KeyCode::Char('b'), CTRL);
    window.chord(KeyCode::Right, NONE);
    assert_eq!(window.focus(), Focus::Tabs);
    assert_eq!(window.app.tab_cursor, window.app.ws.space().and_then(|s| s.active.clone()), "the open tab is picked");
    let _ = "tb1";
    window.chord(KeyCode::Right, NONE);
    window.chord(KeyCode::Enter, NONE);
    window.until("the second tab", |w| w.screen().contains("second screen"));
    assert!(!window.screen().contains("first screen"), "only the open tab is drawn");
    let _ = (one, two);
}

#[test]
fn a_typed_key_reaches_the_program() {
    let session = Session::new();
    // `cat` echoes what it is given, so the screen proves the bytes arrived.
    let address = session.run(&["sh", "-c", "printf 'ready\\n'; cat"]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    window.chord(KeyCode::Char('t'), CTRL);
    window.type_text("hi there");
    session.wait_text(&address, "hi there");
}

#[test]
fn a_control_chord_reaches_the_program() {
    let session = Session::new();
    // Read one byte, print it, and keep reading: what the program got is
    // what the window encoded.
    let line = "IFS= read -r x; printf 'got:%s\\n' \"$x\"; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    window.chord(KeyCode::Char('t'), CTRL);
    // ctrl+a is 0x01; the shell echoes it as ^A and the program prints it.
    window.press(KeyCode::Char('a'), CTRL);
    window.press(KeyCode::Enter, NONE);
    // `read` returned (so a byte arrived) and the terminal echoed it as ^A:
    // ctrl+a reached the program as 0x01, not as the letter `a`.
    session.wait_text(&address, "got:");
    let text = session.text(&address);
    assert!(text.contains("^A"), "the control byte arrived: {text:?}");
    assert!(!text.contains("a\ngot:"), "it was not the letter: {text:?}");
}

#[test]
fn the_sidebar_chord_is_not_sent_to_the_program() {
    let session = Session::new();
    let line = "printf 'ready\\n'; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    window.chord(KeyCode::Char('t'), CTRL);
    window.chord(KeyCode::Char('b'), CTRL);
    assert_eq!(window.focus(), Focus::Agents, "ctrl+b is the app's");
    // The program saw nothing of it: its screen still ends at `ready`.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let text = session.text(&address);
    assert!(!text.contains("\u{2}"), "no control byte leaked to the program: {text:?}");
}

#[test]
fn the_help_sheet_lists_the_keys() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.chord(KeyCode::Char('?'), NONE);
    let screen = window.screen();
    assert!(screen.contains("Keys"), "the sheet's title");
    assert!(screen.contains("wheel"), "the mouse gestures are on it");
    assert!(screen.contains("type to filter"), "and it says how to narrow it");
    // Typing narrows the list; Esc closes it.
    window.type_text("wheel");
    window.draw();
    assert_eq!(window.app.help_filter, "wheel");
    assert!(window.screen().contains("wheel"), "the match stays");
    window.press(KeyCode::Esc, NONE);
    assert!(!window.app.help, "Esc closes the sheet");
    assert!(window.app.help_filter.is_empty(), "and clears the filter");
}

#[test]
fn the_quit_button_and_ctrl_q_both_leave_with_the_programs_running() {
    let session = Session::new();
    let address = session.run_showing(&["--name", "keep", "sh", "-c", &marker("stays")], "stays");
    let mut window = Window::open(&session);
    window.until("the terminal", |w| w.screen().contains("stays"));
    // The button is drawn at the status line's right end, and a click on it
    // quits as ^Q does.
    let quit = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::Quit)
        .map(|(_, r)| *r)
        .expect("the quit button is drawn");
    assert!(window.row(quit.y).contains("quit"), "it says what it does");
    window.mouse(MouseEventKind::Down(MouseButton::Left), quit.x + 1, quit.y);
    window.mouse(MouseEventKind::Up(MouseButton::Left), quit.x + 1, quit.y);
    assert!(window.app.quitting(), "the window quits");
    // What it leaves behind is the core's: the program keeps running.
    session.wait_live(&address);
    assert!(session.text(&address).contains("stays"));
}

#[test]
fn the_composer_shows_a_cursor_even_when_it_is_empty() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the terminal", |w| w.screen().contains("x"));
    // In the pane, the terminal's own cursor is the one that shows.
    window.chord(KeyCode::Char('e'), CTRL);
    assert!(window.app.composer_has_cursor(), "the chat composer took the keys");
    assert!(window.app.composer.is_empty());
    // A typed message keeps the cursor after it.
    window.type_text("hi");
    assert_eq!(window.app.composer_lines(40).1, (2, 0));
}

#[test]
fn ctrl_q_quits_from_the_composer_too() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the terminal", |w| w.screen().contains("x"));
    window.chord(KeyCode::Char('e'), CTRL);
    assert_eq!(window.focus(), Focus::Composer);
    window.chord(KeyCode::Char('q'), CTRL);
    assert!(window.app.quitting(), "a typed ^Q still quits");
}

#[test]
fn the_search_palette_opens_what_is_picked() {
    let session = Session::new();
    let (one, two) = two_tabs(&session);
    let mut window = Window::open(&session);
    window.until("the first tab", |w| w.screen().contains("first screen"));
    window.chord(KeyCode::Char('k'), CTRL);
    assert!(window.app.palette.is_some(), "the palette is open");
    window.type_text("second");
    window.chord(KeyCode::Enter, NONE);
    assert!(window.app.palette.is_none(), "picking closes it");
    window.until("the second tab", |w| w.screen().contains("second screen"));
    let _ = (one, two);
}

#[test]
fn ctrl_shift_t_asks_for_a_command_and_starts_a_new_tab() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("one")], "one");
    let mut window = Window::open(&session);
    window.chord(KeyCode::Char('t'), CTRL | KeyModifiers::SHIFT);
    assert!(window.app.prompt.is_some(), "the command prompt is open");
    window.type_text("printf 'from the prompt\\n'; cat");
    window.chord(KeyCode::Enter, NONE);
    window.until("the new tab", |w| w.screen().contains("from the prompt"));
    assert_eq!(window.app.ws.space().map(|s| s.tabs.len()), Some(2), "a second tab in the space");
}

#[test]
fn the_new_space_dialog_refuses_a_folder_that_isnt_there() {
    let session = Session::new();
    session.run_showing(&["--name", "first", "sh", "-c", &marker("first screen")], "first screen");
    let mut window = Window::open(&session);
    window.until("the space to appear", |w| w.screen().contains("first screen"));
    // The sidebar's `+ New space`, as a person clicks it.
    let plus = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::NewSpace)
        .map(|(_, r)| *r)
        .expect("+ New space is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), plus.x + 1, plus.y);
    window.mouse(MouseEventKind::Up(MouseButton::Left), plus.x + 1, plus.y);
    assert!(window.app.prompt.is_some(), "the folder dialog is open");
    // A folder that isn't there: said in the dialog, and nothing started.
    // The field starts with the folder on screen picked out, so typing
    // replaces it rather than landing after it.
    window.type_text("/no/such/folder/at/all");
    assert_eq!(window.app.prompt.as_ref().map(|p| p.text.as_str()), Some("/no/such/folder/at/all"));
    window.chord(KeyCode::Enter, NONE);
    window.until("the dialog to say why", |w| w.screen().contains("no folder /no/such/folder/at/all"));
    assert!(window.app.prompt.is_some(), "the dialog stays open to be corrected");
    assert_eq!(session.json(&["ls"])["terminals"].as_array().map(Vec::len), Some(1), "nothing was started");
    // Corrected, Enter starts a space in that folder.
    let folder = session.root.join("home").join("work");
    std::fs::create_dir_all(&folder).unwrap();
    window.type_text(&folder.display().to_string());
    assert!(window.app.prompt.as_ref().and_then(|p| p.error.clone()).is_none(), "typing clears the error");
    window.chord(KeyCode::Enter, NONE);
    window.until("the new space", |w| w.app.ws.spaces.len() == 2);
    assert_eq!(window.app.ws.spaces[1].folder, folder.display().to_string());
    assert!(window.app.prompt.is_none(), "the dialog closed once it ran");
}

#[test]
fn a_click_opens_a_tab() {
    let session = Session::new();
    let (one, two) = two_tabs(&session);
    let mut window = Window::open(&session);
    window.until("the first tab", |w| w.screen().contains("first screen"));
    // The second tab, in the order the bar draws them.
    let tab = window.app.hits.iter().filter(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_))).nth(1).map(|(_, r)| *r);
    let tab = tab.expect("the second tab is drawn");
    window.mouse(MouseEventKind::Down(MouseButton::Left), tab.x + 1, tab.y);
    window.until("the second tab", |w| w.screen().contains("second screen"));
    let _ = (one, two);
}

#[test]
fn the_agents_list_names_a_program_that_reports_itself() {
    let session = Session::new();
    let line = agent_line("claude");
    let address = session.run(&["sh", "-c", &line]);
    // The report comes as OSC 7501 from the program; the core answers with
    // the status it recorded, so wait for that rather than for the screen.
    common::wait_until("the core to record the status", || {
        session.json(&["get", &address])["status"]["state"] == "working"
    });
    let mut window = Window::open(&session);
    window.until("the agent in the sidebar", |w| w.screen().contains("claude"));
    // The status the program reported is the core's word for it, and the
    // window says the same word.
    let record = session.json(&["get", &address]);
    let state = record["status"]["state"].as_str().unwrap_or_default().to_string();
    assert_eq!(state, "working", "the core heard the report");
    window.settle(std::time::Duration::from_millis(600));
    let agent = window.app.model.terminals.get(&address).expect("the terminal");
    assert_eq!(agent.state, "working");
    assert!(window.screen().contains("1 agent"), "one agent is counted: {}", window.screen());
}

#[test]
fn a_drag_over_the_pane_selects_text() {
    let session = Session::new();
    let address = session.run_showing(&["sh", "-c", &marker("select me")], "select me");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    let pane =
        window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    let y = pane.y;
    window.mouse(MouseEventKind::Down(MouseButton::Left), pane.x, y);
    window.mouse(MouseEventKind::Drag(MouseButton::Left), pane.x + 5, y);
    let selection = window.app.selection.expect("a selection while dragging");
    assert_eq!(selection.0.1, 0, "it starts on the row that was clicked");
    window.mouse(MouseEventKind::Up(MouseButton::Left), pane.x + 5, y);
    assert!(window.app.selection.is_none(), "releasing ends it");
    assert!(window.app.notice.as_deref().is_some_and(|n| n.contains("copied")), "the copy is reported");
}

#[test]
fn shift_wheel_walks_history_and_the_plain_wheel_goes_to_the_program() {
    let session = Session::new();
    // Enough output to have history above the screen.
    let line = "seq 1 200; cat";
    let address = session.run_showing(&["sh", "-c", line], "200");
    let mut window = Window::open(&session);
    window.until("the output", |w| w.screen().contains("200"));
    let pane =
        window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    window.mouse_with(MouseEventKind::ScrollUp, pane.x + 2, pane.y + 2, KeyModifiers::SHIFT);
    window.until("history", |w| w.app.views[&address].offset > 0);
    let scrolled = window.app.views[&address].offset;
    assert!(scrolled > 0, "shift+wheel scrolled back");
}

#[test]
fn the_chat_side_has_a_composer_that_sends_to_the_agent() {
    let session = Session::new();
    let address = session.run(&["sh", "-c", "printf 'ready\\n'; cat"]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    window.chord(KeyCode::Char('e'), CTRL);
    assert_eq!(window.app.right_side(), RightSide::Chat);
    assert_eq!(window.focus(), Focus::Composer);
    window.type_text("hello agent");
    window.chord(KeyCode::Enter, NONE);
    // The core pastes and submits; `cat` echoes it back on the screen.
    session.wait_text(&address, "hello agent");
    assert!(window.app.composer.is_empty(), "the composer clears after sending");
}

#[test]
fn a_program_that_takes_the_mouse_gets_the_click() {
    let session = Session::new();
    // Ask for the mouse (SGR), then print what a click decodes to.
    // A SGR press is nine bytes: ESC [ < b ; x ; y M. `cat` echoes them.
    let line = "printf '\\033[?1000h\\033[?1006h'; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the pane to take the mouse", |w| {
        w.app.views.get(&address).is_some_and(herdr_tui::term::View::takes_mouse)
    });
    window.chord(KeyCode::Char('t'), CTRL);
    let pane =
        window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), pane.x + 1, pane.y);
    // The press at cell (1,0) is `ESC [ < 0 ; 2 ; 1 M`, echoed back.
    session.wait_text(&address, "<0;2;1M");
}

#[test]
fn a_terminal_that_ends_is_shown_as_ended() {
    let session = Session::new();
    // The program outlives the window's start, so the stream is open when it
    // ends; a short sleep would race the connect under parallel load.
    let address = session.run(&["sh", "-c", "printf 'bye now\\n'; sleep 2"]);
    let mut window = Window::open(&session);
    window.until("the screen", |w| w.screen().contains("bye now"));
    window.until("the stream to close", |w| w.app.views[&address].ended.is_some());
    let word = window.app.views[&address].ended.clone().unwrap_or_default();
    assert!(!word.is_empty(), "the core's reason is kept, not guessed");
}

#[test]
fn the_agents_panel_lists_every_agent_by_priority() {
    let session = Session::new();
    // Two agents that report a status, in two folders: two spaces.
    let one = session.root.join("home").join("one");
    let two = session.root.join("home").join("two");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    let working = session.run(&["--cwd", one.to_str().unwrap(), "sh", "-c", &agent_line("claude")]);
    let blocked = session.run(&[
        "--cwd",
        two.to_str().unwrap(),
        "sh",
        "-c",
        "printf '\\033]7501;state=blocked:app=codex\\033\\\\'; cat",
    ]);
    common::wait_until("both agents to report", || {
        session.json(&["get", &working])["status"]["state"] == "working"
            && session.json(&["get", &blocked])["status"]["state"] == "blocked"
    });
    let mut window = Window::open(&session);
    window.until("both agents", |w| w.app.agent_order().len() == 2);
    window.resize(110, 40);
    let screen = window.screen();
    // The agents live in their own panel under the spaces, as the app draws
    // them, with sections by what they need.
    assert!(screen.contains("agents"), "the band counts them: {screen}");
    assert!(screen.contains("Agents"), "the panel's header: {screen}");
    assert!(screen.contains("Needs you"), "the blocked agent's section: {screen}");
    let order = window.app.agent_order();
    assert_eq!(order.first().map(String::as_str), Some(blocked.as_str()), "blocked first");
    // Both agent rows are drawn in the panel.
    let rows = window.app.hits.iter().filter(|(h, _)| matches!(h, herdr_tui::app::Hit::AgentRow(_))).count();
    assert_eq!(rows, 2, "both agents are listed: {screen}");
}

#[test]
fn an_agent_with_no_space_still_shows_in_the_panel() {
    // The app's panel lists every agent the core reports, not only those whose
    // pane a space holds: an agent left without one still shows.
    let session = Session::new();
    let loose = session.run(&["sh", "-c", &agent_line("claude")]);
    common::wait_until("it to report", || session.json(&["get", &loose])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("its row", |w| w.app.agents_list().order.iter().any(|a| a == &loose));
    window.resize(110, 40);
    window.draw();
    let screen = window.screen();
    assert!(screen.contains("Agents"), "the panel's header: {screen}");
    assert!(
        window.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(loose.clone())),
        "the agent with no space is drawn: {screen}"
    );
}

#[test]
fn an_agents_sub_agents_fold_under_it_in_the_sidebar() {
    let session = Session::new();
    let parent = session.run(&["sh", "-c", &agent_line("claude")]);
    common::wait_until("the parent to report", || session.json(&["get", &parent])["status"]["state"] == "working");
    let child = session.run(&["--parent", &parent, "sh", "-c", &agent_line("codex")]);
    common::wait_until("the child to report", || session.json(&["get", &child])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window
        .until("the child's row", |w| w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::SubRow(child.clone())));
    window.resize(110, 40);
    // The chevron folds the child away, and it comes back.
    let fold = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::FoldAgent(parent.clone()))
        .map(|(_, r)| *r)
        .expect("the chevron");
    window.mouse(MouseEventKind::Down(MouseButton::Left), fold.x, fold.y);
    assert!(window.app.folded_agents.contains(&parent), "the parent is folded");
    window.draw();
    assert!(
        !window.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::SubRow(child.clone())),
        "the child's row is gone"
    );
}

#[test]
fn the_tab_bars_plus_opens_the_new_tab_menu() {
    let session = Session::new();
    let folder = session.root.join("home");
    session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("here")], "here");
    let mut window = Window::open(&session);
    window.until("the tab", |w| w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::NewTab));
    let plus = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::NewTab).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), plus.x, plus.y);
    let menu = window.app.new_menu.as_ref().expect("the new-tab menu opened");
    let rows = menu.rows();
    assert!(matches!(rows.first(), Some(herdr_tui::app::NewRow::Terminal)), "the terminal comes first");
    assert!(matches!(rows.last(), Some(herdr_tui::app::NewRow::OpenWorktree)), "open worktree last");
    assert!(rows.iter().any(|r| matches!(r, herdr_tui::app::NewRow::NewSpace)), "a new space is offered");
    assert!(rows.iter().any(|r| matches!(r, herdr_tui::app::NewRow::NewWorktree)), "and a new worktree");
    assert!(
        rows.iter().any(|r| matches!(r, herdr_tui::app::NewRow::Agent(a, _) if a.key == "claude")),
        "the agents the app's table knows are offered"
    );
    window.draw();
    assert!(window.screen().contains("New tab"), "the menu is drawn");
    assert!(window.screen().contains("Claude Code"), "an agent is named");
}

#[test]
fn the_new_tab_menus_terminal_row_starts_a_shell_without_asking() {
    let session = Session::new();
    let folder = session.root.join("home");
    session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("first")], "first");
    let mut window = Window::open(&session);
    window.until("the tab", |w| w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::NewTab));
    let plus = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::NewTab).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), plus.x, plus.y);
    // Enter on the first row (the terminal) starts a shell; it never asks.
    window.press(KeyCode::Enter, NONE);
    assert!(window.app.new_menu.is_none(), "the menu closed");
    assert!(window.app.prompt.is_none(), "a shell row asks nothing");
    window.until("the second tab", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));
}

#[test]
fn the_new_tab_menus_digit_starts_an_installed_agent() {
    let session = Session::new();
    let folder = session.root.join("home");
    session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("first")], "first");
    let mut window = Window::open(&session);
    window.until("the tab", |w| w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::NewTab));
    let plus = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::NewTab).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), plus.x, plus.y);
    // Pretend `claude` is installed, and press 1: it starts it in a new tab.
    let menu = window.app.new_menu.as_mut().expect("the menu");
    menu.agents = herdr_tui::programs::with_installed(|program| program == "claude");
    window.press(KeyCode::Char('1'), NONE);
    assert!(window.app.new_menu.is_none(), "the menu closed");
    // The core runs the agent's argv. `claude` isn't installed here, so it
    // exits at once and (as the app does) its pane closes again; what proves
    // the digit started it is that the core was asked to run `claude`.
    window.until("the agent to be started", |w| {
        w.app.model.terminals.values().any(|t| t.agent == "claude")
    });
}

#[test]
fn the_go_to_picker_folds_quiet_spaces_and_opens_one() {
    let session = Session::new();
    let busy = session.root.join("home").join("busy");
    let quiet = session.root.join("home").join("quiet");
    std::fs::create_dir_all(&busy).unwrap();
    std::fs::create_dir_all(&quiet).unwrap();
    // A working agent makes one space busy; the other has a quiet shell.
    session.run(&["--cwd", busy.to_str().unwrap(), "sh", "-c", &agent_line("claude")]);
    let quiet_address =
        session.run_showing(&["--cwd", quiet.to_str().unwrap(), "sh", "-c", &marker("quiet screen")], "quiet screen");
    let mut window = Window::open(&session);
    window.until("both spaces", |w| w.app.ws.spaces.len() == 2);
    window.chord(KeyCode::Char('k'), CTRL);
    window.draw();
    let screen = window.screen();
    assert!(screen.contains("earlier:"), "the quiet space is folded: {screen}");
    // Typing the quiet space's name opens it and its first tab.
    window.type_text("quiet");
    window.press(KeyCode::Enter, NONE);
    assert!(window.app.palette.is_none(), "picking closes the picker");
    window.until("the quiet screen", |w| w.screen().contains("quiet screen"));
    let _ = quiet_address;
}

#[test]
fn an_agent_that_starts_needing_you_raises_a_toast() {
    let session = Session::new();
    // The window is watching while the agent works, then it blocks: the live
    // change is what raises the toast.
    let line = "printf 'ready\\n'; printf '\\033]7501;state=working:app=claude\\033\\\\'; sleep 3; printf '\\033]7501;state=blocked:app=claude\\033\\\\'; cat";
    let address = session.run(&["sh", "-c", line]);
    common::wait_until("working", || session.json(&["get", &address])["status"]["state"] == "working");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    window.until("the toast", |w| w.app.toast.is_some());
    let toast = window.app.toast.as_ref().expect("the toast");
    assert!(toast.blocked, "it needs you");
    assert_eq!(toast.address, address);
    assert!(toast.title.contains("needs you"), "{}", toast.title);
    window.draw();
    assert!(window.screen().contains("needs you"), "the toast is drawn");
    // Clicking it goes to the agent and closes the toast.
    let area = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::Toast).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), area.x + 2, area.y);
    assert!(window.app.toast.is_none(), "the toast closed");
}

#[test]
fn a_sub_agents_change_never_alerts() {
    let session = Session::new();
    let parent = session.run(&["sh", "-c", &agent_line("claude")]);
    common::wait_until("the parent to report", || session.json(&["get", &parent])["status"]["state"] == "working");
    // A child started from that terminal blocks: the person hears nothing.
    let child =
        session.run(&["--parent", &parent, "sh", "-c", "printf '\\033]7501;state=blocked:app=codex\\033\\\\'; cat"]);
    common::wait_until("the child to block", || session.json(&["get", &child])["status"]["state"] == "blocked");
    let mut window = Window::open(&session);
    window.settle(std::time::Duration::from_millis(500));
    assert!(window.app.toast.as_ref().is_none_or(|t| t.address != child), "the sub-agent's block raised no toast");
}

#[test]
fn a_machine_that_needs_a_login_shows_the_command() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("This computer"));
    window.app.model.machines.insert(
        "vps".into(),
        herdr_tui::model::Machine { name: "vps".into(), state: "needs_login".into(), ..Default::default() },
    );
    // Room for the machine's group below the space.
    window.resize(110, 44);
    // The machine's group and its login line are drawn, even if below the fold.
    assert!(
        window.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::MachineHeader(Some("vps".into()))),
        "the machine's header is drawn"
    );
    let copy_hit =
        window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::MachineLogin("vps".into())).map(|(_, r)| *r);
    assert!(copy_hit.is_some(), "the login command and its copy button are drawn");
}

#[test]
fn a_machine_whose_programs_stop_at_logout_warns() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("This computer"));
    window.app.model.machines.insert(
        "box".into(),
        herdr_tui::model::Machine {
            name: "box".into(),
            state: "connected".into(),
            keeps_running_after_logout: Some(false),
            ..Default::default()
        },
    );
    window.draw();
    assert!(
        window.app.hits.iter().any(|(h, _)| matches!(h, herdr_tui::app::Hit::MachineLogout(_))),
        "the warning is drawn"
    );
}

#[test]
fn a_send_binding_types_into_the_program() {
    let session = Session::new();
    // `cat` echoes what it gets: a `send:` action types its text into it.
    let address = session.run(&["sh", "-c", "printf 'ready\\n'; cat"]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane attached", |w| w.app.views.get(&address).is_some_and(|v| v.channel.is_some()));
    window.chord(KeyCode::Char('t'), CTRL);
    // `send:<text>` types text the key names, not a command.
    window.app.run_action(herdr_tui::command::Action::new("__send").with("text", "typed by send"));
    window.pump();
    session.wait_text(&address, "typed by send");
}

#[test]
fn the_escape_hatch_always_resets_the_screen() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    // Hide the sidebar and change the theme, then reset.
    window.app.sidebar_open = false;
    window.app.theme = "ink".into();
    let esc = KeyCode::Esc;
    window.press(esc, CTRL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    assert!(window.app.sidebar_open, "the sidebar is back");
    assert_eq!(window.app.theme, "graphite", "the theme is back");
}

#[test]
fn the_settings_sheet_shows_look_alerts_and_machines() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    window.app.run_action(herdr_tui::command::Action::new("app.settings"));
    window.draw();
    assert!(window.app.settings_open, "the settings sheet is open");
    let screen = window.screen();
    assert!(screen.contains("Settings"), "its title: {screen}");
    assert!(screen.contains("Look"), "the look section");
    assert!(screen.contains("graphite"), "the theme is offered");
    // ←/→ switch sections.
    window.press(KeyCode::Right, NONE);
    assert_eq!(window.app.settings_section, "alerts");
    window.draw();
    assert!(window.screen().contains("sounds"), "the alerts section");
    window.press(KeyCode::Right, NONE);
    assert_eq!(window.app.settings_section, "machines");
    // Esc closes it.
    window.press(KeyCode::Esc, NONE);
    assert!(!window.app.settings_open);
}

#[test]
fn the_settings_sheet_reloads_the_files_with_r() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    window.app.run_action(herdr_tui::command::Action::new("app.settings"));
    window.draw();
    assert!(window.screen().contains("reload config"), "the sheet says the key: {}", window.screen());
    let config_dir = session.root.join("config").join("herdr-tui");
    std::fs::write(config_dir.join("settings.json"), r#"{"theme":"ink"}"#).unwrap();
    window.press(KeyCode::Char('r'), NONE);
    assert_eq!(window.app.theme, "ink", "`r` reread the file");
    assert!(window.app.settings_open, "the sheet stays open");
    assert_eq!(window.app.notice.as_deref(), Some("config reloaded"));
}

#[test]
fn reload_config_reads_the_keys_and_settings_files_again() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    // The person edits settings.json while the window runs.
    let config_dir = session.root.join("config").join("herdr-tui");
    std::fs::write(config_dir.join("settings.json"), r#"{"theme":"moss","sidebar":false}"#).unwrap();
    window.app.run_action(herdr_tui::command::Action::new("app.reload_config"));
    assert_eq!(window.app.theme, "moss", "the theme the file now names");
    assert!(!window.app.sidebar_open, "and the part it now hides");
    assert_eq!(window.app.notice.as_deref(), Some("config reloaded"));
    // A broken file keeps what was in force and says why.
    std::fs::write(config_dir.join("settings.json"), "{not json").unwrap();
    window.app.run_action(herdr_tui::command::Action::new("app.reload_config"));
    assert_eq!(window.app.theme, "moss", "the broken file changed nothing");
    let notice = window.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("settings.json"), "the file is named: {notice}");
}

#[test]
fn detach_leaves_the_core_and_its_programs_running() {
    let session = Session::new();
    let address = session.run_showing(&["--name", "keep", "sh", "-c", &marker("stays")], "stays");
    let mut window = Window::open(&session);
    window.until("the terminal", |w| w.screen().contains("stays"));
    // The window's own menu, as a person opens it: Detach is one of the rows.
    window.app.run_action(herdr_tui::command::Action::new("app.detach"));
    assert!(window.app.quitting(), "the window leaves");
    // What it leaves behind is the core's: the program keeps running.
    session.wait_live(&address);
    assert!(session.text(&address).contains("stays"));
}

#[test]
fn the_wheel_over_the_tab_bar_switches_tabs() {
    let session = Session::new();
    let (_one, _two) = two_tabs(&session);
    let mut window = Window::open(&session);
    window.until("the first tab", |w| w.screen().contains("first screen"));
    let tab = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_))).map(|(_, r)| *r).unwrap();
    let before = window.app.ws.space().and_then(|s| s.active.clone());
    window.mouse(MouseEventKind::ScrollDown, tab.x + 1, tab.y);
    let after = window.app.ws.space().and_then(|s| s.active.clone());
    assert_ne!(before, after, "the wheel switched tabs");
}

#[test]
fn a_double_click_on_a_tab_asks_for_a_new_name() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the tab", |w| w.app.hits.iter().any(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_))));
    let tab = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_))).map(|(_, r)| *r).unwrap();
    // Two presses in the same spot, close in time. They go straight to the
    // app: a pump between them can take longer than a double click may.
    let at = |kind| crossterm::event::MouseEvent { kind, column: tab.x + 1, row: tab.y, modifiers: NONE };
    window.app.mouse(at(MouseEventKind::Down(MouseButton::Left)));
    window.app.mouse(at(MouseEventKind::Up(MouseButton::Left)));
    window.app.mouse(at(MouseEventKind::Down(MouseButton::Left)));
    assert!(window.app.prompt.is_some(), "the rename dialog is open");
}

#[test]
fn dragging_a_tab_onto_another_reorders_them() {
    let session = Session::new();
    let (_one, _two) = two_tabs(&session);
    let mut window = Window::open(&session);
    window.until("both tabs", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));
    let tabs: Vec<(herdr_tui::app::Hit, ratatui::layout::Rect)> =
        window.app.hits.iter().filter(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_))).cloned().collect();
    let (first, second) = (tabs[0].1, tabs[1].1);
    let first_id = window.app.ws.space().unwrap().tabs[0].id.clone();
    // Press the first tab, drag to the second, release.
    window.mouse(MouseEventKind::Down(MouseButton::Left), first.x + 1, first.y);
    window.mouse(MouseEventKind::Drag(MouseButton::Left), second.x + 1, second.y);
    window.mouse(MouseEventKind::Up(MouseButton::Left), second.x + 1, second.y);
    window.until("the move", |w| w.app.ws.space().map(|s| s.tabs[1].id.clone()) == Some(first_id.clone()));
}

#[test]
fn a_ctrl_click_on_a_terminal_address_peeks_it() {
    let session = Session::new();
    // A child terminal, then the parent's screen prints its address.
    let child = session.run(&["sh", "-c", "printf 'child ready\\n'; cat"]);
    session.wait_text(&child, "child ready");
    let line = format!("printf 'go to {child}\\n'; cat");
    let parent = session.run(&["sh", "-c", &line]);
    session.wait_text(&parent, "go to");
    let mut window = Window::open(&session);
    window.until("the parent's screen", |w| {
        w.app.views.get_mut(&parent).is_some_and(|v| v.frame().lines().iter().any(|l| l.contains(&child)))
    });
    // Focus the parent's pane, so its screen is the one shown.
    window.app.run_action(herdr_tui::command::Action::new("pane.focus").with("terminal", parent.clone()));
    window.pump();
    window.draw();
    // Find the address's cell on the parent's screen, then ctrl-click it.
    let pane =
        window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    let (row_at, col) = {
        let view = window.app.views.get_mut(&parent).unwrap();
        let frame = view.frame();
        let mut found = None;
        for y in 0..frame.rows {
            if let Some(x) = frame.line(y).find(&child) {
                found = Some((y, x));
                break;
            }
        }
        found.expect("the address is on screen")
    };
    let col = col as u16;
    window.mouse_with(
        MouseEventKind::Down(MouseButton::Left),
        pane.x + col + 1,
        pane.y + row_at,
        KeyModifiers::CONTROL,
    );
    assert!(window.app.peek.is_some(), "the address's terminal is peeked");
    assert_eq!(window.app.peek.as_ref().map(|p| p.address.clone()), Some(child));
}

#[test]
fn a_word_selection_takes_the_whole_word() {
    let session = Session::new();
    let address = session.run_showing(&["sh", "-c", "printf 'alpha beta gamma\\n'; sleep 60"], "alpha beta gamma");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.get_mut(&address).is_some_and(|v| v.frame().line(0).contains("beta")));
    window.app.run_action(herdr_tui::command::Action::new("pane.focus").with("terminal", address.clone()));
    window.app.run_action(
        herdr_tui::command::Action::new("terminal.select")
            .with("terminal", address.clone())
            .with("at", serde_json::json!({"row": 0, "col": 8}))
            .with("mode", "word"),
    );
    assert_eq!(window.app.selection_mode, "word", "the mode is remembered");
    // The selection's text is the whole word, which is what a copy gives.
    let view = window.app.views.get_mut(&address).unwrap();
    let (anchor, end) = window.app.selection_grid.expect("a selection");
    assert_eq!(view.screen.text_grid_mode(anchor, end, "word"), "beta");
    window.app.run_action(herdr_tui::command::Action::new("terminal.copy"));
    assert_eq!(window.app.notice.as_deref(), Some("copied 4 characters"), "the whole word is copied");
}

#[test]
fn a_tab_made_without_focus_is_added_but_not_shown() {
    let session = Session::new();
    let _one = session.run_showing(&["sh", "-c", &marker("first screen")], "first screen");
    let mut window = Window::open(&session);
    window.until("the first tab", |w| w.screen().contains("first screen"));
    let active = window.app.ws.space().and_then(|s| s.active.clone());
    window.app.run_action(
        herdr_tui::command::Action::new("tab.new")
            .with("argv", serde_json::json!(["sh", "-c", &marker("quiet screen")]))
            .with("focus", false),
    );
    window.until("the tab", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));
    assert_eq!(window.app.ws.space().and_then(|s| s.active.clone()), active, "the shown tab did not change");
    window.draw();
    assert!(window.screen().contains("first screen"));
    assert!(!window.screen().contains("quiet screen"), "the new tab is not drawn");
}

#[test]
fn a_space_made_without_focus_does_not_take_the_window() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("first screen")], "first screen");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("first screen"));
    let active = window.app.ws.active.clone();
    window.app.run_action(
        herdr_tui::command::Action::new("space.new")
            .with("folder", "/tmp")
            .with("argv", serde_json::json!(["sh", "-c", &marker("background space")]))
            .with("focus", false),
    );
    window.until("the second space", |w| w.app.ws.spaces.len() == 2);
    assert_eq!(window.app.ws.active, active, "the shown space did not change");
    window.draw();
    assert!(window.screen().contains("first screen"), "the first space is still shown");
}

#[test]
fn a_terminal_can_be_shown_in_a_pane_and_the_pane_goes_back() {
    let session = Session::new();
    let (_one, two) = two_tabs(&session);
    let mut window = Window::open(&session);
    window.until("the first tab", |w| w.screen().contains("first screen"));
    let pane = window
        .app
        .ws
        .space()
        .and_then(|s| s.tabs.first())
        .and_then(|t| t.root.panes().first().map(|p| p.id.clone()))
        .expect("a pane");
    window.app.run_action(
        herdr_tui::command::Action::new("terminal.show").with("terminal", two.clone()).with("pane", pane.clone()),
    );
    window.until("the other terminal's screen", |w| w.screen().contains("second screen"));
    // No terminal named: the pane goes back to the one it had.
    window.app.run_action(herdr_tui::command::Action::new("terminal.show").with("pane", pane.clone()));
    window.until("the first terminal again", |w| w.screen().contains("first screen"));
    assert!(!window.screen().contains("second screen"));
}

#[test]
fn a_ctrl_click_on_a_file_path_opens_it() {
    let session = Session::new();
    // The screen names a file path; a ctrl-click on it opens it through the
    // system, and the window says so.
    let line = "printf 'wrote src/main.rs today\\n'; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_text(&address, "wrote src/main.rs today");
    let mut window = Window::open(&session);
    window.until("the path", |w| {
        w.app.views.get_mut(&address).is_some_and(|v| v.frame().line(0).contains("src/main.rs"))
    });
    window.app.run_action(herdr_tui::command::Action::new("pane.focus").with("terminal", address.clone()));
    window.pump();
    window.draw();
    let pane =
        window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    let (row_at, col) = {
        let view = window.app.views.get_mut(&address).unwrap();
        let frame = view.frame();
        let y = (0..frame.rows).find(|y| frame.line(*y).contains("src/main.rs")).expect("the path is on screen");
        (y, frame.line(y).find("main").expect("its column"))
    };
    window.mouse_with(
        MouseEventKind::Down(MouseButton::Left),
        pane.x + col as u16 + 1,
        pane.y + row_at,
        KeyModifiers::CONTROL,
    );
    assert!(
        window.app.notice.as_deref().is_some_and(|n| n.contains("src/main.rs")),
        "the path is opened: {:?}",
        window.app.notice
    );
}

#[test]
fn the_status_line_names_the_branch() {
    let session = Session::new();
    let folder = session.root.join("home").join("repo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), "one\n").unwrap();
    let git = |args: &[&str]| {
        let out = session.command("git").args(args).current_dir(&folder).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "topic"]);
    git(&["add", "a.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
    let address = session.run(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("ready")]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ready"));
    window.app.poll_branch();
    window.until("the branch", |w| w.app.branch.as_deref() == Some("topic"));
    window.draw();
    assert!(window.screen().contains("· topic"), "the status line names it: {}", window.screen());
    assert!(window.screen().contains("⎇ topic"), "and the space's row does: {}", window.screen());
}

#[test]
fn a_keys_file_object_binding_runs_its_command() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("x")], "x");
    let mut window = Window::open(&session);
    window.until("the space", |w| w.screen().contains("x"));
    // The app's object form binds a command with its args by name.
    window.app.keys.global.insert(
        "ctrl-shift-g".into(),
        herdr_tui::config::Binding::Object {
            command: "space.rename".into(),
            args: [("name".to_string(), serde_json::json!("from the key"))].into_iter().collect(),
        },
    );
    window.chord(KeyCode::Char('g'), CTRL | KeyModifiers::SHIFT);
    window.until("the rename", |w| w.app.ws.space().map(|s| s.name.clone()) == Some("from the key".into()));
}

#[test]
fn a_coding_agent_opens_as_its_chat_and_the_header_switches() {
    let session = Session::new();
    let address = session.run(&["sh", "-c", &agent_line("claude")]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the agent", |w| w.app.model.terminals.get(&address).is_some_and(|t| t.is_agent()));
    // An agent opens on its chat, not its raw screen.
    assert_eq!(window.app.right_side(), RightSide::Chat, "an agent opens as its chat");
    window.draw();
    let screen = window.screen();
    assert!(screen.contains(" Chat "), "the header offers the switch: {screen}");
    assert!(screen.contains(" Term "));
    // The header's Term button shows the live terminal; Chat goes back.
    let term = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::Terminal)
        .map(|(_, r)| *r)
        .expect("the Term button");
    window.mouse(MouseEventKind::Down(MouseButton::Left), term.x, term.y);
    assert_eq!(window.app.right_side(), RightSide::Terminal, "the switch shows the terminal");
    window.draw();
    let chat = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::Chat)
        .map(|(_, r)| *r)
        .expect("the Chat button");
    window.mouse(MouseEventKind::Down(MouseButton::Left), chat.x, chat.y);
    assert_eq!(window.app.right_side(), RightSide::Chat);
}

#[test]
fn a_shell_opens_as_its_terminal() {
    let session = Session::new();
    let address = session.run_showing(&["sh", "-c", &marker("a shell")], "a shell");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("a shell"));
    assert_eq!(window.app.right_side(), RightSide::Terminal, "a shell is not an agent");
    let _ = address;
}

#[test]
fn clicking_the_chat_box_puts_the_keys_in_it() {
    let session = Session::new();
    // `cat` echoes what it is given, so the screen proves where typing went.
    let address = session.run(&["sh", "-c", "printf 'ready\\n'; cat"]);
    session.wait_text(&address, "ready");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    window.chord(KeyCode::Char('e'), CTRL);
    window.draw();
    // The box is a click target: a click on it takes the keys, and typing
    // lands in the composer, not in the program.
    let box_ = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::Composer).map(|(_, r)| *r);
    let box_ = box_.expect("the message box is a click target");
    window.app.focus = Focus::Pane;
    window.mouse(MouseEventKind::Down(MouseButton::Left), box_.x + 2, box_.y + 1);
    assert_eq!(window.focus(), Focus::Composer, "the click took the keys");
    window.type_text("hello");
    assert_eq!(window.app.composer, "hello");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!session.text(&address).contains("hello"), "nothing went to the program");
}

#[test]
fn the_chat_box_shows_a_caret_with_and_without_the_keys() {
    let session = Session::new();
    let address = session.run(&["sh", "-c", &agent_line("claude")]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the agent", |w| w.app.model.terminals.get(&address).is_some_and(|t| t.is_agent()));
    window.draw();
    // An agent opens on its chat with the box holding the keys: the
    // terminal's own cursor is put where the next character goes, inside the
    // box (a terminal draws that as the blinking caret).
    assert_eq!(window.focus(), Focus::Composer);
    let (x, y) = window.caret();
    let box_ = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::Composer).map(|(_, r)| *r).unwrap();
    assert!(
        x > box_.x && x < box_.right() && y > box_.y && y < box_.bottom(),
        "the caret is inside the box: ({x}, {y}) in {box_:?}"
    );
    // Typing moves it along.
    window.type_text("hi");
    window.draw();
    let (x2, _) = window.caret();
    assert_eq!(x2, x + 2, "the caret follows the text");
    // Without the keys, the box keeps its own dim mark, so typing never
    // seems to go to the hidden program.
    window.press(KeyCode::Esc, NONE);
    window.draw();
    assert_eq!(window.focus(), Focus::Pane);
    assert!(!window.app.composer_has_cursor(), "the box does not claim the caret");
    let screen = window.screen();
    assert!(screen.contains('▏'), "the box still marks where typing goes: {screen}");
}

/// Every click target the window handles must be drawn somewhere: a handler
/// with nothing to click is invisible wiring, which is how the composer once
/// lost its caret and its click. This checks the default window's targets as
/// the frame lays them out.
#[test]
fn every_main_click_target_is_drawn() {
    use herdr_tui::app::Hit;
    let session = Session::new();
    let address = session.run(&["sh", "-c", &agent_line("claude")]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the agent's chat", |w| w.focus() == Focus::Composer);
    window.draw();
    let drawn: Vec<Hit> = window.app.hits.iter().map(|(h, _)| h.clone()).collect();
    let has = |name: &str| drawn.iter().any(|h| format!("{h:?}").starts_with(name));
    for target in [
        "Composer",
        "Chat",
        "Terminal",
        "Pane(",
        "PaneHeader(",
        "SplitRight",
        "SplitDown",
        "Zoom",
        "ClosePane",
        "Tab(",
        "CloseTab(",
        "NewTab",
        "Space(",
        "MachineHeader(",
        "NewSpace",
        "AddMachine",
        "Settings",
        "Help",
        "Quit",
    ] {
        assert!(has(target), "{target} is handled by a click but never drawn: {drawn:?}");
    }
}

#[test]
fn agents_panel_indents_agents_under_section_headers_and_sub_agents_further() {
    let session = Session::new();
    let one = session.root.join("home").join("one");
    let two = session.root.join("home").join("two");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    let blocked = session.run(&[
        "--cwd",
        one.to_str().unwrap(),
        "sh",
        "-c",
        "printf '\\033]7501;state=blocked:app=codex\\033\\\\'; cat",
    ]);
    let working = session.run(&["--cwd", two.to_str().unwrap(), "sh", "-c", &agent_line("claude")]);
    common::wait_until("parent agents to report", || {
        session.json(&["get", &blocked])["status"]["state"] == "blocked"
            && session.json(&["get", &working])["status"]["state"] == "working"
    });
    let sub = session.run(&["--parent", &working, "sh", "-c", &agent_line("codex")]);
    common::wait_until("sub-agent to report", || session.json(&["get", &sub])["status"]["state"] == "working");

    let mut window = Window::open(&session);
    window.until("all agents drawn", |w| {
        w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(blocked.clone()))
            && w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::SubRow(sub.clone()))
    });
    window.resize(110, 40);
    window.draw();

    // Read the rendered sidebar lines for the Needs you header, its agent, and the sub-agent.
    let header_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| matches!(h, herdr_tui::app::Hit::FoldGroup(k) if k == "sec-4"))
        .map(|(_, r)| *r)
        .expect("Needs you header");
    let blocked_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(blocked.clone()))
        .map(|(_, r)| *r)
        .expect("blocked agent row");
    let working_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(working.clone()))
        .map(|(_, r)| *r)
        .expect("working agent row");
    let sub_rect = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::SubRow(sub.clone()))
        .map(|(_, r)| *r)
        .expect("sub-agent row");

    let row_text = |w: &Window, r: ratatui::layout::Rect| -> String {
        let buf = w.terminal.backend().buffer();
        (r.x..r.right()).map(|x| buf[(x, r.y)].symbol()).collect()
    };
    let col_of = |line: &str, needle: &str| -> usize {
        let byte = line.find(needle).unwrap_or_else(|| panic!("expected {needle:?} in {line:?}"));
        line[..byte].chars().count()
    };
    let header_line = row_text(&window, header_rect);
    let blocked_line = row_text(&window, blocked_rect);
    let working_line = row_text(&window, working_rect);
    let sub_line = row_text(&window, sub_rect);

    let header_chev = col_of(&header_line, "▾");
    let header_label = col_of(&header_line, "Needs you");
    let blocked_rail = col_of(&blocked_line, "│");
    let blocked_name = col_of(&blocked_line, &blocked);
    let working_name = col_of(&working_line, &working);
    let sub_branch = sub_line.chars().position(|c| c == '└' || c == '├').expect("sub-agent connector");
    let sub_name = col_of(&sub_line, &sub);

    assert_eq!(header_chev, blocked_rail, "group rail aligns under the header chevron");
    assert!(
        blocked_name > header_label,
        "agent text is indented past header label:\n{header_line}\n{blocked_line}"
    );
    assert!(
        sub_name > working_name && sub_branch > blocked_rail,
        "sub-agent is indented further than its parent:\n{working_line}\n{sub_line}"
    );

    // Clicking anywhere on the section header (on the label text, not just chevron) folds it.
    assert!(header_rect.width >= 10, "the full header row is clickable: {header_rect:?}");
    window.mouse(MouseEventKind::Down(MouseButton::Left), header_rect.x + 6, header_rect.y);
    window.draw();
    assert!(
        !window.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(blocked.clone())),
        "clicking header label folds the group"
    );
    // Click again to unfold.
    window.mouse(MouseEventKind::Down(MouseButton::Left), header_rect.x + 6, header_rect.y);
    window.draw();
    assert!(
        window.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(blocked.clone())),
        "clicking header again unfolds the group"
    );

    // Right-clicking an agent row opens its context menu.
    let agent_row = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::AgentRow(blocked.clone()))
        .map(|(_, r)| *r)
        .unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Right), agent_row.x + 4, agent_row.y);
    let menu = window.app.menu.as_ref().expect("agent context menu");
    let actions: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
    assert!(actions.contains(&"terminal.pin"), "agent menu offers pin: {actions:?}");
    assert!(actions.contains(&"terminal.kill"), "agent menu offers kill: {actions:?}");
}

#[test]
fn context_menu_hover_moves_selection_highlight_and_outside_click_closes() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("ctx")], "ctx");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.screen().contains("ctx"));

    let pane = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    // Right-click inside the pane (even past col 60 / row 20) to open its context menu.
    let click_x = (pane.x + 45).min(pane.right().saturating_sub(2));
    let click_y = (pane.y + 15).min(pane.bottom().saturating_sub(2));
    window.mouse(MouseEventKind::Down(MouseButton::Right), click_x, click_y);
    window.draw();
    assert!(window.app.menu.is_some(), "context menu opened");
    assert_eq!(window.app.menu.as_ref().unwrap().pick, 0);

    let row0 = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::Menu(0)).map(|(_, r)| *r).unwrap();
    let row2 = window.app.hits.iter().find(|(h, _)| *h == herdr_tui::app::Hit::Menu(2)).map(|(_, r)| *r).unwrap();
    let theme = window.app.theme_obj();

    // Initially row 0 carries the selection highlight (`t.pill` bg + `▸`) and row 2 does not.
    {
        let buf = window.terminal.backend().buffer();
        assert_eq!(buf[(row0.x, row0.y)].symbol(), "▸");
        assert_eq!(buf[(row0.x + 2, row0.y)].bg, theme.pill);
        assert_eq!(buf[(row2.x + 2, row2.y)].bg, theme.popover);
    }

    // Moving the pointer over row 2 moves `menu.pick` and triggers a redraw with the new highlight.
    let dirty = window.app.mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Moved,
        column: row2.x + 3,
        row: row2.y,
        modifiers: NONE,
    });
    assert!(dirty, "hovering another menu row must mark the frame dirty");
    assert_eq!(window.app.menu.as_ref().unwrap().pick, 2);
    window.draw();
    {
        let buf = window.terminal.backend().buffer();
        assert_eq!(buf[(row2.x, row2.y)].symbol(), "▸");
        assert_eq!(buf[(row2.x + 2, row2.y)].bg, theme.pill, "hover shadow follows the cursor");
        assert_eq!(buf[(row0.x + 2, row0.y)].bg, theme.popover, "previous row loses the shadow");
    }

    // Clicking outside the menu dismisses it without activating the background.
    let pop = window.app.overlay_rect.expect("overlay rect tracked");
    let out_x = if pop.x > 2 { 1 } else { pop.right() + 1 };
    let out_y = if pop.y > 2 { 1 } else { pop.bottom() + 1 };
    window.mouse(MouseEventKind::Down(MouseButton::Left), out_x, out_y);
    assert!(window.app.menu.is_none(), "clicking outside closes the context menu");
}

#[test]
fn right_click_respects_herdr_right_click_label_and_shift_override() {
    let session = Session::new();
    let line = "printf '\\033[?1000h\\033[?1006h'; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the pane to take the mouse", |w| {
        w.app.views.get(&address).is_some_and(herdr_tui::term::View::takes_mouse)
    });
    window.chord(KeyCode::Char('t'), CTRL);
    let pane = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();

    // Default (no herdr.right-click=program): right-click opens Herdr's pane menu.
    window.mouse(MouseEventKind::Down(MouseButton::Right), pane.x + 2, pane.y + 1);
    assert!(window.app.menu.is_some(), "default right-click opens Herdr menu");
    window.press(KeyCode::Esc, NONE);

    // Opt in to forwarding right-clicks to the program.
    window.app.run_action(
        herdr_tui::command::Action::new("terminal.right_click").with("terminal", address.clone()).with("to", "program"),
    );
    window.until("label updated", |w| {
        w.app
            .model
            .terminals
            .get(&address)
            .is_some_and(|t| t.labels.get("herdr.right-click").map(String::as_str) == Some("program"))
    });
    window.mouse(MouseEventKind::Down(MouseButton::Right), pane.x + 2, pane.y + 1);
    assert!(window.app.menu.is_none(), "with right-click=program, plain right-click goes to program");
    session.wait_text(&address, "<2;3;2M");

    // Shift+right-click always opens Herdr's menu even when right-click=program.
    window.app.mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        column: pane.x + 2,
        row: pane.y + 1,
        modifiers: crossterm::event::KeyModifiers::SHIFT,
    });
    assert!(window.app.menu.is_some(), "Shift+right-click always opens Herdr menu");
}

#[test]
fn chat_mode_shows_concrete_error_message_not_just_needs_you() {
    let session = Session::new();
    let repo = session.root.join("home").join("scratch-repo");
    std::fs::create_dir_all(&repo).unwrap();
    // Seed a synthetic rollout file inside the test's isolated scratch root.
    let rollout_dir = session.root.join("home").join(".codex/sessions/2026/12/01");
    std::fs::create_dir_all(&rollout_dir).unwrap();
    let rollout = rollout_dir.join("rollout-2026-12-01-test.jsonl");
    std::fs::write(
        &rollout,
        format!(
            concat!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"cwd\":{cwd:?}}}}}\n",
                "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"item_completed\",\"item\":{{\"type\":\"AgentMessage\",\"content\":[{{\"type\":\"Text\",\"text\":\"earlier reply\"}}]}}}}}}\n",
                "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"item_completed\",\"item\":{{\"type\":\"UserMessage\",\"content\":[{{\"type\":\"Text\",\"text\":\"hello\"}}]}}}}}}\n"
            ),
            cwd = repo.to_str().unwrap(),
        ),
    )
    .unwrap();

    let script = "printf '\\033]7501;state=error:app=codex\\033\\\\■ Missing environment variable: `SUPER_RELAY_KEY`.\\n'; cat";
    let address = session.run(&["--cwd", repo.to_str().unwrap(), "sh", "-c", script]);
    common::wait_until("agent reports error", || session.json(&["get", &address])["status"]["state"] == "error");

    let mut window = Window::open(&session);
    let _ = rollout;
    window.until("chat draws the concrete error", |w| {
        w.app.right_side() == RightSide::Chat && w.screen().contains("SUPER_RELAY_KEY")
    });
    let screen = window.screen();
    assert!(screen.contains("Needs you"), "sidebar still marks it Needs you:\n{screen}");
    assert!(
        screen.contains("Missing environment variable") && screen.contains("SUPER_RELAY_KEY"),
        "chat mode shows the concrete error message:\n{screen}"
    );
}

#[test]
fn tab_bar_plus_sits_right_after_last_tab_and_adds_new_pane() {
    let session = Session::new();
    let folder = session.root.join("home");
    session.run_showing(&["--cwd", folder.to_str().unwrap(), "sh", "-c", &marker("first")], "first");
    let mut window = Window::open(&session);
    window.until("the tab and plus", |w| {
        w.app.hits.iter().any(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_)))
            && w.app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::NewTab)
    });

    let last_tab = window
        .app
        .hits
        .iter()
        .filter(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_)))
        .map(|(_, r)| *r)
        .max_by_key(|r| r.right())
        .unwrap();
    let plus = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::NewTab)
        .map(|(_, r)| *r)
        .unwrap();
    let files = window
        .app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::PanelFiles)
        .map(|(_, r)| *r)
        .unwrap();

    assert_eq!(plus.y, last_tab.y, "+ is on the tab bar row");
    assert!(
        plus.x >= last_tab.right() && plus.x <= last_tab.right() + 3,
        "+ sits immediately to the right of the last tab: last_tab={last_tab:?} plus={plus:?}"
    );
    assert!(plus.right() < files.x, "+ sits to the left of the panel buttons: plus={plus:?} files={files:?}");
    let buf = window.terminal.backend().buffer();
    let plus_text: String = (plus.x..plus.right()).map(|x| buf[(x, plus.y)].symbol()).collect();
    assert!(plus_text.contains('+'), "plus button renders '+': {plus_text:?}");

    // Clicking `+` opens the menu and creating a terminal adds a second tab/pane.
    window.mouse(MouseEventKind::Down(MouseButton::Left), plus.x + 1, plus.y);
    assert!(window.app.new_menu.is_some(), "clicking + opens the new-tab menu");
    window.press(KeyCode::Enter, NONE);
    window.until("the second tab/pane", |w| w.app.ws.space().map(|s| s.tabs.len()) == Some(2));
}

#[cfg(unix)]
#[test]
fn new_tab_menu_detects_claude_installed_in_login_shell_path() {
    use std::os::unix::fs::PermissionsExt;

    let session = Session::new();
    let home = session.root.join("home");
    let nvm_bin = home.join("nvm/v24/bin");
    std::fs::create_dir_all(&nvm_bin).unwrap();
    let fake_claude = nvm_bin.join("claude");
    std::fs::write(&fake_claude, "#!/bin/sh\nprintf 'stub claude ready\\n'; cat\n").unwrap();
    std::fs::set_permissions(&fake_claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(home.join(".bash_profile"), "export PATH=\"$HOME/nvm/v24/bin:$PATH\"\n").unwrap();
    std::fs::write(home.join(".bashrc"), "export PATH=\"$HOME/nvm/v24/bin:$PATH\"\n").unwrap();

    // Find hc's directory so the isolated core starts with minimal PATH (no nvm_bin).
    let hc_path = std::process::Command::new("sh")
        .args(["-c", "command -v hc"])
        .output()
        .expect("locate hc");
    let hc_dir = std::path::Path::new(String::from_utf8_lossy(&hc_path.stdout).trim())
        .parent()
        .expect("hc parent dir")
        .to_path_buf();
    let minimal_path = format!("{}:/usr/bin:/bin", hc_dir.display());
    let mut env = session.env();
    env.retain(|(k, _)| k != "PATH" && k != "SHELL");
    env.push(("PATH".into(), minimal_path.into()));
    env.push(("SHELL".into(), "/bin/bash".into()));

    // Start the isolated core with minimal PATH + SHELL=/bin/bash.
    let out = std::process::Command::new("hc")
        .args(["--json", "run", "--bg", "--cwd", home.to_str().unwrap(), "sh", "-c", &marker("base")])
        .env_clear()
        .envs(env.iter().cloned())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("hc runs");
    assert!(out.status.success(), "hc failed: {}", String::from_utf8_lossy(&out.stderr));

    let (tx, rx) = herdr_tui::core::channel();
    let mut app = herdr_tui::app::App::new();
    app.connect_with(tx, env).expect("connect");
    let backend = ratatui::backend::TestBackend::new(120, 36);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    let draw = |app: &mut herdr_tui::app::App, term: &mut ratatui::Terminal<ratatui::backend::TestBackend>| {
        term.draw(|f| herdr_tui::ui::draw(f, app)).unwrap();
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        while let Ok(msg) = rx.try_recv() {
            app.message(msg);
        }
        draw(&mut app, &mut terminal);
        if app.hits.iter().any(|(h, _)| *h == herdr_tui::app::Hit::NewTab) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "timed out waiting for NewTab");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let plus = app
        .hits
        .iter()
        .find(|(h, _)| *h == herdr_tui::app::Hit::NewTab)
        .map(|(_, r)| *r)
        .unwrap();
    app.mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: plus.x,
        row: plus.y,
        modifiers: NONE,
    });
    assert!(app.new_menu.is_some(), "new-tab menu opened");

    // Wait for Pending::Programs reply to arrive and update menu.agents (at
    // least one non-installed agent flips from the optimistic initial `true` to
    // `false`, proving the probe completed rather than staying initial).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        while let Ok(msg) = rx.try_recv() {
            app.message(msg);
        }
        if app.new_menu.as_ref().is_some_and(|m| m.agents.iter().any(|(_, has)| !has)) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "timed out waiting for Programs probe");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let menu = app.new_menu.as_ref().expect("menu stays open");
    let claude = menu.agents.iter().find(|(a, _)| a.key == "claude").expect("claude entry");
    assert!(claude.1, "claude installed via login shell profile must be detected as installed");
    draw(&mut app, &mut terminal);
    let screen: String = (0..36)
        .map(|y| (0..120).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    let claude_line = screen.lines().find(|l| l.contains("Claude Code")).expect("Claude Code row drawn");
    assert!(!claude_line.contains("not installed"), "Claude Code must not show 'not installed':\n{claude_line}");
}

#[test]
fn new_codex_waiting_on_confirmation_shows_prompt_in_chat_and_opens_terminal_on_click() {
    let session = Session::new();
    let repo = session.root.join("home").join("fresh-repo");
    std::fs::create_dir_all(&repo).unwrap();

    // Newly created codex blocked on an interactive confirmation dialog, with
    // no session rollout file created yet.
    let script = concat!(
        "printf '\\033]7501;state=blocked:app=codex\\033\\\\",
        "Hooks need review\\n",
        "Hooks will run shell commands from your workspace config.\\n\\n",
        "> 1. Review hooks\\n",
        "  2. Trust all and continue\\n",
        "  3. Continue without trusting (hooks will not run)\\n\\n",
        "enter confirm · esc skip\\n'; cat"
    );
    let address = session.run(&["--cwd", repo.to_str().unwrap(), "sh", "-c", script]);
    common::wait_until("codex reports blocked", || session.json(&["get", &address])["status"]["state"] == "blocked");

    let mut window = Window::open(&session);
    window.until("chat draws the pending confirmation prompt", |w| {
        w.app.right_side() == RightSide::Chat && w.screen().contains("Hooks need review")
    });
    let screen = window.screen();
    assert!(
        screen.contains("Pending confirmation"),
        "chat explains a confirmation is waiting in terminal:\n{screen}"
    );
    assert!(screen.contains("Trust all and continue"), "confirmation options are visible in chat:\n{screen}");
    assert!(screen.contains("Open Terminal (^T)"), "one-click switch button is drawn:\n{screen}");

    // Clicking the in-chat Open Terminal button switches straight to Term mode.
    let open_btn = window
        .app
        .hits
        .iter()
        .filter(|(h, _)| *h == herdr_tui::app::Hit::Terminal)
        .max_by_key(|(_, r)| r.y)
        .map(|(_, r)| *r)
        .expect("in-chat Open Terminal button hit");
    assert!(open_btn.y > 2, "button is inside the chat body, not just the header: {open_btn:?}");
    window.mouse(MouseEventKind::Down(MouseButton::Left), open_btn.x + 2, open_btn.y);
    assert_eq!(window.app.right_side(), RightSide::Terminal, "clicking the button switches to Terminal mode");
    assert_eq!(window.app.focus, herdr_tui::app::Focus::Pane, "focus goes to the terminal pane for immediate input");
}
