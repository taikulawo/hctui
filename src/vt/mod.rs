//! libghostty-vt, the terminal emulator the panes draw with, behind a safe
//! `Terminal`: feed it the program's bytes, read back a styled frame, encode
//! keys and mouse events for the modes the program set, walk the history.

mod ffi;

use std::ffi::c_void;
use std::ptr;

pub use crate::vt::ffi::{MODS_ALT, MODS_CTRL, MODS_SHIFT, key, mouse};

pub type Rgb = [u8; 3];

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
}

/// What the terminal answers on the program's behalf.
#[derive(Default)]
struct Hooks {
    responses: Vec<u8>,
    title_changed: bool,
    cell: (u32, u32),
    dark: bool,
}

/// One parsed terminal. Owns its libghostty handle.
pub struct Terminal {
    raw: ffi::Terminal,
    hooks: Box<Hooks>,
    state: ffi::RenderState,
    rows: ffi::RowIterator,
    cells: ffi::RowCells,
    keys: ffi::KeyEncoder,
    key_event: ffi::KeyEvent,
    mouse: ffi::MouseEncoder,
    mouse_event: ffi::MouseEvent,
}

// Only touched through `&mut self`; libghostty keeps no thread state.
unsafe impl Send for Terminal {}

extern "C" fn on_write_pty(_: ffi::Terminal, ud: *mut c_void, data: *const u8, len: usize) {
    let hooks = unsafe { &mut *ud.cast::<Hooks>() };
    hooks.responses.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len) });
}

extern "C" fn on_title_changed(_: ffi::Terminal, ud: *mut c_void) {
    unsafe { (*ud.cast::<Hooks>()).title_changed = true };
}

extern "C" fn on_size(t: ffi::Terminal, ud: *mut c_void, out: *mut ffi::SizeReport) -> bool {
    let hooks = unsafe { &*ud.cast::<Hooks>() };
    let (mut cols, mut rows) = (0u16, 0u16);
    unsafe {
        ffi::ghostty_terminal_get(t, ffi::DATA_COLS, (&raw mut cols).cast());
        ffi::ghostty_terminal_get(t, ffi::DATA_ROWS, (&raw mut rows).cast());
        *out = ffi::SizeReport { rows, columns: cols, cell_width: hooks.cell.0, cell_height: hooks.cell.1 };
    }
    true
}

extern "C" fn on_color_scheme(_: ffi::Terminal, ud: *mut c_void, out: *mut i32) -> bool {
    let hooks = unsafe { &*ud.cast::<Hooks>() };
    unsafe { *out = hooks.dark as i32 };
    true
}

/// Answers like Ghostty: `CSI ? 62 ; 22 c`.
extern "C" fn on_device_attributes(_: ffi::Terminal, _: *mut c_void, out: *mut ffi::DeviceAttributes) -> bool {
    let mut features = [0u16; 64];
    features[0] = 22;
    unsafe {
        *out = ffi::DeviceAttributes {
            conformance_level: 62,
            features,
            num_features: 1,
            device_type: 1,
            firmware_version: 10,
            rom_cartridge: 0,
            unit_id: 0,
        }
    };
    true
}

