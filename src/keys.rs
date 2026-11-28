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
        // ^Q quits from anywhere but a dialog: a terminal program that wants
        // it takes ^Q only once you are in the pane and the core is typing
        // for you, which is what the button is for.
        if ctrl && key.code == KeyCode::Char('q') && self.prompt.is_none() {
            self.quit = true;
            return true;
        }
        // Global: the tool keys work from anywhere but a text field.
        if ctrl && self.focus != Focus::Composer && self.prompt.is_none() {
            match key.code {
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
        if self.prompt.is_none() {
            return false;
        }
        if key.code == KeyCode::Enter {
            let prompt = self.prompt.as_ref().expect("just checked");
            let line = prompt.text.trim().to_string();
            // Nothing ran on an error: the dialog says why and stays open, so
            // a mistyped folder is a correction, not a lost dialog.
            return match self.run_line(&line, prompt.kind.clone(), &folder_here) {
                Ok(()) => {
                    self.prompt = None;
                    true
                }
                Err(why) => {
                    if let Some(prompt) = self.prompt.as_mut() {
                        prompt.error = Some(why);
                        // The whole answer is wrong: the next key replaces it.
                        prompt.select_all = true;
                    }
                    true
                }
            };
        }
        let prompt = self.prompt.as_mut().expect("just checked");
        match key.code {
            KeyCode::Esc => self.prompt = None,
            KeyCode::Backspace => {
                prompt.replace_selection();
                prompt.backspace();
                prompt.error = None;
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                prompt.replace_selection();
                prompt.insert(c);
                prompt.error = None;
            }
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
        // A space asks for a folder: it starts where the space on screen does,
        // and the field says so, so Enter is enough for the usual case.
        let (title, text, hint) = match &kind {
            PromptKind::Machine => (
                "Add a machine".into(),
                String::new(),
                "How ssh reaches it: user@host[:port], or a Host from ~/.ssh/config".into(),
            ),
            PromptKind::Command => {
                ("New tab".into(), String::new(), "A command, or empty for a shell, in the space's folder".into())
            }
            PromptKind::Space(Some(machine)) => (
                "New space".into(),
                String::new(),
                format!("The folder it starts in on {machine}, or empty for that machine's home"),
            ),
            PromptKind::Space(None) => {
                let here = self.model.space().map(|s| s.folder.clone()).unwrap_or_default();
                ("New space".into(), here, "The folder it starts in".into())
            }
        };
        let cursor = text.len();
        // A prefilled answer is picked out, so typing replaces it rather than
        // landing after it.
        let select_all = !text.is_empty();
        self.prompt = Some(Prompt { title, text, cursor, hint, error: None, select_all, kind });
    }

    /// Does what the prompt asked. An error is the dialog's: nothing was run.
    /// `folder` resolves a typed path, so what is decided here tests without
    /// a filesystem or a core.
    pub(crate) fn run_line(
        &mut self,
        line: &str,
        kind: PromptKind,
        folder: &dyn Fn(&str) -> Result<String, String>,
    ) -> Result<(), String> {
        let space = self.model.space().map(|s| (s.folder.clone(), s.machine.clone()));
        let (method, params, run_folder) = request(line, &kind, space, folder)?;
        let tag = self.core().new_tag();
        let pending = match method {
            "machine.add" => Pending::Machine,
            _ => Pending::Run { folder: run_folder.unwrap_or_default() },
        };
        self.pending.insert(tag, pending);
        self.core().call(tag, method, params);
        Ok(())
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
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Other);
        // The core pastes, then submits, waiting out an unfinished draft.
        self.core().call(tag, "terminal.send", json!({"terminal": address, "text": text}));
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
        let Some((pressed, mods, text)) = encode(key, ctrl, alt) else {
            return false;
        };
        let Some(view) = self.views.get(&address) else {
            return false;
        };
        let bytes = view.key(&pressed, mods, &text);
        view.input(self.core(), &bytes);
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
                view.input(self.core(), &bytes);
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
        let mods = vt::Mods {
            shift: ev.modifiers.contains(KeyModifiers::SHIFT),
            ctrl: ev.modifiers.contains(KeyModifiers::CONTROL),
            alt: ev.modifiers.contains(KeyModifiers::ALT),
        };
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
    fn wheel(&mut self, ev: MouseEvent, up: bool, mods: vt::Mods) -> bool {
        let Some(area) = self.hit(Hit::Pane, ev.column, ev.row) else { return false };
        let Some(address) = self.model.focused_address() else { return false };
        let plain = mods == vt::Mods::default();
        let to_program = plain && self.focus == Focus::Pane && self.views.get(&address).is_some_and(View::takes_mouse);
        let core = self.core.as_ref();
        let Some(view) = self.views.get_mut(&address) else { return false };
        if to_program {
            let event = vt::Mouse {
                action: vt::Action::Press,
                button: if up { vt::Button::WheelUp } else { vt::Button::WheelDown },
                x: ev.column - area.x,
                y: ev.row - area.y,
                mods,
            };
            let bytes = view.mouse(event);
            if let Some(core) = core {
                view.input(core, &bytes);
            }
        } else {
            view.scroll(if up { -3 } else { 3 });
        }
        true
    }

    fn click(&mut self, x: u16, y: u16, mods: vt::Mods) -> bool {
        match self.at(x, y) {
            Some(Hit::Pane) => {
                let area = self.hit(Hit::Pane, x, y).expect("just hit");
                let cell = (x - area.x, y - area.y);
                self.focus = Focus::Pane;
                let takes_mouse =
                    self.model.focused_address().and_then(|a| self.views.get(&a)).is_some_and(View::takes_mouse);
                if takes_mouse && mods == vt::Mods::default() {
                    let Some(address) = self.model.focused_address() else { return false };
                    let Some(view) = self.views.get(&address) else { return false };
                    let event =
                        vt::Mouse { action: vt::Action::Press, button: vt::Button::Left, x: cell.0, y: cell.1, mods };
                    let bytes = view.mouse(event);
                    view.input(self.core(), &bytes);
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
            Some(Hit::Quit) => {
                self.quit = true;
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
        view.input(self.core(), &bytes);
        true
    }
}

/// Opens whatever the selected space/tab shows.
/// What a prompt asks for, as the call that answers it: the method and its
/// params, or why it can't be made. No core, no filesystem, no window.
pub(crate) fn request(
    line: &str,
    kind: &PromptKind,
    space: Option<(String, Option<String>)>,
    folder: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(&'static str, serde_json::Value, Option<String>), String> {
    match kind {
        PromptKind::Machine => {
            if line.is_empty() {
                return Err("a machine needs how ssh reaches it".into());
            }
            Ok(("machine.add", json!({"target": line}), None))
        }
        PromptKind::Space(machine) => {
            let folder = if line.is_empty() {
                space.filter(|(_, m)| m == machine).map(|(f, _)| f).unwrap_or_default()
            } else {
                folder(line)?
            };
            let mut params = json!({"no_parent": true});
            if let Some(on) = machine {
                params["on"] = json!(on);
            }
            if !folder.is_empty() {
                params["cwd"] = json!(folder);
            }
            Ok(("terminal.run", params, Some(folder)))
        }
        PromptKind::Command => {
            let folder = space.map(|(f, _)| f).unwrap_or_default();
            let mut params = json!({"line": line, "no_parent": true});
            if !folder.is_empty() {
                params["cwd"] = json!(folder);
            }
            Ok(("terminal.run", params, Some(folder)))
        }
    }
}

/// The folder a typed path names, as a person wrote it: `~` is home, and a
/// relative path is from home too (the core would join it to its own cwd).
/// A folder that isn't there is the dialog's error, not a spawn failure.
fn folder_here(path: &str) -> Result<String, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let full = if path == "~" {
        home.clone()
    } else if let Some(rest) = path.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else if path.starts_with('/') {
        path.to_string()
    } else {
        format!("{home}/{path}")
    };
    let full = full.trim_end_matches('/').to_string();
    let full = if full.is_empty() { "/".into() } else { full };
    match std::fs::metadata(&full) {
        Ok(m) if m.is_dir() => Ok(full),
        Ok(_) => Err(format!("{full} is a file, not a folder")),
        Err(_) => Err(format!("no folder {full}")),
    }
}

impl App {
    pub(crate) fn open_focused(&mut self) {
        if let Some(address) = self.model.focused_address() {
            self.attach(&address);
        }
    }
}

/// Puts text on the clipboard: OSC 52 for the outer terminal, and the usual
/// helpers for a local one (whichever exists).
pub(crate) fn copy(text: &str) {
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

/// A crossterm key as the screen encodes it: the key, its modifiers, and the
/// text it types.
fn encode(key: KeyEvent, ctrl: bool, alt: bool) -> Option<(vt::Key, vt::Mods, String)> {
    use vt::{Key, NamedKey};
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let mods = vt::Mods { shift, ctrl, alt };
    let (pressed, ch) = match key.code {
        KeyCode::Char(c) => (Key::Char(c), Some(c)),
        KeyCode::Enter => (Key::Named(NamedKey::Enter), None),
        KeyCode::Tab => (Key::Named(NamedKey::Tab), None),
        KeyCode::Backspace => (Key::Named(NamedKey::Backspace), None),
        KeyCode::Esc => (Key::Named(NamedKey::Escape), None),
        KeyCode::Delete => (Key::Named(NamedKey::Delete), None),
        KeyCode::Insert => (Key::Named(NamedKey::Insert), None),
        KeyCode::Home => (Key::Named(NamedKey::Home), None),
        KeyCode::End => (Key::Named(NamedKey::End), None),
        KeyCode::PageUp => (Key::Named(NamedKey::PageUp), None),
        KeyCode::PageDown => (Key::Named(NamedKey::PageDown), None),
        KeyCode::Up => (Key::Named(NamedKey::Up), None),
        KeyCode::Down => (Key::Named(NamedKey::Down), None),
        KeyCode::Left => (Key::Named(NamedKey::Left), None),
        KeyCode::Right => (Key::Named(NamedKey::Right), None),
        KeyCode::F(n) if (1..=12).contains(&n) => (Key::Named(NamedKey::Function(n)), None),
        _ => return None,
    };
    // Ctrl and Alt turn a character into a modified key: no text.
    let text = match ch {
        Some(c) if !ctrl && !alt => c.to_string(),
        _ => String::new(),
    };
    Some((pressed, mods, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_folder_is_checked_before_a_space_starts_in_it() {
        // The core joins a cwd to its own folder, so a path that isn't there
        // fails as "cannot start <shell>": the dialog must catch it first.
        assert_eq!(folder_here("/tmp"), Ok("/tmp".into()), "an absolute folder that is there");
        let err = folder_here("/no/such/folder").unwrap_err();
        assert!(err.contains("no folder"), "{err}");
        assert!(folder_here("/etc/hostname").unwrap_err().contains("is a file"));
        // A path as a person writes it: `~` is home, and so is a bare name.
        let home = std::env::var("HOME").unwrap();
        assert_eq!(folder_here("~"), Ok(home.clone()));
        assert_eq!(folder_here("~/"), Ok(home.clone()));
        // A trailing slash is the same folder; a bare name is under home.
        assert_eq!(folder_here("/tmp/"), Ok("/tmp".into()));
        assert_eq!(folder_here("/"), Ok("/".into()));
        assert!(folder_here("no-such-name").unwrap_err().contains("no folder"));
    }

    /// A folder check that says what the test wants, so the decision is what
    /// is under test, not the filesystem.
    fn folders(known: &'static [&'static str]) -> impl Fn(&str) -> Result<String, String> {
        move |path: &str| {
            if known.contains(&path) { Ok(path.to_string()) } else { Err(format!("no folder {path}")) }
        }
    }

    #[test]
    fn a_space_asks_for_its_folder_and_never_sends_one_that_isnt_there() {
        let known = folders(&["/repo", "/srv"]);
        let here = Some(("/repo".to_string(), None));
        // The folder on screen is the default: Enter alone makes a space there.
        let (method, params, folder) = request("", &PromptKind::Space(None), here.clone(), &known).unwrap();
        assert_eq!(method, "terminal.run");
        assert_eq!(params["cwd"], "/repo");
        assert_eq!(folder.as_deref(), Some("/repo"));
        // A typed folder is checked, and a bad one is the dialog's error with
        // no call made at all: this is the bug that reached the core as
        // "cannot start <shell>".
        assert_eq!(request("/nope", &PromptKind::Space(None), here.clone(), &known), Err("no folder /nope".into()));
        // A folder on a machine goes with `on`, and no cwd means its home.
        let (_, params, _) = request("", &PromptKind::Space(Some("vps".into())), here, &known).unwrap();
        assert_eq!(params["on"], "vps");
        assert!(params.get("cwd").is_none(), "the machine's home, not this computer's folder");
        let (_, params, _) = request("/srv", &PromptKind::Space(Some("vps".into())), None, &known).unwrap();
        assert_eq!((params["on"].as_str(), params["cwd"].as_str()), (Some("vps"), Some("/srv")));
    }

    #[test]
    fn a_command_tab_runs_in_the_space_it_was_asked_from() {
        let known = folders(&[]);
        let here = Some(("/repo".to_string(), None));
        let (method, params, _) = request("make test", &PromptKind::Command, here, &known).unwrap();
        assert_eq!(method, "terminal.run");
        assert_eq!((params["line"].as_str(), params["cwd"].as_str()), (Some("make test"), Some("/repo")));
    }

    #[test]
    fn a_machine_needs_a_target_and_says_so_in_the_dialog() {
        let known = folders(&[]);
        assert_eq!(request("", &PromptKind::Machine, None, &known), Err("a machine needs how ssh reaches it".into()));
        let (method, params, _) = request("me@vps:2222", &PromptKind::Machine, None, &known).unwrap();
        assert_eq!((method, params["target"].as_str()), ("machine.add", Some("me@vps:2222")));
    }

    #[test]
    fn typing_keys_encodes_like_a_terminal() {
        use vt::{Key, NamedKey};
        let press = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert_eq!(encode(press('a'), false, false), Some((Key::Char('a'), vt::Mods::default(), "a".into())));
        assert_eq!(encode(press('1'), false, false), Some((Key::Char('1'), vt::Mods::default(), "1".into())));
        let ctrl_c = (Key::Char('c'), vt::Mods { ctrl: true, ..vt::Mods::default() }, String::new());
        assert_eq!(encode(press('c'), true, false), Some(ctrl_c));
        let alt_x = (Key::Char('x'), vt::Mods { alt: true, ..vt::Mods::default() }, String::new());
        assert_eq!(encode(press('x'), false, true), Some(alt_x));
        let up = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(encode(up, false, false), Some((Key::Named(NamedKey::Up), vt::Mods::default(), String::new())));
        let f5 = KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE);
        assert_eq!(
            encode(f5, false, false),
            Some((Key::Named(NamedKey::Function(5)), vt::Mods::default(), String::new()))
        );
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
