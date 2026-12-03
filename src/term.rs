//! One core terminal as a pane shows it: attach, feed bytes into a local
//! screen, encode keys and mouse for that screen's modes, and snapshot the
//! grid for drawing.

use serde_json::json;

use crate::core::{AUTOMATIC_INPUT, Core, DATA, RESIZE};
use crate::vt::{Frame, Key, Mods, Mouse, Terminal as Screen};

/// How much history a pane keeps locally (the core sends its own on attach).
const HISTORY_LINES: usize = 5000;
/// A cell in pixels, for the program's image and mouse-pixel reports. The TUI
/// draws no pixels, so any plausible cell does.
const CELL_PX: (u32, u32) = (10, 20);

pub struct View {
    pub address: String,
    /// The attach stream; None until `terminal.attach` answers.
    pub channel: Option<u32>,
    /// The stream takes terminal-generated replies as AUTOMATIC_INPUT, so the
    /// core doesn't mistake them for typing.
    pub automatic: bool,
    /// The request tag of the attach in flight.
    pub attaching: Option<u64>,
    pub screen: Screen,
    /// The pane's size in cells, as last told to the core.
    pub size: (u16, u16),
    /// Where the viewport sits: rows of history above the screen.
    pub offset: u32,
    /// A redraw is due (bytes arrived or the screen moved).
    pub dirty: bool,
    /// The program ended (the core closed the stream).
    pub ended: Option<String>,
    /// The terminal's title, for the tab bar.
    pub title: String,
    /// The default colors the theme gave this screen (foreground, background),
    /// as last handed to the emulator; `None` until a theme did.
    pub display: Option<(crate::vt::Rgb, crate::vt::Rgb)>,
}

impl View {
    pub fn new(address: &str, cols: u16, rows: u16) -> View {
        let (cols, rows) = (cols.max(1), rows.max(1));
        View {
            address: address.into(),
            channel: None,
            automatic: false,
            attaching: None,
            screen: Screen::new(cols, rows, HISTORY_LINES, CELL_PX),
            size: (cols, rows),
            offset: 0,
            dirty: true,
            ended: None,
            title: String::new(),
            display: None,
        }
    }

    /// The theme's terminal colors: what a blank cell is drawn on and what a
    /// program is told its default text is. The emulator takes them once (they
    /// answer the program's color queries), so they are only sent when the
    /// theme changes.
    pub fn set_theme_colors(&mut self, fg: crate::vt::Rgb, bg: crate::vt::Rgb) {
        if self.display == Some((fg, bg)) {
            return;
        }
        self.display = Some((fg, bg));
        self.screen.set_display(Some(fg), Some(bg), None, None);
        self.dirty = true;
    }

    /// Asks the core to stream this terminal, with the pane's current size.
    /// Returns the request tag whose reply names the channel.
    pub fn attach(&mut self, core: &Core) -> Option<u64> {
        if self.channel.is_some() || self.attaching.is_some() {
            return None;
        }
        let tag = core.new_tag();
        self.attaching = Some(tag);
        core.call(
            tag,
            "terminal.attach",
            json!({
                "terminal": self.address,
                "observe": false,
                "resize_notifications": true,
                "history": HISTORY_LINES,
                "cols": self.size.0,
                "rows": self.size.1,
            }),
        );
        Some(tag)
    }

    /// The core answered the attach: start reading its stream.
    pub fn attached(&mut self, channel: u32, automatic: bool) {
        self.attaching = None;
        self.channel = Some(channel);
        self.automatic = automatic;
        self.dirty = true;
    }

    /// Program bytes from the core.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.screen.write(bytes);
        self.dirty = true;
    }

    /// The pane changed size: resize the local screen and tell the core.
    pub fn resize(&mut self, core: &Core, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if (cols, rows) == self.size {
            return;
        }
        self.size = (cols, rows);
        self.screen.resize(cols, rows);
        if let Some(channel) = self.channel {
            let mut payload = cols.to_le_bytes().to_vec();
            payload.extend(rows.to_le_bytes());
            core.frame(channel, RESIZE, &payload);
        }
        self.dirty = true;
    }

    /// Types into the program: bytes already encoded for its modes.
    pub fn input(&self, core: &Core, bytes: &[u8]) {
        self.send(core, DATA, bytes);
    }

    /// Answers the program's queries: not typing, so marked automatic when
    /// the core's stream takes that.
    pub fn answer(&self, core: &Core, bytes: &[u8]) {
        self.send(core, if self.automatic { AUTOMATIC_INPUT } else { DATA }, bytes);
    }

    fn send(&self, core: &Core, kind: u8, bytes: &[u8]) {
        if let Some(channel) = self.channel
            && !bytes.is_empty()
        {
            core.frame(channel, kind, bytes);
        }
    }

    /// One key press, encoded for this screen's keyboard modes.
    pub fn key(&self, key: &Key, mods: Mods, text: &str) -> Vec<u8> {
        self.screen.encode_key(key, mods, text)
    }

    /// A mouse event at a cell, encoded for the program's tracking mode. Empty
    /// when the program didn't ask for it.
    pub fn mouse(&self, event: Mouse) -> Vec<u8> {
        self.screen.encode_mouse(event)
    }

    /// Whether the program takes the mouse (so a click is its, not ours).
    pub fn takes_mouse(&self) -> bool {
        self.screen.mouse_tracking()
    }

    pub fn scroll(&mut self, delta: i64) {
        self.screen.scroll(delta);
        self.offset = self.screen.viewport_offset();
        self.dirty = true;
    }

    pub fn scroll_to_top(&mut self) {
        self.screen.scroll_to_top();
        self.offset = self.screen.viewport_offset();
        self.dirty = true;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.screen.scroll_to_bottom();
        self.offset = self.screen.viewport_offset();
        self.dirty = true;
    }

    /// Scrolls the viewport so a grid row (0 the live screen's top, negative
    /// above it) is in view.
    pub fn scroll_to_line(&mut self, line: i32) {
        self.screen.scroll_to_line(line);
        self.offset = self.screen.viewport_offset();
        self.dirty = true;
    }

    /// Selects the whole screen and history; returns the range it marked.
    pub fn select_all(&mut self) -> Option<((u16, u16), (u16, u16))> {
        let range = self.screen.select_all();
        self.offset = self.screen.viewport_offset();
        self.dirty = true;
        range
    }

    /// Marks a selection in the frame; `None` clears it.
    pub fn select(&mut self, range: Option<((u16, u16), (u16, u16))>) {
        self.screen.set_selection(range);
        self.dirty = true;
    }

    /// The selected text, for the clipboard.
    pub fn selection_text(&self, range: ((u16, u16), (u16, u16))) -> String {
        self.screen.selection_text(range.0, range.1)
    }

    /// The screen as it should look right now.
    pub fn frame(&mut self) -> Frame {
        if self.dirty {
            self.dirty = false;
            self.title = self.screen.title();
        }
        self.screen.frame()
    }

    /// Visits every visible cell of the screen directly without allocating a
    /// `Frame` or per-cell `String`s.
    pub fn visit_frame(
        &mut self,
        draw_cell: impl FnMut(u16, u16, char, Option<&str>, crate::vt::Rgb, crate::vt::Rgb, crate::vt::CellAttrs),
    ) -> crate::vt::FrameMeta {
        if self.dirty {
            self.dirty = false;
            self.title = self.screen.title();
        }
        self.screen.visit_frame(draw_cell)
    }
}
