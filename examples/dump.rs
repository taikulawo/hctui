//! Temporary: render a representative window to text, for comparing the look.
use hctui::app::App;
use hctui::layout::{Axis, Node};
use hctui::model::Terminal;
use ratatui::style::Color;
use unicode_width::UnicodeWidthStr;

fn main() {
    let mut app = App::new();
    let mut root = Node::pane("p1", "t1");
    root.split("p1", Axis::Row, Node::pane("p2", "t2"), "s1");
    let mut tab = hctui::workspace::Tab::new(
        "tb1",
        "网关漏洞增加打点",
        hctui::layout::Pane { id: "p1".into(), terminal: "t1".into(), size: Default::default(), name: String::new() },
    );
    tab.root = root;
    tab.focused = Some("p1".into());
    app.ws.add_space(hctui::workspace::Space::new("sp1", "hctui", "/Users/bytedance/codes/hctui", None, tab));
    app.ws.active = Some("sp1".into());
    for (addr, agent) in [("t1", "claude"), ("t2", "claude")] {
        app.model.terminals.insert(
            addr.into(),
            Terminal { address: addr.into(), agent: agent.into(), state: "idle".into(), live: true, ..Default::default() },
        );
    }
    let (w, h) = (140, 38);
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| hctui::ui::draw(f, &mut app)).unwrap();
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..h {
        let mut line = String::new();
        for x in 0..w {
            let c = &buf[(x, y)];
            let sym = c.symbol();
            line.push_str(if sym.is_empty() { " " } else { sym });
            if c.symbol().width() < 2 && (x + 1) < w {
                // keep one cell per char for ascii; wide chars handled below
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    println!("{out}");
    // color map of a few points
    let pts = [(1u16, 1u16), (1, 5), (w - 1, 1), (w - 1, h - 2), (app.sidebar_width + 2, 4)];
    for (x, y) in pts {
        let c = &buf[(x, y)];
        let fmt = |c: Color| match c {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            other => format!("{other:?}"),
        };
        println!("({x},{y}) fg={} bg={} sym={:?}", fmt(c.fg), fmt(c.bg), c.symbol());
    }
}
