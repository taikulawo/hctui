//! One test per documented behavior of the screen: what it draws, what it
//! answers, and what it types.

use super::*;

fn screen(cols: u16, rows: u16) -> Terminal {
    Terminal::new(cols, rows, 1000, (10, 20))
}

fn plain(screen: &mut Terminal, bytes: &str) {
    screen.write(bytes.as_bytes());
}

#[test]
fn text_is_drawn_at_the_cursor_and_advances_it() {
    let mut t = screen(10, 3);
    plain(&mut t, "hi\r\nyo");
    let frame = t.frame();
    assert_eq!(frame.line(0), "hi");
    assert_eq!(frame.line(1), "yo");
    assert_eq!(frame.cursor, Some((2, 1)));
}

#[test]
fn sgr_colors_and_styles_land_on_the_cells() {
    let mut t = screen(10, 2);
    // Bold red on blue, then plain.
    plain(&mut t, "\x1b[1;31;44mA\x1b[0mB");
    let frame = t.frame();
    let a = frame.cell(0, 0).unwrap();
    assert!(a.bold);
    assert_eq!(a.fg, Some([0xcc, 0x66, 0x66]), "the palette's red");
    assert_eq!(a.bg, Some([0x81, 0xa2, 0xbe]), "the palette's blue");
    let b = frame.cell(1, 0).unwrap();
    assert!(!b.bold);
    assert_eq!(b.fg, None, "a default foreground is the frame's");
    assert_eq!(b.bg, None);
}

#[test]
fn a_truecolor_sgr_is_drawn_as_given() {
    let mut t = screen(4, 1);
    plain(&mut t, "\x1b[38;2;1;2;3mX");
    assert_eq!(t.frame().cell(0, 0).unwrap().fg, Some([1, 2, 3]));
}

#[test]
fn a_wide_character_marks_its_first_half_and_blank_tail() {
    let mut t = screen(6, 1);
    plain(&mut t, "中a");
    let frame = t.frame();
    assert_eq!(frame.cell(0, 0).unwrap().text, "中");
    assert!(frame.cell(0, 0).unwrap().wide);
    assert_eq!(frame.cell(1, 0).unwrap().text, "", "the tail is blank");
    assert_eq!(frame.cell(2, 0).unwrap().text, "a", "and the next cell follows it");
}

#[test]
fn the_programs_title_is_kept() {
    let mut t = screen(10, 2);
    plain(&mut t, "\x1b]2;build\x07");
    assert_eq!(t.title(), "build");
    plain(&mut t, "\x1b]0;run\x07");
    assert_eq!(t.title(), "run");
}

#[test]
fn the_mouse_modes_the_program_set_are_reported() {
    let mut t = screen(10, 2);
    assert!(!t.mouse_tracking());
    plain(&mut t, "\x1b[?1000h\x1b[?1006h");
    assert!(t.mouse_tracking());
    assert!(t.dec_mode(1000));
    assert!(t.dec_mode(1006));
    plain(&mut t, "\x1b[?1000l");
    assert!(!t.dec_mode(1000));
}

#[test]
fn bracketed_paste_is_reported() {
    let mut t = screen(10, 2);
    assert!(!t.dec_mode(2004));
    plain(&mut t, "\x1b[?2004h");
    assert!(t.dec_mode(2004));
}

#[test]
fn a_device_attributes_query_is_answered() {
    let mut t = screen(10, 2);
    plain(&mut t, "\x1b[c");
    let answers = t.take_responses();
    assert!(answers.starts_with(b"\x1b[?"), "a DA1 reply: {:?}", String::from_utf8_lossy(&answers));
    assert!(answers.ends_with(b"c"));
}

#[test]
fn a_cursor_position_query_is_answered_with_where_it_is() {
    let mut t = screen(10, 3);
    plain(&mut t, "\x1b[2;3H\x1b[6n");
    assert_eq!(t.take_responses(), b"\x1b[2;3R");
}