impl Terminal {
    /// `cell`: the cell size in pixels the program sees (for image and mouse
    /// pixel reports); the TUI knows it from the outer terminal's facts.
    pub fn new(cols: u16, rows: u16, scrollback_bytes: usize, cell: (u32, u32)) -> Terminal {
        let mut raw = ptr::null_mut();
        let rc = unsafe { ffi::ghostty_terminal_new(ptr::null(), &mut raw, cols.max(1), rows.max(1)) };
        assert_eq!(rc, ffi::SUCCESS, "ghostty_terminal_new failed");
        let hooks = Box::new(Hooks { responses: Vec::new(), title_changed: false, cell, dark: true });
        let ud: *const Hooks = &*hooks;
        unsafe {
            let set = |opt, value: *const c_void| ffi::ghostty_terminal_set(raw, opt, value);
            set(ffi::OPT_SCROLLBACK_MAX_BYTES, (&raw const scrollback_bytes).cast());
            // On from the start, as in Ghostty: VS16 makes ✍️ two cells wide.
            let cluster = ffi::ModeConfig { mode: 2027, value: true };
            set(ffi::OPT_MODE_DEFAULT, (&raw const cluster).cast());
            set(ffi::OPT_USERDATA, ud.cast());
            set(ffi::OPT_WRITE_PTY, on_write_pty as *const c_void);
            set(ffi::OPT_SIZE, on_size as *const c_void);
            set(ffi::OPT_COLOR_SCHEME, on_color_scheme as *const c_void);
            set(ffi::OPT_DEVICE_ATTRIBUTES, on_device_attributes as *const c_void);
            set(ffi::OPT_TITLE_CHANGED, on_title_changed as *const c_void);
        }
        let (state, rows_it, cells, keys, key_event, mouse, mouse_event) = unsafe {
            let handle = |f: &dyn Fn(*mut *mut c_void) -> i32, what: &str| {
                let mut out = ptr::null_mut();
                assert_eq!(f(&mut out), ffi::SUCCESS, "{what} failed");
                out
            };
            (
                handle(&|o| ffi::ghostty_render_state_new(ptr::null(), o), "render state"),
                handle(&|o| ffi::ghostty_render_state_row_iterator_new(ptr::null(), o), "row iterator"),
                handle(&|o| ffi::ghostty_render_state_row_cells_new(ptr::null(), o), "row cells"),
                handle(&|o| ffi::ghostty_key_encoder_new(ptr::null(), o), "key encoder"),
                handle(&|o| ffi::ghostty_key_event_new(ptr::null(), o), "key event"),
                handle(&|o| ffi::ghostty_mouse_encoder_new(ptr::null(), o), "mouse encoder"),
                handle(&|o| ffi::ghostty_mouse_event_new(ptr::null(), o), "mouse event"),
            )
        };
        let mut term = Terminal { raw, hooks, state, rows: rows_it, cells, keys, key_event, mouse, mouse_event };
        term.set_display(None, Some(ffi::DEFAULT_BG), None, Some(cell));
        term
    }

    /// The program's bytes.
    pub fn write(&mut self, bytes: &[u8]) {
        unsafe { ffi::ghostty_terminal_vt_write(self.raw, bytes.as_ptr(), bytes.len()) }
    }

