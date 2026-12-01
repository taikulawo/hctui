//! The window's state and its loop: keys, core messages, redraws.
//!
//! Everything that changes the world is a [`crate::command::Action`], carried
//! out by [`App::run_action`]. Keys, clicks and dialogs only name one. The
//! spaces, tabs and pane trees come from the core's shared document, so every
//! Herdr client sees the same structure; what is local to this screen (which
//! space is shown, focus, zoom, settled tabs) is kept beside it.

use crossterm::event::{self, Event, KeyCode, KeyEvent};
use ratatui::layout::Rect;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

use crate::chat::{self, Block as ChatBlock, Transcript};
use crate::command::Action;
use crate::core::{CLOSE, Core, DATA, Msg, RpcError};
use crate::layout::{Axis, Pane};
use crate::model::{Machine, Model, Saved, Terminal};
use crate::term::View;
use crate::workspace::{Document, Space, Tab, Workspace};

/// The document name the desktop app uses for spaces, tabs and splits.
pub const DOC: &str = "herdr-app";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus {
    Pane,
    Composer,
    Agents,
    Tabs,
    Sidebar,
}

/// Where a click landed, as the last draw laid the window out.
#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    Space(String),
    /// An agent row in the sidebar: the terminal it opens.
    AgentRow(String),
    /// A sub-agent's row under its parent.
    SubRow(String),
    /// An agent's fold chevron: folds its sub-agents away or back.
    FoldAgent(String),
    Tab(String),
    /// A pane by its id.
    Pane(String),
    /// A pane's header line: dragging it swaps panes.
    PaneHeader(String),
    /// The divider between two panes of a tab: (tab, the divider's index).
    Divider(String, usize),
    Composer,
    /// The Chat / Terminal switch at the pane header's right end.
    Chat,
    Terminal,
    /// The `+ New space` row under the spaces.
    NewSpace,
    /// A machine's `+`: a new space there.
    NewSpaceOn(Option<String>),
    /// `+ Add machine` under the spaces.
    AddMachine,
    /// The tab bar's `+`: the new-tab menu.
    NewTab,
    /// A row of the new-tab menu, by its index.
    NewMenuRow(usize),
    /// The attention toast over the status line.
    Toast,
    /// A machine's login command, and its "programs stop at logout" warning.
    MachineLogin(String),
    MachineLogout(String),
    /// The pane header's split buttons.
    SplitRight,
    SplitDown,
    /// The pane header's zoom button.
    Zoom,
    /// The pane header's close button.
    ClosePane,
    /// A tab's `×`.
    CloseTab(String),
    /// An agent's pin button, drawn while the pointer is over its row.
    PinAgent(String),
    /// The agents panel's sort button: cycles priority / grouped by space.
    AgentsSort,
    /// A group's fold chevron in the agents panel.
    FoldGroup(String),
    /// A machine's header: show or hide its spaces.
    MachineHeader(Option<String>),
    /// The `quit` button at the status line's right end.
    Quit,
    /// A row of the command palette or a menu.
    Menu(usize),
    /// A field of a dialog.
    DialogField,
    /// A dialog's primary button.
    DialogOk,
    /// A dialog's cancel button.
    DialogCancel,
    /// The sidebar's footer: open the settings sheet.
    Settings,
    /// A machine's "reconnect" on its header: dial it again.
    MachineConnect(String),
    /// The tab bar's panel buttons.
    PanelFiles,
    PanelChanges,
    /// The panel's title `×`.
    PanelClose,
    /// A row of the Files panel: its path, and whether it is a folder.
    FileEntry(String, bool),
    /// A row of the Changes panel.
    ChangeEntry(String),
    /// The Changes panel's commit message field.
    CommitField,
    /// The Changes panel's Commit button.
    CommitButton,
    /// The Files panel's `←` back from an open folder or a preview.
    FilesBack,
    /// A click on the peek's "keep" button.
    PeekKeep,
    /// A click on the peek's "go to" button, when the terminal has a pane.
    PeekGo,
    PeekClose,
    /// The `? help` hint on the status line.
    Help,
    /// A section tab in the settings sheet.
    SettingsTab(String),
    /// A theme choice in the settings sheet.
    SettingsTheme(String),
    /// The sounds toggle in the settings sheet.
    SettingsSounds,
    /// The reload-config button in the settings sheet.
    SettingsReload,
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
    /// A terminal being started; it goes where the answer says.
    Run {
        place: Place,
    },
    /// A machine being added; its name is the answer's.
    Machine,
    /// A document read: (machine, version this screen last wrote).
    ReadDoc {
        machine: Option<String>,
    },
    /// A document write's answer: the version it landed at.
    WriteDoc {
        machine: Option<String>,
        document: Document,
    },
    List,
    Machines,
    /// A label write: seen, pinned, where or right-click.
    Label {
        address: String,
    },
    /// Ending a terminal when its pane/tab/space closes or on `terminal.kill`.
    Kill {
        address: String,
    },
    /// The Files panel's listing, for a folder.
    Listing {
        path: String,
    },
    /// The Files panel's preview, for a file.
    FilePreview {
        path: String,
    },
    /// The Changes panel's status.
    Changes,
    /// The Changes panel's numstat.
    Numstat,
    /// A space's folder's branch, for the status line and the space's row.
    Branch {
        space: String,
    },
    /// The Changes panel's diff, for a file.
    Diff {
        path: String,
    },
    /// Which startable agents the new-tab menu's machine has: the answers,
    /// one line per program.
    Programs,
    /// The `events.subscribe` answer: the channel its notifications come on.
    Events,
    /// A worktree listing, for the open dialog: the checkouts and the repo.
    WorktreeList {
        folder: String,
        machine: Option<String>,
    },
    /// The Files tree's git marks: the changed files' statuses.
    FileMarks,
    /// A `git add -A` before a commit's `git commit`.
    CommitAdd {
        folder: String,
        machine: Option<String>,
        message: String,
    },
    /// The `git commit` answer: re-read the changes.
    Commit,
    /// A worktree being made: whether its branch already exists.
    WorktreeBranch {
        folder: String,
        machine: Option<String>,
        path: String,
        branch: String,
        exists: bool,
    },
    /// The chat composer's `terminal.send`: the text is held so a failed send
    /// puts it back in the box instead of silently dropping it.
    Send {
        address: String,
        text: String,
    },
    Other,
}

/// Where a terminal being started goes once the core names it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    /// A new space, then a new tab in it. `focus` false keeps the shown one.
    NewSpace { name: String, folder: String, machine: Option<String>, focus: bool },
    /// A new tab in this space. `focus` false adds it last without showing it.
    NewTab { space: String, name: String, focus: bool },
    /// Beside this pane in its tab.
    Split { pane: String, axis: Axis },
    /// A tab in the space on the terminal's machine: a kept sub-agent.
    Keep { space: Option<String> },
}

/// What a dialog is asking for, and what it will do with the answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// A folder for a new space; None: on this computer.
    NewSpace(Option<String>),
    /// A command (or empty, a shell) for a new tab.
    NewTab,
    /// A command for a pane split: right or down.
    Split(Axis),
    /// How ssh reaches a machine.
    Machine,
    /// A name: for a space, tab or pane.
    Rename(Rename),
    /// A branch for a new worktree of the focused folder's repo.
    WorktreeNew { folder: String, machine: Option<String> },
    /// A folder and a command for a terminal opened from the palette.
    TerminalOpen,
    /// A commit message for the Changes panel's folder.
    Commit { folder: String, machine: Option<String> },
    /// Run a command by name, with its arguments.
    Command(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rename {
    Space(String),
    Tab(String),
    Pane(String),
    Machine(String),
}

/// The dialog on screen: what it asks, the field, and why the last Enter
/// didn't run.
pub struct Prompt {
    pub title: String,
    pub text: String,
    pub cursor: usize,
    /// What it says under the field.
    pub hint: String,
    pub error: Option<String>,
    /// A prefilled answer, picked out: typing replaces it.
    pub select_all: bool,
    pub kind: Ask,
}

/// The palette: `commands` lists every command by name (^P); otherwise it is
/// the app's go-to picker over spaces, tabs and agents (^K).
pub struct Palette {
    pub query: String,
    pub pick: usize,
    pub commands: bool,
    /// The go-to picker's "earlier" fold: whether the quiet spaces are shown.
    pub show_earlier: bool,
}

/// The new-tab menu the tab bar's `+` opens, as the app's `new-menu` mod: a
/// plain terminal, then the agents the app's table knows (the installed ones
/// first), then a new space. Each row names the action it runs.
pub struct NewMenu {
    /// The agents offered, each with whether the machine has it.
    pub agents: Vec<(crate::programs::Agent, bool)>,
    /// Which row has the keyboard: 0 is the terminal, then the agents, then
    /// the new-space row last.
    pub pick: usize,
}

impl NewMenu {
    /// A menu with `installed` saying whether the machine has an agent.
    pub fn new(installed: impl Fn(&str) -> bool) -> NewMenu {
        NewMenu { agents: crate::programs::with_installed(installed), pick: 0 }
    }

    /// The rows in order: the terminal, the agents (installed first), a new
    /// space.
    pub fn rows(&self) -> Vec<NewRow> {
        let mut rows = vec![NewRow::Terminal];
        let mut agents: Vec<&(crate::programs::Agent, bool)> = self.agents.iter().collect();
        agents.sort_by_key(|(_, has)| !has);
        for (agent, has) in agents {
            rows.push(NewRow::Agent(*agent, *has));
        }
        rows.push(NewRow::NewSpace);
        rows.push(NewRow::NewWorktree);
        rows.push(NewRow::OpenWorktree);
        rows
    }

    /// The action a row runs.
    pub fn action(&self, pick: usize) -> Option<Action> {
        match self.rows().into_iter().nth(pick)? {
            NewRow::Terminal => Some(Action::new("tab.new").with("argv", serde_json::json!([]))),
            NewRow::Agent(agent, _) => Some(Action::new("tab.new").with("argv", serde_json::json!(agent.run))),
            NewRow::NewSpace => Some(Action::new("space.new")),
            NewRow::NewWorktree => Some(Action::new("worktree.new")),
            NewRow::OpenWorktree => Some(Action::new("worktree.open")),
        }
    }
}

/// One row of the new-tab menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NewRow {
    Terminal,
    Agent(crate::programs::Agent, bool),
    NewSpace,
    NewWorktree,
    OpenWorktree,
}

/// A menu under a click: the choices, the picked one, and where it sits.
pub struct Menu {
    pub title: String,
    pub items: Vec<(String, Action)>,
    pub pick: usize,
    pub at: Rect,
}

/// What the peek overlay shows: a terminal with no pane of its own, over the
/// tab. Keep gives it a tab; close leaves it running without a view.
pub struct Peek {
    pub address: String,
}

/// A toast: an agent needs you or finished, drawn for a few seconds, click to
/// go to it. The app's `toast` mod, in one line of the status bar.
pub struct Toast {
    pub title: String,
    pub detail: String,
    /// Where clicking it goes.
    pub address: String,
    /// Whether it is a "needs you" (red) or a "finished" (calm) one.
    pub blocked: bool,
    /// When it goes away, ms since the epoch.
    pub until: u64,
}

/// A question before something that ends terminals, with the action Enter
/// runs and the one Esc cancels.
pub struct Confirm {
    pub title: String,
    pub detail: String,
    pub yes: Action,
    /// Whether the yes button is picked (Enter runs it either way).
    pub pick: bool,
}

/// The right-hand panel the tab bar toggles.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Panel {
    /// No panel: the panes use the whole width.
    #[default]
    None,
    /// The focused pane's folder, read through the core.
    Files(FilesPanel),
    /// The folder's git status and a file's diff.
    Changes(ChangesPanel),
}

/// The Files panel: the root folder, what is open under it, and a preview.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesPanel {
    pub folder: String,
    pub machine: Option<String>,
    pub root: Vec<crate::files::Entry>,
    /// Folders opened, and their entries, by path.
    pub open: std::collections::BTreeMap<String, Vec<crate::files::Entry>>,
    /// The file being previewed: its path and its first lines.
    pub preview: Option<(String, String)>,
    /// Each changed file's git status (`??`, ` M`, ...), for the tree's marks.
    pub marks: std::collections::BTreeMap<String, String>,
    pub error: Option<String>,
}

/// The Changes panel: the folder's changed files and the one picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangesPanel {
    pub folder: String,
    pub machine: Option<String>,
    pub changes: Vec<crate::files::Change>,
    /// The file whose diff is shown.
    pub preview: Option<(String, String)>,
    pub error: Option<String>,
}