#[test]
fn a_palette_query_is_answered_with_the_color() {
    let mut t = screen(10, 2);
    plain(&mut t, "\x1b]4;1;?\x07");
    let answer = String::from_utf8(t.take_responses()).unwrap();
    assert!(answer.starts_with("\x1b]4;1;rgb:cccc/6666/6666"), "got {answer:?}");
}

#[test]
fn the_background_query_is_answered_with_the_viewers_default() {
    let mut t = screen(10, 2);
    t.set_display(Some([0x11, 0x22, 0x33]), Some([0x44, 0x55, 0x66]), None, None);
    plain(&mut t, "\x1b]11;?\x07");
    let answer = String::from_utf8(t.take_responses()).unwrap();
    assert!(answer.starts_with("\x1b]11;rgb:4444/5555/6666"), "got {answer:?}");
}

#[test]
fn an_osc52_copy_reaches_the_clipboard() {
    let mut t = screen(10, 2);
    plain(&mut t, "\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(t.take_clipboard().as_deref(), Some("hello"));
}

#[test]
fn a_plain_key_types_itself() {
    let t = screen(10, 2);
    assert_eq!(t.encode_key(&Key::Char('a'), Mods::default(), "a"), b"a");
    assert_eq!(t.encode_key(&Key::Char('Z'), Mods { shift: true, ..Mods::default() }, "Z"), b"Z");
}

#[test]
fn a_control_chord_types_its_control_byte() {
    let t = screen(10, 2);
    let ctrl = Mods { ctrl: true, ..Mods::default() };
    assert_eq!(t.encode_key(&Key::Char('c'), ctrl, ""), vec![0x03]);
    assert_eq!(t.encode_key(&Key::Char('['), ctrl, ""), vec![0x1b]);
    assert_eq!(t.encode_key(&Key::Char(' '), ctrl, ""), vec![0x00]);
}

#[test]
fn alt_prefixes_the_key_with_escape() {
    let t = screen(10, 2);
    assert_eq!(t.encode_key(&Key::Char('x'), Mods { alt: true, ..Mods::default() }, ""), b"\x1bx");
}

#[test]
fn arrows_follow_the_cursor_key_mode() {
    let mut t = screen(10, 2);
    let up = Key::Named(NamedKey::Up);
    assert_eq!(t.encode_key(&up, Mods::default(), ""), b"\x1b[A");
    plain(&mut t, "\x1b[?1h");
    assert_eq!(t.encode_key(&up, Mods::default(), ""), b"\x1bOA", "application cursor mode");
}

#[test]
fn a_modified_arrow_names_its_modifier() {
    let t = screen(10, 2);
    let ctrl_up = t.encode_key(&Key::Named(NamedKey::Up), Mods { ctrl: true, ..Mods::default() }, "");
    assert_eq!(ctrl_up, b"\x1b[1;5A");
}

#[test]
fn the_kitty_protocol_names_the_key_and_its_modifiers() {
    let mut t = screen(10, 2);
    plain(&mut t, "\x1b[>1u");
    let ctrl_c = t.encode_key(&Key::Char('c'), Mods { ctrl: true, ..Mods::default() }, "");
    assert_eq!(ctrl_c, b"\x1b[99;5u");
    // Disambiguate mode names only what would be ambiguous; a plain key
    // still types itself.
    assert_eq!(t.encode_key(&Key::Char('a'), Mods::default(), "a"), b"a");
    // Report-all-keys names every key, with the shifted codepoint.
    plain(&mut t, "\x1b[>9u");
    assert_eq!(t.encode_key(&Key::Char('a'), Mods::default(), "a"), b"\x1b[97u");
    // Shifted, crossterm reports the capital with the modifier.
    let shifted = t.encode_key(&Key::Char('A'), Mods { shift: true, ..Mods::default() }, "A");
    assert_eq!(shifted, b"\x1b[97:65;2u");
}

#[test]
fn the_mouse_is_encoded_only_when_the_program_asked() {
    let mut t = screen(10, 5);
    let click = Mouse { action: Action::Press, button: Button::Left, x: 2, y: 3, mods: Mods::default() };
    let drag = Mouse { action: Action::Motion, button: Button::Left, x: 4, y: 3, mods: Mods::default() };
    let hover = Mouse { action: Action::Motion, button: Button::None, x: 4, y: 3, mods: Mods::default() };
    assert_eq!(t.encode_mouse(click), Vec::<u8>::new(), "nobody asked");
    plain(&mut t, "\x1b[?1000h\x1b[?1006h");
    assert_eq!(t.encode_mouse(click), b"\x1b[<0;3;4M", "SGR: one-based, M is a press");
    assert_eq!(t.encode_mouse(drag), Vec::<u8>::new(), "mode 1000 does not report drags");
    let release = Mouse { action: Action::Release, ..click };
    assert_eq!(t.encode_mouse(release), b"\x1b[<0;3;4m");

    // Mode 1002 (button-event tracking) reports drags with a button held, not bare hover.
    plain(&mut t, "\x1b[?1002h");
    assert_eq!(t.encode_mouse(drag), b"\x1b[<32;5;4M", "mode 1002 encodes left-drag as 32");
    assert_eq!(t.encode_mouse(hover), Vec::<u8>::new(), "mode 1002 does not report bare hover");

    // Mode 1003 (any-event tracking) reports both drags and bare hover (code 35).
    plain(&mut t, "\x1b[?1003h");
    assert_eq!(t.encode_mouse(drag), b"\x1b[<32;5;4M");
    assert_eq!(t.encode_mouse(hover), b"\x1b[<35;5;4M", "mode 1003 encodes hover motion as 35");
}

#[test]
fn the_mouse_without_sgr_uses_the_three_byte_form() {
    let mut t = screen(10, 5);
    plain(&mut t, "\x1b[?1000h");
    let click = Mouse { action: Action::Press, button: Button::Left, x: 2, y: 3, mods: Mods::default() };
    assert_eq!(t.encode_mouse(click), b"\x1b[M #$", "0x20+0, 0x20+3, 0x20+4");
}

#[test]
fn the_wheel_is_encoded_as_its_own_buttons() {
    let mut t = screen(10, 5);
    plain(&mut t, "\x1b[?1000h\x1b[?1006h");
    let up = Mouse { action: Action::Press, button: Button::WheelUp, x: 0, y: 0, mods: Mods::default() };
    assert_eq!(t.encode_mouse(up), b"\x1b[<64;1;1M");
    let down = Mouse { action: Action::Press, button: Button::WheelDown, x: 0, y: 0, mods: Mods::default() };
    assert_eq!(t.encode_mouse(down), b"\x1b[<65;1;1M");
}

#[test]
fn history_scrolls_up_and_back_to_the_live_screen() {
    let mut t = screen(10, 3);
    for i in 0..20 {
        plain(&mut t, &format!("line{i}\r\n"));
    }
    assert_eq!(t.viewport_offset(), 0);
    t.scroll(-5);
    assert_eq!(t.viewport_offset(), 5, "up into history");
    // The live screen's top row is line18; five rows up it is line13.
    assert_eq!(t.frame().line(0), "line13");
    t.scroll_to_bottom();
    assert_eq!(t.viewport_offset(), 0);
    assert_eq!(t.frame().line(0), "line18");
}

#[test]
fn a_selection_reads_back_its_text() {
    let mut t = screen(10, 3);
    plain(&mut t, "hello\r\nworld");
    assert_eq!(t.selection_text((0, 0), (4, 0)), "hello");
    assert_eq!(t.selection_text((0, 0), (4, 1)), "hello\nworld");
}

#[test]
fn a_word_selection_takes_whole_words_and_a_line_selection_whole_rows() {
    let mut t = screen(20, 3);
    plain(&mut t, "alpha beta gamma\r\nsecond line here");
    // A cell inside "beta" (column 8 is its "t"): the whole word either side.
    assert_eq!(t.text_grid_mode((0, 8), (0, 8), "word"), "beta");
    assert_eq!(t.text_grid((0, 8), (0, 8)), "t", "a cell selection is just that cell");
    // A line selection takes the row from its first to its last non-blank.
    assert_eq!(t.text_grid_mode((0, 8), (0, 8), "line"), "alpha beta gamma");
    // Across two rows, both rows whole.
    assert_eq!(t.text_grid_mode((0, 8), (1, 3), "line"), "alpha beta gamma\nsecond line here");
    // An unknown mode is a plain cell selection.
    assert_eq!(t.text_grid_mode((0, 0), (0, 4), "block"), "alpha");
    // The mode marks the selection the frame draws, too.
    t.select_grid_mode((0, 8), (0, 8), "word");
    let frame = t.frame();
    assert!(frame.cell(6, 0).unwrap().inverse, "the word starts at its first letter");
    assert!(!frame.cell(5, 0).unwrap().inverse, "and not at the blank before it");
}

#[test]
fn a_selection_marks_the_cells_it_covers() {
    let mut t = screen(10, 2);
    plain(&mut t, "abcde");
    t.set_selection(Some(((1, 0), (2, 0))));
    let frame = t.frame();
    assert!(!frame.cell(0, 0).unwrap().inverse);
    assert!(frame.cell(1, 0).unwrap().inverse);
    assert!(frame.cell(2, 0).unwrap().inverse);
    assert!(!frame.cell(3, 0).unwrap().inverse);
    t.set_selection(None);
    assert!(!t.frame().cell(1, 0).unwrap().inverse);
}

#[test]
fn the_alternate_screen_hides_the_primary_one() {
    let mut t = screen(10, 3);
    plain(&mut t, "primary");
    plain(&mut t, "\x1b[?1049h");
    plain(&mut t, "\x1b[2J\x1b[Halt");
    assert_eq!(t.frame().line(0), "alt");
    plain(&mut t, "\x1b[?1049l");
    assert_eq!(t.frame().line(0), "primary");
}

#[test]
fn a_hidden_cursor_is_not_drawn() {
    let mut t = screen(10, 2);
    assert!(t.frame().cursor.is_some());
    plain(&mut t, "\x1b[?25l");
    assert_eq!(t.frame().cursor, None);
}

#[test]
fn a_resize_keeps_the_size_the_pane_reports() {
    let mut t = screen(10, 2);
    t.resize(20, 5);
    assert_eq!(t.size(), (20, 5));
    let frame = t.frame();
    assert_eq!((frame.cols, frame.rows), (20, 5));
    assert_eq!(frame.cells.len(), 100);
}

#[test]
fn an_unterminated_synchronized_update_still_draws() {
    let mut t = screen(10, 2);
    plain(&mut t, "\x1b[?2026hheld");
    // Held for the update's timeout, then drawn: a lost end never freezes a pane.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(t.frame().line(0), "held");
}

#[test]
fn the_default_palette_is_the_ghostty_one() {
    let palette = palette(&Colors::default());
    assert_eq!(palette[1], [0xcc, 0x66, 0x66]);
    assert_eq!(palette[7], [0xc5, 0xc8, 0xc6]);
    assert_eq!(palette[16], [0, 0, 0]);
    assert_eq!(palette[231], [0xff, 0xff, 0xff]);
    assert_eq!(palette[232], [8, 8, 8]);
    assert_eq!(palette[255], [0xee, 0xee, 0xee]);
}

#[test]
fn a_program_set_palette_entry_is_drawn() {
    let mut t = screen(4, 1);
    plain(&mut t, "\x1b]4;1;#010203\x07\x1b[31mX");
    let frame = t.frame();
    assert_eq!(frame.palette[1], [1, 2, 3]);
    assert_eq!(frame.cell(0, 0).unwrap().fg, Some([1, 2, 3]));
}

#[test]
fn a_query_finds_every_occurrence_on_screen_and_in_history() {
    let mut t = screen(20, 3);
    // One line longer than the screen, so the whole query is on the screen.
    plain(&mut t, "first needle\r\nsecond needle\r\nthird needle");
    let found = t.find("needle");
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.iter().all(|m| m.len == 6));
    assert_eq!(t.find("NEEDLE").len(), 3, "case does not matter");
    assert!(t.find("").is_empty());

    // Scrollback history is searched even while the viewport is at the bottom (offset 0).
    let mut hist = screen(20, 3);
    plain(&mut hist, "old needle zero\r\n");
    for i in 1..15 {
        plain(&mut hist, &format!("filler line {i}\r\n"));
    }
    plain(&mut hist, "live needle now");
    assert_eq!(hist.viewport_offset(), 0);
    let matches = hist.find("needle");
    assert_eq!(matches.len(), 2, "finds both scrollback and live screen matches: {matches:?}");
    assert!(matches[0].line < 0, "first match is in scrollback history: {:?}", matches[0]);
    assert!(matches[1].line >= 0, "second match is on the live screen: {:?}", matches[1]);
}

