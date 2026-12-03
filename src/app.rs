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

use crate::command::Action;
use crate::core::{CLOSE, Core, DATA, Msg, RpcError};
use crate::layout::{Axis, Pane};
use crate::model::{Machine, Model, Saved, Terminal};
use crate::term::View;
use crate::workspace::{Document, Space, Tab, Workspace};

/// The document name the desktop app uses for spaces, tabs and splits.
pub const DOC: &str = "herdr-app";

/// The sidebar's default, minimum and maximum widths in columns.
pub const SIDEBAR_DEFAULT_WIDTH: u16 = 30;
pub const SIDEBAR_MIN_WIDTH: u16 = 16;
pub const SIDEBAR_MAX_WIDTH: u16 = 120;

/// How often the window asks the core for its machines. The core has no event
/// for a line dropping or coming back, and asks slowly itself (a failed login
/// is retried up to every 10 minutes), so a short clock here is the only way
/// the sidebar follows it without the person clicking.
const MACHINE_REFRESH: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus {
    Pane,
    Agents,
    Tabs,
    Sidebar,
}

/// Where a click landed, as the last draw laid the window out.
#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    Space(String),
    /// A space's fold chevron: folds its working tab rows away or back.
    FoldSpace(String),
    /// A currently working tab row nested directly under its space (by tab id).
    SpaceTab(String),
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
    /// The divider between two panes of a tab: (tab, the left/top pane id, the axis).
    Divider(String, String, Axis),
    /// The vertical divider between the sidebar and the main area: dragging it
    /// resizes the sidebar.
    SidebarDivider,
    /// A machine's `+` button or empty-group `+ New space there` row.
    NewSpaceOn(Option<String>),
    /// `+ Add machine` in the settings sheet's machines section.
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
    /// A `Recently` agent row's dismiss (`×`) button, moving it into `Idle`.
    DismissRecent(String),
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
    /// A machine's "reconnect" on its header: dial it again.
    MachineConnect(String),
    /// Open a mosh terminal to a machine.
    MachineMosh(String),
    /// `+ Mosh` in the settings sheet's machines section.
    MoshMachine,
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
    /// The active upload server badge on the status line.
    UploadBadge,
    /// The copy-URL button in the upload overlay.
    UploadCopy,
    /// The stop-server button in the upload overlay.
    UploadStop,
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
    /// A dial of a machine: `machine.connect`'s answer is the machine's line
    /// now, so a failed dial can say why instead of looking like nothing.
    Connect {
        machine: String,
    },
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
    /// The `git commit` answer: re-read the changes. `message`, `folder` and
    /// `machine` are kept for a retry; `ident` is the identity git said it had
    /// none of, when it did (a retry with one never asks again).
    Commit {
        folder: String,
        machine: Option<String>,
        message: String,
        ident: Option<(String, String)>,
    },
    /// A worktree being made: whether its branch already exists.
    WorktreeBranch {
        folder: String,
        machine: Option<String>,
        path: String,
        branch: String,
        exists: bool,
    },
    /// A `terminal.put` upload in flight; on success its landed path is pasted
    /// into `address` and (for HTTP uploads) sent back to the client.
    Put {
        address: String,
        name: String,
        reply: Option<std::sync::mpsc::Sender<Result<crate::put::UploadReceipt, String>>>,
    },
    Other,
}

/// Where a terminal being started goes once the core names it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    /// A new space, then a new tab in it. `focus` false keeps the shown one.
    NewSpace { name: String, tab: String, folder: String, machine: Option<String>, focus: bool },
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
    /// A target to connect to over mosh.
    Mosh,
    /// A name: for a space, tab or pane.
    Rename(Rename),
    /// A branch for a new worktree of the focused folder's repo.
    WorktreeNew { folder: String, machine: Option<String> },
    /// A folder and a command for a terminal opened from the palette.
    TerminalOpen,
    /// A commit message for the Changes panel's folder.
    Commit { folder: String, machine: Option<String> },
    /// A local file path to send to a terminal via `terminal.put`.
    PutFile { address: String },
    /// A short task note / goal (`hctui.goal` label) for a terminal.
    Goal { address: String },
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

