//! Core library for graphrat: viewport math, app state, and rendering.
//!
//! The binary (`src/main.rs`) is a thin TUI wrapper; everything testable
//! lives here so CI can exercise rendering headlessly (TestBackend) without
//! a terminal.

use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Layout, Rect},
    style::{Color, Stylize},
    symbols::Marker,
    text::Line,
    widgets::{
        canvas::{Canvas, Line as CanvasLine},
        Block, Paragraph,
    },
    Frame,
};

/// What the event loop should do after handling a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Continue,
    Quit,
}

/// Axis-aligned view window into the world coordinate plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            x_min: -10.0,
            x_max: 10.0,
            y_min: -6.0,
            y_max: 6.0,
        }
    }
}

impl Viewport {
    /// Build a viewport centered at (`x_center`, `y_center`) with the given spans.
    pub fn new(x_center: f64, y_center: f64, x_span: f64, y_span: f64) -> Self {
        Self {
            x_min: x_center - x_span / 2.0,
            x_max: x_center + x_span / 2.0,
            y_min: y_center - y_span / 2.0,
            y_max: y_center + y_span / 2.0,
        }
    }

    pub fn x_span(&self) -> f64 {
        self.x_max - self.x_min
    }

    pub fn y_span(&self) -> f64 {
        self.y_max - self.y_min
    }

    pub fn x_center(&self) -> f64 {
        (self.x_min + self.x_max) / 2.0
    }

    pub fn y_center(&self) -> f64 {
        (self.y_min + self.y_max) / 2.0
    }

    /// World -> cell coordinates relative to `area`. `None` if the point lies
    /// outside the area.
    pub fn world_to_cell(&self, x: f64, y: f64, area: Rect) -> Option<(u16, u16)> {
        let (w, h) = (f64::from(area.width), f64::from(area.height));
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let fx = (x - self.x_min) / self.x_span() * w;
        let fy = (self.y_max - y) / self.y_span() * h;
        if !(0.0..=w).contains(&fx) || !(0.0..=h).contains(&fy) {
            return None;
        }
        Some((fx as u16, fy as u16))
    }

    /// Cell coordinates (relative to `area`) -> world.
    pub fn cell_to_world(&self, cx: u16, cy: u16, area: Rect) -> (f64, f64) {
        let w = f64::from(area.width.max(1));
        let h = f64::from(area.height.max(1));
        let x = self.x_min + f64::from(cx) / w * self.x_span();
        let y = self.y_max - f64::from(cy) / h * self.y_span();
        (x, y)
    }

    /// Scale both spans around the center. `factor > 1` zooms out.
    pub fn zoom(&mut self, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (cx, cy) = (self.x_center(), self.y_center());
        *self = Self::new(cx, cy, self.x_span() * factor, self.y_span() * factor);
    }

    /// Shift the window by world-unit deltas (positive `dy` moves the view up).
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.x_min += dx;
        self.x_max += dx;
        self.y_min += dy;
        self.y_max += dy;
    }

    /// Tick spacing: the 1/2/5 x 10^n value such that `span / step <= max_ticks`.
    pub fn nice_step(span: f64, max_ticks: u16) -> f64 {
        let raw = span / f64::from(max_ticks.max(1));
        if !raw.is_finite() || raw <= 0.0 {
            return 1.0;
        }
        let mag = 10f64.powf(raw.log10().floor());
        let norm = raw / mag;
        let mult = if norm <= 1.0 {
            1.0
        } else if norm <= 2.0 {
            2.0
        } else if norm <= 5.0 {
            5.0
        } else {
            10.0
        };
        mag * mult
    }
}

/// Top-level application state.
///
/// Research stage (M0): the plot area renders a hard-coded demo curve;
/// expression input, parsing, and real curves land in M1.
#[derive(Debug)]
pub struct App {
    pub viewport: Viewport,
    pub help_visible: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            viewport: Viewport::default(),
            help_visible: false,
        }
    }
}

/// Pan step as a fraction of the visible span.
const PAN_FRACTION: f64 = 0.1;
/// Zoom factor per keypress.
const ZOOM_STEP: f64 = 1.3;
/// Demo curve label shown in the sidebar until M1.
pub const DEMO_LABEL: &str = "y = sin(x)";

