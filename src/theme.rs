//! Colors, taken from the app's window as the screenshot shows it, and the
//! themes the app ships (`graphite`, `ink`, `moss`, `paper`, `atom-one-dark`).
//! A theme is a set of roles every part of the window asks for by name, so the
//! whole window follows one choice.

use ratatui::style::Color;

/// Every color the window draws with, by role, as `theme()` names them in the
/// app's mod API.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    /// The window's own background: sidebar, chat, tab bar and all.
    pub background: Color,
    /// Behind cards and panes.
    pub canvas: Color,
    /// Sidebars, bars.
    pub chrome: Color,
    /// A raised surface: dialogs, menus, the status line.
    pub surface: Color,
    /// A popover: the palette and menus.
    pub popover: Color,
    /// A hovered or picked row.
    pub hover: Color,
    /// The row that is open: lighter still.
    pub selected: Color,
    /// A hairline between regions.
    pub border: Color,
    /// A stronger edge: a field's border.
    pub input: Color,
    /// What the person wrote.
    pub foreground: Color,
    /// Secondary text.
    pub muted: Color,
    /// Tertiary: a glyph or a chevron.
    pub dim: Color,
    pub accent: Color,
    /// Text on an accent fill.
    pub accent_foreground: Color,
    /// A primary button.
    pub solid: Color,
    pub solid_foreground: Color,
    /// The status colors the agent list uses.
    pub working: Color,
    pub blocked: Color,
    pub done: Color,
    pub idle: Color,
    /// A prompt in a code block, and inline code.
    pub code: Color,
    /// The bubble behind what the person said.
    pub bubble: Color,
    /// A pill: the selected side of a switch.
    pub pill: Color,
    /// The edge under a raised row, so it reads as sitting on top.
    pub shadow: Color,
}

/// The window's default look, as the app's graphite theme has it.
pub const GRAPHITE: Theme = Theme {
    name: "graphite",
    background: Color::Rgb(0x13, 0x16, 0x1b),
    canvas: Color::Rgb(0x10, 0x12, 0x16),
    chrome: Color::Rgb(0x17, 0x1a, 0x20),
    surface: Color::Rgb(0x17, 0x1a, 0x20),
    popover: Color::Rgb(0x1a, 0x1d, 0x24),
    hover: Color::Rgb(0x1e, 0x22, 0x2a),
    selected: Color::Rgb(0x23, 0x28, 0x32),
    border: Color::Rgb(0x20, 0x24, 0x2b),
    input: Color::Rgb(0x3a, 0x41, 0x52),
    foreground: Color::Rgb(0xdc, 0xdf, 0xe4),
    muted: Color::Rgb(0x9a, 0xa0, 0xab),
    dim: Color::Rgb(0x6b, 0x70, 0x7b),
    accent: Color::Rgb(0x9e, 0xc4, 0xff),
    accent_foreground: Color::Rgb(0x10, 0x12, 0x16),
    solid: Color::Rgb(0x9e, 0xc4, 0xff),
    solid_foreground: Color::Rgb(0x10, 0x12, 0x16),
    working: Color::Rgb(0xe5, 0xb5, 0x67),
    blocked: Color::Rgb(0xf0, 0x7a, 0x7a),
    done: Color::Rgb(0x7d, 0xd3, 0x8a),
    idle: Color::Rgb(0x4a, 0x4f, 0x59),
    code: Color::Rgb(0x8f, 0xd4, 0xc8),
    bubble: Color::Rgb(0x23, 0x29, 0x37),
    pill: Color::Rgb(0x2c, 0x32, 0x42),
    shadow: Color::Rgb(0x08, 0x09, 0x0a),
};

