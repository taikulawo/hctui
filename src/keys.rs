//! Keys: the app's own chords, the composer's text, and everything else to the
//! program, encoded for the modes it set.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use serde_json::json;

use crate::app::{App, Focus, Hit, Pending, Prompt, PromptKind, RightSide};
use crate::term::View;
use crate::vt;

impl App {
    /// Handles one key. True when the window must be redrawn.
    pub fn key(&mut self, key: KeyEvent, paste: Option<String>) -> bool {
        if let Some(text) = paste {
            return self.paste(text);
        }
        if key.kind == KeyEventKind::Release {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // The palette and the help sheet are modal: they take the next key.
        if self.search.is_some() {
            return self.search_key(key);
        }
        if self.help {
            self.help = false;
            return true;
        }
        // Global: quit and the tool keys work from anywhere but a text field.
        if ctrl && self.focus != Focus::Composer && self.prompt.is_none() {
            match key.code {
                KeyCode::Char('q') => {
                    self.quit = true;
                    return true;
                }
                KeyCode::Char('t') => {
                    self.right = RightSide::Terminal;
                    self.focus = Focus::Pane;
                    return true;
                }
                // The chat shows the agent's turns; ^E folds or opens its tool calls.
                KeyCode::Char('e') => {
                    if self.right == RightSide::Chat {
                        self.show_tools = !self.show_tools;
                    } else {
                        self.right = RightSide::Chat;
                        self.focus = Focus::Composer;
                    }
                    return true;
                }
                KeyCode::Char('b') => {
                    self.focus = Focus::Agents;
                    self.sidebar_cursor = self
                        .model
                        .focused_address()
                        .map(Hit::AgentRow)
                        .or_else(|| self.model.space().map(|_| Hit::Space(self.model.active)));
                    return true;
                }
                KeyCode::Char('n') => {
                    self.ask_command();
                    return true;
                }
                KeyCode::Char('k') => {
                    self.search = Some(String::new());
                    self.search_pick = Some(0);
                    return true;
                }
                _ => {}
            }
        }
        if key.code == KeyCode::F(1) || (key.code == KeyCode::Char('?') && !ctrl) {
            self.help = true;
            return true;
        }
        if self.prompt.is_some() {
            return self.prompt_key(key);
        }
        match self.focus {
            Focus::Composer => self.composer_key(key, ctrl, alt),
            Focus::Agents => self.agents_key(key),
            Focus::Tabs => self.tabs_key(key),
            Focus::Pane => self.pane_key(key, ctrl, alt),
        }
    }

    fn prompt_key(&mut self, key: KeyEvent) -> bool {
        let Some(prompt) = &mut self.prompt else {
            return false;
        };
        match key.code {
            KeyCode::Esc => {
                self.prompt = None;
            }
            KeyCode::Enter => {
                let line = std::mem::take(&mut prompt.text);
                let kind = std::mem::take(&mut prompt.kind);
                self.prompt = None;
                if !line.trim().is_empty() {
                    self.run_line(line.trim(), kind);
                }
            }
            KeyCode::Backspace => {
                prompt.backspace();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => prompt.insert(c),
            _ => {}
        }
        true
    }

    fn ask_command(&mut self) {
        self.ask_on(PromptKind::Command);
    }

    /// Asks where a new space starts, on `machine`.
    fn ask_space(&mut self, machine: Option<String>) {
        self.ask_on(PromptKind::Space(machine));
    }

    /// Asks for a command to run in the focused space's folder, on `machine`
    /// (this one for `Command`).
    fn ask_on(&mut self, kind: PromptKind) {
        let title = match &kind {
            PromptKind::Machine => "Add a machine: how ssh reaches it (user@host[:port])".into(),
            PromptKind::Command => "New tab: a command, or empty for a shell".into(),
            PromptKind::Space(Some(machine)) => {
                format!("New space on {machine}: its folder, or empty for that machine's home")
            }
            PromptKind::Space(None) => "New space: its folder, or empty for this one".into(),
        };
        self.prompt = Some(Prompt { title, text: String::new(), cursor: 0, kind });
    }

    fn run_line(&mut self, line: &str, kind: PromptKind) {
        let space = self.model.space().map(|s| (s.folder.clone(), s.machine.clone()));
        // Not a terminal: the core dials it and keeps it under a name.
        if let PromptKind::Machine = kind {
            let tag = self.core.new_tag();
            self.pending.insert(tag, Pending::Machine);
            self.core.call(tag, "machine.add", json!({"target": line}));
            return;
        }
        // A space: a shell in that folder, there.
        if let PromptKind::Space(machine) = kind {
            let folder = if line.is_empty() {
                space.filter(|(_, m)| *m == machine).map(|(f, _)| f).unwrap_or_default()
            } else {
                line.to_string()
            };
            let tag = self.core.new_tag();
            let mut params = json!({"no_parent": true});
            if let Some(on) = &machine {
                params["on"] = json!(on);
            }
            if !folder.is_empty() {
                params["cwd"] = json!(folder);
            }
            self.pending.insert(tag, Pending::Run { folder });
            self.core.call(tag, "terminal.run", params);
            return;
        }
        let tag = self.core.new_tag();
        let mut params = json!({"line": line, "no_parent": true});
        let folder = match kind {
            PromptKind::Command => space.map(|(f, _)| f).unwrap_or_default(),
            PromptKind::Machine | PromptKind::Space(_) => unreachable!("handled above"),
        };
        if !folder.is_empty() {
            params["cwd"] = json!(folder);
        }
        self.pending.insert(tag, Pending::Run { folder });
        self.core.call(tag, "terminal.run", params);
    }

    fn composer_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool) -> bool {
        // The app's own keys keep working while typing, as the footer says.
        if ctrl {
            match key.code {
                KeyCode::Char('t') => {
                    self.right = RightSide::Terminal;
                    self.focus = Focus::Pane;
                    return true;
                }
                KeyCode::Char('e') => {
                    self.show_tools = !self.show_tools;
                    return true;
                }
                KeyCode::Char('k') => {
                    self.search = Some(String::new());
                    self.search_pick = Some(0);
                    return true;
                }
                KeyCode::Char('b') => {
                    self.focus = Focus::Agents;
                    self.sidebar_cursor = self
                        .model
                        .focused_address()
                        .map(Hit::AgentRow)
                        .or_else(|| self.model.space().map(|_| Hit::Space(self.model.active)));
                    return true;
                }
                KeyCode::Char('n') => {
                    self.ask_command();
                    return true;
                }
                KeyCode::Char('q') => {
                    self.quit = true;
                    return true;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Enter if alt => self.composer_insert('\n'),
            KeyCode::Enter => self.send(),
            KeyCode::Tab => {
                self.focus = Focus::Pane;
            }
            KeyCode::Backspace => {
                self.composer_backspace();
            }
            KeyCode::Left => self.composer_at = self.composer_at.saturating_sub(1),
            KeyCode::Right => self.composer_at = (self.composer_at + 1).min(self.composer.len()),
            KeyCode::Esc => self.focus = Focus::Pane,
            KeyCode::Char('u') if ctrl => {
                self.composer.clear();
                self.composer_at = 0;
            }
            KeyCode::Char(c) if !ctrl => self.composer_insert(c),
            _ => {}
        }
        true
    }

    fn composer_insert(&mut self, c: char) {
        self.composer.insert(self.composer_at, c);
        self.composer_at += c.len_utf8();
    }

    fn composer_backspace(&mut self) {
        if let Some(prev) = self.composer[..self.composer_at].chars().next_back() {
            self.composer_at -= prev.len_utf8();
            self.composer.remove(self.composer_at);
        }
    }

    /// Types the composer's text into the agent, then clears it.
    fn send(&mut self) {
        let text = std::mem::take(&mut self.composer);
        self.composer_at = 0;
        let Some(address) = self.model.focused_address() else {
            return;
        };
        let tag = self.core.new_tag();
        self.pending.insert(tag, Pending::Other);
        // The core pastes, then submits, waiting out an unfinished draft.
        self.core.call(tag, "terminal.send", json!({"terminal": address, "text": text}));
    }

    /// The sidebar's rows: ↑↓ walk them as drawn, Enter opens the one under
    /// the keyboard.
    fn agents_key(&mut self, key: KeyEvent) -> bool {
        let rows = self.sidebar_rows.clone();
        if rows.is_empty() {
            return true;
        }
        let at = self.sidebar_cursor.as_ref().and_then(|c| rows.iter().position(|r| r == c)).unwrap_or(0);
        match key.code {
            KeyCode::Esc => self.focus = Focus::Pane,
            KeyCode::Up | KeyCode::Char('k') => self.sidebar_cursor = Some(rows[at.saturating_sub(1)].clone()),
            KeyCode::Down | KeyCode::Char('j') => {
                self.sidebar_cursor = Some(rows[(at + 1).min(rows.len() - 1)].clone())
            }
            KeyCode::Right | KeyCode::Tab => {
                self.focus = Focus::Tabs;
                self.tab_cursor = Some(self.model.space().map_or(0, |s| s.active));
            }
            KeyCode::Enter => match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                Hit::AgentRow(address) => {
                    self.model.focus(&address);
                    self.attach(&address);
                    self.focus = Focus::Pane;
                }
                Hit::Space(i) => {
                    self.model.active = i.min(self.model.spaces.len().saturating_sub(1));
                    self.open_focused();
                    self.focus = Focus::Pane;
                }
                _ => {}
            },
            _ => {}
        }
        true
    }

    /// The `^K` palette: type to narrow, ↑↓ pick, Enter opens, Esc closes.
    fn search_key(&mut self, key: KeyEvent) -> bool {
        let query = self.search.clone().unwrap_or_default();
        let found = crate::find::rank(&crate::find::choices(&self.model), &query);
        match key.code {
            KeyCode::Esc => self.search = None,
            KeyCode::Up => self.search_pick = Some(self.search_pick.unwrap_or(0).saturating_sub(1)),
            KeyCode::Down => {
                let at = self.search_pick.unwrap_or(0) + 1;
                self.search_pick = Some(at.min(found.len().saturating_sub(1)));
            }
            KeyCode::Enter => {
                let pick = self.search_pick.unwrap_or(0).min(found.len().saturating_sub(1));
                let Some(choice) = found.get(pick).cloned() else {
                    self.search = None;
                    return true;
                };
                self.search = None;
                self.search_pick = None;
                self.open_choice(choice.target);
            }
            KeyCode::Backspace => {
                let mut query = query;
                query.pop();
                self.search = Some(query);
                self.search_pick = Some(0);
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.search = Some(format!("{query}{c}"));
                self.search_pick = Some(0);
            }
            _ => {}
        }
        true
    }

    /// Opens what the palette picked.
    fn open_choice(&mut self, target: crate::find::Target) {
        match target {
            crate::find::Target::Space(i) => {
                self.model.active = i.min(self.model.spaces.len().saturating_sub(1));
                self.open_focused();
                self.focus = Focus::Pane;
            }
            crate::find::Target::Tab(i, j) => {
                self.model.active = i.min(self.model.spaces.len().saturating_sub(1));
                if let Some(space) = self.model.space_mut() {
                    space.active = j.min(space.tabs.len().saturating_sub(1));
                }
                self.open_focused();
                self.focus = Focus::Pane;
            }
            crate::find::Target::Agent(address) => {
                self.model.focus(&address);
                self.attach(&address);
                self.focus = Focus::Pane;
            }
        }
    }

    fn tabs_key(&mut self, key: KeyEvent) -> bool {
        let count = self.model.space().map_or(0, |s| s.tabs.len());
        match key.code {
            KeyCode::Esc => self.focus = Focus::Pane,
            KeyCode::Left if self.tab_cursor == Some(0) => {
                self.focus = Focus::Agents;
                self.sidebar_cursor = self.model.focused_address().map(Hit::AgentRow);
            }
            KeyCode::Left | KeyCode::Char('h') => {
                let at = self.tab_cursor.unwrap_or(0).saturating_sub(1);
                self.tab_cursor = Some(at.min(count.saturating_sub(1)));
            }
            KeyCode::Right | KeyCode::Char('l') => {
                let at = (self.tab_cursor.unwrap_or(0) + 1).min(count.saturating_sub(1));
                self.tab_cursor = Some(at);
            }
            KeyCode::Enter => {
                if let (Some(at), Some(space)) = (self.tab_cursor, self.model.space_mut()) {
                    space.active = at.min(space.tabs.len().saturating_sub(1));
                }
                self.focus = Focus::Pane;
            }
            _ => {}
        }
        true
    }

    /// Keys to the program, encoded for its modes. The app's own chords first.
    fn pane_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool) -> bool {
        let Some(address) = self.model.focused_address() else {
            return false;
        };
        if ctrl {
            match key.code {
                KeyCode::Char('b') => {
                    self.focus = Focus::Agents;
                    self.sidebar_cursor = Some(Hit::Space(self.model.active));
                    return true;
                }
                KeyCode::Char('l') => {
                    self.right = RightSide::Terminal;
                    return true;
                }
                _ => {}
            }
        }
        // Page keys on the live screen scroll its history; on a full-screen
        // program they go to it, as in any terminal.
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            match key.code {
                KeyCode::PageUp | KeyCode::PageDown => {
                    let Some(view) = self.views.get_mut(&address) else {
                        return false;
                    };
                    let page = view.size.1.saturating_sub(1) as i64;
                    view.scroll(if key.code == KeyCode::PageUp { -page } else { page });
                    return true;
                }
                KeyCode::Home | KeyCode::End => {
                    let Some(view) = self.views.get_mut(&address) else {
                        return false;
                    };
                    if key.code == KeyCode::Home {
                        view.scroll(-(i64::MAX / 2));
                    } else {
                        view.scroll_to_bottom();
                    }
                    return true;
                }
                _ => {}
            }
        }
        let Some((code, mods, text, unshifted)) = encode(key, ctrl, alt) else {
            return false;
        };
        let Some(view) = self.views.get(&address) else {
            return false;
        };
        let bytes = view.key(code, mods, &text, unshifted);
        view.input(&self.core, &bytes);
        true
    }