/// A terminal's find bar: the query and the match it is on.
pub struct Find {
    pub query: String,
    pub matches: Vec<crate::vt::Match>,
    pub at: usize,
}

pub struct App {
    /// The core; None until the window connects (tests build one without).
    pub core: Option<Core>,
    pub model: Model,
    pub ws: Workspace,
    /// The shared document, as this screen last saw it, per machine (`None`
    /// is this computer): what an edit is applied to before it is written.
    pub documents: BTreeMap<Option<String>, Document>,
    /// The document version each machine is at.
    pub versions: BTreeMap<Option<String>, u64>,
    /// Machines whose document this screen has not read yet.
    pub unread: Vec<Option<String>>,
    pub views: HashMap<String, View>,
    pub channels: HashMap<u32, String>,
    /// The channel `events.subscribe` sends status, turn and label news on.
    pub events_channel: Option<u32>,
    /// The tail of an events line split across DATA frames.
    events_partial: Vec<u8>,
    pub focus: Focus,
    pub right: RightSide,
    /// The sidebar row the keyboard is on.
    pub sidebar_cursor: Option<Hit>,
    pub tab_cursor: Option<String>,
    pub composer: String,
    pub composer_at: usize,
    pub prompt: Option<Prompt>,
    pub palette: Option<Palette>,
    pub menu: Option<Menu>,
    /// The new-tab menu the tab bar's `+` opens.
    pub new_menu: Option<NewMenu>,
    /// An agent needs you or finished: a toast over the status line.
    pub toast: Option<Toast>,
    /// Whether sounds play when an agent needs you or finishes (settings).
    pub sounds: bool,
    /// Where new worktrees go (`settings.json` `worktrees.directory`, else
    /// `~/.herdr/worktrees`).
    pub worktree_dir: Option<String>,
    pub peek: Option<Peek>,
    /// A question before something destructive, with the action that says yes.
    pub confirm: Option<Confirm>,
    /// The right-hand panel: none, Files or Changes.
    pub panel: Panel,
    /// Agents whose sub-agents are folded away, by address.
    pub folded_agents: std::collections::BTreeSet<String>,
    /// The terminal whose find bar is open, and its state.
    pub find: Option<(String, Find)>,
    /// The sidebar's rows as last drawn, top to bottom: what ↑↓ walk.
    pub sidebar_rows: Vec<Hit>,
    /// `?`: the keys and the mouse, over everything.
    pub help: bool,
    /// The help sheet's filter: type to narrow the key list.
    pub help_filter: String,
    /// The settings sheet: what the window shows and how it sounds.
    pub settings_open: bool,
    /// The settings sheet's section: look, alerts, machines.
    pub settings_section: String,
    /// `^E` in the chat: each tool call on its own row instead of a count.
    pub show_tools: bool,
    /// The Chat / Terminal side per terminal, so a peek keeps its choice.
    pub sides: HashMap<String, RightSide>,
    /// One line at the bottom: what just happened.
    pub notice: Option<String>,
    /// When the current notice appeared, so transient notices clear cleanly.
    notice_at: Option<Instant>,
    /// The bounding rect of the topmost open overlay, so clicking outside it
    /// dismisses the overlay.
    pub overlay_rect: Option<Rect>,
    /// Whether at least one `terminal.list` snapshot has been received.
    pub listed: bool,
    /// Terminals freshly started by this screen, protected briefly from being
    /// pruned before the core's list includes them.
    born: HashMap<String, Instant>,
    /// The shown space's folder's git branch, when it is in a repo.
    pub branch: Option<String>,
    /// Each space's folder's branch, by space id, for the row's tail.
    pub space_branches: std::collections::BTreeMap<String, String>,
    pub(crate) pending: HashMap<u64, Pending>,
    chats: HashMap<String, Transcript>,
    /// The chat transcript is re-read on a clock, not only on redraw: the file
    /// grows as the agent works without any core event, so a quiet window must
    /// still wake to read its tail.
    last_chat: Instant,
    /// When each agent's session file was last looked for again (a new session
    /// is a new file, and the chat follows it).
    last_refind: HashMap<String, Instant>,
    /// The chat's rendered lines, one per drawn row, rebuilt only when the
    /// transcript grows (or the window width changes), not every frame.
    chat_cache: HashMap<String, crate::ui::ChatRender>,
    /// The chat's scroll in rows from the bottom: 0 is pinned to the newest,
    /// and any manual scroll pauses the auto-follow until it returns to 0.
    chat_scroll: HashMap<String, usize>,
    /// The chat's body height in rows as last drawn, for page-at-a-time scroll.
    chat_viewport: HashMap<String, u16>,
    pub(crate) quit: bool,
    /// Where clicks land, from the last draw.
    pub hits: Vec<(Hit, Rect)>,
    /// The pane drag in progress: the cell it started on, and its pane.
    pub drag: Option<(String, (u16, u16))>,
    /// The text selection shown in the pane, as screen cells.
    pub selection: Option<((u16, u16), (u16, u16))>,
    /// A selection a command made (not a drag), with its anchor and moving
    /// end in grid coordinates, so it can be walked with `terminal.adjust_selection`.
    pub selection_grid: Option<((i32, u16), (i32, u16))>,
    /// The mode the command-made selection was marked in: `cell`, `word` or
    /// `line`, kept so `terminal.adjust_selection` re-marks it the same way.
    pub selection_mode: String,
    /// The divider being dragged: (tab, index), and the pixel it started at.
    pub divider_drag: Option<(String, usize, u16)>,
    /// A pane being dragged by its header, and the point it was picked up at:
    /// released over another pane, they swap.
    pub pane_drag: Option<(String, (u16, u16))>,
    /// A `herdr.seen` write this screen owes, per terminal, with the turn.
    seen_owed: HashMap<String, u64>,
    /// The `where` label last written, per terminal.
    where_written: HashMap<String, String>,
    /// Terminals this screen is closing: their labels still name a space, so
    /// adoption must not put them back while the core ends them.
    closing: std::collections::BTreeSet<String>,
    /// The last mouse position, for hover on the header's buttons.
    pub hover: Option<(u16, u16)>,
    /// The last left press: where and when, for a double-click.
    pub last_press: Option<((u16, u16), std::time::Instant)>,
    /// A tab picked up by a press, to reorder if released over another tab.
    pub tab_drag: Option<String>,
    /// A space picked up by a press, to reorder within its machine.
    pub space_drag: Option<String>,
    /// A pane shown another terminal by `terminal.show`: the one it had, to
    /// go back to.
    pub showing: HashMap<String, String>,
    /// A document write is in flight, per machine: an edit made meanwhile
    /// waits for its answer rather than racing it.
    writing: BTreeMap<Option<String>, bool>,
    /// A document write was asked for while one was in flight.
    write_again: BTreeMap<Option<String>, bool>,
    /// The theme's name (`graphite`, `ink`, `moss`, `paper`, `atom-one-dark`).
    pub theme: String,
    /// The person's `keys.json`: what each key does.
    pub keys: crate::config::Keys,
    /// Where `keys.json` and `settings.json` live: the environment the window
    /// was connected with, so a test's scratch home stays apart from the
    /// machine's.
    pub config_home: Option<std::path::PathBuf>,
    /// The `HOME` from the environment this window connected with, so
    /// transcript discovery stays inside a test's scratch home.
    pub home: Option<std::path::PathBuf>,
    /// The parts of the window that can be hidden.
    pub sidebar_open: bool,
    pub agents_open: bool,
    pub sidebar_width: u16,
    /// The machines whose sidebar group is folded.
    pub folded: std::collections::BTreeSet<String>,
    /// How the agents panel groups its rows: priority sections, or by space.
    pub agents_sort: crate::agents::Sort,
    /// The groups and agents folded in the agents panel, by `agents::Line` key.
    pub folded_agents_list: std::collections::BTreeSet<String>,
    /// The row with the pointer, for the pin button that shows on hover.
    pub agents_hover: Option<String>,
    /// The agents panel's rows as last drawn, top to bottom: what ↑↓ walk.
    pub agents_rows: Vec<Hit>,
    /// How far the spaces list is scrolled down, in rows, so the open space
    /// stays in view on a short window (the app scrolls it into view).
    pub sidebar_scroll: u16,
    /// The ssh config the machine-add menu reads; None: `~/.ssh/config`.
    pub ssh_config: Option<std::path::PathBuf>,
    /// Spaces closed this session, newest first, with the folder to reopen
    /// them in: the app's "recent spaces".
    pub recent_spaces: Vec<(String, String, Option<String>)>,
    /// The panel each space had open, so switching back restores it.
    pub space_panels: std::collections::BTreeMap<String, String>,
    /// Where each pane was last drawn, from the last frame: the dividers'
    /// hit areas and the peek's.
    pub pane_rects: Vec<(String, Rect)>,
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
            ws: Workspace::default(),
            documents: BTreeMap::new(),
            versions: BTreeMap::new(),
            unread: Vec::new(),
            views: HashMap::new(),
            channels: HashMap::new(),
            events_channel: None,
            events_partial: Vec::new(),
            focus: Focus::Pane,
            right: RightSide::Terminal,
            sidebar_cursor: None,
            tab_cursor: None,
            composer: String::new(),
            composer_at: 0,
            prompt: None,
            palette: None,
            menu: None,
            new_menu: None,
            toast: None,
            sounds: true,
            worktree_dir: None,
            peek: None,
            confirm: None,
            panel: Panel::None,
            folded_agents: std::collections::BTreeSet::new(),
            find: None,
            sidebar_rows: Vec::new(),
            help: false,
            help_filter: String::new(),
            settings_open: false,
            settings_section: "look".into(),
            show_tools: false,
            sides: HashMap::new(),
            notice: None,
            notice_at: None,
            overlay_rect: None,
            listed: false,
            born: HashMap::new(),
            branch: None,
            space_branches: std::collections::BTreeMap::new(),
            pending: HashMap::new(),
            chats: HashMap::new(),
            last_chat: Instant::now(),
            last_refind: HashMap::new(),
            chat_cache: HashMap::new(),
            chat_scroll: HashMap::new(),
            chat_viewport: HashMap::new(),
            quit: false,
            hits: Vec::new(),
            drag: None,
            selection: None,
            selection_grid: None,
            selection_mode: "cell".to_string(),
            divider_drag: None,
            pane_drag: None,
            seen_owed: HashMap::new(),
            where_written: HashMap::new(),
            closing: std::collections::BTreeSet::new(),
            hover: None,
            last_press: None,
            tab_drag: None,
            space_drag: None,
            showing: HashMap::new(),
            writing: BTreeMap::new(),
            write_again: BTreeMap::new(),
            theme: "graphite".into(),
            keys: crate::config::Keys::default(),
            config_home: None,
            home: None,
            sidebar_open: true,
            agents_open: true,
            sidebar_width: 30,
            folded: std::collections::BTreeSet::new(),
            agents_sort: crate::agents::Sort::Priority,
            folded_agents_list: std::collections::BTreeSet::new(),
            agents_hover: None,
            agents_rows: Vec::new(),
            sidebar_scroll: 0,
            ssh_config: None,
            recent_spaces: Vec::new(),
            space_panels: std::collections::BTreeMap::new(),
            pane_rects: Vec::new(),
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
        // The same environment the core runs in names this screen's files, so
        // a test's scratch home keeps its `keys.json`/`settings.json` apart
        // from the machine's.
        let env: Vec<(std::ffi::OsString, std::ffi::OsString)> = env.into_iter().collect();
        self.config_home = crate::config::home_in(&env);
        self.home = env.iter().find(|(k, _)| k == "HOME").map(|(_, v)| std::path::PathBuf::from(v));
        self.core = Some(Core::connect_with(tx, env)?);
        Ok(())
    }

    /// Reads the person's files and puts what they say into the window. The
    /// theme and the parts of the window show only when the file that holds
    /// them (`settings.json`) read; a key file that read cleanly replaces the
    /// keys even if the settings file did not.
    fn apply_config(&mut self, config: crate::config::Config) -> crate::config::Config {
        if config.loaded("keys.json") {
            self.keys = config.keys.clone();
        }
        if config.loaded("settings.json") {
            if let Some(theme) = config.settings.theme.clone()
                && crate::theme::by_name(&theme).is_some()
            {
                self.theme = theme;
            }
            self.sidebar_open = config.settings.sidebar.unwrap_or(true);
            self.agents_open = config.settings.agents.unwrap_or(true);
            self.sidebar_width = config.settings.sidebar_width.unwrap_or(30).clamp(16, 120);
            self.sounds = config.settings.sounds.unwrap_or(true);
            self.worktree_dir = config.settings.worktrees.as_ref().and_then(|w| w.directory.clone());
        }
        config
    }

    /// Loads the terminals, the machines and their documents, then this
    /// screen's own choices.
    pub fn start(&mut self) {
        // The person's own files: installed with defaults when missing, so
        // they can be found and changed.
        let config = match self.config_home.clone().or_else(crate::config::home) {
            Some(dir) => {
                crate::config::Config::install_if_missing(&dir);
                crate::config::Config::load_from(&dir)
            }
            None => crate::config::Config::default(),
        };
        let config = self.apply_config(config);
        if let Some(error) = config.errors.first() {
            self.notice = Some(format!("{error} (the defaults are in use)"));
        }
        let saved = self.load_saved();
        let listed = match self.core().call_sync("terminal.list", json!({"all": false})) {
            Ok(list) => {
                self.absorb_machines(&list["machines"]);
                self.absorb_list(&list);
                true
            }
            Err(e) => {
                self.notice = Some(format!("cannot list terminals: {}", e.message));
                false
            }
        };
        if let Ok(list) = self.core().call_sync("machine.list", json!({})) {
            self.absorb_machines(&list["machines"]);
        }
        // The shared document of this computer, then each connected machine's.
        let local = self.read_doc_sync(None);
        let mut machines: Vec<(String, Document)> = Vec::new();
        for name in self.machine_names() {
            if let Some(doc) = self.read_doc_sync(Some(&name)) {
                machines.push((name, doc));
            }
        }
        let local_doc = local.unwrap_or_default();
        let mut ws = local_doc.workspace(&machines.iter().map(|(n, d)| (n.as_str(), d.clone())).collect::<Vec<_>>());
        if ws.spaces.is_empty() {
            ws = self.model.group_by_folder();
        }
        self.ws = ws;
        if let Some(saved) = saved {
            saved.apply(&mut self.ws);
            self.theme = saved.theme.unwrap_or_else(|| self.theme.clone());
            self.sidebar_open = saved.sidebar.unwrap_or(true);
            self.agents_open = saved.agents.unwrap_or(true);
            if let Some(sort) = saved.agents_sort.as_deref().and_then(crate::agents::Sort::from_id) {
                self.agents_sort = sort;
            }
            self.sidebar_width = saved.sidebar_width.unwrap_or(self.sidebar_width).clamp(20, 80);
            self.space_panels = saved.panels;
        }
        // Spaces in the document whose terminals are gone are not shown.
        self.listed = listed;
        if listed {
            self.prune_dead_panes();
            self.prune_unknown_panes();
        }
        self.prune_views();
        self.attach_all();
        self.subscribe();
        // Ask once for any document not already read synchronously above; from
        // here on, the core's `doc` events drive re-reads, never a timer.
        self.poll_documents();
        // A coding agent opens on its chat, whose box takes the keys.
        if self.focused_terminal().is_some_and(Terminal::is_agent) {
            self.focus = Focus::Composer;
        }
    }

    /// Shows a transient message on the status line.
    pub fn set_notice(&mut self, msg: impl Into<String>) {
        self.notice = Some(msg.into());
        self.notice_at = Some(Instant::now());
    }

    /// Reconciles a terminal the core says no longer exists (`not_found`):
    /// marks it dead, drops any pane still naming it, and saves the document.
    pub(crate) fn mark_terminal_gone(&mut self, address: &str) {
        if let Some(t) = self.model.terminals.get_mut(address) {
            t.live = false;
        }
        self.closing.remove(address);
        self.born.remove(address);
        let mut panes: Vec<(String, Option<String>)> = Vec::new();
        for space in &self.ws.spaces {
            for tab in &space.tabs {
                for pane in tab.root.panes() {
                    if pane.terminal == address {
                        panes.push((pane.id.clone(), space.machine.clone()));
                    }
                }
            }
        }
        for (pane, machine) in panes {
            self.ws.remove_pane(&pane);
            if self.core.is_some() {
                self.save_document(machine);
            }
        }
    }

    /// The connected core. Every caller but `connect` runs after it.
    pub fn core(&self) -> &Core {
        self.core.as_ref().expect("connected")
    }

    /// Hears every fact change (status, turn, title, labels, exit) as it
    /// happens, instead of only seeing what a poll catches.
    fn subscribe(&mut self) {
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Events);
        self.core().call(tag, "events.subscribe", json!({}));
    }

    /// The machines this core reaches, as `terminal.list` and `machine.list`
    /// both report them.
    fn absorb_machines(&mut self, list: &Value) {
        let Some(list) = list.as_array() else { return };
        let mut machines = BTreeMap::new();
        for record in list {
            let m = Machine::from_record(record);
            if !m.name.is_empty() {
                machines.insert(m.name.clone(), m);
            }
        }
        self.model.machines = machines;
    }

    fn absorb_list(&mut self, list: &Value) {
        let Some(records) = list["terminals"].as_array() else { return };
        let mut seen = std::collections::HashSet::with_capacity(records.len());
        for record in records {
            let t = Terminal::from_record(record);
            seen.insert(t.address.clone());
            self.born.remove(&t.address);
            self.model.terminals.insert(t.address.clone(), t);
        }
        // Any terminal previously marked live on a reachable machine that is
        // absent from a full `terminal.list` snapshot has already ended/reaped.
        let now = Instant::now();
        self.born.retain(|_, when| now.duration_since(*when) < Duration::from_secs(5));
        let vanished: Vec<String> = self
            .model
            .terminals
            .iter()
            .filter(|(addr, t)| {
                if !t.live || seen.contains(*addr) || self.born.contains_key(*addr) {
                    return false;
                }
                let machine = t.machine();
                machine.is_none() || self.model.machine(machine).is_some_and(Machine::connected)
            })
            .map(|(addr, _)| addr.clone())
            .collect();
        for addr in vanished {
            if let Some(t) = self.model.terminals.get_mut(&addr) {
                t.live = false;
            }
        }
    }

    /// The names of every machine the core reaches, temporary ones left out.
    pub fn machine_names(&self) -> Vec<String> {
        self.model.machines.values().filter(|m| !m.temporary).map(|m| m.name.clone()).collect()
    }

    /// Reads a machine's shared document and holds it. None when the core
    /// can't answer.
    fn read_doc_sync(&mut self, machine: Option<&str>) -> Option<Document> {
        let params = match machine {
            Some(name) => json!({"name": DOC, "on": name}),
            None => json!({"name": DOC}),
        };
        let reply = self.core().call_sync("doc.get", params).ok()?;
        let version = reply["version"].as_u64().unwrap_or(0);
        let doc = if reply["value"].is_null() {
            Document::default()
        } else {
            serde_json::from_value(reply["value"].clone()).unwrap_or_default()
        };
        self.versions.insert(machine.map(str::to_owned), version);
        self.documents.insert(machine.map(str::to_owned), doc.clone());
        Some(doc)
    }

    fn attach_all(&mut self) {
        let addresses = self.ws.addresses();
        for address in addresses {
            self.attach(&address);
        }
    }

    /// Drops the views and chats of terminals that are gone.
    fn prune_views(&mut self) {
        let mut live: Vec<String> = self.ws.addresses();
        live.extend(self.showing.values().cloned());
        if let Some(peek) = &self.peek {
            live.push(peek.address.clone());
        }
        self.views.retain(|a, _| live.contains(a));
        self.chats.retain(|a, _| live.contains(a));
        self.chat_cache.retain(|a, _| live.contains(a));
        self.chat_scroll.retain(|a, _| live.contains(a));
        self.chat_viewport.retain(|a, _| live.contains(a));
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

    /// Observed error detail for a terminal: the core's status message (when
    /// error/blocked) and any error line currently drawn on its screen.
    fn terminal_error(&mut self, address: &str, include_status_msg: bool) -> Option<String> {
        let status_msg = if include_status_msg {
            self.model
                .terminals
                .get(address)
                .map(|t| t.message.trim().to_string())
                .filter(|m| !m.is_empty())
        } else {
            None
        };
        let screen_err = self.views.get_mut(address).and_then(|view| {
            let screen = view.frame().lines().join("\n");
            chat::failure(&screen)
        });
        match (status_msg, screen_err) {
            (Some(msg), Some(err)) => {
                let m = msg.to_lowercase();
                let e = err.to_lowercase();
                if e.contains(&m) {
                    Some(err)
                } else if m.contains(&e) {
                    Some(msg)
                } else {
                    Some(format!("{msg}\n{err}"))
                }
            }
            (None, Some(err)) => Some(err),
            (Some(msg), None) => Some(msg),
            (None, None) => None,
        }
    }

    /// Observed interactive confirmation / review / approval prompt currently
    /// shown on the terminal's live screen.
    fn terminal_prompt(&mut self, address: &str, blocked: bool) -> Option<String> {
        self.views.get_mut(address).and_then(|view| {
            let screen = view.frame().lines().join("\n");
            chat::pending_prompt(&screen, blocked)
        })
    }

    /// Why the chat has nothing to draw, when it has nothing: None once there
    /// is a transcript with a turn in it.
    pub fn chat_missing(&mut self, address: &str) -> Option<chat::Missing> {
        let (agent, cwd, state) = {
            let t = self.model.terminals.get(address)?;
            (t.agent.clone(), t.cwd.clone(), t.state.clone())
        };
        if let Some(transcript) = self.chats.get(address)
            && !transcript.blocks.is_empty()
        {
            return None;
        }
        let needs_you = matches!(state.as_str(), "error" | "blocked");
        // An interactive confirmation/trust prompt on screen (for example
        // Codex's "Hooks need review" right after launch) is why the chat has
        // no turns yet — show it instead of an empty pane.
        if state != "error"
            && let Some(prompt) = self.terminal_prompt(address, state == "blocked")
        {
            return Some(chat::Missing::Prompt { what: prompt });
        }
        // What the program printed (or reported via status) that reads as an
        // error: the reason a chat is empty is usually on the terminal, not in
        // a file.
        if let Some(failure) = self.terminal_error(address, needs_you) {
            return Some(chat::Missing::Failed { what: failure });
        }
        let missing = match &self.home {
            Some(home) => chat::Transcript::missing_with(&agent, &cwd, home),
            None => chat::Transcript::missing(&agent, &cwd),
        };
        Some(missing)
    }

    /// The transcript's blocks, with the screen's live prompt and errors folded
    /// in. Pure, so the chat renderer can cache its output and re-run only when
    /// the transcript (or the terminal's status) changes.
    pub fn base_blocks(&mut self, address: &str) -> Vec<ChatBlock> {
        let Some(t) = self.model.terminals.get(address) else {
            return Vec::new();
        };
        let (agent, cwd, state, blocked_for, status_ms) =
            (t.agent.clone(), t.cwd.clone(), t.state.clone(), t.blocked_for.clone(), t.status_ms);
        if !self.chats.contains_key(address) {
            let found = match &self.home {
                Some(home) => Transcript::find_with(&agent, &cwd, home),
                None => Transcript::find(&agent, &cwd),
            };
            match found {
                Some(t) => {
                    self.chats.insert(address.into(), t);
                }
                None => return Vec::new(),
            }
        }
        // A session the agent has left behind is followed to the newest one,
        // so a new file is read from the start rather than missed entirely.
        let look = self.last_refind.get(address).is_none_or(|at| at.elapsed() > Duration::from_secs(2));
        if look {
            self.last_refind.insert(address.into(), Instant::now());
            let home = self.home.clone();
            if let Some(transcript) = self.chats.get_mut(address) {
                match &home {
                    Some(home) => {
                        transcript.refind_with(&agent, &cwd, home);
                    }
                    None => {
                        transcript.refind(&agent, &cwd);
                    }
                }
            }
        }
        let transcript = self.chats.get_mut(address).expect("just found");
        transcript.poll();
        let mut blocks = if self.show_tools { transcript.blocks.clone() } else { chat::blocks(&transcript.blocks) };
        // Surface an active confirmation prompt, error, or block on screen even
        // when earlier turns (or a prior session in the same folder) exist.
        let needs_you = matches!(state.as_str(), "error" | "blocked");
        let unanswered_user = state != "working" && matches!(blocks.last(), Some(ChatBlock::User(_)));
        if !blocks.is_empty() && state != "working" {
            if state != "error"
                && let Some(prompt) = self.terminal_prompt(address, state == "blocked")
            {
                blocks.push(ChatBlock::Prompt(prompt));
            } else if needs_you || unanswered_user {
                if let Some(err) = self.terminal_error(address, needs_you) {
                    let norm = |s: &str| s.trim().trim_start_matches('■').trim().to_lowercase();
                    let dup = matches!(blocks.last(), Some(ChatBlock::Error(prev)) if {
                        let p = norm(prev);
                        let e = norm(&err);
                        p == e || p.contains(&e) || e.contains(&p)
                    });
                    if !dup {
                        blocks.push(ChatBlock::Error(err));
                    }
                } else if needs_you && !matches!(blocks.last(), Some(ChatBlock::Error(_))) {
                    let fallback = match blocked_for.as_deref() {
                        Some(kind) => format!("Needs you ({kind}) · ^T to open terminal"),
                        None if state == "error" => "Agent reported an error · ^T to open terminal".into(),
                        None => "Needs you · ^T to open terminal".into(),
                    };
                    blocks.push(ChatBlock::Error(fallback));
                }
            }
        }
        // A finished turn gets its time, as the app stamps it. Only stamp when
        // there is content, so an empty transcript still falls through to
        // `chat_missing` (which reports startup/screen errors).
        if !blocks.is_empty() && state != "working" && status_ms > 0 {
            blocks.push(ChatBlock::Time(chat::clock(status_ms)));
        }
        blocks
    }

    /// The chat's blocks, cached by transcript length so the renderer only
    /// re-wraps when new lines arrived. The screen's prompt and error status
    /// are folded in only when the transcript has changed or the chat is
    /// re-rendered for another reason; the live terminal's own `ChatBlock`
    /// additions in `base_blocks` are ephemeral on top of a stable transcript.
    pub fn chat_blocks(&mut self, address: &str) -> Vec<ChatBlock> {
        let blocks = self.base_blocks(address);
        let len = self.chats.get(address).map(|t| t.len).unwrap_or(blocks.len());
        if let Some(cache) = self.chat_cache.get(address)
            && cache.len == len
            && cache.blocks == blocks
        {
            return cache.blocks.clone();
        }
        self.chat_cache.insert(address.to_string(), crate::ui::ChatRender { len, blocks: blocks.clone(), width: None, lines: Vec::new(), prompt_button: None });
        blocks
    }

    /// The chat's rendered rows for `address` at `width`, rebuilt only when the
    /// transcript or the width changed.
    pub fn chat_render(&mut self, address: &str, width: usize, t: &crate::theme::Theme) -> Vec<ratatui::text::Line<'static>> {
        let blocks = self.chat_blocks(address);
        let cached = self.chat_cache.get(address);
        if let Some(c) = cached
            && c.blocks == blocks
            && c.width == Some(width)
        {
            return c.lines.clone();
        }
        let agent = self.model.terminals.get(address).map(|t| t.display().to_string()).unwrap_or_default();
        let (lines, prompt_button) = crate::ui::render_chat_blocks(&blocks, width, &agent, t);
        if let Some(c) = self.chat_cache.get_mut(address) {
            c.blocks = blocks;
            c.width = Some(width);
            c.lines = lines.clone();
            c.prompt_button = prompt_button;
        }
        lines
    }

    /// The chat's scroll offset in rows from the bottom, 0 pinned to the newest.
    pub fn chat_scroll(&self, address: &str) -> usize {
        self.chat_scroll.get(address).copied().unwrap_or(0)
    }

    /// The cached row holding the "Open Terminal" button, when a pending
    /// confirmation prompt is on screen.
    pub fn chat_prompt_button(&self, address: &str) -> Option<usize> {
        self.chat_cache.get(address).and_then(|c| c.prompt_button)
    }

    /// The chat's body height in rows as last drawn, for page-at-a-time scroll.
    pub fn set_chat_viewport(&mut self, address: &str, height: u16) {
        self.chat_viewport.insert(address.to_string(), height);
    }

    /// The chat's body height in rows as last drawn, for the wheel and pages.
    pub fn chat_viewport_rows(&self, address: &str) -> u16 {
        self.chat_viewport.get(address).copied().unwrap_or(10)
    }

    /// Scrolls the chat by `delta` rows (up positive, as the terminal's history
    /// uses). Manual scrolling leaves 0, so the view stays where the person put
    /// it; any positive offset keeps the newest lines off the bottom.
    pub fn scroll_chat(&mut self, address: &str, delta: i64, viewport: usize) {
        let current = self.chat_scroll(address) as i64;
        let max = self.chat_cache.get(address).map_or(0, |c| c.lines.len().saturating_sub(viewport));
        let next = (current + delta).clamp(0, max as i64);
        self.chat_scroll.insert(address.to_string(), next as usize);
    }

    /// Scrolls the chat by a page, using the last drawn viewport height.
    pub fn scroll_chat_page(&mut self, address: &str, up: bool) {
        let viewport = self.chat_viewport.get(address).copied().unwrap_or(10) as usize;
        let page = (viewport.saturating_sub(1)).max(1) as i64;
        self.scroll_chat(address, if up { page } else { -page }, viewport);
    }

    /// The model the focused agent runs, as its transcript names it.
    pub fn focused_model(&self) -> Option<String> {
        let address = self.focused_address()?;
        self.chats.get(&address)?.model.clone()
    }

    pub fn composer_lines(&self, width: u16) -> (String, (u16, u16)) {
        (self.composer.clone(), cursor_in(&self.composer, self.composer_at, width))
    }

    /// Whether the composer draws the terminal's cursor: whenever it has the
    /// keys. Anything else drawing the cursor (the shown terminal's own, a
    /// dialog's field) would point where typing does not go.
    /// Where the keys go once a terminal is shown: the chat's message box
    /// when that side is in front, else the pane.
    pub fn focus_on_shown(&mut self) {
        if self.focus == Focus::Pane && self.right_side() == RightSide::Chat {
            self.focus = Focus::Composer;
        }
    }

    pub fn composer_has_cursor(&self) -> bool {
        self.focus == Focus::Composer && self.prompt.is_none() && self.palette.is_none()
    }

    // ---- what is on screen ------------------------------------------------

    pub fn focused_address(&self) -> Option<String> {
        self.peek.as_ref().map(|p| p.address.clone()).or_else(|| self.ws.focused_address().map(str::to_owned))
    }

    pub fn focused_terminal(&self) -> Option<&Terminal> {
        self.model.terminals.get(&self.focused_address()?)
    }

    pub fn space(&self) -> Option<&Space> {
        self.ws.space()
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.space()?.tab()
    }

    /// The pane with the keys: the peek's, or the tab's focused one.
    pub fn focused_pane(&self) -> Option<&Pane> {
        if self.peek.is_some() {
            return None;
        }
        self.ws.focused()
    }

    /// The terminal on the right: the peek's, or the focused pane's.
    pub fn shown_address(&self) -> Option<String> {
        self.focused_address()
    }

    /// Every agent, in the order the sidebar numbers them across spaces:
    /// pinned first, then by urgency. ↑↓ and `agent.next`/`prev` walk it.
    pub fn agent_order(&self) -> Vec<String> {
        self.agents_list().order
    }

    /// The agents panel as it is drawn: the sort, the folded groups, the trees.
    pub fn agents_list(&self) -> crate::agents::List {
        crate::agents::build(&self.model, &self.ws, self.agents_sort, &self.folded_agents_list, &self.folded_agents)
    }

    /// The side (terminal or chat) the shown terminal is on.
    pub fn right_side(&self) -> RightSide {
        self.shown_address().and_then(|a| self.side_of(&a)).unwrap_or(self.right)
    }

    /// The side a terminal shows on: the one a person picked for it, else the
    /// chat for a coding agent (what people watch most) and the terminal for
    /// anything else, a shell included.
    pub fn side_of(&self, address: &str) -> Option<RightSide> {
        if let Some(side) = self.sides.get(address) {
            return Some(*side);
        }
        let t = self.model.terminals.get(address)?;
        let coding_agent = crate::programs::name_for(&t.agent).is_some();
        Some(if coding_agent { RightSide::Chat } else { RightSide::Terminal })
    }

    pub fn set_side(&mut self, side: RightSide) {
        if let Some(address) = self.shown_address() {
            self.sides.insert(address, side);
        }
        self.right = side;
    }

    // ---- core messages ---------------------------------------------------

    /// Applies one core message. True when the screen changed.
    pub fn message(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Notification(v) => self.notification(&v),
            Msg::Stream { channel, kind, payload } => self.stream(channel, kind, payload),
            Msg::Reply { tag, result } => self.reply(tag, result),
            Msg::Input(Event::Key(key)) => self.key(key, None),
            Msg::Input(Event::Paste(text)) => self.key(KeyEvent::from(KeyCode::Null), Some(text)),
            Msg::Input(Event::Mouse(m)) => self.mouse(m),
            Msg::Input(Event::Resize(_, _)) => true,
            Msg::Input(_) => false,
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
                            t.message = data["status"]["msg"].as_str().unwrap_or_default().into();
                            t.status_ms = now_ms();
                        }
                        // Becoming blocked alerts at once, before any turn ends.
                        self.alert_for(&address, false);
                        true
                    }
                    "turn" => {
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.turn = data["turn"].as_u64().unwrap_or(t.turn);
                            t.state = data["state"].as_str().unwrap_or(&t.state).into();
                            t.status_ms = now_ms();
                        }
                        // Leaving working is the one edge that means "finished".
                        self.alert_for(&address, true);
                        true
                    }
                    "title" => {
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.title = data["title"].as_str().unwrap_or_default().into();
                        }
                        false
                    }
                    "labels" => {
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.labels = data["labels"]
                                .as_object()
                                .map(|m| {
                                    m.iter()
                                        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                                        .collect()
                                })
                                .unwrap_or_default();
                        }
                        // The label was this screen's write landing: it owes
                        // nothing more, and a "done" just turned "idle".
                        self.seen_owed.remove(&address);
                        true
                    }
                    "created" | "restarted" | "lost" | "finished" | "removed" => {
                        if let Some(record) = data["record"].as_object() {
                            let t = Terminal::from_record(&Value::Object(record.clone()));
                            self.model.terminals.insert(t.address.clone(), t);
                        } else if let Some(t) = self.model.terminals.get_mut(&address) {
                            t.live = kind == "created" || kind == "restarted";
                        }
                        if kind == "removed" || kind == "finished" || kind == "lost" {
                            self.closing.remove(&address);
                        }
                        if kind == "removed" {
                            self.views.remove(&address);
                            self.chats.remove(&address);
                            self.chat_cache.remove(&address);
                            self.chat_scroll.remove(&address);
                            self.chat_viewport.remove(&address);
                            self.model.terminals.remove(&address);
                        }
                        if kind == "created" || kind == "restarted" {
                            self.adopt_new_terminals();
                        }
                        kind != "title"
                    }
                    "doc" => {
                        // Another screen changed the structure: read it again.
                        // The event names the machine (or none, for the local one).
                        let machine = params["machine"].as_str().map(str::to_owned);
                        self.read_doc_after_event(machine);
                        true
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
        // The events subscription comes as JSON notifications on its own
        // channel, not as a terminal's bytes.
        if self.events_channel == Some(channel) && kind == DATA {
            // Events are JSON lines, but a line can be split across DATA
            // frames (the core chunks a stream at CHUNK and at size changes):
            // hold the tail until its newline arrives.
            self.events_partial.extend_from_slice(&payload);
            let mut changed = false;
            while let Some(at) = self.events_partial.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.events_partial.drain(..=at).collect();
                if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                    changed |= self.notification(&v);
                }
            }
            return changed;
        }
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
                        let cols = v["terminal"]["cols"].as_u64().unwrap_or(0) as u16;
                        let rows = v["terminal"]["rows"].as_u64().unwrap_or(0) as u16;
                        if cols > 0 && rows > 0 {
                            view.size = (cols, rows);
                            view.screen.resize(cols, rows);
                        }
                        true
                    }
                    Err(e) => {
                        view.ended = Some(e.message.clone());
                        if e.is_not_found() {
                            self.mark_terminal_gone(&address);
                        } else {
                            self.set_notice(format!("cannot show {address}: {}", e.message));
                        }
                        true
                    }
                }
            }
            Some(Pending::Run { place }) => match result {
                Ok(v) => {
                    let t = Terminal::from_record(&v);
                    let address = t.address.clone();
                    if !address.is_empty() {
                        self.born.insert(address.clone(), Instant::now());
                        self.model.terminals.insert(address.clone(), t);
                        self.place_new(&address, &place);
                        self.attach(&address);
                        // A place made without focus is shown when a person
                        // asks for it; taking the window would be a surprise.
                        let focus = match &place {
                            Place::NewSpace { focus, .. } | Place::NewTab { focus, .. } => *focus,
                            Place::Split { .. } | Place::Keep { .. } => true,
                        };
                        if focus {
                            self.ws.focus_address(&address);
                        }
                    }
                    true
                }
                Err(e) => {
                    self.set_notice(format!("cannot start it: {}", e.message));
                    true
                }
            },
            Some(Pending::Machine) => {
                match result {
                    Ok(v) => {
                        let name = v["name"].as_str().unwrap_or_default().to_string();
                        let state = v["state"].as_str().unwrap_or_default().to_string();
                        self.set_notice(format!("added {name} ({state})"));
                        self.refresh_machines();
                    }
                    Err(e) => self.set_notice(format!("cannot add it: {}", e.message)),
                }
                true
            }
            Some(Pending::List) => {
                if let Ok(list) = result {
                    self.listed = true;
                    self.absorb_machines(&list["machines"]);
                    self.absorb_list(&list);
                    // A pane whose terminal this list doesn't name is gone.
                    self.prune_dead_panes();
                    self.prune_unknown_panes();
                }
                true
            }
            Some(Pending::Machines) => {
                if let Ok(list) = result {
                    self.absorb_machines(&list["machines"]);
                }
                true
            }
            Some(Pending::ReadDoc { machine }) => {
                if let Ok(v) = result {
                    let version = v["version"].as_u64().unwrap_or(0);
                    let doc = if v["value"].is_null() {
                        Document::default()
                    } else {
                        serde_json::from_value(v["value"].clone()).unwrap_or_default()
                    };
                    self.apply_document(machine, doc, version);
                }
                true
            }
            Some(Pending::WriteDoc { machine, document }) => {
                self.writing.insert(machine.clone(), false);
                match result {
                    Ok(v) => {
                        let version = v["version"].as_u64().unwrap_or(0);
                        self.versions.insert(machine.clone(), version);
                        self.documents.insert(machine.clone(), document);
                    }
                    Err(e) => {
                        self.notice = Some(format!("the layout did not save: {}", e.message));
                        // Read it again: the screen must show what is shared.
                        self.read_doc_after_event(machine.clone());
                    }
                }
                if self.write_again.remove(&machine).unwrap_or(false) {
                    self.save_document(machine);
                }
                true
            }
            Some(Pending::Label { address }) => {
                if let Err(e) = result {
                    if e.is_not_found() {
                        self.mark_terminal_gone(&address);
                    } else {
                        self.set_notice(format!("the label did not save: {}", e.message));
                    }
                    return true;
                }
                false
            }
            Some(Pending::Kill { address }) => {
                if let Err(e) = result {
                    if e.is_not_found() {
                        self.mark_terminal_gone(&address);
                    } else {
                        self.set_notice(e.message);
                    }
                    return true;
                }
                false
            }
            Some(Pending::Listing { path }) => {
                if let Ok(result) = result {
                    let entries = crate::files::parse_listing(&crate::files::exec_text(&result));
                    if let Panel::Files(panel) = &mut self.panel {
                        // A folder past the listing's limit says it was cut.
                        let cut = entries.len() >= crate::files::LIMIT;
                        if path == panel.folder {
                            panel.root = entries;
                            panel.error = cut.then(|| crate::files::LIMIT_NOTICE.to_string());
                        } else {
                            panel.open.insert(path, entries);
                        }
                    }
                }
                true
            }
            Some(Pending::FilePreview { path }) => {
                // A file that isn't text (the core answers `not_text`) says so
                // in the preview, not as a silent empty panel.
                let (text, error) = match result {
                    Ok(result) => (crate::files::exec_text(&result), None),
                    Err(e) => (String::new(), Some(format!("{path}: {}", e.message))),
                };
                if let Panel::Files(panel) = &mut self.panel {
                    if let Some(error) = error {
                        panel.preview = Some((path, error));
                    } else {
                        panel.preview = Some((path, text));
                    }
                }
                true
            }
            Some(Pending::Changes) => {
                if let Ok(result) = result {
                    let text = crate::files::exec_text(&result);
                    let ok = crate::files::exec_ok(&result);
                    if let Panel::Changes(panel) = &mut self.panel {
                        if ok {
                            panel.changes = crate::files::parse_status(&text);
                            panel.error = None;
                        } else {
                            panel.changes.clear();
                            panel.error = Some("not a git folder".into());
                        }
                    }
                }
                true
            }
            Some(Pending::Numstat) => {
                if let Ok(result) = result {
                    let text = crate::files::exec_text(&result);
                    if let Panel::Changes(panel) = &mut self.panel {
                        crate::files::apply_numstat(&mut panel.changes, &text);
                    }
                }
                true
            }
            Some(Pending::Diff { path }) => {
                if let Ok(result) = result {
                    let text = crate::files::exec_text(&result);
                    if let Panel::Changes(panel) = &mut self.panel {
                        panel.preview = Some((path, text));
                    }
                }
                true
            }
            Some(Pending::CommitAdd { folder, machine, message }) => {
                // `git add -A` done: commit. Its failure is reported, not hidden.
                if let Ok(result) = &result
                    && result["code"].as_i64() != Some(0)
                {
                    self.notice = Some(format!("git add failed: {}", crate::files::exec_text(result).trim()));
                    return true;
                }
                self.exec(json!(["git", "commit", "-m", message]), &folder, machine.as_deref(), Pending::Commit);
                true
            }
            Some(Pending::Commit) => {
                match &result {
                    Ok(result) if result["code"].as_i64() == Some(0) => self.notice = Some("committed".into()),
                    Ok(result) => {
                        self.notice = Some(format!("commit failed: {}", crate::files::exec_text(result).trim()))
                    }
                    Err(e) => self.notice = Some(format!("commit failed: {}", e.message)),
                }
                // Read the changes again, whatever happened.
                self.refresh_changes();
                true
            }
            Some(Pending::FileMarks) => {
                if let Ok(result) = result
                    && let crate::app::Panel::Files(panel) = &mut self.panel
                {
                    let text = crate::files::exec_text(&result);
                    panel.marks.clear();
                    for change in crate::files::parse_status(&text) {
                        let xy = change.status.clone();
                        panel.marks.insert(change.path, xy);
                    }
                }
                true
            }
            Some(Pending::WorktreeBranch { folder, machine, path, branch, exists }) => {
                let Ok(result) = result else {
                    self.notice = Some("cannot find the repo".into());
                    return true;
                };
                // The first answer is the repo; from it, the worktree's path,
                // then whether the branch exists, then `worktree add`.
                if path.is_empty() {
                    let text = crate::files::exec_text(&result);
                    let Some(repo) = crate::worktree::Repo::parse(&text) else {
                        self.notice = Some("not a git repository".into());
                        return true;
                    };
                    let path = crate::worktree::path(&self.worktree_root(), &repo.name, &branch);
                    // Does the branch already exist?
                    self.exec(
                        crate::worktree::exists_argv(&folder, &branch),
                        &folder,
                        machine.as_deref(),
                        Pending::WorktreeBranch {
                            folder: folder.clone(),
                            machine: machine.clone(),
                            path,
                            branch,
                            exists: false,
                        },
                    );
                    return true;
                } else if !exists && result["code"].as_i64() != Some(0) {
                    // The branch doesn't exist: make it from HEAD.
                    self.exec(
                        crate::worktree::add_argv(&folder, &path, &branch, false),
                        &folder,
                        machine.as_deref(),
                        Pending::WorktreeBranch {
                            folder: folder.clone(),
                            machine: machine.clone(),
                            path,
                            branch,
                            exists: true,
                        },
                    );
                    return true;
                } else if !exists {
                    // It exists: check it out.
                    self.exec(
                        crate::worktree::add_argv(&folder, &path, &branch, true),
                        &folder,
                        machine.as_deref(),
                        Pending::WorktreeBranch {
                            folder: folder.clone(),
                            machine: machine.clone(),
                            path,
                            branch,
                            exists: true,
                        },
                    );
                    return true;
                }
                // The `worktree add` finished: open a space there.
                if result["code"].as_i64() == Some(0) {
                    let place = Place::NewSpace {
                        name: String::new(),
                        folder: path.clone(),
                        machine: machine.clone(),
                        focus: true,
                    };
                    let _ = self.spawn_terminal(Vec::new(), None, path, machine, place);
                } else {
                    self.notice = Some(format!("worktree add failed: {}", crate::files::exec_text(&result).trim()));
                }
                true
            }
            Some(Pending::WorktreeList { folder, machine }) => {
                if let Ok(result) = result {
                    let text = crate::files::exec_text(&result);
                    let checkouts = crate::worktree::ordered(crate::worktree::parse_list(&text, &[]));
                    if checkouts.is_empty() {
                        self.notice = Some("no worktrees here".into());
                    } else {
                        // A menu of the checkouts, each opening its space or a
                        // new one there.
                        let items: Vec<(String, Action)> = checkouts
                            .iter()
                            .map(|c| {
                                let label = format!(
                                    "{} · {}",
                                    c.branch.clone().unwrap_or_else(|| "detached".into()),
                                    if c.main { "main checkout".into() } else { crate::model::folder_name(&c.path) }
                                );
                                let action = match self.ws.spaces.iter().find(|s| s.folder == c.path) {
                                    Some(space) => Action::new("space.select").with("id", space.id.clone()),
                                    None => Action::new("space.new")
                                        .with("folder", c.path.clone())
                                        .with("machine", machine.clone().unwrap_or_default()),
                                };
                                (label, action)
                            })
                            .collect();
                        let at = ratatui::layout::Rect { x: 10, y: 5, width: 50, height: items.len() as u16 + 2 };
                        self.menu = Some(crate::app::Menu { title: "Worktrees".into(), items, pick: 0, at });
                    }
                }
                let _ = folder;
                true
            }
            Some(Pending::Events) => {
                if let Ok(v) = result {
                    // The snapshot's terminals are the whole set as the core
                    // sees it now.
                    if v["terminals"].is_array() {
                        self.listed = true;
                        self.absorb_list(&json!({"terminals": v["terminals"]}));
                        self.prune_dead_panes();
                        self.prune_unknown_panes();
                    }
                    self.events_channel = v["channel"].as_u64().map(|c| c as u32);
                }
                false
            }
            Some(Pending::Programs) => {
                if let Ok(result) = result
                    && crate::files::exec_ok(&result)
                    && let Some(menu) = self.new_menu.as_mut()
                {
                    let text = crate::files::exec_text(&result);
                    if let Some(have) = crate::programs::parse_installed(&text) {
                        menu.agents = crate::programs::with_installed(|program| have.contains(program));
                    }
                }
                true
            }
            Some(Pending::Branch { space }) => {
                // A folder that isn't in a repo has no branch; nothing is said.
                let branch = result
                    .ok()
                    .map(|v| crate::files::exec_text(&v).trim().to_string())
                    .filter(|b| !b.is_empty() && b != "HEAD");
                match branch {
                    Some(branch) => {
                        self.space_branches.insert(space.clone(), branch);
                    }
                    None => {
                        self.space_branches.remove(&space);
                    }
                }
                if self.ws.active.as_deref() == Some(space.as_str()) {
                    self.branch = self.space_branches.get(&space).cloned();
                }
                true
            }
            Some(Pending::Other) => {
                if let Err(e) = result
                    && !e.is_not_found()
                {
                    self.set_notice(e.message);
                }
                true
            }
            Some(Pending::Send { address, text }) => {
                match result {
                    Ok(_) => {}
                    Err(e) => {
                        // A refused send keeps the text in the box, so it is
                        // never lost; the notice says why it did not go.
                        self.set_notice(format!("not sent: {}", e.message));
                        if self.composer.is_empty()
                            && (self.focused_address().as_deref() == Some(address.as_str())
                                || self.ws.pane_of(&address).is_some())
                        {
                            self.composer = text;
                            self.composer_at = self.composer.len();
                        }
                    }
                }
                true
            }
            None => false,
        }
    }

    // ---- the shared document ---------------------------------------------

    /// A machine's document arrived: its spaces replace that machine's in the
    /// workspace, unless this screen has edits of its own waiting to land.
    fn apply_document(&mut self, machine: Option<String>, doc: Document, version: u64) {
        if self.writing.get(&machine).copied().unwrap_or(false)
            || self.write_again.get(&machine).copied().unwrap_or(false)
        {
            return;
        }
        if self.versions.get(&machine).is_some_and(|&cur| version < cur) {
            return;
        }
        if !self.ws.spaces.is_empty()
            && self.versions.get(&machine) == Some(&version)
            && self.documents.get(&machine) == Some(&doc)
        {
            return;
        }
        let unsent = self.documents.get(&machine).is_some_and(|old| *old != self.projected(machine.as_deref()));
        if unsent && version != self.versions.get(&machine).copied().unwrap_or(0) {
            // Someone else wrote while this screen had an edit in flight: this
            // screen's own copy is what it shows until its write lands.
            return;
        }
        self.versions.insert(machine.clone(), version);
        self.documents.insert(machine.clone(), doc.clone());
        let local = self.documents.get(&None).cloned().unwrap_or_default();
        let machines: Vec<(String, Document)> =
            self.documents.iter().filter_map(|(m, d)| m.clone().map(|name| (name, d.clone()))).collect();
        let mut fresh = local.workspace(&machines.iter().map(|(n, d)| (n.as_str(), d.clone())).collect::<Vec<_>>());
        if fresh.spaces.is_empty() {
            fresh = self.model.group_by_folder();
        }
        // Keep this screen's own choices: focus, zoom, settled tabs, shown tab.
        let saved = Saved::capture(&self.ws);
        saved.apply(&mut fresh);
        self.ws = fresh;
        if self.listed {
            self.prune_dead_panes();
            self.prune_unknown_panes();
        }
        self.prune_views();
        self.attach_all();
    }

    /// This screen's workspace as a document, for one machine.
    fn projected(&self, machine: Option<&str>) -> Document {
        let mut doc = self.documents.get(&machine.map(str::to_owned)).cloned().unwrap_or_default();
        let spaces: Vec<Space> = self.ws.spaces.iter().filter(|s| s.machine.as_deref() == machine).cloned().collect();
        doc.apply(machine, &self.ws, &Workspace { spaces, active: None });
        doc
    }

    /// Writes a machine's document after an edit: applied to what was read,
    /// so fields this build doesn't know survive. An edit made while a write
    /// is in flight waits for its answer: the version it lands on is the
    /// answer's.
    /// Remembers that this screen is ending a terminal, so its `herdr.space`
    /// label doesn't bring it back as a new pane while the core ends it.
    pub(crate) fn closing(&mut self, address: &str) {
        self.closing.insert(address.into());
    }

    pub(crate) fn save_document(&mut self, machine: Option<String>) {
        if self.writing.get(&machine).copied().unwrap_or(false) {
            self.write_again.insert(machine, true);
            return;
        }
        let mut doc = self.documents.get(&machine).cloned().unwrap_or_default();
        let spaces: Vec<Space> =
            self.ws.spaces.iter().filter(|s| s.machine.as_deref() == machine.as_deref()).cloned().collect();
        let after = Workspace { spaces, active: None };
        doc.apply(machine.as_deref(), &self.ws, &after);
        if self.documents.get(&machine) == Some(&doc) {
            // Nothing changed in the shared part (a focus or a zoom is this
            // screen's alone): no write at all.
            return;
        }
        self.documents.insert(machine.clone(), doc.clone());
        let version = self.versions.get(&machine).copied().unwrap_or(0);
        let tag = self.core().new_tag();
        self.writing.insert(machine.clone(), true);
        self.pending.insert(tag, Pending::WriteDoc { machine: machine.clone(), document: doc.clone() });
        let params = match &machine {
            Some(name) => json!({"name": DOC, "on": name, "version": version, "value": doc}),
            None => json!({"name": DOC, "version": version, "value": doc}),
        };
        self.core().call(tag, "doc.set", params);
    }

    /// Asks for the documents that are due: a machine that just connected,
    /// or a document that a `doc` event says changed. No periodic polling:
    /// the core pushes a `doc` event whenever another screen writes it.
    fn poll_documents(&mut self) {
        let mut wanted: Vec<Option<String>> = Vec::new();
        for machine in std::iter::once(None).chain(self.machine_names().into_iter().map(Some)) {
            if machine.is_some() && !self.model.machine(machine.as_deref()).is_some_and(Machine::connected) {
                continue;
            }
            if !self.documents.contains_key(&machine) {
                wanted.push(machine);
            }
        }
        for machine in wanted {
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::ReadDoc { machine: machine.clone() });
            let params = match &machine {
                Some(name) => json!({"name": DOC, "on": name}),
                None => json!({"name": DOC}),
            };
            self.core().call(tag, "doc.get", params);
        }
    }

    /// Reads the document a `doc` event named, on the machine it changed.
    fn read_doc_after_event(&mut self, machine: Option<String>) {
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::ReadDoc { machine: machine.clone() });
        let params = match &machine {
            Some(name) => json!({"name": DOC, "on": name}),
            None => json!({"name": DOC}),
        };
        self.core().call(tag, "doc.get", params);
    }

    /// Refreshes the machine list once, after a machine is added or removed.
    fn refresh_machines(&mut self) {
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Machines);
        self.core().call(tag, "machine.list", json!({}));
    }

    // ---- where terminals go ----------------------------------------------

    /// A terminal the core says was created and this screen doesn't show: a
    /// sub-agent, or one started elsewhere with `herdr.space`/`herdr.tab`.
    fn adopt_new_terminals(&mut self) {
        let placed: Vec<String> = self.ws.addresses();
        let fresh: Vec<Terminal> = self
            .model
            .terminals
            .values()
            .filter(|t| t.live && !placed.contains(&t.address) && !self.closing.contains(&t.address))
            .cloned()
            .collect();
        for t in fresh {
            let Some(space) = t.labels.get("herdr.space").filter(|s| !s.is_empty()).cloned() else {
                continue;
            };
            // A labeled terminal goes where its label says; a sub-agent has
            // no label and no pane, and shows under its parent.
            let machine = t.machine().map(str::to_owned);
            let space_id = crate::workspace::qualify(&space, machine.as_deref());
            let pane = Pane {
                id: crate::model::fresh_id("p"),
                terminal: t.address.clone(),
                size: Default::default(),
                name: String::new(),
            };
            if self.ws.space_by_id(&space_id).is_none() {
                let folder = if t.cwd.is_empty() { crate::workspace::qualify(&space, None) } else { t.cwd.clone() };
                let _ = folder;
                let folder = t.cwd.clone();
                let tab = Tab::new(&crate::model::fresh_id("tb"), "", pane);
                let new_space = Space::new(&space_id, "", &folder, machine, tab);
                self.ws.add_space(new_space);
                self.save_document(t.machine().map(str::to_owned));
            } else if let Some(space) = self.ws.space_by_id_mut(&space_id) {
                let tab_id = t
                    .labels
                    .get("herdr.tab")
                    .filter(|s| !s.is_empty())
                    .map(|tab| crate::workspace::qualify(tab, t.machine()));
                match tab_id.and_then(|id| space.tabs.iter_mut().find(|tab| tab.id == id)) {
                    Some(tab) => {
                        if tab.root.get_pane(&pane.id).is_none() {
                            let target = tab.focused.clone().unwrap_or_default();
                            tab.root.split(
                                &target,
                                Axis::Row,
                                crate::layout::Node::Pane(pane),
                                &crate::model::fresh_id("s"),
                            );
                        }
                    }
                    None => space.tabs.push(Tab::new(&crate::model::fresh_id("tb"), "", pane)),
                }
                self.save_document(t.machine().map(str::to_owned));
            }
            self.attach(&t.address);
        }
    }

    /// A pane whose program ended: its terminal is finished or gone from the
    /// core. The app closes such a pane (only a kept shell stays, restarted
    /// under the same address); left in place, its header would read
    /// "starting…" forever. A pane a person closed is already ending, so its
    /// address is in `closing` and it waits for the core's `removed` instead.
    /// A terminal the core never reported is left to `prune_unknown_panes`.
    fn prune_dead_panes(&mut self) {
        let mut dead: Vec<(String, Option<String>)> = Vec::new();
        for space in &self.ws.spaces {
            for tab in &space.tabs {
                for pane in tab.root.panes() {
                    let address = &pane.terminal;
                    let finished = !address.is_empty()
                        && !self.closing.contains(address)
                        && self.model.terminals.get(address).is_some_and(|t| !t.live);
                    if finished {
                        dead.push((pane.id.clone(), space.machine.clone()));
                    }
                }
            }
        }
        for (pane, machine) in dead {
            self.ws.remove_pane(&pane);
            if self.core.is_some() {
                self.save_document(machine);
            }
        }
    }

    /// A pane whose terminal the core never reported at all: a document that
    /// names a terminal this core doesn't have (a screen that outlived a
    /// restart, a hand-edited document). The app drops such a pane; it is not
    /// kept drawing "starting…". Only run right after a fresh `terminal.list`
    /// (which names every live terminal, on every connected machine): a
    /// terminal merely not heard of yet would otherwise be dropped, and a pane
    /// on a machine that isn't connected has no list to judge it by.
    fn prune_unknown_panes(&mut self) {
        let now = Instant::now();
        self.born.retain(|_, when| now.duration_since(*when) < Duration::from_secs(5));
        let mut unknown: Vec<(String, Option<String>)> = Vec::new();
        for space in &self.ws.spaces {
            let reachable = space.machine.is_none()
                || self.model.machine(space.machine.as_deref()).is_some_and(Machine::connected);
            if !reachable {
                continue;
            }
            for tab in &space.tabs {
                for pane in tab.root.panes() {
                    let address = &pane.terminal;
                    let missing = !address.is_empty()
                        && !self.closing.contains(address)
                        && !self.born.contains_key(address)
                        && !self.model.terminals.contains_key(address);
                    if missing {
                        unknown.push((pane.id.clone(), space.machine.clone()));
                    }
                }
            }
        }
        for (pane, machine) in unknown {
            self.ws.remove_pane(&pane);
            if self.core.is_some() {
                self.save_document(machine);
            }
        }
    }

    /// Puts a just-started terminal where its request said.
    pub(crate) fn place_new(&mut self, address: &str, place: &Place) {
        let machine = crate::model::machine_of(address).map(str::to_owned);
        let cwd = self.model.terminals.get(address).map(|t| t.cwd.clone()).unwrap_or_default();
        let pane = Pane {
            id: crate::model::fresh_id("p"),
            terminal: address.into(),
            size: Default::default(),
            name: String::new(),
        };
        match place.clone() {
            Place::NewSpace { name, folder, machine: on, focus } => {
                let folder = if cwd.is_empty() { folder } else { cwd };
                let tab = Tab::new(&crate::model::fresh_id("tb"), "", pane);
                let space = Space::new(&crate::model::fresh_id("sp"), &name, &folder, on.clone(), tab);
                let id = space.id.clone();
                self.ws.add_space(space);
                if focus {
                    self.ws.active = Some(id);
                }
                self.save_document(on.or(machine));
            }
            Place::NewTab { space, name, focus } => {
                let tab = Tab::new(&crate::model::fresh_id("tb"), &name, pane);
                let tab_id = tab.id.clone();
                if let Some(space) = self.ws.space_by_id_mut(&space) {
                    space.tabs.push(tab);
                    if focus {
                        space.active = Some(tab_id);
                    }
                }
                self.save_document(machine);
            }
            Place::Split { pane: target, axis } => {
                if let Some(space) =
                    self.ws.spaces.iter_mut().find(|s| s.tabs.iter().any(|t| t.root.get_pane(&target).is_some()))
                    && let Some(tab) = space.tabs.iter_mut().find(|t| t.root.get_pane(&target).is_some())
                {
                    let container = crate::model::fresh_id("s");
                    let pane_id = pane.id.clone();
                    tab.root.split(&target, axis, crate::layout::Node::Pane(pane), &container);
                    tab.focused = Some(pane_id);
                    tab.zoomed = None;
                }
                self.save_document(machine);
            }
            Place::Keep { space } => {
                // A kept sub-agent gets a tab on the space's machine, beside
                // the space that was chosen.
                let target = space.or_else(|| {
                    self.ws.spaces.iter().find(|s| s.machine.as_deref() == machine.as_deref()).map(|s| s.id.clone())
                });
                if let Some(space_id) = target
                    && let Some(space) = self.ws.space_by_id_mut(&space_id)
                {
                    let tab = Tab::new(&crate::model::fresh_id("tb"), "", pane);
                    let tab_id = tab.id.clone();
                    space.tabs.push(tab);
                    space.active = Some(tab_id);
                    self.save_document(machine);
                }
            }
        }
    }

    // ---- attention: seen and pinned --------------------------------------

    /// Tells the person an agent needs them or finished, as the app does: a
    /// toast unless they are looking at it, a bell if sounds are on, and a
    /// settled tab comes back when one of its agents needs you. A sub-agent or
    /// a terminal with no pane never alerts: it isn't the person's work.
    pub(crate) fn alert_for(&mut self, address: &str, finished: bool) {
        let state = self.model.terminals.get(address).map(|t| t.state.clone()).unwrap_or_default();
        let looking = self.focused_address().as_deref() == Some(address) && self.focus != Focus::Agents;
        // Blocked (or errored) always alerts; leaving working alerts as done.
        let blocked = matches!(state.as_str(), "blocked" | "error");
        let done = finished && !blocked;
        if !blocked && !done {
            return;
        }
        // Only the person's own work rings: a sub-agent reports to its parent,
        // and a terminal with no pane belongs to someone else.
        let Some(terminal) = self.model.terminals.get(address) else { return };
        if terminal.parent.is_some() || self.ws.pane_of(address).is_none() {
            return;
        }
        // A finished turn the person was watching isn't news.
        if done && looking {
            return;
        }
        // Becoming blocked is news once, not on every later status event.
        if blocked && self.toast.as_ref().is_some_and(|t| t.address == address && t.blocked) {
            return;
        }
        if self.sounds {
            crate::keys::bell();
        }
        if blocked {
            // Needing you brings a settled tab back, as the app's alert does.
            if let Some(tab) = self.ws.pane_of(address).map(|p| p.id.clone())
                && let Some(space) =
                    self.ws.spaces.iter().find(|s| s.tabs.iter().any(|t| t.root.get_pane(&tab).is_some()))
                && let Some(tab) = space.tabs.iter().find(|t| t.root.get_pane(&tab).is_some())
                && tab.settled.is_some()
            {
                let id = tab.id.clone();
                self.ws.unsettle(&id);
            }
        }
        let name = terminal.display().to_string();
        let place = self
            .ws
            .pane_of(address)
            .and_then(|pane| {
                let space = self.ws.space_of_pane(&pane.id)?;
                let tab = space.tab_of(&pane.id)?;
                Some(format!("{} / {}", space.label(), tab.label(space)))
            })
            .unwrap_or_default();
        let (title, detail) =
            if blocked { (format!("{name} needs you"), place) } else { (format!("{name} finished"), place) };
        self.toast = Some(Toast { title, detail, address: address.into(), blocked, until: now_ms() + 8_000 });
    }

    /// Writes `herdr.seen=<turn>` for an agent a person is looking at, raising
    /// it only (and setting it when missing), once per turn. This is what
    /// turns "done" into "idle" on every client.
    fn mark_seen(&mut self) {
        let Some(address) = self.focused_address() else { return };
        if !matches!(self.focus, Focus::Pane | Focus::Composer | Focus::Tabs) {
            return;
        }
        let Some(t) = self.model.terminals.get(&address) else { return };
        if !t.is_agent() || !t.live {
            return;
        }
        let turn = t.turn;
        let known = t.seen_turn();
        let raise = known.is_none_or(|seen| turn > seen);
        if !raise {
            return;
        }
        if self.seen_owed.get(&address) == Some(&turn) {
            return;
        }
        self.seen_owed.insert(address.clone(), turn);
        let tag = self.core().new_tag();
        self.pending.insert(tag, Pending::Label { address: address.clone() });
        self.core().call(
            tag,
            "terminal.label",
            json!({"terminal": address, "labels": {"herdr.seen": turn.to_string()}}),
        );
    }

    /// Writes the `where` label (`space / tab`) each shown terminal is in, for
    /// the core's picker and `hc ls`. Written only when it changes.
    fn write_where(&mut self) {
        let mut want: HashMap<String, String> = HashMap::new();
        for space in &self.ws.spaces {
            for tab in &space.tabs {
                let place = format!("{} / {}", space.label(), tab.label(space));
                for address in tab.addresses() {
                    want.insert(address, place.clone());
                }
            }
        }
        for (address, place) in want {
            if self.where_written.get(&address) == Some(&place) {
                continue;
            }
            if !self.model.terminals.get(&address).is_some_and(|t| t.live) {
                continue;
            }
            self.where_written.insert(address.clone(), place.clone());
            let tag = self.core().new_tag();
            self.pending.insert(tag, Pending::Label { address: address.clone() });
            self.core().call(tag, "terminal.label", json!({"terminal": address, "labels": {"where": place}}));
        }
    }

    // ---- timers ----------------------------------------------------------

    /// Low-frequency work that doesn't depend on a clock:
    /// 1. Expire transient notice / toast by wall-clock.
    /// 2. Re-read the shown chat's transcript, which grows as the agent works
    ///    without any core event to wake the loop. This is pure file I/O and
    ///    needs no core connection.
    /// 3. Label updates (mark seen, write where) that happen in O(#visible)
    ///    with no disk IO.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        self.remember_panel();
        // Clear transient status/toast by time.
        if self.notice.is_some() {
            match self.notice_at {
                None => self.notice_at = Some(Instant::now()),
                Some(at) if at.elapsed() > Duration::from_secs(8) => {
                    self.notice = None;
                    self.notice_at = None;
                    changed = true;
                }
                _ => {}
            }
        } else {
            self.notice_at = None;
        }
        if self.toast.as_ref().is_some_and(|t| now_ms() >= t.until) {
            self.toast = None;
            changed = true;
        }
        // The shown chat's transcript: re-read its tail on a clock, so a turn
        // that only writes its file still appears. `chat_blocks` is cheap when
        // nothing grew (it returns the cached blocks), so this is not the old
        // 700ms full re-wrap. This needs no core connection: the file and the
        // terminal's screen are read directly.
        if self.right_side() == RightSide::Chat && self.last_chat.elapsed() > Duration::from_millis(700) {
            self.last_chat = Instant::now();
            if let Some(address) = self.focused_address() {
                let before = self.chats.get(&address).map(|t| t.len).unwrap_or(0);
                self.chat_blocks(&address);
                if self.chats.get(&address).map(|t| t.len).unwrap_or(0) != before {
                    changed = true;
                }
            }
        }
        if self.core.is_none() {
            return changed;
        }
        // Pure in-memory side effects — no file I/O, no network.
        self.adopt_new_terminals();
        self.prune_dead_panes();
        self.mark_seen();
        self.write_where();
        changed
    }

    pub fn quitting(&self) -> bool {
        self.quit
    }

    /// `app.reload_config`: reads `keys.json` and `settings.json` again and
    /// puts what they now say into the window, without a restart. The answer
    /// is the core's word for it — a broken file keeps what was in force and
    /// is named, as the app reports its last good version.
    pub fn reload_config(&mut self) -> String {
        let Some(dir) = self.config_home.clone().or_else(crate::config::home) else {
            return "no config folder to read".into();
        };
        let config = self.apply_config(crate::config::Config::load_from(&dir));
        match config.errors.first() {
            Some(error) => format!("{error}; what was in force stays"),
            None => "config reloaded".into(),
        }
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
        let mut saved = Saved::capture(&self.ws);
        saved.versions = self.versions.iter().map(|(m, v)| (m.clone().unwrap_or_default(), *v)).collect();
        saved.theme = Some(self.theme.clone());
        saved.sidebar = Some(self.sidebar_open);
        saved.agents = Some(self.agents_open);
        saved.agents_sort = Some(self.agents_sort.id().into());
        saved.sidebar_width = Some(self.sidebar_width);
        saved.panels = self.space_panels.clone();
        if let Ok(bytes) = serde_json::to_vec_pretty(&saved) {
            let _ = std::fs::write(path, bytes);
        }
    }
}

