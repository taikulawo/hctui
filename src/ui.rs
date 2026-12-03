//! Drawing, laid out as the app's window is: a sidebar of spaces and agents,
//! a tab bar, panes framed with a header, and the status line. Nothing here
//! talks to the core.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use crate::app::{App, Ask, Focus, Hit, Menu};
use crate::layout::{Axis, Node};
use crate::model::Terminal;
use crate::theme::{self, CHIPS, Theme};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    app.window_width = area.width;
    let t = app.theme_obj();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);
    let sidebar = app.sidebar_rendered_width();
    let divider = u16::from(app.sidebar_open);
    let panel = if matches!(app.panel, crate::app::Panel::None) { 0 } else { 40.min(rows[0].width / 2) };
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(sidebar),
            Constraint::Length(divider),
            Constraint::Min(20),
            Constraint::Length(panel),
        ])
        .split(rows[0]);
    let mut hits = Vec::new();
    let agents_list = app.agents_list();
    app.spaces_rect = None;
    app.agents_rect = None;
    if app.sidebar_open {
        draw_sidebar(f, app, &agents_list, &t, cols[0], &mut hits);
        draw_sidebar_divider(f, app, &t, cols[1], &mut hits);
    }
    let sidebar_hits_len = hits.len();
    draw_main(f, app, &t, cols[2], &mut hits);
    if panel > 0 {
        draw_panel(f, app, &t, cols[3], &mut hits);
    }
    if app.peek.is_some() {
        draw_peek(f, app, &t, cols[2], &mut hits);
    } else {
        draw_context_preview(f, app, &agents_list, &hits[..sidebar_hits_len], &t, rows[0], cols[2]);
    }
    draw_status(f, app, &t, rows[1], &mut hits);
    // Overlays sit on top and take every click.
    app.overlay_rect = None;
    if app.help {
        hits.clear();
        app.overlay_rect = Some(draw_keys(f, app, &t, area));
    } else if app.upload_open {
        hits.clear();
        app.overlay_rect = Some(draw_upload(f, app, &t, area, &mut hits));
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

/// Paints a rounded frame around `area` in `fg` over `bg`, as the app's pane
/// card has one, and fills the inside with `bg` so the card reads as its own
/// surface lifted off the canvas.
fn draw_card(f: &mut Frame, area: Rect, fg: Color, bg: Color) {
    if area.width < 2 || area.height < 2 {
        return;
    }
    let buf = f.buffer_mut();
    let right = area.right() - 1;
    let bottom = area.bottom() - 1;
    let edge = Style::default().fg(fg).bg(bg);
    for y in area.y..=bottom {
        buf[(area.x, y)].set_symbol(if y == area.y { "╭" } else if y == bottom { "╰" } else { "│" });
        buf[(area.x, y)].set_style(edge);
        buf[(right, y)].set_symbol(if y == area.y { "╮" } else if y == bottom { "╯" } else { "│" });
        buf[(right, y)].set_style(edge);
    }
    for x in area.x + 1..right {
        buf[(x, area.y)].set_symbol("─");
        buf[(x, area.y)].set_style(edge);
        buf[(x, bottom)].set_symbol("─");
        buf[(x, bottom)].set_style(edge);
    }
    buf.set_style(
        Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) },
        Style::default().bg(bg),
    );
}

/// Paints a 1-row thin horizontal rule `─` in `fg` over `bg`.
fn draw_hline(f: &mut Frame, x: u16, y: u16, width: u16, fg: Color, bg: Color) {
    let style = Style::default().fg(fg).bg(bg);
    let buf = f.buffer_mut();
    for col in x..x.saturating_add(width) {
        let cell = &mut buf[(col, y)];
        cell.set_symbol("─");
        cell.set_style(style);
    }
}

/// Paints a subtle 1-column scrollbar thumb along `area.right() - 1` when
/// `total > area.height`. Leaves every other cell untouched.
fn draw_sidebar_scrollbar(buf: &mut Buffer, area: Rect, total: u16, scroll: u16, t: &Theme) {
    if area.width < 4 || area.height == 0 || total <= area.height {
        return;
    }
    let track = area.height;
    let thumb = ((track as u32 * track as u32) / total as u32).max(1).min(track as u32) as u16;
    let max_scroll = total.saturating_sub(track).max(1);
    let offset = scroll.min(max_scroll);
    let top = area.y + (((track - thumb) as u32 * offset as u32) / max_scroll as u32) as u16;
    let col = area.right().saturating_sub(1);
    for y in area.y..area.bottom() {
        if y >= top && y < top + thumb {
            let cell = &mut buf[(col, y)];
            cell.set_symbol("▐");
            cell.set_style(Style::default().fg(t.input).bg(cell.bg));
        }
    }
}

/// Minimal scroll adjustment keeping `[target_start, target_start + target_len)`
/// inside `[scroll, scroll + visible)`.
fn follow_range(current: u16, target_start: u16, target_len: u16, visible: u16, max_scroll: u16) -> u16 {
    let mut scroll = current.min(max_scroll);
    if target_start < scroll {
        scroll = target_start;
    } else if target_start.saturating_add(target_len) > scroll.saturating_add(visible) {
        scroll = target_start.saturating_add(target_len).saturating_sub(visible).min(target_start);
    }
    scroll.min(max_scroll)
}

/// The sidebar: a title band, then two stacked sections — spaces (with each
/// space's active working agents and terminals nested directly underneath) and
/// the agents panel (Pinned, Needs you, Done, Recently, Working, Idle) under a
/// hairline divider.
fn draw_sidebar(
    f: &mut Frame,
    app: &mut App,
    agents_list: &crate::agents::List,
    t: &Theme,
    area: Rect,
    hits: &mut Vec<(Hit, Rect)>,
) {
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
    if area.width < 8 || area.height < 4 {
        return;
    }
    // The title band, as the app's brand row: the wordmark in semibold, the
    // agent count at the band's right. It starts one row down, as the app
    // leaves before its wordmark, so the brand is not crowded by the window's
    // top edge.
    let mut y = area.y + 1;
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    f.buffer_mut().set_style(row, Style::default().bg(t.chrome));
    f.buffer_mut().set_string(
        area.x + 1,
        y,
        "▤ Herdr",
        Style::default().fg(t.foreground).bg(t.chrome).add_modifier(Modifier::BOLD),
    );
    // How many agents there are, and how many need you, at the band's right.
    let agents = agents_list.order.len();
    let (_, needs) = app.model.agent_counts(&app.ws);
    let plural = if agents == 1 { "agent" } else { "agents" };
    let full = if needs > 0 { format!("{agents} {plural} · {needs} need you") } else { format!("{agents} {plural}") };
    let compact = if needs > 0 { format!("{agents} · {needs}!") } else { format!("{agents}") };
    let count = if area.right().saturating_sub(full.width() as u16 + 1) > area.x + 10 {
        full
    } else {
        compact
    };
    let at = area.right().saturating_sub(count.width() as u16 + 1);
    if at > area.x + 9 {
        f.buffer_mut().set_string(
            at,
            y,
            &count,
            Style::default().fg(if needs > 0 { t.blocked } else { t.dim }).bg(t.chrome),
        );
    }
    y += 1;
    // A hairline under the band, then the section's title, as the app labels
    // "Spaces" over its machine groups.
    if y < area.bottom() {
        draw_hline(f, area.x, y, area.width, t.border, t.chrome);
        y += 1;
    }
    if y < area.bottom() {
        f.buffer_mut().set_string(
            area.x + 1,
            y,
            "Spaces",
            Style::default().fg(t.dim).bg(t.chrome).add_modifier(Modifier::BOLD),
        );
        y += 1;
    }
    let visible = area.bottom().saturating_sub(y);
    if visible == 0 {
        return;
    }
    // The sidebar is two stacked sections: the machines/spaces (with active
    // working agents/terminals nested beneath each space) on top, and the
    // agents panel (Done / Recently / Idle) below. Each section shrinks to fit
    // its content so neither wastes blank rows when the other needs room.
    let spaces_needed = spaces_rows(app, agents_list);
    // A blank row, the title, then the rows.
    let agents_needed = 3u16.saturating_add(agents_list.lines.len().max(1) as u16);
    let (spaces_h, agents_h) = sidebar_split(visible, spaces_needed, agents_needed, app.agents_open);
    let spaces_area = Rect { x: area.x, y, width: area.width, height: spaces_h };
    let divider_y = y + spaces_h;
    let agents_area = Rect {
        x: area.x,
        y: divider_y + u16::from(agents_h > 0),
        width: area.width,
        height: agents_h.saturating_sub(1),
    };
    app.spaces_rect = (spaces_area.height > 0).then_some(spaces_area);
    app.agents_rect = (app.agents_open && agents_area.height > 0).then_some(agents_area);
    draw_spaces(f, app, agents_list, t, spaces_area, hits);
    if agents_h > 0 && divider_y < area.bottom() {
        draw_hline(f, area.x, divider_y, area.width, t.border, t.chrome);
    }
    if app.agents_open && agents_area.height > 0 {
        draw_agents_panel(f, app, agents_list, t, agents_area, hits);
    } else if !app.agents_open {
        app.agents_rows.clear();
    }
}

/// Splits the sidebar body between the machines/spaces section and the agents
/// section (including its top hairline divider). Either section can grow past
/// half when the other needs less; when both overflow, spaces keep ~60% and
/// agents keep ~40%. When the agents panel is hidden, spaces use the whole height.
fn sidebar_split(visible: u16, spaces_needed: u16, agents_needed: u16, agents_open: bool) -> (u16, u16) {
    if visible == 0 {
        return (0, 0);
    }
    if !agents_open {
        return (visible, 0);
    }
    if visible < 6 {
        let spaces = spaces_needed.clamp(1, visible.div_ceil(2));
        return (spaces, visible.saturating_sub(spaces));
    }
    let agents_floor = (((visible as f32) * 0.4).round() as u16).clamp(3, visible.saturating_sub(3));
    let min_agents = agents_needed.min(agents_floor).max(3).min(visible.saturating_sub(3));
    let max_spaces = visible.saturating_sub(min_agents);
    let spaces = spaces_needed.clamp(1, max_spaces);
    (spaces, visible.saturating_sub(spaces))
}

/// The draggable vertical hairline between the sidebar and the main area.
/// Lights up in the accent color while hovered or dragged so it reads as a
/// resize handle.
fn draw_sidebar_divider(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let overlay = app.help
        || app.settings_open
        || app.upload_open
        || app.prompt.is_some()
        || app.confirm.is_some()
        || app.palette.is_some()
        || app.new_menu.is_some()
        || app.menu.is_some();
    let active = app.sidebar_drag || (!overlay && app.hover.is_some_and(|(hx, hy)| area.contains((hx, hy).into())));
    // At rest the edge is a hairline; grabbed, it lights up as a resize handle.
    let (glyph, style) = if active {
        ("┃", Style::default().fg(t.accent).bg(t.chrome))
    } else {
        ("│", Style::default().fg(t.border).bg(t.chrome))
    };
    let buf = f.buffer_mut();
    for y in area.y..area.bottom() {
        let cell = &mut buf[(area.x, y)];
        cell.set_symbol(glyph);
        cell.set_style(style);
    }
    hits.push((Hit::SidebarDivider, area));
}

