//! Drawing, laid out as the app's window is: a sidebar of spaces (each with
//! its agents), a tab bar, panes framed with a header, a composer, and the
//! status line. Nothing here talks to the core.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use crate::app::{App, Ask, Focus, Hit, Menu, RightSide};
use crate::chat::Block as ChatBlock;
use crate::layout::{Axis, Node};
use crate::model::Terminal;
use crate::theme::{self, CHIPS, Theme};
use crate::vt::Cell;
use unicode_width::UnicodeWidthStr;

/// The chat's rendered rows, cached by transcript length and column width so a
/// long conversation is wrapped once, not on every frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatRender {
    /// The transcript length this render was built from.
    pub len: usize,
    /// The blocks this render was built from, so an unchanged transcript skips
    /// the wrap entirely.
    pub blocks: Vec<ChatBlock>,
    /// The column width the rows were wrapped to, when they were.
    pub width: Option<usize>,
    /// The wrapped rows.
    pub lines: Vec<Line<'static>>,
    /// The row (within `lines`) holding the "Open Terminal" button, when a
    /// pending confirmation prompt is on screen.
    pub prompt_button: Option<usize>,
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let t = app.theme_obj();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);
    let sidebar = if app.sidebar_open { app.sidebar_width.min(rows[0].width.saturating_sub(20)).max(16) } else { 0 };
    let panel = if matches!(app.panel, crate::app::Panel::None) { 0 } else { 40.min(rows[0].width / 2) };
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(sidebar), Constraint::Min(20), Constraint::Length(panel)])
        .split(rows[0]);
    let mut hits = Vec::new();
    if app.sidebar_open {
        draw_sidebar(f, app, &t, cols[0], &mut hits);
    }
    draw_main(f, app, &t, cols[1], &mut hits);
    if panel > 0 {
        draw_panel(f, app, &t, cols[2], &mut hits);
    }
    if app.peek.is_some() {
        draw_peek(f, app, &t, cols[1], &mut hits);
    }
    draw_status(f, app, &t, rows[1], &mut hits);
    // Overlays sit on top and take every click.
    app.overlay_rect = None;
    if app.help {
        hits.clear();
        app.overlay_rect = Some(draw_keys(f, app, &t, area));
    } else if app.settings_open {
        hits.clear();
        app.overlay_rect = Some(draw_settings(f, app, &t, area, &mut hits));
    } else if app.prompt.is_some() {
        app.overlay_rect = draw_prompt(f, app, &t, area, &mut hits);
    } else if app.confirm.is_some() {
        app.overlay_rect = draw_confirm(f, app, &t, area, &mut hits);
    } else if app.palette.is_some() {
        app.overlay_rect = draw_palette(f, app, &t, area, &mut hits);
    } else if let Some(menu) = &app.new_menu {
        app.overlay_rect = Some(draw_new_menu(f, &t, menu, area, &mut hits));
    } else if let Some(menu) = &app.menu {
        app.overlay_rect = Some(draw_menu(f, app, &t, menu, area, &mut hits));
    }
    if app.find.is_some() {
        draw_find(f, app, &t, area);
    }
    app.hits = hits;
}

impl App {
    /// The theme in force.
    pub fn theme_obj(&self) -> Theme {
        theme::by_name(&self.theme).cloned().unwrap_or(theme::GRAPHITE)
    }
}

// ---- sidebar -----------------------------------------------------------

/// The sidebar: a title band, the two tabs, then one block per machine — its
/// spaces, each with its agents numbered under it.
///
/// The list below the band is drawn into its own buffer, as tall as it needs
/// to be, and the rows around the open space are copied into the window, so a
/// short window still shows the space that is open (the app scrolls it into
/// view the same way).
fn draw_sidebar(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    if area.width < 8 || area.height < 4 {
        return;
    }
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
    let mut y = area.y;
    // The title band, as the app's brand row: the wordmark in semibold, the
    // agent count at the band's right.
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    f.buffer_mut().set_style(row, Style::default().bg(t.chrome));
    f.buffer_mut().set_string(
        area.x + 1,
        y,
        "▤ Herdr",
        Style::default().fg(t.foreground).bg(t.chrome).add_modifier(Modifier::BOLD),
    );
    // How many agents there are, and how many need you, at the band's right.
    let agents = app.agent_order().len();
    let needs = app.model.agents(&app.ws).iter().filter(|a| a.attention() == "blocked").count();
    let plural = if agents == 1 { "agent" } else { "agents" };
    let count = if needs > 0 { format!("{agents} {plural} · {needs} need you") } else { format!("{agents} {plural}") };
    let at = area.right().saturating_sub(count.width() as u16 + 1);
    if at > area.x + 12 {
        f.buffer_mut().set_string(
            at,
            y,
            &count,
            Style::default().fg(if needs > 0 { t.blocked } else { t.dim }).bg(t.chrome),
        );
    }
    y += 1;
    // A hairline under the band.
    if y < area.bottom() {
        f.buffer_mut().set_style(Rect { x: area.x, y, width: area.width, height: 1 }, Style::default().bg(t.border));
        y += 1;
    }
    let visible = area.bottom().saturating_sub(y);
    if visible == 0 {
        return;
    }
    // The sidebar is two stacked sections, as the app draws it: the spaces on
    // top, the agents panel under them, then the footer. A short window gives
    // each half and no more.
    let footer = 1u16.min(visible);
    let body = visible.saturating_sub(footer);
    let (spaces_h, agents_h) = if body < 6 {
        let spaces = body.div_ceil(2);
        (spaces, body.saturating_sub(spaces))
    } else {
        let spaces = ((body as f32) * 0.5).round() as u16;
        (spaces.clamp(3, body.saturating_sub(3)), 0)
    };
    let agents_h = if body >= 6 { body.saturating_sub(spaces_h) } else { agents_h };
    let spaces_area = Rect { x: area.x, y, width: area.width, height: spaces_h };
    let divider_y = y + spaces_h;
    let agents_area = Rect {
        x: area.x,
        y: divider_y + u16::from(agents_h > 0),
        width: area.width,
        height: agents_h.saturating_sub(1),
    };
    draw_spaces(f, app, t, spaces_area, hits);
    if agents_h > 0 && divider_y < area.bottom() {
        f.buffer_mut()
            .set_style(Rect { x: area.x, y: divider_y, width: area.width, height: 1 }, Style::default().bg(t.border));
    }
    if app.agents_open && agents_area.height > 0 {
        draw_agents_panel(f, app, t, agents_area, hits);
    }
    // The footer: the Settings row and the Add machine row, muted text that
    // lifts on hover, as the app's footer draws its two rows.
    if footer > 0 {
        let y = area.bottom() - 1;
        let settings = Rect { x: area.x + 1, y, width: 12, height: 1 };
        f.buffer_mut().set_style(settings, Style::default().bg(t.hover));
        f.buffer_mut().set_string(settings.x + 1, y, "⚙ Settings", Style::default().fg(t.muted).bg(t.hover));
        hits.push((Hit::Settings, settings));
        let add = Rect { x: area.x + 14, y, width: area.width.saturating_sub(14), height: 1 };
        f.buffer_mut().set_style(add, Style::default().bg(t.hover));
        f.buffer_mut().set_string(add.x + 1, y, "+ Add machine", Style::default().fg(t.muted).bg(t.hover));
        hits.push((Hit::AddMachine, add));
    }
}

/// The spaces section: one block per machine, its spaces as rows. Its agents
/// live in the panel below, as the app draws them.
fn draw_spaces(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let visible = area.height;
    if visible == 0 {
        return;
    }
    // The list is scrolled so the open space is in view.
    let scroll = follow_open_space(app, visible);
    app.sidebar_scroll = scroll;
    let height = visible.saturating_add(scroll);
    // The list is drawn into its own buffer and the visible rows are copied
    // into the window. The buffer starts on the sidebar's floor, so a row the
    // list never fills (short content, a scroll gap) is copied as the floor,
    // not as an empty cell — an empty cell has a Reset background, and the
    // terminal would show whatever it held before the window drew over it.
    let mut buffer = Buffer::empty(Rect { x: area.x, y: 0, width: area.width, height });
    buffer.set_style(buffer.area, Style::default().bg(t.chrome));
    let band = buffer.area;
    let mut local: Vec<(Hit, Rect)> = Vec::new();
    let mut y = 0u16;
    // One block per machine, this computer first, then each machine by name.
    // The app always names the computer a space is on, even when there is one.
    for machine in machine_order(app) {
        if y >= band.bottom() {
            break;
        }
        let folded = app.folded.contains(machine.as_deref().unwrap_or(""));
        y = draw_machine(&mut buffer, app, t, band, y, machine.as_deref(), folded, &mut local);
        if folded {
            continue;
        }
        // A machine that needs a login says how, under its header.
        if let Some(name) = machine.as_deref()
            && app.model.machines.get(name).is_some_and(|m| m.state == "needs_login")
        {
            y = draw_login_hint(&mut buffer, app, t, band, y, name, &mut local);
        }
        let spaces: Vec<usize> =
            app.ws.spaces.iter().enumerate().filter(|(_, s)| s.machine == machine).map(|(i, _)| i).collect();
        for i in spaces {
            if y >= band.bottom() {
                break;
            }
            y = draw_space(&mut buffer, app, t, band, y, i, &mut local);
        }
    }
    if app.ws.spaces.is_empty() && y < band.bottom() {
        buffer.set_string(band.x + 1, y, "no spaces yet", Style::default().fg(t.dim).bg(t.chrome));
        y += 1;
    }
    // Under the last space: a space here.
    if y < band.bottom() {
        local.push((Hit::NewSpace, Rect { x: band.x, y, width: band.width, height: 1 }));
        buffer.set_string(band.x + 1, y, "+ New space", Style::default().fg(t.dim).bg(t.chrome));
    }
    // Copy the visible rows, and the hits on them, into the window.
    for dy in 0..visible {
        let from = scroll + dy;
        if from >= band.height {
            break;
        }
        for x in area.x..area.right() {
            f.buffer_mut()[(x, y_row(area, visible, dy))] = buffer[(x, from)].clone();
        }
    }
    let top = area.bottom() - visible;
    let mut rows: Vec<Hit> = Vec::new();
    for (hit, rect) in local {
        if rect.height > 0 && rect.y >= scroll && rect.y - scroll < visible {
            hits.push((
                hit.clone(),
                Rect { x: rect.x, y: top + (rect.y - scroll), width: rect.width, height: rect.height },
            ));
        }
        rows.push(hit);
    }
    app.sidebar_rows = rows;
}