impl App {
    /// Handle one key press.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        match (key.modifiers, key.code) {
            (KeyModifiers::CONTROL, KeyCode::Char('c'))
            | (KeyModifiers::NONE, KeyCode::Char('q'))
            | (KeyModifiers::NONE, KeyCode::Esc) => Action::Quit,
            (KeyModifiers::NONE, KeyCode::Char('h')) | (KeyModifiers::NONE, KeyCode::Char('?')) => {
                self.help_visible = !self.help_visible;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('g')) => {
                self.viewport = Viewport::default();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('+'))
            | (KeyModifiers::SHIFT, KeyCode::Char('=')) => {
                self.viewport.zoom(1.0 / ZOOM_STEP);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('-')) | (KeyModifiers::NONE, KeyCode::Char('_')) => {
                self.viewport.zoom(ZOOM_STEP);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Left) => {
                self.viewport
                    .pan(-self.viewport.x_span() * PAN_FRACTION, 0.0);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Right) => {
                self.viewport
                    .pan(self.viewport.x_span() * PAN_FRACTION, 0.0);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Up) => {
                self.viewport
                    .pan(0.0, self.viewport.y_span() * PAN_FRACTION);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Down) => {
                self.viewport
                    .pan(0.0, -self.viewport.y_span() * PAN_FRACTION);
                Action::Continue
            }
            _ => Action::Continue,
        }
    }
}

/// Draw one frame: sidebar + plot canvas + status bar, plus the help overlay.
pub fn render(app: &App, frame: &mut Frame) {
    let rows = Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).split(frame.area());
    let main = rows[0];
    let status = rows[1];
    let cols = Layout::horizontal([Constraint::Length(26), Constraint::Min(20)]).split(main);
    let sidebar = cols[0];
    let plot = cols[1];

    render_sidebar(frame, sidebar);
    render_plot(app, frame, plot);
    render_status(app, frame, status);
    if app.help_visible {
        render_help(frame);
    }
}

fn render_sidebar(frame: &mut Frame, area: Rect) {
    let text = vec![
        Line::from("graphrat".bold()),
        Line::from(""),
        Line::from("research stage (M0)"),
        Line::from(""),
        Line::from("expressions:"),
        Line::from(format!("  {}  [demo]", DEMO_LABEL)),
        Line::from(""),
        Line::from("h  help"),
        Line::from("q  quit"),
        Line::from("arrows  pan"),
        Line::from("+/−  zoom"),
        Line::from("g  reset view"),
    ];
    frame.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" expressions ")),
        area,
    );
}

fn render_plot(app: &App, frame: &mut Frame, area: Rect) {
    let vp = app.viewport;
    let canvas = Canvas::default()
        .block(Block::bordered().title(" plot "))
        .x_bounds([vp.x_min, vp.x_max])
        .y_bounds([vp.y_min, vp.y_max])
        .marker(Marker::Braille)
        .paint(|ctx| {
            // Grid at 1/2/5 x 10^n spacing.
            let xstep = Viewport::nice_step(vp.x_span(), (area.width / 8).max(4));
            let ystep = Viewport::nice_step(vp.y_span(), (area.height / 4).max(4));
            let mut gx = (vp.x_min / xstep).ceil() * xstep;
            while gx <= vp.x_max {
                ctx.draw(&CanvasLine {
                    x1: gx,
                    y1: vp.y_min,
                    x2: gx,
                    y2: vp.y_max,
                    color: Color::DarkGray,
                });
                gx += xstep;
            }
            let mut gy = (vp.y_min / ystep).ceil() * ystep;
            while gy <= vp.y_max {
                ctx.draw(&CanvasLine {
                    x1: vp.x_min,
                    y1: gy,
                    x2: vp.x_max,
                    y2: gy,
                    color: Color::DarkGray,
                });
                gy += ystep;
            }
            // Axes through the origin when visible.
            if vp.x_min <= 0.0 && 0.0 <= vp.x_max {
                ctx.draw(&CanvasLine {
                    x1: 0.0,
                    y1: vp.y_min,
                    x2: 0.0,
                    y2: vp.y_max,
                    color: Color::Gray,
                });
            }
            if vp.y_min <= 0.0 && 0.0 <= vp.y_max {
                ctx.draw(&CanvasLine {
                    x1: vp.x_min,
                    y1: 0.0,
                    x2: vp.x_max,
                    y2: 0.0,
                    color: Color::Gray,
                });
            }
            // Demo curve y = sin(x): two samples per cell, segments broken
            // across jumps larger than one viewport height (asymptote guard).
            let samples = usize::from(area.width) * 2;
            let jump = vp.y_span();
            let mut prev: Option<(f64, f64)> = None;
            for i in 0..=samples {
                let x = vp.x_min + vp.x_span() * i as f64 / samples as f64;
                let y = x.sin();
                if let Some((px, py)) = prev {
                    if (y - py).abs() < jump {
                        ctx.draw(&CanvasLine {
                            x1: px,
                            y1: py,
                            x2: x,
                            y2: y,
                            color: Color::Cyan,
                        });
                    }
                }
                prev = Some((x, y));
            }
        });
    frame.render_widget(canvas, area);
}