/// The spaces section: one block per machine, its spaces as rows, with each
/// space's active working/blocked agents and running terminals nested directly
/// underneath.
fn draw_spaces(
    f: &mut Frame,
    app: &mut App,
    list: &crate::agents::List,
    t: &Theme,
    area: Rect,
    hits: &mut Vec<(Hit, Rect)>,
) {
    let visible = area.height;
    if visible == 0 {
        return;
    }
    let total = spaces_rows(app, list);
    let scroll = follow_spaces_scroll(app, list, visible, total);
    app.sidebar_scroll = scroll;
    let height = total.max(visible);
    // The list is drawn into its own buffer and the visible rows are copied
    // into the window. The buffer starts on the sidebar's floor, so a row the
    // list never fills (short content, a scroll gap) is copied as the floor,
    // not as an empty cell — an empty cell has a Reset background, and the
    // terminal would show whatever it held before the window drew over it.
    let mut buffer = Buffer::empty(Rect { x: area.x, y: 0, width: area.width, height });
    buffer.set_style(buffer.area, Style::default().bg(t.chrome));
    let band = buffer.area;
    let mut local: Vec<(Hit, Rect)> = Vec::new();
    let mut nav_rows: Vec<Hit> = Vec::new();
    let now = crate::app::now_ms();
    let hover_local = app.hover.and_then(|(hx, hy)| {
        (hx >= area.x && hx < area.right() && hy >= area.y && hy < area.bottom())
            .then(|| (hx, scroll + (hy - area.y)))
    });
    let mut y = 0u16;
    // One block per machine, this computer first, then each machine by name.
    // The app always names the computer a space is on, even when there is one.
    for machine in machine_order(app) {
        if y >= band.bottom() {
            break;
        }
        let folded = app.folded.contains(machine.as_deref().unwrap_or(""));
        y = draw_machine(&mut buffer, app, t, band, y, machine.as_deref(), folded, hover_local, &mut local);
        nav_rows.push(Hit::MachineHeader(machine.clone()));
        if folded {
            continue;
        }
        // A machine that needs a login says how, under its header.
        let needs_login = machine
            .as_deref()
            .is_some_and(|name| app.model.machines.get(name).is_some_and(|m| m.state == "needs_login"));
        if let Some(name) = machine.as_deref()
            && needs_login
        {
            y = draw_login_hint(&mut buffer, app, t, band, y, name, &mut local);
        }
        let spaces: Vec<usize> =
            app.ws.spaces.iter().enumerate().filter(|(_, s)| s.machine == machine).map(|(i, _)| i).collect();
        if spaces.is_empty() {
            if !needs_login && y < band.bottom() {
                let hit = Hit::NewSpaceOn(machine.clone());
                let row = Rect { x: band.x, y, width: band.width, height: 1 };
                let picked = app.focus == Focus::Sidebar && app.sidebar_cursor.as_ref() == Some(&hit);
                let hovered = hover_local.is_some_and(|(_, hy)| hy == y);
                let bg = if picked {
                    t.selected
                } else if hovered {
                    t.hover
                } else {
                    t.chrome
                };
                if bg != t.chrome {
                    buffer.set_style(row, Style::default().bg(bg));
                }
                local.push((hit.clone(), row));
                nav_rows.push(hit);
                let fg = if picked || hovered { t.foreground } else { t.dim };
                // Indented to the column a space's name starts in (its chip sits
                // at `+1`), so the row reads as belonging to this machine, not
                // as an app-wide one.
                buffer.set_string(
                    band.x + 3,
                    y,
                    truncate("+ New space there", band.width.saturating_sub(4) as usize),
                    Style::default().fg(fg).bg(bg),
                );
                y += 1;
            }
            continue;
        }
        for i in spaces {
            if y >= band.bottom() {
                break;
            }
            y = draw_space(
                &mut buffer,
                app,
                list,
                t,
                band,
                y,
                i,
                now,
                hover_local,
                &mut local,
                &mut nav_rows,
            );
        }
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
    draw_sidebar_scrollbar(f.buffer_mut(), area, total, scroll, t);
    let top = area.bottom() - visible;
    for (hit, rect) in local {
        if rect.height > 0 && rect.y >= scroll && rect.y - scroll < visible {
            hits.push((
                hit,
                Rect { x: rect.x, y: top + (rect.y - scroll), width: rect.width, height: rect.height },
            ));
        }
    }
    app.sidebar_rows = nav_rows;
}

/// The agents panel: Pinned, Needs you, Done, Recently, Working and Idle agents,
/// grouped by priority or by space, with smooth scrolling when the list
/// overflows its section.
fn draw_agents_panel(
    f: &mut Frame,
    app: &mut App,
    list: &crate::agents::List,
    t: &Theme,
    area: Rect,
    hits: &mut Vec<(Hit, Rect)>,
) {
    if area.width < 8 {
        return;
    }
    // The panel's floor, so rows it never reaches are painted rather than
    // left as the previous frame's cell (a Reset cell shows the terminal's
    // earlier content through the window).
    f.buffer_mut().set_style(area, Style::default().bg(t.chrome));
    // The header: the word "Agents" and a sort button saying how it is sorted.
    // A blank row under the section divider, as the app leaves before a
    // section's title.
    let header_y = area.y + 1;
    let sort = app.agents_sort.name();
    let header = Rect { x: area.x, y: header_y, width: area.width, height: 1 };
    f.buffer_mut().set_style(header, Style::default().bg(t.chrome));
    f.buffer_mut().set_string(
        area.x + 1,
        header_y,
        "Agents",
        Style::default().fg(t.dim).bg(t.chrome).add_modifier(Modifier::BOLD),
    );
    let full_label = format!("⇅ {sort} ");
    let compact_label = match app.agents_sort {
        crate::agents::Sort::Priority => "⇅ Prio ".to_string(),
        crate::agents::Sort::Grouped => "⇅ Space ".to_string(),
    };
    let label = if area.right().saturating_sub(full_label.width() as u16 + 1) > area.x + 8 {
        full_label
    } else {
        compact_label
    };
    let at = area.right().saturating_sub(label.width() as u16 + 1);
    if at > area.x + 8 {
        f.buffer_mut().set_string(at, header_y, &label, Style::default().fg(t.dim).bg(t.chrome));
        hits.push((Hit::AgentsSort, Rect { x: at, y: header_y, width: label.width() as u16, height: 1 }));
    }
    let body = Rect {
        x: area.x,
        y: header_y.saturating_add(1),
        width: area.width,
        height: area.bottom().saturating_sub(header_y.saturating_add(1)),
    };
    app.recent_expiry_ms = list.next_recent_expiry_ms;
    if list.order.is_empty() {
        if body.height > 0 {
            f.buffer_mut().set_string(
                body.x + 1,
                body.y,
                truncate("no agent status yet", body.width.saturating_sub(2) as usize),
                Style::default().fg(t.dim).bg(t.chrome),
            );
        }
        app.agents_rows.clear();
        app.agents_scroll = 0;
        return;
    }

    let all_rows: Vec<Hit> = list
        .lines
        .iter()
        .map(|line| match line {
            crate::agents::Line::Header { key, .. } => Hit::FoldGroup(key.clone()),
            crate::agents::Line::Agent { address, depth, .. } => {
                if *depth > 0 { Hit::SubRow(address.clone()) } else { Hit::AgentRow(address.clone()) }
            }
        })
        .collect();
    let total = list.lines.len() as u16;
    let visible = body.height;
    let max_scroll = total.saturating_sub(visible);
    let scroll = if app.agents_scroll_follow && app.focus == Focus::Agents {
        if let Some(idx) = app.sidebar_cursor.as_ref().and_then(|c| all_rows.iter().position(|r| r == c)) {
            follow_range(app.agents_scroll, idx as u16, 1, visible, max_scroll)
        } else {
            app.agents_scroll.min(max_scroll)
        }
    } else {
        app.agents_scroll.min(max_scroll)
    };
    app.agents_scroll = scroll;
    app.agents_rows = all_rows;

    let now = crate::app::now_ms();
    let focused_addr = app.focused_address();
    let right_edge = area.right().saturating_sub(1);
    for (offset, line) in list.lines.iter().skip(scroll as usize).take(visible as usize).enumerate() {
        let y = body.y + offset as u16;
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
                    Some("recent") => t.muted,
                    _ => t.dim,
                };
                let chevron = if *folded { "▸" } else { "▾" };
                let count = count.to_string();
                let at = right_edge.saturating_sub(count.width() as u16);
                let label_room = at.saturating_sub(area.x + 4) as usize;
                f.buffer_mut().set_string(area.x + 1, y, chevron, Style::default().fg(color).bg(bg));
                f.buffer_mut().set_string(
                    area.x + 3,
                    y,
                    truncate(label, label_room),
                    Style::default().fg(t.muted).bg(bg),
                );
                if at > area.x + 3 {
                    f.buffer_mut().set_string(at, y, &count, Style::default().fg(t.dim).bg(bg));
                }
                // Clicking anywhere on the group header folds or unfolds it.
                hits.push((Hit::FoldGroup(key.clone()), row));
            }
            crate::agents::Line::Agent {
                address,
                label,
                depth,
                last,
                recent,
                descendants,
                descendant_priority,
                space_label,
                ..
            } => {
                let Some(agent) = app.model.terminals.get(address) else { continue };
                let row = Rect { x: area.x, y, width: area.width, height: 1 };
                let shown = focused_addr.as_deref() == Some(address.as_str());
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
                if *depth > 0 && indent.saturating_sub(2) < right_edge {
                    f.buffer_mut().set_string(
                        indent.saturating_sub(2),
                        y,
                        if *last { "└" } else { "├" },
                        Style::default().fg(t.dim).bg(bg),
                    );
                }
                let show_dismiss = *recent && *depth == 0 && area.width > 12;
                let right_extra: u16 = if show_dismiss { 2 } else { 0 };
                let age = agent.since(now);
                let age_w = age.width() as u16;
                let age_x = right_edge.saturating_sub(age_w + right_extra);
                let status_x = age_x.saturating_sub(2);
                let mut left_of_right = status_x;

                let show_pin = app.agents_hover.as_deref() == Some(address.as_str()) && area.width > 14;
                let pin_x = if show_pin {
                    let px = left_of_right.saturating_sub(2);
                    left_of_right = px;
                    Some(px)
                } else {
                    None
                };

                let fold_info = if *descendants > 0 && *depth == 0 {
                    let folded = app.folded_agents.contains(address);
                    let mark = if folded { format!("▸{descendants}") } else { "▾".to_string() };
                    let color = if folded {
                        match *descendant_priority {
                            4 => t.blocked,
                            2 => t.working,
                            _ => t.dim,
                        }
                    } else {
                        t.dim
                    };
                    let mw = mark.width() as u16;
                    let fx = left_of_right.saturating_sub(mw + 1);
                    if fx > indent + 2 {
                        left_of_right = fx;
                        Some((fx, mark, color))
                    } else {
                        None
                    }
                } else {
                    None
                };

                let glyph_at = indent;
                if glyph_at < left_of_right {
                    f.buffer_mut().set_string(
                        glyph_at,
                        y,
                        agent_glyph(agent),
                        Style::default().fg(program_color(agent)).bg(bg),
                    );
                }
                let name_at = glyph_at + 2;
                let mut tail = space_label.clone().unwrap_or_default();
                if let Some(machine) = crate::model::machine_of(address) {
                    tail = if tail.is_empty() { machine.to_string() } else { format!("{tail} · {machine}") };
                }
                let total_room = left_of_right.saturating_sub(name_at + 1) as usize;
                let name_cap = if !tail.is_empty() && total_room > 10 {
                    let tail_need = (tail.width() + 1).min(total_room / 3 + 2);
                    total_room.saturating_sub(tail_need).max(6)
                } else {
                    total_room
                };
                let name = truncate(label, name_cap);
                if !name.is_empty() && name_at < left_of_right {
                    f.buffer_mut().set_string(name_at, y, &name, Style::default().fg(t.foreground).bg(bg));
                }
                // The space it lives in, and a remote agent's machine, after
                // the name where there is room, as the app's rows show them.
                if !tail.is_empty() {
                    let at = name_at + name.width() as u16 + 1;
                    let room = left_of_right.saturating_sub(at + 1) as usize;
                    if room > 2 {
                        f.buffer_mut().set_string(at, y, truncate(&tail, room), Style::default().fg(t.dim).bg(bg));
                    }
                }
                if status_x > area.x + 2 {
                    f.buffer_mut().set_string(
                        status_x,
                        y,
                        status_glyph(agent),
                        Style::default().fg(word_color(agent, t)).bg(bg),
                    );
                }
                if age_x > area.x + 3 {
                    f.buffer_mut().set_string(age_x, y, &age, Style::default().fg(t.dim).bg(bg));
                }
                hits.push((hit, row));
                if let Some((fx, mark, color)) = fold_info {
                    let mw = mark.width() as u16;
                    f.buffer_mut().set_string(fx, y, &mark, Style::default().fg(color).bg(bg));
                    hits.push((Hit::FoldAgent(address.clone()), Rect { x: fx, y, width: mw, height: 1 }));
                }
                if let Some(px) = pin_x
                    && px > indent + 1
                {
                    let pin = if agent.pinned() { "⊝" } else { "⊕" };
                    f.buffer_mut().set_string(px, y, pin, Style::default().fg(t.accent).bg(bg));
                    hits.push((Hit::PinAgent(address.clone()), Rect { x: px, y, width: 1, height: 1 }));
                }
                if show_dismiss {
                    let close_rect = Rect { x: right_edge.saturating_sub(1), y, width: 1, height: 1 };
                    let close_hovered = app.hover.is_some_and(|(hx, hy)| close_rect.contains((hx, hy).into()));
                    let close_fg = if close_hovered { t.foreground } else { t.dim };
                    f.buffer_mut().set_string(close_rect.x, y, "×", Style::default().fg(close_fg).bg(bg));
                    hits.push((Hit::DismissRecent(address.clone()), close_rect));
                }
            }
        }
    }
    draw_sidebar_scrollbar(f.buffer_mut(), body, total, scroll, t);
}

/// The window row a visible list row lands on.
fn y_row(area: Rect, visible: u16, dy: u16) -> u16 {
    area.bottom() - visible + dy
}

/// How many rows a space takes: its own row plus any visible nested working
/// tabs under it.
fn space_lines(list: &crate::agents::List, space: &crate::workspace::Space) -> u16 {
    let nested = list.space_active.get(&space.id).map_or(0, |a| a.tabs.len() as u16);
    1u16.saturating_add(nested)
}

/// How many rows the machines/spaces section takes when every row fits without
/// scrolling (machine headers, login hints, spaces + their nested working tabs,
/// and `+ New space there` on empty machines).
fn spaces_rows(app: &App, list: &crate::agents::List) -> u16 {
    let mut rows = 0u16;
    for machine in machine_order(app) {
        let folded = app.folded.contains(machine.as_deref().unwrap_or(""));
        rows = rows.saturating_add(1);
        if folded {
            continue;
        }
        let needs_login = machine
            .as_deref()
            .is_some_and(|name| app.model.machines.get(name).is_some_and(|m| m.state == "needs_login"));
        if needs_login {
            rows = rows.saturating_add(1);
        }
        let mut any = false;
        for space in app.ws.spaces.iter().filter(|s| s.machine == machine) {
            any = true;
            rows = rows.saturating_add(space_lines(list, space));
        }
        if !any && !needs_login {
            rows = rows.saturating_add(1);
        }
    }
    rows
}