/// The agents panel: every live agent, grouped by what it needs or by space,
/// each parent with its sub-agents under it. Drawn in place, no scroll buffer:
/// the panel is as tall as the space section left it.
fn draw_agents_panel(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    if area.width < 8 {
        return;
    }
    // The panel's floor, so rows it never reaches are painted rather than
    // left as the previous frame's cell (a Reset cell shows the terminal's
    // earlier content through the window).
    f.buffer_mut().set_style(area, Style::default().bg(t.chrome));
    let list = app.agents_list();
    // The header: the word "Agents" and a sort button saying how it is sorted.
    let mut y = area.y;
    let sort = app.agents_sort.name();
    let header = Rect { x: area.x, y, width: area.width, height: 1 };
    f.buffer_mut().set_style(header, Style::default().bg(t.chrome));
    f.buffer_mut().set_string(
        area.x + 1,
        y,
        "Agents",
        Style::default().fg(t.dim).bg(t.chrome).add_modifier(Modifier::BOLD),
    );
    let label = format!("⇅ {sort} ");
    let at = area.right().saturating_sub(label.width() as u16 + 1);
    if at > area.x + 8 {
        f.buffer_mut().set_string(at, y, &label, Style::default().fg(t.dim).bg(t.chrome));
        hits.push((Hit::AgentsSort, Rect { x: at, y, width: label.width() as u16, height: 1 }));
    }
    y += 1;
    if list.order.is_empty() && y < area.bottom() {
        f.buffer_mut().set_string(area.x + 1, y, "no agent status yet", Style::default().fg(t.dim).bg(t.chrome));
        return;
    }
    let now = crate::app::now_ms();
    let mut rows: Vec<Hit> = Vec::new();
    for line in &list.lines {
        if y >= area.bottom() {
            break;
        }
        match line {
            crate::agents::Line::Header { key, label, count, status, folded } => {
                let row = Rect { x: area.x, y, width: area.width, height: 1 };
                let picked = app.focus == Focus::Agents
                    && app.sidebar_cursor.as_ref().is_some_and(|h| *h == Hit::FoldGroup(key.clone()));
                let hovered = app.hover.is_some_and(|(hx, hy)| row.contains((hx, hy).into()));
                let bg = if picked {
                    t.selected
                } else if hovered {
                    t.hover
                } else {
                    t.chrome
                };
                f.buffer_mut().set_style(row, Style::default().bg(bg));
                let color = match status {
                    Some("blocked") => t.blocked,
                    Some("done") => t.done,
                    Some("working") => t.working,
                    _ => t.dim,
                };
                let chevron = if *folded { "▸" } else { "▾" };
                f.buffer_mut().set_string(area.x + 1, y, chevron, Style::default().fg(color).bg(bg));
                f.buffer_mut().set_string(
                    area.x + 3,
                    y,
                    label,
                    Style::default().fg(color).bg(bg).add_modifier(Modifier::BOLD),
                );
                let count = count.to_string();
                let at = area.right().saturating_sub(count.width() as u16 + 2);
                f.buffer_mut().set_string(at, y, &count, Style::default().fg(t.dim).bg(bg));
                // Clicking anywhere on the group header folds or unfolds it.
                hits.push((Hit::FoldGroup(key.clone()), row));
                rows.push(Hit::FoldGroup(key.clone()));
                y += 1;
            }
            crate::agents::Line::Agent { address, depth, last, .. } => {
                let Some(agent) = app.model.terminals.get(address) else { continue };
                let row = Rect { x: area.x, y, width: area.width, height: 1 };
                let shown = app.focused_address().as_deref() == Some(address.as_str());
                let hit = if *depth > 0 { Hit::SubRow(address.clone()) } else { Hit::AgentRow(address.clone()) };
                let picked = app.focus == Focus::Agents && app.sidebar_cursor.as_ref() == Some(&hit);
                let hovered = app.agents_hover.as_deref() == Some(address.as_str())
                    || app.hover.is_some_and(|(hx, hy)| row.contains((hx, hy).into()));
                let bg = if shown || picked {
                    t.selected
                } else if hovered {
                    t.hover
                } else {
                    t.chrome
                };
                f.buffer_mut().set_style(row, Style::default().bg(bg));
                // Group rail under the section chevron, then indent agent rows
                // under their section header (and sub-agents further under their parent).
                f.buffer_mut().set_string(area.x + 1, y, "│", Style::default().fg(t.border).bg(bg));
                let indent = area.x + 3 + (*depth * 2) as u16;
                if *depth > 0 {
                    f.buffer_mut().set_string(
                        indent.saturating_sub(2),
                        y,
                        if *last { "└" } else { "├" },
                        Style::default().fg(t.dim).bg(bg),
                    );
                }
                let glyph_at = indent;
                f.buffer_mut().set_string(
                    glyph_at,
                    y,
                    agent_glyph(agent),
                    Style::default().fg(program_color(agent)).bg(bg),
                );
                let name = truncate(agent.label(), (area.width as usize).saturating_sub(depth * 2 + 16));
                let name_at = glyph_at + 2;
                f.buffer_mut().set_string(name_at, y, &name, Style::default().fg(t.foreground).bg(bg));
                // The age, then the status mark, at the right.
                let age = agent.since(now);
                let age_w = age.width() as u16;
                f.buffer_mut().set_string(
                    area.right().saturating_sub(age_w + 3),
                    y,
                    status_glyph(agent),
                    Style::default().fg(word_color(agent, t)).bg(bg),
                );
                f.buffer_mut().set_string(
                    area.right().saturating_sub(age_w + 1),
                    y,
                    &age,
                    Style::default().fg(t.dim).bg(bg),
                );
                // The space it lives in, and a remote agent's machine, after
                // the name where there is room, as the app's rows show them.
                let mut tail = app.ws.space_of_address(address).map(|s| s.label().to_string()).unwrap_or_default();
                if let Some(machine) = crate::model::machine_of(address) {
                    tail = if tail.is_empty() { machine.to_string() } else { format!("{tail} · {machine}") };
                }
                if !tail.is_empty() {
                    let at = name_at + name.width() as u16 + 1;
                    let room = area.right().saturating_sub(age_w + 6).saturating_sub(at);
                    if room > tail.width() as u16 + 1 {
                        f.buffer_mut().set_string(at, y, &tail, Style::default().fg(t.dim).bg(bg));
                    }
                }
                hits.push((hit.clone(), row));
                rows.push(hit);
                // The pin button, drawn while the pointer is over this row.
                let show_pin = app.agents_hover.as_deref() == Some(address.as_str()) && area.width > 12;
                // A fold chevron when it has sub-agents: ▾ open, ▸ folded with
                // the count, colored by the most urgent one so a folded tree
                // still says what is in it.
                let kids = app.model.children(address);
                if !kids.is_empty() && *depth == 0 {
                    let folded = app.folded_agents.contains(address);
                    let mark = if folded { format!("▸{}", kids.len()) } else { "▾".to_string() };
                    let color = if folded {
                        match kids.iter().map(|(k, _)| k.kid_priority()).max().unwrap_or(1) {
                            4 => t.blocked,
                            2 => t.working,
                            _ => t.dim,
                        }
                    } else {
                        t.dim
                    };
                    let offset = if show_pin { 7 } else { 5 } + mark.width() as u16 - 1;
                    let at = area.right().saturating_sub(age_w + offset);
                    f.buffer_mut().set_string(at, y, &mark, Style::default().fg(color).bg(bg));
                    hits.push((
                        Hit::FoldAgent(address.clone()),
                        Rect { x: at, y, width: mark.width() as u16, height: 1 },
                    ));
                }
                if show_pin {
                    let pin = if agent.pinned() { "⊝" } else { "⊕" };
                    let at = area.right().saturating_sub(age_w + 5);
                    f.buffer_mut().set_string(at, y, pin, Style::default().fg(t.accent).bg(bg));
                    hits.push((Hit::PinAgent(address.clone()), Rect { x: at, y, width: 1, height: 1 }));
                }
                y += 1;
            }
        }
    }
    app.agents_rows = rows;
}

/// The window row a visible list row lands on.
fn y_row(area: Rect, visible: u16, dy: u16) -> u16 {
    area.bottom() - visible + dy
}

/// How many rows a space takes: its own. Its agents live in the panel below,
/// as the app draws them, not under the row.
fn space_lines(_app: &App, _space: &crate::workspace::Space) -> u16 {
    1
}

/// The scroll (in rows) that keeps the open space's row inside a list of
/// `visible` rows, or 0 when it already is.
fn follow_open_space(app: &App, visible: u16) -> u16 {
    let mut row = 0u16;
    for machine in machine_order(app) {
        let folded = app.folded.contains(machine.as_deref().unwrap_or(""));
        row += 1;
        if folded {
            continue;
        }
        if let Some(name) = machine.as_deref()
            && app.model.machines.get(name).is_some_and(|m| m.state == "needs_login")
        {
            row += 1;
        }
        for space in app.ws.spaces.iter().filter(|s| s.machine == machine) {
            let lines = space_lines(app, space);
            if app.ws.active.as_deref() == Some(space.id.as_str()) {
                let below = (row + lines).saturating_sub(visible);
                return below.min(row);
            }
            row += lines;
        }
    }
    0
}

/// A space's own chip index, from its id: stable across reordering, so a
/// space keeps its color as the app's avatar does.
fn chip_of(id: &str) -> usize {
    id.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize))
}

/// This computer first, then each machine by name.
fn machine_order(app: &App) -> Vec<Option<String>> {
    let mut names: Vec<Option<String>> = vec![None];
    for name in app.model.machines.values().filter(|m| !m.temporary).map(|m| Some(m.name.clone())) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// A machine's header: an icon, its name, how it stands, and `+` for a space
/// there. Returns the row after it.
#[allow(clippy::too_many_arguments)]
fn draw_machine(
    f: &mut Buffer,
    app: &App,
    t: &Theme,
    area: Rect,
    y: u16,
    machine: Option<&str>,
    folded: bool,
    hits: &mut Vec<(Hit, Rect)>,
) -> u16 {
    let (icon, name) = match machine {
        None => ("▤", "This computer".to_string()),
        Some(name) => ("⛁", truncate(name, 14)),
    };
    f.set_string(area.x + 1, y, icon, Style::default().fg(t.dim).bg(t.chrome));
    f.set_string(area.x + 3, y, &name, Style::default().fg(t.dim).bg(t.chrome));
    let x = area.x + 4 + name.width() as u16;
    let record = machine.and_then(|m| app.model.machines.get(m));
    let (dot, note) = match record {
        None if machine.is_none() => (t.done, ""),
        None => (t.idle, ""),
        Some(m) if m.connected() => (t.done, ""),
        // A machine that needs a login says how, not just that.
        Some(m) if m.state == "needs_login" => (t.blocked, "needs login"),
        Some(m) => (t.blocked, m.note()),
    };
    f.set_string(x, y, "●", Style::default().fg(dot).bg(t.chrome));
    let mut end = x + 2;
    if !note.is_empty() && (x + 2 + note.len() as u16) < area.right().saturating_sub(12) {
        f.set_string(x + 2, y, note, Style::default().fg(t.dim).bg(t.chrome));
        end = x + 2 + note.width() as u16;
    }
    // A machine whose programs stop when the person disconnects warns, and the
    // warning explains the fix (click for the command).
    if let (Some(name), Some(m)) = (machine, record)
        && m.keeps_running_after_logout == Some(false)
        && end + 3 < area.right().saturating_sub(12)
    {
        f.set_string(end + 1, y, "⚠", Style::default().fg(t.blocked).bg(t.chrome));
        hits.push((Hit::MachineLogout(name.to_string()), Rect { x: end + 1, y, width: 1, height: 1 }));
        end += 2;
    }
    // A folded group says so; a machine's `+` makes a space there.
    if folded {
        f.set_string(x + 1, y, "▸", Style::default().fg(t.dim).bg(t.chrome));
    }
    let label = "+";
    let at = area.right().saturating_sub(2);
    if at > end + 1 {
        f.set_string(at, y, label, Style::default().fg(t.dim).bg(t.chrome));
        hits.push((Hit::NewSpaceOn(machine.map(Into::into)), Rect { x: at, y, width: 2, height: 1 }));
    }
    // A machine whose line is down offers to dial again, as the app's header
    // does; the click is `machine.connect`.
    if let Some(name) = machine
        && record.is_some_and(|m| !m.connected())
        && at > end + 5
    {
        let reconnect = Rect { x: at.saturating_sub(4), y, width: 3, height: 1 };
        f.set_string(reconnect.x, y, "↻", Style::default().fg(t.accent).bg(t.chrome));
        hits.push((Hit::MachineConnect(name.to_string()), reconnect));
    }
    hits.push((Hit::MachineHeader(machine.map(Into::into)), Rect { x: area.x, y, width: area.width, height: 1 }));
    y + 1
}

/// The line under a machine that needs a login: the command, with its copy.
fn draw_login_hint(
    f: &mut Buffer,
    app: &App,
    t: &Theme,
    area: Rect,
    y: u16,
    machine: &str,
    hits: &mut Vec<(Hit, Rect)>,
) -> u16 {
    if y >= area.bottom() {
        return y;
    }
    let command = format!("hc machine login {machine}");
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    f.set_style(row, Style::default().bg(t.chrome));
    let text = format!("  run: {command}");
    f.set_string(area.x, y, truncate(&text, area.width as usize - 1), Style::default().fg(t.blocked).bg(t.chrome));
    // The whole line copies the command, so a narrow sidebar still offers it.
    hits.push((Hit::MachineLogin(machine.to_string()), row));
    let _ = app;
    y + 1
}

/// One space: a chip with its first letter and its name, then its tabs' agents
/// as a flat list of rows under it.
fn draw_space(
    f: &mut Buffer,
    app: &App,
    t: &Theme,
    area: Rect,
    mut y: u16,
    i: usize,
    hits: &mut Vec<(Hit, Rect)>,
) -> u16 {
    let Some(space) = app.ws.spaces.get(i) else { return y };
    if y >= area.bottom() {
        return y;
    }
    let selected = app.ws.active.as_deref() == Some(space.id.as_str());
    let bg = if selected { t.selected } else { t.chrome };
    if selected {
        f.set_style(Rect { x: area.x, y, width: area.width, height: 1 }, Style::default().bg(t.selected));
    }
    // The avatar's chip is the space's own, from its id, so it stays the same
    // when spaces are reordered or another one closes. A name's leading emoji
    // is the avatar, as the app's rows show one.
    let chip = CHIPS[chip_of(&space.id) % CHIPS.len()];
    let label = space.label();
    let letter = label
        .chars()
        .next()
        .filter(|c| !c.is_ascii())
        .map(|c| c.to_string())
        .unwrap_or_else(|| label.chars().next().unwrap_or('?').to_uppercase().to_string());
    f.set_string(
        area.x + 1,
        y,
        &letter,
        Style::default().fg(Color::Rgb(0x10, 0x12, 0x16)).bg(chip).add_modifier(Modifier::BOLD),
    );
    let name = truncate(&space.label(), 15);
    f.set_string(area.x + 3, y, &name, Style::default().fg(t.foreground).bg(bg).add_modifier(Modifier::BOLD));
    // In a repo, the branch says more than the folder (the name already is
    // the folder's); otherwise the folder does.
    let mut tail = space.folder.replace(' ', "");
    if let Some(branch) = app.space_branches.get(&space.id) {
        tail = format!("⎇ {branch}");
    }
    let at = area.x + 4 + name.width() as u16;
    let room = (area.right() as usize).saturating_sub(at as usize + 1);
    if !tail.is_empty() && room > 3 {
        f.set_string(at, y, truncate(&tail, room), Style::default().fg(t.dim).bg(bg));
    }
    // A space that needs you says so at the row's right: ● blocked, done.
    if let Some(status) = app.model.space_status(space) {
        let color = if status == "blocked" { t.blocked } else { t.done };
        f.set_string(area.right().saturating_sub(2), y, "●", Style::default().fg(color).bg(bg));
    }
    hits.push((Hit::Space(space.id.clone()), Rect { x: area.x, y, width: area.width, height: 1 }));
    y += 1;
    y
}

/// The glyph in front of an agent: a spark for a coding agent, a triangle
/// for a few, a diamond for anything else.
fn agent_glyph(t: &Terminal) -> &'static str {
    let a = t.agent.to_lowercase();
    if a.contains("claude") || a.contains("codex") || a.contains("grok") || a.contains("gemini") {
        "✦"
    } else if a.contains("antigravity") || a.contains("aiden") || a.contains("cursor") {
        "▲"
    } else {
        "▸"
    }
}

