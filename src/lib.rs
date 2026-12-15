//! Core library for graphrat: viewport math, expression parsing, app state,
//! and rendering.
//!
//! The binary (`src/main.rs`) is a thin TUI wrapper; everything testable
//! lives here so CI can exercise rendering headlessly (TestBackend) without
//! a terminal.

pub mod parser;

use parser::Expr;

use std::collections::BTreeMap;

use ratatui::{
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind},
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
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

    /// Map world x to a cell column within `area` (left-edge convention:
    /// column `col` covers `[x_min + col*span/w, x_min + (col+1)*span/w)`;
    /// cell centers align with `cell_to_world`; clamped to the area).
    pub fn world_to_cell_x(&self, area: Rect, x: f64) -> u16 {
        let frac = (x - self.x_min) / self.x_span();
        let col = frac * f64::from(area.width);
        col.clamp(0.0, f64::from(area.width.saturating_sub(1))) as u16
    }

    /// Map world y to a cell row within `area` (left-edge convention,
    /// y_max at the top; clamped to the area).
    pub fn world_to_cell_y(&self, area: Rect, y: f64) -> u16 {
        let frac = (self.y_max - y) / self.y_span();
        let row = frac * f64::from(area.height);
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

/// Per-expression color cycle — Desmos palette.
pub const CURVE_COLORS: [Color; 6] = [
    Color::Rgb(0x2d, 0x70, 0xb3), // blue
    Color::Rgb(0xc7, 0x44, 0x40), // red
    Color::Rgb(0x38, 0x8c, 0x46), // green
    Color::Rgb(0x60, 0x42, 0xa6), // purple
    Color::Rgb(0xfa, 0x7e, 0x19), // orange
    Color::Rgb(0x15, 0xa3, 0xa3), // teal
];

/// Muted Desmos-like grays — readable on dark terminals, still visible on
/// light ones.
const GRID_COLOR: Color = Color::Rgb(52, 52, 58);
const AXIS_COLOR: Color = Color::Rgb(116, 116, 124);
const LABEL_COLOR: Color = Color::Rgb(150, 150, 158);
const BORDER_COLOR: Color = Color::Rgb(70, 70, 78);
const TRACE_LABEL_COLOR: Color = Color::Rgb(226, 226, 230);
const ERROR_COLOR: Color = Color::Rgb(0xc7, 0x44, 0x40);

/// Sidebar width in cells (shared by layout and mouse mapping).
pub const SIDEBAR_WIDTH: u16 = 26;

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
    /// Mouse trace point: (curve index, world x, world y).
    pub trace: Option<(usize, f64, f64)>,
    /// Area of the last rendered frame (for mapping mouse coordinates).
    pub last_area: Rect,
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
            trace: None,
            last_area: Rect::default(),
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
            (KeyModifiers::NONE, KeyCode::Char('q')) => Action::Quit,
            // Esc unwinds: trace point first, then help, then quit.
            (KeyModifiers::NONE, KeyCode::Esc) => {
                if self.trace.take().is_some() {
                    Action::Continue
                } else if self.help_visible {
                    self.help_visible = false;
                    Action::Continue
                } else {
                    Action::Quit
                }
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

    /// Mouse handling (0-based cell coordinates): hover/click/drag over the
    /// plot traces the nearest visible curve; scroll zooms.
    pub fn handle_mouse(&mut self, m: MouseEvent) -> Action {
        match m.kind {
            MouseEventKind::ScrollUp => {
                self.viewport.zoom(1.0 / ZOOM_STEP);
                Action::Continue
            }
            MouseEventKind::ScrollDown => {
                self.viewport.zoom(ZOOM_STEP);
                Action::Continue
            }
            MouseEventKind::Moved
            | MouseEventKind::Down(_)
            | MouseEventKind::Up(_)
            | MouseEventKind::Drag(_) => {
                self.update_trace(m.column, m.row);
                Action::Continue
            }
            _ => Action::Continue,
        }
    }

    /// Plot-area inner rect derived from the last rendered frame
    /// (sidebar | plot block | 1-cell border), or `None` if too small.
    fn plot_inner(&self) -> Option<Rect> {
        let area = self.last_area;
        if area.width <= SIDEBAR_WIDTH + 2 || area.height <= 3 {
            return None;
        }
        let body_h = area.height - 1; // last row is the status bar
        let plot = Rect::new(
            area.x + SIDEBAR_WIDTH,
            area.y,
            area.width - SIDEBAR_WIDTH,
            body_h,
        );
        Some(Rect::new(
            plot.x + 1,
            plot.y + 1,
            plot.width - 2,
            plot.height - 2,
        ))
    }

    /// Snap the trace to the visible curve nearest the cursor (within ~2
    /// cells vertically); clear it when nothing is close.
    fn update_trace(&mut self, col: u16, row: u16) {
        let Some(inner) = self.plot_inner() else {
            return;
        };
        if col < inner.x
            || col >= inner.x + inner.width
            || row < inner.y
            || row >= inner.y + inner.height
        {
            return; // outside the plot: keep the last trace point
        }
        let (wx, wy) = self
            .viewport
            .cell_to_world(inner, col - inner.x, row - inner.y);
        let mut best: Option<(usize, f64)> = None;
        for (i, c) in self.curves.iter().enumerate() {
            if !c.visible {
                continue;
            }
            let y = parser::eval(&c.expr, wx);
            if !y.is_finite() {
                continue;
            }
            let d = (y - wy).abs() * f64::from(inner.height) / self.viewport.y_span();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        match best {
            Some((i, d)) if d <= 2.0 => {
                let y = parser::eval(&self.curves[i].expr, wx);
                self.trace = Some((i, wx, y));
            }
            _ => self.trace = None,
        }
    }
}

/// Render the whole UI: sidebar, plot area, status bar (Desmos layout).
pub fn render(app: &mut App, frame: &mut Frame) {
    app.last_area = frame.area();
    let chunks = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).split(frame.area());
    let body = Layout::horizontal([Constraint::Length(SIDEBAR_WIDTH), Constraint::Min(0)])
        .split(chunks[0]);

    render_sidebar(frame, body[0], app);
    render_plot(frame, body[1], app);
    render_status(app, frame, chunks[1]);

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
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR));
    let inner_w = usize::from(block.inner(area).width);
    let mut lines = vec![
        Line::from(Span::styled(
            "graphrat",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];
    if app.curves.is_empty() {
        lines.push(Line::from(Span::styled(
            "(none — press i)",
            Style::default().fg(Color::DarkGray),
        )));
    }
    let selected = app.selected_idx();
    for (i, curve) in app.curves.iter().enumerate() {
        let marker = if selected == Some(i) { "▸" } else { " " };
        // Hidden curves dim to gray (Desmos grays them out too).
        let style = if curve.visible {
            Style::default().fg(curve.color)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        lines.push(Line::from(Span::styled(
            format!(
                "{marker} {}",
                truncate_chars(&curve.input, inner_w.saturating_sub(2))
            ),
            style,
        )));
    }
    lines.push(Line::from(""));
    for hint in [
        "i add · e edit · v hide",
        "d del · Tab select",
        "h help · q quit",
        "mouse trace · wheel zoom",
    ] {
        lines.push(Line::from(Span::styled(
            hint,
            Style::default().fg(Color::DarkGray),
        )));
    }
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
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 2 || inner.height < 2 {
        return;
    }
    let buf = frame.buffer_mut();
    draw_grid(buf, inner, &app.viewport);
    plot_curves(buf, inner, app);
    draw_tick_labels(buf, inner, app);
    draw_trace(buf, inner, app);
}

/// Faint graph-paper grid with brighter axes (Desmos-like).
fn draw_grid(buf: &mut Buffer, inner: Rect, vp: &Viewport) {
    let grid = Style::default().fg(GRID_COLOR);
    let axis = Style::default().fg(AXIS_COLOR);
    let step_x = grid_step(vp.x_span());
    let mut gx = (vp.x_min / step_x).ceil() * step_x;
    while gx <= vp.x_max {
        let col = vp.world_to_cell_x(inner, gx);
        let style = if gx.abs() < step_x * 1e-6 { axis } else { grid };
        for row in inner.y..inner.y + inner.height {
            if let Some(cell) = buf.cell_mut((inner.x + col, row)) {
                cell.set_char('│');
                cell.set_style(style);
            }
        }
        gx += step_x;
    }
    let step_y = grid_step(vp.y_span());
    let mut gy = (vp.y_min / step_y).ceil() * step_y;
    while gy <= vp.y_max {
        let row = vp.world_to_cell_y(inner, gy);
        let style = if gy.abs() < step_y * 1e-6 { axis } else { grid };
        for col in inner.x..inner.x + inner.width {
            if let Some(cell) = buf.cell_mut((col, inner.y + row)) {
                cell.set_char('─');
                cell.set_style(style);
            }
        }
        gy += step_y;
    }
}

/// Quadrant coverage bits for block-glyph selection.
const TL: u8 = 1;
const TR: u8 = 2;
const BL: u8 = 4;
const BR: u8 = 8;

/// Block glyph for a quadrant-coverage mask — solid Desmos-style strokes,
/// no braille. Masks are bit sets: 1=TL, 2=TR, 4=BL, 8=BR.
fn block_glyph(mask: u8) -> char {
    match mask {
        1 => '▘',
        2 => '▝',
        4 => '▖',
        8 => '▗',
        3 => '▀',
        12 => '▄',
        5 => '▌',
        10 => '▐',
        9 => '▚',
        6 => '▞',
        13 => '▙', // missing TR
        11 => '▛', // missing BR
        14 => '▜', // missing BL
        7 => '▟',  // missing TL
        _ => '█',  // 15: all four
    }
}

/// Plot every visible curve with solid block glyphs (no braille): sample
/// along x, clip segments to the viewport, break at asymptote-sized jumps,
/// and rasterize each segment into per-cell quadrant coverage.
fn plot_curves(buf: &mut Buffer, inner: Rect, app: &App) {
    let vp = &app.viewport;
    let samples = usize::from(inner.width) * 3;
    let jump_limit = vp.y_span();
    for curve in app.curves.iter().filter(|c| c.visible) {
        let mut coverage: BTreeMap<(u16, u16), u8> = BTreeMap::new();
        let mut prev: Option<(f64, f64)> = None;
        for i in 0..=samples {
            let x = vp.x_min + vp.x_span() * (i as f64) / (samples as f64);
            let y = parser::eval(&curve.expr, x);
            if let Some((px, py)) = prev {
                let clipped = if y.is_finite() && py.is_finite() && (y - py).abs() < jump_limit {
                    clip_segment(px, py, x, y, vp)
                } else {
                    None
                };
                if let Some((cx1, cy1, cx2, cy2)) = clipped {
                    rasterize_segment(&mut coverage, vp, cx1, cy1, cx2, cy2, inner);
                }
            }
            prev = Some((x, y));
        }
        let style = Style::default().fg(curve.color);
        for (&(col, row), &mask) in &coverage {
            if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
                cell.set_char(block_glyph(mask));
                cell.set_style(style);
            }
        }
    }
}

/// Mark quadrant coverage of a clipped world-space segment (32 samples).
fn rasterize_segment(
    coverage: &mut BTreeMap<(u16, u16), u8>,
    vp: &Viewport,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    inner: Rect,
) {
    const STEPS: usize = 32;
    let w = f64::from(inner.width);
    let h = f64::from(inner.height);
    let last_col = i64::from(inner.width) - 1;
    let last_row = i64::from(inner.height) - 1;
    for s in 0..=STEPS {
        let t = s as f64 / STEPS as f64;
        let x = x1 + (x2 - x1) * t;
        let y = y1 + (y2 - y1) * t;
        // Continuous cell coords (left-edge convention, matching
        // world_to_cell_*): fx in [0, w], fy in [0, h].
        let fx = (x - vp.x_min) / vp.x_span() * w;
        let fy = (vp.y_max - y) / vp.y_span() * h;
        let col = (fx as i64).clamp(0, last_col) as u16;
        let row = (fy as i64).clamp(0, last_row) as u16;
        let bit = if fx - f64::from(col) < 0.5 {
            if fy - f64::from(row) < 0.5 {
                TL
            } else {
                BL
            }
        } else if fy - f64::from(row) < 0.5 {
            TR
        } else {
            BR
        };
        *coverage.entry((col, row)).or_default() |= bit;
    }
}

/// Terminal column for a world x — same left-edge convention as the curve
/// plotter, so labels line up with grid lines and curves. Absolute
/// coordinates; `None` when the value is outside the viewport.
fn label_col(vp: &Viewport, inner: Rect, x: f64) -> Option<u16> {
    if !(vp.x_min..=vp.x_max).contains(&x) {
        return None;
    }
    Some(inner.x + vp.world_to_cell_x(inner, x))
}

/// Terminal row for a world y (absolute; `None` when outside the viewport).
fn label_row(vp: &Viewport, inner: Rect, y: f64) -> Option<u16> {
    if !(vp.y_min..=vp.y_max).contains(&y) {
        return None;
    }
    Some(inner.y + vp.world_to_cell_y(inner, y))
}

/// Grid step with power-of-two doubling; shared by the grid and the tick
/// labels so they always agree. The threshold keeps roughly ≤ 12 grid lines
/// per axis so curves stay readable at any zoom level.
fn grid_step(span: f64) -> f64 {
    let mut s = 1.0;
    while span / s > 12.0 {
        s *= 2.0;
    }
    s
}

/// Draw numeric tick labels along the axes. Labels are skipped when ticks
/// would be denser than the label text can fit.
fn draw_tick_labels(buf: &mut Buffer, inner: Rect, app: &App) {
    if inner.width < 4 || inner.height < 4 {
        return;
    }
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
                    if col + (text.len() as u16) <= inner.x + inner.width {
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
    let style = Style::default().fg(LABEL_COLOR);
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

/// Draw the mouse trace point: a filled dot on the curve plus its coordinates.
fn draw_trace(buf: &mut Buffer, inner: Rect, app: &App) {
    let Some((idx, x, y)) = app.trace else {
        return;
    };
    let Some(curve) = app.curves.get(idx).filter(|c| c.visible) else {
        return;
    };
    let vp = &app.viewport;
    let col = vp.world_to_cell_x(inner, x);
    let row = vp.world_to_cell_y(inner, y);
    let style = Style::default().fg(curve.color);
    if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
        cell.set_char('●');
        cell.set_style(style);
    }
    // Coordinate label, preferred upper-right of the dot, flipped to fit.
    let text = format!("({}, {})", fmt_num(x), fmt_num(y));
    let tw = text.chars().count() as u16;
    let lx = if col + 2 + tw <= inner.width {
        col + 2
    } else {
        col.saturating_sub(tw + 1)
    };
    let ly = row.saturating_sub(1);
    let label_style = Style::default().fg(TRACE_LABEL_COLOR);
    for (i, ch) in text.chars().enumerate() {
        let cx = lx + i as u16;
        if cx >= inner.width {
            break;
        }
        if let Some(cell) = buf.cell_mut((inner.x + cx, inner.y + ly)) {
            cell.set_char(ch);
            cell.set_style(label_style);
        }
    }
}

/// Compact number formatting for trace labels: up to 3 decimals with
/// trailing zeros trimmed (Desmos-style).
fn fmt_num(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn render_status(app: &App, frame: &mut Frame, area: Rect) {
    let vp = &app.viewport;
    if app.input_mode {
        // Desmos-style "y =" input line.
        let mut line_spans = vec![
            Span::styled(" y = ", Style::default().fg(Color::White)),
            Span::raw(app.input_buffer.clone()),
        ];
        match &app.last_error {
            Some(err) => line_spans.push(Span::styled(
                format!("   ✕ {err}"),
                Style::default().fg(ERROR_COLOR),
            )),
            None => line_spans.push(Span::styled(
                "   Enter commits · Esc cancels",
                Style::default().fg(Color::DarkGray),
            )),
        }
        frame.render_widget(Paragraph::new(Line::from(line_spans)), area);
    } else {
        let hints = " i add · e edit · v hide · Tab select · h help · q quit";
        let view = format!(
            "x [{:.1}, {:.1}]  y [{:.1}, {:.1}]",
            vp.x_min, vp.x_max, vp.y_min, vp.y_max
        );
        let pad = area
            .width
            .saturating_sub(hints.chars().count() as u16 + view.chars().count() as u16);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(hints, Style::default().fg(Color::DarkGray)),
                Span::raw(" ".repeat(pad as usize)),
                Span::styled(view, Style::default().fg(AXIS_COLOR)),
            ])),
            area,
        );
    }
}

