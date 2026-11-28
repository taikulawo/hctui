# herdr-tui

A terminal window on [herdr-core](../herdr-core). The core runs the programs;
this draws them: spaces and their tabs on the left, the agents it can see, the
focused agent as a live terminal or as its chat transcript, and a composer that
types into it.

```
 ▤ Herdr        ⌘K ⌘B │ ✦1 ● ✦2 ◐ + ^N
 Spaces Agents 3      │ ▸ codex  devbox:/data00/codes/repo    Chat  Terminal ^T
 ─────────────────────┼──────────────────────────────────────────────────────
 ▤ This computer ●    │  What the agent said, in a column.
 R repo /data00/code… │
 ✦ 1 claude       ◐ 5m │                    ┌ you, in a bubble ┐
 A api            ○ 2h │
 + New space          │  ▸ Ran 3 commands
 + Add machine        │
                      │  ┌ Message claude ───────────────┐
                      │  │ + Enter send · Alt+Enter  gpt ─┘
                      │  └───────────────────────────────┘
 ◦ demo mode  ? help  │ Tab focus · ^T terminal · ^B sidebar · ^E tools · ^K search
```

It is a client, like the desktop app: nothing here keeps a program alive, and
quitting leaves every terminal running in the core.

## Running

```sh
cargo run --release
```

It talks to the core through `hc connect`, so it reaches the same core `hc`
does (`HC_SESSION` picks one) and `hc` starts it when none is running. The
only requirement is `hc` on `PATH`: the terminal emulator is
[`alacritty_terminal`](https://crates.io/crates/alacritty_terminal), built from
the crate, so there is no Zig and no Ghostty checkout to fetch.

Nothing of herdr-core is linked: the protocol, the terminal emulator binding
and the drawing are all here.

## What it shows

- **Spaces** are folders, listed under the computer they live on, each with
  its agents numbered under it and marked with their status: a ring when idle,
  a half ring while working, a dot when done, a filled ring when they need you.
  The first terminal in a folder makes its space, the next one is a tab there. A new tab (^N) starts in the focused space's
  folder; type a command or leave it empty for a shell.
- **Machines** are the computers the core reaches (`hc machine add`). Once
  there is more than one, the spaces are grouped under a header per machine —
  `▣ This computer`, then `⛁ vps` — with a connection dot, why it isn't
  connected, and a `+` for a new space there. A terminal on another machine
  is addressed `vps/t7`, and its folder there is its own space, not this
  computer's. `+ Add machine` takes an ssh target and adds it.
- **Tabs** are terminals, left to right, numbered, with a status dot.
- **Agents** lists every terminal running a program, most urgent first
  (blocked, done, working, idle), saying how it stands and when it last
  changed. Enter opens it. A remote one names its machine (`vps/t4`).
- **New space** and **Add machine** ask in a dialog: a folder (empty for this
  one) or an ssh target (`user@host[:port]`).
- **Terminal** is the live screen: colors, cursor, wide characters, the
  program's own keyboard and mouse modes. Shift+PageUp/PageDown/Home/End walk
  the history.
- **Chat** reads the agent's own transcript — Claude Code's
  `~/.claude/projects/<folder>/<session>.jsonl` or Codex's
  `~/.codex/sessions/**/rollout-*.jsonl` — and draws the conversation with its
  tool calls folded into one row. ^E again opens each call. The composer
  types into the same agent through the core.
- **Search** (^K) is a palette over every space, tab and agent; type to
  narrow, ↑↓ to pick, Enter to open.
- **Keys** (?) lists every key and mouse gesture.

## Mouse

- Click `quit` at the status line's right end to leave (^Q does the same);
  either way every program keeps running in the core.
- Click a space or an agent in the sidebar to open it; click a tab to switch;
  click `+ New space`, a machine's `+`, or `+ Add machine`.
- Click the pane to focus it. Drag to select text; releasing copies it (OSC 52
  for the outer terminal, and `wl-copy` / `xclip` / `pbcopy` / `clip.exe` when
  one exists).
- The wheel goes to the program when it takes the mouse, and walks history
  otherwise. Shift+wheel always walks history; Shift+click always selects.
- Middle click types the primary selection (`xclip -selection primary`).
- A program that asked for the mouse gets clicks and drags at its own cells,
  encoded for its tracking mode and format.

## Layout

The window is one file per concern:

| file | what |
| --- | --- |
| `src/core.rs` | the framed connection through `hc connect`: calls, events, streams |
| `src/vt/` | the screen (alacritty_terminal): its frame, keys, mouse, history |
| `src/model.rs` | spaces, tabs, terminals, machines and the agents rollup (no IO) |
| `src/find.rs` | the ^K palette: what can be opened, and what a query keeps |
| `src/term.rs` | one terminal: attach, feed bytes, encode keys, snapshot |
| `src/chat.rs` | transcripts: find, read, parse, fold tool calls |
| `src/app.rs` | the state and the loop: keys, core messages, timers |
| `src/ui.rs` | drawing only |

It uses `ratatui` and `crossterm` for the screen, keys and mouse, and
`alacritty_terminal` (the emulator Alacritty uses) to draw each pane, so a
pane looks exactly like the program drew it.

## Status

Early. It draws what the core reports and sends what you type; it has no pane
splits and no config beyond the core's session.
