//! The terminal emulator every pane draws with, behind a safe `Terminal`:
//! feed it the program's bytes, read back a styled frame, encode keys and
//! mouse events for the modes the program set, walk the history.
//!
//! The parsing is `alacritty_terminal`'s (`Term` + `vte`): it keeps the grid,
//! the modes, the scrollback and the replies a program asks for. This module
//! maps that state to what a viewer draws, and turns key and mouse events back
//! into the bytes the program's modes expect.

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell as TermCell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::vte::ansi::{
    Color as AnsiColor, CursorShape, Handler, NamedColor, Processor, Rgb as AnsiRgb, StdSyncHandler,
};

pub type Rgb = [u8; 3];

/// The colors a screen starts with, before its viewer says its own: Ghostty's
/// defaults. The window always says its theme's, so these only stand in for a
/// screen nobody has shown yet.
pub const DEFAULT_FG: Rgb = [0xff, 0xff, 0xff];
pub const DEFAULT_BG: Rgb = [0x28, 0x2c, 0x34];

/// One cell as a viewer draws it. `None` colors mean the terminal's default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    /// Empty for a blank cell and for the tail of a wide character.
    pub text: String,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub inverse: bool,
    pub invisible: bool,
    /// The first half of a double-width character.
    pub wide: bool,
}

/// One occurrence of a search query: the grid row (0 the live screen's top,
/// negative above it), the column it starts at, and how many cells it spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub line: i32,
    pub col: u16,
    pub len: u16,
}

impl Match {
    /// Where it is on screen now: the cell to highlight, or None when the
    /// row is scrolled out of view.
    pub fn cell(&self, offset: u32) -> Option<(u16, u16)> {
        let y = self.line + offset as i32;
        (y >= 0).then_some((self.col, y as u16))
    }
}

/// The visible screen at one moment, top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
    /// Where the cursor is, when it is on screen and visible.
    pub cursor: Option<(u16, u16)>,
    pub default_fg: Rgb,
    pub default_bg: Rgb,
    pub palette: [Rgb; 256],
}

impl Frame {
    pub fn cell(&self, x: u16, y: u16) -> Option<&Cell> {
        (x < self.cols && y < self.rows).then(|| &self.cells[y as usize * self.cols as usize + x as usize])
    }

    /// Every row's text, trailing blanks trimmed.
    pub fn lines(&self) -> Vec<String> {
        (0..self.rows).map(|y| self.line(y)).collect()
    }

    /// The text of a row, trailing blanks trimmed: what a test reads back.
    pub fn line(&self, y: u16) -> String {
        (0..self.cols).filter_map(|x| self.cell(x, y)).map(|c| c.text.as_str()).collect::<String>().trim_end().into()
    }
}

type ColorRequest = Arc<dyn Fn(AnsiRgb) -> String + Send + Sync>;
type SizeRequest = Arc<dyn Fn(WindowSize) -> String + Send + Sync>;

/// What the program asked the terminal for that isn't drawn, kept in the
/// order it asked so replies come back in order.
enum Reply {
    /// Bytes the parser produced itself (device attributes, cursor position).
    Bytes(Vec<u8>),
    /// A palette entry or default color the program asked about.
    Color(usize, ColorRequest),
    /// The text area size in pixels.
    Size(SizeRequest),
}

#[derive(Default)]
struct HooksData {
    replies: Vec<Reply>,
    clipboard: Option<String>,
    title: String,
}

/// The listener `Term` reports to: query replies, the clipboard and the title.
#[derive(Default, Clone)]
struct Proxy(Arc<Mutex<HooksData>>);

impl EventListener for Proxy {
    fn send_event(&self, event: TermEvent) {
        let mut data = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match event {
            TermEvent::PtyWrite(text) => data.replies.push(Reply::Bytes(text.into_bytes())),
            TermEvent::ColorRequest(index, format) => data.replies.push(Reply::Color(index, format)),
            TermEvent::TextAreaSizeRequest(format) => data.replies.push(Reply::Size(format)),
            TermEvent::ClipboardStore(_, text) => data.clipboard = Some(text),
            TermEvent::Title(title) => data.title = title,
            TermEvent::ResetTitle => data.title.clear(),
            _ => {}
        }
    }
}