fn program_color(t: &Terminal) -> Color {
    let a = t.agent.to_lowercase();
    if a.contains("claude") {
        Color::Rgb(0xe8, 0x8a, 0x5c)
    } else if a.contains("codex") {
        Color::Rgb(0x9e, 0xc4, 0xff)
    } else if a.contains("gemini") {
        Color::Rgb(0x8a, 0xb4, 0xf8)
    } else if a.contains("antigravity") || a.contains("aiden") || a.contains("cursor") {
        Color::Rgb(0x8a, 0x7d, 0xf0)
    } else {
        Color::Rgb(0x6b, 0x70, 0x7b)
    }
}

/// The mark at an agent's right end: a ring when idle, a dot when done, a
/// half-filled ring while it works, a filled ring when it needs you.
fn status_glyph(t: &Terminal) -> &'static str {
    match t.attention() {
        "working" => "◐",
        "blocked" => "◉",
        "done" => "●",
        _ => "○",
    }
}

fn word_color(t: &Terminal, theme: &Theme) -> Color {
    match t.attention() {
        "working" => theme.working,
        "blocked" => theme.blocked,
        "done" => theme.done,
        _ => theme.idle,
    }
}

// ---- main pane ---------------------------------------------------------

/// The canvas left around the pane group, in cells: the app floats its panes
/// on the canvas (the layout's `work-body` padding), so a pane never touches
/// the tab bar, the status line or the window's edge.
const PANE_MARGIN: u16 = 1;

/// The padding inside a pane around the terminal grid, in cells: the app's
/// `terminal_padding` keeps the text off the pane's frame.
const TERM_PAD: u16 = 1;

/// `area` shrunk by `m` on every side, without underflowing.
fn inset(r: Rect, m: u16) -> Rect {
    Rect { x: r.x + m, y: r.y + m, width: r.width.saturating_sub(2 * m), height: r.height.saturating_sub(2 * m) }
}

fn draw_main(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    // The composer belongs to the chat side; the terminal side uses the whole
    // height, as the app's window has no composer over a terminal.
    let composer = app.focused_terminal().is_some() && app.right_side() == RightSide::Chat;
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(3), Constraint::Length(if composer { 5 } else { 0 })])
        .split(area);
    draw_tabs(f, app, t, rows[0], hits);
    draw_panes(f, app, t, rows[1], hits);
    if composer {
        draw_composer(f, app, t, rows[2], hits);
    }
}

/// The tab bar: the space's tabs, each with its status dot; the open one in a
/// pill with its `×`, followed immediately by `+`, and the panel buttons at
/// the far right.
fn draw_tabs(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
    let files = Rect { x: area.right().saturating_sub(12), y: area.y, width: 6, height: 1 };
    let changes = Rect { x: area.right().saturating_sub(6), y: area.y, width: 6, height: 1 };
    let show_panels = area.width > 24;
    let tab_limit = if show_panels { files.x.saturating_sub(4) } else { area.right().saturating_sub(3) };
    let mut x = area.x + 1;
    if let Some(space) = app.space() {
        for tab in &space.tabs {
            let open = space.active.as_deref() == Some(tab.id.as_str());
            let picked = app.focus == Focus::Tabs && app.tab_cursor.as_deref() == Some(tab.id.as_str());
            let lead = tab.addresses().iter().find_map(|a| app.model.terminals.get(a));
            // The dot is the tab's most urgent agent, not just its lead's.
            let status = app.model.tab_status(tab);
            let dot_color = match status {
                Some("blocked") => t.blocked,
                Some("working") => t.working,
                Some("done") => t.done,
                _ => t.idle,
            };
            let mark_color = if tab.zoomed.is_some() { t.accent } else { dot_color };
            // A zoomed tab says so with `Z`; its status dot follows.
            let dot = match (tab.zoomed.is_some(), status.is_some()) {
                (true, _) => "Z",
                (false, true) => "●",
                (false, false) => "",
            };
            let glyph = lead.map_or("▸", agent_glyph);
            let label = app.model.tab_display(tab, space);
            // The app's tab is a padded pill (px 10 each side) with a hairline
            // border on the open one; in cells that is a pad before and after
            // the glyph/name, and the pill's edges tinted to `border`.
            let width = (label.width() as u16 + 8).min(22);
            if x + width > tab_limit {
                break;
            }
            let cell = Rect { x, y: area.y, width, height: 1 };
            let bg = if open || picked { t.pill } else { t.chrome };
            f.buffer_mut().set_style(cell, Style::default().bg(bg));
            if open {
                f.buffer_mut().set_style(Rect { x, y: area.y, width: 1, height: 1 }, Style::default().bg(t.border));
                f.buffer_mut()
                    .set_style(Rect { x: x + width - 1, y: area.y, width: 1, height: 1 }, Style::default().bg(t.border));
            }
            f.buffer_mut().set_string(
                x + 2,
                area.y,
                glyph,
                Style::default().fg(if lead.is_some() { t.dim } else { t.idle }).bg(bg),
            );
            let shown = truncate(&label, width.saturating_sub(5) as usize);
            f.buffer_mut().set_string(
                x + 4,
                area.y,
                &shown,
                Style::default().fg(if open { t.foreground } else { t.muted }).bg(bg),
            );
            f.buffer_mut().set_string(x + width - 3, area.y, dot, Style::default().fg(mark_color).bg(bg));
            if open {
                let close = Rect { x: x + width - 2, y: area.y, width: 1, height: 1 };
                f.buffer_mut().set_string(close.x, area.y, "×", Style::default().fg(t.dim).bg(bg));
                hits.push((Hit::CloseTab(tab.id.clone()), close));
            }
            hits.push((Hit::Tab(tab.id.clone()), Rect { x, y: area.y, width: width.saturating_sub(2), height: 1 }));
            x += width + 1;
        }
    }
    // `+` sits right after the last tab so clicking it adds a new pane/tab.
    let plus = Rect { x, y: area.y, width: 3.min(area.right().saturating_sub(x)), height: 1 };
    if plus.width >= 3 {
        let hovered = app.hover.is_some_and(|(hx, hy)| plus.contains((hx, hy).into()));
        let style = if hovered {
            Style::default().fg(t.foreground).bg(t.pill)
        } else {
            Style::default().fg(t.muted).bg(t.chrome)
        };
        f.buffer_mut().set_string(plus.x, area.y, " + ", style);
        hits.push((Hit::NewTab, plus));
    }
    if show_panels && files.x > plus.right() {
        let files_on = matches!(app.panel, crate::app::Panel::Files(_));
        let changes_on = matches!(app.panel, crate::app::Panel::Changes(_));
        // The panel buttons are pills too: a raised fill when on, the bar
        // itself when off, with the text's primary color when on.
        let pill_style = |on: bool| {
            if on {
                Style::default().fg(t.foreground).bg(t.selected)
            } else {
                Style::default().fg(t.muted).bg(t.chrome)
            }
        };
        f.buffer_mut().set_string(files.x, files.y, " Files", pill_style(files_on));
        f.buffer_mut().set_string(changes.x, changes.y, " Diff", pill_style(changes_on));
        hits.push((Hit::PanelFiles, files));
        hits.push((Hit::PanelChanges, changes));
    }
}

/// The panes of the shown tab: each drawn in its rectangle with a header,
/// or just the zoomed one.
fn draw_panes(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(t.canvas)), area);
    let Some((tab_id, root, zoomed, focused)) = app
        .space()
        .and_then(|s| s.tab())
        .map(|tab| (tab.id.clone(), tab.root.clone(), tab.zoomed.clone(), tab.focused.clone()))
    else {
        let empty = Paragraph::new("^T starts a terminal")
            .style(Style::default().fg(t.dim).bg(t.canvas))
            .alignment(Alignment::Center);
        f.render_widget(empty, area);
        return;
    };
    let inner = inset(area, PANE_MARGIN);
    let mut rects = Vec::new();
    crate::layout::rects(&root, inner, &mut rects);
    // Dividers: one column between each pair of a row, one row between each
    // pair of a column.
    let mut divider_at = 0usize;
    let mut dividers = Vec::new();
    collect_dividers(&root, inner, &mut dividers);
    app.pane_rects = rects.clone();
    let shown: Vec<(String, Rect)> = match &zoomed {
        Some(z) => rects.iter().filter(|(id, _)| id == z).cloned().collect(),
        None => rects.clone(),
    };
    // A tab with one pane and no zoom has no dividers to draw.
    let _ = &mut divider_at;
    for (id, rect) in &shown {
        if rect.width == 0 || rect.height == 0 {
            continue;
        }
        draw_pane(f, app, t, &root, id, *rect, focused.as_deref() == Some(id.as_str()), hits);
    }
    for (id, rect) in &dividers {
        let is_row = matches!(root.find(id), Some(Node::Row { .. }));
        let _ = is_row;
        f.buffer_mut().set_style(*rect, Style::default().bg(t.border));
        // A divider is draggable: its hit area is the line.
        let index = divider_at;
        divider_at += 1;
        let _ = index;
        hits.push((Hit::Divider(tab_id.clone(), index), *rect));
    }
    // A zoomed pane leaves a hint how to unzoom.
    if zoomed.is_some() {
        let label = " Z ";
        let at = area.right().saturating_sub(3);
        if at > area.x {
            f.buffer_mut().set_string(at, area.y, label, Style::default().fg(t.accent).bg(t.pill));
        }
    }
}

/// Every divider between panes, as its line's rectangle.
fn collect_dividers(node: &Node, area: Rect, out: &mut Vec<(String, Rect)>) {
    match node {
        Node::Pane(_) => {}
        Node::Row { id, children, sizes } => {
            let mut rects = Vec::new();
            crate::layout::rects(node, area, &mut rects);
            // Each child's right edge, except the last.
            for i in 0..children.len().saturating_sub(1) {
                let _ = sizes;
                if let Some((_, r)) = rects.get(i) {
                    let line = Rect { x: r.x + r.width, y: area.y, width: 1, height: area.height };
                    if line.x < area.right() {
                        out.push((format!("{id}:{i}"), line));
                    }
                }
            }
            for (i, child) in children.iter().enumerate() {
                if let Some((_, r)) = rects.get(i) {
                    collect_dividers(child, *r, out);
                }
            }
        }
        Node::Column { id, children, .. } => {
            let mut rects = Vec::new();
            crate::layout::rects(node, area, &mut rects);
            for i in 0..children.len().saturating_sub(1) {
                if let Some((_, r)) = rects.get(i) {
                    let line = Rect { x: area.x, y: r.y + r.height, width: area.width, height: 1 };
                    if line.y < area.bottom() {
                        out.push((format!("{id}:{i}"), line));
                    }
                }
            }
            for (i, child) in children.iter().enumerate() {
                if let Some((_, r)) = rects.get(i) {
                    collect_dividers(child, *r, out);
                }
            }
        }
    }
}

