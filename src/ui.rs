//! Drawing: the spaces/agents sidebar, the tab bar, the focused pane (Terminal
//! or Chat), and the bottom help line. Nothing here talks to the core.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::app::{App, Focus, Hit, RightSide};
use crate::chat::Block as ChatBlock;
use crate::model::Terminal;
use crate::vt::Cell;

/// Herdr's dark theme, close enough to the app's default.
pub const BG: Color = Color::Rgb(0x17, 0x18, 0x1b);
pub const PANEL: Color = Color::Rgb(0x12, 0x13, 0x15);
pub const FG: Color = Color::Rgb(0xdc, 0xdf, 0xe4);
pub const DIM: Color = Color::Rgb(0x6b, 0x70, 0x7b);
pub const BORDER: Color = Color::Rgb(0x2a, 0x2c, 0x31);
pub const ACCENT: Color = Color::Rgb(0x9e, 0xc4, 0xff);
pub const WORKING: Color = Color::Rgb(0xe5, 0xb5, 0x67);
pub const NEEDS: Color = Color::Rgb(0xf0, 0x7a, 0x7a);
pub const DONE: Color = Color::Rgb(0x7d, 0xd3, 0x8a);
/// A raised row: the agent on screen, or the one the keyboard is on.
pub const SELECT: Color = Color::Rgb(0x25, 0x2b, 0x35);
/// The edge under a raised row, so it reads as sitting on top.
pub const SHADOW: Color = Color::Rgb(0x08, 0x09, 0x0a);

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(SIDEBAR), Constraint::Min(20)])
        .split(rows[0]);
    // Where a click lands, filled in while drawing so the two never disagree.
    let mut hits = Vec::new();
    draw_sidebar(f, app, cols[0], &mut hits);
    draw_main(f, app, cols[1], &mut hits);
    draw_help(f, app, rows[1]);
    if let Some(prompt) = &app.prompt {
        draw_prompt(f, prompt, area);
        hits.clear();
    } else if app.search.is_some() {
        draw_search(f, app, area);
        hits.clear();
    } else if app.help {
        draw_keys(f, area);
        hits.clear();
    }
    app.hits = hits;
}

/// A prompt as a dialog: its question, a field, and what Enter and Esc do.
fn draw_prompt(f: &mut Frame, prompt: &crate::app::Prompt, area: Rect) {
    let width = 62.min(area.width.saturating_sub(4)).max(24);
    let height = 6.min(area.height);
    let pop = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 3,
        width,
        height,
    };
    f.render_widget(ratatui::widgets::Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(" Esc ", Style::default().fg(DIM)));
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
            Style::default().fg(FG).add_modifier(Modifier::BOLD),
        )))
        .style(Style::default().bg(PANEL)),
        rows[0],
    );
    let field = Rect { x: rows[1].x, y: rows[1].y, width: rows[1].width, height: 1 };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" ▸ {}{}", prompt.text, " ".repeat(2)),
            Style::default().fg(FG).bg(BG),
        )))
        .style(Style::default().bg(BG)),
        field,
    );
    f.render_widget(
        Paragraph::new(Line::from(Span::styled("   Enter run · Esc cancel", Style::default().fg(DIM).bg(PANEL))))
            .style(Style::default().bg(PANEL)),
        rows[2],
    );
    let at = (field.x + 3 + prompt.cursor as u16).min(field.right().saturating_sub(1));
    f.set_cursor_position((at, field.y));
}

/// The `^K` palette: a query line and the choices it keeps, over the window.
fn draw_search(f: &mut Frame, app: &App, area: Rect) {
    let query = app.search.clone().unwrap_or_default();
    let found = crate::find::rank(&crate::find::choices(&app.model), &query);
    let pick = app.search_pick.unwrap_or(0);
    let height = (found.len() as u16 + 3).min(area.height.saturating_sub(2)).max(5);
    let width = 70.min(area.width.saturating_sub(4)).max(24);
    let pop = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 3,
        width,
        height,
    };
    f.render_widget(ratatui::widgets::Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(" Search ", Style::default().fg(DIM)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(format!(" ▸ {query}"), Style::default().fg(FG))))
            .style(Style::default().bg(PANEL)),
        rows[0],
    );
    // Keep the picked row in view.
    let room = rows[1].height as usize;
    let first = pick.saturating_sub(room.saturating_sub(1));
    let mut lines: Vec<Line> = Vec::new();
    for (i, choice) in found.iter().enumerate().skip(first).take(room) {
        let on = i == pick;
        let style = if on { Style::default().fg(BG).bg(ACCENT) } else { Style::default().fg(FG) };
        let aside = if on { Style::default().fg(BG).bg(ACCENT) } else { Style::default().fg(DIM) };
        let label = format!(" {:<24}", truncate(&choice.label, 24));
        let hint = format!(" {:<20}", truncate(&choice.hint, 20));
        lines.push(Line::from(vec![
            Span::styled(format!("{:<7}", choice.kind), aside),
            Span::styled(label, style),
            Span::styled(hint, aside),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(" nothing matches", Style::default().fg(DIM))));
    }
    f.render_widget(Paragraph::new(lines).style(Style::default().bg(PANEL)), rows[1]);
}