/// The screen size in cells, for `Term` and for its resizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Size {
    pub fn new(cols: u16, rows: u16) -> Size {
        Size { cols: cols.max(1) as usize, rows: rows.max(1) as usize }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

/// One parsed terminal.
pub struct Terminal {
    term: Term<Proxy>,
    hooks: Proxy,
    parser: Processor<StdSyncHandler>,
    /// The cell size in pixels, for the program's image and mouse-pixel reports.
    cell: (u32, u32),
    /// The viewer's defaults, until the program sets its own.
    default_fg: Rgb,
    default_bg: Rgb,
}

impl Terminal {
    /// `cell`: the cell size in pixels the program sees (for image and mouse
    /// pixel reports); the TUI knows it from the outer terminal's facts.
    pub fn new(cols: u16, rows: u16, scrollback_lines: usize, cell: (u32, u32)) -> Terminal {
        let hooks = Proxy::default();
        let config = TermConfig { scrolling_history: scrollback_lines, kitty_keyboard: true, ..TermConfig::default() };
        let term = Term::new(config, &Size::new(cols, rows), hooks.clone());
        let mut term =
            Terminal { term, hooks, parser: Processor::new(), cell, default_fg: DEFAULT_FG, default_bg: DEFAULT_BG };
        term.set_display(None, Some(DEFAULT_BG), None, Some(cell));
        term
    }

    /// The program's bytes.
    pub fn write(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.end_stale_sync();
    }

    /// A synchronized update whose end never came must not freeze the pane:
    /// once its timeout passes, what it buffered is drawn.
    fn end_stale_sync(&mut self) {
        let now = std::time::Instant::now();
        for _ in 0..8 {
            if self.parser.sync_timeout().sync_timeout().is_none_or(|at| at > now) {
                return;
            }
            self.parser.stop_sync(&mut self.term);
        }
    }

    /// Query replies (colors, sizes, device attributes) since the last call,
    /// in the order the program asked.
    pub fn take_responses(&mut self) -> Vec<u8> {
        let replies = std::mem::take(&mut self.hooks.0.lock().unwrap_or_else(|e| e.into_inner()).replies);
        let (cols, rows) = self.size();
        let (cw, ch) = self.cell;
        let window = WindowSize {
            num_lines: rows,
            num_cols: cols,
            cell_width: cw.min(u32::from(u16::MAX)) as u16,
            cell_height: ch.min(u32::from(u16::MAX)) as u16,
        };
        let mut out = Vec::new();
        for reply in replies {
            match reply {
                Reply::Bytes(bytes) => out.extend_from_slice(&bytes),
                Reply::Color(index, format) => out.extend_from_slice(format(self.color(index)).as_bytes()),
                Reply::Size(format) => out.extend_from_slice(format(window).as_bytes()),
            }
        }
        out
    }

    /// Text the program put on the clipboard (OSC 52) since the last call.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.hooks.0.lock().unwrap_or_else(|e| e.into_inner()).clipboard.take()
    }

    /// The title the program set.
    pub fn title(&self) -> String {
        self.hooks.0.lock().unwrap_or_else(|e| e.into_inner()).title.clone()
    }

    /// One color as the program sees it: what it set, else the viewer's default.
    fn color(&self, index: usize) -> AnsiRgb {
        let colors = self.term.colors();
        match index {
            256 => colors[NamedColor::Foreground].unwrap_or(to_ansi(self.default_fg)),
            257 => colors[NamedColor::Background].unwrap_or(to_ansi(self.default_bg)),
            258 => colors[NamedColor::Cursor].unwrap_or(to_ansi(self.default_fg)),
            i if i < 256 => colors[i].unwrap_or(to_ansi(default_palette(i))),
            _ => to_ansi(self.default_fg),
        }
    }

    /// Default colors and the cell size in pixels, as the outer terminal
    /// reports them. These answer the program's queries about its display.
    pub fn set_display(&mut self, fg: Option<Rgb>, bg: Option<Rgb>, cursor: Option<Rgb>, cell: Option<(u32, u32)>) {
        for (index, rgb) in [
            (NamedColor::Foreground as usize, fg),
            (NamedColor::Background as usize, bg),
            (NamedColor::Cursor as usize, cursor),
        ] {
            if let Some(rgb) = rgb {
                self.term.set_color(index, to_ansi(rgb));
            }
        }
        if let Some(rgb) = fg {
            self.default_fg = rgb;
        }
        if let Some(rgb) = bg {
            self.default_bg = rgb;
        }
        if let Some(cell) = cell {
            self.cell = cell;
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(Size::new(cols, rows));
    }

    pub fn size(&self) -> (u16, u16) {
        (self.term.columns() as u16, self.term.screen_lines() as u16)
    }

    /// The default colors in force: the viewer's when it gave them, else the
    /// built-in ones.
    pub fn display_colors(&self) -> (Rgb, Rgb) {
        let colors = self.term.colors();
        (
            colors[NamedColor::Foreground].map_or(self.default_fg, to_rgb),
            colors[NamedColor::Background].map_or(self.default_bg, to_rgb),
        )
    }

    /// A DEC private mode (1000: mouse clicks, 1004: focus, 2004: bracketed paste).
    pub fn dec_mode(&self, mode: u16) -> bool {
        let on = self.term.mode();
        match mode {
            1000 => on.contains(TermMode::MOUSE_REPORT_CLICK),
            1002 => on.contains(TermMode::MOUSE_DRAG),
            1003 => on.contains(TermMode::MOUSE_MOTION),
            1004 => on.contains(TermMode::FOCUS_IN_OUT),
            1006 => on.contains(TermMode::SGR_MOUSE),
            1007 => on.contains(TermMode::ALTERNATE_SCROLL),
            2004 => on.contains(TermMode::BRACKETED_PASTE),
            _ => false,
        }
    }

    /// Whether the program asked for the mouse at all.
    pub fn mouse_tracking(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// A key press encoded for the program's keyboard modes. `text` is what
    /// the key types with these modifiers (empty for control chords).
    ///
    /// With Kitty's protocol on, the program is asking to be told the key, not
    /// the text it types: a plain letter still types itself, but a modified
    /// key, Esc and the function keys are named, so a program can tell them
    /// apart (Esc from ctrl+[, Enter from ctrl+m). `text` is then left to the
    /// key, because what was typed is what the program reads.
    pub fn encode_key(&self, key: &Key, mods: Mods, text: &str) -> Vec<u8> {
        let mode = *self.term.mode();
        let kitty = mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL);
        if kitty && (mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC) || mods != Mods::default() || key.is_escape()) {
            // CSI code[:shifted];mods[:event] u, as Kitty's protocol names it.
            // `code` is the key's own codepoint and `:shifted` is what the
            // key types shifted, which a layout can tell apart from the key.
            let (base, typed) = match key {
                Key::Char(c) if c.is_ascii_alphabetic() => (u32::from(c.to_ascii_lowercase()), u32::from(*c)),
                _ => (key.codepoint(), key.codepoint()),
            };
            let mut seq = format!("\x1b[{base}");
            if mods.shift && typed != base {
                seq.push_str(&format!(":{typed}"));
            }
            let modifier = 1 + u32::from(mods.bits());
            if modifier > 1 {
                seq.push_str(&format!(";{modifier}"));
            }
            if mode.contains(TermMode::REPORT_EVENT_TYPES) {
                seq.push_str(":1");
            }
            seq.push('u');
            return seq.into_bytes();
        }
        let mut out = Vec::new();
        if mods.alt {
            out.push(0x1b);
        }
        match key {
            Key::Char(c) => {
                if mods.ctrl {
                    out.push(ctrl_byte(*c).unwrap_or(c.to_ascii_lowercase() as u8));
                } else if !text.is_empty() {
                    out.extend_from_slice(text.as_bytes());
                } else {
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
            Key::Named(named) => out.extend_from_slice(&named.encode(mods, mode)),
        }
        out
    }

    /// A mouse event encoded for the program's tracking mode and format, at a
    /// cell. Empty when the program didn't ask for this event.
    pub fn encode_mouse(&self, event: Mouse) -> Vec<u8> {
        let mode = *self.term.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) {
            return Vec::new();
        }
        let (cols, rows) = self.size();
        let (x, y) = (event.x.min(cols.saturating_sub(1)), event.y.min(rows.saturating_sub(1)));
        let mut mods = 0u8;
        if event.mods.shift {
            mods |= 4;
        }
        if event.mods.alt {
            mods |= 8;
        }
        if event.mods.ctrl {
            mods |= 16;
        }
        let (code, press) = match event.action {
            Action::Press => (event.button.code(), true),
            Action::Release => (event.button.code(), false),
            Action::Motion => {
                let button_held = !matches!(event.button, Button::None);
                let allowed = if button_held {
                    mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
                } else {
                    mode.contains(TermMode::MOUSE_MOTION)
                };
                if !allowed {
                    return Vec::new();
                }
                let btn = if button_held { event.button.code() } else { 3 };
                (btn + 32, true)
            }
        };
        if mode.contains(TermMode::SGR_MOUSE) {
            let last = if press { 'M' } else { 'm' };
            format!("\x1b[<{};{};{}{last}", code + mods, u32::from(x) + 1, u32::from(y) + 1).into_bytes()
        } else {
            // X10 encoding: three bytes offset by 32; release names button 3.
            let code = if press { code } else { 3 };
            let mut out = b"\x1b[M".to_vec();
            out.extend_from_slice(&[32 + code + mods, 33 + x as u8, 33 + y as u8]);
            out
        }
    }

    /// Rows of history above the first visible row (0 at the live screen).
    pub fn viewport_offset(&self) -> u32 {
        self.term.grid().display_offset() as u32
    }

    /// How many rows of history there are, and how many are on screen.
    pub fn scroll_metrics(&self) -> (u32, u32) {
        let history = self.term.grid().history_size() as u32;
        let screen = self.term.screen_lines() as u32;
        (history, screen)
    }

    /// Whether the program is on the alternate screen (a full-screen app: no
    /// history to walk, and nothing to search above it).
    pub fn alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// The viewport's top row in grid coordinates: 0 is the oldest retained
    /// line, so a position in history stays put as output arrives.
    pub fn viewport_top(&self) -> i32 {
        -(self.term.grid().display_offset() as i32)
    }

    /// A row's text, in grid coordinates: 0 is the live screen's top row,
    /// negative rows are history. Wide characters count once.
    pub fn row_text(&self, line: i32) -> Option<String> {
        let history = self.term.grid().history_size() as i32;
        let screen = self.term.screen_lines() as i32;
        if line < -history || line >= screen {
            return None;
        }
        let row = &self.term.grid()[Line(line)];
        let mut out = String::new();
        for column in 0..self.term.columns() {
            let cell = &row[Column(column)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) {
                continue;
            }
            out.push(cell.c);
            if let Some(extra) = cell.zerowidth() {
                out.extend(extra);
            }
        }
        Some(out.trim_end().to_string())
    }

    /// Every occurrence of `needle` in the visible screen and the history
    /// above it, as a match per line. Case folding is Unicode lowercase, with
    /// an allocation-free fast path for ASCII characters.
    pub fn find(&self, needle: &str) -> Vec<Match> {
        if needle.is_empty() {
            return Vec::new();
        }
        let lower: Vec<char> = needle.to_lowercase().chars().collect();
        let needle_len = lower.len();
        let first_needle = lower[0];
        let mut out = Vec::new();
        let grid = self.term.grid();
        let cols = self.term.columns();
        let history = grid.history_size() as i32;
        let screen = self.term.screen_lines() as i32;
        let mut folded: Vec<char> = Vec::with_capacity(cols);
        let mut owner: Vec<u16> = Vec::with_capacity(cols);
        for line in -history..screen {
            let row = &grid[Line(line)];
            folded.clear();
            owner.clear();
            let mut visual_col = 0u16;
            for column in 0..cols {
                let cell = &row[Column(column)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) {
                    continue;
                }
                let c = cell.c;
                if c.is_ascii() {
                    folded.push(c.to_ascii_lowercase());
                    owner.push(visual_col);
                } else {
                    for low in c.to_lowercase() {
                        folded.push(low);
                        owner.push(visual_col);
                    }
                }
                if let Some(extra) = cell.zerowidth() {
                    for &ec in extra {
                        if ec.is_ascii() {
                            folded.push(ec.to_ascii_lowercase());
                            owner.push(visual_col);
                        } else {
                            for low in ec.to_lowercase() {
                                folded.push(low);
                                owner.push(visual_col);
                            }
                        }
                    }
                }
                visual_col += 1;
            }
            // Trim trailing spaces so matching matches `row_text` semantics.
            while folded.last() == Some(&' ') {
                folded.pop();
                owner.pop();
            }
            let mut at = 0;
            while at + needle_len <= folded.len() {
                if folded[at] == first_needle && folded[at..at + needle_len] == lower[..] {
                    let first = owner[at];
                    let last = owner[at + needle_len - 1];
                    out.push(Match { line, col: first, len: last - first + 1 });
                    at += needle_len;
                } else {
                    at += 1;
                }
            }
        }
        out
    }

    /// Scrolls the viewport so `line` (grid coordinates, 0 the live screen's
    /// top) is in view.
    pub fn scroll_to_line(&mut self, line: i32) {
        let history = self.term.grid().history_size() as i32;
        let want = (-line).clamp(0, history);
        let now = self.term.grid().display_offset() as i32;
        self.term.scroll_display(Scroll::Delta(want - now));
    }

    /// Selects the whole screen and scrollback (or only the alternate screen).
    /// The range is in screen cells, as `set_selection` takes it, with the
    /// viewport scrolled to the oldest line.
    pub fn select_all(&mut self) -> Option<((u16, u16), (u16, u16))> {
        let (cols, rows) = self.size();
        if self.alternate() {
            let range = ((0, 0), (cols.saturating_sub(1), rows.saturating_sub(1)));
            self.set_selection(Some(range));
            return Some(range);
        }
        let history = self.term.grid().history_size() as u32;
        self.term.scroll_display(Scroll::Top);
        // Screen cell row 0 is the oldest line once scrolled to the top.
        let span = (history + rows as u32).saturating_sub(1).min(u16::MAX as u32) as u16;
        let range = ((0, 0), (cols.saturating_sub(1), span));
        self.set_selection(Some(range));
        Some(range)
    }

    /// The cursor's grid row and column (0 the live screen's top).
    pub fn cursor_grid(&self) -> (i32, u16) {
        let content = self.term.renderable_content();
        let line = content.cursor.point.line.0 + content.display_offset as i32;
        (line, content.cursor.point.column.0 as u16)
    }

    /// The grid row of a screen cell in the viewport now.
    pub fn cell_grid_row(&self, y: u16) -> i32 {
        y as i32 - self.term.grid().display_offset() as i32
    }

    /// Marks a selection between two grid points, and returns the screen-cell
    /// range it is drawn as now (None when it is scrolled out of view).
    pub fn select_grid(&mut self, anchor: (i32, u16), end: (i32, u16)) -> Option<((u16, u16), (u16, u16))> {
        self.select_grid_mode(anchor, end, "cell")
    }

    /// Marks a selection between two grid points with a mode: `cell` (the
    /// default), `word` (a whole word either side) or `line` (whole rows).
    pub fn select_grid_mode(&mut self, anchor: (i32, u16), end: (i32, u16), mode: &str) -> Option<((u16, u16), (u16, u16))> {
        self.term.selection = Some(self.marked(anchor, end, mode));
        let offset = self.term.grid().display_offset() as i32;
        let to_cell = |(line, col): (i32, u16)| (col, (line + offset) as u16);
        let (start, stop) = if anchor <= end { (anchor, end) } else { (end, anchor) };
        Some((to_cell(start), to_cell(stop)))
    }

    /// The text between two grid points, as a `cell` selection covers it.
    pub fn text_grid(&self, anchor: (i32, u16), end: (i32, u16)) -> String {
        self.text_grid_mode(anchor, end, "cell")
    }

    /// The row and column of a point in the viewport, in grid coordinates.
    pub fn grid_point(&self, cell: (u16, u16)) -> (i32, u16) {
        (cell.1 as i32 - self.term.grid().display_offset() as i32, cell.0)
    }

    /// Moves the viewport `delta` rows (negative is up, into history).
    pub fn scroll(&mut self, delta: i64) {
        let history = self.term.grid().history_size() as i64;
        // A positive display offset shows older lines, so up is a positive delta here.
        let step = delta.saturating_neg().clamp(-history, history) as i32;
        if step != 0 {
            self.term.scroll_display(Scroll::Delta(step));
        }
    }

    /// Scrolls to the oldest line in scrollback history.
    pub fn scroll_to_top(&mut self) {
        self.term.scroll_display(Scroll::Top);
    }

    /// Scrolls back to the live screen.
    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// Selects `start`..=`end` (inclusive, in screen cells) so the frame marks
    /// the cells; `None` clears it.
    pub fn set_selection(&mut self, range: Option<((u16, u16), (u16, u16))>) {
        self.term.selection = range.and_then(|(start, end)| self.selection(start, end));
    }

    /// The text of a selection, for the clipboard: a wrapped line is one line
    /// of text, trailing blanks are trimmed, and rows are newline-separated.
    pub fn selection_text(&self, start: (u16, u16), end: (u16, u16)) -> String {
        let Some(selection) = self.selection(start, end) else { return String::new() };
        self.text_of(selection)
    }

    /// The text between two grid points as a `mode` selection covers it:
    /// `cell` exactly the range, `word` the whole words either side, `line`
    /// the whole rows.
    pub fn text_grid_mode(&self, anchor: (i32, u16), end: (i32, u16), mode: &str) -> String {
        self.text_of(self.marked(anchor, end, mode))
    }

    /// The selection `mode` makes between two grid points.
    fn marked(&self, anchor: (i32, u16), end: (i32, u16), mode: &str) -> Selection {
        let kind = match mode {
            "word" => SelectionType::Semantic,
            "line" => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        let offset = self.term.grid().display_offset() as i32;
        let (start, stop) = if anchor <= end { (anchor, end) } else { (end, anchor) };
        let point = |(line, col): (i32, u16)| GridPoint::new(Line(line - offset), Column(col as usize));
        let mut selection = Selection::new(kind, point(start), Side::Left);
        selection.update(point(stop), Side::Right);
        selection
    }

    fn text_of(&self, selection: Selection) -> String {
        let Some(range) = selection.to_range(&self.term) else { return String::new() };
        let grid = self.term.grid();
        let cols = self.term.columns();
        let mut out = String::new();
        for line in (range.start.line.0..=range.end.line.0).map(Line) {
            let first = if line == range.start.line { range.start.column.0 } else { 0 };
            let last = if line == range.end.line { range.end.column.0 } else { cols - 1 };
            let mut row = String::new();
            for column in (first..=last.min(cols - 1)).map(Column) {
                let cell = &grid[line][column];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                row.push(cell.c);
                if let Some(extra) = cell.zerowidth() {
                    row.extend(extra);
                }
            }
            out.push_str(row.trim_end());
            // A line that wrapped is one line of text, not two.
            let wrapped = grid[line][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            if !wrapped && line != range.end.line {
                out.push('\n');
            }
        }
        out
    }

    /// The selection between two screen cells, in the grid's coordinates.
    fn selection(&self, start: (u16, u16), end: (u16, u16)) -> Option<Selection> {
        let offset = self.term.grid().display_offset();
        let point = |(x, y): (u16, u16)| GridPoint::new(Line(i32::from(y) - offset as i32), Column(x as usize));
        let (mut start, mut end) = (point(start), point(end));
        if start > end {
            std::mem::swap(&mut start, &mut end);
        }
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        Some(selection)
    }

    /// Visits every visible cell of the screen without allocating a `Frame` or
    /// per-cell `String`s. Used by the TUI renderer to draw directly into the
    /// ratatui buffer with zero heap allocations on the common path.
    pub fn visit_frame(
        &mut self,
        mut draw_cell: impl FnMut(u16, u16, char, Option<&str>, Rgb, Rgb, CellAttrs),
    ) -> FrameMeta {
        self.end_stale_sync();
        let (cols, rows) = self.size();
        let colors = self.term.colors();
        let default_fg = colors[NamedColor::Foreground].map_or(self.default_fg, to_rgb);
        let default_bg = colors[NamedColor::Background].map_or(self.default_bg, to_rgb);
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        let mut cursor = None;
        if content.cursor.shape != CursorShape::Hidden {
            let x = content.cursor.point.column.0 as i32;
            let y = content.cursor.point.line.0 + offset;
            if x >= 0 && y >= 0 && x < i32::from(cols) && y < i32::from(rows) {
                cursor = Some((x as u16, y as u16));
            }
        }
        let mut combined = String::new();
        for indexed in content.display_iter {
            let x = indexed.point.column.0 as u16;
            let y_i32 = indexed.point.line.0 + offset;
            if x >= cols || y_i32 < 0 || y_i32 >= i32::from(rows) {
                continue;
            }
            let y = y_i32 as u16;
            let cell = indexed.cell;
            let flags = cell.flags;
            let selected = content.selection.is_some_and(|s| s.contains(indexed.point));
            let hidden = flags.contains(Flags::HIDDEN);
            let bg = match cell.bg {
                AnsiColor::Named(NamedColor::Background) => default_bg,
                other => resolve_fast(other, colors, default_fg, default_bg, false).unwrap_or(default_bg),
            };
            let fg = if hidden {
                bg
            } else {
                match cell.fg {
                    AnsiColor::Named(NamedColor::Foreground) => default_fg,
                    other => resolve_fast(other, colors, default_fg, default_bg, true).unwrap_or(default_fg),
                }
            };
            let attrs = CellAttrs {
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strikethrough: flags.contains(Flags::STRIKEOUT),
                inverse: flags.contains(Flags::INVERSE) ^ selected,
            };
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) || hidden {
                draw_cell(x, y, ' ', None, fg, bg, attrs);
            } else if let Some(extra) = cell.zerowidth() {
                combined.clear();
                combined.push(cell.c);
                combined.extend(extra);
                draw_cell(x, y, cell.c, Some(combined.as_str()), fg, bg, attrs);
            } else {
                draw_cell(x, y, cell.c, None, fg, bg, attrs);
            }
        }
        FrameMeta { cols, rows, default_fg, default_bg, cursor }
    }

    /// The screen as cells with their styles.
    pub fn frame(&mut self) -> Frame {
        self.end_stale_sync();
        let (cols, rows) = self.size();
        let colors = *self.term.colors();
        let default_fg = colors[NamedColor::Foreground].map_or(self.default_fg, to_rgb);
        let default_bg = colors[NamedColor::Background].map_or(self.default_bg, to_rgb);
        let palette = palette(&colors);
        let mut cells = Vec::with_capacity(cols as usize * rows as usize);
        let mut cursor = None;
        {
            let content = self.term.renderable_content();
            let offset = content.display_offset as i32;
            for indexed in content.display_iter {
                let selected = content.selection.is_some_and(|s| s.contains(indexed.point));
                let mut cell = read_cell(indexed.cell, &colors, &palette, default_fg, default_bg);
                // A selected cell draws as its own inverse, as the app shows it.
                cell.inverse ^= selected;
                cells.push(cell);
            }
            if content.cursor.shape != CursorShape::Hidden {
                let x = content.cursor.point.column.0 as i32;
                let y = content.cursor.point.line.0 + offset;
                if x >= 0 && y >= 0 && x < i32::from(cols) && y < i32::from(rows) {
                    cursor = Some((x as u16, y as u16));
                }
            }
        }
        // A row shorter than the screen still fills its place in the grid.
        cells.resize(cols as usize * rows as usize, Cell::default());
        Frame { cols, rows, cells, cursor, default_fg, default_bg, palette }
    }
}

/// A key press: a character, or a key that types nothing on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// A character key, as its unshifted form (Shift is in `Mods`).
    Char(char),
    Named(NamedKey),
}

impl Key {
    fn codepoint(&self) -> u32 {
        match self {
            Key::Char(c) => u32::from(*c),
            Key::Named(named) => named.codepoint(),
        }
    }

    fn is_escape(&self) -> bool {
        matches!(self, Key::Named(NamedKey::Escape))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedKey {
    Enter,
    Tab,
    Backspace,
    Escape,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Function(u8),
}

impl NamedKey {
    /// The codepoint Kitty's keyboard protocol names this key by.
    fn codepoint(self) -> u32 {
        match self {
            NamedKey::Enter => 13,
            NamedKey::Tab => 9,
            NamedKey::Backspace => 127,
            NamedKey::Escape => 27,
            NamedKey::Delete => 0xffff,
            NamedKey::Insert => 0xfffd,
            NamedKey::Home => 0xff50,
            NamedKey::End => 0xff57,
            NamedKey::PageUp => 0xff55,
            NamedKey::PageDown => 0xff56,
            NamedKey::Up => 0xff52,
            NamedKey::Down => 0xff54,
            NamedKey::Left => 0xff51,
            NamedKey::Right => 0xff53,
            NamedKey::Function(n) => 0xffbe + u32::from(n) - 1,
        }
    }

    /// The bytes for this key in a legacy terminal, honoring the cursor-key
    /// mode the program set and the modifiers on the press.
    pub(crate) fn encode_for(self, mods: Mods, mode: TermMode) -> Vec<u8> {
        self.encode(mods, mode)
    }

    fn encode(self, mods: Mods, mode: TermMode) -> Vec<u8> {
        let modifier = 1 + u32::from(mods.bits());
        let tilde = |code: u32| {
            if modifier > 1 { format!("\x1b[{code};{modifier}~") } else { format!("\x1b[{code}~") }.into_bytes()
        };
        // Home, End and the arrows move to the SS3 form in application mode.
        let cursor = |letter: char, plain: &str, app: &str| {
            if modifier > 1 {
                format!("\x1b[1;{modifier}{letter}").into_bytes()
            } else if mode.contains(TermMode::APP_CURSOR) {
                app.as_bytes().to_vec()
            } else {
                plain.as_bytes().to_vec()
            }
        };
        match self {
            NamedKey::Enter => b"\r".to_vec(),
            NamedKey::Tab => {
                if mods.shift {
                    b"\x1b[Z".to_vec()
                } else {
                    b"\t".to_vec()
                }
            }
            NamedKey::Backspace => vec![if mods.ctrl { 0x08 } else { 0x7f }],
            NamedKey::Escape => b"\x1b".to_vec(),
            NamedKey::Delete => tilde(3),
            NamedKey::Insert => tilde(2),
            NamedKey::PageUp => tilde(5),
            NamedKey::PageDown => tilde(6),
            NamedKey::Home => cursor('H', "\x1b[H", "\x1bOH"),
            NamedKey::End => cursor('F', "\x1b[F", "\x1bOF"),
            NamedKey::Up => cursor('A', "\x1b[A", "\x1bOA"),
            NamedKey::Down => cursor('B', "\x1b[B", "\x1bOB"),
            NamedKey::Right => cursor('C', "\x1b[C", "\x1bOC"),
            NamedKey::Left => cursor('D', "\x1b[D", "\x1bOD"),
            NamedKey::Function(n) => match n {
                1..=4 => {
                    let letter = ['P', 'Q', 'R', 'S'][usize::from(n) - 1];
                    if modifier > 1 {
                        format!("\x1b[1;{modifier}{letter}").into_bytes()
                    } else {
                        format!("\x1bO{letter}").into_bytes()
                    }
                }
                5 => tilde(15),
                6 => tilde(17),
                7 => tilde(18),
                8 => tilde(19),
                9 => tilde(20),
                10 => tilde(21),
                11 => tilde(23),
                12 => tilde(24),
                _ => Vec::new(),
            },
        }
    }
}

/// The modifiers on a key or mouse event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Mods {
    /// Kitty's modifier bits: shift 1, alt 2, ctrl 4.
    pub fn bits(self) -> u8 {
        (self.shift as u8) | (self.alt as u8) << 1 | (self.ctrl as u8) << 2
    }
}

/// The control byte a Ctrl+character types, when it has one.
fn ctrl_byte(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        'a'..='z' => Some(c.to_ascii_lowercase() as u8 & 0x1f),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '7' | '/' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// A mouse event at a cell: 0,0 is the top left of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub action: Action,
    pub button: Button,
    pub x: u16,
    pub y: u16,
    pub mods: Mods,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press,
    Release,
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    None,
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

impl Button {
    fn code(self) -> u8 {
        match self {
            Button::None | Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
            Button::WheelUp => 64,
            Button::WheelDown => 65,
        }
    }
}

/// One cell of the grid, with the colors it draws in.
fn read_cell(cell: &TermCell, colors: &Colors, palette: &[Rgb; 256], default_fg: Rgb, default_bg: Rgb) -> Cell {
    let flags = cell.flags;
    let mut text = String::new();
    if !flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) {
        text.push(cell.c);
        if let Some(extra) = cell.zerowidth() {
            text.extend(extra);
        }
    }
    Cell {
        text,
        fg: resolve(cell.fg, colors, palette, default_fg, default_bg, true),
        bg: resolve(cell.bg, colors, palette, default_fg, default_bg, false),
        bold: flags.contains(Flags::BOLD),
        italic: flags.contains(Flags::ITALIC),
        faint: flags.contains(Flags::DIM),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        strikethrough: flags.contains(Flags::STRIKEOUT),
        inverse: flags.contains(Flags::INVERSE),
        invisible: flags.contains(Flags::HIDDEN),
        wide: flags.contains(Flags::WIDE_CHAR),
    }
}

/// Lightweight style flags passed to [`Terminal::visit_frame`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellAttrs {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub inverse: bool,
}

/// Frame dimensions, default colors and cursor returned by [`Terminal::visit_frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameMeta {
    pub cols: u16,
    pub rows: u16,
    pub default_fg: Rgb,
    pub default_bg: Rgb,
    pub cursor: Option<(u16, u16)>,
}

