//! graphrat binary: thin TUI wrapper around the core library.
//!
//! CLI usage:
//!   graphrat                  start with the demo curve sin(x)
//!   graphrat "x^2" "sin(x)"  start with your own expressions
//!   graphrat -t               transparent backgrounds (terminal shows through)
//!   graphrat --config PATH    use an explicit config file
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
    -t, --transparent            let your terminal's background show through
        --config <path>          config file (default: ~/.config/graphrat/config.toml)
    -h, --help                   print this help and exit
    -V, --version                print version and exit

THEME (config file, [theme] section):
    transparent = true/false          same as --transparent
    canvas_bg / panel_bg / bar_bg / select_bg = \"#101014\", \"#rgb\", or \"default\"

KEYS (inside the TUI):
    i add expression       e edit selected      v hide/show curve
    d delete               Tab cycle selection  g reset view
    arrows pan             +/- zoom             h help
    q / Esc quit           mouse: hover traces a curve, wheel zooms

EXAMPLES:
    graphrat \"tan(x)\"
    graphrat -t \"x^2 - 4\" \"sqrt(x)\" \"2^x\"
";

fn main() -> Result<(), Box<dyn Error>> {
    // Parse arguments first so bad input exits cleanly before the terminal
    // is touched.
    let mut exprs: Vec<String> = Vec::new();
    let mut transparent = false;
    let mut config_path: Option<std::path::PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("graphrat {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-t" | "--transparent" => transparent = true,
            "--config" => match args.next() {
                Some(p) => config_path = Some(p.into()),
                None => {
                    eprintln!("graphrat: --config needs a path argument");
                    std::process::exit(1);
                }
            },
            // Everything else is an expression — including ones starting
            // with '-' (e.g. "-x^2"), so a typo'd flag surfaces as a parse
            // error rather than a CLI error.
            other => exprs.push(other.to_string()),
        }
    }
    let theme = match graphrat::config::load(config_path.as_deref()) {
        Ok(t) => t.with_transparent(transparent || t.transparent),
        Err(e) => {
            eprintln!("graphrat: {e}");
            std::process::exit(1);
        }
    };
    let mut app = if exprs.is_empty() {
        graphrat::App::default().with_theme(theme)
    } else {
        let mut app = graphrat::App::empty().with_theme(theme);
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
