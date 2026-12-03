//! Colors, taken from the app's window as the screenshot shows it, and the
//! themes the app ships (`graphite`, `ink`, `moss`, `paper`, `atom-one-dark`).
//! A theme is a set of roles every part of the window asks for by name, so the
//! whole window follows one choice.
//!
//! The values below are the app's own resolved palette (`settings::resolve`):
//! each `background`/`foreground` pair steps to `canvas`, `chrome`, `popover`,
//! `raised`, `hover`, `selected`, `border`, `input`, `muted`, `dim`, `accent`
//! and the status colors the same way. The app's `hover`/`selected`/`border`/
//! `input` tokens carry an alpha channel, which a terminal cell cannot paint,
//! so they are composited here over the theme's `background`. `pill` (a
//! selected switch or tab) sits on the app's `raised` surface.
//!
//! `background` and `terminal_foreground` are also the terminal's own colors:
//! the app draws a terminal on the theme's `background` and gives a program
//! its `terminal_foreground` as the default, so the pane and the text on it
//! are the theme's, not the emulator's built-in ones.

use ratatui::style::Color;

/// A color's channels, as `vt` wants them for a terminal's default colors.
pub fn rgb(color: Color) -> [u8; 3] {
    match color {
        Color::Rgb(r, g, b) => [r, g, b],
        _ => [0, 0, 0],
    }
}

/// Every color the window draws with, by role, as `theme()` names them in the
/// app's mod API.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    /// The window's own background: sidebar, panes, tab bar and all.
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
    /// The terminal's own text: the theme file's foreground, which the app
    /// gives a program as its default. Dimmer than `foreground`, which the
    /// app derives for its own UI.
    pub terminal_foreground: Color,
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
    /// A pill: a selected tab or row.
    pub pill: Color,
    /// The edge under a raised row, so it reads as sitting on top.
    pub shadow: Color,
}

/// The window's default look, as the app's graphite theme has it.
///
/// The window is three tones, each a step lighter than the one behind it: the
/// sidebar and tab bar (`chrome`), the canvas the panes float on (`canvas`),
/// and a pane's own surface (`background`). The terminal draws on
/// `background` too, as the app's does, so the pane reads as one plane.
pub const GRAPHITE: Theme = Theme {
    name: "graphite",
    background: Color::Rgb(0x17, 0x19, 0x1d),
    canvas: Color::Rgb(0x13, 0x15, 0x18),
    chrome: Color::Rgb(0x10, 0x11, 0x14),
    surface: Color::Rgb(0x17, 0x19, 0x1d),
    popover: Color::Rgb(0x25, 0x27, 0x2b),
    hover: Color::Rgb(0x24, 0x26, 0x29),
    selected: Color::Rgb(0x2c, 0x2e, 0x31),
    border: Color::Rgb(0x2d, 0x2f, 0x32),
    input: Color::Rgb(0x38, 0x39, 0x3d),
    foreground: Color::Rgb(0xee, 0xee, 0xef),
    terminal_foreground: Color::Rgb(0xd2, 0xd4, 0xd9),
    muted: Color::Rgb(0x98, 0x99, 0x9b),
    dim: Color::Rgb(0x69, 0x6a, 0x6d),
    accent: Color::Rgb(0x96, 0xb2, 0xd7),
    accent_foreground: Color::Rgb(0x17, 0x19, 0x1d),
    solid: Color::Rgb(0xee, 0xee, 0xef),
    solid_foreground: Color::Rgb(0x11, 0x12, 0x15),
    working: Color::Rgb(0xe5, 0xc0, 0x7b),
    blocked: Color::Rgb(0xf0, 0x70, 0x5f),
    done: Color::Rgb(0x76, 0xa8, 0xff),
    idle: Color::Rgb(0x69, 0x6a, 0x6d),
    pill: Color::Rgb(0x2c, 0x2e, 0x31),
    shadow: Color::Rgb(0x08, 0x09, 0x0a),
};