/// Direct color resolution without materializing a 256-entry palette array.
#[inline]
fn resolve_fast(
    color: AnsiColor,
    colors: &Colors,
    default_fg: Rgb,
    default_bg: Rgb,
    foreground: bool,
) -> Option<Rgb> {
    match color {
        AnsiColor::Spec(rgb) => Some(to_rgb(rgb)),
        AnsiColor::Indexed(index) => {
            let index = usize::from(index);
            Some(colors[index].map_or_else(|| default_palette(index), to_rgb))
        }
        AnsiColor::Named(named) => match named {
            NamedColor::Foreground => (!foreground).then_some(default_fg),
            NamedColor::Background => foreground.then_some(default_bg),
            NamedColor::Cursor => Some(colors[named].map_or(default_fg, to_rgb)),
            NamedColor::BrightForeground => Some(colors[15].map_or_else(|| default_palette(15), to_rgb)),
            NamedColor::DimForeground => Some(dim(colors[NamedColor::Foreground].map_or(default_fg, to_rgb))),
            NamedColor::DimBlack
            | NamedColor::DimRed
            | NamedColor::DimGreen
            | NamedColor::DimYellow
            | NamedColor::DimBlue
            | NamedColor::DimMagenta
            | NamedColor::DimCyan
            | NamedColor::DimWhite => {
                let base = named as usize - NamedColor::DimBlack as usize;
                Some(colors[named].map_or_else(|| dim(colors[base].map_or_else(|| default_palette(base), to_rgb)), to_rgb))
            }
            other => {
                let index = other as usize;
                if index < 16 {
                    Some(colors[index].map_or_else(|| default_palette(index), to_rgb))
                } else {
                    Some(default_fg)
                }
            }
        },
    }
}

