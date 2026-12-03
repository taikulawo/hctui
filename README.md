# hctui

A terminal window on [herdr-core](../herdr-core), the same window the desktop
app is, in a terminal. The core runs the programs; this draws them: spaces and
their tabs and splits on the left, the agents it can see, and each pane as a
live terminal.

```
 ▤ Herdr        ^P ^B │ ▸ 1 × ✦ 2 ●                    Files Diff +
 Spaces Agents 2     │ ▸ build  /repo      ⊟ ⊞ ⤢ ×  ▸ sh  /repo   ⊟ ⊞ ⤢ ×
 ─────────────────────┼────────────────────────────────────────────────────
 ▤ This computer ● +  │  right pane           │ the program, as it drew it
 H repo /data00/co…   │                       │
 ✦ 1 agent      ◐ now │                       │
 ▸ 2 build      ○ now │                       │
                      │                       │
 ◦ hctui ? help …     │                                       quit ^Q
```

It is a client, like the desktop app: nothing here keeps a program alive, and
quitting leaves every terminal running in the core. Spaces, tabs and splits
live in the core's shared `herdr-app` document, so a screen here and the
desktop app (or another `hctui`) on the same core see the same structure.

## Installing

Requires Rust 1.85+ (Rust 2024 edition) to build, and `hc` (from `herdr-core`)
on `PATH` to run.

Install the `hctui` binary directly from GitHub into `~/.cargo/bin`:

```sh
cargo install --git https://github.com/taikulawo/hctui --locked
```

Or from a local checkout:

```sh
git clone https://github.com/taikulawo/hctui.git
cd hctui
cargo install --path . --locked
```

If you prefer installing the release binary into `~/.local/bin` (for example,
without adding `~/.cargo/bin` to `PATH`):

```sh
cargo build --release
mkdir -p ~/.local/bin
install -m 755 target/release/hctui ~/.local/bin/hctui
```

Make sure `~/.cargo/bin` (or `~/.local/bin`) is on `PATH`, then verify:

```sh
hctui --version
```

`hctui --mosh` also searches `~/.local/bin`, `~/.cargo/bin`, `/opt/homebrew/bin`
and `/usr/local/bin` on remote machines automatically.

To upgrade an existing install, re-run `cargo install` with `--force`; to
remove it, run `cargo uninstall hctui` (or delete `~/.local/bin/hctui`).

## Running

```sh
hctui
# or directly from a checkout:
cargo run --release
```

It talks to the core through `hc connect`, so it reaches the same core `hc`
does (`HC_SESSION` or `--session <name>` picks one) and `hc` starts it when
none is running. The only requirement is `hc` on `PATH`. On first run it writes
`~/.config/hctui/` with a default `keys.json` and `settings.json`, both
editable.

hctui is a full-screen window and does not nest: started inside a herdr
terminal (its own panes included), it refuses and says which terminal it found.
Run it from a normal terminal instead.

To attach over [Mosh](https://mosh.org) to `hctui` running on a remote machine
(UDP roaming and disconnect resilience for the whole TUI):

```sh
hctui --mosh user@host[:port] [--session <name>] [-- <mosh-args>...]
```

## What it does, as the desktop app does

- **Spaces** are folders, grouped under the computer they live on. Each holds
  tabs; each tab holds panes split right or down. The structure is the core's:
  it is read from and written to the shared document, so every client agrees.
- **Panes** are the app's panes: live terminals, split right (^N,
  ⇧^O) or down (⇧^E), zoomed (⇧^Z), resized by dragging the divider,
  swapped by dragging a pane's header, renamed from its menu.
- **Tabs** are work in a space: new (⇧^T), closed (⇧^W), renamed (F2),
  moved, or settled (put away, still running).
- **Spaces** are made with ⇧^N, a machine's `+`, or `+ New space there` on an
  empty machine; closed, renamed, or moved from the command palette.
