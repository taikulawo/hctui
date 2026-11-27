//! Colors, taken from the app's window as the screenshot shows it.

use ratatui::style::Color;

/// The window's own background: sidebar, chat, tab bar and all.
pub const BG: Color = Color::Rgb(0x13, 0x16, 0x1b);
/// A raised surface: the sidebar's title band, the status line, dialogs.
pub const PANEL: Color = Color::Rgb(0x17, 0x1a, 0x20);
/// The band behind the tab bar and the pane's header.
pub const BAR: Color = Color::Rgb(0x13, 0x16, 0x1b);
/// A hovered or picked row.
pub const HOVER: Color = Color::Rgb(0x1e, 0x22, 0x2a);
/// The row that is open: lighter still.
pub const SELECT: Color = Color::Rgb(0x23, 0x28, 0x32);
/// A hairline between regions.
pub const BORDER: Color = Color::Rgb(0x20, 0x24, 0x2b);

/// What the person wrote, and the accent of a chosen thing.
pub const FG: Color = Color::Rgb(0xdc, 0xdf, 0xe4);
/// Names and labels.
pub const TEXT: Color = Color::Rgb(0xe6, 0xe8, 0xec);
/// Secondary text: paths, ages, hints.
pub const DIM: Color = Color::Rgb(0x6b, 0x70, 0x7b);
/// Tertiary: a glyph or a chevron.
pub const FAINT: Color = Color::Rgb(0x4a, 0x4f, 0x59);

pub const ACCENT: Color = Color::Rgb(0x9e, 0xc4, 0xff);
pub const WORKING: Color = Color::Rgb(0xe5, 0xb5, 0x67);
pub const NEEDS: Color = Color::Rgb(0xf0, 0x7a, 0x7a);
pub const DONE: Color = Color::Rgb(0x7d, 0xd3, 0x8a);
/// A prompt in a code block, and inline code.
pub const CODE: Color = Color::Rgb(0x8f, 0xd4, 0xc8);
/// The bubble behind what the person said.
pub const BUBBLE: Color = Color::Rgb(0x23, 0x29, 0x37);
/// A pill: the selected side of a switch.
pub const PILL: Color = Color::Rgb(0x2c, 0x32, 0x42);
/// The edge under a raised row, so it reads as sitting on top.
pub const SHADOW: Color = Color::Rgb(0x08, 0x09, 0x0a);

/// The chips a space's first letter sits in, by its place.
pub const CHIPS: &[Color] = &[
    Color::Rgb(0xf0, 0x6a, 0xb8),
    Color::Rgb(0xf0, 0xa0, 0x30),
    Color::Rgb(0x2f, 0xc4, 0xa8),
    Color::Rgb(0x8a, 0x7d, 0xf0),
    Color::Rgb(0x5c, 0x9c, 0xf0),
];
