//! Keys: the app's own chords, and everything else to the program, encoded for
//! the modes it set. Every chord that isn't the program's names a
//! [`crate::command::Action`] and goes through `run_action`, so the app's keys
//! and the app's commands can never disagree.
//!
//! Plain ctrl+letters and ctrl+[ stay with the program: shells and editors
//! need them. The app takes ctrl+shift+letter, ctrl+alt, alt+arrows, and the
//! few unmodified keys it documents.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::app::{App, Ask, Focus, Hit};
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
        if self.upload_open {
            match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.upload_open = false,
                KeyCode::Char('c') if !ctrl => {
                    if let Some(server) = &self.upload {
                        copy_with(&server.url, self.copy_to_clipboard);
                        self.set_notice("upload URL copied");
                    }
                }
                KeyCode::Char('x') | KeyCode::Char('s') if !ctrl => {
                    self.upload = None;
                    self.upload_open = false;
                    self.set_notice("upload server stopped");
                }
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
                    self.apply_terminal_colors();
                }
                KeyCode::Down | KeyCode::Char('j') if self.settings_section == "look" => {
                    let themes = crate::theme::THEMES;
                    let idx = themes.iter().position(|(n, _)| *n == self.theme).unwrap_or(0);
                    let next = themes[(idx + 1) % themes.len()].0;
                    self.theme = next.into();
                    self.apply_terminal_colors();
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
        let shift = key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab;
        let super_key = key.modifiers.contains(KeyModifiers::SUPER);
        let name = key_name(key.code, shift)?;
        // Plain ctrl+letters stay with the program unless bound to something
        // that is not a plain letter (ctrl+shift+...).
        let action = if super_key && !ctrl && !alt && !shift && in_terminal && name == "v" {
            Some("terminal.paste")
        } else if ctrl && !alt && !shift && in_terminal && name == "v" {
            Some("terminal.paste_image")
        } else if ctrl && !alt && !shift && key.code == KeyCode::Char('p') {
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
                "r" => Some("app.reload_config"),
                "pageup" => Some("space.prev"),
                "pagedown" => Some("space.next"),
                "tab" => Some("tab.prev"),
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
            // this window takes are here.
            match name.as_str() {
                "b" => Some("layout.focus_sidebar"),
                "k" => Some("app.picker"),
                // ^N splits the pane right, as the help sheet says; the app's
                // own new tab is ctrl+shift+t, which some terminals cannot send.
                "n" => Some("pane.split:right"),
                "," => Some("app.settings"),
                "pageup" => Some("tab.prev"),
                "pagedown" => Some("tab.next"),
                "tab" => Some("tab.next"),
                "1" => Some("tab.select:1"),
                "2" => Some("tab.select:2"),
                "3" => Some("tab.select:3"),
                "4" => Some("tab.select:4"),
                "5" => Some("tab.select:5"),
                "6" => Some("tab.select:6"),
                "7" => Some("tab.select:7"),
                "8" => Some("tab.select:8"),
                "9" => Some("tab.select:9"),
                _ => None,
            }
        } else if alt && shift && !ctrl {
            match name.as_str() {
                "h" => Some("pane.swap:left"),
                "l" => Some("pane.swap:right"),
                "k" => Some("pane.swap:up"),
                "j" => Some("pane.swap:down"),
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
                "[" => Some("tab.prev"),
                "]" => Some("tab.next"),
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
        } else if !ctrl && !alt && shift && name == "f2" {
            Some("space.rename")
        } else if !ctrl && !alt && !shift && name == "f2" {
            Some("tab.rename")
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

    /// The agents panel's rows: ↑↓ walk them as drawn, Enter opens the one under
    /// the keyboard, ← goes back to spaces, → goes on to tabs, Esc back to the pane.
    fn agents_key(&mut self, key: KeyEvent) -> bool {
        let rows = self.agents_rows.clone();
        match key.code {
            KeyCode::Esc => {
                self.focus = Focus::Pane;
                return true;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.focus = Focus::Sidebar;
                self.sidebar_scroll_follow = true;
                self.sidebar_cursor = self
                    .ws
                    .active
                    .clone()
                    .map(Hit::Space)
                    .or_else(|| self.sidebar_rows.first().cloned());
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
            KeyCode::Up | KeyCode::Char('k') => {
                self.sidebar_cursor = Some(rows[at.saturating_sub(1)].clone());
                self.agents_scroll_follow = true;
                self.preview_from_cursor = true;
                self.preview_suppressed = false;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.sidebar_cursor = Some(rows[(at + 1).min(rows.len() - 1)].clone());
                self.agents_scroll_follow = true;
                self.preview_from_cursor = true;
                self.preview_suppressed = false;
            }
            KeyCode::Enter => match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                Hit::AgentRow(address) | Hit::SubRow(address) => {
                    self.preview_suppressed = true;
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
            KeyCode::Char('g') => {
                if let Hit::AgentRow(address) | Hit::SubRow(address) =
                    self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone())
                {
                    self.run_action(Action::new("terminal.goal").with("terminal", address));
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
            KeyCode::Char('x') => {
                if let Hit::AgentRow(address) = self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone())
                    && self.agents_list().lines.iter().any(|l| {
                        matches!(l, crate::agents::Line::Agent { address: a, recent: true, .. } if a == &address)
                    })
                {
                    self.dismiss_recent(&address);
                }
            }
            _ => {}
        }
        true
    }

    /// Initial keyboard cursor when entering the Agents section: the row of the
    /// currently focused agent if visible, else the first row.
    fn agents_entry_cursor(&self) -> Option<Hit> {
        self.focused_address()
            .and_then(|addr| self.agents_rows.iter().find(|h| matches!(h, Hit::AgentRow(a) if a == &addr)).cloned())
            .or_else(|| self.agents_rows.first().cloned())
    }

    /// The spaces section: ↑↓ walk its rows, Enter opens the space, →/← move
    /// between the sidebar's two sections.
    fn spaces_key(&mut self, key: KeyEvent) -> bool {
        let rows = self.sidebar_rows.clone();
        match key.code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                self.focus = Focus::Pane;
                return true;
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => {
                if self.agents_open && !self.agents_rows.is_empty() {
                    self.focus = Focus::Agents;
                    self.agents_scroll_follow = true;
                    self.preview_from_cursor = true;
                    self.preview_suppressed = false;
                    self.sidebar_cursor = self.agents_entry_cursor();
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
            KeyCode::Up | KeyCode::Char('k') => {
                self.sidebar_cursor = Some(rows[at.saturating_sub(1)].clone());
                self.sidebar_scroll_follow = true;
                self.preview_from_cursor = true;
                self.preview_suppressed = false;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.sidebar_cursor = Some(rows[(at + 1).min(rows.len() - 1)].clone());
                self.sidebar_scroll_follow = true;
                self.preview_from_cursor = true;
                self.preview_suppressed = false;
            }
            KeyCode::Enter => match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                Hit::Space(id) => {
                    self.switch_space(id);
                    self.focus = Focus::Pane;
                }
                Hit::SpaceTab(tab_id) => {
                    self.preview_suppressed = true;
                    self.switch_space_tab(&tab_id);
                }
                Hit::MachineHeader(machine) => {
                    self.toggle_machine(machine);
                }
                Hit::NewSpaceOn(machine) => {
                    self.focus = Focus::Pane;
                    self.run_action(Action::new("space.new").with("machine", machine.unwrap_or_default()));
                }
                _ => {}
            },
            KeyCode::Char('g') => {
                if let Hit::SpaceTab(tab_id) = self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone())
                    && let Some(addr) = self.ws.tab(&tab_id).and_then(|t| t.addresses().into_iter().next())
                {
                    self.run_action(Action::new("terminal.goal").with("terminal", addr));
                }
            }
            KeyCode::Char(' ') => match self.sidebar_cursor.clone().unwrap_or_else(|| rows[0].clone()) {
                Hit::Space(id) => {
                    self.toggle_folded_space(&id);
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
                if self.agents_open && !self.agents_rows.is_empty() {
                    self.focus = Focus::Agents;
                    self.agents_scroll_follow = true;
                    self.preview_from_cursor = true;
                    self.preview_suppressed = false;
                    self.sidebar_cursor = self.agents_entry_cursor();
                } else {
                    self.focus = Focus::Sidebar;
                    self.sidebar_scroll_follow = true;
                    self.preview_from_cursor = true;
                    self.preview_suppressed = false;
                    self.sidebar_cursor = self
                        .ws
                        .active
                        .clone()
                        .map(Hit::Space)
                        .or_else(|| self.sidebar_rows.first().cloned());
                }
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
        self.preview_suppressed = true;
        let Some(address) = self.focused_address() else { return false };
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
                        view.scroll_to_top();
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
        if let Some(core) = self.core.as_ref() {
            view.input(core, &bytes);
        }
        true
    }

    fn paste(&mut self, text: String) -> bool {
        // Modal overlays own pasted / IME-committed text before the pane
        // underneath: terminals with bracketed paste enabled send IME commits
        // and Cmd/Ctrl+V text as `Event::Paste`.
        let single_line = || -> String { text.chars().filter(|&c| c != '\r' && c != '\n').collect() };
        if let Some((address, find)) = self.find.as_mut() {
            let clean = single_line();
            if clean.is_empty() {
                return false;
            }
            let address = address.clone();
            find.query.push_str(&clean);
            self.refind(address);
            return true;
        }
        if let Some(palette) = self.palette.as_ref() {
            let clean = single_line();
            if clean.is_empty() {
                return false;
            }
            let commands = palette.commands;
            let show_earlier = palette.show_earlier;
            let mut query = palette.query.clone();
            query.push_str(&clean);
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
            return true;
        }
        if self.new_menu.is_some() || self.menu.is_some() || self.confirm.is_some() {
            return false;
        }
        if let Some(prompt) = self.prompt.as_mut() {
            let clean = single_line();
            if clean.is_empty() {
                return false;
            }
            prompt.replace_selection();
            for c in clean.chars() {
                prompt.insert(c);
            }
            prompt.error = None;
            return true;
        }
        if self.help {
            let clean = single_line();
            if clean.is_empty() {
                return false;
            }
            self.help_filter.push_str(&clean);
            return true;
        }
        if self.settings_open || self.upload_open {
            return false;
        }
        match self.focus {
            Focus::Pane => self.paste_into_pane(text),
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
                let moved_pos = prev != Some((ev.column, ev.row));
                let was_suppressed = self.preview_suppressed;
                self.hover = Some((ev.column, ev.row));
                if moved_pos {
                    self.preview_from_cursor = false;
                    self.preview_suppressed = false;
                }
                if self.menu.is_some() {
                    let next = match self.at_ref(ev.column, ev.row) {
                        Some(Hit::Menu(i)) => Some(*i),
                        _ => None,
                    };
                    if let (Some(i), Some(menu)) = (next, self.menu.as_mut())
                        && i < menu.items.len()
                        && menu.pick != i
                    {
                        menu.pick = i;
                        return true;
                    }
                    return false;
                }
                if self.new_menu.is_some() {
                    let next = match self.at_ref(ev.column, ev.row) {
                        Some(Hit::NewMenuRow(i)) => Some(*i),
                        _ => None,
                    };
                    if let (Some(i), Some(menu)) = (next, self.new_menu.as_mut()) {
                        let len = menu.rows().len();
                        if i < len && menu.pick != i {
                            menu.pick = i;
                            return true;
                        }
                    }
                    return false;
                }
                if self.palette.is_some() {
                    let next = match self.at_ref(ev.column, ev.row) {
                        Some(Hit::Menu(i)) => Some(*i),
                        _ => None,
                    };
                    if let (Some(i), Some(palette)) = (next, self.palette.as_mut())
                        && palette.pick != i
                    {
                        palette.pick = i;
                        return true;
                    }
                    return false;
                }
                let hit = self.at_ref(ev.column, ev.row);
                let prev_hit = prev.and_then(|(x, y)| self.at_ref(x, y));
                if self.settings_open || self.upload_open {
                    return hit != prev_hit;
                }
                // A pin button and hover highlight show on the agents row under
                // the pointer, including when hovering its pin/fold/dismiss buttons.
                let over = match hit {
                    Some(
                        Hit::AgentRow(address)
                        | Hit::SubRow(address)
                        | Hit::PinAgent(address)
                        | Hit::FoldAgent(address)
                        | Hit::DismissRecent(address),
                    ) => Some(address.as_str()),
                    _ => None,
                };
                let changed = self.agents_hover.as_deref() != over;
                let header_hover = matches!(hit, Some(Hit::FoldGroup(_))) != matches!(prev_hit, Some(Hit::FoldGroup(_)));
                let space_hover = (matches!(
                    hit,
                    Some(Hit::Space(_) | Hit::SpaceTab(_) | Hit::FoldSpace(_) | Hit::NewSpaceOn(_))
                ) || matches!(
                    prev_hit,
                    Some(Hit::Space(_) | Hit::SpaceTab(_) | Hit::FoldSpace(_) | Hit::NewSpaceOn(_))
                )) && hit != prev_hit;
                let dismiss_hover =
                    matches!(hit, Some(Hit::DismissRecent(_))) != matches!(prev_hit, Some(Hit::DismissRecent(_)));
                let plus_hover = matches!(hit, Some(Hit::NewTab)) != matches!(prev_hit, Some(Hit::NewTab));
                let is_peek_btn = |h: Option<&Hit>| matches!(h, Some(Hit::PeekKeep | Hit::PeekGo | Hit::PeekClose));
                let peek_hover = (is_peek_btn(hit) || is_peek_btn(prev_hit)) && hit != prev_hit;
                let divider_hover =
                    matches!(hit, Some(Hit::SidebarDivider)) != matches!(prev_hit, Some(Hit::SidebarDivider));
                let hover_pane = match hit {
                    Some(Hit::Pane(p)) => Some(p.clone()),
                    _ => None,
                };
                let preview_restored =
                    was_suppressed && moved_pos && (over.is_some() || matches!(hit, Some(Hit::SpaceTab(_))));
                if changed {
                    self.agents_hover = over.map(str::to_owned);
                }
                // Programs that requested any-event mouse motion (?1003h) receive
                // hover moves when no overlay or drag owns the pointer.
                let overlay = self.help
                    || self.settings_open
                    || self.upload_open
                    || self.prompt.is_some()
                    || self.confirm.is_some()
                    || self.palette.is_some()
                    || self.new_menu.is_some()
                    || self.menu.is_some();
                if !overlay
                    && self.drag.is_none()
                    && self.program_mouse.is_none()
                    && let Some(pane) = hover_pane
                    && let Some(addr) = self.address_of_pane(&pane)
                    && self.views.get(&addr).is_some_and(|v| v.screen.dec_mode(1003))
                {
                    self.send_program_mouse(&pane, vt::Action::Motion, vt::Button::None, ev.column, ev.row, mods);
                }
                changed
                    || header_hover
                    || space_hover
                    || dismiss_hover
                    || plus_hover
                    || peek_hover
                    || divider_hover
                    || preview_restored
            }
            MouseEventKind::Down(MouseButton::Left) => self.click(ev.column, ev.row, mods),
            MouseEventKind::Drag(button) => self.drag_to(ev.column, ev.row, button, mods),
            MouseEventKind::Up(button) => self.drag_end(ev.column, ev.row, button, mods),
            MouseEventKind::Down(MouseButton::Right) => self.right_click(ev.column, ev.row, mods),
            MouseEventKind::Down(MouseButton::Middle) => self.middle_click(ev.column, ev.row, mods),
            _ => false,
        }
    }

    /// The first area at a screen point that is `hit`.
    pub fn hit(&self, hit: Hit, x: u16, y: u16) -> Option<ratatui::layout::Rect> {
        self.hits.iter().find(|(h, r)| h == &hit && r.contains((x, y).into())).map(|(_, r)| *r)
    }

    /// What was clicked at a screen point, borrowed without cloning.
    fn at_ref(&self, x: u16, y: u16) -> Option<&Hit> {
        self.hits.iter().rev().find(|(_, r)| r.contains((x, y).into())).map(|(h, _)| h)
    }

    /// What was clicked at a screen point, if anything.
    fn at(&self, x: u16, y: u16) -> Option<Hit> {
        self.at_ref(x, y).cloned()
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
        if self.help || self.settings_open || self.upload_open || self.prompt.is_some() || self.confirm.is_some() {
            return true;
        }
        // Over the sidebar's spaces or agents section, wheel scrolls that section.
        let pos = (ev.column, ev.row).into();
        if self.spaces_rect.is_some_and(|r| r.contains(pos)) {
            self.sidebar_scroll_follow = false;
            self.sidebar_scroll = if up {
                self.sidebar_scroll.saturating_sub(3)
            } else {
                self.sidebar_scroll.saturating_add(3)
            };
            return true;
        }
        if self.agents_rect.is_some_and(|r| r.contains(pos)) {
            self.agents_scroll_follow = false;
            self.agents_scroll = if up {
                self.agents_scroll.saturating_sub(3)
            } else {
                self.agents_scroll.saturating_add(3)
            };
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
        let address = self.address_of_pane(&pane);
        let Some(address) = address else { return false };
        let plain = mods == vt::Mods::default();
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
        // Clear any stale mouse-tracking press whose release was lost outside
        // the terminal window before handling a new click.
        self.program_mouse = None;
        let inside_overlay = self.overlay_rect.is_some_and(|r| r.contains((x, y).into()));
        // Topmost overlays take clicks first; clicking outside dismisses them.
        if self.help {
            self.help = false;
            self.help_filter.clear();
            return true;
        }
        if self.upload_open {
            match self.at(x, y) {
                Some(Hit::UploadCopy) => {
                    if let Some(server) = &self.upload {
                        copy_with(&server.url, self.copy_to_clipboard);
                        self.set_notice("upload URL copied");
                    }
                }
                Some(Hit::UploadStop) => {
                    self.upload = None;
                    self.upload_open = false;
                    self.set_notice("upload server stopped");
                }
                _ if !inside_overlay => {
                    self.upload_open = false;
                }
                _ => {}
            }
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
                Some(Hit::MachineMosh(name)) => {
                    self.settings_open = false;
                    self.run_action(Action::new("machine.mosh").with("target", name));
                }
                Some(Hit::MoshMachine) => {
                    self.settings_open = false;
                    self.open_mosh_menu();
                }
                Some(Hit::AddMachine) => {
                    self.settings_open = false;
                    self.open_add_machine_menu();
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
        if let Some(Hit::Divider(tab, pane, axis)) = self.at(x, y) {
            let start = match axis {
                Axis::Row => x,
                Axis::Column => y,
            };
            self.divider_drag = Some((tab, pane, axis, start));
            return true;
        }
        // The sidebar's right edge drags left/right to resize; double-click
        // snaps it back to the default width.
        if matches!(self.at(x, y), Some(Hit::SidebarDivider)) {
            if double {
                self.sidebar_width = crate::app::SIDEBAR_DEFAULT_WIDTH;
                return true;
            }
            self.sidebar_drag = true;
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
                if !pane.is_empty() {
                    let _ = self.focus_pane(&pane);
                }
                self.focus = Focus::Pane;
                let address = self.address_of_pane(&pane);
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
                    self.program_mouse = Some((pane.clone(), vt::Button::Left));
                    self.send_program_mouse(&pane, vt::Action::Press, vt::Button::Left, x, y, mods);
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
                self.space_drag = Some((id.clone(), false));
                let has_working = self.agents_list().space_active.contains_key(&id);
                self.switch_space(id.clone());
                if has_working {
                    self.toggle_folded_space(&id);
                }
                true
            }
            Some(Hit::FoldSpace(id)) => self.toggle_folded_space(&id),
            Some(Hit::SpaceTab(tab_id)) => {
                self.preview_suppressed = true;
                self.switch_space_tab(&tab_id);
                true
            }
            Some(Hit::AddMachine) => {
                self.open_add_machine_menu();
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
                copy_with(&command, self.copy_to_clipboard);
                self.notice = Some(format!("copied: {command}"));
                true
            }
            Some(Hit::MachineLogout(machine)) => {
                // The fix: keep the user's programs alive after logout.
                let command = format!("sudo loginctl enable-linger {machine}");
                copy_with(&command, self.copy_to_clipboard);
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
                self.preview_suppressed = true;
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
            Some(Hit::DismissRecent(address)) => self.dismiss_recent(&address),
            Some(Hit::MachineHeader(machine)) => self.toggle_machine(machine),
            Some(Hit::Quit) => {
                self.quit = true;
                true
            }
            Some(Hit::MachineConnect(machine)) => {
                self.run_action(Action::new("machine.connect").with("machine", machine))
            }
            Some(Hit::MachineMosh(machine)) => {
                self.run_action(Action::new("machine.mosh").with("target", machine))
            }
            Some(Hit::MoshMachine) => {
                self.open_mosh_menu();
                true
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
            Some(Hit::UploadBadge) => {
                if self.upload.is_some() {
                    self.upload_open = true;
                    return true;
                }
                false
            }
            Some(
                Hit::SettingsTab(_)
                | Hit::SettingsTheme(_)
                | Hit::SettingsSounds
                | Hit::SettingsReload
                | Hit::UploadCopy
                | Hit::UploadStop,
            ) => true,
            Some(Hit::Divider(..) | Hit::SidebarDivider) => true,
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
            if self.open_links {
                open_url(&row[range]);
            }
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
            if self.open_links {
                open_path(&full);
            }
            return true;
        }
        false
    }

    /// Folds a space's active working rows away, or back.
    pub(crate) fn toggle_folded_space(&mut self, id: &str) -> bool {
        if !self.folded_spaces.remove(id) {
            self.folded_spaces.insert(id.into());
        }
        true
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
        self.program_mouse = None;
        // Right-clicking while a non-menu overlay is open closes it.
        if self.help
            || self.settings_open
            || self.upload_open
            || self.prompt.is_some()
            || self.confirm.is_some()
            || self.palette.is_some()
            || self.new_menu.is_some()
        {
            self.help = false;
            self.help_filter.clear();
            self.settings_open = false;
            self.upload_open = false;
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
        if let Some(
            Hit::AgentRow(address)
            | Hit::SubRow(address)
            | Hit::DismissRecent(address)
            | Hit::PinAgent(address)
            | Hit::FoldAgent(address),
        ) = self.at(x, y)
        {
            self.open_agent_menu(&address, x, y);
            return true;
        }
        // A machine's header: reconnect, open mosh (for ssh machines), rename or forget it.
        if let Some(Hit::MachineHeader(machine)) = self.at(x, y)
            && let Some(name) = machine
        {
            let is_via = self.model.machines.get(&name).is_some_and(|m| m.via);
            let mut items = vec![
                ("Connect now".to_string(), Action::new("machine.connect").with("machine", name.clone())),
            ];
            if !is_via {
                items.push(("Open mosh".to_string(), Action::new("machine.mosh").with("target", name.clone())));
            }
            items.push(("Rename".to_string(), Action::new("machine.rename").with("machine", name.clone())));
            items.push(("Forget".to_string(), Action::new("machine.rm").with("machine", name.clone())));
            let at = ratatui::layout::Rect { x, y, width: 22, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: name, items, pick: 0, at });
            return true;
        }
        if let Some(pane) = self.pane_at(x, y) {
            let address = self.address_of_pane(&pane);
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
            if takes_mouse {
                self.program_mouse = Some((pane.clone(), vt::Button::Right));
                self.send_program_mouse(&pane, vt::Action::Press, vt::Button::Right, x, y, vt::Mods::default());
                return true;
            }
            if pane.is_empty() {
                if let Some(address) = address {
                    self.open_agent_menu(&address, x, y);
                }
                return true;
            }
            self.open_pane_menu(&pane, x, y);
            return true;
        }
        // A tab (in the tab bar or nested under its space): rename, (note for sidebar working tabs), new tab, or close.
        if let Some(hit @ (Hit::Tab(_) | Hit::SpaceTab(_))) = self.at(x, y) {
            let (id, is_sidebar_tab) = match hit {
                Hit::Tab(id) => (id, false),
                Hit::SpaceTab(id) => (id, true),
                _ => unreachable!(),
            };
            let space = self.ws.space_of_tab(&id).map(|s| s.id.clone());
            let mut items = vec![("Rename".to_string(), Action::new("tab.rename").with("id", id.clone()))];
            if is_sidebar_tab
                && let Some(addr) = self.ws.tab(&id).and_then(|t| t.addresses().into_iter().next())
            {
                items.push(("Set note / goal".to_string(), Action::new("terminal.goal").with("terminal", addr)));
            }
            items.push(("New tab".to_string(), Action::new("tab.new").with("space", space.unwrap_or_default())));
            items.push(("Close".to_string(), Action::new("tab.close").with("id", id)));
            let at = ratatui::layout::Rect { x, y, width: 24, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: "Tab".into(), items, pick: 0, at });
            return true;
        }
        // A space: rename, worktrees, or close.
        if let Some(Hit::Space(id) | Hit::FoldSpace(id)) = self.at(x, y) {
            let space_folder = self.ws.space_by_id(&id).map(|s| s.folder.clone()).unwrap_or_default();
            let space_machine = self.ws.space_by_id(&id).and_then(|s| s.machine.clone());
            let mut wt_new = Action::new("worktree.new").with("folder", space_folder.clone());
            let mut wt_open = Action::new("worktree.open").with("folder", space_folder);
            if let Some(m) = space_machine {
                wt_new = wt_new.with("machine", m.clone());
                wt_open = wt_open.with("machine", m);
            }
            let mut items = vec![
                ("Rename".to_string(), Action::new("space.rename").with("id", id.clone())),
                ("New worktree".to_string(), wt_new),
                ("Open worktree".to_string(), wt_open),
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
        // reload config, detach), then creating a space or adding a machine.
        if self.at(x, y).is_none() {
            let items = vec![
                ("Settings".to_string(), Action::new("app.settings")),
                ("Keybinds".to_string(), Action::new("app.help")),
                ("Reload config".to_string(), Action::new("app.reload_config")),
                ("Detach".to_string(), Action::new("app.detach")),
                ("New space".to_string(), Action::new("space.new")),
                ("Add machine".to_string(), Action::new("__machine.add_menu")),
            ];
            let at = ratatui::layout::Rect { x, y, width: 24, height: items.len() as u16 + 2 };
            self.menu = Some(crate::app::Menu { title: "Herdr".into(), items, pick: 0, at });
            return true;
        }
        false
    }

    fn open_agent_menu(&mut self, address: &str, x: u16, y: u16) {
        let Some(term) = self.model.terminals.get(address) else { return };
        let title = term.task_title().to_string();
        let pinned = term.pinned();
        let has_pane = self.ws.pane_of(address).is_some();
        let mut items = vec![
            if has_pane {
                ("Open".to_string(), Action::new("pane.focus").with("terminal", address))
            } else {
                ("Peek".to_string(), Action::new("terminal.peek").with("terminal", address))
            },
            ("Set note / goal".to_string(), Action::new("terminal.goal").with("terminal", address)),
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
        ];
        if let Some(term) = address.as_ref().and_then(|a| self.model.terminals.get(a)) {
            items.push(("Set note / goal".to_string(), Action::new("terminal.goal").with("terminal", term.address.clone())));
        }
        items.extend([
            ("Split right".to_string(), Action::new("pane.split").with("direction", "right").with("pane", pane)),
            ("Split down".to_string(), Action::new("pane.split").with("direction", "down").with("pane", pane)),
            ("Zoom".to_string(), Action::new("pane.zoom").with("pane", pane)),
        ]);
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
            items.push(("Send file…".to_string(), Action::new("terminal.put").with("terminal", term.address.clone())));
        }
        items.push(("Upload from browser".to_string(), Action::new("terminal.upload")));
        items.push(("Close pane".to_string(), Action::new("pane.close").with("pane", pane)));
        let at = ratatui::layout::Rect { x, y, width: 30, height: items.len() as u16 + 2 };
        self.menu = Some(crate::app::Menu { title: "Pane".into(), items, pick: 0, at });
    }

    /// Converts a screen coordinate into a cell clamped inside `pane`'s grid.
    fn pane_cell_clamped(&self, pane: &str, x: u16, y: u16) -> Option<(u16, u16)> {
        let area = self.hits.iter().rev().find(|(h, _)| *h == Hit::Pane(pane.to_string())).map(|(_, r)| *r)?;
        if area.width == 0 || area.height == 0 {
            return None;
        }
        Some((
            x.saturating_sub(area.x).min(area.width - 1),
            y.saturating_sub(area.y).min(area.height - 1),
        ))
    }

    /// Sends a mouse event to the program running in `pane`, clamping to its grid.
    fn send_program_mouse(
        &self,
        pane: &str,
        action: vt::Action,
        button: vt::Button,
        x: u16,
        y: u16,
        mods: vt::Mods,
    ) -> bool {
        let Some(cell) = self.pane_cell_clamped(pane, x, y) else { return false };
        let Some(address) = self.address_of_pane(pane) else { return false };
        let Some(view) = self.views.get(&address) else { return false };
        let bytes = view.mouse(vt::Mouse { action, button, x: cell.0, y: cell.1, mods });
        if bytes.is_empty() {
            return false;
        }
        if let Some(core) = self.core.as_ref() {
            view.input(core, &bytes);
        }
        true
    }

    fn middle_click(&mut self, x: u16, y: u16, mods: vt::Mods) -> bool {
        self.program_mouse = None;
        if let Some(pane) = self.pane_at(x, y)
            && mods == vt::Mods::default()
            && self
                .address_of_pane(&pane)
                .and_then(|a| self.views.get(&a))
                .is_some_and(View::takes_mouse)
        {
            self.program_mouse = Some((pane.clone(), vt::Button::Middle));
            self.send_program_mouse(&pane, vt::Action::Press, vt::Button::Middle, x, y, mods);
            return true;
        }
        self.paste_from_primary()
    }

    /// Extends the pane selection under the pointer, forwards drag to a
    /// mouse-tracking program, or drags a divider or a pane by its header.
    fn drag_to(&mut self, x: u16, y: u16, button: MouseButton, mods: vt::Mods) -> bool {
        if let Some((pane, held)) = self.program_mouse.clone() {
            let expected = match button {
                MouseButton::Left => vt::Button::Left,
                MouseButton::Middle => vt::Button::Middle,
                MouseButton::Right => vt::Button::Right,
            };
            if held == expected {
                return self.send_program_mouse(&pane, vt::Action::Motion, held, x, y, mods);
            }
            return false;
        }
        if button != MouseButton::Left {
            return false;
        }
        if self.sidebar_drag {
            if !self.sidebar_open {
                self.sidebar_drag = false;
                return false;
            }
            self.hover = Some((x, y));
            let next = x.clamp(crate::app::SIDEBAR_MIN_WIDTH, self.sidebar_max_width());
            if next != self.sidebar_width {
                self.sidebar_width = next;
                return true;
            }
            return false;
        }
        if self.tab_drag.is_some() {
            // The drop point is read on release.
            self.hover = Some((x, y));
            return true;
        }
        if let Some((_, dragged)) = self.space_drag.as_mut() {
            *dragged = true;
            // The drop point is read on release.
            self.hover = Some((x, y));
            return true;
        }
        if self.pane_drag.is_some() {
            // The drop point is read on release.
            self.hover = Some((x, y));
            return true;
        }
        if let Some((tab, pane, axis, from)) = self.divider_drag.clone() {
            let now = match axis {
                Axis::Row => x,
                Axis::Column => y,
            };
            let delta = now as i32 - from as i32;
            if delta != 0
                && let Some(t) = self.ws.tab_mut(&tab)
            {
                let sign = (delta as f32 * 0.25).clamp(-2.0, 2.0);
                t.root.resize(&pane, axis, sign);
                self.divider_drag = Some((tab, pane, axis, now));
                return true;
            }
            return false;
        }
        let Some((pane, start)) = self.drag.clone() else { return false };
        let Some(end) = self.pane_cell_clamped(&pane, x, y) else { return false };
        self.selection = Some((start, end));
        let address = self.address_of_pane(&pane);
        if let Some(address) = address
            && let Some(view) = self.views.get_mut(&address)
        {
            view.select(Some((start, end)));
        }
        true
    }

    /// Ends a drag: forwards release to a mouse-tracking program, swaps panes,
    /// or copies a selection to the clipboard.
    fn drag_end(&mut self, x: u16, y: u16, button: MouseButton, mods: vt::Mods) -> bool {
        let released = match button {
            MouseButton::Left => vt::Button::Left,
            MouseButton::Middle => vt::Button::Middle,
            MouseButton::Right => vt::Button::Right,
        };
        if self.program_mouse.as_ref().is_some_and(|(_, held)| *held == released) {
            let (pane, held) = self.program_mouse.take().expect("checked");
            self.send_program_mouse(&pane, vt::Action::Release, held, x, y, mods);
            return true;
        }
        if button != MouseButton::Left {
            return false;
        }
        if self.sidebar_drag {
            self.sidebar_drag = false;
            return true;
        }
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
        if let Some((from, dragged)) = self.space_drag.take()
            && dragged
        {
            let over = self.hover.and_then(|(x, y)| self.at(x, y));
            if let Some(Hit::Space(to) | Hit::FoldSpace(to)) = over
                && to != from
            {
                let machine = self.ws.space_by_id(&from).and_then(|s| s.machine.clone());
                let index = self
                    .ws
                    .spaces
                    .iter()
                    .filter(|s| s.machine == machine)
                    .position(|s| s.id == to)
                    .map(|i| i + 1);
                if let Some(index) = index {
                    return self.run_action(Action::new("space.move").with("id", from).with("index", index as i64));
                }
            }
        }
        if let Some((tab, _, _, _)) = self.divider_drag.take() {
            let machine = self.ws.space_of_tab(&tab).and_then(|s| s.machine.clone());
            self.save_document(machine);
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
            if !target.is_empty() && target != from {
                return self.run_action(Action::new("pane.swap").with("pane", from).with("target", target));
            }
            return false;
        }
        let drag = self.drag.take();
        let Some(range) = self.selection.take() else { return false };
        let Some((pane, _)) = drag else { return false };
        let address = self.address_of_pane(&pane);
        let Some(address) = address else { return false };
        let Some(view) = self.views.get(&address) else { return false };
        let text = view.selection_text(range);
        if let Some(view) = self.views.get_mut(&address) {
            view.select(None);
        }
        if !text.is_empty() {
            copy_with(&text, self.copy_to_clipboard);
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
        self.paste(text)
    }
}

impl App {
    pub(crate) fn open_focused(&mut self) {
        if let Some(address) = self.focused_address() {
            self.attach(&address);
        }
    }

    /// Resolves a pane id (or `""` for the active peek overlay) to its terminal
    /// address.
    pub(crate) fn address_of_pane(&self, pane: &str) -> Option<String> {
        if pane.is_empty() {
            return self.peek.as_ref().map(|p| p.address.clone());
        }
        self.ws
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .find_map(|t| t.root.get_pane(pane))
            .map(|p| p.terminal.clone())
    }
}

/// A key as `keys.json` names it: `ctrl-shift-p`, `alt-left`, `f2`,
/// `pagedown`. None for a key with no name there.
pub fn chord_name(key: KeyEvent) -> Option<String> {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab;
    let base = key_name(key.code, shift)?;
    let mut parts = Vec::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("ctrl");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        parts.push("alt");
    }
    if key.modifiers.contains(KeyModifiers::SUPER) {
        parts.push("super");
    }
    // Shift is its own part unless the key is a letter that already says it
    // (the app's files write `ctrl-shift-p`).
    if shift {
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
        KeyCode::Tab | KeyCode::BackTab => "tab".into(),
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
/// when an agent needs the person or finishes. Off with `HCTUI_NO_SOUND`.
pub(crate) fn bell() {
    if std::env::var_os("HCTUI_NO_SOUND").is_some() {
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

/// Puts text on the clipboard, unless `allow` is false: a test window never
/// touches the machine's clipboard.
pub(crate) fn copy_with(text: &str, allow: bool) {
    let mut out = std::io::stdout();
    copy_with_to(&mut out, text, allow);
}

/// The clipboard write itself, to `out` for the OSC 52 half: the outer
/// terminal's clipboard when the app runs, a buffer in tests.
pub(crate) fn copy_with_to(out: &mut impl std::io::Write, text: &str, allow: bool) {
    if !allow {
        return;
    }
    use std::io::Write as _;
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
        if let Some(mut stdin) = child.stdin.take() {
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
    let shift = key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab;
    let mods = vt::Mods { shift, ctrl, alt };
    let (pressed, ch) = match key.code {
        KeyCode::Char(c) => (Key::Char(c), Some(c)),
        KeyCode::Enter => (Key::Named(NamedKey::Enter), None),
        KeyCode::Tab | KeyCode::BackTab => (Key::Named(NamedKey::Tab), None),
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

    /// An app with one terminal whose screen shows `text`, and its view, as a
    /// ctrl-click would find them: `open_links` is the switch under test.
    fn app_showing(text: &str, open_links: bool) -> (App, String) {
        let mut app = App::new();
        app.open_links = open_links;
        let address = "t1";
        app.model.terminals.insert(
            address.into(),
            crate::model::Terminal { address: address.into(), cwd: "/repo".into(), live: true, ..Default::default() },
        );
        let mut view = View::new(address, 80, 24);
        view.screen.write(text.as_bytes());
        app.views.insert(address.into(), view);
        (app, address.into())
    }

    #[test]
    fn a_ctrl_click_on_a_path_with_links_off_is_still_a_link_but_starts_nothing() {
        // The test window turns the system's handler off: the click must be
        // taken as a link (so it doesn't select text) and say where it goes,
        // without ever running a program on the machine.
        let (mut app, address) = app_showing("wrote src/main.rs today", false);
        let col = app.views.get_mut(&address).unwrap().frame().line(0).find("src/main.rs").unwrap() as u16;
        assert!(app.follow_link(&address, (col, 0)));
        assert_eq!(app.notice.as_deref(), Some("opening /repo/src/main.rs"));
        assert!(app.selection.is_none(), "the click was a link, not a selection");
    }

    #[test]
    fn a_ctrl_click_on_a_url_with_links_off_is_taken_and_starts_nothing() {
        let (mut app, address) = app_showing("see https://example.com/a now", false);
        let col = app.views.get_mut(&address).unwrap().frame().line(0).find("https").unwrap() as u16;
        assert!(app.follow_link(&address, (col, 0)));
        assert!(app.notice.is_none(), "a URL says nothing; it just opens");
    }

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
        // BackTab encodes as Shift+Tab so programs like Claude Code / fzf / vim receive it.
        let backtab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
        assert_eq!(
            encode(backtab, false, false),
            Some((Key::Named(NamedKey::Tab), vt::Mods { shift: true, ..vt::Mods::default() }, String::new()))
        );
        assert_eq!(chord_name(KeyEvent::new(KeyCode::BackTab, KeyModifiers::CONTROL)), Some("ctrl-shift-tab".into()));
    }

    #[test]
    fn fallback_chords_cover_space_paging_tab_switching_and_leave_ctrl_e_t_to_program() {
        let app = App::new();
        assert_eq!(
            app.chord(KeyEvent::new(KeyCode::PageUp, KeyModifiers::CONTROL | KeyModifiers::SHIFT)).map(|a| a.name),
            Some("space.prev".into())
        );
        assert_eq!(
            app.chord(KeyEvent::new(KeyCode::PageDown, KeyModifiers::CONTROL | KeyModifiers::SHIFT)).map(|a| a.name),
            Some("space.next".into())
        );
        assert_eq!(
            app.chord(KeyEvent::new(KeyCode::BackTab, KeyModifiers::CONTROL)).map(|a| a.name),
            Some("tab.prev".into())
        );
        assert_eq!(
            app.chord(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::ALT | KeyModifiers::SHIFT)).map(|a| a.name),
            Some("pane.swap".into())
        );
        assert_eq!(app.chord(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE)).map(|a| a.name), Some("tab.rename".into()));
        assert_eq!(app.chord(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).map(|a| a.name), Some("space.rename".into()));
        // Plain ctrl+e and ctrl+t are no longer stolen (chat removed).
        assert!(app.chord(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL)).is_none());
        assert!(app.chord(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL)).is_none());
    }

    #[test]
    fn sidebar_agents_and_tabs_keyboard_focus_navigation_works() {
        let mut app = App::new();
        let pane1 = crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() };
        let pane2 = crate::layout::Pane { id: "p2".into(), terminal: "t2".into(), size: Default::default(), name: String::new() };
        let mut sp1 = crate::workspace::Space::new("sp1", "one", "/one", None, crate::workspace::Tab::new("tb1", "first", pane1));
        sp1.tabs.push(crate::workspace::Tab::new("tb2", "second", pane2));
        let sp2 = crate::workspace::Space::new(
            "sp2",
            "two",
            "/two",
            None,
            crate::workspace::Tab::new(
                "tb3",
                "third",
                crate::layout::Pane { id: "p3".into(), terminal: "t3".into(), size: Default::default(), name: String::new() },
            ),
        );
        app.ws.add_space(sp1);
        app.ws.add_space(sp2);
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert(
            "t1".into(),
            crate::model::Terminal { address: "t1".into(), agent: "claude".into(), state: "working".into(), live: true, ..Default::default() },
        );
        app.model.terminals.insert(
            "t2".into(),
            crate::model::Terminal { address: "t2".into(), agent: "codex".into(), state: "idle".into(), live: true, ..Default::default() },
        );
        let backend = ratatui::backend::TestBackend::new(120, 34);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();

        // ^B opens sidebar focus on spaces.
        app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL), None);
        assert_eq!(app.focus, Focus::Sidebar);
        assert_eq!(app.sidebar_cursor, Some(Hit::Space("sp1".into())));

        // Down walks through sp1's working tab (tb1), then sp2; Enter switches to sp2 and returns to Pane.
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), None);
        assert_eq!(app.sidebar_cursor, Some(Hit::SpaceTab("tb1".into())));
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), None);
        assert_eq!(app.sidebar_cursor, Some(Hit::Space("sp2".into())));
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), None);
        assert_eq!(app.ws.active.as_deref(), Some("sp2"));
        assert_eq!(app.focus, Focus::Pane);

        // ^B -> Right enters Agents (since live agents exist), 's' cycles sort, Right enters Tabs, Left back to Agents -> Sidebar -> Pane.
        app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL), None);
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE), None);
        assert_eq!(app.focus, Focus::Agents);
        assert_eq!(app.agents_sort, crate::agents::Sort::Priority);
        app.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE), None);
        assert_eq!(app.agents_sort, crate::agents::Sort::Grouped);
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE), None);
        assert_eq!(app.focus, Focus::Tabs);
        app.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE), None);
        assert_eq!(app.focus, Focus::Agents);
        app.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE), None);
        assert_eq!(app.focus, Focus::Sidebar);
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), None);
        assert_eq!(app.focus, Focus::Pane);
    }

    #[test]
    fn dragging_horizontal_and_vertical_pane_dividers_resizes_panes() {
        let mut app = App::new();
        let mut root = crate::layout::Node::pane("p1", "t1");
        root.split("p1", Axis::Row, crate::layout::Node::pane("p2", "t2"), "s1");
        root.split("p2", Axis::Column, crate::layout::Node::pane("p3", "t3"), "s2");
        let mut tab = crate::workspace::Tab::new("tb1", "grid", crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() });
        tab.root = root;
        app.ws.add_space(crate::workspace::Space::new("sp1", "repo", "/repo", None, tab));
        app.ws.active = Some("sp1".into());
        let backend = ratatui::backend::TestBackend::new(120, 34);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();

        let h_div = app.hits.iter().find(|(h, _)| matches!(h, Hit::Divider(_, _, Axis::Row))).map(|(_, r)| *r).expect("row divider");
        let v_div = app.hits.iter().find(|(h, _)| matches!(h, Hit::Divider(_, _, Axis::Column))).map(|(_, r)| *r).expect("column divider");

        // Drag row divider right -> p1 grows.
        app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: h_div.x, row: h_div.y + 1, modifiers: KeyModifiers::NONE });
        app.mouse(MouseEvent { kind: MouseEventKind::Drag(MouseButton::Left), column: h_div.x + 4, row: h_div.y + 1, modifiers: KeyModifiers::NONE });
        app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: h_div.x + 4, row: h_div.y + 1, modifiers: KeyModifiers::NONE });
        let crate::layout::Node::Row { sizes, .. } = &app.ws.spaces[0].tabs[0].root else { panic!() };
        let w = |s: crate::layout::Size| match s { crate::layout::Size::Weight(v) => v, _ => 0.0 };
        assert!(w(sizes[0]) > w(sizes[1]), "dragging row divider right widens left child: {sizes:?}");

        // Drag column divider down -> p2 grows.
        app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: v_div.x + 1, row: v_div.y, modifiers: KeyModifiers::NONE });
        app.mouse(MouseEvent { kind: MouseEventKind::Drag(MouseButton::Left), column: v_div.x + 1, row: v_div.y + 2, modifiers: KeyModifiers::NONE });
        app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: v_div.x + 1, row: v_div.y + 2, modifiers: KeyModifiers::NONE });
        let crate::layout::Node::Column { sizes, .. } = app.ws.spaces[0].tabs[0].root.find("s2").unwrap() else { panic!() };
        assert!(w(sizes[0]) > w(sizes[1]), "dragging column divider down grows top child: {sizes:?}");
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
    fn a_test_app_never_writes_the_machines_clipboard() {
        // `copy_with(_, false)` is a no-op: the upload URL a test starts must
        // not land on the person's clipboard. The enabled path is not run
        // here, since it would write the real clipboard.
        let mut out = Vec::new();
        crate::keys::copy_with_to(&mut out, "http://127.0.0.1:1/tok", false);
        assert!(out.is_empty(), "the disabled path writes nothing, not even OSC 52");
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

    #[test]
    fn dragging_the_sidebar_divider_resizes_clamps_and_double_click_resets() {
        let mut app = App::new();
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws");

        let divider = app
            .hits
            .iter()
            .find(|(h, _)| *h == Hit::SidebarDivider)
            .map(|(_, r)| *r)
            .expect("the sidebar divider hit area");
        assert_eq!(divider.x, crate::app::SIDEBAR_DEFAULT_WIDTH);
        assert_eq!(divider.width, 1);

        // Hovering onto and off the divider triggers a redraw for the highlight.
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: divider.x,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: divider.x - 1,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));

        // Press on the divider and drag right -> widens the sidebar.
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: divider.x,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(app.sidebar_drag);
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 46,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.sidebar_width, 46);
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("redraws");
        let moved_divider = app
            .hits
            .iter()
            .find(|(h, _)| *h == Hit::SidebarDivider)
            .map(|(_, r)| *r)
            .expect("the moved divider");
        assert_eq!(moved_divider.x, 46, "divider follows the resized sidebar");

        // Drag left -> narrows, clamped at SIDEBAR_MIN_WIDTH.
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 20,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.sidebar_width, 20);
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 4,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.sidebar_width, crate::app::SIDEBAR_MIN_WIDTH);

        // Drag past the right edge -> clamped so divider + main(20) still fit.
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 115,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.sidebar_width, 99);

        // Release ends the drag; subsequent drags do not resize.
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 115,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(!app.sidebar_drag);
        assert!(!app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 50,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.sidebar_width, 99);

        // Double-clicking the divider snaps back to the default width.
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("redraws");
        app.last_press = None;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 99,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        app.mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 99,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 99,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.sidebar_width, crate::app::SIDEBAR_DEFAULT_WIDTH);
        assert!(!app.sidebar_drag);
    }

    #[test]
    fn sidebar_drag_respects_open_right_panel_width() {
        let mut app = App::new();
        app.panel = crate::app::Panel::Files(crate::app::FilesPanel {
            folder: "/repo".into(),
            machine: None,
            root: Vec::new(),
            open: std::collections::BTreeMap::new(),
            preview: None,
            marks: std::collections::BTreeMap::new(),
            error: None,
        });
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws");

        let divider_x = app
            .hits
            .iter()
            .find(|(h, _)| *h == Hit::SidebarDivider)
            .map(|(_, r)| r.x)
            .expect("divider");
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: divider_x,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 80,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        // 100 total - 40 panel - 20 main - 1 divider = 39 max sidebar width.
        assert_eq!(app.sidebar_width, 39);
    }

    #[test]
    fn recently_section_supports_keyboard_navigation_click_hover_and_view_tracking() {
        let mut app = App::new();
        let now = crate::app::now_ms();
        let tab1 = crate::workspace::Tab::new(
            "tb1",
            "recent1",
            crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
        );
        let tab2 = crate::workspace::Tab::new(
            "tb2",
            "recent2",
            crate::layout::Pane { id: "p2".into(), terminal: "t2".into(), size: Default::default(), name: String::new() },
        );
        let tab3 = crate::workspace::Tab::new(
            "tb3",
            "old",
            crate::layout::Pane { id: "p3".into(), terminal: "t3".into(), size: Default::default(), name: String::new() },
        );
        let mut sp = crate::workspace::Space::new("sp1", "repo", "/repo", None, tab1);
        sp.tabs.push(tab2);
        sp.tabs.push(tab3);
        app.ws.add_space(sp);
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert(
            "t1".into(),
            crate::model::Terminal {
                address: "t1".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                status_ms: now.saturating_sub(15 * 60 * 1000), // 15m ago -> Recently #1
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t2".into(),
            crate::model::Terminal {
                address: "t2".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                status_ms: now.saturating_sub(45 * 60 * 1000), // 45m ago -> Recently #2
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t3".into(),
            crate::model::Terminal {
                address: "t3".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                status_ms: now.saturating_sub(5 * 60 * 60 * 1000), // 5h ago -> Idle only
                ..Default::default()
            },
        );

        let backend = ratatui::backend::TestBackend::new(110, 36);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws");

        let expected_rows = vec![
            Hit::FoldGroup("sec-recent".into()),
            Hit::AgentRow("t1".into()),
            Hit::AgentRow("t2".into()),
            Hit::FoldGroup("sec-1".into()),
            Hit::AgentRow("t3".into()),
        ];
        assert_eq!(app.agents_rows, expected_rows);
        assert!(app.recent_expiry_ms.is_some(), "schedules wakeup for Recently -> Idle expiry");
        assert!(app.next_timeout().is_some(), "main loop wakes when Recently expires");

        // Walking ↓ through Recently and Idle reaches every row cleanly.
        app.focus = Focus::Agents;
        app.sidebar_cursor = Some(app.agents_rows[0].clone());
        let mut visited = vec![app.sidebar_cursor.clone().unwrap()];
        for _ in 0..4 {
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), None);
            visited.push(app.sidebar_cursor.clone().unwrap());
        }
        assert_eq!(visited, expected_rows);

        // Clicking t2 (second in Recently) focuses it WITHOUT reordering Recently.
        let t2_rect = app.hits.iter().find(|(h, _)| *h == Hit::AgentRow("t2".into())).unwrap().1;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: t2_rect.x + 4,
            row: t2_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.focused_address().as_deref(), Some("t2"));
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws after clicking t2");
        assert_eq!(app.agents_rows, expected_rows, "clicking a Recently agent must not reorder the list");

        // Clicking old idle agent t3 focuses it WITHOUT moving it into Recently.
        let t3_rect = app.hits.iter().find(|(h, _)| *h == Hit::AgentRow("t3".into())).unwrap().1;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: t3_rect.x + 4,
            row: t3_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.focused_address().as_deref(), Some("t3"));
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws after clicking t3");
        assert_eq!(app.agents_rows, expected_rows, "clicking an Idle agent must not reorder the list");

        // Once t2 ages past 2h, tick() signals redraw and t2 moves automatically into Idle.
        app.model.terminals.get_mut("t2").unwrap().status_ms =
            now.saturating_sub(crate::agents::RECENT_WINDOW_MS + 60_000);
        app.recent_expiry_ms = Some(now.saturating_sub(1));
        assert!(app.tick(), "expired Recently timer triggers a redraw");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("redraws after expiry");
        assert_eq!(
            app.agents_rows,
            vec![
                Hit::FoldGroup("sec-recent".into()),
                Hit::AgentRow("t1".into()),
                Hit::FoldGroup("sec-1".into()),
                Hit::AgentRow("t2".into()),
                Hit::AgentRow("t3".into()),
            ]
        );
    }

    #[test]
    fn recently_agent_dismiss_button_moves_it_to_idle() {
        let mut app = App::new();
        let now = crate::app::now_ms();
        let make_tab = |id: &str, name: &str, term: &str| {
            crate::workspace::Tab::new(
                id,
                name,
                crate::layout::Pane {
                    id: format!("p-{id}"),
                    terminal: term.into(),
                    size: Default::default(),
                    name: String::new(),
                },
            )
        };
        let mut sp = crate::workspace::Space::new("sp1", "repo", "/repo", None, make_tab("tb1", "work", "t-work"));
        sp.tabs.push(make_tab("tb2", "rec1", "t1"));
        sp.tabs.push(make_tab("tb3", "rec2", "t2"));
        sp.tabs.push(make_tab("tb4", "old", "t3"));
        app.ws.add_space(sp);
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert(
            "t-work".into(),
            crate::model::Terminal {
                address: "t-work".into(),
                agent: "claude".into(),
                state: "working".into(),
                live: true,
                status_ms: now.saturating_sub(60_000),
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t1".into(),
            crate::model::Terminal {
                address: "t1".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                status_ms: now.saturating_sub(15 * 60 * 1000),
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t1-sub".into(),
            crate::model::Terminal {
                address: "t1-sub".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                parent: Some("t1".into()),
                status_ms: now.saturating_sub(15 * 60 * 1000),
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t2".into(),
            crate::model::Terminal {
                address: "t2".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                status_ms: now.saturating_sub(45 * 60 * 1000),
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t3".into(),
            crate::model::Terminal {
                address: "t3".into(),
                agent: "claude".into(),
                state: "idle".into(),
                live: true,
                status_ms: now.saturating_sub(5 * 60 * 60 * 1000),
                ..Default::default()
            },
        );

        let backend = ratatui::backend::TestBackend::new(110, 36);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws");

        // Only top-level Recently rows (t1, t2) draw a DismissRecent × button,
        // not Working (t-work), Idle (t3), or sub-agent (t1-sub).
        let dismiss_hits: Vec<(String, ratatui::layout::Rect)> = app
            .hits
            .iter()
            .filter_map(|(h, r)| match h {
                Hit::DismissRecent(addr) => Some((addr.clone(), *r)),
                _ => None,
            })
            .collect();
        assert_eq!(dismiss_hits.len(), 2);
        assert_eq!(dismiss_hits[0].0, "t1");
        assert_eq!(dismiss_hits[1].0, "t2");
        assert_eq!(dismiss_hits[0].1.x, dismiss_hits[1].1.x, "× buttons align in one column");
        let buf = terminal.backend().buffer();
        for (_, r) in &dismiss_hits {
            let cell = &buf[(r.x, r.y)];
            assert_eq!(cell.symbol(), "×");
            assert_ne!(cell.bg, ratatui::style::Color::Reset);
        }

        // Hovering × on t2 keeps agents_hover on t2 and triggers redraw for highlight.
        let t2_x = dismiss_hits[1].1;
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: t2_x.x,
            row: t2_x.y,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.agents_hover.as_deref(), Some("t2"));

        // Clicking × on t2 moves t2 from Recently to Idle without changing focus from t-work.
        assert_eq!(app.focused_address().as_deref(), Some("t-work"));
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: t2_x.x,
            row: t2_x.y,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(app.focused_address().as_deref(), Some("t-work"), "clicking × must not switch focus");
        assert!(app.agents_hover.is_none(), "clears hover so the moved row in Idle does not keep ghost hover");

        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("redraws after dismiss");
        // Working tab tb1 sits under sp1 in the Spaces section; its agent t-work
        // also shows in the Agents panel's Working section.
        assert!(
            app.sidebar_rows.windows(2).any(|w| w == [Hit::Space("sp1".into()), Hit::SpaceTab("tb1".into())]),
            "working tab nests directly under its space: {:?}",
            app.sidebar_rows
        );
        assert_eq!(
            app.agents_rows,
            vec![
                Hit::FoldGroup("sec-recent".into()),
                Hit::AgentRow("t1".into()),
                Hit::SubRow("t1-sub".into()),
                Hit::FoldGroup("sec-2".into()),
                Hit::AgentRow("t-work".into()),
                Hit::FoldGroup("sec-1".into()),
                Hit::AgentRow("t2".into()),
                Hit::AgentRow("t3".into()),
            ]
        );
        assert!(
            !app.hits.iter().any(|(h, _)| *h == Hit::DismissRecent("t2".into())),
            "moved Idle row no longer draws ×"
        );

        // Keyboard `x` in Focus::Agents dismisses a Recently row (t1) to Idle,
        // removing the now-empty Recently section, and is a no-op on non-Recently rows.
        app.focus = Focus::Agents;
        app.sidebar_cursor = Some(Hit::AgentRow("t3".into()));
        app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), None);
        assert!(!app.recent_dismissed.contains_key("t3"));

        app.sidebar_cursor = Some(Hit::AgentRow("t1".into()));
        app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), None);
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("redraws after keyboard dismiss");
        assert_eq!(
            app.agents_rows,
            vec![
                Hit::FoldGroup("sec-2".into()),
                Hit::AgentRow("t-work".into()),
                Hit::FoldGroup("sec-1".into()),
                Hit::AgentRow("t1".into()),
                Hit::SubRow("t1-sub".into()),
                Hit::AgentRow("t2".into()),
                Hit::AgentRow("t3".into()),
            ]
        );
        assert!(!app.hits.iter().any(|(h, _)| matches!(h, Hit::DismissRecent(_))));

        // Newer activity on t2 restores it to Recently with its × button.
        app.model.terminals.get_mut("t2").unwrap().status_ms = now;
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("redraws after new activity");
        assert!(app.hits.iter().any(|(h, _)| *h == Hit::DismissRecent("t2".into())));
    }

    #[test]
    fn paste_and_ime_commits_go_to_open_prompt_or_overlay_instead_of_pane() {
        let mut app = App::new();
        let tab = crate::workspace::Tab::new(
            "tb1",
            "old",
            crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
        );
        app.ws.add_space(crate::workspace::Space::new("sp1", "repo", "/repo", None, tab));
        app.ws.active = Some("sp1".into());
        app.focus = Focus::Pane;

        // Open rename-tab prompt while Focus::Pane is active; pasted/IME text replaces selection.
        app.run_action(Action::new("tab.rename").with("id", "tb1"));
        assert!(app.prompt.is_some());
        assert!(app.key(KeyEvent::from(KeyCode::Null), Some("简历优化\n".into())));
        let prompt = app.prompt.as_ref().unwrap();
        assert_eq!(prompt.text, "简历优化");
        assert_eq!(prompt.cursor, "简历优化".len());
        assert!(!prompt.select_all);

        // Second paste appends at cursor without clearing.
        assert!(app.key(KeyEvent::from(KeyCode::Null), Some(" v2".into())));
        assert_eq!(app.prompt.as_ref().unwrap().text, "简历优化 v2");

        // Submitting renames the tab cleanly.
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), None);
        assert!(app.prompt.is_none());
        assert_eq!(app.ws.tab("tb1").unwrap().name, "简历优化 v2");

        // Palette also captures pasted/IME text instead of forwarding to the pane.
        app.palette = Some(crate::app::Palette { query: String::new(), pick: 0, commands: true, show_earlier: false });
        assert!(app.key(KeyEvent::from(KeyCode::Null), Some("rename\n".into())));
        assert_eq!(app.palette.as_ref().unwrap().query, "rename");
        app.palette = None;

        // Non-text modal (confirm) swallows paste instead of leaking to the pane.
        app.confirm("Close?", "Sure?", Action::new("app.quit"));
        assert!(!app.key(KeyEvent::from(KeyCode::Null), Some("should-not-leak".into())));
    }

    #[test]
    fn window_context_menu_offers_add_machine_without_theme_items() {
        let mut app = App::new();
        app.ssh_config = Some(std::path::PathBuf::from("/nonexistent/hctui-ssh-config"));
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws");

        assert!(!app.hits.iter().any(|(h, _)| *h == Hit::AddMachine), "sidebar footer no longer draws Add machine");

        // Right-clicking empty sidebar space opens the global Herdr menu.
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 2,
            row: 28,
            modifiers: KeyModifiers::NONE,
        }));
        let menu = app.menu.as_ref().expect("window context menu");
        let labels: Vec<&str> = menu.items.iter().map(|(l, _)| l.as_str()).collect();
        let names: Vec<&str> = menu.items.iter().map(|(_, a)| a.name.as_str()).collect();
        assert_eq!(labels, ["Settings", "Keybinds", "Reload config", "Detach", "New space", "Add machine"]);
        assert!(!names.contains(&"app.theme"), "Theme rows are omitted: {names:?}");

        // Clicking "Add machine" opens the Add a machine submenu.
        let add_idx = names.iter().position(|n| *n == "__machine.add_menu").expect("Add machine item");
        terminal.draw(|f| crate::ui::draw(f, &mut app)).expect("draws menu");
        let row = app.hits.iter().find(|(h, _)| *h == Hit::Menu(add_idx)).map(|(_, r)| *r).expect("Add machine row");
        assert!(app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: row.x + 1,
            row: row.y,
            modifiers: KeyModifiers::NONE,
        }));
        let submenu = app.menu.as_ref().expect("Add a machine submenu");
        assert_eq!(submenu.title, "Add a machine");
    }

    #[test]
    fn empty_paste_ctrl_v_and_remote_file_drop_route_puts_without_stealing_local_ctrl_v() {
        let dir = std::env::temp_dir().join(format!("hctui-keys-put-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shot.png");
        std::fs::write(&file, b"png").unwrap();

        let make_app = |address: &str, machine: Option<String>| {
            let mut app = App::new();
            let tab = crate::workspace::Tab::new(
                "tb1",
                "main",
                crate::layout::Pane {
                    id: "p1".into(),
                    terminal: address.into(),
                    size: Default::default(),
                    name: String::new(),
                },
            );
            app.ws.add_space(crate::workspace::Space::new("sp1", "repo", "/repo", machine, tab));
            app.ws.active = Some("sp1".into());
            app.focus = Focus::Pane;
            app
        };

        // 1. Empty bracketed paste (Alacritty Cmd+V with screenshot) reads clipboard image and attempts put.
        let mut local = make_app("t1", None);
        local.clipboard_image = Some(|| Some(("clipboard.png".into(), b"\x89PNG".to_vec())));
        assert!(local.key(KeyEvent::from(KeyCode::Null), Some(String::new())));
        assert_eq!(local.notice.as_deref(), Some("not connected to core"), "attempted terminal.put");

        // Empty paste with no clipboard image is a quiet no-op.
        local.notice = None;
        local.clipboard_image = Some(|| None);
        assert!(!local.key(KeyEvent::from(KeyCode::Null), Some(String::new())));
        assert!(local.notice.is_none());

        // 2. Ctrl+V on a local pane never steals Ctrl+V even when clipboard has an image.
        local.clipboard_image = Some(|| Some(("clipboard.png".into(), b"\x89PNG".to_vec())));
        local.notice = None;
        assert!(local.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL), None));
        assert!(local.notice.is_none(), "local Ctrl+V did not intercept for put: {:?}", local.notice);

        // 3. Ctrl+V on a remote pane with an image attempts terminal.put; without an image it falls back cleanly.
        let mut remote = make_app("vps/t1", Some("vps".into()));
        remote.clipboard_image = Some(|| Some(("clipboard.png".into(), b"\x89PNG".to_vec())));
        assert!(remote.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL), None));
        assert_eq!(remote.notice.as_deref(), Some("not connected to core"), "remote Ctrl+V attempted put");

        remote.notice = None;
        remote.clipboard_image = Some(|| None);
        assert!(remote.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL), None));
        assert!(remote.notice.is_none(), "remote Ctrl+V without image stays silent");

        // 4. Dropping a local file path onto a remote pane routes through put; folders are refused; plain text pastes verbatim.
        remote.notice = None;
        assert!(remote.key(KeyEvent::from(KeyCode::Null), Some(format!("{} ", file.display()))));
        assert_eq!(remote.notice.as_deref(), Some("not connected to core"), "remote file drop attempted put");

        remote.notice = None;
        assert!(remote.key(KeyEvent::from(KeyCode::Null), Some(format!("{} ", dir.display()))));
        assert!(
            remote.notice.as_deref().is_some_and(|n| n.contains("cannot upload folder")),
            "folder drop refused: {:?}",
            remote.notice
        );

        remote.notice = None;
        assert!(!remote.key(KeyEvent::from(KeyCode::Null), Some("echo hello".into())));
        assert!(remote.notice.is_none(), "plain text on remote pane is not treated as a file drop");

        // 5. Upload overlay hides on Esc while keeping the server running, and stops on `x`.
        // A test app never touches the machine's clipboard (`copy_to_clipboard`).
        let (tx, _rx) = crate::core::channel();
        local.tx = Some(tx);
        assert!(local.run_action(Action::new("terminal.upload").with("bind", "127.0.0.1")));
        assert!(local.upload.is_some() && local.upload_open);
        assert!(local.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), None));
        assert!(!local.upload_open, "Esc hides overlay");
        assert!(local.upload.is_some(), "server keeps running in background");
        local.upload_open = true;
        assert!(local.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), None));
        assert!(!local.upload_open && local.upload.is_none(), "`x` stops the upload server");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidebar_wheel_scroll_context_menus_and_space_nested_keyboard_jump_work() {
        let mut app = App::new();
        let now = crate::app::now_ms();
        let make_tab = |id: &str, name: &str, term: &str| {
            crate::workspace::Tab::new(
                id,
                name,
                crate::layout::Pane {
                    id: format!("p-{id}"),
                    terminal: term.into(),
                    size: Default::default(),
                    name: String::new(),
                },
            )
        };
        // 8 spaces, each with a working agent and a running non-agent terminal, plus 12 idle agents.
        for i in 0..8 {
            let sp_id = format!("sp{i}");
            let work_addr = format!("tw{i}");
            let cmd_addr = format!("tc{i}");
            let idle_addr = format!("ti{i}");
            let mut sp = crate::workspace::Space::new(
                &sp_id,
                &format!("proj-{i}"),
                &format!("/code/proj-{i}"),
                None,
                make_tab(&format!("tb-w-{i}"), &format!("Task {i}"), &work_addr),
            );
            sp.tabs.push(make_tab(&format!("tb-c-{i}"), "", &cmd_addr));
            sp.tabs.push(make_tab(&format!("tb-i-{i}"), &format!("Old {i}"), &idle_addr));
            app.ws.add_space(sp);
            app.model.terminals.insert(
                work_addr.clone(),
                crate::model::Terminal {
                    address: work_addr,
                    agent: "claude".into(),
                    state: "working".into(),
                    live: true,
                    status_ms: now.saturating_sub(60_000),
                    ..Default::default()
                },
            );
            app.model.terminals.insert(
                cmd_addr.clone(),
                crate::model::Terminal {
                    address: cmd_addr,
                    live: true,
                    pid: Some(100 + i as u32),
                    argv: vec!["fish".into()],
                    foreground: Some(crate::model::Foreground {
                        pid: 500 + i,
                        name: "cargo".into(),
                        argv: vec!["cargo".into(), "test".into()],
                        cwd: format!("/code/proj-{i}"),
                    }),
                    foreground_ms: now.saturating_sub(30_000),
                    ..Default::default()
                },
            );
            app.model.terminals.insert(
                idle_addr.clone(),
                crate::model::Terminal {
                    address: idle_addr,
                    agent: "codex".into(),
                    state: "idle".into(),
                    live: true,
                    status_ms: now.saturating_sub(5 * 60 * 60 * 1000),
                    ..Default::default()
                },
            );
        }
        app.ws.active = Some("sp0".into());

        let backend = ratatui::backend::TestBackend::new(110, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();

        // Wheel over Spaces scrolls spaces and disables follow; wheel over Agents scrolls agents.
        let sp_rect = app.spaces_rect.expect("spaces_rect recorded");
        let ag_rect = app.agents_rect.expect("agents_rect recorded");
        app.mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: sp_rect.x + 3,
            row: sp_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.sidebar_scroll_follow);
        assert_eq!(app.sidebar_scroll, 3);
        app.mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: ag_rect.x + 3,
            row: ag_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.agents_scroll_follow);
        assert_eq!(app.agents_scroll, 3);
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        assert!(app.sidebar_scroll > 0 && app.agents_scroll > 0);

        // Keyboard ↓ in Focus::Agents re-enables agents_scroll_follow and reaches bottom offscreen rows.
        app.focus = Focus::Agents;
        app.sidebar_cursor = app.agents_rows.last().cloned();
        app.agents_scroll = 0;
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), None);
        assert!(app.agents_scroll_follow);
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        assert!(app.agents_scroll > 0, "agents viewport scrolled down to cursor");

        // Right-clicking a nested working tab opens its Tab context menu; Enter jumps to it across spaces.
        app.sidebar_scroll = 0;
        app.sidebar_scroll_follow = false;
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let tab_rect = app.hits.iter().find(|(h, _)| *h == Hit::SpaceTab("tb-c-1".into())).unwrap().1;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: tab_rect.x + 4,
            row: tab_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        let menu = app.menu.as_ref().expect("tab menu for SpaceTab");
        assert_eq!(menu.title, "Tab");
        app.menu = None;

        // Keyboard Enter on nested SpaceTab tb-c-1 switches to sp1 and focuses tc1.
        app.focus = Focus::Sidebar;
        app.sidebar_cursor = Some(Hit::SpaceTab("tb-c-1".into()));
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), None);
        assert_eq!(app.ws.active.as_deref(), Some("sp1"));
        assert_eq!(app.focused_address().as_deref(), Some("tc1"));
        assert_eq!(app.focus, Focus::Pane);

        // Clicking a space near the bottom of a scrolled list folds it without accidentally
        // reordering spaces when the redraw shifts rows beneath the stationary cursor before Up.
        let order_before: Vec<String> = app.ws.spaces.iter().map(|s| s.id.clone()).collect();
        app.sidebar_scroll_follow = false;
        app.sidebar_scroll = 99;
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let sp7_rect = app.hits.iter().find(|(h, _)| *h == Hit::Space("sp7".into())).unwrap().1;
        app.hover = Some((sp7_rect.x + 4, sp7_rect.y));
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sp7_rect.x + 4,
            row: sp7_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.folded_spaces.contains("sp7"));
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        app.mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: sp7_rect.x + 4,
            row: sp7_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        let order_after: Vec<String> = app.ws.spaces.iter().map(|s| s.id.clone()).collect();
        assert_eq!(order_after, order_before, "plain click to fold must not reorder spaces");
    }

    #[test]
    fn agent_tab_and_pane_menus_plus_sidebar_g_shortcut_edit_goal_note() {
        let mut app = App::new();
        let mk_tab = |id: &str, term: &str| {
            crate::workspace::Tab::new(
                id,
                "",
                crate::layout::Pane { id: format!("p-{id}"), terminal: term.into(), size: Default::default(), name: String::new() },
            )
        };
        let mut sp = crate::workspace::Space::new("sp1", "hctui", "/repo", None, mk_tab("tb1", "t-work"));
        sp.tabs.push(mk_tab("tb2", "t-done"));
        app.ws.add_space(sp);
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert(
            "t-work".into(),
            crate::model::Terminal { address: "t-work".into(), agent: "claude".into(), state: "working".into(), live: true, ..Default::default() },
        );
        app.model.terminals.insert(
            "t-done".into(),
            crate::model::Terminal { address: "t-done".into(), agent: "codex".into(), state: "done".into(), live: true, ..Default::default() },
        );

        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 28)).unwrap();
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();

        // 1. Right-click Done agent row -> menu offers "Set note / goal" wired to `terminal.goal`.
        let done_rect = app.hits.iter().find(|(h, _)| *h == Hit::AgentRow("t-done".into())).unwrap().1;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: done_rect.x + 4,
            row: done_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        let menu = app.menu.as_ref().expect("agent context menu");
        let idx = menu.items.iter().position(|(l, _)| l == "Set note / goal").expect("Set note / goal item");
        assert_eq!(menu.items[idx].1.name, "terminal.goal");
        assert_eq!(menu.items[idx].1.str("terminal"), Some("t-done"));
        // Activate via Enter after moving pick -> opens pre-filled prompt, submitting updates goal.
        app.menu.as_mut().unwrap().pick = idx;
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().map(|p| &p.kind), Some(&Ask::Goal { address: "t-done".into() }));
        app.prompt.as_mut().unwrap().text = "修复内存泄漏".into();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), None);
        assert_eq!(app.model.terminals["t-done"].goal(), Some("修复内存泄漏"));

        // 2. Right-click working SpaceTab -> menu offers "Set note / goal".
        terminal.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let tab_rect = app.hits.iter().find(|(h, _)| *h == Hit::SpaceTab("tb1".into())).unwrap().1;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: tab_rect.x + 4,
            row: tab_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.menu.as_ref().unwrap().items.iter().any(|(l, a)| l == "Set note / goal" && a.str("terminal") == Some("t-work")));
        app.menu = None;

        // 3. Right-click pane header -> menu offers "Set note / goal".
        let hdr_rect = app.hits.iter().find(|(h, _)| *h == Hit::PaneHeader("p-tb1".into())).unwrap().1;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: hdr_rect.x + 4,
            row: hdr_rect.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.menu.as_ref().unwrap().items.iter().any(|(l, a)| l == "Set note / goal" && a.str("terminal") == Some("t-work")));
        app.menu = None;

        // 4. Pressing 'g' in Focus::Agents opens the goal prompt for the selected agent;
        //    pressing 'g' on a SpaceTab in Focus::Sidebar opens it for that working tab's terminal.
        app.focus = Focus::Agents;
        app.sidebar_cursor = Some(Hit::AgentRow("t-done".into()));
        app.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().map(|p| p.text.as_str()), Some("修复内存泄漏"));
        app.prompt = None;

        app.focus = Focus::Sidebar;
        app.sidebar_cursor = Some(Hit::SpaceTab("tb1".into()));
        app.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().map(|p| &p.kind), Some(&Ask::Goal { address: "t-work".into() }));
        app.prompt = None;
    }
}
