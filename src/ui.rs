//! Drawing, laid out as the app's window is: a sidebar of spaces (each with
//! its agents), a tab bar, a pane header, the chat or the terminal, a composer,
//! and the status line. Nothing here talks to the core.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use crate::app::{App, Focus, Hit, RightSide};
use crate::chat::Block as ChatBlock;
use crate::model::Terminal;
use crate::theme::*;
use crate::vt::Cell;
use unicode_width::UnicodeWidthStr;

/// The sidebar's width, as the app draws it.
pub const SIDEBAR: u16 = 30;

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
    draw_status(f, app, rows[1], &mut hits);
    // Overlays sit on top and take every click.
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

// ---- sidebar -----------------------------------------------------------

/// The sidebar: a title band, the two tabs, then one block per space — its
/// name in a colored chip, its agents numbered under it.
fn draw_sidebar(f: &mut Frame, app: &mut App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(BG)), area);
    let mut y = area.y;
    // The title band: a folder glyph and the app's name, then the two keys.
    if y < area.bottom() {
        let row = Rect { x: area.x, y, width: area.width, height: 1 };
        f.buffer_mut().set_style(row, Style::default().bg(PANEL));
        f.buffer_mut().set_string(area.x + 1, y, "▤ Herdr", Style::default().fg(TEXT).bg(PANEL));
        let keys = "⌘K  ⌘B";
        let at = area.right().saturating_sub(keys.chars().count() as u16 + 1);
        f.buffer_mut().set_string(at, y, keys, Style::default().fg(DIM).bg(PANEL));
        y += 1;
    }
    // The two tabs of the sidebar, the one open underlined.
    if y < area.bottom() {
        let (spaces, agents) = match app.focus {
            Focus::Agents => (Style::default().fg(DIM), Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
            _ => (Style::default().fg(TEXT).add_modifier(Modifier::BOLD), Style::default().fg(DIM)),
        };
        let row = Rect { x: area.x, y, width: area.width, height: 1 };
        f.buffer_mut().set_style(row, Style::default().bg(PANEL));
        f.buffer_mut().set_string(area.x + 1, y, "Spaces", spaces.bg(PANEL));
        let count = format!("Agents {}", app.model.agents().len());
        f.buffer_mut().set_string(area.x + 9, y, &count, agents.bg(PANEL));
        hits.push((Hit::AgentsTab, Rect { x: area.x, y, width: area.width, height: 1 }));
        y += 1;
    }
    // A hairline under the band.
    if y < area.bottom() {
        let row = Rect { x: area.x, y, width: area.width, height: 1 };
        f.buffer_mut().set_style(row, Style::default().bg(BORDER));
        y += 1;
    }
    // Each machine's spaces; the first machine's header says which computer.
    // The app always names the computer a space is on, even when there is one.
    let grouped = true;
    let first = hits.len();
    for (machine, spaces) in app.model.by_machine() {
        if grouped && y < area.bottom() {
            y = draw_machine(f, app, area, y, machine.as_deref(), hits);
        }
        for (i, space) in spaces {
            if y >= area.bottom() {
                break;
            }
            y = draw_space(f, app, area, y, i, space, hits);
        }
    }
    if app.model.spaces.is_empty() && y < area.bottom() {
        f.buffer_mut().set_string(area.x + 1, y, "no spaces yet", Style::default().fg(DIM).bg(BG));
        y += 1;
    }
    // Under the last space: a space here, and a machine to add.
    if y < area.bottom() {
        hits.push((Hit::NewSpace, Rect { x: area.x, y, width: area.width, height: 1 }));
        f.buffer_mut().set_string(area.x + 1, y, "+ New space", Style::default().fg(DIM).bg(BG));
        y += 1;
    }
    if y < area.bottom() {
        hits.push((Hit::AddMachine, Rect { x: area.x, y, width: area.width, height: 1 }));
        f.buffer_mut().set_string(area.x + 1, y, "+ Add machine", Style::default().fg(DIM).bg(BG));
    }
    // What ↑↓ walk: the rows in the order they are drawn.
    app.sidebar_rows = hits[first..].iter().map(|(h, _)| h.clone()).collect();
}