- **Machines** are the computers the core reaches (`hc machine add`); spaces
  are grouped under each, and a terminal there is `vps/t7`. A machine's header
  right-clicks to connect now, open a local `mosh` terminal (`machine.mosh`),
  rename or forget it (forgetting asks first). Add machine (in the window's
  context menu), the Settings →
  Machines sheet, and the command palette also offer `mosh` connections to
  known SSH machines or `~/.ssh/config` hosts.
- **Agents** lists every program that reports a status (OSC 7501), pinned
  first, then blocked > done > working > idle. "Done" and "idle" come from the
  shared `herdr.seen` label every client writes, so an agent you have looked at
  here is idle on the desktop too; pinning is the shared `herdr.pinned`.
  Sub-agents show under their parent as a tree (Space folds it; a kept
  sub-agent shows once, in the tree, unless pinned); a parent takes its most
  urgent sub-agent's place in the order, and a sub-agent is never "done".
- **Agent context memory** (`docs/AGENT_CONTEXT.md`): reads synced `hctui.goal`
  and `hctui.summary` terminal labels (manual tab/pane/agent names always take
  priority), shows task short titles in the sidebar and pane top bar, pops a
  compact hover/keyboard context preview card beside the sidebar without leaving
  the active workspace, enriches attention toasts, supports quick inline editing
  (`Set note / goal`, sidebar `g`, `terminal.goal`), and includes an optional
  Claude Code hook script (`scripts/hctui-agent-context-hook.py`).
- **Peek** shows a terminal with no pane of its own (a sub-agent, or one
  started elsewhere) over the tab; Enter keeps it as a tab.
- **Files** and **Changes** panels read the focused pane's folder through the
  core, so a remote folder reads there; Changes shows `git status` and a
  file's diff. The app's `layout.select`/`show`/`hide` for its `panel` and
  `panel-body` stack open the same panel here.
- **Find** (^F) searches the terminal's screen and history.
- **Copy mode**: select with the mouse, or `terminal.select` / `select_all`
  and `terminal.adjust_selection` from the palette; the selection copies to the
  clipboard on release (OSC 52 and `wl-copy`/`xclip`/`pbcopy`).
- **Send images & files**: uses the core's `terminal.put` (up to 8 MB) and
  pastes the landed path into the active terminal. Locally (e.g. macOS
  Alacritty connected to remote machines), `Cmd+V` with a screenshot, `Ctrl+V`
  on remote panes (`terminal.paste_image`), or dropping/pasting local file paths
  onto a remote pane uploads automatically; `terminal.put` sends any local file.
  Over SSH, `terminal.upload` (also in the pane menu as **Upload from browser**)
  opens a token-protected HTTP upload page where you can `Cmd+V` screenshots or
  drop files directly into the focused pane (configurable under `"upload"` in
  `settings.json`).
- **The command palette** (^P, or ^K for the go-to picker) lists every command
  by name, the way `herdr-app commands` does.

## Keys

