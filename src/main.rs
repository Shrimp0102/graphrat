//! graphrat binary: thin TUI wrapper around the core library.
//!
//! CLI usage:
//!   graphrat                  start with the demo curve sin(x) — transparent
//!   graphrat "x^2" "sin(x)"  start with your own expressions
//!   graphrat -o               paint the solid palette instead
//!   graphrat --config PATH    use an explicit config file
//!   graphrat -h | --help     show help
//!   graphrat -V | --version  show version

use std::error::Error;
use std::time::{Duration, Instant};

use ratatui::{
    crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture, Event, MouseEventKind},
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
    graphrat --csv data.csv      start from a CSV file of (x, y) pairs

OPTIONS:
    -o, --opaque                 paint the solid Catppuccin Mocha palette
                                 (backgrounds are transparent by default)
    -t, --transparent            force transparent (already the default)
        --config <path>          config file (default: ~/.config/graphrat/config.toml)
        --csv <path>             import (x, y) pairs from a CSV file as a
                                 point-list curve (repeatable; headers and
                                 # comments skipped)
        --export-svg <path>      render the plot to an SVG file and exit
                                 (batch mode — no TUI; combine with
                                 expressions or --csv)
        --export-png <path>      render the plot to a PNG file and exit
                                 (batch mode — no TUI; combine with
                                 expressions or --csv)
    -h, --help                   print this help and exit
    -V, --version                print version and exit

THEME (config file, [theme] section):
    transparent = true/false          transparent by default
    canvas_bg / panel_bg / bar_bg / select_bg = \"#11111b\", \"#rgb\", or \"default\"

KEYS (inside the TUI):
    i add expression       e edit selected      v hide/show curve
    d delete               Tab cycle selection  g reset view
    arrows pan             +/- zoom             h help
    [ ] step slider        , . switch slider    a animate
    q quit                 Esc close panel      t table
    mouse: drag sliders or pan the plot, wheel scrolls panels or zooms the plot

EXAMPLES:\n    graphrat \"tan(x)\"\n    graphrat --opaque \"x^2 - 4\" \"sqrt(x)\" \"2^x\"\n    graphrat \"d/dx sin(x)\" \"int(x^2, x, 0, x)\" \"sum(k=1..5, k*x)\"\n    graphrat --export-svg plot.svg \"x^2\" \"sin(x)\"\n    graphrat --export-png plot.png --csv data.csv\n";

fn main() -> Result<(), Box<dyn Error>> {
    // Parse arguments first so bad input exits cleanly before the terminal
    // is touched.
    let mut exprs: Vec<String> = Vec::new();
    // None = follow the config file; built-in default is transparent.
    let mut force: Option<bool> = None;
    let mut config_path: Option<std::path::PathBuf> = None;
    // Part 7: repeatable --csv imports, each becoming a point-list curve.
    let mut csv_paths: Vec<String> = Vec::new();
    // Part 5: batch export targets — when either is given, render and exit
    // without launching the TUI.
    let mut export_svg_path: Option<std::path::PathBuf> = None;
    let mut export_png_path: Option<std::path::PathBuf> = None;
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
            "-t" | "--transparent" => force = Some(true),
            "-o" | "--opaque" => force = Some(false),
            "--config" => match args.next() {
                Some(p) => config_path = Some(p.into()),
                None => {
                    eprintln!("graphrat: --config needs a path argument");
                    std::process::exit(1);
                }
            },
            "--csv" => match args.next() {
                Some(p) => csv_paths.push(p),
                None => {
                    eprintln!("graphrat: --csv needs a path argument");
                    std::process::exit(1);
                }
            },
            "--export-svg" => match args.next() {
                Some(p) => export_svg_path = Some(p.into()),
                None => {
                    eprintln!("graphrat: --export-svg needs a path argument");
                    std::process::exit(1);
                }
            },
            "--export-png" => match args.next() {
                Some(p) => export_png_path = Some(p.into()),
                None => {
                    eprintln!("graphrat: --export-png needs a path argument");
                    std::process::exit(1);
                }
            },
            // Everything else is an expression — including ones starting
            // with '-' (e.g. "-x^2"), so a typo'd flag surfaces as a parse
            // error rather than a CLI error.
            other => exprs.push(other.to_string()),
        }
    }
    // Fractal one-liner export: `graphrat --export-png out.png
    // "mandelbrot()"`.  The fractal calls are not graph expressions —
    // through the normal path they became empty plots that all looked
    // alike — so render them directly instead.
    if exprs.len() == 1 {
        if let (Some(path), Some(state)) = (
            export_png_path.as_ref(),
            graphrat::fractal::FractalState::from_expr(&exprs[0]),
        ) {
            let mut state = state;
            state.supersample = true; // one-shot export: antialias edges
            let (w, h): (u32, u32) = (1200, 800);
            let plot = graphrat::fractal::render(&state, w, h, 1, None);
            let img =
                image::RgbImage::from_raw(w, h, plot).ok_or("fractal render size mismatch")?;
            img.save(path)
                .map_err(|e| format!("PNG export failed: {e}"))?;
            println!("PNG export: {}", path.display());
            return Ok(());
        }
    }
    // Precedence: explicit flag > config file > built-in default (transparent).
    let cfg = match graphrat::config::load(config_path.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("graphrat: {e}");
            std::process::exit(1);
        }
    };
    let theme = match force {
        Some(f) => cfg.theme.with_transparent(f),
        None => cfg.theme,
    };
    let mut app = if exprs.is_empty() && csv_paths.is_empty() {
        graphrat::App::default().with_theme(theme)
    } else {
        let mut app = graphrat::App::empty().with_theme(theme);
        for expr in &exprs {
            if let Err(e) = app.add_expression(expr) {
                eprintln!("graphrat: invalid expression {expr:?}: {e}");
                std::process::exit(1);
            }
        }
        for path in &csv_paths {
            if let Err(e) = app.add_csv_file(std::path::Path::new(path)) {
                eprintln!("graphrat: {e}");
                std::process::exit(1);
            }
        }
        app
    };
    // Part 7: a CSV-only launch frames the imported data instead of the
    // default [-10, 10] window.
    if !csv_paths.is_empty() && exprs.is_empty() {
        app.zoom_to_fit();
    }
    app.markers_ascii = cfg.markers_ascii;

    // Part 5: batch export — render to SVG/PNG and exit without touching
    // the terminal. Both flags may be given; each export is independent.
    if export_svg_path.is_some() || export_png_path.is_some() {
        // Equal-aspect mode rescales the y span before anything draws,
        // exactly like the interactive render path.
        if app.equal_aspect {
            app.enforce_aspect(app.layout().plot_inner);
        }
        if let Some(path) = &export_svg_path {
            if let Err(e) = graphrat::export_svg(&app, path) {
                eprintln!("graphrat: {e}");
                std::process::exit(1);
            }
        }
        if let Some(path) = &export_png_path {
            if let Err(e) = graphrat::export_png(&app, path) {
                eprintln!("graphrat: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    let mut terminal = ratatui::init();
    // Mouse support: hover/click tracing + scroll zoom (SGR coordinates).
    execute!(std::io::stdout(), EnableMouseCapture).ok();
    let result = run(&mut terminal, &mut app);
    execute!(std::io::stdout(), DisableMouseCapture).ok();
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal, app: &mut graphrat::App) -> Result<(), Box<dyn Error>> {
    // Event-driven redraws: the screen only repaints when something that
    // affects it changed (input, animation step, resize) — an idle app burns
    // no CPU on repeated identical frames.
    let mut dirty = true;
    let mut next_tick = None;
    let period = Duration::from_millis(50);
    loop {
        // Decay the recent-input counter: the render triggered by an event
        // (and the frames right after it) runs at coarse precision, so
        // keyboard pans and hover frames stay fluid on integral-heavy plots.
        // When the counter expires the last drawn frame was still coarse
        // (the event's frame rendered at input_hot > 0), so mark the frame
        // dirty on the transition to zero: exactly one full-precision
        // redraw follows the input burst, then the app goes idle again.
        let prev_hot = app.input_hot;
        app.input_hot = app.input_hot.saturating_sub(1);
        if prev_hot > 0 && app.input_hot == 0 {
            dirty = true;
        }
        // Mouse movement and key repeats must not accelerate slider animation.
        if app.animation.is_some() {
            let now = Instant::now();
            let deadline = next_tick.get_or_insert(now + period);
            if now >= *deadline {
                app.advance_animation();
                *deadline = now + period;
                dirty = true;
            }
        } else {
            next_tick = None;
        }
        if dirty {
            terminal.draw(|frame| graphrat::render(app, frame))?;
            dirty = false;
        }
        let timeout = next_tick.map_or(Duration::from_millis(250), |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        if event::poll(timeout)? {
            let mut ev = event::read()?;
            // Coalesce bursts of mouse movement: drain immediately-queued
            // Moved events so rapid cursor travel only renders the latest
            // position. A non-Moved event stops the drain and is processed.
            if matches!(&ev, Event::Mouse(m) if m.kind == MouseEventKind::Moved) {
                while event::poll(Duration::ZERO)? {
                    match event::read()? {
                        Event::Mouse(m) if m.kind == MouseEventKind::Moved => ev = Event::Mouse(m),
                        other => {
                            ev = other;
                            break;
                        }
                    }
                }
            }
            match ev {
                Event::Key(key) => {
                    if app.handle_key(key) == graphrat::Action::Quit {
                        break;
                    }
                    app.input_hot = 4;
                    dirty = true;
                }
                Event::Mouse(mouse) => {
                    app.handle_mouse(mouse);
                    app.input_hot = 4;
                    dirty = true;
                }
                Event::Resize(_, _) => {
                    app.input_hot = 4;
                    dirty = true;
                }
                _ => {}
            }
        }
    }
    Ok(())
}