/// The scroll (in rows) for the spaces section: follows the keyboard cursor
/// while focused in the sidebar, otherwise keeps the active space (and its
/// active working tab when nested underneath) in view, unless the user
/// manually scrolled with the mouse wheel.
fn follow_spaces_scroll(app: &App, list: &crate::agents::List, visible: u16, total: u16) -> u16 {
    let max_scroll = total.saturating_sub(visible);
    if !app.sidebar_scroll_follow {
        return app.sidebar_scroll.min(max_scroll);
    }
    let mut row = 0u16;
    let mut cursor_row: Option<u16> = None;
    let mut active_space: Option<(u16, u16)> = None;
    let mut active_tab_row: Option<u16> = None;

    for machine in machine_order(app) {
        let folded = app.folded.contains(machine.as_deref().unwrap_or(""));
        if app.focus == Focus::Sidebar
            && app.sidebar_cursor.as_ref() == Some(&Hit::MachineHeader(machine.clone()))
        {
            cursor_row = Some(row);
        }
        row = row.saturating_add(1);
        if folded {
            continue;
        }
        let needs_login = machine
            .as_deref()
            .is_some_and(|name| app.model.machines.get(name).is_some_and(|m| m.state == "needs_login"));
        if needs_login {
            row = row.saturating_add(1);
        }
        let mut any = false;
        for space in app.ws.spaces.iter().filter(|s| s.machine == machine) {
            any = true;
            let is_active = app.ws.active.as_deref() == Some(space.id.as_str());
            let lines = space_lines(list, space);
            if app.focus == Focus::Sidebar
                && app.sidebar_cursor.as_ref().is_some_and(|h| *h == Hit::Space(space.id.clone()))
            {
                cursor_row = Some(row);
            }
            if is_active {
                active_space = Some((row, lines));
            }
            let mut item_y = row.saturating_add(1);
            if let Some(act) = list.space_active.get(&space.id) {
                for tab in &act.tabs {
                    let hit = Hit::SpaceTab(tab.tab_id.clone());
                    if app.focus == Focus::Sidebar && app.sidebar_cursor.as_ref() == Some(&hit) {
                        cursor_row = Some(item_y);
                    }
                    if is_active && space.active.as_deref() == Some(tab.tab_id.as_str()) {
                        active_tab_row = Some(item_y);
                    }
                    item_y = item_y.saturating_add(1);
                }
            }
            row = row.saturating_add(lines);
        }
        if !any && !needs_login {
            if app.focus == Focus::Sidebar && app.sidebar_cursor.as_ref() == Some(&Hit::NewSpaceOn(machine.clone())) {
                cursor_row = Some(row);
            }
            row = row.saturating_add(1);
        }
    }

    let target = if app.focus == Focus::Sidebar {
        cursor_row.map(|r| (r, 1))
    } else if let Some((sp_start, sp_len)) = active_space {
        if let Some(tab_y) = active_tab_row {
            let span = tab_y.saturating_sub(sp_start).saturating_add(1);
            if span <= visible {
                Some((sp_start, span))
            } else {
                Some((tab_y, 1))
            }
        } else {
            Some((sp_start, sp_len))
        }
    } else {
        None
    };

    match target {
        Some((start, len)) => follow_range(app.sidebar_scroll, start, len, visible, max_scroll),
        None => app.sidebar_scroll.min(max_scroll),
    }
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
    hover_local: Option<(u16, u16)>,
    hits: &mut Vec<(Hit, Rect)>,
) -> u16 {
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    let picked = app.focus == Focus::Sidebar
        && app.sidebar_cursor.as_ref() == Some(&Hit::MachineHeader(machine.map(Into::into)));
    // The machine header is a band one step above the sidebar, as the app's
    // grouped headers are: the group reads as its own plane without a line.
    let row_bg = if picked { t.selected } else { t.hover };
    f.set_style(row, Style::default().bg(row_bg));
    // Register the whole-row fold hit first so inline controls (`+`, `↻`, `⚠`)
    // pushed after it win reverse hit-testing in `App::at_ref`.
    hits.push((Hit::MachineHeader(machine.map(Into::into)), row));

    let name_room = (area.width as usize).saturating_sub(6);
    let (icon, name) = match machine {
        None => ("▤", truncate("This computer", name_room)),
        Some(name) => ("⛁", truncate(name, (area.width as usize).saturating_sub(16).max(8).min(name_room))),
    };
    f.set_string(area.x + 1, y, icon, Style::default().fg(t.dim).bg(row_bg));
    f.set_string(area.x + 3, y, &name, Style::default().fg(t.muted).bg(row_bg));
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
    if x < area.right() {
        f.set_string(x, y, "●", Style::default().fg(dot).bg(row_bg));
    }
    let mut end = x + 2;
    if !note.is_empty() && (x + 2 + note.len() as u16) < area.right().saturating_sub(12) {
        f.set_string(x + 2, y, note, Style::default().fg(t.dim).bg(row_bg));
        end = x + 2 + note.width() as u16;
    }
    // A machine whose programs stop when the person disconnects warns, and the
    // warning explains the fix (click for the command).
    if let (Some(name), Some(m)) = (machine, record)
        && m.keeps_running_after_logout == Some(false)
        && end + 3 < area.right().saturating_sub(12)
    {
        f.set_string(end + 1, y, "⚠", Style::default().fg(t.blocked).bg(row_bg));
        hits.push((Hit::MachineLogout(name.to_string()), Rect { x: end + 1, y, width: 1, height: 1 }));
        end += 2;
    }
    // A folded group says so; a machine's `+` makes a space there.
    if folded && x + 1 < area.right() {
        f.set_string(x + 1, y, "▸", Style::default().fg(t.dim).bg(row_bg));
    }
    let label = "+";
    let at = area.right().saturating_sub(2);
    if at > end + 1 {
        let plus_rect = Rect { x: at, y, width: 2, height: 1 };
        let plus_hovered = hover_local.is_some_and(|(hx, hy)| plus_rect.contains((hx, hy).into()));
        let style = if plus_hovered {
            Style::default().fg(t.foreground).bg(t.hover)
        } else {
            Style::default().fg(t.dim).bg(row_bg)
        };
        f.set_style(plus_rect, style);
        f.set_string(at, y, label, style);
        hits.push((Hit::NewSpaceOn(machine.map(Into::into)), plus_rect));
    }
    // A machine whose line is down offers to dial again, as the app's header
    // does; the click is `machine.connect`.
    if let Some(name) = machine
        && record.is_some_and(|m| !m.connected())
        && at > end + 5
    {
        let reconnect = Rect { x: at.saturating_sub(4), y, width: 3, height: 1 };
        f.set_string(reconnect.x, y, "↻", Style::default().fg(t.accent).bg(row_bg));
        hits.push((Hit::MachineConnect(name.to_string()), reconnect));
    }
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

/// One space: a chip with its first letter and its name, its branch, an active
/// count/fold toggle when it has working tabs, and its currently working tabs
/// nested directly underneath.
#[allow(clippy::too_many_arguments)]
fn draw_space(
    f: &mut Buffer,
    app: &App,
    list: &crate::agents::List,
    t: &Theme,
    area: Rect,
    mut y: u16,
    i: usize,
    now: u64,
    hover_local: Option<(u16, u16)>,
    hits: &mut Vec<(Hit, Rect)>,
    nav_rows: &mut Vec<Hit>,
) -> u16 {
    let Some(space) = app.ws.spaces.get(i) else { return y };
    if y >= area.bottom() {
        return y;
    }
    let selected = app.ws.active.as_deref() == Some(space.id.as_str());
    let picked = app.focus == Focus::Sidebar
        && app.sidebar_cursor.as_ref().is_some_and(|h| *h == Hit::Space(space.id.clone()));
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    let hovered = hover_local.is_some_and(|(_, hy)| hy == y);
    let bg = if selected || picked {
        t.selected
    } else if hovered {
        t.hover
    } else {
        t.chrome
    };
    if bg != t.chrome {
        f.set_style(row, Style::default().bg(bg));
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
    let chip_w = (letter.width() as u16).max(1);
    f.set_string(
        area.x + 1,
        y,
        &letter,
        Style::default().fg(Color::Rgb(0x10, 0x12, 0x16)).bg(chip).add_modifier(Modifier::BOLD),
    );

    // Reserve space on the right, keeping `area.right() - 1` clean for the scrollbar.
    let active = list.space_active.get(&space.id);
    let space_folded = app.folded_spaces.contains(&space.id);
    let space_status = app.model.space_status(space);
    let mut right_edge = area.right().saturating_sub(1);
    let mut fold_hit: Option<Rect> = None;

    // A space that needs you (blocked or unseen done) always carries `●` at
    // the right edge so attention dots align in one vertical column.
    if let Some(status) = space_status {
        let color = if status == "blocked" { t.blocked } else { t.done };
        let dot_x = right_edge.saturating_sub(1);
        if dot_x > area.x + 2 + chip_w {
            f.set_string(dot_x, y, "●", Style::default().fg(color).bg(bg));
            right_edge = dot_x.saturating_sub(1);
        }
    }
    if let Some(act) = active {
        let mark = if space_folded { format!("▸{}", act.count) } else { format!("▾{}", act.count) };
        let mark_w = mark.width() as u16;
        let mark_x = right_edge.saturating_sub(mark_w);
        if mark_x > area.x + 2 + chip_w {
            let fold_rect = Rect { x: mark_x, y, width: mark_w, height: 1 };
            let fold_hovered = hover_local.is_some_and(|(hx, hy)| fold_rect.contains((hx, hy).into()));
            let style = if fold_hovered {
                Style::default().fg(t.foreground).bg(bg)
            } else if space_folded {
                Style::default().fg(t.working).bg(bg)
            } else {
                Style::default().fg(t.dim).bg(bg)
            };
            f.set_string(mark_x, y, &mark, style);
            fold_hit = Some(fold_rect);
            right_edge = mark_x;
        }
    }

    let name_x = area.x + 2 + chip_w;
    let content_right = right_edge.saturating_sub(1);
    let avail = content_right.saturating_sub(name_x) as usize;
    // In a repo, the branch says more than the folder (the name already is
    // the folder's); otherwise the folder does.
    let mut tail = space.folder.replace(' ', "");
    if let Some(branch) = app.space_branches.get(&space.id) {
        tail = format!("⎇ {branch}");
    }
    let name_cap = if !tail.is_empty() && avail > 14 {
        (avail * 3 / 5).max(12).min(avail)
    } else {
        avail
    };
    let name = truncate(&label, name_cap);
    if !name.is_empty() && name_x < content_right {
        f.set_string(name_x, y, &name, Style::default().fg(t.foreground).bg(bg).add_modifier(Modifier::BOLD));
    }
    let at = name_x + name.width() as u16 + 1;
    let room = content_right.saturating_sub(at) as usize;
    if !tail.is_empty() && room > 3 {
        f.set_string(at, y, truncate(&tail, room), Style::default().fg(t.dim).bg(bg));
    }

    hits.push((Hit::Space(space.id.clone()), row));
    if let Some(fold_rect) = fold_hit {
        hits.push((Hit::FoldSpace(space.id.clone()), fold_rect));
    }
    nav_rows.push(Hit::Space(space.id.clone()));
    y += 1;

    if let Some(act) = active {
        let rail_color = if selected { t.input } else { t.border };
        let active_tab = if selected { space.active.as_deref() } else { None };
        for tab in &act.tabs {
            if y >= area.bottom() {
                break;
            }
            y = draw_space_tab(
                f,
                app,
                t,
                area,
                y,
                rail_color,
                tab,
                active_tab == Some(tab.tab_id.as_str()),
                now,
                hover_local,
                hits,
                nav_rows,
            );
        }
    }
    y
}

/// One currently working tab row nested directly under its space.
#[allow(clippy::too_many_arguments)]
fn draw_space_tab(
    f: &mut Buffer,
    app: &App,
    t: &Theme,
    area: Rect,
    y: u16,
    rail_color: Color,
    tab: &crate::agents::SpaceTab,
    shown: bool,
    now: u64,
    hover_local: Option<(u16, u16)>,
    hits: &mut Vec<(Hit, Rect)>,
    nav_rows: &mut Vec<Hit>,
) -> u16 {
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    let right_edge = area.right().saturating_sub(1);
    let hit = Hit::SpaceTab(tab.tab_id.clone());
    let picked = app.focus == Focus::Sidebar && app.sidebar_cursor.as_ref() == Some(&hit);
    let hovered = hover_local.is_some_and(|(_, hy)| hy == y);
    let bg = if shown || picked {
        t.selected
    } else if hovered {
        t.hover
    } else {
        t.chrome
    };
    f.set_style(row, Style::default().bg(bg));
    // Vertical rail aligned under the space's chip, matching the Agents panel.
    f.set_string(area.x + 1, y, "│", Style::default().fg(rail_color).bg(bg));
    let indent = area.x + 3;

    let age = app.model.terminals.get(&tab.terminal).map_or_else(
        || "now".to_string(),
        |term| if tab.is_agent { term.since(now) } else { term.since_working(now) },
    );
    let age_w = age.width() as u16;
    let age_x = right_edge.saturating_sub(age_w);
    let status_x = age_x.saturating_sub(2);

    let (glyph, glyph_fg) = if let Some(agent) = tab.agent.as_deref().and_then(|a| app.model.terminals.get(a)) {
        (agent_glyph(agent), program_color(agent))
    } else {
        ("$", t.dim)
    };
    if indent < status_x {
        f.set_string(indent, y, glyph, Style::default().fg(glyph_fg).bg(bg));
    }
    let name_at = indent + 2;
    let name_room = status_x.saturating_sub(name_at + 1) as usize;
    if name_room > 0 && name_at < status_x {
        let name = truncate(&tab.label, name_room);
        let name_fg = if tab.is_agent || shown || picked || hovered { t.foreground } else { t.muted };
        f.set_string(name_at, y, &name, Style::default().fg(name_fg).bg(bg));
    }
    if status_x > area.x + 2 {
        f.set_string(status_x, y, "◐", Style::default().fg(t.working).bg(bg));
    }
    if age_x > area.x + 3 {
        f.set_string(age_x, y, &age, Style::default().fg(t.dim).bg(bg));
    }

    hits.push((hit.clone(), row));
    nav_rows.push(hit);
    y + 1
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

/// The canvas between two pane cards, in cells: the app floats each pane on
/// the canvas, so two panes are separated by the canvas rather than by one
/// shared line.
const PANE_GUTTER: u16 = 1;

/// The padding inside a pane's frame around the terminal grid, in cells: the
/// app's `terminal_padding` keeps the text off the pane's frame.
const TERM_PAD: u16 = 1;

/// `area` shrunk by `m` on every side, without underflowing.
fn inset(r: Rect, m: u16) -> Rect {
    Rect { x: r.x + m, y: r.y + m, width: r.width.saturating_sub(2 * m), height: r.height.saturating_sub(2 * m) }
}

fn draw_main(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    // The tab bar is a band with a blank row above and below its tabs, as the
    // app's is: the bar reads as a region of its own rather than as a line the
    // panes start under.
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(0)])
        .split(area);
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), rows[0]);
    let bar = Rect { x: rows[0].x, y: rows[0].y + 1, width: rows[0].width, height: 1 };
    draw_tabs(f, app, t, bar, hits);
    draw_panes(f, app, t, rows[1], hits);
}

