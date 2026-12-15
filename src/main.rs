//! graphrat binary: thin TUI wrapper around the core library.

use std::error::Error;
use std::time::Duration;

use ratatui::{
    crossterm::event::{self, Event},
    DefaultTerminal,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut terminal = ratatui::init();
    let result = run(&mut terminal);
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal) -> Result<(), Box<dyn Error>> {
    let mut app = graphrat::App::default();
    loop {
        terminal.draw(|frame| graphrat::render(&app, frame))?;
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) => {
                    if app.handle_key(key) == graphrat::Action::Quit {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
