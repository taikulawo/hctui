//! Keys: the app's own chords, the composer's text, and everything else to the
//! program, encoded for the modes it set. Every chord that isn't the program's
//! names a [`crate::command::Action`] and goes through `run_action`, so the
//! app's keys and the app's commands can never disagree.
//!
//! Plain ctrl+letters and ctrl+[ stay with the program: shells and editors
//! need them. The app takes ctrl+shift+letter, ctrl+alt, alt+arrows, and the
//! few unmodified keys it documents.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use serde_json::json;

use crate::app::{App, Ask, Focus, Hit, RightSide};
use crate::command::Action;
use crate::layout::Axis;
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
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        // The overlays are modal, most specific first.
        if self.find.is_some() {
            return self.find_key(key);
        }
        if self.palette.is_some() {
            return self.palette_key(key);
        }
        if self.new_menu.is_some() {
            return self.new_menu_key(key);
        }
        if self.menu.is_some() {
            return self.menu_key(key);
        }
        if self.confirm.is_some() {
            return self.confirm_key(key);
        }
        if self.prompt.is_some() {
            return self.prompt_key(key);
        }
        if self.help {
            // The key sheet: Esc closes, typing narrows it, Enter closes.
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.help = false;
                    self.help_filter.clear();
                }
                KeyCode::Backspace => {
                    self.help_filter.pop();
                }
                KeyCode::Char(c) if !ctrl && !alt => self.help_filter.push(c),
                _ => {}
            }
            return true;
        }
        if self.settings_open {
            // The settings sheet: ←/→ switch sections, ↑/↓ pick a theme in Look,
            // Space toggles sounds in Alerts, `r` rereads the files, Esc closes.
            const SECTIONS: &[&str] = &["look", "alerts", "machines"];
            let at = SECTIONS.iter().position(|s| *s == self.settings_section).unwrap_or(0);
            match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.settings_open = false,
                KeyCode::Left | KeyCode::Char('h') => {
                    self.settings_section = SECTIONS[(at + SECTIONS.len() - 1) % SECTIONS.len()].into();
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => {
                    self.settings_section = SECTIONS[(at + 1) % SECTIONS.len()].into();
                }
                KeyCode::Up | KeyCode::Char('k') if self.settings_section == "look" => {
                    let themes = crate::theme::THEMES;
                    let idx = themes.iter().position(|(n, _)| *n == self.theme).unwrap_or(0);
                    let prev = themes[(idx + themes.len() - 1) % themes.len()].0;
                    self.theme = prev.into();
                }
                KeyCode::Down | KeyCode::Char('j') if self.settings_section == "look" => {
                    let themes = crate::theme::THEMES;
                    let idx = themes.iter().position(|(n, _)| *n == self.theme).unwrap_or(0);
                    let next = themes[(idx + 1) % themes.len()].0;
                    self.theme = next.into();
                }
                KeyCode::Char(' ') if self.settings_section == "alerts" => {
                    self.sounds = !self.sounds;
                }
                KeyCode::Char('r') if !ctrl => {
                    let msg = self.reload_config();
                    self.set_notice(msg);
                }
                _ => {}
            }
            return true;
        }
        // A peek takes Esc (close) and Enter (keep), and every other key goes
        // to the terminal it shows.
        if self.peek.is_some() && !ctrl && !alt {
            match key.code {
                KeyCode::Esc => {
                    self.peek = None;
                    return true;
                }
                KeyCode::Enter => {
                    // Enter goes to a terminal that has a pane, and keeps one
                    // that doesn't, as the bar's hint says.
                    let address = self.peek.as_ref().map(|p| p.address.clone()).unwrap_or_default();
                    if self.ws.pane_of(&address).is_some() {
                        self.peek = None;
                        self.ws.focus_address(&address);
                        self.focus = Focus::Pane;
                        return true;
                    }
                    return self.run_action(Action::new("terminal.keep").with("terminal", address));
                }
                _ => {}
            }
        }
        // ^Q quits from anywhere but a dialog.
        if ctrl && key.code == KeyCode::Char('q') {
            self.quit = true;
            return true;
        }
        // The escape hatch always works, whatever the keys file says: back to
        // the default screen. The app reserves it; so does this window.
        if ctrl && alt && shift && key.code == KeyCode::Esc {
            return self.run_action(Action::new("app.reset"));
        }
        // The app's own chords, the same in every place: the desktop app's
        // `global` key file.
        if let Some(action) = self.chord(key) {
            return self.run_action(action);
        }
        if key.code == KeyCode::F(1) || (key.code == KeyCode::Char('?') && !ctrl) {
            self.help = true;
            return true;
        }
        // A few unmodified keys the window keeps while it, not the program,
        // has the keys: the peek closes, the palette opens.
        match self.focus {
            Focus::Composer => self.composer_key(key, ctrl, alt),
            Focus::Agents => self.agents_key(key),
            Focus::Tabs => self.tabs_key(key),
            Focus::Sidebar => self.sidebar_key(key),
            Focus::Pane => self.pane_key(key, ctrl, alt, shift),
        }
    }

    /// A global chord as the app's key file names it, if this key is one.
    fn chord(&self, key: KeyEvent) -> Option<Action> {
        // The person's keys.json first: a key they bound runs what they said,
        // in the section that wins (the terminal's while it has the keys). The
        // shipped file is installed, so an unbound key stays the program's
        // unless the window's own defaults below take it.
        let in_terminal = self.focus == Focus::Pane && self.peek.is_none();
        if let Some(name) = chord_name(key)
            && let Some(action) = self.keys.action(&name, in_terminal)
        {
            return Some(action);
        }
        if !self.keys.global.is_empty() || !self.keys.terminal.is_empty() {
            // A keys file exists: it decides, and a key it leaves out is the
            // program's. The window's fallbacks below are for no file at all.
            return None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let name = key_name(key.code, shift)?;
        // Plain ctrl+letters stay with the program unless bound to something
        // that is not a plain letter (ctrl+shift+...).
        let action = if ctrl && !alt && !shift && key.code == KeyCode::Char('p') {
            // ctrl+p is the palette here (the app uses ctrl+shift+p, which
            // some terminals cannot send); ctrl+p is not a shell key.
            Some("app.palette")
        } else if ctrl && shift && !alt {
            match name.as_str() {
                "p" => Some("app.palette"),
                "n" => Some("space.new"),
                "t" => Some("tab.new"),
                "w" => Some("tab.close"),
                "x" => Some("pane.close"),
                "z" => Some("pane.zoom"),
                "o" => Some("pane.split:right"),
                "e" => Some("pane.split:down"),
                "b" => Some("layout.toggle:sidebar"),
                "f" => Some("terminal.search"),
                _ => None,
            }
        } else if ctrl && alt && !shift {
            match name.as_str() {
                "f" => Some("terminal.search"),
                _ => None,
            }
        } else if ctrl && !alt && !shift {
            // The window's own chords, the ones its help sheet documents.
            // ctrl+letters a program relies on are left to it: only the ones
            // this window has always taken are here.
            match name.as_str() {
                "t" => Some("terminal.side_terminal"),
                "e" => Some("terminal.side_chat"),
                "b" => Some("layout.focus_sidebar"),
                "k" => Some("app.picker"),
                // ^N splits the pane right, as the help sheet says; the app's
                // own new tab is ctrl+shift+t, which some terminals cannot send.
                "n" => Some("pane.split:right"),
                "pageup" => Some("tab.prev"),
                "pagedown" => Some("tab.next"),
                _ => None,
            }
        } else if alt && !ctrl {
            match name.as_str() {
                "up" => Some("agent.prev"),
                "down" => Some("agent.next"),
                "h" | "left" => Some("pane.go:left"),
                "l" | "right" => Some("pane.go:right"),
                "k" => Some("pane.go:up"),
                "j" => Some("pane.go:down"),
                "1" => Some("space.select:1"),
                "2" => Some("space.select:2"),
                "3" => Some("space.select:3"),
                "4" => Some("space.select:4"),
                "5" => Some("space.select:5"),
                "6" => Some("space.select:6"),
                "7" => Some("space.select:7"),
                "8" => Some("space.select:8"),
                "9" => Some("space.select:9"),
                _ => None,
            }
        } else if ctrl && shift && !alt && matches!(name.as_str(), "pageup" | "pagedown") {
            if name == "pageup" { Some("space.prev") } else { Some("space.next") }
        } else {
            None
        };
        action.map(Action::parse)
    }

    fn prompt_key(&mut self, key: KeyEvent) -> bool {
        if key.code == KeyCode::Enter {
            return self.submit_prompt();
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let prompt = self.prompt.as_mut().expect("checked");
        match key.code {
            KeyCode::Esc => self.prompt = None,
            KeyCode::Backspace => {
                prompt.replace_selection();
                prompt.backspace();
                prompt.error = None;
            }
            KeyCode::Delete => {
                prompt.replace_selection();
                prompt.delete();
                prompt.error = None;
            }
            KeyCode::Left => {
                prompt.select_all = false;
                prompt.move_left();
            }
            KeyCode::Right => {
                prompt.select_all = false;
                prompt.move_right();
            }
            KeyCode::Home => {
                prompt.select_all = false;
                prompt.cursor = 0;
            }
            KeyCode::End => {
                prompt.select_all = false;
                prompt.cursor = prompt.text.len();
            }
            KeyCode::Char('a') if ctrl => {
                prompt.select_all = false;
                prompt.cursor = 0;
            }
            KeyCode::Char('e') if ctrl => {
                prompt.select_all = false;
                prompt.cursor = prompt.text.len();
            }
            KeyCode::Char('u') if ctrl => {
                prompt.text.clear();
                prompt.cursor = 0;
                prompt.select_all = false;
                prompt.error = None;
            }
            KeyCode::Char(c) if !ctrl => {
                prompt.replace_selection();
                prompt.insert(c);
                prompt.error = None;
            }
            _ => {}
        }
        true
    }

    /// The palette: type to narrow, ↑↓ pick, Enter runs (or opens), Esc
    /// closes. In command mode it lists every command; otherwise the go-to
    /// picker (spaces that need you first, their tabs, quiet spaces folded
    /// under "earlier", then new work).
    fn palette_key(&mut self, key: KeyEvent) -> bool {
        let Some(palette) = self.palette.as_ref() else { return false };
        let commands = palette.commands;
        let query = palette.query.clone();
        let show_earlier = palette.show_earlier;
        let count = if commands {
            crate::find::commands(&query).len()
        } else {
            crate::find::picker(&self.model, &self.ws, &query, show_earlier).len()
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.palette = None,
            KeyCode::Tab if commands => {
                if let Some(p) = self.palette.as_mut() {
                    p.commands = false;
                    p.pick = 0;
                }
            }
            KeyCode::Tab => {
                if let Some(p) = self.palette.as_mut() {
                    p.commands = true;
                    p.pick = 0;
                }
            }
            KeyCode::Up | KeyCode::Char('p') if key.code == KeyCode::Up || ctrl => {
                if let Some(p) = self.palette.as_mut()
                    && count > 0
                {
                    p.pick = if p.pick == 0 { count - 1 } else { p.pick - 1 };
                }
            }
            KeyCode::Down | KeyCode::Char('n') if key.code == KeyCode::Down || ctrl => {
                if let Some(p) = self.palette.as_mut()
                    && count > 0
                {
                    p.pick = (p.pick + 1) % count;
                }
            }
            KeyCode::Enter => {
                let pick = palette.pick.min(count.saturating_sub(1));
                return self.palette_activate(pick);
            }
            KeyCode::Char('d') if ctrl => {
                // Ctrl+d closes the picked tab, as the app's picker does.
                if !commands
                    && let Some(crate::find::PickerRow::Tab { tab, .. }) =
                        crate::find::picker(&self.model, &self.ws, &query, show_earlier).get(palette.pick).cloned()
                {
                    self.palette = None;
                    return self.run_action(Action::new("tab.close").with("id", tab));
                }
            }
            KeyCode::Backspace => {
                let mut query = query.clone();
                query.pop();
                let at = if commands {
                    0
                } else {
                    crate::find::default_pick(
                        &crate::find::picker(&self.model, &self.ws, &query, show_earlier),
                        &self.ws,
                    )
                };
                if let Some(p) = self.palette.as_mut() {
                    p.query = query;
                    p.pick = at;
                }
            }
            KeyCode::Char(c) if !ctrl => {
                let mut query = query.clone();
                query.push(c);
                // With a query the picker opens on the first matching tab.
                let at = if commands {
                    0
                } else {
                    crate::find::default_pick(
                        &crate::find::picker(&self.model, &self.ws, &query, show_earlier),
                        &self.ws,
                    )
                };
                if let Some(p) = self.palette.as_mut() {
                    p.query = query;
                    p.pick = at;
                }
            }
            _ => {}
        }
        true
    }

    /// Runs or opens row `pick` of the currently open palette or picker.
    fn palette_activate(&mut self, pick: usize) -> bool {
        let Some(palette) = self.palette.as_ref() else { return false };
        let commands = palette.commands;
        let query = palette.query.clone();
        let show_earlier = palette.show_earlier;
        if commands {
            self.palette = None;
            let found = crate::find::commands(&query);
            let Some(cmd) = found.get(pick) else { return true };
            let action = Action::new(cmd.name);
            // A command with required arguments asks for them.
            let needs = !cmd.missing(&action.args).is_empty();
            if needs {
                self.ask(Ask::Command(action.name.clone()), action.clone());
                return true;
            }
            return self.run_action(action);
        }
        let rows = crate::find::picker(&self.model, &self.ws, &query, show_earlier);
        let Some(row) = rows.get(pick).cloned() else { return true };
        match row {
            crate::find::PickerRow::Earlier { shown, .. } => {
                // The fold opens and closes in place, as the app's does.
                if let Some(p) = self.palette.as_mut() {
                    p.show_earlier = !shown;
                    p.pick = pick;
                }
                true
            }
            crate::find::PickerRow::Space { space, .. } => {
                self.palette = None;
                self.switch_space(space);
                self.focus = Focus::Pane;
                true
            }
            crate::find::PickerRow::Tab { tab, .. } => {
                self.palette = None;
                self.ws.select_tab(&tab);
                self.open_focused();
                self.focus = Focus::Pane;
                true
            }
            crate::find::PickerRow::NewTab => {
                self.palette = None;
                self.run_action(Action::new("tab.new"))
            }
            crate::find::PickerRow::NewSpace { machine } => {
                self.palette = None;
                self.run_action(Action::new("space.new").with("machine", machine.unwrap_or_default()))
            }
        }
    }

    /// A confirm dialog: Enter says yes, Esc cancels.
    fn confirm_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Enter => {
                let yes = self.confirm.take().map(|c| c.yes);
                if let Some(yes) = yes {
                    return self.run_action(yes);
                }
            }
            KeyCode::Esc => {
                self.confirm = None;
            }
            _ => {}
        }
        true
    }

    /// The new-tab menu: ↑↓ pick, a digit starts that installed agent, Enter
    /// runs the picked row, Esc closes.
    fn new_menu_key(&mut self, key: KeyEvent) -> bool {
        let Some(menu) = self.new_menu.as_ref() else { return false };
        let rows = menu.rows().len();
        match key.code {
            KeyCode::Esc => self.new_menu = None,
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(m) = self.new_menu.as_mut()
                    && rows > 0
                {
                    m.pick = if m.pick == 0 { rows - 1 } else { m.pick - 1 };
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(m) = self.new_menu.as_mut()
                    && rows > 0
                {
                    m.pick = (m.pick + 1) % rows;
                }
            }
            KeyCode::Char(c @ '1'..='9') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                // A digit starts the N-th installed agent, as the app's menu does.
                let n = (c as u8 - b'1') as usize;
                let installed: Vec<usize> = menu
                    .rows()
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| matches!(r, crate::app::NewRow::Agent(_, true)))
                    .map(|(i, _)| i)
                    .collect();
                if let Some(&row) = installed.get(n)
                    && let Some(action) = menu.action(row)
                {
                    self.new_menu = None;
                    return self.run_action(action);
                }
            }
            KeyCode::Enter => {
                let pick = menu.pick;
                let action = menu.action(pick);
                self.new_menu = None;
                if let Some(action) = action {
                    return self.run_action(action);
                }
            }
            _ => {}
        }
        true
    }

    fn menu_key(&mut self, key: KeyEvent) -> bool {
        let Some(menu) = self.menu.as_mut() else { return false };
        let len = menu.items.len();
        match key.code {
            KeyCode::Esc => self.menu = None,
            KeyCode::Up | KeyCode::Char('k') if len > 0 => {
                menu.pick = if menu.pick == 0 { len - 1 } else { menu.pick - 1 };
            }
            KeyCode::Down | KeyCode::Char('j') if len > 0 => {
                menu.pick = (menu.pick + 1) % len;
            }
            KeyCode::Enter => {
                let pick = menu.pick.min(len.saturating_sub(1));
                let action = menu.items.get(pick).map(|(_, a)| a.clone());
                self.menu = None;
                if let Some(action) = action {
                    return self.run_action(action);
                }
            }
            _ => {}
        }
        true
    }

    /// The find bar: type to search, Enter and Shift+Enter walk the matches,
    /// Esc closes it.
    fn find_key(&mut self, key: KeyEvent) -> bool {
        let Some((address, _)) = &self.find else { return false };
        let address = address.clone();
        match key.code {
            KeyCode::Esc => {
                self.find = None;
                return true;
            }
            KeyCode::Enter => {
                let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                if let Some((_, find)) = self.find.as_mut()
                    && !find.matches.is_empty()
                {
                    let n = find.matches.len();
                    find.at = if shift { (find.at + n - 1) % n } else { (find.at + 1) % n };
                    let m = find.matches[find.at];
                    if let Some(view) = self.views.get_mut(&address) {
                        view.scroll_to_line(m.line);
                    }
                    self.highlight_match(&address, m);
                }
                return true;
            }
            KeyCode::Backspace => {
                if let Some((_, find)) = self.find.as_mut() {
                    find.query.pop();
                }
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some((_, find)) = self.find.as_mut() {
                    find.query.push(c);
                }
            }
            _ => return true,
        }
        self.refind(address);
        true
    }

    /// Runs the find bar's query against the terminal's screen and history,
    /// and shows the first match.
    fn refind(&mut self, address: String) {
        let query = self.find.as_ref().map(|(_, f)| f.query.clone()).unwrap_or_default();
        let Some(view) = self.views.get(&address) else { return };
        let matches = view.screen.find(&query);
        if let Some((_, find)) = self.find.as_mut() {
            find.matches = matches;
            find.at = 0;
        }
        if let Some(m) = self.find.as_ref().and_then(|(_, f)| f.matches.first().copied()) {
            if let Some(view) = self.views.get_mut(&address) {
                view.scroll_to_line(m.line);
            }
            self.highlight_match(&address, m);
        }
    }

    /// Marks the match on screen, where it is now, not where it was found.
    fn highlight_match(&mut self, address: &str, m: crate::vt::Match) {
        let Some(view) = self.views.get_mut(address) else { return };
        let Some((x, y)) = m.cell(view.screen.viewport_offset()) else { return };
        view.select(Some(((x, y), (x + m.len.saturating_sub(1), y))));
    }

    fn composer_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool) -> bool {
        match key.code {
            KeyCode::Enter if alt => self.composer_insert('\n'),
            KeyCode::Enter => self.send(),
            KeyCode::Tab => self.focus = Focus::Pane,
            KeyCode::Esc => self.focus = Focus::Pane,
            KeyCode::Backspace => self.composer_backspace(),
            KeyCode::Delete => {
                if self.composer_at < self.composer.len() {
                    self.composer.remove(self.composer_at);
                }
            }
            KeyCode::Left => {
                if let Some(prev) = self.composer[..self.composer_at].chars().next_back() {
                    self.composer_at -= prev.len_utf8();
                }
            }
            KeyCode::Right => {
                if let Some(next) = self.composer[self.composer_at..].chars().next() {
                    self.composer_at += next.len_utf8();
                }
            }
            KeyCode::Home => self.composer_at = 0,
            KeyCode::End => self.composer_at = self.composer.len(),
            // Page keys walk the chat transcript when the box is empty or the
            // caret sits at the top/bottom edge; otherwise they move the caret,
            // as the message is the thing being edited.
            KeyCode::PageUp if self.composer.is_empty() || self.composer_at == 0 => {
                if let Some(address) = self.focused_address() {
                    self.scroll_chat_page(&address, true);
                }
            }
            KeyCode::PageDown if self.composer.is_empty() || self.composer_at == self.composer.len() => {
                if let Some(address) = self.focused_address() {
                    self.scroll_chat_page(&address, false);
                }
            }
            KeyCode::Char('a') if ctrl => self.composer_at = 0,
            KeyCode::Char('e') if ctrl => self.composer_at = self.composer.len(),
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

    /// Types the composer's text into the agent, then clears it. The text is
    /// held by `Pending::Send` so a refused send puts it back, never drops it.
    fn send(&mut self) {
        let text = std::mem::take(&mut self.composer);
        self.composer_at = 0;
        let Some(address) = self.focused_address() else {
            return;
        };
        let tag = self.core().new_tag();
        self.pending.insert(tag, crate::app::Pending::Send { address: address.clone(), text: text.clone() });
        // The core pastes, then submits, waiting out an unfinished draft.
        self.core().call(tag, "terminal.send", json!({"terminal": address, "text": text}));
    }

    /// The sidebar's rows: ↑↓ walk them as drawn, Enter opens the one under
    /// the keyboard, →/← go on to the tabs or back to the pane.
    fn agents_key(&mut self, key: KeyEvent) -> bool {
        // ↑↓ walk the agents panel; ←/→ go back to the pane or on to the tabs.
        let rows = self.agents_rows.clone();
        match key.code {
            KeyCode::Esc => {
                self.focus = Focus::Pane;
                return true;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.focus = Focus::Pane;
                return true;
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => {
                self.focus = Focus::Tabs;
                self.tab_cursor = self.tab().map(|t| t.id.clone());
                return true;
            }
            _ => {}
        }
        if rows.is_empty() {
            return true;
        }
        let at = self.sidebar_cursor.as_ref().and_then(|c| rows.iter().position(|r| r == c)).unwrap_or(0);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.sidebar_cursor = Some(rows[at.saturating_sub(1)].clone()),
            KeyCode::Down | KeyCode::Char('j') => {
                self.sidebar_cursor = Some(rows[(at + 1).min(rows.len() - 1)].clone())
            }
            KeyCode::Enter => match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                Hit::AgentRow(address) | Hit::SubRow(address) => {
                    self.show_agent(&address);
                    self.focus = Focus::Pane;
                }
                Hit::FoldGroup(key) => {
                    self.toggle_group(&key);
                }
                _ => {}
            },
            KeyCode::Char(' ') => {
                // Space folds a group header or an agent's sub-agents.
                match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                    Hit::AgentRow(address) => {
                        self.toggle_folded_agent(&address);
                    }
                    Hit::FoldGroup(key) => {
                        self.toggle_group(&key);
                    }
                    _ => {}
                }
            }
            KeyCode::Char('p') => {
                if let Hit::AgentRow(address) | Hit::SubRow(address) =
                    self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone())
                {
                    let pinned = self.model.terminals.get(&address).is_some_and(crate::model::Terminal::pinned);
                    self.run_action(Action::new("terminal.pin").with("terminal", address).with("pinned", !pinned));
                }
            }
            KeyCode::Char('s') => {
                self.agents_sort = self.agents_sort.next();
            }
            _ => {}
        }
        true
    }

    /// The spaces section: ↑↓ walk its rows, Enter opens the space, →/← move
    /// between the sidebar's two sections.
    fn spaces_key(&mut self, key: KeyEvent) -> bool {
        let rows = self.sidebar_rows.clone();
        match key.code {
            KeyCode::Esc => {
                self.focus = Focus::Pane;
                return true;
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if !self.agents_rows.is_empty() {
                    self.focus = Focus::Agents;
                    self.sidebar_cursor =
                        self.focused_address().map(Hit::AgentRow).or_else(|| self.agents_rows.first().cloned());
                } else {
                    self.focus = Focus::Tabs;
                    self.tab_cursor = self.tab().map(|t| t.id.clone());
                }
                return true;
            }
            _ => {}
        }
        if rows.is_empty() {
            return true;
        }
        let at = self.sidebar_cursor.as_ref().and_then(|c| rows.iter().position(|r| r == c)).unwrap_or(0);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.sidebar_cursor = Some(rows[at.saturating_sub(1)].clone()),
            KeyCode::Down | KeyCode::Char('j') => {
                self.sidebar_cursor = Some(rows[(at + 1).min(rows.len() - 1)].clone())
            }
            KeyCode::Enter => match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                Hit::Space(id) => {
                    self.switch_space(id);
                    self.focus = Focus::Pane;
                }
                Hit::MachineHeader(machine) => {
                    self.toggle_machine(machine);
                }
                _ => {}
            },
            _ => {}
        }
        true
    }

    fn sidebar_key(&mut self, key: KeyEvent) -> bool {
        self.spaces_key(key)
    }

    fn tabs_key(&mut self, key: KeyEvent) -> bool {
        let count = self.space().map_or(0, |s| s.tabs.len());
        match key.code {
            KeyCode::Esc => self.focus = Focus::Pane,
            KeyCode::Left
                if self.tab_cursor.as_deref() == self.space().and_then(|s| s.tabs.first()).map(|t| t.id.as_str()) =>
            {
                self.focus = Focus::Agents;
                self.sidebar_cursor = self.focused_address().map(Hit::AgentRow);
            }
            KeyCode::Left | KeyCode::Char('h') => {
                let at = self.tab_cursor.as_ref().and_then(|id| self.space()?.tabs.iter().position(|t| t.id == *id));
                let at = at.unwrap_or(0).saturating_sub(1);
                self.tab_cursor = self.space().and_then(|s| s.tabs.get(at)).map(|t| t.id.clone());
            }
            KeyCode::Right | KeyCode::Char('l') => {
                let at = self.tab_cursor.as_ref().and_then(|id| self.space()?.tabs.iter().position(|t| t.id == *id));
                let at = (at.unwrap_or(0) + 1).min(count.saturating_sub(1));
                self.tab_cursor = self.space().and_then(|s| s.tabs.get(at)).map(|t| t.id.clone());
            }
            KeyCode::Enter => {
                if let Some(id) = self.tab_cursor.clone() {
                    self.ws.select_tab(&id);
                }
                self.focus = Focus::Pane;
            }
            _ => {}
        }
        true
    }

    /// Keys to the program, encoded for its modes. The app's own chords first.
    fn pane_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool, shift: bool) -> bool {
        let Some(address) = self.focused_address() else { return false };
        // Unmodified PageUp/PageDown walk the chat when the pane shows it; the
        // composer is not in front then, so this is the person reading, not
        // typing into the program.
        if self.focus == Focus::Pane && self.side_of(&address) == Some(RightSide::Chat) && !ctrl && !alt && !shift {
            match key.code {
                KeyCode::PageUp => {
                    self.scroll_chat_page(&address, true);
                    return true;
                }
                KeyCode::PageDown => {
                    self.scroll_chat_page(&address, false);
                    return true;
                }
                KeyCode::Home => {
                    self.scroll_chat(&address, i64::MAX, 1);
                    return true;
                }
                KeyCode::End => {
                    self.scroll_chat(&address, -i64::MAX, 1);
                    return true;
                }
                _ => {}
            }
        }
        // Page keys on the live screen scroll its history; on a full-screen
        // program they go to it, as in any terminal.
        if shift {
            match key.code {
                KeyCode::PageUp | KeyCode::PageDown => {
                    let Some(view) = self.views.get_mut(&address) else { return false };
                    let page = view.size.1.saturating_sub(1) as i64;
                    view.scroll(if key.code == KeyCode::PageUp { -page } else { page });
                    return true;
                }
                KeyCode::Home | KeyCode::End => {
                    let Some(view) = self.views.get_mut(&address) else { return false };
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
        let Some(view) = self.views.get(&address) else { return false };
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
            Focus::Pane => self.paste_text(text),
            _ => false,
        }
    }

    /// A mouse event: a click on the sidebar, tabs or pane, a drag selection,
    /// a divider drag, the wheel, or the program's own mouse if it takes it.
    pub fn mouse(&mut self, ev: MouseEvent) -> bool {
        let mods = vt::Mods {
            shift: ev.modifiers.contains(KeyModifiers::SHIFT),
            ctrl: ev.modifiers.contains(KeyModifiers::CONTROL),
            alt: ev.modifiers.contains(KeyModifiers::ALT),
        };
        match ev.kind {
            MouseEventKind::ScrollUp => self.wheel(ev, true, mods),
            MouseEventKind::ScrollDown => self.wheel(ev, false, mods),
            MouseEventKind::Moved => {
                let prev = self.hover;
                self.hover = Some((ev.column, ev.row));
                let hit = self.at(ev.column, ev.row);
                // Hovering a context menu, new-tab menu, or palette moves the
                // selection highlight smoothly with the pointer.
                if let Some(menu) = self.menu.as_mut() {
                    if let Some(Hit::Menu(i)) = hit
                        && i < menu.items.len()
                        && menu.pick != i
                    {
                        menu.pick = i;
                        return true;
                    }
                    return false;
                }
                if let Some(menu) = self.new_menu.as_mut() {
                    let len = menu.rows().len();
                    if let Some(Hit::NewMenuRow(i)) = hit
                        && i < len
                        && menu.pick != i
                    {
                        menu.pick = i;
                        return true;
                    }
                    return false;
                }
                if let Some(palette) = self.palette.as_mut() {
                    if let Some(Hit::Menu(i)) = hit
                        && palette.pick != i
                    {
                        palette.pick = i;
                        return true;
                    }
                    return false;
                }
                if self.settings_open {
                    let prev_hit = prev.and_then(|(x, y)| self.at(x, y));
                    return hit != prev_hit;
                }
                // A pin button and hover highlight show on the agents row under
                // the pointer, including when hovering its pin/fold buttons.
                let over = match &hit {
                    Some(Hit::AgentRow(address) | Hit::SubRow(address) | Hit::PinAgent(address) | Hit::FoldAgent(address)) => {
                        Some(address.clone())
                    }
                    _ => None,
                };
                let changed = self.agents_hover != over;
                self.agents_hover = over;
                let prev_hit = prev.and_then(|(x, y)| self.at(x, y));
                let header_hover = matches!(hit, Some(Hit::FoldGroup(_))) != matches!(prev_hit, Some(Hit::FoldGroup(_)));
                let plus_hover = matches!(hit, Some(Hit::NewTab)) != matches!(prev_hit, Some(Hit::NewTab));
                let is_peek_btn = |h: &Option<Hit>| matches!(h, Some(Hit::PeekKeep | Hit::PeekGo | Hit::PeekClose));
                let peek_hover = (is_peek_btn(&hit) || is_peek_btn(&prev_hit)) && hit != prev_hit;
                changed || header_hover || plus_hover || peek_hover
            }
            MouseEventKind::Down(MouseButton::Left) => self.click(ev.column, ev.row, mods),
            MouseEventKind::Drag(MouseButton::Left) => self.drag_to(ev.column, ev.row),
            MouseEventKind::Up(MouseButton::Left) => self.drag_end(),
            MouseEventKind::Down(MouseButton::Right) => self.right_click(ev.column, ev.row, mods),
            MouseEventKind::Down(MouseButton::Middle) => self.paste_from_primary(),
            _ => false,
        }
    }

    /// The first area at a screen point that is `hit`.
    pub fn hit(&self, hit: Hit, x: u16, y: u16) -> Option<ratatui::layout::Rect> {
        self.hits.iter().find(|(h, r)| h == &hit && r.contains((x, y).into())).map(|(_, r)| *r)
    }

    /// What was clicked at a screen point, if anything.
    fn at(&self, x: u16, y: u16) -> Option<Hit> {
        self.hits.iter().rev().find(|(_, r)| r.contains((x, y).into())).map(|(h, _)| h.clone())
    }

    /// The program's mouse first when it asked for it and shift doesn't take
    /// it back; otherwise the viewport walks history.
    fn wheel(&mut self, ev: MouseEvent, up: bool, mods: vt::Mods) -> bool {
        // When an overlay menu or palette is open, wheel walks its rows instead
        // of scrolling the pane underneath.
        if let Some(menu) = self.menu.as_mut() {
            let len = menu.items.len();
            if len > 0 {
                menu.pick = if up {
                    if menu.pick == 0 { len - 1 } else { menu.pick - 1 }
                } else {
                    (menu.pick + 1) % len
                };
            }
            return true;
        }
        if let Some(menu) = self.new_menu.as_mut() {
            let len = menu.rows().len();
            if len > 0 {
                menu.pick = if up {
                    if menu.pick == 0 { len - 1 } else { menu.pick - 1 }
                } else {
                    (menu.pick + 1) % len
                };
            }
            return true;
        }
        if self.palette.is_some() {
            let key = KeyEvent::new(if up { KeyCode::Up } else { KeyCode::Down }, KeyModifiers::NONE);
            return self.palette_key(key);
        }
        if self.help || self.settings_open || self.prompt.is_some() || self.confirm.is_some() {
            return true;
        }
        // Over the tab bar, the wheel switches tabs, as the app's tab bar does.
        if self.hits.iter().any(|(h, r)| {
            matches!(h, Hit::Tab(_) | Hit::CloseTab(_) | Hit::NewTab) && r.contains((ev.column, ev.row).into())
        }) {
            return self.run_action(Action::new(if up { "tab.prev" } else { "tab.next" }));
        }
        let pane = self.pane_at(ev.column, ev.row);
        let Some(pane) = pane else { return false };
        let address = self
            .ws
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .find_map(|t| t.root.get_pane(&pane))
            .map(|p| p.terminal.clone());
        let Some(address) = address else { return false };
        let plain = mods == vt::Mods::default();
        // Over the chat, the wheel walks the transcript, not the terminal's
        // history: the chat is what the person is reading there.
        if self.side_of(&address) == Some(RightSide::Chat) {
            let viewport = self.chat_viewport_rows(&address) as usize;
            self.scroll_chat(&address, if up { 3 } else { -3 }, viewport);
            return true;
        }
        let to_program = plain && self.focus == Focus::Pane && self.views.get(&address).is_some_and(View::takes_mouse);
        let core = self.core.as_ref();
        let Some(view) = self.views.get_mut(&address) else { return false };
        if to_program {
            let Some(area) = self.hits.iter().rev().find(|(h, _)| h == &Hit::Pane(pane.clone())).map(|(_, r)| *r)
            else {
                return false;
            };
            let event = vt::Mouse {
                action: vt::Action::Press,
                button: if up { vt::Button::WheelUp } else { vt::Button::WheelDown },
                x: ev.column.saturating_sub(area.x),
                y: ev.row.saturating_sub(area.y),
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

    /// The pane under a point, from the last frame.
    fn pane_at(&self, x: u16, y: u16) -> Option<String> {
        self.hits.iter().rev().find(|(h, r)| matches!(h, Hit::Pane(_)) && r.contains((x, y).into())).map(|(h, _)| {
            match h {
                Hit::Pane(id) => id.clone(),
                _ => unreachable!(),
            }
        })
    }

    fn click(&mut self, x: u16, y: u16, mods: vt::Mods) -> bool {
        let inside_overlay = self.overlay_rect.is_some_and(|r| r.contains((x, y).into()));
        // Topmost overlays take clicks first; clicking outside dismisses them.
        if self.help {
            self.help = false;
            self.help_filter.clear();
            return true;
        }
        if self.settings_open {
            match self.at(x, y) {
                Some(Hit::SettingsTab(section)) => {
                    self.settings_section = section;
                }
                Some(Hit::SettingsTheme(name)) => {
                    self.run_action(Action::new("app.theme").with("name", name));
                }
                Some(Hit::SettingsSounds) => {
                    self.sounds = !self.sounds;
                }
                Some(Hit::SettingsReload) => {
                    let msg = self.reload_config();
                    self.set_notice(msg);
                }
                Some(Hit::MachineConnect(name)) => {
                    self.run_action(Action::new("machine.connect").with("machine", name));
                }
                Some(Hit::AddMachine) => {
                    self.settings_open = false;
                    self.ask(Ask::Machine, Action::new("machine.add"));
                }
                _ if !inside_overlay => {
                    self.settings_open = false;
                }
                _ => {}
            }
            return true;
        }
        if self.prompt.is_some() {
            return match self.at(x, y) {
                Some(Hit::DialogOk) => self.submit_prompt(),
                Some(Hit::DialogCancel) => {
                    self.prompt = None;
                    true
                }
                Some(Hit::DialogField) => true,
                _ if !inside_overlay => {
                    self.prompt = None;
                    true
                }
                _ => true,
            };
        }
        if self.confirm.is_some() {
            return match self.at(x, y) {
                Some(Hit::DialogOk) => self.confirm_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                Some(Hit::DialogCancel) => {
                    self.confirm = None;
                    true
                }
                _ if !inside_overlay => {
                    self.confirm = None;
                    true
                }
                _ => true,
            };
        }
        if self.palette.is_some() {
            return match self.at(x, y) {
                Some(Hit::Menu(i)) => self.palette_activate(i),
                _ if !inside_overlay => {
                    self.palette = None;
                    true
                }
                _ => true,
            };
        }
        if self.new_menu.is_some() {
            return match self.at(x, y) {
                Some(Hit::NewMenuRow(i)) => {
                    let action = self.new_menu.as_ref().and_then(|m| m.action(i));
                    self.new_menu = None;
                    action.map(|a| self.run_action(a)).unwrap_or(false)
                }
                _ if !inside_overlay => {
                    self.new_menu = None;
                    true
                }
                _ => true,
            };
        }
        if self.menu.is_some() {
            return match self.at(x, y) {
                Some(Hit::Menu(i)) => {
                    let action = self.menu.as_ref().and_then(|m| m.items.get(i)).map(|(_, a)| a.clone());
                    self.menu = None;
                    action.map(|a| self.run_action(a)).unwrap_or(false)
                }
                _ if !inside_overlay => {
                    self.menu = None;
                    true
                }
                _ => true,
            };
        }
        // A second press on the same spot within 400ms is a double-click: on a
        // tab it renames it, as the app's tab bar does.
        let now = std::time::Instant::now();
        let double = self
            .last_press
            .is_some_and(|(at, when)| at == (x, y) && now.duration_since(when) < std::time::Duration::from_millis(400));
        self.last_press = Some(((x, y), now));
        if double && let Some(Hit::Tab(id)) = self.at(x, y) {
            return self.run_action(Action::new("tab.rename").with("id", id));
        }
        // A click on a divider starts dragging it.
        if let Some(Hit::Divider(tab, index)) = self.at(x, y) {
            self.divider_drag = Some((tab, index, x));
            return true;
        }
        match self.at(x, y) {
            Some(Hit::Pane(pane)) => {
                let area = self
                    .hits
                    .iter()
                    .rev()
                    .find(|(h, r)| *h == Hit::Pane(pane.clone()) && r.contains((x, y).into()))
                    .map(|(_, r)| *r);
                let Some(area) = area else { return false };
                let cell = (x - area.x, y - area.y);
                let _ = self.focus_pane(&pane);
                self.focus = Focus::Pane;
                let address = self
                    .ws
                    .spaces
                    .iter()
                    .flat_map(|s| s.tabs.iter())
                    .find_map(|t| t.root.get_pane(&pane))
                    .map(|p| p.terminal.clone());
                // Ctrl+click: an address under the pointer peeks that terminal,
                // a URL opens with the system, as the app's links do.
                if mods.ctrl
                    && !mods.shift
                    && let Some(address) = address.clone()
                    && self.follow_link(&address, cell)
                {
                    return true;
                }
                let takes_mouse = address.as_ref().and_then(|a| self.views.get(a)).is_some_and(View::takes_mouse);
                if takes_mouse && mods == vt::Mods::default() {
                    let Some(address) = address else { return false };
                    let Some(view) = self.views.get(&address) else { return false };
                    let event =
                        vt::Mouse { action: vt::Action::Press, button: vt::Button::Left, x: cell.0, y: cell.1, mods };
                    let bytes = view.mouse(event);
                    view.input(self.core(), &bytes);
                    return true;
                }
                // Ours: the body starts a text selection.
                self.drag = Some((pane, cell));
                self.selection = None;
                if let Some(address) = address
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
            Some(Hit::Tab(id)) => {
                // The press picks the tab up, in case it is dragged to reorder.
                self.tab_drag = Some(id.clone());
                self.ws.select_tab(&id);
                self.focus = Focus::Pane;
                self.open_focused();
                true
            }
            Some(Hit::CloseTab(id)) => self.run_action(Action::new("tab.close").with("id", id)),
            Some(Hit::Space(id)) => {
                // The press picks the space up, in case it is dragged to reorder.
                self.space_drag = Some(id.clone());
                self.switch_space(id);
                true
            }
            Some(Hit::Chat) => {
                self.set_side(RightSide::Chat);
                self.focus = Focus::Composer;
                true
            }
            Some(Hit::Terminal) => {
                self.set_side(RightSide::Terminal);
                self.focus = Focus::Pane;
                true
            }
            Some(Hit::NewSpace) => {
                self.run_action(Action::new("space.new"));
                true
            }
            Some(Hit::AddMachine) => {
                // The ssh config's hosts are offered first, then a typed one.
                let hosts = self.ssh_hosts();
                if hosts.is_empty() {
                    self.ask(Ask::Machine, Action::new("machine.add"));
                    return true;
                }
                let mut items: Vec<(String, Action)> = hosts
                    .into_iter()
                    .map(|host| {
                        let action = Action::new("machine.add").with("target", host.clone()).with("name", host.clone());
                        (format!("Add {host}"), action)
                    })
                    .collect();
                items.push(("Type a target…".into(), Action::new("__machine.ask")));
                let at = ratatui::layout::Rect { x: 1, y: 1, width: 30, height: items.len() as u16 + 2 };
                self.menu = Some(crate::app::Menu { title: "Add a machine".into(), items, pick: 0, at });
                true
            }
            Some(Hit::NewSpaceOn(machine)) => {
                self.run_action(Action::new("space.new").with("machine", machine.unwrap_or_default()));
                true
            }
            Some(Hit::NewTab) => self.open_new_menu(),
            Some(Hit::NewMenuRow(i)) => {
                let action = self.new_menu.as_ref().and_then(|m| m.action(i));
                self.new_menu = None;
                action.map(|a| self.run_action(a)).unwrap_or(false)
            }
            Some(Hit::MachineLogin(machine)) => {
                // The app copies the login command for the person to run.
                let command = format!("hc machine login {machine}");
                copy(&command);
                self.notice = Some(format!("copied: {command}"));
                true
            }
            Some(Hit::MachineLogout(machine)) => {
                // The fix: keep the user's programs alive after logout.
                let command = format!("sudo loginctl enable-linger {machine}");
                copy(&command);
                self.notice = Some(format!("on {machine}, run once: {command}"));
                true
            }
            Some(Hit::Toast) => {
                // Clicking the toast goes to the agent it names.
                let address = self.toast.take().map(|t| t.address);
                if let Some(address) = address {
                    self.show_agent(&address);
                }
                true
            }
            Some(Hit::PaneHeader(pane)) => {
                // The header's buttons sit on the header line too, and are
                // looked up first, so a click on one never gets here.
                // A press on a pane's header picks the pane up; a release
                // over another pane swaps them, and a release over nothing is
                // a click that just focuses it.
                let _ = self.focus_pane(&pane);
                self.pane_drag = Some((pane, (x, y)));
                self.hover = Some((x, y));
                self.focus = Focus::Pane;
                true
            }
            Some(Hit::SplitRight) => self.run_action(Action::new("pane.split").with("direction", "right")),
            Some(Hit::SplitDown) => self.run_action(Action::new("pane.split").with("direction", "down")),
            Some(Hit::Zoom) => self.run_action(Action::new("pane.zoom")),
            Some(Hit::ClosePane) => self.run_action(Action::new("pane.close")),
            Some(Hit::AgentRow(address)) | Some(Hit::SubRow(address)) => {
                self.show_agent(&address);
                self.focus = Focus::Pane;
                true
            }
            Some(Hit::FoldAgent(address)) => self.toggle_folded_agent(&address),
            Some(Hit::FoldGroup(key)) => self.toggle_group(&key),
            Some(Hit::AgentsSort) => {
                self.agents_sort = self.agents_sort.next();
                true
            }
            Some(Hit::PinAgent(address)) => {
                let pinned = self.model.terminals.get(&address).is_none_or(|t| !t.pinned());
                self.run_action(Action::new("terminal.pin").with("terminal", address).with("pinned", pinned))
            }
            Some(Hit::MachineHeader(machine)) => self.toggle_machine(machine),
            Some(Hit::Quit) => {
                self.quit = true;
                true
            }
            Some(Hit::Settings) => self.run_action(Action::new("app.settings")),
            Some(Hit::MachineConnect(machine)) => {
                self.run_action(Action::new("machine.connect").with("machine", machine))
            }
            Some(Hit::PanelFiles) => self.run_action(Action::new("panel.files")),
            Some(Hit::PanelChanges) => self.run_action(Action::new("panel.changes")),
            Some(Hit::PanelClose) => {
                self.panel = crate::app::Panel::None;
                true
            }
            Some(Hit::FileEntry(path, dir)) => {
                self.open_file_entry(&path, dir);
                true
            }
            Some(Hit::ChangeEntry(path)) => {
                self.open_change(&path);
                true
            }
            Some(Hit::PeekKeep) => {
                if let Some(peek) = self.peek.take() {
                    self.run_action(Action::new("terminal.keep").with("terminal", peek.address))
                } else {
                    false
                }
            }
            Some(Hit::PeekGo) => {
                // A terminal with a pane: close the peek and show it.
                let Some(peek) = self.peek.take() else { return false };
                if self.ws.pane_of(&peek.address).is_some() {
                    self.ws.focus_address(&peek.address);
                    self.focus = Focus::Pane;
                    true
                } else {
                    self.run_action(Action::new("terminal.keep").with("terminal", peek.address))
                }
            }
            Some(Hit::PeekClose) => {
                self.peek = None;
                true
            }
            Some(Hit::Menu(i)) => {
                let action = self.menu.as_ref().and_then(|m| m.items.get(i)).map(|(_, a)| a.clone());
                self.menu = None;
                action.map(|a| self.run_action(a)).unwrap_or(false)
            }
            Some(Hit::DialogOk) => {
                if self.confirm.is_some() {
                    self.confirm_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    self.submit_prompt()
                }
            }
            Some(Hit::DialogCancel) => {
                self.prompt = None;
                self.confirm = None;
                true
            }
            Some(Hit::DialogField) => true,
            Some(Hit::FilesBack) => {
                self.files_back();
                true
            }
            Some(Hit::CommitField) => self.run_action(Action::new("panel.commit")),
            Some(Hit::CommitButton) => self.run_action(Action::new("panel.commit")),
            Some(Hit::Help) => {
                self.help = !self.help;
                true
            }
            Some(Hit::SettingsTab(_) | Hit::SettingsTheme(_) | Hit::SettingsSounds | Hit::SettingsReload) => true,
            Some(Hit::Divider(..)) => true,
            None => false,
        }
    }

    /// Whether a space is a linked worktree: its folder's `.git` is a file
    /// (a worktree records its git dir there), not a directory. A folder on
    /// another machine can't be read here, so it isn't offered for removal.
    fn is_worktree_space(&self, space: &str) -> bool {
        let Some(space) = self.ws.space_by_id(space) else { return false };
        if space.machine.is_some() {
            return false;
        }
        std::path::Path::new(&space.folder).join(".git").is_file()
    }

    /// A ctrl-click at `cell` in the terminal `source`: an address-shaped word
    /// that names a live terminal is peeked; a URL opens with the system.
    /// True when the click was a link, so it doesn't also select text.
    fn follow_link(&mut self, source: &str, cell: (u16, u16)) -> bool {
        let Some(view) = self.views.get_mut(source) else { return false };
        let frame = view.frame();
        if cell.1 >= frame.rows {
            return false;
        }
        let row = frame.line(cell.1);
        // The column is a cell; map it to a byte in the row's text.
        let at: usize = row.char_indices().map(|(i, _)| i).nth(cell.0 as usize).unwrap_or(row.len());
        let live: Vec<String> = self.model.terminals.values().filter(|t| t.live).map(|t| t.address.clone()).collect();
        if let Some(range) = crate::links::word(&row, at.min(row.len()))
            && let Some(address) = crate::links::resolve_address(&row[range], source, live.iter().map(String::as_str))
        {
            return self.run_action(Action::new("terminal.peek").with("terminal", address));
        }
        if let Some(range) = crate::links::url(&row, at.min(row.len())) {
            open_url(&row[range]);
            return true;
        }
        // A file path opens in the system's editor, from the terminal's own
        // folder so a relative path means what it means to the program.
        if let Some(range) = crate::links::path(&row, at.min(row.len())) {
            let path = row[range].to_string();
            let cwd = self.model.terminals.get(source).map(|t| t.cwd.clone()).unwrap_or_default();
            let full = if path.starts_with('/') || cwd.is_empty() {
                path
            } else {
                format!("{}/{path}", cwd.trim_end_matches('/'))
            };
            self.notice = Some(format!("opening {full}"));
            open_path(&full);
            return true;
        }
        false
    }

    /// Folds an agent's sub-agents away, or back.
    pub(crate) fn toggle_folded_agent(&mut self, address: &str) -> bool {
        if !self.folded_agents.remove(address) {
            self.folded_agents.insert(address.into());
        }
        true
    }

    /// Folds a group in the agents panel away, or back.
    pub(crate) fn toggle_group(&mut self, key: &str) -> bool {
        if !self.folded_agents_list.remove(key) {
            self.folded_agents_list.insert(key.into());
        }
        true
    }

    fn toggle_machine(&mut self, machine: Option<String>) -> bool {
        let key = machine.unwrap_or_default();
        if !self.folded.remove(&key) {
            self.folded.insert(key);
        }
        true
    }

    /// A right-click: the context menu for the target under the pointer, or the
    /// program's own menu when `herdr.right-click=program` and the program takes
    /// the mouse (Shift+right-click is always Herdr's menu).
    fn right_click(&mut self, x: u16, y: u16, mods: vt::Mods) -> bool {
        // Right-clicking while a non-menu overlay is open closes it.
        if self.help || self.settings_open || self.prompt.is_some() || self.confirm.is_some() || self.palette.is_some()
            || self.new_menu.is_some()
        {
            self.help = false;
            self.help_filter.clear();
            self.settings_open = false;
            self.prompt = None;
            self.confirm = None;
            self.palette = None;
            self.new_menu = None;
            return true;
        }
        // If a context menu is already open, close it first; clicking inside it
        // just dismisses it, while clicking elsewhere opens the new target's menu.
        if self.menu.is_some() {
            let inside = self.overlay_rect.is_some_and(|r| r.contains((x, y).into()));
            self.menu = None;
            if inside {
                return true;
            }
        }
        // An agent row in the agents panel: open/peek, pin/unpin, keep/park, kill.
        if let Some(Hit::AgentRow(address) | Hit::SubRow(address)) = self.at(x, y) {
            self.open_agent_menu(&address, x, y);
            return true;
        }
        // A machine's header: reconnect, rename or forget it.
        if let Some(Hit::MachineHeader(machine)) = self.at(x, y)
            && let Some(name) = machine
        {
            let items = vec![
                ("Connect now".to_string(), Action::new("machine.connect").with("machine", name.clone())),
                ("Rename".to_string(), Action::new("machine.rename").with("machine", name.clone())),
                ("Forget".to_string(), Action::new("machine.rm").with("machine", name.clone())),
            ];
            let at = ratatui::layout::Rect { x, y, width: 22, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: name, items, pick: 0, at });
            return true;
        }
        if let Some(pane) = self.pane_at(x, y) {
            let address = self
                .ws
                .spaces
                .iter()
                .flat_map(|s| s.tabs.iter())
                .find_map(|t| t.root.get_pane(&pane))
                .map(|p| p.terminal.clone());
            // Right-click opens Herdr's menu by default (as herdr-app does);
            // only terminals opted in with `herdr.right-click=program` forward
            // plain right-clicks to a mouse-tracking program. Shift+right-click
            // is always Herdr's menu.
            let to_program = address
                .as_ref()
                .and_then(|a| self.model.terminals.get(a))
                .is_some_and(|t| t.labels.get("herdr.right-click").is_some_and(|v| v == "program"));
            let takes_mouse = !mods.shift
                && to_program
                && address.as_ref().and_then(|a| self.views.get(a)).is_some_and(View::takes_mouse);
            if takes_mouse
                && let (Some(address), Some(area)) = (
                    address.clone(),
                    self.hits.iter().rev().find(|(h, _)| *h == Hit::Pane(pane.clone())).map(|(_, r)| *r),
                )
            {
                let event = vt::Mouse {
                    action: vt::Action::Press,
                    button: vt::Button::Right,
                    x: x.saturating_sub(area.x),
                    y: y.saturating_sub(area.y),
                    mods: vt::Mods::default(),
                };
                if let Some(view) = self.views.get(&address) {
                    let bytes = view.mouse(event);
                    view.input(self.core(), &bytes);
                }
                return true;
            }
            self.open_pane_menu(&pane, x, y);
            return true;
        }
        // A tab: rename, a new tab beside it, or close.
        if let Some(Hit::Tab(id)) = self.at(x, y) {
            let space = self.ws.space_of_tab(&id).map(|s| s.id.clone());
            let items = vec![
                ("Rename".to_string(), Action::new("tab.rename").with("id", id.clone())),
                ("New tab".to_string(), Action::new("tab.new").with("space", space.unwrap_or_default())),
                ("Close".to_string(), Action::new("tab.close").with("id", id)),
            ];
            let at = ratatui::layout::Rect { x, y, width: 22, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: "Tab".into(), items, pick: 0, at });
            return true;
        }
        // A space: rename, worktrees, or close.
        if let Some(Hit::Space(id)) = self.at(x, y) {
            let mut items = vec![
                ("Rename".to_string(), Action::new("space.rename").with("id", id.clone())),
                (
                    "New worktree".to_string(),
                    Action::new("worktree.new")
                        .with("folder", self.ws.space_by_id(&id).map(|s| s.folder.clone()).unwrap_or_default()),
                ),
                (
                    "Open worktree".to_string(),
                    Action::new("worktree.open")
                        .with("folder", self.ws.space_by_id(&id).map(|s| s.folder.clone()).unwrap_or_default()),
                ),
            ];
            // A linked worktree can be removed; the main checkout cannot.
            if self.is_worktree_space(&id) {
                items.push(("Remove worktree".to_string(), Action::new("worktree.remove").with("space", id.clone())));
            }
            items.push(("Close".to_string(), Action::new("space.close").with("id", id)));
            let at = ratatui::layout::Rect { x, y, width: 26, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: "Space".into(), items, pick: 0, at });
            return true;
        }
        // A pane's header: the pane's own menu, as its body has.
        if let Some(Hit::PaneHeader(pane)) = self.at(x, y) {
            self.open_pane_menu(&pane, x, y);
            return true;
        }
        // The window itself: the app's global menu first (settings, keybinds,
        // reload config, detach), then what makes a space and picks a theme.
        if self.at(x, y).is_none() {
            let mut items = vec![
                ("Settings".to_string(), Action::new("app.settings")),
                ("Keybinds".to_string(), Action::new("app.help")),
                ("Reload config".to_string(), Action::new("app.reload_config")),
                ("Detach".to_string(), Action::new("app.detach")),
                ("New space".to_string(), Action::new("space.new")),
            ];
            for (name, label) in [
                ("graphite", "Theme: graphite"),
                ("ink", "Theme: ink"),
                ("moss", "Theme: moss"),
                ("atom-one-dark", "Theme: atom one dark"),
            ] {
                items.push((label.to_string(), Action::new("app.theme").with("name", name)));
            }
            let at = ratatui::layout::Rect { x, y, width: 24, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: "Herdr".into(), items, pick: 0, at });
            return true;
        }
        false
    }

    fn open_agent_menu(&mut self, address: &str, x: u16, y: u16) {
        let Some(term) = self.model.terminals.get(address) else { return };
        let title = term.display().to_string();
        let pinned = term.pinned();
        let has_pane = self.ws.pane_of(address).is_some();
        let mut items = vec![
            if has_pane {
                ("Open".to_string(), Action::new("pane.focus").with("terminal", address))
            } else {
                ("Peek".to_string(), Action::new("terminal.peek").with("terminal", address))
            },
            (
                if pinned { "Unpin".to_string() } else { "Pin".to_string() },
                Action::new("terminal.pin").with("terminal", address).with("pinned", !pinned),
            ),
        ];
        if !has_pane {
            items.push(("Keep as tab".to_string(), Action::new("terminal.keep").with("terminal", address)));
        } else if let Some(parent) = term.parent.as_ref().and_then(|p| self.model.terminals.get(p)) {
            items.push((
                format!("Send back to {}", parent.display()),
                Action::new("terminal.park").with("terminal", address),
            ));
        }
        items.push(("Kill".to_string(), Action::new("terminal.kill").with("terminal", address)));
        let at = ratatui::layout::Rect { x, y, width: 26, height: items.len() as u16 + 2 };
        self.menu = Some(crate::app::Menu { title, items, pick: 0, at });
    }

    fn open_pane_menu(&mut self, pane: &str, x: u16, y: u16) {
        let address = self
            .ws
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .find_map(|t| t.root.get_pane(pane))
            .map(|p| p.terminal.clone());
        let mut items = vec![
            ("Rename".to_string(), Action::new("pane.rename").with("pane", pane)),
            ("Split right".to_string(), Action::new("pane.split").with("direction", "right").with("pane", pane)),
            ("Split down".to_string(), Action::new("pane.split").with("direction", "down").with("pane", pane)),
            ("Zoom".to_string(), Action::new("pane.zoom").with("pane", pane)),
        ];
        if let Some(term) = address.as_ref().and_then(|a| self.model.terminals.get(a)) {
            // The app's menu switches where right-clicks go, and sends a kept
            // sub-agent back under its parent, still running.
            let to_program = term.labels.get("herdr.right-click").is_some_and(|v| v == "program");
            let label = if to_program { "Use Herdr right-click menu" } else { "Send right-clicks to pane" };
            let to = if to_program { "menu" } else { "program" };
            items.push((
                label.to_string(),
                Action::new("terminal.right_click").with("terminal", term.address.clone()).with("to", to),
            ));
            if let Some(parent) = term.parent.as_ref().and_then(|p| self.model.terminals.get(p)) {
                items.push((
                    format!("Send back to {}", parent.display()),
                    Action::new("terminal.park").with("terminal", term.address.clone()),
                ));
            }
        }
        items.push(("Close pane".to_string(), Action::new("pane.close").with("pane", pane)));
        let at = ratatui::layout::Rect { x, y, width: 30, height: items.len() as u16 + 2 };
        self.menu = Some(crate::app::Menu { title: "Pane".into(), items, pick: 0, at });
    }

    /// Extends the pane selection under the pointer, or drags a divider or a
    /// pane by its header.
    fn drag_to(&mut self, x: u16, y: u16) -> bool {
        if self.tab_drag.is_some() || self.space_drag.is_some() {
            // The drop point is read on release.
            self.hover = Some((x, y));
            return true;
        }
        if self.pane_drag.is_some() {
            // The drop point is read on release.
            self.hover = Some((x, y));
            return true;
        }
        if let Some((tab, index, from)) = self.divider_drag.clone() {
            let delta = x as i32 - from as i32;
            if delta != 0
                && let Some(t) = self.ws.tab_mut(&tab)
            {
                let sign = if delta > 0 { 1.0 } else { -1.0 };
                // The pane left of the divider grows toward the right.
                let left = t.root.panes().get(index).map(|p| p.id.clone());
                if let Some(left) = left {
                    t.root.resize(&left, Axis::Row, sign * 0.02);
                }
            }
            return true;
        }
        let Some((pane, start)) = self.drag.clone() else { return false };
        let Some(area) = self
            .hits
            .iter()
            .rev()
            .find(|(h, r)| *h == Hit::Pane(pane.clone()) && r.contains((x, y).into()))
            .map(|(_, r)| *r)
        else {
            return false;
        };
        let end = (x.saturating_sub(area.x), y.saturating_sub(area.y));
        self.selection = Some((start, end));
        let address = self
            .ws
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .find_map(|t| t.root.get_pane(&pane))
            .map(|p| p.terminal.clone());
        if let Some(address) = address
            && let Some(view) = self.views.get_mut(&address)
        {
            view.select(Some((start, end)));
        }
        true
    }

    /// Ends a drag: a pane dropped on another swaps them, a selection goes to
    /// the clipboard.
    fn drag_end(&mut self) -> bool {
        // A tab or space dropped over another reorders it; released on itself
        // (or nothing) it was a click.
        if let Some(from) = self.tab_drag.take() {
            let over = self.hover.and_then(|(x, y)| self.at(x, y));
            if let Some(Hit::Tab(to)) = over
                && to != from
            {
                let index = self.ws.space().and_then(|s| s.tabs.iter().position(|t| t.id == to)).map(|i| i + 1);
                if let Some(index) = index {
                    return self.run_action(Action::new("tab.move").with("id", from).with("index", index as i64));
                }
            }
        }
        if let Some(from) = self.space_drag.take() {
            let over = self.hover.and_then(|(x, y)| self.at(x, y));
            if let Some(Hit::Space(to)) = over
                && to != from
            {
                let index = self.ws.spaces.iter().position(|s| s.id == to).map(|i| i + 1);
                if let Some(index) = index {
                    return self.run_action(Action::new("space.move").with("id", from).with("index", index as i64));
                }
            }
        }
        if self.divider_drag.take().is_some() {
            return true;
        }
        if let Some((from, _)) = self.pane_drag.take() {
            // The drop point is the last drag position; over another pane's
            // body they swap, over nothing it was a click.
            let Some(target) = self
                .hits
                .iter()
                .rev()
                .find(|(h, r)| matches!(h, Hit::Pane(_)) && r.contains(self.hover.unwrap_or((0, 0)).into()))
            else {
                return false;
            };
            let Hit::Pane(target) = target.0.clone() else { return false };
            if target != from {
                return self.run_action(Action::new("pane.swap").with("pane", from).with("target", target));
            }
            return false;
        }
        let drag = self.drag.take();
        let Some(range) = self.selection.take() else { return false };
        let Some((pane, _)) = drag else { return false };
        let address = self
            .ws
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .find_map(|t| t.root.get_pane(&pane))
            .map(|p| p.terminal.clone());
        let Some(address) = address else { return false };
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
        self.paste_text(text)
    }
}

impl App {
    pub(crate) fn open_focused(&mut self) {
        if let Some(address) = self.focused_address() {
            self.attach(&address);
            // A chat has its message box in front: the keys belong there, not
            // to the terminal hidden behind it.
            self.focus_on_shown();
        }
    }
}

/// A key as `keys.json` names it: `ctrl-shift-p`, `alt-left`, `f2`,
/// `pagedown`. None for a key with no name there.
pub fn chord_name(key: KeyEvent) -> Option<String> {
    let base = key_name(key.code, key.modifiers.contains(KeyModifiers::SHIFT))?;
    let mut parts = Vec::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("ctrl");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        parts.push("alt");
    }
    // Shift is its own part unless the key is a letter that already says it
    // (the app's files write `ctrl-shift-p`).
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        parts.push("shift");
    }
    parts.push(&base);
    Some(parts.join("-"))
}

