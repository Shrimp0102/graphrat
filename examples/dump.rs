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
//!   cargo run --example dump -- ansi         # full-color showcase (24-bit
//!                                            # ANSI; view with `less -R`)
//!   cargo run --example dump -- transparent  # transparent + custom-palette
//!                                            # showcase (view with `less -R`)

use graphrat::{compute_layout, render, App, Theme};
use ratatui::{
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::Rect,
    style::{Color, Modifier},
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

/// SGR escape sequence for one color; `bg = true` emits background codes.
fn sgr_color(c: Color, bg: bool) -> String {
    let idx = match c {
        Color::Black => Some(0),
        Color::Red => Some(1),
        Color::Green => Some(2),
        Color::Yellow => Some(3),
        Color::Blue => Some(4),
        Color::Magenta => Some(5),
        Color::Cyan => Some(6),
        Color::Gray => Some(7),
        Color::DarkGray => Some(8),
        Color::LightRed => Some(9),
        Color::LightGreen => Some(10),
        Color::LightYellow => Some(11),
        Color::LightBlue => Some(12),
        Color::LightMagenta => Some(13),
        Color::LightCyan => Some(14),
        Color::White => Some(15),
        _ => None,
    };
    match idx {
        Some(n) if n <= 7 => format!("\x1b[{}m", if bg { 40 + n } else { 30 + n }),
        Some(n) => format!("\x1b[{}m", if bg { 92 + n } else { 82 + n }),
        None => match c {
            Color::Rgb(r, g, b) => {
                if bg {
                    format!("\x1b[48;2;{r};{g};{b}m")
                } else {
                    format!("\x1b[38;2;{r};{g};{b}m")
                }
            }
            _ => {
                if bg {
                    "\x1b[49m".to_string()
                } else {
                    "\x1b[39m".to_string()
                }
            }
        },
    }
}

/// Render `app` in full color (24-bit ANSI escapes) for live terminal viewing.
/// Emits an SGR change only when a cell's fg/bg/bold differs from the previous
/// cell, so the output stays compact.
fn render_ansi(app: &mut App, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    term.draw(|f| render(app, f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    let mut prev_fg: Option<Color> = None;
    let mut prev_bg: Option<Color> = None;
    let mut prev_bold = false;
    for y in 0..height {
        for x in 0..width {
            let cell = &buf[(x, y)];
            let bold = cell.modifier.contains(Modifier::BOLD);
            if Some(cell.fg) != prev_fg {
                out.push_str(&sgr_color(cell.fg, false));
                prev_fg = Some(cell.fg);
            }
            if Some(cell.bg) != prev_bg {
                out.push_str(&sgr_color(cell.bg, true));
                prev_bg = Some(cell.bg);
            }
            if bold != prev_bold {
                out.push_str(if bold { "\x1b[1m" } else { "\x1b[22m" });
                prev_bold = bold;
            }
            out.push_str(cell.symbol());
        }
        out.push_str("\x1b[0m\n");
        prev_fg = None;
        prev_bg = None;
        prev_bold = false;
    }
    out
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

/// Three demo curves on the solid palette — the ANSI showcase paints surfaces.
fn three_curves_solid() -> App {
    three_curves().with_theme(Theme::default().with_transparent(false))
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
    let y = app.curves[0].point_at(x).expect("explicit").1;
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

fn scenario_m2() -> (String, String) {
    let mut app = App::default();
    app.delete_last(); // drop the seeded sin(x)
    app.add_expression("(cos(t), sin(t))").expect("circle");
    app.add_expression("r=1+sin(theta)").expect("cardioid");
    app.add_expression("(2, 3)").expect("point");
    (
        "m2 — parametric circle, polar cardioid, point (2, 3)".to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_m3() -> (String, String) {
    let mut app = App::default();
    app.delete_last(); // drop the seeded sin(x)
    app.add_expression("x^2+y^2=1").expect("circle");
    app.add_expression("y>x^2-2").expect("shaded region");
    app.add_expression("(x^2-4)/(x-2) {x != 2}")
        .expect("line with hole");
    (
        "m3 — implicit circle, shaded inequality (dashed boundary), line with a hole at (2, 4)"
            .to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_m4() -> (String, String) {
    let mut app = App::default();
    app.delete_last(); // drop the seeded sin(x)
    app.add_expression("[1, 2, 7, 10]").expect("data list");
    app.add_expression("y~mx+b").expect("linear fit");
    app.add_expression("a*x^2-2").expect("slider parabola");
    // Move the slider a to 0.5 and select the parabola so the status bar
    // shows the active parameter chip.
    app.set_param("a", 0.5);
    app.selected = 2;
    (
        "m4 — data list ●, least-squares fit y~mx+b, slider parabola 0.5x²-2 with root markers ◇"
            .to_string(),
        render_ascii(&mut app),
    )
}

fn scenario_m6() -> (String, String) {
    let mut app = App::empty();
    app.add_expression("sin(x)").expect("sine");
    app.add_expression("d/dx sin(x)").expect("derivative");
    app.add_expression("int(sin(x), x, 0, x)")
        .expect("accumulation");
    (
        "m6 — sin(x), its derivative d/dx sin(x) = cos(x), and its accumulation int(sin(x), x, 0, x) = 1-cos(x)"
            .to_string(),
        render_ascii(&mut app),
    )
}

/// The "paper" scenario: fractions stack like on paper, and constant
/// expressions (definite integrals, numeric sums) show "= value" in the
/// sidebar instead of being plotted as flat lines.
fn scenario_paper() -> (String, String) {
    let mut app = App::default(); // seeds sin(x)
    app.add_expression("(x^2+1)/(x-2)").expect("fraction");
    app.add_expression("int(x^2, x, 0, 2)").expect("integral");
    app.add_expression("sum(k=1..4, k^2)").expect("sum");
    (
        "paper — stacked fractions; constants show = value, not plotted".to_string(),
        render_ascii(&mut app),
    )
}

/// The "surface" scenario: isometric 3D wireframe. `z = sin(x)·cos(y)`
/// is sampled over the visible x/y domain and projected with z lifting —
/// one surface per plot, since each mesh fits the plot rect on its own.
/// A bounded wave reads far better than a polynomial saddle, whose huge
/// z range stretches the iso projection into speckle.
fn scenario_surface() -> (String, String) {
    let mut app = App::empty();
    app.add_expression("z = sin(x) * cos(y)").expect("wave");
    (
        "surface — isometric 3D wireframe: wave z = sin(x)·cos(y) over the visible x/y domain"
            .to_string(),
        render_ascii_size(&mut app, 130, 34),
    )
}

fn main() {
    let scenarios: [Scenario; 14] = [
        ("default", scenario_default),
        ("zoom", scenario_zoom),
        ("trace", scenario_trace),
        ("edit", scenario_edit),
        ("hidden", scenario_hidden),
        ("error", scenario_error),
        ("help", scenario_help),
        ("wide", scenario_wide),
        ("m2", scenario_m2),
        ("m3", scenario_m3),
        ("m4", scenario_m4),
        ("m6", scenario_m6),
        ("paper", scenario_paper),
        ("surface", scenario_surface),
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
                if matches!(
                    name,
                    "default"
                        | "trace"
                        | "wide"
                        | "help"
                        | "m2"
                        | "m3"
                        | "m4"
                        | "m6"
                        | "paper"
                        | "surface"
                ) {
                    let (title, art) = f();
                    println!("### {title}\n\n```text\n{art}```");
                }
            }
        }
        Some("ansi") => {
            // Full-color showcase: the same states rendered with the real
            // palette (24-bit ANSI, solid theme). Pipe through `less -R` or
            // view directly.
            let mut app = three_curves_solid();
            print!("{}", render_ansi(&mut app, WIDTH, HEIGHT));
            // Trace in action: click the sin(x) peak, snapped readout visible.
            let mut app = three_curves_solid();
            let mut term = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).expect("test backend");
            term.draw(|f| render(&mut app, f)).expect("draw");
            let inner = plot_inner();
            let x = std::f64::consts::FRAC_PI_2;
            let col = inner.x + app.viewport.world_to_cell_x(inner, x);
            let y = app.curves[0].point_at(x).expect("explicit").1;
            let row = inner.y + app.viewport.world_to_cell_y(inner, y);
            click(&mut app, col, row);
            print!("{}", render_ansi(&mut app, WIDTH, HEIGHT));
            // Help modal over the plot.
            let mut app = three_curves_solid();
            app.handle_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
            print!("{}", render_ansi(&mut app, WIDTH, HEIGHT));
            // Wide layout with a fourth curve.
            let mut app = three_curves_solid();
            app.add_expression("2^x").expect("2^x");
            print!("{}", render_ansi(&mut app, 140, 36));
        }
        Some("transparent") => {
            // Transparent + custom-palette showcase (view with `less -R`).
            // Frame 1: the default look — surfaces fall back to the terminal
            // default, so a wallpaper/blur/opacity terminal shows through.
            let mut app = three_curves();
            print!("{}", render_ansi(&mut app, WIDTH, HEIGHT));
            // Frame 2: help modal in the default transparent mode — no
            // backdrop dimming, but the card stays solid so curves can't
            // bleed through.
            let mut app = three_curves();
            app.handle_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
            print!("{}", render_ansi(&mut app, WIDTH, HEIGHT));
            // Frame 3: custom palette — the same knobs a [theme] config
            // section sets (canvas_bg/panel_bg/bar_bg/select_bg).
            let custom = Theme {
                transparent: false,
                canvas_bg: Color::Rgb(250, 250, 250),
                panel_bg: Color::Rgb(235, 235, 240),
                bar_bg: Color::Rgb(215, 215, 222),
                select_bg: Color::Rgb(190, 190, 200),
            };
            let mut app = three_curves().with_theme(custom);
            print!("{}", render_ansi(&mut app, WIDTH, HEIGHT));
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
