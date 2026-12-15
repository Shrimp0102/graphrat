//! Core library for graphrat: viewport math, expression parsing, app state,
//! and rendering.
//!
//! The binary (`src/main.rs`) is a thin TUI wrapper; everything testable
//! lives here so CI can exercise rendering headlessly (TestBackend) without
//! a terminal.

pub mod parser;

use parser::Expr;

use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Layout, Rect},
    style::{Color, Stylize},
    symbols::Marker,
    text::{Line, Span},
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

/// World-space viewport: the visible rectangle in math coordinates.
///
/// Pure math — no rendering dependencies — so pan/zoom can be unit tested.
#[derive(Debug, Clone, PartialEq)]
pub struct Viewport {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
}

impl Default for Viewport {
    /// Default view: roughly `[-10, 10]` on both axes.
    fn default() -> Self {
        Self {
            x_min: -10.0,
            x_max: 10.0,
            y_min: -10.0,
            y_max: 10.0,
        }
    }
}

impl Viewport {
    pub fn x_span(&self) -> f64 {
        self.x_max - self.x_min
    }

    pub fn y_span(&self) -> f64 {
        self.y_max - self.y_min
    }

    /// Map world x to a cell column within `area` (cell centers align with
    /// the world grid; result clamped to the area).
    pub fn world_to_cell_x(&self, area: Rect, x: f64) -> u16 {
        let frac = (x - self.x_min) / self.x_span();
        let col = frac * f64::from(area.width) - 0.5;
        col.clamp(0.0, f64::from(area.width.saturating_sub(1))) as u16
    }

    /// Map world y to a cell row within `area` (row 0 is the top).
    pub fn world_to_cell_y(&self, area: Rect, y: f64) -> u16 {
        let frac = (self.y_max - y) / self.y_span();
        let row = frac * f64::from(area.height) - 0.5;
        row.clamp(0.0, f64::from(area.height.saturating_sub(1))) as u16
    }

    /// Map a cell position back to world coordinates (cell centers).
    pub fn cell_to_world(&self, area: Rect, col: u16, row: u16) -> (f64, f64) {
        let x = self.x_min + (f64::from(col) + 0.5) / f64::from(area.width) * self.x_span();
        let y = self.y_max - (f64::from(row) + 0.5) / f64::from(area.height) * self.y_span();
        (x, y)
    }

    /// Pan by a fraction of the visible span (both axes).
    pub fn pan(&mut self, dx_frac: f64, dy_frac: f64) {
        let dx = self.x_span() * dx_frac;
        let dy = self.y_span() * dy_frac;
        self.x_min += dx;
        self.x_max += dx;
        self.y_min += dy;
        self.y_max += dy;
    }

    /// Zoom around the viewport center. `factor > 1` zooms out,
    /// `factor < 1` zooms in.
    pub fn zoom(&mut self, factor: f64) {
        let cx = (self.x_min + self.x_max) / 2.0;
        let cy = (self.y_min + self.y_max) / 2.0;
        let half_w = self.x_span() / 2.0 * factor;
        let half_h = self.y_span() / 2.0 * factor;
        self.x_min = cx - half_w;
        self.x_max = cx + half_w;
        self.y_min = cy - half_h;
        self.y_max = cy + half_h;
    }