/// One pane: a header with its terminal and the split/zoom/close buttons, and
/// the terminal (or the chat) under it.
#[allow(clippy::too_many_arguments)]
fn draw_pane(
    f: &mut Frame,
    app: &mut App,
    t: &Theme,
    root: &Node,
    pane: &str,
    area: Rect,
    focused: bool,
    hits: &mut Vec<(Hit, Rect)>,
) {
    if area.height < 3 || area.width < 8 {
        return;
    }
    // A pane id is unique only within its own tab (crate::layout::Pane), so
    // look the pane up in this tab's root, never across the whole workspace:
    // two tabs may reuse an id and a global find would draw this pane with
    // another tab's terminal.
    let found = root
        .get_pane(pane)
        .map(|p| (p.terminal.clone(), p.name.clone()));
    let (address, pane_name) = found.unwrap_or_default();
    let terminal = app.model.terminals.get(&address).cloned();
    let header = Rect { x: area.x, y: area.y, width: area.width, height: 1 };
    let border = if focused { t.input } else { t.border };
    // The pane header sits on the pane's own surface, as the app's header does
    // (its frame `background`), with a hairline under it.
    f.buffer_mut().set_style(header, Style::default().bg(t.background));
    f.buffer_mut()
        .set_style(Rect { x: area.x, y: area.y + 1, width: area.width, height: 1 }, Style::default().bg(border));
    let body = Rect { x: area.x, y: area.y + 2, width: area.width, height: area.height.saturating_sub(2) };
    // The pane's own surface, as the app's pane frame `background` has it; the
    // terminal's padding and any rows short of the grid stay on this, not the
    // canvas between panes.
    f.buffer_mut().set_style(body, Style::default().bg(t.background));
    // The header: a glyph, the terminal's name, where it works.
    if let Some(term) = &terminal {
        f.buffer_mut().set_string(area.x + 1, area.y, agent_glyph(term), Style::default().fg(t.dim).bg(t.background));
        let name = truncate(if pane_name.is_empty() { term.display() } else { &pane_name }, 30);
        f.buffer_mut().set_string(
            area.x + 3,
            area.y,
            &name,
            Style::default().fg(t.foreground).bg(t.background).add_modifier(Modifier::BOLD),
        );
        let folder = tilde(&term.cwd);
        let where_ = match term.machine() {
            Some(machine) => format!("{machine}:{folder}"),
            None => folder,
        };
        let at = area.x + 4 + name.width() as u16;
        let room = area.width.saturating_sub(name.width() as u16 + 16);
        if !where_.is_empty() && room > 8 {
            f.buffer_mut().set_string(
                at,
                area.y,
                truncate(&where_, room as usize),
                Style::default().fg(t.dim).bg(t.background),
            );
        }
        // The status word at the right of the header, left of the Chat / Term
        // switch and pane buttons so neither overwrites the other.
        let word = match term.attention() {
            "working" => Some(("◐ working", t.working)),
            "blocked" => Some(("◉ needs you", t.blocked)),
            "done" => Some(("● finished", t.done)),
            _ => None,
        };
        if let Some((word, color)) = word {
            let at = area.right().saturating_sub(word.width() as u16 + 23);
            if at > area.x + 20 {
                f.buffer_mut().set_string(at, area.y, word, Style::default().fg(color).bg(t.background));
            }
        }
    } else {
        f.buffer_mut().set_string(area.x + 1, area.y, "▸ starting…", Style::default().fg(t.dim).bg(t.background));
    }
    hits.push((Hit::PaneHeader(pane.to_string()), header));
    // The Chat / Terminal switch at the right, then the buttons: split right,
    // split down, zoom, close.
    let side = app.side_of(&address).unwrap_or(app.right);
    let buttons = "⊟ ⊞ ⤢ ×";
    let at = area.right().saturating_sub(buttons.width() as u16 + 1);
    if at > area.x + 20 {
        f.buffer_mut().set_string(at, area.y, buttons, Style::default().fg(t.dim).bg(t.background));
        let one = |i: u16| Rect { x: at + i * 2, y: area.y, width: 1, height: 1 };
        hits.push((Hit::SplitRight, one(0)));
        hits.push((Hit::SplitDown, one(1)));
        hits.push((Hit::Zoom, one(2)));
        hits.push((Hit::ClosePane, one(3)));
        // The switch, left of the buttons: the side in use is picked out.
        let chat = side == RightSide::Chat;
        let (chat_style, term_style) = if chat {
            (Style::default().fg(t.foreground).bg(t.selected), Style::default().fg(t.dim).bg(t.background))
        } else {
            (Style::default().fg(t.dim).bg(t.background), Style::default().fg(t.foreground).bg(t.selected))
        };
        let chat_at = at.saturating_sub(13);
        if chat_at > area.x + 12 {
            f.buffer_mut().set_string(chat_at, area.y, " Chat ", chat_style);
            f.buffer_mut().set_string(chat_at + 6, area.y, " Term ", term_style);
            hits.push((Hit::Chat, Rect { x: chat_at, y: area.y, width: 6, height: 1 }));
            hits.push((Hit::Terminal, Rect { x: chat_at + 6, y: area.y, width: 6, height: 1 }));
        }
    }
    hits.push((Hit::Pane(pane.to_string()), body));
    // The body: the terminal, or the chat with the composer under it. The
    // terminal's grid sits inside the pane's padding, as the app's
    // `terminal_padding` keeps its text off the frame.
    match side {
        RightSide::Terminal => {
            let grid = inset(body, TERM_PAD);
            draw_terminal(f, app, t, grid, (!address.is_empty()).then_some(address.as_str()), focused)
        }
        RightSide::Chat => draw_chat(f, app, t, body, (!address.is_empty()).then_some(address.as_str()), hits),
    }
}