impl Prompt {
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

    pub(crate) fn delete(&mut self) {
        if self.cursor < self.text.len() {
            self.text.remove(self.cursor);
        }
    }

    pub(crate) fn move_left(&mut self) {
        if let Some(prev) = self.text[..self.cursor].chars().next_back() {
            self.cursor -= prev.len_utf8();
        }
    }

    pub(crate) fn move_right(&mut self) {
        if let Some(next) = self.text[self.cursor..].chars().next() {
            self.cursor += next.len_utf8();
        }
    }
}

/// Where byte `at` of `text` sits when wrapped at `width`: (column, row).
/// Wide characters (CJK, emoji, …) occupy two columns, so the cursor is
/// placed where the next character actually draws, not just after the byte.
pub fn cursor_in(text: &str, at: usize, width: u16) -> (u16, u16) {
    let width = width.max(1) as usize;
    // `at` is a byte offset; snap it back to a character boundary so a
    // mis-set cursor never slices through a multi-byte character.
    let at = (0..=at.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    let (mut row, mut col) = (0usize, 0usize);
    for ch in text[..at].chars() {
        if ch == '\n' {
            row += 1;
            col = 0;
            continue;
        }
        let w = ch.width().unwrap_or(0);
        if col + w > width {
            row += 1;
            col = 0;
        }
        col += w;
    }
    (col as u16, row as u16)
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The loop: draw, then wait for a terminal input event or a core message, or
/// a short timeout so the chat's transcript can be re-read while the agent
/// works. The timeout is the transcript's own cadence, not a busy poll.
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
        // Block for the next message — a terminal input event or a core
        // message. A short timeout wakes the loop even when nothing happened,
        // so `tick` can re-read the shown chat's transcript as the agent
        // writes it (the file grows without any core event).
        let msg = rx.recv_timeout(Duration::from_millis(150));
        match msg {
            Ok(msg) => dirty |= app.message(msg),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        // Drain any messages that arrived while handling the last one, so a
        // burst never waits for the next wakeup.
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

    #[test]
    fn a_wide_character_counts_two_columns_for_the_cursor() {
        // 你 is two columns wide; the cursor after it sits at column 2, not 1.
        assert_eq!(cursor_in("你", "你".len(), 20), (2, 0));
        assert_eq!(cursor_in("a你", "a你".len(), 20), (3, 0));
        // A wide character that cannot fit on the row wraps to the next.
        assert_eq!(cursor_in("a你", "a你".len(), 2), (2, 1));
    }

    #[test]
    fn a_broken_settings_file_leaves_the_window_as_it_was() {
        // Reload puts a file's word into the window only when it read: a
        // broken `settings.json` keeps the theme and the parts shown, as the
        // app keeps its last good version.
        let mut app = App::new();
        app.theme = "ink".into();
        app.sidebar_open = false;
        let keys: crate::config::Keys =
            serde_json::from_str(r#"{"global":{"ctrl-shift-r":"app.reload_config"}}"#).unwrap();
        let config = crate::config::Config {
            keys: keys.clone(),
            settings: crate::config::Settings { theme: Some("moss".into()), ..Default::default() },
            errors: vec!["settings.json: expected value".into()],
        };
        let config = app.apply_config(config);
        assert_eq!(app.theme, "ink", "the broken settings file changed nothing");
        assert!(!app.sidebar_open, "nor the parts shown");
        assert_eq!(app.keys.global.len(), 1, "a keys file that read still applies");
        assert!(!config.loaded("settings.json"));
        assert!(config.loaded("keys.json"));
    }

    #[test]
    fn a_reload_puts_a_clean_file_into_the_window() {
        let mut app = App::new();
        app.theme = "graphite".into();
        let config = crate::config::Config {
            settings: crate::config::Settings {
                theme: Some("moss".into()),
                sidebar: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        app.apply_config(config);
        assert_eq!(app.theme, "moss");
        assert!(!app.sidebar_open);
    }

    #[test]
    fn stale_or_vanished_terminals_reconcile_without_notice() {
        let mut app = App::new();
        let pane_live = Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() };
        let pane_gone = Pane { id: "p2".into(), terminal: "t26".into(), size: Default::default(), name: String::new() };
        let mut space = Space::new("sp1", "repo", "/tmp/repo", None, Tab::new("tb1", "one", pane_live));
        space.tabs.push(Tab::new("tb2", "two", pane_gone));
        app.ws.add_space(space);
        app.model.terminals.insert("t1".into(), Terminal { address: "t1".into(), live: true, ..Default::default() });
        app.model.terminals.insert("t26".into(), Terminal { address: "t26".into(), live: true, ..Default::default() });
        app.views.insert("t26".into(), View::new("t26", 80, 24));

        // 1. A fresh terminal.list without t26 marks t26 dead and prunes its pane.
        app.absorb_list(&json!({"terminals": [{"address": "t1", "state": "live", "cwd": "/tmp/repo"}]}));
        assert!(!app.model.terminals["t26"].live, "vanished terminal is marked dead");
        app.prune_dead_panes();
        assert!(app.ws.pane_of("t26").is_none(), "dead pane is removed");
        assert!(app.ws.pane_of("t1").is_some(), "live pane stays");

        // 2. Pending::Attach, Pending::Label, Pending::Kill, and Pending::Other
        //    answering not_found never surface `no terminal "t26"` in app.notice.
        let not_found = || Err(RpcError { message: "no terminal \"t26\"".into(), kind: Some("not_found".into()) });
        for (tag, pending) in [
            (1, Pending::Attach { address: "t26".into() }),
            (2, Pending::Label { address: "t26".into() }),
            (3, Pending::Kill { address: "t26".into() }),
            (4, Pending::Other),
        ] {
            app.pending.insert(tag, pending);
            app.reply(tag, not_found());
            assert!(app.notice.is_none(), "not_found must not flash in status bar (tag {tag})");
        }

        // 3. A stale document arriving after `listed == true` drops unknown t26.
        app.listed = true;
        app.model.terminals.remove("t26");
        let stale: Document = serde_json::from_value(json!({
            "spaces": [{
                "id": "sp1",
                "name": "repo",
                "folder": "/tmp/repo",
                "tabs": [
                    {"id": "tb1", "name": "one", "root": {"type": "block", "id": "p1", "content": {"terminal": "t1"}}},
                    {"id": "tb2", "name": "two", "root": {"type": "block", "id": "p2", "content": {"terminal": "t26"}}}
                ]
            }]
        }))
        .unwrap();
        app.apply_document(None, stale, 2);
        assert!(app.ws.pane_of("t1").is_some(), "live t1 stays after applying doc");
        assert!(app.ws.pane_of("t26").is_none(), "stale doc cannot re-introduce missing t26");
        assert!(app.notice.is_none());
    }

    #[test]
    fn prompt_and_composer_handle_multibyte_utf8_cursor_movement() {
        let mut app = App::new();
        app.focus = Focus::Composer;
        for ch in "你好世界".chars() {
            app.key(KeyEvent::new(KeyCode::Char(ch), crossterm::event::KeyModifiers::NONE), None);
        }
        assert_eq!(app.composer, "你好世界");
        app.key(KeyEvent::new(KeyCode::Left, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Left, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Char('!'), crossterm::event::KeyModifiers::NONE), None);
        assert_eq!(app.composer, "你好!世界");
        app.key(KeyEvent::new(KeyCode::Home, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Delete, crossterm::event::KeyModifiers::NONE), None);
        assert_eq!(app.composer, "好!世界");

        app.open_prompt("Rename", "中文标题", "hint", Ask::Rename(Rename::Tab("tb1".into())));
        app.key(KeyEvent::new(KeyCode::Left, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Backspace, crossterm::event::KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().unwrap().text, "中文题");
    }

    #[test]
    fn chat_blocks_surfaces_terminal_screen_and_status_errors_after_prior_turns() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-chat-err-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout.jsonl");
        std::fs::write(
            &path,
            concat!(
                r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"earlier answer"}]}}}"#,
                "\n",
                r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":"你好"}]}}}"#,
                "\n"
            ),
        )
        .unwrap();

        let mut app = App::new();
        app.home = Some(dir.clone());
        app.model.terminals.insert(
            "t1p".into(),
            Terminal {
                address: "t1p".into(),
                agent: "codex".into(),
                state: "error".into(),
                cwd: dir.to_string_lossy().into_owned(),
                live: true,
                status_ms: 1_700_000_000_000,
                ..Default::default()
            },
        );
        app.chats.insert("t1p".into(), Transcript::open(path.clone()));
        let mut view = View::new("t1p", 100, 24);
        view.screen.write(b"\r\n\xe2\x96\xa0 Missing environment variable: `SUPER_RELAY_KEY`.\r\n");
        app.views.insert("t1p".into(), view);

        let blocks = app.chat_blocks("t1p");
        assert!(
            blocks.iter().any(|b| matches!(b, ChatBlock::Error(m) if m.contains("SUPER_RELAY_KEY"))),
            "screen error is surfaced even after earlier turns: {blocks:?}"
        );

        // If the transcript itself records the same error, do not duplicate it.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(
                    f,
                    r#"{{"type":"event_msg","payload":{{"type":"error","message":"Missing environment variable: `SUPER_RELAY_KEY`."}}}}"#
                )
            })
            .unwrap();
        let blocks = app.chat_blocks("t1p");
        let err_count = blocks.iter().filter(|b| matches!(b, ChatBlock::Error(_))).count();
        assert_eq!(err_count, 1, "transcript error and screen error must not duplicate: {blocks:?}");

        // Status message alone (without a screen error line) is also shown.
        app.views.insert("t1p".into(), View::new("t1p", 100, 24));
        app.model.terminals.get_mut("t1p").unwrap().state = "blocked".into();
        app.model.terminals.get_mut("t1p").unwrap().message = "Permission required: run git push".into();
        app.chats.get_mut("t1p").unwrap().blocks.pop();
        let blocks = app.chat_blocks("t1p");
        assert!(
            blocks.iter().any(|b| matches!(b, ChatBlock::Error(m) if m.contains("Permission required"))),
            "core status.msg is shown in chat mode: {blocks:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_surfaces_pending_confirmation_prompt_when_empty_and_after_prior_turns() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-chat-prompt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut app = App::new();
        app.home = Some(dir.clone());
        app.model.terminals.insert(
            "t2p".into(),
            Terminal {
                address: "t2p".into(),
                agent: "codex".into(),
                state: "blocked".into(),
                cwd: dir.to_string_lossy().into_owned(),
                live: true,
                ..Default::default()
            },
        );
        let mut view = View::new("t2p", 100, 24);
        view.screen.write(
            b"Hooks need review\r\n> 1. Review hooks\r\n  2. Trust all and continue\r\nenter confirm \xc2\xb7 esc skip\r\n",
        );
        app.views.insert("t2p".into(), view);

        // Brand-new codex with no rollout file yet: chat_missing surfaces the prompt instead of empty/no session.
        assert!(app.chat_blocks("t2p").is_empty());
        let missing = app.chat_missing("t2p").expect("missing reason");
        assert!(
            matches!(missing, chat::Missing::Prompt { ref what } if what.contains("Hooks need review") && what.contains("Trust all and continue")),
            "empty chat surfaces pending confirmation prompt: {missing:?}"
        );

        // Even when a prior rollout exists in the same folder, chat_blocks appends ChatBlock::Prompt.
        let path = dir.join("prior.jsonl");
        std::fs::write(
            &path,
            concat!(
                r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":"codex"}]}}}"#,
                "\n"
            ),
        )
        .unwrap();
        app.chats.insert("t2p".into(), Transcript::open(path));
        let blocks = app.chat_blocks("t2p");
        assert!(
            blocks.iter().any(|b| matches!(b, ChatBlock::Prompt(p) if p.contains("Hooks need review"))),
            "chat_blocks surfaces pending confirmation prompt after prior turns: {blocks:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_chat_render_is_keyed_by_transcript_length() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-chat-len-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        std::fs::write(&path, "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n").unwrap();

        let mut app = App::new();
        app.home = Some(dir.clone());
        app.model.terminals.insert(
            "t".into(),
            Terminal {
                address: "t".into(),
                agent: "claude".into(),
                state: "idle".into(),
                cwd: dir.to_string_lossy().into_owned(),
                live: true,
                ..Default::default()
            },
        );
        app.chats.insert("t".into(), Transcript::open(path.clone()));

        let first = app.chat_blocks("t");
        assert!(!first.is_empty(), "the first poll reads the line: {first:?}");
        let len_after_first = app.chats.get("t").unwrap().len;
        // A second call with nothing new appended must not add a block.
        let second = app.chat_blocks("t");
        assert_eq!(second, first, "an unchanged transcript returns the cached blocks");
        assert_eq!(app.chats.get("t").unwrap().len, len_after_first, "no new lines means no re-read");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_send_puts_the_text_back_in_the_composer() {
        let mut app = App::new();
        app.focus = Focus::Composer;
        app.model.terminals.insert(
            "t".into(),
            Terminal { address: "t".into(), agent: "codex".into(), state: "blocked".into(), live: true, ..Default::default() },
        );
        app.ws.add_space(crate::workspace::Space::new(
            "sp1",
            "repo",
            "/repo",
            None,
            crate::workspace::Tab::new(
                "tb1",
                "one",
                crate::layout::Pane { id: "p1".into(), terminal: "t".into(), size: Default::default(), name: String::new() },
            ),
        ));
        app.composer = "do the thing".into();
        app.composer_at = app.composer.len();

        // A refused send (blocked agent) holds the text and puts it back.
        app.pending.insert(9, Pending::Send { address: "t".into(), text: "do the thing".into() });
        app.reply(9, Err(RpcError { message: "t is blocked (permission)".into(), kind: Some("blocked".into()) }));
        assert_eq!(app.composer, "do the thing", "a failed send restores the composer");
        assert_eq!(app.composer_at, app.composer.len());
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("not sent")), "the notice says why: {:?}", app.notice);

        // A successful send leaves it cleared (and does not resurrect it).
        app.composer.clear();
        app.composer_at = 0;
        app.pending.insert(10, Pending::Send { address: "t".into(), text: "gone".into() });
        app.reply(10, Ok(json!({"status": "working", "turn": 1})));
        assert_eq!(app.composer, "", "a sent message stays cleared");
    }

    #[test]
    fn the_tick_re_reads_the_shown_chats_transcript_without_a_core() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-tick-chat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        std::fs::write(&path, "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n").unwrap();

        let mut app = App::new();
        app.home = Some(dir.clone());
        app.model.terminals.insert(
            "t".into(),
            Terminal {
                address: "t".into(),
                agent: "claude".into(),
                state: "idle".into(),
                cwd: dir.to_string_lossy().into_owned(),
                live: true,
                ..Default::default()
            },
        );
        // The terminal is the shown chat, so the transcript must be re-read.
        app.ws.add_space(crate::workspace::Space::new(
            "sp1",
            "repo",
            &dir.to_string_lossy(),
            None,
            crate::workspace::Tab::new(
                "tb1",
                "one",
                crate::layout::Pane { id: "p1".into(), terminal: "t".into(), size: Default::default(), name: String::new() },
            ),
        ));
        app.ws.active = Some("sp1".into());
        app.sides.insert("t".into(), RightSide::Chat);
        app.right = RightSide::Chat;
        // Force the next tick past the 700ms gate.
        app.last_chat = Instant::now() - Duration::from_secs(1);

        // No core is connected: the transcript read must still happen.
        assert!(app.core.is_none());
        // First poll: read the seed, so a later append is what tick picks up.
        let mut t = Transcript::open(path.clone());
        t.poll();
        app.chats.insert("t".into(), t);
        assert_eq!(app.chats.get("t").unwrap().len, 1);

        // The agent appends its answer while nothing else changes.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(f, "{{\"type\":\"assistant\",\"message\":{{\"content\":\"done\"}}}}")
            })
            .unwrap();

        // tick re-reads the file even though there was no core message.
        assert!(app.tick(), "the transcript grew, so tick reports a change");
        assert_eq!(app.chats.get("t").unwrap().len, 2, "the appended answer was read");

        // A second tick with nothing new is a no-op.
        assert!(!app.tick(), "no growth, no change");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_chat_render_shows_new_lines_after_the_transcript_grows() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-chat-render-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        std::fs::write(&path, "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n").unwrap();

        let mut app = App::new();
        app.home = Some(dir.clone());
        app.model.terminals.insert(
            "t".into(),
            Terminal {
                address: "t".into(),
                agent: "codex".into(),
                state: "working".into(),
                cwd: dir.to_string_lossy().into_owned(),
                live: true,
                ..Default::default()
            },
        );
        app.chats.insert("t".into(), Transcript::open(path.clone()));

        let t = crate::theme::GRAPHITE;
        let first = app.chat_render("t", 40, &t);
        let text = |lines: &[ratatui::text::Line]| {
            lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n")
        };
        assert!(text(&first).contains("hi"), "the seed line renders: {}", text(&first));

        // The agent writes its answer; the render must pick it up on the next
        // call (this is what a frame after tick sees).
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(f, "{{\"type\":\"assistant\",\"message\":{{\"content\":\"done\"}}}}")
            })
            .unwrap();
        let second = app.chat_render("t", 40, &t);
        assert!(text(&second).contains("done"), "the new answer renders after growth: {}", text(&second));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
