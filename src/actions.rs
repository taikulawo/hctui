//! What each command does. Keys, clicks, the palette and dialogs all end here,
//! so the rules live in one place and read as the desktop app's command list
//! does. The calls that reach the core are the only IO.

use serde_json::{Value, json};

use crate::app::{App, Ask, Focus, Pending, Place, Prompt, Rename};
use crate::command::Action;
use crate::layout::Axis;
use crate::model::machine_of;
use crate::workspace::{Tab, axis_of, qualify};

impl App {
    /// Carries out one action. Errors are reported in the status line, as the
    /// app's toasts report them; nothing is guessed about the core's answer.
    pub fn run_action(&mut self, action: Action) -> bool {
        let before = self.theme.clone();
        match self.dispatch(&action) {
            Ok(changed) => {
                // A theme change is the screen's too: the terminals draw on its
                // colors from the next frame on.
                if self.theme != before {
                    self.apply_terminal_colors();
                }
                changed
            }
            Err(why) => {
                self.notice = Some(why);
                true
            }
        }
    }

    fn dispatch(&mut self, action: &Action) -> Result<bool, String> {
        match action.name.as_str() {
            // ---- spaces ------------------------------------------------
            "space.new" => {
                let machine = action.str("machine").map(str::to_owned);
                let name = action.str("name").unwrap_or_default().to_string();
                let tab = action.str("tab").unwrap_or_default().to_string();
                let folder = action.str("folder").unwrap_or_default().to_string();
                // Given where it starts, it starts; without one, a person is
                // asked for the folder, as the app's dialogs ask.
                if folder.is_empty() && action.argv().is_empty() && action.str("task").is_none() {
                    self.ask(Ask::NewSpace(machine), action.clone());
                    return Ok(true);
                }
                let focus = action.bool("focus").unwrap_or(true);
                let place = Place::NewSpace { name, tab, folder: folder.clone(), machine: machine.clone(), focus };
                self.spawn_terminal(action.argv_task(), None, folder, machine, place)
            }
            "space.reopen" => {
                // A closed space's folder, opened again as a new space.
                let folder = match action.str("folder") {
                    Some(folder) => folder.to_string(),
                    None => {
                        let Some((_, folder, _)) = self.recent_spaces.first().cloned() else {
                            return Err("no closed space to reopen".into());
                        };
                        folder
                    }
                };
                let machine = action
                    .str("machine")
                    .map(str::to_owned)
                    .or_else(|| self.recent_spaces.first().and_then(|(_, _, m)| m.clone()));
                let place = Place::NewSpace {
                    name: String::new(),
                    tab: String::new(),
                    folder: folder.clone(),
                    machine: machine.clone(),
                    focus: true,
                };
                self.spawn_terminal(Vec::new(), None, folder, machine, place)
            }
            "space.close" => {
                let id = self.target_space(action.str("id"))?;
                if action.bool("confirmed") != Some(true) {
                    let label = self.ws.space_by_id(&id).map(|s| s.label()).unwrap_or_default();
                    self.confirm(
                        &format!("Close the space {label}?"),
                        "Every terminal in it ends. They keep running in the core only until then.",
                        Action::new("space.close").with("id", id).with("confirmed", true),
                    );
                    return Ok(true);
                }
                self.close_space(&id)
            }
            "space.rename" => match action.args.get("name").and_then(Value::as_str) {
                Some(name) => {
                    let id = self.target_space(action.str("id"))?;
                    self.rename_space(&id, name)
                }
                None => {
                    let id = self.target_space(action.str("id"))?;
                    let current = self.ws.space_by_id(&id).map(|s| s.label()).unwrap_or_default();
                    self.open_prompt(
                        "Rename space",
                        &current,
                        "The name it keeps; empty goes back to its folder's",
                        Ask::Rename(Rename::Space(id)),
                    );
                    Ok(true)
                }
            },
            "space.select" => {
                let id = match action.num("index") {
                    Some(n) => self.ws.spaces.get((n.max(1) as usize) - 1).map(|s| s.id.clone()),
                    None => action.str("id").map(str::to_owned).or_else(|| self.ws.active.clone()),
                };
                let Some(id) = id else { return Err("no such space".into()) };
                self.switch_space(id);
                Ok(true)
            }
            "space.next" => self.step_space(1),
            "space.prev" => self.step_space(-1),
            "space.move" => {
                let id = self.target_space(action.str("id"))?;
                let index = action.num("index").ok_or("space.move needs index")?;
                let from = self.ws.spaces.iter().position(|s| s.id == id).ok_or("no such space")?;
                let machine = self.ws.spaces[from].machine.clone();
                let first = self.ws.spaces.iter().position(|s| s.machine == machine).unwrap_or(0);
                let last = self.ws.spaces.iter().rposition(|s| s.machine == machine).unwrap_or(from);
                let to = (first + (index.max(1) as usize) - 1).min(last);
                let space = self.ws.spaces.remove(from);
                self.ws.spaces.insert(to, space);
                self.save_document(machine);
                Ok(true)
            }

            // ---- tabs --------------------------------------------------
            "tab.new" => {
                let space = match action.str("space") {
                    Some(s) => self.target_space(Some(s))?,
                    None => self.target_space(None)?,
                };
                let name = action.str("name").unwrap_or_default().to_string();
                // With a program (or a folder, or a first message) it starts
                // it; otherwise it asks what to run, as the app's dialogs do.
                // An explicit empty `argv` (the new-tab menu's Terminal row)
                // starts the machine's shell without asking.
                let folder = action.str("folder").map(str::to_owned).unwrap_or_default();
                let shell = action.args.contains_key("argv");
                if !shell && action.argv().is_empty() && folder.is_empty() && action.str("task").is_none() {
                    self.ask(Ask::NewTab, Action::new("__tab.new").with("space", space).with("name", name));
                    return Ok(true);
                }
                let machine = self.ws.space_by_id(&space).and_then(|s| s.machine.clone());
                let focus = action.bool("focus").unwrap_or(true);
                self.spawn_terminal(action.argv_task(), None, folder, machine, Place::NewTab { space, name, focus })
            }
            "tab.close" => {
                let id = self.target_tab(action.str("id"))?;
                if action.bool("confirmed") != Some(true) {
                    let label = self
                        .ws
                        .space_of_tab(&id)
                        .and_then(|s| s.tabs.iter().find(|t| t.id == id).map(|t| t.label(s)))
                        .unwrap_or_default();
                    self.confirm(
                        &format!("Close the tab {label}?"),
                        "Every terminal in it ends.",
                        Action::new("tab.close").with("id", id).with("confirmed", true),
                    );
                    return Ok(true);
                }
                self.close_tab(&id)
            }
            "tab.rename" => match action.args.get("name").and_then(Value::as_str) {
                Some(name) => {
                    let id = self.target_tab(action.str("id"))?;
                    self.rename_tab(&id, name)
                }
                None => {
                    let id = self.target_tab(action.str("id"))?;
                    let current = self.ws.tab(&id).map(|t| t.name.clone()).unwrap_or_default();
                    self.open_prompt(
                        "Rename tab",
                        &current,
                        "The name it keeps; empty goes back to its number",
                        Ask::Rename(Rename::Tab(id)),
                    );
                    Ok(true)
                }
            },
            "tab.select" => {
                let id = match action.num("index") {
                    Some(n) => {
                        // By position among the tabs the lists show: settled
                        // ones are put away.
                        let space = self.space().ok_or("no space shown")?;
                        space
                            .tabs
                            .iter()
                            .filter(|t| t.settled.is_none())
                            .nth((n.max(1) as usize) - 1)
                            .map(|t| t.id.clone())
                    }
                    None => action.str("id").map(str::to_owned).or_else(|| self.tab().map(|t| t.id.clone())),
                };
                let Some(id) = id else { return Err("no such tab".into()) };
                self.ws.select_tab(&id);
                self.open_focused();
                Ok(true)
            }
            "tab.next" => self.step_tab(1),
            "tab.prev" => self.step_tab(-1),
            "tab.move" => {
                let id = self.target_tab(action.str("id"))?;
                let step = action.num("by");
                let index = action.num("index");
                let (space_id, from, count) = {
                    let space = self.ws.space_of_tab(&id).ok_or("no such tab")?;
                    let from = space.tabs.iter().position(|t| t.id == id).ok_or("no such tab")?;
                    (space.id.clone(), from, space.tabs.len())
                };
                let to = match (step, index) {
                    (Some(by), _) => ((from as i64 + by).rem_euclid(count as i64)) as usize,
                    (None, Some(n)) => ((n.max(1) as usize) - 1).min(count.saturating_sub(1)),
                    _ => return Err("tab.move needs index or by".into()),
                };
                let space = self.ws.space_by_id_mut(&space_id).expect("just found");
                let tab = space.tabs.remove(from);
                space.tabs.insert(to, tab);
                self.save_document(self.ws.space_by_id(&space_id).and_then(|s| s.machine.clone()));
                Ok(true)
            }
            "tab.settle" => {
                let id = self.target_tab(action.str("id"))?;
                self.ws.settle(&id, crate::app::now_ms());
                self.save_document(self.ws.space_of_tab(&id).and_then(|s| s.machine.clone()));
                self.open_focused();
                Ok(true)
            }
            "tab.unsettle" => {
                let id = self.target_tab(action.str("id"))?;
                self.ws.unsettle(&id);
                Ok(true)
            }

            // ---- panes -------------------------------------------------
            "pane.split" => {
                let direction = action.str("direction").ok_or("pane.split needs a direction")?;
                let axis = axis_of(direction).ok_or("direction must be right or down")?;
                let pane = self.target_pane(action.str("pane"))?;
                // A split with neither a program nor a line asks what to run,
                // as the app's dialogs do.
                if action.argv().is_empty() && action.str("line").is_none() {
                    self.ask(Ask::Split(axis), action.clone());
                    return Ok(true);
                }
                let space = self.ws.space_of_pane(&pane).ok_or("no such pane")?;
                let machine = space.machine.clone();
                let folder = action.str("folder").map(str::to_owned).unwrap_or_default();
                let line = action.str("line").map(str::to_owned);
                self.spawn_terminal(action.argv(), line, folder, machine, Place::Split { pane, axis })
            }
            "pane.close" => {
                let pane = self.target_pane(action.str("pane"))?;
                self.close_pane(&pane)
            }
            "panel.files" => {
                self.open_files();
                Ok(true)
            }
            "panel.changes" => {
                self.open_changes();
                Ok(true)
            }
            "panel.close" => {
                self.panel = crate::app::Panel::None;
                Ok(true)
            }
            "panel.commit" => {
                let crate::app::Panel::Changes(panel) = &self.panel else {
                    return Err("open the Changes panel first".into());
                };
                if panel.changes.is_empty() {
                    return Err("nothing to commit".into());
                }
                let (folder, machine) = (panel.folder.clone(), panel.machine.clone());
                match action.str("message") {
                    Some(message) => self.commit(&folder, machine, message),
                    None => {
                        self.open_prompt("Commit", "", "A message for the commit", Ask::Commit { folder, machine });
                        Ok(true)
                    }
                }
            }
            "panel.refresh" => {
                match self.panel.clone() {
                    crate::app::Panel::Files(_) => self.refresh_files(),
                    crate::app::Panel::Changes(_) => self.refresh_changes(),
                    crate::app::Panel::None => {}
                }
                Ok(true)
            }
            "overlay.close" => {
                self.prompt = None;
                self.menu = None;
                self.palette = None;
                self.confirm = None;
                self.upload_open = false;
                Ok(true)
            }
            "app.reset" => {
                // Back to the default screen: the sidebar, the agents list,
                // the theme, and no overlay.
                self.sidebar_open = true;
                self.agents_open = true;
                self.sidebar_width = crate::app::SIDEBAR_DEFAULT_WIDTH;
                self.sidebar_drag = false;
                self.theme = "graphite".into();
                self.folded.clear();
                self.prompt = None;
                self.palette = None;
                self.menu = None;
                self.confirm = None;
                self.upload_open = false;
                self.upload = None;
                Ok(true)
            }
            "pane.focus" => {
                if let Some(terminal) = action.str("terminal") {
                    self.ws.focus_address(terminal);
                    self.attach(terminal);
                } else if let Some(pane) = action.str("pane") {
                    self.focus_pane(pane)?;
                }
                self.focus = Focus::Pane;
                Ok(true)
            }
            "pane.go" => {
                let direction = action.str("direction").ok_or("pane.go needs a direction")?;
                self.go(direction)
            }
            "pane.zoom" => {
                let pane = match action.str("pane") {
                    Some(p) => p.to_string(),
                    None => self.ws.focused().map(|p| p.id.clone()).ok_or("no pane to zoom")?,
                };
                let tab = self
                    .ws
                    .spaces
                    .iter_mut()
                    .find_map(|s| s.tabs.iter_mut().find(|t| t.root.get_pane(&pane).is_some()));
                let Some(tab) = tab else { return Err("no such pane".into()) };
                tab.zoomed = if tab.zoomed.as_deref() == Some(&pane) { None } else { Some(pane.clone()) };
                tab.focused = Some(pane);
                Ok(true)
            }
            "pane.rename" => {
                let pane = self.target_pane(action.str("pane"))?;
                match action.args.get("name").and_then(Value::as_str) {
                    Some(name) => self.rename_pane(&pane, name),
                    None => {
                        let current = self.ws.pane_of_id(&pane).map(|p| p.name.clone()).unwrap_or_default();
                        self.open_prompt(
                            "Rename pane",
                            &current,
                            "The name it keeps; empty makes it unnamed",
                            Ask::Rename(Rename::Pane(pane)),
                        );
                        Ok(true)
                    }
                }
            }
            "pane.resize" => {
                let direction = action.str("direction").ok_or("pane.resize needs a direction")?;
                let pane = self.target_pane(action.str("pane"))?;
                let sign = match direction {
                    "left" | "up" => -1.0,
                    "right" | "down" => 1.0,
                    _ => return Err("direction must be left, right, up or down".into()),
                };
                let axis = axis_of(direction).ok_or("bad direction")?;
                let tab = self
                    .ws
                    .spaces
                    .iter_mut()
                    .find_map(|s| s.tabs.iter_mut().find(|t| t.root.get_pane(&pane).is_some()));
                let Some(tab) = tab else { return Err("no such pane".into()) };
                let moved = tab.root.resize(&pane, axis, sign);
                if moved {
                    self.save_document(self.ws.space_of_pane(&pane).and_then(|s| s.machine.clone()));
                }
                Ok(moved)
            }
            "pane.swap" => {
                let pane = self.target_pane(action.str("pane"))?;
                if let Some(target) = action.str("target") {
                    let tab = self
                        .ws
                        .spaces
                        .iter_mut()
                        .find_map(|s| s.tabs.iter_mut().find(|t| t.root.get_pane(&pane).is_some()));
                    let Some(tab) = tab else { return Err("no such pane".into()) };
                    tab.root.swap(&pane, target);
                    self.save_document(self.ws.space_of_pane(&pane).and_then(|s| s.machine.clone()));
                    return Ok(true);
                }
                let direction = action.str("direction").ok_or("pane.swap needs direction or target")?;
                let target = {
                    let tab =
                        self.ws.spaces.iter().find_map(|s| s.tabs.iter().find(|t| t.root.get_pane(&pane).is_some()));
                    tab.and_then(|t| t.root.neighbor(&pane, direction)).map(|p| p.id.clone())
                };
                let Some(target) = target else { return Ok(false) };
                let tab = self
                    .ws
                    .spaces
                    .iter_mut()
                    .find_map(|s| s.tabs.iter_mut().find(|t| t.root.get_pane(&pane).is_some()));
                if let Some(tab) = tab {
                    tab.root.swap(&pane, &target);
                    self.save_document(self.ws.space_of_pane(&pane).and_then(|s| s.machine.clone()));
                }
                Ok(true)
            }

            // ---- terminals ---------------------------------------------
            "terminal.open" => {
                let place = action.str("place").unwrap_or("tab");
                let folder = action.str("folder").unwrap_or_default().to_string();
                let machine = self.space().and_then(|s| s.machine.clone());
                match place {
                    "right" | "down" => {
                        let pane = self.ws.focused().map(|p| p.id.clone()).ok_or("no pane to split")?;
                        let axis = axis_of(place).ok_or("bad place")?;
                        self.spawn_terminal(action.argv(), None, folder, machine, Place::Split { pane, axis })
                    }
                    _ => {
                        let space = self.target_space(None)?;
                        self.spawn_terminal(
                            action.argv(),
                            None,
                            folder,
                            machine,
                            Place::NewTab {
                                space,
                                name: action.str("name").unwrap_or_default().to_string(),
                                focus: true,
                            },
                        )
                    }
                }
            }
            "terminal.kill" => {
                let address = action.str("terminal").ok_or("terminal.kill needs a terminal")?.to_string();
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Kill { address: address.clone() });
                self.core().call(tag, "terminal.kill", json!({"terminal": address}));
                Ok(true)
            }
            "terminal.keep" => {
                let address = action.str("terminal").ok_or("terminal.keep needs a terminal")?.to_string();
                self.peek = None;
                self.attach(&address);
                // Beside the focused pane when asked (and the machine matches),
                // else in a new tab, as the app's keep does.
                let machine = machine_of(&address).map(str::to_owned);
                let beside = match action.str("place") {
                    Some(direction @ ("right" | "down")) => axis_of(direction).and_then(|axis| {
                        let pane = self.ws.focused()?.id.clone();
                        let on = self.ws.space_of_pane(&pane)?.machine.clone();
                        (on == machine).then_some((pane, axis))
                    }),
                    _ => None,
                };
                if let Some((pane, axis)) = beside {
                    self.place_new(&address, &Place::Split { pane, axis });
                } else {
                    // The nearest ancestor's space when it is on the terminal's
                    // machine, else the shown space there, else the first.
                    let mut ancestor = self.model.terminals.get(&address).and_then(|t| t.parent.clone());
                    let mut space = None;
                    while let Some(parent) = ancestor {
                        if let Some(found) = self.ws.space_of_address(&parent)
                            && found.machine == machine
                        {
                            space = Some(found.id.clone());
                            break;
                        }
                        ancestor = self.model.terminals.get(&parent).and_then(|t| t.parent.clone());
                    }
                    if space.is_none()
                        && let Some(shown) = self.ws.space()
                        && shown.machine == machine
                    {
                        space = Some(shown.id.clone());
                    }
                    let space =
                        space.or_else(|| self.ws.spaces.iter().find(|s| s.machine == machine).map(|s| s.id.clone()));
                    self.place_new(&address, &Place::Keep { space });
                }
                self.ws.focus_address(&address);
                Ok(true)
            }
            "terminal.park" => {
                let address = action.str("terminal").ok_or("terminal.park needs a terminal")?.to_string();
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Label { address: address.clone() });
                self.core().call(
                    tag,
                    "terminal.label",
                    json!({"terminal": address, "labels": {"herdr.space": "", "herdr.tab": ""}}),
                );
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Other);
                self.core().call(tag, "terminal.keep", json!({"terminal": address, "keep": false}));
                // Its pane goes, but the program keeps running.
                if let Some(pane) = self.ws.pane_of(&address).map(|p| p.id.clone()) {
                    let machine = self.ws.space_of_pane(&pane).and_then(|s| s.machine.clone());
                    self.ws.remove_pane(&pane);
                    self.save_document(machine);
                }
                Ok(true)
            }
            "terminal.right_click" => {
                let address = action.str("terminal").ok_or("terminal.right_click needs a terminal")?.to_string();
                let to = action.str("to").ok_or("terminal.right_click needs to")?;
                if !matches!(to, "program" | "menu") {
                    return Err("to must be program or menu".into());
                }
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Label { address: address.clone() });
                self.core().call(
                    tag,
                    "terminal.label",
                    json!({"terminal": address, "labels": {"herdr.right-click": to}}),
                );
                Ok(true)
            }
            "terminal.show" => {
                // Show a terminal in the focused pane for now: the pane's
                // terminal changes, its place doesn't. With no terminal, the
                // pane goes back to its own.
                let pane = match action.str("pane") {
                    Some(p) => p.to_string(),
                    None => self.ws.focused().map(|p| p.id.clone()).ok_or("no pane")?,
                };
                let own = self
                    .ws
                    .spaces
                    .iter()
                    .flat_map(|s| s.tabs.iter())
                    .find_map(|t| t.root.get_pane(&pane))
                    .map(|p| p.terminal.clone());
                let address = match action.str("terminal") {
                    Some(address) => {
                        // Remember what the pane showed, the first time it is swapped.
                        if let Some(own) = own.clone()
                            && !own.is_empty()
                        {
                            self.showing.entry(pane.clone()).or_insert(own);
                        }
                        address.to_string()
                    }
                    None => self.showing.remove(&pane).unwrap_or_default(),
                };
                let machine = self.ws.space_of_pane(&pane).and_then(|s| s.machine.clone());
                if let Some(p) =
                    self.ws.spaces.iter_mut().find_map(|s| s.tabs.iter_mut().find_map(|t| t.root.get_pane_mut(&pane)))
                {
                    p.terminal = address.clone();
                }
                if !address.is_empty() {
                    self.attach(&address);
                }
                self.save_document(machine);
                Ok(true)
            }
            "terminal.peek" => {
                let address = action.str("terminal").ok_or("terminal.peek needs a terminal")?.to_string();
                self.attach(&address);
                self.peek = Some(crate::app::Peek { address });
                self.focus = Focus::Pane;
                Ok(true)
            }
            "terminal.scroll" => {
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                let Some(view) = self.views.get_mut(&address) else { return Ok(false) };
                let rows = view.size.1 as f64;
                // Negative goes up toward history, positive down toward the
                // live screen; `to` jumps to either end.
                if let Some(to) = action.str("to") {
                    match to {
                        "top" => view.scroll_to_top(),
                        "bottom" => view.scroll_to_bottom(),
                        other => return Err(format!("to must be top or bottom, not {other}")),
                    }
                    return Ok(true);
                }
                let delta = if let Some(lines) = action.num("lines") {
                    lines
                } else if let Some(pages) = action.args.get("pages").and_then(Value::as_f64) {
                    (pages * rows) as i64
                } else {
                    return Err("terminal.scroll needs lines, pages or to".into());
                };
                view.scroll(delta);
                Ok(true)
            }
            "terminal.select_all" => {
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                let Some(view) = self.views.get_mut(&address) else { return Ok(false) };
                if let Some(range) = view.screen.select_all() {
                    self.selection = Some(range);
                }
                Ok(true)
            }
            "terminal.select" => {
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                let Some(view) = self.views.get_mut(&address) else { return Ok(false) };
                // `at` is a cell (rows from the live screen's top) or the
                // cursor; `to` is where the moving end goes.
                let cell = |v: &Value| -> Option<(i32, u16)> {
                    let o = v.as_object()?;
                    Some((o.get("row").and_then(Value::as_i64)? as i32, o.get("col").and_then(Value::as_u64)? as u16))
                };
                let anchor = action.args.get("at").and_then(cell).unwrap_or_else(|| view.screen.cursor_grid());
                let end = action.args.get("to").and_then(cell).unwrap_or(anchor);
                let mode = action.str("mode").unwrap_or("cell").to_string();
                let drawn = view.screen.select_grid_mode(anchor, end, &mode);
                self.selection_grid = Some((anchor, end));
                self.selection_mode = mode;
                self.selection = drawn;
                Ok(true)
            }
            "terminal.clear_selection" => {
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                if let Some(view) = self.views.get_mut(&address) {
                    view.select(None);
                }
                self.selection = None;
                self.selection_grid = None;
                self.selection_mode = "cell".to_string();
                Ok(true)
            }
            "terminal.adjust_selection" => {
                let direction = action.str("direction").ok_or("terminal.adjust_selection needs direction")?;
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                let Some((anchor, end)) = self.selection_grid else { return Err("no selection to adjust".into()) };
                let rows = self.views.get(&address).map(|v| v.size.1 as i32).unwrap_or(10);
                let cols = self.views.get(&address).map(|v| v.size.0).unwrap_or(80);
                let mut end = end;
                match direction {
                    "left" => end.1 = end.1.saturating_sub(1),
                    "right" => end.1 = end.1.saturating_add(1),
                    "up" => end.0 -= 1,
                    "down" => end.0 += 1,
                    "page_up" => end.0 -= rows,
                    "page_down" => end.0 += rows,
                    "home" => end.1 = 0,
                    "line_start" => end.1 = 0,
                    "line_end" | "end" => end.1 = cols.saturating_sub(1),
                    other => return Err(format!("no direction {other}")),
                }
                let Some(view) = self.views.get_mut(&address) else { return Ok(false) };
                view.scroll_to_line(end.0);
                let drawn = view.screen.select_grid_mode(anchor, end, &self.selection_mode);
                self.selection = drawn;
                self.selection_grid = Some((anchor, end));
                Ok(true)
            }
            "terminal.copy" => self.copy_selection(),
            "terminal.paste" => {
                self.paste_clipboard();
                Ok(true)
            }
            "terminal.paste_image" => {
                self.paste_clipboard_image();
                Ok(true)
            }
            "terminal.put" => {
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                match action.str("path").map(str::trim).filter(|p| !p.is_empty()) {
                    Some(path) => {
                        self.put_local_file(&address, path)?;
                        Ok(true)
                    }
                    None => {
                        let hint = format!("Local file path to send to {address} (max 8 MB)");
                        self.open_prompt("Send file", "", &hint, Ask::PutFile { address });
                        Ok(true)
                    }
                }
            }
            "terminal.upload" => {
                if action.bool("stop") == Some(true) {
                    self.upload = None;
                    self.upload_open = false;
                    self.set_notice("upload server stopped");
                    return Ok(true);
                }
                if let Some(server) = &self.upload {
                    crate::keys::copy_with(&server.url, self.copy_to_clipboard);
                    self.upload_open = true;
                    self.set_notice("upload URL copied");
                    return Ok(true);
                }
                let tx = self.tx.clone().ok_or("not connected to core")?;
                let bind = action
                    .str("bind")
                    .map(str::to_owned)
                    .or_else(|| self.upload_config.bind.clone())
                    .unwrap_or_else(|| "0.0.0.0".into());
                let port = action
                    .num("port")
                    .and_then(|n| u16::try_from(n).ok())
                    .or(self.upload_config.port)
                    .unwrap_or(0);
                let server = crate::put::UploadServer::start(
                    tx,
                    &bind,
                    port,
                    self.upload_config.host.as_deref(),
                    self.upload_config.token.as_deref(),
                )?;
                crate::keys::copy_with(&server.url, self.copy_to_clipboard);
                self.upload = Some(server);
                self.upload_open = true;
                Ok(true)
            }
            "terminal.search" => {
                let address = self.focused_address().ok_or("no terminal to search")?;
                self.find = Some((address, crate::app::Find { query: String::new(), matches: Vec::new(), at: 0 }));
                self.focus = Focus::Pane;
                Ok(true)
            }
            "terminal.send_key" => {
                let keys = action.str("keys").ok_or("terminal.send_key needs keys")?.to_string();
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                self.send_key(&address, &keys)?;
                Ok(true)
            }
            "terminal.pin" => {
                let address = action.str("terminal").ok_or("terminal.pin needs a terminal")?.to_string();
                let pinned = action.bool("pinned").unwrap_or(true);
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Label { address: address.clone() });
                let value = if pinned { "1".to_string() } else { String::new() };
                self.core().call(
                    tag,
                    "terminal.label",
                    json!({"terminal": address, "labels": {"herdr.pinned": value}}),
                );
                Ok(true)
            }
            "terminal.goal" => {
                let address = action
                    .str("terminal")
                    .map(str::to_owned)
                    .or_else(|| self.focused_address())
                    .ok_or("no terminal")?;
                match action.args.get("goal").and_then(Value::as_str) {
                    Some(goal) => self.set_terminal_goal(&address, goal),
                    None => {
                        let current = self
                            .model
                            .terminals
                            .get(&address)
                            .and_then(|t| t.goal())
                            .unwrap_or_default()
                            .to_string();
                        self.open_prompt(
                            "Set note / goal",
                            &current,
                            "Short task note synced across clients; empty clears it",
                            Ask::Goal { address },
                        );
                        Ok(true)
                    }
                }
            }

            // ---- agents ------------------------------------------------
            "agent.next" => self.step_agent(1),
            "agent.prev" => self.step_agent(-1),
            "agent.select" => {
                let index = action.num("index").ok_or("agent.select needs index")?;
                let agents: Vec<String> = self.agent_order();
                let Some(address) = agents.get((index.max(1) as usize) - 1).cloned() else {
                    return Err("no agent at that position".into());
                };
                self.show_agent(&address);
                Ok(true)
            }
            "agent.focus" => {
                let address = action.str("terminal").ok_or("agent.focus needs a terminal")?.to_string();
                self.show_agent(&address);
                Ok(true)
            }

            // ---- machines ----------------------------------------------
            "worktree.new" => {
                let (folder, machine) = match action.str("folder") {
                    Some(f) => (
                        f.to_string(),
                        action.str("machine").map(str::to_owned).or_else(|| self.space().and_then(|s| s.machine.clone())),
                    ),
                    None => match self.focused_folder() {
                        (Some(f), m) => (f, m),
                        _ => return Err("no folder to make a worktree of".into()),
                    },
                };
                match action.str("branch") {
                    Some(branch) => self.start_worktree(&folder, machine, branch),
                    None => {
                        self.open_prompt(
                            "New worktree",
                            "",
                            "A branch: a new one starts from HEAD, an existing one is checked out",
                            Ask::WorktreeNew { folder, machine },
                        );
                        Ok(true)
                    }
                }
            }
            "worktree.open" => {
                let (folder, machine) = match action.str("folder") {
                    Some(f) => (
                        f.to_string(),
                        action.str("machine").map(str::to_owned).or_else(|| self.space().and_then(|s| s.machine.clone())),
                    ),
                    None => match self.focused_folder() {
                        (Some(f), m) => (f, m),
                        _ => return Err("no folder to list worktrees of".into()),
                    },
                };
                self.list_worktrees(folder, machine);
                Ok(true)
            }
            "worktree.remove" => {
                let id = self.target_space(action.str("space"))?;
                let folder = self.ws.space_by_id(&id).map(|s| s.folder.clone()).unwrap_or_default();
                let machine = self.ws.space_by_id(&id).and_then(|s| s.machine.clone());
                if action.bool("confirmed") != Some(true) {
                    self.confirm(
                        &format!("Remove the worktree {}?", crate::model::folder_name(&folder)),
                        "Its space closes and the folder is deleted; the branch stays.",
                        Action::new("worktree.remove").with("space", id).with("confirmed", true),
                    );
                    return Ok(true);
                }
                self.remove_worktree(&folder, machine, &id);
                Ok(true)
            }
            "machine.add" => {
                let target = action.str("target").ok_or("machine.add needs a target")?.to_string();
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Machine);
                let mut params = json!({"target": target});
                if let Some(name) = action.str("name") {
                    params["name"] = json!(name);
                }
                if let Some(session) = action.str("session") {
                    params["session"] = json!(session);
                }
                self.core().call(tag, "machine.add", params);
                Ok(true)
            }
            "__machine.add_menu" => {
                self.open_add_machine_menu();
                Ok(true)
            }
            "__machine.ask" => {
                // The machine-add menu's "type a target" row.
                self.ask(Ask::Machine, Action::new("machine.add"));
                Ok(true)
            }
            "__machine.mosh_menu" => {
                self.open_mosh_menu();
                Ok(true)
            }
            "__machine.mosh_ask" => {
                self.ask(Ask::Mosh, Action::new("machine.mosh"));
                Ok(true)
            }
            "machine.mosh" => self.start_mosh(action),
            "machine.connect" => {
                let machine = action.str("machine").ok_or("machine.connect needs a machine")?.to_string();
                let tag = self.core().new_tag();
                // The answer is the machine's line now; its terminals and
                // document are read after it, so a dial that failed says why.
                self.pending.insert(tag, Pending::Connect { machine: machine.clone() });
                self.core().call(tag, "machine.connect", json!({"machine": machine}));
                Ok(true)
            }
            "machine.rename" => {
                let machine = action.str("machine").ok_or("machine.rename needs a machine")?.to_string();
                match action.str("new_name") {
                    Some(new_name) => {
                        let tag = self.core().new_tag();
                        self.pending.insert(tag, Pending::Other);
                        self.core().call(tag, "machine.rename", json!({"machine": machine, "new_name": new_name}));
                        Ok(true)
                    }
                    None => {
                        let hint = format!("A new name for {machine}");
                        self.open_prompt(
                            "Rename machine",
                            &machine.clone(),
                            &hint,
                            Ask::Rename(Rename::Machine(machine)),
                        );
                        Ok(true)
                    }
                }
            }
            "machine.rm" => {
                let machine = action.str("machine").ok_or("machine.rm needs a machine")?.to_string();
                if action.bool("confirmed") != Some(true) {
                    self.confirm(
                        &format!("Forget the machine {machine}?"),
                        "Its terminals keep running there; this core stops reaching them.",
                        Action::new("machine.rm").with("machine", machine).with("confirmed", true),
                    );
                    return Ok(true);
                }
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::List);
                self.core().call(tag, "machine.rm", json!({"machine": machine}));
                Ok(true)
            }

            // ---- the window --------------------------------------------
            "app.help" => {
                self.help = !self.help;
                Ok(true)
            }
            "app.picker" => {
                self.palette = match self.palette {
                    Some(_) => None,
                    None => {
                        let rows = crate::find::picker(&self.model, &self.ws, "", false);
                        let pick = crate::find::default_pick(&rows, &self.ws);
                        Some(crate::app::Palette { query: String::new(), pick, commands: false, show_earlier: false })
                    }
                };
                Ok(true)
            }
            "app.palette" => {
                self.palette = match self.palette {
                    Some(_) => None,
                    None => {
                        Some(crate::app::Palette { query: String::new(), pick: 0, commands: true, show_earlier: false })
                    }
                };
                Ok(true)
            }
            "app.quit" => {
                self.quit = true;
                Ok(true)
            }
            // The window is the terminal's here: closing it quits, and the
            // app's settings live in the two files rather than a sheet.
            "window.close" => {
                self.quit = true;
                Ok(true)
            }
            "window.maximize" | "window.minimize" => {
                self.notice = Some("the window is your terminal's".into());
                Ok(true)
            }
            "app.settings" => {
                // The settings sheet: look, alerts and machines, in the window.
                self.settings_section = action.str("section").unwrap_or("look").to_string();
                self.settings_open = true;
                Ok(true)
            }
            "app.reload_config" => {
                // The files read again; the window keeps what it had where a
                // file is broken, and says so.
                self.notice = Some(self.reload_config());
                Ok(true)
            }
            "app.detach" => {
                // The core keeps every program; this screen leaves, as `^Q`.
                self.quit = true;
                Ok(true)
            }
            "app.theme" => {
                let name = action.str("name").ok_or("app.theme needs a name")?.to_string();
                if crate::theme::by_name(&name).is_none() {
                    return Err(format!("no theme {name}"));
                }
                self.theme = name;
                Ok(true)
            }
            "app.zoom_in" | "app.zoom_out" | "app.zoom_reset" => {
                // The app scales its own text; here the text is the terminal's,
                // so the window says whose job it is rather than doing nothing.
                self.notice = Some("the size is your terminal's: zoom it there".into());
                Ok(true)
            }
            "layout.toggle" => {
                match action.str("id") {
                    Some("sidebar") => {
                        self.sidebar_open = !self.sidebar_open;
                        if !self.sidebar_open {
                            self.sidebar_drag = false;
                        }
                    }
                    Some("agents") => self.agents_open = !self.agents_open,
                    Some(other) => return Err(format!("no part called {other}")),
                    None => return Err("layout.toggle needs id".into()),
                }
                Ok(true)
            }
            // The app's tabs mod opens the right-hand panel with these: the
            // stack `panel-body` holds `files` and `changes`, and `panel` is
            // the panel itself. They map onto the one panel this window has.
            "layout.show" => match action.str("id") {
                Some("panel") => {
                    if matches!(self.panel, crate::app::Panel::None) {
                        self.open_files();
                    }
                    Ok(true)
                }
                Some("sidebar") => {
                    self.sidebar_open = true;
                    Ok(true)
                }
                Some(other) => Err(format!("no part called {other}")),
                None => Err("layout.show needs id".into()),
            },
            "layout.hide" => match action.str("id") {
                Some("panel") => {
                    self.panel = crate::app::Panel::None;
                    Ok(true)
                }
                Some("sidebar") => {
                    self.sidebar_open = false;
                    self.sidebar_drag = false;
                    Ok(true)
                }
                Some(other) => Err(format!("no part called {other}")),
                None => Err("layout.hide needs id".into()),
            },
            "layout.select" => {
                if action.str("stack") != Some("panel-body") {
                    return Err("the only stack is panel-body".into());
                }
                match action.str("child") {
                    // Selecting shows it; it never closes the one asked for.
                    Some("files") => {
                        if !matches!(self.panel, crate::app::Panel::Files(_)) {
                            self.open_files();
                        }
                        Ok(true)
                    }
                    Some("changes") => {
                        if !matches!(self.panel, crate::app::Panel::Changes(_)) {
                            self.open_changes();
                        }
                        Ok(true)
                    }
                    Some(other) => Err(format!("no panel called {other}")),
                    None => Err("layout.select needs child".into()),
                }
            }
            "layout.resize" => {
                if action.str("id") != Some("sidebar") {
                    return Err("only the sidebar can be resized".into());
                }
                if let Some(px) = action.num("px") {
                    self.sidebar_width = px
                        .clamp(crate::app::SIDEBAR_MIN_WIDTH as i64, crate::app::SIDEBAR_MAX_WIDTH as i64)
                        as u16;
                }
                Ok(true)
            }
            "layout.focus_sidebar" => {
                self.sidebar_open = true;
                self.focus = Focus::Sidebar;
                self.sidebar_scroll_follow = true;
                self.preview_from_cursor = true;
                self.preview_suppressed = false;
                self.sidebar_cursor = self
                    .ws
                    .active
                    .clone()
                    .map(crate::app::Hit::Space)
                    .or_else(|| self.sidebar_rows.first().cloned());
                Ok(true)
            }
            // The dialogs' own commands, not part of the public list.
            "__send" => {
                // `send:<text>`: type it into the focused terminal. A single
                // key name (`ctrl-w`, `alt-b`) is encoded for the program's
                // modes; any other text is typed as it is.
                let text = action.str("text").unwrap_or_default();
                let address = self.focused_address().ok_or("no terminal to type into")?;
                if let Some(bytes) = crate::keys::encode_named(text) {
                    if let Some(view) = self.views.get(&address)
                        && let Some(core) = self.core.as_ref()
                    {
                        view.input(core, &bytes);
                    }
                } else {
                    self.paste_text(text.to_string());
                }
                Ok(true)
            }
            "__tab.new" => self.start_tab(action),
            "__sidebar" => {
                self.sidebar_open = true;
                self.focus = Focus::Sidebar;
                self.sidebar_scroll_follow = true;
                self.preview_from_cursor = true;
                self.preview_suppressed = false;
                self.sidebar_cursor = self
                    .ws
                    .active
                    .clone()
                    .map(crate::app::Hit::Space)
                    .or_else(|| self.sidebar_rows.first().cloned());
                Ok(true)
            }
            other => Err(format!("no command {other}")),
        }
    }

    // ---- helpers --------------------------------------------------------

    fn target_space(&self, id: Option<&str>) -> Result<String, String> {
        match id {
            Some(id) => {
                let id = if self.ws.space_by_id(id).is_some() { id.to_string() } else { qualify(id, None) };
                if self.ws.space_by_id(&id).is_some() { Ok(id) } else { Err(format!("no space {id}")) }
            }
            None => self.ws.active.clone().ok_or_else(|| "no space shown".into()),
        }
    }

    fn target_tab(&self, id: Option<&str>) -> Result<String, String> {
        match id {
            Some(id) => {
                if self.ws.tab(id).is_some() {
                    Ok(id.to_string())
                } else {
                    Err(format!("no tab {id}"))
                }
            }
            None => self.tab().map(|t| t.id.clone()).ok_or_else(|| "no tab shown".into()),
        }
    }

    fn target_pane(&self, id: Option<&str>) -> Result<String, String> {
        match id {
            Some(id) => {
                if self.ws.spaces.iter().any(|s| s.tabs.iter().any(|t| t.root.get_pane(id).is_some())) {
                    Ok(id.to_string())
                } else {
                    Err(format!("no pane {id}"))
                }
            }
            None => self.ws.focused().map(|p| p.id.clone()).ok_or_else(|| "no pane focused".into()),
        }
    }

    fn step_space(&mut self, step: isize) -> Result<bool, String> {
        let id = self.ws.next_space(step).map(|s| s.id.clone());
        let Some(id) = id else { return Ok(false) };
        self.switch_space(id);
        Ok(true)
    }

    fn step_tab(&mut self, step: isize) -> Result<bool, String> {
        let id = self.ws.next_tab(step).map(|t| t.id.clone());
        let Some(id) = id else { return Ok(false) };
        self.ws.select_tab(&id);
        self.open_focused();
        Ok(true)
    }

    fn step_agent(&mut self, step: isize) -> Result<bool, String> {
        let agents: Vec<String> = self.agent_order();
        if agents.is_empty() {
            return Ok(false);
        }
        let at = self.focused_address().and_then(|a| agents.iter().position(|x| *x == a));
        let next = match at {
            Some(at) => ((at as isize + step).rem_euclid(agents.len() as isize)) as usize,
            None => 0,
        };
        let address = agents[next].clone();
        self.show_agent(&address);
        Ok(true)
    }

    /// Shows an agent: its pane if it has one, else a peek over the tab.
    pub(crate) fn show_agent(&mut self, address: &str) {
        self.attach(address);
        if self.ws.focus_address(address) {
            self.peek = None;
            self.focus = Focus::Pane;
            self.sidebar_scroll_follow = true;
        } else {
            self.peek = Some(crate::app::Peek { address: address.into() });
        }
    }

    /// Focuses a pane by id, showing its space and tab.
    pub(crate) fn focus_pane(&mut self, pane: &str) -> Result<(), String> {
        let Some(space) = self.ws.spaces.iter_mut().find(|s| s.tabs.iter().any(|t| t.root.get_pane(pane).is_some()))
        else {
            return Err(format!("no pane {pane}"));
        };
        let space_id = space.id.clone();
        let Some(tab) = space.tabs.iter_mut().find(|t| t.root.get_pane(pane).is_some()) else {
            return Err(format!("no pane {pane}"));
        };
        tab.focused = Some(pane.into());
        tab.settled = None;
        let tab_id = tab.id.clone();
        space.active = Some(tab_id);
        self.ws.active = Some(space_id);
        self.peek = None;
        Ok(())
    }

    fn go(&mut self, direction: &str) -> Result<bool, String> {
        let pane = self.ws.focused().map(|p| p.id.clone()).ok_or("no pane focused")?;
        let target =
            self.ws.space().and_then(|s| s.tab()).and_then(|t| t.root.neighbor(&pane, direction)).map(|p| p.id.clone());
        let Some(target) = target else { return Ok(false) };
        self.focus_pane(&target)?;
        self.focus = Focus::Pane;
        Ok(true)
    }

    fn close_space(&mut self, id: &str) -> Result<bool, String> {
        let machine = self.ws.space_by_id(id).and_then(|s| s.machine.clone());
        // Remember it so it can be reopened, newest first, as the app does.
        if let Some(space) = self.ws.space_by_id(id) {
            let (label, folder) = (space.label(), space.folder.clone());
            self.recent_spaces.retain(|(l, _, m)| !(l == &label && m == &machine));
            self.recent_spaces.insert(0, (label, folder, machine.clone()));
            self.recent_spaces.truncate(10);
        }
        let tabs: Vec<String> =
            self.ws.space_by_id(id).map(|s| s.tabs.iter().map(|t| t.id.clone()).collect()).unwrap_or_default();
        for tab in &tabs {
            if let Some(tab) = self.ws.tab(tab) {
                for address in tab.addresses() {
                    self.closing(&address);
                    let tag = self.core().new_tag();
                    self.pending.insert(tag, Pending::Kill { address: address.clone() });
                    self.core().call(tag, "terminal.kill", json!({"terminal": address}));
                }
            }
        }
        self.ws.remove_space(id);
        self.save_document(machine);
        self.open_focused();
        Ok(true)
    }

    fn close_tab(&mut self, id: &str) -> Result<bool, String> {
        let machine = self.ws.space_of_tab(id).and_then(|s| s.machine.clone());
        let addresses = self.ws.tab(id).map(Tab::addresses).unwrap_or_default();
        for address in addresses {
            self.closing(&address);
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::Kill { address: address.clone() });
            self.core().call(tag, "terminal.kill", json!({"terminal": address}));
        }
        self.ws.remove_tab(id);
        self.save_document(machine);
        self.open_focused();
        Ok(true)
    }

    fn close_pane(&mut self, pane: &str) -> Result<bool, String> {
        let address = self
            .ws
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .find_map(|t| t.root.get_pane(pane))
            .map(|p| p.terminal.clone());
        let machine = self.ws.space_of_pane(pane).and_then(|s| s.machine.clone());
        if let Some(address) = address.filter(|a| !a.is_empty()) {
            self.closing(&address);
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::Kill { address: address.clone() });
            self.core().call(tag, "terminal.kill", json!({"terminal": address}));
        }
        self.ws.remove_pane(pane);
        self.save_document(machine);
        self.open_focused();
        Ok(true)
    }

    fn rename_space(&mut self, id: &str, name: &str) -> Result<bool, String> {
        let machine = self.ws.space_by_id(id).and_then(|s| s.machine.clone());
        let space = self.ws.space_by_id_mut(id).ok_or("no such space")?;
        space.name = name.to_string();
        self.save_document(machine);
        Ok(true)
    }

    fn rename_pane(&mut self, id: &str, name: &str) -> Result<bool, String> {
        let machine = self.ws.space_of_pane(id).and_then(|s| s.machine.clone());
        let pane = self
            .ws
            .spaces
            .iter_mut()
            .find_map(|s| s.tabs.iter_mut().find_map(|t| t.root.get_pane_mut(id)))
            .ok_or("no such pane")?;
        pane.name = name.to_string();
        self.save_document(machine);
        Ok(true)
    }

    fn rename_tab(&mut self, id: &str, name: &str) -> Result<bool, String> {
        let machine = self.ws.space_of_tab(id).and_then(|s| s.machine.clone());
        let tab = self.ws.tab_mut(id).ok_or("no such tab")?;
        tab.name = name.to_string();
        self.reconcile_dirty = true;
        self.save_document(machine);
        Ok(true)
    }

    /// Sets or clears `hctui.goal` on `address` locally and syncs it to the core
    /// via `terminal.label` when connected.
    pub(crate) fn set_terminal_goal(&mut self, address: &str, goal: &str) -> Result<bool, String> {
        let clean: String = goal.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(t) = self.model.terminals.get_mut(address) {
            if clean.is_empty() {
                t.labels.remove(crate::model::LABEL_GOAL);
            } else {
                t.labels.insert(crate::model::LABEL_GOAL.into(), clean.clone());
            }
        }
        if let Some(blocked) = self.toast.as_ref().filter(|t| t.address == address).map(|t| t.blocked)
            && let Some((title, detail)) = self.toast_text(address, blocked)
            && let Some(toast) = self.toast.as_mut()
        {
            toast.title = title;
            toast.detail = detail;
        }
        if let Some(core) = self.core.as_ref() {
            let tag = core.new_tag();
            self.pending.insert(tag, Pending::Label { address: address.into() });
            core.call(
                tag,
                "terminal.label",
                json!({"terminal": address, "labels": {crate::model::LABEL_GOAL: clean}}),
            );
        }
        Ok(true)
    }

    /// Starts a terminal for a space's new tab, once the dialog names it.
    fn start_tab(&mut self, action: &Action) -> Result<bool, String> {
        let space_id = action.str("space").ok_or("no space")?.to_string();
        let name = action.str("name").unwrap_or_default().to_string();
        let machine = self.ws.space_by_id(&space_id).and_then(|s| s.machine.clone());
        self.spawn_terminal(
            action.argv(),
            None,
            String::new(),
            machine,
            Place::NewTab { space: space_id, name, focus: true },
        )
    }

    /// Starts a terminal and records where it goes. A typed command line runs
    /// in the machine's shell, as the app's `terminal.run` `line` does; an
    /// `argv` runs as given; neither is a shell.
    pub(crate) fn spawn_terminal(
        &mut self,
        argv: Vec<String>,
        line: Option<String>,
        folder: String,
        machine: Option<String>,
        place: Place,
    ) -> Result<bool, String> {
        // A tab or split that names no folder starts where the terminal it is
        // made from is. Letting the core choose would use the core's own
        // folder (often `/`), not the space's.
        let folder = if folder.is_empty() { self.folder_for(&place).unwrap_or_default() } else { folder };
        // hctui embeds `alacritty_terminal` and does not render Kitty graphics
        // or Sixel. Overriding herdr-core's default `TERM_PROGRAM=ghostty`
        // prevents child TUIs from reserving blank rows for Kitty image
        // previews that cannot be drawn here.
        let mut params = json!({
            "no_parent": true,
            "keep": true,
            "env": { "TERM_PROGRAM": "alacritty" },
        });
        // The labels tell every client (and the core's picker) where it lives
        // before this screen has written its document.
        let mut labels = serde_json::Map::new();
        match &place {
            Place::NewTab { space, .. } | Place::Keep { space: Some(space) } => {
                let local = crate::workspace::local_id(space, machine.as_deref());
                labels.insert("herdr.space".into(), json!(local));
            }
            Place::Split { pane, .. } => {
                if let Some(space) = self.ws.space_of_pane(pane) {
                    labels
                        .insert("herdr.space".into(), json!(crate::workspace::local_id(&space.id, machine.as_deref())));
                    if let Some(tab) = space.tab_of(pane) {
                        labels
                            .insert("herdr.tab".into(), json!(crate::workspace::local_id(&tab.id, machine.as_deref())));
                    }
                }
            }
            Place::NewSpace { .. } | Place::Keep { space: None } => {}
        }
        labels.insert("herdr.seen".into(), json!("0"));
        params["labels"] = json!(labels);
        if let Some(line) = line.filter(|l| !l.trim().is_empty()) {
            params["line"] = json!(line);
        } else if !argv.is_empty() {
            let argv = if !argv[0].contains('/') && crate::programs::name_for(&argv[0]).is_some() {
                crate::programs::launch_argv(argv)
            } else {
                argv
            };
            params["argv"] = json!(argv);
        }
        if !folder.is_empty() {
            params["cwd"] = json!(folder);
        }
        if let Some(machine) = &machine {
            params["on"] = json!(machine);
        }
        let Some(core) = self.core.as_ref() else {
            return Err("not connected to core".into());
        };
        let tag = core.new_tag();
        self.pending.insert(tag, Pending::Run { place });
        self.core().call(tag, "terminal.run", params);
        Ok(true)
    }

    /// The folder a new tab or split starts in when its request names none:
    /// the focused terminal's for a tab, the split pane's for a split, then
    /// the space's folder. None keeps the core's default (a machine's home).
    fn folder_for(&self, place: &Place) -> Option<String> {
        let (terminal, space) = match place {
            Place::NewTab { space, .. } => {
                let space = self.ws.space_by_id(space)?;
                (space.focused_address().map(str::to_owned), space)
            }
            Place::Split { pane, .. } => {
                let pane = self.ws.pane_of_id(pane)?;
                (Some(pane.terminal.clone()).filter(|a| !a.is_empty()), self.ws.space_of_pane(&pane.id)?)
            }
            Place::NewSpace { .. } | Place::Keep { .. } => return None,
        };
        terminal
            .and_then(|address| self.model.terminals.get(&address))
            .map(|t| t.cwd.clone())
            .filter(|folder| !folder.is_empty())
            .or_else(|| (!space.folder.is_empty()).then(|| space.folder.clone()))
    }

    /// The key presses `terminal.send_key` and key bindings name.
    fn send_key(&mut self, address: &str, keys: &str) -> Result<(), String> {
        let Some(view) = self.views.get(address) else { return Err(format!("no view for {address}")) };
        let bytes = crate::keys::encode_named(keys).ok_or_else(|| format!("no key named {keys}"))?;
        if let Some(core) = self.core.as_ref() {
            view.input(core, &bytes);
        }
        Ok(())
    }

    /// Opens the Files panel on the focused pane's folder.
    pub(crate) fn open_files(&mut self) {
        if matches!(self.panel, crate::app::Panel::Files(_)) {
            self.panel = crate::app::Panel::None;
            return;
        }
        let (folder, machine) = self.focused_folder();
        let Some(folder) = folder else {
            self.notice = Some("no folder to show".into());
            return;
        };
        self.panel = crate::app::Panel::Files(crate::app::FilesPanel {
            folder: folder.clone(),
            machine: machine.clone(),
            ..Default::default()
        });
        self.list_folder(&folder);
        // The tree's git marks, from the same folder's status.
        let (method, params) = crate::files::status_call(&folder, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::FileMarks);
        self.core().call(tag, method, params);
    }

    /// Opens the Changes panel on the focused pane's folder.
    pub(crate) fn open_changes(&mut self) {
        if matches!(self.panel, crate::app::Panel::Changes(_)) {
            self.panel = crate::app::Panel::None;
            return;
        }
        let (folder, machine) = self.focused_folder();
        let Some(folder) = folder else {
            self.notice = Some("no folder to show".into());
            return;
        };
        self.panel = crate::app::Panel::Changes(crate::app::ChangesPanel {
            folder: folder.clone(),
            machine: machine.clone(),
            ..Default::default()
        });
        self.refresh_changes();
    }

    /// Runs a `machine.exec` of `argv` in `folder` on `machine`, carrying
    /// `pending` as the answer's tag.
    pub(crate) fn exec(&mut self, argv: Value, folder: &str, machine: Option<&str>, pending: Pending) {
        let mut params = json!({"argv": argv, "cwd": folder});
        if let Some(machine) = machine {
            params["on"] = json!(machine);
        }
        let tag = self.core().new_tag();
        self.pending.insert(tag, pending);
        self.core().call(tag, "machine.exec", params);
    }

    /// Opens the `+ Add machine` menu: `~/.ssh/config` hosts for SSH `machine.add`,
    /// a typed SSH target, and a mosh submenu for UDP/roaming terminal connections.
    pub(crate) fn open_add_machine_menu(&mut self) {
        let hosts = self.ssh_hosts();
        let mut items: Vec<(String, Action)> = hosts
            .into_iter()
            .map(|host| {
                let action = Action::new("machine.add").with("target", host.clone()).with("name", host.clone());
                (format!("Add {host}"), action)
            })
            .collect();
        items.push(("Type a target…".into(), Action::new("__machine.ask")));
        items.push(("Connect via mosh…".into(), Action::new("__machine.mosh_menu")));
        let at = ratatui::layout::Rect { x: 1, y: 1, width: 30, height: items.len() as u16 + 2 };
        self.menu = Some(crate::app::Menu { title: "Add a machine".into(), items, pick: 0, at });
    }

    /// Opens a menu listing known SSH machines and `~/.ssh/config` hosts to
    /// connect to over `mosh`; falls back to a prompt when none are configured.
    pub(crate) fn open_mosh_menu(&mut self) {
        let mut seen: Vec<String> = Vec::new();
        let mut items: Vec<(String, Action)> = Vec::new();
        for m in self.model.machines.values().filter(|m| !m.temporary && !m.via) {
            seen.push(m.name.clone());
            items.push((format!("Mosh {}", m.name), Action::new("machine.mosh").with("target", m.name.clone())));
        }
        for host in self.ssh_hosts() {
            if !seen.iter().any(|s| s == &host) {
                seen.push(host.clone());
                items.push((format!("Mosh {host}"), Action::new("machine.mosh").with("target", host)));
            }
        }
        if items.is_empty() {
            self.ask(Ask::Mosh, Action::new("machine.mosh"));
            return;
        }
        items.push(("Type a target…".into(), Action::new("__machine.mosh_ask")));
        let at = ratatui::layout::Rect { x: 1, y: 1, width: 30, height: items.len() as u16 + 2 };
        self.menu = Some(crate::app::Menu { title: "Mosh to a machine".into(), items, pick: 0, at });
    }

    /// Starts a local terminal running `mosh` against a registered machine or
    /// direct SSH target (`user@host[:port]`, `ssh://...`, or ssh config Host).
    fn start_mosh(&mut self, action: &Action) -> Result<bool, String> {
        let Some(raw) = action.str("target").or_else(|| action.str("machine")) else {
            self.open_mosh_menu();
            return Ok(true);
        };
        let (target_str, label) = match self.model.machines.get(raw) {
            Some(m) if m.via => {
                return Err(format!(
                    "machine {} connects via a custom command, not ssh; give an ssh target for mosh",
                    m.name
                ));
            }
            Some(m) => {
                let target = if m.target.is_empty() { m.name.as_str() } else { m.target.as_str() };
                (target.to_string(), m.name.clone())
            }
            None => (raw.to_string(), String::new()),
        };
        let parsed = crate::mosh::parse_target(&target_str)?;
        let tab_name = format!("mosh {}", if label.is_empty() { &parsed.label } else { &label });
        let bin = self.mosh_bin.clone().unwrap_or_else(crate::mosh::program);
        let extra = action.words("args");
        let remote_cmd = action.argv();
        let argv = crate::mosh::build_argv(&bin, &parsed, &extra, &remote_cmd);
        let place_kind = action.str("place").unwrap_or("tab");
        let place = match place_kind {
            "right" | "down" => {
                let axis = axis_of(place_kind).ok_or("bad place")?;
                let local_pane = self.ws.focused().and_then(|p| {
                    let on_local = self.ws.space_of_pane(&p.id).is_some_and(|s| s.machine.is_none());
                    on_local.then(|| p.id.clone())
                });
                match local_pane {
                    Some(pane) => Place::Split { pane, axis },
                    None => self.local_tab_or_space(tab_name),
                }
            }
            _ => self.local_tab_or_space(tab_name),
        };
        self.spawn_terminal(argv, None, String::new(), None, place)
    }

    fn local_tab_or_space(&self, name: String) -> Place {
        if let Some(space) = self.space().filter(|s| s.machine.is_none()) {
            return Place::NewTab { space: space.id.clone(), name, focus: true };
        }
        if let Some(space) = self.ws.spaces.iter().find(|s| s.machine.is_none()) {
            return Place::NewTab { space: space.id.clone(), name, focus: true };
        }
        Place::NewSpace { name, tab: String::new(), folder: String::new(), machine: None, focus: true }
    }

    /// The hosts `~/.ssh/config` names, for the machine-add menu: this
    /// computer's config, and any `Include` beside it (including simple `*` globs).
    pub fn ssh_hosts(&self) -> Vec<String> {
        let Some(path) = self
            .ssh_config
            .clone()
            .or_else(|| std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".ssh/config")))
        else {
            return Vec::new();
        };
        let home = path.parent().and_then(|p| p.parent()).map(std::path::Path::to_path_buf).unwrap_or_default();
        let config = std::fs::read_to_string(&path).unwrap_or_default();
        let mut hosts = crate::ssh::hosts(&config);
        for include in crate::ssh::includes(&config) {
            let pattern = if let Some(rest) = include.strip_prefix("~/") {
                home.join(rest)
            } else if include.starts_with('/') {
                std::path::PathBuf::from(&include)
            } else {
                home.join(".ssh").join(&include)
            };
            let files: Vec<std::path::PathBuf> = if let Some(pat_str) = pattern.to_str()
                && pat_str.contains('*')
                && let (Some(dir), Some(file_pat)) = (pattern.parent(), pattern.file_name().and_then(|s| s.to_str()))
            {
                let mut matched: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| simple_glob(file_pat, n))
                    })
                    .collect();
                matched.sort();
                matched
            } else {
                vec![pattern]
            };
            for file in files {
                if let Ok(text) = std::fs::read_to_string(file) {
                    for host in crate::ssh::hosts(&text) {
                        if !hosts.contains(&host) {
                            hosts.push(host);
                        }
                    }
                }
            }
        }
        hosts
    }

    /// The worktree directory from settings (`~/.herdr/worktrees` by default),
    /// expanded.
    pub(crate) fn worktree_root(&self) -> String {
        let home = std::env::var("HOME").unwrap_or_default();
        let dir = self.worktree_dir.clone().unwrap_or_else(|| crate::worktree::DEFAULT_DIRECTORY.to_string());
        crate::worktree::expand(&dir, &home)
    }

    /// Finds the repo of `folder` and makes a worktree on `branch`, then opens
    /// it as a space. A branch that exists is checked out; a new one starts
    /// from HEAD.
    pub(crate) fn start_worktree(
        &mut self,
        folder: &str,
        machine: Option<String>,
        branch: &str,
    ) -> Result<bool, String> {
        if branch.trim().is_empty() {
            return Err("a worktree needs a branch".into());
        }
        // The repo's name comes from rev-parse; then the branch's existence
        // decides `worktree add`.
        self.exec(
            crate::worktree::repo_argv(folder),
            folder,
            machine.as_deref(),
            Pending::WorktreeBranch {
                folder: folder.into(),
                machine: machine.clone(),
                path: String::new(),
                branch: branch.into(),
                exists: false,
            },
        );
        Ok(true)
    }

    /// Asks the core for the repo's worktrees, to offer them.
    pub(crate) fn list_worktrees(&mut self, folder: String, machine: Option<String>) {
        self.exec(
            crate::worktree::list_argv(&folder),
            &folder,
            machine.as_deref(),
            Pending::WorktreeList { folder: folder.clone(), machine: machine.clone() },
        );
    }

    /// Closes a worktree's space and removes its folder, forced: the person
    /// said yes.
    pub(crate) fn remove_worktree(&mut self, folder: &str, machine: Option<String>, space: &str) {
        // Close the space first (its terminals end), then remove the folder.
        let _ = self.close_space(space);
        self.exec(crate::worktree::remove_argv(folder, folder, true), folder, machine.as_deref(), Pending::Other);
    }

    /// Opens the new-tab menu (the tab bar's `+`), asking the machine which
    /// startable agents it has. A machine that can't answer offers them all,
    /// and the ones it lacks fail when started.
    pub(crate) fn open_new_menu(&mut self) -> bool {
        let machine = self.space().and_then(|s| s.machine.clone());
        self.new_menu = Some(crate::app::NewMenu::new(|_| true));
        let programs: Vec<String> = crate::programs::AGENTS.iter().map(|a| a.program().to_string()).collect();
        let mut params = json!({"argv": crate::programs::check_argv(&programs)});
        if let Some(machine) = &machine {
            params["on"] = json!(machine);
        }
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Programs);
        self.core().call(tag, "machine.exec", params);
        true
    }

    /// Commits the folder: `git add -A`, then `git commit -m`. The answer
    /// re-reads the changes.
    pub(crate) fn commit(&mut self, folder: &str, machine: Option<String>, message: &str) -> Result<bool, String> {
        if message.trim().is_empty() {
            return Err("a commit needs a message".into());
        }
        self.exec(
            json!(["git", "add", "-A"]),
            folder,
            machine.as_deref(),
            Pending::CommitAdd { folder: folder.into(), machine: machine.clone(), message: message.trim().to_string() },
        );
        Ok(true)
    }

    /// The focused terminal's live folder and the machine it is on.
    fn focused_folder(&self) -> (Option<String>, Option<String>) {
        let Some(address) = self.focused_address() else { return (None, None) };
        let Some(terminal) = self.model.terminals.get(&address) else { return (None, None) };
        (Some(terminal.cwd.clone()), crate::model::machine_of(&address).map(str::to_owned))
    }

    fn list_folder(&mut self, folder: &str) {
        let machine = match &self.panel {
            crate::app::Panel::Files(panel) => panel.machine.clone(),
            _ => return,
        };
        let (method, params) = crate::files::list_call(folder, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Listing { path: folder.into() });
        self.core().call(tag, method, params);
    }

    /// Shows another space, and with it the panel it had open.
    pub fn switch_space(&mut self, id: String) {
        self.remember_panel();
        self.ws.active = Some(id);
        self.sidebar_scroll_follow = true;
        self.open_focused();
        self.restore_panel();
        // The shown space's git branch is asked for on switch, not on a timer.
        self.poll_branch();
    }

    /// Switches to a working tab from the sidebar, opening its space and tab.
    pub fn switch_space_tab(&mut self, tab_id: &str) {
        self.remember_panel();
        if self.ws.select_tab(tab_id) {
            self.peek = None;
            self.focus = Focus::Pane;
            self.sidebar_scroll_follow = true;
            self.open_focused();
            self.restore_panel();
            self.poll_branch();
        }
    }

    /// Brings back the panel the shown space had open, if any.
    pub fn restore_panel(&mut self) {
        let want = self.ws.active.as_ref().and_then(|id| self.space_panels.get(id)).cloned().unwrap_or_default();
        let now = match self.panel {
            crate::app::Panel::Files(_) => "files",
            crate::app::Panel::Changes(_) => "changes",
            crate::app::Panel::None => "",
        };
        if want == now {
            return;
        }
        match want.as_str() {
            "files" => self.open_files(),
            "changes" => self.open_changes(),
            _ => self.panel = crate::app::Panel::None,
        }
    }

    /// Notes the panel the shown space has open, so switching back to it
    /// brings the panel back (the app remembers it per space).
    pub fn remember_panel(&mut self) {
        let Some(space) = self.ws.active.clone() else { return };
        let now = match self.panel {
            crate::app::Panel::Files(_) => "files",
            crate::app::Panel::Changes(_) => "changes",
            crate::app::Panel::None => "",
        };
        let before = self.space_panels.get(&space).map(String::as_str).unwrap_or("");
        if before != now {
            if now.is_empty() {
                self.space_panels.remove(&space);
            } else {
                self.space_panels.insert(space, now.to_string());
            }
        }
    }

    /// The Files panel's `←`: a preview closes first, then the deepest folder
    /// opened, as the app's tree walks back.
    pub(crate) fn files_back(&mut self) -> bool {
        let crate::app::Panel::Files(panel) = &mut self.panel else { return false };
        if panel.preview.take().is_some() {
            return true;
        }
        let Some(deepest) = panel.open.keys().max_by_key(|p| p.len()).cloned() else { return false };
        panel.open.remove(&deepest);
        true
    }

    pub(crate) fn refresh_files(&mut self) {
        let folder = match &self.panel {
            crate::app::Panel::Files(panel) => panel.folder.clone(),
            _ => return,
        };
        self.list_folder(&folder);
    }

    pub(crate) fn refresh_changes(&mut self) {
        let (folder, machine) = match &self.panel {
            crate::app::Panel::Changes(panel) => (panel.folder.clone(), panel.machine.clone()),
            _ => return,
        };
        let (method, params) = crate::files::status_call(&folder, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Changes);
        self.core().call(tag, method, params);
        let (method, params) = crate::files::numstat_call(&folder, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Numstat);
        self.core().call(tag, method, params);
    }

    /// Asks for the shown space's branch, once, when its space is first shown.
    /// No periodic polling: a git branch rarely changes mid-session, and the
    /// space switcher re-asks on demand instead of on a timer.
    pub fn poll_branch(&mut self) {
        if self.core.is_none() {
            return;
        }
        let Some(space) = self.ws.space().cloned() else { return };
        let folder = space.folder.clone();
        if folder.is_empty() {
            return;
        }
        let (id, machine) = (space.id.clone(), space.machine.clone());
        let (method, params) = crate::files::branch_call(&folder, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Branch { space: id });
        self.core().call(tag, method, params);
    }

    /// Opens a folder under the Files panel's root, or previews a file.
    pub(crate) fn open_file_entry(&mut self, path: &str, dir: bool) {
        let (machine, root) = match &self.panel {
            crate::app::Panel::Files(panel) => (panel.machine.clone(), panel.folder.clone()),
            _ => return,
        };
        if dir {
            let (method, params) = crate::files::list_call(path, machine.as_deref());
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::Listing { path: path.into() });
            self.core().call(tag, method, params);
            return;
        }
        let _ = root;
        let (method, params) = crate::files::read_call(path, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::FilePreview { path: path.into() });
        self.core().call(tag, method, params);
    }

    /// Previews a changed file's diff.
    pub(crate) fn open_change(&mut self, path: &str) {
        let (folder, machine) = match &self.panel {
            crate::app::Panel::Changes(panel) => (panel.folder.clone(), panel.machine.clone()),
            _ => return,
        };
        let (method, params) = crate::files::diff_call(path, &folder, machine.as_deref());
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Diff { path: path.into() });
        self.core().call(tag, method, params);
    }

    /// Asks before something that ends terminals.
    pub(crate) fn confirm(&mut self, title: &str, detail: &str, yes: Action) {
        self.confirm = Some(crate::app::Confirm { title: title.into(), detail: detail.into(), yes, pick: true });
    }

    /// Opens a dialog for an answer, remembering what to do with it.
    pub(crate) fn ask(&mut self, kind: Ask, action: Action) {
        let (title, text, hint) = match &kind {
            Ask::NewSpace(Some(machine)) => {
                let here = self
                    .space()
                    .filter(|s| s.machine.as_deref() == Some(machine.as_str()))
                    .map(|s| s.folder.clone())
                    .unwrap_or_default();
                (
                    format!("New space on {machine}"),
                    here,
                    format!("The folder it starts in on {machine}, or empty for that machine's home"),
                )
            }
            Ask::NewSpace(None) => {
                let here = self
                    .space()
                    .filter(|s| s.machine.is_none())
                    .or_else(|| self.ws.spaces.iter().find(|s| s.machine.is_none()))
                    .map(|s| s.folder.clone())
                    .unwrap_or_default();
                (
                    "New space".to_string(),
                    here,
                    "The folder it starts in on this computer, or empty for home".to_string(),
                )
            }
            Ask::NewTab => {
                let space = self.space().map(|s| s.label()).unwrap_or_default();
                ("New tab".to_string(), String::new(), format!("A command, or empty for a shell, in {space}"))
            }
            Ask::Split(axis) => (
                format!("Split {}", if *axis == Axis::Row { "right" } else { "down" }),
                String::new(),
                "A command, or empty for a shell, in this folder".to_string(),
            ),
            Ask::Machine => (
                "Add a machine".to_string(),
                String::new(),
                "How ssh reaches it: user@host[:port], Host from ~/.ssh/config, or mosh://target".to_string(),
            ),
            Ask::Mosh => (
                "Mosh to a machine".to_string(),
                String::new(),
                "user@host[:port], a machine name, or a Host from ~/.ssh/config".to_string(),
            ),
            Ask::Rename(Rename::Space(_)) => {
                ("Rename space".into(), String::new(), "Empty goes back to its folder's name".into())
            }
            Ask::Rename(Rename::Tab(_)) => ("Rename tab".into(), String::new(), "Empty goes back to its number".into()),
            Ask::Rename(Rename::Pane(_)) => ("Rename pane".into(), String::new(), "Empty makes it unnamed".into()),
            Ask::Rename(Rename::Machine(_)) => ("Rename machine".into(), String::new(), "The new name here".into()),
            Ask::WorktreeNew { .. } => (
                "New worktree".into(),
                String::new(),
                "A branch: a new one starts from HEAD, an existing one is checked out".into(),
            ),
            Ask::Commit { .. } => ("Commit".into(), String::new(), "A message for the commit".into()),
            Ask::PutFile { address } => (
                "Send file".into(),
                String::new(),
                format!("Local file path to send to {address} (max 8 MB)"),
            ),
            Ask::Goal { .. } => (
                "Set note / goal".into(),
                String::new(),
                "Short task note synced across clients; empty clears it".into(),
            ),
            Ask::TerminalOpen => ("New terminal".into(), String::new(), "A command, or empty for a shell".into()),
            Ask::Command(name) => (name.to_string(), String::new(), "Arguments".into()),
        };
        let select_all = !text.is_empty();
        let cursor = text.len();
        let _ = action;
        self.prompt = Some(Prompt { title, text, cursor, hint, error: None, select_all, kind });
    }

    /// Opens a dialog with a field already filled.
    pub(crate) fn open_prompt(&mut self, title: &str, text: &str, hint: &str, kind: Ask) {
        let cursor = text.len();
        self.prompt = Some(Prompt {
            title: title.into(),
            text: text.into(),
            cursor,
            hint: hint.into(),
            error: None,
            select_all: !text.is_empty(),
            kind,
        });
    }

    /// What a dialog's Enter does. An error keeps the dialog open to correct.
    pub(crate) fn submit_prompt(&mut self) -> bool {
        let Some(prompt) = self.prompt.take() else { return false };
        let line = prompt.text.trim().to_string();
        let result = match &prompt.kind {
            Ask::NewSpace(machine) => {
                let folder = match machine {
                    None => match folder_here(&line) {
                        Ok(folder) => folder,
                        Err(why) => {
                            self.prompt = Some(Prompt { error: Some(why), select_all: true, ..prompt });
                            return true;
                        }
                    },
                    // Remote folder paths live on that machine, not here: do not
                    // validate against local fs or expand local $HOME. Empty lets
                    // that machine's core start in its home directory.
                    Some(_) => line.clone(),
                };
                let place = Place::NewSpace {
                    name: String::new(),
                    tab: String::new(),
                    folder: folder.clone(),
                    machine: machine.clone(),
                    focus: true,
                };
                self.spawn_terminal(Vec::new(), None, folder, machine.clone(), place).map(|_| ())
            }
            Ask::NewTab | Ask::Split(_) => {
                let machine = self.space().and_then(|s| s.machine.clone());
                let place = match &prompt.kind {
                    Ask::NewTab => Place::NewTab {
                        space: self.ws.active.clone().unwrap_or_default(),
                        name: String::new(),
                        focus: true,
                    },
                    Ask::Split(axis) => match self.ws.focused() {
                        Some(pane) => Place::Split { pane: pane.id.clone(), axis: *axis },
                        None => {
                            self.prompt = Some(Prompt { error: Some("no pane to split".into()), ..prompt });
                            return true;
                        }
                    },
                    _ => unreachable!(),
                };
                self.spawn_terminal(Vec::new(), Some(line.clone()), String::new(), machine, place).map(|_| ())
            }
            Ask::Machine => {
                if line.is_empty() {
                    self.prompt = Some(Prompt { error: Some("a machine needs how ssh reaches it".into()), ..prompt });
                    return true;
                }
                if line.starts_with("mosh://") || line.starts_with("mosh ") {
                    let raw = line.strip_prefix("mosh ").map(str::trim).unwrap_or(line.as_str());
                    self.start_mosh(&Action::new("machine.mosh").with("target", raw)).map(|_| ())
                } else {
                    self.run_action(Action::new("machine.add").with("target", line));
                    Ok(())
                }
            }
            Ask::Mosh => {
                if line.is_empty() {
                    self.prompt = Some(Prompt { error: Some("a mosh connection needs a target".into()), ..prompt });
                    return true;
                }
                let raw = line.strip_prefix("mosh ").map(str::trim).unwrap_or(line.as_str());
                self.start_mosh(&Action::new("machine.mosh").with("target", raw)).map(|_| ())
            }
            Ask::Rename(Rename::Space(id)) => self.rename_space(id, &line).map(|_| ()),
            Ask::Rename(Rename::Tab(id)) => self.rename_tab(id, &line).map(|_| ()),
            Ask::Rename(Rename::Pane(id)) => self.rename_pane(id, &line).map(|_| ()),
            Ask::Rename(Rename::Machine(name)) => {
                if line.is_empty() {
                    self.prompt = Some(Prompt { error: Some("a machine needs a name".into()), ..prompt });
                    return true;
                }
                let tag = self.core().new_tag();
                self.pending.insert(tag, Pending::Other);
                self.core().call(tag, "machine.rename", json!({"machine": name, "new_name": line}));
                Ok(())
            }
            Ask::WorktreeNew { folder, machine } => {
                if line.is_empty() {
                    self.prompt = Some(Prompt { error: Some("a worktree needs a branch".into()), ..prompt });
                    return true;
                }
                self.start_worktree(folder, machine.clone(), &line).map(|_| ())
            }
            Ask::Commit { folder, machine } => {
                if line.is_empty() {
                    self.prompt = Some(Prompt { error: Some("a commit needs a message".into()), ..prompt });
                    return true;
                }
                self.commit(folder, machine.clone(), &line).map(|_| ())
            }
            Ask::PutFile { address } => {
                if line.is_empty() {
                    self.prompt = Some(Prompt { error: Some("enter a local file path".into()), ..prompt });
                    return true;
                }
                self.put_local_file(address, &line)
            }
            Ask::Goal { address } => self.set_terminal_goal(address, &line).map(|_| ()),
            Ask::TerminalOpen => {
                let machine = self.space().and_then(|s| s.machine.clone());
                let space = self.ws.active.clone().unwrap_or_default();
                self.spawn_terminal(
                    Vec::new(),
                    Some(line.clone()),
                    String::new(),
                    machine,
                    Place::NewTab { space, name: String::new(), focus: true },
                )
                .map(|_| ())
            }
            Ask::Command(name) => {
                let mut action = Action::new(name);
                if !line.is_empty()
                    && let Some(cmd) = crate::command::Command::find(name)
                    && let Some((first, _, _)) = cmd.args.first()
                {
                    action.args.insert((*first).into(), Value::String(line));
                }
                self.run_action(action);
                Ok(())
            }
        };
        if let Err(why) = result {
            self.prompt = Some(Prompt { error: Some(why), select_all: true, ..prompt });
        }
        true
    }

    /// Copies the shown terminal's selection, if it has one.
    pub(crate) fn copy_selection(&mut self) -> Result<bool, String> {
        let address = self.focused_address().ok_or("no terminal")?;
        let Some(view) = self.views.get(&address) else { return Ok(false) };
        let text = match (self.selection_grid, self.selection) {
            (Some((anchor, end)), _) => view.screen.text_grid_mode(anchor, end, &self.selection_mode),
            (None, Some(range)) => view.selection_text(range),
            _ => return Ok(false),
        };
        if text.is_empty() {
            return Ok(false);
        }
        crate::keys::copy_with(&text, self.copy_to_clipboard);
        self.notice = Some(format!("copied {} characters", text.chars().count()));
        Ok(true)
    }

    /// Reads an image from the local clipboard (or test override).
    pub(crate) fn read_clipboard_image(&self) -> Option<(String, Vec<u8>)> {
        let reader = self.clipboard_image.unwrap_or(crate::put::read_clipboard_image);
        reader()
    }

    /// Pastes the clipboard into the shown terminal: text (uploading dropped
    /// local paths when targeting a remote terminal), or a clipboard image via
    /// `terminal.put` when no text is present.
    pub(crate) fn paste_clipboard(&mut self) {
        if let Some(text) = read_clipboard() {
            self.paste_into_pane(text);
            return;
        }
        if let Some((name, bytes)) = self.read_clipboard_image() {
            let Some(address) = self.focused_address() else { return };
            if let Err(why) = self.put_bytes(&address, &name, bytes, None) {
                self.set_notice(why);
            }
            return;
        }
        self.set_notice("the clipboard is empty");
    }

    /// `Ctrl+V` (`terminal.paste_image`): when the focused terminal is on
    /// another machine and the local clipboard holds an image, uploads it via
    /// `terminal.put` and pastes the remote path; otherwise forwards literal
    /// `Ctrl+V` to the program (matching `herdr-app`).
    pub(crate) fn paste_clipboard_image(&mut self) {
        let Some(address) = self.focused_address() else { return };
        if address.contains('/')
            && let Some((name, bytes)) = self.read_clipboard_image()
        {
            if let Err(why) = self.put_bytes(&address, &name, bytes, None) {
                self.set_notice(why);
            }
            return;
        }
        let Some(view) = self.views.get(&address) else { return };
        let bytes = view.key(&crate::vt::Key::Char('v'), crate::vt::Mods { ctrl: true, alt: false, shift: false }, "");
        if let Some(core) = self.core.as_ref() {
            view.input(core, &bytes);
        }
    }

    /// Handles a paste event into the focused pane:
    /// - Empty bracketed paste (`Event::Paste("")`, sent by Alacritty on
    ///   `Cmd+V` when the clipboard holds only an image): reads the local
    ///   clipboard image and uploads via `terminal.put`.
    /// - Local file path(s) dropped/pasted onto a remote terminal (`machine/t7`):
    ///   uploads each file via `terminal.put` and pastes the remote path(s).
    /// - Everything else: pastes text verbatim.
    pub(crate) fn paste_into_pane(&mut self, text: String) -> bool {
        let Some(address) = self.focused_address() else { return false };
        if text.is_empty() {
            let Some((name, bytes)) = self.read_clipboard_image() else { return false };
            if let Err(why) = self.put_bytes(&address, &name, bytes, None) {
                self.set_notice(why);
            }
            return true;
        }
        if address.contains('/')
            && let Some(paths) = crate::put::parse_local_paths(&text)
        {
            let mut errors = Vec::new();
            let mut started = 0usize;
            for path in paths {
                match crate::put::read_local_file(&path) {
                    Ok((name, bytes)) => match self.put_bytes(&address, &name, bytes, None) {
                        Ok(()) => started += 1,
                        Err(why) => errors.push(why),
                    },
                    Err(why) => errors.push(why),
                }
            }
            if !errors.is_empty() {
                self.set_notice(errors.join("; "));
            } else if started > 1 {
                self.set_notice(format!("uploading {started} files…"));
            }
            return true;
        }
        self.paste_raw_into(&address, &text)
    }

    /// Reads one local file path and sends it to `address` via `terminal.put`.
    pub(crate) fn put_local_file(&mut self, address: &str, raw: &str) -> Result<(), String> {
        let path = if let Some(paths) = crate::put::parse_local_paths(raw)
            && paths.len() == 1
        {
            paths.into_iter().next().unwrap()
        } else {
            let trimmed = raw.trim();
            let unquoted = trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .or_else(|| trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                .unwrap_or(trimmed);
            crate::put::expand_local_path(unquoted)
        };
        let (name, bytes) = crate::put::read_local_file(&path)?;
        self.put_bytes(address, &name, bytes, None)
    }

    /// Sends raw file bytes to `address` through the core's `terminal.put` RPC.
    pub(crate) fn put_bytes(
        &mut self,
        address: &str,
        name: &str,
        bytes: Vec<u8>,
        reply: Option<std::sync::mpsc::Sender<Result<crate::put::UploadReceipt, String>>>,
    ) -> Result<(), String> {
        if bytes.len() > crate::put::MAX_BYTES {
            return Err(format!("{name} is larger than {} MB", crate::put::MAX_BYTES >> 20));
        }
        let Some(core) = self.core.as_ref() else {
            return Err("not connected to core".into());
        };
        let tag = core.new_tag();
        let data = crate::keys::base64(&bytes);
        let notify = reply.is_none();
        self.pending.insert(tag, Pending::Put { address: address.to_string(), name: name.to_string(), reply });
        core.call(tag, "terminal.put", json!({"terminal": address, "name": name, "data": data}));
        if notify {
            self.set_notice(format!("uploading {name}…"));
        }
        Ok(())
    }

    /// Handles a file uploaded through the built-in HTTP upload page.
    pub(crate) fn handle_http_upload(
        &mut self,
        name: String,
        bytes: Vec<u8>,
        reply: std::sync::mpsc::Sender<Result<crate::put::UploadReceipt, String>>,
    ) -> bool {
        let Some(address) = self.focused_address() else {
            let msg = "no focused terminal".to_string();
            if let Some(server) = self.upload.as_mut() {
                server.record(crate::put::UploadRecord {
                    name,
                    terminal: String::new(),
                    path: String::new(),
                    bytes: 0,
                    error: Some(msg.clone()),
                });
            }
            let _ = reply.send(Err(msg));
            return true;
        };
        if bytes.len() > crate::put::MAX_BYTES {
            let msg = format!("{name} is larger than {} MB", crate::put::MAX_BYTES >> 20);
            if let Some(server) = self.upload.as_mut() {
                server.record(crate::put::UploadRecord {
                    name,
                    terminal: address,
                    path: String::new(),
                    bytes: 0,
                    error: Some(msg.clone()),
                });
            }
            let _ = reply.send(Err(msg));
            return true;
        }
        if self.core.is_none() {
            let msg = "not connected to core".to_string();
            let _ = reply.send(Err(msg));
            return true;
        }
        let _ = self.put_bytes(&address, &name, bytes, Some(reply));
        true
    }

    /// Types text into the shown terminal, bracketed when it asked.
    pub(crate) fn paste_text(&mut self, text: String) -> bool {
        let Some(address) = self.focused_address() else { return false };
        self.paste_raw_into(&address, &text)
    }

    /// Types text into `address`, bracketed when it asked.
    pub(crate) fn paste_raw_into(&mut self, address: &str, text: &str) -> bool {
        let Some(view) = self.views.get(address) else { return false };
        let bytes = if view.screen.dec_mode(2004) {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.as_bytes().to_vec()
        };
        if let Some(core) = self.core.as_ref() {
            if view.channel.is_none() {
                return false;
            }
            view.input(core, &bytes);
        }
        true
    }
}