    fn paste(&mut self, text: String) -> bool {
        match self.focus {
            Focus::Composer => {
                for c in text.chars() {
                    self.composer_insert(c);
                }
                true
            }
            Focus::Pane => {
                let Some(address) = self.model.focused_address() else {
                    return false;
                };
                let Some(view) = self.views.get(&address) else {
                    return false;
                };
                let bytes = if view.screen.dec_mode(2004) {
                    format!("\x1b[200~{text}\x1b[201~").into_bytes()
                } else {
                    text.into_bytes()
                };
                view.input(&self.core, &bytes);
                true
            }
            _ => false,
        }
    }

    /// Wheel over the pane.
    /// A mouse event: a click on the sidebar, tabs or pane, a drag selection,
    /// the wheel, or the program's own mouse if it takes it.
    pub fn mouse(&mut self, ev: MouseEvent) -> bool {
        // Shift is how a person takes the mouse back from the program.
        let mods = if ev.modifiers.contains(KeyModifiers::SHIFT) { vt::MODS_SHIFT } else { 0 };
        match ev.kind {
            MouseEventKind::ScrollUp => self.wheel(ev, true, mods),
            MouseEventKind::ScrollDown => self.wheel(ev, false, mods),
            MouseEventKind::Down(MouseButton::Left) => self.click(ev.column, ev.row, mods),
            MouseEventKind::Drag(MouseButton::Left) => self.drag_to(ev.column, ev.row),
            MouseEventKind::Up(MouseButton::Left) => self.drag_end(),
            MouseEventKind::Down(MouseButton::Middle) => self.paste_from_primary(),
            _ => false,
        }
    }

