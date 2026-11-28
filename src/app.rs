//! The window's state and its loop: keys, core messages, redraws.

use crossterm::event::{self, Event, KeyCode, KeyEvent};
use ratatui::layout::Rect;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::chat::{self, Block as ChatBlock, Transcript};
use crate::core::{CLOSE, Core, DATA, Msg, RpcError};
use crate::model::{Machine, Model, Saved, Terminal};
use crate::term::View;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus {
    Pane,
    Composer,
    Agents,
    Tabs,
}

/// Where a click landed, as the last draw laid the window out.
#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    Space(usize),
    /// An agent row in the sidebar: the terminal it opens.
    AgentRow(String),
    Tab(usize),
    Pane,
    Composer,
    /// The Chat / Terminal switch at the tab bar's right end.
    Chat,
    Terminal,
    /// The `+ New space` row under the spaces.
    NewSpace,
    /// A machine's `+`: a new space there.
    NewSpaceOn(Option<String>),
    /// `+ Add machine` under the spaces.
    AddMachine,
    /// `+ ^N` at the tab bar's right end.
    NewTab,
    /// The sidebar's Spaces / Agents tabs.
    AgentsTab,
    /// The `quit` button at the status line's right end.
    Quit,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RightSide {
    Terminal,
    Chat,
}

/// A request whose answer the UI waits for.
pub(crate) enum Pending {
    Attach {
        address: String,
    },
    Run {
        folder: String,
    },
    /// A machine being added; its name is the answer's.
    Machine,
    List,
    Machines,
    Other,
}

/// What the app shows besides the panes.
pub struct Prompt {
    pub title: String,
    /// What the field already holds; the cursor starts after it.
    pub text: String,
    pub cursor: usize,
    /// What it says under the field: what is being asked for.
    pub hint: String,
    /// Why the last Enter didn't run: the dialog stays open to be fixed.
    pub error: Option<String>,
    /// A prefilled answer, picked out: typing replaces it, as a dialog does.
    pub select_all: bool,
    pub kind: PromptKind,
}

#[derive(Default, Clone, PartialEq, Debug)]
pub enum PromptKind {
    /// A command line for a new tab here (`terminal.run` with `line`).
    #[default]
    Command,
    /// A machine to add (`machine.add`): how ssh reaches it.
    Machine,
    /// A space on `machine` (`None`: this computer): the folder it starts in,
    /// empty for the focused space's folder (or that machine's home).
    Space(Option<String>),
}

pub struct App {
    /// The core; None until the window connects (tests build one without).
    pub core: Option<Core>,
    pub model: Model,
    pub views: HashMap<String, View>,
    pub channels: HashMap<u32, String>,
    pub focus: Focus,
    pub right: RightSide,
    /// The sidebar row the keyboard is on.
    pub sidebar_cursor: Option<Hit>,
    pub tab_cursor: Option<usize>,
    pub composer: String,
    pub composer_at: usize,
    pub prompt: Option<Prompt>,
    /// The `^K` palette: its query, and the row picked.
    pub search: Option<String>,
    pub search_pick: Option<usize>,
    /// The sidebar's rows as last drawn, top to bottom: what ↑↓ walk.
    pub sidebar_rows: Vec<Hit>,
    /// `?`: the keys and the mouse, over everything.
    pub help: bool,
    /// `^E` in the chat: each tool call on its own row instead of a count.
    pub show_tools: bool,
    /// One line at the bottom: what just happened.
    pub notice: Option<String>,
    pub(crate) pending: HashMap<u64, Pending>,
    chats: HashMap<String, Transcript>,
    pub(crate) quit: bool,
    /// When the core was last heard from; a silence means it went away.
    last_list: Instant,
    last_machines: Instant,
    last_chat: Instant,
    /// When each agent's session was last looked for again: a new session is
    /// a new file, and the chat must follow it.
    last_refind: HashMap<String, Instant>,
    /// Where clicks land, from the last draw.
    pub hits: Vec<(Hit, Rect)>,
    /// The pane drag in progress: the cell it started on.
    pub drag: Option<(u16, u16)>,
    /// The text selection shown in the pane, as screen cells.
    pub selection: Option<((u16, u16), (u16, u16))>,
}

