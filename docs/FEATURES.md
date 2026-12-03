# herdr-app → hctui: the feature inventory

Every feature, command, key, button and gesture the desktop app has, and what
this window does about it. Written against `herdrdev/herdr-app` at
`4c14b47` (its `src/commands.rs`, `defaults/keys.json`, `defaults/mods/*`,
`defaults/layouts/main.json` and `docs/commands.md`).

Status words:

- **done** — this window has it, tested.
- **todo** — in scope; this window must grow it.
- **desktop** — a property of the desktop app itself (GPU window, fonts,
  images, mods, layouts, updates, OS window controls). Not reproducible in a
  terminal; this window says so honestly rather than pretending.

The rule from `AGENTS.md` holds throughout: the window is a viewer. Anything
that needs the core to know something new is a core change, not one here.

---

## 1. Commands (79 in the app, `herdr-app commands`; 80 here, with `space.reopen`)

| # | command | app | this window |
|---|---------|-----|-------------|
| 1 | `space.new` | name, folder, tab, argv, task, machine, focus | **done**, `focus:false` included; the machine default (focused space's machine for keys/clicks, this computer for scripts) |
| 2 | `space.close` | id, confirmed | **done** |
| 3 | `space.rename` | id, name | **done** |
| 4 | `space.move` | id, index | **done** |
| 5 | `tab.new` | name, space, folder, argv, task, mod, props, focus | **done**, `focus:false` included; `mod`/`props` are **desktop** (mods) |
| 6 | `tab.close` | id, confirmed | **done**, `confirmed` included |
| 7 | `tab.rename` | id, name | **done** |
| 8 | `tab.move` | id, index, by | **done** |
| 9 | `pane.split` | direction, pane, argv, mod, props | **done**; `mod`/`props` **desktop** |
| 10 | `pane.close` | pane | **done** |
| 11 | `terminal.open` | argv, folder, place, name | **done**, `name` included |
| 12 | `terminal.keep` | terminal, place | **done** |
| 13 | `terminal.park` | terminal | **done** |
| 14 | `terminal.right_click` | to, terminal | **done** |
| 15 | `terminal.pin` | terminal, pinned | **done**, and the row's hover pin button |
| — | `terminal.goal` | terminal, goal | **done**, sets/clears synced `hctui.goal` task note (right-click menu, sidebar `g`, palette) |
| 16 | `terminal.kill` | terminal | **done** |
| 17 | `space.select` | index, id | **done** |
| 18 | `space.next` | — | **done** |
| 19 | `space.prev` | — | **done** |
| 20 | `tab.select` | index, id | **done** |
| 21 | `tab.settle` | id | **done**, and a blocked agent brings it back |
| 22 | `tab.unsettle` | id | **done** |
| 23 | `tab.next` | — | **done** |
| 24 | `tab.prev` | — | **done** |
| 25 | `pane.zoom` | pane | **done** |
| 26 | `pane.rename` | pane, name | **done** |
| 27 | `pane.focus` | pane, terminal | **done** |
| 28 | `pane.go` | direction | **done** |
| 29 | `pane.resize` | direction, pane, px | **done** (weights, not px) |
| 30 | `pane.swap` | direction, pane, target | **done** |
| 31 | `terminal.peek` | terminal | **done**, the keep-space rule and "go to" |
| 32 | `terminal.show` | terminal, pane | **done**; no terminal = back to the pane's own |
| 33 | `terminal.select_all` | terminal | **done** |
| 34 | `terminal.select` | terminal, at, to, mode | **done**; `mode` cell/word/line |
| 35 | `terminal.adjust_selection` | terminal, direction | **done** |
| 36 | `terminal.clear_selection` | terminal | **done** |
| 37 | `terminal.copy` | — | **done** |
| 38 | `terminal.scroll` | lines, pages, to, terminal | **done** |
| 39 | `terminal.send_key` | keys, terminal | **done** |
| 40 | `terminal.paste` | — | **done** (pastes text; auto-uploads local file paths to remote terminals; uploads clipboard image when no text) |
| 41 | `terminal.paste_image` | — | **done** (uploads clipboard image via `terminal.put` on remote terminals, else forwards `Ctrl+V`; Alacritty `Cmd+V` empty paste also uploads clipboard images) |
| — | `terminal.put` | path, terminal | **done** (uploads a local file through the core's `terminal.put` and pastes its landed path) |
| — | `terminal.upload` | stop, port, bind | **done** (built-in token-protected HTTP upload page for pasting screenshots / dropping files over SSH) |
| 42 | `terminal.search` | — | **done** |
| 43 | `agent.focus` | terminal | **done** |
| 44 | `agent.next` | — | **done** |
| 45 | `agent.prev` | — | **done** |
| 46 | `agent.select` | index | **done** |
| 47 | `layout.switch` | name | **desktop** (one window; the TUI's parts are fixed) |
| 48 | `layout.clone` | name, as | **desktop** |
| 49 | `mod.clone` | name, as | **desktop** |
| 50 | `layout.set` | layout | **desktop** |
| 51 | `layout.toggle` | id | **done** (sidebar, agents) |
| 52 | `layout.show` | id | **done** (panel, sidebar) |
| 53 | `layout.hide` | id | **done** (panel, sidebar) |
| 54 | `layout.resize` | id, px, weight | **done** (sidebar) |
| 55 | `layout.select` | stack, child | **done** (panel-body: files, changes) |
| 56 | `layout.reset` | name | **desktop** |
| 57 | `mod.open` | name | **desktop** (mods) |
| 58 | `overlay.close` | id | **done** |
| 59 | `app.help` | — | **done**, filterable, from `keys.json` |
| 60 | `app.welcome` | — | **desktop** (first-run frame; this window's help sheet covers it) |
| 61 | `app.whats_new` | — | **desktop** (release notes after an update) |
| 62 | `app.feedback` | message, from | **desktop** (sends to the vendor) |
| 63 | `app.palette` | — | **done**, each command's key shown |
| 64 | `app.settings` | section | **done** (look, alerts, machines; privacy is nothing to set here), from the window's menu and `ctrl-,` |
| 65 | `app.check_updates` | — | **desktop** |
| 66 | `app.update_core` | — | **desktop** (the core's own `hc update`) |
| 67 | `app.reset` | — | **done**, with the reserved `ctrl-alt-shift-escape` |
| 68 | `app.theme` | name | **done** |
| 69 | `app.zoom_in` | — | **desktop** (text scale; the terminal's) |
| 70 | `app.zoom_out` | — | **desktop** |
| 71 | `app.zoom_reset` | — | **desktop** |
| 72 | `app.update` | — | **desktop** |
| 73 | `app.quit` | — | **done** |
| — | `app.detach` | — | **done**, from the window's menu: the core keeps the programs, the window leaves (as `^Q`) |
| — | `app.reload_config` | — | **done**, from the window's menu: `keys.json` and `settings.json` read again; a broken file keeps what was in force |
| 74 | `app.hide` | — | **desktop** (macOS) |
| 75 | `app.hide_others` | — | **desktop** (macOS) |
| 76 | `app.show_all` | — | **desktop** (macOS) |
| 77 | `window.close` | — | **done** (quits) |
| 78 | `window.minimize` | — | **desktop** (the terminal's window) |
| 79 | `window.maximize` | — | **desktop** |

Commands this window adds because a terminal needs them (not in the app):
`app.picker` (^K), `layout.focus_sidebar` (^B), `machine.add`/`connect`/
`mosh`/`rename`/`rm` (the app's sidebar and machine dialog call `hc` directly;
`machine.mosh` opens a local `mosh` terminal to a machine or SSH target, and
`hctui --mosh <target>` attaches over mosh to `hctui` on a remote host),
`panel.files`/`changes`/`refresh`/`close`, and the dialog commands
`__tab.new`, `__sidebar`.

---

## 2. Keys (`defaults/keys.json`, the app's shipped file)

| key | app action | this window |
|-----|-----------|-------------|
| alt-1..9 | `space.select:N` | **done** |
| alt-h/j/k/l, alt-←/→ | `pane.go` | **done** |
| alt-shift-h/j/k/l | `pane.swap` | **done** |
| ctrl-+, ctrl-= / ctrl-- / ctrl-0 | `app.zoom_*` | **desktop** |
| ctrl-1..9 | `tab.select:N` | **done** |
| ctrl-pagedown / ctrl-pageup | `tab.next` / `tab.prev` | **done** |
| ctrl-tab / ctrl-shift-tab | `tab.next` / `tab.prev` | **done** |
| alt-] / alt-[ | `tab.next` / `tab.prev` | **done** |
| ctrl-shift-pagedown / pageup | `space.next` / `space.prev` | **done** |
| alt-down / alt-up | `agent.next` / `agent.prev` | **done** |
| ctrl-?, ctrl-shift-/, ctrl-shift-? | `app.help` | **done** (`?`, F1; ctrl-? and the shifted spellings arrive as the same key) |
| ctrl-shift-b | `layout.toggle:sidebar` | **done** |
| ctrl-shift-n | `space.new` | **done** |
| ctrl-shift-t | `tab.new` | **done** |
| ctrl-shift-k | `mod.open:picker` | **done** as ^K (`app.picker`) |
| ctrl-shift-p | `app.palette` | **done** (^P too) |
| ctrl-, | `app.settings` | **done** |
| (menu only) | `app.reload_config` | **done** from the window's menu; bind it in `keys.json` (e.g. `ctrl-shift-r`) to reach it by key |
| (menu only) | `app.detach` | **done** from the window's menu; `^Q` does the same |
| ctrl-shift-o / ctrl-shift-e | `pane.split:right` / `:down` | **done** |
| ctrl-shift-w | `tab.close` | **done** |
| ctrl-shift-x | `pane.close` | **done** |
| ctrl-shift-z | `pane.zoom` | **done** |
| ctrl-shift-l | `layout.switch` | **desktop** |
| f2 / shift-f2 | `tab.rename` / `space.rename` | **done** |
| ctrl-backspace | `send:^W` | **done** |
| ctrl-left / ctrl-right | `send:ESC b` / `send:ESC f` | **done** |
| ctrl-shift-c / ctrl-shift-v | `terminal.copy` / `terminal.paste` | **done** |
| ctrl-shift-f | `terminal.search` | **done** |
| ctrl-v | `terminal.paste_image` | **done** (remote image upload; local / no-image forwards `Ctrl+V`) |
| ctrl-insert / shift-insert | copy / paste | **done** |
| ctrl-alt-shift-escape | reserved `app.reset` | **done** |

The app's key file also supports object bindings (`{"command":..,"args":{..}}`),
`send:<text>`, `<mod>.<command>` and `terminal` (unbind). This window reads
strings, the `name:first-arg` shorthand and object bindings; `<mod>.<command>`
(mods) is **desktop**.

---

## 3. Mouse

| gesture | app | this window |
|---------|-----|-------------|
| click space / agent / tab | open it | **done** |
| click a machine's `+` or `+ New space there`; context menu `Add machine` | new space / machine | **done** |
| click a pane | focus | **done** |
| drag over a pane | select text, copy on release | **done** |
| drag a divider | resize | **done** |
| drag a pane header | swap panes | **done** |
| header buttons | split right/down, zoom, close | **done** |
| tab bar Files / Changes | open the panel | **done** |
| right-click pane/tab/space/machine/window | menu | **done** (the space menu's worktree items included, each row's key shown) |
| wheel | program, else history | **done** |
| shift+wheel | history | **done** |
| middle click | paste primary | **done** |
| drag a tab | reorder | **done** |
| drag a space | reorder within its machine | **done** |
| double-click a tab | rename | **done** |
| wheel over the tab bar | previous / next tab | **done** |
| ctrl-click a terminal address | peek at it | **done** |
| ctrl-click a URL / file path | open with the system | **done** |
| hover an agent row | pin / unpin button | **done** |
| agents header sort button | pick priority / grouped | **done** |
| picker rows, ctrl+d | go / close a tab | **done** |
| new-menu rows, 1..9 | start an installed agent | **done** |
| Files `←` | back from a preview | **done** |
| Changes file row, Commit | diff, commit | **done** |
| help: type to filter | filter the key list | **done** |
| peek ↗ keep / go, ✕ | keep a tab / focus / close | **done** (keep, go to, close) |
| machine header click | fold; login guidance; reconnect a rebuilt machine | **done** (fold, login hint, `↻` reconnect) |

---

## 4. The window's parts (the app's `main` layout and its mods)

### 4.1 Sidebar chrome (`workspace-chrome`)
- Brand (logo + "Herdr"), search button (picker), sidebar toggle — **done**
  as a title band (`▤ Herdr`, then the agent count and `^P ^B`); the rail
  (narrow) mode is **desktop** look.
- The sidebar is two stacked sections, as the app draws it: **spaces** on
  top, the **agents** panel under them, split by a hairline. A space row is
  followed by one row per tab in that space whose agent is working (folded
  with `▸n`); those agents also appear in the panel's `Working` section, so
  the same status is drawn in both places — **done** (`src/agents.rs`
  `space_active`). `^B` walks the spaces; `→` steps into the agents panel,
  `←` back.
- Footer: Settings, Add machine, update dot — moved to the window's context
  menu (`Settings`, `Add machine`) to keep the sidebar focused on spaces and
  agents; the update dot is **desktop**.
- The app folds the sidebar to a rail by width; here `^B` hides it — **done**.

### 4.2 Spaces (`spaces` mod)
- One row per space: stable color avatar with the name's leading emoji or
  letter, name, and — only when unusual — repo · branch and ↑ahead ↓behind.
  **done** (a stable color from the space's id, an emoji avatar, and the
  folder's `⎇ branch` once it is read).
- Worktrees nest under their main checkout, moved with `space.move` —
  **done** (a worktree's `.git` file names its main checkout, and its space
  sits just after it).
- Grouped by machine once there is more than one: header with monitor/server
  icon, connection dot, state word, fold chevron, `+` (new space there);
  `needs_login` shows the exact `hc machine login` with a Copy button; a
  machine whose programs stop at logout warns; a machine that is down
  offers `↻` to reconnect. **done**.
- Empty state: `+ New space there` under each empty machine (matching
  `herdr-app`), indented into the machine's group — **done**.
- Drag to reorder — **done**.
- Space status shows only when something needs you (● blocked/done) —
  **done** (a dot at the row's right).
- Right-click: Rename, New/Open/Remove worktree (in git), Close — **done**.
- The active space scrolls into view — **done**.

### 4.3 Agents (`agents` mod) — the list this window is judged by
The app gives the agents their own block under the spaces, in the same
sidebar. This window does the same: the panel below the spaces lists every
live agent the core reports, whether or not a space holds its pane.
- A row per agent: program glyph, name (a pane or tab name, else the agent's
  live title, else its address), its space (and the machine for a remote
  agent), status mark, age. The app's per-program SVG icons are **desktop**
  (image assets); a glyph and a tint stand in for them.
- Status marks: spinner **working**, "Needs you" chip **blocked**, dot
  **done**, ring **idle** — **done** as ◐ ◉ ● ○.
- Status is the core's, never guessed: it is what the program last reported
  over OSC 7501 (`terminal.get`'s `status.state`), and hctui does not read it
  off the screen. A program that stops reporting keeps its last word — a
  Claude Code session whose tool call never returns stays `working` in the
  core and in both places this window draws it. `herdr.seen`/`turn` only
  decide whether a finished turn reads `done` or `idle`; they do not clear a
  stale `working` (see 4.1's nested rows for why it shows twice).
- Sections by what the agent needs: Needs you, Done, Recently, Working, Idle;
  pinned agents first. The band at the top counts the agents and how many need
  you.
- Pinned agents first; a pin/unpin button on hover — **done**.
- Sub-agents: a tree under the parent with ├/└ lines and depth, the fold
  chevron (folded: the count, colored by the most urgent child); a parent
  takes its most urgent child's place; a child is never "done"; a kept child
  (one with a pane) shows once, in the tree, unless pinned — **done**.
- Click a row: focus its pane, or peek a terminal with no pane — **done**.
- Empty state: "no agent status yet" — **done**.
- **Priority** / **Grouped by space** sort, from the header's `⇅` button —
  **done**. Grouped puts an agent with no space under its own "No space"
  group, so a pane closed by hand still shows somewhere.

### 4.4 Tabs (`tabs` mod)
- A pill per tab: program icon, name, spinner/dot, `Z` when zoomed, `×` on
  the open one — **done**.
- An unnamed tab follows its lead agent's live title — **done**.
- A tab's status is its most urgent agent across its panes — **done**.
- Drag to reorder, double-click to rename, wheel switches tabs — **done**.
- Right-click: Rename, New tab, Close — **done**.
- `+` opens the new menu (see 4.5) — **done**.
- Files / Changes buttons, remembered per space — **done** (each space's
  panel comes back with it, and the choice is saved).

### 4.5 New menu (`new-menu` mod, the tab bar's `+`)
- Terminal (its key), then "Start an agent": the installed agents the app's
  program table knows (claude, codex, pi, …), numbered 1–9, the not-installed
  ones dimmed and last; then New space, New worktree…, Open worktree…
  **done** (the menu, installed agents first, digits 1–9).

### 4.6 Pane header (`pane` mod)
- Program icon, name (pane name, else program, else title), folder (`~`
  shortened), status spinner / "Needs you" / done dot, and the four buttons
  (split right, split down, zoom/unzoom, close) — **done** (the buttons are
  always shown; the folder is `~`-shortened).
- The body is always the live terminal.

### 4.7 Picker (`picker` mod, go to)
- A search field; spaces with something that needs you first (blocked
  first); quiet spaces folded under "earlier: N quiet spaces"; each tab row
  with its status; last rows: new tab, new space on each connected machine;
  ↑↓, Enter, ctrl+d closes the picked tab, Esc. **done** (no team counts).

### 4.8 Peek (`peek` mod)
- A bar: status glyph, program icon, name, status word, "from <parent>",
  and `↗ keep` (or `↗ go to` when it already has a pane) + `✕`; keeping
  lands in a space on the terminal's machine (the shown one, else its
  nearest ancestor's, else the first there). **done** (bar, keep, go to,
  close, the parent's name, an ancestor's space).

### 4.9 Context menu (`menu` mod)
- Pane: Rename, Split right, Split down, Zoom, right-click target switch,
  Send back to <parent>, Close pane — **done**, each row's key shown at its
  right.
- Tab: Rename, New tab, Close — **done**.
- Space: Rename, New worktree, Open worktree, Remove worktree, Close —
  **done**.
- Window: the app's global menu — Settings, Keybinds, Reload config,
  Detach — then New space and Theme graphite / ink / moss / atom-one-dark —
  **done**, in that order. Reload config rereads `keys.json` and
  `settings.json`; Detach leaves the core running and quits, as `^Q`.

### 4.10 Files panel (`files` mod)
- A lazy tree of the focused pane's folder, read on its machine; folders
  first; `.git` hidden; click a folder to expand, a file to preview; git
  status marks A/M/D/U on files. **done** (tree, preview, folders-first, git
  marks, a `←` back, the binary check, the limit notice).

### 4.11 Changes panel (`changes` mod)
- Header: "Changes", N files, +added / −deleted totals. **done**.
- Changed files: status letter, folder/name, per-file +/−; a conflict is U.
- Diff: hunk headers (`@@`), a line-number gutter, green/red rows,
  horizontal scroll, "Select a file to view its changes", 1,000-file limit.
- A commit message field and a Commit button (`git add -A` then
  `git commit -m`), with the failure shown. **done** (`panel.commit`, a
  message prompt and a Commit button); **done**: the line-number gutter and
  hunk headers.

### 4.12 Help (`help` mod)
- The keys from `keys.json`, each with its action spelled out; a filter;
  Esc closes. **done** (the window's fixed gestures first, then the person's
  keys; typing narrows).

### 4.13 Machine add (`machine-add` mod)
- Reads `~/.ssh/config` (with `Include`), lists its hosts, adds one with a
  click (`hc machine add`), or takes a typed `user@host`; explains when the
  machine needs a password, a host key or herdr-core installed; polls until
  it appears; warns when its programs stop at logout (with the
  `loginctl enable-linger` command and Copy); notes a Mac's permission prompt.
  **done** (the config's hosts are offered, and a target can be typed).

### 4.14 Worktree (`worktree` mod)
- New worktree: a branch name → `git worktree add` under
  `settings.worktrees.directory` (default `~/.herdr/worktrees`), then a space
  there.
- Open worktree: every checkout (`git worktree list`), the main one first,
  the rest by last commit; opens the space already there or a new one.
- Remove worktree: warns about uncommitted changes and unpushed submodule
  commits, closes the space, waits for its terminals, then
  `git worktree remove [--force]`. **done** as commands and menus (a
  branch-name prompt, a checkout menu, and a confirm), not a full dialog.

### 4.15 Workspace status bar (`workspace-status` mod)
- Computer, branch, N agents (singular/plural), "· X need(s) you", the
  palette key as actually bound. **done** (the branch is read from the
  shown space's folder every few seconds).

### 4.16 Toast (`toast` mod) and alerts
- A toast for an error or a notification, click to go there. **done**: the
  status line's notice, and a clickable toast for "agent needs you" /
  "agent finished" (terminal bell as the sound).
- Attention: needing you always alerts; finishing alerts only when not
  looking; a sub-agent or an unshown terminal never alerts; needing you
  brings a settled tab back. **done** (off the core's `status`/`turn` events).
- Sounds: on by default (`settings.json` `sounds`), a terminal bell (off with
  `HCTUI_NO_SOUND`). **done**; a file per sound is **desktop**.

### 4.17 Prompt / confirm dialogs (`prompt`, `confirm` mods)
- A titled field with a hint and an error, Enter/Esc; a destructive confirm
  with the detail. **done**.

### 4.18 Command palette (`frame/palette`)
- Every command by name, its key, type to filter, Enter runs (asking for
  required arguments). **done**.

### 4.19 Settings (`frame/settings`)
- Look (theme, fonts, zoom), Alerts (sounds), Updates, Machines, Privacy
  (telemetry), plus a release-notes view. Here: a dialog with Look (theme),
  Alerts (sounds), Machines (the list with its actions) and Privacy (this
  window sends nothing); fonts/zoom/updates are **desktop**. **done**.

### 4.20 Welcome / What's new / Feedback (`frame/*`)
- First-run tour, release notes, a feedback composer. **desktop** (vendor
  flows); the `?` sheet and the README take the welcome's place.

### 4.21 Herdr 98 / Terminals layouts (`win98`, `terminals-*`)
- Two alternative window layouts. **desktop** (one window here).

---

## 5. Behaviors that are not buttons

| behavior | app | this window |
|----------|-----|-------------|
| adoption: a terminal labeled `herdr.space`/`herdr.tab` appears in its space | yes | **done** |
| a terminal this window starts gets `herdr.seen=0` | yes | **done** |
| `where` label (`space / tab`) for the core's picker and `hc ls` | yes | **done** |
| seen: looking writes `herdr.seen=<turn>`, raise-only, once per turn | yes | **done** |
| pinned: `herdr.pinned=1`, shared, ends with the terminal | yes | **done** |
| sub-agent parent/child from the core | yes | **done** |
| a space's/tab's status is its most urgent agent | yes | **done** |
| closing the last tab closes the space | yes | **done** |
| a program exiting closes its pane | core | **done** (adoption/reconcile) |
| kept panes come back in their last folders after a restart | core | **done** (core's keep) |
| OSC 7577 resume | core | **done** (core) |
| OSC 52 copy | yes | **done** |
| ctrl-click address → peek; URL/file → system open | yes | **done** |
| recent spaces (closed ones, to reopen) | yes | **done** (`space.reopen`, the newest 10) |
| agent navigation order published by the list | yes | **done** (same order the sidebar uses) |
| pin migration for terminals started elsewhere | yes | n/a (no local pin store) |
| `herdr-app commands` (list every command) | CLI | **done** (`--commands`); `ls`/`status`/`do`/`shot`/`check` are **desktop** or need a running window |
| escape hatch `ctrl-alt-shift-escape` → `app.reset` | yes | **done** |
| a broken `keys.json`/`settings.json` keeps the last good one and says why | yes | **done** |
| telemetry | opt-out | **desktop** (this window sends nothing) |

---

## 6. What will never be here

The GPU window, fonts and font weights, images and Kitty graphics, the
JavaScript mod engine and its API, layouts as editable trees, update and
telemetry machinery, OS window buttons, clipboard images, the welcome /
what's-new / feedback frames, and the vendor's settings sheets. `AGENTS.md`
and the README say the same; the commands above answer honestly instead of
doing nothing.
