//! The window on a real core: it lists what the core runs, draws it, and the
//! panes come alive from the attach stream.

mod common;

use common::{Session, Window, marker};

#[test]
fn the_window_shows_a_terminal_the_core_runs() {
    let session = Session::new();
    session.run_showing(&["sh", "-c", &marker("hello from the core")], "hello from the core");
    let mut window = Window::open(&session);
    window.settle(std::time::Duration::from_millis(800));
    eprintln!("VIEWS:\n{}", window.debug_views());
    eprintln!("SCREEN:\n{}", window.screen());
    window.until("the pane to show the program", |w| w.screen().contains("hello from the core"));
    assert!(window.screen().contains("This computer"), "the sidebar groups spaces");
}