    /// Query replies (colors, sizes, device attributes) since the last call.
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.hooks.responses)
    }

    /// The title the program set.
    pub fn title(&self) -> String {
        let mut s = ffi::Str { ptr: ptr::null(), len: 0 };
        let rc = unsafe { ffi::ghostty_terminal_get(self.raw, ffi::DATA_TITLE, (&raw mut s).cast()) };
        if rc != ffi::SUCCESS || s.ptr.is_null() {
            return String::new();
        }
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(s.ptr, s.len) }).into_owned()
    }

    /// Default colors and the cell size in pixels, as the outer terminal reports them.
    pub fn set_display(&mut self, fg: Option<Rgb>, bg: Option<Rgb>, cursor: Option<Rgb>, cell: Option<(u32, u32)>) {
        for (opt, rgb) in
            [(ffi::OPT_COLOR_FOREGROUND, fg), (ffi::OPT_COLOR_BACKGROUND, bg), (ffi::OPT_COLOR_CURSOR, cursor)]
        {
            if let Some(c) = rgb {
                unsafe { ffi::ghostty_terminal_set(self.raw, opt, c.as_ptr().cast()) };
            }
        }
        if let Some([r, g, b]) = bg {
            self.hooks.dark = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000 < 128;
        }
        if let Some(cell) = cell {
            self.hooks.cell = cell;
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cw, ch) = self.hooks.cell;
        unsafe { ffi::ghostty_terminal_resize(self.raw, cols.max(1), rows.max(1), cw, ch) };
    }

    pub fn size(&self) -> (u16, u16) {
        let (mut cols, mut rows) = (0u16, 0u16);
        unsafe {
            ffi::ghostty_terminal_get(self.raw, ffi::DATA_COLS, (&raw mut cols).cast());
            ffi::ghostty_terminal_get(self.raw, ffi::DATA_ROWS, (&raw mut rows).cast());
        }
        (cols, rows)
    }

    /// A DEC private mode (1000: mouse clicks, 1004: focus, 2004: bracketed paste).
    pub fn dec_mode(&self, mode: u16) -> bool {
        let mut cfg = ffi::ModeConfig { mode: mode & 0x7FFF, value: false };
        unsafe { ffi::ghostty_terminal_get(self.raw, ffi::DATA_MODE, (&raw mut cfg).cast()) };
        cfg.value
    }

    /// Whether the program asked for the mouse at all.
    pub fn mouse_tracking(&self) -> bool {
        let mut on = false;
        unsafe { ffi::ghostty_terminal_get(self.raw, ffi::DATA_MOUSE_TRACKING, (&raw mut on).cast()) };
        on
    }

    /// A key press encoded for the program's keyboard modes. `text` is what the
    /// key types (empty for control chords); `unshifted` names the key.
    pub fn encode_key(&self, key: i32, mods: u16, text: &str, unshifted: char) -> Vec<u8> {
        unsafe {
            ffi::ghostty_key_encoder_setopt_from_terminal(self.keys, self.raw);
            // A named key, not a Mac keyboard: alt always means alt.
            let option_as_alt: i32 = 1;
            ffi::ghostty_key_encoder_setopt(self.keys, ffi::KEY_OPT_OPTION_AS_ALT, (&raw const option_as_alt).cast());
            let e = self.key_event;
            ffi::ghostty_key_event_set_action(e, ffi::KEY_ACTION_PRESS);
            ffi::ghostty_key_event_set_key(e, key);
            ffi::ghostty_key_event_set_mods(e, mods);
            ffi::ghostty_key_event_set_utf8(e, text.as_ptr(), text.len());
            ffi::ghostty_key_event_set_unshifted_codepoint(e, unshifted as u32);
            let mut buf = [0u8; 128];
            let mut len = 0usize;
            let rc = ffi::ghostty_key_encoder_encode(self.keys, e, buf.as_mut_ptr(), buf.len(), &mut len);
            if rc == ffi::SUCCESS { buf[..len].to_vec() } else { Vec::new() }
        }
    }

    /// A mouse event encoded for the program's tracking mode and format, at a
    /// cell. Empty when the program didn't ask for this event.
    pub fn encode_mouse(&self, event: Mouse) -> Vec<u8> {
        let (cols, rows) = self.size();
        let (cw, ch) = (self.hooks.cell.0.max(1), self.hooks.cell.1.max(1));
        unsafe {
            ffi::ghostty_mouse_encoder_setopt_from_terminal(self.mouse, self.raw);
            let size = ffi::MouseSize {
                size: std::mem::size_of::<ffi::MouseSize>(),
                screen_width: cols as u32 * cw,
                screen_height: rows as u32 * ch,
                cell_width: cw,
                cell_height: ch,
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            };
            ffi::ghostty_mouse_encoder_setopt(self.mouse, ffi::MOUSE_OPT_SIZE, (&raw const size).cast());
            let e = self.mouse_event;
            ffi::ghostty_mouse_event_set_action(e, event.action);
            if event.button == mouse::NONE {
                ffi::ghostty_mouse_event_clear_button(e);
            } else {
                ffi::ghostty_mouse_event_set_button(e, event.button);
            }
            ffi::ghostty_mouse_event_set_mods(e, event.mods);
            let at = ffi::MousePosition {
                x: event.x as f32 * cw as f32 + cw as f32 / 2.0,
                y: event.y as f32 * ch as f32 + ch as f32 / 2.0,
            };
            ffi::ghostty_mouse_event_set_position(e, at);
            let mut buf = [0u8; 64];
            let mut len = 0usize;
            let rc = ffi::ghostty_mouse_encoder_encode(self.mouse, e, buf.as_mut_ptr(), buf.len(), &mut len);
            if rc == ffi::SUCCESS { buf[..len].to_vec() } else { Vec::new() }
        }
    }

    /// Rows of history above the first visible row (0 at the live screen).
    pub fn viewport_offset(&self) -> u32 {
        self.scrollbar().1 as u32
    }

    fn scrollbar(&self) -> (u64, u64) {
        let mut bar = ffi::Scrollbar::default();
        unsafe {
            ffi::ghostty_terminal_get(self.raw, ffi::DATA_SCROLLBAR, (&raw mut bar).cast());
        }
        (bar.total, bar.offset)
    }

    /// Moves the viewport `delta` rows (negative is up).
    pub fn scroll(&mut self, delta: i64) {
        let behavior =
            ffi::ScrollViewport { tag: ffi::SCROLL_DELTA, value: ffi::ScrollValue { delta: delta as isize } };
        unsafe { ffi::ghostty_terminal_scroll_viewport(self.raw, behavior) };
    }

    /// Scrolls back to the live screen.
    pub fn scroll_to_bottom(&mut self) {
        self.scroll(i64::MAX / 2);
    }

    /// Selects `start`..=`end` (inclusive, in screen cells) so the frame marks
    /// the cells; `None` clears it.
    pub fn set_selection(&mut self, range: Option<((u16, u16), (u16, u16))>) {
        let Some((start, end)) = range else {
            unsafe { ffi::ghostty_terminal_set(self.raw, ffi::OPT_SELECTION, ptr::null()) };
            return;
        };
        let (Some(start), Some(end)) = (self.viewport_ref(start), self.viewport_ref(end)) else { return };
        let selection = ffi::Selection { size: std::mem::size_of::<ffi::Selection>(), start, end, rectangle: false };
        unsafe { ffi::ghostty_terminal_set(self.raw, ffi::OPT_SELECTION, (&raw const selection).cast()) };
    }

    /// The text of a selection, for the clipboard.
    pub fn selection_text(&self, start: (u16, u16), end: (u16, u16)) -> String {
        let (Some(start), Some(end)) = (self.viewport_ref(start), self.viewport_ref(end)) else { return String::new() };
        let selection = ffi::Selection { size: std::mem::size_of::<ffi::Selection>(), start, end, rectangle: false };
        let opts = ffi::FormatterOptions {
            size: std::mem::size_of::<ffi::FormatterOptions>(),
            emit: ffi::FORMAT_PLAIN,
            unwrap: true,
            trim: true,
            extra: ffi::TerminalExtra::default(),
            selection: &raw const selection,
        };
        let mut formatter = ptr::null_mut();
        unsafe {
            if ffi::ghostty_formatter_terminal_new(ptr::null(), &mut formatter, self.raw, opts) != ffi::SUCCESS {
                return String::new();
            }
            let (mut out, mut len): (*mut u8, usize) = (ptr::null_mut(), 0);
            let rc = ffi::ghostty_formatter_format_alloc(formatter, ptr::null(), &mut out, &mut len);
            ffi::ghostty_formatter_free(formatter);
            if rc != ffi::SUCCESS || out.is_null() {
                return String::new();
            }
            let text = String::from_utf8_lossy(std::slice::from_raw_parts(out, len)).into_owned();
            ffi::ghostty_free(ptr::null(), out, len);
            text
        }
    }

    fn viewport_ref(&self, (x, y): (u16, u16)) -> Option<ffi::GridRef> {
        let point =
            ffi::Point { tag: ffi::POINT_VIEWPORT, value: ffi::PointValue { coord: ffi::Coord { x, y: y as u32 } } };
        let mut out = ffi::GridRef { size: std::mem::size_of::<ffi::GridRef>(), node: ptr::null_mut(), x: 0, y: 0 };
        (unsafe { ffi::ghostty_terminal_grid_ref(self.raw, point, &mut out) } == ffi::SUCCESS).then_some(out)
    }

    /// The screen as cells with their styles.
    pub fn frame(&mut self) -> Frame {
        let (cols, rows) = self.size();
        let mut colors = ffi::Colors { size: std::mem::size_of::<ffi::Colors>(), ..Default::default() };
        let mut cursor = ffi::Cursor { size: std::mem::size_of::<ffi::Cursor>(), ..Default::default() };
        let mut cells = Vec::with_capacity(cols as usize * rows as usize);
        unsafe {
            ffi::ghostty_render_state_update(self.state, self.raw);
            ffi::ghostty_render_state_get(self.state, ffi::RS_DATA_COLORS, (&raw mut colors).cast());
            ffi::ghostty_render_state_get(self.state, ffi::RS_DATA_CURSOR, (&raw mut cursor).cast());
            ffi::ghostty_render_state_get(self.state, ffi::RS_DATA_ROW_ITERATOR, (&raw mut self.rows).cast());
            while cells.len() < cols as usize * rows as usize && ffi::ghostty_render_state_row_iterator_next(self.rows)
            {
                ffi::ghostty_render_state_row_get(self.rows, ffi::RS_ROW_CELLS, (&raw mut self.cells).cast());
                let start = cells.len();
                let mut x = 0;
                while x < cols && ffi::ghostty_render_state_row_cells_next(self.cells) {
                    cells.push(read_cell(self.cells));
                    x += 1;
                }
                // A row shorter than the screen still fills its place in the grid.
                cells.resize(start + cols as usize, Cell::default());
            }
            ffi::ghostty_render_state_clean(self.state);
        }
        cells.resize(cols as usize * rows as usize, Cell::default());
        let cursor =
            (cursor.viewport_has_value && cursor.visible && cursor.viewport_x < cols && cursor.viewport_y < rows)
                .then_some((cursor.viewport_x, cursor.viewport_y));
        Frame {
            cols,
            rows,
            cells,
            cursor,
            default_fg: [colors.foreground.r, colors.foreground.g, colors.foreground.b],
            default_bg: [colors.background.r, colors.background.g, colors.background.b],
            palette: colors.palette.map(|c| [c.r, c.g, c.b]),
        }
    }
}