fn render_status(app: &App, frame: &mut Frame, area: Rect) {
    let vp = &app.viewport;
    let text = format!(
        " x [{:.3}, {:.3}]  y [{:.3}, {:.3}]   graphrat M0 — press h for help",
        vp.x_min, vp.x_max, vp.y_min, vp.y_max
    );
    frame.render_widget(Paragraph::new(text).style(Color::DarkGray), area);
}

fn render_help(frame: &mut Frame) {
    let full = frame.area();
    let w = (u64::from(full.width) * 64 / 100).max(1) as u16;
    let h = (u64::from(full.height) * 60 / 100).max(1) as u16;
    let area = Rect::new(
        full.x + (full.width - w) / 2,
        full.y + (full.height - h) / 2,
        w,
        h,
    );
    let text = vec![
        Line::from("graphrat — help".bold()),
        Line::from(""),
        Line::from("Navigation"),
        Line::from("  arrows    pan the view"),
        Line::from("  + / -     zoom in / out"),
        Line::from("  g         reset to default view"),
        Line::from("  q / Esc   quit"),
        Line::from(""),
        Line::from("Status"),
        Line::from("  Research stage (M0): the plot renders axes, grid, and"),
        Line::from("  a demo curve (y = sin(x)) on a braille canvas to prove"),
        Line::from("  the stack. Expression input and real plotting land in"),
        Line::from("  M1 — see docs/FEATURES.md for the full plan."),
    ];
    frame.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" help ")),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn world_to_cell_roundtrips() {
        let vp = Viewport::default();
        let area = Rect::new(0, 0, 80, 24);
        let (cx, cy) = vp.world_to_cell(1.0, 2.0, area).expect("point in range");
        let (x, y) = vp.cell_to_world(cx, cy, area);
        assert!((x - 1.0).abs() < 0.3, "x roundtrip: {x}");
        assert!((y - 2.0).abs() < 0.3, "y roundtrip: {y}");
    }

    #[test]
    fn world_to_cell_rejects_out_of_range() {
        let vp = Viewport::default();
        let area = Rect::new(0, 0, 80, 24);
        assert!(vp.world_to_cell(100.0, 0.0, area).is_none());
        assert!(vp.world_to_cell(0.0, 100.0, area).is_none());
    }

    #[test]
    fn zoom_preserves_center_and_scales_spans() {
        let mut vp = Viewport::new(1.0, 2.0, 4.0, 8.0);
        vp.zoom(2.0);
        assert!((vp.x_center() - 1.0).abs() < 1e-9);
        assert!((vp.y_center() - 2.0).abs() < 1e-9);
        assert!((vp.x_span() - 8.0).abs() < 1e-9);
        assert!((vp.y_span() - 16.0).abs() < 1e-9);
    }

    #[test]
    fn pan_shifts_window() {
        let mut vp = Viewport::default();
        vp.pan(2.0, -1.0);
        assert!((vp.x_min + 8.0).abs() < 1e-9);
        assert!((vp.x_max - 12.0).abs() < 1e-9);
        assert!((vp.y_min + 7.0).abs() < 1e-9);
        assert!((vp.y_max - 5.0).abs() < 1e-9);
    }

    #[test]
    fn nice_step_picks_one_two_five() {
        assert_eq!(Viewport::nice_step(10.0, 10), 1.0);
        assert_eq!(Viewport::nice_step(1.0, 10), 0.1);
        assert_eq!(Viewport::nice_step(100.0, 10), 10.0);
        assert_eq!(Viewport::nice_step(7.0, 4), 2.0);
        assert_eq!(Viewport::nice_step(0.0, 10), 1.0);
    }

    #[test]
    fn handle_key_quit_and_view_controls() {
        let mut app = App::default();
        assert_eq!(app.handle_key(key(KeyCode::Char('q'))), Action::Quit);
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Quit);

        let mut app = App::default();
        let before = app.viewport;
        app.handle_key(key(KeyCode::Right));
        assert_ne!(app.viewport, before);
        app.handle_key(key(KeyCode::Char('+')));
        app.handle_key(key(KeyCode::Char('g')));
        assert_eq!(app.viewport, Viewport::default());
        app.handle_key(key(KeyCode::Char('h')));
        assert!(app.help_visible);
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn renders_grid_axes_and_demo_curve() {
        let app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        terminal.draw(|frame| render(&app, frame)).expect("draw");
        let symbols: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert!(
            symbols
                .chars()
                .any(|c| ('\u{2800}'..='\u{28FF}').contains(&c)),
            "expected braille glyphs from plotted content"
        );
        assert!(symbols.contains('│'), "expected block borders");
    }
}