/// The app's ink theme: near-black, cool.
pub const INK: Theme = Theme {
    name: "ink",
    background: Color::Rgb(0x0a, 0x0b, 0x0d),
    canvas: Color::Rgb(0x07, 0x08, 0x09),
    chrome: Color::Rgb(0x0d, 0x0e, 0x11),
    surface: Color::Rgb(0x11, 0x12, 0x16),
    popover: Color::Rgb(0x13, 0x15, 0x19),
    hover: Color::Rgb(0x18, 0x1a, 0x1f),
    selected: Color::Rgb(0x1d, 0x20, 0x27),
    border: Color::Rgb(0x1c, 0x1f, 0x25),
    input: Color::Rgb(0x33, 0x38, 0x44),
    foreground: Color::Rgb(0xd8, 0xdc, 0xe2),
    muted: Color::Rgb(0x8d, 0x93, 0x9e),
    dim: Color::Rgb(0x5c, 0x61, 0x6b),
    accent: Color::Rgb(0x8a, 0xb4, 0xf8),
    accent_foreground: Color::Rgb(0x07, 0x08, 0x09),
    solid: Color::Rgb(0x8a, 0xb4, 0xf8),
    solid_foreground: Color::Rgb(0x07, 0x08, 0x09),
    working: Color::Rgb(0xd9, 0xa8, 0x5f),
    blocked: Color::Rgb(0xe8, 0x6c, 0x6c),
    done: Color::Rgb(0x74, 0xc7, 0x82),
    idle: Color::Rgb(0x40, 0x44, 0x4c),
    code: Color::Rgb(0x84, 0xc9, 0xbe),
    bubble: Color::Rgb(0x1c, 0x21, 0x2b),
    pill: Color::Rgb(0x26, 0x2b, 0x34),
    shadow: Color::Rgb(0x03, 0x03, 0x04),
};

/// The app's moss theme: green-tinted dark.
pub const MOSS: Theme = Theme {
    name: "moss",
    background: Color::Rgb(0x12, 0x16, 0x12),
    canvas: Color::Rgb(0x0e, 0x12, 0x0e),
    chrome: Color::Rgb(0x15, 0x1a, 0x15),
    surface: Color::Rgb(0x18, 0x1e, 0x18),
    popover: Color::Rgb(0x1a, 0x21, 0x1a),
    hover: Color::Rgb(0x1f, 0x27, 0x1f),
    selected: Color::Rgb(0x25, 0x2f, 0x25),
    border: Color::Rgb(0x22, 0x2a, 0x22),
    input: Color::Rgb(0x39, 0x46, 0x39),
    foreground: Color::Rgb(0xdb, 0xe3, 0xd8),
    muted: Color::Rgb(0x96, 0xa2, 0x92),
    dim: Color::Rgb(0x66, 0x72, 0x62),
    accent: Color::Rgb(0xa9, 0xd3, 0x92),
    accent_foreground: Color::Rgb(0x0e, 0x12, 0x0e),
    solid: Color::Rgb(0xa9, 0xd3, 0x92),
    solid_foreground: Color::Rgb(0x0e, 0x12, 0x0e),
    working: Color::Rgb(0xd9, 0xc2, 0x6a),
    blocked: Color::Rgb(0xe0, 0x7c, 0x74),
    done: Color::Rgb(0x8f, 0xd0, 0x86),
    idle: Color::Rgb(0x45, 0x4e, 0x42),
    code: Color::Rgb(0x93, 0xd3, 0xb4),
    bubble: Color::Rgb(0x20, 0x2a, 0x20),
    pill: Color::Rgb(0x2a, 0x36, 0x2a),
    shadow: Color::Rgb(0x06, 0x08, 0x06),
};