/// Matches a filename against a simple glob with `*` wildcards (for ssh Include).
fn simple_glob(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let Some(mut rest) = name.strip_prefix(parts[0]) else { return false };
    let last = parts[parts.len() - 1];
    let Some(trimmed) = rest.strip_suffix(last) else { return false };
    rest = trimmed;
    for mid in &parts[1..parts.len() - 1] {
        let Some(pos) = rest.find(mid) else { return false };
        rest = &rest[pos + mid.len()..];
    }
    true
}

/// The folder a typed path names, as a person wrote it: `~` is home, and a
/// relative path is from home too. A folder that isn't there is the dialog's
/// error, not a spawn failure. Empty means this machine's home.
pub(crate) fn folder_here(path: &str) -> Result<String, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let full = if path.is_empty() || path == "~" {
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

/// The clipboard's text, from the first helper that has one.
pub(crate) fn read_clipboard() -> Option<String> {
    for (prog, args) in [
        ("wl-paste", &["--no-newline"][..]),
        ("xclip", &["-selection", "clipboard", "-o"][..]),
        ("pbpaste", &[][..]),
        ("powershell", &["-NoProfile", "-Command", "Get-Clipboard"][..]),
    ] {
        let Ok(out) = std::process::Command::new(prog).args(args).output() else { continue };
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panels_layout_commands_show_the_one_panel_this_window_has() {
        // No pane to read, so the panel stays closed; the commands still
        // accept the app's names and say nothing false.
        let mut app = App::new();
        app.run_action(Action::new("layout.hide").with("id", "panel"));
        assert!(matches!(app.panel, crate::app::Panel::None));
        app.run_action(Action::new("layout.select").with("stack", "panel-body").with("child", "nope"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("no panel called nope")), "{:?}", app.notice);
        let mut app = App::new();
        app.run_action(Action::new("layout.hide").with("id", "sidebar"));
        assert!(!app.sidebar_open, "the sidebar hides");
        app.run_action(Action::new("layout.show").with("id", "sidebar"));
        assert!(app.sidebar_open, "and shows");
        app.run_action(Action::new("layout.show").with("id", "nope"));
        assert!(
            app.notice.as_deref().is_some_and(|n| n.contains("no part called nope")),
            "an unknown part is reported"
        );
    }

    #[test]
    fn forgetting_a_machine_asks_first_and_a_rename_asks_for_a_name() {
        let mut app = App::new();
        app.run_action(Action::new("machine.rm").with("machine", "box"));
        let confirm = app.confirm.as_ref().expect("the question");
        assert!(confirm.title.contains("box"), "{}", confirm.title);
        assert_eq!(confirm.yes.name, "machine.rm");
        assert_eq!(confirm.yes.str("machine"), Some("box"));
        assert_eq!(confirm.yes.bool("confirmed"), Some(true), "yes runs it confirmed");
        // A rename with no new name opens the field, as the app's does.
        let mut app = App::new();
        app.run_action(Action::new("machine.rename").with("machine", "box"));
        let prompt = app.prompt.as_ref().expect("the field");
        assert!(matches!(prompt.kind, Ask::Rename(Rename::Machine(_))));
    }

    #[test]
    fn machine_mosh_refuses_via_machines_and_validates_targets_in_prompt() {
        let mut app = App::new();
        app.ssh_config = Some(std::path::PathBuf::from("/no/such/ssh/config"));
        app.model.machines.insert(
            "tunnel".into(),
            crate::model::Machine {
                name: "tunnel".into(),
                target: "sh -c".into(),
                via: true,
                ..Default::default()
            },
        );
        app.run_action(Action::new("machine.mosh").with("target", "tunnel"));
        assert!(
            app.notice.as_deref().is_some_and(|n| n.contains("custom command")),
            "a --via machine explains why mosh cannot use it: {:?}",
            app.notice
        );

        // No SSH machines and no ssh config: `machine.mosh` without a target opens the prompt.
        app.run_action(Action::new("machine.mosh"));
        assert!(matches!(app.prompt.as_ref().map(|p| &p.kind), Some(Ask::Mosh)));

        // Typing a malformed target keeps the dialog open with an inline error.
        if let Some(p) = app.prompt.as_mut() {
            p.text = "user@host:99999".into();
        }
        app.submit_prompt();
        let prompt = app.prompt.as_ref().expect("prompt stays open on bad target");
        assert!(prompt.error.as_deref().is_some_and(|e| e.contains("bad port")), "{:?}", prompt.error);

        // `Ask::Machine` routes `mosh://...` to mosh validation rather than SSH.
        app.ask(Ask::Machine, Action::new("machine.add"));
        if let Some(p) = app.prompt.as_mut() {
            p.text = "mosh://user@host:0".into();
        }
        app.submit_prompt();
        let prompt = app.prompt.as_ref().expect("prompt stays open on bad mosh URL");
        assert!(prompt.error.as_deref().is_some_and(|e| e.contains("bad port")), "{:?}", prompt.error);
    }

    #[test]
    fn a_typed_folder_is_checked_before_a_space_starts_in_it() {
        assert_eq!(folder_here("/tmp"), Ok("/tmp".into()), "an absolute folder that is there");
        let err = folder_here("/no/such/folder").unwrap_err();
        assert!(err.contains("no folder"), "{err}");
        // A path that is a file, not a folder: made here, because the obvious
        // `/etc/hostname` is Linux-only and macOS has no such file.
        let file = std::env::temp_dir().join(format!("hctui-a-file-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let err = folder_here(file.to_str().unwrap()).unwrap_err();
        std::fs::remove_file(&file).ok();
        assert!(err.contains("is a file"), "{err}");
        let home = std::env::var("HOME").unwrap();
        assert_eq!(folder_here("~"), Ok(home.clone()));
        assert_eq!(folder_here(""), Ok(home.clone()), "empty is the home folder");
        assert_eq!(folder_here("/tmp/"), Ok("/tmp".into()));
    }

    #[test]
    fn a_new_tab_or_split_without_a_folder_starts_where_its_terminal_is() {
        let mut app = App::new();
        let pane = |id: &str, terminal: &str| crate::layout::Pane {
            id: id.into(),
            terminal: terminal.into(),
            size: Default::default(),
            name: String::new(),
        };
        let mut space =
            crate::workspace::Space::new("sp1", "", "/space", None, Tab::new("tb1", "", pane("p1", "t1")));
        space.tabs.push(Tab::new("tb2", "", pane("p2", "t2")));
        app.ws.add_space(space);
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert(
            "t1".into(),
            crate::model::Terminal { address: "t1".into(), cwd: "/repo".into(), ..Default::default() },
        );
        app.model.terminals.insert(
            "t2".into(),
            crate::model::Terminal { address: "t2".into(), cwd: "/split".into(), ..Default::default() },
        );

        let new_tab = Place::NewTab { space: "sp1".into(), name: String::new(), focus: true };
        assert_eq!(app.folder_for(&new_tab), Some("/repo".into()), "a new tab uses the focused terminal's folder");
        let split = Place::Split { pane: "p2".into(), axis: crate::layout::Axis::Row };
        assert_eq!(app.folder_for(&split), Some("/split".into()), "a split uses the pane it splits");
        app.model.terminals.get_mut("t1").unwrap().cwd.clear();
        assert_eq!(app.folder_for(&new_tab), Some("/space".into()), "without one, the space's folder");
    }

    #[test]
    fn workspace_commands_cover_navigation_renaming_settling_resizing_swapping_and_errors() {
        let mut app = App::new();
        let pane = |id: &str, t: &str| crate::layout::Pane { id: id.into(), terminal: t.into(), size: Default::default(), name: String::new() };
        let mut sp1 = crate::workspace::Space::new("sp1", "alpha", "/alpha", None, Tab::new("tb1", "one", pane("p1", "t1")));
        sp1.tabs.push(Tab::new("tb2", "two", pane("p2", "t2")));
        sp1.tabs.push(Tab::new("tb3", "three", pane("p3", "t3")));
        let sp2 = crate::workspace::Space::new("sp2", "beta", "/beta", None, Tab::new("tb4", "four", pane("p4", "t4")));
        let sp_r1 = crate::workspace::Space::new("vps/sr1", "r1", "/r1", Some("vps".into()), Tab::new("vps/tr1", "rt1", pane("vps/pr1", "vps/t1")));
        let sp_r2 = crate::workspace::Space::new("vps/sr2", "r2", "/r2", Some("vps".into()), Tab::new("vps/tr2", "rt2", pane("vps/pr2", "vps/t2")));
        app.ws.spaces = vec![sp1, sp2, sp_r1, sp_r2];
        app.ws.active = Some("sp1".into());
        for (addr, state) in [("t1", "working"), ("t2", "blocked"), ("t3", "idle"), ("t4", "done")] {
            app.model.terminals.insert(addr.into(), crate::model::Terminal { address: addr.into(), agent: "claude".into(), state: state.into(), live: true, ..Default::default() });
            let mut v = crate::term::View::new(addr, 40, 10);
            for i in 0..20 {
                v.feed(format!("line {i} hello world\r\n").as_bytes());
            }
            app.views.insert(addr.into(), v);
        }

        // space.select / next / prev / rename("") / move (including remote machine 1-based indexing!)
        app.run_action(Action::new("space.select").with("index", 2));
        assert_eq!(app.ws.active.as_deref(), Some("sp2"));
        app.run_action(Action::new("space.prev"));
        assert_eq!(app.ws.active.as_deref(), Some("sp1"));
        app.run_action(Action::new("space.next"));
        assert_eq!(app.ws.active.as_deref(), Some("sp2"));
        app.run_action(Action::new("space.rename").with("id", "sp2").with("name", ""));
        assert_eq!(app.ws.space_by_id("sp2").unwrap().name, "", "empty name clears custom space name");
        app.run_action(Action::new("space.move").with("id", "vps/sr2").with("index", 1));
        let vps_ids: Vec<&str> = app.ws.spaces.iter().filter(|s| s.machine.as_deref() == Some("vps")).map(|s| s.id.as_str()).collect();
        assert_eq!(vps_ids, ["vps/sr2", "vps/sr1"], "remote space.move uses 1-based index within its machine");

        // tab.close confirmation names the TARGET tab, not the active one.
        app.run_action(Action::new("space.select").with("id", "sp1"));
        app.run_action(Action::new("tab.close").with("id", "tb2"));
        assert!(app.confirm.as_ref().unwrap().title.contains("two"), "confirm names target tab: {:?}", app.confirm.as_ref().unwrap().title);
        app.run_action(Action::new("overlay.close"));
        assert!(app.confirm.is_none());

        // tab.rename("") clears tab name back to number; tab.settle / unsettle + tab.select skips settled.
        app.run_action(Action::new("tab.rename").with("id", "tb1").with("name", ""));
        assert_eq!(app.ws.tab("tb1").unwrap().name, "");
        app.run_action(Action::new("tab.settle").with("id", "tb2"));
        assert!(app.ws.tab("tb2").unwrap().settled.is_some());
        app.run_action(Action::new("tab.select").with("index", 2));
        assert_eq!(app.ws.space().unwrap().active.as_deref(), Some("tb3"), "tab.select skips settled tb2");
        app.run_action(Action::new("tab.unsettle").with("id", "tb2"));
        assert!(app.ws.tab("tb2").unwrap().settled.is_none());
        app.run_action(Action::new("tab.move").with("id", "tb1").with("by", 1));
        assert_eq!(app.ws.space().unwrap().tabs[1].id, "tb1");
        app.run_action(Action::new("tab.move").with("id", "tb1"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("needs index or by")));

        // pane.rename, pane.go, pane.resize, pane.swap, pane.focus, pane.zoom.
        app.ws.tab_mut("tb1").unwrap().root.split("p1", Axis::Row, crate::layout::Node::pane("p1b", "t1b"), "s1");
        app.run_action(Action::new("pane.focus").with("pane", "p1"));
        app.run_action(Action::new("pane.rename").with("pane", "p1").with("name", "build"));
        assert_eq!(app.ws.pane_of_id("p1").unwrap().name, "build");
        app.run_action(Action::new("pane.go").with("direction", "right"));
        assert_eq!(app.ws.focused().map(|p| p.id.as_str()), Some("p1b"));
        app.run_action(Action::new("pane.resize").with("pane", "p1").with("direction", "right"));
        app.run_action(Action::new("pane.swap").with("pane", "p1").with("direction", "right"));
        assert_eq!(app.ws.pane_of_id("p1").unwrap().terminal, "t1b");
        app.run_action(Action::new("pane.zoom").with("pane", "p1"));
        assert_eq!(app.ws.tab("tb1").unwrap().zoomed.as_deref(), Some("p1"));
        app.run_action(Action::new("pane.zoom").with("pane", "p1"));
        assert_eq!(app.ws.tab("tb1").unwrap().zoomed, None);

        // terminal.scroll / select_all / select / adjust_selection / clear_selection / send_key.
        app.run_action(Action::new("pane.focus").with("terminal", "t2"));
        app.run_action(Action::new("terminal.scroll").with("lines", -4));
        assert!(app.views["t2"].offset > 0);
        app.run_action(Action::new("terminal.scroll").with("to", "top"));
        assert!(app.views["t2"].offset >= 4);
        app.run_action(Action::new("terminal.scroll").with("to", "bottom"));
        assert_eq!(app.views["t2"].offset, 0);
        app.run_action(Action::new("terminal.scroll").with("pages", -0.5));
        assert!(app.views["t2"].offset > 0);
        app.run_action(Action::new("terminal.scroll").with("to", "middle"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("top or bottom")));
        app.run_action(Action::new("terminal.select_all"));
        assert!(app.selection.is_some());
        app.run_action(Action::new("terminal.clear_selection"));
        assert!(app.selection.is_none());
        app.run_action(Action::new("terminal.select").with("at", json!({"row": 0, "col": 0})).with("mode", "cell"));
        for dir in ["right", "down", "left", "up", "line_end", "line_start", "page_down", "page_up", "end", "home"] {
            app.run_action(Action::new("terminal.adjust_selection").with("direction", dir));
        }
        assert!(app.selection_grid.is_some());
        app.run_action(Action::new("terminal.send_key").with("keys", "ctrl-c"));
        app.run_action(Action::new("terminal.send_key").with("keys", "not-a-key"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("no key named")));

        // agent.next / prev / select / focus.
        app.run_action(Action::new("agent.select").with("index", 1));
        assert_eq!(app.focused_address().as_deref(), Some("t2"), "blocked agent is first");
        app.run_action(Action::new("agent.next"));
        assert_ne!(app.focused_address().as_deref(), Some("t2"));
        app.run_action(Action::new("agent.prev"));
        assert_eq!(app.focused_address().as_deref(), Some("t2"));
        app.run_action(Action::new("agent.focus").with("terminal", "t4"));
        assert_eq!(app.focused_address().as_deref(), Some("t4"));

        // Window/app/layout/theme/reopen honest answers & toggles.
        app.run_action(Action::new("space.reopen"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("no closed space")));
        app.run_action(Action::new("app.theme").with("name", "nope"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("no theme nope")));
        app.run_action(Action::new("app.zoom_in"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("terminal")));
        app.run_action(Action::new("window.minimize"));
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("terminal")));
        app.run_action(Action::new("layout.toggle").with("id", "agents"));
        assert!(!app.agents_open);
        app.run_action(Action::new("layout.resize").with("id", "sidebar").with("px", 42));
        assert_eq!(app.sidebar_width, 42);
        app.run_action(Action::new("window.close"));
        assert!(app.quitting());
    }

    #[test]
    fn ssh_hosts_expands_glob_includes() {
        let dir = std::env::temp_dir().join(format!("hctui-ssh-glob-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ssh_dir = dir.join(".ssh");
        let conf_d = ssh_dir.join("config.d");
        std::fs::create_dir_all(&conf_d).unwrap();
        std::fs::write(ssh_dir.join("config"), "Include config.d/*.conf\nHost mainbox\n").unwrap();
        std::fs::write(conf_d.join("a.conf"), "Host alpha\n").unwrap();
        std::fs::write(conf_d.join("b.conf"), "Host beta\n").unwrap();
        std::fs::write(conf_d.join("ignore.txt"), "Host ignored\n").unwrap();

        let mut app = App::new();
        app.ssh_config = Some(ssh_dir.join("config"));
        assert_eq!(app.ssh_hosts(), ["mainbox", "alpha", "beta"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remote_new_space_prompt_skips_local_folder_check() {
        let mut app = App::new();
        app.run_action(Action::new("space.new").with("machine", "devbox"));
        let prompt = app.prompt.as_mut().expect("remote New space prompt");
        assert_eq!(prompt.kind, Ask::NewSpace(Some("devbox".into())));
        prompt.text = "/only/exists/on/devbox".into();
        app.submit_prompt();
        // Must not fail with local `no folder /only/exists/on/devbox` — it reaches spawn_terminal.
        assert_eq!(
            app.prompt.as_ref().and_then(|p| p.error.as_deref()),
            Some("not connected to core")
        );
    }

    #[test]
    fn terminal_goal_command_sets_prompts_and_clears_note() {
        let mut app = App::new();
        let pane = crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() };
        app.ws.add_space(crate::workspace::Space::new("sp1", "hctui", "/repo", None, Tab::new("tb1", "", pane)));
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert(
            "t1".into(),
            crate::model::Terminal { address: "t1".into(), agent: "claude".into(), state: "done".into(), live: true, ..Default::default() },
        );

        // Setting via action args updates `hctui.goal` and normalizes whitespace.
        app.run_action(Action::new("terminal.goal").with("terminal", "t1").with("goal", "  修复  拖拽重排 \n 误触发 "));
        assert_eq!(app.model.terminals["t1"].goal(), Some("修复 拖拽重排 误触发"));

        // Running without `goal` opens a pre-filled `Set note / goal` prompt.
        app.run_action(Action::new("terminal.goal").with("terminal", "t1"));
        let prompt = app.prompt.as_ref().expect("prompt opened");
        assert_eq!(prompt.title, "Set note / goal");
        assert_eq!(prompt.text, "修复 拖拽重排 误触发");
        assert_eq!(prompt.kind, Ask::Goal { address: "t1".into() });

        // Submitting updated text updates the label; submitting empty clears it.
        app.prompt.as_mut().unwrap().text = "上线前回归检查".into();
        app.submit_prompt();
        assert!(app.prompt.is_none());
        assert_eq!(app.model.terminals["t1"].goal(), Some("上线前回归检查"));

        app.run_action(Action::new("terminal.goal").with("terminal", "t1").with("goal", "   "));
        assert_eq!(app.model.terminals["t1"].goal(), None);
    }
}