/// The tab bar: the space's tabs, each with its status dot; the open one in a
/// pill with its `×`, followed immediately by `+`, and the panel buttons at
/// the far right.
fn draw_tabs(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
    let files = Rect { x: area.right().saturating_sub(12), y: area.y, width: 6, height: 1 };
    let changes = Rect { x: area.right().saturating_sub(6), y: area.y, width: 6, height: 1 };
    let show_panels = area.width > 24;
    let tab_limit = if show_panels { files.x.saturating_sub(4) } else { area.right().saturating_sub(3) };
    let mut x = area.x + 1;
    if let Some(space) = app.space() {
        for tab in &space.tabs {
            let open = space.active.as_deref() == Some(tab.id.as_str());
            if tab.settled.is_some() && !open {
                continue;
            }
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
            f.buffer_mut().set_string(
                x + 2,
                area.y,
                glyph,
                Style::default().fg(if lead.is_some() { t.dim } else { t.idle }).bg(bg),
            );
            let right_reserve = if !dot.is_empty() {
                8
            } else if open {
                7
            } else {
                6
            };
            let shown = truncate(&label, width.saturating_sub(right_reserve) as usize);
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
    if area.width == 0 || area.height == 0 {
        return;
    }
    f.render_widget(Block::default().style(Style::default().bg(t.canvas)), area);
    let Some((tab_id, root, zoomed, focused)) = app
        .space()
        .and_then(|s| s.tab())
        .map(|tab| (tab.id.clone(), tab.root.clone(), tab.zoomed.clone(), tab.focused.clone()))
    else {
        let empty = Paragraph::new("⇧^N starts a space · ⇧^T starts a tab")
            .style(Style::default().fg(t.dim).bg(t.canvas))
            .alignment(Alignment::Center);
        f.render_widget(empty, area);
        return;
    };
    let inner = inset(area, PANE_MARGIN);
    let mut rects = Vec::new();
    crate::layout::rects(&root, inner, &mut rects);
    // Dividers: one column between each pair of a row, one row between each
    // pair of a column (skipped when a single pane is zoomed).
    let mut dividers = Vec::new();
    if zoomed.is_none() {
        collect_dividers(&root, inner, &mut dividers);
    }
    // Each pane is a card floating on the canvas: the card before a divider
    // gives up the gutter column (or row), so the divider's line is the canvas
    // between two cards and nothing is drawn over either pane.
    let mut cards = rects;
    for (_, axis, line) in &dividers {
        for (_, card) in cards.iter_mut() {
            match axis {
                Axis::Row if card.x + card.width == line.x => {
                    card.width = card.width.saturating_sub(PANE_GUTTER);
                }
                Axis::Column if card.y + card.height == line.y => {
                    card.height = card.height.saturating_sub(PANE_GUTTER);
                }
                _ => {}
            }
        }
    }
    app.pane_rects = cards.clone();
    let shown: Vec<(String, Rect)> = match &zoomed {
        Some(z) => cards.iter().filter(|(id, _)| id == z).map(|(id, _)| (id.clone(), inner)).collect(),
        None => cards,
    };
    for (id, rect) in &shown {
        if rect.width == 0 || rect.height == 0 {
            continue;
        }
        draw_pane(f, app, t, &root, id, *rect, focused.as_deref() == Some(id.as_str()), hits);
    }
    for (pane_id, axis, rect) in &dividers {
        // The gutter is draggable: its hit area is the canvas column (or row)
        // the card before the divider gave up, not the next card's frame.
        let gap = match axis {
            Axis::Row => Rect { x: rect.x.saturating_sub(PANE_GUTTER), y: rect.y, width: PANE_GUTTER, height: rect.height },
            Axis::Column => {
                Rect { x: rect.x, y: rect.y.saturating_sub(PANE_GUTTER), width: rect.width, height: PANE_GUTTER }
            }
        };
        hits.push((Hit::Divider(tab_id.clone(), pane_id.clone(), *axis), gap));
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

/// Every divider between panes, as `(left_or_top_child_id, axis, rect)`.
fn collect_dividers(node: &Node, area: Rect, out: &mut Vec<(String, Axis, Rect)>) {
    match node {
        Node::Pane(_) => {}
        Node::Row { children, sizes, .. } | Node::Column { children, sizes, .. } => {
            let axis = if matches!(node, Node::Row { .. }) { Axis::Row } else { Axis::Column };
            let weights: Vec<f32> = children
                .iter()
                .enumerate()
                .map(|(i, _)| match sizes.get(i).copied().unwrap_or_default() {
                    crate::layout::Size::Weight(w) => w.max(0.0),
                    crate::layout::Size::Px(px) => px,
                })
                .collect();
            let total: f32 = weights.iter().sum();
            let mut at = match axis {
                Axis::Row => area.x,
                Axis::Column => area.y,
            };
            let whole = match axis {
                Axis::Row => area.width,
                Axis::Column => area.height,
            };
            let mut left = whole;
            let mut used = 0.0f32;
            let mut child_rects = Vec::with_capacity(children.len());
            for (i, _) in children.iter().enumerate() {
                let share = if total > 0.0 { weights[i] / total } else { 1.0 / children.len().max(1) as f32 };
                used += share;
                let end = if i + 1 == children.len() { whole } else { (whole as f32 * used).round() as u16 };
                let len = end.saturating_sub(whole.saturating_sub(left)).min(left);
                let rect = match axis {
                    Axis::Row => Rect { x: at, y: area.y, width: len, height: area.height },
                    Axis::Column => Rect { x: area.x, y: at, width: area.width, height: len },
                };
                child_rects.push(rect);
                at = at.saturating_add(len);
                left = left.saturating_sub(len);
            }
            for i in 0..children.len().saturating_sub(1) {
                let r = child_rects[i];
                let line = match axis {
                    Axis::Row => Rect { x: r.x + r.width, y: area.y, width: 1, height: area.height },
                    Axis::Column => Rect { x: area.x, y: r.y + r.height, width: area.width, height: 1 },
                };
                let inside = match axis {
                    Axis::Row => line.x < area.right(),
                    Axis::Column => line.y < area.bottom(),
                };
                if inside {
                    out.push((children[i].id().to_string(), axis, line));
                }
            }
            for (child, rect) in children.iter().zip(child_rects) {
                collect_dividers(child, rect, out);
            }
        }
    }
}

/// One pane: a header with its terminal and the split/zoom/close buttons, and
/// the terminal under it.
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
    // The card: a rounded frame on the canvas, the header inside its top edge,
    // and the terminal padded off the frame. The focused card's frame takes the
    // accent (the app's ring); the others keep the hairline.
    let frame = if focused { t.accent } else { t.border };
    draw_card(f, area, frame, t.background);
    // The header sits one row inside the frame, as the app's does: the card's
    // top edge, then the header band, then its hairline, then the terminal.
    let header = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: 1 };
    draw_hline(f, header.x, header.y + 1, header.width, frame, t.background);
    let body = Rect {
        x: area.x + 1,
        y: header.y + 2,
        width: area.width.saturating_sub(2),
        height: area.bottom().saturating_sub(header.y + 2).saturating_sub(1),
    };
    let grid = inset(body, TERM_PAD);
    // Paint only the 1-cell padding frame around `grid` (when `grid` is drawn
    // below, it paints every cell inside `grid` directly without double-painting).
    if grid.width == 0 || grid.height == 0 || address.is_empty() {
        f.buffer_mut().set_style(body, Style::default().bg(t.background));
    } else {
        let pad_style = Style::default().bg(t.background);
        let buf = f.buffer_mut();
        buf.set_style(Rect { x: body.x, y: body.y, width: body.width, height: TERM_PAD }, pad_style);
        buf.set_style(
            Rect { x: body.x, y: grid.bottom(), width: body.width, height: body.bottom().saturating_sub(grid.bottom()) },
            pad_style,
        );
        buf.set_style(Rect { x: body.x, y: grid.y, width: TERM_PAD, height: grid.height }, pad_style);
        buf.set_style(
            Rect { x: grid.right(), y: grid.y, width: body.right().saturating_sub(grid.right()), height: grid.height },
            pad_style,
        );
    }
    // The pane header buttons at the right: split right, split down, zoom, close.
    let buttons = "⊟ ⊞ ⤢ ×";
    let buttons_at = area.right().saturating_sub(buttons.width() as u16 + 2);
    let show_buttons = buttons_at > area.x + 12;
    let mut right_edge = if show_buttons { buttons_at } else { area.right().saturating_sub(2) };

    // The header: a glyph, the program/pane name, soft task short title, folder, status.
    if let Some(term) = app.model.terminals.get(&address) {
        let glyph_fg = if term.is_agent() { program_color(term) } else { t.dim };
        f.buffer_mut().set_string(area.x + 2, header.y, agent_glyph(term), Style::default().fg(glyph_fg).bg(t.background));
        // The status word at the right of the header, left of the pane buttons
        // so neither overwrites the other.
        let word = match term.attention() {
            "working" => Some(("◐ working", t.working)),
            "blocked" => Some(("◉ needs you", t.blocked)),
            "done" => Some(("● finished", t.done)),
            _ => None,
        };
        if let Some((word, color)) = word {
            let at = area.right().saturating_sub(word.width() as u16 + 10);
            if at > area.x + 20 && at < right_edge {
                f.buffer_mut().set_string(at, header.y, word, Style::default().fg(color).bg(t.background));
                right_edge = at.saturating_sub(1);
            }
        }
        // Keep the program (or explicit pane/terminal) name in bold, then softly
        // show the current task short title (`hctui.goal`) beside it.
        let primary_raw = if !pane_name.is_empty() {
            pane_name.as_str()
        } else if !term.name.is_empty() {
            term.name.as_str()
        } else if term.goal().is_some() && !term.agent.is_empty() {
            term.agent.as_str()
        } else {
            term.display()
        };
        let left_start = area.x + 4;
        let left_room = right_edge.saturating_sub(left_start + 1) as usize;
        let name = truncate(primary_raw, left_room.min(30));
        if !name.is_empty() {
            f.buffer_mut().set_string(
                left_start,
                header.y,
                &name,
                Style::default().fg(t.foreground).bg(t.background).add_modifier(Modifier::BOLD),
            );
        }
        let mut cursor = left_start + name.width() as u16;
        let folder = tilde(&term.cwd);
        let where_ = match term.machine() {
            Some(machine) => format!("{machine}:{folder}"),
            None => folder,
        };
        if let Some(goal) = term.goal().filter(|g| *g != primary_raw) {
            let rem = right_edge.saturating_sub(cursor + 4) as usize;
            if rem >= 6 {
                let goal_cap = if !where_.is_empty() && rem > 22 {
                    (rem * 3 / 5).max(16).min(goal.width())
                } else {
                    rem.min(goal.width())
                };
                if goal_cap >= 4 {
                    f.buffer_mut().set_string(cursor + 1, header.y, "·", Style::default().fg(t.dim).bg(t.background));
                    let shown_goal = truncate(goal, goal_cap);
                    f.buffer_mut().set_string(
                        cursor + 3,
                        header.y,
                        &shown_goal,
                        Style::default().fg(t.muted).bg(t.background),
                    );
                    cursor = cursor + 3 + shown_goal.width() as u16;
                }
            }
        }
        let where_at = cursor + 2;
        let where_room = right_edge.saturating_sub(where_at + 1) as usize;
        if !where_.is_empty() && where_room >= 8 {
            f.buffer_mut().set_string(
                where_at,
                header.y,
                truncate(&where_, where_room),
                Style::default().fg(t.dim).bg(t.background),
            );
        }
    } else {
        f.buffer_mut().set_string(area.x + 2, header.y, "▸ starting…", Style::default().fg(t.dim).bg(t.background));
    }
    hits.push((Hit::PaneHeader(pane.to_string()), header));
    if show_buttons {
        f.buffer_mut().set_string(buttons_at, header.y, buttons, Style::default().fg(t.dim).bg(t.background));
        let one = |i: u16| Rect { x: buttons_at + i * 2, y: header.y, width: 1, height: 1 };
        hits.push((Hit::SplitRight, one(0)));
        hits.push((Hit::SplitDown, one(1)));
        hits.push((Hit::Zoom, one(2)));
        hits.push((Hit::ClosePane, one(3)));
    }
    hits.push((Hit::Pane(pane.to_string()), if grid.width > 0 && grid.height > 0 { grid } else { body }));
    // The body: the terminal grid inside the pane's padding, as the app's
    // `terminal_padding` keeps its text off the frame.
    draw_terminal(f, app, t, grid, (!address.is_empty()).then_some(address.as_str()), focused);
}

fn draw_terminal(f: &mut Frame, app: &mut App, t: &Theme, area: Rect, address: Option<&str>, focused: bool) {
    let Some(address) = address else {
        f.render_widget(Block::default().style(Style::default().bg(t.canvas)), area);
        return;
    };
    let (cols, rows) = (area.width, area.height);
    if cols == 0 || rows == 0 {
        return;
    }
    let view = app.view_mut(address, cols, rows);
    let buf = f.buffer_mut();
    let meta = view.visit_frame(|x, y, ch, extra, fg, bg, attrs| {
        if x >= cols || y >= rows {
            return;
        }
        let target = &mut buf[(area.x + x, area.y + y)];
        let mut modifier = Modifier::empty();
        if attrs.bold {
            modifier |= Modifier::BOLD;
        }
        if attrs.italic {
            modifier |= Modifier::ITALIC;
        }
        if attrs.underline {
            modifier |= Modifier::UNDERLINED;
        }
        if attrs.strikethrough {
            modifier |= Modifier::CROSSED_OUT;
        }
        if attrs.inverse {
            modifier |= Modifier::REVERSED;
        }
        target.fg = Color::Rgb(fg[0], fg[1], fg[2]);
        target.bg = Color::Rgb(bg[0], bg[1], bg[2]);
        target.modifier = modifier;
        if let Some(text) = extra {
            target.set_symbol(text);
        } else if ch != ' ' || target.symbol() != " " {
            target.set_char(ch);
        }
    });
    // The pane's floor is the theme's, as the app draws its terminals on the
    // theme's `background`: the emulator's own default (`#282c34`) would lift
    // the grid off the card it floats on.
    let bg = t.background;
    // Paint any padding cells beyond the emulator's grid so nothing stays Reset.
    if meta.cols < cols {
        buf.set_style(
            Rect { x: area.x + meta.cols, y: area.y, width: cols - meta.cols, height: rows },
            Style::default().bg(bg),
        );
    }
    if meta.rows < rows {
        buf.set_style(
            Rect { x: area.x, y: area.y + meta.rows, width: cols, height: rows - meta.rows },
            Style::default().bg(bg),
        );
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
            buf[(col, y)].set_style(Style::default().bg(if in_thumb { t.input } else { t.canvas }));
        }
    }
    // The cursor: a block over the cell under it, only while this pane has keys.
    if focused
        && let Some((x, y)) = meta.cursor
        && x < cols
        && y < rows
    {
        let target = &mut buf[(area.x + x, area.y + y)];
        target.set_style(Style::default().bg(t.foreground).fg(bg));
    }
}

fn truncate(s: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if s.width() <= width {
        return s.into();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if used + cw + 1 > width {
            break;
        }
        out.push(c);
        used += cw;
    }
    out.push('…');
    out
}

// ---- status line -------------------------------------------------------

/// The status line: what just happened, or the keys for where you are.
fn draw_status(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(t.surface)), area);
    if area.width < 2 || area.height == 0 {
        return;
    }
    // An agent needs you or finished: a two-tone toast over the status line, click to go.
    if let Some(toast) = &app.toast {
        let color = if toast.blocked { t.blocked } else { t.done };
        let icon = if toast.blocked { "◉" } else { "●" };
        let badge_raw = format!(" {icon} {} ", toast.title);
        let badge_cap = if toast.detail.is_empty() {
            area.width as usize
        } else {
            (area.width as usize * 3 / 5).max(16).min(area.width as usize)
        };
        let badge = truncate(&badge_raw, badge_cap);
        let badge_w = (badge.width() as u16).min(area.width);
        let badge_rect = Rect { x: area.x, y: area.y, width: badge_w, height: 1 };
        f.buffer_mut().set_style(badge_rect, Style::default().bg(color));
        f.buffer_mut().set_string(
            badge_rect.x,
            badge_rect.y,
            &badge,
            Style::default().fg(t.solid_foreground).bg(color).add_modifier(Modifier::BOLD),
        );
        let mut toast_w = badge_w;
        let rem_x = area.x.saturating_add(badge_w);
        let rem_w = area.right().saturating_sub(rem_x);
        if !toast.detail.is_empty() && rem_w >= 4 {
            let hint = " click to open ";
            let hint_w = hint.width() as u16;
            let show_hint = rem_w >= hint_w + 18;
            let detail_room = if show_hint {
                rem_w.saturating_sub(hint_w + 3) as usize
            } else {
                rem_w.saturating_sub(2) as usize
            };
            let detail_shown = truncate(&toast.detail, detail_room);
            let fill_w = if show_hint { rem_w } else { (detail_shown.width() as u16 + 2).min(rem_w) };
            let detail_rect = Rect { x: rem_x, y: area.y, width: fill_w, height: 1 };
            f.buffer_mut().set_style(detail_rect, Style::default().bg(t.popover));
            f.buffer_mut().set_string(
                rem_x + 1,
                area.y,
                &detail_shown,
                Style::default().fg(t.foreground).bg(t.popover),
            );
            if show_hint {
                let hx = area.right().saturating_sub(hint_w);
                f.buffer_mut().set_string(hx, area.y, hint, Style::default().fg(t.dim).bg(t.popover));
            }
            toast_w = badge_w.saturating_add(fill_w);
        }
        hits.push((Hit::Toast, Rect { x: area.x, y: area.y, width: toast_w.min(area.width), height: 1 }));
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
    let (agents_len, needs) = app.model.agent_counts(&app.ws);
    let mut x = area.x + 1;
    let mut put = |text: &str, style: Style| {
        if x + text.width() as u16 >= area.right() {
            return;
        }
        f.buffer_mut().set_string(x, area.y, text, style.bg(t.surface));
        x += text.width() as u16;
    };
    put("◦ hctui", Style::default().fg(t.dim));
    put(&format!("   {machine}"), Style::default().fg(t.muted));
    if let Some(branch) = &app.branch {
        put(&format!(" · {branch}"), Style::default().fg(t.accent));
    }
    let agents_word = if agents_len == 1 { "agent" } else { "agents" };
    put(&format!("   {agents_len} {agents_word}"), Style::default().fg(t.dim));
    if needs > 0 {
        put(&format!(" · {needs} needs you"), Style::default().fg(t.blocked));
    }
    put("   ? help", Style::default().fg(t.dim));
    let help_x = x.saturating_sub(6);
    if help_x + 6 <= area.right() {
        hits.push((Hit::Help, Rect { x: help_x, y: area.y, width: 6, height: 1 }));
    }
    if let Some(server) = &app.upload {
        let badge = format!(" ↑ :{} ", server.port);
        let bw = badge.width() as u16;
        let bx = x + 2;
        if bx + bw < area.right() {
            f.buffer_mut().set_string(bx, area.y, &badge, Style::default().fg(t.accent).bg(t.hover));
            hits.push((Hit::UploadBadge, Rect { x: bx, y: area.y, width: bw, height: 1 }));
            x = bx + bw;
        }
    }
    let hint = if let Some(peek) = &app.peek {
        if app.ws.pane_of(&peek.address).is_some() {
            "Enter go to pane · Esc close peek · ^Q quit"
        } else {
            "Enter keep as tab · Esc close peek · ^Q quit"
        }
    } else {
        match app.focus {
            Focus::Pane => "^B sidebar · ^P commands · ^K go to · ^N split · ? help · ^Q quit",
            Focus::Agents => "↑↓ pick · Enter open · g note · p pin · ← spaces · Esc back · ^Q quit",
            Focus::Sidebar => "↑↓ pick · Space fold · Enter open · → agents/tabs · Esc back · ^Q quit",
            Focus::Tabs => "←→ pick a tab · Enter open · ← sidebar · Esc back · ^Q quit",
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
    let width = 66.min(area.width.saturating_sub(4)).max(24).min(area.width);
    let height = 7.min(area.height);
    if width < 6 || height < 3 {
        return None;
    }
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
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
    let (shown, cursor_col) = tail_of(&prompt.text, room, prompt.cursor);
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
        let ok = Rect { x: rows[3].x, y: rows[3].y, width: 10.min(rows[3].width), height: 1 };
        let cancel_x = rows[3].x + 12;
        f.buffer_mut().set_string(ok.x, ok.y, " Enter ok ", Style::default().fg(t.solid_foreground).bg(t.solid));
        hits.push((Hit::DialogOk, ok));
        if cancel_x < rows[3].right() {
            let cancel = Rect { x: cancel_x, y: rows[3].y, width: 12.min(rows[3].right() - cancel_x), height: 1 };
            f.buffer_mut().set_string(cancel.x, cancel.y, " Esc cancel ", Style::default().fg(t.foreground).bg(t.surface));
            hits.push((Hit::DialogCancel, cancel));
        }
    }
    let at = (field.x + 3 + cursor_col as u16).min(field.right().saturating_sub(1));
    f.set_cursor_position((at, field.y));
    Some(pop)
}

/// The slice of `text` that fits in `room` columns around `cursor`, plus the
/// display column of `cursor` within the returned slice.
fn tail_of(text: &str, room: usize, cursor: usize) -> (String, usize) {
    let cursor = (0..=cursor.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    let before = &text[..cursor];
    let after = &text[cursor..];
    let mut shown = String::new();
    let mut used = 0usize;
    for c in before.chars().rev() {
        let w = c.width().unwrap_or(0);
        if used + w > room.saturating_sub(1) {
            break;
        }
        shown.insert(0, c);
        used += w;
    }
    let cursor_col = used;
    for c in after.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > room {
            break;
        }
        shown.push(c);
        used += w;
    }
    (shown, cursor_col)
}

/// The right-hand panel: Files or Changes, with a preview under its list.
fn draw_panel(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    if area.width < 4 || area.height < 3 {
        f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
        return;
    }
    f.render_widget(Block::default().style(Style::default().bg(t.chrome)), area);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)])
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
        truncate(&title, area.width.saturating_sub(2) as usize),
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
                    format!(" ▾ {}", truncate(path, area.width.saturating_sub(4) as usize)),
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
                    format!(" {:<9} {}{counts}", change.word(), truncate(&change.path, area.width.saturating_sub(24).max(4) as usize)),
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
        draw_hline(f, area.x, rows[2].y.saturating_sub(1), area.width, t.border, t.chrome);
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
    if footer.height == 0 || footer.width < 4 {
        return;
    }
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
                truncate(&what, area.width.saturating_sub(6) as usize),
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
    let width = 60.min(area.width.saturating_sub(4)).max(24).min(area.width);
    let height = 7.min(area.height);
    if width < 6 || height < 3 {
        return None;
    }
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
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
    if rows[2].height > 0 && rows[2].width > 0 {
        let yes = Rect { x: rows[2].x, y: rows[2].y, width: 16.min(rows[2].width), height: 1 };
        f.buffer_mut().set_string(
            yes.x,
            yes.y,
            truncate(" Enter confirm ", yes.width as usize),
            Style::default().fg(t.solid_foreground).bg(t.blocked),
        );
        hits.push((Hit::DialogOk, yes));
        let no_x = rows[2].x + 18;
        if no_x < rows[2].right() {
            let no = Rect { x: no_x, y: rows[2].y, width: 12.min(rows[2].right() - no_x), height: 1 };
            f.buffer_mut().set_string(
                no.x,
                no.y,
                truncate(" Esc cancel ", no.width as usize),
                Style::default().fg(t.foreground).bg(t.surface),
            );
            hits.push((Hit::DialogCancel, no));
        }
    }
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
    let height = (rows.len() as u16 + 3).min(area.height.saturating_sub(2)).max(5).min(area.height);
    let width = 70.min(area.width.saturating_sub(4)).max(24).min(area.width);
    if width < 6 || height < 3 {
        return None;
    }
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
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
    if room == 0 || parts[1].width < 2 {
        return Some(pop);
    }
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
    let width = 42.min(area.width.saturating_sub(4)).max(20).min(area.width);
    let height = (rows.len() as u16 + 3).min(area.height.saturating_sub(2)).min(area.height);
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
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
    if inner.width == 0 || inner.height == 0 {
        return pop;
    }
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
        f.buffer_mut().set_string(inner.x + 1, line.y, truncate(&label, (inner.width as usize).saturating_sub(12)), style);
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
    let width = content_w.max(18).min(area.width.saturating_sub(2)).max(12).min(area.width);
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
    if inner.width == 0 || inner.height == 0 {
        return pop;
    }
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
    let width = 60.min(area.width.saturating_sub(4)).max(24).min(area.width);
    if width < 4 || area.height == 0 {
        return;
    }
    let pop = Rect { x: area.x + (area.width.saturating_sub(width)) / 2, y: area.bottom().saturating_sub(3), width, height: 1 };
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
        truncate(&text, width.saturating_sub(2) as usize),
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
        ("drag", "pane: select text; divider: resize sidebar or panes"),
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
    let width = 78.min(area.width.saturating_sub(4)).max(24).min(area.width);
    let height = (rows.len() as u16 + 5).min(area.height);
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Keys ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    if inner.width == 0 || inner.height == 0 {
        return pop;
    }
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