    /// The first area at a screen point that is `hit`.
    pub fn hit(&self, hit: Hit, x: u16, y: u16) -> Option<Rect> {
        self.hits.iter().find(|(h, r)| h == &hit && r.contains((x, y).into())).map(|(_, r)| *r)
    }

    /// What was clicked at a screen point, if anything.
    fn at(&self, x: u16, y: u16) -> Option<Hit> {
        self.hits.iter().rev().find(|(_, r)| r.contains((x, y).into())).map(|(h, _)| h.clone())
    }

    /// The program's mouse first when it asked for it and shift doesn't take
    /// it back; otherwise the viewport walks history.
    fn wheel(&mut self, ev: MouseEvent, up: bool, mods: u16) -> bool {
        let Some(area) = self.hit(Hit::Pane, ev.column, ev.row) else { return false };
        let Some(address) = self.model.focused_address() else { return false };
        let to_program =
            mods == 0 && self.focus == Focus::Pane && self.views.get(&address).is_some_and(View::takes_mouse);
        let Some(view) = self.views.get_mut(&address) else { return false };
        if to_program {
            let event = vt::Mouse {
                action: vt::mouse::PRESS,
                button: if up { vt::mouse::FOUR } else { vt::mouse::FIVE },
                x: ev.column - area.x,
                y: ev.row - area.y,
                mods,
            };
            let bytes = view.mouse(event);
            view.input(&self.core, &bytes);
        } else {
            view.scroll(if up { -3 } else { 3 });
        }
        true
    }