/// A cell color as RGB; `None` when it is the terminal's default of its kind.
fn resolve(
    color: AnsiColor,
    colors: &Colors,
    palette: &[Rgb; 256],
    default_fg: Rgb,
    default_bg: Rgb,
    foreground: bool,
) -> Option<Rgb> {
    match color {
        AnsiColor::Spec(rgb) => Some(to_rgb(rgb)),
        AnsiColor::Indexed(index) => {
            let index = usize::from(index);
            Some(colors[index].map_or(palette[index], to_rgb))
        }
        AnsiColor::Named(named) => match named {
            NamedColor::Foreground => (!foreground).then_some(default_fg),
            NamedColor::Background => foreground.then_some(default_bg),
            NamedColor::Cursor => Some(colors[named].map_or(default_fg, to_rgb)),
            NamedColor::BrightForeground => Some(palette[15]),
            NamedColor::DimForeground => Some(dim(colors[NamedColor::Foreground].map_or(default_fg, to_rgb))),
            NamedColor::DimBlack
            | NamedColor::DimRed
            | NamedColor::DimGreen
            | NamedColor::DimYellow
            | NamedColor::DimBlue
            | NamedColor::DimMagenta
            | NamedColor::DimCyan
            | NamedColor::DimWhite => {
                let base = named as usize - NamedColor::DimBlack as usize;
                Some(colors[named].map_or(dim(palette[base]), to_rgb))
            }
            other => {
                let index = other as usize;
                if index < 16 { Some(palette[index]) } else { Some(default_fg) }
            }
        },
    }
}