/// The app's paper theme: light.
pub const PAPER: Theme = Theme {
    name: "paper",
    background: Color::Rgb(0xf7, 0xf6, 0xf3),
    canvas: Color::Rgb(0xef, 0xed, 0xe8),
    chrome: Color::Rgb(0xf2, 0xf1, 0xed),
    surface: Color::Rgb(0xfa, 0xf9, 0xf7),
    popover: Color::Rgb(0xff, 0xff, 0xff),
    hover: Color::Rgb(0xeb, 0xe9, 0xe4),
    selected: Color::Rgb(0xe2, 0xdf, 0xd8),
    border: Color::Rgb(0xdd, 0xda, 0xd3),
    input: Color::Rgb(0xc4, 0xc0, 0xb7),
    foreground: Color::Rgb(0x22, 0x24, 0x28),
    muted: Color::Rgb(0x5d, 0x60, 0x66),
    dim: Color::Rgb(0x8c, 0x8f, 0x95),
    accent: Color::Rgb(0x2f, 0x5f, 0xb8),
    accent_foreground: Color::Rgb(0xff, 0xff, 0xff),
    solid: Color::Rgb(0x2f, 0x5f, 0xb8),
    solid_foreground: Color::Rgb(0xff, 0xff, 0xff),
    working: Color::Rgb(0xa8, 0x71, 0x00),
    blocked: Color::Rgb(0xc0, 0x39, 0x39),
    done: Color::Rgb(0x2e, 0x7d, 0x32),
    idle: Color::Rgb(0x9c, 0x9f, 0xa5),
    code: Color::Rgb(0x1f, 0x7a, 0x6e),
    bubble: Color::Rgb(0xe6, 0xea, 0xf3),
    pill: Color::Rgb(0xdc, 0xe1, 0xea),
    shadow: Color::Rgb(0xc9, 0xc5, 0xbc),
};

/// The app's atom-one-dark theme.
pub const ATOM_ONE_DARK: Theme = Theme {
    name: "atom-one-dark",
    background: Color::Rgb(0x21, 0x25, 0x2b),
    canvas: Color::Rgb(0x1b, 0x1f, 0x24),
    chrome: Color::Rgb(0x1d, 0x21, 0x27),
    surface: Color::Rgb(0x28, 0x2c, 0x34),
    popover: Color::Rgb(0x2c, 0x31, 0x3a),
    hover: Color::Rgb(0x32, 0x38, 0x41),
    selected: Color::Rgb(0x3a, 0x41, 0x4c),
    border: Color::Rgb(0x33, 0x38, 0x41),
    input: Color::Rgb(0x4b, 0x52, 0x60),
    foreground: Color::Rgb(0xab, 0xb2, 0xbf),
    muted: Color::Rgb(0x8b, 0x92, 0x9f),
    dim: Color::Rgb(0x5c, 0x63, 0x70),
    accent: Color::Rgb(0x61, 0xaf, 0xef),
    accent_foreground: Color::Rgb(0x1b, 0x1f, 0x24),
    solid: Color::Rgb(0x61, 0xaf, 0xef),
    solid_foreground: Color::Rgb(0x1b, 0x1f, 0x24),
    working: Color::Rgb(0xe5, 0xc0, 0x7b),
    blocked: Color::Rgb(0xe0, 0x6c, 0x75),
    done: Color::Rgb(0x98, 0xc3, 0x79),
    idle: Color::Rgb(0x4b, 0x52, 0x60),
    code: Color::Rgb(0x56, 0xb6, 0xc2),
    bubble: Color::Rgb(0x32, 0x38, 0x44),
    pill: Color::Rgb(0x3a, 0x41, 0x4c),
    shadow: Color::Rgb(0x14, 0x17, 0x1a),
};

/// Every theme the window knows, by name.
pub const THEMES: &[(&str, &Theme)] = &[
    ("graphite", &GRAPHITE),
    ("ink", &INK),
    ("moss", &MOSS),
    ("paper", &PAPER),
    ("atom-one-dark", &ATOM_ONE_DARK),
];

pub fn by_name(name: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

/// The chips a space's first letter sits in, by its place.
pub const CHIPS: &[Color] = &[
    Color::Rgb(0xf0, 0x6a, 0xb8),
    Color::Rgb(0xf0, 0xa0, 0x30),
    Color::Rgb(0x2f, 0xc4, 0xa8),
    Color::Rgb(0x8a, 0x7d, 0xf0),
    Color::Rgb(0x5c, 0x9c, 0xf0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_theme_is_found() {
        for (name, theme) in THEMES {
            assert_eq!(by_name(name).map(|t| t.name), Some(*name));
            assert_eq!(theme.name, *name);
        }
        assert!(by_name("nope").is_none());
    }
}
