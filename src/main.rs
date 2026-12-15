//! graphrat binary: thin TUI wrapper around the core library.
//!
//! CLI usage:
//!   graphrat                  start with the demo curve sin(x)
//!   graphrat "x^2" "sin(x)"  start with your own expressions
//!   graphrat -h | --help     show help
//!   graphrat -V | --version  show version

use std::error::Error;
use std::time::Duration;

use ratatui::{
    crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture, Event},
        execute,
    },
    DefaultTerminal,
};

const HELP: &str = "\
graphrat — a Desmos-style graphing calculator for the terminal

USAGE:
    graphrat                     start with the demo curve sin(x)
    graphrat <expr>...           start with your own expressions, e.g.
                                 graphrat \"x^2\" \"sin(x)\" \"1/x\"

OPTIONS:
    -h, --help                   print this help and exit
    -V, --version                print version and exit

KEYS (inside the TUI):
    i add expression       e edit selected      v hide/show curve
    d delete               Tab cycle selection  g reset view
    arrows pan             +/- zoom             h help
    q / Esc quit           mouse: hover traces a curve, wheel zooms

EXAMPLES:
    graphrat \"tan(x)\"
    graphrat \"x^2 - 4\" \"sqrt(x)\" \"2^x\"
";

fn main() -> Result<(), Box<dyn Error>> {
    // Parse arguments first so bad input exits cleanly before the terminal
    // is touched.
    let mut exprs: Vec<String> = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("graphrat {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            other => exprs.push(other.to_string()),
        }
    }
    let mut app = if exprs.is_empty() {
        graphrat::App::default()
    } else {
        let mut app = graphrat::App::empty();
        for expr in &exprs {
            if let Err(e) = app.add_expression(expr) {
                eprintln!("graphrat: invalid expression {expr:?}: {e}");
                std::process::exit(1);
            }
        }
        app
    };

    let mut terminal = ratatui::init();
    // Mouse support: hover/click tracing + scroll zoom (SGR coordinates).
    execute!(std::io::stdout(), EnableMouseCapture).ok();
    let result = run(&mut terminal, &mut app);
    execute!(std::io::stdout(), DisableMouseCapture).ok();
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal, app: &mut graphrat::App) -> Result<(), Box<dyn Error>> {
    loop {
        terminal.draw(|frame| graphrat::render(app, frame))?;
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) => {
                    if app.handle_key(key) == graphrat::Action::Quit {
                        break;
                    }
                }
                Event::Mouse(mouse) => {
                    app.handle_mouse(mouse);
                }
                _ => {}
            }
        }
    }
    Ok(())
}