/// The name a key has in the app's key files: `ctrl-shift-p`, `alt-left`,
/// `f2`, `pagedown`.
fn key_name(code: KeyCode, _shift: bool) -> Option<String> {
    let base = match code {
        KeyCode::Char(c) => c.to_ascii_lowercase().to_string(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Insert => "insert".into(),
        KeyCode::F(n) => format!("f{n}"),
        _ => return None,
    };
    Some(base)
}

/// Puts text on the clipboard: OSC 52 for the outer terminal, and the usual
/// helpers for a local one (whichever exists).
/// Rings the terminal bell: the one sound a terminal can make itself, used
/// when an agent needs the person or finishes. Off with `HERDR_TUI_NO_SOUND`.
pub(crate) fn bell() {
    if std::env::var_os("HERDR_TUI_NO_SOUND").is_some() {
        return;
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(b"\x07");
    let _ = std::io::stdout().flush();
}

/// Opens a URL with the system's handler: `xdg-open` on Linux, `open` on
/// macOS, `cmd /c start` on Windows. Off the UI thread; a failure is silent,
/// since there is nothing the person can do about it here.
/// Opens a file with the system's default program for it.
pub(crate) fn open_path(path: &str) {
    let path = path.to_owned();
    std::thread::spawn(move || {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "cmd"
        } else {
            "xdg-open"
        };
        let mut command = std::process::Command::new(program);
        if cfg!(windows) {
            command.args(["/c", "start", ""]);
        }
        let _ = command.arg(&path).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    });
}

pub(crate) fn open_url(url: &str) {
    let url = url.to_owned();
    std::thread::spawn(move || {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "cmd"
        } else {
            "xdg-open"
        };
        let mut command = std::process::Command::new(program);
        if cfg!(windows) {
            command.args(["/c", "start", ""]);
        }
        let _ = command.arg(&url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    });
}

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
pub(crate) fn base64(bytes: &[u8]) -> String {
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

/// One key in the app's key syntax (`ctrl-b`, `alt-x`, `enter`, `f5`) as the
/// bytes a terminal sends for it, in the program's modes where it matters.
pub(crate) fn encode_named(keys: &str) -> Option<Vec<u8>> {
    let mut parts: Vec<&str> = keys.split('-').collect();
    let mut mods = vt::Mods::default();
    // `ctrl-shift-p`: the modifiers come first; the key is what is left.
    while parts.len() > 1 {
        let part = parts.remove(0);
        match part {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" | "meta" => mods.alt = true,
            "shift" => mods.shift = true,
            other => {
                parts.insert(0, other);
                break;
            }
        }
    }
    let last = parts.join("-");
    let (key, text) = match last.to_ascii_lowercase().as_str() {
        "enter" | "return" => (vt::Key::Named(vt::NamedKey::Enter), String::new()),
        "esc" | "escape" => (vt::Key::Named(vt::NamedKey::Escape), String::new()),
        "tab" => (vt::Key::Named(vt::NamedKey::Tab), String::new()),
        "space" => (vt::Key::Char(' '), " ".to_string()),
        "backspace" => (vt::Key::Named(vt::NamedKey::Backspace), String::new()),
        "delete" => (vt::Key::Named(vt::NamedKey::Delete), String::new()),
        "home" => (vt::Key::Named(vt::NamedKey::Home), String::new()),
        "end" => (vt::Key::Named(vt::NamedKey::End), String::new()),
        "pageup" => (vt::Key::Named(vt::NamedKey::PageUp), String::new()),
        "pagedown" => (vt::Key::Named(vt::NamedKey::PageDown), String::new()),
        "up" => (vt::Key::Named(vt::NamedKey::Up), String::new()),
        "down" => (vt::Key::Named(vt::NamedKey::Down), String::new()),
        "left" => (vt::Key::Named(vt::NamedKey::Left), String::new()),
        "right" => (vt::Key::Named(vt::NamedKey::Right), String::new()),
        f if f.starts_with('f') && f[1..].parse::<u8>().is_ok() => {
            (vt::Key::Named(vt::NamedKey::Function(f[1..].parse().ok()?)), String::new())
        }
        c if c.chars().count() == 1 => {
            let c = c.chars().next()?;
            let text = if mods.ctrl || mods.alt { String::new() } else { c.to_string() };
            (vt::Key::Char(c), text)
        }
        _ => return None,
    };
    let mut out = Vec::new();
    // A terminal that isn't attached yet still knows the plain encoding: the
    // legacy one, with Alt as an escape prefix.
    if mods.alt {
        out.push(0x1b);
    }
    match key {
        vt::Key::Char(c) => {
            if mods.ctrl {
                out.push(c.to_ascii_lowercase() as u8 & 0x1f);
            } else if !text.is_empty() {
                out.extend_from_slice(text.as_bytes());
            } else {
                out.push(c as u8);
            }
        }
        vt::Key::Named(named) => {
            let mode = alacritty_mode_default();
            out.extend_from_slice(&named.encode_for(mods, mode));
        }
    }
    Some(out)
}

/// The modes a program that set none has: no application cursor keys, no
/// Kitty keyboard. `terminal.send_key` against a live view uses the view's
/// own screen instead; this is for a key that must be typed before one.
fn alacritty_mode_default() -> alacritty_terminal::term::TermMode {
    alacritty_terminal::term::TermMode::empty()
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
    fn typing_keys_encodes_like_a_terminal() {
        use vt::{Key, NamedKey};
        let press = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert_eq!(encode(press('a'), false, false), Some((Key::Char('a'), vt::Mods::default(), "a".into())));
        let ctrl_c = (Key::Char('c'), vt::Mods { ctrl: true, ..vt::Mods::default() }, String::new());
        assert_eq!(encode(press('c'), true, false), Some(ctrl_c));
        let alt_x = (Key::Char('x'), vt::Mods { alt: true, ..vt::Mods::default() }, String::new());
        assert_eq!(encode(press('x'), false, true), Some(alt_x));
        let up = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(encode(up, false, false), Some((Key::Named(NamedKey::Up), vt::Mods::default(), String::new())));
    }

    #[test]
    fn a_named_key_encodes_as_a_terminal_sends_it() {
        assert_eq!(encode_named("enter"), Some(b"\r".to_vec()));
        assert_eq!(encode_named("esc"), Some(b"\x1b".to_vec()));
        assert_eq!(encode_named("ctrl-c"), Some(vec![0x03]));
        assert_eq!(encode_named("alt-x"), Some(b"\x1bx".to_vec()));
        assert_eq!(encode_named("up"), Some(b"\x1b[A".to_vec()));
        assert_eq!(encode_named("f5"), Some(b"\x1b[15~".to_vec()));
        assert!(encode_named("nonsense-key").is_none());
    }

    #[test]
    fn a_selection_reaches_the_clipboard_as_base64() {
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(base64("中文".as_bytes()), "5Lit5paH");
    }

    #[test]
    fn a_click_finds_the_thing_drawn_there() {
        let hits = [
            (Hit::Space("sp1".into()), ratatui::layout::Rect { x: 0, y: 1, width: 28, height: 1 }),
            (Hit::AgentRow("t1".into()), ratatui::layout::Rect { x: 0, y: 7, width: 28, height: 1 }),
            (Hit::Tab("tb1".into()), ratatui::layout::Rect { x: 28, y: 0, width: 8, height: 1 }),
            (Hit::Pane("p1".into()), ratatui::layout::Rect { x: 28, y: 1, width: 100, height: 30 }),
        ];
        let at = |hit: Hit, x: u16, y: u16| {
            hits.iter().find(|(h, r)| *h == hit && r.contains((x, y).into())).map(|(_, r)| *r)
        };
        assert_eq!(at(Hit::Space("sp1".into()), 5, 1), Some(hits[0].1));
        assert_eq!(at(Hit::AgentRow("t1".into()), 5, 8), None, "past it");
        assert_eq!(at(Hit::Pane("p1".into()), 40, 20), Some(hits[3].1));
        assert_eq!(at(Hit::Pane("p1".into()), 10, 20), None, "over the sidebar");
    }

    #[test]
    fn context_menu_hover_updates_pick_and_click_outside_closes() {
        let mut app = App::new();
        let rect = ratatui::layout::Rect { x: 10, y: 5, width: 22, height: 5 };
        app.overlay_rect = Some(rect);
        app.menu = Some(crate::app::Menu {
            title: "Pane".into(),
            items: vec![
                ("Rename".into(), Action::new("pane.rename")),
                ("Zoom".into(), Action::new("pane.zoom")),
                ("Close pane".into(), Action::new("pane.close")),
            ],
            pick: 0,
            at: rect,
        });
        app.hits = vec![
            (Hit::Pane("p1".into()), ratatui::layout::Rect { x: 0, y: 0, width: 100, height: 40 }),
            (Hit::Menu(0), ratatui::layout::Rect { x: 11, y: 6, width: 20, height: 1 }),
            (Hit::Menu(1), ratatui::layout::Rect { x: 11, y: 7, width: 20, height: 1 }),
            (Hit::Menu(2), ratatui::layout::Rect { x: 11, y: 8, width: 20, height: 1 }),
        ];

        // Hovering row 2 moves pick and returns true so the frame redraws.
        let moved = app.mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: 15,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert!(moved, "hover change must trigger redraw");
        assert_eq!(app.menu.as_ref().unwrap().pick, 2);

        // Wheel wraps around inside the menu.
        let scrolled = app.mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 15,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert!(scrolled);
        assert_eq!(app.menu.as_ref().unwrap().pick, 0, "scroll down wraps to 0");

        // Clicking outside overlay_rect dismisses the menu cleanly.
        let clicked = app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        });
        assert!(clicked);
        assert!(app.menu.is_none(), "clicking outside closes the context menu");
    }

    #[test]
    fn settings_dialog_is_interactive_by_keyboard_and_mouse() {
        let mut app = App::new();
        app.settings_open = true;
        app.settings_section = "look".into();
        app.theme = "graphite".into();
        app.overlay_rect = Some(ratatui::layout::Rect { x: 10, y: 5, width: 66, height: 16 });
        app.hits = vec![
            (Hit::SettingsTab("alerts".into()), ratatui::layout::Rect { x: 20, y: 7, width: 8, height: 1 }),
            (Hit::SettingsTheme("ink".into()), ratatui::layout::Rect { x: 20, y: 9, width: 5, height: 1 }),
            (Hit::SettingsSounds, ratatui::layout::Rect { x: 12, y: 11, width: 30, height: 1 }),
        ];

        // Click theme pill -> switches theme.
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 21,
            row: 9,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.theme, "ink");

        // Click Alerts tab, then click Sounds toggle.
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 21,
            row: 7,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.settings_section, "alerts");
        assert!(app.sounds);
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 15,
            row: 11,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.sounds, "clicking sounds row toggles it");

        // Space also toggles sounds in Alerts section.
        app.key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE), None);
        assert!(app.sounds);

        // Clicking outside closes settings.
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 1,
            row: 1,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.settings_open, "clicking outside closes settings");
    }
}