/// A machine's header: an icon, its name, how it stands, and `+` for a space
/// there. Returns the row after it.
fn draw_machine(
    f: &mut Frame,
    app: &App,
    area: Rect,
    y: u16,
    machine: Option<&str>,
    hits: &mut Vec<(Hit, Rect)>,
) -> u16 {
    let (icon, name) = match machine {
        None => ("▤", "This computer".to_string()),
        Some(name) => ("⛁", truncate(name, 14)),
    };
    f.buffer_mut().set_string(area.x + 1, y, icon, Style::default().fg(DIM).bg(BG));
    f.buffer_mut().set_string(area.x + 3, y, &name, Style::default().fg(DIM).bg(BG));
    let x = area.x + 4 + name.chars().count() as u16;
    let (dot, note) = match machine.and_then(|m| app.model.machines.get(m)) {
        None if machine.is_none() => (DONE, ""),
        None => (FAINT, ""),
        Some(m) if m.connected() => (DONE, ""),
        Some(m) => (NEEDS, m.note()),
    };
    f.buffer_mut().set_string(x, y, "●", Style::default().fg(dot).bg(BG));
    // The state, when the row has room for it after the name.
    if !note.is_empty() && (x + 2 + note.len() as u16) < area.right().saturating_sub(12) {
        f.buffer_mut().set_string(x + 2, y, note, Style::default().fg(DIM).bg(BG));
    }
    // `+ New space` at the right end: a space there.
    let label = "+ New space";
    let at = area.right().saturating_sub(label.len() as u16 + 1);
    if at > x + note.len() as u16 {
        f.buffer_mut().set_string(at, y, label, Style::default().fg(DIM).bg(BG));
        hits.push((
            Hit::NewSpaceOn(machine.map(Into::into)),
            Rect { x: at, y, width: label.len() as u16 + 1, height: 1 },
        ));
    }
    y + 1
}

/// One space: a chip with its first letter and its name, then its agents.
fn draw_space(
    f: &mut Frame,
    app: &App,
    area: Rect,
    mut y: u16,
    i: usize,
    space: &crate::model::Space,
    hits: &mut Vec<(Hit, Rect)>,
) -> u16 {
    if y >= area.bottom() {
        return y;
    }
    let selected = i == app.model.active;
    let bg = if selected { SELECT } else { BG };
    if selected {
        f.buffer_mut().set_style(Rect { x: area.x, y, width: area.width, height: 1 }, Style::default().bg(SELECT));
    }
    let chip = CHIPS[i % CHIPS.len()];
    let letter = space.name.chars().next().unwrap_or('?').to_uppercase().to_string();
    f.buffer_mut().set_string(
        area.x + 1,
        y,
        &letter,
        Style::default().fg(Color::Rgb(0x10, 0x12, 0x16)).bg(chip).add_modifier(Modifier::BOLD),
    );
    let name = truncate(&space.name, 15);
    f.buffer_mut().set_string(area.x + 3, y, &name, Style::default().fg(TEXT).bg(bg).add_modifier(Modifier::BOLD));
    // Its folder, when the name doesn't already say it.
    let tail = space.folder.replace(' ', "");
    let at = area.x + 4 + name.width() as u16;
    let room = (area.right() as usize).saturating_sub(at as usize + 1);
    if !tail.is_empty() && room > 3 {
        f.buffer_mut().set_string(at, y, truncate(&tail, room), Style::default().fg(DIM).bg(bg));
    }
    hits.push((Hit::Space(i), Rect { x: area.x, y, width: area.width, height: 1 }));
    y += 1;

    // Its agents, numbered from one, most urgent first as the app has them.
    let mut agents: Vec<&Terminal> = space
        .tabs
        .iter()
        .flat_map(|t| t.panes.iter())
        .filter_map(|a| app.model.terminals.get(a))
        .filter(|t| !t.agent.is_empty())
        .collect();
    agents.sort_by_key(|t| (std::cmp::Reverse(t.priority()), std::cmp::Reverse(t.status_ms.max(t.created_ms))));
    for (n, agent) in agents.iter().enumerate() {
        if y >= area.bottom() {
            break;
        }
        y = draw_agent(f, app, area, y, Row { n: n + 1, agent, in_open_space: selected }, hits);
    }
    y
}