fn truncate(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        return s.into();
    }
    let mut out: String = s.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `?`: every key and every mouse gesture, over the window.
fn draw_keys(f: &mut Frame, area: Rect) {
    const KEYS: &[(&str, &str)] = &[
        ("^T", "the focused agent as a live terminal"),
        ("^E", "the chat, then its tool calls"),
        ("^B", "the agents sidebar: ↑↓ pick, Enter open"),
        ("^K", "search spaces, tabs and agents"),
        ("^N", "a new tab: type a command, empty for a shell"),
        ("^Q", "quit; every program keeps running"),
        ("Enter", "in the composer: send (Alt+Enter: new line)"),
        ("Tab", "in the composer: back to the terminal"),
        ("click", "a space, agent or tab opens it; the pane takes keys"),
        ("drag", "over the pane: select text (copied on release)"),
        ("wheel", "the program's if it takes the mouse, else the history"),
        ("⇧wheel", "always the history; middle click pastes"),
    ];
    let width = 78.min(area.width.saturating_sub(4)).max(24);
    let height = (KEYS.len() as u16 + 4).min(area.height);
    let pop = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    f.render_widget(ratatui::widgets::Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(" Keys ", Style::default().fg(DIM)));
    let inner = block.inner(pop);
    f.render_widget(block, pop);
    let mut lines = vec![Line::from("")];
    for (key, what) in KEYS {
        lines.push(Line::from(vec![
            Span::styled(format!(" {key:<8}"), Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled((*what).to_string(), Style::default().fg(FG)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(" any key closes this", Style::default().fg(DIM))));
    f.render_widget(Paragraph::new(lines).style(Style::default().bg(PANEL)), inner);
}

/// The sidebar's width.
pub const SIDEBAR: u16 = 28;

fn draw_sidebar(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(SPACES_HEIGHT), Constraint::Min(4)])
        .split(area);
    draw_spaces(f, app, rows[0], hits);
    draw_agents(f, app, rows[1], hits);
}

/// The Spaces block: a header, then one section per machine once there is more
/// than one, each with its spaces under it.
const SPACES_HEIGHT: u16 = 12;

fn draw_spaces(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let width = area.width as usize;
    // The two tabs of the sidebar, as the app's chrome has them.
    let (spaces_tab, agents_tab) = match app.focus {
        Focus::Agents => (Style::default().fg(DIM), Style::default().fg(FG).add_modifier(Modifier::BOLD)),
        _ => (Style::default().fg(FG).add_modifier(Modifier::BOLD), Style::default().fg(DIM)),
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(" Spaces", spaces_tab),
        Span::styled(format!("  Agents {}", app.model.agents().len()), agents_tab),
    ])];
    hits.push((Hit::AgentsTab, Rect { x: area.x, y: area.y, width: area.width, height: 1 }));
    let grouped = app.model.machine_names().len() > 1;
    for (machine, spaces) in app.model.by_machine() {
        if grouped {
            // Only the `+` at the header's end opens a space: the name is not
            // a button.
            let y = area.y + lines.len() as u16;
            if y < area.bottom() {
                let x = area.right().saturating_sub(3);
                hits.push((Hit::NewSpaceOn(machine.clone()), Rect { x, y, width: 3, height: 1 }));
            }
            lines.push(machine_header(app, machine.as_deref()));
        }
        for (i, space) in spaces {
            let selected = i == app.model.active;
            let style = if selected { Style::default().fg(BG).bg(ACCENT) } else { Style::default().fg(FG) };
            let name = if space.name.is_empty() { "unnamed".into() } else { space.name.clone() };
            let row = format!("{:<width$}", format!("  {name}"), width = width.saturating_sub(1));
            let y = area.y + lines.len() as u16;
            if y < area.bottom() {
                hits.push((Hit::Space(i), Rect { x: area.x, y, width: area.width, height: 1 }));
            }
            lines.push(Line::from(Span::styled(row, style)));
        }
    }
    if app.model.spaces.is_empty() {
        lines.push(Line::from(Span::styled("  no spaces yet", Style::default().fg(DIM))));
    }
    let y = area.y + lines.len() as u16;
    if y < area.bottom() {
        hits.push((Hit::NewSpace, Rect { x: area.x, y, width: area.width, height: 1 }));
        lines.push(Line::from(Span::styled(" + New space", Style::default().fg(DIM))));
    }
    let y = area.y + lines.len() as u16;
    if y < area.bottom() {
        hits.push((Hit::AddMachine, Rect { x: area.x, y, width: area.width, height: 1 }));
        lines.push(Line::from(Span::styled(" + Add machine", Style::default().fg(DIM))));
    }
    f.render_widget(Paragraph::new(lines).style(Style::default().bg(PANEL)), area);
}