impl Default for App {
    fn default() -> App {
        App::new()
    }
}

impl App {
    pub fn new() -> App {
        App {
            core: None,
            model: Model::default(),
            views: HashMap::new(),
            channels: HashMap::new(),
            focus: Focus::Pane,
            right: RightSide::Terminal,
            sidebar_cursor: None,
            tab_cursor: None,
            composer: String::new(),
            composer_at: 0,
            prompt: None,
            search: None,
            search_pick: None,
            sidebar_rows: Vec::new(),
            help: false,
            show_tools: false,
            notice: None,
            pending: HashMap::new(),
            chats: HashMap::new(),
            quit: false,
            last_list: Instant::now(),
            last_machines: Instant::now(),
            last_chat: Instant::now(),
            last_refind: HashMap::new(),
            hits: Vec::new(),
            drag: None,
            selection: None,
        }
    }

    /// Connects the core: every call after this one reaches it.
    pub fn connect(&mut self, tx: std::sync::mpsc::Sender<Msg>) -> Result<(), String> {
        self.connect_with(tx, std::env::vars_os())
    }

    /// `connect`, with the environment `hc` runs in (a test names its own
    /// session, so it never reaches the machine's core).
    pub fn connect_with(
        &mut self,
        tx: std::sync::mpsc::Sender<Msg>,
        env: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    ) -> Result<(), String> {
        self.core = Some(Core::connect_with(tx, env)?);
        Ok(())
    }

    /// Loads the terminals and the saved layout.
    pub fn start(&mut self) {
        let saved = self.load_saved();
        match self.core().call_sync("terminal.list", json!({"all": false})) {
            Ok(list) => {
                self.absorb_list(&list);
                if let Some(saved) = saved {
                    self.restore(saved);
                } else {
                    self.group_by_folder();
                }
                self.attach_all();
            }
            Err(e) => self.notice = Some(format!("cannot list terminals: {}", e.message)),
        }
        // The full machine records, not just the names the terminal list gives.
        if let Ok(list) = self.core().call_sync("machine.list", json!({})) {
            self.absorb_machines(&list["machines"]);
        }
        self.subscribe();
    }

    /// The connected core. Every caller but `connect` runs after it.
    pub fn core(&self) -> &Core {
        self.core.as_ref().expect("connected")
    }