fn draw_terminal(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, address: Option<&str>, focused: bool) {
    let Some(address) = address else {
        f.render_widget(Block::default().style(Style::default().bg(t.canvas)), area);
        return;
    };
    // Paint the whole area the terminal's own background first, so the
    // padding around the grid and any rows short of the screen are covered:
    // the grid loop below only fills `frame.rows` cells, and a cell left as
    // the previous frame's Reset would show the terminal's earlier content.
    let (cols, rows) = (area.width, area.height);
    let view = app.view_mut(address, cols, rows);
    let frame = view.frame();
    let buf = f.buffer_mut();
    let bg = Color::Rgb(frame.default_bg[0], frame.default_bg[1], frame.default_bg[2]);
    buf.set_style(area, Style::default().bg(bg));
    for y in 0..rows.min(frame.rows) {
        for x in 0..cols.min(frame.cols) {
            let Some(cell) = frame.cell(x, y) else { continue };
            let target = &mut buf[(area.x + x, area.y + y)];
            let (fg, cell_bg) = colors(cell, &frame);
            let mut style = Style::default().fg(fg).bg(cell_bg.unwrap_or(bg));
            if cell.bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            if cell.italic {
                style = style.add_modifier(Modifier::ITALIC);
            }
            if cell.underline {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            if cell.strikethrough {
                style = style.add_modifier(Modifier::CROSSED_OUT);
            }
            if cell.inverse {
                style = style.add_modifier(Modifier::REVERSED);
            }
            target.set_style(style);
            let text = if cell.text.is_empty() { " " } else { cell.text.as_str() };
            target.set_symbol(text);
        }
    }
    // The scrollbar at the right edge, when there is history above.
    let (history, _) = view.screen.scroll_metrics();
    if history > 0 && area.width > 4 {
        let offset = view.offset.min(history);
        let track = area.height.max(1);
        let thumb = ((track as u32 * track as u32) / (history + track as u32)).max(1) as u16;
        let top = area.y + (((track - thumb) as u32 * (history - offset)) / history.max(1)) as u16;
        let col = area.right().saturating_sub(1);
        for y in area.y..area.bottom() {
            let in_thumb = y >= top && y < top + thumb;
            f.buffer_mut()[(col, y)].set_style(Style::default().bg(if in_thumb { t.input } else { t.canvas }));
        }
    }
    // The cursor: a block over the cell under it, only while this pane has keys.
    if focused
        && let Some((x, y)) = frame.cursor
        && x < cols
        && y < rows
    {
        let target = &mut f.buffer_mut()[(area.x + x, area.y + y)];
        target.set_style(Style::default().bg(t.foreground).fg(bg));
    }
}

fn colors(cell: &Cell, frame: &crate::vt::Frame) -> (Color, Option<Color>) {
    let to = |c: [u8; 3]| Color::Rgb(c[0], c[1], c[2]);
    let fg = cell.fg.map_or_else(|| to(frame.default_fg), to);
    let bg = cell.bg.map(to);
    if cell.invisible {
        return (bg.unwrap_or(to(frame.default_bg)), bg);
    }
    (fg, bg)
}

// ---- chat --------------------------------------------------------------

const OPEN_TERM_LABEL: &str = " Open Terminal (^T) ";

fn draw_chat(
    f: &mut Frame,
    app: &mut App,
    t: &Theme,
    area: Rect,
    address: Option<&str>,
    hits: &mut Vec<(Hit, Rect)>,
) {
    f.render_widget(Block::default().style(Style::default().bg(t.background)), area);
    let Some(address) = address else { return };
    let blocks = app.chat_blocks(address);
    // The chat is the pane's whole body: it fills its width, with a narrow
    // gutter only where the scrollbar and the frame need it.
    let width = (area.width as usize).saturating_sub(2).max(8);
    let left = area.x + 1;
    if blocks.is_empty()
        && let Some(missing) = app.chat_missing(address)
    {
        let mut button_line = None;
        let lines: Vec<Line> = match &missing {
            crate::chat::Missing::Prompt { what } => {
                let mut out = Vec::new();
                button_line = Some(push_prompt_lines(&mut out, what, width, t));
                out
            }
            crate::chat::Missing::Failed { what } => {
                let mut out = Vec::new();
                push_error_lines(&mut out, what, width, t);
                out.push(Line::from(Span::styled("^T shows its terminal", Style::default().fg(t.dim))));
                out
            }
            _ => wrap(&missing.say(), width)
                .into_iter()
                .map(|l| Line::from(Span::styled(l, Style::default().fg(t.dim))))
                .collect(),
        };
        let top = area.y + (area.height.saturating_sub(lines.len() as u16) / 2);
        f.render_widget(
            Paragraph::new(lines).style(Style::default().bg(t.background)),
            Rect { x: left, y: top, width: width as u16, height: area.height.saturating_sub(top - area.y) },
        );
        if let Some(btn_idx) = button_line {
            let btn_y = top + btn_idx as u16;
            if btn_y < area.bottom() {
                hits.push((
                    Hit::Terminal,
                    Rect { x: left, y: btn_y, width: (OPEN_TERM_LABEL.width() as u16).min(width as u16), height: 1 },
                ));
            }
        }
        return;
    }
    let lines = app.chat_render(address, width, t);
    let height = area.height as usize;
    app.set_chat_viewport(address, area.height);
    let scroll = app.chat_scroll(address);
    let start = lines.len().saturating_sub(scroll).saturating_sub(height);
    let end = start + height;
    let mut visible: Vec<Line> = lines[start..lines.len().min(end)].to_vec();
    let blank = height.saturating_sub(visible.len());
    if blank > 0 {
        visible.splice(0..0, std::iter::repeat_n(Line::from(""), blank));
    }
    let column = Rect { x: left, y: area.y, width: width as u16, height: area.height };
    f.render_widget(Paragraph::new(visible).style(Style::default().bg(t.background)), column);
    // A scrollbar at the right edge, once there is more than fits, showing
    // where the view sits in the whole conversation.
    if lines.len() > height {
        let track = area.height.max(1) as usize;
        let thumb = ((track * track) / lines.len()).max(1) as u16;
        let max_top = (track - thumb as usize) as u16;
        let top = area.y + (start as u16 * max_top / (lines.len() - height).max(1) as u16);
        let col = area.right().saturating_sub(1);
        for y in area.y..area.bottom() {
            let in_thumb = y >= top && y < top + thumb;
            f.buffer_mut()[(col, y)].set_style(Style::default().bg(if in_thumb { t.input } else { t.canvas }));
        }
    }
    // A clickable "Open Terminal" button when a pending confirmation is on
    // screen. Its row is cached alongside the rendered lines, so it tracks the
    // view even while scrolled.
    if let Some(btn_idx) = app.chat_prompt_button(address)
        && btn_idx >= start
        && btn_idx < end
    {
        let row_in_area = blank + (btn_idx - start);
        if row_in_area < height {
            hits.push((
                Hit::Terminal,
                Rect {
                    x: left,
                    y: area.y + row_in_area as u16,
                    width: (OPEN_TERM_LABEL.width() as u16).min(width as u16),
                    height: 1,
                },
            ));
        }
    }
}

/// The chat's blocks, wrapped into rows at `width`. Pure, so `App` can cache
/// the result and only re-wrap when the transcript grows or the width changes.
/// Also returns the row holding the clickable "Open Terminal" button, when a
/// pending confirmation prompt is on screen. `agent` names the speaker for a
/// run of agent blocks; a person's run is labelled `You`.
pub fn render_chat_blocks(
    blocks: &[ChatBlock],
    width: usize,
    agent: &str,
    t: &Theme,
) -> (Vec<Line<'static>>, Option<usize>) {
    let mut lines: Vec<Line> = vec![Line::from("")];
    let mut prompt_button = None;
    let mut last: Option<u8> = None;
    let speaker = |b: &ChatBlock| match b {
        ChatBlock::User(_) => Some(1u8),
        ChatBlock::Agent(_) => Some(2u8),
        _ => None,
    };
    let label = |who: &str, color: Color| {
        Line::from(Span::styled(format!(" {who}"), Style::default().fg(color).add_modifier(Modifier::BOLD)))
    };
    for block in blocks {
        let now = speaker(block);
        if now != last {
            match now {
                Some(1) => lines.push(label("You", t.accent)),
                Some(2) if !agent.is_empty() => lines.push(label(agent, t.muted)),
                _ => {}
            }
            last = now;
        }
        match block {
            ChatBlock::User(text) => {
                let bubble = width.min(text.width() + 4).clamp(8, width);
                for row in wrap(text, bubble.saturating_sub(2)) {
                    let pad = width.saturating_sub(row.width() + 2);
                    lines.push(Line::from(vec![
                        Span::raw(" ".repeat(pad)),
                        Span::styled(format!(" {row} "), Style::default().fg(t.foreground).bg(t.bubble)),
                    ]));
                }
                lines.push(Line::from(""));
            }
            ChatBlock::Agent(text) => {
                wrap_markdown(&mut lines, text, width, t);
                lines.push(Line::from(""));
            }
            ChatBlock::Tools(n) => {
                lines.push(Line::from(Span::styled(
                    format!("▸ Ran {n} command{}", if *n == 1 { "" } else { "s" }),
                    Style::default().fg(t.dim),
                )));
                lines.push(Line::from(""));
            }
            ChatBlock::Tool { what, detail } => {
                lines.push(Line::from(Span::styled(
                    format!("▸ {what} {}", first_line(detail)),
                    Style::default().fg(t.dim),
                )));
            }
            ChatBlock::Thought(text) => {
                wrap_into(&mut lines, text, width, Style::default().fg(t.dim).add_modifier(Modifier::ITALIC));
            }
            ChatBlock::Prompt(text) => {
                prompt_button = Some(push_prompt_lines(&mut lines, text, width, t));
                lines.push(Line::from(""));
            }
            ChatBlock::Error(text) => {
                push_error_lines(&mut lines, text, width, t);
                lines.push(Line::from(""));
            }
            ChatBlock::Time(clock) => {
                // A turn's end, stamped as a centered dim divider so it reads
                // as a timestamp rather than a stray clock.
                let label = format!(" · {clock} · ");
                let pad = width.saturating_sub(label.width()) / 2;
                lines.push(Line::from(vec![
                    Span::raw(" ".repeat(pad)),
                    Span::styled(label, Style::default().fg(t.dim)),
                ]));
                lines.push(Line::from(""));
            }
        }
    }
    (lines, prompt_button)
}

/// Renders an interactive confirmation prompt from the terminal screen with an
/// attention header and a clickable button to switch to Term mode. Returns the
/// line index of the button within `lines`.
fn push_prompt_lines(lines: &mut Vec<Line<'static>>, text: &str, width: usize, t: &Theme) -> usize {
    let accent = Style::default().fg(t.blocked).add_modifier(Modifier::BOLD);
    let rail = Style::default().fg(t.blocked);
    let body = Style::default().fg(t.foreground);
    for chunk in wrap("◉ Pending confirmation", width) {
        lines.push(Line::from(Span::styled(chunk, accent)));
    }
    let inner = width.saturating_sub(2).max(1);
    for raw in text.lines() {
        if raw.trim().is_empty() {
            lines.push(Line::from(Span::styled("│", rail)));
            continue;
        }
        for chunk in wrap(raw, inner) {
            lines.push(Line::from(vec![Span::styled("│ ", rail), Span::styled(chunk, body)]));
        }
    }
    lines.push(Line::from(""));
    let btn_idx = lines.len();
    lines.push(Line::from(Span::styled(
        OPEN_TERM_LABEL,
        Style::default().fg(t.solid_foreground).bg(t.blocked).add_modifier(Modifier::BOLD),
    )));
    btn_idx
}

fn push_error_lines(lines: &mut Vec<Line<'static>>, text: &str, width: usize, t: &Theme) {
    let prefix = Style::default().fg(t.blocked).add_modifier(Modifier::BOLD);
    let body = Style::default().fg(t.blocked);
    let inner = width.saturating_sub(2).max(1);
    let mut first = true;
    for raw in text.lines() {
        let cleaned = if first { raw.trim_start().strip_prefix('■').map(str::trim_start).unwrap_or(raw) } else { raw };
        for chunk in wrap(cleaned, inner) {
            let lead = if first { "■ " } else { "  " };
            first = false;
            lines.push(Line::from(vec![Span::styled(lead, prefix), Span::styled(chunk, body)]));
        }
    }
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or_default();
    if line.chars().count() > 60 { format!("{}…", line.chars().take(59).collect::<String>()) } else { line.into() }
}

fn wrap_into(lines: &mut Vec<Line<'static>>, text: &str, width: usize, style: Style) {
    for line in text.lines() {
        for chunk in wrap(line, width) {
            lines.push(Line::from(Span::styled(chunk, style)));
        }
    }
}

/// A light Markdown pass: headings, lists, code fences and inline code.
fn wrap_markdown(lines: &mut Vec<Line<'static>>, text: &str, width: usize, t: &Theme) {
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(Line::from(Span::styled(format!("│ {line}"), Style::default().fg(t.code))));
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            lines.push(Line::from(Span::styled(
                rest.to_string(),
                Style::default().fg(t.foreground).add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        for chunk in wrap(line, width) {
            lines.push(Line::from(inline(&chunk, t)));
        }
    }
}

/// Inline code and bold spans inside one line.
fn inline(line: &str, t: &Theme) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = line;
    let plain = Style::default().fg(t.foreground);
    while !rest.is_empty() {
        if let Some(start) = rest.find('`')
            && let Some(end) = rest[start + 1..].find('`')
        {
            if start > 0 {
                spans.push(Span::styled(rest[..start].to_string(), plain));
            }
            spans.push(Span::styled(
                rest[start + 1..start + 1 + end].to_string(),
                Style::default().fg(t.foreground).bg(t.pill),
            ));
            rest = &rest[start + 2 + end..];
            continue;
        }
        if let Some(start) = rest.find("**")
            && let Some(end) = rest[start + 2..].find("**")
        {
            if start > 0 {
                spans.push(Span::styled(rest[..start].to_string(), plain));
            }
            spans.push(Span::styled(
                rest[start + 2..start + 2 + end].to_string(),
                Style::default().fg(t.foreground).add_modifier(Modifier::BOLD),
            ));
            rest = &rest[start + 4 + end..];
            continue;
        }
        spans.push(Span::styled(rest.to_string(), plain));
        break;
    }
    spans
}

/// Breaks a line at spaces where there are any, and between wide characters
/// where there are none: display width, not chars.
fn wrap(line: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![line.into()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut used = 0usize;
    let push = |out: &mut Vec<String>, current: &mut String, used: &mut usize| {
        out.push(std::mem::take(current).trim_end().to_string());
        *used = 0;
    };
    for word in line.split(' ') {
        let w = word.width();
        if used > 0 && used + 1 + w > width {
            push(&mut out, &mut current, &mut used);
        }
        if !current.is_empty() {
            current.push(' ');
            used += 1;
        }
        if w > width {
            for c in word.chars() {
                let cw = c.to_string().width();
                if used + cw > width && !current.is_empty() {
                    push(&mut out, &mut current, &mut used);
                }
                current.push(c);
                used += cw;
            }
            continue;
        }
        current.push_str(word);
        used += w;
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

fn truncate(s: &str, width: usize) -> String {
    if s.width() <= width {
        return s.into();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for c in s.chars() {
        let cw = c.to_string().width();
        if used + cw + 1 > width {
            break;
        }
        out.push(c);
        used += cw;
    }
    out.push('…');
    out
}

// ---- composer and status line -----------------------------------------

/// The composer: a box titled with the agent, a hint inside, and the model's
/// effort at the right.
fn draw_composer(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let Some(term) = app.focused_terminal() else {
        f.render_widget(Block::default().style(Style::default().bg(t.background)), area);
        return;
    };
    let box_ = Rect { x: area.x + 1, y: area.y, width: area.width.saturating_sub(2), height: area.height };
    let border = if app.focus == Focus::Composer { t.input } else { t.border };
    let label = format!("Message {}", term.agent);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border))
        .title(Span::styled(format!(" {label} "), Style::default().fg(t.dim)));
    let inner = block.inner(box_);
    f.render_widget(block, box_);
    // A click anywhere in the box puts the keys in it, as the app's composer
    // takes a click: the box is the way in.
    hits.push((Hit::Composer, box_));
    let (text, _) = app.composer_lines(inner.width);
    let hint_row = inner.height.saturating_sub(1);
    let (start, shown) = if text.is_empty() {
        f.buffer_mut().set_string(
            inner.x,
            inner.y + hint_row,
            "+  Enter send · Alt+Enter newline · ^T terminal",
            Style::default().fg(t.dim).bg(t.background),
        );
        (0, String::new())
    } else {
        let paragraph =
            Paragraph::new(text.clone()).style(Style::default().fg(t.foreground)).wrap(Wrap { trim: false });
        f.render_widget(paragraph, inner);
        (0, text)
    };
    // The box says whether it has the keys: with them, the terminal's own
    // blinking cursor where the next character goes; without them, a dim
    // `▏` mark, so the chat is not a field nobody can find.
    let (x, y) = crate::app::cursor_in(&shown, app.composer_at.min(shown.len()), inner.width);
    let (x, y) = (x, y.saturating_add(start));
    let inside = x < inner.width && y < inner.height;
    if app.composer_has_cursor() {
        if inside {
            f.set_cursor_position((inner.x + x, inner.y + y));
        }
    } else if inside {
        f.buffer_mut().set_string(inner.x + x, inner.y + y, "▏", Style::default().fg(t.input).bg(t.background));
    }
    if let Some(model) = app.focused_model() {
        let tail = format!("{model} ");
        if inner.width as usize > tail.chars().count() + 40 && inner.height > 1 {
            let at = inner.right().saturating_sub(tail.chars().count() as u16);
            f.buffer_mut().set_string(at, inner.bottom() - 1, &tail, Style::default().fg(t.dim));
        }
    }
}

/// The status line: what just happened, or the keys for where you are.
fn draw_status(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(t.surface)), area);
    // An agent needs you or finished: a toast over the status line, click to go.
    if let Some(toast) = &app.toast {
        let color = if toast.blocked { t.blocked } else { t.done };
        let text = format!(" {}   {}   ", toast.title, toast.detail);
        let width = (text.width() as u16).min(area.width);
        let pop = Rect { x: area.x, y: area.y, width, height: 1 };
        f.buffer_mut().set_style(pop, Style::default().bg(color));
        f.buffer_mut().set_string(
            pop.x + 1,
            pop.y,
            truncate(&text, width as usize - 1),
            Style::default().fg(t.solid_foreground).bg(color),
        );
        hits.push((Hit::Toast, pop));
        return;
    }
    if let Some(notice) = &app.notice {
        let text = truncate(notice, area.width.saturating_sub(2) as usize);
        f.buffer_mut().set_string(area.x + 1, area.y, &text, Style::default().fg(t.blocked).bg(t.surface));
        return;
    }
    // What the app's status line says: the computer, how many agents, and how
    // many need you, then the help hint.
    let machine = app.space().and_then(|s| s.machine.clone()).unwrap_or_else(|| "This computer".into());
    let agents = app.model.agents(&app.ws);
    let needs = agents.iter().filter(|a| a.attention() == "blocked").count();
    let mut x = area.x + 1;
    let mut put = |text: &str, style: Style| {
        if x + text.width() as u16 >= area.right() {
            return;
        }
        f.buffer_mut().set_string(x, area.y, text, style.bg(t.surface));
        x += text.width() as u16;
    };
    put("◦ herdr-tui", Style::default().fg(t.dim));
    put(&format!("   {machine}"), Style::default().fg(t.muted));
    if let Some(branch) = &app.branch {
        put(&format!(" · {branch}"), Style::default().fg(t.accent));
    }
    let agents_word = if agents.len() == 1 { "agent" } else { "agents" };
    put(&format!("   {} {agents_word}", agents.len()), Style::default().fg(t.dim));
    if needs > 0 {
        put(&format!(" · {needs} needs you"), Style::default().fg(t.blocked));
    }
    put("   ? help", Style::default().fg(t.dim));
    drop(put);
    let help_x = x.saturating_sub(6);
    if help_x + 6 <= area.right() {
        hits.push((Hit::Help, Rect { x: help_x, y: area.y, width: 6, height: 1 }));
    }
    let hint = if let Some(peek) = &app.peek {
        if app.ws.pane_of(&peek.address).is_some() {
            "Enter go to pane · Esc close peek · ^Q quit"
        } else {
            "Enter keep as tab · Esc close peek · ^Q quit"
        }
    } else {
        match app.focus {
            Focus::Composer => "Tab focus · Enter send · Alt+Enter newline · ^T terminal · ? help · ^Q quit",
            Focus::Pane => "^T terminal · ^E chat · ^B sidebar · ^P commands · ^N split · ^Q quit",
            Focus::Agents => "↑↓ pick a space or agent · Enter open · → tabs · Esc back · ^Q quit",
            Focus::Sidebar => "↑↓ pick a space · Enter open · → tabs · Esc back · ^Q quit",
            Focus::Tabs => "←→ pick a tab · Enter open · ← agents · Esc back · ^Q quit",
        }
    };
    let label = " quit ^Q ";
    let quit = area.right().saturating_sub(label.len() as u16);
    if quit > area.x + 30 {
        f.buffer_mut().set_string(quit, area.y, label, Style::default().fg(t.foreground).bg(t.hover));
        hits.push((Hit::Quit, Rect { x: quit, y: area.y, width: label.len() as u16, height: 1 }));
    }
    let at = x + 2;
    if at < area.right() {
        let room = quit.saturating_sub(at + 1) as usize;
        f.buffer_mut().set_string(at, area.y, truncate(hint, room), Style::default().fg(t.dim).bg(t.surface));
    }
}

// ---- overlays ----------------------------------------------------------

/// A prompt as a dialog: its question, a field, and what Enter and Esc do.
fn draw_prompt(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Option<Rect> {
    let prompt = app.prompt.as_ref()?;
    let width = 66.min(area.width.saturating_sub(4)).max(24);
    let height = 7.min(area.height);
    let pop = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 3,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Esc ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1), Constraint::Length(1), Constraint::Min(0)])
        .split(inner);
    let title: String = prompt.title.chars().take(inner.width.saturating_sub(1) as usize).collect();
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {title}"),
            Style::default().fg(t.foreground).add_modifier(Modifier::BOLD),
        )))
        .style(Style::default().bg(t.surface)),
        rows[0],
    );
    let field = rows[1];
    let room = field.width.saturating_sub(4) as usize;
    let shown = tail_of(&prompt.text, room, prompt.cursor);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(format!(" ▸ {shown} "), Style::default().fg(t.foreground).bg(t.hover))))
            .style(Style::default().bg(t.hover)),
        field,
    );
    hits.push((Hit::DialogField, field));
    let (hint, color) = match &prompt.error {
        Some(why) => (truncate(why, inner.width.saturating_sub(2) as usize), t.blocked),
        None => (truncate(&prompt.hint, inner.width.saturating_sub(2) as usize), t.dim),
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(format!(" {hint}"), Style::default().fg(color).bg(t.surface))))
            .style(Style::default().bg(t.surface)),
        rows[2],
    );
    if rows[3].height > 0 {
        let ok = Rect { x: rows[3].x, y: rows[3].y, width: 10, height: 1 };
        let cancel = Rect { x: rows[3].x + 12, y: rows[3].y, width: 10, height: 1 };
        f.buffer_mut().set_string(ok.x, ok.y, " Enter ok ", Style::default().fg(t.solid_foreground).bg(t.solid));
        f.buffer_mut().set_string(cancel.x, cancel.y, " Esc cancel ", Style::default().fg(t.foreground).bg(t.surface));
        hits.push((Hit::DialogOk, ok));
        hits.push((Hit::DialogCancel, cancel));
    }
    let at = (field.x + 3 + shown.width() as u16).min(field.right().saturating_sub(2));
    f.set_cursor_position((at, field.y));
    Some(pop)
}