    fn click(&mut self, x: u16, y: u16, mods: u16) -> bool {
        match self.at(x, y) {
            Some(Hit::Pane) => {
                let area = self.hit(Hit::Pane, x, y).expect("just hit");
                let cell = (x - area.x, y - area.y);
                self.focus = Focus::Pane;
                let takes_mouse =
                    self.model.focused_address().and_then(|a| self.views.get(&a)).is_some_and(View::takes_mouse);
                if takes_mouse && mods == 0 {
                    let Some(address) = self.model.focused_address() else { return false };
                    let Some(view) = self.views.get(&address) else { return false };
                    let event =
                        vt::Mouse { action: vt::mouse::PRESS, button: vt::mouse::LEFT, x: cell.0, y: cell.1, mods };
                    let bytes = view.mouse(event);
                    view.input(&self.core, &bytes);
                    return true;
                }
                // Ours: start a text selection.
                self.drag = Some(cell);
                self.selection = None;
                if let Some(address) = self.model.focused_address()
                    && let Some(view) = self.views.get_mut(&address)
                {
                    view.select(None);
                }
                true
            }
            Some(Hit::Composer) => {
                self.focus = Focus::Composer;
                true
            }
            Some(Hit::Tab(i)) => {
                if let Some(space) = self.model.space_mut() {
                    space.active = i.min(space.tabs.len().saturating_sub(1));
                }
                self.focus = Focus::Pane;
                self.open_focused();
                true
            }
            Some(Hit::Space(i)) => {
                self.model.active = i.min(self.model.spaces.len().saturating_sub(1));
                self.open_focused();
                true
            }
            Some(Hit::Chat) => {
                self.right = RightSide::Chat;
                self.focus = Focus::Composer;
                true
            }
            Some(Hit::Terminal) => {
                self.right = RightSide::Terminal;
                self.focus = Focus::Pane;
                true
            }
            Some(Hit::NewSpace) => {
                self.ask_space(None);
                true
            }
            Some(Hit::AddMachine) => {
                self.ask_on(PromptKind::Machine);
                true
            }
            Some(Hit::AgentsTab) => {
                // The left half is the spaces list, the right the agents: a
                // click on either half says which.
                let left = self.hit(Hit::AgentsTab, x, y).is_some_and(|r| x < r.x + 8);
                self.focus = if left { Focus::Pane } else { Focus::Agents };
                true
            }
            Some(Hit::NewSpaceOn(machine)) => {
                self.ask_space(machine);
                true
            }
            Some(Hit::AgentRow(address)) => {
                self.model.focus(&address);
                self.attach(&address);
                self.focus = Focus::Pane;
                true
            }
            Some(Hit::NewTab) => {
                self.ask_command();
                true
            }
            None => false,
        }
    }