/// An agent row: a program glyph, its number, its name, its status dot, its
/// age. The open one is raised, with a shadow under it.
struct Row<'a> {
    n: usize,
    agent: &'a Terminal,
    in_open_space: bool,
}

fn draw_agent(f: &mut Frame, app: &App, area: Rect, y: u16, row: Row<'_>, hits: &mut Vec<(Hit, Rect)>) -> u16 {
    let Row { n, agent, in_open_space } = row;
    let shown = app.model.focused_address().as_deref() == Some(agent.address.as_str());
    let picked = app.focus == Focus::Agents
        && app.sidebar_cursor.as_ref().is_some_and(|h| *h == Hit::AgentRow(agent.address.clone()));
    let raised = shown || picked;
    let bg = if raised {
        SELECT
    } else if in_open_space {
        Color::Rgb(0x17, 0x1a, 0x21)
    } else {
        BG
    };
    let row = Rect { x: area.x, y, width: area.width, height: 1 };
    f.buffer_mut().set_style(row, Style::default().bg(bg));
    f.buffer_mut().set_string(
        area.x + 1,
        y,
        agent_glyph(agent),
        Style::default().fg(program_color(&agent.agent)).bg(bg),
    );
    let num = format!("{n} ");
    f.buffer_mut().set_string(area.x + 3, y, &num, Style::default().fg(DIM).bg(bg));
    let name = truncate(agent.label(), (area.width as usize).saturating_sub(14));
    f.buffer_mut().set_string(area.x + 3 + num.chars().count() as u16, y, &name, Style::default().fg(FG).bg(bg));
    // The status dot and the age at the right end.
    let age = agent.since(crate::app::now_ms());
    let age_w = age.chars().count() as u16;
    f.buffer_mut().set_string(
        area.right().saturating_sub(age_w + 3),
        y,
        status_glyph(agent),
        Style::default().fg(word_color(agent)).bg(bg),
    );
    f.buffer_mut().set_string(area.right().saturating_sub(age_w + 1), y, &age, Style::default().fg(DIM).bg(bg));
    hits.push((Hit::AgentRow(agent.address.clone()), row));
    // The edge under a raised row.
    if raised && y + 1 < area.bottom() {
        let bar = Rect { x: area.x + 1, y: y + 1, width: area.width.saturating_sub(2), height: 1 };
        f.buffer_mut().set_style(bar, Style::default().bg(SHADOW));
        return y + 2;
    }
    y + 1
}

/// The glyph in front of an agent: a triangle for a shell-ish program, a
/// spark for a coding agent, a diamond for anything else.
fn agent_glyph(t: &Terminal) -> &'static str {
    let a = t.agent.to_lowercase();
    if a.contains("claude") || a.contains("codex") || a.contains("grok") {
        "✦"
    } else if a.contains("antigravity") || a.contains("aiden") {
        "▲"
    } else {
        "▸"
    }
}

/// The color a program's glyph takes: its own, as the app's table has them.
fn program_color(agent: &str) -> Color {
    let a = agent.to_lowercase();
    if a.contains("claude") {
        Color::Rgb(0xe8, 0x8a, 0x5c)
    } else if a.contains("codex") {
        Color::Rgb(0x9e, 0xc4, 0xff)
    } else if a.contains("antigravity") || a.contains("aiden") {
        Color::Rgb(0x8a, 0x7d, 0xf0)
    } else {
        FAINT
    }
}

/// The mark at an agent's right end: a ring when idle, a dot when done, a
/// half-filled ring while it works, a filled ring when it needs you.
fn status_glyph(t: &Terminal) -> &'static str {
    match t.word() {
        "working" => "◐",
        "blocked" | "error" => "◉",
        "done" => "●",
        _ => "○",
    }
}

fn word_color(t: &Terminal) -> Color {
    match t.word() {
        "working" => WORKING,
        "blocked" | "error" => NEEDS,
        "done" => DONE,
        _ => FAINT,
    }
}

// ---- main pane ---------------------------------------------------------