/// The end of `text` that fits in `room` columns, with the cursor in it.
fn tail_of(text: &str, room: usize, cursor: usize) -> String {
    let before = &text[..cursor.min(text.len())];
    let after = &text[cursor.min(text.len())..];
    let mut shown = String::new();
    let mut used = 0usize;
    for c in before.chars().rev() {
        let w = c.to_string().width();
        if used + w > room.saturating_sub(1) {
            break;
        }
        shown.insert(0, c);
        used += w;
    }
    for c in after.chars() {
        let w = c.to_string().width();
        if used + w > room {
            break;
        }
        shown.push(c);
        used += w;
    }
    shown
}

/// The right-hand panel: Files or Changes, with a preview under its list.
fn draw_panel(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(4), Constraint::Length(1)])
        .split(area);
    // The title band.
    let title = match &app.panel {
        crate::app::Panel::Files(panel) => format!(" Files · {}", truncate(&panel.folder, 30)),
        crate::app::Panel::Changes(panel) => {
            // The app's header: N files, and the +/− totals.
            let add: u32 = panel.changes.iter().filter_map(|c| c.added).sum();
            let del: u32 = panel.changes.iter().filter_map(|c| c.removed).sum();
            format!(" Changes · {} files +{add} −{del}", panel.changes.len())
        }
        crate::app::Panel::None => return,
    };
    f.buffer_mut().set_style(rows[0], Style::default().bg(t.surface));
    f.buffer_mut().set_string(
        area.x + 1,
        rows[0].y,
        truncate(&title, area.width as usize - 2),
        Style::default().fg(t.foreground).bg(t.surface),
    );
    f.buffer_mut().set_string(area.right().saturating_sub(2), rows[0].y, "×", Style::default().fg(t.dim).bg(t.surface));
    hits.push((Hit::PanelClose, Rect { x: area.right().saturating_sub(2), y: rows[0].y, width: 2, height: 1 }));
    // The list.
    let list = rows[1];
    let mut y = list.y;
    let mut lines: Vec<(String, Style, Option<Hit>)> = Vec::new();
    match &app.panel {
        crate::app::Panel::Files(panel) => {
            if let Some(error) = &panel.error {
                lines.push((format!(" {error}"), Style::default().fg(t.blocked), None));
            }
            for entry in &panel.root {
                let glyph = if entry.dir { "▸" } else { "·" };
                let path = format!("{}/{}", panel.folder.trim_end_matches('/'), entry.name);
                // A changed file's git mark, as the app's tree shows it.
                let rel = entry.name.as_str();
                let mark = crate::files::mark_for(&panel.marks, rel).map(|m| format!(" {m}")).unwrap_or_default();
                lines.push((
                    format!(" {glyph} {}{mark}", entry.name),
                    Style::default().fg(if entry.dir { t.accent } else { t.foreground }),
                    Some(Hit::FileEntry(path, entry.dir)),
                ));
            }
            for (path, entries) in &panel.open {
                lines.push((
                    format!(" ▾ {}", truncate(path, area.width as usize - 4)),
                    Style::default().fg(t.muted),
                    None,
                ));
                for entry in entries {
                    let glyph = if entry.dir { "▸" } else { "·" };
                    let child = format!("{}/{}", path.trim_end_matches('/'), entry.name);
                    lines.push((
                        format!("   {glyph} {}", entry.name),
                        Style::default().fg(if entry.dir { t.accent } else { t.foreground }),
                        Some(Hit::FileEntry(child, entry.dir)),
                    ));
                }
            }
        }
        crate::app::Panel::Changes(panel) => {
            if let Some(error) = &panel.error {
                lines.push((format!(" {error}"), Style::default().fg(t.dim), None));
            }
            for change in &panel.changes {
                let counts = match (change.added, change.removed) {
                    (Some(a), Some(r)) => format!(" +{a} -{r}"),
                    _ => String::new(),
                };
                lines.push((
                    format!(" {:<9} {}{counts}", change.word(), truncate(&change.path, area.width as usize - 24)),
                    Style::default().fg(t.foreground),
                    Some(Hit::ChangeEntry(change.path.clone())),
                ));
            }
            if panel.changes.is_empty() && panel.error.is_none() {
                lines.push((" no changes".into(), Style::default().fg(t.dim), None));
            }
        }
        crate::app::Panel::None => {}
    }
    for (text, style, hit) in lines.iter() {
        if y >= list.bottom() {
            break;
        }
        let row = Rect { x: list.x, y, width: list.width, height: 1 };
        f.buffer_mut().set_style(row, Style::default().bg(t.chrome));
        f.buffer_mut().set_string(list.x, y, truncate(text, list.width as usize), style.bg(t.chrome));
        if let Some(hit) = hit {
            hits.push((hit.clone(), row));
        }
        y += 1;
    }
    // The preview, under the list: a file's first lines, or a diff.
    let preview = match &app.panel {
        crate::app::Panel::Files(panel) => panel.preview.clone(),
        crate::app::Panel::Changes(panel) => panel.preview.clone(),
        crate::app::Panel::None => None,
    };
    if let Some((path, text)) = preview {
        f.buffer_mut().set_style(
            Rect { x: area.x, y: rows[2].y.saturating_sub(1), width: area.width, height: 1 },
            Style::default().bg(t.border),
        );
        let _ = path;
        let lines: Vec<Line> = match &app.panel {
            // A diff is drawn with its line-number gutter, as the app shows it.
            crate::app::Panel::Changes(_) => diff_lines(&text, list.width as usize, t),
            _ => text
                .lines()
                .take(200)
                .map(|line| Line::from(Span::styled(line.to_string(), Style::default().fg(t.muted))))
                .collect(),
        };
        let top = rows[1].y + (rows[1].height / 2).max(2).min(rows[1].height.saturating_sub(1));
        let rect = Rect { x: list.x, y: top, width: list.width, height: list.bottom().saturating_sub(top) };
        f.render_widget(Paragraph::new(lines).style(Style::default().bg(t.canvas)), rect);
    }
    // The footer: a Files `←` back, or the Changes commit field and button.
    let footer = rows[2];
    f.buffer_mut().set_style(footer, Style::default().bg(t.chrome));
    match &app.panel {
        crate::app::Panel::Files(panel) => {
            let back = Rect { x: area.x + 1, y: footer.y, width: 2, height: 1 };
            f.buffer_mut().set_string(
                back.x,
                back.y,
                "←",
                Style::default()
                    .fg(if panel.open.is_empty() && panel.preview.is_none() { t.dim } else { t.accent })
                    .bg(t.chrome),
            );
            hits.push((Hit::FilesBack, back));
            let what = panel.preview.as_ref().map(|(path, _)| format!(" {path}")).unwrap_or_default();
            f.buffer_mut().set_string(
                area.x + 4,
                footer.y,
                truncate(&what, area.width as usize - 6),
                Style::default().fg(t.dim).bg(t.chrome),
            );
        }
        crate::app::Panel::Changes(panel) => {
            let field = Rect { x: area.x + 1, y: footer.y, width: area.width.saturating_sub(10), height: 1 };
            f.buffer_mut().set_string(
                field.x,
                field.y,
                truncate("▸ A commit message", field.width as usize),
                Style::default().fg(t.dim).bg(t.chrome),
            );
            hits.push((Hit::CommitField, field));
            let button = Rect { x: area.right().saturating_sub(8), y: footer.y, width: 8, height: 1 };
            let on = !panel.changes.is_empty();
            f.buffer_mut().set_string(
                button.x,
                button.y,
                " Commit ",
                Style::default().fg(if on { t.solid_foreground } else { t.dim }).bg(if on {
                    t.solid
                } else {
                    t.chrome
                }),
            );
            if on {
                hits.push((Hit::CommitButton, button));
            }
        }
        crate::app::Panel::None => {}
    }
}

/// A diff's lines for the panel: the gutter and the text, colored by kind.
fn diff_lines(text: &str, width: usize, t: &Theme) -> Vec<Line<'static>> {
    crate::files::diff_lines(text)
        .into_iter()
        .take(200)
        .map(|line| {
            let color = match line.kind() {
                "hunk" | "header" => t.accent,
                "added" => t.done,
                "removed" => t.blocked,
                _ => t.muted,
            };
            let row = format!("{}{}", line.gutter(4), line.text);
            Line::from(Span::styled(truncate(&row, width), Style::default().fg(color)))
        })
        .collect()
}

/// A confirm dialog: the question, what it ends, and the two buttons.
fn draw_confirm(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Option<Rect> {
    let confirm = app.confirm.as_ref()?;
    let width = 60.min(area.width.saturating_sub(4)).max(24);
    let height = 7.min(area.height);
    let pop = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 3,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.blocked))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Esc ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)])
        .split(inner);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {}", confirm.title),
            Style::default().fg(t.foreground).add_modifier(Modifier::BOLD),
        )))
        .style(Style::default().bg(t.surface)),
        rows[0],
    );
    f.render_widget(
        Paragraph::new(confirm.detail.clone())
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(t.muted).bg(t.surface)),
        rows[1],
    );
    let yes = Rect { x: rows[2].x, y: rows[2].y, width: 16, height: 1 };
    let no = Rect { x: rows[2].x + 18, y: rows[2].y, width: 12, height: 1 };
    f.buffer_mut().set_string(yes.x, yes.y, " Enter confirm ", Style::default().fg(t.solid_foreground).bg(t.blocked));
    f.buffer_mut().set_string(no.x, no.y, " Esc cancel ", Style::default().fg(t.foreground).bg(t.surface));
    hits.push((Hit::DialogOk, yes));
    hits.push((Hit::DialogCancel, no));
    Some(pop)
}

