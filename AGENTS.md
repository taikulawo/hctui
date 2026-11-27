# herdr-tui

A terminal (TUI) client of [herdr-core](../herdr-core): the window arranges
nothing, the core runs everything.

## The rule

This is a viewer. It never starts, stops or keeps a program itself: every
program, its screen and its status come from the core over its API. If a
feature needs the core to know something new, it is an API change in
herdr-core, discussed there.

## What comes from where

- herdr-core is reached only through `hc connect` (a child process): this
  repository links none of it and changes none of it. The framed protocol is
  re-stated in `src/core.rs` from the core's `wire.rs`.
- libghostty-vt, the terminal emulator, is built from a Ghostty checkout
  (`GHOSTTY_SRC`, else `vendor/ghostty`, else the sibling herdr-core's) by
  `build.rs` and bound by hand in `src/vt/ffi.rs`. Constants come from the
  header enum order; a Ghostty bump means re-checking them.
- `ratatui` + `crossterm` draw the window and read keys and the mouse. No
  other UI library.

## Rules that aren't in the code

- Drawing stays in `ui.rs`; decisions (what is focused, what a key does) stay
  in `app.rs` and `model.rs` with no IO, so they test without a terminal.
- Every action reports what was observed: the core's word for a terminal's
  status, the core's answer to a call. Never infer.
- Keys go to the program first; only the app's own chords are taken
  (ctrl+t/e/b/k/n/q and ?), and the composer takes text. A chord that steals a
  key a shell or an editor wants is a bug.
- Machines are the core's (`hc machine add`), never configured here. A
  terminal on one is addressed `machine/t7`; its folder is its own space,
  never the same path here. The sidebar groups spaces under a header per
  machine once there is more than one.
- Lean: fewer files, fewer dependencies. A second real caller earns an
  abstraction; nothing else does.
- A test first for each documented behavior; one good test per behavior.

## Building

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

`ghostty-vt` builds libghostty-vt with Zig 0.16 (`ZIG=...` if it isn't on
`PATH`). Tests that start a core use an isolated `HC_SESSION` with scratch XDG
paths under `/var/tmp`; never touch the machine's real core or its terminals.

## Running by hand

```sh
HC_SESSION=scratch XDG_RUNTIME_DIR=/var/tmp/hc-tui/run ... cargo run
```

or use a private tmux server (`TMUX_TMPDIR=/var/tmp/... tmux -f /dev/null`) so
nothing appears on the machine's real display. Clean up scratch data.

## Contributing

Work on a branch and open a pull request to `master`. CI must pass. Commit
messages: lowercase conventional commits, single line, no AI co-author lines.