    /// Extends the pane selection under the pointer.
    fn drag_to(&mut self, x: u16, y: u16) -> bool {
        let Some(start) = self.drag else { return false };
        let Some(area) = self.hit(Hit::Pane, x, y) else { return false };
        let end = (x.saturating_sub(area.x), y.saturating_sub(area.y));
        self.selection = Some((start, end));
        if let Some(address) = self.model.focused_address()
            && let Some(view) = self.views.get_mut(&address)
        {
            view.select(Some((start, end)));
        }
        true
    }

    /// Ends a drag: the selected text goes to the clipboard.
    fn drag_end(&mut self) -> bool {
        let Some(range) = self.selection.take() else { return false };
        self.drag = None;
        let Some(address) = self.model.focused_address() else { return false };
        let Some(view) = self.views.get(&address) else { return false };
        let text = view.selection_text(range);
        if let Some(view) = self.views.get_mut(&address) {
            view.select(None);
        }
        if !text.is_empty() {
            copy(&text);
            self.notice = Some(format!("copied {} characters", text.chars().count()));
        }
        true
    }

    /// Middle click: type the primary selection, as a terminal does.
    fn paste_from_primary(&mut self) -> bool {
        let Ok(out) = std::process::Command::new("xclip").args(["-selection", "primary", "-o"]).output() else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if text.is_empty() {
            return false;
        }
        let Some(address) = self.model.focused_address() else { return false };
        let Some(view) = self.views.get(&address) else { return false };
        let bytes = if view.screen.dec_mode(2004) {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.into_bytes()
        };
        view.input(&self.core, &bytes);
        true
    }
}