    /// Hears every fact change (status, turn, title, exit) as it happens,
    /// instead of only seeing what a poll catches.
    fn subscribe(&mut self) {
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Other);
        self.core().call(tag, "events.subscribe", json!({}));
    }

    /// The machines this core reaches, as `terminal.list` and `machine.list`
    /// both report them.
    fn absorb_machines(&mut self, list: &Value) {
        let Some(list) = list.as_array() else { return };
        self.model.machines.clear();
        for record in list {
            let m = Machine::from_record(record);
            if !m.name.is_empty() {
                self.model.machines.insert(m.name.clone(), m);
            }
        }
    }

    fn absorb_list(&mut self, list: &Value) {
        for record in list["terminals"].as_array().into_iter().flatten() {
            let t = Terminal::from_record(record);
            self.model.terminals.insert(t.address.clone(), t);
        }
    }

    /// Terminals that are live but not in any space get one, so the list and
    /// the window agree after `hc run` from elsewhere.
    fn place_new(&mut self) {
        let placed: Vec<String> =
            self.model.spaces.iter().flat_map(|s| s.tabs.iter()).flat_map(|t| t.panes.iter().cloned()).collect();
        let fresh: Vec<Terminal> =
            self.model.terminals.values().filter(|t| t.live && !placed.contains(&t.address)).cloned().collect();
        for t in fresh {
            self.model.place(&t.address, t.label(), &t.cwd);
            self.attach(&t.address);
        }
    }

    /// One space per folder on each machine, one tab per terminal, in the
    /// order the core lists them.
    fn group_by_folder(&mut self) {
        let terminals: Vec<Terminal> = self.model.terminals.values().cloned().collect();
        let mut order: Vec<(Option<String>, String)> = Vec::new();
        for t in &terminals {
            let key = (crate::model::machine_of(&t.address).map(str::to_owned), t.cwd.clone());
            if !order.contains(&key) {
                order.push(key);
            }
        }
        if order.is_empty() {
            return;
        }
        order.sort();
        self.model.spaces.clear();
        for (machine, folder) in order {
            let mut space = crate::model::Space {
                name: crate::model::folder_name(&folder),
                folder: folder.clone(),
                machine: machine.clone(),
                tabs: Vec::new(),
                active: 0,
            };
            for t in terminals
                .iter()
                .filter(|t| t.cwd == folder && crate::model::machine_of(&t.address).map(str::to_owned) == machine)
            {
                space.tabs.push(crate::model::Tab::new(t.label(), &t.address));
            }
            self.model.spaces.push(space);
        }
        self.model.active = 0;
    }

    fn restore(&mut self, saved: Saved) {
        self.model.restore(saved);
        // Terminals that are gone leave their tabs behind.
        let live: Vec<String> = self.model.terminals.keys().cloned().collect();
        for space in &mut self.model.spaces {
            for tab in &mut space.tabs {
                tab.panes.retain(|a| live.contains(a));
                tab.focused = tab.focused.min(tab.panes.len().saturating_sub(1));
            }
            space.tabs.retain(|t| !t.panes.is_empty());
            space.active = space.active.min(space.tabs.len().saturating_sub(1));
        }
        self.model.spaces.retain(|s| !s.tabs.is_empty());
        self.model.active = self.model.active.min(self.model.spaces.len().saturating_sub(1));
        if self.model.spaces.is_empty() {
            self.group_by_folder();
        }
    }

    fn attach_all(&mut self) {
        let addresses: Vec<String> = self.model.ordered().iter().map(|t| t.address.clone()).collect();
        for address in addresses {
            self.attach(&address);
        }
    }

    /// Makes sure a view exists for `address` and is streaming.
    pub fn attach(&mut self, address: &str) {
        if self.views.contains_key(address) {
            return;
        }
        let mut view = View::new(address, 120, 40);
        if self.core.is_some()
            && let Some(tag) = view.attach(self.core())
        {
            self.pending.insert(tag, Pending::Attach { address: address.into() });
        }
        self.views.insert(address.into(), view);
    }

    /// The view for a terminal, made and attached on first use.
    pub fn view_mut(&mut self, address: &str, cols: u16, rows: u16) -> &mut View {
        if !self.views.contains_key(address) {
            self.attach(address);
        }
        let core = self.core.as_ref();
        let view = self.views.get_mut(address).expect("just attached");
        if let Some(core) = core {
            view.resize(core, cols, rows);
        }
        view
    }

    /// Why the chat has nothing to draw, when it has nothing: None once there
    /// is a transcript with a turn in it. A program that failed on its screen
    /// is what the chat says, since that is the news.
    pub fn chat_missing(&mut self, address: &str) -> Option<chat::Missing> {
        let (agent, cwd) = {
            let t = self.model.terminals.get(address)?;
            (t.agent.clone(), t.cwd.clone())
        };
        if let Some(transcript) = self.chats.get(address)
            && !transcript.blocks.is_empty()
        {
            return None;
        }
        // What the program printed that reads as an error: the reason a chat
        // is empty is usually on the terminal, not in a file.
        if let Some(view) = self.views.get_mut(address) {
            let screen = view.frame().lines().join("\n");
            if let Some(failure) = chat::failure(&screen) {
                return Some(chat::Missing::Failed { what: failure });
            }
        }
        Some(chat::Transcript::missing(&agent, &cwd))
    }

    pub fn chat_blocks(&mut self, address: &str) -> Vec<ChatBlock> {
        let Some(t) = self.model.terminals.get(address) else {
            return Vec::new();
        };
        let (agent, cwd) = (t.agent.clone(), t.cwd.clone());
        if !self.chats.contains_key(address) {
            match Transcript::find(&agent, &cwd) {
                Some(t) => {
                    self.chats.insert(address.into(), t);
                }
                None => return Vec::new(),
            }
        }
        // A session the agent has left behind (a new session is a new file)
        // is followed to the newest one; the scan is not on every poll.
        let look = self.last_refind.get(address).is_none_or(|at| at.elapsed() > Duration::from_secs(2));
        if look {
            self.last_refind.insert(address.into(), Instant::now());
            if let Some(transcript) = self.chats.get_mut(address) {
                transcript.refind(&agent, &cwd);
            }
        }
        let transcript = self.chats.get_mut(address).expect("just found");
        transcript.poll();
        let mut blocks = if self.show_tools { transcript.blocks.clone() } else { chat::blocks(&transcript.blocks) };
        // A finished turn gets its time, as the app stamps it.
        if let Some(t) = self.model.terminals.get(address)
            && t.state != "working"
            && t.status_ms > 0
        {
            blocks.push(ChatBlock::Time(chat::clock(t.status_ms)));
        }
        blocks
    }

    /// The composer's text, and where the cursor sits in a box `width` wide.
    /// The model the focused agent runs, as its transcript names it.
    pub fn focused_model(&self) -> Option<String> {
        let address = self.model.focused_address()?;
        self.chats.get(&address)?.model.clone()
    }

    pub fn composer_lines(&self, width: u16) -> (String, (u16, u16)) {
        (self.composer.clone(), cursor_in(&self.composer, self.composer_at, width))
    }

    /// Whether the composer draws the terminal's cursor: whenever it has the
    /// keys, so an empty field still looks like it takes typing.
    pub fn composer_has_cursor(&self) -> bool {
        self.focus == Focus::Composer
    }

    // ---- core messages ---------------------------------------------------

    /// Applies one core message. True when the screen changed.
    pub fn message(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Notification(v) => self.notification(&v),
            Msg::Stream { channel, kind, payload } => self.stream(channel, kind, payload),
            Msg::Reply { tag, result } => self.reply(tag, result),
            Msg::Lost => {
                self.notice = Some("lost the core; its programs keep running. Retrying…".into());
                true
            }
        }
    }

    fn notification(&mut self, v: &Value) -> bool {
        let params = &v["params"];
        match v["method"].as_str() {
            Some("event") => {
                let address = params["terminal"].as_str().unwrap_or_default().to_string();
                let kind = params["type"].as_str().unwrap_or_default();
                let data = &params["data"];
                match kind {
                    "status" => {
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.state = data["status"]["state"].as_str().unwrap_or_default().into();
                            t.status_ms = now_ms();
                        }
                        true
                    }
                    "turn" => {
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.turn = data["turn"].as_u64().unwrap_or(t.turn);
                            t.status_ms = now_ms();
                        }
                        true
                    }
                    "title" => {
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.title = data["title"].as_str().unwrap_or_default().into();
                        }
                        false
                    }
                    "created" | "restarted" | "lost" | "finished" | "removed" => {
                        if let Some(record) = data["record"].as_object() {
                            let t = Terminal::from_record(&Value::Object(record.clone()));
                            self.model.terminals.insert(t.address.clone(), t);
                        } else if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.live = kind == "created" || kind == "restarted";
                        }
                        if kind == "removed" {
                            self.views.remove(&address);
                            self.chats.remove(&address);
                            self.model.remove(&address);
                        }
                        kind != "title"
                    }
                    _ => false,
                }
            }
            Some("missed") => {
                if let Some(list) = params["terminals"].as_array() {
                    for record in list {
                        let t = Terminal::from_record(record);
                        self.model.terminals.insert(t.address.clone(), t);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn stream(&mut self, channel: u32, kind: u8, payload: Vec<u8>) -> bool {
        let Some(address) = self.channels.get(&channel).cloned() else {
            return false;
        };
        let Some(view) = self.views.get_mut(&address) else {
            return false;
        };
        match kind {
            DATA => {
                view.feed(&payload);
                // The program's queries (colors, sizes) are answered by the
                // local screen; it must hear the answers, as a terminal would.
                let answers = view.screen.take_responses();
                if let Some(core) = self.core.as_ref() {
                    view.answer(core, &answers);
                }
                // OSC 52: what the program copied, on this machine's clipboard.
                if let Some(text) = view.screen.take_clipboard() {
                    crate::keys::copy(&text);
                }
                true
            }
            CLOSE => {
                let reason = serde_json::from_slice::<Value>(&payload).ok();
                view.ended =
                    Some(reason.and_then(|r| r["reason"].as_str().map(Into::into)).unwrap_or_else(|| "ended".into()));
                view.channel = None;
                self.channels.remove(&channel);
                true
            }
            _ => false,
        }
    }

    fn reply(&mut self, tag: u64, result: Result<Value, RpcError>) -> bool {
        match self.pending.remove(&tag) {
            Some(Pending::Attach { address }) => {
                let Some(view) = self.views.get_mut(&address) else {
                    return false;
                };
                match result {
                    Ok(v) => {
                        let channel = v["channel"].as_u64().unwrap_or(0) as u32;
                        view.attached(channel, v["automatic_input"].as_bool().unwrap_or(false));
                        self.channels.insert(channel, address);
                        // The core answers with the size it now has.
                        let cols = v["terminal"]["cols"].as_u64().unwrap_or(0) as u16;
                        let rows = v["terminal"]["rows"].as_u64().unwrap_or(0) as u16;
                        if cols > 0 && rows > 0 {
                            view.size = (cols, rows);
                            view.screen.resize(cols, rows);
                        }
                        true
                    }
                    Err(e) => {
                        self.notice = Some(format!("cannot show {address}: {}", e.message));
                        view.ended = Some(e.message);
                        true
                    }
                }
            }
            Some(Pending::Run { folder }) => match result {
                Ok(v) => {
                    let record = &v;
                    let t = Terminal::from_record(record);
                    let address = t.address.clone();
                    if !address.is_empty() {
                        // An unnamed terminal's tab is named after its folder.
                        let name = t.name.clone();
                        let folder = if t.cwd.is_empty() { folder } else { t.cwd.clone() };
                        self.model.terminals.insert(address.clone(), t);
                        self.model.place(&address, &name, &folder);
                        self.attach(&address);
                    }
                    true
                }
                Err(e) => {
                    self.notice = Some(format!("cannot start it: {}", e.message));
                    true
                }
            },
            Some(Pending::Machine) => {
                match result {
                    Ok(v) => {
                        let name = v["name"].as_str().unwrap_or_default().to_string();
                        let state = v["state"].as_str().unwrap_or_default().to_string();
                        self.notice = Some(format!("added {name} ({state})"));
                        // Its machines are listed again at once, so it shows.
                        self.last_machines = Instant::now() - Duration::from_secs(11);
                    }
                    Err(e) => self.notice = Some(format!("cannot add it: {}", e.message)),
                }
                true
            }
            Some(Pending::List) => {
                if let Ok(list) = result {
                    self.absorb_list(&list);
                    self.absorb_machines(&list["machines"]);
                    self.place_new();
                }
                false
            }
            Some(Pending::Machines) => {
                if let Ok(list) = result {
                    self.absorb_machines(&list["machines"]);
                    self.place_new();
                }
                true
            }
            Some(Pending::Other) => {
                if let Err(e) = result {
                    self.notice = Some(e.message);
                }
                true
            }
            None => false,
        }
    }

    // ---- timers ----------------------------------------------------------

    /// Work that happens on a clock: listing terminals, reading transcripts.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        if self.core.is_none() {
            return changed;
        }
        if self.last_list.elapsed() > Duration::from_secs(3) {
            self.last_list = Instant::now();
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::List);
            self.core().call(tag, "terminal.list", json!({"all": false}));
        }
        if self.last_machines.elapsed() > Duration::from_secs(10) {
            self.last_machines = Instant::now();
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::Machines);
            self.core().call(tag, "machine.list", json!({}));
        }
        if self.right == RightSide::Chat && self.last_chat.elapsed() > Duration::from_millis(700) {
            self.last_chat = Instant::now();
            if let Some(address) = self.model.focused_address() {
                self.chat_blocks(&address);
                changed = true;
            }
        }
        changed
    }

    pub fn quitting(&self) -> bool {
        self.quit
    }

    // ---- saving ----------------------------------------------------------

    /// Beside the core's state, one file per session (what `hc` calls it).
    fn saved_path() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")?;
        let state = std::env::var_os("XDG_STATE_HOME")
            .map_or_else(|| std::path::PathBuf::from(home).join(".local/state"), Into::into);
        let session = std::env::var("HC_SESSION").unwrap_or_else(|_| "default".into());
        Some(state.join("herdr-tui").join(format!("{session}.json")))
    }

    fn load_saved(&self) -> Option<Saved> {
        let path = Self::saved_path()?;
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    pub fn save(&self) {
        let Some(path) = Self::saved_path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.model.saved()) {
            let _ = std::fs::write(path, bytes);
        }
    }
}