/// A machine's line: an icon, its name (or "This computer"), how it stands,
/// and a `+` for a space there.
fn machine_header(app: &App, machine: Option<&str>) -> Line<'static> {
    let (icon, label, connected, note) = match machine {
        None => ("▣ ", "This computer".to_string(), true, ""),
        Some(name) => match app.model.machines.get(name) {
            Some(m) => ("⛁ ", name.to_string(), m.connected(), m.note()),
            None => ("⛁ ", name.to_string(), false, "asleep"),
        },
    };
    let dot = if connected { DONE } else { DIM };
    Line::from(vec![
        Span::styled(format!(" {icon}"), Style::default().fg(DIM)),
        Span::styled(label, Style::default().fg(DIM)),
        Span::styled(" ●", Style::default().fg(dot)),
        Span::styled(format!(" {note}"), Style::default().fg(DIM)),
        Span::styled("  +", Style::default().fg(DIM)),
    ])
}

fn draw_agents(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let agents: Vec<&Terminal> = app.model.agents();
    let shown = app.model.focused_address();
    let mut lines = vec![Line::from(Span::styled(" Agents", Style::default().fg(FG).add_modifier(Modifier::BOLD)))];
    if agents.is_empty() {
        lines.push(Line::from(Span::styled("  no agents yet", Style::default().fg(DIM))));
    }
    for (n, agent) in agents.iter().enumerate() {
        let y = area.y + 1 + n as u16;
        if y < area.bottom() {
            hits.push((Hit::Agent(n), Rect { x: area.x, y, width: area.width, height: 1 }));
        }
        // Raised: the agent on screen, or the one the keyboard is on.
        let raised = shown.as_deref() == Some(agent.address.as_str())
            || (app.focus == Focus::Agents && app.agents_cursor == Some(n));
        // The number and the program on the left; how it stands and when it
        // last changed on the right. A remote one says its machine in between,
        // when the row has room (`vps/t4`).
        let name = format!("{} {}", n + 1, agent.agent);
        let saying = agent.saying();
        let age = format!("{:>4}", agent.since(crate::app::now_ms()));
        let tail = format!("{saying} {age}");
        let machine = agent.machine().map(|m| format!("{m}/{}", agent.local()));
        let width = area.width as usize;
        let left = 2 + name.chars().count();
        let room = width.saturating_sub(left + tail.chars().count() + 2);
        let machine = machine.filter(|m| m.chars().count() <= room);
        let gap =
            width.saturating_sub(left + machine.as_ref().map_or(0, |m| m.chars().count() + 1) + tail.chars().count());
        let style = if raised {
            Style::default().bg(SELECT).fg(FG).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(FG)
        };
        let mut row = vec![Span::styled("● ", Style::default().fg(word_color(agent))), Span::styled(name, style)];
        if let Some(machine) = machine {
            row.push(Span::styled(format!(" {machine}"), Style::default().fg(DIM)));
        }
        row.push(Span::styled(" ".repeat(gap.max(1)), style));
        row.push(Span::styled(
            format!("{saying} "),
            Style::default().fg(word_color(agent)).bg(if raised { SELECT } else { PANEL }),
        ));
        row.push(Span::styled(age, Style::default().fg(DIM).bg(if raised { SELECT } else { PANEL })));
        lines.push(Line::from(row));
    }
    f.render_widget(Paragraph::new(lines).style(Style::default().bg(PANEL)), area);

    // The raised row sits on a shadow: a dark edge just below it, inset by a
    // cell, so it reads as lifted off the panel.
    let raised_at = shown
        .as_deref()
        .and_then(|a| agents.iter().position(|x| x.address == a))
        .or_else(|| (app.focus == Focus::Agents).then_some(app.agents_cursor).flatten());
    if let Some(n) = raised_at {
        let y = area.y + 1 + n as u16 + 1;
        if y < area.bottom() {
            let bar = Rect { x: area.x + 1, y, width: area.width.saturating_sub(2), height: 1 };
            f.buffer_mut().set_style(bar, Style::default().bg(SHADOW));
        }
    }
}