/// Which sidebar agent currently merits the floating context preview card,
/// along with its on-screen anchor row and whether it sits in `Recently`.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextPreview {
    pub address: String,
    pub row_rect: Rect,
    pub is_recent: bool,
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
    /// The sidebar row the keyboard is on.
    pub sidebar_cursor: Option<Hit>,
    pub tab_cursor: Option<String>,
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
    /// Whether the built-in browser upload overlay is shown.
    pub upload_open: bool,
    /// Active built-in HTTP upload server (started by `terminal.upload`).
    pub upload: Option<crate::put::UploadServer>,
    /// Options for `terminal.upload` from `settings.json`.
    pub upload_config: crate::config::UploadConfig,
    /// Sender to the main event loop, cloned into background helpers like the
    /// HTTP upload server.
    pub(crate) tx: Option<std::sync::mpsc::Sender<Msg>>,
    /// Test override for reading a clipboard image; None reads the real OS clipboard.
    pub clipboard_image: Option<crate::put::ClipboardImageReader>,
    /// Whether a ctrl-click may hand a path or URL to the system's handler.
    /// Off in tests, which must never start a program on the machine.
    pub open_links: bool,
    /// Whether `copy` may reach the machine's clipboard. Off in tests, which
    /// must never leave the person's clipboard holding a test's URL or text.
    pub copy_to_clipboard: bool,
    /// One line at the bottom: what just happened.
    pub notice: Option<String>,
    /// When the current notice appeared, so transient notices clear cleanly.
    notice_at: Option<Instant>,
    /// The bounding rect of the topmost open overlay, so clicking outside it
    /// dismisses the overlay.
    pub overlay_rect: Option<Rect>,
    /// Whether at least one `terminal.list` snapshot has been received.
    pub listed: bool,
    /// When `machine.list` was last asked. A machine's line changes inside the
    /// core (a dropped ssh, a retry that worked) and the core sends no event
    /// for it, so the sidebar's view of it is refreshed on a clock.
    last_machines: Option<Instant>,
    /// Terminals freshly started by this screen, protected briefly from being
    /// pruned before the core's list includes them.
    born: HashMap<String, Instant>,
    /// The shown space's folder's git branch, when it is in a repo.
    pub branch: Option<String>,
    /// Each space's folder's branch, by space id, for the row's tail.
    pub space_branches: std::collections::BTreeMap<String, String>,
    pub(crate) pending: HashMap<u64, Pending>,
    pub(crate) quit: bool,
    /// Where clicks land, from the last draw.
    pub hits: Vec<(Hit, Rect)>,
    /// The pane drag in progress: the cell it started on, and its pane.
    pub drag: Option<(String, (u16, u16))>,
    /// Active mouse button press forwarded to a mouse-tracking program in a pane,
    /// so its subsequent drag and release events are delivered to the same program.
    pub(crate) program_mouse: Option<(String, crate::vt::Button)>,
    /// The text selection shown in the pane, as screen cells.
    pub selection: Option<((u16, u16), (u16, u16))>,
    /// A selection a command made (not a drag), with its anchor and moving
    /// end in grid coordinates, so it can be walked with `terminal.adjust_selection`.
    pub selection_grid: Option<((i32, u16), (i32, u16))>,
    /// The mode the command-made selection was marked in: `cell`, `word` or
    /// `line`, kept so `terminal.adjust_selection` re-marks it the same way.
    pub selection_mode: String,
    /// The divider being dragged: (tab, left/top pane id, axis, last coord).
    pub divider_drag: Option<(String, String, Axis, u16)>,
    /// Whether the sidebar divider is being dragged left or right.
    pub sidebar_drag: bool,
    /// The window's last drawn width in columns, for clamping drags.
    pub window_width: u16,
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
    /// A space picked up by a press `(space_id, moved)`, to reorder if dragged over another space.
    pub space_drag: Option<(String, bool)>,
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
    /// Where this screen's local view state (`<session>.json`) is saved, from
    /// the environment the window connected with.
    pub state_path: Option<std::path::PathBuf>,
    /// Whether workspace/terminal state changed since the last reconcile pass.
    pub(crate) reconcile_dirty: bool,
    /// The parts of the window that can be hidden.
    pub sidebar_open: bool,
    pub agents_open: bool,
    pub sidebar_width: u16,
    /// The machines whose sidebar group is folded.
    pub folded: std::collections::BTreeSet<String>,
    /// Spaces whose nested active working items are folded away, by space id.
    pub folded_spaces: std::collections::BTreeSet<String>,
    /// How the agents panel groups its rows: priority sections, or by space.
    pub agents_sort: crate::agents::Sort,
    /// The groups and agents folded in the agents panel, by `agents::Line` key.
    pub folded_agents_list: std::collections::BTreeSet<String>,
    /// The row with the pointer, for the pin button that shows on hover.
    pub agents_hover: Option<String>,
    /// True when the latest sidebar interaction came from keyboard `↑↓` rather
    /// than mouse motion, so the context preview card follows the keyboard cursor.
    pub preview_from_cursor: bool,
    /// Suppresses hover-triggered context preview after clicking into a pane or
    /// typing until the pointer moves again or keyboard sidebar navigation resumes.
    pub preview_suppressed: bool,
    /// The agents panel's rows as last drawn, top to bottom: what ↑↓ walk.
    pub agents_rows: Vec<Hit>,
    /// Earliest ms-since-epoch at which a `Recently` entry expires into `Idle`,
    /// so the main loop wakes up and redraws on time even while idle.
    pub(crate) recent_expiry_ms: Option<u64>,
    /// Idle agents manually dismissed from `Recently` into `Idle`, keyed by
    /// address with the `activity_ms` at dismissal so newer activity restores them.
    pub recent_dismissed: BTreeMap<String, u64>,
    /// How far the spaces list is scrolled down, in rows, so the open space
    /// stays in view on a short window (the app scrolls it into view).
    pub sidebar_scroll: u16,
    /// How far the agents list is scrolled down, in rows.
    pub agents_scroll: u16,
    /// Whether the spaces scroll auto-follows the active space / cursor
    /// (cleared while the user manually scrolls with the mouse wheel).
    pub sidebar_scroll_follow: bool,
    /// Whether the agents scroll auto-follows the keyboard cursor.
    pub agents_scroll_follow: bool,
    /// Last drawn rect of the spaces section, for mouse-wheel scrolling.
    pub spaces_rect: Option<Rect>,
    /// Last drawn rect of the agents section, for mouse-wheel scrolling.
    pub agents_rect: Option<Rect>,
    /// The ssh config the machine-add menu reads; None: `~/.ssh/config`.
    pub ssh_config: Option<std::path::PathBuf>,
    /// Override for the `mosh` executable (tests); None uses `$HCTUI_MOSH` or `"mosh"`.
    pub mosh_bin: Option<String>,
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
            sidebar_cursor: None,
            tab_cursor: None,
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
            upload_open: false,
            upload: None,
            upload_config: crate::config::UploadConfig::default(),
            tx: None,
            clipboard_image: None,
            open_links: true,
            // A unit test never leaves the machine's clipboard holding its text;
            // an integration test sets this off too (it links a non-test lib).
            copy_to_clipboard: !cfg!(test),
            notice: None,
            notice_at: None,
            overlay_rect: None,
            listed: false,
            last_machines: None,
            born: HashMap::new(),
            branch: None,
            space_branches: std::collections::BTreeMap::new(),
            pending: HashMap::new(),
            quit: false,
            hits: Vec::new(),
            drag: None,
            program_mouse: None,
            selection: None,
            selection_grid: None,
            selection_mode: "cell".to_string(),
            divider_drag: None,
            sidebar_drag: false,
            window_width: 0,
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
            state_path: None,
            reconcile_dirty: true,
            sidebar_open: true,
            agents_open: true,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            folded: std::collections::BTreeSet::new(),
            folded_spaces: std::collections::BTreeSet::new(),
            agents_sort: crate::agents::Sort::Priority,
            folded_agents_list: std::collections::BTreeSet::new(),
            agents_hover: None,
            preview_from_cursor: false,
            preview_suppressed: false,
            agents_rows: Vec::new(),
            recent_expiry_ms: None,
            recent_dismissed: BTreeMap::new(),
            sidebar_scroll: 0,
            agents_scroll: 0,
            sidebar_scroll_follow: true,
            agents_scroll_follow: true,
            spaces_rect: None,
            agents_rect: None,
            ssh_config: None,
            mosh_bin: None,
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
        self.state_path = Self::saved_path_in(&env);
        self.tx = Some(tx.clone());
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
            self.sidebar_width =
                config.settings.sidebar_width.unwrap_or(SIDEBAR_DEFAULT_WIDTH).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
            self.sounds = config.settings.sounds.unwrap_or(true);
            self.worktree_dir = config.settings.worktrees.as_ref().and_then(|w| w.directory.clone());
            self.upload_config = config.settings.upload.clone().unwrap_or_default();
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
            if let Some(theme) = saved.theme {
                self.theme = theme;
            }
            if let Some(sidebar) = saved.sidebar {
                self.sidebar_open = sidebar;
            }
            if let Some(agents) = saved.agents {
                self.agents_open = agents;
            }
            if let Some(sort) = saved.agents_sort.as_deref().and_then(crate::agents::Sort::from_id) {
                self.agents_sort = sort;
            }
            self.sidebar_width =
                saved.sidebar_width.unwrap_or(self.sidebar_width).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
            self.space_panels = saved.panels;
            self.recent_dismissed = saved.recent_dismissed;
        }
        // Spaces in the document whose terminals are gone are not shown.
        self.listed = listed;
        if listed {
            self.recent_dismissed.retain(|addr, _| self.model.terminals.contains_key(addr));
            self.prune_dead_panes();
            self.prune_unknown_panes();
        }
        // Only a document an earlier bug left with repeated ids is healed.
        // A clean one is never written back just for having been read: another
        // screen shows the layout its own way and writes it too, and two
        // screens trading "cleaned" copies flicker the window forever.
        let corrupt: Vec<Option<String>> = self
            .documents
            .iter()
            .filter(|(machine, doc)| doc.has_duplicate_ids(machine.as_deref()))
            .map(|(machine, _)| machine.clone())
            .collect();
        for machine in corrupt {
            self.save_document(machine);
        }
        self.prune_views();
        self.attach_all();
        self.apply_terminal_colors();
        self.subscribe();
        // Ask once for any document not already read synchronously above; from
        // here on, the core's `doc` events drive re-reads, never a timer.
        self.poll_documents();
        self.reconcile_dirty = true;
    }

    /// The widest the sidebar can be in the current window while leaving room
    /// for its 1-column divider, at least 20 columns for the main area, and any
    /// open right-hand panel.
    pub fn sidebar_max_width(&self) -> u16 {
        if self.window_width == 0 {
            return SIDEBAR_MAX_WIDTH;
        }
        let panel = if matches!(self.panel, Panel::None) { 0 } else { 40.min(self.window_width / 2) };
        self.window_width.saturating_sub(panel + 21).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
    }

    /// The sidebar's width in columns as drawn, or 0 when hidden.
    pub fn sidebar_rendered_width(&self) -> u16 {
        if self.sidebar_open {
            self.sidebar_width.clamp(SIDEBAR_MIN_WIDTH, self.sidebar_max_width())
        } else {
            0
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
        let mut machines = std::collections::BTreeSet::new();
        for (pane, machine) in panes {
            self.ws.remove_pane(&pane);
            machines.insert(machine);
        }
        self.reconcile_dirty = true;
        for machine in machines {
            self.save_document(machine);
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
        let now_ts = now_ms();
        for record in records {
            let mut t = Terminal::from_record(record);
            if let Some(prev) = self.model.terminals.get(&t.address) {
                if prev.foreground == t.foreground {
                    t.foreground_ms = prev.foreground_ms;
                } else {
                    t.foreground_ms = now_ts;
                }
            }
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

    /// Drops the views of terminals that are gone.
    fn prune_views(&mut self) {
        let mut live: Vec<String> = self.ws.addresses();
        live.extend(self.showing.values().cloned());
        if let Some(peek) = &self.peek {
            live.push(peek.address.clone());
        }
        self.views.retain(|a, _| live.contains(a));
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
        let theme = self.theme_obj();
        let view = self.views.get_mut(address).expect("just attached");
        view.set_theme_colors(crate::theme::rgb(theme.terminal_foreground), crate::theme::rgb(theme.background));
        if let Some(core) = core {
            view.resize(core, cols, rows);
        }
        view
    }

    /// Hands the theme's terminal colors to every view, so a theme change shows
    /// on screens already made as well as on the next ones drawn.
    pub fn apply_terminal_colors(&mut self) {
        let theme = self.theme_obj();
        let (fg, bg) = (crate::theme::rgb(theme.terminal_foreground), crate::theme::rgb(theme.background));
        for view in self.views.values_mut() {
            view.set_theme_colors(fg, bg);
        }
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

    /// The agents panel and per-space active items as drawn: the sort, the
    /// folded groups and spaces, and the sub-agent trees.
    pub fn agents_list(&self) -> crate::agents::List {
        crate::agents::build(
            &self.model,
            &self.ws,
            self.agents_sort,
            &self.folded_agents_list,
            &self.folded_agents,
            &self.folded_spaces,
            &self.recent_dismissed,
            now_ms(),
        )
    }

    /// Moves a `Recently` idle agent into `Idle` until it has newer activity.
    pub(crate) fn dismiss_recent(&mut self, address: &str) -> bool {
        let Some(t) = self.model.terminals.get(address) else { return false };
        let at = crate::agents::activity_ms(t);
        if at == 0 {
            return false;
        }
        self.recent_dismissed.insert(address.to_string(), at);
        if self.agents_hover.as_deref() == Some(address) {
            self.agents_hover = None;
        }
        true
    }

    /// Resolves which sidebar agent (hovered by mouse or selected by keyboard
    /// `↑↓`) should show the compact floating context preview card. Pure
    /// decision logic with no IO so it tests without a terminal.
    pub fn context_preview(
        &self,
        sidebar_hits: &[(Hit, Rect)],
        list: &crate::agents::List,
    ) -> Option<ContextPreview> {
        if !self.sidebar_open
            || self.help
            || self.upload_open
            || self.settings_open
            || self.prompt.is_some()
            || self.confirm.is_some()
            || self.palette.is_some()
            || self.new_menu.is_some()
            || self.menu.is_some()
            || self.peek.is_some()
            || self.sidebar_drag
            || self.divider_drag.is_some()
            || self.pane_drag.is_some()
            || self.tab_drag.is_some()
            || self.space_drag.is_some()
        {
            return None;
        }

        let find_agent_row = |addr: &str| -> Option<Rect> {
            sidebar_hits
                .iter()
                .find(|(h, _)| matches!(h, Hit::AgentRow(a) | Hit::SubRow(a) if a == addr))
                .map(|(_, r)| *r)
        };
        let resolve_space_tab = |tab_id: &str| -> Option<String> {
            list.space_active
                .values()
                .flat_map(|s| s.tabs.iter())
                .find(|t| t.tab_id == tab_id)
                .map(|t| t.agent.clone().unwrap_or_else(|| t.terminal.clone()))
        };

        let cursor_candidate = match (self.focus, self.sidebar_cursor.as_ref()) {
            (Focus::Agents, Some(Hit::AgentRow(addr) | Hit::SubRow(addr))) => {
                find_agent_row(addr).map(|r| (addr.clone(), r))
            }
            (Focus::Sidebar, Some(Hit::SpaceTab(tab_id))) => sidebar_hits
                .iter()
                .find(|(h, _)| matches!(h, Hit::SpaceTab(id) if id == tab_id))
                .and_then(|(_, r)| resolve_space_tab(tab_id).map(|addr| (addr, *r))),
            _ => None,
        };

        let hover_candidate = if self.preview_suppressed {
            None
        } else if let Some((hx, hy)) = self.hover {
            let hit = sidebar_hits.iter().rev().find(|(_, r)| r.contains((hx, hy).into()));
            match hit {
                Some((
                    Hit::AgentRow(addr)
                    | Hit::SubRow(addr)
                    | Hit::PinAgent(addr)
                    | Hit::FoldAgent(addr)
                    | Hit::DismissRecent(addr),
                    r,
                )) => Some((addr.clone(), find_agent_row(addr).unwrap_or(*r))),
                Some((Hit::SpaceTab(tab_id), r)) => resolve_space_tab(tab_id).map(|addr| (addr, *r)),
                _ => None,
            }
        } else if let Some(addr) = self.agents_hover.as_deref() {
            find_agent_row(addr).map(|r| (addr.to_string(), r))
        } else {
            None
        };

        let (address, row_rect) = if self.preview_from_cursor && matches!(self.focus, Focus::Agents | Focus::Sidebar) {
            cursor_candidate.or(hover_candidate)?
        } else {
            hover_candidate.or(cursor_candidate)?
        };

        if !self.model.terminals.get(&address).is_some_and(Terminal::has_context) {
            return None;
        }
        let is_recent = list
            .lines
            .iter()
            .any(|l| matches!(l, crate::agents::Line::Agent { address: a, recent: true, .. } if a == &address));
        Some(ContextPreview { address, row_rect, is_recent })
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
            Msg::Upload { name, bytes, reply } => self.handle_http_upload(name, bytes, reply),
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
                    "foreground" => {
                        let fg = crate::model::Foreground::from_value(data);
                        if let Some(t) = self.model.terminals.get_mut(&address) {
                            let changed = t.foreground != fg;
                            if let Some(ref f) = fg
                                && !f.cwd.is_empty()
                            {
                                t.cwd = f.cwd.clone();
                            }
                            t.foreground = fg;
                            if changed {
                                t.foreground_ms = now_ms();
                            }
                            changed
                        } else {
                            false
                        }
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
                        // If a live toast belongs to this agent, refresh its title/detail
                        // so a Stop/Notification hook label arriving right after `turn`
                        // surfaces immediately without resetting the timer.
                        if let Some(blocked) = self.toast.as_ref().filter(|t| t.address == address).map(|t| t.blocked)
                            && let Some((title, detail)) = self.toast_text(&address, blocked)
                            && let Some(toast) = self.toast.as_mut()
                        {
                            toast.title = title;
                            toast.detail = detail;
                        }
                        // The label was this screen's write landing: it owes
                        // nothing more, and a "done" just turned "idle".
                        self.seen_owed.remove(&address);
                        self.reconcile_dirty = true;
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
                            self.model.terminals.remove(&address);
                            self.recent_dismissed.remove(&address);
                        }
                        if kind == "created" || kind == "restarted" {
                            self.adopt_new_terminals();
                        }
                        self.reconcile_dirty = true;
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
                self.reconcile_dirty = true;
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
                    crate::keys::copy_with(&text, self.copy_to_clipboard);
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
            Some(Pending::Connect { machine }) => {
                // The answer is the machine's line as it stands now: a dial
                // that failed says why, and a dial that worked brings its
                // terminals and document, so refresh both lists.
                match result {
                    Ok(v) => {
                        let m = Machine::from_record(&v);
                        if m.connected() {
                            self.set_notice(format!("{machine} connected"));
                        } else {
                            // The core's own reason, not just the state word.
                            let why = m.why.as_deref().filter(|w| !w.is_empty()).unwrap_or_else(|| m.note());
                            self.set_notice(format!("{machine} is not connected: {why}"));
                        }
                        self.model.machines.insert(machine.clone(), m);
                    }
                    Err(e) => self.set_notice(format!("cannot reach {machine}: {}", e.message)),
                }
                if self.core.is_some() {
                    self.refresh_machines();
                    let tag = self.core().new_tag();
                    self.pending.insert(tag, Pending::List);
                    self.core().call(tag, "terminal.list", json!({"all": false}));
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
                    self.reconcile_dirty = true;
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
                        if self.write_again.remove(&machine).unwrap_or(false) {
                            self.save_document(machine);
                        }
                    }
                    Err(e) => {
                        // Clear queued retry before re-reading so `apply_document`
                        // accepts the authoritative version from the core instead
                        // of looping with a stale version.
                        self.write_again.remove(&machine);
                        if e.kind.as_deref() != Some("conflict") {
                            self.set_notice(format!("the layout did not save: {}", e.message));
                        }
                        self.read_doc_after_event(machine);
                    }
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
                self.exec(
                    json!(["git", "commit", "-m", message]),
                    &folder,
                    machine.as_deref(),
                    Pending::Commit { folder: folder.clone(), machine: machine.clone(), message: message.clone(), ident: None },
                );
                true
            }
            Some(Pending::Commit { folder, machine, message, ident }) => {
                match &result {
                    Ok(result) if result["code"].as_i64() == Some(0) => self.notice = Some("committed".into()),
                    Ok(result) => {
                        let said = crate::files::exec_stderr(result);
                        let said = said.trim();
                        // A machine with no git identity cannot commit at all,
                        // and git's answer to that is a wall of text. Say which
                        // identity was used and commit again with it, once.
                        match (ident, crate::files::missing_identity(said)) {
                            (None, Some((name, email))) => {
                                self.set_notice(format!(
                                    "committing as {name} <{email}>; set user.name and user.email to choose"
                                ));
                                self.exec(
                                    json!([
                                        "git", "-c", format!("user.name={name}"), "-c", format!("user.email={email}"),
                                        "commit", "-m", message
                                    ]),
                                    &folder,
                                    machine.as_deref(),
                                    Pending::Commit {
                                        folder: folder.clone(),
                                        machine: machine.clone(),
                                        message: message.clone(),
                                        ident: Some((name, email)),
                                    },
                                );
                                return true;
                            }
                            _ => self.notice = Some(format!("commit failed: {said}")),
                        }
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
                        tab: String::new(),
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
            Some(Pending::Put { address, name, reply }) => {
                match result {
                    Ok(v) => {
                        let path = v["path"].as_str().unwrap_or_default().to_string();
                        let bytes = v["bytes"].as_u64().unwrap_or(0) as usize;
                        if path.is_empty() {
                            let msg = format!("cannot send {name}: core returned no path");
                            if reply.is_some()
                                && let Some(server) = self.upload.as_mut()
                            {
                                server.record(crate::put::UploadRecord {
                                    name,
                                    terminal: address,
                                    path: String::new(),
                                    bytes: 0,
                                    error: Some(msg.clone()),
                                });
                            }
                            if let Some(tx) = reply {
                                let _ = tx.send(Err(msg.clone()));
                            }
                            self.set_notice(msg);
                        } else {
                            match crate::put::quote_paths([path.clone()], &address, cfg!(windows)) {
                                Ok(quoted) => {
                                    let pasted = self.paste_raw_into(&address, &quoted);
                                    if pasted {
                                        self.set_notice(format!("sent {name} -> {path}"));
                                    } else {
                                        self.set_notice(format!("uploaded {name} -> {path} (pane not attached)"));
                                    }
                                    if reply.is_some()
                                        && let Some(server) = self.upload.as_mut()
                                    {
                                        server.record(crate::put::UploadRecord {
                                            name,
                                            terminal: address.clone(),
                                            path: path.clone(),
                                            bytes,
                                            error: None,
                                        });
                                    }
                                    if let Some(tx) = reply {
                                        let _ = tx.send(Ok(crate::put::UploadReceipt {
                                            terminal: address,
                                            path,
                                            bytes,
                                        }));
                                    }
                                }
                                Err(why) => {
                                    let msg = format!("cannot paste path for {name}: {why}");
                                    if reply.is_some()
                                        && let Some(server) = self.upload.as_mut()
                                    {
                                        server.record(crate::put::UploadRecord {
                                            name,
                                            terminal: address,
                                            path,
                                            bytes,
                                            error: Some(msg.clone()),
                                        });
                                    }
                                    if let Some(tx) = reply {
                                        let _ = tx.send(Err(msg.clone()));
                                    }
                                    self.set_notice(msg);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let msg = format!("cannot send {name}: {}", e.message);
                        if reply.is_some()
                            && let Some(server) = self.upload.as_mut()
                        {
                            server.record(crate::put::UploadRecord {
                                name,
                                terminal: address,
                                path: String::new(),
                                bytes: 0,
                                error: Some(e.message.clone()),
                            });
                        }
                        if let Some(tx) = reply {
                            let _ = tx.send(Err(e.message));
                        }
                        self.set_notice(msg);
                    }
                }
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
                        self.reconcile_dirty = true;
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
        // Heal only a document an earlier bug left with repeated ids. Any
        // other difference is this screen's view, not the document's truth:
        // writing it back makes the other screen rewrite its own copy, and the
        // two trade documents every tick (the desktop app's tab bar flickers).
        if self.core.is_some() && doc.has_duplicate_ids(machine.as_deref()) {
            self.save_document(machine);
        }
        self.reconcile_dirty = true;
        self.prune_views();
        self.attach_all();
    }

    /// This screen's workspace as a document, for one machine.
    fn projected(&self, machine: Option<&str>) -> Document {
        Document::capture(&self.ws, machine, self.documents.get(&machine.map(str::to_owned)))
    }

    /// Remembers that this screen is ending a terminal, so its `herdr.space`
    /// label doesn't bring it back as a new pane while the core ends it.
    pub(crate) fn closing(&mut self, address: &str) {
        self.closing.insert(address.into());
    }

    /// Writes a machine's document after an edit: applied to what was read,
    /// so fields this build doesn't know survive. An edit made while a write
    /// is in flight waits for its answer: the version it lands on is the
    /// answer's.
    pub(crate) fn save_document(&mut self, machine: Option<String>) {
        self.reconcile_dirty = true;
        if self.core.is_none() {
            return;
        }
        if self.writing.get(&machine).copied().unwrap_or(false) {
            self.write_again.insert(machine, true);
            return;
        }
        let mut doc = Document::capture(&self.ws, machine.as_deref(), self.documents.get(&machine));
        if self.documents.get(&machine) == Some(&doc) {
            // Nothing changed in the shared part (a focus or a zoom is this
            // screen's alone): no write at all.
            return;
        }
        if let Err(bytes) = doc.fit_limit() {
            self.set_notice(format!("the layout did not save: document is {bytes} bytes (limit 1 MiB)"));
            return;
        }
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
        self.last_machines = Some(Instant::now());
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
    /// core and will not restart (the core keeps a restarted kept terminal
    /// live). The app closes such a pane; left in place, its header would read
    /// "starting…" forever. A pane a person closed is already ending, so its
    /// address is in `closing` and it waits for the core's `removed` instead.
    /// A terminal the core never reported is left to `prune_unknown_panes`.
    ///
    /// The drop is local only. This screen does not own the shared document:
    /// writing the pruned version back fights a screen that still shows the
    /// pane (each write makes the other rewrite), so it leaves with this
    /// screen's next real edit. The desktop app removes its own pane when its
    /// terminal really ends.
    fn prune_dead_panes(&mut self) {
        let mut dead: Vec<String> = Vec::new();
        for space in &self.ws.spaces {
            for tab in &space.tabs {
                for pane in tab.root.panes() {
                    let address = &pane.terminal;
                    let finished = !address.is_empty()
                        && !self.closing.contains(address)
                        && self.model.terminals.get(address).is_some_and(|t| !t.live);
                    if finished {
                        dead.push(pane.id.clone());
                    }
                }
            }
        }
        for pane in dead {
            self.ws.remove_pane(&pane);
        }
    }

    /// A pane whose terminal the core never reported at all: a document that
    /// names a terminal this core doesn't have (a screen that outlived a
    /// restart, a hand-edited document). The app drops such a pane; it is not
    /// kept drawing "starting…". Only run right after a fresh `terminal.list`
    /// (which names every live terminal, on every connected machine): a
    /// terminal merely not heard of yet would otherwise be dropped, and a pane
    /// on a machine that isn't connected has no list to judge it by.
    ///
    /// As with `prune_dead_panes`, the drop is local. A terminal this screen
    /// hasn't heard of may be perfectly live for another screen (a fresh
    /// `terminal.list` skips finished terminals too); writing the drop back
    /// would make that screen adopt it again, and the two would trade
    /// documents. Only a real edit by this screen persists the change.
    fn prune_unknown_panes(&mut self) {
        let now = Instant::now();
        self.born.retain(|_, when| now.duration_since(*when) < Duration::from_secs(5));
        let mut unknown: Vec<String> = Vec::new();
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
                        unknown.push(pane.id.clone());
                    }
                }
            }
        }
        for pane in unknown {
            self.ws.remove_pane(&pane);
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
            Place::NewSpace { name, tab: tab_name, folder, machine: on, focus } => {
                let folder = if cwd.is_empty() { folder } else { cwd };
                let tab = Tab::new(&crate::model::fresh_id("tb"), &tab_name, pane);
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
        let Some((title, detail)) = self.toast_text(address, blocked) else { return };
        self.toast = Some(Toast { title, detail, address: address.into(), blocked, until: now_ms() + 8_000 });
    }

    /// Formats the title and detail line of an attention toast for `address`,
    /// preferring manual names over `hctui.goal` and attaching `hctui.summary`
    /// (or OSC 7501 `message`) when available.
    pub(crate) fn toast_text(&self, address: &str, blocked: bool) -> Option<(String, String)> {
        let terminal = self.model.terminals.get(address)?;
        let (explicit_name, space_label, fallback_place) = self
            .ws
            .pane_of(address)
            .and_then(|pane| {
                let space = self.ws.space_of_pane(&pane.id)?;
                let tab = space.tab_of(&pane.id)?;
                let single = tab.root.panes().len() == 1;
                let explicit = (!pane.name.is_empty())
                    .then(|| pane.name.clone())
                    .or_else(|| (single && !tab.name.is_empty()).then(|| tab.name.clone()))
                    .or_else(|| (!terminal.name.is_empty()).then(|| terminal.name.clone()));
                Some((explicit, Some(space.label()), format!("{} / {}", space.label(), tab.label(space))))
            })
            .unwrap_or_else(|| {
                let explicit = (!terminal.name.is_empty()).then(|| terminal.name.clone());
                (explicit, None, String::new())
            });
        let goal = terminal.goal();
        let subject = explicit_name.as_deref().or(goal).unwrap_or_else(|| terminal.display());
        let title = if blocked { format!("{subject} needs you") } else { format!("{subject} finished") };

        let mut parts: Vec<&str> = Vec::new();
        if explicit_name.is_some()
            && let Some(g) = goal
            && Some(g) != explicit_name.as_deref()
        {
            parts.push(g);
        }
        if let Some(summary) = terminal.context_summary() {
            parts.push(summary);
        }
        let detail = if parts.is_empty() {
            fallback_place
        } else {
            let mut out = parts.join(" · ");
            if let Some(space) = space_label.as_deref()
                && !space.is_empty()
            {
                out.push_str(" · ");
                out.push_str(space);
            }
            out
        };
        Some((title, detail))
    }

    /// Writes `herdr.seen=<turn>` for an agent a person is looking at, raising
    /// it only (and setting it when missing), once per turn. This is what
    /// turns "done" into "idle" on every client.
    fn mark_seen(&mut self) {
        let Some(address) = self.focused_address() else { return };
        if !matches!(self.focus, Focus::Pane | Focus::Tabs) {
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

    /// Low-frequency work:
    /// 1. Expire transient notice / toast by wall-clock.
    /// 2. Reconcile newly arrived/exited terminals and label updates (`herdr.seen`,
    ///    `where`) only when workspace or terminal state changed.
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
        if self.recent_expiry_ms.is_some_and(|until| now_ms() >= until) {
            self.recent_expiry_ms = None;
            changed = true;
        }
        if self.core.is_none() {
            return changed;
        }
        // A machine's line changes inside the core with no event to hear, so
        // ask now and then: a line that dropped, or a retry that worked, shows
        // without the person having to click anything.
        if self.last_machines.is_none_or(|at| at.elapsed() >= MACHINE_REFRESH) {
            self.last_machines = Some(Instant::now());
            self.refresh_machines();
        }
        if self.reconcile_dirty {
            self.reconcile_dirty = false;
            self.adopt_new_terminals();
            self.prune_dead_panes();
            self.write_where();
        }
        self.mark_seen();
        changed
    }

    /// How long the main loop may sleep before waking for a notice or toast
    /// expiry. None when nothing time-bounded is active.
    pub(crate) fn next_timeout(&self) -> Option<Duration> {
        let mut soonest: Option<Duration> = None;
        if self.notice.is_some() {
            let left = self
                .notice_at
                .map_or(Duration::from_secs(8), |at| Duration::from_secs(8).saturating_sub(at.elapsed()));
            soonest = Some(soonest.map_or(left, |cur| cur.min(left)));
        }
        if let Some(toast) = &self.toast {
            let left = Duration::from_millis(toast.until.saturating_sub(now_ms()));
            soonest = Some(soonest.map_or(left, |cur| cur.min(left)));
        }
        if let Some(until) = self.recent_expiry_ms {
            let left = Duration::from_millis(until.saturating_sub(now_ms()));
            soonest = Some(soonest.map_or(left, |cur| cur.min(left)));
        }
        // A quiet window still has to wake to ask the core for its machines.
        if self.core.is_some() {
            let left = self.last_machines.map_or(Duration::ZERO, |at| MACHINE_REFRESH.saturating_sub(at.elapsed()));
            soonest = Some(soonest.map_or(left, |cur| cur.min(left)));
        }
        soonest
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
        self.apply_terminal_colors();
        match config.errors.first() {
            Some(error) => format!("{error}; what was in force stays"),
            None => "config reloaded".into(),
        }
    }

    // ---- saving ----------------------------------------------------------

    /// Beside the core's state, one file per session (what `hc` calls it).
    fn saved_path_in(env: &[(std::ffi::OsString, std::ffi::OsString)]) -> Option<std::path::PathBuf> {
        let var = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        let state = match var("XDG_STATE_HOME") {
            Some(dir) => std::path::PathBuf::from(dir),
            None => std::path::PathBuf::from(var("HOME")?).join(".local/state"),
        };
        let session = var("HC_SESSION")
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "default".into());
        Some(state.join("hctui").join(format!("{session}.json")))
    }

    fn saved_path(&self) -> Option<std::path::PathBuf> {
        if let Some(path) = &self.state_path {
            return Some(path.clone());
        }
        Self::saved_path_in(&std::env::vars_os().collect::<Vec<_>>())
    }

    fn load_saved(&self) -> Option<Saved> {
        let path = self.saved_path()?;
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    pub fn save(&self) {
        let Some(path) = self.saved_path() else {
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
        saved.recent_dismissed = self.recent_dismissed.clone();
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

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The loop: draw, then block until a terminal input event, a core message, or
/// the next transient notice/toast expiry. Coalesces bursts with a bounded drain
/// budget so continuous heavy terminal output never starves rendering or input.
///
/// On detach, leaves no trace of the window in the terminal: the last frame
/// would otherwise stay in screens that keep what a program drew (Herdr panes,
/// `hc read`, a peek). Clears the screen and its scrollback, then hands the
/// cursor back at the top.
fn clear_detached_screen(w: &mut impl std::io::Write) -> std::io::Result<()> {
    crossterm::execute!(
        w,
        crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
        crossterm::terminal::Clear(crossterm::terminal::ClearType::Purge),
        crossterm::cursor::MoveTo(0, 0)
    )
}

pub fn run(mut app: App, rx: std::sync::mpsc::Receiver<Msg>) -> std::io::Result<()> {
    app.start();
    let mut terminal = ratatui::init();
    let _ = crossterm::execute!(
        std::io::stdout(),
        event::EnableBracketedPaste,
        event::EnableMouseCapture,
        crossterm::terminal::SetTitle("hctui")
    );
    let mut dirty = true;
    while !app.quitting() {
        if dirty {
            terminal.draw(|f| crate::ui::draw(f, &mut app))?;
            dirty = false;
        }
        let received = match app.next_timeout() {
            Some(wait) => match rx.recv_timeout(wait.max(Duration::from_millis(50))) {
                Ok(msg) => Some(msg),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(msg) => Some(msg),
                Err(_) => break,
            },
        };
        if let Some(msg) = received {
            dirty |= app.message(msg);
        }
        // Drain queued messages to coalesce bursts into one frame, bounded by
        // wall time (~8ms) and count so a continuous flood of PTY output never
        // starves drawing.
        let batch_start = Instant::now();
        let mut drained = 0usize;
        while drained < 256 && batch_start.elapsed() < Duration::from_millis(8) {
            match rx.try_recv() {
                Ok(msg) => {
                    dirty |= app.message(msg);
                    drained += 1;
                }
                Err(_) => break,
            }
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
    // Leave no last frame behind for other screens to keep showing.
    let _ = clear_detached_screen(&mut std::io::stdout());
    ratatui::restore();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detaching_clears_the_screen_and_its_scrollback() {
        // Detach leaves no last frame for Herdr panes, `hc read` or a peek to
        // keep showing: the screen and its scrollback are cleared.
        let mut out = Vec::new();
        clear_detached_screen(&mut out).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("\x1b[2J"), "the screen is cleared: {text:?}");
        assert!(text.contains("\x1b[3J"), "its scrollback is cleared too: {text:?}");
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
    fn a_dial_that_failed_says_why_instead_of_looking_like_nothing() {
        // `machine.connect` answers with the machine's line as it is now. A
        // dial that failed used to be read as a terminal list (its answer has
        // no `terminals`, so nothing happened at all): the person clicked
        // reconnect and the window said nothing.
        let mut app = App::new();
        app.pending.insert(7, Pending::Connect { machine: "devbox".into() });
        app.reply(
            7,
            Ok(json!({
                "name": "devbox", "state": "unreachable", "host": "box",
                "target": "devbox", "version": "0.1.22",
                "why": "cannot reach devbox: ssh: connect to host devbox port 22: Operation timed out"
            })),
        );
        let notice = app.notice.as_deref().unwrap_or_default();
        assert!(notice.contains("devbox"), "the machine is named: {notice:?}");
        assert!(notice.contains("timed out"), "the core's reason is shown, not just the state: {notice:?}");
        assert_eq!(
            app.model.machines.get("devbox").map(|m| m.state.as_str()),
            Some("unreachable"),
            "the sidebar takes the answer's state"
        );

        // A dial that worked says so, and the machine reads connected.
        app.pending.insert(8, Pending::Connect { machine: "devbox".into() });
        app.reply(8, Ok(json!({"name": "devbox", "state": "connected", "host": "box", "target": "devbox"})));
        assert_eq!(app.notice.as_deref(), Some("devbox connected"));
        assert!(app.model.machines.get("devbox").is_some_and(Machine::connected));
    }

    #[test]
    fn a_dial_the_core_refused_says_what_the_core_said() {
        let mut app = App::new();
        app.pending.insert(9, Pending::Connect { machine: "ghost".into() });
        app.reply(9, Err(RpcError { message: "no machine \"ghost\"".into(), kind: Some("machine_unknown".into()) }));
        assert_eq!(app.notice.as_deref(), Some("cannot reach ghost: no machine \"ghost\""));
    }

    #[test]
    fn prompt_handles_multibyte_utf8_cursor_movement() {
        let mut app = App::new();
        app.open_prompt("Rename", "中文标题", "hint", Ask::Rename(Rename::Tab("tb1".into())));
        app.key(KeyEvent::new(KeyCode::Left, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Backspace, crossterm::event::KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().unwrap().text, "中文题");
        app.key(KeyEvent::new(KeyCode::Home, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Delete, crossterm::event::KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().unwrap().text, "文题");
        app.key(KeyEvent::new(KeyCode::End, crossterm::event::KeyModifiers::NONE), None);
        app.key(KeyEvent::new(KeyCode::Char('!'), crossterm::event::KeyModifiers::NONE), None);
        assert_eq!(app.prompt.as_ref().unwrap().text, "文题!");
    }
}