    /// Restore the default view.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// A plotted expression.
#[derive(Debug, Clone)]
pub struct Curve {
    pub input: String,
    pub expr: Expr,
    pub color: Color,
    pub visible: bool,
}

/// Per-expression color cycle.
pub const CURVE_COLORS: [Color; 6] = [
    Color::Cyan,
    Color::Green,
    Color::Yellow,
    Color::Magenta,
    Color::Red,
    Color::Blue,
];

/// Top-level application state.
#[derive(Debug)]
pub struct App {
    pub viewport: Viewport,
    pub help_visible: bool,
    pub curves: Vec<Curve>,
    /// Index of the selected curve (clamped when used).
    pub selected: usize,
    /// Curve being edited, if any (`None` = adding a new expression).
    pub editing: Option<usize>,
    /// True while the user is typing an expression in the status bar.
    pub input_mode: bool,
    pub input_buffer: String,
    /// Parse error from the last committed expression, if any.
    pub last_error: Option<String>,
}

impl Default for App {
    fn default() -> Self {
        let mut app = Self {
            viewport: Viewport::default(),
            help_visible: false,
            curves: Vec::new(),
            selected: 0,
            editing: None,
            input_mode: false,
            input_buffer: String::new(),
            last_error: None,
        };
        // Seed with the demo curve so first launch shows something.
        let _ = app.add_expression("sin(x)");
        app
    }
}

/// Pan step as a fraction of the visible span per keypress.
const PAN_FRACTION: f64 = 0.1;
/// Zoom factor per keypress (multiplicative).
const ZOOM_STEP: f64 = 1.2;

impl App {
    /// Parse `input` and add it as a new curve. Returns the parse error
    /// message on failure (state unchanged).
    pub fn add_expression(&mut self, input: &str) -> Result<(), String> {
        let expr = parser::parse(input).map_err(|e| e.to_string())?;
        let color = CURVE_COLORS[self.curves.len() % CURVE_COLORS.len()];
        self.curves.push(Curve {
            input: input.to_string(),
            expr,
            color,
            visible: true,
        });
        self.last_error = None;
        Ok(())
    }

    /// Remove the most recently added curve.
    pub fn delete_last(&mut self) -> Option<Curve> {
        self.curves.pop()
    }

    /// Index of the selected curve, or `None` when there are no curves.
    pub fn selected_idx(&self) -> Option<usize> {
        if self.curves.is_empty() {
            None
        } else {
            Some(self.selected.min(self.curves.len() - 1))
        }
    }

    /// Replace the expression of the curve at `idx` (keeps color and slot).
    pub fn replace_expression(&mut self, idx: usize, input: &str) -> Result<(), String> {
        let expr = parser::parse(input).map_err(|e| e.to_string())?;
        match self.curves.get_mut(idx) {
            Some(c) => {
                c.input = input.to_string();
                c.expr = expr;
                self.last_error = None;
                Ok(())
            }
            None => Err("no such curve".to_string()),
        }
    }

    /// Pure key handling: mutate state, report whether to quit.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        // Ctrl+C always quits, even mid-input.
        if (key.modifiers, key.code) == (KeyModifiers::CONTROL, KeyCode::Char('c')) {
            return Action::Quit;
        }
        if self.input_mode {
            return self.handle_input_key(key);
        }
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('q')) | (KeyModifiers::NONE, KeyCode::Esc) => {
                Action::Quit
            }
            (KeyModifiers::NONE, KeyCode::Char('i')) => {
                self.input_mode = true;
                self.input_buffer.clear();
                self.last_error = None;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('d')) => {
                self.delete_last();
                self.selected = self.selected.min(self.curves.len().saturating_sub(1));
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('v')) => {
                if let Some(idx) = self.selected_idx() {
                    if let Some(c) = self.curves.get_mut(idx) {
                        c.visible = !c.visible;
                    }
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('e')) => {
                if let Some(idx) = self.selected_idx() {
                    self.editing = Some(idx);
                    self.input_mode = true;
                    self.input_buffer = self.curves[idx].input.clone();
                    self.last_error = None;
                }
                Action::Continue
            }
            (_, KeyCode::Tab) | (_, KeyCode::BackTab) => {
                if !self.curves.is_empty() {
                    let len = self.curves.len();
                    let cur = self.selected.min(len - 1);
                    self.selected = if matches!(key.code, KeyCode::Tab) {
                        (cur + 1) % len
                    } else {
                        (cur + len - 1) % len
                    };
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('h')) => {
                self.help_visible = !self.help_visible;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('g')) => {
                self.viewport.reset();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Up) => {
                self.viewport.pan(0.0, PAN_FRACTION);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Down) => {
                self.viewport.pan(0.0, -PAN_FRACTION);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Left) => {
                self.viewport.pan(-PAN_FRACTION, 0.0);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Right) => {
                self.viewport.pan(PAN_FRACTION, 0.0);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('+')) | (KeyModifiers::NONE, KeyCode::Char('=')) => {
                self.viewport.zoom(1.0 / ZOOM_STEP);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('-')) => {
                self.viewport.zoom(ZOOM_STEP);
                Action::Continue
            }
            _ => Action::Continue,
        }
    }

