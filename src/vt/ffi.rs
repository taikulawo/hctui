//! The C surface of libghostty-vt this client uses, hand-bound: types with the
//! layout the headers give them, and the constants from the enum order (see
//! `include/ghostty/vt/` in the Ghostty checkout named by `build.rs`).

#![allow(non_camel_case_types, dead_code)]

use std::ffi::c_void;

pub type Terminal = *mut c_void;
pub type RenderState = *mut c_void;
pub type RowIterator = *mut c_void;
pub type RowCells = *mut c_void;
pub type KeyEncoder = *mut c_void;
pub type KeyEvent = *mut c_void;
pub type MouseEncoder = *mut c_void;
pub type MouseEvent = *mut c_void;
pub type Formatter = *mut c_void;

pub const SUCCESS: i32 = 0;
pub const DEFAULT_BG: [u8; 3] = [0x28, 0x2c, 0x34];

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[repr(C)]
pub struct Str {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
pub struct SizeReport {
    pub rows: u16,
    pub columns: u16,
    pub cell_width: u32,
    pub cell_height: u32,
}

#[repr(C)]
pub struct DeviceAttributes {
    pub conformance_level: u16,
    pub features: [u16; 64],
    pub num_features: usize,
    pub device_type: u16,
    pub firmware_version: u16,
    pub rom_cartridge: u16,
    pub unit_id: u32,
}

#[repr(C)]
pub struct ModeConfig {
    pub mode: u16,
    pub value: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct Scrollbar {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Coord {
    pub x: u16,
    pub y: u32,
}

#[repr(C)]
pub union PointValue {
    pub coord: Coord,
    pub pad: [u64; 2],
}

#[repr(C)]
pub struct Point {
    pub tag: i32,
    pub value: PointValue,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GridRef {
    pub size: usize,
    pub node: *mut c_void,
    pub x: u16,
    pub y: u16,
}

#[repr(C)]
pub struct Selection {
    pub size: usize,
    pub start: GridRef,
    pub end: GridRef,
    pub rectangle: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct ScreenExtra {
    pub size: usize,
    pub cursor: bool,
    pub style: bool,
    pub hyperlink: bool,
    pub protection: bool,
    pub kitty_keyboard: bool,
    pub charsets: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct TerminalExtra {
    pub size: usize,
    pub palette: bool,
    pub modes: bool,
    pub scrolling_region: bool,
    pub tabstops: bool,
    pub pwd: bool,
    pub keyboard: bool,
    pub screen: ScreenExtra,
}

#[repr(C)]
pub struct FormatterOptions {
    pub size: usize,
    pub emit: i32,
    pub unwrap: bool,
    pub trim: bool,
    pub extra: TerminalExtra,
    pub selection: *const Selection,
}

#[repr(C)]
#[derive(Default)]
pub struct Cursor {
    pub size: usize,
    pub viewport_has_value: bool,
    pub viewport_x: u16,
    pub viewport_y: u16,
    pub wide_tail: bool,
    pub visible: bool,
    pub blinking: bool,
    pub password_input: bool,
    pub visual_style: i32,
}

#[repr(C)]
pub struct Colors {
    pub size: usize,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub cursor_has_value: bool,
    pub palette: [Rgb; 256],
}

impl Default for Colors {
    fn default() -> Colors {
        Colors {
            size: 0,
            background: Rgb::default(),
            foreground: Rgb::default(),
            cursor: Rgb::default(),
            cursor_has_value: false,
            palette: [Rgb::default(); 256],
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Style {
    pub size: usize,
    pub fg_tag: i32,
    pub fg: u64,
    pub bg_tag: i32,
    pub bg: u64,
    pub underline_tag: i32,
    pub underline: u64,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub blink: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub overline: bool,
    pub underline_style: i32,
}

#[repr(C)]
pub struct MouseSize {
    pub size: usize,
    pub screen_width: u32,
    pub screen_height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub padding_top: u32,
    pub padding_bottom: u32,
    pub padding_right: u32,
    pub padding_left: u32,
}

#[repr(C)]
pub struct MousePosition {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
pub union ScrollValue {
    pub delta: isize,
    pub row: usize,
    pub delta_prompt: isize,
    pub pad: [u64; 2],
}

#[repr(C)]
pub struct ScrollViewport {
    pub tag: i32,
    pub value: ScrollValue,
}

// ---- terminal.h ----
pub const OPT_USERDATA: i32 = 0;
pub const OPT_WRITE_PTY: i32 = 1;
pub const OPT_SIZE: i32 = 6;
pub const OPT_COLOR_SCHEME: i32 = 7;
pub const OPT_DEVICE_ATTRIBUTES: i32 = 8;
pub const OPT_COLOR_FOREGROUND: i32 = 11;
pub const OPT_COLOR_BACKGROUND: i32 = 12;
pub const OPT_COLOR_CURSOR: i32 = 13;
pub const OPT_SELECTION: i32 = 21;
pub const OPT_SCROLLBACK_MAX_BYTES: i32 = 27;
pub const OPT_MODE_DEFAULT: i32 = 33;
pub const OPT_TITLE_CHANGED: i32 = 5;

pub const DATA_COLS: i32 = 1;
pub const DATA_ROWS: i32 = 2;
pub const DATA_SCROLLBAR: i32 = 9;
pub const DATA_TITLE: i32 = 12;
pub const DATA_MODE: i32 = 37;
pub const DATA_MOUSE_TRACKING: i32 = 11;

pub const POINT_VIEWPORT: i32 = 1;
pub const SCROLL_DELTA: i32 = 2;
pub const FORMAT_PLAIN: i32 = 0;

// ---- render.h ----
pub const RS_DATA_ROW_ITERATOR: i32 = 4;
pub const RS_DATA_CURSOR: i32 = 18;
pub const RS_DATA_COLORS: i32 = 19;
pub const RS_ROW_CELLS: i32 = 3;
pub const RS_CELL_RAW: i32 = 1;
pub const RS_CELL_STYLE: i32 = 2;
pub const RS_CELL_GRAPHEMES_LEN: i32 = 3;
pub const RS_CELL_GRAPHEMES: i32 = 4;
pub const RS_CELL_BG: i32 = 5;
pub const RS_CELL_FG: i32 = 6;

// ---- screen.h ----
pub const CELL_DATA_WIDE: i32 = 3;
pub const WIDE_WIDE: i32 = 1;
pub const WIDE_SPACER_TAIL: i32 = 2;
pub const WIDE_SPACER_HEAD: i32 = 3;

// ---- key ----
pub const KEY_ACTION_PRESS: i32 = 1;
pub const KEY_OPT_OPTION_AS_ALT: i32 = 6;

pub mod key {
    pub const A: i32 = 20;
    pub const DIGIT_0: i32 = 6;
    pub const BACKQUOTE: i32 = 1;
    pub const BACKSLASH: i32 = 2;
    pub const BRACKET_LEFT: i32 = 3;
    pub const BRACKET_RIGHT: i32 = 4;
    pub const COMMA: i32 = 5;
    pub const EQUAL: i32 = 16;
    pub const MINUS: i32 = 46;
    pub const PERIOD: i32 = 47;
    pub const QUOTE: i32 = 48;
    pub const SEMICOLON: i32 = 49;
    pub const SLASH: i32 = 50;
    pub const BACKSPACE: i32 = 53;
    pub const ENTER: i32 = 58;
    pub const SPACE: i32 = 63;
    pub const TAB: i32 = 64;
    pub const DELETE: i32 = 68;
    pub const END: i32 = 69;
    pub const HOME: i32 = 71;
    pub const INSERT: i32 = 72;
    pub const PAGE_DOWN: i32 = 73;
    pub const PAGE_UP: i32 = 74;
    pub const DOWN: i32 = 75;
    pub const LEFT: i32 = 76;
    pub const RIGHT: i32 = 77;
    pub const UP: i32 = 78;
    pub const ESCAPE: i32 = 120;
    pub const F1: i32 = 121;
}

/// GHOSTTY_MODS bits.
pub const MODS_SHIFT: u16 = 1;
pub const MODS_CTRL: u16 = 2;
pub const MODS_ALT: u16 = 4;

// ---- mouse ----
pub const MOUSE_OPT_SIZE: i32 = 2;

pub mod mouse {
    pub const PRESS: i32 = 0;
    pub const RELEASE: i32 = 1;
    pub const MOTION: i32 = 2;

    /// No button (motion without one).
    pub const NONE: i32 = 0;
    pub const LEFT: i32 = 1;
    pub const RIGHT: i32 = 2;
    pub const MIDDLE: i32 = 3;
    pub const FOUR: i32 = 4;
    pub const FIVE: i32 = 5;
}

unsafe extern "C" {
    pub fn ghostty_terminal_new(alloc: *const c_void, out: *mut Terminal, cols: u16, rows: u16) -> i32;
    pub fn ghostty_terminal_set(t: Terminal, opt: i32, value: *const c_void) -> i32;
    pub fn ghostty_terminal_get(t: Terminal, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_terminal_vt_write(t: Terminal, data: *const u8, len: usize);
    pub fn ghostty_terminal_resize(t: Terminal, cols: u16, rows: u16, cw: u32, ch: u32) -> i32;
    pub fn ghostty_terminal_grid_ref(t: Terminal, point: Point, out: *mut GridRef) -> i32;
    pub fn ghostty_terminal_scroll_viewport(t: Terminal, behavior: ScrollViewport);

    pub fn ghostty_render_state_new(alloc: *const c_void, out: *mut RenderState) -> i32;
    pub fn ghostty_render_state_update(s: RenderState, t: Terminal) -> i32;
    pub fn ghostty_render_state_clean(s: RenderState) -> i32;
    pub fn ghostty_render_state_get(s: RenderState, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_render_state_row_iterator_new(alloc: *const c_void, out: *mut RowIterator) -> i32;
    pub fn ghostty_render_state_row_iterator_next(r: RowIterator) -> bool;
    pub fn ghostty_render_state_row_get(r: RowIterator, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_render_state_row_cells_new(alloc: *const c_void, out: *mut RowCells) -> i32;
    pub fn ghostty_render_state_row_cells_next(c: RowCells) -> bool;
    pub fn ghostty_render_state_row_cells_get(c: RowCells, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_cell_get(cell: u64, data: i32, out: *mut c_void) -> i32;

    pub fn ghostty_formatter_terminal_new(
        alloc: *const c_void,
        out: *mut Formatter,
        t: Terminal,
        opts: FormatterOptions,
    ) -> i32;
    pub fn ghostty_formatter_format_alloc(
        f: Formatter,
        alloc: *const c_void,
        out: *mut *mut u8,
        len: *mut usize,
    ) -> i32;
    pub fn ghostty_formatter_free(f: Formatter);
    pub fn ghostty_free(alloc: *const c_void, ptr: *mut u8, len: usize);

    pub fn ghostty_key_encoder_new(alloc: *const c_void, out: *mut KeyEncoder) -> i32;
    pub fn ghostty_key_encoder_setopt_from_terminal(e: KeyEncoder, t: Terminal);
    pub fn ghostty_key_encoder_setopt(e: KeyEncoder, opt: i32, value: *const c_void);
    pub fn ghostty_key_encoder_encode(e: KeyEncoder, ev: KeyEvent, out: *mut u8, cap: usize, len: *mut usize) -> i32;
    pub fn ghostty_key_event_new(alloc: *const c_void, out: *mut KeyEvent) -> i32;
    pub fn ghostty_key_event_set_action(ev: KeyEvent, action: i32);
    pub fn ghostty_key_event_set_key(ev: KeyEvent, key: i32);
    pub fn ghostty_key_event_set_mods(ev: KeyEvent, mods: u16);
    pub fn ghostty_key_event_set_utf8(ev: KeyEvent, utf8: *const u8, len: usize);
    pub fn ghostty_key_event_set_unshifted_codepoint(ev: KeyEvent, cp: u32);

    pub fn ghostty_mouse_encoder_new(alloc: *const c_void, out: *mut MouseEncoder) -> i32;
    pub fn ghostty_mouse_encoder_setopt(e: MouseEncoder, opt: i32, value: *const c_void);
    pub fn ghostty_mouse_encoder_setopt_from_terminal(e: MouseEncoder, t: Terminal);
    pub fn ghostty_mouse_encoder_encode(
        e: MouseEncoder,
        ev: MouseEvent,
        out: *mut u8,
        cap: usize,
        len: *mut usize,
    ) -> i32;
    pub fn ghostty_mouse_event_new(alloc: *const c_void, out: *mut MouseEvent) -> i32;
    pub fn ghostty_mouse_event_set_action(ev: MouseEvent, action: i32);
    pub fn ghostty_mouse_event_set_button(ev: MouseEvent, button: i32);
    pub fn ghostty_mouse_event_clear_button(ev: MouseEvent);
    pub fn ghostty_mouse_event_set_mods(ev: MouseEvent, mods: u16);
    pub fn ghostty_mouse_event_set_position(ev: MouseEvent, pos: MousePosition);
}