fn draw_main(f: &mut Frame, app: &mut App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(2), Constraint::Min(3), Constraint::Length(5)])
        .split(area);
    draw_tabs(f, app, rows[0], hits);
    draw_pane_header(f, app, rows[1], hits);
    hits.push((Hit::Pane, rows[2]));
    hits.push((Hit::Composer, rows[3]));
    match app.right {
        RightSide::Terminal => draw_terminal(f, app, rows[2]),
        RightSide::Chat => draw_chat(f, app, rows[2]),
    }
    draw_composer(f, app, rows[3]);
}

/// The tab bar: the space's tabs, numbered, each with its status dot; the
/// open one in a pill with its ×. At the far right, `+ ^N`.
fn draw_tabs(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(BAR)), area);
    let mut x = area.x + 1;
    if let Some(space) = app.model.space() {
        for (i, tab) in space.tabs.iter().enumerate() {
            let open = i == space.active;
            let picked = app.focus == Focus::Tabs && app.tab_cursor == Some(i);
            let (glyph, dot, color) = match tab.current().and_then(|a| app.model.terminals.get(a)) {
                Some(t) if t.state.is_empty() => (agent_glyph(t), "", FAINT),
                Some(t) => (agent_glyph(t), "●", word_color(t)),
                None => ("▸", "", FAINT),
            };
            let glyph_color = program_color(app.model.focused().map_or("", |t| t.agent.as_str()));
            let width = if open { 7 } else { 6 };
            if x + width > area.right() {
                break;
            }
            let cell = Rect { x, y: area.y, width, height: 1 };
            let bg = if open || picked { PILL } else { BAR };
            f.buffer_mut().set_style(cell, Style::default().bg(bg));
            f.buffer_mut().set_string(x + 1, area.y, glyph, Style::default().fg(glyph_color).bg(bg));
            let num = format!("{}", i + 1);
            f.buffer_mut().set_string(x + 3, area.y, &num, Style::default().fg(if open { TEXT } else { DIM }).bg(bg));
            f.buffer_mut().set_string(x + 5, area.y, dot, Style::default().fg(color).bg(bg));
            if open {
                f.buffer_mut().set_string(x + 7, area.y, "×", Style::default().fg(DIM).bg(bg));
            }
            hits.push((Hit::Tab(i), cell));
            x += width + 1;
        }
    }
    // `+ ^N`: a new tab, at the bar's right end.
    let plus = area.right().saturating_sub(5);
    f.buffer_mut().set_string(plus, area.y, "+ ^N", Style::default().fg(DIM).bg(BAR));
    hits.push((Hit::NewTab, Rect { x: plus, y: area.y, width: 4, height: 1 }));
}

/// The pane's header: the agent's glyph and name, then where it works, then
/// the Chat / Terminal switch at the right end.
fn draw_pane_header(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(BAR)), area);
    let y = area.y;
    if let Some(t) = app.model.focused() {
        f.buffer_mut().set_string(area.x + 1, y, agent_glyph(t), Style::default().fg(FAINT).bg(BAR));
        let name = truncate(t.label(), 30);
        f.buffer_mut().set_string(area.x + 3, y, &name, Style::default().fg(TEXT).bg(BAR).add_modifier(Modifier::BOLD));
        // Where: the machine, when there is one, then the folder.
        let where_ = match t.machine() {
            Some(machine) => format!("{machine}:{}", t.cwd),
            None => t.cwd.clone(),
        };
        let at = area.x + 4 + name.chars().count() as u16;
        let room = area.width.saturating_sub(name.chars().count() as u16 + 32);
        if !where_.is_empty() && room > 8 {
            f.buffer_mut().set_string(at, y, truncate(&where_, room as usize), Style::default().fg(DIM).bg(BAR));
        }
    }
    // The switch: Chat, Terminal ^T; the open one in a pill.
    let (chat, terminal) = match app.right {
        RightSide::Chat => {
            (Style::default().fg(TEXT).bg(PILL).add_modifier(Modifier::BOLD), Style::default().fg(DIM).bg(BAR))
        }
        RightSide::Terminal => {
            (Style::default().fg(DIM).bg(BAR), Style::default().fg(TEXT).bg(PILL).add_modifier(Modifier::BOLD))
        }
    };
    let term = "Terminal ^T";
    let term_x = area.right().saturating_sub(term.chars().count() as u16 + 1);
    let chat_x = term_x.saturating_sub(6);
    if chat_x > area.x {
        f.buffer_mut().set_string(chat_x, y, " Chat ", chat);
        f.buffer_mut().set_string(term_x, y, term, terminal);
        hits.push((Hit::Chat, Rect { x: chat_x, y, width: 6, height: 1 }));
        hits.push((Hit::Terminal, Rect { x: term_x, y, width: term.chars().count() as u16, height: 1 }));
    }
    // A hairline under the header.
    if area.height > 1 {
        f.buffer_mut()
            .set_style(Rect { x: area.x, y: area.y + 1, width: area.width, height: 1 }, Style::default().bg(BORDER));
    }
}