/// The palette: a query line and what it keeps, over the window. In command
/// mode it lists every command with what it does; otherwise spaces, tabs and
/// agents.
fn draw_palette(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Option<Rect> {
    let palette = app.palette.as_ref()?;
    // (name, what it is or does) for each row, in the order Enter picks.
    let rows: Vec<(String, String)> = if palette.commands {
        crate::find::commands(&palette.query)
            .iter()
            .map(|cmd| {
                // The command's key, then what it does, as the app's palette shows.
                let key = crate::command::key_for(cmd.name).unwrap_or("");
                (
                    cmd.name.to_string(),
                    if key.is_empty() { cmd.about.to_string() } else { format!("{key}  ·  {}", cmd.about) },
                )
            })
            .collect()
    } else {
        crate::find::picker(&app.model, &app.ws, &palette.query, palette.show_earlier)
            .into_iter()
            .map(|row| match row {
                crate::find::PickerRow::Space { label, needs, .. } => {
                    let mark = if needs { "◉ " } else { "" };
                    (format!("{mark}{label}"), "space".into())
                }
                crate::find::PickerRow::Tab { label, status, .. } => {
                    let mark = match status {
                        Some("blocked") => "◉ ",
                        Some("working") => "◐ ",
                        Some("done") => "● ",
                        _ => "  ",
                    };
                    (format!("  {mark}{label}"), "tab".into())
                }
                crate::find::PickerRow::Earlier { count, shown } => (
                    format!("earlier: {count} quiet space{}", if count == 1 { "" } else { "s" }),
                    if shown { "▴" } else { "▾" }.into(),
                ),
                crate::find::PickerRow::NewTab => ("+ new tab".into(), String::new()),
                crate::find::PickerRow::NewSpace { machine } => (
                    match machine {
                        Some(m) => format!("+ new space on {m}"),
                        None => "+ new space".into(),
                    },
                    String::new(),
                ),
            })
            .collect()
    };
    let pick = palette.pick;
    let height = (rows.len() as u16 + 3).min(area.height.saturating_sub(2)).max(5);
    let width = 70.min(area.width.saturating_sub(4)).max(24);
    let pop = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 3,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let title = if palette.commands { " Commands " } else { " Go to " };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(title, Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(format!(" ▸ {}", palette.query), Style::default().fg(t.foreground))))
            .style(Style::default().bg(t.surface)),
        parts[0],
    );
    let room = parts[1].height as usize;
    let first = pick.saturating_sub(room.saturating_sub(1));
    if rows.is_empty() {
        f.buffer_mut().set_string(parts[1].x + 1, parts[1].y, "nothing matches", Style::default().fg(t.dim).bg(t.surface));
    } else {
        for (i, (name, aside_text)) in rows.iter().enumerate().skip(first).take(room) {
            let on = i == pick;
            let bg = if on { t.pill } else { t.surface };
            let row = Rect { x: parts[1].x, y: parts[1].y + (i - first) as u16, width: parts[1].width, height: 1 };
            f.buffer_mut().set_style(row, Style::default().bg(bg));
            if on {
                f.buffer_mut().set_string(row.x, row.y, "▸", Style::default().fg(t.accent).bg(bg));
            }
            let style = if on {
                Style::default().fg(t.foreground).bg(bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.foreground).bg(bg)
            };
            let aside = Style::default().fg(if on { t.muted } else { t.dim }).bg(bg);
            f.buffer_mut().set_string(row.x + 1, row.y, truncate(name, 24), style);
            let aside_x = row.x + 26;
            if aside_x < row.right() {
                f.buffer_mut().set_string(
                    aside_x,
                    row.y,
                    truncate(aside_text, row.right().saturating_sub(aside_x) as usize),
                    aside,
                );
            }
            hits.push((Hit::Menu(i), row));
        }
    }
    Some(pop)
}