/// The app's ink theme: near-black, cool.
pub const INK: Theme = Theme {
    name: "ink",
    background: Color::Rgb(0x11, 0x17, 0x20),
    canvas: Color::Rgb(0x0e, 0x13, 0x1b),
    chrome: Color::Rgb(0x0c, 0x10, 0x16),
    surface: Color::Rgb(0x11, 0x17, 0x20),
    popover: Color::Rgb(0x1f, 0x25, 0x2d),
    hover: Color::Rgb(0x1e, 0x24, 0x2c),
    selected: Color::Rgb(0x26, 0x2c, 0x34),
    border: Color::Rgb(0x27, 0x2d, 0x35),
    input: Color::Rgb(0x33, 0x38, 0x3f),
    foreground: Color::Rgb(0xee, 0xee, 0xef),
    terminal_foreground: Color::Rgb(0xcd, 0xd6, 0xe4),
    muted: Color::Rgb(0x96, 0x98, 0x9c),
    dim: Color::Rgb(0x65, 0x69, 0x6f),
    accent: Color::Rgb(0x91, 0xb6, 0xee),
    accent_foreground: Color::Rgb(0x11, 0x17, 0x20),
    solid: Color::Rgb(0xee, 0xee, 0xef),
    solid_foreground: Color::Rgb(0x0c, 0x11, 0x17),
    working: Color::Rgb(0xe5, 0xc0, 0x7b),
    blocked: Color::Rgb(0xf0, 0x70, 0x5f),
    done: Color::Rgb(0x76, 0xa8, 0xff),
    idle: Color::Rgb(0x65, 0x69, 0x6f),
    pill: Color::Rgb(0x26, 0x2c, 0x34),
    shadow: Color::Rgb(0x03, 0x03, 0x04),
};

/// The app's moss theme: green-tinted dark.
pub const MOSS: Theme = Theme {
    name: "moss",
    background: Color::Rgb(0x15, 0x1c, 0x19),
    canvas: Color::Rgb(0x12, 0x18, 0x15),
    chrome: Color::Rgb(0x0e, 0x13, 0x11),
    surface: Color::Rgb(0x15, 0x1c, 0x19),
    popover: Color::Rgb(0x23, 0x2a, 0x27),
    hover: Color::Rgb(0x22, 0x28, 0x26),
    selected: Color::Rgb(0x2a, 0x30, 0x2e),
    border: Color::Rgb(0x2b, 0x31, 0x2f),
    input: Color::Rgb(0x36, 0x3c, 0x39),
    foreground: Color::Rgb(0xee, 0xee, 0xef),
    terminal_foreground: Color::Rgb(0xcd, 0xd7, 0xce),
    muted: Color::Rgb(0x97, 0x9a, 0x99),
    dim: Color::Rgb(0x67, 0x6c, 0x6a),
    accent: Color::Rgb(0x99, 0xb9, 0xcd),
    accent_foreground: Color::Rgb(0x15, 0x1c, 0x19),
    solid: Color::Rgb(0xee, 0xee, 0xef),
    solid_foreground: Color::Rgb(0x0f, 0x14, 0x12),
    working: Color::Rgb(0xe5, 0xc0, 0x7b),
    blocked: Color::Rgb(0xf0, 0x70, 0x5f),
    done: Color::Rgb(0x76, 0xa8, 0xff),
    idle: Color::Rgb(0x67, 0x6c, 0x6a),
    pill: Color::Rgb(0x2a, 0x30, 0x2e),
    shadow: Color::Rgb(0x06, 0x08, 0x06),
};