/// The 256-color palette as this terminal has it: what the program set, else
/// the terminal's own.
fn palette(colors: &Colors) -> [Rgb; 256] {
    let mut out = [DEFAULT_FG; 256];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = colors[index].map_or(default_palette(index), to_rgb);
    }
    out
}

/// The 256-color palette every terminal starts with, as Ghostty has it.
fn default_palette(index: usize) -> Rgb {
    match index {
        0 => [0x1d, 0x1f, 0x21],
        1 => [0xcc, 0x66, 0x66],
        2 => [0xb5, 0xbd, 0x68],
        3 => [0xf0, 0xc6, 0x74],
        4 => [0x81, 0xa2, 0xbe],
        5 => [0xb2, 0x94, 0xbb],
        6 => [0x8a, 0xbe, 0xb7],
        7 => [0xc5, 0xc8, 0xc6],
        8 => [0x66, 0x66, 0x66],
        9 => [0xd5, 0x4e, 0x53],
        10 => [0xb9, 0xca, 0x4a],
        11 => [0xe7, 0xc5, 0x47],
        12 => [0x7a, 0xa6, 0xda],
        13 => [0xc3, 0x97, 0xd8],
        14 => [0x70, 0xc0, 0xb1],
        15 => [0xea, 0xea, 0xea],
        16..=231 => {
            let n = index - 16;
            let channel = |v: usize| if v == 0 { 0 } else { (v * 40 + 55) as u8 };
            [channel(n / 36), channel((n / 6) % 6), channel(n % 6)]
        }
        232..=255 => {
            let v = ((index - 232) * 10 + 8) as u8;
            [v, v, v]
        }
        _ => DEFAULT_FG,
    }
}

/// A color drawn faint: Ghostty halves it.
fn dim([r, g, b]: Rgb) -> Rgb {
    [r / 2, g / 2, b / 2]
}

fn to_rgb(c: AnsiRgb) -> Rgb {
    [c.r, c.g, c.b]
}

fn to_ansi([r, g, b]: Rgb) -> AnsiRgb {
    AnsiRgb { r, g, b }
}

#[cfg(test)]
mod tests;