/// The new-tab menu the tab bar's `+` opens: a terminal, the startable
/// agents (the installed ones first, the rest dimmed), and a new space.
fn draw_new_menu(f: &mut Frame, t: &Theme, menu: &crate::app::NewMenu, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Rect {
    let rows = menu.rows();
    let width = 42.min(area.width.saturating_sub(4)).max(20);
    let height = (rows.len() as u16 + 3).min(area.height.saturating_sub(2));
    let pop = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 3,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.popover))
        .title(Span::styled(" New tab ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    // The first installed agent's number, for the 1..9 hints.
    let mut number = 0usize;
    for (i, row) in rows.iter().enumerate() {
        if i as u16 >= inner.height {
            break;
        }
        let on = i == menu.pick;
        let (label, hint, enabled) = match row {
            crate::app::NewRow::Terminal => ("Terminal".to_string(), "shell".to_string(), true),
            crate::app::NewRow::Agent(agent, has) => {
                if *has {
                    number += 1;
                    (agent.name.to_string(), if number <= 9 { number.to_string() } else { String::new() }, true)
                } else {
                    (agent.name.to_string(), "not installed".to_string(), false)
                }
            }
            crate::app::NewRow::NewSpace => ("New space".to_string(), String::new(), true),
            crate::app::NewRow::NewWorktree => ("New worktree…".to_string(), String::new(), true),
            crate::app::NewRow::OpenWorktree => ("Open worktree…".to_string(), String::new(), true),
        };
        let fg = if !enabled {
            t.dim
        } else if on {
            t.foreground
        } else {
            t.muted
        };
        let bg = if on { t.pill } else { t.popover };
        let style = if on {
            Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(fg).bg(bg)
        };
        let line = Rect { x: inner.x, y: inner.y + i as u16, width: inner.width, height: 1 };
        f.buffer_mut().set_style(line, style);
        if on {
            f.buffer_mut().set_string(inner.x, line.y, "▸", Style::default().fg(t.accent).bg(bg));
        }
        f.buffer_mut().set_string(inner.x + 1, line.y, truncate(&label, inner.width as usize - 12), style);
        let at = inner.right().saturating_sub(hint.width() as u16 + 1);
        f.buffer_mut().set_string(
            at,
            line.y,
            &hint,
            Style::default().fg(if on { t.muted } else { t.dim }).bg(bg),
        );
        hits.push((Hit::NewMenuRow(i), line));
    }
    pop
}

/// A menu under a click: the pane's items.
fn draw_menu(f: &mut Frame, app: &App, t: &Theme, menu: &Menu, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Rect {
    let _ = app;
    let content_w = menu
        .items
        .iter()
        .map(|(label, action)| {
            let key = crate::command::key_for(&action.name).unwrap_or("");
            let gap = if key.is_empty() { 0 } else { 2 + key.width() };
            label.width() + gap + 5
        })
        .chain(std::iter::once(menu.title.width() + 6))
        .max()
        .unwrap_or(20) as u16;
    let width = content_w.max(18).min(area.width.saturating_sub(2)).max(12);
    let height = (menu.items.len() as u16 + 2).min(area.height);
    let x = menu.at.x.min(area.right().saturating_sub(width));
    let y = menu.at.y.min(area.bottom().saturating_sub(height));
    let pop = Rect { x, y, width, height };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.popover))
        .title(Span::styled(format!(" {} ", menu.title), Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    for (i, (label, action)) in menu.items.iter().enumerate() {
        if i as u16 >= inner.height {
            break;
        }
        let on = i == menu.pick;
        let bg = if on { t.pill } else { t.popover };
        let style = if on {
            Style::default().fg(t.foreground).bg(bg).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(t.foreground).bg(bg)
        };
        let row = Rect { x: inner.x, y: inner.y + i as u16, width: inner.width, height: 1 };
        f.buffer_mut().set_style(row, style);
        if on {
            f.buffer_mut().set_string(inner.x, row.y, "▸", Style::default().fg(t.accent).bg(bg));
        }
        // The command's key at the row's right end, as the app's menus hint.
        let key = crate::command::key_for(&action.name).unwrap_or("");
        let room = (inner.width as usize).saturating_sub(key.len() + 3);
        f.buffer_mut().set_string(inner.x + 1, row.y, truncate(label, room), style);
        if !key.is_empty() {
            let key_fg = if on { t.muted } else { t.dim };
            f.buffer_mut().set_string(
                inner.right().saturating_sub(key.len() as u16 + 1),
                row.y,
                key,
                Style::default().fg(key_fg).bg(bg),
            );
        }
        hits.push((Hit::Menu(i), row));
    }
    pop
}

/// The find bar over the bottom of the shown terminal.
fn draw_find(f: &mut Frame, app: &App, t: &Theme, area: Rect) {
    let Some((_, find)) = &app.find else { return };
    let width = 60.min(area.width.saturating_sub(4)).max(24);
    let pop = Rect { x: area.x + (area.width - width) / 2, y: area.bottom().saturating_sub(3), width, height: 1 };
    f.render_widget(Clear, pop);
    let count = if find.matches.is_empty() {
        "no matches".to_string()
    } else {
        format!("{}/{}", find.at + 1, find.matches.len())
    };
    let text = format!(" find: {}   {count}  Enter next · Esc close ", find.query);
    f.buffer_mut().set_style(pop, Style::default().bg(t.pill));
    f.buffer_mut().set_string(
        pop.x + 1,
        pop.y,
        truncate(&text, width as usize - 2),
        Style::default().fg(t.foreground).bg(t.pill),
    );
}

/// `?`: every key and every mouse gesture, over the window.
fn draw_keys(f: &mut Frame, app: &App, t: &Theme, area: Rect) -> Rect {
    // The person's own keys, from keys.json, each with what it does; the
    // window's fixed gestures after them. A filter narrows by key or action.
    let filter = app.help_filter.to_lowercase();
    let mut rows: Vec<(String, String)> = Vec::new();
    // The window's fixed gestures first, so they are always in view.
    const GESTURES: &[(&str, &str)] = &[
        ("click", "a space, agent or tab opens it; a pane takes keys"),
        ("drag", "over a pane: select text (copied on release)"),
        ("wheel", "the program's if it takes the mouse, else history"),
        ("⇧wheel", "always the history; middle click pastes"),
        ("right-click", "a pane's menu, or the program's if it takes the mouse"),
    ];
    for (key, what) in GESTURES {
        if filter.is_empty() || key.to_lowercase().contains(&filter) || what.to_lowercase().contains(&filter) {
            rows.push(((*key).to_string(), (*what).to_string()));
        }
    }
    // Then the person's own keys, from keys.json.
    for (key, action) in app.keys.bindings() {
        let what = match action.strip_prefix("send:") {
            Some(sent) => format!("type {sent}"),
            None => action.clone(),
        };
        if filter.is_empty() || key.to_lowercase().contains(&filter) || what.to_lowercase().contains(&filter) {
            rows.push((key, what));
        }
    }
    let width = 78.min(area.width.saturating_sub(4)).max(24);
    let height = (rows.len() as u16 + 5).min(area.height);
    let pop = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Keys ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    let mut lines = vec![Line::from("")];
    // The filter line.
    let shown = if filter.is_empty() { "type to filter…".to_string() } else { app.help_filter.clone() };
    let style = if filter.is_empty() { Style::default().fg(t.dim) } else { Style::default().fg(t.foreground) };
    lines.push(Line::from(Span::styled(format!(" {shown}"), style)));
    let room = inner.height.saturating_sub(4) as usize;
    for (key, what) in rows.iter().take(room) {
        lines.push(Line::from(vec![
            Span::styled(format!(" {key:<18}"), Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
            Span::styled(what.clone(), Style::default().fg(t.foreground)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(" type to filter · Esc closes ", Style::default().fg(t.dim))));
    f.render_widget(Paragraph::new(lines).style(Style::default().bg(t.surface)), inner);
    pop
}

/// A peeked terminal over the tab: its live screen on top, and a rounded
/// footer card at the bottom with its status and action buttons.
fn draw_peek(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let Some(address) = app.peek.as_ref().map(|p| p.address.clone()) else { return };
    if area.height < 3 || area.width < 12 {
        return;
    }
    // Clear the full column so tab bar buttons (Files/Diff) never bleed through.
    f.render_widget(Clear, area);
    f.render_widget(Block::default().style(Style::default().bg(t.canvas)), area);
    hits.push((Hit::Pane(String::new()), area));

    let framed = area.height >= 7 && area.width >= 20;
    let footer_h: u16 = if framed { 4 } else { 1 };
    let body = Rect { x: area.x, y: area.y, width: area.width, height: area.height.saturating_sub(footer_h) };
    draw_terminal(f, app, t, body, Some(&address), true);

    let term = app.model.terminals.get(&address);
    let name = term.map(|t| t.display().to_string()).unwrap_or_else(|| address.clone());
    let word = term.map(|t| t.attention()).unwrap_or("running");
    let (dot, dot_color) = match term.map(|t| t.attention()) {
        Some("working") => ("◐", t.working),
        Some("blocked") => ("◉", t.blocked),
        Some("done") => ("●", t.done),
        _ => ("▪", t.muted),
    };
    let has_pane = app.ws.pane_of(&address).is_some();
    let from = term.and_then(|t| t.parent.clone()).map(|p| format!(" · from {p}")).unwrap_or_default();

    let inner = if framed {
        let card = Rect {
            x: area.x + 1,
            y: area.bottom().saturating_sub(3),
            width: area.width.saturating_sub(2),
            height: 3,
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(t.input).bg(t.surface))
            .style(Style::default().bg(t.surface));
        let inner = block.inner(card);
        f.render_widget(block, card);
        inner
    } else {
        let bar = Rect { x: area.x, y: area.bottom().saturating_sub(1), width: area.width, height: 1 };
        f.buffer_mut().set_style(bar, Style::default().bg(t.surface));
        bar
    };
    if inner.width < 6 || inner.height == 0 {
        return;
    }

    let pointer_in = |r: Rect| app.hover.is_some_and(|(x, y)| r.contains((x, y).into()));
    let primary_label = match (has_pane, inner.width >= 48) {
        (true, true) => " ▷ Go to pane ",
        (true, false) => " ▷ Open ",
        (false, true) => " ▷ Keep as tab ",
        (false, false) => " ▷ Keep ",
    };
    let close_label = " × Close ";
    let right_edge = inner.right().saturating_sub(1);
    let prim_w = (primary_label.width() as u16).min(inner.width);
    let prim_rect = Rect { x: right_edge.saturating_sub(prim_w), y: inner.y, width: prim_w, height: 1 };
    let close_w = close_label.width() as u16;
    let close_rect = Rect { x: prim_rect.x.saturating_sub(close_w + 2), y: inner.y, width: close_w, height: 1 };
    let show_close = close_rect.x > inner.x + 8;

    let prim_style = if pointer_in(prim_rect) {
        Style::default().fg(t.accent_foreground).bg(t.accent).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.foreground).bg(t.pill).add_modifier(Modifier::BOLD)
    };
    f.buffer_mut().set_string(prim_rect.x, prim_rect.y, primary_label, prim_style);
    hits.push((if has_pane { Hit::PeekGo } else { Hit::PeekKeep }, prim_rect));

    if show_close {
        let close_style = if pointer_in(close_rect) {
            Style::default().fg(t.foreground).bg(t.hover)
        } else {
            Style::default().fg(t.muted).bg(t.surface)
        };
        f.buffer_mut().set_string(close_rect.x, close_rect.y, close_label, close_style);
        hits.push((Hit::PeekClose, close_rect));
    }

    let left_limit = if show_close { close_rect.x.saturating_sub(2) } else { prim_rect.x.saturating_sub(2) };
    let mut x = inner.x + 1;
    let mut put = |text: &str, style: Style| {
        if x >= left_limit {
            return;
        }
        let max_w = (left_limit - x) as usize;
        let clipped = truncate(text, max_w);
        f.buffer_mut().set_string(x, inner.y, &clipped, style.bg(t.surface));
        x = x.saturating_add(clipped.width() as u16);
    };
    put(&format!("{dot} "), Style::default().fg(dot_color));
    put("peek", Style::default().fg(t.muted));
    put(" · ", Style::default().fg(t.dim));
    put(&name, Style::default().fg(t.foreground));
    put(&format!(" · {word}"), Style::default().fg(dot_color));
    if !from.is_empty() {
        put(&from, Style::default().fg(t.dim));
    }
}

/// A folder with the home folder as `~`, as the app's headers show it.
fn tilde(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() {
        let home = home.trim_end_matches('/');
        if path == home {
            return "~".into();
        }
        if let Some(rest) = path.strip_prefix(home).and_then(|r| r.strip_prefix('/')) {
            return format!("~/{rest}");
        }
    }
    path.to_string()
}

/// The settings sheet: look, alerts and machines, in the window, with where
/// the files live. ←/→ switch sections; click or ↑↓ change look/alerts; Esc closes.
fn draw_settings(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Rect {
    let width = 66.min(area.width.saturating_sub(4)).max(30);
    let height = 16.min(area.height);
    let pop = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Settings ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    f.buffer_mut().set_style(inner, Style::default().bg(t.surface));

    // Row 1: clickable section tabs.
    let tab_y = inner.y + 1;
    if tab_y < inner.bottom() {
        let mut x = inner.x + 1;
        for (id, label) in [("look", "Look"), ("alerts", "Alerts"), ("machines", "Machines")] {
            let on = app.settings_section == id;
            let text = format!(" {label} ");
            let w = text.width() as u16;
            let style = if on {
                Style::default().fg(t.foreground).bg(t.selected).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.dim).bg(t.surface)
            };
            if x + w <= inner.right() {
                f.buffer_mut().set_string(x, tab_y, &text, style);
                hits.push((Hit::SettingsTab(id.into()), Rect { x, y: tab_y, width: w, height: 1 }));
            }
            x += w + 2;
        }
    }

    let files = app
        .config_home
        .clone()
        .or_else(crate::config::home)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "~/.config/herdr-tui".into());
    let mut y = inner.y + 3;
    let body_bottom = inner.bottom().saturating_sub(2);
    match app.settings_section.as_str() {
        "alerts" => {
            if y < body_bottom {
                let mark = if app.sounds { "[●]" } else { "[ ]" };
                let label = format!(" {mark} sounds (the terminal bell): {}", if app.sounds { "on" } else { "off" });
                let row = Rect { x: inner.x, y, width: inner.width, height: 1 };
                let hovered = app.hover.is_some_and(|(hx, hy)| row.contains((hx, hy).into()));
                let bg = if hovered { t.hover } else { t.surface };
                f.buffer_mut().set_style(row, Style::default().bg(bg));
                f.buffer_mut().set_string(
                    inner.x,
                    y,
                    truncate(&label, inner.width as usize),
                    Style::default().fg(t.foreground).bg(bg),
                );
                hits.push((Hit::SettingsSounds, row));
                y += 1;
            }
            if y < body_bottom {
                f.buffer_mut().set_string(
                    inner.x,
                    y,
                    "   an agent needing you or finishing rings it (Space/click)",
                    Style::default().fg(t.dim).bg(t.surface),
                );
                y += 1;
            }
            if y < body_bottom {
                f.buffer_mut().set_string(
                    inner.x,
                    y,
                    truncate(&format!("   set \"sounds\" in {files}/settings.json"), inner.width as usize),
                    Style::default().fg(t.dim).bg(t.surface),
                );
            }
        }
        "machines" => {
            let visible: Vec<_> = app.model.machines.values().filter(|m| !m.temporary).collect();
            if visible.is_empty() && y < body_bottom {
                f.buffer_mut().set_string(
                    inner.x,
                    y,
                    " no other machines; add one with + Add machine",
                    Style::default().fg(t.dim).bg(t.surface),
                );
                y += 1;
            }
            for machine in visible {
                if y >= body_bottom {
                    break;
                }
                let word = if machine.connected() { "connected".to_string() } else { machine.note().to_string() };
                let row = Rect { x: inner.x, y, width: inner.width, height: 1 };
                let fg = if machine.connected() { t.done } else { t.blocked };
                let text = format!(" ● {}   {word}", machine.name);
                f.buffer_mut().set_string(
                    inner.x,
                    y,
                    truncate(&text, inner.width as usize),
                    Style::default().fg(fg).bg(t.surface),
                );
                if !machine.connected() {
                    hits.push((Hit::MachineConnect(machine.name.clone()), row));
                }
                y += 1;
            }
            if y + 1 < body_bottom {
                y += 1;
                let add = " + Add machine ";
                let rect = Rect { x: inner.x + 1, y, width: add.width() as u16, height: 1 };
                f.buffer_mut().set_string(rect.x, y, add, Style::default().fg(t.foreground).bg(t.hover));
                hits.push((Hit::AddMachine, rect));
            }
        }
        _ => {
            if y < body_bottom {
                f.buffer_mut().set_string(inner.x + 1, y, "theme (click or ↑/↓)", Style::default().fg(t.dim).bg(t.surface));
                y += 1;
            }
            if y < body_bottom {
                let mut x = inner.x + 1;
                for (name, _) in crate::theme::THEMES {
                    let on = app.theme == *name;
                    let pill = format!(" {name} ");
                    let w = pill.width() as u16;
                    if x + w > inner.right() {
                        y += 1;
                        x = inner.x + 1;
                        if y >= body_bottom {
                            break;
                        }
                    }
                    let rect = Rect { x, y, width: w, height: 1 };
                    let hovered = app.hover.is_some_and(|(hx, hy)| rect.contains((hx, hy).into()));
                    let style = if on {
                        Style::default().fg(t.solid_foreground).bg(t.accent).add_modifier(Modifier::BOLD)
                    } else if hovered {
                        Style::default().fg(t.foreground).bg(t.hover)
                    } else {
                        Style::default().fg(t.foreground).bg(t.surface)
                    };
                    f.buffer_mut().set_string(x, y, &pill, style);
                    hits.push((Hit::SettingsTheme((*name).into()), rect));
                    x += w + 1;
                }
                y += 2;
            }
            if y < body_bottom {
                f.buffer_mut().set_string(
                    inner.x + 1,
                    y,
                    format!("sidebar: {}", if app.sidebar_open { "shown" } else { "hidden" }),
                    Style::default().fg(t.foreground).bg(t.surface),
                );
                y += 1;
            }
            if y < body_bottom {
                f.buffer_mut().set_string(
                    inner.x + 1,
                    y,
                    format!("agents list: {}", if app.agents_open { "shown" } else { "hidden" }),
                    Style::default().fg(t.foreground).bg(t.surface),
                );
                y += 1;
            }
            if y < body_bottom {
                f.buffer_mut().set_string(
                    inner.x + 1,
                    y,
                    truncate(&format!("settings.json, keys.json: {files}"), inner.width.saturating_sub(2) as usize),
                    Style::default().fg(t.dim).bg(t.surface),
                );
                y += 1;
            }
            if y < body_bottom {
                let btn = " Reload config (r) ";
                let rect = Rect { x: inner.x + 1, y, width: btn.width() as u16, height: 1 };
                let hovered = app.hover.is_some_and(|(hx, hy)| rect.contains((hx, hy).into()));
                f.buffer_mut().set_string(
                    rect.x,
                    y,
                    btn,
                    Style::default().fg(t.foreground).bg(if hovered { t.selected } else { t.hover }),
                );
                hits.push((Hit::SettingsReload, rect));
            }
        }
    }
    if inner.bottom() > inner.y + 1 {
        let hint = match app.settings_section.as_str() {
            "alerts" => " ←/→ section · Space toggle sounds · r reload · Esc close ",
            "machines" => " ←/→ section · r reload config · Esc close ",
            _ => " ←/→ section · ↑/↓ theme · r reload config · Esc close ",
        };
        f.buffer_mut().set_string(
            inner.x,
            inner.bottom() - 1,
            truncate(hint, inner.width as usize),
            Style::default().fg(t.dim).bg(t.surface),
        );
    }
    pop
}

/// The axis a split goes along, for the header's label.
#[allow(dead_code)]
fn axis_label(axis: Axis) -> &'static str {
    match axis {
        Axis::Row => "right",
        Axis::Column => "down",
    }
}

/// The kinds of ask, for the dialog title when a command needs arguments.
#[allow(dead_code)]
fn ask_label(ask: &Ask) -> &'static str {
    match ask {
        Ask::NewSpace(_) => "space",
        Ask::NewTab => "tab",
        Ask::Split(_) => "split",
        Ask::Machine => "machine",
        Ask::Rename(_) => "rename",
        Ask::WorktreeNew { .. } => "worktree",
        Ask::Commit { .. } => "commit",
        Ask::TerminalOpen => "terminal",
        Ask::Command(_) => "command",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_wraps_at_spaces_and_between_wide_characters() {
        assert_eq!(wrap("hello world", 5), ["hello", "world"]);
        assert_eq!(wrap("abcdef", 3), ["abc", "def"]);
        assert_eq!(wrap("中文字", 4), ["中文", "字"]);
        assert_eq!(wrap("", 5), [""]);
    }

    #[test]
    fn the_home_folder_reads_as_a_tilde() {
        // SAFETY: this test reads the process's own HOME; other tests don't set it.
        let home = std::env::var("HOME").unwrap_or_default();
        if home.is_empty() {
            return;
        }
        assert_eq!(tilde(&home), "~");
        assert_eq!(tilde(&format!("{home}/src/app")), "~/src/app");
        assert_eq!(tilde("/etc"), "/etc", "a folder outside home is unchanged");
    }

    #[test]
    fn truncation_counts_display_width_not_chars() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello", 4), "hel…");
        assert_eq!(truncate("中文", 3), "中…");
    }

    #[test]
    fn chat_render_labels_the_speaker_once_per_run_and_stamps_the_time() {
        let t = theme::GRAPHITE;
        let blocks = vec![
            ChatBlock::User("go".into()),
            ChatBlock::Agent("done".into()),
            ChatBlock::Agent("and clean".into()),
            ChatBlock::Time("12:00".into()),
        ];
        let (lines, _) = render_chat_blocks(&blocks, 40, "codex", &t);
        let text = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("You"), "a person's run is labelled: {text}");
        assert!(text.contains("codex"), "the agent's run is labelled once: {text}");
        assert!(text.contains("12:00"), "a turn's end is stamped: {text}");
        // The agent label appears once for two consecutive agent blocks.
        assert_eq!(text.matches("codex").count(), 1, "one label per run: {text}");
    }

    #[test]
    fn chat_render_passes_the_open_terminal_button_row() {
        let t = theme::GRAPHITE;
        let blocks = vec![ChatBlock::Prompt("Approve tool call?\n[a] allow  [d] deny".into())];
        let (lines, button) = render_chat_blocks(&blocks, 40, "codex", &t);
        assert!(button.is_some(), "a pending prompt yields a button row");
        let btn = button.unwrap();
        assert!(btn < lines.len(), "the button row is inside the lines: {btn} >= {}", lines.len());
        let text = lines[btn].spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        assert!(text.contains("Open Terminal"), "the button text is on its row: {text}");
    }

    /// Every cell the window owns is painted: none is left with a `Reset`
    /// background, which the outer terminal would draw as whatever it held
    /// before the window opened (the previous program's screen showing through).
    #[test]
    fn the_window_paints_every_cell_it_owns() {
        for (w, h) in [(120, 40), (120, 24)] {
            let mut app = App::new();
            // A pane in the open space, so the terminal path draws too.
            let tab = crate::workspace::Tab::new("t1", "", crate::layout::Pane {
                id: "p1".into(),
                terminal: "t1".into(),
                size: Default::default(),
                name: String::new(),
            });
            let space = crate::workspace::Space::new("s1", "one", "/repo", None, tab);
            app.ws.add_space(space);
            let backend = ratatui::backend::TestBackend::new(w, h);
            let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
            terminal.draw(|f| draw(f, &mut app)).expect("draws");
            let buffer = terminal.backend().buffer();
            let area = buffer.area;
            let mut reset = Vec::new();
            for y in area.top()..area.bottom() {
                for x in area.left()..area.right() {
                    if buffer[(x, y)].bg == Color::Reset {
                        reset.push((x, y));
                    }
                }
            }
            assert!(reset.is_empty(), "unpainted cells at {w}x{h}: {reset:?}");
        }
    }
}