fn render_help(frame: &mut Frame) {
    let area = Rect {
        x: frame.area().width / 5,
        y: frame.area().height / 8,
        width: frame.area().width * 3 / 5,
        height: frame.area().height * 7 / 8,
    };
    let text = vec![
        Line::from(Span::styled(
            "graphrat help",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("Navigation"),
        Line::from("  arrows pan · +- zoom · g reset · h help"),
        Line::from("  i add · e edit · v toggle · d delete"),
        Line::from("  Tab/Shift-Tab select · Enter commit"),
        Line::from("  Esc: trace → help → quit · q quit"),
        Line::from(""),
        Line::from("Mouse"),
        Line::from("  hover / click a curve → trace (x, y)"),
        Line::from("  scroll → zoom in / out"),
        Line::from(""),
        Line::from("Expressions"),
        Line::from("  f(x) in x:  x^2, sin(x), 2x+1, 1/(x-2)"),
        Line::from("  funcs: sin cos tan exp ln log sqrt abs"),
        Line::from("         floor ceil asin acos atan"),
        Line::from("  consts: pi e · implicit mul: 2x, 3(x+1)"),
        Line::from("         (x+1)(x-1) · -x^2 = -(x^2)"),
        Line::from("  2^3^2 = 2^(3^2) (^ right-assoc)"),
    ];
    frame.render_widget(
        Paragraph::new(text).block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(BORDER_COLOR))
                .title(" help ")
                .style(Style::default().bg(Color::Rgb(22, 22, 26))),
        ),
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
        // Solid block-glyph curve content (no braille).
        assert!(
            text.chars().any(|c| ('\u{2580}'..='\u{259f}').contains(&c)),
            "expected block-glyph curve content"
        );
        // Rounded block borders (sidebar + plot) must be present.
        assert!(text.contains('╭'), "expected rounded block borders");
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
        let curve_color = app.curves[0].color;
        let buf = render_to_buffer(&mut app, 100, 24);
        // Collect plot-area columns (x >= 27: 26-col sidebar + border)
        // containing curve-colored pixels.
        let mut cols: Vec<u16> = (27..100)
            .filter(|x| (0..24).any(|y| buf.content()[(y * 100 + x) as usize].fg == curve_color))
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

    #[test]
    fn mouse_trace_snaps_to_curve_and_esc_clears() {
        let mut app = App::default(); // sin(x)
        let _buf = render_to_buffer(&mut app, 100, 24); // sets last_area
                                                        // "Click" on the sin curve near x = 1.
        let inner = Rect::new(27, 1, 72, 21);
        let col = inner.x + app.viewport.world_to_cell_x(inner, 1.0);
        let y = parser::eval(&app.curves[0].expr, 1.0);
        let row = inner.y + app.viewport.world_to_cell_y(inner, y);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        let (idx, x, ty) = app.trace.expect("trace set on curve hover");
        assert_eq!(idx, 0);
        assert!((x - 1.0).abs() < 0.4, "traced x near click: {x}");
        assert!((ty - y).abs() < 0.2, "traced y on curve: {ty}");
        // First Esc clears the trace without quitting.
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Continue);
        assert!(app.trace.is_none());
        // Second Esc quits.
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Quit);
    }

    #[test]
    fn mouse_scroll_zooms() {
        let mut app = App::default();
        let _buf = render_to_buffer(&mut app, 100, 24);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 50,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.viewport.x_span() < 20.0, "scroll up zooms in");
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 50,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.viewport.x_span() > 19.9, "scroll down zooms out");
    }

    #[test]
    fn trace_point_renders_dot_and_label() {
        let mut app = App {
            trace: Some((0, 0.0, 0.0)), // origin: sin(0) = 0
            ..App::default()
        };
        let buf = render_to_buffer(&mut app, 100, 24);
        let text: String = buf.content().iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains('●'), "trace dot rendered");
        assert!(text.contains("(0, 0)"), "trace coordinates rendered");
    }

    #[test]
    fn curve_pixels_clipped_outside_viewport() {
        let mut app = App::default();
        app.add_expression("x^2").expect("x^2");
        let buf = render_to_buffer(&mut app, 100, 24);
        let inner = Rect::new(27, 1, 72, 21);
        let color = app.curves[1].color; // x^2 (curves[0] is the default sin)
        let fg = |x: u16, y: u16| buf.content()[(y * 100 + x) as usize].fg == color;

        // x = 3 -> y = 9 (visible): the parabola must paint near that cell.
        let col = inner.x + app.viewport.world_to_cell_x(inner, 3.0);
        let row = inner.y + app.viewport.world_to_cell_y(inner, 9.0);
        let painted = (col.saturating_sub(1)..=col + 1)
            .any(|x| (row.saturating_sub(1)..=row + 1).any(|y| fg(x, y)));
        assert!(painted, "x^2 should paint at (3, 9)");

        // x = -5 -> y = 25 (far above y_max): nothing may paint in the
        // top rows at that column.
        let col_far = inner.x + app.viewport.world_to_cell_x(inner, -5.0);
        let painted_far = (col_far.saturating_sub(1)..=col_far + 1)
            .any(|x| (inner.y..=inner.y + 2).any(|y| fg(x, y)));
        assert!(!painted_far, "x^2 must be clipped above y_max at x = -5");
    }
}
