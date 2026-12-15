use graphrat::{render, App};
use ratatui::{backend::TestBackend, Terminal};
fn main() {
    let mut app = App::default();
    app.add_expression("x^2").unwrap();
    app.add_expression("1/x").unwrap();
    let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
    term.draw(|f| render(&mut app, f)).unwrap();
    let buf = term.backend().buffer().clone();
    for y in 0..24 {
        let row: String = (0..100).map(|x| buf[(x, y)].symbol()).collect();
        println!("{}", row.trim_end());
    }
}
