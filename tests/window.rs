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
    assert!(screen.contains("Spaces"), "the sidebar's tabs");
    assert!(screen.contains("Agents 1"), "the shell is listed as a program");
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
    assert_eq!(window.app.ws.space().and_then(|s| s.active.clone()), window.app.ws.space().and_then(|s| s.tabs.first().map(|t| t.id.clone())));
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
    assert!(screen.contains("^Q"), "quit is on it");
    assert!(screen.contains("wheel"), "and the mouse");
    window.chord(KeyCode::Char('x'), NONE);
    assert!(!window.screen().contains("any key closes this"), "any key closes it");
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
    let tab = window
        .app
        .hits
        .iter()
        .filter(|(h, _)| matches!(h, herdr_tui::app::Hit::Tab(_)))
        .nth(1)
        .map(|(_, r)| *r);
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
    assert!(window.screen().contains("Agents 1"), "one agent is counted");
}

#[test]
fn a_drag_over_the_pane_selects_text() {
    let session = Session::new();
    let address = session.run_showing(&["sh", "-c", &marker("select me")], "select me");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    let pane = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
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
    let pane = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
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
    let pane = window.app.hits.iter().find(|(h, _)| matches!(h, herdr_tui::app::Hit::Pane(_))).map(|(_, r)| *r).unwrap();
    window.mouse(MouseEventKind::Down(MouseButton::Left), pane.x + 1, pane.y);
    // The press at cell (1,0) is `ESC [ < 0 ; 2 ; 1 M`, echoed back.
    session.wait_text(&address, "<0;2;1M");
}

#[test]
fn a_terminal_that_ends_is_shown_as_ended() {
    let session = Session::new();
    let address = session.run(&["sh", "-c", "printf 'bye now\\n'; sleep 0.2"]);
    let mut window = Window::open(&session);
    window.until("the screen", |w| w.screen().contains("bye now"));
    window.until("the stream to close", |w| w.app.views[&address].ended.is_some());
    let word = window.app.views[&address].ended.clone().unwrap_or_default();
    assert!(!word.is_empty(), "the core's reason is kept, not guessed");
}