The window's own chords are the app's, where a terminal can send them; plain
ctrl+letters and ctrl+[ stay with the program, since shells and editors need
them. Everything is rebindable in `~/.config/hctui/keys.json` (sections
`global` and `terminal`, actions `name:arg` or an object with args).

| key | what |
| --- | --- |
| ^P | every command by name; ^K goes to a space, tab or agent |
| ^B | the sidebar: ↑↓ pick, Enter open |
| ^N | split the pane right; ⇧^E down, ⇧^O right |
| ⇧^T | a new tab; ⇧^W close it |
| ⇧^X | close the pane; ⇧^Z zoom it |
| ⇧^N | a new space |
| alt+1..9 | show a space; alt+hjkl move between panes |
| alt+↑↓ | the previous / next agent |
| ^PgUp/Dn | the previous / next tab; ⇧^PgUp/Dn the space |
| ^F | search the terminal's screen and history |
| F2 / ⇧F2 | rename the tab / the space |
| ^Q | quit; every program keeps running |
| ? | every key and mouse gesture |

## Mouse

- Click a space, an agent or a tab to open it; click a machine's `+` or
  `+ New space there`.
- Click a pane to focus it; drag to select text (copied on release). Drag a
  divider to resize two panes; drag a pane's header onto another to swap them.
- The pane header's buttons split, zoom and close it. `Files` and `Diff` on
  the tab bar open the right-hand panels.
- Right-click a pane for its menu (the program's own when it takes the mouse;
  Shift+right-click is always the window's). A pane's menu renames, splits,
  zooms, closes, switches where right-clicks go, and sends a kept sub-agent
  back to its parent. A tab, a space, a machine's header and the empty window
  have their own menus; the empty window's is the app's global menu —
  Settings, Keybinds, Reload config, Detach — then New space and Add machine.
- The wheel goes to the program when it takes the mouse, else walks history;
  Shift+wheel always walks history; middle click pastes.

## Configuration

`~/.config/hctui/` (`$HCTUI_HOME` overrides it):

- `keys.json` — what every key does, in the app's format.
- `settings.json` — `theme` (`graphite`, `ink`, `moss`, `paper`,
  `atom-one-dark`), whether the `sidebar` and `agents` parts show,
  `sidebar_width`, and optional `upload` (`bind`, `port`, `host`, `token`) for
  the built-in browser upload page.

A broken file is reported in the status line and the defaults stay, as the app
keeps the last good version. **Reload config** (the window's menu, or a key
bound to `app.reload_config`) reads both files again without a restart; a
broken one keeps what was in force and says which file it was. **Detach**
(also a menu row) leaves the core and its programs running and closes the
window, as `^Q` does.

## Layout

| file | what |
| --- | --- |
| `src/core.rs` | the framed connection through `hc connect` |
| `src/vt/` | the screen (alacritty_terminal): frame, keys, mouse, history, find |
| `src/layout.rs` | a tab's pane tree: split, close, zoom, neighbor, rects |
| `src/workspace.rs` | spaces, tabs and panes, and the shared document |
| `src/model.rs` | terminals, machines, the agent list and its attention rules |
| `src/mosh.rs` | mosh target parsing, command building, and CLI `--mosh` mode |
| `src/command.rs` | every command and its arguments |
| `src/actions.rs` | what each command does |
| `src/config.rs` | `keys.json` and `settings.json` |
| `src/files.rs` | the Files and Changes panels' calls and parsing |
| `src/put.rs` | `terminal.put` path quoting/parsing, clipboard images, and the HTTP upload page |
| `src/term.rs` | one terminal: attach, feed, encode keys, snapshot |
| `src/app.rs` | the state and the loop |
| `src/keys.rs` | keys and the mouse, as commands |
| `src/ui.rs` | drawing only |

It uses `ratatui` and `crossterm` for the screen, keys and mouse, and
`alacritty_terminal` to draw each pane, so a pane looks exactly like the
program drew it.

## What it doesn't have

The desktop app's GPU window, fonts, images and Kitty graphics, its
JavaScript mods and layouts, its update and telemetry machinery, and the OS
window controls. Mods are trusted code with no TUI equivalent here; the
window is one layout, customizable by theme and by which parts show.

The app's own scale (its zoom, `app.zoom_*`), its OS window controls
(`window.minimize`/`maximize`), and its update, welcome, feedback and
mod-layout machinery (`app.check_updates`, `app.update*`, `app.welcome`,
`app.whats_new`, `app.feedback`, `app.hide*`, `app.show_all`, `layout.clone`/
`reset`/`set`/`switch`, `mod.clone`/`open`) are the
desktop's. The ones a key could reach answer honestly here rather than doing
nothing: `window.close` quits, `app.settings` says where the files are, and
the zoom commands say the size is the terminal's.

Worktrees are the app's `worktree` mod (its own git dialogs), not a core
command; `space.new` in a checkout is how one is opened here.
