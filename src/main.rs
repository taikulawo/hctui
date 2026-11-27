//! herdr-tui: a terminal client of herdr-core. Spaces, tabs and agents on the
//! left; the focused agent as a live Terminal or as its Chat transcript; a
//! composer that types into it. It draws; the core runs everything.

mod app;
mod chat;
mod core;
mod find;
mod keys;
mod model;
mod term;
mod theme;
mod ui;
mod vt;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => {
            print!("{HELP}");
            return;
        }
        Some("--version" | "-V") => {
            println!("herdr-tui {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    if let Err(e) = run() {
        eprintln!("herdr-tui: {e}");
        std::process::exit(1);
    }
}

const HELP: &str = "\
herdr-tui: a terminal window on herdr-core.

Usage: herdr-tui

Keys
  ctrl+t   the focused agent as a live terminal
  ctrl+e   the focused agent as a chat (its transcript) and the composer;
           again: each tool call instead of the folded count
  ctrl+b   the agents sidebar: arrows pick, enter opens
  ctrl+k   search spaces, tabs and agents
  ctrl+n   a new tab: type a command, empty for a shell
  ?        every key and mouse gesture
  ctrl+q   quit (the core keeps every program running)

In the composer: Enter sends, Alt+Enter starts a new line, Tab returns to
the terminal. The pane takes every other key.

Mouse
  click a space or agent to open it; click a tab to switch
  click + New space, a machine's +, or + Add machine
  click the pane to focus it; drag to select text (copied on release)
  wheel over the pane: the program's if it takes the mouse, else history
  shift+wheel always walks history; middle click pastes
";

fn run() -> Result<(), String> {
    let (tx, rx) = core::channel();
    let core = core::Core::connect(tx)?;
    let app = app::App::new(core);
    app::run(app, rx).map_err(|e| e.to_string())
}
