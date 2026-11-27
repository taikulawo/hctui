//! herdr-tui: a terminal window on herdr-core. The window arranges nothing;
//! the core runs everything. Spaces, tabs and agents on the left; the focused
//! agent as a live terminal or as its chat transcript; a composer that types
//! into it.
//!
//! The binary is a thin wrapper: everything here is a library so the window's
//! pieces test without a terminal, and the integration tests drive them.

pub mod app;
pub mod chat;
pub mod core;
pub mod find;
pub mod keys;
pub mod model;
pub mod term;
pub mod theme;
pub mod ui;
pub mod vt;