/// Wraps `text` into at most `max_lines` lines, each at most `max_width` display
/// columns wide, handling CJK double-width characters and ASCII word boundaries
/// cleanly and ending the final line with `…` if truncated.
fn wrap_display(text: &str, max_width: usize, max_lines: usize) -> Vec<String> {
    if max_width == 0 || max_lines == 0 {
        return Vec::new();
    }
    let normalized: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = normalized.chars().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < chars.len() && lines.len() < max_lines {
        while i < chars.len() && chars[i] == ' ' {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if lines.len() + 1 == max_lines {
            let rest: String = chars[i..].iter().collect();
            lines.push(truncate(&rest, max_width));
            break;
        }
        let start = i;
        let mut used = 0usize;
        let mut last_space: Option<usize> = None;
        while i < chars.len() {
            let ch = chars[i];
            let cw = ch.width().unwrap_or(0);
            if used + cw > max_width {
                break;
            }
            if ch == ' ' {
                last_space = Some(i);
            }
            used += cw;
            i += 1;
        }
        if i == start {
            break;
        }
        if i < chars.len()
            && chars[i].is_ascii_alphanumeric()
            && chars[i - 1].is_ascii_alphanumeric()
            && let Some(sp) = last_space
            && sp > start
        {
            i = sp;
        }
        let line: String = chars[start..i].iter().collect::<String>().trim_end().to_string();
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// Compact floating context preview card shown beside the sidebar when hovering
/// or keyboard-selecting an agent that carries task context (`goal`/`summary`/`message`).
/// Never obscures the selected row, never overflows the window, and degrades
/// safely on narrow screens.
fn draw_context_preview(
    f: &mut Frame,
    app: &App,
    list: &crate::agents::List,
    sidebar_hits: &[(Hit, Rect)],
    t: &Theme,
    body_area: Rect,
    main_area: Rect,
) {
    let Some(preview) = app.context_preview(sidebar_hits, list) else { return };
    let Some(term) = app.model.terminals.get(&preview.address) else { return };
    if body_area.width < 22 || body_area.height < 6 {
        return;
    }

    let now = crate::app::now_ms();
    let (status_glyph_s, status_word, status_color) = match term.attention() {
        "blocked" => ("◉", "Needs you", t.blocked),
        "done" => ("●", "Done", t.done),
        "working" => ("◐", "Working", t.working),
        _ if preview.is_recent => ("○", "Recently", t.muted),
        _ => ("○", "Idle", t.idle),
    };
    let age = term.since(now);

    // Explicit manual name (pane/tab/terminal), else program name, with address tag.
    let explicit_name = app
        .ws
        .pane_of(&preview.address)
        .and_then(|pane| {
            if !pane.name.is_empty() {
                return Some(pane.name.clone());
            }
            let space = app.ws.space_of_pane(&pane.id)?;
            let tab = space.tab_of(&pane.id)?;
            (tab.root.panes().len() == 1 && !tab.name.is_empty()).then(|| tab.name.clone())
        })
        .or_else(|| (!term.name.is_empty()).then(|| term.name.clone()));
    let (head_primary, head_tag) = if let Some(name) = explicit_name {
        let tag = if !term.agent.is_empty() && term.agent != name {
            format!(" · {}", term.agent)
        } else if term.address != name {
            format!(" · {}", term.address)
        } else {
            String::new()
        };
        (name, tag)
    } else if !term.agent.is_empty() {
        let tag = if term.address != term.agent { format!(" · {}", term.address) } else { String::new() };
        (term.agent.clone(), tag)
    } else {
        (term.address.clone(), String::new())
    };

    let goal = term.goal();
    let summary = term.context_summary();

    // Anchor: owning space (or parent's space for a sub-agent), git branch, machine.
    let space = app
        .ws
        .space_of_address(&preview.address)
        .or_else(|| term.parent.as_deref().and_then(|p| app.ws.space_of_address(p)));
    let space_name = space.map(crate::workspace::Space::label);
    let branch = space.and_then(|s| app.space_branches.get(&s.id)).cloned();
    let machine = term.machine();

    // Choose placement: right of the sidebar divider whenever space allows, else
    // above or below the selected row without overlapping it.
    let right_x = main_area.x.saturating_add(1);
    let avail_right = body_area.right().saturating_sub(right_x.saturating_add(1));

    let header_need = 2 + head_primary.width() + head_tag.width() + 4 + status_word.width() + 3 + age.width();
    let body_need = goal.map_or(0, UnicodeWidthStr::width).max(summary.map_or(0, UnicodeWidthStr::width)) + 10;
    let footer_need = space_name.as_deref().map_or(8, UnicodeWidthStr::width)
        + branch.as_deref().map_or(0, |b| b.width() + 5)
        + 16;
    let desired_inner = header_need.max(body_need).max(footer_need).clamp(32, 54) as u16;
    let desired_w = desired_inner.saturating_add(4);

    let (card_x, card_w, vertical_bounds) = if avail_right >= 26 {
        let w = desired_w.min(avail_right).max(26);
        (right_x, w, (body_area.y, body_area.bottom()))
    } else {
        let w = desired_w.min(body_area.width.saturating_sub(2));
        if w < 22 {
            return;
        }
        let below_y = preview.row_rect.bottom();
        let below_h = body_area.bottom().saturating_sub(below_y);
        let above_h = preview.row_rect.y.saturating_sub(body_area.y);
        if below_h >= above_h && below_h >= 6 {
            (body_area.x + 1, w, (below_y, body_area.bottom()))
        } else if above_h >= 6 {
            (body_area.x + 1, w, (body_area.y, preview.row_rect.y))
        } else {
            return;
        }
    };

    let inner_w = card_w.saturating_sub(2) as usize;
    let content_w = inner_w.saturating_sub(2);
    if content_w < 16 {
        return;
    }
    let stacked = content_w < 32;
    let label_col = if stacked { 0 } else { 9 };
    let text_w = content_w.saturating_sub(label_col).max(8);

    let max_avail_h = vertical_bounds.1.saturating_sub(vertical_bounds.0);
    if max_avail_h < 6 {
        return;
    }
    let mut goal_lines = goal.map_or_else(Vec::new, |g| wrap_display(g, text_w, 2));
    let mut summary_lines = summary.map_or_else(Vec::new, |s| wrap_display(s, text_w, 3));

    // Trim wrapped lines if the available vertical space is very short.
    let chrome_rows: u16 = 6; // top border + header + top rule + bottom rule + footer + bottom border
    let mut body_rows = (goal_lines.len() + summary_lines.len()
        + usize::from(stacked && !goal_lines.is_empty())
        + usize::from(stacked && !summary_lines.is_empty())) as u16;
    let max_body = max_avail_h.saturating_sub(chrome_rows);
    while body_rows > max_body {
        if summary_lines.len() > 1 {
            summary_lines.pop();
        } else if goal_lines.len() > 1 {
            goal_lines.pop();
        } else if !summary_lines.is_empty() && !goal_lines.is_empty() {
            summary_lines.clear();
        } else {
            break;
        }
        body_rows = (goal_lines.len() + summary_lines.len()
            + usize::from(stacked && !goal_lines.is_empty())
            + usize::from(stacked && !summary_lines.is_empty())) as u16;
    }
    let card_h = (chrome_rows + body_rows.max(1)).min(max_avail_h);
    let min_y = if vertical_bounds.0 == body_area.y && body_area.y + 1 + card_h <= vertical_bounds.1 {
        body_area.y + 1
    } else {
        vertical_bounds.0
    };
    let max_y = vertical_bounds.1.saturating_sub(card_h);
    let card_y = if avail_right >= 26 {
        preview.row_rect.y.saturating_sub(1).clamp(min_y, max_y.max(min_y))
    } else if vertical_bounds.0 >= preview.row_rect.bottom() {
        vertical_bounds.0
    } else {
        max_y
    };

    let card = Rect { x: card_x, y: card_y, width: card_w, height: card_h };
    f.render_widget(Clear, card);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(t.input).bg(t.popover))
        .style(Style::default().bg(t.popover));
    let inner = block.inner(card);
    f.render_widget(block, card);
    if inner.width < 4 || inner.height < 4 {
        return;
    }
    f.buffer_mut().set_style(inner, Style::default().bg(t.popover));

    let pad_x = inner.x + 1;
    let right_x_edge = inner.right().saturating_sub(1);
    let mut y = inner.y;

    // Row 0: agent identity (left) + status badge & elapsed time (right).
    let age_tail = format!(" · {age}");
    let status_text = format!("{status_glyph_s} {status_word}");
    let right_w = (status_text.width() + age_tail.width()) as u16;
    let status_at = right_x_edge.saturating_sub(right_w);
    let left_limit = status_at.saturating_sub(1);

    let buf = f.buffer_mut();
    if pad_x < left_limit {
        buf.set_string(pad_x, y, agent_glyph(term), Style::default().fg(program_color(term)).bg(t.popover));
    }
    let name_x = pad_x + 2;
    if name_x < left_limit {
        let name_room = left_limit.saturating_sub(name_x) as usize;
        let shown_name = truncate(&head_primary, name_room);
        buf.set_string(
            name_x,
            y,
            &shown_name,
            Style::default().fg(t.foreground).bg(t.popover).add_modifier(Modifier::BOLD),
        );
        let tag_x = name_x + shown_name.width() as u16;
        let tag_room = left_limit.saturating_sub(tag_x) as usize;
        if !head_tag.is_empty() && tag_room >= 3 {
            buf.set_string(tag_x, y, truncate(&head_tag, tag_room), Style::default().fg(t.dim).bg(t.popover));
        }
    }
    if status_at > pad_x {
        buf.set_string(
            status_at,
            y,
            &status_text,
            Style::default().fg(status_color).bg(t.popover).add_modifier(Modifier::BOLD),
        );
        let age_x = status_at + status_text.width() as u16;
        if age_x < right_x_edge {
            buf.set_string(age_x, y, &age_tail, Style::default().fg(t.dim).bg(t.popover));
        }
    }
    y += 1;

    // Row 1: top hairline separator (use `t.input` so it reads cleanly over `t.popover`).
    if y < inner.bottom() {
        draw_hline(f, pad_x, y, inner.width.saturating_sub(2), t.input, t.popover);
        y += 1;
    }

    // Body rows: Goal + Summary.
    let footer_top = inner.bottom().saturating_sub(2);
    let draw_field = |f: &mut Frame,
                      y: &mut u16,
                      label: &str,
                      label_fg: Color,
                      lines: &[String],
                      text_style: Style| {
        if lines.is_empty() || *y >= footer_top {
            return;
        }
        if stacked {
            f.buffer_mut().set_string(pad_x, *y, label, Style::default().fg(label_fg).bg(t.popover));
            *y += 1;
            for line in lines {
                if *y >= footer_top {
                    break;
                }
                f.buffer_mut().set_string(pad_x, *y, truncate(line, content_w), text_style);
                *y += 1;
            }
        } else {
            for (idx, line) in lines.iter().enumerate() {
                if *y >= footer_top {
                    break;
                }
                if idx == 0 {
                    f.buffer_mut().set_string(pad_x, *y, label, Style::default().fg(label_fg).bg(t.popover));
                }
                f.buffer_mut().set_string(
                    pad_x + label_col as u16,
                    *y,
                    truncate(line, text_w),
                    text_style,
                );
                *y += 1;
            }
        }
    };

    draw_field(
        f,
        &mut y,
        "Goal",
        t.accent,
        &goal_lines,
        Style::default().fg(t.foreground).bg(t.popover).add_modifier(Modifier::BOLD),
    );
    let summary_label_fg = if term.attention() == "blocked" { t.blocked } else { t.muted };
    let summary_text_fg = if matches!(term.attention(), "blocked" | "done") { t.foreground } else { t.muted };
    draw_field(
        f,
        &mut y,
        "Summary",
        summary_label_fg,
        &summary_lines,
        Style::default().fg(summary_text_fg).bg(t.popover),
    );

    // Bottom hairline separator + footer anchor row.
    if footer_top < inner.bottom() {
        draw_hline(f, pad_x, footer_top, inner.width.saturating_sub(2), t.input, t.popover);
    }
    let foot_y = inner.bottom().saturating_sub(1);
    if foot_y > inner.y + 1 {
        let hint = if content_w >= 40 { "Enter / Click" } else { "Enter" };
        let hint_w = hint.width() as u16;
        let hint_x = right_x_edge.saturating_sub(hint_w);
        let anchor_limit = hint_x.saturating_sub(2);
        let mut ax = pad_x;
        let buf = f.buffer_mut();
        let mut put_anchor = |text: &str, fg: Color| {
            if ax >= anchor_limit {
                return;
            }
            let room = anchor_limit.saturating_sub(ax) as usize;
            let clipped = truncate(text, room);
            buf.set_string(ax, foot_y, &clipped, Style::default().fg(fg).bg(t.popover));
            ax = ax.saturating_add(clipped.width() as u16);
        };
        if let Some(sp) = space_name.as_deref() {
            put_anchor(sp, t.muted);
            if let Some(br) = branch.as_deref() {
                put_anchor(" · ", t.dim);
                put_anchor(&format!("⎇ {br}"), t.accent);
            }
            if let Some(m) = machine {
                put_anchor(" · ", t.dim);
                put_anchor(m, t.dim);
            }
        } else if !term.cwd.is_empty() {
            put_anchor(&tilde(&term.cwd), t.dim);
        } else {
            put_anchor("No space", t.dim);
        }
        if hint_x > pad_x {
            buf.set_string(hint_x, foot_y, hint, Style::default().fg(t.dim).bg(t.popover));
        }
    }
}

/// A folder with the home folder as `~`, as the app's headers show it.
fn tilde(path: &str) -> String {
    let home = crate::model::home_dir();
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
    let width = 66.min(area.width.saturating_sub(4)).max(30).min(area.width);
    let height = 16.min(area.height);
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Settings ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    if inner.width < 2 || inner.height < 2 {
        return pop;
    }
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
        .unwrap_or_else(|| "~/.config/hctui".into());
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
                let mosh_pill = " mosh ";
                let mosh_w = mosh_pill.width() as u16;
                let show_mosh = !machine.via && inner.width > mosh_w + 10;
                let text_room = if show_mosh { inner.width.saturating_sub(mosh_w + 2) } else { inner.width };
                let text = format!(" ● {}   {word}", machine.name);
                f.buffer_mut().set_string(
                    inner.x,
                    y,
                    truncate(&text, text_room as usize),
                    Style::default().fg(fg).bg(t.surface),
                );
                if !machine.connected() {
                    hits.push((Hit::MachineConnect(machine.name.clone()), row));
                }
                if show_mosh {
                    let pill = Rect { x: inner.right().saturating_sub(mosh_w + 1), y, width: mosh_w, height: 1 };
                    f.buffer_mut().set_string(pill.x, y, mosh_pill, Style::default().fg(t.foreground).bg(t.hover));
                    hits.push((Hit::MachineMosh(machine.name.clone()), pill));
                }
                y += 1;
            }
            if y + 1 < body_bottom {
                y += 1;
                let add = " + Add machine ";
                let rect = Rect { x: inner.x + 1, y, width: add.width() as u16, height: 1 };
                f.buffer_mut().set_string(rect.x, y, add, Style::default().fg(t.foreground).bg(t.hover));
                hits.push((Hit::AddMachine, rect));
                let mosh = " + Mosh ";
                let mosh_x = rect.right() + 1;
                if mosh_x + mosh.width() as u16 <= inner.right() {
                    let mosh_rect = Rect { x: mosh_x, y, width: mosh.width() as u16, height: 1 };
                    f.buffer_mut().set_string(mosh_rect.x, y, mosh, Style::default().fg(t.foreground).bg(t.hover));
                    hits.push((Hit::MoshMachine, mosh_rect));
                }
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

/// The browser upload overlay: shows the clickable token URL, quick actions and
/// recent uploads while the HTTP server stays running in the background.
fn draw_upload(f: &mut Frame, app: &App, t: &Theme, area: Rect, hits: &mut Vec<(Hit, Rect)>) -> Rect {
    let url_width = app.upload.as_ref().map(|s| s.url.width() as u16 + 6).unwrap_or(66);
    let width = url_width.max(66).min(area.width.saturating_sub(4)).max(30).min(area.width);
    let recent_rows = app.upload.as_ref().map(|s| s.recent.len().min(5) as u16).unwrap_or(0);
    let height = (11 + recent_rows).min(area.height);
    let pop = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    };
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.surface))
        .title(Span::styled(" Upload ", Style::default().fg(t.dim)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    if inner.width < 2 || inner.height < 2 {
        return pop;
    }
    f.buffer_mut().set_style(inner, Style::default().bg(t.surface));

    let mut y = inner.y + 1;
    let body_bottom = inner.bottom().saturating_sub(1);
    let Some(server) = &app.upload else {
        f.buffer_mut().set_string(
            inner.x + 1,
            y,
            truncate("Upload server is not running.", inner.width.saturating_sub(2) as usize),
            Style::default().fg(t.dim).bg(t.surface),
        );
        return pop;
    };

    let target = app.focused_address().unwrap_or_else(|| "none".into());
    if y < body_bottom {
        let line = format!("Target: focused pane ({target}) · listening on {}", server.bind);
        f.buffer_mut().set_string(
            inner.x + 1,
            y,
            truncate(&line, inner.width.saturating_sub(2) as usize),
            Style::default().fg(t.muted).bg(t.surface),
        );
        y += 2;
    }
    if y < body_bottom {
        f.buffer_mut().set_string(
            inner.x + 1,
            y,
            truncate(&server.url, inner.width.saturating_sub(2) as usize),
            Style::default().fg(t.accent).bg(t.surface).add_modifier(Modifier::BOLD),
        );
        y += 2;
    }
    if y < body_bottom {
        f.buffer_mut().set_string(
            inner.x + 1,
            y,
            truncate(
                "URL copied to clipboard · open in browser to Cmd+V screenshots or drop files (max 8 MB).",
                inner.width.saturating_sub(2) as usize,
            ),
            Style::default().fg(t.foreground).bg(t.surface),
        );
        y += 2;
    }
    if y < body_bottom {
        let copy_label = " Copy URL (c) ";
        let stop_label = " Stop server (x) ";
        let mut bx = inner.x + 1;
        let cw = copy_label.width() as u16;
        if bx + cw <= inner.right() {
            let rect = Rect { x: bx, y, width: cw, height: 1 };
            let hovered = app.hover.is_some_and(|(hx, hy)| rect.contains((hx, hy).into()));
            let style = if hovered {
                Style::default().fg(t.foreground).bg(t.selected)
            } else {
                Style::default().fg(t.foreground).bg(t.hover)
            };
            f.buffer_mut().set_string(bx, y, copy_label, style);
            hits.push((Hit::UploadCopy, rect));
            bx += cw + 2;
        }
        let sw = stop_label.width() as u16;
        if bx + sw <= inner.right() {
            let rect = Rect { x: bx, y, width: sw, height: 1 };
            let hovered = app.hover.is_some_and(|(hx, hy)| rect.contains((hx, hy).into()));
            let style = if hovered {
                Style::default().fg(t.blocked).bg(t.selected)
            } else {
                Style::default().fg(t.blocked).bg(t.hover)
            };
            f.buffer_mut().set_string(bx, y, stop_label, style);
            hits.push((Hit::UploadStop, rect));
        }
        y += 2;
    }
    for rec in server.recent.iter().take(5) {
        if y >= body_bottom {
            break;
        }
        let (line, fg) = match &rec.error {
            Some(err) => (format!("✗ {}: {err}", rec.name), t.blocked),
            None => (format!("✓ {} -> {}", rec.name, rec.path), t.done),
        };
        f.buffer_mut().set_string(
            inner.x + 1,
            y,
            truncate(&line, inner.width.saturating_sub(2) as usize),
            Style::default().fg(fg).bg(t.surface),
        );
        y += 1;
    }
    if inner.bottom() > inner.y + 1 {
        let hint = " Esc hide (keeps running) · c copy URL · x stop server ";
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
        Ask::Mosh => "mosh",
        Ask::Rename(_) => "rename",
        Ask::WorktreeNew { .. } => "worktree",
        Ask::Commit { .. } => "commit",
        Ask::PutFile { .. } => "file",
        Ask::Goal { .. } => "goal",
        Ask::TerminalOpen => "terminal",
        Ask::Command(_) => "command",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::View;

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
        assert_eq!(truncate("hello", 0), "");
    }

    #[test]
    fn tail_of_tracks_cursor_column_around_multibyte_text() {
        let (shown, col) = tail_of("abcdef", 10, 3);
        assert_eq!(shown, "abcdef");
        assert_eq!(col, 3);
        let (shown, col) = tail_of("中文标题", 10, "中文".len());
        assert_eq!(shown, "中文标题");
        assert_eq!(col, 4);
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

    #[test]
    fn sidebar_divider_highlights_on_hover_and_drag_and_narrow_sidebar_clips() {
        let mut app = App::new();
        let tab = crate::workspace::Tab::new("t1", "", crate::layout::Pane {
            id: "p1".into(),
            terminal: "t1".into(),
            size: Default::default(),
            name: String::new(),
        });
        app.ws.add_space(crate::workspace::Space::new("s1", "very-long-space-name", "/repo", None, tab));
        let backend = ratatui::backend::TestBackend::new(100, 24);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");

        // Idle divider at x = 30 draws a hairline `│` in border color.
        terminal.draw(|f| draw(f, &mut app)).expect("draws");
        let t = app.theme_obj();
        let cell = &terminal.backend().buffer()[(30, 5)];
        assert_eq!(cell.symbol(), "│");
        assert_eq!(cell.fg, t.border);

        // Hover highlights it in accent color with a heavy bar `┃`.
        app.hover = Some((30, 5));
        terminal.draw(|f| draw(f, &mut app)).expect("draws hovered");
        let cell = &terminal.backend().buffer()[(30, 5)];
        assert_eq!(cell.symbol(), "┃");
        assert_eq!(cell.fg, t.accent);

        // Narrowed all the way to SIDEBAR_MIN_WIDTH: nothing in the sidebar
        // spills over the divider at x = 16, and every cell is painted.
        app.hover = None;
        app.sidebar_width = crate::app::SIDEBAR_MIN_WIDTH;
        terminal.draw(|f| draw(f, &mut app)).expect("draws narrow");
        let buf = terminal.backend().buffer();
        for y in 0..23 {
            assert_eq!(buf[(16, y)].symbol(), "│", "row {y} spilled over the sidebar divider");
        }
        for y in 0..24 {
            for x in 0..100 {
                assert_ne!(buf[(x, y)].bg, Color::Reset, "unpainted cell at ({x}, {y})");
            }
        }
    }

    #[test]
    fn every_overlay_and_panel_draws_safely_at_tiny_and_standard_sizes() {
        let mut base = App::new();
        let mut root = Node::pane("p1", "t1");
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        let mut tab = crate::workspace::Tab::new(
            "tb1",
            "one",
            crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
        );
        tab.root = root;
        base.ws.add_space(crate::workspace::Space::new("sp1", "repo", "/repo", None, tab));
        base.ws.active = Some("sp1".into());
        base.model.terminals.insert(
            "t1".into(),
            Terminal { address: "t1".into(), agent: "claude".into(), state: "working".into(), live: true, ..Default::default() },
        );
        for (w, h) in [(120, 36), (32, 12), (12, 6), (4, 3)] {
            for mode in 0..10 {
                let mut app = App::new();
                app.ws = base.ws.clone();
                app.model = base.model.clone();
                match mode {
                    0 => app.help = true,
                    1 => app.settings_open = true,
                    2 => app.open_prompt("Title", "hello", "hint", Ask::NewTab),
                    3 => app.confirm("Close?", "Everything ends.", crate::command::Action::new("app.quit")),
                    4 => app.palette = Some(crate::app::Palette { query: "split".into(), pick: 0, commands: true, show_earlier: false }),
                    5 => app.new_menu = Some(crate::app::NewMenu::new(|_| true)),
                    6 => app.menu = Some(Menu { title: "Pane".into(), items: vec![("Zoom".into(), crate::command::Action::new("pane.zoom"))], pick: 0, at: Rect { x: 2, y: 2, width: 20, height: 4 } }),
                    7 => {
                        app.panel = crate::app::Panel::Changes(crate::app::ChangesPanel {
                            folder: "/repo".into(),
                            machine: None,
                            changes: vec![crate::files::Change { status: "M".into(), path: "src/main.rs".into(), was: None, added: Some(2), removed: Some(1) }],
                            preview: Some(("src/main.rs".into(), "@@ -1,1 +1,2 @@\n a\n+b\n".into())),
                            error: None,
                        });
                        app.find = Some(("t1".into(), crate::app::Find { query: "abc".into(), matches: vec![], at: 0 }));
                    }
                    8 => {
                        app.upload_open = true;
                    }
                    _ => {
                        app.peek = Some(crate::app::Peek { address: "t1".into() });
                        app.toast = Some(crate::app::Toast { title: "agent needs you".into(), detail: "repo / 1".into(), address: "t1".into(), blocked: true, until: u64::MAX });
                    }
                }
                let backend = ratatui::backend::TestBackend::new(w, h);
                let mut terminal = ratatui::Terminal::new(backend).unwrap();
                terminal.draw(|f| draw(f, &mut app)).unwrap();
                if w >= 24 && h >= 10 {
                    let buf = terminal.backend().buffer();
                    for y in 0..h {
                        for x in 0..w {
                            assert_ne!(buf[(x, y)].bg, Color::Reset, "mode {mode} at {w}x{h} left ({x},{y}) Reset");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn zoomed_pane_fills_tab_area_and_hides_dividers() {
        let mut app = App::new();
        let mut root = Node::pane("p1", "t1");
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        let mut tab = crate::workspace::Tab::new(
            "tb1",
            "one",
            crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
        );
        tab.root = root;
        app.ws.add_space(crate::workspace::Space::new("sp1", "repo", "/repo", None, tab));
        app.ws.active = Some("sp1".into());
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let unzoomed_p1 = app.hits.iter().find(|(h, _)| *h == Hit::Pane("p1".into())).map(|(_, r)| *r).unwrap();
        assert!(app.hits.iter().any(|(h, _)| matches!(h, Hit::Divider(..))), "split draws divider");

        app.ws.spaces[0].tabs[0].zoomed = Some("p1".into());
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let zoomed_p1 = app.hits.iter().find(|(h, _)| *h == Hit::Pane("p1".into())).map(|(_, r)| *r).unwrap();
        assert!(zoomed_p1.width > unzoomed_p1.width * 3 / 2, "zoomed pane fills whole width: {unzoomed_p1:?} -> {zoomed_p1:?}");
        assert!(!app.hits.iter().any(|(h, _)| matches!(h, Hit::Divider(..))), "zoomed tab hides dividers");
    }

    #[test]
    fn pane_header_draws_thin_hairline_for_focused_and_unfocused_panes() {
        let mut app = App::new();
        let mut root = Node::pane("p1", "t1");
        root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
        let mut tab = crate::workspace::Tab::new(
            "tb1",
            "one",
            crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
        );
        tab.root = root;
        tab.focused = Some("p1".into());
        app.ws.add_space(crate::workspace::Space::new("sp1", "repo", "/repo", None, tab));
        app.ws.active = Some("sp1".into());

        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        let t = app.theme_obj();
        let p1_hdr = app.hits.iter().find(|(h, _)| *h == Hit::PaneHeader("p1".into())).map(|(_, r)| *r).unwrap();
        let p2_hdr = app.hits.iter().find(|(h, _)| *h == Hit::PaneHeader("p2".into())).map(|(_, r)| *r).unwrap();
        let buf = terminal.backend().buffer();

        // Each pane is a card: the focused one's frame is the accent ring, the
        // other's the hairline, and the rule under each header matches its
        // frame so the header reads as a band inside the card.
        assert_eq!(buf[(p1_hdr.x - 1, p1_hdr.y - 1)].symbol(), "╭");
        assert_eq!(buf[(p1_hdr.x - 1, p1_hdr.y - 1)].fg, t.accent);
        assert_eq!(buf[(p2_hdr.x - 1, p2_hdr.y - 1)].symbol(), "╭");
        assert_eq!(buf[(p2_hdr.x - 1, p2_hdr.y - 1)].fg, t.border);

        for x in p1_hdr.x..p1_hdr.right() {
            let cell = &buf[(x, p1_hdr.y + 1)];
            assert_eq!(cell.symbol(), "─");
            assert_eq!(cell.fg, t.accent);
            assert_eq!(cell.bg, t.background);
        }
        // The canvas between the two cards is the split divider's hit area,
        // and nothing is painted over either pane on it.
        let gap = p2_hdr.x - 2;
        assert_eq!(buf[(gap, p2_hdr.y)].bg, t.canvas, "the gutter is canvas, not a drawn line");
        assert!(app.hits.iter().any(|(h, r)| matches!(h, Hit::Divider(..)) && r.x == gap && r.width == 1));

        for x in p2_hdr.x..p2_hdr.right() {
            let cell = &buf[(x, p2_hdr.y + 1)];
            assert_eq!(cell.symbol(), "─");
            assert_eq!(cell.fg, t.border);
            assert_eq!(cell.bg, t.background);
        }

        // The sidebar's brand row starts one row down, with a hairline under
        // it, and the section divider draws the same thin `─` on `chrome`.
        for x in 0..app.sidebar_width {
            let top_rule = &buf[(x, 2)];
            assert_eq!(top_rule.symbol(), "─");
            assert_eq!(top_rule.fg, t.border);
            assert_eq!(top_rule.bg, t.chrome);
        }
        let section_rules = (3..28u16)
            .filter(|&y| (0..app.sidebar_width).all(|x| {
                let c = &buf[(x, y)];
                c.symbol() == "─" && c.fg == t.border && c.bg == t.chrome
            }))
            .count();
        assert_eq!(section_rules, 1, "sidebar spaces/agents divider should draw a thin `─` rule");
        // The two sections are named, as the app labels them.
        assert_eq!(buf[(1, 3)].symbol(), "S", "the spaces section is titled");
        assert_eq!(buf[(1, 3)].fg, t.dim);
        let agents_title = (3..28u16).find(|&y| (1..8u16).any(|x| buf[(x, y)].symbol() == "A")).unwrap();
        assert_eq!(
            (0..6).map(|x| buf[(1 + x, agents_title)].symbol().to_string()).collect::<String>(),
            "Agents"
        );
    }

    #[test]
    fn agents_panel_sits_directly_below_machines_and_shifts_down_as_they_grow() {
        let mut app = App::new();
        let make_space = |id: &str, name: &str, machine: Option<&str>| {
            let tab = crate::workspace::Tab::new(
                &format!("tb-{id}"),
                "",
                crate::layout::Pane {
                    id: format!("p-{id}"),
                    terminal: String::new(),
                    size: Default::default(),
                    name: String::new(),
                },
            );
            crate::workspace::Space::new(id, name, "/repo", machine.map(str::to_owned), tab)
        };
        app.ws.add_space(make_space("s1", "one", None));
        // Add 18 working agents so we can confirm the reclaimed space actually
        // renders more agent rows than a fixed 50/50 split would allow.
        for i in 0..18 {
            let addr = format!("t{i}");
            app.model.terminals.insert(
                addr.clone(),
                Terminal {
                    address: addr,
                    agent: "claude".into(),
                    state: "working".into(),
                    live: true,
                    ..Default::default()
                },
            );
        }

        let backend = ratatui::backend::TestBackend::new(120, 34);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        let render_positions = |terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, app: &mut App| {
            terminal.draw(|f| draw(f, app)).unwrap();
            let agents_y = app.hits.iter().find(|(h, _)| *h == Hit::AgentsSort).map(|(_, r)| r.y);
            let drawn_agents = app.hits.iter().filter(|(h, _)| matches!(h, Hit::AgentRow(_))).count();
            (agents_y, drawn_agents)
        };

        // The brand row is at 1, its rule at 2; 1 machine ("This computer") +
        // 1 space = rows 3, 4; divider at 5, Agents header at 6, all 18 fit.
        let (ag1, count1) = render_positions(&mut terminal, &mut app);
        assert_eq!(ag1, Some(8), "agents panel should start right under the divider below the last space");
        assert_eq!(count1, 18, "all 18 agents should fit with reclaimed space");

        // Adding an empty connected machine adds 2 rows (machine header + "+ New space there").
        app.model.machines.insert(
            "vps".into(),
            crate::model::Machine {
                name: "vps".into(),
                state: "connected".into(),
                host: "vps.example".into(),
                version: String::new(),
                target: "vps".into(),
                via: false,
                temporary: false,
                keeps_running_after_logout: None,
                why: None,
            },
        );
        let (ag2, _) = render_positions(&mut terminal, &mut app);
        assert_eq!(ag2, Some(10), "adding an empty machine shifts Agents down by 2 rows (header + New space there)");

        // Adding a space on "vps" replaces its "+ New space there" row (+0 net rows),
        // and adding a machine needing login adds 2 rows (header + login hint).
        app.ws.add_space(make_space("s2", "remote", Some("vps")));
        app.model.machines.insert(
            "box".into(),
            crate::model::Machine {
                name: "box".into(),
                state: "needs_login".into(),
                host: "box.example".into(),
                version: String::new(),
                target: "box".into(),
                via: false,
                temporary: false,
                keeps_running_after_logout: None,
                why: None,
            },
        );
        let (ag3, _) = render_positions(&mut terminal, &mut app);
        assert_eq!(ag3, Some(12), "replacing empty row with a space and adding needs_login machine shifts Agents down by 2 rows");

        // Folding "box" hides its login hint and moves Agents back up by 1 row.
        app.folded.insert("box".into());
        let (ag4, _) = render_positions(&mut terminal, &mut app);
        assert_eq!(ag4, Some(11), "folding a machine reclaims its rows for Agents");

        // Many spaces cap the top section at ~60% of the sidebar when both sections
        // overflow so Agents retains its ~40% floor.
        app.folded.clear();
        for i in 0..20 {
            app.ws.add_space(make_space(&format!("extra{i}"), &format!("extra{i}"), None));
        }
        let (ag5, count5) = render_positions(&mut terminal, &mut app);
        // Window height 34 -> 33 above status -> 31 visible rows -> agents floor = 12 -> max spaces = 19 -> divider at 21 -> Agents at 22.
        assert_eq!(ag5, Some(23), "spaces section caps at ~60% of the sidebar when both overflow");
        assert!(count5 >= 8, "agents panel retains its ~40% floor when spaces overflow: {count5}");

        // Hiding the agents panel lets spaces use the full sidebar with no section divider.
        app.agents_open = false;
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let t = app.theme_obj();
        let buf = terminal.backend().buffer();
        // The brand rule at row 2 is the only `─` rule; the section divider
        // below the spaces is gone with the agents panel.
        let section_rules = (3..33u16)
            .filter(|&y| {
                (0..app.sidebar_width).all(|x| {
                    let c = &buf[(x, y)];
                    c.symbol() == "─" && c.fg == t.border && c.bg == t.chrome
                })
            })
            .count();
        assert_eq!(section_rules, 0, "no stray section divider when agents panel is hidden");
        assert!(
            app.hits.iter().filter(|(h, _)| matches!(h, Hit::Space(_))).count() > 19,
            "spaces can use the full sidebar height when agents panel is hidden"
        );
    }

    #[test]
    fn space_nests_working_agents_and_terminals_folds_jumps_and_scrolls() {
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
        // sp1: blocked agent, working agent (+ sub-agent), working terminal, idle shell, done agent.
        let mut sp1 = crate::workspace::Space::new("sp1", "hctui", "/code/hctui", None, make_tab("tb1", "Approve", "t-blk"));
        sp1.tabs.push(make_tab("tb2", "Refactor", "t-work"));
        sp1.tabs.push(make_tab("tb3", "", "t-cmd"));
        sp1.tabs.push(make_tab("tb4", "", "t-sh"));
        sp1.tabs.push(make_tab("tb5", "Docs", "t-done"));
        // sp2: one working agent + one recent idle agent + one old idle agent.
        let mut sp2 = crate::workspace::Space::new("sp2", "api-gw", "/code/api-gw", None, make_tab("tb6", "Fix route", "t-gw"));
        sp2.tabs.push(make_tab("tb7", "Lint", "t-rec"));
        sp2.tabs.push(make_tab("tb8", "Setup", "t-idle"));
        app.ws.add_space(sp1);
        app.ws.add_space(sp2);
        app.ws.active = Some("sp1".into());
        app.space_branches.insert("sp1".into(), "feat/sidebar".into());
        app.space_branches.insert("sp2".into(), "main".into());

        let mk_agent = |addr: &str, prog: &str, state: &str, age_ms: u64| Terminal {
            address: addr.into(),
            agent: prog.into(),
            state: state.into(),
            live: true,
            status_ms: now.saturating_sub(age_ms),
            created_ms: now.saturating_sub(age_ms),
            turn: 1,
            ..Default::default()
        };
        app.model.terminals.insert("t-blk".into(), mk_agent("t-blk", "claude", "blocked", 60_000));
        app.model.terminals.insert("t-work".into(), mk_agent("t-work", "codex", "working", 120_000));
        let mut sub = mk_agent("t-sub", "claude", "working", 30_000);
        sub.parent = Some("t-work".into());
        sub.title = "explore".into();
        app.model.terminals.insert("t-sub".into(), sub);
        app.model.terminals.insert("t-done".into(), mk_agent("t-done", "claude", "done", 180_000));
        app.model.terminals.insert("t-gw".into(), mk_agent("t-gw", "gemini", "working", 90_000));
        app.model.terminals.insert("t-rec".into(), mk_agent("t-rec", "claude", "idle", 20 * 60 * 1000));
        app.model.terminals.insert("t-idle".into(), mk_agent("t-idle", "codex", "idle", 5 * 60 * 60 * 1000));
        app.model.terminals.insert(
            "t-cmd".into(),
            Terminal {
                address: "t-cmd".into(),
                live: true,
                pid: Some(100),
                argv: vec!["fish".into()],
                foreground: Some(crate::model::Foreground {
                    pid: 222,
                    name: "cargo".into(),
                    argv: vec!["cargo".into(), "test".into()],
                    cwd: "/code/hctui".into(),
                }),
                foreground_ms: now.saturating_sub(60_000),
                created_ms: now.saturating_sub(300_000),
                ..Default::default()
            },
        );
        app.model.terminals.insert(
            "t-sh".into(),
            Terminal {
                address: "t-sh".into(),
                live: true,
                pid: Some(101),
                argv: vec!["fish".into()],
                foreground: Some(crate::model::Foreground {
                    pid: 101,
                    name: "fish".into(),
                    argv: vec!["fish".into()],
                    cwd: "/code/hctui".into(),
                }),
                ..Default::default()
            },
        );

        let backend = ratatui::backend::TestBackend::new(120, 36);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        // 1. Spaces section nests ONLY working tabs (tb2 with working agent, tb3 with working command)
        //    under sp1, and tb6 under sp2; blocked, done, and idle shell tabs stay out of Spaces.
        assert_eq!(
            app.sidebar_rows,
            vec![
                Hit::MachineHeader(None),
                Hit::Space("sp1".into()),
                Hit::SpaceTab("tb2".into()),
                Hit::SpaceTab("tb3".into()),
                Hit::Space("sp2".into()),
                Hit::SpaceTab("tb6".into()),
            ]
        );
        // 2. Agents panel lists Needs you, Done, Recently, Working, Idle: the
        //    working agents also show here even though their tabs nest under spaces.
        assert_eq!(
            app.agents_rows,
            vec![
                Hit::FoldGroup("sec-4".into()),
                Hit::AgentRow("t-blk".into()),
                Hit::FoldGroup("sec-3".into()),
                Hit::AgentRow("t-done".into()),
                Hit::FoldGroup("sec-recent".into()),
                Hit::AgentRow("t-rec".into()),
                Hit::FoldGroup("sec-2".into()),
                Hit::AgentRow("t-gw".into()),
                Hit::AgentRow("t-work".into()),
                Hit::SubRow("t-sub".into()),
                Hit::FoldGroup("sec-1".into()),
                Hit::AgentRow("t-idle".into()),
            ]
        );

        // 3. Clicking anywhere on the sp1 space row (not just the right chevron) folds and unfolds its working tabs.
        let agents_y_before = app.hits.iter().find(|(h, _)| *h == Hit::AgentsSort).unwrap().1.y;
        let sp1_row = app.hits.iter().find(|(h, _)| *h == Hit::Space("sp1".into())).unwrap().1;
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: sp1_row.x + 4,
            row: sp1_row.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert!(app.folded_spaces.contains("sp1"), "clicking space row folds its working tabs");
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let agents_y_after = app.hits.iter().find(|(h, _)| *h == Hit::AgentsSort).unwrap().1.y;
        assert_eq!(agents_y_before - agents_y_after, 2, "folding 2 working tab rows moves Agents up by 2 rows");
        assert!(!app.hits.iter().any(|(h, _)| *h == Hit::SpaceTab("tb3".into())));

        // Clicking the space row again unfolds it back.
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: sp1_row.x + 4,
            row: sp1_row.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert!(!app.folded_spaces.contains("sp1"), "clicking space row again unfolds it");
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.hits.iter().any(|(h, _)| *h == Hit::SpaceTab("tb3".into())));

        // Clicking the right fold chevron on sp2 folds sp2 WITHOUT switching active space away from sp1.
        let fold_sp2 = app.hits.iter().find(|(h, _)| *h == Hit::FoldSpace("sp2".into())).unwrap().1;
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: fold_sp2.x,
            row: fold_sp2.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert!(app.folded_spaces.contains("sp2"));
        assert_eq!(app.ws.active.as_deref(), Some("sp1"), "clicking chevron keeps active space unchanged");
        app.folded_spaces.remove("sp2");

        // 4. Spacebar in Focus::Sidebar also folds and unfolds sp1.
        app.focus = Focus::Sidebar;
        app.sidebar_cursor = Some(Hit::Space("sp1".into()));
        app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char(' '), crossterm::event::KeyModifiers::NONE), None);
        assert!(app.folded_spaces.contains("sp1"));
        app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char(' '), crossterm::event::KeyModifiers::NONE), None);
        assert!(!app.folded_spaces.contains("sp1"));
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.hits.iter().any(|(h, _)| *h == Hit::SpaceTab("tb3".into())));

        // Clicking a quiet space (no working tabs) switches to it without marking it folded.
        let quiet = crate::workspace::Space::new("sp-quiet", "docs", "/code/docs", None, make_tab("tb-q", "", "t-sh"));
        app.ws.add_space(quiet);
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let quiet_row = app.hits.iter().find(|(h, _)| *h == Hit::Space("sp-quiet".into())).unwrap().1;
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: quiet_row.x + 4,
            row: quiet_row.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert_eq!(app.ws.active.as_deref(), Some("sp-quiet"));
        assert!(!app.folded_spaces.contains("sp-quiet"), "quiet space is not spuriously marked folded");
        app.ws.spaces.pop();
        app.ws.active = Some("sp1".into());
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        // Clicking a working terminal tab row focuses it and switches to that tab.
        let cmd_rect = app.hits.iter().find(|(h, _)| *h == Hit::SpaceTab("tb3".into())).unwrap().1;
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: cmd_rect.x + 4,
            row: cmd_rect.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert_eq!(app.focused_address().as_deref(), Some("t-cmd"));
        assert_eq!(app.focus, Focus::Pane);

        // Clicking a working tab in another space (tb6 in sp2) switches space and tab.
        let gw_rect = app.hits.iter().find(|(h, _)| *h == Hit::SpaceTab("tb6".into())).unwrap().1;
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: gw_rect.x + 4,
            row: gw_rect.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert_eq!(app.ws.active.as_deref(), Some("sp2"));
        assert_eq!(app.focused_address().as_deref(), Some("t-gw"));

        // 5. Scrolling on a short window draws a scrollbar and leaves zero unpainted cells.
        let short_backend = ratatui::backend::TestBackend::new(100, 12);
        let mut short_term = ratatui::Terminal::new(short_backend).unwrap();
        app.focus = Focus::Sidebar;
        app.sidebar_cursor = Some(Hit::SpaceTab("tb6".into()));
        app.sidebar_scroll_follow = true;
        short_term.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.sidebar_scroll > 0, "keyboard cursor at bottom scrolls spaces viewport");
        let buf = short_term.backend().buffer();
        let sb_col = app.sidebar_width - 1;
        let spaces_rect = app.spaces_rect.unwrap();
        let has_thumb = (spaces_rect.y..spaces_rect.bottom()).any(|y| buf[(sb_col, y)].symbol() == "▐");
        assert!(has_thumb, "overflowing spaces section draws a scrollbar thumb");
        for y in 0..12 {
            for x in 0..100 {
                assert_ne!(buf[(x, y)].bg, Color::Reset, "unpainted cell at ({x}, {y})");
            }
        }
    }

    #[test]
    fn empty_machine_shows_new_space_there_and_machine_plus_targets_its_own_machine() {
        let mut app = App::new();
        app.model.machines.insert(
            "devbox".into(),
            crate::model::Machine {
                name: "devbox".into(),
                state: "connected".into(),
                host: "devbox.lan".into(),
                version: String::new(),
                target: "devbox".into(),
                via: false,
                temporary: false,
                keeps_running_after_logout: None,
                why: None,
            },
        );
        let tab = crate::workspace::Tab::new(
            "tb1",
            "",
            crate::layout::Pane { id: "p1".into(), terminal: "devbox/t1".into(), size: Default::default(), name: String::new() },
        );
        app.ws.add_space(crate::workspace::Space::new(
            "devbox/sp1",
            "gateway",
            "/data00/codes/gateway",
            Some("devbox".into()),
            tab,
        ));
        app.ws.active = Some("devbox/sp1".into());

        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        // 1. This computer has 0 spaces while devbox has 1 space: "+ New space there" appears under This computer.
        let screen: String = (0..10u16)
            .map(|y| (0..app.sidebar_width).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(screen.contains("+ New space there"), "empty machine renders + New space there:\n{screen}");
        // The row is indented into the machine's group, under the spaces' names,
        // rather than starting at the sidebar's edge like a global item.
        let local_header_y = app.hits.iter().find(|(h, _)| *h == Hit::MachineHeader(None)).unwrap().1.y;
        let empty_line: String = (0..app.sidebar_width)
            .map(|x| terminal.backend().buffer()[(x, local_header_y + 1)].symbol())
            .collect();
        assert!(
            empty_line.trim_start().starts_with("+ New space there"),
            "empty row starts with the label:\n{empty_line:?}"
        );
        assert_eq!(
            empty_line.find('+'),
            Some(3),
            "empty row is indented under the machine, not at the sidebar edge:\n{empty_line:?}"
        );
        assert_eq!(
            app.sidebar_rows,
            vec![
                Hit::MachineHeader(None),
                Hit::NewSpaceOn(None),
                Hit::MachineHeader(Some("devbox".into())),
                Hit::Space("devbox/sp1".into()),
            ]
        );

        // 2. Clicking `+` on This computer's header hits NewSpaceOn(None) (not MachineHeader)
        //    and opens the local New space dialog WITHOUT prefilling devbox's remote path.
        let local_plus = app
            .hits
            .iter()
            .find(|(h, r)| *h == Hit::NewSpaceOn(None) && r.y == local_header_y)
            .map(|(_, r)| *r)
            .expect("This computer header `+` hit");
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: local_plus.x,
            row: local_plus.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert!(!app.folded.contains(""), "clicking + must not fold This computer");
        let prompt = app.prompt.as_ref().expect("New space prompt opened for This computer");
        assert_eq!(prompt.kind, Ask::NewSpace(None));
        assert_eq!(prompt.text, "", "This computer dialog must not prefill remote devbox path");
        app.prompt = None;

        // 3. Clicking `+ New space there` under This computer also opens local New space without devbox path.
        let empty_row = app
            .hits
            .iter()
            .find(|(h, r)| *h == Hit::NewSpaceOn(None) && r.y == local_header_y + 1)
            .map(|(_, r)| *r)
            .expect("+ New space there row hit");
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: empty_row.x + 2,
            row: empty_row.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        let prompt = app.prompt.as_ref().expect("New space prompt opened from + New space there");
        assert_eq!(prompt.kind, Ask::NewSpace(None));
        assert_eq!(prompt.text, "", "empty local machine must not inherit devbox path");
        app.prompt = None;

        // 4. Clicking `+` on devbox's header hits NewSpaceOn(Some("devbox")) and prefills devbox's active folder.
        let devbox_header_y = app.hits.iter().find(|(h, _)| *h == Hit::MachineHeader(Some("devbox".into()))).unwrap().1.y;
        let devbox_plus = app
            .hits
            .iter()
            .find(|(h, r)| *h == Hit::NewSpaceOn(Some("devbox".into())) && r.y == devbox_header_y)
            .map(|(_, r)| *r)
            .expect("devbox header `+` hit");
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: devbox_plus.x,
            row: devbox_plus.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        let prompt = app.prompt.as_ref().expect("New space prompt opened for devbox");
        assert_eq!(prompt.kind, Ask::NewSpace(Some("devbox".into())));
        assert_eq!(prompt.title, "New space on devbox");
        assert_eq!(prompt.text, "/data00/codes/gateway");
    }

    #[test]
    fn wrap_display_handles_cjk_and_ascii_boundaries_safely() {
        assert_eq!(wrap_display("hello world foo bar", 10, 2), vec!["hello", "world foo…"]);
        assert_eq!(wrap_display("修复侧边栏点击折叠误触发问题", 10, 2), vec!["修复侧边栏", "点击折叠…"]);
        assert_eq!(wrap_display("311 项单测与 clippy 零告警", 30, 3), vec!["311 项单测与 clippy 零告警"]);
        assert!(wrap_display("中文", 1, 2).is_empty(), "single char wider than width never loops");
        assert!(wrap_display("hello", 10, 0).is_empty());
    }

    #[test]
    fn context_preview_card_follows_hover_and_keyboard_without_switching_workspace_and_fits_bounds() {
        let mut app = App::new();
        let now = crate::app::now_ms();
        let mk_tab = |id: &str, term: &str| {
            crate::workspace::Tab::new(
                id,
                "",
                crate::layout::Pane { id: format!("p-{id}"), terminal: term.into(), size: Default::default(), name: String::new() },
            )
        };
        let mut sp1 = crate::workspace::Space::new("sp1", "hctui", "/data00/codes/hctui", None, mk_tab("tb1", "t-work"));
        sp1.tabs.push(mk_tab("tb2", "t-done"));
        sp1.tabs.push(mk_tab("tb3", "t-plain"));
        let sp2 = crate::workspace::Space::new("sp2", "billing", "/data00/codes/billing", None, mk_tab("tb4", "t-blk"));
        app.ws.add_space(sp1);
        app.ws.add_space(sp2);
        app.ws.active = Some("sp1".into());
        app.space_branches.insert("sp1".into(), "feat/context-card".into());
        app.space_branches.insert("sp2".into(), "fix/invoice-lock".into());

        let mut work = Terminal {
            address: "t-work".into(),
            agent: "claude".into(),
            state: "working".into(),
            live: true,
            cwd: "/data00/codes/hctui".into(),
            status_ms: now - 120_000,
            turn: 2,
            ..Default::default()
        };
        work.labels.insert(crate::model::LABEL_GOAL.into(), "实现上下文预览卡".into());
        work.labels.insert(crate::model::LABEL_SUMMARY.into(), "正在编写 UI 渲染与单测".into());

        let mut done = Terminal {
            address: "t-done".into(),
            agent: "claude".into(),
            state: "done".into(),
            live: true,
            cwd: "/data00/codes/hctui".into(),
            status_ms: now - 180_000,
            turn: 3,
            ..Default::default()
        };
        done.labels.insert(crate::model::LABEL_GOAL.into(), "修复拖拽排序误触发".into());
        done.labels.insert(crate::model::LABEL_SUMMARY.into(), "311 项单测与 clippy 零告警，已提 PR #8".into());

        let mut blk = Terminal {
            address: "t-blk".into(),
            agent: "codex".into(),
            state: "blocked".into(),
            live: true,
            cwd: "/data00/codes/billing".into(),
            status_ms: now - 60_000,
            turn: 1,
            ..Default::default()
        };
        blk.labels.insert(crate::model::LABEL_GOAL.into(), "排查账单锁冲突".into());
        blk.labels.insert(crate::model::LABEL_SUMMARY.into(), "需要确认是否允许在线重建索引？".into());

        let plain = Terminal {
            address: "t-plain".into(),
            agent: "claude".into(),
            state: "idle".into(),
            live: true,
            cwd: "/data00/codes/hctui".into(),
            status_ms: now - 3 * 60 * 60 * 1000,
            ..Default::default()
        };

        for t in [work, done, blk, plain] {
            app.model.terminals.insert(t.address.clone(), t);
        }

        let buf_text = |buf: &Buffer| -> String {
            let mut out = String::new();
            for y in 0..buf.area.height {
                let mut x = 0u16;
                while x < buf.area.width {
                    let sym = buf[(x, y)].symbol();
                    out.push_str(sym);
                    x = x.saturating_add((sym.width() as u16).max(1));
                }
                out.push('\n');
            }
            out
        };

        let backend = ratatui::backend::TestBackend::new(120, 32);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        // No hover and focus is Pane -> no context preview card yet, while Pane header shows working goal.
        let initial = buf_text(terminal.backend().buffer());
        assert!(!initial.contains("311 项单测与 clippy 零告警"), "no card before hover/select");
        assert!(initial.contains("claude") && initial.contains("实现上下文预览卡"), "pane header shows program + soft goal");

        // Hover over the Done agent row in the Agents panel -> card pops up WITHOUT switching active space/pane.
        let done_row = app.hits.iter().find(|(h, _)| *h == Hit::AgentRow("t-done".into())).unwrap().1;
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Moved,
            column: done_row.x + 5,
            row: done_row.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert_eq!(app.ws.active.as_deref(), Some("sp1"));
        assert_eq!(app.focused_address().as_deref(), Some("t-work"), "hover never steals active pane");
        let hovered = buf_text(terminal.backend().buffer());
        assert!(hovered.contains("● Done"), "shows Done badge: {hovered}");
        assert!(hovered.contains("修复拖拽排序误触发"), "shows Goal");
        assert!(hovered.contains("311 项单测与 clippy"), "shows Summary");
        assert!(hovered.contains("⎇ feat/context-card"), "shows git branch anchor");
        assert!(hovered.contains("Enter / Click"), "shows shortcut hint");
        // Verify selected row itself is NOT overwritten by the card (card sits right of sidebar divider).
        let buf = terminal.backend().buffer();
        assert_eq!(buf[(app.sidebar_width, done_row.y)].symbol(), "│", "sidebar divider stays intact");

        // Keyboard focus in Agents -> Up/Down selects Needs you agent without switching workspace.
        app.focus = Focus::Agents;
        app.sidebar_cursor = Some(Hit::AgentRow("t-blk".into()));
        app.preview_from_cursor = true;
        app.preview_suppressed = false;
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert_eq!(app.ws.active.as_deref(), Some("sp1"), "keyboard focus in Agents does not switch space");
        let kb = buf_text(terminal.backend().buffer());
        assert!(kb.contains("◉ Needs you"), "shows Needs you badge");
        assert!(kb.contains("排查账单锁冲突"), "shows blocked agent goal");
        assert!(kb.contains("需要确认是否允许在线重建索引"), "shows waiting question");
        assert!(kb.contains("⎇ fix/invoice-lock"), "shows blocked agent branch");

        // Agent without any context renders NO preview card.
        app.sidebar_cursor = Some(Hit::AgentRow("t-plain".into()));
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let no_ctx = buf_text(terminal.backend().buffer());
        assert!(!no_ctx.contains("Enter / Click"), "agent without context shows no card");

        // Clicking an agent row suppresses lingering hover preview until pointer moves again.
        app.focus = Focus::Pane;
        app.preview_from_cursor = false;
        app.hover = Some((done_row.x + 5, done_row.y));
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: done_row.x + 5,
            row: done_row.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert!(app.preview_suppressed);
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(!buf_text(terminal.backend().buffer()).contains("Enter / Click"), "clicking suppresses card");

        // Boundary sizes (narrow & tiny): renders safely with zero unpainted cells and zero panics.
        app.focus = Focus::Agents;
        app.sidebar_cursor = Some(Hit::AgentRow("t-done".into()));
        app.preview_from_cursor = true;
        app.preview_suppressed = false;
        for (w, h) in [(100, 26), (52, 18), (38, 14), (24, 10), (12, 6), (4, 3)] {
            let mut small = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            small.draw(|f| draw(f, &mut app)).unwrap();
            if w >= 24 && h >= 10 {
                let b = small.backend().buffer();
                for y in 0..h {
                    let mut x = 0u16;
                    while x < w {
                        let cell = &b[(x, y)];
                        assert_ne!(cell.bg, Color::Reset, "unpainted cell at ({x},{y}) for {w}x{h}");
                        x = x.saturating_add((cell.symbol().width() as u16).max(1));
                    }
                }
            }
        }
    }

    #[test]
    fn toast_includes_task_goal_and_summary_and_updates_on_label_event() {
        let mut app = App::new();
        app.sounds = false;
        let mk_tab = |id: &str, term: &str| {
            crate::workspace::Tab::new(
                id,
                "",
                crate::layout::Pane { id: format!("p-{id}"), terminal: term.into(), size: Default::default(), name: String::new() },
            )
        };
        let mut sp = crate::workspace::Space::new("sp1", "hctui", "/repo", None, mk_tab("tb1", "t1"));
        sp.tabs.push(mk_tab("tb2", "t2"));
        app.ws.add_space(sp);
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert("t1".into(), Terminal { address: "t1".into(), agent: "claude".into(), state: "working".into(), live: true, ..Default::default() });
        let mut t2 = Terminal { address: "t2".into(), agent: "claude".into(), state: "done".into(), live: true, turn: 2, ..Default::default() };
        t2.labels.insert(crate::model::LABEL_GOAL.into(), "补齐单测覆盖".into());
        app.model.terminals.insert("t2".into(), t2);

        // Background agent finishes -> toast carries goal immediately.
        app.alert_for("t2", true);
        let toast = app.toast.as_ref().expect("done toast raised");
        assert!(!toast.blocked);
        assert_eq!(toast.title, "补齐单测覆盖 finished");

        // Stop hook writes `hctui.summary` right afterward -> live toast updates in place!
        app.message(crate::core::Msg::Notification(serde_json::json!({
            "method": "event",
            "params": {
                "terminal": "t2",
                "type": "labels",
                "data": {
                    "labels": {
                        "hctui.goal": "补齐单测覆盖",
                        "hctui.summary": "新增 18 项测试全部通过"
                    }
                }
            }
        })));
        let toast = app.toast.as_ref().expect("toast preserved");
        assert_eq!(toast.title, "补齐单测覆盖 finished");
        assert!(toast.detail.contains("新增 18 项测试全部通过"), "detail: {}", toast.detail);
        assert!(toast.detail.contains("hctui"), "space anchor included: {}", toast.detail);

        // Draw toast and verify rendered text and clickable Hit::Toast.
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buf = terminal.backend().buffer();
        let mut last_row = String::new();
        let mut x = 0u16;
        while x < 120 {
            let sym = buf[(x, 23)].symbol();
            last_row.push_str(sym);
            x = x.saturating_add((sym.width() as u16).max(1));
        }
        assert!(last_row.contains("补齐单测覆盖 finished"), "toast title drawn: {last_row}");
        assert!(last_row.contains("新增 18 项测试全部通过"), "toast detail drawn: {last_row}");
        assert!(app.hits.iter().any(|(h, _)| *h == Hit::Toast));
    }

    /// The app draws a terminal on the theme's `background`, not on the
    /// emulator's own default: a blank cell of the grid is the pane's floor,
    /// so the pane reads as one plane instead of a lighter block inside it.
    #[test]
    fn a_terminal_draws_on_the_themes_background_and_gives_its_text_the_themes_color() {
        let mut app = App::new();
        app.sidebar_open = false;
        let pane = crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() };
        app.ws.add_space(crate::workspace::Space::new("sp1", "hctui", "/repo", None, crate::workspace::Tab::new("tb1", "", pane)));
        app.ws.active = Some("sp1".into());
        app.model.terminals.insert("t1".into(), Terminal { address: "t1".into(), live: true, ..Default::default() });
        let mut view = View::new("t1", 80, 24);
        view.screen.write(b"\x1b[Hhi");
        app.views.insert("t1".into(), view);

        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let t = app.theme_obj();
        let buf = terminal.backend().buffer();
        let grid = app.hits.iter().find(|(h, _)| *h == Hit::Pane("p1".into())).map(|(_, r)| *r).unwrap();

        // A blank cell on the grid's first row, past the typed text, is the theme's floor.
        let blank = &buf[(grid.x + 5, grid.y)];
        assert_eq!(blank.bg, t.background, "the terminal's floor is the theme's background");
        assert_ne!(blank.bg, Color::Rgb(0x28, 0x2c, 0x34), "not the emulator's own default");

        // The screen was told the theme's default text, so the emulator answers
        // a program's color query with the theme's, not its built-in white.
        let (fg, bg) = app.views.get_mut("t1").unwrap().screen.display_colors();
        assert_eq!(bg, crate::theme::rgb(t.background));
        assert_eq!(fg, crate::theme::rgb(t.terminal_foreground));

        // Changing the theme recolors a screen that is already made.
        app.theme = "moss".into();
        app.apply_terminal_colors();
        let (fg, bg) = app.views.get_mut("t1").unwrap().screen.display_colors();
        assert_eq!(bg, crate::theme::rgb(crate::theme::MOSS.background), "the next theme's floor");
        assert_eq!(fg, crate::theme::rgb(crate::theme::MOSS.terminal_foreground), "the next theme's text");
    }

    #[test]
    fn pane_header_preserves_program_name_shows_soft_goal_and_degrades_gracefully_when_narrow() {
        let mut app = App::new();
        app.sidebar_open = false;
        let pane = crate::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() };
        app.ws.add_space(crate::workspace::Space::new("sp1", "hctui", "/repo", None, crate::workspace::Tab::new("tb1", "", pane)));
        app.ws.active = Some("sp1".into());
        let mut t1 = Terminal {
            address: "t1".into(),
            agent: "claude".into(),
            state: "working".into(),
            live: true,
            cwd: "/data00/codes/hctui".into(),
            ..Default::default()
        };
        t1.labels.insert(crate::model::LABEL_GOAL.into(), "重构侧边栏预览卡与提示".into());
        app.model.terminals.insert("t1".into(), t1);

        let header_line = |app: &mut App, w: u16| -> String {
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, 12)).unwrap();
            terminal.draw(|f| draw(f, app)).unwrap();
            let hdr = app.hits.iter().find(|(h, _)| *h == Hit::PaneHeader("p1".into())).unwrap().1;
            let buf = terminal.backend().buffer();
            let mut line = String::new();
            let mut x = hdr.x;
            while x < hdr.right() {
                let sym = buf[(x, hdr.y)].symbol();
                line.push_str(sym);
                x = x.saturating_add((sym.width() as u16).max(1));
            }
            line
        };

        // Wide pane: program name, soft task goal, folder, status and buttons all fit cleanly.
        let wide = header_line(&mut app, 100);
        assert!(wide.contains("claude"), "preserves program name: {wide}");
        assert!(wide.contains("重构侧边栏预览卡与提示"), "softly displays task goal: {wide}");
        assert!(wide.contains("/data00/codes/hctui"), "keeps folder when wide: {wide}");
        assert!(wide.contains("◐ working") && wide.contains("⊟ ⊞ ⤢ ×"), "status and buttons intact: {wide}");

        // Narrow pane: omits folder first, truncates goal cleanly, keeps program name and buttons without overlap.
        let narrow = header_line(&mut app, 36);
        assert!(narrow.contains("claude"), "keeps program name on narrow pane: {narrow}");
        assert!(narrow.contains("⊟ ⊞ ⤢ ×"), "buttons never overwritten on narrow pane: {narrow}");
        assert!(narrow.contains("重构"), "shows truncated goal when medium-narrow: {narrow}");

        // Very narrow pane (24 cols total -> 22 pane cols): omits goal cleanly while preserving program name and buttons.
        let tiny = header_line(&mut app, 24);
        assert!(tiny.contains("claude"), "keeps program name on tiny pane: {tiny}");
        assert!(tiny.contains("⊟ ⊞ ⤢ ×"), "buttons intact on tiny pane: {tiny}");
        assert!(!tiny.contains("重构"), "omits goal gracefully when too narrow: {tiny}");
    }
}
