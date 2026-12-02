//! hctui: a terminal window on herdr-core. The window arranges nothing;
//! the core runs everything. Spaces, tabs and agents on the left; live
//! terminals on the right.
//!
//! The binary is a thin wrapper: everything here is a library so the window's
//! pieces test without a terminal, and the integration tests drive them.

pub mod actions;
pub mod agents;
pub mod app;
pub mod command;
pub mod config;
pub mod core;
pub mod files;
pub mod find;
pub mod keys;
pub mod links;
pub mod layout;
pub mod model;
pub mod mosh;
pub mod programs;
pub mod put;
pub mod ssh;
pub mod term;
pub mod theme;
pub mod ui;
pub mod vt;
pub mod workspace;
pub mod worktree;