/// The app's paper theme: light.
pub const PAPER: Theme = Theme {
    name: "paper",
    background: Color::Rgb(0xff, 0xff, 0xff),
    canvas: Color::Rgb(0xfa, 0xfa, 0xf9),
    chrome: Color::Rgb(0xf1, 0xf1, 0xee),
    surface: Color::Rgb(0xff, 0xff, 0xff),
    popover: Color::Rgb(0xff, 0xff, 0xff),
    hover: Color::Rgb(0xf3, 0xf3, 0xf3),
    selected: Color::Rgb(0xed, 0xed, 0xed),
    border: Color::Rgb(0xe8, 0xe8, 0xe8),
    input: Color::Rgb(0xd9, 0xd9, 0xd9),
    foreground: Color::Rgb(0x1b, 0x1b, 0x1e),
    terminal_foreground: Color::Rgb(0x25, 0x27, 0x2c),
    muted: Color::Rgb(0x69, 0x69, 0x6a),
    dim: Color::Rgb(0x96, 0x96, 0x98),
    accent: Color::Rgb(0x1f, 0x62, 0xd0),
    accent_foreground: Color::Rgb(0xff, 0xff, 0xff),
    solid: Color::Rgb(0x1b, 0x1b, 0x1e),
    solid_foreground: Color::Rgb(0xff, 0xff, 0xff),
    working: Color::Rgb(0x9a, 0x67, 0x00),
    blocked: Color::Rgb(0xc9, 0x3c, 0x2c),
    done: Color::Rgb(0x2f, 0x6f, 0xe4),
    idle: Color::Rgb(0xa8, 0xa8, 0xaa),
    pill: Color::Rgb(0xf6, 0xf6, 0xf6),
    shadow: Color::Rgb(0xc9, 0xc5, 0xbc),
};

/// The app's atom-one-dark theme.
pub const ATOM_ONE_DARK: Theme = Theme {
    name: "atom-one-dark",
    background: Color::Rgb(0x21, 0x25, 0x2b),
    canvas: Color::Rgb(0x1c, 0x1f, 0x24),
    chrome: Color::Rgb(0x16, 0x19, 0x1d),
    surface: Color::Rgb(0x21, 0x25, 0x2b),
    popover: Color::Rgb(0x2e, 0x32, 0x38),
    hover: Color::Rgb(0x2d, 0x31, 0x37),
    selected: Color::Rgb(0x35, 0x39, 0x3e),
    border: Color::Rgb(0x36, 0x3a, 0x3f),
    input: Color::Rgb(0x40, 0x44, 0x49),
    foreground: Color::Rgb(0xee, 0xee, 0xef),
    terminal_foreground: Color::Rgb(0xab, 0xb2, 0xbf),
    muted: Color::Rgb(0x9c, 0x9e, 0xa1),
    dim: Color::Rgb(0x6f, 0x71, 0x75),
    accent: Color::Rgb(0x61, 0xaf, 0xef),
    accent_foreground: Color::Rgb(0x21, 0x25, 0x2b),
    solid: Color::Rgb(0xee, 0xee, 0xef),
    solid_foreground: Color::Rgb(0x18, 0x1b, 0x1f),
    working: Color::Rgb(0xe5, 0xc0, 0x7b),
    blocked: Color::Rgb(0xe0, 0x6c, 0x75),
    done: Color::Rgb(0x61, 0xaf, 0xef),
    idle: Color::Rgb(0x6f, 0x71, 0x75),
    pill: Color::Rgb(0x35, 0x39, 0x3e),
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

    /// The app draws a terminal on the theme's `background` and gives it the
    /// theme's `terminal_foreground` as its default text, so a theme must name
    /// both as real colors, not leave them to the emulator's built-in ones.
    #[test]
    fn every_theme_names_the_terminal_colors_it_draws() {
        for (name, theme) in THEMES {
            let (fg, bg) = (rgb(theme.terminal_foreground), rgb(theme.background));
            assert_ne!(fg, crate::vt::DEFAULT_FG, "{name} names its terminal text");
            assert_ne!(bg, crate::vt::DEFAULT_BG, "{name} names its terminal floor");
        }
        // Graphite's, as the app resolves them (its settings table and a shot agree).
        assert_eq!(rgb(GRAPHITE.background), [0x17, 0x19, 0x1d], "graphite's terminal floor, as the app draws it");
        assert_eq!(rgb(GRAPHITE.terminal_foreground), [0xd2, 0xd4, 0xd9], "graphite's terminal text, as the app gives it");
    }
}