impl Prompt {
    /// The picked-out prefilled answer goes, the way a dialog clears one
    /// before the next key lands.
    pub(crate) fn replace_selection(&mut self) {
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
        }
    }

    pub(crate) fn insert(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }

    pub(crate) fn backspace(&mut self) {
        if let Some(prev) = self.text[..self.cursor].chars().next_back() {
            self.cursor -= prev.len_utf8();
            self.text.remove(self.cursor);
        }
    }
}

/// Where byte `at` of `text` sits when wrapped at `width`: (column, row).
pub fn cursor_in(text: &str, at: usize, width: u16) -> (u16, u16) {
    let width = width.max(1) as usize;
    let (mut row, mut col) = (0, 0);
    for ch in text[..at.min(text.len())].chars() {
        if ch == '\n' {
            row += 1;
            col = 0;
            continue;
        }
        if col == width {
            row += 1;
            col = 0;
        }
        col += 1;
    }
    (col as u16, row as u16)
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The loop: draw, wait for a key or a core message, repeat.
pub fn run(mut app: App, rx: std::sync::mpsc::Receiver<Msg>) -> std::io::Result<()> {
    app.start();
    let mut terminal = ratatui::init();
    let _ = crossterm::execute!(
        std::io::stdout(),
        event::EnableBracketedPaste,
        event::EnableMouseCapture,
        crossterm::terminal::SetTitle("herdr-tui")
    );
    let mut dirty = true;
    while !app.quitting() {
        if dirty {
            terminal.draw(|f| crate::ui::draw(f, &mut app))?;
            dirty = false;
        }
        // A key, a resize or a mouse event for a moment; then the core's news.
        if event::poll(Duration::from_millis(30))? {
            match event::read()? {
                Event::Key(key) => dirty |= app.key(key, None),
                Event::Paste(text) => dirty |= app.key(KeyEvent::from(KeyCode::Null), Some(text)),
                Event::Mouse(m) => dirty |= app.mouse(m),
                Event::Resize(_, _) => dirty = true,
                _ => {}
            }
        }
        while let Ok(msg) = rx.try_recv() {
            dirty |= app.message(msg);
        }
        dirty |= app.tick();
    }
    app.save();
    if let Some(core) = app.core.as_mut() {
        core.shutdown();
    }
    let _ = crossterm::execute!(
        std::io::stdout(),
        event::DisableMouseCapture,
        event::DisableBracketedPaste,
        crossterm::terminal::SetTitle("")
    );
    ratatui::restore();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_composer_wraps_and_reports_its_cursor() {
        assert_eq!(cursor_in("hello world", 11, 20), (11, 0));
        assert_eq!(cursor_in("hello world", 11, 5), (1, 2), "a 5-column box wraps twice");
        assert_eq!(cursor_in("a\nb", 3, 5), (1, 1), "a newline starts a row");
    }
}
