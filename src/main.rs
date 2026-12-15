//! graphrat binary: thin TUI wrapper around the core library.

use std::error::Error;
use std::time::Duration;

use ratatui::{
    crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture, Event},
        execute,
    },
    DefaultTerminal,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut terminal = ratatui::init();
    // Mouse support: hover/click tracing + scroll zoom (SGR coordinates).
    execute!(std::io::stdout(), EnableMouseCapture).ok();
    let result = run(&mut terminal);
    execute!(std::io::stdout(), DisableMouseCapture).ok();
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal) -> Result<(), Box<dyn Error>> {
    let mut app = graphrat::App::default();
    loop {
        terminal.draw(|frame| graphrat::render(&mut app, frame))?;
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