/// A mouse event at a cell: 0,0 is the top left of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouse {
    pub action: i32,
    pub button: i32,
    pub x: u16,
    pub y: u16,
    /// GHOSTTY_MODS bits (shift 1, ctrl 2, alt 4).
    pub mods: u16,
}

fn read_cell(cells: ffi::RowCells) -> Cell {
    let mut style = ffi::Style { size: std::mem::size_of::<ffi::Style>(), ..Default::default() };
    let (mut fg, mut bg) = (ffi::Rgb::default(), ffi::Rgb::default());
    let mut raw = 0u64;
    let mut len: u32 = 0;
    unsafe {
        ffi::ghostty_render_state_row_cells_get(cells, ffi::RS_CELL_STYLE, (&raw mut style).cast());
        ffi::ghostty_render_state_row_cells_get(cells, ffi::RS_CELL_RAW, (&raw mut raw).cast());
        ffi::ghostty_render_state_row_cells_get(cells, ffi::RS_CELL_GRAPHEMES_LEN, (&raw mut len).cast());
    }
    let mut width = 0;
    unsafe { ffi::ghostty_cell_get(raw, ffi::CELL_DATA_WIDE, (&raw mut width).cast()) };
    let fg = (unsafe { ffi::ghostty_render_state_row_cells_get(cells, ffi::RS_CELL_FG, (&raw mut fg).cast()) }
        == ffi::SUCCESS)
        .then_some([fg.r, fg.g, fg.b]);
    let bg = (unsafe { ffi::ghostty_render_state_row_cells_get(cells, ffi::RS_CELL_BG, (&raw mut bg).cast()) }
        == ffi::SUCCESS)
        .then_some([bg.r, bg.g, bg.b]);
    let mut text = String::new();
    if len > 0 && width != ffi::WIDE_SPACER_TAIL && width != ffi::WIDE_SPACER_HEAD && !style.invisible {
        let mut cps = vec![0u32; len as usize];
        unsafe {
            ffi::ghostty_render_state_row_cells_get(cells, ffi::RS_CELL_GRAPHEMES, cps.as_mut_ptr().cast());
        }
        text = cps.into_iter().filter_map(char::from_u32).collect();
        // Kitty graphics placeholders are private-use codepoints; draw them blank.
        if text.starts_with('\u{10eeee}') {
            text.clear();
        }
    }
    Cell {
        text,
        fg,
        bg,
        bold: style.bold,
        italic: style.italic,
        faint: style.faint,
        underline: style.underline_style != 0,
        strikethrough: style.strikethrough,
        inverse: style.inverse,
        invisible: style.invisible,
        wide: width == ffi::WIDE_WIDE,
    }
}