fn draw_terminal(f: &mut Frame, app: &mut App, area: Rect) {
    let (cols, rows) = (area.width, area.height);
    let Some(address) = app.model.focused_address() else {
        let empty =
            Paragraph::new("^N starts a terminal").style(Style::default().fg(DIM).bg(BG)).alignment(Alignment::Center);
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

// ---- chat --------------------------------------------------------------

fn draw_chat(f: &mut Frame, app: &mut App, area: Rect) {
    f.render_widget(Block::default().style(Style::default().bg(BG)), area);
    let Some(address) = app.model.focused_address() else {
        return;
    };
    let blocks = app.chat_blocks(&address);
    // The conversation is a column in the middle of the pane, as the app has it.
    let width = ((area.width as usize) * 2 / 5).clamp(24, 110);
    let left = area.x + ((area.width as usize).saturating_sub(width) / 2) as u16;
    // Nothing to show: say why, instead of a blank pane that looks broken.
    if blocks.is_empty()
        && let Some(missing) = app.chat_missing(&address)
    {
        let say = wrap(&missing.say(), width);
        let top = area.y + (area.height.saturating_sub(say.len() as u16) / 2);
        let lines: Vec<Line> = say.into_iter().map(|l| Line::from(Span::styled(l, Style::default().fg(DIM)))).collect();
        f.render_widget(
            Paragraph::new(lines).style(Style::default().bg(BG)),
            Rect { x: left, y: top, width: width as u16, height: area.height.saturating_sub(top - area.y) },
        );
        return;
    }
    let mut lines: Vec<Line> = vec![Line::from("")];
    for block in &blocks {
        match block {
            ChatBlock::User(text) => {
                // What the person said sits at the right, in a bubble.
                let bubble = width.min(text.width() + 4).clamp(8, width);
                for row in wrap(text, bubble.saturating_sub(2)) {
                    let pad = width.saturating_sub(row.width() + 2);
                    lines.push(Line::from(vec![
                        Span::raw(" ".repeat(pad)),
                        Span::styled(format!(" {row} "), Style::default().fg(FG).bg(BUBBLE)),
                    ]));
                }
                lines.push(Line::from(""));
            }
            ChatBlock::Agent(text) => {
                wrap_markdown(&mut lines, text, width);
                lines.push(Line::from(""));
            }
            ChatBlock::Tools(n) => {
                lines.push(Line::from(Span::styled(
                    format!("▸ Ran {n} command{}", if *n == 1 { "" } else { "s" }),
                    Style::default().fg(DIM),
                )));
                lines.push(Line::from(""));
            }
            ChatBlock::Tool { what, detail } => {
                lines.push(Line::from(Span::styled(
                    format!("▸ {what} {}", first_line(detail)),
                    Style::default().fg(DIM),
                )));
            }
            ChatBlock::Thought(text) => {
                wrap_into(&mut lines, text, width, Style::default().fg(FAINT).add_modifier(Modifier::ITALIC));
            }
            ChatBlock::Time(t) => {
                let pad = width.saturating_sub(t.width());
                lines.push(Line::from(vec![
                    Span::raw(" ".repeat(pad)),
                    Span::styled(t.clone(), Style::default().fg(FAINT)),
                ]));
                lines.push(Line::from(""));
            }
        }
    }
    // The newest turn sits at the bottom, as the app has it.
    let height = area.height as usize;
    let skip = lines.len().saturating_sub(height);
    let mut visible: Vec<Line> = lines.into_iter().skip(skip).collect();
    let blank = height.saturating_sub(visible.len());
    if blank > 0 {
        visible.splice(0..0, std::iter::repeat_n(Line::from(""), blank));
    }
    let column = Rect { x: left, y: area.y, width: width as u16, height: area.height };
    f.render_widget(Paragraph::new(visible).style(Style::default().bg(BG)), column);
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
fn wrap_markdown(lines: &mut Vec<Line<'static>>, text: &str, width: usize) {
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(Line::from(Span::styled(format!("│ {line}"), Style::default().fg(CODE))));
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            lines.push(Line::from(Span::styled(
                rest.to_string(),
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        for chunk in wrap(line, width) {
            lines.push(Line::from(inline(&chunk)));
        }
    }
}

/// Inline code and bold spans inside one line.
fn inline(line: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = line;
    let plain = Style::default().fg(FG);
    while !rest.is_empty() {
        if let Some(start) = rest.find('`')
            && let Some(end) = rest[start + 1..].find('`')
        {
            if start > 0 {
                spans.push(Span::styled(rest[..start].to_string(), plain));
            }
            spans.push(Span::styled(rest[start + 1..start + 1 + end].to_string(), Style::default().fg(TEXT).bg(PILL)));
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
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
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
/// (Chinese, Japanese, Korean) where there are none: display width, not chars.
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
        // A word wider than the line: break it between characters.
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
fn draw_composer(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(t) = app.model.focused() else { return };
    let box_ = Rect { x: area.x + 1, y: area.y, width: area.width.saturating_sub(2), height: area.height };
    let border = if app.focus == Focus::Composer { Color::Rgb(0x3a, 0x41, 0x52) } else { BORDER };
    let label = format!("Message {}", t.agent);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border))
        .title(Span::styled(format!(" {label} "), Style::default().fg(DIM)));
    let inner = block.inner(box_);
    f.render_widget(block, box_);
    let (text, _) = app.composer_lines(inner.width);
    // Where the text starts: the box's first line when there is any, and the
    // hint's line when there isn't (the hint is what you type over).
    let hint_row = inner.height.saturating_sub(1);
    let (start, shown) = if text.is_empty() {
        // The hint sits on the last line of the box, as the app has it.
        f.buffer_mut().set_string(
            inner.x,
            inner.y + hint_row,
            "+  Enter send · Alt+Enter newline",
            Style::default().fg(FAINT).bg(BG),
        );
        (hint_row, String::new())
    } else {
        let paragraph = Paragraph::new(text.clone()).style(Style::default().fg(FG)).wrap(Wrap { trim: false });
        f.render_widget(paragraph, inner);
        (0, text)
    };
    // The cursor is drawn whenever the composer has the keys, empty or not:
    // an empty field with no cursor looks like it can't be typed in.
    if app.focus == Focus::Composer {
        let (x, y) = crate::app::cursor_in(&shown, app.composer_at.min(shown.len()), inner.width);
        let (x, y) = (x, y.saturating_add(start));
        if x < inner.width && y < inner.height {
            f.set_cursor_position((inner.x + x, inner.y + y));
        }
    }
    // The model and its effort, at the right of the hint line.
    if let Some(model) = app.focused_model() {
        let tail = format!("{model} · Medium ⇅ ");
        if inner.width as usize > tail.chars().count() + 40 && inner.height > 1 {
            let at = inner.right().saturating_sub(tail.chars().count() as u16);
            f.buffer_mut().set_string(at, inner.bottom() - 1, &tail, Style::default().fg(DIM));
        }
    }
}

/// The status line: the mode on the left, the keys for where you are.
fn draw_status(f: &mut Frame, app: &App, area: Rect, hits: &mut Vec<(Hit, Rect)>) {
    f.render_widget(Block::default().style(Style::default().bg(PANEL)), area);
    if let Some(notice) = &app.notice {
        let text = truncate(notice, area.width.saturating_sub(2) as usize);
        f.buffer_mut().set_string(area.x + 1, area.y, &text, Style::default().fg(NEEDS).bg(PANEL));
        return;
    }
    // The left half belongs to the sidebar, so the hint starts where it ends.
    let left = "◦ demo mode   ? help";
    f.buffer_mut().set_string(area.x + 1, area.y, left, Style::default().fg(DIM).bg(PANEL));
    let hint = match app.focus {
        Focus::Composer => "Tab focus · Enter send · Alt+Enter newline · ^T terminal · ? help · ^Q quit",
        Focus::Pane => "Tab focus · ^T terminal (detach ^]) · ^B sidebar · ^E tools · ^K search · ^N new · ^Q quit",
        Focus::Agents => "↑↓ pick an agent · Enter open · → tabs · Esc back · ^Q quit",
        Focus::Tabs => "←→ pick a tab · Enter open · ← agents · Esc back · ^Q quit",
    };
    // The quit button, always at the right end: the one way out that needs no
    // key to remember. It says what quitting leaves behind.
    let label = " quit ^Q ";
    let quit = area.right().saturating_sub(label.len() as u16);
    if quit > area.x + SIDEBAR {
        f.buffer_mut().set_string(quit, area.y, label, Style::default().fg(FG).bg(HOVER));
        hits.push((Hit::Quit, Rect { x: quit, y: area.y, width: label.len() as u16, height: 1 }));
    }
    let at = area.x + SIDEBAR + 1;
    if at < area.right() {
        let room = quit.saturating_sub(at + 1) as usize;
        f.buffer_mut().set_string(at, area.y, truncate(hint, room), Style::default().fg(DIM).bg(PANEL));
    }
}

// ---- overlays ----------------------------------------------------------

/// A prompt as a dialog: its question, a field, and what Enter and Esc do.
fn draw_prompt(f: &mut Frame, prompt: &crate::app::Prompt, area: Rect) {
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
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(PANEL))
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
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        )))
        .style(Style::default().bg(PANEL)),
        rows[0],
    );
    let field = Rect { x: rows[1].x, y: rows[1].y, width: rows[1].width, height: 1 };
    let room = field.width.saturating_sub(4) as usize;
    let shown = tail_of(&prompt.text, room, prompt.cursor);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(format!(" ▸ {shown} "), Style::default().fg(FG).bg(HOVER))))
            .style(Style::default().bg(HOVER)),
        field,
    );
    // What the field wants, or why it didn't run; then what the keys do.
    let (hint, color) = match &prompt.error {
        Some(why) => (truncate(why, inner.width.saturating_sub(2) as usize), NEEDS),
        None => (truncate(&prompt.hint, inner.width.saturating_sub(2) as usize), DIM),
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(format!(" {hint}"), Style::default().fg(color).bg(PANEL))))
            .style(Style::default().bg(PANEL)),
        rows[2],
    );
    if rows[3].height > 0 {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(" Enter run · Esc cancel", Style::default().fg(FAINT).bg(PANEL))))
                .style(Style::default().bg(PANEL)),
            rows[3],
        );
    }
    let at = (field.x + 3 + shown.width() as u16).min(field.right().saturating_sub(2));
    f.set_cursor_position((at, field.y));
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
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(PANEL))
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
    let room = rows[1].height as usize;
    let first = pick.saturating_sub(room.saturating_sub(1));
    let mut lines: Vec<Line> = Vec::new();
    for (i, choice) in found.iter().enumerate().skip(first).take(room) {
        let on = i == pick;
        let style = if on { Style::default().fg(TEXT).bg(SELECT) } else { Style::default().fg(FG) };
        let aside = Style::default().fg(DIM).bg(if on { SELECT } else { PANEL });
        lines.push(Line::from(vec![
            Span::styled(format!(" {:<7}", choice.kind), aside),
            Span::styled(format!("{:<26}", truncate(&choice.label, 26)), style),
            Span::styled(format!("{:<22}", truncate(&choice.hint, 22)), aside),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(" nothing matches", Style::default().fg(DIM))));
    }
    f.render_widget(Paragraph::new(lines).style(Style::default().bg(PANEL)), rows[1]);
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
    f.render_widget(Clear, pop);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(PANEL))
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