fn word_color(t: &Terminal) -> Color {
    match t.word() {
        "working" => WORKING,
        "blocked" | "error" => NEEDS,
        "done" => DONE,
        "ended" => DIM,
        _ => FG,
    }
}

fn draw_main(f: &mut Frame, app: &mut App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(3), Constraint::Length(4)])
        .split(area);
    draw_tabs(f, app, rows[0], hits);
    hits.push((Hit::Pane, rows[1]));
    hits.push((Hit::Composer, rows[2]));
    match app.right {
        RightSide::Terminal => draw_terminal(f, app, rows[1]),
        RightSide::Chat => draw_chat(f, app, rows[1]),
    }
    draw_composer(f, app, rows[2]);
}

fn draw_tabs(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let mut spans: Vec<Span> = Vec::new();
    let mut x = area.x;
    if let Some(space) = app.model.space() {
        for (i, tab) in space.tabs.iter().enumerate() {
            let picked = app.focus == Focus::Tabs && app.tab_cursor == Some(i);
            let selected = i == space.active && !picked;
            let mark = match tab.current().and_then(|a| app.model.terminals.get(a)) {
                Some(t) => Span::styled("● ", Style::default().fg(word_color(t))),
                None => Span::styled("  ", Style::default()),
            };
            let style = if picked {
                Style::default().fg(BG).bg(ACCENT)
            } else if selected {
                Style::default().fg(FG).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(DIM)
            };
            // The number first, then the name: a tab is also a key (alt+1..).
            let label = format!("{} {} ", i + 1, tab.name);
            let width = (label.chars().count() + 2) as u16;
            if x < area.right() {
                let clipped = Rect { x, y: area.y, width: width.min(area.right() - x), height: 1 };
                hits.push((Hit::Tab(i), clipped));
                x += width;
            }
            spans.push(mark);
            spans.push(Span::styled(label, style));
            spans.push(Span::styled("│", Style::default().fg(BORDER)));
        }
    }
    // The right end: which side is shown (Chat or Terminal), then the folder.
    let (chat, terminal) = match app.right {
        RightSide::Chat => (Style::default().fg(BG).bg(ACCENT), Style::default().fg(DIM)),
        RightSide::Terminal => (Style::default().fg(DIM), Style::default().fg(BG).bg(ACCENT)),
    };
    let tail = vec![Span::styled(" Chat ", chat), Span::styled(" Terminal ", terminal)];
    let used = spans_width(&spans) + spans_width(&tail) + 1;
    if let Some(t) = app.model.focused() {
        let room = (area.width as usize).saturating_sub(used + t.cwd.chars().count() + 2);
        if room > 2 {
            spans.push(Span::styled(" ".repeat(room), Style::default()));
            spans.push(Span::styled(format!("{} ", t.cwd), Style::default().fg(DIM)));
        }
    }
    spans.push(Span::styled(" ", Style::default()));
    // The switch sits at the right end; its two halves are clickable.
    let switch = 16u16;
    let at = area.right().saturating_sub(switch);
    if at > area.x + spans_width(&spans) as u16 {
        spans.push(Span::styled(" ".repeat((at - area.x) as usize - spans_width(&spans)), Style::default()));
        hits.push((Hit::Chat, Rect { x: at, y: area.y, width: 6, height: 1 }));
        hits.push((Hit::Terminal, Rect { x: at + 6, y: area.y, width: 7, height: 1 }));
        spans.extend(tail);
    }
    f.render_widget(Paragraph::new(Line::from(spans)).style(Style::default().bg(BG)), area);
}

fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.content.chars().count()).sum()
}

fn draw_terminal(f: &mut Frame, app: &mut App, area: Rect) {
    let (cols, rows) = (area.width, area.height);
    let Some(address) = app.model.focused_address() else {
        let empty = Paragraph::new("press n to start a terminal")
            .style(Style::default().fg(DIM).bg(BG))
            .alignment(ratatui::layout::Alignment::Center);
        f.render_widget(empty, area);
        return;
    };
    let focused = app.focus == Focus::Pane;
    let view = app.view_mut(&address, cols, rows);
    let frame = view.frame();
    let buf = f.buffer_mut();
    let bg = Color::Rgb(frame.default_bg[0], frame.default_bg[1], frame.default_bg[2]);
    for y in 0..rows.min(frame.rows) {
        for x in 0..cols.min(frame.cols) {
            let Some(cell) = frame.cell(x, y) else {
                continue;
            };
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
    // The cursor: a block over the cell under it, only while this pane has keys.
    if focused
        && let Some((x, y)) = frame.cursor
        && x < cols
        && y < rows
    {
        let target = &mut buf[(area.x + x, area.y + y)];
        target.set_style(Style::default().bg(FG).fg(bg));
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

fn draw_chat(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(address) = app.model.focused_address() else {
        return;
    };
    let blocks = app.chat_blocks(&address);
    let width = area.width.saturating_sub(2).max(1) as usize;
    let mut lines: Vec<Line> = Vec::new();
    for block in &blocks {
        match block {
            ChatBlock::User(text) => {
                lines.push(Line::from(Span::styled("  You", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))));
                wrap_into(&mut lines, text, width, Style::default().fg(FG));
                lines.push(Line::from(""));
            }
            ChatBlock::Agent(text) => {
                let who = app
                    .model
                    .focused()
                    .map(|t| t.agent.clone())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| "Agent".into());
                lines.push(Line::from(Span::styled(
                    format!("  {who}"),
                    Style::default().fg(FG).add_modifier(Modifier::BOLD),
                )));
                wrap_markdown(&mut lines, text, width);
                lines.push(Line::from(""));
            }
            ChatBlock::Tools(n) => {
                lines.push(Line::from(Span::styled(
                    format!("  ▸ Ran {n} command{}", if *n == 1 { "" } else { "s" }),
                    Style::default().fg(DIM),
                )));
                lines.push(Line::from(""));
            }
            ChatBlock::Tool { what, detail } => {
                lines.push(Line::from(Span::styled(
                    format!("  ▸ {what} {}", first_line(detail)),
                    Style::default().fg(DIM),
                )));
            }
            ChatBlock::Thought(text) => {
                wrap_into(&mut lines, text, width, Style::default().fg(DIM).add_modifier(Modifier::ITALIC));
            }
            ChatBlock::Time(t) => {
                lines.push(Line::from(Span::styled(format!("  {t}"), Style::default().fg(DIM))));
                lines.push(Line::from(""));
            }
        }
    }
    // The newest turn sits at the bottom: scroll to it.
    let height = area.height as usize;
    let skip = lines.len().saturating_sub(height);
    let visible: Vec<Line> = lines.into_iter().skip(skip).collect();
    f.render_widget(Paragraph::new(visible).style(Style::default().bg(BG)), area);
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or_default();
    if line.chars().count() > 60 { format!("{}…", line.chars().take(59).collect::<String>()) } else { line.into() }
}

fn wrap_into(lines: &mut Vec<Line<'static>>, text: &str, width: usize, style: Style) {
    for line in text.lines() {
        for chunk in wrap(line, width.saturating_sub(4)) {
            lines.push(Line::from(Span::styled(format!("  {chunk}"), style)));
        }
    }
}

/// A light Markdown pass: headings, lists, code fences and inline code.
fn wrap_markdown(lines: &mut Vec<Line<'static>>, text: &str, width: usize) {
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(Line::from(Span::styled(format!("  │ {line}"), Style::default().fg(DONE))));
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            lines.push(Line::from(Span::styled(
                format!("  {rest}"),
                Style::default().fg(FG).add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        for chunk in wrap(line, width.saturating_sub(4)) {
            let mut spans = vec![Span::raw("  ")];
            spans.extend(inline(&chunk));
            lines.push(Line::from(spans));
        }
    }
}

/// Inline code and bold spans inside one line.
fn inline(line: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = line;
    let mut style = Style::default().fg(FG);
    while !rest.is_empty() {
        if let Some(start) = rest.find('`')
            && let Some(end) = rest[start + 1..].find('`')
        {
            if start > 0 {
                spans.push(Span::styled(rest[..start].to_string(), style));
            }
            spans.push(Span::styled(rest[start + 1..start + 1 + end].to_string(), Style::default().fg(DONE)));
            rest = &rest[start + 2 + end..];
            continue;
        }
        if let Some(start) = rest.find("**")
            && let Some(end) = rest[start + 2..].find("**")
        {
            if start > 0 {
                spans.push(Span::styled(rest[..start].to_string(), style));
            }
            spans.push(Span::styled(
                rest[start + 2..start + 2 + end].to_string(),
                Style::default().fg(FG).add_modifier(Modifier::BOLD),
            ));
            rest = &rest[start + 4 + end..];
            continue;
        }
        style = style.fg(FG);
        spans.push(Span::styled(rest.to_string(), style));
        break;
    }
    spans
}

/// Breaks a line at spaces, counting display width roughly by characters.
fn wrap(line: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![line.into()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut width_left = width;
    for word in line.split(' ') {
        let w = word.chars().count() + usize::from(!current.is_empty());
        if w > width_left && !current.is_empty() {
            out.push(std::mem::take(&mut current));
            width_left = width;
        }
        if !current.is_empty() {
            current.push(' ');
            width_left = width_left.saturating_sub(1);
        }
        current.push_str(word);
        width_left = width_left.saturating_sub(word.chars().count());
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

fn draw_composer(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(t) = app.model.focused() else { return };
    let model = app.focused_model().map(|m| format!(" · {m}")).unwrap_or_default();
    let label = format!("Message {}{model} ", t.agent);
    let border = if app.focus == Focus::Composer { ACCENT } else { BORDER };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border))
        .title(Span::styled(label, Style::default().fg(DIM)));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let (text, cursor) = app.composer_lines(inner.width);
    let style = if app.focus == Focus::Composer { Style::default().fg(FG) } else { Style::default().fg(DIM) };
    let paragraph = if text.is_empty() {
        Paragraph::new(Line::from(Span::styled("+  Enter send · Alt+Enter newline", Style::default().fg(DIM))))
    } else {
        Paragraph::new(text).style(style).wrap(Wrap { trim: false })
    };
    f.render_widget(paragraph, inner);
    if app.focus == Focus::Composer {
        let (x, y) = cursor;
        if x < inner.width && y < inner.height {
            f.set_cursor_position((inner.x + x, inner.y + y));
        }
    }
    let hint = app.model.space().map(|s| s.folder.clone()).unwrap_or_default();
    if !hint.is_empty() && area.width as usize > hint.chars().count() + 8 {
        let at = area.right().saturating_sub(hint.chars().count() as u16 + 2);
        f.buffer_mut().set_string(at, area.bottom() - 1, hint, Style::default().fg(DIM));
    }
}

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    if let Some(notice) = &app.notice {
        let line = Line::from(Span::styled(format!(" {notice}"), Style::default().fg(NEEDS)));
        f.render_widget(Paragraph::new(line).style(Style::default().bg(PANEL)), area);
        return;
    }
    let hint = match app.focus {
        Focus::Composer => " Enter send · Alt+Enter newline · ^E tools · Tab terminal · ? help",
        Focus::Pane => " ^T terminal · ^B sidebar · ^E tools · ^K search · ^N new · ? help · ^Q quit",
        Focus::Agents => " ↑↓ pick an agent · Enter open · → tabs · Esc back · ? help · ^Q quit",
        Focus::Tabs => " ←→ pick a tab · Enter open · ← agents · Esc back · ? help · ^Q quit",
    };
    let line = Line::from(vec![
        Span::styled(" herdr-tui", Style::default().fg(DIM)),
        Span::styled(hint, Style::default().fg(DIM)),
    ]);
    f.render_widget(Paragraph::new(line).style(Style::default().bg(PANEL)), area);
}
