//! Headless demo renderer for graphrat.
//!
//! Renders app states as ASCII (TestBackend) so progress is visible without
//! running the TUI. Snapshots are committed under `demos/` and refreshed on
//! every feature milestone.
//!
//! Usage:
//!   cargo run --example dump                # print the "default" scenario
//!   cargo run --example dump -- <scenario>  # print one scenario
//!   cargo run --example dump -- all         # write every scenario to demos/

use graphrat::{render, App};
use ratatui::{
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    Terminal,
};

const WIDTH: u16 = 100;
const HEIGHT: u16 = 24;

/// A named demo scenario: name + builder returning (title, ascii art).
type Scenario = (&'static str, fn() -> (String, String));

/// Render `app` headlessly and return the terminal as plain text.
fn render_ascii(app: &mut App) -> String {
    let mut term = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).expect("test backend");
    term.draw(|f| render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..HEIGHT {
        let row: String = (0..WIDTH).map(|x| buf[(x, y)].symbol()).collect();
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}

/// Feed plain text through the app's key handler (Enter = commit, Tab = select).
fn type_keys(app: &mut App, s: &str) {
    for c in s.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\t' => KeyCode::Tab,
            _ => KeyCode::Char(c),
        };
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// Three demo curves: the seeded sin(x) plus x^2 and 1/x.
fn three_curves() -> App {
    let mut app = App::default();
    app.add_expression("x^2").expect("x^2");
    app.add_expression("1/x").expect("1/x");
    app
}

fn scenario_default() -> (String, String) {
    (
        "default — three curves (sin(x), x^2, 1/x) with M1 tick labels".to_string(),
        render_ascii(&mut three_curves()),
    )
}

fn scenario_zoom() -> (String, String) {
    let mut app = three_curves();
    // Zoom in three steps: y-axis tick labels appear at this density.
    for _ in 0..3 {
        app.handle_key(KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE));
    }
    (
        "zoom — zoomed in, y-axis tick labels visible".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_edit() -> (String, String) {
    let mut app = three_curves();
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)); // select x^2
    app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE)); // edit it
    type_keys(&mut app, "x^2 + 1"); // pre-filled buffer, uncommitted
    (
        "edit — editing curve 2 (x^2), buffer pre-filled, uncommitted".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_hidden() -> (String, String) {
    let mut app = three_curves();
    app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE)); // hide sin(x)
    (
        "hidden — curve 1 toggled off with 'v'".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_error() -> (String, String) {
    let mut app = App::default();
    type_keys(&mut app, "2xx\n"); // invalid expression -> parse error in status
    (
        "error — invalid expression shows the parse error in the status bar".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_help() -> (String, String) {
    let mut app = three_curves();
    app.handle_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
    (
        "help — key help overlay".to_string(),
        render_ascii(&mut app),
    )
}

fn main() {
    let scenarios: [Scenario; 6] = [
        ("default", scenario_default),
        ("zoom", scenario_zoom),
        ("edit", scenario_edit),
        ("hidden", scenario_hidden),
        ("error", scenario_error),
        ("help", scenario_help),
    ];
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        None => {
            let (title, art) = scenario_default();
            println!("== {title} ==\n{art}");
        }
        Some("all") => {
            std::fs::create_dir_all("demos").expect("create demos/");
            for (name, f) in scenarios {
                let (title, art) = f();
                let path = format!("demos/{name}.txt");
                std::fs::write(&path, format!("graphrat demo: {title}\n\n{art}"))
                    .unwrap_or_else(|e| panic!("write {path}: {e}"));
                println!("wrote {path}");
            }
        }
        Some(name) => match scenarios.iter().find(|(n, _)| *n == name) {
            Some((_, f)) => {
                let (title, art) = f();
                println!("== {title} ==\n{art}");
            }
            None => {
                eprintln!("unknown scenario '{name}'; available:");
                for (n, _) in scenarios {
                    eprintln!("  {n}");
                }
                std::process::exit(1);
            }
        },
    }
}