    /// Key handling while typing an expression.
    fn handle_input_key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = false;
                self.input_buffer.clear();
                self.editing = None;
                self.last_error = None;
            }
            KeyCode::Enter => {
                let input = self.input_buffer.trim().to_string();
                match self.editing.take() {
                    Some(idx) => {
                        // Editing an existing curve: commit replaces it and
                        // leaves input mode; an empty commit cancels.
                        if input.is_empty() {
                            self.input_mode = false;
                            self.input_buffer.clear();
                        } else {
                            match self.replace_expression(idx, &input) {
                                Ok(()) => {
                                    self.input_mode = false;
                                    self.input_buffer.clear();
                                }
                                Err(e) => self.last_error = Some(e),
                            }
                        }
                    }
                    None => {
                        if !input.is_empty() {
                            match self.add_expression(&input) {
                                Ok(()) => {
                                    // Stay in input mode for rapid entry (Desmos-style).
                                    self.input_buffer.clear();
                                }
                                Err(e) => {
                                    // Keep the buffer so the user can fix it.
                                    self.last_error = Some(e);
                                }
                            }
                        }
                    }
                }
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
                if self.last_error.take().is_some() {
                    // Error clears as soon as the user edits.
                }
            }
            KeyCode::Char(c) => {
                self.input_buffer.push(c);
                self.last_error = None;
            }
            _ => {}
        }
        Action::Continue
    }
}

/// Render the whole UI: sidebar, plot area, and status bar.
pub fn render(app: &App, frame: &mut Frame) {
    let chunks = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(frame.area());
    let body = Layout::horizontal([Constraint::Length(26), Constraint::Min(0)]).split(chunks[1]);

    render_sidebar(frame, body[0], app);
    render_plot(frame, body[1], app);
    render_status(app, frame, chunks[0]);

    if app.help_visible {
        render_help(frame);
    }
}