#[test]
fn visit_frame_matches_frame_for_styles_wide_chars_selection_and_cursor() {
    let mut t = screen(8, 2);
    plain(&mut t, "\x1b[1;31m中\x1b[0ma\r\n\x1b[7mB\x1b[0m");
    t.set_selection(Some(((2, 0), (2, 0))));
    let frame = t.frame();
    let mut visited = vec![(String::new(), [0u8; 3], [0u8; 3], CellAttrs::default()); 16];
    let meta = t.visit_frame(|x, y, ch, extra, fg, bg, attrs| {
        let text = extra.map(str::to_owned).unwrap_or_else(|| ch.to_string());
        visited[y as usize * 8 + x as usize] = (text, fg, bg, attrs);
    });
    assert_eq!((meta.cols, meta.rows), (frame.cols, frame.rows));
    assert_eq!(meta.cursor, frame.cursor);
    assert_eq!(visited[0].0, "中");
    assert!(visited[0].3.bold);
    assert_eq!(visited[0].1, [0xcc, 0x66, 0x66]);
    assert_eq!(visited[1].0, " ");
    assert_eq!(visited[2].0, "a");
    assert!(visited[2].3.inverse, "selected cell is inverted");
    assert_eq!(visited[8].0, "B");
    assert!(visited[8].3.inverse, "SGR inverse cell is inverted");
}