/// Opens whatever the selected space/tab shows.
impl App {
    pub(crate) fn open_focused(&mut self) {
        if let Some(address) = self.model.focused_address() {
            self.attach(&address);
        }
    }
}

/// Puts text on the clipboard: OSC 52 for the outer terminal, and the usual
/// helpers for a local one (whichever exists).
fn copy(text: &str) {
    use std::io::Write as _;
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let _ = out.flush();
    for (prog, args) in
        [("wl-copy", &[][..]), ("xclip", &["-selection", "clipboard"][..]), ("pbcopy", &[][..]), ("clip.exe", &[][..])]
    {
        let Ok(mut child) = std::process::Command::new(prog)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
        return;
    }
}

/// Standard base64 with padding, for OSC 52.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i < chunk.len() + 1 {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A crossterm key as libghostty encodes it: (key code, mods, text, unshifted).
fn encode(key: KeyEvent, ctrl: bool, alt: bool) -> Option<(i32, u16, String, char)> {
    use vt::key;
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let mut mods = 0;
    if shift {
        mods |= vt::MODS_SHIFT;
    }
    if ctrl {
        mods |= vt::MODS_CTRL;
    }
    if alt {
        mods |= vt::MODS_ALT;
    }
    let (code, ch) = match key.code {
        KeyCode::Char(c) => {
            let lower = c.to_ascii_lowercase();
            let code = match lower {
                'a'..='z' => key::A + (lower as i32 - 'a' as i32),
                '0'..='9' => key::DIGIT_0 + (lower as i32 - '0' as i32),
                '`' => key::BACKQUOTE,
                '\\' => key::BACKSLASH,
                '[' => key::BRACKET_LEFT,
                ']' => key::BRACKET_RIGHT,
                ',' => key::COMMA,
                '=' => key::EQUAL,
                '-' => key::MINUS,
                '.' => key::PERIOD,
                '\'' => key::QUOTE,
                ';' => key::SEMICOLON,
                '/' => key::SLASH,
                ' ' => key::SPACE,
                _ => return None,
            };
            (code, c)
        }
        KeyCode::Enter => (key::ENTER, '\0'),
        KeyCode::Tab => (key::TAB, '\0'),
        KeyCode::Backspace => (key::BACKSPACE, '\0'),
        KeyCode::Esc => (key::ESCAPE, '\0'),
        KeyCode::Delete => (key::DELETE, '\0'),
        KeyCode::Insert => (key::INSERT, '\0'),
        KeyCode::Home => (key::HOME, '\0'),
        KeyCode::End => (key::END, '\0'),
        KeyCode::PageUp => (key::PAGE_UP, '\0'),
        KeyCode::PageDown => (key::PAGE_DOWN, '\0'),
        KeyCode::Up => (key::UP, '\0'),
        KeyCode::Down => (key::DOWN, '\0'),
        KeyCode::Left => (key::LEFT, '\0'),
        KeyCode::Right => (key::RIGHT, '\0'),
        KeyCode::F(n) if (1..=12).contains(&n) => (key::F1 + n as i32 - 1, '\0'),
        _ => return None,
    };
    // Ctrl and Alt turn a character into a modified key: no text, the unshifted
    // codepoint still lets the encoder name it.
    let text = if ch == '\0' || ctrl || alt { String::new() } else { ch.to_string() };
    let unshifted = if ch == '\0' { ' ' } else { ch.to_ascii_lowercase() };
    Some((code, mods, text, unshifted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_keys_encodes_like_a_terminal() {
        let press = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert_eq!(encode(press('a'), false, false), Some((vt::key::A, 0, "a".into(), 'a')));
        assert_eq!(encode(press('1'), false, false), Some((vt::key::DIGIT_0 + 1, 0, "1".into(), '1')));
        assert_eq!(encode(press('c'), true, false), Some((vt::key::A + 2, vt::MODS_CTRL, String::new(), 'c')));
        assert_eq!(encode(press('x'), false, true), Some((vt::key::A + 23, vt::MODS_ALT, String::new(), 'x')));
        let up = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(encode(up, false, false), Some((vt::key::UP, 0, String::new(), ' ')));
        let f5 = KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE);
        assert_eq!(encode(f5, false, false), Some((vt::key::F1 + 4, 0, String::new(), ' ')));
    }

    #[test]
    fn a_click_finds_the_thing_drawn_there() {
        let hits = [
            (Hit::Space(0), Rect { x: 0, y: 1, width: 28, height: 1 }),
            (Hit::AgentRow("t1".into()), Rect { x: 0, y: 7, width: 28, height: 1 }),
            (Hit::Tab(0), Rect { x: 28, y: 0, width: 8, height: 1 }),
            (Hit::Pane, Rect { x: 28, y: 1, width: 100, height: 30 }),
        ];
        // The same rule the app uses: the first area that contains the point.
        let at = |hit: Hit, x: u16, y: u16| {
            hits.iter().find(|(h, r)| *h == hit && r.contains((x, y).into())).map(|(_, r)| *r)
        };
        assert_eq!(at(Hit::Space(0), 5, 1), Some(Rect { x: 0, y: 1, width: 28, height: 1 }));
        assert_eq!(at(Hit::AgentRow("t1".into()), 5, 7), Some(Rect { x: 0, y: 7, width: 28, height: 1 }));
        assert_eq!(at(Hit::AgentRow("t1".into()), 5, 8), None, "past it");
        assert_eq!(at(Hit::Pane, 40, 20), Some(Rect { x: 28, y: 1, width: 100, height: 30 }));
        assert_eq!(at(Hit::Pane, 10, 20), None, "over the sidebar");
        assert_eq!(at(Hit::Tab(0), 30, 0), Some(Rect { x: 28, y: 0, width: 8, height: 1 }));
    }

    #[test]
    fn a_selection_reaches_the_clipboard_as_base64() {
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(base64(b"hello"), "aGVsbG8=");
        assert_eq!(base64("中文".as_bytes()), "5Lit5paH");
    }
}