/// Truncate `s` to at most `max` chars, marking truncation with an ellipsis.
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn render_sidebar(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(" expressions ");
    let mut lines = vec![
        Line::from("graphrat".bold()),
        Line::from(""),
        Line::from("expressions:"),
    ];
    if app.curves.is_empty() {
        lines.push(Line::from("  (none — press i)"));
    }
    let selected = app.selected_idx();
    for (i, curve) in app.curves.iter().enumerate() {
        let marker = if selected == Some(i) { ">" } else { " " };
        let label = format!("{}. {}", i + 1, truncate_chars(&curve.input, 12));
        let suffix = if curve.visible { "" } else { " (hidden)" };
        lines.push(Line::from(Span::styled(
            format!(" {marker} {label}{suffix}"),
            curve.color,
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("keys:"));
    lines.push(Line::from("  i    add expression"));
    lines.push(Line::from("  e    edit selected"));
    lines.push(Line::from("  v    toggle visibility"));
    lines.push(Line::from("  d    delete last"));
    lines.push(Line::from("  Tab  select curve"));
    lines.push(Line::from("  h    help"));
    lines.push(Line::from("  q    quit"));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// Clip a world-space segment to the viewport rectangle (Liang–Barsky).
/// Returns the clipped endpoints, or `None` if the segment is fully outside.
fn clip_segment(x1: f64, y1: f64, x2: f64, y2: f64, vp: &Viewport) -> Option<(f64, f64, f64, f64)> {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    // (p, q) pairs for the four clip edges: p*t <= q form.
    for (p, q) in [
        (-dx, x1 - vp.x_min),
        (dx, vp.x_max - x1),
        (-dy, y1 - vp.y_min),
        (dy, vp.y_max - y1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None; // parallel and outside this edge
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((x1 + t0 * dx, y1 + t0 * dy, x1 + t1 * dx, y1 + t1 * dy))
}

fn render_plot(frame: &mut Frame, area: Rect, app: &App) {
    let vp = &app.viewport;
    let canvas = Canvas::default()
        .block(Block::bordered().title(" plot "))
        .marker(Marker::Braille)
        .x_bounds([vp.x_min, vp.x_max])
        .y_bounds([vp.y_min, vp.y_max])
        .paint(move |ctx| {
            // Light grid: one line per unit step, clamped to avoid dense
            // grids when zoomed far out.
            let step_x = grid_step(vp.x_span());
            let step_y = grid_step(vp.y_span());
            let mut gx = (vp.x_min / step_x).ceil() * step_x;
            while gx <= vp.x_max {
                ctx.draw(&CanvasLine {
                    x1: gx,
                    y1: vp.y_min,
                    x2: gx,
                    y2: vp.y_max,
                    color: Color::DarkGray,
                });
                gx += step_x;
            }
            let mut gy = (vp.y_min / step_y).ceil() * step_y;
            while gy <= vp.y_max {
                ctx.draw(&CanvasLine {
                    x1: vp.x_min,
                    y1: gy,
                    x2: vp.x_max,
                    y2: gy,
                    color: Color::DarkGray,
                });
                gy += step_y;
            }
            // Axes at x=0 / y=0 when visible.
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
            // Curves: sample densely, break on NaN/Inf (undefined) or on
            // jumps larger than the visible span (asymptotes, e.g. 1/x),
            // and clip each segment to the viewport so extreme values never
            // reach the canvas mapper.
            let samples = usize::from(area.width) * 2;
            let jump_limit = vp.y_span();
            for curve in app.curves.iter().filter(|c| c.visible) {
                let mut prev: Option<(f64, f64)> = None;
                for i in 0..=samples {
                    let x = vp.x_min + vp.x_span() * (i as f64) / (samples as f64);
                    let y = parser::eval(&curve.expr, x);
                    if let Some((px, py)) = prev {
                        let clipped =
                            if y.is_finite() && py.is_finite() && (y - py).abs() < jump_limit {
                                clip_segment(px, py, x, y, vp)
                            } else {
                                None
                            };
                        if let Some((cx1, cy1, cx2, cy2)) = clipped {
                            ctx.draw(&CanvasLine {
                                x1: cx1,
                                y1: cy1,
                                x2: cx2,
                                y2: cy2,
                                color: curve.color,
                            });
                        }
                    }
                    prev = Some((x, y));
                }
            }
        });
    frame.render_widget(canvas, area);
    draw_tick_labels(frame, area, app);
}

/// Map a world x to the terminal column the canvas paints at
/// (mirrors ratatui's subcell mapping: 2 subcells per cell).
fn label_col(vp: &Viewport, inner: Rect, x: f64) -> Option<u16> {
    if !(vp.x_min..=vp.x_max).contains(&x) {
        return None;
    }
    let res = f64::from(inner.width) * 2.0 - 1.0;
    let g = ((x - vp.x_min) * res / vp.x_span()).round();
    Some(inner.x + (g / 2.0) as u16)
}

/// Map a world y to the terminal row the canvas paints at (4 subcells/cell).
fn label_row(vp: &Viewport, inner: Rect, y: f64) -> Option<u16> {
    if !(vp.y_min..=vp.y_max).contains(&y) {
        return None;
    }
    let res = f64::from(inner.height) * 4.0 - 1.0;
    let g = ((vp.y_max - y) * res / vp.y_span()).round();
    Some(inner.y + (g / 4.0) as u16)
}

/// Grid step with power-of-two doubling; shared by the canvas grid and the
/// tick labels so they always agree. The threshold keeps roughly ≤ 12 grid
/// lines per axis so curves stay readable at any zoom level.
fn grid_step(span: f64) -> f64 {
    let mut s = 1.0;
    while span / s > 12.0 {
        s *= 2.0;
    }
    s
}

/// Draw numeric tick labels along the axes (M1). Labels are skipped when
/// ticks would be denser than the label text can fit.
fn draw_tick_labels(frame: &mut Frame, area: Rect, app: &App) {
    if area.width < 4 || area.height < 4 {
        return;
    }
    let inner = Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 2);
    let vp = &app.viewport;
    let mut labels: Vec<(u16, u16, String)> = Vec::new();

    // X-axis labels, pinned just below the x-axis (or the bottom edge when
    // the axis is off-screen).
    let step_x = grid_step(vp.x_span());
    if f64::from(inner.width) * step_x / vp.x_span() >= 3.0 {
        let axis_row = label_row(vp, inner, 0.0).unwrap_or(if vp.y_max < 0.0 {
            inner.y
        } else {
            inner.y + inner.height - 1
        });
        let label_at = (axis_row + 1).min(inner.y + inner.height - 1);
        let mut gx = (vp.x_min / step_x).ceil() * step_x;
        while gx <= vp.x_max {
            if gx.abs() > step_x / 2.0 {
                if let Some(col) = label_col(vp, inner, gx) {
                    let text = format!("{}", gx.round() as i64);
                    // Skip labels that would overflow the plot edge.
                    if col + (text.len() as u16) < inner.x + inner.width {
                        labels.push((col, label_at, text));
                    }
                }
            }
            gx += step_x;
        }
    }

    // Y-axis labels, right-aligned left of the y-axis (or right of it when
    // the axis hugs the left edge).
    let step_y = grid_step(vp.y_span());
    if f64::from(inner.height) * step_y / vp.y_span() >= 2.0 {
        let axis_col = label_col(vp, inner, 0.0).unwrap_or(if vp.x_max < 0.0 {
            inner.x
        } else {
            inner.x + inner.width - 1
        });
        let on_left = axis_col > inner.x + 6;
        let mut gy = (vp.y_min / step_y).ceil() * step_y;
        while gy <= vp.y_max {
            if gy.abs() > step_y / 2.0 {
                if let Some(row) = label_row(vp, inner, gy) {
                    let text = format!("{}", gy.round() as i64);
                    let col = if on_left {
                        axis_col.saturating_sub(text.len() as u16 + 1)
                    } else {
                        (axis_col + 1)
                            .min(inner.x + inner.width.saturating_sub(text.len() as u16 + 1))
                    };
                    labels.push((col, row, text));
                }
            }
            gy += step_y;
        }
    }

    // Origin label, just left-below the origin.
    if let (Some(col), Some(row)) = (label_col(vp, inner, 0.0), label_row(vp, inner, 0.0)) {
        labels.push((
            col.saturating_sub(2),
            (row + 1).min(inner.y + inner.height - 1),
            "0".to_string(),
        ));
    }

    if labels.is_empty() {
        return;
    }
    let buf = frame.buffer_mut();
    let style = ratatui::style::Style::default().fg(Color::Gray);
    for (x, y, text) in labels {
        for (i, ch) in text.chars().enumerate() {
            let cx = x + i as u16;
            if cx < inner.x || cx >= inner.x + inner.width {
                break;
            }
            if let Some(cell) = buf.cell_mut((cx, y)) {
                cell.set_char(ch);
                cell.set_style(style);
            }
        }
    }
}

fn render_status(app: &App, frame: &mut Frame, area: Rect) {
    let vp = &app.viewport;
    let text = if app.input_mode {
        let mut spans = vec![Span::raw(" > "), Span::raw(app.input_buffer.clone())];
        match &app.last_error {
            Some(err) => spans.push(Span::styled(format!("   ERR: {err}"), Color::Red)),
            None => spans.push(Span::styled(
                "   (Enter commits · Esc cancels)",
                Color::DarkGray,
            )),
        }
        Line::from(spans)
    } else {
        Line::from(format!(
            " x [{:.3}, {:.3}]  y [{:.3}, {:.3}]   graphrat — i add · e edit · v hide · Tab select · h help",
            vp.x_min, vp.x_max, vp.y_min, vp.y_max
        ))
    };
    frame.render_widget(Paragraph::new(text), area);
}

fn render_help(frame: &mut Frame) {
    let area = Rect {
        x: frame.area().width / 5,
        y: frame.area().height / 5,
        width: frame.area().width * 3 / 5,
        height: frame.area().height * 3 / 5,
    };
    let text = vec![
        Line::from("graphrat help".bold()),
        Line::from(""),
        Line::from("Navigation"),
        Line::from("  arrows pan · +- zoom · g reset · h help"),
        Line::from("  i add · e edit · v toggle · d delete · Tab select"),
        Line::from("  Enter commit · Esc cancel · q / Ctrl+C quit"),
        Line::from(""),
        Line::from("Expressions (M1)"),
        Line::from("  f(x) in x:  x^2, sin(x), 2x+1, 1/(x-2)"),
        Line::from("  funcs: sin cos tan exp ln log sqrt abs floor ceil asin acos atan"),
        Line::from("  consts: pi e · implicit mul: 2x, 3(x+1), (x+1)(x-1)"),
        Line::from("  -x^2 = -(x^2) · 2^3^2 = 2^(3^2) (^ right-assoc)"),
    ];
    frame.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" help ")),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Buffer};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// Render into a TestBackend buffer and return it (headless, CI-safe).
    fn render_to_buffer(app: &mut App, width: u16, height: u16) -> Buffer {
        let mut terminal =
            ratatui::Terminal::new(TestBackend::new(width, height)).expect("test backend");
        terminal.draw(|frame| render(app, frame)).expect("draw");
        terminal.backend().buffer().clone()
    }

    #[test]
    fn default_viewport_is_ten_by_ten() {
        let vp = Viewport::default();
        assert_eq!((vp.x_min, vp.x_max), (-10.0, 10.0));
        assert_eq!((vp.y_min, vp.y_max), (-10.0, 10.0));
        assert_eq!(vp.x_span(), 20.0);
        assert_eq!(vp.y_span(), 20.0);
    }

    #[test]
    fn pan_moves_viewport_without_changing_size() {
        let mut vp = Viewport::default();
        vp.pan(0.1, 0.0); // +10% of span in x
        assert!((vp.x_min - -8.0).abs() < 1e-9);
        assert!((vp.x_max - 12.0).abs() < 1e-9);
        assert_eq!(vp.x_span(), 20.0); // span preserved
        assert_eq!((vp.y_min, vp.y_max), (-10.0, 10.0)); // y untouched
    }

    #[test]
    fn zoom_scales_around_center() {
        let mut vp = Viewport::default();
        vp.zoom(2.0); // zoom out 2x
        assert!((vp.x_min - -20.0).abs() < 1e-9);
        assert!((vp.x_max - 20.0).abs() < 1e-9);
        assert!((vp.y_min - -20.0).abs() < 1e-9);
        assert!((vp.y_max - 20.0).abs() < 1e-9);
        vp.zoom(0.5); // zoom back in 2x
        assert!((vp.x_min - -10.0).abs() < 1e-9);
        assert!((vp.x_max - 10.0).abs() < 1e-9);
    }

    #[test]
    fn world_to_cell_maps_edges() {
        let vp = Viewport::default();
        let area = Rect::new(0, 0, 21, 11);
        // x_min -> column 0, x_max -> last column.
        assert_eq!(vp.world_to_cell_x(area, vp.x_min), 0);
        assert_eq!(vp.world_to_cell_x(area, vp.x_max), 20);
        // y_max is the TOP row (row 0), y_min the bottom row.
        assert_eq!(vp.world_to_cell_y(area, vp.y_max), 0);
        assert_eq!(vp.world_to_cell_y(area, vp.y_min), 10);
        // Center maps to the middle.
        assert_eq!(vp.world_to_cell_x(area, 0.0), 10);
        assert_eq!(vp.world_to_cell_y(area, 0.0), 5);
    }

    #[test]
    fn cell_to_world_roundtrips() {
        let vp = Viewport::default();
        let area = Rect::new(0, 0, 21, 11);
        let (x, y) = vp.cell_to_world(area, 10, 5);
        assert!(x.abs() < 1e-9);
        assert!(y.abs() < 1e-9);
    }

    #[test]
    fn handle_key_quit_and_view_controls() {
        let mut app = App::default();
        assert_eq!(app.handle_key(key(KeyCode::Char('q'))), Action::Quit);
        let mut app = App::default();
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Quit);

        let mut app = App::default();
        assert_eq!(app.handle_key(key(KeyCode::Right)), Action::Continue);
        assert!(app.viewport.x_min > -10.0); // panned right

        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('+')));
        assert!(app.viewport.x_span() < 20.0); // zoomed in
        app.handle_key(key(KeyCode::Char('-')));
        assert!(app.viewport.x_span() > 19.9); // zoomed back out

        let mut app = App::default();
        app.handle_key(key(KeyCode::Right));
        app.handle_key(key(KeyCode::Char('g')));
        assert_eq!(app.viewport, Viewport::default()); // reset

        let mut app = App::default();
        assert!(!app.help_visible);
        app.handle_key(key(KeyCode::Char('h')));
        assert!(app.help_visible);
        app.handle_key(key(KeyCode::Char('h')));
        assert!(!app.help_visible);
    }

    #[test]
    fn renders_grid_axes_and_demo_curve() {
        let mut app = App::default();
        let buf = render_to_buffer(&mut app, 60, 20);
        let text: String = buf.content().iter().map(|cell| cell.symbol()).collect();
        // Braille dots from the demo curve/grid must appear somewhere.
        assert!(
            text.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c)),
            "expected braille curve content"
        );
        // Bordered blocks (sidebar + plot) must be present.
        assert!(
            text.contains('┌') || text.contains('╭'),
            "expected block borders"
        );
    }

    #[test]
    fn input_mode_lifecycle() {
        let mut app = App::default();
        assert_eq!(app.curves.len(), 1, "App::default seeds sin(x)");
        assert_eq!(app.handle_key(key(KeyCode::Char('i'))), Action::Continue);
        assert!(app.input_mode);
        for c in "x^2".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(app.input_buffer, "x^2");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves.len(), 2);
        assert_eq!(app.curves[1].input, "x^2");
        assert!(app.input_mode, "stays in input mode for rapid entry");
        assert!(app.input_buffer.is_empty());
        assert!(app.last_error.is_none());
    }

    #[test]
    fn invalid_expression_reports_error_and_keeps_buffer() {
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "2+".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves.len(), 1, "invalid expression not added");
        assert!(app.last_error.is_some());
        assert!(app.input_mode, "stays in input mode to fix the input");
        assert_eq!(app.input_buffer, "2+", "buffer preserved for editing");
        // Editing clears the error.
        app.handle_key(key(KeyCode::Backspace));
        assert!(app.last_error.is_none());
        // Esc cancels input mode entirely.
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.input_mode);
        assert!(app.input_buffer.is_empty());
        assert!(app.last_error.is_none());
    }

    #[test]
    fn delete_last_expression() {
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('d')));
        assert!(app.curves.is_empty());
        app.handle_key(key(KeyCode::Char('d'))); // no-op on empty list
        assert!(app.curves.is_empty());
    }

    #[test]
    fn typing_in_input_mode_does_not_trigger_global_keys() {
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('i')));
        assert_eq!(app.handle_key(key(KeyCode::Char('q'))), Action::Continue);
        assert_eq!(app.handle_key(key(KeyCode::Char('h'))), Action::Continue);
        assert_eq!(app.handle_key(key(KeyCode::Char('g'))), Action::Continue);
        assert_eq!(app.input_buffer, "qhg");
        assert!(!app.help_visible);
        assert_eq!(
            app.viewport,
            Viewport::default(),
            "view untouched while typing"
        );
    }

    #[test]
    fn ctrl_c_quits_from_input_mode() {
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('i')));
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(app.handle_key(ctrl_c), Action::Quit);
    }

    #[test]
    fn committed_curves_evaluate_and_cycle_colors() {
        let mut app = App::default();
        app.add_expression("2x").expect("valid");
        let curve = app.curves.last().expect("curve");
        let y = parser::eval(&curve.expr, 3.0);
        assert!((y - 6.0).abs() < 1e-9);
        // Color cycle wraps after 6 curves.
        let mut app2 = App::default();
        for input in [
            "cos(x)", "x^2", "1/x", "sqrt(x)", "abs(x)", "floor(x)", "tan(x)",
        ] {
            app2.add_expression(input).expect("valid");
        }
        assert_eq!(app2.curves.len(), 8);
        assert_eq!(
            app2.curves[6].color, app2.curves[0].color,
            "colors cycle mod 6"
        );
        assert_eq!(app2.curves[7].color, app2.curves[1].color);
    }

    #[test]
    fn reciprocal_has_no_asymptote_connector() {
        let mut app = App::default();
        app.curves.clear();
        app.add_expression("1/x").unwrap();
        app.viewport = Viewport {
            x_min: -0.5,
            x_max: 0.5,
            y_min: -10.0,
            y_max: 10.0,
        };
        let buf = render_to_buffer(&mut app, 100, 24);
        // Collect plot-area columns (x >= 27: 26-col sidebar + border)
        // containing cyan (curve-colored) pixels.
        let mut cols: Vec<u16> = (27..100)
            .filter(|x| (0..24).any(|y| buf.content()[(y * 100 + x) as usize].fg == Color::Cyan))
            .collect();
        assert!(!cols.is_empty(), "curve should render");
        cols.sort();
        let mut max_gap = 0u16;
        for w in cols.windows(2) {
            max_gap = max_gap.max(w[1] - w[0]);
        }
        // The two branches must be separated by a clear vertical strip at
        // the asymptote (x=0): branches start at |x| >= 0.1 here, ~14 cols
        // apart. A drawn connector would collapse the gap to <= 1.
        assert!(
            max_gap >= 10,
            "asymptote gap too small (max_gap={max_gap}) — connector suspected"
        );
    }

    #[test]
    fn clip_segment_clips_to_view() {
        let vp = Viewport {
            x_min: -10.0,
            x_max: 10.0,
            y_min: -10.0,
            y_max: 10.0,
        };
        // Steep segment crossing the view vertically: clip at y bounds.
        let clipped = clip_segment(-1.0, -20.0, 1.0, 20.0, &vp).expect("segment crosses view");
        assert!((clipped.1 - -10.0).abs() < 1e-9);
        assert!((clipped.3 - 10.0).abs() < 1e-9);
        // Fully outside: None.
        assert!(clip_segment(0.0, 20.0, 1.0, 30.0, &vp).is_none());
        // Fully inside: unchanged.
        let inside = clip_segment(0.0, 0.0, 1.0, 1.0, &vp).expect("inside segment");
        assert!((inside.0 - 0.0).abs() < 1e-9 && (inside.2 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn visibility_toggle_via_key() {
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('v')));
        assert!(!app.curves[0].visible);
        app.handle_key(key(KeyCode::Char('v')));
        assert!(app.curves[0].visible);
    }

    #[test]
    fn selection_cycles_with_tab() {
        let mut app = App::default();
        app.add_expression("x^2").unwrap();
        app.add_expression("1/x").unwrap();
        assert_eq!(app.selected_idx(), Some(0));
        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.selected_idx(), Some(1));
        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.selected_idx(), Some(2));
        // wraps around
        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.selected_idx(), Some(0));
        app.handle_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert_eq!(app.selected_idx(), Some(2));
    }

    #[test]
    fn edit_replaces_selected_curve() {
        let mut app = App::default();
        app.add_expression("x^2").unwrap();
        app.selected = 1;
        let color_before = app.curves[1].color;
        // 'e' opens the editor prefilled with the selected curve's input.
        app.handle_key(key(KeyCode::Char('e')));
        assert!(app.input_mode);
        assert_eq!(app.input_buffer, "x^2");
        assert_eq!(app.editing, Some(1));
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Backspace));
        }
        for c in "sin(x)".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves[1].input, "sin(x)");
        assert_eq!(app.curves[1].color, color_before);
        assert!(!app.input_mode, "edit commit leaves input mode");
        assert_eq!(app.curves.len(), 2, "no new curve added");
    }

    #[test]
    fn edit_parse_error_keeps_old_curve() {
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('e'))); // edits demo sin(x)
        app.handle_key(key(KeyCode::Char(')'))); // "sin(x))" is invalid
        app.handle_key(key(KeyCode::Enter));
        assert!(app.input_mode, "still editing after bad commit");
        assert!(app.last_error.is_some());
        assert_eq!(app.curves[0].input, "sin(x)", "curve unchanged");
        // Esc cancels the edit entirely.
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.input_mode);
        assert_eq!(app.editing, None);
    }

    #[test]
    fn replace_expression_updates_in_place() {
        let mut app = App::default();
        app.add_expression("x^2").unwrap();
        let color = app.curves[1].color;
        app.replace_expression(1, "cos(x)").unwrap();
        assert_eq!(app.curves[1].input, "cos(x)");
        assert_eq!(app.curves[1].color, color);
        assert!(app.replace_expression(5, "x").is_err());
    }

    #[test]
    fn tick_labels_render_in_plot_area() {
        let mut app = App::default(); // default viewport, demo sin(x)
        let buf = render_to_buffer(&mut app, 100, 24);
        // Scan plot-area rows (skip status row and sidebar columns).
        let found = (2..23).any(|y| {
            let row: String = (27..100)
                .filter_map(|x| buf.cell((x, y)).map(|c| c.symbol()))
                .collect();
            row.contains("10")
        });
        assert!(found, "expected x tick labels (e.g. -10..10) in plot area");
    }
}