#[test]
fn scrolling_to_a_grid_line_brings_it_into_view() {
    let mut t = screen(20, 3);
    for i in 0..20 {
        plain(&mut t, &format!("line{i}\r\n"));
    }
    // Grid row -10 is ten lines above the live screen's top.
    t.scroll_to_line(-10);
    assert_eq!(t.frame().line(0), "line8");
    t.scroll_to_line(0);
    assert_eq!(t.viewport_offset(), 0, "back to the live screen");
}

#[test]
fn select_all_covers_the_screen_and_the_history_above_it() {
    let mut t = screen(20, 2);
    for i in 0..5 {
        plain(&mut t, &format!("row{i}\r\n"));
    }
    let range = t.select_all().expect("a selection");
    let text = t.selection_text(range.0, range.1);
    assert!(text.contains("row0"), "{text:?}");
    assert!(text.contains("row4"), "{text:?}");
}

#[test]
fn the_scroll_metrics_say_how_much_history_there_is() {
    let mut t = screen(10, 3);
    for i in 0..10 {
        plain(&mut t, &format!("line{i}\r\n"));
    }
    let (history, screen_rows) = t.scroll_metrics();
    assert!(history >= 7, "the lines pushed off the top: {history}");
    assert_eq!(screen_rows, 3);
    assert!(!t.alternate());
    plain(&mut t, "\x1b[?1049h");
    assert!(t.alternate(), "a full-screen app has no history to walk");
}
