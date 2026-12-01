//! herdr-tui: a terminal client of herdr-core. Spaces, tabs and agents on the
//! left; the focused agent as a live Terminal or as its Chat transcript; a
//! composer that types into it. It draws; the core runs everything.

use herdr_tui::{app, core};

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
        Some("--commands") => {
            // Every command this window runs, with its arguments and its key,
            // as `herdr-app commands` lists the app's.
            for cmd in herdr_tui::command::COMMANDS {
                let key = herdr_tui::command::key_for(cmd.name).map(|k| format!("  [{k}]")).unwrap_or_default();
                println!("{}{key}\n    {}", cmd.name, cmd.about);
                for (name, required, what) in cmd.args {
                    println!("    {}{name}: {what}", if *required { "*" } else { " " });
                }
            }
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

Usage: herdr-tui [--commands | --version | --help]

  --commands  every command the window runs, with its arguments and key

The window arranges nothing; the core runs everything. Spaces, tabs and
splits are shared with every Herdr client through the core's document.

Keys
  ctrl+p   every command by name (ctrl+k goes to a space, tab or agent)
  ctrl+t   the pane as its live terminal; ctrl+e its chat (again: tools)
           a coding agent opens on its chat; the pane header switches
  ctrl+b   the sidebar: arrows pick a space or agent, enter opens
  ctrl+n   split the focused pane right (empty: a shell)
  ctrl+q   quit (the core keeps every program running)

  ctrl+shift+t  a new tab        ctrl+shift+w  close the tab
  ctrl+shift+x  close the pane   ctrl+shift+z  zoom the pane
  ctrl+shift+o  split right      ctrl+shift+e  split down
  ctrl+shift+n  a new space      ctrl+shift+b  hide or show the sidebar
  ctrl+shift+p  the command palette
  ctrl+alt+f    search the terminal's screen and history
  alt+1..9      show a space     alt+hjkl      move between panes
  alt+up/down   the previous / next agent
  ctrl+pageup   the previous tab ctrl+pagedown the next tab
  ctrl+shift+pageup / pagedown  the previous / next space
  f2            rename the tab   shift+f2      rename the space
  ?             every key and mouse gesture

Keys are rebindable in ~/.config/herdr-tui/keys.json; settings.json picks the
theme (graphite, ink, moss, paper, atom-one-dark) and what parts show.

In the composer: Enter sends, Alt+Enter starts a new line, Tab returns to
the terminal. The pane takes every other key: ctrl+letters and ctrl+[ stay
with the program.

Mouse
  click a space or agent to open it; click a tab to switch
  click + New space, a machine's +, or + Add machine
  click a pane to focus it; drag to select text (copied on release)
  drag a divider to resize two panes; click a header's buttons to split,
  zoom or close
  right-click a pane for its menu (the program's own when it takes the mouse)
  wheel over the pane: the program's if it takes the mouse, else history
  shift+wheel always walks history; middle click pastes
";

fn run() -> Result<(), String> {
    let (tx, rx) = core::channel();
    // Terminal input and core messages share one channel: the input thread
    // forwards keys/mouse/paste as `Msg::Input`, so the main loop blocks on
    // a single source instead of polling two.
    core::spawn_input(tx.clone());
    let mut app = app::App::new();
    app.connect(tx)?;
    app::run(app, rx).map_err(|e| e.to_string())
}
