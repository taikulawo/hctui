//! hctui: a terminal client of herdr-core. Spaces, tabs and agents on the
//! left; live terminals on the right. It draws; the core runs everything.

use hctui::{app, core, mosh};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match mosh::parse_cli(&args) {
        Ok(mode) => mode,
        Err(e) => {
            eprintln!("hctui: {e}");
            std::process::exit(1);
        }
    };
    match mode {
        mosh::Mode::Help => {
            print!("{HELP}");
        }
        mosh::Mode::Version => {
            println!("hctui {}", env!("CARGO_PKG_VERSION"));
        }
        mosh::Mode::Commands => {
            // Every command this window runs, with its arguments and its key,
            // as `herdr-app commands` lists the app's.
            for cmd in hctui::command::COMMANDS {
                let key = hctui::command::key_for(cmd.name).map(|k| format!("  [{k}]")).unwrap_or_default();
                println!("{}{key}\n    {}", cmd.name, cmd.about);
                for (name, required, what) in cmd.args {
                    println!("    {}{name}: {what}", if *required { "*" } else { " " });
                }
            }
        }
        mosh::Mode::Mosh { target, session, extra_args } => match run_mosh(&target, session.as_deref(), &extra_args) {
            Ok(0) => {}
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("hctui: {e}");
                std::process::exit(1);
            }
        },
        mosh::Mode::Local { session } => {
            if let Err(e) = run(session.as_deref()) {
                eprintln!("hctui: {e}");
                std::process::exit(1);
            }
        }
    }
}

const HELP: &str = "\
hctui: a terminal window on herdr-core.

Usage: hctui [--session <name>]
       hctui --mosh <target> [--session <name>] [-- <mosh-args>...]
       hctui [--commands | --version | --help]

  --mosh <target>   connect over mosh to hctui on a remote machine
                    (user@host[:port], ssh://..., or a Host from ~/.ssh/config)
  --session <name>  pick the herdr-core session (local, or remote with --mosh)
  -- <mosh-args>    extra options forwarded to mosh (e.g. -p 60010 --predict=never)
  --commands        every command the window runs, with its arguments and key

hctui is a full-screen window and does not nest: started inside a herdr
terminal (its own panes included), it refuses and names that terminal.

The window arranges nothing; the core runs everything. Spaces, tabs and
splits are shared with every Herdr client through the core's document.

Keys
  ctrl+p   every command by name (ctrl+k goes to a space, tab or agent)
  ctrl+b   the sidebar: arrows pick a space or agent, enter opens
  ctrl+n   split the focused pane right (empty: a shell)
  ctrl+q   quit (the core keeps every program running)

  ctrl+shift+t  a new tab        ctrl+shift+w  close the tab
  ctrl+shift+x  close the pane   ctrl+shift+z  zoom the pane
  ctrl+shift+o  split right      ctrl+shift+e  split down
  ctrl+shift+n  a new space      ctrl+shift+b  hide or show the sidebar
  ctrl+shift+p  the command palette
  ctrl+shift+f  search the terminal's screen and history
  alt+1..9      show a space     alt+hjkl      move between panes
  alt+up/down   the previous / next agent
  ctrl+pageup   the previous tab ctrl+pagedown the next tab
  ctrl+shift+pageup / pagedown  the previous / next space
  f2            rename the tab   shift+f2      rename the space
  ?             every key and mouse gesture

Keys are rebindable in ~/.config/hctui/keys.json; settings.json picks the
theme (graphite, ink, moss, paper, atom-one-dark) and what parts show.

The pane takes every other key: plain ctrl+letters and ctrl+[ stay with the
program.

Mouse
  click a space or agent to open it; click a tab to switch
  click a machine's + or + New space there; right-click for Settings or Add machine
  click a pane to focus it; drag to select text (copied on release)
  drag the sidebar edge or a divider to resize; click a header's buttons to split,
  zoom or close
  right-click a pane for its menu (the program's own when it takes the mouse)
  wheel over the pane: the program's if it takes the mouse, else history
  shift+wheel always walks history; middle click pastes
";

fn run_mosh(target: &mosh::MoshTarget, session: Option<&str>, extra_args: &[String]) -> Result<i32, String> {
    ensure_not_nested()?;
    let bin = mosh::program();
    let remote = mosh::remote_hctui_argv(session)?;
    let argv = mosh::build_argv(&bin, target, extra_args, &remote);
    let status = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .status()
        .map_err(|e| format!("cannot run `{}` (is mosh installed?): {e}", argv[0]))?;
    Ok(status.code().unwrap_or(1))
}

fn run(session: Option<&str>) -> Result<(), String> {
    ensure_not_nested()?;
    let (tx, rx) = core::channel();
    // Terminal input and core messages share one channel: the input thread
    // forwards keys/mouse/paste as `Msg::Input`, so the main loop blocks on
    // a single source instead of polling two.
    core::spawn_input(tx.clone());
    let mut app = app::App::new();
    match session {
        Some(name) => {
            let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> =
                std::env::vars_os().filter(|(k, _)| k != "HC_SESSION").collect();
            env.push(("HC_SESSION".into(), name.into()));
            app.connect_with(tx, env)?;
        }
        None => app.connect(tx)?,
    }
    app::run(app, rx).map_err(|e| e.to_string())
}

/// hctui is a full-screen window; starting it inside a terminal that
/// herdr-core runs (a pane here or in the desktop app) would nest it in
/// itself. The core marks every program it starts with `HC_TERMINAL_ID`.
fn ensure_not_nested() -> Result<(), String> {
    match std::env::var_os("HC_TERMINAL_ID").filter(|term| !term.is_empty()) {
        Some(term) => Err(format!(
            "cannot start inside a herdr terminal (this is {}): hctui does not nest; run it from a normal terminal",
            term.to_string_lossy()
        )),
        None => Ok(()),
    }
}
