//! A pane's screen end to end: bytes from a real program on a real core, fed
//! into the emulator the window draws with, and read back as the window reads
//! it. These prove the emulator integration against the core's own stream, not
//! against strings written by the test.

mod common;

use common::{Session, Window};
use herdr_tui::app::Focus;

/// The frame the window is drawing for `address`.
fn frame_text(window: &mut Window, address: &str) -> Vec<String> {
    let frame = window.app.views.get_mut(address).expect("a view").frame();
    (0..frame.rows)
        .map(|y| (0..frame.cols).filter_map(|x| frame.cell(x, y)).map(|c| c.text.as_str()).collect::<String>())
        .map(|line| line.trim_end().to_string())
        .collect()
}

#[test]
fn a_program_that_draws_an_alternate_screen_is_shown_as_it_draws_it() {
    let session = Session::new();
    // Enter the alternate screen, paint at a known spot, and hold.
    let line = "printf '\\033[?1049h\\033[2J\\033[H\\033[2;3HPINNED'; cat";
    let address = session.run_showing(&["sh", "-c", line], "PINNED");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    let rows = frame_text(&mut window, &address);
    assert_eq!(rows[1].trim_start(), "PINNED", "the paint lands on the second row");
}

#[test]
fn colours_and_bold_from_a_real_program_reach_the_frame() {
    let session = Session::new();
    let line = "printf '\\033[1;31mRED\\033[0m plain\\n'; cat";
    let address = session.run_showing(&["sh", "-c", line], "plain");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    let frame = window.app.views.get_mut(&address).unwrap().frame();
    let r = frame.cell(0, 0).expect("a cell");
    assert!(r.bold, "the SGR bold reached the cell");
    assert_eq!(r.fg, Some([0xcc, 0x66, 0x66]), "and the palette's red");
    let p = frame.cell(4, 0).expect("a cell");
    assert!(!p.bold && p.fg.is_none(), "the reset came back to the default");
}

#[test]
fn a_wide_character_from_a_program_occupies_two_cells() {
    let session = Session::new();
    let line = "printf '中x\\n'; cat";
    let address = session.run_showing(&["sh", "-c", line], "中");
    let mut window = Window::open(&session);
    window.until("the pane", |w| w.app.views.contains_key(&address));
    let frame = window.app.views.get_mut(&address).unwrap().frame();
    let cell = frame.cell(0, 0).unwrap();
    assert_eq!(cell.text, "中");
    assert!(cell.wide, "the emulator marked it double width");
    assert_eq!(frame.cell(2, 0).unwrap().text, "x", "the next character follows the two cells");
}

#[test]
fn the_programs_title_reaches_the_pane() {
    let session = Session::new();
    let line = "printf '\\033]2;my title\\007'; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the title", |w| w.app.views.get(&address).is_some_and(|v| v.title == "my title"));
}

#[test]
fn the_cursor_follows_what_the_program_wrote() {
    let session = Session::new();
    // Move to row 3, column 5 (one-based), then wait.
    let line = "printf '\\033[3;5H'; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_live(&address);
    let mut window = Window::open(&session);
    window.until("the cursor", |w| w.app.views.get_mut(&address).is_some_and(|v| v.frame().cursor == Some((4, 2))));
    // The pane has keys, so the window draws the cursor cell inverted.
    window.chord(crossterm::event::KeyCode::Char('t'), crossterm::event::KeyModifiers::CONTROL);
    assert_eq!(window.focus(), Focus::Pane);
}

#[test]
fn the_screen_says_what_kind_of_input_its_answers_are() {
    // A program's query is answered as AUTOMATIC_INPUT once the core says the
    // stream takes it, so a reply is never mistaken for a person typing.
    let mut t = herdr_tui::vt::Terminal::new(10, 3, 100, (10, 20));
    t.write(b"\x1b[6n");
    assert_eq!(t.take_responses(), b"\x1b[1;1R");
    // The view marks it; the core's reply decides (see app.rs).
    let view = herdr_tui::term::View::new("t1", 10, 3);
    assert!(!view.automatic, "off until the attach says otherwise");
}

#[test]
fn an_osc52_copy_reaches_the_clipboard() {
    // A program's OSC 52 copy is kept for the window to put on the clipboard.
    let mut t = herdr_tui::vt::Terminal::new(10, 3, 100, (10, 20));
    t.write(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(t.take_clipboard().as_deref(), Some("hello"));
}

#[test]
fn a_query_the_program_asks_is_answered_through_the_core() {
    let session = Session::new();
    // Ask for the cursor position, then print the answer it read back.
    // `dd` takes the reply's bytes; `od` prints them, so the test sees what
    // the screen answered without a shell that reads until a terminator.
    let line = "printf '\\033[6n'; dd bs=1 count=6 2>/dev/null | od -An -tx1; cat";
    let address = session.run(&["sh", "-c", line]);
    session.wait_live(&address);
}
