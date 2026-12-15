//! Headless demo renderer for graphrat.
//!
//! Renders app states as ASCII (TestBackend) so progress is visible without
//! running the TUI. Demo art is embedded in README.md — regenerate the
//! markdown section with `cargo run --example dump -- readme`.
//!
//! Usage:
//!   cargo run --example dump                 # print the "default" scenario
//!   cargo run --example dump -- <scenario>   # print one scenario
//!   cargo run --example dump -- all          # print every scenario
//!   cargo run --example dump -- readme       # print the README demo section

use graphrat::{compute_layout, render, App};
use ratatui::{
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::Rect,
    Terminal,
};

const WIDTH: u16 = 100;
const HEIGHT: u16 = 24;

/// A named demo scenario: name + builder returning (title, ascii art).
type Scenario = (&'static str, fn() -> (String, String));

/// Render `app` headlessly at the demo size and return the terminal as text.
fn render_ascii(app: &mut App) -> String {
    render_ascii_size(app, WIDTH, HEIGHT)
}

/// Render `app` headlessly at an explicit size.
fn render_ascii_size(app: &mut App, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    term.draw(|f| render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        let row: String = (0..width).map(|x| buf[(x, y)].symbol()).collect();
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

/// Synthesize a mouse click at a terminal cell and feed it to the app.
fn click(app: &mut App, col: u16, row: u16) {
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    });
}

/// Three demo curves: the seeded sin(x) plus x^2 and 1/x.
fn three_curves() -> App {
    let mut app = App::default();
    app.add_expression("x^2").expect("x^2");
    app.add_expression("1/x").expect("1/x");
    app
}

/// Plot inner rect for a WIDTH x HEIGHT frame (header + sidebar + borders).
fn plot_inner() -> Rect {
    compute_layout(Rect::new(0, 0, WIDTH, HEIGHT)).plot_inner
}

fn scenario_default() -> (String, String) {
    (
        "default — sin(x), x², 1/x in the Desmos palette".to_string(),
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

fn scenario_trace() -> (String, String) {
    let mut app = three_curves();
    // Render once so last_area is set, then click on the sin(x) peak
    // (x = pi/2) where it is unambiguously the nearest curve.
    let mut term = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).expect("test backend");
    term.draw(|f| render(&mut app, f)).expect("draw");
    let inner = plot_inner();
    let x = std::f64::consts::FRAC_PI_2;
    let col = inner.x + app.viewport.world_to_cell_x(inner, x);
    let y = graphrat::parser::eval(&app.curves[0].expr, x);
    let row = inner.y + app.viewport.world_to_cell_y(inner, y);
    click(&mut app, col, row);
    (
        "trace — mouse click near the sin(x) peak snaps to the curve, shows (x, y)".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_edit() -> (String, String) {
    let mut app = three_curves();
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)); // select x^2
    app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE)); // edit it
    type_keys(&mut app, "x^2 + 1"); // pre-filled buffer, uncommitted
    (
        "edit — editing curve 2 (x²), buffer pre-filled, uncommitted".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_hidden() -> (String, String) {
    let mut app = three_curves();
    app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE)); // hide sin(x)
    (
        "hidden — curve 1 toggled off with 'v' (dimmed in the sidebar)".to_string(),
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
        "help — key + mouse help overlay".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_wide() -> (String, String) {
    let mut app = three_curves();
    app.add_expression("2^x").expect("2^x");
    (
        "wide — fills a larger terminal: header bar, sidebar, status bar".to_string(),
        render_ascii_size(&mut app, 140, 36),
    )
}

fn main() {
    let scenarios: [Scenario; 8] = [
        ("default", scenario_default),
        ("zoom", scenario_zoom),
        ("trace", scenario_trace),
        ("edit", scenario_edit),
        ("hidden", scenario_hidden),
        ("error", scenario_error),
        ("help", scenario_help),
        ("wide", scenario_wide),
    ];
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        None => {
            let (title, art) = scenario_default();
            println!("== {title} ==\n{art}");
        }
        Some("all") => {
            for (name, f) in scenarios {
                let (title, art) = f();
                println!("== {name}: {title} ==\n{art}");
            }
        }
        Some("readme") => {
            // Markdown section for README.md: the showcase scenarios.
            for (name, f) in scenarios {
                if matches!(name, "default" | "trace" | "wide" | "help") {
                    let (title, art) = f();
                    println!("### {title}\n\n```text\n{art}```");
                }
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
