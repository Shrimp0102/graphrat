//! Core library for graphrat: viewport math, expression parsing, app state,
//! and rendering.
//!
//! The binary (`src/main.rs`) is a thin TUI wrapper; everything testable
//! lives here so CI can exercise rendering headlessly (TestBackend) without
//! a terminal.

mod interaction;
pub mod parser;
pub mod pretty;

pub mod demos;
pub mod fractal;

use std::collections::{BTreeMap, HashMap};

use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};

/// Construct a key-press event (crossterm has no `From<(KeyCode, mods)>`).
fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: mods,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}
use image::{Rgb, RgbImage};
use ratatui::{
    buffer::{Buffer, Cell},
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
    Frame,
};

/// What the event loop should do after handling a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Continue,
    Quit,
}

/// Axis scaling mode: `Linear` maps world coordinates straight to screen
/// positions; `SemiLogY` puts y on a base-10 log scale; `LogLog` puts both
/// axes on log scales. Cycled with Shift+L.
///
/// On log axes the viewport's bounds for that axis are base-10 *exponents*
/// (e.g. `y_min..y_max = [-2.0, 2.0]` shows world y in `[0.01, 100]`),
/// which makes pan/zoom multiplicative in world space with no changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisScale {
    #[default]
    Linear,
    SemiLogY,
    LogLog,
}

/// World-space viewport: the visible rectangle in math coordinates.
///
/// On log axes (`scale != AxisScale::Linear`), the log axis's bounds store
/// base-10 exponents instead of world values (see [`AxisScale`]).
///
/// Pure math — no rendering dependencies — so pan/zoom can be unit tested.
#[derive(Debug, Clone, PartialEq)]
pub struct Viewport {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
    /// Axis scaling mode (default: [`AxisScale::Linear`]).
    pub scale: AxisScale,
}

impl Default for Viewport {
    /// Default view: roughly `[-10, 10]` on both axes, linear scales.
    fn default() -> Self {
        Self {
            x_min: -10.0,
            x_max: 10.0,
            y_min: -10.0,
            y_max: 10.0,
            scale: AxisScale::Linear,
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

    /// True when x is on a base-10 log scale (x bounds are exponents).
    pub fn log_x(&self) -> bool {
        self.scale == AxisScale::LogLog
    }

    /// True when y is on a base-10 log scale (y bounds are exponents).
    pub fn log_y(&self) -> bool {
        self.scale != AxisScale::Linear
    }

    /// Map a world x into the axis's plot space: identity on a linear x
    /// axis, `log10(x)` on a log x axis (where the viewport stores
    /// exponents). Non-positive world values map to NaN — they have no
    /// place on a log axis and clip away cleanly downstream.
    pub fn world_to_plot_x(&self, x: f64) -> f64 {
        if self.log_x() {
            if x > 0.0 {
                x.log10()
            } else {
                f64::NAN
            }
        } else {
            x
        }
    }

    /// Map a world y into the axis's plot space (see
    /// [`Self::world_to_plot_x`]).
    pub fn world_to_plot_y(&self, y: f64) -> f64 {
        if self.log_y() {
            if y > 0.0 {
                y.log10()
            } else {
                f64::NAN
            }
        } else {
            y
        }
    }

    /// Map a plot-space x (viewport units: world on linear axes, exponent
    /// on log axes) back to world coordinates.
    pub fn plot_to_world_x(&self, px: f64) -> f64 {
        if self.log_x() {
            10f64.powf(px)
        } else {
            px
        }
    }

    /// Map a plot-space y back to world coordinates (see
    /// [`Self::plot_to_world_x`]).
    pub fn plot_to_world_y(&self, py: f64) -> f64 {
        if self.log_y() {
            10f64.powf(py)
        } else {
            py
        }
    }

    /// Whether a world point lies inside the viewport rectangle. On log
    /// axes the point is mapped into plot space first, so non-positive
    /// coordinates on a log axis are never on screen.
    pub fn on_screen(&self, x: f64, y: f64) -> bool {
        let px = self.world_to_plot_x(x);
        let py = self.world_to_plot_y(y);
        px.is_finite()
            && py.is_finite()
            && px >= self.x_min
            && px <= self.x_max
            && py >= self.y_min
            && py <= self.y_max
    }

    /// Map world x to a cell column within `area` (left-edge convention:
    /// column `col` covers `[x_min + col*span/w, x_min + (col+1)*span/w)`;
    /// cell centers align with `cell_to_world`; clamped to the area). The
    /// world value is mapped into plot space first (`log10` on a log x
    /// axis); a non-finite mapped value (non-positive on a log axis)
    /// clamps to column 0.
    pub fn world_to_cell_x(&self, area: Rect, x: f64) -> u16 {
        let x = self.world_to_plot_x(x);
        if !x.is_finite() {
            return 0;
        }
        let frac = (x - self.x_min) / self.x_span();
        let col = frac * f64::from(area.width);
        col.clamp(0.0, f64::from(area.width.saturating_sub(1))) as u16
    }

    /// Map world y to a cell row within `area` (left-edge convention,
    /// y_max at the top; clamped to the area). Mapped into plot space
    /// first, like [`Self::world_to_cell_x`].
    pub fn world_to_cell_y(&self, area: Rect, y: f64) -> u16 {
        let y = self.world_to_plot_y(y);
        if !y.is_finite() {
            return 0;
        }
        let frac = (self.y_max - y) / self.y_span();
        let row = frac * f64::from(area.height);
        row.clamp(0.0, f64::from(area.height.saturating_sub(1))) as u16
    }

    /// Map a cell position back to world coordinates (cell centers). On
    /// log axes the cell's plot-space coordinate is converted back through
    /// `10^p`.
    pub fn cell_to_world(&self, area: Rect, col: u16, row: u16) -> (f64, f64) {
        let x = self.x_min + (f64::from(col) + 0.5) / f64::from(area.width) * self.x_span();
        let y = self.y_max - (f64::from(row) + 0.5) / f64::from(area.height) * self.y_span();
        (self.plot_to_world_x(x), self.plot_to_world_y(y))
    }

    /// True when candidate bounds form a usable window: every value finite,
    /// each axis strictly increasing, and the spans computable without
    /// overflow. Every viewport mutation is gated on this so repeated
    /// extreme zoom/pan can never poison the view with inf/NaN — stress
    /// testing (Dec 2026) found ~3.9k consecutive scroll-zoom-outs overflow
    /// the span, after which the center computation produced NaN that no
    /// pan/zoom could clear (only reset). Rejected mutations leave the view
    /// unchanged, so nothing reachable through normal input is affected.
    fn bounds_sane(x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> bool {
        x_min.is_finite()
            && x_max.is_finite()
            && y_min.is_finite()
            && y_max.is_finite()
            && x_min < x_max
            && y_min < y_max
            && (x_max - x_min).is_finite()
            && (y_max - y_min).is_finite()
    }

    /// Pan by a fraction of the visible span (both axes). A pan that would
    /// push the view to non-finite or degenerate bounds (e.g. an absurd
    /// drag fraction) is ignored.
    pub fn pan(&mut self, dx_frac: f64, dy_frac: f64) {
        let dx = self.x_span() * dx_frac;
        let dy = self.y_span() * dy_frac;
        let (x_min, x_max, y_min, y_max) = (
            self.x_min + dx,
            self.x_max + dx,
            self.y_min + dy,
            self.y_max + dy,
        );
        if Self::bounds_sane(x_min, x_max, y_min, y_max) {
            self.x_min = x_min;
            self.x_max = x_max;
            self.y_min = y_min;
            self.y_max = y_max;
        }
    }

    /// Zoom around the viewport center. `factor > 1` zooms out,
    /// `factor < 1` zooms in. A zoom that would push the view to
    /// non-finite or degenerate bounds (zero/negative/NaN factor, or a span
    /// overflowing f64) is ignored.
    pub fn zoom(&mut self, factor: f64) {
        let cx = (self.x_min + self.x_max) / 2.0;
        let cy = (self.y_min + self.y_max) / 2.0;
        let half_w = self.x_span() / 2.0 * factor;
        let half_h = self.y_span() / 2.0 * factor;
        let (x_min, x_max, y_min, y_max) = (cx - half_w, cx + half_w, cy - half_h, cy + half_h);
        if Self::bounds_sane(x_min, x_max, y_min, y_max) {
            self.x_min = x_min;
            self.x_max = x_max;
            self.y_min = y_min;
            self.y_max = y_max;
        }
    }

    /// Zoom around an arbitrary anchor: scale both spans by `factor` while
    /// keeping the world point `(anchor_x, anchor_y)` at the same fractional
    /// screen position (Desmos-style scroll-to-cursor zoom). `factor > 1`
    /// zooms out, `factor < 1` zooms in.
    ///
    /// The anchor is a world-space point; on log axes it is mapped into
    /// plot space (exponents) first so it stays put — identity on linear
    /// axes. Pan/zoom themselves need no changes: shifting/scaling the
    /// stored exponents is multiplication/division in world space.
    pub fn zoom_at(&mut self, factor: f64, anchor_x: f64, anchor_y: f64) {
        let anchor_x = self.world_to_plot_x(anchor_x);
        let anchor_y = self.world_to_plot_y(anchor_y);
        if !(anchor_x.is_finite() && anchor_y.is_finite()) {
            return; // off the log-domain edge — leave the view unchanged
        }
        let fx = (anchor_x - self.x_min) / self.x_span();
        let fy = (anchor_y - self.y_min) / self.y_span();
        let new_x_span = self.x_span() * factor;
        let new_y_span = self.y_span() * factor;
        let x_min = anchor_x - fx * new_x_span;
        let y_min = anchor_y - fy * new_y_span;
        let (x_max, y_max) = (x_min + new_x_span, y_min + new_y_span);
        if Self::bounds_sane(x_min, x_max, y_min, y_max) {
            self.x_min = x_min;
            self.x_max = x_max;
            self.y_min = y_min;
            self.y_max = y_max;
        }
    }

    /// Restore the default view.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// A plotted expression: source text, classified curve form (M2), palette
/// color, and visibility.
#[derive(Debug, Clone)]
pub struct Curve {
    pub input: String,
    pub kind: parser::Parsed,
    pub color: Color,
    pub visible: bool,
    /// M4 slider parameters of this curve (names in first-appearance
    /// order); values live in [`App::params`]. Empty for most curves.
    pub params: Vec<String>,
    /// M4 regression readout cache: the fit for this curve's
    /// `Parsed::Regression` model, keyed by the exact dataset it was
    /// fitted on (`(x, y)` f64 bit patterns) so hover/pan frames reuse
    /// it instead of re-running the fit. `None` for non-regression
    /// curves; reset whenever `kind` changes.
    pub fit_cache: Option<(Vec<(u64, u64)>, FitResult)>,
    /// Cached constant value (see [`Curve::constant_value`]): computed
    /// once when the curve is constructed or its `kind` changes, so hot
    /// render loops never re-evaluate heavy x-free expressions
    /// (`sum(...)`, `int(...)`) per frame.
    pub const_val: Option<f64>,
}

impl Curve {
    /// World-space point at parameter `v`: explicit y = f(v); polar
    /// r = f(v) becomes (r cos v, r sin v); parametric is (x(v), y(v)).
    /// `None` for point curves (they have no parameter).
    pub fn point_at(&self, v: f64) -> Option<(f64, f64)> {
        match &self.kind {
            parser::Parsed::Explicit(expr) => Some((v, parser::eval(expr, v))),
            parser::Parsed::Polar(expr) => {
                let r = parser::eval_var(expr, "theta", v);
                Some((r * v.cos(), r * v.sin()))
            }
            parser::Parsed::Parametric(xe, ye) => {
                Some((parser::eval_var(xe, "t", v), parser::eval_var(ye, "t", v)))
            }
            parser::Parsed::Point(..) | parser::Parsed::PointList(..) => None,
            parser::Parsed::Implicit(_)
            | parser::Parsed::Inequality(..)
            | parser::Parsed::List(_)
            | parser::Parsed::Regression(_)
            | parser::Parsed::Surface(_) => None,
            parser::Parsed::Constrained(inner, restriction) => {
                // Sample the inner form, then drop points the restriction
                // excludes.
                let point = match inner.as_ref() {
                    parser::Parsed::Explicit(expr) => (v, parser::eval(expr, v)),
                    parser::Parsed::Polar(expr) => {
                        let r = parser::eval_var(expr, "theta", v);
                        (r * v.cos(), r * v.sin())
                    }
                    parser::Parsed::Parametric(xe, ye) => {
                        (parser::eval_var(xe, "t", v), parser::eval_var(ye, "t", v))
                    }
                    parser::Parsed::Point(..)
                    | parser::Parsed::PointList(..)
                    | parser::Parsed::Implicit(_)
                    | parser::Parsed::Inequality(..)
                    | parser::Parsed::List(_)
                    | parser::Parsed::Regression(_)
                    | parser::Parsed::Surface(_)
                    | parser::Parsed::Constrained(..)
                    | parser::Parsed::Domain(..) => return None,
                };
                (point.0.is_finite() && point.1.is_finite() && restriction.holds(point.0, point.1))
                    .then_some(point)
            }
            // Explicit parameter domain: point_at evaluates at one fixed
            // parameter value, so the bounds only affect sampling runs.
            parser::Parsed::Domain(inner, _, _) => {
                let point = match inner.as_ref() {
                    parser::Parsed::Explicit(expr) => (v, parser::eval(expr, v)),
                    parser::Parsed::Polar(expr) => {
                        let r = parser::eval_var(expr, "theta", v);
                        (r * v.cos(), r * v.sin())
                    }
                    parser::Parsed::Parametric(xe, ye) => {
                        (parser::eval_var(xe, "t", v), parser::eval_var(ye, "t", v))
                    }
                    _ => return None,
                };
                (point.0.is_finite() && point.1.is_finite()).then_some(point)
            }
        }
    }

    /// Constant coordinates of a point curve, if this is one and they are
    /// finite.
    pub fn as_point(&self) -> Option<(f64, f64)> {
        match &self.kind {
            parser::Parsed::Point(px, py) => {
                let x = parser::eval(px, 0.0);
                let y = parser::eval(py, 0.0);
                (x.is_finite() && y.is_finite()).then_some((x, y))
            }
            _ => None,
        }
    }

    /// The constant value of this curve when it evaluates to a number
    /// instead of a function of x — a definite integral, a finite sum, or a
    /// bare constant. [`free_x`] decides dependence structurally, so
    /// `sin(pi*x)` stays a function even where sampled points could happen
    /// to coincide, and bound variables of sum/prod/integral scope over
    /// their bodies. Slider curves qualify once their values are
    /// substituted into the expression. `None` for every other kind.
    ///
    /// Cached: the value is computed by [`eval_constant`] whenever the
    /// curve is constructed or its `kind` changes, so callers in hot
    /// render loops never re-evaluate the expression.
    pub fn constant_value(&self) -> Option<f64> {
        self.const_val
    }

    /// True when this curve is a bare constant *value* rather than a
    /// function declaration. A bare x-free expression (a number, a
    /// definite integral, a finite sum) evaluates to a value: it shows
    /// "= value" in the sidebar and draws no curve. A declared form
    /// (`y = 3`) is a function whose value happens to be constant — it
    /// renders as a horizontal line like any other curve.
    pub fn is_bare_value(&self) -> bool {
        self.const_val.is_some() && !parser::declares_explicit_form(&self.input)
    }
}

/// Evaluate `kind` as an x-free constant (the body formerly inlined in
/// [`Curve::constant_value`]): only `Parsed::Explicit` forms qualify,
/// [`free_x`] must report no free `x` (so `sin(pi*x)` is excluded even
/// where samples coincide), and the value must be finite. Returns `None`
/// for every other kind.
fn eval_constant(kind: &parser::Parsed) -> Option<f64> {
    let expr = match kind {
        parser::Parsed::Explicit(e) => e,
        _ => return None,
    };
    expr_constant(expr)
}

/// Constant value of a parsed expression: None when `x` occurs free or
/// the value is not finite.
fn expr_constant(e: &parser::Expr) -> Option<f64> {
    if free_x(e) {
        return None;
    }
    let v = parser::eval(e, 0.0);
    v.is_finite().then_some(v)
}

/// Whether `x` occurs free in `e` — that is, whether the expression's value
/// depends on x. Binder variables of sum/prod/integral scope over their
/// bodies, so `int(x^2, x, 0, 1)` is x-free (a constant) while `sin(pi*x)`
/// is not. Derivatives are conservatively treated as x-dependent.
fn free_x(e: &parser::Expr) -> bool {
    free_x_bound(e, &[])
}

fn free_x_bound(e: &parser::Expr, bound: &[&str]) -> bool {
    use parser::Expr;
    match e {
        Expr::Num(_) => false,
        Expr::Var(name) => name == "x" && !bound.contains(&name.as_str()),
        Expr::Neg(a) | Expr::Fact(a) | Expr::Percent(a) => free_x_bound(a, bound),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) => {
            free_x_bound(a, bound) || free_x_bound(b, bound)
        }
        Expr::Pow(a, b) => free_x_bound(a, bound) || free_x_bound(b, bound),
        Expr::Call(_, args) => args.iter().any(|a| free_x_bound(a, bound)),
        Expr::ListLit(items) => items.iter().any(|a| free_x_bound(a, bound)),
        Expr::Sum {
            var,
            from,
            to,
            body,
        }
        | Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            free_x_bound(from, bound) || free_x_bound(to, bound) || {
                let mut inner: Vec<&str> = bound.to_vec();
                inner.push(var);
                free_x_bound(body, &inner)
            }
        }
        Expr::Integral {
            var,
            from,
            to,
            body,
        } => {
            free_x_bound(from, bound) || free_x_bound(to, bound) || {
                let mut inner: Vec<&str> = bound.to_vec();
                inner.push(var);
                free_x_bound(body, &inner)
            }
        }
        // d/dx of anything is a function of x in general — stay conservative.
        Expr::Deriv { var, body, point } => {
            var == "x"
                || free_x_bound(body, bound)
                || point.as_ref().is_some_and(|p| free_x_bound(p, bound))
        }
        Expr::Piecewise { branches, default } => {
            branches.iter().any(|(cond, val)| {
                cond.checks
                    .iter()
                    .any(|(l, _, r)| free_x_bound(l, bound) || free_x_bound(r, bound))
                    || free_x_bound(val, bound)
            }) || default.as_ref().is_some_and(|d| free_x_bound(d, bound))
        }
    }
}

/// UI accent — Mocha blue; also the first color in the curve cycle.
const ACCENT_COLOR: Color = Color::Rgb(137, 180, 250); // blue #89b4fa

/// Per-expression color cycle — Catppuccin Mocha accents, matching the
/// desktop palette (see the desktop-theming skill for the full chart).
pub const CURVE_COLORS: [Color; 6] = [
    ACCENT_COLOR,              // blue   #89b4fa
    Color::Rgb(243, 139, 168), // red    #f38ba8
    Color::Rgb(166, 227, 161), // green  #a6e3a1
    Color::Rgb(203, 166, 247), // mauve  #cba6f7
    Color::Rgb(250, 179, 135), // peach  #fab387
    Color::Rgb(148, 226, 213), // teal   #94e2d5
];

/// Colorblind-safe curve palette (Okabe–Ito) — M5 `c` toggle.
pub const COLORBLIND_COLORS: [Color; 6] = [
    Color::Rgb(230, 159, 0),  // orange       #e69f00
    Color::Rgb(86, 180, 233), // sky blue     #56b4e9
    Color::Rgb(0, 158, 115),  // bluish green #009e73
    Color::Rgb(240, 228, 66), // yellow       #f0e442
    Color::Rgb(0, 114, 178),  // blue         #0072b2
    Color::Rgb(213, 94, 0),   // vermillion   #d55e00
];

/// Number of curve palettes (`c` cycles through them).
pub const PALETTE_COUNT: usize = 2;

/// Curve palette by index: 0 = Mocha accents (default), 1 = colorblind-safe
/// (Okabe–Ito).
pub fn palette(idx: usize) -> &'static [Color; 6] {
    match idx % PALETTE_COUNT {
        1 => &COLORBLIND_COLORS,
        _ => &CURVE_COLORS,
    }
}

/// M5: marker glyphs in (root, intersection, point, hole, max, min) order.
/// Unicode by default; `[ui] markers = "ascii"` swaps in plain-ASCII
/// fallbacks for terminals/fonts without the diamond/circle glyphs.
pub fn marker_glyphs(ascii: bool) -> [char; 6] {
    if ascii {
        ['r', 'i', '*', 'o', '^', 'v']
    } else {
        ['◇', '◆', '●', '○', '▴', '▾']
    }
}

/// Muted Catppuccin Mocha grays — tuned for the dark canvas below.
const GRID_COLOR: Color = Color::Rgb(49, 50, 68); // surface0 #313244
const AXIS_COLOR: Color = Color::Rgb(108, 112, 134); // overlay0  #6c7086
const LABEL_COLOR: Color = Color::Rgb(166, 173, 200); // subtext0  #a6adc8
const BORDER_COLOR: Color = Color::Rgb(108, 112, 134); // overlay0  #6c7086
const TRACE_LABEL_COLOR: Color = Color::Rgb(205, 214, 244); // text  #cdd6f4
const ERROR_COLOR: Color = Color::Rgb(243, 139, 168); // red       #f38ba8
pub(crate) const TEXT_COLOR: Color = Color::Rgb(205, 214, 244); // text      #cdd6f4
const DIM_TEXT: Color = Color::Rgb(108, 112, 134); // overlay0  #6c7086

/// Layered Catppuccin Mocha theme (btop-style depth), painted only when
/// transparency is off: plot canvas deepest (crust), panels one step up
/// (base), header/status bars (mantle). Labels borrow the canvas color
/// as a halo background so they stay readable over grid lines and curves.
pub(crate) const CANVAS_BG: Color = Color::Rgb(17, 17, 27); // crust    #11111b
const PANEL_BG: Color = Color::Rgb(30, 30, 46); // base     #1e1e2e
const BAR_BG: Color = Color::Rgb(24, 24, 37); // mantle   #181825
const SELECT_BG: Color = Color::Rgb(49, 50, 68); // surface0 #313244
const BACKDROP_BG: Color = Color::Rgb(17, 17, 27); // crust    #11111b

/// Sidebar width in cells: a quarter of the terminal, clamped so the plot
/// always keeps at least 20 columns (shared by layout and mouse mapping).
pub fn sidebar_width(terminal_width: u16) -> u16 {
    (terminal_width / 4)
        .clamp(16, 40)
        .min(terminal_width.saturating_sub(20))
}

/// Minimum sidebar width when the user drags the divider (cells).
pub const MIN_SIDEBAR: u16 = 8;

/// Compute the full UI layout for a terminal area. Degrades gracefully on
/// tiny terminals (rects collapse to zero rather than panicking).
pub fn compute_layout(area: Rect) -> UiLayout {
    let header = Rect::new(area.x, area.y, area.width, area.height.min(1));
    let status = Rect::new(
        area.x,
        area.y + area.height.saturating_sub(1),
        area.width,
        area.height.min(1),
    );
    let body = Rect::new(
        area.x,
        header.y + header.height,
        area.width,
        area.height.saturating_sub(header.height + status.height),
    );
    let sw = sidebar_width(area.width).min(body.width);
    let sidebar = Rect::new(body.x, body.y, sw, body.height);
    let plot = Rect::new(
        body.x + sw,
        body.y,
        body.width.saturating_sub(sw),
        body.height,
    );
    let plot_inner = Rect::new(
        plot.x.saturating_add(1),
        plot.y.saturating_add(1),
        plot.width.saturating_sub(2),
        plot.height.saturating_sub(2),
    );
    UiLayout {
        header,
        sidebar,
        plot,
        plot_inner,
        status,
    }
}

/// The body rect between the header and status bars (shared by the layout
/// and the divider drag).
fn body_rect(area: Rect) -> Rect {
    Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(2),
    )
}

/// Layout with an explicit sidebar width (the divider-drag override). The
/// width is clamped to [`MIN_SIDEBAR`]..(body width - 20) so the plot keeps
/// at least 20 columns wherever the terminal allows it.
pub fn compute_layout_with(area: Rect, sidebar_w: u16) -> UiLayout {
    let body = body_rect(area);
    let max_sw = body.width.saturating_sub(20).max(MIN_SIDEBAR);
    let sw = sidebar_w.clamp(MIN_SIDEBAR, max_sw).min(body.width);
    let header = Rect::new(area.x, area.y, area.width, area.height.min(1));
    let status = Rect::new(
        area.x,
        area.y + area.height.saturating_sub(1),
        area.width,
        area.height.min(1),
    );
    let sidebar = Rect::new(body.x, body.y, sw, body.height);
    let plot = Rect::new(
        body.x + sw,
        body.y,
        body.width.saturating_sub(sw),
        body.height,
    );
    let plot_inner = Rect::new(
        plot.x.saturating_add(1),
        plot.y.saturating_add(1),
        plot.width.saturating_sub(2),
        plot.height.saturating_sub(2),
    );
    UiLayout {
        header,
        sidebar,
        plot,
        plot_inner,
        status,
    }
}

/// Responsive UI regions — every rect derived from the terminal size, so the
/// app fills any window from a phone-sized pane up to ultrawide (btop-style,
/// no fixed dimensions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiLayout {
    pub header: Rect,
    pub sidebar: Rect,
    pub plot: Rect,
    pub plot_inner: Rect,
    pub status: Rect,
}

/// Active left-button drag on the plot (M5): the viewport pans while the
/// cursor moves; a release that never moved counts as a click.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    last_col: u16,
    last_row: u16,
    moved: bool,
}

/// What a sidebar click landed on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SidebarHit {
    /// Curve row (index into `App::curves`): select it, or re-click the
    /// already-selected row to open it for editing.
    Curve(usize),
    /// Visibility swatch (the ● / ○ column): toggle the curve.
    Swatch(usize),
    /// Parameter row and optional (left, right, thumb) track columns.
    Parameter(usize, usize, Option<(u16, u16, u16)>),
    /// "+ Add Expression" affordance.
    Add,
    /// Definition row (index into the def list): focus it for `d`/`e`.
    Def(usize),
}

/// Cache entry for [`App::key_points`]: the scan fingerprint plus the
/// scanned points.
type KeyPtsCache = (String, Vec<(usize, f64, f64)>);

/// Top-level application state.
#[derive(Debug)]
pub struct App {
    pub viewport: Viewport,
    /// Viewport saved when entering log scale from linear (restored when
    /// cycling back to linear via Shift+L).
    pub pre_log_viewport: Option<Viewport>,
    pub help_visible: bool,
    /// Scroll offset (in lines) of the help modal body (Part B).
    pub help_scroll: u16,
    help_max: u16,
    /// M6 function library (`l`): searchable example-expression palette.
    pub library_visible: bool,
    pub library_query: String,
    pub library_sel: usize,
    /// Part 3: `:` command prompt — lightweight commands (scale/step/
    /// preset/set/fit/reset/undo/...) typed on the status bar.
    pub command_mode: bool,
    pub command_buffer: String,
    /// Surface theme: backgrounds and transparency (see [`Theme`], [`config`]).
    pub theme: Theme,
    pub curves: Vec<Curve>,
    /// Index of the selected curve (clamped when used).
    pub selected: usize,
    /// Curve being edited, if any (`None` = adding a new expression).
    pub editing: Option<usize>,
    /// True while the user is typing an expression in the status bar.
    pub input_mode: bool,
    pub input_buffer: String,
    /// Caret position in the input buffer, as a char index (0 = before first
    /// char). Arrow Left/Right move it while typing.
    pub input_caret: usize,
    /// Previously committed expressions, oldest first (Up/Down recall).
    pub input_history: Vec<String>,
    /// Position in `input_history` while recalling; `None` = fresh entry.
    pub history_idx: Option<usize>,
    /// Desmos-style template slot navigation: char indices of the slots in
    /// an expanded sum/prod/int template; empty when no template is active.
    pub template_slots: Vec<usize>,
    /// Index of the slot the caret is currently parked in.
    pub template_slot: usize,
    /// The expanded template's head keyword ("sum", "prod", "int"); slot
    /// positions are recomputed from its anchors after every buffer edit.
    pub template_kind: Option<String>,
    /// Parse error from the last committed expression, if any.
    pub last_error: Option<String>,
    /// Part E: byte offset of the parse error inside the input buffer, so
    /// the status bar can highlight the offending character.
    pub last_error_pos: Option<usize>,
    /// Mouse trace point: (curve index, world x, world y).
    pub trace: Option<(usize, f64, f64)>,
    /// Area of the last rendered frame (for mapping mouse coordinates).
    pub last_area: Rect,
    /// M4 slider parameters by name (shared across curves: `m` is the same
    /// `m` everywhere). Missing entries default to 1.0 on first use.
    pub params: HashMap<String, f64>,
    /// Index of the active parameter (within the selected curve's
    /// [`Curve::params`]) for `[`/`]`/`,`/`.` adjustment.
    pub param_idx: usize,
    /// Running slider animation (`a` toggles): ping-pongs the active
    /// parameter across [-10, 10]; `None` = stopped.
    pub animation: Option<Animation>,
    /// M6: macro recording — captured (modifiers, code) pairs replayed by
    /// `Shift+R`. Cleared when recording starts, kept afterwards so the
    /// macro replays repeatedly.
    pub macro_keys: Vec<(KeyModifiers, KeyCode)>,
    /// M6: true while `r` is capturing keypresses.
    pub macro_recording: bool,
    /// M6: true while a recorded macro is being replayed — suppresses
    /// capture so a replay can't re-record itself.
    replaying_macro: bool,
    /// M5: active curve palette index (0 Mocha accents, 1 colorblind-safe).
    pub palette_idx: usize,
    /// M5: render with equal x/y scaling (the `=` toggle).
    pub equal_aspect: bool,
    /// M5: transient status-bar note (save/load/export feedback), replaced
    /// by the next keypress.
    pub status_note: Option<String>,
    /// M5: active plot drag, if any.
    pub drag: Option<Drag>,
    /// User sidebar width override (cells), set by dragging the divider
    /// between the sidebar and the plot. `None` = automatic width
    /// ([`sidebar_width`]).
    pub sidebar_w: Option<u16>,
    /// True while dragging the sidebar/plot divider (resizes the split).
    pub divider_drag: bool,
    slider_drag: Option<interaction::SliderDrag>,
    sidebar_start: Option<usize>,
    animation_changed: bool,
    /// Part D: collapse/expand the expressions sidebar (`b` or Ctrl+B).
    pub sidebar_visible: bool,
    /// M5: ASCII fallback for analysis markers (`[ui] markers = "ascii"`),
    /// for terminals/fonts that cannot render the diamond/circle glyphs.
    pub markers_ascii: bool,
    /// `Shift+E`: residual overlay for regression curves — plot
    /// `(x_i, y_i - y_hat(x_i))` for the visible fit.
    pub show_residuals: bool,
    /// Surface rotation (radians) for `Parsed::Surface` curves:
    /// `surface_yaw` spins the surface in the xy-plane (Alt+Left/Right),
    /// `surface_pitch` tilts z toward/away from the viewer (Alt+Up/Down,
    /// clamped to ±[`SURFACE_PITCH_LIMIT`]). Both default to 0.0 (the
    /// classic isometric view) and `g` resets them; their raw bits are
    /// part of [`PlotCacheKey`], so a rotation step rebuilds the cached
    /// canvas exactly once instead of every frame.
    pub surface_yaw: f64,
    pub surface_pitch: f64,
    /// True while `trace` sits on a snapped key point (root, extremum,
    /// intersection); a left click there pins its coordinate callout.
    pub trace_is_key: bool,
    /// Pinned coordinate callouts `(curve idx, x, y)` — persistent until
    /// curves or parameters change, Esc clears them, or another click on
    /// the same point unpins it.
    pub pinned_points: Vec<(usize, f64, f64)>,
    /// Last hovered plot cell (screen coords), for the live (x, y)
    /// readout in the plot corner. None when the cursor is outside the
    /// plot area; world coords are computed at render time so pans and
    /// zooms keep the readout truthful without a mouse event.
    pub cursor_cell: Option<(u16, u16)>,
    /// Focused definition row (index into the sidebar's def list: user
    /// vars sorted by name, then user funcs). j/k move the focus, `d`
    /// removes the definition, `e` loads it into the input bar. None when
    /// no definition is focused.
    pub def_sel: Option<usize>,
    /// Angle unit for circular trig functions (`m` toggles, Desmos parity).
    /// Mirrored into the parser's thread-local mode on every change.
    pub angle_mode: parser::AngleMode,
    /// `t`: Desmos-style value table overlay (right-anchored panel in the
    /// plot area listing x and f(x) for the visible curves).
    pub table_visible: bool,
    /// Desmos-style tangent overlay (Shift+T): when the trace sits on a
    /// visible explicit curve `y = f(x)`, draws the local tangent line
    /// through `(x0, y0)` and labels the slope `f'(x0)`. Pure per-frame
    /// overlay — it never touches the `PlotCache`.
    pub show_tangent: bool,
    /// Table x-step override (None = the auto grid step). `[`/`]` resize
    /// it while the table overlay is open.
    pub table_step: Option<f64>,
    table_offset: i32,
    /// Active table column (0 = x, 1.. = curve columns); Tab cycles it
    /// while the table overlay is open.
    pub table_col: usize,
    /// User-defined variables: name → rhs source (`a = 3`).
    pub user_vars: BTreeMap<String, String>,
    /// Custom slider ranges (min, max, step) per parameter name, set via
    /// `a = <value> [min, max, step]`. Params without an entry use the
    /// default range [-10, 10] and 0.1 nudge step.
    pub param_bounds: BTreeMap<String, (f64, f64, f64)>,
    /// User-defined functions: name → (parameter, body source) (`g(x) = x^2`).
    pub user_funcs: BTreeMap<String, (String, String)>,
    /// Stretch: undo history — document snapshots, oldest first.
    undo_stack: Vec<UndoSnapshot>,
    /// Stretch: redo history — undone snapshots, newest first.
    redo_stack: Vec<UndoSnapshot>,
    /// Stretch: suppress per-curve snapshots while a session load rebuilds
    /// the curve list (one snapshot spans the whole load).
    no_undo: bool,
    /// Cache of the static plot canvas cells (canvas fill, grid, curve
    /// strokes — including marching squares, inequality shading, and
    /// analysis markers — and tick labels), keyed on everything those
    /// layers depend on. Hover tracing, selection changes, overlays, and
    /// pinned-point clicks blit the cached cells instead of re-running
    /// the solvers.
    plot_cache: Option<PlotCache>,
    /// Plot-cache telemetry: rebuilds (cache misses) and blits (hits).
    plot_cache_rebuilds: u64,
    plot_cache_hits: u64,
    /// Recent-input counter: main refreshes it on every key/mouse/resize
    /// event and it decays each frame. While > 0, renders use the fast
    /// (coarse-precision) eval path, so keyboard pans and hover frames —
    /// which carry no `drag` — stay fluid on `int(...)`-heavy plots.
    pub input_hot: u8,
    /// Cache of the last [`App::key_points`] scan, keyed by a fingerprint
    /// of everything the scan depends on (curve visibility/input, slider
    /// params, user definitions, angle mode, viewport). Hovering keeps all
    /// of those fixed, so repeated mouse moves reuse the scan instead of
    /// re-running hundreds of integral-heavy samples per event.
    key_pts_cache: Option<KeyPtsCache>,
}

/// Stretch: undo snapshot of the document state — curve source text,
/// visibility, and palette color index, plus slider parameters. View state
/// (viewport, palette choice, equal-aspect) is deliberately not undoable.
#[derive(Debug, Clone)]
struct UndoSnapshot {
    /// (input, visible, palette color index), oldest first.
    curves: Vec<(String, bool, usize)>,
    params: HashMap<String, f64>,
    param_idx: usize,
    selected: usize,
    /// User definitions (name → rhs source; name → (param, body source)).
    user_vars: BTreeMap<String, String>,
    user_funcs: BTreeMap<String, (String, String)>,
    /// Custom slider ranges per parameter name (see [`App::param_bounds`]).
    param_bounds: BTreeMap<String, (f64, f64, f64)>,
}

/// A user definition detected in the input: a variable (`a = 3`) or a
/// function (`g(x) = x^2`).
#[derive(Debug)]
enum Definition {
    Var {
        name: String,
        rhs: String,
        /// Custom slider range `(min, max, step)` from a trailing
        /// `[min, max, step]` suffix. A Var with bounds becomes a bounded
        /// slider parameter (seeded with `rhs`) instead of a constant
        /// definition.
        bounds: Option<(f64, f64, f64)>,
    },
    Func {
        name: String,
        param: String,
        rhs: String,
    },
}

// Names the parser owns — they can never be redefined by the user.
// `z` joins the set for the M6 surface form `z = f(x, y)`: definitions and
// sliders may not claim it, same deal as `y`.
const RESERVED_NAMES: &[&str] = &["x", "y", "z", "r", "t", "theta", "phi", "pi", "e", "tau"];

/// Detect a user definition: `name = rhs` or `name(param) = rhs`.
///
/// The `=` must sit at bracket depth 0 and not be part of a comparison
/// (`<=`, `>=`, `!=`). Names must be a single letter (a–z, A–Z, or a Greek
/// letter) and unreserved: multi-character names are split into implicit
/// products by the tokenizer, so they cannot serve as definition targets.
fn detect_definition(input: &str) -> Option<Definition> {
    let chars: Vec<char> = input.chars().collect();
    let mut depth = 0i32;
    let mut prev = ' ';
    let mut eq = None;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '=' if depth == 0 && !matches!(prev, '<' | '>' | '!' | '=') => {
                eq = Some(i);
                break;
            }
            _ => {}
        }
        prev = c;
    }
    let eq = eq?;
    let lhs: String = chars[..eq].iter().collect();
    let rhs: String = chars[eq + 1..].iter().collect();
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if rhs.is_empty() {
        return None;
    }
    // Function form `name(param)` vs bare variable form `name`.
    let (name, param) = if let Some(rest) = lhs.strip_suffix(')') {
        let open = rest.rfind('(')?;
        (
            rest[..open].trim().to_string(),
            Some(rest[open + 1..].trim().to_string()),
        )
    } else {
        (lhs.to_string(), None)
    };
    // Single-letter, unreserved name.
    let mut name_chars = name.chars();
    let name_ok =
        matches!(name_chars.next(), Some(c) if c.is_alphabetic()) && name_chars.next().is_none();
    if !name_ok || RESERVED_NAMES.contains(&name.as_str()) {
        return None;
    }
    if let Some(param) = &param {
        let mut pc = param.chars();
        let param_ok = matches!(pc.next(), Some(c) if c.is_alphabetic()) && pc.next().is_none();
        if !param_ok {
            return None;
        }
    }
    Some(match param {
        Some(param) => Definition::Func {
            name,
            param,
            rhs: rhs.to_string(),
        },
        None => {
            let (rhs, bounds) = split_bounds_suffix(rhs);
            if rhs.is_empty() {
                // `a = [0, 10, 0.5]` — bounds with no value: not a
                // definition; the body will fail to parse as an expression.
                return None;
            }
            Definition::Var { name, rhs, bounds }
        }
    })
}

/// Split a trailing `[min, max, step]` suffix off a definition body.
///
/// The suffix must sit at bracket depth 0 and hold exactly three constant
/// expressions with `min <= max` and `step > 0`. Anything else — wrong
/// arity, non-constant parts, a body that is itself a list — is left
/// untouched and surfaces as a parse error on the body.
fn split_bounds_suffix(rhs: &str) -> (String, Option<(f64, f64, f64)>) {
    let chars: Vec<char> = rhs.chars().collect();
    if chars.last() != Some(&']') {
        return (rhs.to_string(), None);
    }
    // Walk back to the matching `[` at depth 0.
    let mut depth = 0i32;
    let mut open = None;
    for (i, &c) in chars.iter().enumerate().rev() {
        match c {
            ']' | ')' | '}' => depth += 1,
            '[' | '(' | '{' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open) = open else {
        return (rhs.to_string(), None);
    };
    if open == 0 {
        // The whole body is a bracketed form (a list) — not a suffix.
        return (rhs.to_string(), None);
    }
    // Split the inside on top-level commas.
    let inner: String = chars[open + 1..chars.len() - 1].iter().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    parts.push(cur.trim().to_string());
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty()) {
        return (rhs.to_string(), None);
    }
    // Every part must evaluate to a constant.
    let mut vals = [0f64; 3];
    for (k, p) in parts.iter().enumerate() {
        match parser::parse_expression(p)
            .ok()
            .and_then(|e| expr_constant(&e))
        {
            Some(v) => vals[k] = v,
            None => return (rhs.to_string(), None),
        }
    }
    let (lo, hi, step) = (vals[0], vals[1], vals[2]);
    if !lo.is_finite() || !hi.is_finite() || !step.is_finite() || lo > hi || step <= 0.0 {
        return (rhs.to_string(), None);
    }
    let base: String = chars[..open].iter().collect();
    (base.trim().to_string(), Some((lo, hi, step)))
}

/// One CSV row → `(x, y)` when it is exactly two comma-separated finite
/// floats. Extra columns, blank fields, and non-finite values reject.
fn parse_csv_pair(s: &str) -> Option<(f64, f64)> {
    let mut it = s.split(',');
    let x = it.next()?.trim().parse::<f64>().ok()?;
    let y = it.next()?.trim().parse::<f64>().ok()?;
    if it.next().is_some() {
        return None;
    }
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

/// Part 7: parse a CSV file of `(x, y)` pairs into points.
///
/// Blank lines and `#` comments are skipped. If the first data line fails
/// to parse as two finite floats it is treated as a header row and skipped;
/// every remaining line must be a comma-separated pair of finite floats.
/// Malformed or non-finite rows return a 1-based line-numbered error, and a
/// file with no points is an error too.
pub fn load_csv_points(path: &std::path::Path) -> Result<Vec<(f64, f64)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut pts = Vec::new();
    let mut first_data_seen = false;
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // First data row doubles as a possible header ("x,y").
        if !first_data_seen {
            first_data_seen = true;
            if parse_csv_pair(trimmed).is_none() {
                continue;
            }
        }
        match parse_csv_pair(trimmed) {
            Some(pt) => pts.push(pt),
            None => {
                return Err(format!(
                    "{}:{line_no}: malformed row '{trimmed}' (expected x,y)",
                    path.display()
                ));
            }
        }
    }
    if pts.is_empty() {
        return Err(format!("{}: no points found", path.display()));
    }
    Ok(pts)
}

/// State of a running slider animation (`a` key): ping-pong direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Animation {
    /// +1 sweeping up, -1 sweeping down.
    pub dir: f64,
}

impl Default for App {
    fn default() -> Self {
        let mut app = Self::empty();
        // Seed with the demo curve so first launch shows something.
        let _ = app.add_expression("sin(x)");
        app
    }
}

impl App {
    /// App with no curves — the CLI starts here when expressions are passed
    /// on the command line (`graphrat "x^2" "sin(x)"`).
    pub fn empty() -> Self {
        Self {
            viewport: Viewport::default(),
            pre_log_viewport: None,
            help_visible: false,
            help_scroll: 0,
            help_max: u16::MAX,
            library_visible: false,
            library_query: String::new(),
            library_sel: 0,
            command_mode: false,
            command_buffer: String::new(),
            curves: Vec::new(),
            selected: 0,
            editing: None,
            input_mode: false,
            input_buffer: String::new(),
            input_caret: 0,
            input_history: Vec::new(),
            history_idx: None,
            template_slots: Vec::new(),
            template_slot: 0,
            template_kind: None,
            last_error: None,
            last_error_pos: None,
            trace: None,
            last_area: Rect::default(),
            theme: Theme::default(),
            params: HashMap::new(),
            param_idx: 0,
            animation: None,
            macro_keys: Vec::new(),
            macro_recording: false,
            replaying_macro: false,
            palette_idx: 0,
            equal_aspect: false,
            status_note: None,
            drag: None,
            sidebar_w: None,
            divider_drag: false,
            slider_drag: None,
            sidebar_start: None,
            animation_changed: false,
            sidebar_visible: true,
            markers_ascii: false,
            show_residuals: false,
            surface_yaw: 0.0,
            surface_pitch: 0.0,
            trace_is_key: false,
            pinned_points: Vec::new(),
            cursor_cell: None,
            def_sel: None,
            angle_mode: parser::AngleMode::Radians,
            table_visible: false,
            show_tangent: false,
            table_step: None,
            table_offset: 0,
            table_col: 0,
            user_vars: BTreeMap::new(),
            param_bounds: BTreeMap::new(),
            user_funcs: BTreeMap::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            no_undo: false,
            plot_cache: None,
            plot_cache_rebuilds: 0,
            plot_cache_hits: 0,
            input_hot: 0,
            key_pts_cache: None,
        }
    }

    /// Set a custom theme (see [`Theme`] and the [`config`] module).
    #[must_use]
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

/// Surface colors for the UI.
///
/// Transparent by default: every painted surface falls back to the
/// terminal's own background — wallpaper, blur, or opacity shows through.
/// Set `transparent = false` (config `[theme]` or `graphrat --opaque`) to
/// paint the layered Catppuccin Mocha palette instead. The floating help
/// card stays solid either way so the plot can't bleed through its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Paint no surfaces; let the terminal background show through.
    pub transparent: bool,
    /// Plot canvas (deepest layer).
    pub canvas_bg: Color,
    /// Sidebar panel and help card.
    pub panel_bg: Color,
    /// Header and status bars.
    pub bar_bg: Color,
    /// Selected sidebar row highlight.
    pub select_bg: Color,
}

impl Default for Theme {
    /// Transparent by default: the terminal's background (wallpaper, blur,
    /// opacity) is part of the look; painted surfaces would cover it.
    fn default() -> Self {
        Self {
            transparent: true,
            canvas_bg: CANVAS_BG,
            panel_bg: PANEL_BG,
            bar_bg: BAR_BG,
            select_bg: SELECT_BG,
        }
    }
}

impl Theme {
    /// Plot-canvas background — terminal default when transparent.
    pub fn canvas(&self) -> Color {
        if self.transparent {
            Color::Reset
        } else {
            self.canvas_bg
        }
    }

    /// Sidebar background — terminal default when transparent.
    pub fn sidebar(&self) -> Color {
        if self.transparent {
            Color::Reset
        } else {
            self.panel_bg
        }
    }

    /// Header/status-bar background — terminal default when transparent.
    pub fn bar(&self) -> Color {
        if self.transparent {
            Color::Reset
        } else {
            self.bar_bg
        }
    }

    /// Selected-row highlight; `None` when transparent (bold text carries
    /// the selection instead).
    pub fn select(&self) -> Option<Color> {
        if self.transparent {
            None
        } else {
            Some(self.select_bg)
        }
    }

    /// Floating help-card background — always solid, even in transparent
    /// mode, so curves can't bleed through the text.
    pub fn card(&self) -> Color {
        self.panel_bg
    }

    /// Force transparent on or off (the CLI flag overrides the config).
    #[must_use]
    pub fn with_transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }
}

/// Config-file loading and theme parsing.
///
/// The config lives at `$XDG_CONFIG_HOME/graphrat/config.toml`, falling back
/// to `~/.config/graphrat/config.toml`. Unknown keys are ignored.
pub mod config {
    use super::Theme;
    use ratatui::style::Color;
    use std::path::{Path, PathBuf};

    /// Full user config: surface theme plus UI options.
    #[derive(Default)]
    pub struct Config {
        pub theme: Theme,
        /// M5: `[ui] markers = "ascii"` — ASCII fallback for the analysis
        /// marker glyphs, for terminals/fonts that cannot render ◇◆○●.
        pub markers_ascii: bool,
    }

    /// Default config path, or `None` when neither `XDG_CONFIG_HOME` nor
    /// `HOME` is set.
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("graphrat").join("config.toml"))
    }

    /// Load the config from `path`; `None` uses [`default_path`], where a
    /// missing file is fine (defaults apply) but an explicitly missing path
    /// is an error. Error messages are user-facing.
    pub fn load(path: Option<&Path>) -> Result<Config, String> {
        match path {
            Some(p) => {
                let text = std::fs::read_to_string(p)
                    .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
                parse(&text).map_err(|e| format!("{}: {e}", p.display()))
            }
            None => match default_path() {
                Some(p) if p.is_file() => {
                    let text = std::fs::read_to_string(&p)
                        .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
                    parse(&text).map_err(|e| format!("{}: {e}", p.display()))
                }
                _ => Ok(Config::default()),
            },
        }
    }

    /// Parse config TOML into a [`Config`]. Missing keys fall back to their
    /// defaults; a missing `[theme]`/`[ui]` section yields the defaults.
    /// Unknown sections are ignored (as before); `ui.markers` values are
    /// validated strictly.
    pub fn parse(text: &str) -> Result<Config, String> {
        let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut theme = Theme::default();
        let Some(toml::Value::Table(table)) = value.get("theme") else {
            return Ok(Config {
                theme,
                markers_ascii: parse_ui(&value)?,
            });
        };
        if let Some(v) = table.get("transparent") {
            theme.transparent = v
                .as_bool()
                .ok_or_else(|| "theme.transparent must be a boolean".to_string())?;
        }
        if let Some(v) = table.get("canvas_bg") {
            theme.canvas_bg = parse_color(v)?;
        }
        if let Some(v) = table.get("panel_bg") {
            theme.panel_bg = parse_color(v)?;
        }
        if let Some(v) = table.get("bar_bg") {
            theme.bar_bg = parse_color(v)?;
        }
        if let Some(v) = table.get("select_bg") {
            theme.select_bg = parse_color(v)?;
        }
        Ok(Config {
            theme,
            markers_ascii: parse_ui(&value)?,
        })
    }

    /// M5: `[ui] markers = "ascii" | "unicode"` (default unicode).
    fn parse_ui(value: &toml::Value) -> Result<bool, String> {
        let Some(toml::Value::Table(table)) = value.get("ui") else {
            return Ok(false);
        };
        let Some(v) = table.get("markers") else {
            return Ok(false);
        };
        let s = v
            .as_str()
            .ok_or_else(|| "ui.markers must be \"unicode\" or \"ascii\"".to_string())?;
        match s.trim().to_ascii_lowercase().as_str() {
            "ascii" => Ok(true),
            "unicode" => Ok(false),
            _ => Err(format!(
                "ui.markers must be \"unicode\" or \"ascii\", got {s:?}"
            )),
        }
    }

    /// Parse a color value: `"default"` selects the terminal default,
    /// anything else goes through [`parse_hex`].
    fn parse_color(v: &toml::Value) -> Result<Color, String> {
        let s = v
            .as_str()
            .ok_or_else(|| "colors must be strings like \"#101014\"".to_string())?;
        if s.trim().eq_ignore_ascii_case("default") {
            return Ok(Color::Reset);
        }
        parse_hex(s)
    }

    /// Parse `#rgb` or `#rrggbb` into a [`Color`].
    pub fn parse_hex(s: &str) -> Result<Color, String> {
        let s = s.trim();
        let invalid = || format!("invalid color {s:?}: expected #rgb or #rrggbb");
        let hex = s.strip_prefix('#').unwrap_or(s);
        if (hex.len() != 3 && hex.len() != 6) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let v = |range: std::ops::Range<usize>| -> u8 {
            u8::from_str_radix(&hex[range], 16).expect("validated hex digits")
        };
        Ok(if hex.len() == 3 {
            Color::Rgb(v(0..1) * 17, v(1..2) * 17, v(2..3) * 17)
        } else {
            Color::Rgb(v(0..2), v(2..4), v(4..6))
        })
    }
}

/// Pan step as a fraction of the visible span per keypress.
const PAN_FRACTION: f64 = 0.1;
/// Zoom factor per keypress (multiplicative).
const ZOOM_STEP: f64 = 1.2;

impl App {
    /// Parse `input` and add it as a new curve. Returns the parse error
    /// message on failure (state unchanged).
    ///
    /// Inputs shaped like `a = 3` or `g(x) = x^2` register user definitions
    /// instead of plotting: the definition is stored, and every existing
    /// curve re-resolves against it (Desmos-style live update).
    pub fn add_expression(&mut self, input: &str) -> Result<(), String> {
        if let Some(def) = detect_definition(input) {
            // Validate the rhs before touching anything, so a bad definition
            // never reaches the undo stack.
            let (name, param, rhs, bounds) = match &def {
                Definition::Var { name, rhs, bounds } => (name.clone(), None, rhs.clone(), *bounds),
                Definition::Func { name, param, rhs } => {
                    (name.clone(), Some(param.clone()), rhs.clone(), None)
                }
            };
            if let Err(e) = parser::parse_expression(&rhs) {
                // Part E: remember where the definition body failed to
                // parse so the input bar can highlight it.
                self.last_error_pos = Some(e.position);
                return Err(e.to_string());
            }
            // A bounded var seeds a slider parameter, so its body must be a
            // constant — validated here, before the undo stack is touched.
            let seed = match (param.is_none(), bounds) {
                (true, Some(_)) => {
                    match parser::parse_expression(&rhs)
                        .ok()
                        .and_then(|e| expr_constant(&e))
                    {
                        Some(v) => Some(v),
                        None => return Err("slider initial value must be constant".to_string()),
                    }
                }
                _ => None,
            };
            // Validate the candidate definition against the whole document
            // BEFORE committing: the rhs must resolve through the other
            // defs (a self-referential `a = a + 1` is circular), and every
            // existing curve must still resolve through the new defs. On
            // failure the previous valid definitions stay in place and the
            // resolution error is surfaced — the graph never silently keeps
            // stale kinds from a rejected definition.
            self.check_def_change(&name, &rhs, param.as_deref())?;
            self.push_undo();
            match (param, bounds, seed) {
                (None, None, _) => {
                    // A plain definition clears any slider bounds the name
                    // carried before.
                    self.param_bounds.remove(&name);
                    self.user_vars.insert(name, rhs);
                }
                (None, Some(bounds), Some(value)) => {
                    // Bounded slider: `a = 2 [0, 6.283, 0.1]` keeps `a` a
                    // free parameter (not a constant definition), seeded
                    // with `value` and swept within the custom range.
                    self.user_vars.remove(&name);
                    self.params.insert(name.clone(), value);
                    self.param_bounds.insert(name, bounds);
                }
                (Some(param), None, _) => {
                    self.user_funcs.insert(name, (param, rhs));
                }
                _ => unreachable!("validated above"),
            }
            self.refresh_curves();
            self.clear_error();
            return Ok(());
        }
        let (defs_v, defs_f) = self.compiled_defs();
        // Part E: remember where the parse failed so the input bar can
        // highlight the offending character.
        let kind = match parser::parse_curve(input)
            .and_then(|k| parser::subst_defs_kind(&k, &defs_v, &defs_f))
        {
            Ok(k) => k,
            Err(e) => {
                self.last_error_pos = Some(e.position);
                return Err(e.to_string());
            }
        };
        self.push_undo();
        let params = parser::param_names(&kind);
        let kind = self.with_defaults(&kind);
        let pal = palette(self.palette_idx);
        let color = pal[self.curves.len() % pal.len()];
        let const_val = eval_constant(&kind);
        self.curves.push(Curve {
            input: input.to_string(),
            kind,
            color,
            visible: true,
            params,
            fit_cache: None,
            const_val,
        });
        self.clear_error();
        Ok(())
    }

    /// Compile the stored definition sources into parsed expressions.
    /// Definitions are validated on insert (and on session load), so this
    /// only fails on internal inconsistency; unparseable defs are skipped
    /// and their names stay free variables.
    fn compiled_defs(
        &self,
    ) -> (
        BTreeMap<String, parser::Expr>,
        BTreeMap<String, (String, parser::Expr)>,
    ) {
        let mut vars = BTreeMap::new();
        for (name, src) in &self.user_vars {
            if let Ok(e) = parser::parse_expression(src) {
                vars.insert(name.clone(), e);
            }
        }
        let mut funcs = BTreeMap::new();
        for (name, (param, src)) in &self.user_funcs {
            if let Ok(e) = parser::parse_expression(src) {
                funcs.insert(name.clone(), (param.clone(), e));
            }
        }
        (vars, funcs)
    }

    /// Check that a candidate definition keeps the whole document
    /// resolvable before it is committed: the definition's own rhs must
    /// expand through the candidate defs (a self-referential `a = a + 1`
    /// or `g(x) = g(x) + 1` fails expansion instead of looping), and every
    /// existing curve must still resolve through them. Returns the first
    /// failure; the caller commits nothing on error, so the previous valid
    /// definitions stay in place.
    fn check_def_change(&self, name: &str, rhs: &str, param: Option<&str>) -> Result<(), String> {
        let parsed = parser::parse_expression(rhs).map_err(|e| e.to_string())?;
        let (mut vars, mut funcs) = self.compiled_defs();
        match param {
            None => {
                vars.insert(name.to_string(), parsed.clone());
                funcs.remove(name);
            }
            Some(p) => {
                funcs.insert(name.to_string(), (p.to_string(), parsed.clone()));
                vars.remove(name);
            }
        }
        // The definition's own rhs must resolve through the candidate defs.
        if let Err(e) = parser::subst_defs(&parsed, &vars, &funcs) {
            return Err(format!("definition {name}: {e}"));
        }
        // Every existing curve must still resolve through the candidate defs.
        for curve in &self.curves {
            if let Err(e) = parser::parse_curve(&curve.input)
                .and_then(|k| parser::subst_defs_kind(&k, &vars, &funcs))
            {
                return Err(format!("curve {:?}: {e}", curve.input));
            }
        }
        Ok(())
    }

    /// Re-parse every curve through the current user definitions (called
    /// after a definition is added or changed). Curves that fail to re-parse
    /// keep their previous kind and parameters.
    fn refresh_curves(&mut self) {
        let (defs_v, defs_f) = self.compiled_defs();
        let mut curves = std::mem::take(&mut self.curves);
        for curve in curves.iter_mut() {
            if let Ok(kind) = parser::parse_curve(&curve.input)
                .and_then(|k| parser::subst_defs_kind(&k, &defs_v, &defs_f))
            {
                // Slider names come from the post-defs, pre-param form (same
                // order as add_expression); with_defaults then bakes the
                // current slider values into the kind so curves mixing user
                // definitions and sliders keep both.
                curve.params = parser::param_names(&kind);
                curve.kind = self.with_defaults(&kind);
                // A new kind invalidates any cached regression fit and
                // refreshes the constant-value cache.
                curve.fit_cache = None;
                curve.const_val = eval_constant(&curve.kind);
            }
        }
        self.curves = curves;
        // Re-parsed kinds invalidate pinned callouts (indices/kinds may
        // no longer match what was pinned).
        self.pinned_points.clear();
    }

    /// Part 7: import a CSV file of `(x, y)` pairs as a point-list curve.
    ///
    /// The points travel through the same [`add_expression`] pipeline as
    /// typed input (`[(x1, y1), ...]`), so undo, regression fitting
    /// (`latest_regression_data`), fit-to-data (`zoom_to_fit`), and data
    /// export (`export_csv`) all treat the import like any other point
    /// list. Returns the number of points imported.
    pub fn add_csv_file(&mut self, path: &std::path::Path) -> Result<usize, String> {
        let pts = load_csv_points(path)?;
        let body = pts
            .iter()
            .map(|(x, y)| format!("({x}, {y})"))
            .collect::<Vec<_>>()
            .join(", ");
        self.add_expression(&format!("[{body}]"))?;
        Ok(pts.len())
    }

    /// M4: register default values (1.0) for any parameters in `kind` that
    /// aren't set yet, then substitute the current values into the form.
    fn with_defaults(&mut self, kind: &parser::Parsed) -> parser::Parsed {
        for name in parser::param_names(kind) {
            self.params.entry(name).or_insert(1.0);
        }
        parser::subst_params_kind(kind, &self.params)
    }

    /// M4: set a slider parameter and re-substitute it into every curve
    /// that uses it.
    pub fn set_param(&mut self, name: &str, value: f64) {
        self.push_undo();
        self.apply_param(name, value);
    }

    // Drags and animation take one snapshot at the first actual change.
    fn apply_param(&mut self, name: &str, value: f64) {
        self.params.insert(name.to_string(), value);
        let (defs_v, defs_f) = self.compiled_defs();
        for curve in &mut self.curves {
            if curve.params.iter().any(|p| p == name) {
                if let Ok(kind) = parser::parse_curve(&curve.input)
                    .and_then(|k| parser::subst_defs_kind(&k, &defs_v, &defs_f))
                {
                    curve.kind = parser::subst_params_kind(&kind, &self.params);
                    // A re-substituted kind invalidates any cached fit and
                    // refreshes the constant-value cache.
                    curve.fit_cache = None;
                    curve.const_val = eval_constant(&curve.kind);
                }
            }
        }
        // A moved curve invalidates any pinned trace point.
        self.trace = None;
        self.pinned_points.clear();
    }

    /// M4: the active parameter of the selected curve — (name, value) — or
    /// `None` when the selection has no parameters.
    pub fn active_param(&self) -> Option<(&str, f64)> {
        if self.def_sel.is_some() {
            return None;
        }
        let curve = self
            .curves
            .get(self.selected.min(self.curves.len().saturating_sub(1)))?;
        let name = curve
            .params
            .get(self.param_idx.min(curve.params.len().saturating_sub(1)))?;
        Some((
            name.as_str(),
            *self.params.get(name.as_str()).unwrap_or(&1.0),
        ))
    }

    /// M4: adjust the active parameter of the selected curve by `delta`
    /// (snapped to the parameter's step grid — its configured step when
    /// one is set, else 0.1 — anchored at the parameter's minimum, and
    /// clamped to its bounds).
    pub fn nudge_param(&mut self, delta: f64) {
        if let Some((name, value)) = self.active_param().map(|(n, v)| (n.to_string(), v)) {
            let (lo, hi, step) = self.slider_limits(&name);
            let next = interaction::snap_slider(value + delta, lo, hi, step);
            if next != value {
                self.set_param(&name, next);
            }
        }
    }

    /// The nudge step for the active parameter: its configured step when
    /// one is set, else 0.1.
    pub fn active_step(&self) -> f64 {
        self.active_param()
            .and_then(|(n, _)| self.param_bounds.get(n).map(|b| b.2))
            .unwrap_or(0.1)
    }

    /// `a`: start/stop the slider animation. The animation ping-pongs the
    /// selected curve's active parameter across [-10, 10] at 0.1 per tick.
    pub fn toggle_animation(&mut self) {
        if self.animation.is_some() {
            self.animation = None;
            self.status_note = Some("animation stopped".to_string());
            return;
        }
        if self.active_param().is_none() {
            self.status_note = Some("no parameter to animate".to_string());
            return;
        }
        self.animation_changed = false;
        self.animation = Some(Animation { dir: 1.0 });
        self.status_note = Some("animating (a stops)".to_string());
    }

    /// Advance a running animation one step; call once per render tick.
    /// No-op when stopped. Ping-pongs across [-10, 10], rounding to the
    /// same 0.1 grid [`Self::nudge_param`] uses.
    pub fn advance_animation(&mut self) {
        if self.animation.is_none() {
            return;
        }
        let Some((name, value)) = self.active_param().map(|(n, v)| (n.to_string(), v)) else {
            // The parameter vanished (curve edited/deleted): stop cleanly.
            self.animation = None;
            return;
        };
        let dir = match self.animation {
            Some(a) => a.dir,
            None => return,
        };
        let (lo, hi, step) = self
            .param_bounds
            .get(&name)
            .copied()
            .unwrap_or((-10.0, 10.0, 0.1));
        let mut next = value + dir * step;
        // Snap to the same minimum-anchored step grid `nudge_param` uses,
        // so keyboard and animation agree from any start (the test
        // compares them tick-for-tick from the slider's minimum).
        next = lo + ((next - lo) / step).round() * step;
        if next >= hi {
            next = hi;
            if let Some(a) = self.animation.as_mut() {
                a.dir = -1.0;
            }
        } else if next <= lo {
            next = lo;
            if let Some(a) = self.animation.as_mut() {
                a.dir = 1.0;
            }
        }
        let next = (next * 1e10).round() / 1e10;
        if next != value {
            if !self.animation_changed && !self.no_undo {
                self.push_snapshot(self.snapshot());
                self.animation_changed = true;
            }
            self.apply_param(&name, next);
        }
    }

    /// M4: cycle the active parameter index (wraps; no-op without params).
    pub fn cycle_param(&mut self, forward: bool) {
        let Some(count) = self
            .curves
            .get(self.selected.min(self.curves.len().saturating_sub(1)))
            .map(|c| c.params.len())
            .filter(|n| *n > 0)
        else {
            return;
        };
        self.animation = None;
        self.param_idx = self.param_idx.min(count - 1);
        self.param_idx = if forward {
            (self.param_idx + 1) % count
        } else {
            (self.param_idx + count - 1) % count
        };
    }

    /// Remove the most recently added curve.
    pub fn delete_last(&mut self) -> Option<Curve> {
        if self.curves.is_empty() {
            return None;
        }
        self.push_undo();
        self.pinned_points.clear();
        self.curves.pop()
    }

    /// Remove the *selected* curve (Desmos-style `d`), clamping the
    /// selection afterwards. `delete_last` stays for direct/test use.
    pub fn delete_selected(&mut self) -> Option<Curve> {
        if self.curves.is_empty() {
            return None;
        }
        self.push_undo();
        let idx = self.selected.min(self.curves.len() - 1);
        let removed = self.curves.remove(idx);
        self.selected = self.selected.min(self.curves.len().saturating_sub(1));
        self.trace = None;
        self.pinned_points.clear();
        self.param_idx = 0;
        Some(removed)
    }

    /// Fit the view to every data point of the visible curves (Desmos-style
    /// `f`): points, point lists, and data lists contribute `(x, y)` pairs;
    /// function curves contribute nothing (their samples are unbounded).
    /// Pads each side by 10% of the data extent (unit width when the data
    /// is degenerate, e.g. a single point). The active log scale is
    /// preserved when every coordinate on the log axis is strictly
    /// positive — bounds are then computed in exponent space (half a decade
    /// of margin when the exponent span is degenerate); otherwise the view
    /// falls back to linear scale with a status note. Returns `false` and
    /// leaves the viewport untouched when there is nothing to fit.
    pub fn zoom_to_fit(&mut self) -> bool {
        let mut xmin = f64::INFINITY;
        let mut xmax = f64::NEG_INFINITY;
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        for c in self.curves.iter().filter(|c| c.visible) {
            match curve_parts(&c.kind).0 {
                parser::Parsed::Point(..) => {
                    if let Some((x, y)) = c.as_point() {
                        xmin = xmin.min(x);
                        xmax = xmax.max(x);
                        ymin = ymin.min(y);
                        ymax = ymax.max(y);
                    }
                }
                parser::Parsed::PointList(pts) => {
                    for (px, py) in pts {
                        let (x, y) = (parser::eval(px, 0.0), parser::eval(py, 0.0));
                        if x.is_finite() && y.is_finite() {
                            xmin = xmin.min(x);
                            xmax = xmax.max(x);
                            ymin = ymin.min(y);
                            ymax = ymax.max(y);
                        }
                    }
                }
                parser::Parsed::List(vals) => {
                    for (i, v) in vals.iter().enumerate() {
                        let (x, y) = (i as f64 + 1.0, *v);
                        if y.is_finite() {
                            xmin = xmin.min(x);
                            xmax = xmax.max(x);
                            ymin = ymin.min(y);
                            ymax = ymax.max(y);
                        }
                    }
                }
                _ => {}
            }
        }
        if !xmin.is_finite() || !ymin.is_finite() {
            self.status_note = Some("no data points to fit".to_string());
            return false;
        }
        // Preserve the active log scale when the data can live on it: a log
        // axis cannot represent non-positive coordinates, so any such point
        // forces the linear fallback.
        let scale = self.viewport.scale;
        let log_x = scale == AxisScale::LogLog;
        let log_y = scale != AxisScale::Linear;
        let log_ok = (!log_x || xmin > 0.0) && (!log_y || ymin > 0.0);
        let scale = if log_ok { scale } else { AxisScale::Linear };
        // Bounds in plot space: exponents on log axes (log10 of the world
        // values), world values on linear axes. The *new* scale decides, so
        // the linear fallback frames the raw world bounds.
        let (x_lo, x_hi) = if scale == AxisScale::LogLog {
            (xmin.log10(), xmax.log10())
        } else {
            (xmin, xmax)
        };
        let (y_lo, y_hi) = if scale != AxisScale::Linear {
            (ymin.log10(), ymax.log10())
        } else {
            (ymin, ymax)
        };
        // 10% margin around the extent; a degenerate span gets a fixed pad
        // — half a decade on log axes, one world unit on linear axes.
        let margin = |lo: f64, hi: f64, log: bool| {
            let span = hi - lo;
            if span.abs() < 1e-9 {
                if log {
                    0.5
                } else {
                    1.0
                }
            } else {
                span * 0.1
            }
        };
        let dx = margin(x_lo, x_hi, scale == AxisScale::LogLog);
        let dy = margin(y_lo, y_hi, scale != AxisScale::Linear);
        let fitted = Viewport {
            x_min: x_lo - dx,
            x_max: x_hi + dx,
            y_min: y_lo - dy,
            y_max: y_hi + dy,
            scale,
        };
        if !Viewport::bounds_sane(fitted.x_min, fitted.x_max, fitted.y_min, fitted.y_max) {
            // Data at the extremes of f64 can overflow the padded bounds;
            // keep the current view rather than poison it.
            self.status_note = Some("data range too extreme to fit".to_string());
            return false;
        }
        self.viewport = fitted;
        self.trace = None;
        self.status_note = Some(if log_ok {
            "fit view to data".to_string()
        } else {
            "fit view to data (switched to linear)".to_string()
        });
        true
    }

    /// Cycle the axis scales: `Linear` -> `SemiLogY` -> `LogLog` ->
    /// `Linear` (Shift+L). On log axes the viewport's bounds for that axis
    /// are base-10 exponents, so entering log mode converts the current
    /// world bounds with `log10` — falling back to exponents `[-2.0, 2.0]`
    /// (world `[0.01, 100]`) when the linear bounds include zero or
    /// negative values, which have no place on a log axis. Leaving log
    /// mode restores the viewport saved on entry.
    pub fn cycle_axis_scale(&mut self) {
        match self.viewport.scale {
            AxisScale::Linear => {
                self.pre_log_viewport = Some(self.viewport.clone());
                self.viewport.scale = AxisScale::SemiLogY;
                if self.viewport.y_min > 0.0 && self.viewport.y_max > self.viewport.y_min {
                    self.viewport.y_min = self.viewport.y_min.log10();
                    self.viewport.y_max = self.viewport.y_max.log10();
                } else {
                    self.viewport.y_min = -2.0;
                    self.viewport.y_max = 2.0;
                }
                self.status_note = Some("semi-log y (Shift+L)".to_string());
            }
            AxisScale::SemiLogY => {
                self.viewport.scale = AxisScale::LogLog;
                if self.viewport.x_min > 0.0 && self.viewport.x_max > self.viewport.x_min {
                    self.viewport.x_min = self.viewport.x_min.log10();
                    self.viewport.x_max = self.viewport.x_max.log10();
                } else {
                    self.viewport.x_min = -2.0;
                    self.viewport.x_max = 2.0;
                }
                self.status_note = Some("log-log (Shift+L)".to_string());
            }
            AxisScale::LogLog => {
                self.viewport = self.pre_log_viewport.take().unwrap_or_default();
                self.status_note = Some("linear axes".to_string());
            }
        }
        self.trace = None;
    }

    /// Index of the selected curve, or `None` when there are no curves.
    pub fn selected_idx(&self) -> Option<usize> {
        if self.curves.is_empty() {
            None
        } else {
            Some(self.selected.min(self.curves.len() - 1))
        }
    }

    /// Move the selected curve one slot down (`forward = true`, Shift+J) or
    /// up (Shift+K) in the expression list — changing draw order, the
    /// inequality shading stack, and palette slots. The selection follows
    /// the curve. Returns `false` without touching anything when there is
    /// nothing to reorder (fewer than two curves, or already at the edge).
    pub fn move_selected(&mut self, forward: bool) -> bool {
        if self.curves.len() < 2 {
            return false;
        }
        let idx = self.selected.min(self.curves.len() - 1);
        let (target, note) = if forward {
            if idx + 1 >= self.curves.len() {
                return false;
            }
            (idx + 1, "moved curve down")
        } else {
            if idx == 0 {
                return false;
            }
            (idx - 1, "moved curve up")
        };
        self.push_undo();
        self.curves.swap(idx, target);
        self.def_sel = None;
        self.selected = target;
        self.trace = None;
        self.pinned_points.clear();
        self.status_note = Some(note.to_string());
        true
    }

    /// Duplicate the selected curve: an identical copy inserted directly
    /// after it, on a palette color distinct from the original (family
    /// iteration — sin(x), sin(2x), sin(3x) — without retyping). Undoable;
    /// the selection follows the copy. Returns false when there are no
    /// curves to copy.
    pub fn duplicate_selected(&mut self) -> bool {
        if self.curves.is_empty() {
            return false;
        }
        let idx = self.selected.min(self.curves.len() - 1);
        self.push_undo();
        let mut copy = self.curves[idx].clone();
        // Fresh palette color: the first slot that differs from the source.
        let pal = palette(self.palette_idx);
        copy.color = pal
            .iter()
            .copied()
            .find(|c| *c != self.curves[idx].color)
            .unwrap_or(copy.color);
        self.curves.insert(idx + 1, copy);
        self.def_sel = None;
        self.selected = idx + 1;
        self.trace = None;
        self.pinned_points.clear();
        self.status_note = Some("duplicated curve".to_string());
        true
    }

    /// Number of user definitions — vars first, then funcs (the sidebar's
    /// def-row order).
    fn def_count(&self) -> usize {
        self.user_vars.len() + self.user_funcs.len()
    }

    /// Cycle the definition-row focus (j down / k up, wrapping). No-op
    /// when there are no definitions.
    fn def_cycle(&mut self, forward: bool) {
        let n = self.def_count();
        if n == 0 {
            return;
        }
        self.animation = None;
        self.def_sel = Some(match self.def_sel {
            None => {
                if forward {
                    0
                } else {
                    n - 1
                }
            }
            Some(i) => {
                if forward {
                    (i + 1) % n
                } else {
                    (i + n - 1) % n
                }
            }
        });
    }

    /// Remove the focused definition (j/k focus, `d` deletes). Undoable.
    /// Curves that referenced the name fall back to slider parameters on
    /// refresh — an undefined name becomes a free variable, Desmos parity.
    pub fn delete_definition(&mut self, d: usize) -> bool {
        let n_vars = self.user_vars.len();
        let removed = if d < n_vars {
            self.user_vars.keys().nth(d).cloned()
        } else {
            self.user_funcs.keys().nth(d - n_vars).cloned()
        };
        let Some(name) = removed else {
            return false;
        };
        self.push_undo();
        if d < n_vars {
            self.user_vars.remove(&name);
        } else {
            self.user_funcs.remove(&name);
        }
        self.def_sel = None;
        self.refresh_curves();
        self.clear_error();
        self.status_note = Some(format!("removed definition {name}"));
        true
    }

    /// Load the focused definition into the input bar for editing. Enter
    /// re-submits it through the normal definition path, so redefining the
    /// name replaces the old definition and refreshes dependent curves.
    pub fn edit_definition(&mut self, d: usize) -> bool {
        let n_vars = self.user_vars.len();
        let source = if d < n_vars {
            self.user_vars.keys().nth(d).and_then(|name| {
                self.user_vars
                    .get(name)
                    .map(|rhs| format!("{name} = {rhs}"))
            })
        } else {
            self.user_funcs.keys().nth(d - n_vars).and_then(|name| {
                self.user_funcs
                    .get(name)
                    .map(|(param, rhs)| format!("{name}({param}) = {rhs}"))
            })
        };
        let Some(source) = source else {
            return false;
        };
        self.input_mode = true;
        self.input_buffer = source;
        self.input_caret = self.input_buffer.chars().count();
        self.history_idx = None;
        self.clear_template();
        self.clear_error();
        self.def_sel = None;
        true
    }

    /// Number of table columns: x plus one per visible curve. The render
    /// scrolls the column window to keep the active column visible.
    fn table_visible_columns(&self) -> usize {
        1 + self.curves.iter().filter(|c| c.visible).count()
    }

    /// Resize the table's x step (`]` doubles, `[` halves; the first press
    /// seeds from the current auto grid step). Clamped to a sane range
    /// relative to the viewport span.
    pub fn adjust_table_step(&mut self, increase: bool) {
        let span = self.viewport.x_span();
        let cur = self.table_step.unwrap_or_else(|| grid_step(span));
        let next = if increase { cur * 2.0 } else { cur / 2.0 };
        // Deep zooms shrink `span` below the historical 1e-9 floor, and
        // clamp() panics when min > max — floor at the span instead so
        // the step always stays inside the visible window.
        let floor = 1e-9f64.min(span);
        self.table_step = Some(next.clamp(floor, span));
        self.status_note = Some(format!(
            "table step: {}",
            fmt_num(self.table_step.unwrap_or(cur))
        ));
    }

    /// Replace the expression of the curve at `idx` (keeps color and slot).
    pub fn replace_expression(&mut self, idx: usize, input: &str) -> Result<(), String> {
        // Same pipeline as add_expression: resolve user definitions first,
        // then bake slider values (param names from the pre-substitution form).
        let (defs_v, defs_f) = self.compiled_defs();
        // Part E: remember where the parse failed so the input bar can
        // highlight the offending character.
        let kind = match parser::parse_curve(input)
            .and_then(|k| parser::subst_defs_kind(&k, &defs_v, &defs_f))
        {
            Ok(k) => k,
            Err(e) => {
                self.last_error_pos = Some(e.position);
                return Err(e.to_string());
            }
        };
        if idx >= self.curves.len() {
            return Err("no such curve".to_string());
        }
        self.push_undo();
        let params = parser::param_names(&kind);
        let kind = self.with_defaults(&kind);
        match self.curves.get_mut(idx) {
            Some(c) => {
                c.input = input.to_string();
                c.kind = kind;
                c.params = params;
                // The replacement kind invalidates any cached regression fit
                // and refreshes the constant-value cache.
                c.fit_cache = None;
                c.const_val = eval_constant(&c.kind);
                // Pinned callouts may reference the replaced curve.
                self.pinned_points.clear();
                self.clear_error();
                Ok(())
            }
            None => Err("no such curve".to_string()),
        }
    }

    // -- Stretch: undo / redo of document edits --------------------------

    /// Undo history depth cap (oldest entries are dropped beyond this).
    const UNDO_LIMIT: usize = 100;

    /// Capture the current document state as an undo snapshot. Curve colors
    /// are stored as palette indices so restores recolor with the palette
    /// that is active at restore time.
    fn snapshot(&self) -> UndoSnapshot {
        let pal = palette(self.palette_idx);
        UndoSnapshot {
            curves: self
                .curves
                .iter()
                .map(|c| {
                    let idx = pal.iter().position(|p| *p == c.color).unwrap_or(0);
                    (c.input.clone(), c.visible, idx)
                })
                .collect(),
            params: self.params.clone(),
            param_idx: self.param_idx,
            selected: self.selected,
            user_vars: self.user_vars.clone(),
            param_bounds: self.param_bounds.clone(),
            user_funcs: self.user_funcs.clone(),
        }
    }

    /// Push the current state onto the undo stack. A new edit clears the
    /// redo stack; session loads set `no_undo` so rebuilding curves does not
    /// flood the history.
    fn push_undo(&mut self) {
        self.animation = None;
        if self.no_undo {
            return;
        }
        let snap = self.snapshot();
        self.push_snapshot(snap);
    }

    /// Suppress or re-enable undo recording. Headless harnesses (demo frame
    /// loops, automated tests) rewrite parameters every frame and do not want
    /// an undo entry per frame; session loads suppress it internally too.
    pub fn set_suppress_undo(&mut self, suppressed: bool) {
        self.no_undo = suppressed;
    }

    /// Push a pre-captured snapshot onto the undo stack, clearing the redo
    /// stack and enforcing the cap. Session load captures the document
    /// before rebuilding and pushes only after the whole document is in
    /// place, so a rejected load leaves no undo entry behind.
    fn push_snapshot(&mut self, snap: UndoSnapshot) {
        self.undo_stack.push(snap);
        if self.undo_stack.len() > Self::UNDO_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Restore a snapshot: curves are re-parsed from their source text and
    /// recolored with the current palette.
    fn restore_snapshot(&mut self, snap: UndoSnapshot) {
        self.cancel_drag();
        self.animation = None;
        self.def_sel = None;
        let pal = palette(self.palette_idx);
        self.user_vars = snap.user_vars.clone();
        self.user_funcs = snap.user_funcs.clone();
        self.param_bounds = snap.param_bounds.clone();
        // Restore the slider values BEFORE rebuilding the curves:
        // `with_defaults` bakes the current parameter map into each kind, so
        // rebuilding first left the canvas showing the post-change values
        // while the sidebar displayed the snapshot's (undo/redo used to
        // restore the displayed value but not the plotted curve).
        self.params = snap.params.clone();
        self.param_idx = snap.param_idx;
        let (defs_v, defs_f) = self.compiled_defs();
        let mut curves = Vec::with_capacity(snap.curves.len());
        for (input, visible, color_idx) in &snap.curves {
            if let Ok(kind) = parser::parse_curve(input)
                .and_then(|k| parser::subst_defs_kind(&k, &defs_v, &defs_f))
            {
                // Param names come from the raw parse — with_defaults
                // substitutes values into the kind (same order as
                // add_expression), which would erase the names.
                let params = parser::param_names(&kind);
                let kind = self.with_defaults(&kind);
                let const_val = eval_constant(&kind);
                curves.push(Curve {
                    input: input.clone(),
                    kind,
                    color: pal[color_idx % pal.len()],
                    visible: *visible,
                    params,
                    fit_cache: None,
                    const_val,
                });
            }
        }
        self.curves = curves;
        self.selected = snap.selected.min(self.curves.len().saturating_sub(1));
        // Stale interactions never survive an undo.
        self.editing = None;
        self.trace = None;
        self.pinned_points.clear();
        self.drag = None;
        self.clear_error();
    }

    /// Undo the last document change (add/edit/delete/visibility/parameter).
    /// Returns whether anything was undone.
    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.redo_stack.push(current);
        self.restore_snapshot(snap);
        true
    }

    /// Redo the last undone change. Returns whether anything was redone.
    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.undo_stack.push(current);
        self.restore_snapshot(snap);
        true
    }

    /// M6: replay the recorded macro through the same key handler. The
    /// sequence is restored afterwards so it replays repeatedly. A recorded
    /// Quit key ends the replay with Quit, exactly as if pressed live.
    fn replay_macro(&mut self) -> Action {
        if self.macro_keys.is_empty() {
            self.status_note = Some("no macro recorded yet".to_string());
            return Action::Continue;
        }
        let keys = std::mem::take(&mut self.macro_keys);
        self.replaying_macro = true;
        let mut action = Action::Continue;
        for (mods, code) in &keys {
            action = self.handle_key(press(*code, *mods));
            if matches!(action, Action::Quit) {
                break;
            }
        }
        self.replaying_macro = false;
        self.macro_keys = keys;
        if matches!(action, Action::Quit) {
            return Action::Quit;
        }
        self.status_note = Some(format!("replayed {} keys", self.macro_keys.len()));
        Action::Continue
    }

    /// Pure key handling: mutate state, report whether to quit.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::Continue;
        }
        self.cancel_drag();
        if !self.input_mode
            && !self.command_mode
            && self.sidebar_start.is_some()
            && matches!(key.code, KeyCode::Char('d' | 'e' | 'v'))
            && !self.focus_visible()
        {
            self.sidebar_start = None;
            self.status_note = Some("Selection revealed · repeat to apply".into());
            return Action::Continue;
        }
        self.sidebar_start = None;
        // Ctrl+C always quits, even mid-input.
        if (key.modifiers, key.code) == (KeyModifiers::CONTROL, KeyCode::Char('c')) {
            return Action::Quit;
        }
        // Part 3: the `:` command prompt owns every key while open —
        // including 'r'/'R', which would otherwise toggle or replay a
        // macro.
        if self.command_mode {
            return self.handle_command_key(key);
        }
        // Help owns the keyboard, including shortcuts that would edit the document.
        if self.help_visible {
            match key.code {
                KeyCode::Esc | KeyCode::Char('h') => {
                    self.help_visible = false;
                    self.help_scroll = 0;
                }
                KeyCode::Up | KeyCode::Char('k') => self.scroll_help(-1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll_help(1),
                KeyCode::PageUp => self.scroll_help(-10),
                KeyCode::PageDown => self.scroll_help(10),
                KeyCode::Home => self.help_scroll = 0,
                KeyCode::End => self.help_scroll = self.help_max,
                _ => {}
            }
            return Action::Continue;
        }
        // Only normal-mode keystrokes may start recording or replay.
        if !self.replaying_macro && !self.input_mode && !self.library_visible {
            if key.modifiers == KeyModifiers::NONE && key.code == KeyCode::Char('r') {
                self.macro_recording = !self.macro_recording;
                if self.macro_recording {
                    self.macro_keys.clear();
                    self.status_note =
                        Some("recording macro — r stops, Shift+R replays".to_string());
                } else {
                    self.status_note = Some(format!(
                        "macro: {} keys — Shift+R replays",
                        self.macro_keys.len()
                    ));
                }
                return Action::Continue;
            }
            if key.code == KeyCode::Char('R') {
                return self.replay_macro();
            }
        }
        if !self.replaying_macro && self.macro_recording {
            self.macro_keys.push((key.modifiers, key.code));
        }
        // M5: status notes are transient — any keypress replaces them.
        self.status_note = None;
        if self.input_mode {
            return self.handle_input_key(key);
        }
        // M6: the library overlay owns all keys while open (type-to-filter).
        if self.library_visible {
            return self.handle_library_key(key);
        }
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Char('q')) => Action::Quit,
            // Esc unwinds: trace point first, then pinned callouts, then
            // definition focus, then quit.
            (KeyModifiers::NONE, KeyCode::Esc) => {
                if self.table_visible {
                    self.table_visible = false;
                    Action::Continue
                } else if self.trace.take().is_some() {
                    Action::Continue
                } else if !self.pinned_points.is_empty() {
                    self.pinned_points.clear();
                    Action::Continue
                } else if self.def_sel.take().is_some() {
                    Action::Continue
                } else {
                    Action::Quit
                }
            }
            (KeyModifiers::NONE, KeyCode::Char('i')) => {
                self.begin_add();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('e')) => {
                // Edit the focused definition, else the selected curve.
                if let Some(d) = self.def_sel {
                    self.edit_definition(d);
                } else if let Some(idx) = self.selected_idx() {
                    self.edit_curve(idx);
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('d')) => {
                // Delete the focused definition, else the selected curve.
                match self.def_sel {
                    Some(d) => {
                        self.delete_definition(d);
                    }
                    None => {
                        self.delete_selected();
                    }
                }
                Action::Continue
            }
            // Definition-row focus: j/k cycle the def rows (vars then
            // funcs); `d` removes the focused def, `e` edits it.
            (KeyModifiers::NONE, KeyCode::Char('j')) => {
                self.def_cycle(true);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('k')) => {
                self.def_cycle(false);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('v')) => {
                if let Some(idx) = self.selected_idx() {
                    self.push_undo();
                    self.curves[idx].visible = !self.curves[idx].visible;
                }
                Action::Continue
            }
            // Stretch: undo / redo of document edits (curves + parameters).
            (m, KeyCode::Char('z') | KeyCode::Char('Z')) if m.contains(KeyModifiers::CONTROL) => {
                self.status_note = Some(if self.undo() {
                    "undid".to_string()
                } else {
                    "nothing to undo".to_string()
                });
                Action::Continue
            }
            (m, KeyCode::Char('y') | KeyCode::Char('Y')) if m.contains(KeyModifiers::CONTROL) => {
                self.status_note = Some(if self.redo() {
                    "redid".to_string()
                } else {
                    "nothing to redo".to_string()
                });
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('u')) => {
                self.status_note = Some(if self.undo() {
                    "undid".to_string()
                } else {
                    "nothing to undo".to_string()
                });
                Action::Continue
            }
            (_, KeyCode::Char('U')) => {
                self.status_note = Some(if self.redo() {
                    "redid".to_string()
                } else {
                    "nothing to redo".to_string()
                });
                Action::Continue
            }
            // Stretch: image export of the current view.
            (KeyModifiers::NONE, KeyCode::Char('p')) => {
                self.export_png_default();
                Action::Continue
            }
            (_, KeyCode::Char('P')) => {
                self.export_svg_default();
                Action::Continue
            }
            (_, KeyCode::Tab) | (_, KeyCode::BackTab) => {
                // With the table open, Tab cycles the active table column
                // (x, then each curve column) instead of curve selection.
                if self.table_visible {
                    let n = self.table_visible_columns();
                    self.table_col = if matches!(key.code, KeyCode::Tab) {
                        (self.table_col + 1) % n
                    } else {
                        (self.table_col + n - 1) % n
                    };
                } else if !self.curves.is_empty() {
                    let len = self.curves.len();
                    let cur = self.selected.min(len - 1);
                    let target = if matches!(key.code, KeyCode::Tab) {
                        (cur + 1) % len
                    } else {
                        (cur + len - 1) % len
                    };
                    self.select_curve(target);
                }
                Action::Continue
            }
            // Curve reorder: Shift+J / Shift+K move the selected curve down
            // / up in the list (draw order, shading stack, palette slots).
            // Uppercase keeps the lowercase j/k free for future actions and
            // away from help-modal scrolling.
            (_, KeyCode::Char('J')) => {
                self.move_selected(true);
                Action::Continue
            }
            (_, KeyCode::Char('K')) => {
                self.move_selected(false);
                Action::Continue
            }
            // Duplicate the selected curve right after it (Shift+D), on a
            // fresh palette color — fast family iteration.
            (_, KeyCode::Char('D')) => {
                self.duplicate_selected();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('h')) => {
                self.help_visible = true;
                self.help_scroll = 0;
                Action::Continue
            }
            // Part D: collapse/expand the expressions sidebar.
            (KeyModifiers::NONE, KeyCode::Char('b'))
            | (KeyModifiers::CONTROL, KeyCode::Char('b')) => {
                self.sidebar_visible = !self.sidebar_visible;
                self.status_note = Some(if self.sidebar_visible {
                    "sidebar shown".to_string()
                } else {
                    "sidebar hidden (b shows)".to_string()
                });
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('l')) => {
                self.library_visible = true;
                self.library_query.clear();
                self.library_sel = 0;
                Action::Continue
            }
            // 3D surface rotation (Alt+arrows): yaw spins the surface in
            // the xy-plane, pitch tilts z toward/away from the viewer.
            // Ignored while the help modal is open (it owns the screen);
            // input mode and the library overlay already routed their
            // keys away before the main match.
            (KeyModifiers::ALT, KeyCode::Left) => {
                if !self.help_visible {
                    self.surface_yaw -= SURFACE_ROTATION_STEP;
                }
                Action::Continue
            }
            (KeyModifiers::ALT, KeyCode::Right) => {
                if !self.help_visible {
                    self.surface_yaw += SURFACE_ROTATION_STEP;
                }
                Action::Continue
            }
            (KeyModifiers::ALT, KeyCode::Up) => {
                if !self.help_visible {
                    self.surface_pitch = (self.surface_pitch + SURFACE_ROTATION_STEP)
                        .clamp(-SURFACE_PITCH_LIMIT, SURFACE_PITCH_LIMIT);
                }
                Action::Continue
            }
            (KeyModifiers::ALT, KeyCode::Down) => {
                if !self.help_visible {
                    self.surface_pitch = (self.surface_pitch - SURFACE_ROTATION_STEP)
                        .clamp(-SURFACE_PITCH_LIMIT, SURFACE_PITCH_LIMIT);
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('g')) => {
                self.viewport.reset();
                // Surface rotation returns to the classic iso view too.
                self.surface_yaw = 0.0;
                self.surface_pitch = 0.0;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('f')) => {
                self.zoom_to_fit();
                Action::Continue
            }
            // Residual overlay toggle — uppercase E, so the lowercase
            // `e` (edit curve) binding is unaffected.
            (_, KeyCode::Char('E')) => {
                self.show_residuals = !self.show_residuals;
                self.status_note = Some(if self.show_residuals {
                    "residuals on".to_string()
                } else {
                    "residuals off".to_string()
                });
                Action::Continue
            }
            // Axis-scale cycle (Linear -> SemiLogY -> LogLog) — uppercase
            // L, so the lowercase `l` (function library) binding is
            // unaffected.
            (_, KeyCode::Char('L')) => {
                self.cycle_axis_scale();
                Action::Continue
            }
            // M5: session save/load, CSV export, palette + aspect toggles.
            (KeyModifiers::NONE, KeyCode::Char('s')) => {
                self.save_session_default();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('o')) => {
                self.load_session_default();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('x')) => {
                self.export_csv_default();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('c')) => {
                self.cycle_palette();
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('=')) => {
                self.equal_aspect = !self.equal_aspect;
                self.status_note = Some(if self.equal_aspect {
                    "equal aspect on".to_string()
                } else {
                    "equal aspect off".to_string()
                });
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('m')) => {
                // Desmos' radians/degrees toggle for circular trig.
                self.angle_mode = match self.angle_mode {
                    parser::AngleMode::Radians => parser::AngleMode::Degrees,
                    parser::AngleMode::Degrees => parser::AngleMode::Radians,
                };
                parser::set_angle_mode(self.angle_mode);
                // Constant trig expressions (e.g. sin(90)) change value with
                // the angle mode — refresh every curve's cached constant.
                for c in &mut self.curves {
                    c.const_val = eval_constant(&c.kind);
                }
                self.status_note = Some(match self.angle_mode {
                    parser::AngleMode::Radians => "angles: radians".to_string(),
                    parser::AngleMode::Degrees => "angles: degrees".to_string(),
                });
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('t')) => {
                self.table_visible = !self.table_visible;
                self.table_offset = 0;
                Action::Continue
            }
            (_, KeyCode::Char('T')) => {
                self.show_tangent = !self.show_tangent;
                self.status_note = Some(
                    if self.show_tangent {
                        "tangent on (Shift+T)"
                    } else {
                        "tangent off"
                    }
                    .to_string(),
                );
                Action::Continue
            }
            // M4 slider parameters: [ / ] nudge the active parameter of the
            // selected curve, , / . switch to the previous/next one. With
            // the table overlay open, [ / ] resize the table's x step
            // instead (Desmos-style step control).
            (KeyModifiers::NONE, KeyCode::Char('[')) => {
                if self.table_visible {
                    self.adjust_table_step(false);
                } else {
                    let d = self.active_step();
                    self.nudge_param(-d);
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char(']')) => {
                if self.table_visible {
                    self.adjust_table_step(true);
                } else {
                    let d = self.active_step();
                    self.nudge_param(d);
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char(',')) => {
                self.cycle_param(false);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('.')) => {
                self.cycle_param(true);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('a')) => {
                self.toggle_animation();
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
            // NOTE: `=` is the M5 equal-aspect toggle (handled above);
            // zoom-in is `+` only.
            (KeyModifiers::NONE, KeyCode::Char('+')) => {
                self.viewport.zoom(1.0 / ZOOM_STEP);
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('-')) => {
                self.viewport.zoom(ZOOM_STEP);
                Action::Continue
            }
            // Part 3: open the `:` command prompt. Input/library/help/
            // command modes already returned above, so this binding only
            // fires from the plain view.
            (KeyModifiers::NONE, KeyCode::Char(':')) => {
                self.command_mode = true;
                self.command_buffer.clear();
                Action::Continue
            }
            // Part 7: with the value table open, 0 clears a custom table
            // step back to the auto grid step.
            (KeyModifiers::NONE, KeyCode::PageUp | KeyCode::PageDown) if self.table_visible => {
                let rows = i32::from(self.layout().plot_inner.height.saturating_sub(3));
                self.table_offset =
                    self.table_offset
                        .saturating_add(if key.code == KeyCode::PageUp {
                            -rows
                        } else {
                            rows
                        });
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char('0')) if self.table_visible => {
                self.table_offset = 0;
                self.table_step = None;
                self.status_note = Some("table step: auto".to_string());
                Action::Continue
            }
            _ => Action::Continue,
        }
    }

    /// Part 3: key handling while the `:` command prompt is open. The
    /// prompt is a single-line buffer: characters append, Backspace pops,
    /// Esc cancels, and Enter dispatches (see [`Self::run_command`]).
    fn handle_command_key(&mut self, key: KeyEvent) -> Action {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Esc) => {
                self.command_mode = false;
                self.command_buffer.clear();
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                self.command_buffer.pop();
            }
            (KeyModifiers::NONE, KeyCode::Char(c)) => {
                self.command_buffer.push(c);
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                let cmd = self.command_buffer.trim().to_string();
                self.command_mode = false;
                self.command_buffer.clear();
                self.run_command(&cmd);
            }
            _ => {}
        }
        Action::Continue
    }

    /// Part 3: dispatch one `:` command. Unknown commands and malformed
    /// arguments set a status note — nothing here panics.
    fn run_command(&mut self, cmd: &str) {
        let mut words = cmd.split_whitespace();
        let name = words.next().unwrap_or("");
        let args: Vec<&str> = words.collect();
        match name {
            // Bare Enter: nothing to do.
            "" => {}
            "scale" => match args.first().copied() {
                Some("linear") => self.set_axis_scale(AxisScale::Linear),
                Some("semilog") => self.set_axis_scale(AxisScale::SemiLogY),
                Some("loglog") => self.set_axis_scale(AxisScale::LogLog),
                _ => self.status_note = Some("usage: scale linear | semilog | loglog".to_string()),
            },
            "step" => match args.first().copied() {
                Some("auto") => {
                    self.table_step = None;
                    self.status_note = Some("table step: auto".to_string());
                }
                Some(v) => match v.parse::<f64>() {
                    Ok(val) if val.is_finite() && val > 0.0 => {
                        self.table_step = Some(val);
                        self.status_note = Some(format!("table step: {}", fmt_num(val)));
                    }
                    _ => self.status_note = Some("usage: step <num> | step auto".to_string()),
                },
                None => self.status_note = Some("usage: step <num> | step auto".to_string()),
            },
            "preset" => match args.first().copied() {
                Some(which) if matches!(which, "trig" | "unit" | "default") => {
                    // Presets frame a linear window; leaving a log scale
                    // stashes the current viewport first (mirrors
                    // [`Self::cycle_axis_scale`]).
                    if self.viewport.scale != AxisScale::Linear {
                        self.pre_log_viewport = Some(self.viewport.clone());
                    }
                    match which {
                        "trig" => {
                            self.viewport = Viewport {
                                x_min: -2.0 * std::f64::consts::PI,
                                x_max: 2.0 * std::f64::consts::PI,
                                y_min: -2.0,
                                y_max: 2.0,
                                scale: AxisScale::Linear,
                            }
                        }
                        "unit" => {
                            self.viewport = Viewport {
                                x_min: -2.0,
                                x_max: 2.0,
                                y_min: -2.0,
                                y_max: 2.0,
                                scale: AxisScale::Linear,
                            }
                        }
                        _ => self.viewport = Viewport::default(),
                    }
                    self.trace = None;
                    self.status_note = Some(format!("preset: {which} window"));
                }
                _ => self.status_note = Some("usage: preset trig | unit | default".to_string()),
            },
            "set" if args.len() == 2 => {
                let (pname, raw) = (args[0], args[1]);
                match command_param_name(pname) {
                    Some(name) => match raw.parse::<f64>() {
                        Ok(val) if val.is_finite() => {
                            if let Some(&(lo, hi, _)) = self.param_bounds.get(name) {
                                if !(lo..=hi).contains(&val) {
                                    self.status_note =
                                        Some(format!("{name} must be between {lo} and {hi}"));
                                    return;
                                }
                            }
                            self.set_param(name, val);
                            self.status_note = Some(format!("{name} = {val}"));
                        }
                        _ => {
                            self.status_note = Some("usage: set <param> <num> (finite)".to_string())
                        }
                    },
                    None => {
                        self.status_note =
                            Some("usage: set <param> <num> (single letter)".to_string())
                    }
                }
            }
            "set" => self.status_note = Some("usage: set <param> <num>".to_string()),
            "fit" => {
                let ok = self.zoom_to_fit();
                self.status_note = Some(if ok {
                    "fit view to data".to_string()
                } else {
                    "nothing to fit".to_string()
                });
            }
            "reset" => {
                self.viewport = Viewport::default();
                self.surface_yaw = 0.0;
                self.surface_pitch = 0.0;
                self.pre_log_viewport = None;
                self.trace = None;
                self.status_note = Some("view reset".to_string());
            }
            "clear-pins" => {
                let n = self.pinned_points.len();
                self.pinned_points.clear();
                self.status_note = Some(if n == 1 {
                    "1 pin cleared".to_string()
                } else {
                    format!("{n} pins cleared")
                });
            }
            "undo" => {
                self.status_note = Some(if self.undo() {
                    "undid".to_string()
                } else {
                    "nothing to undo".to_string()
                });
            }
            "redo" => {
                self.status_note = Some(if self.redo() {
                    "redid".to_string()
                } else {
                    "nothing to redo".to_string()
                });
            }
            other => {
                let _ = other;
                self.status_note = Some(format!("unknown command: {cmd}"));
            }
        }
    }

    /// Part 3: jump directly to a scale (the `:scale` command). Same
    /// conversions as [`Self::cycle_axis_scale`]: entering a log scale
    /// stashes the linear viewport and log10's the newly-logged axis
    /// bounds (exponent fallback `[-2.0, 2.0]` for non-positive spans);
    /// leaving log scales restores the stashed viewport.
    fn set_axis_scale(&mut self, target: AxisScale) {
        let cur = self.viewport.scale;
        if cur == target {
            self.status_note = Some(match target {
                AxisScale::Linear => "linear axes".to_string(),
                AxisScale::SemiLogY => "semi-log y axes".to_string(),
                AxisScale::LogLog => "log-log axes".to_string(),
            });
            return;
        }
        match (cur, target) {
            (AxisScale::Linear, t) => {
                self.pre_log_viewport = Some(self.viewport.clone());
                self.viewport.scale = t;
                if t == AxisScale::LogLog {
                    let (a, b) = log10_bounds(self.viewport.x_min, self.viewport.x_max);
                    self.viewport.x_min = a;
                    self.viewport.x_max = b;
                }
                let (a, b) = log10_bounds(self.viewport.y_min, self.viewport.y_max);
                self.viewport.y_min = a;
                self.viewport.y_max = b;
            }
            (AxisScale::SemiLogY, AxisScale::LogLog) => {
                self.viewport.scale = AxisScale::LogLog;
                let (a, b) = log10_bounds(self.viewport.x_min, self.viewport.x_max);
                self.viewport.x_min = a;
                self.viewport.x_max = b;
            }
            (AxisScale::LogLog, AxisScale::SemiLogY) => {
                self.viewport.scale = AxisScale::SemiLogY;
                self.viewport.x_min = 10.0f64.powf(self.viewport.x_min);
                self.viewport.x_max = 10.0f64.powf(self.viewport.x_max);
            }
            // Leaving a log scale: restore the viewport stashed on entry,
            // exactly like Shift+L's exit path.
            (_, AxisScale::Linear) => {
                if let Some(saved) = self.pre_log_viewport.take() {
                    self.viewport = saved;
                } else {
                    self.viewport.scale = AxisScale::Linear;
                }
            }
            // cur == target is handled by the early return above.
            _ => {}
        }
        self.trace = None;
    }

    /// Key handling while typing an expression. Text inserts at the caret;
    /// Left/Right move it, Up/Down recall committed history, Backspace and
    /// Delete are caret-aware (char-based, so pasted π/θ survive editing).
    /// Tab expands `sum`/`prod`/`int` keywords into Desmos-style slot
    /// templates and walks the slots.
    fn handle_input_key(&mut self, key: KeyEvent) -> Action {
        // Any non-Tab key that is not a buffer edit leaves template mode;
        // slot positions go stale the moment the skeleton changes around
        // them (edits refresh instead — see `refresh_template_slots`).
        if !matches!(
            key.code,
            KeyCode::Tab | KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete
        ) {
            self.clear_template();
        }
        match key.code {
            KeyCode::Esc => {
                self.exit_input();
                self.editing = None;
                self.clear_error();
            }
            KeyCode::Enter => {
                let input = self.input_buffer.trim().to_string();
                match self.editing {
                    Some(idx) => {
                        // Editing an existing curve: commit replaces it and
                        // leaves input mode; an empty commit cancels. A
                        // rejected commit KEEPS `editing` set, so typing a
                        // fix and pressing Enter again replaces the original
                        // curve instead of adding a duplicate (the old code
                        // took the index up front, leaving "x" + "x+2" as two
                        // curves after a corrected syntax error).
                        if input.is_empty() {
                            self.editing = None;
                            self.exit_input();
                        } else {
                            match self.replace_expression(idx, &input) {
                                Ok(()) => {
                                    self.editing = None;
                                    self.push_history(&input);
                                    self.exit_input();
                                }
                                Err(e) => self.last_error = Some(e),
                            }
                        }
                    }
                    None => {
                        if !input.is_empty() {
                            let before = self.curves.len();
                            match self.add_expression(&input) {
                                Ok(()) => {
                                    if self.curves.len() > before {
                                        self.select_curve(self.curves.len() - 1);
                                    }
                                    // Stay in input mode for rapid entry
                                    // (Desmos-style); buffer resets to fresh.
                                    self.push_history(&input);
                                    self.input_buffer.clear();
                                    self.input_caret = 0;
                                    self.clear_template();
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
                if self.input_caret > 0 {
                    let byte = self.byte_index(self.input_caret - 1);
                    self.input_buffer.remove(byte);
                    self.input_caret -= 1;
                    self.refresh_template_slots();
                    self.clear_error();
                }
            }
            KeyCode::Delete => {
                let n = self.input_buffer.chars().count();
                if self.input_caret < n {
                    let byte = self.byte_index(self.input_caret);
                    self.input_buffer.remove(byte);
                    self.refresh_template_slots();
                    self.clear_error();
                }
            }
            KeyCode::Left => self.input_caret = self.input_caret.saturating_sub(1),
            KeyCode::Right => {
                let n = self.input_buffer.chars().count();
                self.input_caret = (self.input_caret + 1).min(n);
            }
            KeyCode::Home => self.input_caret = 0,
            KeyCode::End => self.input_caret = self.input_buffer.chars().count(),
            KeyCode::Tab => {
                if self.template_slots.is_empty() {
                    // Not in a template: try to expand the keyword under
                    // the caret (sum/prod/int → slot skeleton).
                    self.expand_template();
                } else if self.template_slot + 1 < self.template_slots.len() {
                    // Advance to the next slot.
                    self.template_slot += 1;
                    self.input_caret = self.template_slots[self.template_slot];
                } else {
                    // Past the last slot: end template mode.
                    self.clear_template();
                }
            }
            KeyCode::Up => self.recall_history(true),
            KeyCode::Down => self.recall_history(false),
            KeyCode::Char(c) => {
                let byte = self.byte_index(self.input_caret);
                self.input_buffer.insert(byte, c);
                self.input_caret += 1;
                self.refresh_template_slots();
                self.clear_error();
            }
            _ => {}
        }
        Action::Continue
    }

    /// Leave input mode, clearing the buffer and caret.
    fn exit_input(&mut self) {
        self.input_mode = false;
        self.input_buffer.clear();
        self.input_caret = 0;
        self.clear_template();
    }

    /// Clear the displayed parse error and its highlight position (Part E).
    fn clear_error(&mut self) {
        self.last_error = None;
        self.last_error_pos = None;
    }

    /// Byte offset of the `char_idx`-th char (clamped to the string end).
    fn byte_index(&self, char_idx: usize) -> usize {
        self.input_buffer
            .char_indices()
            .nth(char_idx)
            .map(|(i, _)| i)
            .unwrap_or(self.input_buffer.len())
    }

    /// Char index of a byte offset (clamped to the string end).
    fn char_index(&self, byte: usize) -> usize {
        self.input_buffer[..byte.min(self.input_buffer.len())]
            .chars()
            .count()
    }

    /// Leave template mode (buffer stays as typed — a half-filled template
    /// is still valid math).
    fn clear_template(&mut self) {
        self.template_kind = None;
        self.template_slots.clear();
        self.template_slot = 0;
    }

    /// Desmos-style template expansion: when the caret sits right after the
    /// words `sum`, `prod`, `int`, or `integral`, Tab replaces the word with
    /// a slot skeleton and parks the caret in the first slot; further Tab
    /// presses walk the slots. Slot positions are structural anchors (see
    /// [`Self::refresh_template_slots`]), so typing into a slot never
    /// strands the navigation. The committed text stays valid math —
    /// `sum(k=1..4, k^2)` — so even a half-filled template plots.
    fn expand_template(&mut self) {
        let chars: Vec<char> = self.input_buffer.chars().collect();
        let caret = self.input_caret.min(chars.len());
        let mut start = caret;
        while start > 0 && chars[start - 1].is_alphanumeric() {
            start -= 1;
        }
        let word: String = chars[start..caret].iter().collect();
        let (template, kind): (&str, &str) = match word.as_str() {
            "sum" => ("sum(k=.., )", "sum"),
            "prod" => ("prod(k=.., )", "prod"),
            "int" | "integral" => ("int(, x, , )", "int"),
            _ => return,
        };
        let byte_start = self.byte_index(start);
        let byte_caret = self.byte_index(caret);
        self.input_buffer
            .replace_range(byte_start..byte_caret, template);
        self.template_kind = Some(kind.to_string());
        self.refresh_template_slots();
        if let Some(&first) = self.template_slots.first() {
            self.input_caret = first;
            self.template_slot = 0;
        }
        self.clear_error();
    }

    /// Recompute the template's slot positions after a buffer edit, so Tab
    /// keeps walking the slots even after the user typed into them. The
    /// anchors are template text the user does not type over — `=` and `..`
    /// for sums/products, `, x, ` for integrals. Typed expressions contain
    /// no spaces, so those anchors cannot collide with user input; if an
    /// anchor is gone (the skeleton was deleted), template mode ends and
    /// Tab simply tries to re-expand.
    fn refresh_template_slots(&mut self) {
        let kind = match self.template_kind.clone() {
            Some(k) => k,
            None => return, // no template active — nothing to refresh
        };
        let head = format!("{kind}(");
        let chars: Vec<char> = self.input_buffer.chars().collect();
        let base = match self.input_buffer.find(&head) {
            Some(byte) => self.char_index(byte) + head.chars().count(),
            None => {
                self.clear_template();
                return;
            }
        };
        let slots: Vec<usize> = match kind.as_str() {
            "sum" | "prod" => {
                // sum(k=.., ): lower after '=', upper after '..', body
                // before the closing ')'.
                let eq = (base..chars.len()).find(|&i| chars[i] == '=');
                let dots = eq.and_then(|e| {
                    (e + 1..chars.len().saturating_sub(1))
                        .find(|&i| chars[i] == '.' && chars[i + 1] == '.')
                });
                let close = chars.iter().rposition(|&c| c == ')');
                match (eq, dots, close) {
                    (Some(eq), Some(d), Some(c)) if c > d + 2 => vec![eq + 1, d + 2, c],
                    _ => {
                        self.clear_template();
                        return;
                    }
                }
            }
            "int" => {
                // int(, x, , ): integrand after "int(", lower after the
                // ", x, " anchor, upper before the closing ')'.
                let anchor: Vec<char> = ", x, ".chars().collect();
                let a = (base..chars.len()).find(|&i| {
                    i + anchor.len() <= chars.len() && chars[i..i + anchor.len()] == anchor[..]
                });
                let close = chars.iter().rposition(|&c| c == ')');
                match (a, close) {
                    (Some(a), Some(c)) if c > a + anchor.len() => {
                        vec![base, a + anchor.len(), c]
                    }
                    _ => {
                        self.clear_template();
                        return;
                    }
                }
            }
            _ => {
                self.clear_template();
                return;
            }
        };
        self.template_slots = slots;
    }

    /// Remember a committed expression (dedup consecutive, cap at 100).
    fn push_history(&mut self, input: &str) {
        self.history_idx = None;
        if self.input_history.last().map(String::as_str) == Some(input) {
            return;
        }
        self.input_history.push(input.to_string());
        if self.input_history.len() > 100 {
            self.input_history.remove(0);
        }
    }

    /// Up/Down history recall. `older`: true steps back in time, false
    /// steps forward (past the newest entry returns to the fresh buffer).
    /// Recall replaces the buffer and puts the caret at the end.
    fn recall_history(&mut self, older: bool) {
        if self.input_history.is_empty() {
            return;
        }
        let last = self.input_history.len() - 1;
        let idx = match self.history_idx {
            None if older => last,
            None => return, // Down from a fresh entry: nothing below it
            Some(i) if older => i.saturating_sub(1),
            Some(i) if i < last => i + 1,
            Some(_) => {
                self.history_idx = None;
                self.input_buffer.clear();
                self.input_caret = 0;
                self.clear_template();
                self.clear_error();
                return;
            }
        };
        self.history_idx = Some(idx);
        self.input_buffer = self.input_history[idx].clone();
        self.input_caret = self.input_buffer.chars().count();
        self.clear_template();
        self.clear_error();
    }

    /// Mouse handling (0-based cell coordinates): hover traces the nearest
    /// visible curve; left-drag on the plot pans (content follows the
    /// cursor); a left press that never moved selects the curve under the
    /// cursor; sidebar clicks select rows or start adding; scroll zooms.
    pub fn handle_mouse(&mut self, m: MouseEvent) -> Action {
        if self.route_panel_mouse(m) {
            return Action::Continue;
        }
        match m.kind {
            MouseEventKind::ScrollUp => {
                self.scroll_zoom(1.0 / ZOOM_STEP, m.column, m.row);
                Action::Continue
            }
            MouseEventKind::ScrollDown => {
                self.scroll_zoom(ZOOM_STEP, m.column, m.row);
                Action::Continue
            }
            MouseEventKind::Moved => {
                // Hover trace pauses during a drag (the viewport is moving).
                if self.drag.is_none() {
                    self.update_trace(m.column, m.row);
                }
                Action::Continue
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // Divider drag first: the sidebar's right border (and the
                // plot's left border) resize the panel split.
                let layout = self.layout();
                let divider_x = layout.plot.x;
                if layout.sidebar.width > 0
                    && m.column >= divider_x.saturating_sub(1)
                    && m.column <= divider_x
                {
                    self.divider_drag = true;
                    self.drag = None;
                    return Action::Continue;
                }
                match self.sidebar_hit(m.column, m.row) {
                    Some(SidebarHit::Parameter(i, param, track)) => {
                        self.start_slider(i, param, m.column, track);
                    }
                    Some(SidebarHit::Curve(i)) => {
                        // Desmos-style: clicking the already-selected row
                        // opens it for editing.
                        if self.selected == i && self.def_sel.is_none() && !self.input_mode {
                            self.edit_curve(i);
                        } else {
                            self.select_curve(i);
                        }
                        self.drag = None;
                    }
                    Some(SidebarHit::Swatch(i)) => {
                        self.push_undo();
                        self.curves[i].visible = !self.curves[i].visible;
                        self.drag = None;
                    }
                    Some(SidebarHit::Add) => {
                        self.begin_add();
                        self.drag = None;
                    }
                    Some(SidebarHit::Def(d)) => {
                        self.animation = None;
                        self.def_sel = Some(d);
                        self.drag = None;
                    }
                    None if layout.sidebar.contains((m.column, m.row).into()) => self.drag = None,
                    None => {
                        self.drag = Some(Drag {
                            last_col: m.column,
                            last_row: m.row,
                            moved: false,
                        });
                        self.update_trace(m.column, m.row);
                    }
                }
                Action::Continue
            }
            MouseEventKind::Down(_) => {
                self.drag = None;
                Action::Continue
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                // Divider drag: the sidebar follows the cursor column.
                if self.divider_drag {
                    let body = body_rect(self.last_area);
                    let max_sw = body.width.saturating_sub(20).max(MIN_SIDEBAR);
                    self.sidebar_w =
                        Some(m.column.saturating_sub(body.x).clamp(MIN_SIDEBAR, max_sw));
                    return Action::Continue;
                }
                let inner = self.plot_inner();
                if let (Some(drag), Some(inner)) = (self.drag.as_mut(), inner) {
                    let dcol = i64::from(m.column) - i64::from(drag.last_col);
                    let drow = i64::from(m.row) - i64::from(drag.last_row);
                    if dcol != 0 || drow != 0 {
                        drag.moved = true;
                        // Content follows the cursor: dragging right moves
                        // the viewport left, dragging down moves it up.
                        self.viewport.pan(
                            -(dcol as f64 / f64::from(inner.width)),
                            drow as f64 / f64::from(inner.height),
                        );
                        drag.last_col = m.column;
                        drag.last_row = m.row;
                        // The world under the trace moved with the viewport.
                        self.trace = None;
                    }
                }
                Action::Continue
            }
            MouseEventKind::Drag(_) => Action::Continue,
            MouseEventKind::Up(MouseButton::Left) => {
                self.divider_drag = false;
                // A press that never moved was a click: select the curve
                // the trace snapped to (Desmos-style click-to-select).
                let was_click = self.drag.as_ref().map(|d| !d.moved).unwrap_or(false);
                self.drag = None;
                if was_click {
                    if let Some((i, x, y)) = self.trace {
                        self.select_curve(i);
                        // Click a snapped key point to pin its coordinate
                        // callout (Desmos-style click-to-pin); clicking the
                        // same point again unpins it.
                        if self.trace_is_key {
                            if let Some(pos) = self.pinned_points.iter().position(|&(_, px, py)| {
                                (px - x).abs() < 1e-4 && (py - y).abs() < 1e-4
                            }) {
                                self.pinned_points.remove(pos);
                            } else {
                                self.pinned_points.push((i, x, y));
                            }
                        }
                    }
                }
                Action::Continue
            }
            MouseEventKind::Up(_) => {
                self.divider_drag = false;
                self.drag = None;
                Action::Continue
            }
            _ => Action::Continue,
        }
    }

    /// What a click inside the sidebar landed on, mirroring the windowed
    /// list windowing in [`render_sidebar`] (both share
    /// [`sidebar_window`]). `None` outside the panel. Definition rows
    /// focus (`SidebarHit::Def`) for the `d`/`e` actions; the placeholder
    /// row stays inert. Only the first line of a curve has a visibility
    /// swatch. Parameter lines have independent hit targets.
    fn sidebar_hit(&self, col: u16, row: u16) -> Option<SidebarHit> {
        let area = self.layout().sidebar;
        if col < area.x || col >= area.x + area.width || row < area.y || row >= area.y + area.height
        {
            return None;
        }
        // The sidebar block is bordered: one cell of border on each side.
        let inner = Rect::new(
            area.x + 1,
            area.y + 1,
            area.width.saturating_sub(2),
            area.height.saturating_sub(2),
        );
        // Border rows/cols are not interactive; checking the inner bounds
        // also guards the subtraction below against underflow.
        if !inner.contains((col, row).into()) {
            return None;
        }
        let r = usize::from(row - inner.y);
        let list_h = inner.height.saturating_sub(1) as usize;
        let (rows, start) = sidebar_window(self, list_h);
        let mut line = 0usize;
        for row in rows.iter().skip(start) {
            let h = row.lines.len().max(1);
            if r < list_h && r < line + h {
                if row.curve == usize::MAX {
                    // Definition rows focus (j/k parity); the placeholder
                    // row stays inert.
                    return row.def_idx.map(SidebarHit::Def);
                }
                let li = r - line;
                if let Some(param) = li.checked_sub(h - row.tracks.len()) {
                    let first = self.curves[row.curve].params.len() - row.tracks.len();
                    return Some(SidebarHit::Parameter(
                        row.curve,
                        first + param,
                        row.tracks[param],
                    ));
                }
                // Swatch column: the dot/marker one cell past the indent,
                // on the curve's first row only.
                let on_swatch = col == inner.x + 1 && r == line;
                return Some(if on_swatch {
                    SidebarHit::Swatch(row.curve)
                } else {
                    SidebarHit::Curve(row.curve)
                });
            }
            line += h;
            if line >= list_h {
                break;
            }
        }
        (r == line.min(list_h)).then_some(SidebarHit::Add)
    }

    /// M5: begin adding a new expression (the `i` key and the sidebar's
    /// add affordance).
    fn begin_add(&mut self) {
        self.input_mode = true;
        self.input_buffer.clear();
        self.input_caret = 0;
        self.history_idx = None;
        self.clear_template();
        self.clear_error();
    }

    /// M6: library entries matching the query (category or expression
    /// substring, case-insensitive); an empty query shows everything.
    fn library_matches(&self) -> Vec<(&'static str, &'static str)> {
        let q = self.library_query.to_lowercase();
        LIBRARY
            .iter()
            .copied()
            .filter(|(cat, expr)| {
                cat.to_lowercase().contains(&q) || expr.to_lowercase().contains(&q)
            })
            .collect()
    }

    /// M6 library overlay keys: type to filter, arrows move the selection,
    /// Enter loads the highlighted example into the input bar (editable —
    /// the user still commits with Enter), Esc closes.
    fn handle_library_key(&mut self, key: KeyEvent) -> Action {
        match (key.modifiers, key.code) {
            (KeyModifiers::NONE, KeyCode::Esc) => {
                self.library_visible = false;
                self.library_query.clear();
                self.library_sel = 0;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Char(c))
                if !key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.library_query.push(c);
                self.library_sel = 0;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Backspace) => {
                self.library_query.pop();
                self.library_sel = 0;
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Up) => {
                let n = self.library_matches().len();
                if n > 0 {
                    self.library_sel = (self.library_sel + n - 1) % n;
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Down) => {
                let n = self.library_matches().len();
                if n > 0 {
                    self.library_sel = (self.library_sel + 1) % n;
                }
                Action::Continue
            }
            (KeyModifiers::NONE, KeyCode::Enter) => {
                if let Some((_, expr)) = self.library_matches().get(self.library_sel) {
                    self.begin_add();
                    self.input_buffer = (*expr).to_string();
                    self.input_caret = self.input_buffer.chars().count();
                    self.library_visible = false;
                    self.library_query.clear();
                    self.library_sel = 0;
                }
                Action::Continue
            }
            _ => Action::Continue,
        }
    }

    /// Open a curve for editing: the `e` key and a second click on its
    /// sidebar row both land here (Desmos-style direct editing).
    fn edit_curve(&mut self, idx: usize) {
        self.editing = Some(idx);
        self.input_mode = true;
        self.input_buffer = self.curves[idx].input.clone();
        self.input_caret = self.input_buffer.chars().count();
        self.history_idx = None;
        self.clear_template();
        self.clear_error();
    }

    /// M5: keep the y span proportional to the x span so one world unit is
    /// the same size on both axes (the `=` toggle).
    /// Part 5: rescale the y span so one world unit looks square in the
    /// given plot region (equal-aspect mode). Public for the batch export
    /// path in `main`, which mirrors the interactive render order.
    pub fn enforce_aspect(&mut self, inner: Rect) {
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let cy = (self.viewport.y_min + self.viewport.y_max) / 2.0;
        // Terminal cells are ~2x taller than wide, so the y span must be
        // twice the naive ratio for one world unit to look square.
        let half =
            self.viewport.x_span() * (f64::from(inner.height) * 2.0) / f64::from(inner.width) / 2.0;
        let (y_min, y_max) = (cy - half, cy + half);
        // An extreme x span can overflow the derived y bounds; keep the
        // current view rather than poison it (see `Viewport::bounds_sane`).
        if Viewport::bounds_sane(self.viewport.x_min, self.viewport.x_max, y_min, y_max) {
            self.viewport.y_min = y_min;
            self.viewport.y_max = y_max;
        }
    }

    /// M5: save the session to [`default_session_path`], noting the result.
    fn save_session_default(&mut self) {
        let path = default_session_path();
        match save_session(self, &path) {
            Ok(()) => self.status_note = Some(format!("saved → {}", path.display())),
            Err(e) => self.status_note = Some(format!("save failed: {e}")),
        }
    }

    /// M5: load the session from [`default_session_path`], noting the result.
    fn load_session_default(&mut self) {
        let path = default_session_path();
        match load_session(self, &path) {
            Ok(()) => self.status_note = Some(format!("loaded ← {}", path.display())),
            Err(e) => self.status_note = Some(format!("load failed: {e}")),
        }
    }

    /// M5: export the most recent visible data list as `graphrat.csv`.
    fn export_csv_default(&mut self) {
        let path = std::path::Path::new("graphrat.csv");
        match export_csv(self, path) {
            Ok(n) => self.status_note = Some(format!("exported {n} points → graphrat.csv")),
            Err(e) => self.status_note = Some(format!("export failed: {e}")),
        }
    }

    /// Stretch: export the current view as `graphrat.png`.
    fn export_png_default(&mut self) {
        let path = std::path::Path::new("graphrat.png");
        match export_png(self, path) {
            Ok((w, h)) => self.status_note = Some(format!("exported {w}×{h} → graphrat.png")),
            Err(e) => self.status_note = Some(format!("export failed: {e}")),
        }
    }

    /// Stretch: export the current view as `graphrat.svg`.
    fn export_svg_default(&mut self) {
        let path = std::path::Path::new("graphrat.svg");
        match export_svg(self, path) {
            Ok(n) => self.status_note = Some(format!("exported {n} bytes → graphrat.svg")),
            Err(e) => self.status_note = Some(format!("export failed: {e}")),
        }
    }

    /// M5: cycle the curve palette (Mocha accents ↔ colorblind-safe),
    /// recoloring every curve.
    pub fn cycle_palette(&mut self) {
        self.palette_idx = (self.palette_idx + 1) % PALETTE_COUNT;
        let pal = palette(self.palette_idx);
        for (i, c) in self.curves.iter_mut().enumerate() {
            c.color = pal[i % pal.len()];
        }
        self.status_note = Some(if self.palette_idx == 0 {
            "palette: Mocha accents".to_string()
        } else {
            "palette: colorblind-safe".to_string()
        });
    }

    /// Plot-area inner rect derived from the last rendered frame, or `None`
    /// if the terminal is too small.
    fn plot_inner(&self) -> Option<Rect> {
        let inner = self.layout().plot_inner;
        (inner.width >= 2 && inner.height >= 2).then_some(inner)
    }

    /// Scroll-wheel zoom: anchored at the cursor when it is over the plot
    /// area (Desmos-style), centered otherwise.
    fn scroll_zoom(&mut self, factor: f64, col: u16, row: u16) {
        match self.plot_inner() {
            Some(inner)
                if col >= inner.x
                    && col < inner.x + inner.width
                    && row >= inner.y
                    && row < inner.y + inner.height =>
            {
                let (wx, wy) = self.viewport.cell_to_world(inner, col, row);
                self.viewport.zoom_at(factor, wx, wy);
            }
            _ => self.viewport.zoom(factor),
        }
    }

    /// The UI layout for the last rendered area, applying the user's
    /// sidebar-width override (divider drag) when set.
    pub fn layout(&self) -> UiLayout {
        let mut lay = match self.sidebar_w {
            Some(w) => compute_layout_with(self.last_area, w),
            None => compute_layout(self.last_area),
        };
        if !self.sidebar_visible {
            // Part D: collapsed sidebar — the plot spans the full body
            // width and the sidebar rect collapses to zero width.
            let body = body_rect(self.last_area);
            lay.sidebar = Rect::new(body.x, body.y, 0, body.height);
            lay.plot = Rect::new(body.x, body.y, body.width, body.height);
            lay.plot_inner = Rect::new(
                body.x.saturating_add(1),
                body.y.saturating_add(1),
                body.width.saturating_sub(2),
                body.height.saturating_sub(2),
            );
        }
        lay
    }

    /// Snap the trace to the visible curve nearest the cursor, Desmos-style:
    /// key points (roots, extrema, pairwise intersections) of explicit
    /// curves within 1.5 cells snap first and exactly; otherwise explicit
    /// curves trace by vertical distance and point/parametric curves by
    /// cell distance (within ~2 cells); clear it when nothing is close.
    /// Polar and parametric curves trace their nearest sampled point.
    fn update_trace(&mut self, col: u16, row: u16) {
        let Some(inner) = self.plot_inner() else {
            return;
        };
        if col < inner.x
            || col >= inner.x + inner.width
            || row < inner.y
            || row >= inner.y + inner.height
        {
            // Outside the plot: keep the last trace point, but the cursor
            // readout belongs to the plot area only — hide it.
            self.cursor_cell = None;
            return;
        }
        self.cursor_cell = Some((col, row));
        let cx = f64::from(col - inner.x);
        let cy = f64::from(row - inner.y);

        // Key-point snapping (highest priority): a root, extremum, or
        // intersection within 1.5 cells snaps the trace to the exact point.
        let mut key: Option<(usize, f64, f64, f64)> = None; // (idx, d, x, y)
        for (i, x, y) in self.key_points() {
            let dx = f64::from(self.viewport.world_to_cell_x(inner, x)) - cx;
            let dy = f64::from(self.viewport.world_to_cell_y(inner, y)) - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= 1.5 && key.is_none_or(|(_, bd, _, _)| d < bd) {
                key = Some((i, d, x, y));
            }
        }
        if let Some((i, _, x, y)) = key {
            self.trace = Some((i, x, y));
            self.trace_is_key = true;
            return;
        }

        let (wx, wy) = self
            .viewport
            .cell_to_world(inner, col - inner.x, row - inner.y);
        let mut best: Option<(usize, f64, (f64, f64))> = None;
        for (i, c) in self.curves.iter().enumerate() {
            if !c.visible {
                continue;
            }
            // Bare constant VALUES are not functions on the graph —
            // nothing to trace. Declared forms (`y = 3`) are functions
            // and trace like any other curve.
            if c.is_bare_value() {
                continue;
            }
            match &c.kind {
                parser::Parsed::Explicit(expr) => {
                    let y = parser::eval(expr, wx);
                    if !y.is_finite() {
                        continue;
                    }
                    let d = (y - wy).abs() * f64::from(inner.height) / self.viewport.y_span();
                    if best.is_none_or(|(_, bd, _)| d < bd) {
                        best = Some((i, d, (wx, y)));
                    }
                }
                parser::Parsed::Point(..) => {
                    let Some((ax, ay)) = c.as_point() else {
                        continue;
                    };
                    let pc = self.viewport.world_to_cell_x(inner, ax);
                    let pr = self.viewport.world_to_cell_y(inner, ay);
                    let dx = f64::from(pc) - f64::from(col - inner.x);
                    let dy = f64::from(pr) - f64::from(row - inner.y);
                    let d = (dx * dx + dy * dy).sqrt();
                    if best.is_none_or(|(_, bd, _)| d < bd) {
                        best = Some((i, d, (ax, ay)));
                    }
                }
                parser::Parsed::PointList(pts) => {
                    // Static scatter: trace the nearest plotted point.
                    for (px, py) in pts {
                        let (ax, ay) = (parser::eval(px, 0.0), parser::eval(py, 0.0));
                        if !(ax.is_finite() && ay.is_finite()) {
                            continue;
                        }
                        let pc = self.viewport.world_to_cell_x(inner, ax);
                        let pr = self.viewport.world_to_cell_y(inner, ay);
                        let dx = f64::from(pc) - f64::from(col - inner.x);
                        let dy = f64::from(pr) - f64::from(row - inner.y);
                        let d = (dx * dx + dy * dy).sqrt();
                        if best.is_none_or(|(_, bd, _)| d < bd) {
                            best = Some((i, d, (ax, ay)));
                        }
                    }
                }
                parser::Parsed::Polar(expr) => {
                    if let Some((d, point)) = self.trace_param_series(inner, cx, cy, None, |th| {
                        let r = parser::eval_var(expr, "theta", th);
                        (r * th.cos(), r * th.sin())
                    }) {
                        if best.is_none_or(|(_, bd, _)| d < bd) {
                            best = Some((i, d, point));
                        }
                    }
                }
                parser::Parsed::Parametric(xe, ye) => {
                    if let Some((d, point)) = self.trace_param_series(inner, cx, cy, None, |t| {
                        (parser::eval_var(xe, "t", t), parser::eval_var(ye, "t", t))
                    }) {
                        if best.is_none_or(|(_, bd, _)| d < bd) {
                            best = Some((i, d, point));
                        }
                    }
                }
                parser::Parsed::Implicit(..)
                | parser::Parsed::Inequality(..)
                | parser::Parsed::List(..)
                | parser::Parsed::Regression(..)
                | parser::Parsed::Surface(..) => {}
                parser::Parsed::Constrained(inner_kind, restriction) => {
                    match inner_kind.as_ref() {
                        // Trace the inner explicit part, skipping points the
                        // restriction excludes.
                        parser::Parsed::Explicit(expr) => {
                            let y = parser::eval(expr, wx);
                            if !y.is_finite() || !restriction.holds(wx, y) {
                                continue;
                            }
                            let d =
                                (y - wy).abs() * f64::from(inner.height) / self.viewport.y_span();
                            if best.is_none_or(|(_, bd, _)| d < bd) {
                                best = Some((i, d, (wx, y)));
                            }
                        }
                        parser::Parsed::Polar(expr) => {
                            if let Some((d, point)) =
                                self.trace_param_series(inner, cx, cy, None, |th| {
                                    let r = parser::eval_var(expr, "theta", th);
                                    let (x, y) = (r * th.cos(), r * th.sin());
                                    if restriction.holds(x, y) {
                                        (x, y)
                                    } else {
                                        (f64::NAN, f64::NAN)
                                    }
                                })
                            {
                                if best.is_none_or(|(_, bd, _)| d < bd) {
                                    best = Some((i, d, point));
                                }
                            }
                        }
                        parser::Parsed::Parametric(xe, ye) => {
                            if let Some((d, point)) =
                                self.trace_param_series(inner, cx, cy, None, |t| {
                                    let (x, y) = (
                                        parser::eval_var(xe, "t", t),
                                        parser::eval_var(ye, "t", t),
                                    );
                                    if restriction.holds(x, y) {
                                        (x, y)
                                    } else {
                                        (f64::NAN, f64::NAN)
                                    }
                                })
                            {
                                if best.is_none_or(|(_, bd, _)| d < bd) {
                                    best = Some((i, d, point));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                parser::Parsed::Domain(inner_kind, lo, hi) => match inner_kind.as_ref() {
                    parser::Parsed::Polar(expr) => {
                        if let Some((d, point)) =
                            self.trace_param_series(inner, cx, cy, Some((*lo, *hi)), |th| {
                                let r = parser::eval_var(expr, "theta", th);
                                (r * th.cos(), r * th.sin())
                            })
                        {
                            if best.is_none_or(|(_, bd, _)| d < bd) {
                                best = Some((i, d, point));
                            }
                        }
                    }
                    parser::Parsed::Parametric(xe, ye) => {
                        if let Some((d, point)) =
                            self.trace_param_series(inner, cx, cy, Some((*lo, *hi)), |t| {
                                (parser::eval_var(xe, "t", t), parser::eval_var(ye, "t", t))
                            })
                        {
                            if best.is_none_or(|(_, bd, _)| d < bd) {
                                best = Some((i, d, point));
                            }
                        }
                    }
                    _ => {}
                },
            }
        }
        match best {
            Some((i, d, point)) if d <= 2.0 => {
                self.trace = Some((i, point.0, point.1));
                self.trace_is_key = false;
            }
            _ => {
                self.trace = None;
                self.trace_is_key = false;
            }
        }
    }

    /// Desmos-style key points of the visible explicit curves in the
    /// viewport: roots, local extrema, and pairwise intersections, as
    /// `(curve index, x, y)`. Mirrors `draw_analysis_markers` — same
    /// curve filter (visible, non-constant, explicit) and caps
    /// (`MAX_CURVES`, `MAX_MARKS`).
    /// True while an interactive operation justifies coarse display
    /// precision: an active plot drag, a running slider animation, or
    /// recent input (the `input_hot` counter, refreshed on every
    /// key/mouse/resize event). Covers keyboard pans and hover frames,
    /// which carry no `drag`, so `int(...)`-heavy plots stay fluid.
    pub fn interactive_precision(&self) -> bool {
        self.drag.is_some() || self.animation.is_some() || self.input_hot > 0
    }

    fn key_points(&mut self) -> Vec<(usize, f64, f64)> {
        // Fingerprint cache: the scan depends only on the visible explicit
        // curves, slider params, user definitions, angle mode, and viewport
        // — the same ingredients as `plot_cache_key`, minus theme/layout.
        // Hovering keeps all of those fixed, so repeated mouse moves reuse
        // the last scan; any pan or edit misses and rescans.
        let fp = self.key_points_fingerprint();
        if let Some((cached_fp, pts)) = &self.key_pts_cache {
            if *cached_fp == fp {
                return pts.clone();
            }
        }
        // Interactive-precision guard: root/extremum/intersection scanning
        // evaluates the expression hundreds of times per call, and with
        // `int(...)` terms each sample costs a full Simpson solve. Use the
        // coarse (display-accurate) integration path for the scan and
        // restore the previous flag, so this nests safely inside
        // `plot_curves`' own guard (which may have it set or clear).
        let prev_fast = parser::fast_eval();
        parser::set_fast_eval(true);
        let pts = self.key_points_scan();
        parser::set_fast_eval(prev_fast);
        self.key_pts_cache = Some((fp, pts.clone()));
        pts
    }

    /// Part 4: compact key-point readout — the selected curve's roots,
    /// extrema, and intersections (up to 4) as `(x, y)` pairs. `None` when
    /// the selection has none (no curves, or nothing detectable in view).
    fn format_key_points_summary(&mut self) -> Option<String> {
        if self.curves.is_empty() {
            return None;
        }
        let sel = self.selected;
        let pts: Vec<String> = self
            .key_points()
            .into_iter()
            .filter(|(i, _, _)| *i == sel)
            .take(4)
            .map(|(_, x, y)| format!("({}, {})", fmt_num(x), fmt_num(y)))
            .collect();
        if pts.is_empty() {
            return None;
        }
        Some(format!("roots/ext/int: {}", pts.join(" ")))
    }

    /// Stable fingerprint of everything [`App::key_points`] depends on.
    fn key_points_fingerprint(&self) -> String {
        let vp = &self.viewport;
        let deg = self.angle_mode == parser::AngleMode::Degrees;
        let mut fp = format!(
            "{deg}|{:#x}|{:#x}|{:#x}|{:#x}|",
            vp.x_min.to_bits(),
            vp.x_max.to_bits(),
            vp.y_min.to_bits(),
            vp.y_max.to_bits()
        );
        for c in &self.curves {
            fp.push_str(&format!(
                "{}|{}|{}|",
                c.visible,
                c.const_val.is_some(),
                c.input
            ));
        }
        let mut params: Vec<(&str, u64)> = self
            .params
            .iter()
            .map(|(k, v)| (k.as_str(), v.to_bits()))
            .collect();
        params.sort_unstable();
        for (k, b) in params {
            fp.push_str(&format!("{k}:{b},"));
        }
        for (k, v) in &self.user_vars {
            fp.push_str(&format!("{k}={v},"));
        }
        for (k, pf) in &self.user_funcs {
            fp.push_str(&format!("{k}:{}{}|", pf.0, pf.1));
        }
        fp
    }

    fn key_points_scan(&self) -> Vec<(usize, f64, f64)> {
        const MAX_CURVES: usize = 8;
        const MAX_MARKS: usize = 8;
        let explicit: Vec<(usize, &parser::Expr)> = self
            .curves
            .iter()
            .enumerate()
            .filter(|(_, c)| c.visible && !c.is_bare_value())
            .filter_map(|(i, c)| match &c.kind {
                parser::Parsed::Explicit(e) => Some((i, e)),
                _ => None,
            })
            .collect();
        if explicit.is_empty() || explicit.len() > MAX_CURVES {
            return Vec::new();
        }
        let vp = &self.viewport;
        let mut pts: Vec<(usize, f64, f64)> = Vec::new();
        for (i, expr) in &explicit {
            let expr = *expr;
            for x in find_roots(|x| parser::eval(expr, x), vp.x_min, vp.x_max, MAX_MARKS) {
                if vp.on_screen(x, 0.0) {
                    pts.push((*i, x, 0.0));
                }
            }
            for (x, y, _is_max) in
                find_extrema(|x| parser::eval(expr, x), vp.x_min, vp.x_max, MAX_MARKS)
            {
                if vp.on_screen(x, y) {
                    pts.push((*i, x, y));
                }
            }
        }
        // Pairwise intersections: the marker (and the snapped trace) belongs
        // to the first curve of the pair, matching the marker color.
        for (a, (i, ea)) in explicit.iter().enumerate() {
            for (_, eb) in &explicit[a + 1..] {
                let ea = *ea;
                let eb = *eb;
                let xs = find_intersections(
                    |x| parser::eval(ea, x),
                    |x| parser::eval(eb, x),
                    vp.x_min,
                    vp.x_max,
                    MAX_MARKS,
                );
                for x in xs {
                    let y = parser::eval(ea, x);
                    if vp.on_screen(x, y) {
                        pts.push((*i, x, y));
                    }
                }
            }
        }
        pts
    }

    /// Nearest point on a parametrically sampled curve to the cursor: 240
    /// samples across `[-PARAM_RANGE, PARAM_RANGE]`, keeping finite
    /// on-screen points and measuring Euclidean cell distance to the cursor
    /// cell `(cx, cy)`. Returns the best `(distance, world point)`; the
    /// caller applies the snap radius.
    fn trace_param_series(
        &self,
        inner: Rect,
        cx: f64,
        cy: f64,
        range: Option<(f64, f64)>,
        mut point_at: impl FnMut(f64) -> (f64, f64),
    ) -> Option<(f64, (f64, f64))> {
        const TRACE_SAMPLES: usize = 240;
        let (t_min, t_max) = range.unwrap_or((-PARAM_RANGE, PARAM_RANGE));
        let mut best: Option<(f64, (f64, f64))> = None;
        for s in 0..TRACE_SAMPLES {
            let t = t_min + (t_max - t_min) * (s as f64) / (TRACE_SAMPLES as f64);
            let (px, py) = point_at(t);
            if !(px.is_finite() && py.is_finite()) || !self.viewport.on_screen(px, py) {
                continue;
            }
            let dx = f64::from(self.viewport.world_to_cell_x(inner, px)) - cx;
            let dy = f64::from(self.viewport.world_to_cell_y(inner, py)) - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, (px, py)));
            }
        }
        best
    }
}

/// Identifiers that display as a Unicode symbol instead of the word form.
fn symbol_for(ident: &str) -> Option<&'static str> {
    match ident {
        "pi" => Some("π"),
        "theta" => Some("θ"),
        _ => None,
    }
}

/// Display form of chars `from..to` of `s`: whole-word `pi`/`theta` become
/// their symbols (π/θ); a word straddling the range edge stays raw, so the
/// caret never lands inside a half-converted token.
fn display_chars(s: &str, from: usize, to: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let end = to.min(chars.len());
    let mut out = String::new();
    let mut i = from.min(chars.len());
    while i < end {
        // Identifiers start alpha/underscore (mirrors the tokenizer); a
        // leading digit like "2pi" stays raw so "pi" still converts.
        if chars[i].is_alphabetic() || chars[i] == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if i <= end {
                out.push_str(symbol_for(&word).unwrap_or(word.as_str()));
            } else {
                // Word extends past the range edge: emit it raw up to `end`.
                out.extend(chars[start..end].iter());
                i = end;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Whole-string display form: `pi` -> π, `theta` -> θ (display only — parsing
/// and evaluation always use the raw buffer).
fn display_expr(s: &str) -> String {
    display_chars(s, 0, s.chars().count())
}

/// Render the whole UI: header bar, expressions sidebar, plot canvas, status
/// bar, and the help modal. Every region comes from [`App::layout`], so the
/// app fills the entire terminal at any resolution.
pub fn render(app: &mut App, frame: &mut Frame) {
    if app.last_area != frame.area() {
        app.cancel_drag();
        app.sidebar_start = None;
    }
    app.last_area = frame.area();
    let layout = app.layout();
    // M5: equal-aspect mode rescales the y span to match the x span before
    // anything (plot, trace, mouse) uses the viewport.
    if app.equal_aspect {
        app.enforce_aspect(layout.plot_inner);
    }
    // M4 readouts: refresh regression fit caches before anything draws
    // (sidebar stats, plot) so no frame re-runs the fit itself.
    update_regression_caches(app);
    render_header(app, frame, layout.header);
    render_sidebar(app, frame, layout.sidebar);
    draw_divider_hint(frame, layout.sidebar, app.divider_drag);
    // M6 live preview: while typing, ghost the in-progress expression into
    // the plot only — pushed after the sidebar draws and popped before the
    // table, so it never pollutes the curve list or value table. Parse
    // failures simply show no ghost (the input bar owns error display).
    let ghost = if app.input_mode && !app.input_buffer.trim().is_empty() {
        let (defs_v, defs_f) = app.compiled_defs();
        parser::parse_curve(app.input_buffer.trim())
            .and_then(|k| parser::subst_defs_kind(&k, &defs_v, &defs_f))
            .ok()
            .map(|kind| {
                let kind = parser::subst_params_kind(&kind, &app.params);
                let const_val = eval_constant(&kind);
                Curve {
                    input: app.input_buffer.trim().to_string(),
                    kind,
                    color: Color::DarkGray,
                    visible: true,
                    params: Vec::new(),
                    fit_cache: None,
                    const_val,
                }
            })
    } else {
        None
    };
    let pushed = ghost.is_some();
    if let Some(g) = ghost {
        app.curves.push(g);
    }
    render_plot(frame, layout.plot, app);
    if pushed {
        app.curves.pop();
    }
    draw_cursor_readout(app, frame, layout.plot_inner);
    if app.table_visible {
        render_table(app, frame, layout.plot_inner);
    }
    render_status(app, frame, layout.status);
    if app.help_visible {
        render_help(app, frame);
    }
    if app.library_visible {
        render_library(app, frame);
    }
}

/// Live cursor readout: the world (x, y) under the mouse, bottom-right of
/// the plot area, dim so it never competes with the curves. Shown even when
/// the cursor is nowhere near a curve (the trace callout stays hidden) —
/// instant coordinate feedback across the whole canvas.
fn draw_cursor_readout(app: &App, frame: &mut Frame, inner: Rect) {
    let Some((col, row)) = app.cursor_cell else {
        return;
    };
    if col < inner.x
        || col >= inner.x + inner.width
        || row < inner.y
        || row >= inner.y + inner.height
    {
        return;
    }
    let (wx, wy) = app
        .viewport
        .cell_to_world(inner, col - inner.x, row - inner.y);
    let text = format!("({wx:.3}, {wy:.3})");
    let width = text.chars().count() as u16;
    let area = Rect::new(
        inner.x + inner.width.saturating_sub(width + 1),
        inner.y + inner.height.saturating_sub(1),
        width,
        1,
    );
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(DIM_TEXT)),
        area,
    );
}

/// Draw the resize-handle hint on the divider: the sidebar's right border
/// column becomes a heavy `┃` (drag it to move the sidebar/plot split). The
/// rounded corners are left untouched so the panel keeps its shape.
fn draw_divider_hint(frame: &mut Frame, sidebar: Rect, dragging: bool) {
    if sidebar.width < 2 || sidebar.height < 3 {
        return;
    }
    let col = sidebar.x + sidebar.width - 1;
    let buf = frame.buffer_mut();
    for row in sidebar.y + 1..sidebar.y + sidebar.height - 1 {
        if let Some(cell) = buf.cell_mut((col, row)) {
            cell.set_char('┃');
            if dragging {
                // Part D: light the divider up while it is being dragged.
                paint_cell(cell, Style::default().fg(ACCENT_COLOR));
            }
        }
    }
}

/// Top bar: wordmark + version left, live viewport extents right (btop-style
/// header on a raised bar background).
fn render_header(app: &mut App, frame: &mut Frame, area: Rect) {
    if area.is_empty() {
        return;
    }
    // Part 4: key-point readout for the selected curve, shown while
    // neither the trace nor the cursor owns the readout slot. The right
    // viewport-extents chunk stays untouched.
    let key_pts = if app.trace.is_none() && app.cursor_cell.is_none() {
        app.format_key_points_summary()
    } else {
        None
    };
    let vp = &app.viewport;
    let angle_tag = match app.angle_mode {
        parser::AngleMode::Radians => "rad",
        parser::AngleMode::Degrees => "deg",
    };
    // Compact axis-scale tag (only when not linear).
    let scale_tag = match vp.scale {
        AxisScale::Linear => "",
        AxisScale::SemiLogY => " semi-log",
        AxisScale::LogLog => " log-log",
    };
    let view = format!(
        " {angle_tag}{scale_tag} x [{:.1}, {:.1}]   y [{:.1}, {:.1}] ",
        vp.x_min, vp.x_max, vp.y_min, vp.y_max
    );
    let bar = Style::default().bg(app.theme.bar());
    let chunks = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(view.chars().count() as u16),
    ])
    .split(area);
    let mut left_spans = vec![
        Span::styled(
            " graphrat ",
            Style::default().fg(TEXT_COLOR).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("v{}", env!("CARGO_PKG_VERSION")),
            Style::default().fg(DIM_TEXT),
        ),
    ];
    // Part B: persistent mode badges — kept next to the version tag on the
    // left chunk so the viewport extents on the right never push them
    // off-screen.
    if app.macro_recording {
        left_spans.push(Span::styled(
            " ● REC ",
            Style::default()
                .fg(ERROR_COLOR)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if app.animation.is_some() {
        if let Some((name, _)) = app.active_param() {
            left_spans.push(Span::styled(
                format!(" ▶ {name} "),
                Style::default()
                    .fg(ACCENT_COLOR)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }
    if app.equal_aspect {
        left_spans.push(Span::styled(" 1:1 ", Style::default().fg(ACCENT_COLOR)));
    }
    if app.show_residuals {
        left_spans.push(Span::styled(" res ", Style::default().fg(ACCENT_COLOR)));
    }
    // Part 4: the key-point readout trails the mode badges on the left
    // chunk, so the viewport extents on the right are never affected.
    if let Some(summary) = key_pts {
        left_spans.push(Span::styled(
            format!(" {summary} "),
            Style::default().fg(DIM_TEXT),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(left_spans)).style(bar), chunks[0]);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            view,
            Style::default().fg(AXIS_COLOR),
        )))
        .style(bar),
        chunks[1],
    );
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

/// One sidebar row: a definition (`defsw` != '\0', `curve == usize::MAX`)
/// or a curve with its expression, statistics and slider lines.
struct SidebarRow {
    curve: usize,
    lines: Vec<String>,
    // One entry per parameter, including labels too narrow to draw a track.
    tracks: Vec<Option<(u16, u16, u16)>>,
    /// Definition swatch: '\0' for curve rows, 'ƒ' for function defs,
    /// '=' for variable defs.
    defsw: char,
    /// Definition rows carry their index into the def list (vars first,
    /// then funcs — the iteration order of `sidebar_window`); curve rows
    /// and the placeholder carry None.
    def_idx: Option<usize>,
}

/// Build the sidebar rows and choose the first visible row so the selected
/// curve stays on screen. Shared by [`render_sidebar`] and
/// [`App::sidebar_hit`] — both must agree on the window or clicks would
/// land on the wrong row. `list_h` is the row budget (the add affordance
/// is reserved by the callers).
fn sidebar_window(app: &App, list_h: usize) -> (Vec<SidebarRow>, usize) {
    let n = app.curves.len();
    let selected = app.selected.min(n.saturating_sub(1));
    let mut rows: Vec<SidebarRow> = Vec::new();
    let mut def_rows = 0usize;
    for (name, rhs) in app.user_vars.iter() {
        def_rows += 1;
        rows.push(SidebarRow {
            tracks: Vec::new(),
            curve: usize::MAX,
            lines: vec![format!("{name} = {}", display_expr(rhs))],
            defsw: '=',
            def_idx: Some(def_rows - 1),
        });
    }
    for (name, (param, rhs)) in app.user_funcs.iter() {
        def_rows += 1;
        rows.push(SidebarRow {
            tracks: Vec::new(),
            curve: usize::MAX,
            lines: vec![format!("{name}({param}) = {}", display_expr(rhs))],
            defsw: 'ƒ',
            def_idx: Some(def_rows - 1),
        });
    }
    if n == 0 && def_rows == 0 {
        rows.push(SidebarRow {
            tracks: Vec::new(),
            curve: usize::MAX,
            lines: vec![" (no expressions yet)".to_string()],
            defsw: '\0',
            def_idx: None,
        });
    }
    let sidebar = app.layout().sidebar;
    let available = usize::from(sidebar.width.saturating_sub(6));
    for (i, curve) in app.curves.iter().enumerate() {
        // Paper-style compact display: fractions stack, big operators stay
        // on one line. Constant-valued expressions (definite integrals,
        // finite sums) get "= value" appended — the answer IS the curve,
        // so there is nothing to hunt for on the graph.
        let mut lines = pretty::compact_curve(&curve.kind, &curve.input);
        if lines.is_empty() {
            lines.push(String::new());
        }
        // Only bare constant VALUES get the "= value" readout; declared
        // forms (`y = 3`) are curves and say what they are.
        if let Some(v) = curve.constant_value().filter(|_| curve.is_bare_value()) {
            if let Some(last) = lines.last_mut() {
                *last = format!("{last} = {}", fmt_num(v));
            }
        }
        // M4 regression readouts: bracketed stat pills — R² gets its own
        // line first so it is never truncated on narrow 80-col terminals,
        // then one compact pill per fitted coefficient. The brackets make
        // the stats stand out from slider bars at a glance.
        if let parser::Parsed::Regression(_) = curve_parts(&curve.kind).0 {
            if let Some((_, fit)) = &curve.fit_cache {
                let r2_str = if fit.r2.is_finite() {
                    fmt_num(fit.r2)
                } else {
                    "—".to_string()
                };
                lines.push(format!("[R² = {r2_str}]"));
                for (name, val) in &fit.params {
                    lines.push(format!("[{name} = {}]", fmt_num(*val)));
                }
            }
        }
        // Keep a text cue for focus, then fit the track to the remaining cells.
        let mut tracks = Vec::with_capacity(curve.params.len());
        // Keep the active parameter visible even if this curve alone
        // occupies more than the available height.
        let first_param = if i == selected && app.def_sel.is_none() {
            app.param_idx
                .saturating_add(1)
                .min(curve.params.len())
                .saturating_sub(list_h.saturating_sub(lines.len()).max(1))
        } else {
            0
        };
        for name in curve.params.iter().skip(first_param) {
            let val = *app.params.get(name).unwrap_or(&1.0);
            let (lo, hi, _) = app.slider_limits(name);
            let active = i == selected && app.active_param().is_some_and(|(n, _)| n == name);
            let prefix = if active {
                if app.animation.is_some() {
                    '▶'
                } else {
                    '>'
                }
            } else {
                ' '
            };
            let mut label = format!("{prefix}{name}={val}");
            // Reserve space for signed decimals to keep the handle under the pointer.
            let label_width = label
                .chars()
                .count()
                .max(7.min(available.saturating_sub(4)));
            let width = available.saturating_sub(label_width + 1).min(9);
            if width >= 2 {
                let frac = ((val - lo) / (hi - lo)).clamp(0.0, 1.0);
                let pos = (frac * (width - 1) as f64).round() as usize;
                let left = sidebar.x + 5 + label_width as u16;
                tracks.push(Some((left, left + width as u16 - 1, left + pos as u16)));
                label = format!("{label:<label_width$} ");
                for k in 0..width {
                    label.push(if k == pos { '●' } else { '─' });
                }
            } else {
                tracks.push(None);
            }
            lines.push(label);
        }
        rows.push(SidebarRow {
            tracks,
            curve: i,
            lines,
            defsw: '\0',
            def_idx: None,
        });
    }
    // Window in line space: show everything when it fits; otherwise keep the
    // selected row fully visible — packed to the top when it already is,
    // otherwise pinned to the window's bottom edge.
    let heights: Vec<usize> = rows.iter().map(|r| r.lines.len().max(1)).collect();
    let total: usize = heights.iter().sum();
    let start = if total <= list_h {
        0
    } else {
        let sel = rows
            .iter()
            .position(|r| match app.def_sel {
                Some(d) => r.def_idx == Some(d),
                None => r.curve == selected,
            })
            .unwrap_or(0);
        let sel_off: usize = heights[..sel].iter().sum();
        if sel_off + heights[sel] <= list_h {
            0
        } else {
            // Backward walk: extend the window upward from the selected row
            // while it still fits. A row taller than `list_h` simply stays
            // put (its top aligns with the window top) instead of panicking.
            let mut s = sel;
            while s > 0 && heights[s - 1..=sel].iter().sum::<usize>() <= list_h {
                s -= 1;
            }
            s
        }
    };
    let start = app
        .sidebar_start
        .unwrap_or(start)
        .min(rows.len().saturating_sub(1));
    (rows, start)
}

/// Live input line spans for inline sidebar editing: "❯ " prompt + text
/// with a reverse-video caret cell (a filled block at end-of-line). Used
/// by the edited curve's row and the "+ Add Expression" row so typing
/// focus stays in the sidebar (Desmos-style) instead of jumping to the
/// status input bar.
fn inline_input_spans(
    buffer: &str,
    caret: usize,
    avail: usize,
    style: Style,
) -> Vec<Span<'static>> {
    let chars: Vec<char> = buffer.chars().collect();
    let caret = caret.min(chars.len());
    let start = caret.saturating_sub(avail.saturating_sub(1));
    let head: String = chars[start..caret].iter().collect();
    let (at, rest): (String, String) = if caret < chars.len() {
        (
            chars[caret].to_string(),
            chars[caret + 1..].iter().collect(),
        )
    } else {
        (" ".to_string(), String::new())
    };
    let rest_t = truncate_chars(&rest, avail.saturating_sub(caret - start + 1));
    vec![
        Span::styled(head, style),
        Span::styled(at, style.add_modifier(Modifier::REVERSED)),
        Span::styled(rest_t, style),
    ]
}

/// Expressions panel (Desmos-style): rounded box with a titled border. Each
/// expression is shown the way it would look on paper — fractions inline
/// with parenthesized grouping, superscripts, ∑ ∏ ∫ symbols — colored with
/// the curve's own
/// color, with a swatch that toggles visibility on click, full-row highlight
/// on the selected entry, line-space windowing for long stacks, constant
/// curves shown as "= value", and an always-visible add affordance.
fn render_sidebar(app: &App, frame: &mut Frame, area: Rect) {
    if area.is_empty() {
        return;
    }
    let n = app.curves.len();
    let selected = app.selected.min(n.saturating_sub(1));
    // Title counts definitions when the curve list is empty — "Expressions
    // · 0" beside a stack of definitions looks broken, "Definitions · N"
    // says exactly what the panel is showing.
    let def_count = app.user_vars.len() + app.user_funcs.len();
    let title = if n == 0 && def_count > 0 {
        format!(" Definitions · {def_count} ")
    } else {
        format!(" Expressions · {n} ")
    };
    // Inner geometry first: titles never change the bordered inner rect,
    // so the scroll indicators can be computed before the block renders.
    let inner = Block::bordered()
        .border_type(BorderType::Rounded)
        .inner(area);
    if inner.is_empty() {
        frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(BORDER_COLOR))
                .style(Style::default().bg(app.theme.sidebar()))
                .title_top(
                    Line::from(title.clone()).style(
                        Style::default()
                            .fg(LABEL_COLOR)
                            .add_modifier(Modifier::BOLD),
                    ),
                ),
            area,
        );
        return;
    }
    // Reserve the last row for the add affordance.
    let list_h = inner.height.saturating_sub(1) as usize;
    let max_w = usize::from(inner.width).saturating_sub(4);
    let (rows, start) = sidebar_window(app, list_h);
    // Part C: scroll indicators — ▲/▼ on the border while rows hide above
    // or below the current window.
    let heights: Vec<usize> = rows.iter().map(|r| r.lines.len().max(1)).collect();
    let mut visible = 0usize;
    let mut used = 0usize;
    for &h in heights.iter().skip(start) {
        if used + h > list_h {
            break;
        }
        used += h;
        visible += 1;
    }
    let has_above = start > 0;
    let has_below = start + visible < rows.len();
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR))
        .style(Style::default().bg(app.theme.sidebar()))
        .title_top(
            Line::from(title).style(
                Style::default()
                    .fg(LABEL_COLOR)
                    .add_modifier(Modifier::BOLD),
            ),
        );
    if has_above {
        block = block.title_top(
            Line::from(" ▲ ")
                .right_aligned()
                .style(Style::default().fg(DIM_TEXT)),
        );
    }
    if has_below {
        block = block.title_bottom(
            Line::from(" ▼ ")
                .right_aligned()
                .style(Style::default().fg(DIM_TEXT)),
        );
    }
    // Macro recording state stays visible on the border even when the list
    // is wide or scrolled: REC in error red, left-aligned on the bottom
    // border (the ▼ scroll marker keeps the right side).
    if app.macro_recording {
        block = block.title_bottom(
            Line::from(" ● REC ").style(
                Style::default()
                    .fg(ERROR_COLOR)
                    .add_modifier(Modifier::BOLD),
            ),
        );
    }
    frame.render_widget(block, area);
    let mut lines: Vec<Line> = Vec::with_capacity(list_h + 2);
    let mut budget = list_h;
    for row in rows.iter().skip(start) {
        if budget == 0 {
            break;
        }
        let is_sel = row.curve != usize::MAX && row.curve == selected;
        // Definition rows carry their own focus (j/k) — same highlight.
        let def_focused = row.def_idx.is_some() && row.def_idx == app.def_sel;
        let is_sel = (is_sel && app.def_sel.is_none()) || def_focused;
        // Selection highlight: full-row bg when opaque; in transparent mode
        // select() is None and bold text carries the selection instead.
        let sel_bg = app.theme.select().unwrap_or(Color::Reset);
        let base = Style::default().bg(if is_sel { sel_bg } else { Color::Reset });
        // Visibility swatch: filled dot for visible curves (click it to
        // toggle), dim ring for hidden ones, definition markers for defs.
        // Multi-row curves carry the swatch on their first row only.
        let curve = app.curves.get(row.curve);
        let (swatch, swatch_style) = if row.defsw != '\0' {
            (row.defsw, Style::default().fg(LABEL_COLOR).patch(base))
        } else if row.curve == usize::MAX {
            (' ', Style::default().fg(DIM_TEXT).patch(base))
        } else if curve.is_some_and(|c| c.visible) {
            (
                '●',
                Style::default()
                    .fg(curve.map(|c| c.color).unwrap_or(TEXT_COLOR))
                    .patch(base),
            )
        } else {
            ('○', Style::default().fg(DIM_TEXT).patch(base))
        };
        // Curve-colored text (Desmos style); defs use the label color,
        // hidden curves dim, selection adds bold.
        let mut text_style = (if row.defsw != '\0' {
            Style::default().fg(LABEL_COLOR)
        } else if row.curve == usize::MAX || curve.is_some_and(|c| !c.visible) {
            Style::default().fg(DIM_TEXT)
        } else {
            Style::default().fg(curve.map(|c| c.color).unwrap_or(TEXT_COLOR))
        })
        .patch(base);
        if is_sel {
            text_style = text_style.add_modifier(Modifier::BOLD);
        }
        // Inline editing: the edited curve's row shows the live input line
        // with the caret instead of the committed expression, so typing
        // focus stays in the sidebar (Desmos-style).
        let inline_edit =
            app.input_mode && app.editing == Some(row.curve) && row.curve != usize::MAX;
        let lines_src: Vec<String> = if inline_edit {
            vec![app.input_buffer.clone()]
        } else {
            row.lines.clone()
        };
        for (li, text) in lines_src.iter().enumerate() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let swatch = if li == 0 { swatch } else { ' ' };
            // Continuation lines (stacked fractions, regression readouts,
            // slider bars) read in the label color so stats sit cleanly
            // below the colored formula; hidden curves dim them. The
            // selected curve's active parameter line pops in the accent.
            let line_style = if li > 0 {
                let n_params = row.tracks.len();
                let slider_start = row.lines.len().saturating_sub(n_params);
                let active_param_line = is_sel
                    && n_params > 0
                    && li >= slider_start
                    && curve.is_some_and(|c| {
                        app.active_param().is_some_and(|(n, _)| {
                            n == c.params[c.params.len() - n_params + li - slider_start].as_str()
                        })
                    });
                if row.curve == usize::MAX || curve.is_some_and(|c| !c.visible) {
                    Style::default().fg(DIM_TEXT)
                } else if active_param_line {
                    Style::default().fg(ACCENT_COLOR)
                } else {
                    Style::default().fg(LABEL_COLOR)
                }
                .patch(base)
            } else {
                text_style
            };
            if li == 0 && inline_edit {
                // Live input line: prompt + text with a reverse-video
                // caret cell (focus stays in the sidebar).
                let avail = usize::from(inner.width).saturating_sub(5);
                let mut spans = vec![Span::styled(format!(" {swatch} "), swatch_style)];
                spans.push(Span::styled("❯ ", text_style));
                spans.extend(inline_input_spans(text, app.input_caret, avail, text_style));
                if is_sel {
                    let pad = avail.saturating_sub(text.chars().count() + 1);
                    spans.push(Span::styled(" ".repeat(pad), base));
                }
                lines.push(Line::from(spans));
                continue;
            }
            let expr = truncate_chars(text, max_w);
            let expr_len = expr.chars().count() as u16;
            let mut spans = vec![
                Span::styled(format!(" {swatch} "), swatch_style),
                Span::styled(expr, line_style),
            ];
            if is_sel {
                // Pad to the full inner width so the highlight spans the row.
                let pad = inner.width.saturating_sub(3 + expr_len);
                spans.push(Span::styled(" ".repeat(pad as usize), base));
            }
            lines.push(Line::from(spans));
        }
    }
    if app.input_mode && app.editing.is_none() {
        // Inline add: the add row becomes the live input line, so new
        // expressions get the same in-sidebar editing treatment.
        let avail = usize::from(inner.width).saturating_sub(5);
        let style = Style::default().fg(ACCENT_COLOR);
        let mut spans = vec![Span::styled("   ", Style::default())];
        spans.push(Span::styled("❯ ", style));
        spans.extend(inline_input_spans(
            &app.input_buffer,
            app.input_caret,
            avail,
            style,
        ));
        lines.push(Line::from(spans));
    } else {
        let hint = if inner.width >= 22 {
            " + Add Expression "
        } else {
            " + Add "
        };
        lines.push(Line::from(Span::styled(
            truncate_chars(hint, usize::from(inner.width)),
            Style::default().fg(DIM_TEXT),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Clip a segment to the viewport rectangle (Liang–Barsky). Endpoints are
/// mapped into the axes' plot space first — identity on linear axes,
/// `log10` on log axes (where the viewport stores exponents) — so the
/// returned endpoints are in plot space and `rasterize_segment`'s
/// `(v - bound) / span` mapping is correct for both scale types.
/// Non-positive world coordinates on a log axis map to NaN and clip the
/// whole segment away. Returns the clipped endpoints, or `None` if the
/// segment is fully outside.
fn clip_segment(x1: f64, y1: f64, x2: f64, y2: f64, vp: &Viewport) -> Option<(f64, f64, f64, f64)> {
    let x1 = vp.world_to_plot_x(x1);
    let y1 = vp.world_to_plot_y(y1);
    let x2 = vp.world_to_plot_x(x2);
    let y2 = vp.world_to_plot_y(y2);
    if !(x1.is_finite() && y1.is_finite() && x2.is_finite() && y2.is_finite()) {
        return None;
    }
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

/// Everything that can change the static plot canvas layers — canvas fill,
/// grid, curve strokes (including marching squares, inequality shading, and
/// analysis markers), and tick labels. Frames with equal keys draw identical
/// pixels, so the cached cells can be blitted instead of re-running the
/// solvers. Deliberately excludes trace/hover state, selection, overlay
/// visibility, and pinned points: those layers draw live on top of the
/// cache, so hovering, selecting, or opening the help card never rebuilds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlotCacheKey {
    inner: Rect,
    /// Viewport (x_min, x_max, y_min, y_max) as raw f64 bits — after any
    /// equal-aspect rescale, which runs before the plot draws.
    vp_bits: [u64; 4],
    /// Axis scaling mode — log axes change grid, ticks, and curve mapping,
    /// so a scale change invalidates the static layers.
    scale: AxisScale,
    transparent: bool,
    canvas_bg: Color,
    markers_ascii: bool,
    angle_mode: parser::AngleMode,
    show_residuals: bool,
    /// Surface rotation angles as raw f64 bits — rotating a `Surface` curve
    /// re-projects every mesh cell, so the key must capture them. Non-surface
    /// plots never touch these fields, so their hit rate is unaffected.
    surface_yaw: u64,
    surface_pitch: u64,
    /// Fast (coarse) evaluation was active for the cached frame — a
    /// precision flip must not blit coarse layers into idle frames or the
    /// other way around.
    fast_eval: bool,
    /// `(input, visible, color)` per curve. The input re-parses against the
    /// definitions and params below, so it fully determines the geometry.
    curves: Vec<(String, bool, Color)>,
    /// Slider params as `(name, f64 bits)`, sorted by name (HashMap order
    /// is not stable across processes).
    params: Vec<(String, u64)>,
    user_vars: Vec<(String, String)>,
    user_funcs: Vec<(String, String, String)>,
}

/// The static plot canvas cells for one [`PlotCacheKey`]: canvas fill, grid,
/// curve strokes, analysis markers, and tick labels, in row-major order over
/// a `width × height` area.
#[derive(Debug, Clone)]
struct PlotCache {
    key: PlotCacheKey,
    cells: Vec<Cell>,
}

/// Snapshot of everything the static plot canvas layers depend on. See
/// [`PlotCacheKey`] for what is deliberately left out.
fn plot_cache_key(app: &App, inner: Rect) -> PlotCacheKey {
    // `curve_parts` unwraps Constrained/Domain wrappers, so a Surface
    // hidden inside either still gates the rotation bits in.
    let has_surface = app
        .curves
        .iter()
        .any(|c| matches!(curve_parts(&c.kind).0, parser::Parsed::Surface(_)));
    PlotCacheKey {
        inner,
        vp_bits: [
            app.viewport.x_min.to_bits(),
            app.viewport.x_max.to_bits(),
            app.viewport.y_min.to_bits(),
            app.viewport.y_max.to_bits(),
        ],
        scale: app.viewport.scale,
        transparent: app.theme.transparent,
        canvas_bg: app.theme.canvas(),
        markers_ascii: app.markers_ascii,
        angle_mode: app.angle_mode,
        show_residuals: app.show_residuals,
        // Surface rotation bits only affect pixels when a Surface curve is
        // on the list; gating them keeps non-surface plots' hit rate fully
        // intact even if Alt+arrows are pressed (the rotation is a no-op
        // for 2D plots).
        surface_yaw: if has_surface {
            app.surface_yaw.to_bits()
        } else {
            0
        },
        surface_pitch: if has_surface {
            app.surface_pitch.to_bits()
        } else {
            0
        },
        fast_eval: app.interactive_precision(),
        curves: app
            .curves
            .iter()
            .map(|c| (c.input.clone(), c.visible, c.color))
            .collect(),
        params: {
            let mut p: Vec<(String, u64)> = app
                .params
                .iter()
                .map(|(k, v)| (k.clone(), v.to_bits()))
                .collect();
            p.sort();
            p
        },
        user_vars: app
            .user_vars
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        user_funcs: app
            .user_funcs
            .iter()
            .map(|(k, pf)| (k.clone(), pf.0.clone(), pf.1.clone()))
            .collect(),
    }
}

fn render_plot(frame: &mut Frame, area: Rect, app: &mut App) {
    if area.is_empty() {
        return;
    }
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 2 || inner.height < 2 {
        return;
    }
    // Static layers (canvas fill, grid, curves — including marching squares,
    // inequality shading, and analysis markers — and tick labels) depend only
    // on what [`plot_cache_key`] captures. A matching key blits the cached
    // cells; only a miss re-renders them into an off-screen buffer.
    let key = plot_cache_key(app, inner);
    if matches!(&app.plot_cache, Some(c) if c.key == key) {
        app.plot_cache_hits += 1;
    } else {
        app.plot_cache_rebuilds += 1;
        let local = Rect::new(0, 0, inner.width, inner.height);
        let mut off = Buffer::empty(local);
        // Canvas fill: the plot surface sits one shade deeper than the panels
        // (btop-style layering) and doubles as the halo background for labels.
        let canvas = Style::default().bg(app.theme.canvas());
        for y in 0..inner.height {
            for x in 0..inner.width {
                if let Some(cell) = off.cell_mut((x, y)) {
                    cell.set_style(canvas);
                }
            }
        }
        draw_grid(&mut off, local, &app.viewport);
        plot_curves(&mut off, local, app);
        draw_tick_labels(&mut off, local, app);
        app.plot_cache = Some(PlotCache {
            key,
            cells: off.content().to_vec(),
        });
    }
    // Blit the static cells, then draw the live layers on top.
    let buf = frame.buffer_mut();
    if let Some(cache) = &app.plot_cache {
        for (i, cell) in cache.cells.iter().enumerate() {
            let x = inner.x + (i % inner.width as usize) as u16;
            let y = inner.y + (i / inner.width as usize) as u16;
            if let Some(c) = buf.cell_mut((x, y)) {
                *c = cell.clone();
            }
        }
    }
    draw_pinned(buf, inner, app);
    draw_tangent(buf, inner, app);
    draw_trace(buf, inner, app);
}

/// Merge `patch` onto a buffer cell (fg/bg/modifier only where set), so the
/// canvas background set by [`render_plot`] survives hand-drawn glyphs.
fn paint_cell(cell: &mut Cell, patch: Style) {
    if let Some(fg) = patch.fg {
        cell.fg = fg;
    }
    if let Some(bg) = patch.bg {
        cell.bg = bg;
    }
    cell.modifier |= patch.add_modifier;
}

// ---------------------------------------------------------------------------
// M4 analysis: roots, intersections, least-squares regression
// ---------------------------------------------------------------------------

/// Sample intervals used when scanning for sign changes.
const ANALYSIS_SAMPLES: usize = 512;

/// Roots of `f` in `[x_min, x_max]`: sign changes refined by bisection.
/// Tangential roots (no sign change) are not detected. Results are
/// deduplicated and capped at `max`.
pub fn find_roots(f: impl Fn(f64) -> f64, x_min: f64, x_max: f64, max: usize) -> Vec<f64> {
    bisect_sign_changes(f, x_min, x_max, max)
}

/// x coordinates where `fa` and `fb` cross in `[x_min, x_max]` (sign
/// changes of `fa - fb`, refined by bisection), capped at `max`.
pub fn find_intersections(
    fa: impl Fn(f64) -> f64,
    fb: impl Fn(f64) -> f64,
    x_min: f64,
    x_max: f64,
    max: usize,
) -> Vec<f64> {
    bisect_sign_changes(move |x| fa(x) - fb(x), x_min, x_max, max)
}

fn bisect_sign_changes(g: impl Fn(f64) -> f64, x_min: f64, x_max: f64, max: usize) -> Vec<f64> {
    let mut roots = Vec::new();
    if max == 0 || !x_min.is_finite() || !x_max.is_finite() || x_max <= x_min {
        return roots;
    }
    let step = (x_max - x_min) / ANALYSIS_SAMPLES as f64;
    let dedupe = step / 100.0;
    let mut prev_x = x_min;
    let mut prev_y = g(prev_x);
    // The sample loop starts at i=1, so an exact zero AT the left
    // boundary went missing; test `x_min` itself first (the root of
    // `-x` on `[0, 1]` is exactly that boundary zero).
    if prev_y == 0.0 && prev_y.is_finite() {
        roots.push(prev_x);
    }
    for i in 1..=ANALYSIS_SAMPLES {
        let x = x_min + step * i as f64;
        let y = g(x);
        if y == 0.0 && y.is_finite() {
            // Exact zero at a sample.
            if roots.last().is_none_or(|r| (r - x).abs() > dedupe) {
                roots.push(x);
            }
        } else if prev_y.is_finite() && y.is_finite() && (prev_y > 0.0) != (y > 0.0) {
            // Sign change: refine by bisection.
            let (mut lo, mut hi) = (prev_x, x);
            let mut glo = prev_y;
            // A pole also produces a sign change: bisection converges to
            // the asymptote, where |g| diverges instead of vanishing.
            // Reject the bracket outright on a non-finite midpoint, and
            // require a small, scale-aware residual at the end before
            // accepting the root (poles, discontinuous steps, and steep
            // continuous crossings all behave differently here).
            let mut resolved = true;
            for _ in 0..60 {
                let mid = (lo + hi) / 2.0;
                let gm = g(mid);
                if !gm.is_finite() {
                    resolved = false;
                    break;
                }
                if (glo > 0.0) != (gm > 0.0) {
                    hi = mid;
                } else {
                    lo = mid;
                    glo = gm;
                }
            }
            let root = (lo + hi) / 2.0;
            let gr = g(root);
            // Scale-aware acceptance: the residual must be small relative
            // to the bracket's own magnitude. The old absolute floor
            // (`.max(1.0)`) accepted a jump from -1e-10 to +1e-10 as a
            // "root". The continuity probe samples g just left and right
            // of the candidate: a true crossing is continuous there, a
            // jump straddles two different values. The scale anchors on
            // the bracket endpoints — including the case where the left
            // endpoint is an exact zero (glo would otherwise collapse).
            let scale = glo.abs().max(prev_y.abs()).max(y.abs());
            let tol = 1e-8 * scale;
            // The probe offset must be REPRESENTABLY distinct from the
            // root: an offset below half an ulp rounds back onto it, and
            // a jump sitting exactly at the root becomes invisible (the
            // -1 -> +1e-12 step at 0.1 used to slip through that way).
            // Floor it at a few ulps of the root and at a billionth of
            // the original sample bracket (covers roots at zero).
            let probe = ((hi - lo) * 0.01)
                .max(root.abs() * f64::EPSILON * 8.0)
                .max((x - prev_x) * 1e-9);
            let gl = g(root - probe);
            let gh = g(root + probe);
            let continuous =
                gl.is_finite() && gh.is_finite() && (gl - gh).abs() <= (1e-6 * scale).max(1e-300);
            if resolved
                && gr.is_finite()
                && gr.abs() <= tol
                && continuous
                && roots.last().is_none_or(|r| (r - root).abs() > dedupe)
            {
                roots.push(root);
            }
        }
        prev_x = x;
        prev_y = y;
        if roots.len() >= max {
            break;
        }
    }
    roots
}

/// Local extrema of `f` in `[x_min, x_max]`: samples are scanned for
/// interior samples above (or below) both neighbours, then refined by
/// ternary search on the bracketing triple. Returns `(x, y, is_max)`
/// pairs, deduplicated and capped at `max`. Poles are rejected: a
/// candidate whose refined value diverges (asymptote jump) is dropped.
pub fn find_extrema(
    f: impl Fn(f64) -> f64,
    x_min: f64,
    x_max: f64,
    max: usize,
) -> Vec<(f64, f64, bool)> {
    let mut out = Vec::new();
    if max == 0 || !x_min.is_finite() || !x_max.is_finite() || x_max <= x_min {
        return out;
    }
    let n = ANALYSIS_SAMPLES;
    let step = (x_max - x_min) / n as f64;
    let dedupe = step / 100.0;
    // Sample the whole interval once.
    let xs: Vec<f64> = (0..=n).map(|i| x_min + step * i as f64).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| f(x)).collect();
    for i in 1..n {
        let (yp, y0, yn) = (ys[i - 1], ys[i], ys[i + 1]);
        if !(yp.is_finite() && y0.is_finite() && yn.is_finite()) {
            continue;
        }
        let is_max = y0 > yp && y0 > yn;
        let is_min = y0 < yp && y0 < yn;
        if !is_max && !is_min {
            continue;
        }
        // Ternary search on the bracketing triple: maximise `f` (or `-f`
        // for minima) on [xs[i-1], xs[i+1]].
        let (mut lo, mut hi) = (xs[i - 1], xs[i + 1]);
        let sign = if is_max { 1.0 } else { -1.0 };
        for _ in 0..50 {
            let m1 = lo + (hi - lo) / 3.0;
            let m2 = hi - (hi - lo) / 3.0;
            if sign * f(m1) < sign * f(m2) {
                lo = m1;
            } else {
                hi = m2;
            }
        }
        let x = (lo + hi) / 2.0;
        let y = f(x);
        // Reject poles / divergent refinement (asymptote jumps).
        if !y.is_finite() || y.abs() > 1e8 {
            continue;
        }
        if out.last().is_none_or(|&(px, _, _)| (px - x).abs() > dedupe) {
            out.push((x, y, is_max));
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

/// Highest power of `x` in a regression model (0 = constant, 1 = linear,
/// 2 = quadratic, ...). Only literal `x^k` powers count — write `x^2`,
/// not `x*x`.
fn model_degree(model: &parser::Expr) -> usize {
    use parser::Expr;
    match model {
        Expr::Num(_) => 0,
        Expr::Var(v) => usize::from(v == "x"),
        Expr::Neg(a) => model_degree(a),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) => {
            model_degree(a).max(model_degree(b))
        }
        Expr::Pow(base, exp) => {
            let mut d = model_degree(base);
            if let (Expr::Var(v), Expr::Num(n)) = (&**base, &**exp) {
                if v == "x" && n.is_finite() && *n >= 0.0 && *n < 64.0 {
                    d = d.max(*n as usize);
                }
            }
            d
        }
        Expr::Call(_, args) => args.iter().map(model_degree).max().unwrap_or(0),
        // M6: a derivative keeps its body's degree; sums/integrals evaluate
        // to curve values, not polynomial models.
        Expr::Deriv { body, .. } => model_degree(body),
        Expr::Sum { .. } | Expr::Integral { .. } | Expr::Prod { .. } => 0,
        Expr::Fact(a) | Expr::Percent(a) => model_degree(a),
        Expr::ListLit(elems) => elems.iter().map(model_degree).max().unwrap_or(0),
        Expr::Piecewise { branches, default } => {
            let mut deg = 0usize;
            for (cond, val) in branches {
                for (l, _, r) in &cond.checks {
                    deg = deg.max(model_degree(l)).max(model_degree(r));
                }
                deg = deg.max(model_degree(val));
            }
            if let Some(d) = default {
                deg = deg.max(model_degree(d));
            }
            deg
        }
    }
}

/// The outcome of a regression fit: the fitted model expression, the
/// coefficient values in model-appearance order (letters for lettered
/// models, `c0..cn` in ascending power order for letterless ones), and
/// the coefficient of determination R² (`NaN` when undefined).
#[derive(Debug, Clone)]
pub struct FitResult {
    pub expr: parser::Expr,
    pub params: Vec<(String, f64)>,
    pub r2: f64,
}

/// M4: least-squares fit of a model shape to `(x, y)` data.
///
/// The model's role is its *shape*:
/// - No coefficient letters: the highest power of `x` sets a polynomial
///   degree (`y~x^2` -> quadratic) and the normal equations solve exactly.
/// - Letters over {1, x, x^k, ln x, log x} (`y~a+b*x`, `y~a+b*ln(x)`):
///   the model is linear in its coefficients, so one column per term is
///   solved exactly by least squares — every letter keeps its own fitted
///   value, numeric factors folded into the basis column (`y~2*a*x+b`
///   fits `a` against `2x`).
/// - Any other shape (`y~a*b^x` exponential, `y~a*x^b` power, logistic,
///   `y~c/(1+e^(-x+b))`): derivative-free Nelder-Mead minimizes the SSE
///   over the coefficient letters, with shape-aware log-linearization
///   starts where the math allows.
///
/// Returns the fitted model as an [`Expr`] (coefficients substituted in),
/// or `None` when the data can't determine a fit (too few points, all at
/// the same x, or a singular/failed system).
pub fn fit_regression(model: &parser::Expr, data: &[(f64, f64)]) -> Option<parser::Expr> {
    fit_regression_details(model, data).map(|r| r.expr)
}

/// Like [`fit_regression`], but also returns the fitted coefficients and
/// R². Lettered models that decompose into a linear basis go through the
/// exact solve (not just log models), so `y~ax+b` and `y~ax^2+bx+c` map
/// every letter accurately; everything else falls back to Nelder-Mead.
/// Letterless models use the polynomial normal equations (`c0..cn`).
pub fn fit_regression_details(model: &parser::Expr, data: &[(f64, f64)]) -> Option<FitResult> {
    if data.len() < 2 {
        return None;
    }
    let letters = model_letters(model);
    let (expr, params) = if !letters.is_empty() {
        if let Some(terms) = decompose_model(model) {
            // Exact basis solve; a failure here means singular data
            // (e.g. all points at the same x), which nothing can fix.
            fit_linear_basis(model, &terms, data)?
        } else {
            fit_regression_nonlinear(model, &letters, data)?
        }
    } else {
        fit_regression_poly(model, data)?
    };
    // R² = 1 - SS_res / SS_tot across all finite points.
    let finite: Vec<(f64, f64)> = data
        .iter()
        .filter(|&&(x, y)| x.is_finite() && y.is_finite())
        .cloned()
        .collect();
    let r2 = if finite.is_empty() {
        f64::NAN
    } else {
        let mean_y = finite.iter().map(|&(_, y)| y).sum::<f64>() / finite.len() as f64;
        let ss_tot: f64 = finite
            .iter()
            .map(|&(_, y)| (y - mean_y) * (y - mean_y))
            .sum();
        let ss_res: f64 = finite
            .iter()
            .map(|&(x, y)| {
                let d = y - parser::eval(&expr, x);
                d * d
            })
            .sum();
        if !ss_res.is_finite() {
            f64::NAN
        } else if ss_tot <= 1e-15 {
            // Constant (or nearly so) data: a perfect fit scores 1,
            // anything else is undefined rather than a misleading 0.
            if ss_res <= 1e-12 {
                1.0
            } else {
                f64::NAN
            }
        } else {
            1.0 - ss_res / ss_tot
        }
    };
    Some(FitResult { expr, params, r2 })
}

/// A least-squares basis function: a factor a coefficient letter may multiply.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Basis {
    Const,
    XPow(usize),
    Ln,
    Log10,
}

fn basis_value(basis: Basis, x: f64) -> f64 {
    match basis {
        Basis::Const => 1.0,
        Basis::XPow(k) => x.powi(k as i32),
        Basis::Ln => {
            if x > 0.0 {
                x.ln()
            } else {
                f64::NAN
            }
        }
        Basis::Log10 => {
            if x > 0.0 {
                x.log10()
            } else {
                f64::NAN
            }
        }
    }
}

/// Split a lettered model into (letter, sign, basis) terms. `None` when the
/// shape doesn't decompose into letter × {1, x^k, ln x, log x} factors —
/// those go to the nonlinear fitter instead.
fn decompose_model(model: &parser::Expr) -> Option<Vec<(String, f64, Basis)>> {
    use parser::Expr;

    // Additive terms with signs: `a - b*ln(x)` → [(+1, a), (-1, b*ln(x))].
    fn additive<'a>(e: &'a Expr, out: &mut Vec<(f64, &'a Expr)>) {
        match e {
            Expr::Add(a, b) => {
                additive(a, out);
                additive(b, out);
            }
            Expr::Sub(a, b) => {
                additive(a, out);
                out.push((-1.0, b));
            }
            _ => out.push((1.0, e)),
        }
    }

    // One term: exactly one coefficient letter times a recognized basis,
    // with numeric factors and unary signs folded into a single scale
    // (`y~2*a*x+b` → term scale 2.0, so `a` fits against `2x`).
    fn term(e: &Expr) -> Option<(String, f64, Basis)> {
        fn go(
            e: &Expr,
            letter: &mut Option<String>,
            basis: &mut Basis,
            seen_basis: &mut bool,
            scale: &mut f64,
        ) -> Option<()> {
            match e {
                Expr::Mul(a, b) => {
                    go(a, letter, basis, seen_basis, scale)?;
                    go(b, letter, basis, seen_basis, scale)
                }
                Expr::Neg(inner) => {
                    *scale = -*scale;
                    go(inner, letter, basis, seen_basis, scale)
                }
                Expr::Num(n) => {
                    *scale *= *n;
                    Some(())
                }
                Expr::Var(v) if is_model_letter(v) => {
                    if letter.is_some() {
                        return None;
                    }
                    *letter = Some(v.clone());
                    Some(())
                }
                Expr::Var(v) if v == "x" => {
                    if *seen_basis {
                        return None;
                    }
                    *basis = Basis::XPow(1);
                    *seen_basis = true;
                    Some(())
                }
                Expr::Var(_) => None, // y/theta/phi as a factor: reject
                Expr::Pow(b, p) => {
                    if *seen_basis {
                        return None;
                    }
                    // x^k with a numeric exponent only; letter bases/exponents
                    // (exponential, power) are not a linear basis.
                    let is_x = matches!(&**b, Expr::Var(ref v) if v == "x");
                    let ok_exp =
                        matches!(&**p, Expr::Num(n) if n.is_finite() && *n >= 0.0 && *n < 64.0);
                    if is_x && ok_exp {
                        if let Expr::Num(n) = &**p {
                            *basis = Basis::XPow(*n as usize);
                        }
                        *seen_basis = true;
                        Some(())
                    } else {
                        None
                    }
                }
                Expr::Call(name, args)
                    if matches!(name.as_str(), "ln" | "log")
                        && args.len() == 1
                        && matches!(args[0], Expr::Var(ref v) if v == "x") =>
                {
                    if *seen_basis {
                        return None;
                    }
                    *basis = if name == "ln" {
                        Basis::Ln
                    } else {
                        Basis::Log10
                    };
                    *seen_basis = true;
                    Some(())
                }
                _ => None,
            }
        }
        let mut letter: Option<String> = None;
        let mut basis = Basis::Const;
        let mut seen_basis = false;
        let mut scale = 1.0f64;
        go(e, &mut letter, &mut basis, &mut seen_basis, &mut scale)?;
        let letter = letter?;
        Some((letter, scale, basis))
    }

    let mut additive_terms = Vec::new();
    additive(model, &mut additive_terms);
    if additive_terms.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(additive_terms.len());
    let mut seen_letters: Vec<String> = Vec::new();
    for (sign, t) in additive_terms {
        let (letter, scale, basis) = term(t)?;
        if seen_letters.contains(&letter) {
            return None; // a letter used twice isn't a linear basis
        }
        seen_letters.push(letter.clone());
        out.push((letter, sign * scale, basis));
    }
    Some(out)
}

/// Exact least-squares solve for a model linear in its coefficients: one
/// column per (letter, basis) term, normal equations + Gaussian
/// elimination. The fitted model is the input shape with the letters
/// replaced by their fitted values.
fn fit_linear_basis(
    model: &parser::Expr,
    terms: &[(String, f64, Basis)],
    data: &[(f64, f64)],
) -> Option<(parser::Expr, Vec<(String, f64)>)> {
    let n = terms.len();
    if data.len() < n {
        return None;
    }
    let mut ata = vec![vec![0.0; n]; n];
    let mut aty = vec![0.0; n];
    for &(x, y) in data {
        if !y.is_finite() {
            return None;
        }
        let mut cols = vec![0.0; n];
        for (j, (_, scale, basis)) in terms.iter().enumerate() {
            let v = scale * basis_value(*basis, x);
            if !v.is_finite() {
                return None; // ln/log of a non-positive x
            }
            cols[j] = v;
        }
        for (j, wj) in cols.iter().enumerate() {
            aty[j] += wj * y;
            for (k, wk) in cols.iter().enumerate() {
                ata[j][k] += wj * wk;
            }
        }
    }
    let coeffs = solve_linear(ata, aty)?;
    let mut map = HashMap::new();
    for (t, c) in terms.iter().zip(coeffs.iter()) {
        map.insert(t.0.clone(), *c);
    }
    // Each letter's exact fitted value, in model appearance order.
    let params: Vec<(String, f64)> = terms
        .iter()
        .zip(coeffs.iter())
        .map(|(t, c)| (t.0.clone(), *c))
        .collect();
    Some((parser::subst_params(model, &map), params))
}

/// Is this name a regression coefficient letter? Single lowercase ASCII
/// letters other than the fit variable `x` and curve target `y`, plus
/// Greek-letter names. Constants (pi, e, tau) and polar names (theta, phi)
/// are values, not parameters.
fn is_model_letter(name: &str) -> bool {
    if matches!(name, "x" | "y" | "pi" | "e" | "tau" | "theta" | "phi") {
        return false;
    }
    (name.len() == 1 && name.as_bytes()[0].is_ascii_lowercase())
        || parser::GREEK_VARS.contains(&name)
}

/// Coefficient letters in a model: sorted and deduplicated.
fn model_letters(model: &parser::Expr) -> Vec<String> {
    let mut names = Vec::new();
    collect_model_vars(model, &mut names);
    names.retain(|n| is_model_letter(n));
    names.sort();
    names.dedup();
    names
}

fn collect_model_vars(e: &parser::Expr, out: &mut Vec<String>) {
    use parser::Expr;
    match e {
        Expr::Num(_) => {}
        Expr::Var(v) => out.push(v.clone()),
        Expr::Neg(a) | Expr::Fact(a) | Expr::Percent(a) => collect_model_vars(a, out),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) | Expr::Pow(a, b) => {
            collect_model_vars(a, out);
            collect_model_vars(b, out);
        }
        Expr::Call(_, args) => {
            for a in args {
                collect_model_vars(a, out);
            }
        }
        Expr::Sum { from, to, body, .. }
        | Expr::Integral { from, to, body, .. }
        | Expr::Prod { from, to, body, .. } => {
            collect_model_vars(from, out);
            collect_model_vars(to, out);
            collect_model_vars(body, out);
        }
        Expr::Deriv { body, .. } => collect_model_vars(body, out),
        Expr::ListLit(elems) => {
            for e in elems {
                collect_model_vars(e, out);
            }
        }
        Expr::Piecewise { branches, default } => {
            for (cond, val) in branches {
                for (l, _, r) in &cond.checks {
                    collect_model_vars(l, out);
                    collect_model_vars(r, out);
                }
                collect_model_vars(val, out);
            }
            if let Some(d) = default {
                collect_model_vars(d, out);
            }
        }
    }
}

/// Does the expression mention the fit variable `x`?
fn mentions_x(e: &parser::Expr) -> bool {
    match e {
        parser::Expr::Var(v) => v == "x",
        parser::Expr::Neg(a) | parser::Expr::Fact(a) | parser::Expr::Percent(a) => mentions_x(a),
        parser::Expr::Add(a, b)
        | parser::Expr::Sub(a, b)
        | parser::Expr::Mul(a, b)
        | parser::Expr::Div(a, b)
        | parser::Expr::Pow(a, b) => mentions_x(a) || mentions_x(b),
        parser::Expr::Call(_, args) => args.iter().any(mentions_x),
        parser::Expr::Piecewise { branches, default } => {
            branches.iter().any(|(cond, val)| {
                cond.checks
                    .iter()
                    .any(|(l, _, r)| mentions_x(l) || mentions_x(r))
                    || mentions_x(val)
            }) || default.as_ref().is_some_and(|d| mentions_x(d))
        }
        _ => false,
    }
}

/// Every Pow node (base, exponent) in the expression, in visitation order.
fn collect_pows<'a>(e: &'a parser::Expr, out: &mut Vec<(&'a parser::Expr, &'a parser::Expr)>) {
    match e {
        parser::Expr::Pow(b, p) => {
            out.push((b, p));
            collect_pows(b, out);
            collect_pows(p, out);
        }
        parser::Expr::Neg(a) | parser::Expr::Fact(a) | parser::Expr::Percent(a) => {
            collect_pows(a, out)
        }
        parser::Expr::Add(a, b)
        | parser::Expr::Sub(a, b)
        | parser::Expr::Mul(a, b)
        | parser::Expr::Div(a, b) => {
            collect_pows(a, out);
            collect_pows(b, out);
        }
        parser::Expr::Call(_, args) => {
            for a in args {
                collect_pows(a, out);
            }
        }
        parser::Expr::Piecewise { branches, default } => {
            for (cond, val) in branches {
                for (l, _, r) in &cond.checks {
                    collect_pows(l, out);
                    collect_pows(r, out);
                }
                collect_pows(val, out);
            }
            if let Some(d) = default {
                collect_pows(d, out);
            }
        }
        _ => {}
    }
}

/// Least-squares line `y = A + B*x` (2x2 normal equations).
fn fit_line(xs: &[f64], ys: &[f64]) -> Option<[f64; 2]> {
    let n = xs.len();
    if n < 2 {
        return None;
    }
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        sx += xs[i];
        sy += ys[i];
        sxx += xs[i] * xs[i];
        sxy += xs[i] * ys[i];
    }
    let det = n as f64 * sxx - sx * sx;
    if det.abs() < 1e-12 {
        return None;
    }
    let b = (n as f64 * sxy - sx * sy) / det;
    let a = (sy - b * sx) / n as f64;
    Some([a, b])
}

/// Fit any model shape by Nelder-Mead simplex minimization of the SSE over
/// the model's coefficient letters, evaluated directly against the data.
/// Multi-start: shape-aware log-linearization guesses for exponential and
/// power shapes plus generic ones; the best SSE wins.
fn fit_regression_nonlinear(
    model: &parser::Expr,
    letters: &[String],
    data: &[(f64, f64)],
) -> Option<(parser::Expr, Vec<(String, f64)>)> {
    if data.len() < letters.len() + 1 {
        return None;
    }
    // A shape needs at least two distinct x values to be identifiable.
    let mut xs: Vec<f64> = data.iter().map(|d| d.0).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    if xs.len() < 2 {
        return None;
    }
    // Cap the fitting points so huge lists stay fast (evenly strided).
    let pts: Vec<(f64, f64)> = if data.len() > 500 {
        let stride = data.len().div_ceil(500);
        data.iter().step_by(stride).copied().collect()
    } else {
        data.to_vec()
    };
    let mut sse = |params: &[f64]| -> f64 {
        let mut total = 0.0;
        let mut binds: Vec<(&str, f64)> = Vec::with_capacity(letters.len() + 1);
        for &(x, y) in pts.iter() {
            if !y.is_finite() {
                return f64::INFINITY;
            }
            binds.clear();
            binds.push(("x", x));
            for (l, v) in letters.iter().zip(params.iter()) {
                binds.push((l.as_str(), *v));
            }
            let pred = parser::eval_bind(model, &binds);
            if !pred.is_finite() {
                return f64::INFINITY;
            }
            let d = pred - y;
            total += d * d;
            if total.is_infinite() {
                return f64::INFINITY;
            }
        }
        total
    };

    // Starting points: generic ones first, then shape-aware log-linearized
    // guesses so exponential/power shapes land in the right basin.
    let mut starts: Vec<Vec<f64>> = vec![vec![1.0; letters.len()], vec![0.5; letters.len()]];
    let mut pows: Vec<(&parser::Expr, &parser::Expr)> = Vec::new();
    collect_pows(model, &mut pows);
    let pos = |l: &str| letters.iter().position(|x| x == l);
    for (base, exp) in &pows {
        let exp_has_x = mentions_x(exp);
        // Power shape `x^letter`: log-log linearization when all x, y > 0.
        if matches!(&**base, parser::Expr::Var(ref v) if v == "x") {
            if let parser::Expr::Var(g) = &**exp {
                if is_model_letter(g) {
                    if let Some(gi) = pos(g) {
                        if let Some(ai) = letters.iter().position(|l| l != g) {
                            if pts.iter().all(|&(x, y)| x > 0.0 && y > 0.0) {
                                let lx: Vec<f64> = pts.iter().map(|p| p.0.ln()).collect();
                                let ly: Vec<f64> = pts.iter().map(|p| p.1.ln()).collect();
                                if let Some(c) = fit_line(&lx, &ly) {
                                    let mut s = vec![1.0; letters.len()];
                                    s[ai] = c[0].exp();
                                    s[gi] = c[1];
                                    starts.push(s);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Exponential shape `letter^exp(x)`: log-linearization when all
        // y > 0 and the base is a coefficient letter.
        if exp_has_x && !matches!(&**base, parser::Expr::Var(ref v) if v == "x") {
            if let parser::Expr::Var(ref bl) = **base {
                if is_model_letter(bl) {
                    if let Some(bi) = pos(bl) {
                        if let Some(ai) = letters.iter().position(|l| l != bl) {
                            if pts.iter().all(|&(_, y)| y > 0.0) {
                                let ly: Vec<f64> = pts.iter().map(|p| p.1.ln()).collect();
                                let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
                                if let Some(c) = fit_line(&xs, &ly) {
                                    let mut s = vec![1.0; letters.len()];
                                    s[ai] = c[0].exp();
                                    s[bi] = c[1].exp();
                                    starts.push(s);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let (best_sse, best_params) = nelder_mead(&mut sse, &starts);
    if !best_sse.is_finite() {
        return None;
    }
    // Rebuild the model with the fitted numbers in place of the letters.
    let mut map = HashMap::new();
    for (l, v) in letters.iter().zip(best_params.iter()) {
        map.insert(l.clone(), *v);
    }
    let params: Vec<(String, f64)> = letters
        .iter()
        .zip(best_params.iter())
        .map(|(l, v)| (l.clone(), *v))
        .collect();
    Some((parser::subst_params(model, &map), params))
}

/// Nelder-Mead simplex minimization (derivative-free; standard reflection /
/// expansion / contraction / shrink). `f` returns +inf for parameter vectors
/// it cannot evaluate. Tries each start and keeps the overall best vertex.
fn nelder_mead(f: &mut impl FnMut(&[f64]) -> f64, starts: &[Vec<f64>]) -> (f64, Vec<f64>) {
    let mut best: Option<(f64, Vec<f64>)> = None;
    for start in starts {
        if start.is_empty() || start.iter().any(|v| !v.is_finite()) {
            continue;
        }
        let n = start.len();
        // Simplex of n+1 vertices: (SSE, params), worst sorted last.
        let mut simplex: Vec<(f64, Vec<f64>)> = Vec::with_capacity(n + 1);
        simplex.push((f(start), start.clone()));
        for i in 0..n {
            let mut v = start.clone();
            // Relative step with an absolute floor so growth rates near 1
            // still move.
            v[i] += (0.25 * start[i].abs()).max(0.05);
            simplex.push((f(&v), v));
        }
        for _ in 0..800 {
            simplex.sort_by(|a, b| a.0.total_cmp(&b.0));
            let f_best = simplex[0].0;
            let f_second_worst = simplex[n - 1].0;
            let f_worst = simplex[n].0;
            // Convergence: SSE spread collapsed AND the simplex shrank.
            let scale = 1.0 + simplex[0].1.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let mut diam = 0.0f64;
            for i in 0..=n {
                for j in i + 1..=n {
                    let d2: f64 = (0..n)
                        .map(|k| (simplex[i].1[k] - simplex[j].1[k]).powi(2))
                        .sum();
                    diam = diam.max(d2);
                }
            }
            if (f_worst - f_best) <= 1e-9 * (1.0 + f_best.abs()) && diam.sqrt() <= 1e-7 * scale {
                break;
            }
            // Centroid of all vertices except the worst.
            let centroid: Vec<f64> = (0..n)
                .map(|k| simplex[..n].iter().map(|v| v.1[k]).sum::<f64>() / n as f64)
                .collect();
            let reflect: Vec<f64> = (0..n)
                .map(|k| centroid[k] + (centroid[k] - simplex[n].1[k]))
                .collect();
            let fr = f(&reflect);
            let mut replacement: Option<(f64, Vec<f64>)> = None;
            let mut shrink = false;
            if fr < f_best {
                // Expansion.
                let exp: Vec<f64> = (0..n)
                    .map(|k| centroid[k] + 2.0 * (reflect[k] - centroid[k]))
                    .collect();
                let fe = f(&exp);
                replacement = Some(if fe <= fr { (fe, exp) } else { (fr, reflect) });
            } else if fr < f_second_worst {
                replacement = Some((fr, reflect));
            } else if fr < f_worst {
                // Outside contraction.
                let contr: Vec<f64> = (0..n)
                    .map(|k| centroid[k] + 0.5 * (reflect[k] - centroid[k]))
                    .collect();
                let fc = f(&contr);
                if fc < f_worst {
                    replacement = Some((fc, contr));
                } else {
                    shrink = true;
                }
            } else {
                // Inside contraction.
                let contr: Vec<f64> = (0..n)
                    .map(|k| centroid[k] + 0.5 * (simplex[n].1[k] - centroid[k]))
                    .collect();
                let fc = f(&contr);
                if fc < f_worst {
                    replacement = Some((fc, contr));
                } else {
                    shrink = true;
                }
            }
            if shrink {
                let (best_sse, best_v) = (simplex[0].0, simplex[0].1.clone());
                let rows = std::mem::take(&mut simplex);
                simplex.clear();
                simplex.push((best_sse, best_v.clone()));
                for (_, v) in rows.into_iter().skip(1) {
                    let v2: Vec<f64> = (0..n)
                        .map(|k| best_v[k] + 0.5 * (v[k] - best_v[k]))
                        .collect();
                    simplex.push((f(&v2), v2));
                }
            } else if let Some(v) = replacement {
                simplex.pop();
                simplex.push(v);
            }
        }
        simplex.sort_by(|a, b| a.0.total_cmp(&b.0));
        if best.as_ref().is_none_or(|(b_sse, _)| simplex[0].0 < *b_sse) {
            best = Some((simplex[0].0, simplex[0].1.clone()));
        }
    }
    best.unwrap_or((f64::INFINITY, Vec::new()))
}

/// The M4 polynomial path: normal equations over the model's x-degree.
/// Used only for letterless models (`y~x^2`); params are named `c0..cn`
/// in ascending power order.
fn fit_regression_poly(
    model: &parser::Expr,
    data: &[(f64, f64)],
) -> Option<(parser::Expr, Vec<(String, f64)>)> {
    use parser::Expr;
    if data.len() < 2 {
        return None;
    }
    let degree = model_degree(model);
    let n = degree + 1; // number of coefficients
    if data.len() < n {
        return None;
    }
    // Normal equations: (M^T M) c = M^T y with M[i][k] = x_i^k.
    let mut ata = vec![vec![0.0; n]; n];
    let mut aty = vec![0.0; n];
    for &(x, y) in data {
        let mut powers = Vec::with_capacity(n);
        let mut p = 1.0;
        for _ in 0..n {
            powers.push(p);
            p *= x;
        }
        for (j, wj) in powers.iter().enumerate() {
            aty[j] += wj * y;
            for (k, wk) in powers.iter().enumerate() {
                ata[j][k] += wj * wk;
            }
        }
    }
    let coeffs = solve_linear(ata, aty)?;
    // Build the fitted polynomial expression.
    let mut fitted = Expr::Num(coeffs[0]);
    for (k, coef) in coeffs.iter().enumerate().skip(1) {
        let basis = if k == 1 {
            Expr::Var("x".into())
        } else {
            Expr::Pow(
                Box::new(Expr::Var("x".into())),
                Box::new(Expr::Num(k as f64)),
            )
        };
        fitted = Expr::Add(
            Box::new(fitted),
            Box::new(Expr::Mul(Box::new(Expr::Num(*coef)), Box::new(basis))),
        );
    }
    // Params named c0..cn in ascending power order.
    let params: Vec<(String, f64)> = coeffs
        .iter()
        .enumerate()
        .map(|(k, c)| (format!("c{k}"), *c))
        .collect();
    Some((fitted, params))
}

/// Solve `a x = b` by Gaussian elimination with partial pivoting.
/// `None` when the system is (near-)singular.
fn solve_linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = a.len();
    for col in 0..n {
        // Partial pivot: largest magnitude in this column.
        let pivot = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..n {
            let factor = a[row][col] / a[col][col];
            for k in col..n {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }
    // Back substitution.
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let mut sum = b[row];
        for k in row + 1..n {
            sum -= a[row][k] * x[k];
        }
        x[row] = sum / a[row][row];
    }
    Some(x)
}

/// M4: draw root (◇) and intersection (◆) markers for the visible explicit
/// curves. Skipped when there are more than eight explicit curves (the
/// pairwise scan is quadratic); roots are capped per curve, intersections
/// per pair.
fn draw_analysis_markers(buf: &mut Buffer, inner: Rect, vp: &Viewport, app: &App) {
    const MAX_CURVES: usize = 8;
    const MAX_MARKS: usize = 8;
    let explicit: Vec<(&Curve, &parser::Expr)> = app
        .curves
        .iter()
        .filter(|c| c.visible)
        // Bare constant values are not functions on the graph — no
        // roots/extrema/intersections for them, matching the plot skip.
        // Declared forms (`y = 3`) participate like any other curve.
        .filter(|c| !c.is_bare_value())
        .filter_map(|c| match &c.kind {
            parser::Parsed::Explicit(e) => Some((c, e)),
            _ => None,
        })
        .collect();
    if explicit.is_empty() || explicit.len() > MAX_CURVES {
        return;
    }
    // Roots: sign changes of each curve against y = 0. Extrema: interior
    // samples above/below both neighbours, refined by ternary search.
    for (curve, expr) in &explicit {
        let expr = *expr;
        let roots = find_roots(|x| parser::eval(expr, x), vp.x_min, vp.x_max, MAX_MARKS);
        for x in roots {
            if vp.on_screen(x, 0.0) {
                draw_marker(
                    buf,
                    inner,
                    vp,
                    x,
                    0.0,
                    marker_glyphs(app.markers_ascii)[0],
                    Style::default().fg(curve.color),
                );
            }
        }
        for (x, y, is_max) in find_extrema(|x| parser::eval(expr, x), vp.x_min, vp.x_max, MAX_MARKS)
        {
            if vp.on_screen(x, y) {
                let glyph = marker_glyphs(app.markers_ascii)[if is_max { 4 } else { 5 }];
                draw_marker(
                    buf,
                    inner,
                    vp,
                    x,
                    y,
                    glyph,
                    Style::default().fg(curve.color),
                );
            }
        }
    }
    // Intersections: pairwise sign changes of f - g.
    for (i, (ca, ea)) in explicit.iter().enumerate() {
        for (cb, eb) in &explicit[i + 1..] {
            let ea = *ea;
            let eb = *eb;
            let xs = find_intersections(
                |x| parser::eval(ea, x),
                |x| parser::eval(eb, x),
                vp.x_min,
                vp.x_max,
                MAX_MARKS,
            );
            for x in xs {
                let y = parser::eval(ea, x);
                if vp.on_screen(x, y) {
                    draw_marker(
                        buf,
                        inner,
                        vp,
                        x,
                        y,
                        marker_glyphs(app.markers_ascii)[1],
                        Style::default().fg(ca.color),
                    );
                }
            }
            let _ = cb;
        }
    }
}

/// Faint graph-paper grid with brighter axes (Desmos-like). On a log axis
/// the major lines sit at integer exponents (thinned to [`log_grid_step`]
/// when zoomed way out); there is no zero line to highlight, so log-axis
/// lines all use the faint grid style.
fn draw_grid(buf: &mut Buffer, inner: Rect, vp: &Viewport) {
    let grid = Style::default().fg(GRID_COLOR);
    let axis = Style::default().fg(AXIS_COLOR);
    // Log-axis minor subdivisions (Desmos-style structure): when the
    // visible exponent span is narrow (≤ 6 decades), each decade gets
    // faint minor lines at 2·10^k … 9·10^k so log scales read as
    // structured rather than empty. Wide spans skip them to stay clean.
    // The minor pass runs before the major pass, so major glyphs
    // overwrite at crossings and keep the majors crisp.
    const MINOR_DECADE_SPAN: f64 = 6.0;
    if vp.log_x() && vp.x_span() <= MINOR_DECADE_SPAN {
        draw_log_minor_x(buf, inner, vp, grid);
    }
    if vp.log_y() && vp.y_span() <= MINOR_DECADE_SPAN {
        draw_log_minor_y(buf, inner, vp, grid);
    }
    if vp.log_x() {
        let step = log_grid_step(vp.x_span());
        let mut gx = (vp.x_min / step).ceil() * step;
        while gx <= vp.x_max {
            // gx is an exponent; map through 10^gx so the canonical world
            // mapper places the line.
            let col = vp.world_to_cell_x(inner, vp.plot_to_world_x(gx));
            for row in inner.y..inner.y + inner.height {
                if let Some(cell) = buf.cell_mut((inner.x + col, row)) {
                    cell.set_char('│');
                    paint_cell(cell, grid);
                }
            }
            gx += step;
        }
    } else {
        let step_x = grid_step(vp.x_span());
        let mut gx = (vp.x_min / step_x).ceil() * step_x;
        while gx <= vp.x_max {
            let col = vp.world_to_cell_x(inner, gx);
            let style = if gx.abs() < step_x * 1e-6 { axis } else { grid };
            for row in inner.y..inner.y + inner.height {
                if let Some(cell) = buf.cell_mut((inner.x + col, row)) {
                    cell.set_char('│');
                    paint_cell(cell, style);
                }
            }
            gx += step_x;
        }
    }
    if vp.log_y() {
        let step = log_grid_step(vp.y_span());
        let mut gy = (vp.y_min / step).ceil() * step;
        while gy <= vp.y_max {
            let row = vp.world_to_cell_y(inner, vp.plot_to_world_y(gy));
            for col in inner.x..inner.x + inner.width {
                if let Some(cell) = buf.cell_mut((col, inner.y + row)) {
                    // Crisp crossings (same rule as the linear pass): keep
                    // vertical lines alive through the intersection.
                    let crosses = cell.symbol() == "│";
                    cell.set_char(if crosses { '┼' } else { '─' });
                    let style = if crosses && cell.fg == AXIS_COLOR {
                        axis
                    } else {
                        grid
                    };
                    paint_cell(cell, style);
                }
            }
            gy += step;
        }
    } else {
        let step_y = grid_step(vp.y_span());
        let mut gy = (vp.y_min / step_y).ceil() * step_y;
        while gy <= vp.y_max {
            let row = vp.world_to_cell_y(inner, gy);
            let is_axis = gy.abs() < step_y * 1e-6;
            for col in inner.x..inner.x + inner.width {
                if let Some(cell) = buf.cell_mut((col, inner.y + row)) {
                    // Crisp crossings: a horizontal '─' would overwrite the
                    // vertical grid lines (and the y-axis), leaving gaps.
                    // Upgrade the cell to '┼' instead; axis colour wins when
                    // either side is an axis.
                    let crosses = cell.symbol() == "│";
                    cell.set_char(if crosses { '┼' } else { '─' });
                    let style = if is_axis || (crosses && cell.fg == AXIS_COLOR) {
                        axis
                    } else {
                        grid
                    };
                    paint_cell(cell, style);
                }
            }
            gy += step_y;
        }
    }
}

/// Faint minor decade subdivisions on a log x axis (Desmos-style
/// structure): vertical '┆' at exponents `k + log10(m)`, `m` in 2..=9,
/// restricted to the visible span. Runs before the major pass, so major
/// glyphs overwrite them at crossings and stay crisp.
fn draw_log_minor_x(buf: &mut Buffer, inner: Rect, vp: &Viewport, style: Style) {
    for k in (vp.x_min.floor() as i64)..=(vp.x_max.ceil() as i64) {
        for m in 2..=9 {
            let e = k as f64 + (m as f64).log10();
            if e < vp.x_min || e > vp.x_max {
                continue;
            }
            let col = vp.world_to_cell_x(inner, vp.plot_to_world_x(e));
            for row in inner.y..inner.y + inner.height {
                if let Some(cell) = buf.cell_mut((inner.x + col, row)) {
                    cell.set_char('┆');
                    paint_cell(cell, style);
                }
            }
        }
    }
}

/// Horizontal counterpart of [`draw_log_minor_x`]: '┈' at exponents
/// `k + log10(m)` on a log y axis.
fn draw_log_minor_y(buf: &mut Buffer, inner: Rect, vp: &Viewport, style: Style) {
    for k in (vp.y_min.floor() as i64)..=(vp.y_max.ceil() as i64) {
        for m in 2..=9 {
            let e = k as f64 + (m as f64).log10();
            if e < vp.y_min || e > vp.y_max {
                continue;
            }
            let row = vp.world_to_cell_y(inner, vp.plot_to_world_y(e));
            for col in inner.x..inner.x + inner.width {
                if let Some(cell) = buf.cell_mut((col, inner.y + row)) {
                    cell.set_char('┈');
                    paint_cell(cell, style);
                }
            }
        }
    }
}

/// Step between major grid lines / tick labels on a log axis: one decade
/// normally, thinned to the 1-2-5 [`grid_step`] when the visible exponent
/// span is large enough (zoomed way out) that decades would crowd.
fn log_grid_step(span: f64) -> f64 {
    if span <= 12.0 {
        1.0
    } else {
        grid_step(span)
    }
}

/// Compact label for the decade tick at exponent `k` on a log axis:
/// `fmt_num(10^k)` while the value reads naturally (`-3 <= k <= 5`),
/// scientific `1eK` beyond that (Desmos-style).
fn log_tick_label(k: f64) -> String {
    let ki = k.round() as i64;
    if (-3..=5).contains(&ki) {
        fmt_num(10f64.powf(ki as f64))
    } else {
        format!("1e{}", ki)
    }
}

/// Braille dot bits within a character cell (2 columns x 4 rows of dots).
/// Dot *n* has bit value `1 << (n-1)`; the cell layout is
///
/// ```text
/// 1 4      row 0
/// 2 5      row 1
/// 3 6      row 2
/// 7 8      row 3
/// ```
///
/// Curves rasterize into these 8 sub-cells per character, giving 8x the
/// vertical resolution of the old quadrant-block glyphs: thin, smooth,
/// readable strokes instead of chunky blocks.
const BRAILLE_ROW0_L: u8 = 0x01; // dot 1
const BRAILLE_ROW0_R: u8 = 0x08; // dot 4
const BRAILLE_ROW1_L: u8 = 0x02; // dot 2
const BRAILLE_ROW1_R: u8 = 0x10; // dot 5
const BRAILLE_ROW2_L: u8 = 0x04; // dot 3
const BRAILLE_ROW2_R: u8 = 0x20; // dot 6
const BRAILLE_ROW3_L: u8 = 0x40; // dot 7
const BRAILLE_ROW3_R: u8 = 0x80; // dot 8

/// Braille glyph for a dot-coverage mask (U+2800 base).
fn braille_glyph(mask: u8) -> char {
    char::from_u32(0x2800 + u32::from(mask)).unwrap_or(' ')
}

/// Parameter range for polar/parametric curves: theta, t in [-4pi, 4pi].
const PARAM_RANGE: f64 = 4.0 * std::f64::consts::PI;
/// Samples along the parameter for polar/parametric curves.
const PARAM_SAMPLES: usize = 1440;

/// Rasterize a series of world-space points into `buf`: clip each segment,
/// break at non-finite values and asymptote-sized jumps, and paint the
/// per-cell braille dot coverage (thin smooth strokes, 8 sub-cells per
/// character).
fn rasterize_series(
    buf: &mut Buffer,
    inner: Rect,
    vp: &Viewport,
    color: Color,
    points: impl Iterator<Item = (f64, f64)>,
) {
    let jump_limit = vp.y_span(); // more than one screen height
    let mut coverage: BTreeMap<(u16, u16), u8> = BTreeMap::new();
    let mut prev: Option<(f64, f64)> = None;
    for (x, y) in points {
        if let Some((px, py)) = prev {
            // Asymptote/jump detection happens in plot space: on log axes
            // world y differences span decades, so compare the mapped
            // coordinates (identity on linear axes). Non-finite mapped
            // values (non-positive on a log axis) break the run.
            let (py_m, y_m) = (vp.world_to_plot_y(py), vp.world_to_plot_y(y));
            let clipped = if py_m.is_finite() && y_m.is_finite() && (y_m - py_m).abs() < jump_limit
            {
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
    let style = Style::default().fg(color);
    for (&(col, row), &mask) in &coverage {
        if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
            cell.set_char(braille_glyph(mask));
            paint_cell(cell, style);
        }
    }
}

/// Projected mesh rows (each point `(u, v, t)`: projected coordinates plus
/// the sample's normalized height) plus its bounding box
/// `(umin, vmin, umax, vmax)`.
type SurfaceMesh = (Vec<Vec<(f64, f64, f64)>>, (f64, f64, f64, f64));

/// Radians per Alt+arrow keypress when rotating a 3D surface.
const SURFACE_ROTATION_STEP: f64 = 0.15;
/// Pitch clamp (radians): past ±1.2 the surface tilts beyond edge-on and
/// the iso projection stops reading as a surface.
const SURFACE_PITCH_LIMIT: f64 = 1.2;

/// Catppuccin Mocha accent stops for the surface height ramp, sampled low
/// → high: blue → teal → peach → red.
const SURFACE_RAMP: [(f64, [u8; 3]); 4] = [
    (0.0, [137, 180, 250]),       // blue  #89b4fa
    (1.0 / 3.0, [148, 226, 213]), // teal  #94e2d5
    (2.0 / 3.0, [250, 179, 135]), // peach #fab387
    (1.0, [243, 139, 168]),       // red   #f38ba8
];

/// Smooth height gradient for surface shading: piecewise-linear RGB
/// interpolation across [`SURFACE_RAMP`], `t` clamped to [0, 1].
fn surface_height_color(t: f64) -> Color {
    let t = t.clamp(0.0, 1.0);
    for w in SURFACE_RAMP.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            let f = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
            let mix =
                |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * f).round() as u8;
            return Color::Rgb(mix(c0[0], c1[0]), mix(c0[1], c1[1]), mix(c0[2], c1[2]));
        }
    }
    Color::Rgb(243, 139, 168) // unreachable: the last stop covers t == 1.0
}

/// Surface stroke glyph by normalized height: denser dots read as higher
/// elevation (∙ low → • mid → ● high). ASCII mode keeps the light middle
/// dot, which every font has.
fn surface_glyph(t: f64, ascii: bool) -> char {
    if ascii {
        '·'
    } else if t < 1.0 / 3.0 {
        '∙'
    } else if t < 2.0 / 3.0 {
        '•'
    } else {
        '●'
    }
}

/// M6 isometric surface mesh: sample `z = f(x, y)` on an `(nx+1) x (ny+1)`
/// grid spanning the viewport's x/y domain, spin the samples around the
/// domain center by `yaw` (Alt+Left/Right), tilt them toward the viewer by
/// `pitch` (Alt+Up/Down), then project isometrically —
/// `u = (x' - y') cos30°`, `v = (x' + y')/2 - z'` (v grows downward, z
/// lifts). Each projected point carries its normalized height
/// `t = (z - z_min) / (z_max - z_min)` in [0, 1] (0.5 when the surface is
/// flat) for the color/glyph ramp. Undefined samples stay NaN and split
/// the grid lines. Returns the mesh lines (constant-y rows first, then
/// constant-x columns) plus the bounding box of the finite projections.
fn surface_mesh(
    expr: &parser::Expr,
    vp: &Viewport,
    nx: usize,
    ny: usize,
    yaw: f64,
    pitch: f64,
) -> SurfaceMesh {
    const COS30: f64 = 0.8660254037844387; // cos(30°) = sqrt(3)/2
    let n = (nx + 1) * (ny + 1);
    let cx = (vp.x_min + vp.x_max) / 2.0;
    let cy = (vp.y_min + vp.y_max) / 2.0;
    // Sample z first: the height ramp normalizes against the full z range,
    // which is only known once every sample is evaluated.
    let mut zs = vec![f64::NAN; n];
    let mut zmin = f64::INFINITY;
    let mut zmax = f64::NEG_INFINITY;
    for j in 0..=ny {
        let y = vp.y_min + vp.y_span() * (j as f64) / (ny as f64);
        for i in 0..=nx {
            let x = vp.x_min + vp.x_span() * (i as f64) / (nx as f64);
            let z = parser::eval2(expr, x, y);
            if z.is_finite() {
                zs[j * (nx + 1) + i] = z;
                zmin = zmin.min(z);
                zmax = zmax.max(z);
            }
        }
    }
    let zspan = zmax - zmin;
    let (cos_yaw, sin_yaw) = (yaw.cos(), yaw.sin());
    let (cos_pitch, sin_pitch) = (pitch.cos(), pitch.sin());
    let mut proj = vec![(f64::NAN, f64::NAN, f64::NAN); n];
    let mut umin = f64::INFINITY;
    let mut vmin = f64::INFINITY;
    let mut umax = f64::NEG_INFINITY;
    let mut vmax = f64::NEG_INFINITY;
    for j in 0..=ny {
        let y = vp.y_min + vp.y_span() * (j as f64) / (ny as f64);
        for i in 0..=nx {
            let z = zs[j * (nx + 1) + i];
            if !z.is_finite() {
                continue;
            }
            let x = vp.x_min + vp.x_span() * (i as f64) / (nx as f64);
            // Yaw: spin the sample around the domain center in the xy-plane.
            let dx = x - cx;
            let dy = y - cy;
            let rx = dx * cos_yaw - dy * sin_yaw;
            let ry = dx * sin_yaw + dy * cos_yaw;
            // Pitch: tilt around the screen-horizontal axis, mixing y and z.
            let ry2 = ry * cos_pitch - z * sin_pitch;
            let z2 = ry * sin_pitch + z * cos_pitch;
            let u = (rx - ry2) * COS30;
            let v = (rx + ry2) * 0.5 - z2;
            let t = if zspan > 0.0 { (z - zmin) / zspan } else { 0.5 };
            proj[j * (nx + 1) + i] = (u, v, t);
            umin = umin.min(u);
            umax = umax.max(u);
            vmin = vmin.min(v);
            vmax = vmax.max(v);
        }
    }
    let mut grid: Vec<Vec<(f64, f64, f64)>> = Vec::with_capacity(nx + ny + 2);
    for j in 0..=ny {
        grid.push((0..=nx).map(|i| proj[j * (nx + 1) + i]).collect());
    }
    for i in 0..=nx {
        grid.push((0..=ny).map(|j| proj[j * (nx + 1) + i]).collect());
    }
    (grid, (umin, vmin, umax, vmax))
}

/// Plot every visible curve into `buf` within the plot area `inner`:
/// explicit curves sample along x, polar/parametric curves sample over
/// theta, t in [-4pi, 4pi], implicit curves use marching squares,
/// inequalities shade their region plus a (dashed when strict) boundary,
/// and points render as labeled markers. `{...}` restrictions mask samples.
fn plot_curves(buf: &mut Buffer, inner: Rect, app: &App) {
    let vp = &app.viewport;
    // Interactive-precision guard: during an active drag or slider
    // animation, switch to fast evaluation (coarse Simpson integrals) and
    // 1-sample-per-column x sampling so panning stays responsive on
    // `int(...)`-heavy and multi-curve plots. The flag is reset before
    // returning (see the end of this function).
    let interactive = app.interactive_precision();
    parser::set_fast_eval(interactive);
    // Pass 1: every inequality's shaded region goes down first, so fills
    // never block curves, boundaries, or markers drawn on top (Desmos
    // layering: fills are background, lines are foreground). Overlapping
    // fills stack in list order.
    shade_inequality_regions(buf, inner, app);
    // Part 4: definite-integral area shading goes down with the inequality
    // fills — same background layer, so strokes and markers draw on top.
    shade_definite_integrals(buf, inner, app);
    let x_samples = if interactive {
        usize::from(inner.width) // 1 sample per column while dragging
    } else {
        usize::from(inner.width) * 3
    };
    let param_samples = if interactive {
        360 // coarse sweep while dragging/animating
    } else {
        PARAM_SAMPLES
    };
    for curve in app.curves.iter().filter(|c| c.visible) {
        // Bare constant VALUES (definite integrals, numeric sums) are
        // numbers, not functions: the sidebar shows their "= value" and
        // the plot stays clean — no flat line to hunt for the answer on.
        // Declared forms (`y = 3`) are functions and draw the line.
        if curve.is_bare_value() {
            continue;
        }
        let (kind, restriction, domain) = curve_parts(&curve.kind);
        match kind {
            parser::Parsed::Point(..) => {
                if let Some((x, y)) = curve.as_point() {
                    let text = format!("({}, {})", fmt_num(x), fmt_num(y));
                    let marker = DotLabel {
                        x,
                        y,
                        dot: Style::default().fg(curve.color).bg(app.theme.canvas()),
                        text: &text,
                        label: Style::default()
                            .fg(curve.color)
                            .bg(app.theme.canvas())
                            .add_modifier(Modifier::BOLD),
                    };
                    draw_dot_label(buf, inner, vp, &marker, marker_glyphs(app.markers_ascii)[2]);
                }
            }
            parser::Parsed::PointList(pts) => {
                // M6 point list: static scatter dots (unlabeled — imported
                // data, not annotated coordinates), capped like data lists.
                for (px, py) in pts.iter().take(10_000) {
                    let (x, y) = (parser::eval(px, 0.0), parser::eval(py, 0.0));
                    if !(x.is_finite() && y.is_finite()) || !vp.on_screen(x, y) {
                        continue;
                    }
                    draw_marker(
                        buf,
                        inner,
                        vp,
                        x,
                        y,
                        marker_glyphs(app.markers_ascii)[2],
                        Style::default().fg(curve.color).bg(app.theme.canvas()),
                    );
                }
            }
            parser::Parsed::Implicit(expr) => {
                let f = |x: f64, y: f64| parser::eval2(expr, x, y);
                let segments = marching_squares(&f, vp, inner);
                let points = segment_points(&segments, restriction);
                rasterize_series(buf, inner, vp, curve.color, points.into_iter());
            }
            parser::Parsed::Inequality(lhs, op, rhs) => {
                // The region fill was painted in pass 1 (shade_inequality_regions);
                // here we only draw the boundary. F = lhs - rhs = 0; strict
                // inequalities draw a dashed (gapped) boundary, non-strict
                // a solid one.
                let f_expr = parser::Expr::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()));
                let f = |x: f64, y: f64| parser::eval2(&f_expr, x, y);
                let segments = marching_squares(&f, vp, inner);
                let dashed = matches!(op, parser::CmpOp::Lt | parser::CmpOp::Gt);
                let points = if dashed {
                    // Dash by arc length: 2 cells on, 2 cells off.
                    let cell = (vp.x_span() / f64::from(inner.width)
                        + vp.y_span() / f64::from(inner.height))
                        / 2.0;
                    dashed_points(&segments, restriction, 2.0 * cell, 4.0 * cell)
                } else {
                    segment_points(&segments, restriction)
                };
                rasterize_series(buf, inner, vp, curve.color, points.into_iter());
            }
            parser::Parsed::List(values) => {
                // M4 data list: dots at x = 1..n (unlabeled — the cloud is
                // regression fodder, not annotated coordinates).
                for (i, v) in values.iter().take(10_000).enumerate() {
                    let (x, y) = (i as f64 + 1.0, *v);
                    if vp.on_screen(x, y) {
                        draw_marker(
                            buf,
                            inner,
                            vp,
                            x,
                            y,
                            marker_glyphs(app.markers_ascii)[2],
                            Style::default().fg(curve.color).bg(app.theme.canvas()),
                        );
                    }
                }
            }
            parser::Parsed::Regression(model) => {
                // M4: fit the most recent visible data list or point list
                // and draw the fitted curve over the data's x range.
                // Reuse the per-curve fit cache (refreshed by render);
                // headless callers fall back to fitting on demand.
                let Some(data) = latest_regression_data(app) else {
                    continue;
                };
                let fitted = curve
                    .fit_cache
                    .as_ref()
                    .map(|(_, f)| f.expr.clone())
                    .or_else(|| fit_regression(model, &data));
                let Some(fitted) = fitted else {
                    continue;
                };
                let x_min = data.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                let x_max = data.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                if !(x_min.is_finite() && x_max.is_finite()) || x_max <= x_min {
                    continue;
                }
                let samples = (usize::from(inner.width) * 2).clamp(64, 512);
                let step = (x_max - x_min) / samples as f64;
                let points: Vec<(f64, f64)> = (0..=samples)
                    .map(|i| {
                        let x = x_min + step * i as f64;
                        let y = parser::eval(&fitted, x);
                        match restriction {
                            Some(c) if !c.holds(x, y) || !y.is_finite() => (f64::NAN, f64::NAN),
                            _ => (x, y),
                        }
                    })
                    .collect();
                rasterize_series(buf, inner, vp, curve.color, points.into_iter());
                if app.show_residuals {
                    // Residual overlay (Shift+E): (x_i, y_i - y_hat(x_i))
                    // for every data point, in the curve's color.
                    let glyph = if app.markers_ascii { 'x' } else { '×' };
                    let style = Style::default().fg(curve.color).bg(app.theme.canvas());
                    for &(x, y) in &data {
                        let r = y - parser::eval(&fitted, x);
                        if r.is_finite() && vp.on_screen(x, r) {
                            draw_marker(buf, inner, vp, x, r, glyph, style);
                        }
                    }
                }
            }
            parser::Parsed::Surface(expr) => {
                // M6 isometric 3D: sample z = f(x, y) over the viewport's
                // x/y domain, project isometrically, and draw the wireframe
                // mesh. The projection is scaled uniformly (with the 2:1
                // cell aspect compensated) and centered, so pan/zoom
                // re-domain the surface while the iso angles stay true.
                let w = usize::from(inner.width);
                let h = usize::from(inner.height);
                if w < 4 || h < 4 {
                    continue;
                }
                let nx = (w / 3).clamp(12, 48);
                let ny = (h / 5).clamp(8, 32);
                let (lines, (umin, vmin, umax, vmax)) =
                    surface_mesh(expr, vp, nx, ny, app.surface_yaw, app.surface_pitch);
                let du = umax - umin;
                let dv = vmax - vmin;
                if !(du.is_finite() && dv.is_finite()) || du <= 0.0 || dv <= 0.0 {
                    continue; // all-NaN or degenerate surface
                }
                // Fit the projected bbox onto the plot rect — the same
                // per-axis fill the 2D renderer uses, so surfaces with
                // extreme z ranges still read clearly.
                let su = (w as f64 - 1.0) / du;
                let sv = (h as f64 - 1.0) / dv;
                // Height-shaded strokes: every cell takes the ramp color
                // and glyph of its own interpolated position between the
                // segment's endpoints (Part 2 polish), so elevation reads
                // smoothly along the stroke through the Mocha blue → red
                // ramp instead of stepping once per segment.
                let canvas = app.theme.canvas();
                for line in &lines {
                    for pair in line.windows(2) {
                        let [(u0, v0, t0), (u1, v1, t1)] = pair else {
                            continue;
                        };
                        if !(u0.is_finite() && v0.is_finite() && u1.is_finite() && v1.is_finite()) {
                            continue; // hole in the surface splits the run
                        }
                        let c0 = (u0 - umin) * su;
                        let r0 = (v0 - vmin) * sv;
                        let c1 = (u1 - umin) * su;
                        let r1 = (v1 - vmin) * sv;
                        let steps = (c1 - c0).abs().max((r1 - r0).abs()).ceil().max(1.0) as usize;
                        for step in 0..=steps {
                            let f = step as f64 / steps as f64;
                            // Per-cell ramp value: linear interpolation of
                            // the endpoint normalized heights.
                            let t_cell = t0 + (t1 - t0) * f;
                            let style =
                                Style::default().fg(surface_height_color(t_cell)).bg(canvas);
                            let glyph = surface_glyph(t_cell, app.markers_ascii);
                            let col = (c0 + (c1 - c0) * f).round() as i64;
                            let row = (r0 + (r1 - r0) * f).round() as i64;
                            if col < 0 || row < 0 || col >= w as i64 || row >= h as i64 {
                                continue;
                            }
                            if let Some(cell) =
                                buf.cell_mut((inner.x + col as u16, inner.y + row as u16))
                            {
                                cell.set_char(glyph);
                                paint_cell(cell, style);
                            }
                        }
                    }
                }
            }
            kind => {
                let points: Box<dyn Iterator<Item = (f64, f64)>> = match kind {
                    parser::Parsed::Explicit(expr) => Box::new((0..=x_samples).map(|i| {
                        // Sample uniformly in plot space, then map to world:
                        // on log axes the viewport stores exponents, so
                        // x = 10^px spreads decades evenly across the screen.
                        let px = vp.x_min + vp.x_span() * (i as f64) / (x_samples as f64);
                        let x = vp.plot_to_world_x(px);
                        let y = parser::eval(expr, x);
                        match restriction {
                            Some(c) if !c.holds(x, y) => (f64::NAN, f64::NAN),
                            _ => (x, y),
                        }
                    })),
                    parser::Parsed::Polar(expr) => {
                        let (t_min, t_max) = domain.unwrap_or((-PARAM_RANGE, PARAM_RANGE));
                        Box::new((0..=param_samples).map(move |i| {
                            let th = t_min + (t_max - t_min) * (i as f64) / (param_samples as f64);
                            let r = parser::eval_var(expr, "theta", th);
                            let (x, y) = (r * th.cos(), r * th.sin());
                            match restriction {
                                Some(c) if !c.holds(x, y) => (f64::NAN, f64::NAN),
                                _ => (x, y),
                            }
                        }))
                    }
                    parser::Parsed::Parametric(xe, ye) => {
                        let (t_min, t_max) = domain.unwrap_or((-PARAM_RANGE, PARAM_RANGE));
                        Box::new((0..=param_samples).map(move |i| {
                            let t = t_min + (t_max - t_min) * (i as f64) / (param_samples as f64);
                            let (x, y) =
                                (parser::eval_var(xe, "t", t), parser::eval_var(ye, "t", t));
                            match restriction {
                                Some(c) if !c.holds(x, y) => (f64::NAN, f64::NAN),
                                _ => (x, y),
                            }
                        }))
                    }
                    parser::Parsed::Point(..)
                    | parser::Parsed::PointList(..)
                    | parser::Parsed::Implicit(..)
                    | parser::Parsed::Inequality(..)
                    | parser::Parsed::List(..)
                    | parser::Parsed::Regression(..)
                    | parser::Parsed::Surface(..) => unreachable!("handled above"),
                    parser::Parsed::Constrained(..) | parser::Parsed::Domain(..) => {
                        unreachable!("unwrapped by curve_parts")
                    }
                };
                rasterize_series(buf, inner, vp, curve.color, points);
                // `x != c` restrictions mark removable holes with an open
                // circle at the two-sided limit position.
                if let (parser::Parsed::Explicit(expr), Some(c)) = (kind, restriction) {
                    for (lhs, op, rhs) in &c.checks {
                        if *op != parser::CmpOp::Ne {
                            continue;
                        }
                        let hole_x = match (lhs, rhs) {
                            (parser::Expr::Var(n), parser::Expr::Num(k)) if n == "x" => *k,
                            (parser::Expr::Num(k), parser::Expr::Var(n)) if n == "x" => *k,
                            _ => continue,
                        };
                        let Some(hole_y) = removable_limit(expr, hole_x, vp) else {
                            continue;
                        };
                        let on_screen = hole_x >= vp.x_min
                            && hole_x <= vp.x_max
                            && hole_y >= vp.y_min
                            && hole_y <= vp.y_max;
                        if on_screen {
                            draw_marker(
                                buf,
                                inner,
                                vp,
                                hole_x,
                                hole_y,
                                marker_glyphs(app.markers_ascii)[3],
                                Style::default().fg(curve.color).bg(app.theme.canvas()),
                            );
                        }
                    }
                }
            }
        }
    }
    // Observation markers last: data-list and point-list dots are what
    // regression fits describe, so they are redrawn after every stroke —
    // a fitted line or function later in the curve list would otherwise
    // rasterize over the data (the review's `[1,2,7,10]` + `y~mx+b` case
    // kept one of four dots visible). Redrawing a marker is idempotent.
    for curve in app.curves.iter().filter(|c| c.visible) {
        let (kind, _, _) = curve_parts(&curve.kind);
        // Intentional catch-all: only observation markers are redrawn here;
        // every other form already drew its final pixels in the loop above.
        match kind {
            parser::Parsed::List(values) => {
                for (i, v) in values.iter().take(10_000).enumerate() {
                    let (x, y) = (i as f64 + 1.0, *v);
                    if vp.on_screen(x, y) {
                        draw_marker(
                            buf,
                            inner,
                            vp,
                            x,
                            y,
                            marker_glyphs(app.markers_ascii)[2],
                            Style::default().fg(curve.color).bg(app.theme.canvas()),
                        );
                    }
                }
            }
            parser::Parsed::PointList(pts) => {
                for (px, py) in pts.iter().take(10_000) {
                    let (x, y) = (parser::eval(px, 0.0), parser::eval(py, 0.0));
                    if !(x.is_finite() && y.is_finite()) || !vp.on_screen(x, y) {
                        continue;
                    }
                    draw_marker(
                        buf,
                        inner,
                        vp,
                        x,
                        y,
                        marker_glyphs(app.markers_ascii)[2],
                        Style::default().fg(curve.color).bg(app.theme.canvas()),
                    );
                }
            }
            _ => {}
        }
    }
    // M4 analysis markers on top of the curves. Skipped during an active
    // drag: root/extremum scanning costs ~512 samples per curve, and the
    // markers reappear immediately on mouse release.
    if app.drag.is_none() {
        draw_analysis_markers(buf, inner, vp, app);
    }
    // Interactive-precision guard: always clear the fast-eval flag before
    // returning, so later code (and early returns added in future) never
    // sees a stale `true`.
    parser::set_fast_eval(false);
}

/// Split a [`parser::Parsed`] into its inner form and trailing restriction.
fn curve_parts(
    kind: &parser::Parsed,
) -> (
    &parser::Parsed,
    Option<&parser::Constraint>,
    Option<(f64, f64)>,
) {
    match kind {
        parser::Parsed::Constrained(inner, restriction) => {
            let (k, _, d) = curve_parts(inner);
            (k, Some(restriction), d)
        }
        parser::Parsed::Domain(inner, lo, hi) => {
            let (k, r, _) = curve_parts(inner);
            (k, r, Some((*lo, *hi)))
        }
        other => (other, None, None),
    }
}

/// Most recent visible regression dataset, as `(x, y)` pairs:
/// - `Parsed::List` (`[y1, y2, ...]`) maps to `x = 1..n`.
/// - `Parsed::PointList` (`[(x1, y1), ...]`) evaluates each component
///   pair and keeps the finite ones; an all-non-finite list yields no
///   data here and the search continues to older curves.
fn latest_regression_data(app: &App) -> Option<Vec<(f64, f64)>> {
    app.curves.iter().rev().find_map(|c| {
        if !c.visible {
            return None;
        }
        match &c.kind {
            parser::Parsed::List(values) => Some(
                values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (i as f64 + 1.0, *v))
                    .collect::<Vec<_>>(),
            ),
            parser::Parsed::PointList(pts) => {
                let pairs: Vec<(f64, f64)> = pts
                    .iter()
                    .map(|(px, py)| (parser::eval(px, 0.0), parser::eval(py, 0.0)))
                    .filter(|(x, y)| x.is_finite() && y.is_finite())
                    .collect();
                if pairs.is_empty() {
                    None
                } else {
                    Some(pairs)
                }
            }
            _ => None,
        }
    })
}

/// Refresh the per-curve regression fit caches (M4 readouts). Each fit is
/// keyed by the exact dataset bits it was computed from, so hover/pan
/// frames reuse the cached fit instead of re-running Nelder-Mead. Only
/// visible regression curves are refreshed; headless callers (exports)
/// fall back to fitting on demand when the cache is `None`.
fn update_regression_caches(app: &mut App) {
    let data = latest_regression_data(app);
    let key: Option<Vec<(u64, u64)>> = data
        .as_ref()
        .map(|d| d.iter().map(|&(x, y)| (x.to_bits(), y.to_bits())).collect());
    for c in app.curves.iter_mut() {
        if !c.visible {
            continue;
        }
        // Clone the model out so the borrow of `c.kind` ends before the
        // cache assignment below (models are tiny; this is per frame).
        let model = match curve_parts(&c.kind).0 {
            parser::Parsed::Regression(model) => model.clone(),
            _ => continue,
        };
        let Some(data) = data.as_ref() else {
            c.fit_cache = None;
            continue;
        };
        if c.fit_cache
            .as_ref()
            .is_some_and(|(k, _)| Some(k) == key.as_ref())
        {
            continue; // data unchanged: keep the cached fit
        }
        let fitted = fit_regression_details(&model, data);
        c.fit_cache = fitted.map(|f| (key.clone().unwrap_or_default(), f));
    }
}

/// A marching-squares boundary segment: two world-space endpoints.
type Segment = [(f64, f64); 2];

/// Marching squares: zero-crossing segments of `f` over the plot grid.
/// Samples f at cell corners, linearly interpolates the crossing on each
/// straddling edge, and resolves the two ambiguous diagonal cases (5/10)
/// with the cell-center sample. Cells touching a NaN corner are skipped.
fn marching_squares(f: &dyn Fn(f64, f64) -> f64, vp: &Viewport, inner: Rect) -> Vec<Segment> {
    let w = usize::from(inner.width);
    let h = usize::from(inner.height);
    if w == 0 || h == 0 {
        return Vec::new();
    }
    // Corner samples on a (w+1) x (h+1) lattice; row 0 is the top edge.
    let mut val = vec![f64::NAN; (w + 1) * (h + 1)];
    for j in 0..=h {
        let y = vp.y_max - vp.y_span() * (j as f64) / (h as f64);
        for i in 0..=w {
            let x = vp.x_min + vp.x_span() * (i as f64) / (w as f64);
            val[j * (w + 1) + i] = f(x, y);
        }
    }
    let at = |i: usize, j: usize| val[j * (w + 1) + i];
    let mut segments = Vec::new();
    for j in 0..h {
        for i in 0..w {
            let (tl, tr, bl, br) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
            if tl.is_nan() || tr.is_nan() || bl.is_nan() || br.is_nan() {
                continue;
            }
            // Bit flags for the positive side: 1=TL, 2=TR, 4=BR, 8=BL.
            let mut case = 0u8;
            if tl > 0.0 {
                case |= 1;
            }
            if tr > 0.0 {
                case |= 2;
            }
            if br > 0.0 {
                case |= 4;
            }
            if bl > 0.0 {
                case |= 8;
            }
            if case == 0 || case == 15 {
                continue;
            }
            // Cell edges in world coordinates.
            let x0 = vp.x_min + vp.x_span() * (i as f64) / (w as f64);
            let x1 = vp.x_min + vp.x_span() * ((i + 1) as f64) / (w as f64);
            let y0 = vp.y_max - vp.y_span() * (j as f64) / (h as f64);
            let y1 = vp.y_max - vp.y_span() * ((j + 1) as f64) / (h as f64);
            // Edge crossings by linear interpolation; only edges whose
            // endpoints straddle zero are used by each case.
            let top = || (x0 + (x1 - x0) * tl / (tl - tr), y0);
            let right = || (x1, y0 + (y1 - y0) * tr / (tr - br));
            let bottom = || (x0 + (x1 - x0) * bl / (bl - br), y1);
            let left = || (x0, y0 + (y1 - y0) * tl / (tl - bl));
            match case {
                // Single-corner cases (and their complements) cut that corner.
                1 | 14 => segments.push([left(), top()]),
                2 | 13 => segments.push([top(), right()]),
                3 | 12 => segments.push([left(), right()]),
                4 | 11 => segments.push([right(), bottom()]),
                6 | 9 => segments.push([top(), bottom()]),
                7 | 8 => segments.push([left(), bottom()]),
                // Diagonal cases: resolve with the center sample. When the
                // center matches one diagonal, that diagonal stays connected
                // and the contour isolates the other two corners.
                5 => {
                    if (tl + tr + bl + br) / 4.0 > 0.0 {
                        segments.push([top(), right()]);
                        segments.push([left(), bottom()]);
                    } else {
                        segments.push([left(), top()]);
                        segments.push([right(), bottom()]);
                    }
                }
                _ => {
                    // case 10 (TR/BL positive diagonal).
                    if (tl + tr + bl + br) / 4.0 > 0.0 {
                        segments.push([left(), top()]);
                        segments.push([right(), bottom()]);
                    } else {
                        segments.push([top(), right()]);
                        segments.push([left(), bottom()]);
                    }
                }
            }
        }
    }
    segments
}

/// Turn marching-squares segments into a rasterizable point stream: NaN
/// separators between segments, restriction filtering by midpoint.
fn segment_points(
    segments: &[Segment],
    restriction: Option<&parser::Constraint>,
) -> Vec<(f64, f64)> {
    let mut points = Vec::new();
    for seg in segments {
        if !segment_allowed(seg, restriction) {
            continue;
        }
        points.push(seg[0]);
        points.push(seg[1]);
        points.push((f64::NAN, f64::NAN)); // separator
    }
    points
}

/// Midpoint restriction filter for one marching-squares segment.
fn segment_allowed(seg: &Segment, restriction: Option<&parser::Constraint>) -> bool {
    match restriction {
        Some(c) => {
            let mid_x = (seg[0].0 + seg[1].0) / 2.0;
            let mid_y = (seg[0].1 + seg[1].1) / 2.0;
            c.holds(mid_x, mid_y)
        }
        None => true,
    }
}

/// Dashed boundary stream (strict inequalities): chain segments into
/// polylines — adjacent cells compute identical edge crossings, so
/// endpoints match exactly — then resample each polyline at a fine step
/// and keep only the runs where `arc_length mod period < dash`, with NaN
/// between dashes.
fn dashed_points(
    segments: &[Segment],
    restriction: Option<&parser::Constraint>,
    dash: f64,
    period: f64,
) -> Vec<(f64, f64)> {
    use std::collections::HashMap;
    let key = |p: (f64, f64)| (p.0.to_bits(), p.1.to_bits());
    let mut by_end: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
    for (idx, seg) in segments.iter().enumerate() {
        if !segment_allowed(seg, restriction) {
            continue;
        }
        by_end.entry(key(seg[0])).or_default().push(idx);
        by_end.entry(key(seg[1])).or_default().push(idx);
    }
    let mut used = vec![false; segments.len()];
    let mut points = Vec::new();
    let step = dash / 4.0;
    for start in 0..segments.len() {
        if used[start] || !segment_allowed(&segments[start], restriction) {
            continue;
        }
        used[start] = true;
        // Extend the polyline forward and backward from the seed segment.
        let mut path: Vec<(f64, f64)> = vec![segments[start][0], segments[start][1]];
        loop {
            let last = *path.last().unwrap();
            let next = by_end
                .get(&key(last))
                .and_then(|ids| ids.iter().copied().find(|id| !used[*id]));
            let Some(next) = next else { break };
            used[next] = true;
            let seg = segments[next];
            path.push(if key(seg[0]) == key(last) {
                seg[1]
            } else {
                seg[0]
            });
        }
        loop {
            let first = path[0];
            let prev = by_end
                .get(&key(first))
                .and_then(|ids| ids.iter().copied().find(|id| !used[*id]));
            let Some(prev) = prev else { break };
            used[prev] = true;
            let seg = segments[prev];
            path.insert(
                0,
                if key(seg[1]) == key(first) {
                    seg[0]
                } else {
                    seg[1]
                },
            );
        }
        // Resample by arc length, keeping dash-length runs.
        let mut s = 0.0; // arc length at the start of the current window
        let mut in_dash = false;
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if len == 0.0 {
                continue;
            }
            let mut t = 0.0;
            while t <= len {
                let phase = (s + t) % period;
                let frac = t / len;
                let p = (a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac);
                if phase < dash {
                    points.push(p);
                    in_dash = true;
                } else if in_dash {
                    points.push((f64::NAN, f64::NAN));
                    in_dash = false;
                }
                t += step;
            }
            s += len;
        }
        if in_dash {
            points.push((f64::NAN, f64::NAN));
        }
    }
    points
}

/// Pass 1 of [`plot_curves`]: paint every visible inequality's shaded
/// region before any curve or boundary is drawn, so fills never block
/// curves (Desmos layering). Where two or more regions overlap the fill
/// darkens one step along its density ramp (non-ASCII: · → ░ → ▒ → ▓;
/// ASCII mode keeps the 3-step ░ → ▒ → ▓), the way Desmos darkens
/// stacked inequality shading. `Ne` has no side to fill — boundary only.
fn shade_inequality_regions(buf: &mut Buffer, inner: Rect, app: &App) {
    let vp = &app.viewport;
    // Fills in list order; the last fill covering a cell sets its color.
    let fills: Vec<(
        &parser::Expr,
        parser::CmpOp,
        &parser::Expr,
        Color,
        Option<&parser::Constraint>,
    )> = app
        .curves
        .iter()
        .filter(|c| c.visible)
        .filter_map(|curve| {
            let (kind, restriction, _domain) = curve_parts(&curve.kind);
            match kind {
                parser::Parsed::Inequality(lhs, op, rhs) if !matches!(op, parser::CmpOp::Ne) => {
                    Some((lhs, *op, rhs, curve.color, restriction))
                }
                _ => None,
            }
        })
        .collect();
    if fills.is_empty() {
        return;
    }
    for row in 0..inner.height {
        for col in 0..inner.width {
            let (wx, wy) = vp.cell_to_world(inner, col, row);
            let mut depth = 0usize;
            let mut color = None;
            for (lhs, op, rhs, c, restriction) in &fills {
                if !op.test(parser::eval2(lhs, wx, wy), parser::eval2(rhs, wx, wy)) {
                    continue;
                }
                if let Some(r) = restriction {
                    if !r.holds(wx, wy) {
                        continue;
                    }
                }
                depth += 1;
                color = Some(*c);
            }
            let Some(color) = color else { continue };
            let glyph = if app.markers_ascii {
                // ASCII-friendly terminals keep the classic 3-step ramp.
                match depth {
                    1 => '░',
                    2 => '▒',
                    _ => '▓',
                }
            } else {
                // Richer 4-step density ramp: a light dot for the shallowest
                // overlap, then ░ ▒ ▓ as fills stack.
                match depth {
                    1 => '·',
                    2 => '░',
                    3 => '▒',
                    _ => '▓',
                }
            };
            let style = Style::default().fg(color).add_modifier(Modifier::DIM);
            if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
                cell.set_char(glyph);
                paint_cell(cell, style);
            }
        }
    }
}

/// Part 4: shade the region under definite integrals. Every visible
/// explicit curve of the form `int(f, x, a, b)` whose bounds are x-free
/// and evaluate to finite `a < b` gets the strip between y = 0 and
/// y = f(wx) painted for wx in [a, b] — light '░' in the curve's color,
/// dimmed. Variable-limit integrals (bounds with a free `x`) and
/// non-finite or inverted bounds are skipped. Runs in [`plot_curves`]'
/// fill pass, before strokes, so curves and markers draw on top.
fn shade_definite_integrals(buf: &mut Buffer, inner: Rect, app: &App) {
    let vp = &app.viewport;
    // Collect the static regions first so the cell loop only pays for the
    // coordinate math when at least one area exists.
    let fills: Vec<(&parser::Expr, f64, f64, Color)> = app
        .curves
        .iter()
        .filter(|c| c.visible)
        .filter_map(|curve| {
            let (kind, _restriction, _domain) = curve_parts(&curve.kind);
            let parser::Parsed::Explicit(parser::Expr::Integral { body, from, to, .. }) = kind
            else {
                return None;
            };
            // Only static regions: bounds without a free x, finite, a < b.
            if free_x_bound(from, &[]) || free_x_bound(to, &[]) {
                return None;
            }
            let a = parser::eval(from, 0.0);
            let b = parser::eval(to, 0.0);
            if !a.is_finite() || !b.is_finite() || a >= b {
                return None;
            }
            // Clip the strip to the visible x range so huge bounds stay cheap.
            let lo = a.max(vp.x_min);
            let hi = b.min(vp.x_max);
            if lo >= hi {
                return None;
            }
            Some((&**body, lo, hi, curve.color))
        })
        .collect();
    if fills.is_empty() {
        return;
    }
    for row in 0..inner.height {
        for col in 0..inner.width {
            let (wx, wy) = vp.cell_to_world(inner, col, row);
            for (body, lo, hi, color) in &fills {
                if wx < *lo || wx > *hi {
                    continue;
                }
                let fy = parser::eval(body, wx);
                if !fy.is_finite() {
                    continue;
                }
                // The cell sits between y = 0 and f(wx), either sign.
                let (y_lo, y_hi) = if fy >= 0.0 { (0.0, fy) } else { (fy, 0.0) };
                if wy < y_lo || wy > y_hi {
                    continue;
                }
                if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
                    cell.set_char('░');
                    paint_cell(
                        cell,
                        Style::default().fg(*color).add_modifier(Modifier::DIM),
                    );
                }
                break; // one fill per cell is enough
            }
        }
    }
}

/// Draw a single glyph at a world position (open-circle hole markers).
fn draw_marker(
    buf: &mut Buffer,
    inner: Rect,
    vp: &Viewport,
    x: f64,
    y: f64,
    ch: char,
    style: Style,
) {
    let col = vp.world_to_cell_x(inner, x);
    let row = vp.world_to_cell_y(inner, y);
    if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
        cell.set_char(ch);
        paint_cell(cell, style);
    }
}

/// Estimate the two-sided limit of `expr` at `x` for hole markers: finite
/// and converging on both sides means a removable discontinuity; anything
/// else (asymptotes blow up as h shrinks, jumps stay fixed) is not a hole.
fn removable_limit(expr: &parser::Expr, x: f64, vp: &Viewport) -> Option<f64> {
    let h = vp.x_span() / 10_000.0;
    let left = parser::eval(expr, x - h);
    let right = parser::eval(expr, x + h);
    if !left.is_finite() || !right.is_finite() {
        return None;
    }
    // A smooth function differs by O(h·slope) across ±h; an asymptote
    // differs by O(1/h); a jump differs by the (fixed) jump size. Tolerate
    // anything growing no faster than linearly in h.
    let scale = left.abs().max(right.abs()).max(1.0);
    if (left - right).abs() > 100.0 * h * scale {
        return None; // jump or asymptote, not a hole
    }
    Some((left + right) / 2.0)
}

/// Mark braille dot coverage of a clipped plot-space segment (32 samples):
/// each sample lands in one of the cell's 8 sub-dots (2 cols x 4 rows).
/// Coordinates are in the axes' plot space (world on linear axes, exponents
/// on log axes — see `clip_segment`), which `(v - bound) / span` maps
/// uniformly for both scale types.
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
        // Sub-cell position within the braille dot grid: 2 columns x 4 rows.
        let frac_x = fx - fx.floor();
        let frac_y = fy - fy.floor();
        let right = frac_x >= 0.5;
        let sub_row = ((frac_y * 4.0) as usize).min(3);
        let bit = match (sub_row, right) {
            (0, false) => BRAILLE_ROW0_L,
            (0, true) => BRAILLE_ROW0_R,
            (1, false) => BRAILLE_ROW1_L,
            (1, true) => BRAILLE_ROW1_R,
            (2, false) => BRAILLE_ROW2_L,
            (2, true) => BRAILLE_ROW2_R,
            (3, false) => BRAILLE_ROW3_L,
            (3, true) => BRAILLE_ROW3_R,
            _ => unreachable!(),
        };
        *coverage.entry((col, row)).or_default() |= bit;
    }
}

/// Terminal column for a world x — same left-edge convention as the curve
/// plotter, so labels line up with grid lines and curves. Absolute
/// coordinates; `None` when the value is outside the viewport. Containment
/// is checked in plot space, so non-positive values on a log axis (which
/// map to NaN) are always outside.
fn label_col(vp: &Viewport, inner: Rect, x: f64) -> Option<u16> {
    let px = vp.world_to_plot_x(x);
    if !(px.is_finite() && (vp.x_min..=vp.x_max).contains(&px)) {
        return None;
    }
    Some(inner.x + vp.world_to_cell_x(inner, x))
}

/// Terminal row for a world y (absolute; `None` when outside the viewport;
/// containment checked in plot space, like `label_col`).
fn label_row(vp: &Viewport, inner: Rect, y: f64) -> Option<u16> {
    let py = vp.world_to_plot_y(y);
    if !(py.is_finite() && (vp.y_min..=vp.y_max).contains(&py)) {
        return None;
    }
    Some(inner.y + vp.world_to_cell_y(inner, y))
}

/// Grid step on the 1-2-5 sequence (`1 * 10^k`, `2 * 10^k`, `5 * 10^k`,
/// including sub-unit steps like 0.5, 0.2, 0.1, 0.05 when zoomed in);
/// shared by the grid and the tick labels so they always agree. Targets
/// roughly 5-12 grid lines across `span` (Desmos-style).
fn grid_step(span: f64) -> f64 {
    if !span.is_finite() || span <= 0.0 {
        return 1.0;
    }
    // Magnitude of the smallest step that could still reach <= 12 lines.
    let pow = 10f64.powf((span / 12.0).log10().floor());
    for m in [1.0, 2.0, 5.0] {
        let s = m * pow;
        if span / s <= 12.0 {
            return s;
        }
    }
    10.0 * pow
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
    // the axis is off-screen). On a log x-axis the ticks are decades:
    // labeled 10^k at integer exponents, and the zero-tick skip does not
    // apply (exponent 0 is world 1, a perfectly ordinary tick).
    let log_x = vp.log_x();
    let step_x = if log_x {
        log_grid_step(vp.x_span())
    } else {
        grid_step(vp.x_span())
    };
    if f64::from(inner.width) * step_x / vp.x_span() >= 3.0 {
        let axis_row = if vp.log_y() {
            // No world y=0 axis on a log y-axis: pin labels to the bottom.
            inner.y + inner.height - 1
        } else {
            label_row(vp, inner, 0.0).unwrap_or(if vp.y_max < 0.0 {
                inner.y
            } else {
                inner.y + inner.height - 1
            })
        };
        let label_at = (axis_row + 1).min(inner.y + inner.height - 1);
        let mut gx = (vp.x_min / step_x).ceil() * step_x;
        while gx <= vp.x_max {
            if log_x || gx.abs() > step_x / 2.0 {
                // gx is an exponent on a log axis; label_col takes world.
                let world_x = if log_x { vp.plot_to_world_x(gx) } else { gx };
                if let Some(col) = label_col(vp, inner, world_x) {
                    let text = if log_x {
                        log_tick_label(gx)
                    } else {
                        fmt_num(gx)
                    };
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
    // the axis hugs the left edge). On a log y-axis the ticks are decades;
    // on a log x-axis there is no world x=0 column, so `label_col` returns
    // `None` and the existing edge fallback places the labels.
    let log_y = vp.log_y();
    let step_y = if log_y {
        log_grid_step(vp.y_span())
    } else {
        grid_step(vp.y_span())
    };
    if f64::from(inner.height) * step_y / vp.y_span() >= 2.0 {
        let axis_col = label_col(vp, inner, 0.0).unwrap_or(if vp.x_max < 0.0 {
            inner.x
        } else {
            inner.x + inner.width - 1
        });
        let on_left = axis_col > inner.x + 6;
        let mut gy = (vp.y_min / step_y).ceil() * step_y;
        while gy <= vp.y_max {
            if log_y || gy.abs() > step_y / 2.0 {
                let world_y = if log_y { vp.plot_to_world_y(gy) } else { gy };
                if let Some(row) = label_row(vp, inner, world_y) {
                    let text = if log_y {
                        log_tick_label(gy)
                    } else {
                        fmt_num(gy)
                    };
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
    // Halo background: labels stay readable where they cross grid lines or
    // curves (Desmos paints its axis labels on an opaque backing too).
    let style = Style::default().fg(LABEL_COLOR).bg(app.theme.canvas());
    for (x, y, text) in labels {
        for (i, ch) in text.chars().enumerate() {
            let cx = x + i as u16;
            if cx < inner.x || cx >= inner.x + inner.width {
                break;
            }
            if let Some(cell) = buf.cell_mut((cx, y)) {
                cell.set_char(ch);
                paint_cell(cell, style);
            }
        }
    }
}

/// A filled-dot marker with a coordinate label at a world position —
/// shared by the mouse trace and point curves.
struct DotLabel<'a> {
    x: f64,
    y: f64,
    dot: Style,
    text: &'a str,
    label: Style,
}

/// Draw a [`DotLabel`]: filled dot at the world position, label preferred
/// upper-right of the dot, flipped to fit.
fn draw_dot_label(buf: &mut Buffer, inner: Rect, vp: &Viewport, m: &DotLabel<'_>, glyph: char) {
    let col = vp.world_to_cell_x(inner, m.x);
    let row = vp.world_to_cell_y(inner, m.y);
    if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
        cell.set_char(glyph);
        paint_cell(cell, m.dot);
    }
    let tw = m.text.chars().count() as u16;
    let lx = if col + 2 + tw <= inner.width {
        col + 2
    } else {
        col.saturating_sub(tw + 1)
    };
    // A dot on the top row gets its label below it (row 1) — there is no
    // room above, and the old `saturating_sub(1)` collapsed onto row 0,
    // overlapping the curve.
    let ly = if row == 0 && inner.height > 1 {
        1
    } else {
        row.saturating_sub(1)
    };
    for (i, ch) in m.text.chars().enumerate() {
        let cx = lx + i as u16;
        if cx >= inner.width {
            break;
        }
        if let Some(cell) = buf.cell_mut((inner.x + cx, inner.y + ly)) {
            cell.set_char(ch);
            paint_cell(cell, m.label);
        }
    }
}

/// Desmos-style tangent overlay (Shift+T): when the trace sits on a
/// visible explicit curve `y = f(x)`, rasterize the local tangent line
/// `y = y0 + f'(x0)·(x − x0)` across the visible x range and label the
/// slope near the top-left of the plot. The slope comes from central
/// differences; pure per-frame layer — `PlotCache` is never touched.
fn draw_tangent(buf: &mut Buffer, inner: Rect, app: &App) {
    if !app.show_tangent {
        return;
    }
    let Some((idx, x0, y0)) = app.trace else {
        return;
    };
    let Some(curve) = app.curves.get(idx).filter(|c| c.visible) else {
        return;
    };
    let expr = match curve_parts(&curve.kind).0 {
        parser::Parsed::Explicit(e) => e,
        _ => return,
    };
    // Central difference for f'(x0); the step scales with |x0| so the
    // probe points stay in the function's smooth neighborhood.
    let h = 1e-6 * x0.abs().max(1.0);
    let f_plus = parser::eval(expr, x0 + h);
    let f_minus = parser::eval(expr, x0 - h);
    let slope = (f_plus - f_minus) / (2.0 * h);
    if !slope.is_finite() || !y0.is_finite() {
        return;
    }
    let vp = &app.viewport;
    // Dense enough sampling that braille rasterization sees no gaps.
    let n = (inner.width as usize).saturating_mul(2).max(64);
    let dx = (vp.x_max - vp.x_min) / n as f64;
    let points = (0..=n).map(|i| {
        let x = vp.x_min + dx * i as f64;
        (x, y0 + slope * (x - x0))
    });
    rasterize_series(buf, inner, vp, curve.color, points);

    // Compact slope label, top-left inside the plot area, in the trace
    // label color on the canvas background.
    let label = format!("m = {}", fmt_num(slope));
    let style = Style::default()
        .fg(TRACE_LABEL_COLOR)
        .bg(app.theme.canvas())
        .add_modifier(Modifier::BOLD);
    for (i, ch) in label.chars().enumerate() {
        let x = inner.x + 1 + i as u16;
        let y = inner.y;
        if x >= inner.x + inner.width || y >= inner.y + inner.height {
            break;
        }
        if let Some(cell) = buf.cell_mut((x, y)) {
            cell.set_char(ch);
            paint_cell(cell, style);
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
    let text = format!("({}, {})", fmt_num(x), fmt_num(y));
    let marker = DotLabel {
        x,
        y,
        dot: Style::default().fg(curve.color).bg(app.theme.canvas()),
        text: &text,
        label: Style::default()
            .fg(TRACE_LABEL_COLOR)
            .bg(app.theme.canvas())
            .add_modifier(Modifier::BOLD),
    };
    draw_dot_label(
        buf,
        inner,
        &app.viewport,
        &marker,
        marker_glyphs(app.markers_ascii)[2],
    );
}

/// Draw the pinned coordinate callouts (Desmos-style click-to-pin on key
/// points): the same dot + label treatment as the live trace, in each
/// curve's color. Missing/hidden curves and off-screen points are skipped.
fn draw_pinned(buf: &mut Buffer, inner: Rect, app: &App) {
    for &(idx, x, y) in &app.pinned_points {
        let Some(curve) = app.curves.get(idx).filter(|c| c.visible) else {
            continue;
        };
        if !app.viewport.on_screen(x, y) {
            continue;
        }
        let text = format!("({}, {})", fmt_num(x), fmt_num(y));
        let marker = DotLabel {
            x,
            y,
            dot: Style::default().fg(curve.color).bg(app.theme.canvas()),
            text: &text,
            label: Style::default()
                .fg(TRACE_LABEL_COLOR)
                .bg(app.theme.canvas())
                .add_modifier(Modifier::BOLD),
        };
        draw_dot_label(
            buf,
            inner,
            &app.viewport,
            &marker,
            marker_glyphs(app.markers_ascii)[2],
        );
    }
}

/// Part 3: validate a `:set` parameter name — a single ASCII lowercase
/// letter, or a single Greek letter mapped to its identifier name
/// (α → "alpha"), matching what the parser accepts in expressions.
fn command_param_name(name: &str) -> Option<&str> {
    let mut chars = name.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if c.is_ascii_lowercase() {
        return Some(name);
    }
    parser::greek_ident(name)
}

/// Part 3: log10 a viewport span for the log axes, falling back to the
/// exponent range `[-2.0, 2.0]` when the span includes zero or negatives
/// (mirrors [`App::cycle_axis_scale`]).
fn log10_bounds(min: f64, max: f64) -> (f64, f64) {
    if min > 0.0 && max > min {
        (min.log10(), max.log10())
    } else {
        (-2.0, 2.0)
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

/// Bottom bar (btop-style): key hints when idle, the Desmos "y =" input line
/// while typing, parse errors in red. Viewport extents live in the header.
fn render_status(app: &App, frame: &mut Frame, area: Rect) {
    if area.is_empty() {
        return;
    }
    let bar = Style::default().bg(app.theme.bar());
    if app.input_mode {
        // Input line: no forced `y =` — any curve form types directly
        // (x^2, r=cos(theta), (cos(t), sin(t)), (2, 3)). Whole-word pi/theta
        // display as π/θ; the caret (▏) sits at `input_caret`.
        let buf = app.input_buffer.clone();
        let n = buf.chars().count();
        let caret = app.input_caret.min(n);
        // Part E: when the last commit failed to parse, highlight the
        // offending character — or turn the caret itself red for
        // end-of-input errors like "2+".
        let chars: Vec<char> = buf.chars().collect();
        let err_char = app.last_error_pos.map(|b| app.char_index(b));
        let end_err = err_char.is_some_and(|c| c >= n);
        let text_style = Style::default().fg(TEXT_COLOR);
        let err_style = Style::default()
            .fg(ERROR_COLOR)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        let caret_style = if end_err {
            Style::default().fg(ERROR_COLOR)
        } else {
            Style::default().fg(ACCENT_COLOR)
        };
        let mut spans = vec![Span::styled(
            " ❯ ",
            Style::default()
                .fg(ACCENT_COLOR)
                .add_modifier(Modifier::BOLD),
        )];
        // Reserve three cells for the prompt and one for the caret.
        let start = caret.saturating_sub(usize::from(area.width.saturating_sub(4)));
        // Left of the caret: split out the error character when it sits
        // before the caret.
        match err_char {
            Some(ec) if ec >= start && ec < caret => {
                spans.push(Span::styled(display_chars(&buf, start, ec), text_style));
                spans.push(Span::styled(chars[ec].to_string(), err_style));
                spans.push(Span::styled(display_chars(&buf, ec + 1, caret), text_style));
            }
            _ => spans.push(Span::styled(display_chars(&buf, start, caret), text_style)),
        }
        spans.push(Span::styled("▏", caret_style));
        // Right of the caret: split out the error character when it sits
        // after the caret (and is not an end-of-input error).
        match err_char {
            Some(ec) if ec >= caret && ec < n => {
                spans.push(Span::styled(display_chars(&buf, caret, ec), text_style));
                spans.push(Span::styled(chars[ec].to_string(), err_style));
                spans.push(Span::styled(display_chars(&buf, ec + 1, n), text_style));
            }
            _ => spans.push(Span::styled(display_chars(&buf, caret, n), text_style)),
        }
        match &app.last_error {
            Some(err) => spans.push(Span::styled(
                format!("  ✕ {err}"),
                Style::default()
                    .fg(ERROR_COLOR)
                    .add_modifier(Modifier::BOLD),
            )),
            None => spans.push(Span::styled(
                if app.input_buffer.is_empty() && app.active_param().is_some() {
                    "  Esc adjusts sliders · [] step · ,. select"
                } else {
                    "  Enter commits · arrows edit · Esc cancels"
                },
                Style::default().fg(DIM_TEXT),
            )),
        }
        frame.render_widget(Paragraph::new(Line::from(spans)).style(bar), area);
    } else if app.command_mode {
        // Part 3: the `:` command line with its caret.
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    " : ",
                    Style::default()
                        .fg(ACCENT_COLOR)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(app.command_buffer.clone(), Style::default().fg(TEXT_COLOR)),
                Span::styled("▏", Style::default().fg(ACCENT_COLOR)),
            ]))
            .style(bar),
            area,
        );
    } else {
        // M5: a transient status note (save/load/export feedback) replaces
        // the key hints when present.
        if let Some(note) = &app.status_note {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    format!(" {note}"),
                    Style::default()
                        .fg(ACCENT_COLOR)
                        .add_modifier(Modifier::BOLD),
                )))
                .style(bar),
                area,
            );
            return;
        }
        if app.table_visible {
            frame.render_widget(
                Paragraph::new(" Tab column · PgUp/PgDn rows · [] step · 0 reset · t close")
                    .style(bar),
                area,
            );
            return;
        }
        if let Some((name, value)) = app.active_param() {
            let hints = if area.width < 54 {
                "  [] step  ,. select  a play"
            } else {
                "  [ ] adjust · , . switch · a animate · h help"
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        format!(" {name} = {value}"),
                        Style::default().fg(ACCENT_COLOR),
                    ),
                    Span::styled(hints, Style::default().fg(LABEL_COLOR)),
                ]))
                .style(bar),
                area,
            );
            return;
        }
        // Key hints: keycaps in the accent color, descriptions dim.
        let keys = [
            ("i", "add"),
            ("e", "edit"),
            ("v", "hide"),
            ("d", "delete"),
            ("Tab", "select"),
            ("h", "help"),
            ("q", "quit"),
        ];
        let mut spans = vec![Span::raw(" ")];
        let mut hint_len = 1usize;
        for (i, (key, action)) in keys.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(" · ", Style::default().fg(DIM_TEXT)));
                hint_len += 3;
            }
            spans.push(Span::styled(*key, Style::default().fg(ACCENT_COLOR)));
            spans.push(Span::styled(
                format!(" {action}"),
                Style::default().fg(DIM_TEXT),
            ));
            hint_len += key.chars().count() + 1 + action.chars().count();
        }
        let right = " hover trace · wheel zoom ";
        let right_len = right.chars().count();
        if area.width as usize >= hint_len + right_len + 4 {
            let pad = area.width as usize - hint_len - right_len;
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(right, Style::default().fg(DIM_TEXT)));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)).style(bar), area);
    }
}

const X_W: u16 = 9;
const COL_W: u16 = 11;

fn table_area(plot: Rect, count: usize) -> Option<(Rect, usize)> {
    if plot.width < X_W + COL_W + 5 || plot.height < 6 || count == 0 {
        return None;
    }
    let cap = usize::from((plot.width - X_W - 4) / (COL_W + 1)).min(count);
    let width = X_W + cap as u16 * (COL_W + 1) + 4;
    Some((
        Rect::new(plot.right() - width, plot.y, width, plot.height),
        cap,
    ))
}

/// Format one table cell: compact scientific notation for extremes,
/// "-" for undefined/non-function values.
fn table_cell(v: f64) -> String {
    if !v.is_finite() {
        "-".to_string()
    } else if v.abs() >= 1e6 || (v.abs() < 1e-4 && v != 0.0) {
        format!("{:.2e}", v)
    } else {
        fmt_num(v)
    }
}

/// `t`: Desmos-style value table — an opaque right-anchored panel inside the
/// plot area listing x and f(x) for the visible curves. Rows step x by the
/// grid step (1-2-5 sequence), so zoomed-in views still show rows instead of
/// a single integer, and panning/zooming re-frames the table for free.
/// Curves that are not functions of x (polar, parametric, implicit, ...)
/// show "-" in their column.
fn render_table(app: &App, frame: &mut Frame, plot: Rect) {
    let visible: Vec<&Curve> = app.curves.iter().filter(|c| c.visible).collect();
    let Some((area, cap)) = table_area(plot, visible.len()) else {
        return;
    };
    // Tab reveals columns beyond the right edge of a narrow panel.
    let selected = app.table_col % (visible.len() + 1);
    let start = selected.saturating_sub(cap);
    let cols: Vec<&Curve> = visible.into_iter().skip(start).take(cap).collect();
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR))
        .style(Style::default().bg(app.theme.card()))
        .title(Line::from(" table (t) ").centered());
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }

    // Header: x + one colored column per curve. The active column (Tab
    // cycles it) renders bold.
    let active_col = selected - start;
    let mut spans = vec![Span::styled(
        format!("{:>w$}", "x", w = X_W as usize),
        if active_col == 0 {
            Style::default().fg(DIM_TEXT).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(DIM_TEXT)
        },
    )];
    for (ci, c) in cols.iter().enumerate() {
        let label = truncate_chars(&display_expr(&c.input), COL_W as usize);
        let mut style = Style::default().fg(c.color);
        if active_col == ci + 1 {
            style = style.add_modifier(Modifier::BOLD);
        }
        spans.push(Span::styled(
            format!(" {:>w$}", label, w = COL_W as usize),
            style,
        ));
    }
    let mut lines = vec![Line::from(spans)];

    // Rows: x steps by the custom step when set, else the grid step
    // aligned to the grid, so zoomed-in views show fractional rows instead
    // of a single integer; the loop is bounded by the panel height, so the
    // table re-frames automatically when the viewport moves. Values within
    // float noise of zero snap to 0.
    let vp = &app.viewport;
    let step = app.table_step.unwrap_or_else(|| grid_step(vp.x_span()));
    let mut x = ((vp.x_min / step).ceil() + f64::from(app.table_offset)) * step;
    for _ in 1..inner.height {
        // Snap values within float noise of zero.
        let x_disp = if x.abs() < step * 1e-9 { 0.0 } else { x };
        let mut row = vec![Span::raw(format!(
            "{:>w$}",
            fmt_num(x_disp),
            w = X_W as usize
        ))];
        for (ci, c) in cols.iter().enumerate() {
            let cell = if c.is_bare_value() {
                // Bare constant values are not functions of x — same "-"
                // as polar / parametric columns. Declared forms evaluate.
                "-".to_string()
            } else {
                match c.point_at(x_disp) {
                    Some((_, y)) => table_cell(y),
                    None => "-".to_string(),
                }
            };
            let mut cell_style = Style::default();
            if active_col == ci + 1 {
                cell_style = cell_style.add_modifier(Modifier::BOLD);
            }
            row.push(Span::styled(
                format!(" {:>w$}", cell, w = COL_W as usize),
                cell_style,
            ));
        }
        lines.push(Line::from(row));
        x += step;
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// M6 function library: example expressions grouped by category. The `l`
/// overlay filters this list and loads the highlighted entry into the input
/// bar. Every entry is valid graphrat syntax (see README Curve types).
const LIBRARY: &[(&str, &str)] = &[
    ("basics", "x^2"),
    ("basics", "1/x"),
    ("basics", "sqrt(x)"),
    ("basics", "abs(x)"),
    ("basics", "e^x"),
    ("basics", "ln(x)"),
    ("trig", "sin(x)"),
    ("trig", "tan(x)"),
    ("trig", "cos(2x)"),
    ("trig", "sin(x)/x"),
    ("polar", "r = cos(2theta)"),
    ("polar", "r = 1 + sin(theta)"),
    ("polar", "r = theta"),
    ("parametric", "(cos(t), sin(t))"),
    ("parametric", "(sin(2t), sin(3t))"),
    ("surface", "z = x^2 + y^2"),
    ("surface", "z = sin(x) * cos(y)"),
    ("implicit", "x^2+y^2=1"),
    ("implicit", "y = x^3-x"),
    ("implicit", "x*y=1"),
    ("inequality", "y > x^2"),
    ("inequality", "y <= sin(x)"),
    ("restriction", "x^2 {x >= 0}"),
    ("restriction", "(x^2-4)/(x-2) {x != 2}"),
    ("data", "[1, 2, 3, 5, 8, 13]"),
    ("data", "[(1, 2), (3, 5), (7, 11)]"),
    ("data", "y~mx+b"),
    ("calculus", "d/dx sin(x)"),
    ("calculus", "int(sin(x), x, 0, pi)"),
    ("calculus", "sum(k=1..10, k^2)"),
    ("sliders", "y=ax^2"),
    ("sliders", "a*sin(b*x)"),
    ("sliders", "a = 2 [0, 6.283, 0.1]"),
    ("definitions", "f(x) = x^2"),
    ("definitions", "alpha = pi/2"),
];

/// M6 function library overlay (`l`): a searchable palette of example
/// expressions. Type to filter (category or expression substring), ↑/↓ to
/// select, Enter loads the highlighted example into the input bar, Esc
/// closes. Mirrors render_help's centered-card pattern.
fn render_library(app: &App, frame: &mut Frame) {
    let area = frame.area();
    if !app.theme.transparent {
        frame.render_widget(Block::new().style(Style::default().bg(BACKDROP_BG)), area);
    }
    let matches = app.library_matches();
    let (card, entries) = app.library_window(matches.len());
    frame.render_widget(Clear, card);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR))
        .style(Style::default().bg(app.theme.card()))
        .title(Line::from(" function library ").centered())
        .title_style(Style::default().fg(TEXT_COLOR).add_modifier(Modifier::BOLD));
    let mut lines: Vec<Line> = vec![Line::from("")];
    lines.push(Line::from(vec![
        Span::styled(
            " filter: ",
            Style::default()
                .fg(ACCENT_COLOR)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if app.library_query.is_empty() {
                "(type to search)".to_string()
            } else {
                app.library_query.clone()
            },
            Style::default().fg(TEXT_COLOR),
        ),
    ]));
    lines.push(Line::from(""));
    if matches.is_empty() {
        lines.push(Line::from(Span::styled(
            "  no matches — Esc to close",
            Style::default().fg(TEXT_COLOR),
        )));
    } else {
        for index in entries {
            let (cat, expr) = matches[index];
            let selected = index == app.library_sel;
            let style = if selected {
                Style::default()
                    .fg(TEXT_COLOR)
                    .add_modifier(Modifier::REVERSED)
            } else {
                Style::default().fg(TEXT_COLOR)
            };
            lines.push(Line::from(Span::styled(
                format!("  {cat:<12} {expr}"),
                style,
            )));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  Enter loads into input bar · type to filter · Esc closes",
        Style::default().fg(BORDER_COLOR),
    )));
    frame.render_widget(Paragraph::new(lines).block(block), card);
}

fn render_help(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    // Backdrop dims everything behind the modal so it pops (skipped in
    // transparent mode — the terminal background is already behind it).
    if !app.theme.transparent {
        frame.render_widget(Block::new().style(Style::default().bg(BACKDROP_BG)), area);
    }
    let width = area.width.min(62);
    // 65 rows = the 63 content rows plus the two border rows, so tall
    // terminals show the whole body without scrolling: M5 session/export
    // keys, the M6 Calculus section, Definitions, the stretch undo/export
    // keys, the M6 macro line, the M6 surface form, curve-reorder keys,
    // surface rotation, tangent overlay, the Part 4 key-point readout, and
    // the Part 3/5 command + CLI-export lines. Shorter terminals scroll.
    let height = area.height.min(65);
    let card = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 3,
        width,
        height,
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_COLOR))
        .style(Style::default().bg(app.theme.card()))
        .title(Line::from(" graphrat help ").centered())
        .title_style(Style::default().fg(TEXT_COLOR).add_modifier(Modifier::BOLD));
    let section = |title: &str| {
        Line::from(Span::styled(
            title.to_string(),
            Style::default()
                .fg(ACCENT_COLOR)
                .add_modifier(Modifier::BOLD),
        ))
    };
    // Help body is full-brightness text — this is the one overlay that must
    // be easy to read.
    let item = |text: &str| {
        Line::from(Span::styled(
            text.to_string(),
            Style::default().fg(TEXT_COLOR),
        ))
    };
    let text = vec![
        Line::from(""),
        section(" Navigation"),
        item("  Arrows pan · +/- zoom · g reset view"),
        item("  Alt+arrows rotate 3D surface (z = f(x, y))"),
        item("  Tab select · i add · e edit selected"),
        item("  Shift+J/K move selected curve up/down"),
        item("  while typing: ←→ caret · ↑↓ history · Tab templates"),
        item("  v hide/show · d delete · h help · l library"),
        item("  q / Esc quit"),
        Line::from(""),
        section(" Mouse"),
        item("  wheel scrolls panels · wheel on graph zooms"),
        item("  drag slider to adjust · drag plot to pan"),
        item("  click ● toggles visibility · drag ┃ resizes panels"),
        Line::from(""),
        section(" Expressions"),
        item("  y = f(x):  x^2, sin(x), 1/(x-2)"),
        item("  point (a, b):  (2, 3), (pi, e)"),
        item("  polar r = f(theta):  r=cos(2theta)"),
        item("  parametric:  (cos(t), sin(t)) · [0, 2pi] sets domain"),
        item("  surface z = f(x, y):  z=x^2+y^2 → isometric wireframe"),
        item("  implicit:  x^2+y^2=1  ·  y>x^2 shades"),
        item("  restrict:  x^2 {x>=0}  ·  piecewise {x<0:-x, x}"),
        item("  funcs sin cos tan exp ln sqrt abs ..."),
        item("  consts pi e · implicit mul: 2x, 3(x+1)"),
        item("  pi/theta display as π/θ · paste π θ works"),
        item("  2^3^2 = 2^(3^2)  (^ right-assoc)"),
        Line::from(""),
        section(" Definitions"),
        item("  a = 3 · g(x) = x^2 · re-resolves live on change"),
        item("  a = 2 [0, 10, .5] → bounded slider (step nudge)"),
        Line::from(""),
        section(" Calculus"),
        item("  sum(k=1..100, k)  int(sin(x), x, 0, pi)"),
        item("  type sum / int / prod, press Tab → fill slots"),
        item("  d/dx x^2  ·  postfix (x^2)'  derivatives"),
        item("  constants (sums, definite integrals) show = value"),
        item("  Shift+T tangent line + slope at the trace point"),
        Line::from(""),
        section(" Analysis"),
        item("  [1, 2, 7]   data list · y~<model> fits the list"),
        item("  y=ax^2      single letters are sliders"),
        item("  [ ] nudge by step · a animate · , . switch param"),
        item("  t table · Tab column · PgUp/PgDn scroll rows"),
        item("  [ ] change step · 0 resets table step · Esc close"),
        item("  ◇ root · ◆ intersection · ▴/▼ extrema (auto-marked)"),
        Line::from(""),
        section(" Commands"),
        item("  : opens the command prompt (Esc cancels)"),
        item("  :fit · :reset · :undo / :redo · :clear-pins"),
        item("  :step 0.5 · :step auto · :scale linear|semilog|loglog"),
        item("  :preset trig|unit|default · :set a 2.5"),
        Line::from(""),
        section(" Session"),
        item("  s save · o load (~/.local/share/graphrat/)"),
        item("  x export data list → graphrat.csv"),
        item("  p export view → graphrat.png · P → graphrat.svg"),
        item("  CLI: --csv · --export-svg f.svg · --export-png f.png"),
        item("  u / Ctrl+Z undo · U / Ctrl+Y redo"),
        item("  c palette · = equal aspect · m rad/deg"),
        item("  r record macro · Shift+R replay"),
        Line::from(""),
        Line::from(Span::styled(
            " Press h or Esc to close",
            Style::default().fg(DIM_TEXT),
        )),
    ];
    // Part B: on short terminals the body overflows — scroll it with
    // Up/Down/k/j/PageUp/PageDown instead of clipping the tail.
    let inner_h = card.height.saturating_sub(2) as usize;
    let max_scroll = text.len().saturating_sub(inner_h) as u16;
    app.help_max = max_scroll;
    app.help_scroll = app.help_scroll.min(max_scroll);
    let scroll = app.help_scroll;
    let mut block = block;
    if max_scroll > 0 {
        block = block.title_bottom(
            Line::from(" ↑↓ scroll · h/Esc close ")
                .centered()
                .style(Style::default().fg(DIM_TEXT).bg(PANEL_BG)),
        );
    }
    // Clear the card area first: the Paragraph is transparent where it has
    // no glyph, so curve pixels underneath would show through the help
    // overlay (a headless 100x24 test counted braille cells inside the
    // card over sin(x)).
    frame.render_widget(Clear, card);
    frame.render_widget(
        Paragraph::new(text)
            .block(block)
            .style(Style::default().bg(PANEL_BG))
            .scroll((scroll, 0)),
        card,
    );
}

/// Default session file: `$HOME/.local/share/graphrat/session.gr`, or
/// `graphrat-session.gr` in the working directory when `$HOME` is unset.
pub fn default_session_path() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| std::path::Path::new(&h).join(".local/share/graphrat/session.gr"))
        .unwrap_or_else(|| std::path::PathBuf::from("graphrat-session.gr"))
}

/// Axis-scale token for the v4 session format; v1-3 files carry no scale
/// token and default to linear on load.
fn scale_token(s: AxisScale) -> &'static str {
    match s {
        AxisScale::Linear => "lin",
        AxisScale::SemiLogY => "logy",
        AxisScale::LogLog => "loglog",
    }
}

fn parse_scale_token(tok: &str) -> Option<AxisScale> {
    match tok {
        "lin" => Some(AxisScale::Linear),
        "logy" => Some(AxisScale::SemiLogY),
        "loglog" => Some(AxisScale::LogLog),
        _ => None,
    }
}

fn angle_token(m: parser::AngleMode) -> &'static str {
    match m {
        parser::AngleMode::Radians => "radians",
        parser::AngleMode::Degrees => "degrees",
    }
}

fn parse_angle_token(tok: &str) -> Option<parser::AngleMode> {
    match tok {
        "radians" => Some(parser::AngleMode::Radians),
        "degrees" => Some(parser::AngleMode::Degrees),
        _ => None,
    }
}

/// Write the app state to `path` (M5 session save).
///
/// Format: one directive per line under a versioned header. Curve inputs
/// are the remainder of their line, so they may contain spaces but never
/// newlines. Parameters are written sorted for deterministic output.
pub fn save_session(app: &App, path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let pal = palette(app.palette_idx);
    let mut out = String::new();
    out.push_str("graphrat-session 4\n");
    out.push_str(&format!(
        "viewport {} {} {} {} {}\n",
        app.viewport.x_min,
        app.viewport.x_max,
        app.viewport.y_min,
        app.viewport.y_max,
        scale_token(app.viewport.scale)
    ));
    out.push_str(&format!("angle {}\n", angle_token(app.angle_mode)));
    out.push_str(&format!("palette {}\n", app.palette_idx));
    out.push_str(&format!("equal_aspect {}\n", u8::from(app.equal_aspect)));
    let mut params: Vec<_> = app.params.iter().collect();
    params.sort_by_key(|(name, _)| *name);
    for (name, value) in params {
        out.push_str(&format!("param {name} {value}\n"));
    }
    // Custom slider ranges (v3).
    let mut bounds: Vec<_> = app.param_bounds.iter().collect();
    bounds.sort_by_key(|(name, _)| *name);
    for (name, (lo, hi, step)) in bounds {
        out.push_str(&format!("pbound {name} {lo} {hi} {step}\n"));
    }
    // User definitions (v2): variables first, then functions, name-sorted.
    let mut var_defs: Vec<_> = app.user_vars.iter().collect();
    var_defs.sort_by_key(|(name, _)| *name);
    for (name, rhs) in var_defs {
        out.push_str(&format!("def v {name} {rhs}\n"));
    }
    let mut func_defs: Vec<_> = app.user_funcs.iter().collect();
    func_defs.sort_by_key(|(name, _)| *name);
    for (name, (param, rhs)) in func_defs {
        out.push_str(&format!("def f {name} {param} {rhs}\n"));
    }
    for c in &app.curves {
        let color_idx = pal.iter().position(|p| *p == c.color).unwrap_or(0);
        out.push_str(&format!(
            "curve {} {color_idx} {}\n",
            u8::from(c.visible),
            c.input
        ));
    }
    out.push_str(&format!("selected {}\n", app.selected));
    // Atomic save: write to a unique sibling temp file created exclusively,
    // then rename into place. A crash mid-write can then never leave a
    // truncated session behind — the old file either survives whole or is
    // replaced whole. The temp name is created with `create_new` so it can
    // never consume a pre-existing unrelated file (a fixed `.gr.tmp`
    // sibling used to be silently overwritten); collisions step to a
    // numbered variant, and only the file this call created is cleaned up.
    let mut tmp = path.with_extension("gr.tmp");
    let mut counter = 0usize;
    let mut file = loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => break f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                counter += 1;
                tmp = path.with_extension(format!("gr.tmp{counter}"));
            }
            Err(e) => return Err(e),
        }
    };
    if let Err(e) = std::io::Write::write_all(&mut file, out.as_bytes()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    drop(file);
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Restore app state from a session file written by [`save_session`].
///
/// Curves are re-parsed from their source text, and the whole document is
/// built atomically: any failure rolls the app back to its pre-load state
/// and leaves the undo history untouched. A bad file never wipes the
/// current graph.
pub fn load_session(app: &mut App, path: &std::path::Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut viewport: Option<Viewport> = None;
    let mut palette_idx = 0usize;
    let mut equal_aspect = false;
    let mut angle_mode: Option<parser::AngleMode> = None;
    let mut params: Vec<(String, f64)> = Vec::new();
    let mut param_bounds: Vec<(String, (f64, f64, f64))> = Vec::new();
    let mut curves: Vec<(bool, usize, String)> = Vec::new();
    let mut user_vars: Vec<(String, String)> = Vec::new();
    let mut user_funcs: Vec<(String, (String, String))> = Vec::new();
    let mut selected = 0usize;
    let mut seen_header = false;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}", i + 1);
        let mut f = line.split_whitespace();
        match f.next().unwrap_or_default() {
            "graphrat-session" => {
                // v1: no user definitions. v2: adds `def` directives.
                // v3: adds `pbound` (custom slider ranges). v4: the
                // viewport line carries the axis scale and an `angle`
                // line is written; older files keep linear axes and the
                // current angle mode.
                let v = f.next().unwrap_or_default();
                if v != "1" && v != "2" && v != "3" && v != "4" {
                    return Err(bad("unsupported session version"));
                }
                seen_header = true;
            }
            "viewport" => {
                // v4 adds the axis scale as a fifth token; v1-3 files
                // default to linear. Bounds must be finite and increasing
                // (on log axes they are base-10 exponents — same check).
                let nums: Result<Vec<f64>, _> = f.by_ref().take(4).map(str::parse).collect();
                let nums = nums.map_err(|e| bad(&format!("viewport: {e}")))?;
                if nums.len() < 4 {
                    return Err(bad("viewport needs 4 numbers"));
                }
                if !nums.iter().all(|v| v.is_finite()) || nums[0] >= nums[1] || nums[2] >= nums[3] {
                    return Err(bad("viewport bounds must be finite and increasing"));
                }
                let scale = match f.next() {
                    None => AxisScale::Linear,
                    Some(tok) => parse_scale_token(tok).ok_or_else(|| bad("unknown axis scale"))?,
                };
                viewport = Some(Viewport {
                    x_min: nums[0],
                    x_max: nums[1],
                    y_min: nums[2],
                    y_max: nums[3],
                    scale,
                });
            }
            "angle" => {
                let tok = f
                    .next()
                    .ok_or_else(|| bad("angle needs \"radians\" or \"degrees\""))?;
                angle_mode = Some(parse_angle_token(tok).ok_or_else(|| bad("unknown angle mode"))?);
            }
            "palette" => {
                palette_idx = f
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| bad("palette index"))?;
            }
            "equal_aspect" => {
                equal_aspect = f.next() == Some("1");
            }
            "selected" => {
                selected = f
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| bad("selected index"))?;
            }
            "param" => {
                let name = f.next().ok_or_else(|| bad("param name"))?.to_string();
                let value: f64 = f
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| bad("param value"))?;
                params.push((name, value));
            }
            "pbound" => {
                let name = f.next().ok_or_else(|| bad("pbound name"))?.to_string();
                let nums: Result<Vec<f64>, _> = f.by_ref().take(3).map(str::parse).collect();
                let nums = nums.map_err(|e| bad(&format!("pbound: {e}")))?;
                if nums.len() < 3 {
                    return Err(bad("pbound needs 3 numbers"));
                }
                // Validate before storing: reversed, non-finite or
                // non-positive-step ranges would poison every later
                // clamp() (nudge, animation tick).
                let (lo, hi, step) = (nums[0], nums[1], nums[2]);
                if !lo.is_finite() || !hi.is_finite() || !step.is_finite() || lo > hi || step <= 0.0
                {
                    return Err(bad("pbound needs finite lo <= hi and a positive step"));
                }
                param_bounds.push((name, (lo, hi, step)));
            }
            "def" => {
                // "def v <name> <rhs...>" or "def f <name> <param> <rhs...>"
                let kind = f.next().unwrap_or_default();
                let valid_name = |n: &str| -> bool {
                    let mut c = n.chars();
                    matches!(c.next(), Some(ch) if ch.is_alphabetic())
                        && c.next().is_none()
                        && !RESERVED_NAMES.contains(&n)
                };
                match kind {
                    "v" => {
                        let mut parts = line.splitn(4, ' ');
                        parts.next();
                        parts.next();
                        let name = parts.next().unwrap_or("").to_string();
                        let rhs = parts.next().unwrap_or("").to_string();
                        if !valid_name(&name) || rhs.is_empty() {
                            return Err(bad("def v needs a single-letter name and rhs"));
                        }
                        parser::parse_expression(&rhs)
                            .map_err(|e| bad(&format!("def {name}: {e}")))?;
                        user_vars.push((name, rhs));
                    }
                    "f" => {
                        let mut parts = line.splitn(5, ' ');
                        parts.next();
                        parts.next();
                        let name = parts.next().unwrap_or("").to_string();
                        let param = parts.next().unwrap_or("").to_string();
                        let rhs = parts.next().unwrap_or("").to_string();
                        let param_ok = {
                            let mut c = param.chars();
                            matches!(c.next(), Some(ch) if ch.is_alphabetic()) && c.next().is_none()
                        };
                        if !valid_name(&name) || !param_ok || rhs.is_empty() {
                            return Err(bad("def f needs a single-letter name, param, and rhs"));
                        }
                        parser::parse_expression(&rhs)
                            .map_err(|e| bad(&format!("def {name}: {e}")))?;
                        user_funcs.push((name, (param, rhs)));
                    }
                    other => return Err(bad(&format!("unknown def kind {other:?}"))),
                }
            }
            "curve" => {
                // "curve <visible> <color_idx> <input...>" — split into at
                // most 4 parts so the input keeps its internal spaces.
                let mut parts = line.splitn(4, ' ');
                parts.next();
                let visible = parts.next() == Some("1");
                let color_idx: usize = parts
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| bad("curve color"))?;
                let input = parts.next().unwrap_or("").to_string();
                if input.is_empty() {
                    return Err(bad("curve with empty input"));
                }
                curves.push((visible, color_idx, input));
            }
            other => return Err(bad(&format!("unknown directive {other:?}"))),
        }
    }
    // An empty or header-less file is not a session: refuse it so a
    // stray or truncated load can never erase the live document.
    if !seen_header {
        return Err("missing session header".into());
    }
    // Validate every curve before touching app state. A curve line that
    // looks like a definition is rejected — definitions live on `def` lines.
    for (_, _, input) in &curves {
        if detect_definition(input).is_some() {
            return Err(format!(
                "curve {input:?}: definition-shaped input (use def lines)"
            ));
        }
        parser::parse_curve(input).map_err(|e| format!("curve {input:?}: {e}"))?;
    }
    // Apply atomically: capture the pre-load document, rebuild curves and
    // defs on the live app, and roll back on ANY failure — a rejected load
    // must leave the current curves, definitions, and undo history
    // untouched. The old code cleared the graph first and bailed on the
    // first failing curve, wiping the user's work and leaving `no_undo`
    // set, so later edits piled into a single undo step. The undo entry is
    // pushed once, only after the whole document is in place.
    let rollback = app.snapshot();
    let prev_angle = app.angle_mode;
    app.no_undo = true;
    app.curves.clear();
    app.params.clear();
    app.user_vars.clear();
    app.user_funcs.clear();
    app.param_bounds.clear();
    for (name, value) in params {
        app.params.insert(name, value);
    }
    for (name, b) in param_bounds {
        app.param_bounds.insert(name, b);
    }
    for (name, rhs) in user_vars {
        app.user_vars.insert(name, rhs);
    }
    for (name, pf) in user_funcs {
        app.user_funcs.insert(name, pf);
    }
    // Angle mode before curves: constant trig expressions cache their value
    // at construction, so the curves must be built in the loaded mode.
    if let Some(am) = angle_mode {
        app.angle_mode = am;
        parser::set_angle_mode(am);
    }
    let mut apply_err: Option<String> = None;
    let pal = palette(palette_idx);
    for (visible, color_idx, input) in curves {
        if let Err(e) = app.add_expression(&input) {
            apply_err = Some(format!("curve {input:?}: {e}"));
            break;
        }
        let last = app.curves.len() - 1;
        app.curves[last].visible = visible;
        app.curves[last].color = pal[color_idx % pal.len()];
    }
    if let Some(e) = apply_err {
        app.no_undo = false;
        // restore_snapshot re-parses the restored curves, so put the angle
        // mode back first — the pre-load document belongs to it.
        app.angle_mode = prev_angle;
        parser::set_angle_mode(prev_angle);
        app.restore_snapshot(rollback);
        return Err(e);
    }
    // Infallible state, applied only after the document rebuilt cleanly.
    if let Some(vp) = viewport {
        app.viewport = vp;
    }
    app.palette_idx = palette_idx;
    app.equal_aspect = equal_aspect;
    app.no_undo = false;
    // One undo snapshot spans the whole load — undo restores the pre-load
    // document; the per-curve rebuild is not individually undoable.
    app.push_snapshot(rollback);
    app.cancel_drag();
    app.animation = None;
    app.def_sel = None;
    app.selected = selected.min(app.curves.len().saturating_sub(1));
    app.param_idx = 0;
    app.trace = None;
    app.pinned_points.clear();
    app.drag = None;
    app.input_mode = false;
    app.editing = None;
    app.input_buffer.clear();
    app.input_caret = 0;
    app.history_idx = None;
    app.clear_template();
    app.last_error = None;
    app.last_error_pos = None;
    Ok(())
}

/// Export the most recent visible data list or point list as CSV (`x,y`
/// rows, header included). Point lists export their actual coordinates;
/// plain lists use x = 1..n. Returns the number of points written; errors
/// when no visible dataset exists.
pub fn export_csv(app: &App, path: &std::path::Path) -> Result<usize, String> {
    let data =
        latest_regression_data(app).ok_or_else(|| "no visible data list to export".to_string())?;
    let mut out = String::from("x,y\n");
    for (x, y) in &data {
        out.push_str(&format!("{x},{y}\n"));
    }
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(data.len())
}

// ---------------------------------------------------------------------------
// Stretch: image export (PNG / SVG) of the current view.
// ---------------------------------------------------------------------------

/// Canvas size for image exports: 1200 px wide, height following the on-screen
/// plot aspect (so the export matches what the user sees), falling back to a
/// 3:2 canvas before the first frame has set `last_area`.
fn export_canvas(app: &App) -> (u32, u32) {
    // Use the app's own layout (same as the TUI) so the export aspect follows
    // the live plot region, including any sidebar-width override.
    let inner = app.layout().plot_inner;
    if inner.width >= 8 && inner.height >= 8 {
        let h = (1200 * u32::from(inner.height) / u32::from(inner.width)).clamp(400, 2000);
        (1200, h)
    } else {
        (1200, 800)
    }
}

/// One drawable of the export scene, all coordinates in world space — the
/// same sampling the TUI renderer uses, decoupled from the terminal buffer.
#[derive(Default)]
struct Scene {
    /// Polylines; `(f64::NAN, f64::NAN)` entries separate runs.
    runs: Vec<(Color, Vec<(f64, f64)>)>,
    /// Marching-squares boundary segments (implicit curves, inequality edges).
    segments: Vec<(Color, Vec<Segment>)>,
    /// Data-list points, drawn as dots.
    dots: Vec<(Color, Vec<(f64, f64)>)>,
    /// Regression residual points `(color, points)` — drawn as `×` crosses
    /// (distinct from data dots) by both exporters.
    residuals: Vec<(Color, Vec<(f64, f64)>)>,
    /// Analysis markers `(x, y, kind, color)`; kind: 0 root, 1 intersection,
    /// 2 plotted point.
    markers: Vec<(f64, f64, u8, Color)>,
    /// Shaded inequality regions `(color, kind, restriction)`.
    shaded: Vec<(Color, parser::Parsed, Option<parser::Constraint>)>,
}

/// Collect everything drawable for the current viewport. `w`/`h` are the
/// export canvas size in pixels; the marching-squares lattice samples at
/// half resolution and explicit curves at 2 samples per pixel.
fn build_scene(app: &App, w: u32, h: u32) -> Scene {
    let vp = &app.viewport;
    let mut scene = Scene::default();
    let lattice = Rect::new(0, 0, (w / 2).max(2) as u16, (h / 2).max(2) as u16);
    let x_samples = (w as usize) * 2;
    for curve in app.curves.iter().filter(|c| c.visible) {
        // Bare constant values are numbers, not functions — same skip as
        // plot_curves, so exports match the on-screen plot. Declared forms
        // (`y = 3`) export like any other curve.
        if curve.is_bare_value() {
            continue;
        }
        let (kind, restriction, domain) = curve_parts(&curve.kind);
        match kind {
            parser::Parsed::Point(..) => {
                if let Some((x, y)) = curve.as_point() {
                    scene.markers.push((x, y, 2, curve.color));
                }
            }
            parser::Parsed::PointList(pts) => {
                for (px, py) in pts.iter().take(10_000) {
                    let (x, y) = (parser::eval(px, 0.0), parser::eval(py, 0.0));
                    if x.is_finite() && y.is_finite() {
                        scene.markers.push((x, y, 2, curve.color));
                    }
                }
            }
            parser::Parsed::Surface(expr) => {
                // Isometric wireframe: sample + project like the terminal
                // renderer, then map the projected bbox onto the viewport's
                // world box so the standard world→SVG mapping lays it out.
                // (SVG pixels are square — no cell-aspect compensation.)
                let nx = (w / 3).clamp(12, 48) as usize;
                let ny = (h / 5).clamp(8, 32) as usize;
                let (lines, (umin, vmin, umax, vmax)) =
                    surface_mesh(expr, vp, nx, ny, app.surface_yaw, app.surface_pitch);
                let du = umax - umin;
                let dv = vmax - vmin;
                if du.is_finite() && dv.is_finite() && du > 0.0 && dv > 0.0 {
                    let su = vp.x_span() / du;
                    let sv = vp.y_span() / dv;
                    for line in lines {
                        let pts: Vec<(f64, f64)> = line
                            .iter()
                            .map(|&(u, v, _)| {
                                if !(u.is_finite() && v.is_finite()) {
                                    return (f64::NAN, f64::NAN);
                                }
                                // v grows downward; world y grows upward.
                                let wx = vp.x_min + (u - umin) * su;
                                let wy = vp.y_max - (v - vmin) * sv;
                                (wx, wy)
                            })
                            .collect();
                        scene.runs.push((curve.color, pts));
                    }
                }
            }
            parser::Parsed::Explicit(expr) => {
                let pts: Vec<(f64, f64)> = (0..=x_samples)
                    .map(|i| {
                        // Sample uniformly in plot space, then map to world
                        // (matches the TUI's explicit sampling): on log axes
                        // the viewport stores exponents, so x = 10^px.
                        let px = vp.x_min + vp.x_span() * (i as f64) / (x_samples as f64);
                        let x = vp.plot_to_world_x(px);
                        let y = parser::eval(expr, x);
                        match restriction {
                            Some(c) if !c.holds(x, y) => (f64::NAN, f64::NAN),
                            _ => (x, y),
                        }
                    })
                    .collect();
                scene.runs.push((curve.color, pts));
            }
            parser::Parsed::Polar(expr) => {
                let (t_min, t_max) = domain.unwrap_or((-PARAM_RANGE, PARAM_RANGE));
                let pts: Vec<(f64, f64)> = (0..=PARAM_SAMPLES)
                    .map(|i| {
                        let th = t_min + (t_max - t_min) * (i as f64) / (PARAM_SAMPLES as f64);
                        let r = parser::eval_var(expr, "theta", th);
                        let (x, y) = (r * th.cos(), r * th.sin());
                        match restriction {
                            Some(c) if !c.holds(x, y) => (f64::NAN, f64::NAN),
                            _ => (x, y),
                        }
                    })
                    .collect();
                scene.runs.push((curve.color, pts));
            }
            parser::Parsed::Parametric(xe, ye) => {
                let (t_min, t_max) = domain.unwrap_or((-PARAM_RANGE, PARAM_RANGE));
                let pts: Vec<(f64, f64)> = (0..=PARAM_SAMPLES)
                    .map(|i| {
                        let t = t_min + (t_max - t_min) * (i as f64) / (PARAM_SAMPLES as f64);
                        let (x, y) = (parser::eval_var(xe, "t", t), parser::eval_var(ye, "t", t));
                        match restriction {
                            Some(c) if !c.holds(x, y) => (f64::NAN, f64::NAN),
                            _ => (x, y),
                        }
                    })
                    .collect();
                scene.runs.push((curve.color, pts));
            }
            parser::Parsed::Implicit(expr) => {
                let f = |x: f64, y: f64| parser::eval2(expr, x, y);
                let segments = marching_squares(&f, vp, lattice);
                let kept: Vec<Segment> = segments
                    .into_iter()
                    .filter(|seg| segment_allowed(seg, restriction))
                    .collect();
                scene.segments.push((curve.color, kept));
            }
            parser::Parsed::Inequality(lhs, op, rhs) => {
                // Boundary F = lhs - rhs = 0 (same expression as plot_curves).
                let f_expr = parser::Expr::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()));
                let f = |x: f64, y: f64| parser::eval2(&f_expr, x, y);
                let segments = marching_squares(&f, vp, lattice);
                let kept: Vec<Segment> = segments
                    .into_iter()
                    .filter(|seg| segment_allowed(seg, restriction))
                    .collect();
                scene.segments.push((curve.color, kept));
                if *op != parser::CmpOp::Ne {
                    let shaded_kind = parser::Parsed::Inequality(lhs.clone(), *op, rhs.clone());
                    scene
                        .shaded
                        .push((curve.color, shaded_kind, restriction.cloned()));
                }
            }
            parser::Parsed::List(values) => {
                let dots: Vec<(f64, f64)> = values
                    .iter()
                    .take(10_000)
                    .enumerate()
                    .map(|(i, v)| (i as f64 + 1.0, *v))
                    .collect();
                scene.dots.push((curve.color, dots));
            }
            parser::Parsed::Regression(model) => {
                // Fit the most recent visible data list or point list
                // (same as plot_curves). Reuse the per-curve fit cache when
                // present so headless exports don't refit; fall back to
                // fitting on demand when it is None (export without render).
                let Some(data) = latest_regression_data(app) else {
                    continue;
                };
                let fitted = curve
                    .fit_cache
                    .as_ref()
                    .map(|(_, f)| f.expr.clone())
                    .or_else(|| fit_regression(model, &data));
                let Some(fitted) = fitted else {
                    continue;
                };
                let x_min = data.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                let x_max = data.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                if !(x_min.is_finite() && x_max.is_finite()) || x_max <= x_min {
                    continue;
                }
                let samples = (x_samples).clamp(64, 1024);
                let step = (x_max - x_min) / samples as f64;
                let pts: Vec<(f64, f64)> = (0..=samples)
                    .map(|i| {
                        let x = x_min + step * i as f64;
                        let y = parser::eval(&fitted, x);
                        match restriction {
                            Some(c) if !c.holds(x, y) || !y.is_finite() => (f64::NAN, f64::NAN),
                            _ => (x, y),
                        }
                    })
                    .collect();
                scene.runs.push((curve.color, pts));
                if app.show_residuals {
                    // Residual overlay (Shift+E) — the same points the TUI
                    // draws, so exports match the screen. They ride in
                    // `residuals`, which both exporters render as `×`
                    // crosses (distinct from data-list dots).
                    let residuals: Vec<(f64, f64)> = data
                        .iter()
                        .map(|&(x, y)| (x, y - parser::eval(&fitted, x)))
                        .filter(|&(x, r)| r.is_finite() && vp.on_screen(x, r))
                        .collect();
                    if !residuals.is_empty() {
                        scene.residuals.push((curve.color, residuals));
                    }
                }
            }
            parser::Parsed::Constrained(..) | parser::Parsed::Domain(..) => {}
        }
    }
    // Analysis markers — same rules as draw_analysis_markers (explicit curves
    // only, capped counts).
    const MAX_CURVES: usize = 8;
    const MAX_MARKS: usize = 8;
    let explicit: Vec<(&Curve, &parser::Expr)> = app
        .curves
        .iter()
        .filter(|c| c.visible)
        // Bare constant values are not functions on the graph — no
        // roots/extrema/intersections for them, matching the plot skip.
        .filter(|c| !c.is_bare_value())
        .filter_map(|c| match &c.kind {
            parser::Parsed::Explicit(e) => Some((c, e)),
            _ => None,
        })
        .collect();
    if !explicit.is_empty() && explicit.len() <= MAX_CURVES {
        for (curve, expr) in &explicit {
            let expr = *expr;
            for x in find_roots(|x| parser::eval(expr, x), vp.x_min, vp.x_max, MAX_MARKS) {
                if vp.on_screen(x, 0.0) {
                    scene.markers.push((x, 0.0, 0, curve.color));
                }
            }
            for (x, y, is_max) in
                find_extrema(|x| parser::eval(expr, x), vp.x_min, vp.x_max, MAX_MARKS)
            {
                if vp.on_screen(x, y) {
                    scene
                        .markers
                        .push((x, y, if is_max { 4 } else { 5 }, curve.color));
                }
            }
        }
        for (i, (ca, ea)) in explicit.iter().enumerate() {
            for (_cb, eb) in &explicit[i + 1..] {
                let ea = *ea;
                let eb = *eb;
                let xs = find_intersections(
                    |x| parser::eval(ea, x),
                    |x| parser::eval(eb, x),
                    vp.x_min,
                    vp.x_max,
                    MAX_MARKS,
                );
                for x in xs {
                    let y = parser::eval(ea, x);
                    if vp.on_screen(x, y) {
                        scene.markers.push((x, y, 1, ca.color));
                    }
                }
            }
        }
    }
    scene
}

/// RGB triple for a ratatui color. Curves always carry palette RGBs; anything
/// else falls back to the Mocha text color.
fn color_hex(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (205, 214, 244),
    }
}

fn hex_str(c: Color) -> String {
    let (r, g, b) = color_hex(c);
    format!("{r:02x}{g:02x}{b:02x}")
}

fn svg_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Split a world-space series into runs of finite points, breaking at
/// non-finite values and asymptote-sized jumps (same rule as
/// `rasterize_series`: a world-space jump of one viewport height or more).
fn split_runs(pts: &[(f64, f64)], y_span: f64) -> Vec<Vec<(f64, f64)>> {
    let mut runs = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut prev: Option<f64> = None;
    for &(x, y) in pts {
        if !x.is_finite() || !y.is_finite() {
            if cur.len() > 1 {
                runs.push(std::mem::take(&mut cur));
            }
            prev = None;
            continue;
        }
        if let Some(py) = prev {
            if (y - py).abs() >= y_span && cur.len() > 1 {
                runs.push(std::mem::take(&mut cur));
            }
        }
        cur.push((x, y));
        prev = Some(y);
    }
    if cur.len() > 1 {
        runs.push(cur);
    }
    runs
}

/// Stretch: export the current view as a standalone SVG — vectors, grid with
/// tick labels, shaded inequality regions, analysis markers, and a legend
/// carrying each curve's input text. Returns the file size in bytes.
pub fn export_svg(app: &App, path: &std::path::Path) -> Result<usize, String> {
    let (w, h) = export_canvas(app);
    let vp = &app.viewport;
    let scene = build_scene(app, w, h);
    // Map world -> plot space first (identity on linear axes, log10 on log
    // axes); non-positive coordinates on a log axis map to NaN and are
    // skipped below.
    let sx = |x: f64| {
        let x = vp.world_to_plot_x(x);
        if x.is_finite() {
            (x - vp.x_min) / vp.x_span() * (w as f64 - 1.0)
        } else {
            f64::NAN
        }
    };
    let sy = |y: f64| {
        let y = vp.world_to_plot_y(y);
        if y.is_finite() {
            (vp.y_max - y) / vp.y_span() * (h as f64 - 1.0)
        } else {
            f64::NAN
        }
    };
    // Keep far-offscreen coordinates bounded so the file stays sane.
    let lim = (h as f64) * 2.0;
    let clamp_x = |v: f64| v.clamp(-lim, w as f64 + lim);
    let clamp_y = |v: f64| v.clamp(-lim, h as f64 + lim);
    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"monospace\">\n"
    ));
    // Background.
    let bg = match app.theme.canvas() {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (17, 17, 27), // crust
    };
    out.push_str(&format!(
        "<rect width=\"{w}\" height=\"{h}\" fill=\"#{:02x}{:02x}{:02x}\"/>\n",
        bg.0, bg.1, bg.2
    ));
    // Grid + axes + tick labels.
    let (gr, gg, gb) = color_hex(GRID_COLOR);
    let (ar, ag, ab) = color_hex(AXIS_COLOR);
    let (tr, tg, tb) = color_hex(Color::Reset);
    let text_hex = format!("{tr:02x}{tg:02x}{tb:02x}");
    let log_x = vp.log_x();
    let log_y = vp.log_y();
    let step_x = if log_x {
        log_grid_step(vp.x_span())
    } else {
        grid_step(vp.x_span())
    };
    let step_y = if log_y {
        log_grid_step(vp.y_span())
    } else {
        grid_step(vp.y_span())
    };
    let mut gx = (vp.x_min / step_x).ceil() * step_x;
    while gx <= vp.x_max + step_x * 1e-9 {
        // On a log axis gx is an exponent; map through 10^gx like the TUI.
        let cx = if log_x {
            (gx - vp.x_min) / vp.x_span() * (w as f64 - 1.0)
        } else {
            sx(gx)
        };
        // No zero line to highlight on a log axis.
        let is_axis = !log_x && gx.abs() < step_x * 1e-9;
        let (hex, width) = if is_axis {
            (format!("{ar:02x}{ag:02x}{ab:02x}"), 1.5)
        } else {
            (format!("{gr:02x}{gg:02x}{gb:02x}"), 1.0)
        };
        out.push_str(&format!(
            "<line x1=\"{cx:.1}\" y1=\"0\" x2=\"{cx:.1}\" y2=\"{h}\" stroke=\"#{hex}\" stroke-width=\"{width}\"/>\n"
        ));
        if !is_axis {
            let ty = if log_y {
                h as f64 - 6.0
            } else {
                (sy(0.0) + 16.0).clamp(14.0, h as f64 - 6.0)
            };
            let text = if log_x {
                log_tick_label(gx)
            } else {
                fmt_num(gx)
            };
            out.push_str(&format!(
                "<text x=\"{cx:.1}\" y=\"{ty:.1}\" fill=\"#{text_hex}\" font-size=\"12\" text-anchor=\"middle\">{text}</text>\n"
            ));
        }
        gx += step_x;
    }
    let mut gy = (vp.y_min / step_y).ceil() * step_y;
    while gy <= vp.y_max + step_y * 1e-9 {
        let cy = if log_y {
            (vp.y_max - gy) / vp.y_span() * (h as f64 - 1.0)
        } else {
            sy(gy)
        };
        let is_axis = !log_y && gy.abs() < step_y * 1e-9;
        let (hex, width) = if is_axis {
            (format!("{ar:02x}{ag:02x}{ab:02x}"), 1.5)
        } else {
            (format!("{gr:02x}{gg:02x}{gb:02x}"), 1.0)
        };
        out.push_str(&format!(
            "<line x1=\"0\" y1=\"{cy:.1}\" x2=\"{w}\" y2=\"{cy:.1}\" stroke=\"#{hex}\" stroke-width=\"{width}\"/>\n"
        ));
        if !is_axis {
            let tx = if log_x {
                30.0
            } else {
                (sx(0.0) - 6.0).clamp(34.0, w as f64 - 6.0)
            };
            let text = if log_y {
                log_tick_label(gy)
            } else {
                fmt_num(gy)
            };
            out.push_str(&format!(
                "<text x=\"{tx:.1}\" y=\"{:.1}\" fill=\"#{text_hex}\" font-size=\"12\" text-anchor=\"end\">{text}</text>\n",
                cy + 4.0
            ));
        }
        gy += step_y;
    }
    // Shaded inequality regions (coarse cell grid, like the TUI's ░ fill).
    let cell = 8.0;
    for (color, kind, restriction) in &scene.shaded {
        let (lhs, op, rhs) = match kind {
            parser::Parsed::Inequality(lhs, op, rhs) => (lhs, *op, rhs),
            _ => continue,
        };
        let hex = hex_str(*color);
        let mut py = 0.0;
        while py < h as f64 {
            let mut px = 0.0;
            while px < w as f64 {
                // Pixel -> plot space -> world: on log axes the viewport
                // bounds are exponents, so the inequality must be tested
                // against the world value (10**plot), not the raw bound.
                let px_plot = vp.x_min + (px + cell / 2.0) / (w as f64) * vp.x_span();
                let py_plot = vp.y_max - (py + cell / 2.0) / (h as f64) * vp.y_span();
                let wx = vp.plot_to_world_x(px_plot);
                let wy = vp.plot_to_world_y(py_plot);
                let holds = op.test(parser::eval2(lhs, wx, wy), parser::eval2(rhs, wx, wy))
                    && restriction.as_ref().is_none_or(|c| c.holds(wx, wy));
                if holds {
                    out.push_str(&format!(
                        "<rect x=\"{px:.0}\" y=\"{py:.0}\" width=\"{cell:.0}\" height=\"{cell:.0}\" fill=\"#{hex}\" fill-opacity=\"0.22\"/>\n"
                    ));
                }
                px += cell;
            }
            py += cell;
        }
    }
    // Curve runs as polylines.
    for (color, pts) in &scene.runs {
        let hex = hex_str(*color);
        for run in split_runs(pts, vp.y_span()) {
            let mut points = String::new();
            for &(x, y) in &run {
                let (cx, cy) = (sx(x), sy(y));
                if !cx.is_finite() || !cy.is_finite() {
                    continue; // e.g. non-positive coordinate on a log axis
                }
                points.push_str(&format!("{:.1},{:.1} ", clamp_x(cx), clamp_y(cy)));
            }
            if points.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "<polyline points=\"{}\" fill=\"none\" stroke=\"#{hex}\" stroke-width=\"2\" stroke-linejoin=\"round\"/>\n",
                points.trim_end()
            ));
        }
    }
    // Implicit / inequality boundaries.
    for (color, segs) in &scene.segments {
        let hex = hex_str(*color);
        let mut d = String::new();
        for seg in segs {
            let (x0, y0) = (sx(seg[0].0), sy(seg[0].1));
            let (x1, y1) = (sx(seg[1].0), sy(seg[1].1));
            if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
                continue;
            }
            d.push_str(&format!(
                "M{:.1} {:.1} L{:.1} {:.1} ",
                clamp_x(x0),
                clamp_y(y0),
                clamp_x(x1),
                clamp_y(y1)
            ));
        }
        if !d.is_empty() {
            out.push_str(&format!(
                "<path d=\"{}\" fill=\"none\" stroke=\"#{hex}\" stroke-width=\"2\"/>\n",
                d.trim_end()
            ));
        }
    }
    // Data-list dots.
    for (color, dots) in &scene.dots {
        let hex = hex_str(*color);
        for &(x, y) in dots {
            let (cx, cy) = (sx(x), sy(y));
            if !cx.is_finite() || !cy.is_finite() {
                continue;
            }
            if cx < -4.0 || cx > w as f64 + 4.0 || cy < -4.0 || cy > h as f64 + 4.0 {
                continue;
            }
            out.push_str(&format!(
                "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"3\" fill=\"#{hex}\"/>\n"
            ));
        }
    }
    // Regression residuals: `×` crosses, visually distinct from data dots.
    for (color, residuals) in &scene.residuals {
        let hex = hex_str(*color);
        for &(x, y) in residuals {
            let (cx, cy) = (sx(x), sy(y));
            if !cx.is_finite() || !cy.is_finite() {
                continue;
            }
            if cx < -4.0 || cx > w as f64 + 4.0 || cy < -4.0 || cy > h as f64 + 4.0 {
                continue;
            }
            let r = 4.0;
            out.push_str(&format!(
                "<path d=\"M{:.1} {:.1} L{:.1} {:.1} M{:.1} {:.1} L{:.1} {:.1}\" fill=\"none\" stroke=\"#{hex}\" stroke-width=\"1.5\"/>\n",
                cx - r, cy - r, cx + r, cy + r, cx - r, cy + r, cx + r, cy - r
            ));
        }
    }
    // Analysis markers: roots = hollow diamond, intersections = filled
    // diamond, extrema = triangles (up = max, down = min), points = filled
    // disc with coordinate label.
    for (x, y, kind, color) in &scene.markers {
        let (cx, cy) = (sx(*x), sy(*y));
        if !cx.is_finite() || !cy.is_finite() {
            continue;
        }
        if cx < -10.0 || cx > w as f64 + 10.0 || cy < -10.0 || cy > h as f64 + 10.0 {
            continue;
        }
        let hex = hex_str(*color);
        let r = 6.0;
        match kind {
            0 => out.push_str(&format!(
                "<path d=\"M{cx:.1} {:.1} L{:.1} {cy:.1} L{cx:.1} {:.1} L{:.1} {cy:.1} Z\" fill=\"none\" stroke=\"#{hex}\" stroke-width=\"2\"/>\n",
                cy - r, cx + r, cy + r, cx - r
            )),
            1 => out.push_str(&format!(
                "<path d=\"M{cx:.1} {:.1} L{:.1} {cy:.1} L{cx:.1} {:.1} L{:.1} {cy:.1} Z\" fill=\"#{hex}\"/>\n",
                cy - r, cx + r, cy + r, cx - r
            )),
            4 | 5 => {
                // Extremum triangle: apex up for maxima, down for minima.
                let (ty, by) = if *kind == 4 {
                    (cy - r, cy + r)
                } else {
                    (cy + r, cy - r)
                };
                out.push_str(&format!(
                    "<path d=\"M{cx:.1} {ty:.1} L{:.1} {by:.1} L{:.1} {by:.1} Z\" fill=\"#{hex}\"/>\n",
                    cx + r, cx - r
                ));
            }
            _ => {
                out.push_str(&format!(
                    "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"4\" fill=\"#{hex}\"/>\n"
                ));
                out.push_str(&format!(
                    "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"#{hex}\" font-size=\"12\">({}, {})</text>\n",
                    cx + 8.0,
                    cy - 8.0,
                    fmt_num(*x),
                    fmt_num(*y)
                ));
            }
        }
    }
    // Legend: curve swatches with input text, top right. Each entry rides
    // an opaque background pill so curves and tick labels underneath never
    // bleed through, and entries that would overflow a short canvas are
    // dropped instead of running off the bottom edge.
    let bg_hex = format!("#{:02x}{:02x}{:02x}", bg.0, bg.1, bg.2);
    let max_entries = (((h as f64 - 16.0) / 18.0).floor() as usize).max(1);
    let mut ly = 24.0;
    for curve in app.curves.iter().filter(|c| c.visible).take(max_entries) {
        let hex = hex_str(curve.color);
        // Pill: 4 px left pad before the swatch, 6 px right pad past the
        // text (monospace 13 px ≈ 7.2 px/char).
        let text_w = curve.input.chars().count() as f64 * 7.2 + 8.0;
        out.push_str(&format!(
            "<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"17\" rx=\"4\" fill=\"{bg_hex}\"/>\n",
            w as f64 - 254.0,
            ly - 12.5,
            42.0 + text_w
        ));
        out.push_str(&format!(
            "<line x1=\"{}\" y1=\"{ly:.0}\" x2=\"{}\" y2=\"{ly:.0}\" stroke=\"#{hex}\" stroke-width=\"3\"/>\n",
            w as f64 - 250.0,
            w as f64 - 226.0
        ));
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{:.0}\" fill=\"#{text_hex}\" font-size=\"13\">{}</text>\n",
            w as f64 - 218.0,
            ly + 4.0,
            svg_escape(&curve.input)
        ));
        ly += 18.0;
    }
    out.push_str("</svg>\n");
    std::fs::write(path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(out.len())
}

/// Set one pixel, ignoring out-of-bounds coordinates.
fn png_set(img: &mut RgbImage, x: i64, y: i64, rgb: (u8, u8, u8)) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    if x >= 0 && y >= 0 && x < w && y < h {
        img.put_pixel(x as u32, y as u32, Rgb([rgb.0, rgb.1, rgb.2]));
    }
}

/// Fill an axis-aligned block (clipped to the canvas).
fn png_block(img: &mut RgbImage, x: i64, y: i64, w: i64, h: i64, rgb: (u8, u8, u8)) {
    for dy in 0..h {
        for dx in 0..w {
            png_set(img, x + dx, y + dy, rgb);
        }
    }
}

/// Bresenham line, `thick` px wide.
fn png_line(img: &mut RgbImage, x0: f64, y0: f64, x1: f64, y1: f64, rgb: (u8, u8, u8), thick: i64) {
    let mut x = x0.round() as i64;
    let mut y = y0.round() as i64;
    let (xe, ye) = (x1.round() as i64, y1.round() as i64);
    let dx = (xe - x).abs();
    let dy = (ye - y).abs();
    let sxg = if x < xe { 1 } else { -1 };
    let syg = if y < ye { 1 } else { -1 };
    let mut err = dx - dy;
    loop {
        png_block(img, x - thick / 2, y - thick / 2, thick, thick, rgb);
        if x == xe && y == ye {
            break;
        }
        let e2 = 2 * err;
        if e2 > -dy {
            err -= dy;
            x += sxg;
        }
        if e2 < dx {
            err += dx;
            y += syg;
        }
    }
}

/// Diamond marker; `hollow` draws a ring instead of a filled shape.
fn png_diamond(img: &mut RgbImage, cx: i64, cy: i64, r: i64, rgb: (u8, u8, u8), hollow: bool) {
    for dy in -r..=r {
        for dx in -r..=r {
            let d = dx.abs() + dy.abs(); // Manhattan distance = diamond
            if d <= r && (!hollow || d >= r - 1) {
                png_set(img, cx + dx, cy + dy, rgb);
            }
        }
    }
}

/// Filled disc.
fn png_disc(img: &mut RgbImage, cx: i64, cy: i64, r: i64, rgb: (u8, u8, u8)) {
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r * r {
                png_set(img, cx + dx, cy + dy, rgb);
            }
        }
    }
}

/// Filled triangle for extrema markers: apex up (`up = true`, maxima) or
/// down (minima), base horizontal through the centroid row.
fn png_tri(img: &mut RgbImage, cx: i64, cy: i64, r: i64, rgb: (u8, u8, u8), up: bool) {
    for dy in -r..=r {
        // Half-width shrinks linearly from the base to the apex.
        let t = if up {
            (r - dy) as f64 / (2 * r) as f64
        } else {
            (r + dy) as f64 / (2 * r) as f64
        };
        let half = (r as f64 * t).round() as i64;
        for dx in -half..=half {
            png_set(img, cx + dx, cy + dy, rgb);
        }
    }
}

/// Stretch: export the current view as a PNG raster — grid, shaded regions,
/// curves, dots, and analysis markers (no text labels; use the SVG export
/// for labeled output). Returns the canvas size.
pub fn export_png(app: &App, path: &std::path::Path) -> Result<(u32, u32), String> {
    let (w, h) = export_canvas(app);
    let vp = &app.viewport;
    let scene = build_scene(app, w, h);
    let bg = match app.theme.canvas() {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (17, 17, 27), // crust
    };
    let mut img = RgbImage::from_pixel(w, h, Rgb([bg.0, bg.1, bg.2]));
    // Map world -> plot space first (identity on linear axes, log10 on log
    // axes); non-positive coordinates on a log axis map to NaN and are
    // skipped below.
    let sx = |x: f64| {
        let x = vp.world_to_plot_x(x);
        if x.is_finite() {
            (x - vp.x_min) / vp.x_span() * (w as f64 - 1.0)
        } else {
            f64::NAN
        }
    };
    let sy = |y: f64| {
        let y = vp.world_to_plot_y(y);
        if y.is_finite() {
            (vp.y_max - y) / vp.y_span() * (h as f64 - 1.0)
        } else {
            f64::NAN
        }
    };
    // Grid + axes.
    let grid_rgb = color_hex(GRID_COLOR);
    let axis_rgb = color_hex(AXIS_COLOR);
    let log_x = vp.log_x();
    let log_y = vp.log_y();
    let step_x = if log_x {
        log_grid_step(vp.x_span())
    } else {
        grid_step(vp.x_span())
    };
    let step_y = if log_y {
        log_grid_step(vp.y_span())
    } else {
        grid_step(vp.y_span())
    };
    let mut gx = (vp.x_min / step_x).ceil() * step_x;
    while gx <= vp.x_max + step_x * 1e-9 {
        // On a log axis gx is an exponent; map through 10^gx like the TUI.
        let cx = if log_x {
            (gx - vp.x_min) / vp.x_span() * (w as f64 - 1.0)
        } else {
            sx(gx)
        };
        // No zero line to highlight on a log axis.
        let is_axis = !log_x && gx.abs() < step_x * 1e-9;
        let rgb = if is_axis { axis_rgb } else { grid_rgb };
        let cx = cx.round() as i64;
        for y in 0..h as i64 {
            png_set(&mut img, cx, y, rgb);
        }
        gx += step_x;
    }
    let mut gy = (vp.y_min / step_y).ceil() * step_y;
    while gy <= vp.y_max + step_y * 1e-9 {
        let cy = if log_y {
            (vp.y_max - gy) / vp.y_span() * (h as f64 - 1.0)
        } else {
            sy(gy)
        };
        let is_axis = !log_y && gy.abs() < step_y * 1e-9;
        let rgb = if is_axis { axis_rgb } else { grid_rgb };
        let cy = cy.round() as i64;
        for x in 0..w as i64 {
            png_set(&mut img, x, cy, rgb);
        }
        gy += step_y;
    }
    // Shaded regions: 4 px cells blended 25% toward the curve color. The
    // 4 px sampling step quarters the eval2 count (~60k samples per
    // inequality on a 1200×800 canvas instead of ~240k) while the 25%
    // blend keeps the blocky shading visually clean.
    let shade = |c: (u8, u8, u8)| -> (u8, u8, u8) {
        (
            ((u16::from(bg.0) * 3 + u16::from(c.0)) / 4) as u8,
            ((u16::from(bg.1) * 3 + u16::from(c.1)) / 4) as u8,
            ((u16::from(bg.2) * 3 + u16::from(c.2)) / 4) as u8,
        )
    };
    for (color, kind, restriction) in &scene.shaded {
        let (lhs, op, rhs) = match kind {
            parser::Parsed::Inequality(lhs, op, rhs) => (lhs, *op, rhs),
            _ => continue,
        };
        let rgb = shade(color_hex(*color));
        let mut py = 0i64;
        while py < h as i64 {
            let mut px = 0i64;
            while px < w as i64 {
                // Cell-center sample: pixel -> plot space -> world (see
                // export_svg): on log axes the inequality is tested against
                // the world value.
                let px_plot = vp.x_min + (px as f64 + 2.0) / (w as f64) * vp.x_span();
                let py_plot = vp.y_max - (py as f64 + 2.0) / (h as f64) * vp.y_span();
                let wx = vp.plot_to_world_x(px_plot);
                let wy = vp.plot_to_world_y(py_plot);
                if op.test(parser::eval2(lhs, wx, wy), parser::eval2(rhs, wx, wy))
                    && restriction.as_ref().is_none_or(|c| c.holds(wx, wy))
                {
                    png_block(&mut img, px, py, 4, 4, rgb);
                }
                px += 4;
            }
            py += 4;
        }
    }
    // Curve runs: split into finite runs first (non-finite samples and
    // asymptote-sized jumps, same rule as export_svg) so a pole like `1/x`
    // never draws a vertical connector across the canvas; clamp endpoints to
    // just outside the canvas.
    for (color, pts) in &scene.runs {
        let rgb = color_hex(*color);
        for run in split_runs(pts, vp.y_span()) {
            let mut prev: Option<(f64, f64)> = None;
            for &(x, y) in &run {
                let (px, py) = (sx(x), sy(y));
                if !px.is_finite() || !py.is_finite() {
                    // e.g. non-positive coordinate on a log axis: break
                    // the run rather than draw a stray connector.
                    prev = None;
                    continue;
                }
                if let Some((qx, qy)) = prev {
                    png_line(
                        &mut img,
                        qx.clamp(-2.0, w as f64 + 1.0),
                        qy.clamp(-2.0, h as f64 + 1.0),
                        px.clamp(-2.0, w as f64 + 1.0),
                        py.clamp(-2.0, h as f64 + 1.0),
                        rgb,
                        2,
                    );
                }
                prev = Some((px, py));
            }
        }
    }
    // Boundaries (implicit / inequality edges).
    for (color, segs) in &scene.segments {
        let rgb = color_hex(*color);
        for seg in segs {
            let (x0, y0) = (sx(seg[0].0), sy(seg[0].1));
            let (x1, y1) = (sx(seg[1].0), sy(seg[1].1));
            if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
                continue;
            }
            png_line(&mut img, x0, y0, x1, y1, rgb, 2);
        }
    }
    // Data dots.
    for (color, dots) in &scene.dots {
        let rgb = color_hex(*color);
        for &(x, y) in dots {
            let (cx, cy) = (sx(x), sy(y));
            if !cx.is_finite() || !cy.is_finite() {
                continue;
            }
            let (cx, cy) = (cx.round() as i64, cy.round() as i64);
            png_block(&mut img, cx - 1, cy - 1, 3, 3, rgb);
        }
    }
    // Regression residuals: crisp `×` crosses (two 1 px diagonals), distinct
    // from the 3×3 data dots.
    for (color, residuals) in &scene.residuals {
        let rgb = color_hex(*color);
        for &(x, y) in residuals {
            let (cx, cy) = (sx(x), sy(y));
            if !cx.is_finite() || !cy.is_finite() {
                continue;
            }
            png_line(&mut img, cx - 3.0, cy - 3.0, cx + 3.0, cy + 3.0, rgb, 1);
            png_line(&mut img, cx - 3.0, cy + 3.0, cx + 3.0, cy - 3.0, rgb, 1);
        }
    }
    // Analysis markers.
    for (x, y, kind, color) in &scene.markers {
        let (cx, cy) = (sx(*x), sy(*y));
        if !cx.is_finite() || !cy.is_finite() {
            continue;
        }
        let (cx, cy) = (cx.round() as i64, cy.round() as i64);
        let rgb = color_hex(*color);
        match kind {
            0 => png_diamond(&mut img, cx, cy, 5, rgb, true),
            1 => png_diamond(&mut img, cx, cy, 5, rgb, false),
            4 => png_tri(&mut img, cx, cy, 5, rgb, true),
            5 => png_tri(&mut img, cx, cy, 5, rgb, false),
            _ => png_disc(&mut img, cx, cy, 3, rgb),
        }
    }
    img.save(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((w, h))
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
    fn plot_cache_reuses_static_layers() {
        let mut app = App::empty();
        app.add_expression("x^2 - 1").unwrap();
        app.add_expression("sin(x)").unwrap();
        // Cold frame builds the cache.
        let buf1 = render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, 1);
        assert_eq!(app.plot_cache_hits, 0);
        // Identical warm frame blits the cache — same pixels, no rebuild.
        let buf2 = render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, 1);
        assert_eq!(app.plot_cache_hits, 1);
        assert_eq!(buf1.content(), buf2.content());
        // Hover-only state (trace + pinned callout) draws on top of the
        // cache and must not trigger a rebuild.
        app.trace = Some((0, 1.0, 0.0));
        app.pinned_points.push((0, 1.0, 0.0));
        let buf3 = render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, 1, "hover must not rebuild");
        assert_eq!(app.plot_cache_hits, 2);
        assert_ne!(buf2.content(), buf3.content(), "trace/pin layers drew");
        // Selection and overlay visibility are not part of the key either.
        app.selected = 1;
        app.help_visible = true;
        app.library_visible = true;
        app.table_visible = true;
        render_to_buffer(&mut app, 60, 20);
        assert_eq!(
            app.plot_cache_rebuilds, 1,
            "selection/overlays must not rebuild"
        );
        // State the key does capture rebuilds: panning the viewport shifts
        // every geometry.
        app.viewport.x_min += 2.0;
        app.viewport.x_max += 2.0;
        let buf5 = render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, 2);
        assert_ne!(buf3.content(), buf5.content());
        // Adding a definition changes user_vars — rebuild.
        app.add_expression("a = 2").unwrap();
        render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, 3);
    }

    #[test]
    fn m6_live_preview_ghost() {
        let mut app = App::default();
        let baseline = app.curves.len();
        // Type a valid expression in input mode: the ghost paints into the
        // plot, but the curve list stays clean and the ghost pops after.
        app.handle_key(key(KeyCode::Char('i')));
        for ch in "x^2".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(app.curves.len(), baseline);
        let buf = render_to_buffer(&mut app, 100, 30);
        assert_eq!(app.curves.len(), baseline, "ghost popped after render");
        // The ghost's DarkGray pixels prove the preview actually painted.
        let gray = buf
            .content()
            .iter()
            .filter(|c| c.fg == Color::DarkGray && c.symbol() != " ")
            .count();
        assert!(gray > 0, "preview ghost painted DarkGray cells");
        // Malformed input: no ghost, no panic, list still clean.
        app.input_buffer = "x^2 +".to_string();
        let _ = render_to_buffer(&mut app, 100, 30);
        assert_eq!(app.curves.len(), baseline);
    }

    #[test]
    fn m6_function_library() {
        let mut app = App::default();
        // `l` opens the library overlay.
        app.handle_key(key(KeyCode::Char('l')));
        assert!(app.library_visible);
        // Type a filter; the three polar examples remain.
        for ch in "polar".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(app.library_query, "polar");
        assert_eq!(app.library_matches().len(), 3);
        // Enter loads the highlighted example into the input bar.
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.library_visible);
        assert!(app.input_mode);
        assert_eq!(app.input_buffer, "r = cos(2theta)");
        // Leave input mode; an empty query shows the whole library.
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.input_mode);
        app.handle_key(key(KeyCode::Char('l')));
        assert_eq!(app.library_matches().len(), LIBRARY.len());
        // Rendering with the library open must not panic.
        let _ = render_to_buffer(&mut app, 100, 45);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.library_visible);
    }

    #[test]
    fn m6_surface_wireframe() {
        // Mesh geometry: z = x² + y² over [-1, 1]² on a 4x4 grid.
        let vp = Viewport {
            x_min: -1.0,
            x_max: 1.0,
            y_min: -1.0,
            y_max: 1.0,
            scale: AxisScale::Linear,
        };
        let parser::Parsed::Surface(expr) = parser::parse_curve("z = x^2 + y^2").unwrap() else {
            panic!("expected Surface")
        };
        let (lines, (umin, vmin, umax, vmax)) = surface_mesh(&expr, &vp, 4, 4, 0.0, 0.0);
        assert_eq!(lines.len(), 10, "5 constant-y rows + 5 constant-x columns");
        let cos30 = 0.8660254037844387;
        // u = (x - y) cos30° spans [-2cos30°, 2cos30°] over the domain.
        assert!((umin + 2.0 * cos30).abs() < 1e-9);
        assert!((umax - 2.0 * cos30).abs() < 1e-9);
        // v = (x+y)/2 - x² - y²: minimum at the corner (-1,-1) is -3; the
        // grid maximum is 0 at the origin (the analytic max 1/8 is off-grid).
        assert!((vmin + 3.0).abs() < 1e-9);
        assert!(vmax.abs() < 1e-9);
        // Undefined samples stay NaN: 1/(x²+y²) has a hole at the origin,
        // which is a grid vertex on this lattice.
        let parser::Parsed::Surface(holey) = parser::parse_curve("z = 1 / (x^2 + y^2)").unwrap()
        else {
            panic!("expected Surface")
        };
        let (holed, _) = surface_mesh(&holey, &vp, 4, 4, 0.0, 0.0);
        assert!(
            holed.iter().flatten().any(|p| p.0.is_nan()),
            "undefined sample leaves a hole"
        );

        // End-to-end: commit a surface and render the wireframe.
        let mut app = App::default();
        let baseline = app.curves.len(); // default app seeds a demo curve
        app.handle_key(key(KeyCode::Char('i')));
        for ch in "z = x^2 - y^2".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves.len(), baseline + 1);
        let buf = render_to_buffer(&mut app, 100, 30);
        // Height-shaded wireframe: denser dots (∙ • ●) mark higher elevations.
        let dots = buf
            .content()
            .iter()
            .filter(|c| matches!(c.symbol(), "∙" | "•" | "●"))
            .count();
        assert!(dots > 0, "surface wireframe painted");
        // SVG export: the wireframe becomes world-space polylines.
        let scene = build_scene(&app, 800, 600);
        assert!(!scene.runs.is_empty(), "surface exported as runs");
    }

    #[test]
    fn surface_rotation_keys_and_cache_invalidation() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("z = x^2 + y^2").expect("add surface");
        let _buf = render_to_buffer(&mut app, 60, 20);
        let cold = app.plot_cache_rebuilds;
        assert_eq!(cold, 1);

        // Alt+Right / Alt+Left step yaw by ±0.15 rad...
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        assert!((app.surface_yaw - 0.15).abs() < 1e-12);
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::ALT));
        assert!(app.surface_yaw.abs() < 1e-12);
        // ...and pitch clamps at ±1.2 rad.
        for _ in 0..12 {
            app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::ALT));
        }
        assert!(
            (app.surface_pitch - 1.2).abs() < 1e-9,
            "pitch clamps at +1.2, got {}",
            app.surface_pitch
        );
        for _ in 0..20 {
            app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT));
        }
        assert!(
            (app.surface_pitch + 1.2).abs() < 1e-9,
            "pitch clamps at -1.2, got {}",
            app.surface_pitch
        );

        // A rendered rotation step rebuilds the cached canvas exactly once
        // (yaw/pitch bits are part of the cache key).
        app.surface_pitch = 0.0;
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        let _buf = render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, cold + 1, "rotation rebuilds once");
        // The next identical frame blits instead of rebuilding.
        let _buf = render_to_buffer(&mut app, 60, 20);
        assert_eq!(app.plot_cache_rebuilds, cold + 1, "rotated frame caches");

        // `g` resets the viewport and the surface rotation.
        app.handle_key(key(KeyCode::Char('g')));
        assert_eq!(app.surface_yaw, 0.0);
        assert_eq!(app.surface_pitch, 0.0);
    }

    #[test]
    fn surface_rotation_is_a_cache_noop_on_two_d_plots() {
        // Non-surface plots must be untouched by rotation keys: the cache
        // key gates the yaw/pitch bits on a Surface curve being present.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("sin(x)").expect("add curve");
        let _buf = render_to_buffer(&mut app, 60, 20);
        let cold = app.plot_cache_rebuilds;
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        assert!(app.surface_yaw != 0.0);
        let _buf = render_to_buffer(&mut app, 60, 20);
        assert_eq!(
            app.plot_cache_rebuilds, cold,
            "2D plots never rebuild from rotation"
        );
        assert!(app.plot_cache_hits >= 1);
    }

    /// `has_surface` in `plot_cache_key` unwraps wrappers via `curve_parts`,
    /// so a Surface inside `Constrained` or `Domain` still gates the
    /// rotation bits in (rotating must rebuild), while plain 2D plots stay
    /// a no-op (covered by `surface_rotation_is_a_cache_noop_on_two_d_plots`).
    #[test]
    fn wrapped_surface_still_gates_rotation_bits() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("z = x^2 + y^2").expect("surface");
        // Wrap the parsed Surface by hand — the parser itself rejects
        // restrictions on surfaces, so composition only exists at the type
        // level, but `curve_parts` must see through it either way.
        let expr = match &app.curves[0].kind {
            parser::Parsed::Surface(e) => e.clone(),
            other => panic!("expected Surface, got {other:?}"),
        };
        app.curves[0].kind = parser::Parsed::Constrained(
            Box::new(parser::Parsed::Surface(expr.clone())),
            parser::Constraint { checks: vec![] },
        );
        let _buf = render_to_buffer(&mut app, 80, 24);
        let cold = app.plot_cache_rebuilds;
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        let _buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(
            app.plot_cache_rebuilds,
            cold + 1,
            "Constrained-wrapped Surface must rebuild on rotation"
        );

        app.curves[0].kind =
            parser::Parsed::Domain(Box::new(parser::Parsed::Surface(expr)), -5.0, 5.0);
        let _buf = render_to_buffer(&mut app, 80, 24);
        let cold = app.plot_cache_rebuilds;
        app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::ALT));
        let _buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(
            app.plot_cache_rebuilds,
            cold + 1,
            "Domain-wrapped Surface must rebuild on rotation"
        );
    }

    /// Stage 2: leaving the plot area must never leave stale readout
    /// characters behind. `render_plot` blits the full inner.width ×
    /// inner.height canvas from `PlotCache` onto the frame buffer before
    /// `draw_pinned`/`draw_trace` run, and `draw_cursor_readout` returns
    /// immediately when `cursor_cell` is None — so the freshly blitted
    /// cells overwrite whatever the previous frame's readout drew. This
    /// test reuses ONE TestBackend across frames so stale characters
    /// would genuinely survive a broken blit.
    #[test]
    fn cursor_readout_clears_when_leaving_plot() {
        let mut app = App::default();
        let mut terminal = ratatui::Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        terminal
            .draw(|frame| render(&mut app, frame))
            .expect("cold draw");
        let inner = compute_layout(Rect::new(0, 0, 80, 24)).plot_inner;
        let rebuilds = app.plot_cache_rebuilds;
        let readout_row = inner.y + inner.height - 1;
        let row_text = |buf: &Buffer| -> String {
            (inner.x..inner.x + inner.width)
                .map(|x| buf[(x, readout_row)].symbol())
                .collect()
        };

        // Hover the center of the plot: the (x.xxx, y.xxx) readout shows
        // up on the plot area's bottom row.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: inner.x + inner.width / 2,
            row: inner.y + inner.height / 2,
            modifiers: KeyModifiers::NONE,
        });
        terminal
            .draw(|frame| render(&mut app, frame))
            .expect("hover draw");
        assert!(
            app.cursor_cell.is_some(),
            "hover inside the plot sets the cell"
        );
        let buf = terminal.backend().buffer().clone();
        let text = row_text(&buf);
        assert!(
            text.contains('(') && text.contains(')'),
            "readout missing from the bottom row: {text:?}"
        );

        // Move outside the plot area: cursor_cell clears, the readout must
        // not survive into the next frame, and nothing may rebuild.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert!(
            app.cursor_cell.is_none(),
            "outside the plot clears the cell"
        );
        terminal
            .draw(|frame| render(&mut app, frame))
            .expect("exit draw");
        assert_eq!(
            app.plot_cache_rebuilds, rebuilds,
            "cursor exit never rebuilds the canvas"
        );
        let buf = terminal.backend().buffer().clone();
        let text = row_text(&buf);
        assert!(
            !text.contains('('),
            "stale readout characters survived the blit: {text:?}"
        );
    }

    /// Stage 3: Shift+T toggles the tangent overlay; with the trace on an
    /// explicit curve it draws the local tangent and the `m = …` slope
    /// label — and the whole overlay lives in the per-frame layer, so the
    /// PlotCache must not rebuild.
    #[test]
    fn tangent_overlay_draws_and_preserves_cache() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x^2").expect("curve");
        let _buf = render_to_buffer(&mut app, 80, 24);
        let cold = app.plot_cache_rebuilds;

        // Toggle the overlay on and trace (0, 1) on x^2, where f'(1) = 2.
        app.handle_key(press(KeyCode::Char('T'), KeyModifiers::SHIFT));
        assert!(app.show_tangent, "Shift+T enables the overlay");
        app.trace = Some((0, 1.0, 1.0));
        let buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(
            app.plot_cache_rebuilds, cold,
            "tangent overlay never rebuilds the cached canvas"
        );
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(
            text.contains("m = 2"),
            "slope label missing from the frame: {text:?}"
        );

        // Toggling off removes the label again (still no rebuild).
        app.handle_key(press(KeyCode::Char('T'), KeyModifiers::SHIFT));
        assert!(!app.show_tangent);
        let buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(app.plot_cache_rebuilds, cold);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(!text.contains("m = 2"), "label survived the toggle-off");
    }

    /// Stage 4 audit: one rotation step rebuilds the cached canvas exactly
    /// once; a subsequent hover (mouse `Moved`) blits from cache without
    /// rebuilding. Selection and overlay toggles stay rebuild-free too.
    #[test]
    fn surface_rotation_then_hover_cache_audit() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("z = x^2 + y^2").expect("surface");
        let _buf = render_to_buffer(&mut app, 80, 24);
        let cold = app.plot_cache_rebuilds;
        let hits0 = app.plot_cache_hits;
        assert_eq!(cold, 1, "first frame builds the cache");

        // One Alt+Right step → exactly one rebuild.
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT));
        let _buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(app.plot_cache_rebuilds, cold + 1, "rotation rebuilds once");
        assert_eq!(app.plot_cache_hits, hits0, "rotation is not a hit");

        // Hover (mouse Moved) → cache hit, no rebuild.
        let inner = compute_layout(Rect::new(0, 0, 80, 24)).plot_inner;
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: inner.x + inner.width / 2,
            row: inner.y + inner.height / 2,
            modifiers: KeyModifiers::NONE,
        });
        let _buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(app.plot_cache_rebuilds, cold + 1, "hover never rebuilds");
        assert!(app.plot_cache_hits > hits0, "hover blits from cache");

        // Selection and overlay toggles stay rebuild-free.
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Char('h')));
        let _buf = render_to_buffer(&mut app, 80, 24);
        assert_eq!(
            app.plot_cache_rebuilds,
            cold + 1,
            "selection/help toggle never rebuilds"
        );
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
    fn grid_step_uses_one_two_five_sequence() {
        // Small spans get sub-unit 1-2-5 steps.
        assert!((grid_step(0.5) - 0.05).abs() < 1e-12, "span 0.5 → 0.05");
        assert!((grid_step(0.08) - 0.01).abs() < 1e-12, "span 0.08 → 0.01");
        // Large spans stay on the sequence.
        assert!((grid_step(100.0) - 10.0).abs() < 1e-12, "span 100 → 10");
        assert!((grid_step(20.0) - 2.0).abs() < 1e-12, "span 20 → 2");
        // Across a range of spans: line count stays in the ~5-12 target and
        // every step is 1, 2, or 5 times a power of ten.
        for span in [0.001f64, 0.5, 1.0, 7.3, 20.0, 100.0, 1234.5, 1e6] {
            let s = grid_step(span);
            let lines = span / s;
            assert!(
                (4.0..=(12.0 + 1e-9)).contains(&lines),
                "span {span}: step {s} gives {lines} lines"
            );
            let mantissa = s / 10f64.powf(s.log10().floor());
            assert!(
                (mantissa - 1.0).abs() < 1e-9
                    || (mantissa - 2.0).abs() < 1e-9
                    || (mantissa - 5.0).abs() < 1e-9,
                "span {span}: step {s} is not on the 1-2-5 sequence"
            );
        }
        // Degenerate spans fall back to 1.0.
        assert_eq!(grid_step(0.0), 1.0);
        assert_eq!(grid_step(-5.0), 1.0);
        assert_eq!(grid_step(f64::NAN), 1.0);
        assert_eq!(grid_step(f64::INFINITY), 1.0);
    }

    #[test]
    fn zoom_at_keeps_anchor_screen_position() {
        let mut vp = Viewport {
            x_min: -5.0,
            x_max: 15.0,
            y_min: -3.0,
            y_max: 9.0,
            scale: AxisScale::Linear,
        };
        // Asymmetric anchor: 65% across x, 1/6 up y.
        let (ax, ay) = (8.0, -1.0);
        let fx = (ax - vp.x_min) / vp.x_span();
        let fy = (ay - vp.y_min) / vp.y_span();
        let (x0, y0) = (vp.x_span(), vp.y_span());
        let mut expected = (x0, y0);
        for factor in [0.5f64, 0.1, 2.0, 1.7] {
            vp.zoom_at(factor, ax, ay);
            let nfx = (ax - vp.x_min) / vp.x_span();
            let nfy = (ay - vp.y_min) / vp.y_span();
            assert!((nfx - fx).abs() < 1e-9, "x frac drifted: {nfx} vs {fx}");
            assert!((nfy - fy).abs() < 1e-9, "y frac drifted: {nfy} vs {fy}");
            expected.0 *= factor;
            expected.1 *= factor;
            assert!(
                (vp.x_span() - expected.0).abs() < 1e-9,
                "x span scaled by factor"
            );
            assert!(
                (vp.y_span() - expected.1).abs() < 1e-9,
                "y span scaled by factor"
            );
        }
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
    fn viewport_rejects_poisoning_mutations() {
        // Stress testing (Dec 2026): ~3.9k consecutive scroll-zoom-outs
        // overflowed the span to ±inf, after which the center computation
        // produced NaN and no pan/zoom could recover — only reset. Mutations
        // that would poison the viewport must be ignored instead.
        let mut vp = Viewport::default();
        for _ in 0..20_000 {
            vp.zoom(1.2);
            assert!(vp.x_min.is_finite() && vp.x_max.is_finite());
            assert!(vp.y_min.is_finite() && vp.y_max.is_finite());
            assert!(vp.x_min < vp.x_max && vp.y_min < vp.y_max);
        }
        // Hostile factors are ignored, and the view stays usable.
        vp.zoom(f64::NAN);
        vp.zoom(f64::INFINITY);
        vp.zoom(0.0);
        vp.zoom(-1.0);
        vp.pan(f64::MAX, 0.0);
        vp.pan(f64::NAN, 1.0);
        vp.zoom_at(f64::MAX, 0.0, 0.0);
        vp.zoom_at(f64::NAN, 0.0, 0.0);
        assert!(vp.x_min.is_finite() && vp.x_max.is_finite());
        assert!(vp.y_min.is_finite() && vp.y_max.is_finite());
        assert!(vp.x_min < vp.x_max && vp.y_min < vp.y_max);
        // Zooming back in still works from the saturated state.
        let span = vp.x_span();
        vp.zoom(0.5);
        assert!(vp.x_span() > 0.0 && vp.x_span() < span);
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
        // Braille curve content (thin smooth strokes, U+2800 block).
        assert!(
            text.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c)),
            "expected braille curve content"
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
        let y = curve.point_at(3.0).expect("explicit curve").1;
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
            scale: AxisScale::Linear,
        };
        let curve_color = app.curves[0].color;
        let buf = render_to_buffer(&mut app, 100, 24);
        // Collect plot-area columns containing curve-colored pixels.
        let l = compute_layout(Rect::new(0, 0, 100, 24));
        let mut cols: Vec<u16> = (l.plot_inner.x..l.plot_inner.x + l.plot_inner.width)
            .filter(|x| {
                (l.plot_inner.y..l.plot_inner.y + l.plot_inner.height)
                    .any(|y| buf.content()[(y * 100 + x) as usize].fg == curve_color)
            })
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
            scale: AxisScale::Linear,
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
        // Scan plot-area rows (skip header/status rows and sidebar columns).
        let l = compute_layout(Rect::new(0, 0, 100, 24));
        let found = (l.plot_inner.y..l.plot_inner.y + l.plot_inner.height).any(|y| {
            let row: String = (l.plot_inner.x..l.plot_inner.x + l.plot_inner.width)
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
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
        let col = inner.x + app.viewport.world_to_cell_x(inner, 1.0);
        let y = app.curves[0].point_at(1.0).expect("explicit curve").1;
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
    fn m6_click_key_point_pins_callout() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x^2 - 1").expect("parabola");
        let _buf = render_to_buffer(&mut app, 100, 24); // sets last_area
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
        // Hover the root (1, 0): the trace snaps to the exact key point.
        let col = inner.x + app.viewport.world_to_cell_x(inner, 1.0);
        let row = inner.y + app.viewport.world_to_cell_y(inner, 0.0);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.trace_is_key, "hover snapped to a key point");
        let (ti, tx, ty) = app.trace.expect("trace snapped to the root");
        assert_eq!(ti, 0);
        assert!(
            (tx - 1.0).abs() < 1e-4 && ty.abs() < 1e-4,
            "traced the root: ({tx}, {ty})"
        );
        // Click it: the callout pins.
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.handle_mouse(MouseEvent {
                kind,
                column: col,
                row,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert_eq!(app.pinned_points.len(), 1, "root pinned");
        let (idx, px, py) = app.pinned_points[0];
        assert_eq!(idx, 0);
        assert!(
            (px - 1.0).abs() < 1e-4 && py.abs() < 1e-4,
            "pinned at the root: ({px}, {py})"
        );
        // Move away: the trace clears, but the pin stays — and still renders.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: inner.x + 2,
            row: inner.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.trace.is_none(), "trace cleared away from the curve");
        let buf = render_to_buffer(&mut app, 100, 24);
        let found = (inner.y..inner.y + inner.height).any(|y| {
            (inner.x..inner.x + inner.width)
                .filter_map(|x| buf.cell((x, y)).map(|c| c.symbol()))
                .collect::<String>()
                .contains("(1, 0)")
        });
        assert!(found, "pinned callout still rendered");
        // Click the root again: it unpins.
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.handle_mouse(MouseEvent {
                kind,
                column: col,
                row,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert!(app.pinned_points.is_empty(), "second click unpins");
        // Pin again, then Esc unwinds: trace first, then pins, then quit.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.handle_mouse(MouseEvent {
                kind,
                column: col,
                row,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert_eq!(app.pinned_points.len(), 1, "re-pinned");
        assert_eq!(
            app.handle_key(key(KeyCode::Esc)),
            Action::Continue,
            "Esc clears the trace"
        );
        assert!(app.trace.is_none());
        assert_eq!(
            app.handle_key(key(KeyCode::Esc)),
            Action::Continue,
            "Esc clears the pins"
        );
        assert!(app.pinned_points.is_empty());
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
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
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

    #[test]
    fn layout_is_responsive_and_fills_terminal() {
        // Wide terminal: sidebar capped at 40, plot takes the rest.
        let l = compute_layout(Rect::new(0, 0, 200, 50));
        assert_eq!(l.header.width, 200);
        assert_eq!(l.sidebar.width, 40);
        assert_eq!(l.plot.width, 160);
        assert_eq!(l.status.y + l.status.height, 50);
        assert_eq!(l.header.y + l.header.height, l.sidebar.y);
        // Narrow terminal: the plot keeps at least 20 columns.
        let l = compute_layout(Rect::new(0, 0, 40, 12));
        assert!(l.plot.width >= 20, "plot squeezed: {}", l.plot.width);
        // Degenerate sizes collapse without panicking.
        let l = compute_layout(Rect::new(0, 0, 0, 0));
        assert!(l.plot.width == 0 && l.plot.height == 0);
        // Renders at extreme sizes without panicking.
        let mut app = App::default();
        let _ = render_to_buffer(&mut app, 200, 50);
        let _ = render_to_buffer(&mut app, 40, 12);
        let _ = render_to_buffer(&mut app, 20, 6);
    }

    #[test]
    fn sidebar_selection_highlight_and_swatches() {
        // Solid palette: this test asserts the painted selection highlight.
        let mut app = App::default().with_theme(Theme::default().with_transparent(false));
        app.add_expression("x^2").unwrap();
        app.selected = 1;
        let buf = render_to_buffer(&mut app, 100, 24);
        let l = compute_layout(Rect::new(0, 0, 100, 24));
        // The selected row (second curve) carries the selection background
        // across the full inner sidebar width (borders excluded).
        let row_y = l.sidebar.y + 1 + app.selected as u16; // +1: block border
        let inner_x = l.sidebar.x + 1..l.sidebar.x + l.sidebar.width - 1;
        let highlighted = inner_x.into_iter().all(|x| {
            buf.cell((x, row_y))
                .map(|c| c.bg == SELECT_BG)
                .unwrap_or(false)
        });
        assert!(highlighted, "selected row should carry SELECT_BG");
        // Visibility swatches render for both curves.
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains('●'), "visible-curve swatch rendered");
    }

    #[test]
    fn tick_labels_carry_canvas_halo() {
        // Solid palette: the halo is the painted canvas color.
        let mut app = App::default().with_theme(Theme::default().with_transparent(false));
        let buf = render_to_buffer(&mut app, 100, 24);
        let l = compute_layout(Rect::new(0, 0, 100, 24));
        // Digit cells (tick labels) inside the plot sit on the canvas halo,
        // keeping them readable over grid lines and curves.
        let halo = (l.plot_inner.y..l.plot_inner.y + l.plot_inner.height).any(|y| {
            (l.plot_inner.x..l.plot_inner.x + l.plot_inner.width).any(|x| {
                buf.cell((x, y))
                    .map(|c| {
                        c.symbol()
                            .chars()
                            .next()
                            .is_some_and(|ch| ch.is_ascii_digit())
                            && c.bg == CANVAS_BG
                    })
                    .unwrap_or(false)
            })
        });
        assert!(halo, "tick label digits should sit on the canvas halo");
    }

    #[test]
    fn help_modal_renders_backdrop_and_card() {
        // Solid palette: this test asserts the painted backdrop.
        let mut app = App {
            help_visible: true,
            ..Default::default()
        };
        app.theme = Theme::default().with_transparent(false);
        let buf = render_to_buffer(&mut app, 100, 24);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("graphrat help"), "help card title rendered");
        // The backdrop dims cells outside the centered card.
        assert!(
            buf.content().iter().any(|c| c.bg == BACKDROP_BG),
            "help backdrop rendered"
        );
    }

    #[test]
    fn header_shows_wordmark_and_viewport() {
        let mut app = App::default();
        let buf = render_to_buffer(&mut app, 100, 24);
        let l = compute_layout(Rect::new(0, 0, 100, 24));
        let header: String = (l.header.x..l.header.x + l.header.width)
            .filter_map(|x| buf.cell((x, l.header.y)).map(|c| c.symbol()))
            .collect();
        assert!(header.contains("graphrat"), "wordmark in header");
        assert!(
            header.contains("x [-10.0, 10.0]"),
            "viewport extents in header"
        );
    }

    #[test]
    fn theme_defaults_match_palette_constants() {
        let t = Theme::default();
        assert!(t.transparent, "transparent is the default");
        // Palette constants match the solid (opaque) rendering.
        let t = t.with_transparent(false);
        assert_eq!(t.canvas(), CANVAS_BG);
        assert_eq!(t.sidebar(), PANEL_BG);
        assert_eq!(t.bar(), BAR_BG);
        assert_eq!(t.select(), Some(SELECT_BG));
        assert_eq!(t.card(), PANEL_BG);
    }

    #[test]
    fn transparent_theme_falls_back_to_terminal_default() {
        let t = Theme::default().with_transparent(true);
        assert_eq!(t.canvas(), Color::Reset);
        assert_eq!(t.sidebar(), Color::Reset);
        assert_eq!(t.bar(), Color::Reset);
        assert_eq!(t.select(), None);
        // The help card stays solid so the plot can't bleed through it.
        assert_eq!(t.card(), PANEL_BG);
    }

    #[test]
    fn transparent_mode_paints_no_surfaces() {
        let mut app = App::default().with_theme(Theme::default().with_transparent(true));
        let buf = render_to_buffer(&mut app, 100, 24);
        let l = compute_layout(*buf.area());
        // Canvas, header, and status bars all fall back to the terminal
        // default (Reset) instead of painting a surface.
        assert_eq!(
            buf[(l.plot_inner.x + 2, l.plot_inner.y + 2)].bg,
            Color::Reset
        );
        assert_eq!(buf[(l.header.x + 2, l.header.y)].bg, Color::Reset);
        assert_eq!(buf[(l.status.x + 2, l.status.y)].bg, Color::Reset);
        for c in buf.content() {
            assert_ne!(c.bg, CANVAS_BG);
            assert_ne!(c.bg, PANEL_BG);
            assert_ne!(c.bg, BAR_BG);
            assert_ne!(c.bg, SELECT_BG);
        }
    }

    #[test]
    fn transparent_help_skips_backdrop_and_keeps_card_solid() {
        let mut app = App::default().with_theme(Theme::default().with_transparent(true));
        app.handle_key(key(KeyCode::Char('h')));
        let buf = render_to_buffer(&mut app, 100, 24);
        assert!(
            !buf.content().iter().any(|c| c.bg == BACKDROP_BG),
            "no backdrop dimming in transparent mode"
        );
        assert!(
            buf.content().iter().any(|c| c.bg == PANEL_BG),
            "help card stays solid"
        );
    }

    #[test]
    fn config_parses_hex_colors_safely() {
        assert_eq!(config::parse_hex("#101014"), Ok(Color::Rgb(16, 16, 20)));
        assert_eq!(config::parse_hex("#fff"), Ok(Color::Rgb(255, 255, 255)));
        assert_eq!(config::parse_hex("  #0a0b0c  "), Ok(Color::Rgb(10, 11, 12)));
        assert!(config::parse_hex("#12345").is_err());
        assert!(config::parse_hex("red").is_err());
        assert!(config::parse_hex("#é").is_err()); // non-ascii must not panic
        assert!(config::parse_hex("").is_err());
    }

    #[test]
    fn config_parses_theme_section() {
        let cfg = config::parse(
            r##"
[theme]
transparent = true
canvas_bg = "#000000"
panel_bg = "default"
bar_bg = "#123456"
select_bg = "#ffffff"
unknown = 42
"##,
        )
        .unwrap();
        let t = &cfg.theme;
        assert!(t.transparent);
        assert_eq!(t.canvas_bg, Color::Rgb(0, 0, 0));
        assert_eq!(t.panel_bg, Color::Reset);
        assert_eq!(t.bar_bg, Color::Rgb(0x12, 0x34, 0x56));
        assert_eq!(t.select_bg, Color::Rgb(255, 255, 255));
        assert!(!cfg.markers_ascii, "markers default to unicode");

        // Missing [theme] → defaults; malformed input → error.
        let other = config::parse("[other]\nx = 1\n").unwrap();
        assert_eq!(other.theme, Theme::default());
        assert!(!other.markers_ascii);
        assert!(config::parse("[theme]\ntransparent = \"yes\"\n").is_err());
        assert!(config::parse("not toml {{{\n").is_err());
    }

    #[test]
    fn config_parses_ui_markers_section() {
        // M5: [ui] markers = "ascii" swaps in the ASCII marker fallback.
        let cfg = config::parse("[ui]\nmarkers = \"ascii\"\n").unwrap();
        assert!(cfg.markers_ascii);
        assert_eq!(cfg.theme, Theme::default());
        let cfg =
            config::parse("[theme]\ntransparent = false\n[ui]\nmarkers = \"unicode\"\n").unwrap();
        assert!(!cfg.markers_ascii);
        assert!(config::parse("[ui]\nmarkers = \"asci\"\n").is_err());
        assert!(config::parse("[ui]\nmarkers = 3\n").is_err());
        assert_eq!(
            marker_glyphs(true),
            ['r', 'i', '*', 'o', '^', 'v'],
            "ascii fallback glyphs",
        );
        assert_eq!(marker_glyphs(false)[0], '◇');
    }

    #[test]
    fn m5_ascii_markers_render_without_diamonds() {
        // With markers_ascii on, roots/intersections use the ASCII set and
        // no unicode marker glyphs remain in the plot.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x^2 - 1").expect("add");
        app.add_expression("sin(x)").expect("add");
        app.markers_ascii = true;
        let buf = render_to_buffer(&mut app, 80, 24);
        let roots = count_in_plot(&buf, 80, 24, |c| c.symbol() == "r");
        let inters = count_in_plot(&buf, 80, 24, |c| c.symbol() == "i");
        assert!(roots > 0, "ascii root markers drawn");
        assert!(inters > 0, "ascii intersection markers drawn");
        let diamonds = count_in_plot(&buf, 80, 24, |c| c.symbol() == "◇" || c.symbol() == "◆");
        assert_eq!(diamonds, 0, "no unicode diamonds in ascii mode");
        // Default mode still draws the unicode markers.
        let mut uni = App::default();
        uni.delete_last();
        uni.add_expression("x^2 - 1").expect("add");
        uni.add_expression("sin(x)").expect("add");
        let buf = render_to_buffer(&mut uni, 80, 24);
        assert!(count_in_plot(&buf, 80, 24, |c| c.symbol() == "◇") > 0);
    }

    // ---- M2: curve kinds (points, polar, parametric) ----

    /// Render `input` alone (no demo curve) and return the buffer plus the
    /// plot's inner rect.
    fn render_single(input: &str, w: u16, h: u16) -> (Buffer, Rect) {
        let mut app = App::default();
        app.delete_last(); // drop the seeded sin(x)
        app.add_expression(input).expect("valid input");
        let buf = render_to_buffer(&mut app, w, h);
        let inner = compute_layout(Rect::new(0, 0, w, h)).plot_inner;
        (buf, inner)
    }

    #[test]
    fn y_equals_and_r_equals_inputs_parse() {
        let mut app = App::default(); // seeds sin(x)
        app.add_expression("y=x^2").expect("y prefix");
        app.add_expression("r=cos(theta)").expect("polar");
        assert!(matches!(app.curves[1].kind, parser::Parsed::Explicit(_)));
        assert!(matches!(app.curves[2].kind, parser::Parsed::Polar(_)));
        assert!((app.curves[1].point_at(3.0).unwrap().1 - 9.0).abs() < 1e-9);
    }

    #[test]
    fn point_at_maps_polar_and_parametric() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("r=2").expect("polar");
        let (x, y) = app.curves[0].point_at(0.0).unwrap();
        assert!((x - 2.0).abs() < 1e-12 && y.abs() < 1e-12); // (2, 0) at theta 0
        app.add_expression("(cos(t), sin(t))").expect("parametric");
        let (x, y) = app.curves[1].point_at(std::f64::consts::FRAC_PI_2).unwrap();
        assert!(x.abs() < 1e-12 && (y - 1.0).abs() < 1e-12); // (0, 1) at t pi/2
        app.add_expression("(2, 3)").expect("point");
        assert!(app.curves[2].point_at(0.0).is_none()); // points have no parameter
    }

    /// Assert the four cardinal points of the unit circle are painted in
    /// the first curve color.
    fn assert_unit_circle_painted(buf: &Buffer, inner: Rect, vp: &Viewport) {
        for (wx, wy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let col = inner.x + vp.world_to_cell_x(inner, wx);
            let row = inner.y + vp.world_to_cell_y(inner, wy);
            let cell = buf.cell((col, row)).expect("cell in bounds");
            assert_eq!(cell.fg, CURVE_COLORS[0], "circle missing at ({wx}, {wy})");
        }
    }

    #[test]
    fn parametric_circle_renders() {
        // M2 acceptance: (cos(t), sin(t)) renders a circle.
        let (buf, inner) = render_single("(cos(t), sin(t))", 60, 24);
        assert_unit_circle_painted(&buf, inner, &App::default().viewport);
    }

    #[test]
    fn polar_circle_renders() {
        // r=1 is the unit circle: same cardinal-point check.
        let (buf, inner) = render_single("r=1", 60, 24);
        assert_unit_circle_painted(&buf, inner, &App::default().viewport);
    }

    #[test]
    fn point_curve_renders_marker_and_label() {
        let (buf, inner) = render_single("(2, 3)", 60, 24);
        let vp = &App::default().viewport;
        let col = inner.x + vp.world_to_cell_x(inner, 2.0);
        let row = inner.y + vp.world_to_cell_y(inner, 3.0);
        let cell = buf.cell((col, row)).expect("cell in bounds");
        assert_eq!(cell.symbol(), "●");
        assert_eq!(cell.fg, CURVE_COLORS[0]);
        // Label "(2, 3)" sits upper-right of the dot.
        let label = buf.cell((col + 2, row - 1)).expect("label cell");
        assert_eq!(label.symbol(), "(");
    }

    #[test]
    fn trace_snaps_to_point() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("(2, 3)").expect("point");
        let _buf = render_to_buffer(&mut app, 60, 24);
        let inner = compute_layout(Rect::new(0, 0, 60, 24)).plot_inner;
        let col = inner.x + app.viewport.world_to_cell_x(inner, 2.0);
        let row = inner.y + app.viewport.world_to_cell_y(inner, 3.0);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.trace, Some((0, 2.0, 3.0)));
    }

    #[test]
    fn trace_snaps_to_key_point_root() {
        // Desmos-style snapping: hovering near the root of x^2 - 1 snaps
        // the trace to the exact root (x ≈ 1.0, y == 0.0) — not the general
        // curve point under the cursor. Hover one cell off the root to
        // prove the 1.5-cell radius.
        let mut app = App::empty();
        app.add_expression("x^2 - 1").expect("add");
        let _buf = render_to_buffer(&mut app, 100, 24);
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
        let col = inner.x + app.viewport.world_to_cell_x(inner, 1.0) + 1;
        let row = inner.y + app.viewport.world_to_cell_y(inner, 0.0);
        app.update_trace(col, row);
        let (idx, x, y) = app.trace.expect("trace snapped to root");
        assert_eq!(idx, 0);
        assert!((x - 1.0).abs() < 1e-6, "x ≈ 1.0, got {x}");
        assert_eq!(y, 0.0);
    }

    #[test]
    fn trace_parametric_nearest_point() {
        // (cos(t), sin(t)) traces its nearest sampled point: hovering at
        // the cell of (1, 0) — the curve's t = 0 point — traces ~ (1, 0).
        let mut app = App::empty();
        app.add_expression("(cos(t), sin(t))").expect("add");
        let _buf = render_to_buffer(&mut app, 100, 24);
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
        let col = inner.x + app.viewport.world_to_cell_x(inner, 1.0);
        let row = inner.y + app.viewport.world_to_cell_y(inner, 0.0);
        app.update_trace(col, row);
        let (idx, x, y) = app.trace.expect("trace on parametric curve");
        assert_eq!(idx, 0);
        assert!((x - 1.0).abs() < 0.05, "x ≈ 1.0, got {x}");
        assert!(y.abs() < 0.05, "y ≈ 0.0, got {y}");
    }

    #[test]
    fn trace_polar_nearest_point() {
        // r = 1 is the unit circle; hovering at the cell of (1, 0) traces
        // the circle's θ = 0 point ~ (1, 0).
        let mut app = App::empty();
        app.add_expression("r = 1").expect("add");
        let _buf = render_to_buffer(&mut app, 100, 24);
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
        let col = inner.x + app.viewport.world_to_cell_x(inner, 1.0);
        let row = inner.y + app.viewport.world_to_cell_y(inner, 0.0);
        app.update_trace(col, row);
        let (idx, x, y) = app.trace.expect("trace on polar curve");
        assert_eq!(idx, 0);
        assert!((x - 1.0).abs() < 0.05, "x ≈ 1.0, got {x}");
        assert!(y.abs() < 0.05, "y ≈ 0.0, got {y}");
    }

    #[test]
    fn display_symbols_pi_theta() {
        assert_eq!(display_expr("pi"), "π");
        assert_eq!(display_expr("theta"), "θ");
        assert_eq!(display_expr("2pi"), "2π");
        assert_eq!(display_expr("r=cos(2theta)"), "r=cos(2θ)");
        assert_eq!(display_expr("sin(pi x)"), "sin(π x)");
        // Non-symbols and non-whole-words pass through raw.
        assert_eq!(display_expr("pixel"), "pixel");
        assert_eq!(display_expr("x^2"), "x^2");
        assert_eq!(display_expr("π"), "π");
        // Caret ranges: a word straddling the edge stays raw.
        assert_eq!(display_chars("theta^2", 0, 2), "th");
        assert_eq!(display_chars("theta^2", 2, 7), "eta^2");
        assert_eq!(display_chars("pi+pi", 0, 2), "π");
        assert_eq!(display_chars("pi+pi", 2, 5), "+π");
    }

    #[test]
    fn typing_caret_and_history() {
        let mut app = App::default();
        app.delete_last();
        app.handle_key(key(KeyCode::Char('i')));
        assert!(app.input_mode);
        // Type "x2", step the caret back, insert ^ -> "x^2".
        app.handle_key(key(KeyCode::Char('x')));
        app.handle_key(key(KeyCode::Char('2')));
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.input_caret, 1);
        app.handle_key(key(KeyCode::Char('^')));
        assert_eq!(app.input_buffer, "x^2");
        assert_eq!(app.input_caret, 2);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves.len(), 1);
        assert_eq!(app.curves[0].input, "x^2");
        // Add-mode stays open (Desmos-style); the commit is remembered.
        assert!(app.input_mode);
        assert_eq!(app.input_buffer, "");
        assert_eq!(app.input_history, vec!["x^2".to_string()]);
        // Up recalls it, Down returns to the fresh buffer.
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.input_buffer, "x^2");
        assert_eq!(app.input_caret, 3);
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.input_buffer, "");
        // Delete removes the char under the caret; Home/End jump.
        app.handle_key(key(KeyCode::Char('a')));
        app.handle_key(key(KeyCode::Char('b')));
        app.handle_key(key(KeyCode::Home));
        app.handle_key(key(KeyCode::Delete));
        assert_eq!(app.input_buffer, "b");
        app.handle_key(key(KeyCode::Backspace)); // no-op at position 0
        assert_eq!(app.input_buffer, "b");
        app.handle_key(key(KeyCode::End));
        app.handle_key(key(KeyCode::Char('c')));
        assert_eq!(app.input_buffer, "bc");
    }

    #[test]
    fn sum_template_tab_walks_slots() {
        let mut app = App::default();
        app.delete_last();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "sum".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(app.input_buffer, "sum");
        // Tab expands the keyword into a slot skeleton, caret in slot 0.
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_buffer, "sum(k=.., )");
        assert_eq!(app.input_caret, 6); // right after '='
        assert_eq!(app.template_slots.len(), 3);
        // Fill the lower bound; slot positions refresh after the edit.
        app.handle_key(key(KeyCode::Char('1')));
        assert_eq!(app.input_buffer, "sum(k=1.., )");
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_caret, 9); // after the second '.'
        app.handle_key(key(KeyCode::Char('4')));
        assert_eq!(app.input_buffer, "sum(k=1..4, )");
        // Walk to the body slot and fill it.
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_caret, 12); // before the closing ')'
        for c in "k^2".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(app.input_buffer, "sum(k=1..4, k^2)");
        // One more Tab ends template mode.
        app.handle_key(key(KeyCode::Tab));
        assert!(app.template_slots.is_empty());
        // Commit: the curve has no free x — it is the constant 30.
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves.len(), 1);
        assert_eq!(app.curves[0].input, "sum(k=1..4, k^2)");
        assert_eq!(app.curves[0].constant_value(), Some(30.0));
    }

    #[test]
    fn int_template_tab_walks_slots() {
        let mut app = App::default();
        app.delete_last();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "int".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_buffer, "int(, x, , )");
        assert_eq!(app.input_caret, 4); // right after "int("
        for c in "x^2".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(app.input_buffer, "int(x^2, x, , )");
        // Tab lands on the lower-bound slot (after the ", x, " anchor).
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_caret, 12);
        app.handle_key(key(KeyCode::Char('0')));
        assert_eq!(app.input_buffer, "int(x^2, x, 0, )");
        // Upper bound sits before the closing ')'.
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_caret, 15);
        app.handle_key(key(KeyCode::Char('1')));
        assert_eq!(app.input_buffer, "int(x^2, x, 0, 1)");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves[0].input, "int(x^2, x, 0, 1)");
        // ∫₀¹ x² dx = 1/3.
        let v = app.curves[0].constant_value().expect("x-free");
        assert!((v - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn template_expires_when_skeleton_deleted() {
        let mut app = App::default();
        app.delete_last();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "sum".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input_buffer, "sum(k=.., )");
        // Deleting the '=' anchor ends template mode gracefully.
        app.handle_key(key(KeyCode::Home));
        while app.input_caret < 6 {
            app.handle_key(key(KeyCode::Right));
        }
        app.handle_key(key(KeyCode::Backspace)); // removes '='
        assert!(app.template_slots.is_empty(), "stale template dropped");
        // Tab no longer walks slots; it tries to re-expand instead.
        app.handle_key(key(KeyCode::Tab));
        assert!(app.template_slots.is_empty());
    }

    #[test]
    fn constant_value_detection() {
        let mut app = App::default();
        app.delete_last();
        // Bare constants and definite integrals are x-free.
        app.add_expression("42").expect("const");
        assert_eq!(app.curves[0].constant_value(), Some(42.0));
        app.add_expression("int(x^2, x, 0, 1)").expect("int");
        let v = app.curves[1].constant_value().expect("x-free integral");
        assert!((v - 1.0 / 3.0).abs() < 1e-9);
        // Functions of x are not constants — even where sampled points
        // could coincide (sin(pi*x) vanishes at every integer).
        app.add_expression("sin(pi*x)").expect("sin");
        assert_eq!(app.curves[2].constant_value(), None);
        app.add_expression("x^2").expect("x^2");
        assert_eq!(app.curves[3].constant_value(), None);
        // A sum whose body still contains x depends on x...
        app.add_expression("sum(k=1..3, k*x)").expect("sum");
        assert_eq!(app.curves[4].constant_value(), None);
        // ...while a plain numeric sum is constant.
        app.add_expression("sum(k=1..3, k)").expect("sum");
        assert_eq!(app.curves[5].constant_value(), Some(6.0));
        // Non-explicit kinds are never constants.
        app.add_expression("(1, 2)").expect("point");
        assert_eq!(app.curves[6].constant_value(), None);
    }

    #[test]
    fn const_val_cached_and_refreshed() {
        // The constant cache must match live evaluation: set a known angle
        // mode up front (tests share threads) and restore it after.
        parser::set_angle_mode(parser::AngleMode::Radians);
        let mut app = App::default();
        app.delete_last();
        // sin(90) is a constant: cached at construction in radians.
        app.add_expression("sin(90)").expect("sin(90)");
        let rad = app.curves[0].constant_value().expect("constant");
        assert!((rad - 90f64.sin()).abs() < 1e-12, "radians: {rad}");
        // Toggling angle mode refreshes every curve's cached constant.
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(app.angle_mode, parser::AngleMode::Degrees);
        let deg = app.curves[0].constant_value().expect("constant");
        assert!((deg - 1.0).abs() < 1e-9, "degrees sin(90): {deg}");
        parser::set_angle_mode(parser::AngleMode::Radians);
        // A numeric sum caches once, at construction.
        app.add_expression("sum(k=1..10, k)").expect("sum");
        assert_eq!(app.curves[1].constant_value(), Some(55.0));
        // Slider-parameter curves refresh their cache through set_param.
        app.add_expression("a + 1").expect("a+1");
        assert_eq!(app.curves[2].constant_value(), Some(2.0)); // a defaults to 1.0
        app.set_param("a", 4.0);
        assert_eq!(app.curves[2].constant_value(), Some(5.0));
    }

    #[test]
    fn constant_curves_produce_no_plot_runs() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("sum(k=1..3, k)").expect("sum"); // = 6
        app.add_expression("int(x, x, 0, 2)").expect("int"); // = 2
        let scene = build_scene(&app, 200, 60);
        assert!(scene.runs.is_empty(), "constants are not plotted");
        assert!(scene.markers.is_empty(), "constants get no markers");
        // A real function still plots.
        app.add_expression("x^2").expect("x^2");
        let scene = build_scene(&app, 200, 60);
        assert_eq!(scene.runs.len(), 1, "functions still plot");
    }

    #[test]
    fn sidebar_shows_constants_and_inline_fractions() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("(x+1)/(x-1)").expect("frac");
        app.add_expression("int(x^2, x, 0, 1)").expect("int");
        let buf = render_to_buffer(&mut app, 100, 30);
        let l = compute_layout(Rect::new(0, 0, 100, 30));
        let row = |y: u16| -> String {
            (l.sidebar.x + 1..l.sidebar.x + l.sidebar.width - 1)
                .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                .collect()
        };
        let rows: Vec<String> = (l.sidebar.y + 1..l.sidebar.y + l.sidebar.height)
            .map(row)
            .collect();
        // The fraction is one line: (x + 1)/(x − 1) — no stacked rows, no bar.
        let joined = rows.join("\n");
        let frac_rows: Vec<&String> = rows
            .iter()
            .filter(|r| r.contains("(x + 1)/(x − 1)"))
            .collect();
        assert_eq!(frac_rows.len(), 1, "fraction on exactly one row: {joined}");
        assert!(!frac_rows[0].contains('─'), "no fraction bar: {joined}");
        // The definite integral shows its answer inline: "= 0.333".
        assert!(
            joined.contains("∫₀¹ x² dx = 0.333"),
            "constant curve shows = value: {joined}"
        );
    }

    #[test]
    fn editing_with_caret_and_unicode_buffer() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x^2").expect("curve");
        // Edit mode loads the input with the caret at the end.
        app.handle_key(key(KeyCode::Char('e')));
        assert!(app.input_mode);
        assert_eq!(app.input_buffer, "x^2");
        assert_eq!(app.input_caret, 3);
        // Insert "+1" at the end, then fix the head with Home/Right/Backspace.
        app.handle_key(key(KeyCode::Char('+')));
        app.handle_key(key(KeyCode::Char('1')));
        assert_eq!(app.input_buffer, "x^2+1");
        app.handle_key(key(KeyCode::Home));
        app.handle_key(key(KeyCode::Right));
        app.handle_key(key(KeyCode::Backspace)); // removes 'x'
        app.handle_key(key(KeyCode::Char('3')));
        assert_eq!(app.input_buffer, "3^2+1");
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.input_mode); // edit commits and closes
        assert_eq!(app.curves[0].input, "3^2+1");
        // A pasted π survives char-based backspace.
        app.handle_key(key(KeyCode::Char('i')));
        for c in "π2".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(app.input_buffer, "π2");
        app.handle_key(key(KeyCode::Backspace));
        assert_eq!(app.input_buffer, "π");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.curves.len(), 2);
        assert!(matches!(app.curves[1].kind, parser::Parsed::Explicit(_)));
    }

    #[test]
    fn input_line_renders_symbols_without_y_prefix() {
        let mut app = App::default();
        app.delete_last();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "2pi".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        let buf = render_to_buffer(&mut app, 100, 24);
        let status_row: String = (0..100).map(|x| buf[(x, 23)].symbol()).collect();
        assert!(status_row.contains("2π"), "symbol display: {status_row:?}");
        assert!(!status_row.contains("y ="), "no forced y= prefix");
        assert!(status_row.contains('❯'), "neutral prompt: {status_row:?}");
        // Committing shows the display form in the sidebar, raw word nowhere.
        app.handle_key(key(KeyCode::Enter));
        let buf = render_to_buffer(&mut app, 100, 24);
        let all: String = (0..24u16)
            .flat_map(|y| (0..100u16).map(move |x| (x, y)))
            .map(|(x, y)| buf[(x, y)].symbol())
            .collect();
        assert!(all.contains("2π"), "sidebar shows 2π");
        assert!(!all.contains("2pi"), "raw '2pi' not displayed");
    }

    #[test]
    fn implicit_circle_renders() {
        // M3 acceptance: x^2+y^2=1 renders the unit circle via marching squares.
        let (buf, inner) = render_single("x^2+y^2=1", 60, 24);
        assert_unit_circle_painted(&buf, inner, &App::default().viewport);
    }

    #[test]
    fn implicit_vertical_line_renders() {
        // x=3 is a valid implicit equation (vertical line).
        let (buf, inner) = render_single("x=3", 60, 24);
        let vp = &App::default().viewport;
        for wy in [-5.0, 0.0, 5.0] {
            let col = inner.x + vp.world_to_cell_x(inner, 3.0);
            let row = inner.y + vp.world_to_cell_y(inner, wy);
            let cell = buf.cell((col, row)).expect("cell in bounds");
            assert_eq!(cell.fg, CURVE_COLORS[0], "vertical line missing at y={wy}");
        }
    }

    #[test]
    fn inequality_shades_holding_region() {
        // y > x^2: above the parabola is shaded with the light dot '·',
        // below is not.
        let (buf, inner) = render_single("y>x^2", 60, 24);
        let vp = &App::default().viewport;
        let above = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 0.0),
                inner.y + vp.world_to_cell_y(inner, 5.0),
            ))
            .expect("cell in bounds");
        assert_eq!(above.symbol(), "·", "region above parabola shaded");
        assert_eq!(above.fg, CURVE_COLORS[0]);
        let below = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 0.0),
                inner.y + vp.world_to_cell_y(inner, -5.0),
            ))
            .expect("cell in bounds");
        assert_ne!(below.symbol(), "·", "region below parabola not shaded");
    }

    #[test]
    fn angle_mode_toggle_key() {
        let mut app = App::default();
        // 'm' flips to degrees and mirrors into the parser's thread-local mode.
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(app.angle_mode, parser::AngleMode::Degrees);
        assert_eq!(parser::angle_mode(), parser::AngleMode::Degrees);
        assert_eq!(app.status_note.as_deref(), Some("angles: degrees"));
        // Flips back.
        app.handle_key(key(KeyCode::Char('m')));
        assert_eq!(app.angle_mode, parser::AngleMode::Radians);
        assert_eq!(parser::angle_mode(), parser::AngleMode::Radians);
        assert_eq!(app.status_note.as_deref(), Some("angles: radians"));
    }

    #[test]
    fn overlapping_inequality_shading_darkens() {
        // -2 < y < 2 via two inequalities: the overlap band is darker
        // (░) than the single-fill regions (·), Desmos-style.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("y<2").expect("upper");
        app.add_expression("y>-2").expect("lower");
        let buf = render_to_buffer(&mut app, 60, 24);
        let inner = compute_layout(Rect::new(0, 0, 60, 24)).plot_inner;
        let vp = &App::default().viewport;
        let cell_at = |wx: f64, wy: f64| {
            buf.cell((
                inner.x + vp.world_to_cell_x(inner, wx),
                inner.y + vp.world_to_cell_y(inner, wy),
            ))
            .expect("cell in bounds")
        };
        // (0, 1): inside both fills -> darkened ░.
        assert_eq!(cell_at(0.0, 1.0).symbol(), "░", "overlap darkened");
        // (0, 5): only y > -2 holds -> single fill ·.
        assert_eq!(cell_at(0.0, 5.0).symbol(), "·", "single fill light");
        // (0, -5): only y < 2 holds -> single fill ·.
        assert_eq!(cell_at(0.0, -5.0).symbol(), "·", "single fill light");
    }

    #[test]
    fn inequality_shading_never_blocks_curves() {
        // Regression: the fill used to paint over any curve drawn before it
        // in the list. Fills now go down in pass 1; curves and boundaries
        // always win. Both orderings must keep the line visible inside the
        // fill, and the fill must still exist underneath it.
        for (first, second) in [("y<4", "y=2x"), ("y=2x", "y<4")] {
            let mut app = App::default();
            app.delete_last();
            app.add_expression(first).expect("first curve");
            app.add_expression(second).expect("second curve");
            let buf = render_to_buffer(&mut app, 60, 24);
            let inner = compute_layout(Rect::new(0, 0, 60, 24)).plot_inner;
            let vp = &App::default().viewport;
            // (1, 2) lies on y=2x, inside the shaded y<4 region.
            let on_line = buf
                .cell((
                    inner.x + vp.world_to_cell_x(inner, 1.0),
                    inner.y + vp.world_to_cell_y(inner, 2.0),
                ))
                .expect("cell in bounds");
            assert_ne!(
                on_line.symbol(),
                "·",
                "curve blocked by fill ({first} then {second})"
            );
            // (0, 3) is inside the fill and off the line.
            let in_fill = buf
                .cell((
                    inner.x + vp.world_to_cell_x(inner, 0.0),
                    inner.y + vp.world_to_cell_y(inner, 3.0),
                ))
                .expect("cell in bounds");
            assert_eq!(
                in_fill.symbol(),
                "·",
                "fill missing ({first} then {second})"
            );
        }
    }

    /// Stage 2: fills are pass-1 only — the shaded region exists but never
    /// replaces a curve stroke — and log axes gain faint minor decade
    /// subdivisions ('┈' / '┆') when the visible exponent span is ≤ 6.
    #[test]
    fn fill_layering_and_log_minor_decades() {
        // sin(x) lies entirely inside y > -3, so the curve is drawn over
        // the fill everywhere it crosses it.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("y > -3").expect("inequality");
        app.add_expression("sin(x)").expect("curve");
        let buf = render_to_buffer(&mut app, 80, 24);
        let fill_glyphs = buf
            .content()
            .iter()
            .filter(|c| {
                c.modifier.contains(Modifier::DIM) && matches!(c.symbol(), "·" | "░" | "▒" | "▓")
            })
            .count();
        assert!(fill_glyphs > 0, "inequality fill rendered");
        let strokes = buf
            .content()
            .iter()
            .filter(|c| {
                c.fg == app.curves[1].color
                    && c.symbol()
                        .chars()
                        .next()
                        .is_some_and(|ch| ('\u{2800}'..='\u{28FF}').contains(&ch))
            })
            .count();
        assert!(strokes > 0, "curve strokes painted over the fill");

        // SemiLogY with span ≤ 6 decades: minor decade rows appear. Fresh
        // app — the inequality fill above would paint over every minor row.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x").expect("curve");
        app.viewport.scale = AxisScale::SemiLogY;
        app.viewport.y_min = 0.0;
        app.viewport.y_max = 5.0;
        let buf = render_to_buffer(&mut app, 80, 24);
        let minors = buf.content().iter().filter(|c| c.symbol() == "┈").count();
        assert!(minors > 0, "minor decade rows on narrow log span");
        // Wide span: the minors disappear to keep the grid clean.
        app.viewport.y_max = 12.0;
        let buf = render_to_buffer(&mut app, 80, 24);
        let minors = buf.content().iter().filter(|c| c.symbol() == "┈").count();
        assert_eq!(minors, 0, "wide log span skips minor decades");
    }

    #[test]
    fn strict_inequality_boundary_is_dashed() {
        // y > x: the boundary y=x has gaps (strict), unlike a dense curve.
        let (buf, inner) = render_single("y>x", 60, 24);
        let vp = &App::default().viewport;
        let mut gaps = 0;
        for i in -9..9 {
            let wx = i as f64;
            let col = inner.x + vp.world_to_cell_x(inner, wx);
            let row = inner.y + vp.world_to_cell_y(inner, wx);
            let cell = buf.cell((col, row)).expect("cell in bounds");
            if cell.fg != CURVE_COLORS[0] {
                gaps += 1;
            }
        }
        assert!(gaps >= 2, "strict boundary should have gaps, found {gaps}");
    }

    #[test]
    fn restriction_masks_domain() {
        // x^2 {x>=0}: left half is masked out.
        let (buf, inner) = render_single("x^2 {x>=0}", 60, 24);
        let vp = &App::default().viewport;
        let painted = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 2.0),
                inner.y + vp.world_to_cell_y(inner, 4.0),
            ))
            .expect("cell in bounds");
        assert_eq!(painted.fg, CURVE_COLORS[0], "right half drawn");
        let masked = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, -2.0),
                inner.y + vp.world_to_cell_y(inner, 4.0),
            ))
            .expect("cell in bounds");
        assert_ne!(masked.fg, CURVE_COLORS[0], "left half masked");
    }

    #[test]
    fn piecewise_restriction_keeps_middle_only() {
        // x^2 {-1<=x<=1}: only the middle segment is drawn.
        let (buf, inner) = render_single("x^2 {-1<=x<=1}", 60, 24);
        let vp = &App::default().viewport;
        let middle = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 0.0),
                inner.y + vp.world_to_cell_y(inner, 0.0),
            ))
            .expect("cell in bounds");
        assert_eq!(middle.fg, CURVE_COLORS[0], "middle kept");
        let outside = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 2.0),
                inner.y + vp.world_to_cell_y(inner, 4.0),
            ))
            .expect("cell in bounds");
        assert_ne!(outside.fg, CURVE_COLORS[0], "outside dropped");
    }

    #[test]
    fn hole_restriction_draws_open_circle() {
        // (x^2-1)/(x-1) {x != 1}: line y=x+1 with an open circle at (1, 2).
        let (buf, inner) = render_single("(x^2-1)/(x-1) {x != 1}", 60, 24);
        let vp = &App::default().viewport;
        let hole = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 1.0),
                inner.y + vp.world_to_cell_y(inner, 2.0),
            ))
            .expect("cell in bounds");
        assert_eq!(hole.symbol(), "○", "open circle at the hole");
        assert_eq!(hole.fg, CURVE_COLORS[0]);
        // The rest of the line still draws.
        let line = buf
            .cell((
                inner.x + vp.world_to_cell_x(inner, 2.0),
                inner.y + vp.world_to_cell_y(inner, 3.0),
            ))
            .expect("cell in bounds");
        assert_eq!(line.fg, CURVE_COLORS[0], "line continues past the hole");
    }

    #[test]
    fn marching_squares_finds_zero_set() {
        // f = x: the zero set is the vertical line x=0.
        let vp = Viewport::default();
        let inner = Rect::new(0, 0, 20, 10);
        let segments = marching_squares(&|x: f64, _: f64| x, &vp, inner);
        assert!(!segments.is_empty(), "zero set found");
        for seg in &segments {
            assert!(
                seg[0].0.abs() < 0.5 && seg[1].0.abs() < 0.5,
                "on x=0: {seg:?}"
            );
        }
        // f = x*y (saddle): zero set is both axes; NaN corners are skipped.
        let segments = marching_squares(&|x: f64, y: f64| x * y, &vp, inner);
        assert!(segments.len() >= 2, "saddle zero set: {}", segments.len());
        // f with NaN domain: cells touching NaN are skipped, not panicked.
        let segments = marching_squares(
            &|x: f64, _: f64| if x < 0.0 { f64::NAN } else { x },
            &vp,
            inner,
        );
        assert!(segments.iter().all(|s| s[0].0 >= 0.0 && s[1].0 >= 0.0));
    }

    // ---- M4: analysis, regression, slider parameters --------------------

    #[test]
    fn m4_find_roots_quadratic() {
        // x^2 - 1 crosses zero at ±1.
        let roots = find_roots(|x| x * x - 1.0, -5.0, 5.0, 8);
        assert_eq!(roots.len(), 2);
        assert!((roots[0] + 1.0).abs() < 1e-6);
        assert!((roots[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn m4_find_roots_tangential_not_detected() {
        // A tangency off the sample grid: no sign change, no exact sample.
        // (A tangency that lands exactly on a sample IS caught — that is
        // the documented lucky exception.)
        let roots = find_roots(|x| (x - 0.01) * (x - 0.01), -5.0, 5.0, 8);
        assert!(roots.is_empty());
    }

    #[test]
    fn m4_find_roots_sine_and_cap() {
        // sin crosses at 0 (exact sample), pi, and 2pi in [0, 2.5pi].
        let two_pi = 2.0 * std::f64::consts::PI;
        let roots = find_roots(|x| x.sin(), 0.0, 2.5 * std::f64::consts::PI, 8);
        assert_eq!(roots.len(), 3);
        assert!(roots[0].abs() < 1e-6);
        assert!((roots[1] - std::f64::consts::PI).abs() < 1e-6);
        assert!((roots[2] - two_pi).abs() < 1e-6);
        // The cap is respected even with many crossings.
        let roots = find_roots(|x| x.sin(), 0.0, 100.0 * std::f64::consts::PI, 3);
        assert_eq!(roots.len(), 3);
    }

    #[test]
    fn roots_reject_poles_jumps_and_keep_steep_crossings() {
        // 1/(x-0.1) has a pole at 0.1 but no root: bisection converges to
        // the asymptote, where |g| diverges instead of vanishing, so the
        // scale-aware residual check must reject the bracket.
        assert!(
            find_roots(|x| 1.0 / (x - 0.1), -5.0, 5.0, 8).is_empty(),
            "pole reported as root"
        );
        // A jump discontinuity changes sign without passing through zero.
        assert!(
            find_roots(|x| if x < 2.0 { -1.0 } else { 1.0 }, -5.0, 5.0, 8).is_empty(),
            "jump reported as root"
        );
        // tan on [0, pi]: the root at 0 is genuine; the pi/2 pole is not.
        let roots = find_roots(|x| x.tan(), 0.0, std::f64::consts::PI, 8);
        assert_eq!(roots.len(), 1, "only the root at 0, got {roots:?}");
        assert!(roots[0].abs() < 1e-9);
        // A steep but genuine crossing still resolves: the residual scales
        // with the bracket's function values, not with the slope.
        let roots = find_roots(|x| 1e6 * (x - 1.0), -5.0, 5.0, 8);
        assert_eq!(roots.len(), 1);
        assert!((roots[0] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn extrema_quadratic_min() {
        // x^2 has a minimum at x = 0.
        let ex = find_extrema(|x| x * x, -5.0, 5.0, 8);
        assert_eq!(ex.len(), 1);
        let (x, y, is_max) = ex[0];
        assert!(!is_max);
        assert!(x.abs() < 1e-6, "min at x=0, got {x}");
        assert!(y.abs() < 1e-9);
    }

    #[test]
    fn extrema_sine_max_and_min() {
        // sin has a max at pi/2 and a min at 3pi/2 in [0, 2pi].
        let ex = find_extrema(|x| x.sin(), 0.0, 2.0 * std::f64::consts::PI, 8);
        assert_eq!(ex.len(), 2);
        let (x0, y0, max0) = ex[0];
        assert!(max0 && (x0 - std::f64::consts::FRAC_PI_2).abs() < 1e-6 && (y0 - 1.0).abs() < 1e-6);
        let (x1, y1, max1) = ex[1];
        assert!(!max1 && (x1 - 1.5 * std::f64::consts::PI).abs() < 1e-6 && (y1 + 1.0).abs() < 1e-6);
    }

    #[test]
    fn extrema_rejects_poles_and_caps() {
        // 1/x diverges at 0 but has no extremum there; tan(x) poles must
        // not produce markers.
        let ex = find_extrema(|x| 1.0 / x, -5.0, 5.0, 8);
        assert!(ex.is_empty(), "1/x has no extrema, got {ex:?}");
        let ex = find_extrema(|x| x.tan(), 0.0, std::f64::consts::PI, 8);
        assert!(
            ex.is_empty(),
            "tan has no extrema between poles, got {ex:?}"
        );
        // The cap is respected with many wiggles.
        let ex = find_extrema(|x| (x * 4.0).sin(), 0.0, 10.0, 4);
        assert!(ex.len() <= 4);
        assert!(!ex.is_empty());
    }

    #[test]
    fn extrema_marker_glyphs_render() {
        // A parabola's minimum gets the ▾ marker in the plot.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x^2").expect("add");
        let buf = render_to_buffer(&mut app, 80, 24);
        let min_marks = count_in_plot(&buf, 80, 24, |c| c.symbol() == "▾");
        assert!(min_marks > 0, "parabola minimum marked with ▾");
    }

    #[test]
    fn m4_find_intersections() {
        // y = x and y = 2 - x meet at x = 1.
        let xs = find_intersections(|x| x, |x| 2.0 - x, -5.0, 5.0, 8);
        assert_eq!(xs.len(), 1);
        assert!((xs[0] - 1.0).abs() < 1e-6);
        // y = x^2 and y = 4 meet at ±2.
        let xs = find_intersections(|x| x * x, |_| 4.0, -5.0, 5.0, 8);
        assert_eq!(xs.len(), 2);
        assert!((xs[0] + 2.0).abs() < 1e-6);
        assert!((xs[1] - 2.0).abs() < 1e-6);
        // Parallel lines never meet.
        assert!(find_intersections(|x| x, |x| x + 1.0, -5.0, 5.0, 8).is_empty());
    }

    /// Parse a regression model out of `y~<model>` for fitting tests.
    fn regression_model(input: &str) -> parser::Expr {
        match parser::parse_curve(input).expect(input) {
            parser::Parsed::Regression(model) => model,
            other => panic!("expected regression, got {other:?}"),
        }
    }

    #[test]
    fn m4_fit_linear_exact() {
        // Data on y = 2x + 1 fits exactly.
        let data: Vec<(f64, f64)> = (1..=5).map(|i| (i as f64, 2.0 * i as f64 + 1.0)).collect();
        let model = regression_model("y~mx+b");
        let fitted = fit_regression(&model, &data).expect("fit");
        assert!((parser::eval(&fitted, 0.0) - 1.0).abs() < 1e-9);
        assert!((parser::eval(&fitted, 3.0) - 7.0).abs() < 1e-9);
        assert!((parser::eval(&fitted, 10.0) - 21.0).abs() < 1e-9);
    }

    #[test]
    fn m4_fit_quadratic_exact() {
        // Data on y = x^2 - 2x + 3.
        let data: Vec<(f64, f64)> = (1..=6)
            .map(|i| (i as f64, i as f64 * i as f64 - 2.0 * i as f64 + 3.0))
            .collect();
        let model = regression_model("y~ax^2+bx+c");
        let fitted = fit_regression(&model, &data).expect("fit");
        for x in [-1.0, 0.5, 2.0, 7.0] {
            let expected = x * x - 2.0 * x + 3.0;
            assert!(
                (parser::eval(&fitted, x) - expected).abs() < 1e-8,
                "x={x}: got {}",
                parser::eval(&fitted, x)
            );
        }
    }

    #[test]
    fn m4_fit_noisy_linear() {
        // Near-miss data around y = 2x: the fit recovers slope ≈ 2.
        let data = [(1.0, 2.1), (2.0, 3.9), (3.0, 6.2), (4.0, 7.9)];
        let model = regression_model("y~mx+b");
        let fitted = fit_regression(&model, &data).expect("fit");
        let slope = parser::eval(&fitted, 1.0) - parser::eval(&fitted, 0.0);
        assert!((slope - 2.0).abs() < 0.2, "slope={slope}");
    }

    #[test]
    fn m4_fit_degenerate() {
        let model = regression_model("y~ax^2+bx+c");
        // Too few points for the model degree.
        assert!(fit_regression(&model, &[(1.0, 1.0), (2.0, 4.0)]).is_none());
        assert!(fit_regression(&model, &[(1.0, 1.0)]).is_none());
        // All data at the same x: singular system.
        assert!(fit_regression(&model, &[(1.0, 1.0), (1.0, 2.0), (1.0, 3.0)]).is_none());
    }

    #[test]
    fn m4_fit_exponential() {
        // Data on y = 2*3^x; the fit recovers a≈2, b≈3.
        let data: Vec<(f64, f64)> = (0..=6).map(|i| (i as f64, 2.0 * 3f64.powi(i))).collect();
        let model = regression_model("y~a*b^x");
        let fitted = fit_regression(&model, &data).expect("fit");
        for x in [0.0, 1.5, 3.0] {
            let expected = 2.0 * 3f64.powf(x);
            let got = parser::eval(&fitted, x);
            assert!(
                (got - expected).abs() < 1e-6 * expected.max(1.0),
                "x={x}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn m4_fit_power() {
        // Data on y = 1.5*x^2.2.
        let data: Vec<(f64, f64)> = (1..=8)
            .map(|i| {
                let x = i as f64;
                (x, 1.5 * x.powf(2.2))
            })
            .collect();
        let model = regression_model("y~a*x^b");
        let fitted = fit_regression(&model, &data).expect("fit");
        for x in [1.0f64, 2.5, 5.0] {
            let expected = 1.5 * x.powf(2.2);
            let got = parser::eval(&fitted, x);
            assert!(
                (got - expected).abs() < 1e-6 * expected.max(1.0),
                "x={x}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn m4_fit_logarithm_exact() {
        // Data on y = 3 + 2*ln(x): linear-in-coefficients basis solves it.
        let data: Vec<(f64, f64)> = (1..=6)
            .map(|i| {
                let x = i as f64;
                (x, 3.0 + 2.0 * x.ln())
            })
            .collect();
        let model = regression_model("y~a+b*ln(x)");
        let fitted = fit_regression(&model, &data).expect("fit");
        for x in [1.0f64, 2.0, 7.0] {
            let expected = 3.0 + 2.0 * x.ln();
            let got = parser::eval(&fitted, x);
            assert!((got - expected).abs() < 1e-9, "x={x}: {got} vs {expected}");
        }
    }

    #[test]
    fn m4_fit_logistic() {
        // Standard logistic y = 1/(1+e^-x); Nelder-Mead finds c≈1, b≈0.
        let data: Vec<(f64, f64)> = (-5..=5)
            .map(|i| {
                let x = i as f64;
                (x, 1.0 / (1.0 + (-x).exp()))
            })
            .collect();
        let model = regression_model("y~c/(1+e^(-x+b))");
        let fitted = fit_regression(&model, &data).expect("fit");
        for x in [-3.0f64, 0.0, 2.0] {
            let expected = 1.0 / (1.0 + (-x).exp());
            let got = parser::eval(&fitted, x);
            assert!((got - expected).abs() < 0.05, "x={x}: {got} vs {expected}");
        }
    }

    #[test]
    fn m4_fit_degenerate_nonlinear() {
        // Exponential with only 2 points: one short of letters+1.
        let model = regression_model("y~a*b^x");
        assert!(fit_regression(&model, &[(0.0, 1.0), (1.0, 2.0)]).is_none());
    }

    #[test]
    fn m4_slider_params_shared_across_curves() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("a*x+b").expect("add");
        app.add_expression("a*x^2").expect("add");
        // Both curves share parameter a; defaults are 1.0.
        assert_eq!(app.curves[0].params, vec!["a", "b"]);
        assert_eq!(app.curves[1].params, vec!["a"]);
        assert_eq!(app.params.get("a"), Some(&1.0));
        assert_eq!(app.params.get("b"), Some(&1.0));
        // set_param re-substitutes every curve that uses it.
        app.set_param("a", 3.0);
        match &app.curves[0].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 1.0) - 4.0).abs() < 1e-12); // 3*1 + 1
            }
            _ => panic!("expected explicit"),
        }
        match &app.curves[1].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 2.0) - 12.0).abs() < 1e-12); // 3*4
            }
            _ => panic!("expected explicit"),
        }
    }

    #[test]
    fn m4_param_nudge_and_cycle() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("a*x+b").expect("add");
        app.selected = 0;
        // The active parameter starts at the first one ("a").
        assert_eq!(app.active_param(), Some(("a", 1.0)));
        // ] nudges +0.1, [ nudges -0.1 (rounded to one decimal).
        app.handle_key(key(KeyCode::Char(']')));
        assert!((app.params["a"] - 1.1).abs() < 1e-9);
        app.handle_key(key(KeyCode::Char(']')));
        app.handle_key(key(KeyCode::Char('[')));
        assert!((app.params["a"] - 1.1).abs() < 1e-9);
        // . cycles to the next parameter, , back.
        app.handle_key(key(KeyCode::Char('.')));
        assert_eq!(app.active_param(), Some(("b", 1.0)));
        app.handle_key(key(KeyCode::Char(']')));
        assert!((app.params["b"] - 1.1).abs() < 1e-9);
        app.handle_key(key(KeyCode::Char(',')));
        assert_eq!(app.active_param(), Some(("a", 1.1)));
        // Cycling wraps around.
        app.handle_key(key(KeyCode::Char(',')));
        assert_eq!(app.active_param().unwrap().0, "b");
    }

    #[test]
    fn slider_animation_pingpongs() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("a*x+b").expect("add");
        app.selected = 0;
        // Stopped: advancing is a no-op (params start at their 1.0 default).
        app.advance_animation();
        assert_eq!(app.params.get("a"), Some(&1.0));
        // 'a' starts the animation.
        app.handle_key(key(KeyCode::Char('a')));
        assert!(app.animation.is_some());
        assert_eq!(app.status_note.as_deref(), Some("animating (a stops)"));
        // 100 ticks: 1.0 + 10.0 would overshoot 10 — it clamps and bounces,
        // landing on the way back down (9.0 after 100 ticks: 90 up, 10 down).
        for _ in 0..100 {
            app.advance_animation();
        }
        let v = app.params["a"];
        assert!((9.0..=10.0).contains(&v), "bounced near 10, got {v}");
        // Keep ticking: sweeping back down.
        for _ in 0..50 {
            app.advance_animation();
        }
        assert!(app.params["a"] < v, "sweeping back down");
        // 'a' stops it; advancing is a no-op again.
        app.handle_key(key(KeyCode::Char('a')));
        assert!(app.animation.is_none());
        let stopped = app.params["a"];
        app.advance_animation();
        assert_eq!(app.params["a"], stopped);
        // No parameter -> no animation, with a status note.
        let mut app2 = App::default();
        app2.delete_last();
        app2.add_expression("y=x").expect("add");
        app2.toggle_animation();
        assert!(app2.animation.is_none());
        assert_eq!(app2.status_note.as_deref(), Some("no parameter to animate"));
    }

    #[test]
    fn table_toggle_and_render() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("y=x^2").expect("add");
        assert!(!app.table_visible);
        app.handle_key(key(KeyCode::Char('t')));
        assert!(app.table_visible);
        // Renders without panicking; the panel title appears near the top.
        let buf = render_to_buffer(&mut app, 80, 24);
        let found = (0..6).any(|row| {
            let mut s = String::new();
            for col in 0..80 {
                if let Some(c) = buf.cell((col, row)) {
                    s.push(c.symbol().chars().next().unwrap_or(' '));
                }
            }
            s.contains("table")
        });
        assert!(found, "table title rendered");
        // Toggling again hides it.
        app.handle_key(key(KeyCode::Char('t')));
        assert!(!app.table_visible);
    }

    #[test]
    fn m6_zoom_to_fit_frames_point_list() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[(100, 200), (150, 500)]").expect("add");
        app.handle_key(key(KeyCode::Char('f')));
        let vp = app.viewport;
        // Both points sit inside the viewport, with 10% margins: the
        // x extent 100..150 pads to 95..155, the y extent 200..500 to
        // 170..530.
        assert!(
            vp.x_min < 100.0 && vp.x_max > 150.0,
            "x frames points: {vp:?}"
        );
        assert!(
            vp.y_min < 200.0 && vp.y_max > 500.0,
            "y frames points: {vp:?}"
        );
        assert!((vp.x_min - 95.0).abs() < 1e-6, "x_min = {}", vp.x_min);
        assert!((vp.x_max - 155.0).abs() < 1e-6, "x_max = {}", vp.x_max);
        assert!((vp.y_min - 170.0).abs() < 1e-6, "y_min = {}", vp.y_min);
        assert!((vp.y_max - 530.0).abs() < 1e-6, "y_max = {}", vp.y_max);
        assert_eq!(app.status_note.as_deref(), Some("fit view to data"));
    }

    #[test]
    fn m6_zoom_to_fit_without_data_sets_status_note() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("sin(x)").expect("add");
        let before = app.viewport.clone();
        app.handle_key(key(KeyCode::Char('f')));
        assert_eq!(app.viewport, before, "nothing to fit leaves the view alone");
        assert_eq!(
            app.status_note.as_deref(),
            Some("no data points to fit"),
            "function-only curves contribute no points"
        );
    }

    /// `f` on a semi-log-y view keeps the scale when the data is strictly
    /// positive: y exponents 1..3 (world 10..1000) pad by 10% of the
    /// exponent span to 0.8..3.2, while x stays linear (0.9..2.1).
    #[test]
    fn m6_zoom_to_fit_preserves_semi_log_y() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[(1, 10), (2, 1000)]").expect("add");
        app.viewport.scale = AxisScale::SemiLogY;
        assert!(app.zoom_to_fit(), "fit succeeded");
        let vp = app.viewport;
        assert_eq!(vp.scale, AxisScale::SemiLogY, "log scale preserved");
        assert!((vp.y_min - 0.8).abs() < 1e-9, "y_min = {}", vp.y_min);
        assert!((vp.y_max - 3.2).abs() < 1e-9, "y_max = {}", vp.y_max);
        assert!((vp.x_min - 0.9).abs() < 1e-9, "x_min = {}", vp.x_min);
        assert!((vp.x_max - 2.1).abs() < 1e-9, "x_max = {}", vp.x_max);
        assert_eq!(app.status_note.as_deref(), Some("fit view to data"));
    }

    /// A non-positive y cannot live on a log axis: `f` falls back to linear
    /// scale, frames the raw world bounds with the usual margins, and notes
    /// the switch.
    #[test]
    fn m6_zoom_to_fit_log_scale_falls_back_to_linear() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[(1, -5), (2, 10)]").expect("add");
        app.viewport.scale = AxisScale::SemiLogY;
        assert!(app.zoom_to_fit(), "fit succeeded");
        let vp = app.viewport;
        assert_eq!(vp.scale, AxisScale::Linear, "log scale dropped");
        // World bounds with 10% margins: x 1..2 -> 0.9..2.1, y -5..10 ->
        // -6.5..11.5.
        assert!((vp.x_min - 0.9).abs() < 1e-9, "x_min = {}", vp.x_min);
        assert!((vp.x_max - 2.1).abs() < 1e-9, "x_max = {}", vp.x_max);
        assert!((vp.y_min + 6.5).abs() < 1e-9, "y_min = {}", vp.y_min);
        assert!((vp.y_max - 11.5).abs() < 1e-9, "y_max = {}", vp.y_max);
        assert_eq!(
            app.status_note.as_deref(),
            Some("fit view to data (switched to linear)")
        );
    }

    #[test]
    fn m6_value_table_adaptive_step_when_zoomed() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("sin(x)").expect("add");
        app.viewport = Viewport {
            x_min: -0.5,
            x_max: 0.5,
            y_min: -10.0,
            y_max: 10.0,
            scale: AxisScale::Linear,
        };
        app.table_visible = true;
        let buf = render_to_buffer(&mut app, 80, 24);
        // Locate the table's x-label field: the panel is right-anchored in
        // the plot, one curve column wide, x column right-aligned in
        // X_W = 9 cells at the panel's inner left edge.
        let plot = app.layout().plot_inner;
        let panel_w = 9 + (11 + 1) + 4;
        let field_x = plot.x + plot.width - panel_w + 1;
        let mut distinct: Vec<String> = Vec::new();
        for row in 0..24 {
            let token: String = (field_x..field_x + 9)
                .map(|col| buf[(col, row)].symbol())
                .collect();
            let token = token.trim();
            if let Ok(v) = token.parse::<f64>() {
                if v != v.round() && !distinct.iter().any(|t| t == token) {
                    distinct.push(token.to_string());
                }
            }
        }
        assert!(
            distinct.len() >= 3,
            "zoomed table needs multiple non-integer x rows, got {distinct:?}"
        );
    }

    #[test]
    fn m6_point_tuple_with_slider_and_user_function() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("f(x) = x^2").expect("define f");
        app.add_expression("(a, f(a))").expect("add point");
        assert_eq!(app.curves.len(), 1, "the definition added no curve");
        assert_eq!(app.curves[0].params, vec!["a".to_string()]);
        app.set_param("a", 3.0);
        assert_eq!(
            app.curves[0].as_point(),
            Some((3.0, 9.0)),
            "slider + user function resolve inside the point tuple"
        );
    }

    #[test]
    fn m6_residual_toggle_draws_markers() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 3, 2, 5]").expect("data list");
        app.add_expression("y~mx+b").expect("regression");
        // Residuals off: no residual '×' markers in the plot area.
        let buf = render_to_buffer(&mut app, 100, 30);
        assert_eq!(
            count_in_plot(&buf, 100, 30, |c| c.symbol() == "×"),
            0,
            "no residual markers while off"
        );
        // Shift+E toggles the overlay on and notes the state.
        app.handle_key(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
        assert!(app.show_residuals);
        assert_eq!(app.status_note.as_deref(), Some("residuals on"));
        let buf = render_to_buffer(&mut app, 100, 30);
        assert!(
            count_in_plot(&buf, 100, 30, |c| c.symbol() == "×") >= 1,
            "residual markers drawn while on"
        );
        // Toggling back off clears them.
        app.handle_key(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
        assert!(!app.show_residuals);
        assert_eq!(app.status_note.as_deref(), Some("residuals off"));
        let buf = render_to_buffer(&mut app, 100, 30);
        assert_eq!(
            count_in_plot(&buf, 100, 30, |c| c.symbol() == "×"),
            0,
            "no residual markers after toggling off"
        );
    }

    #[test]
    fn observation_markers_survive_fitted_line() {
        // Review regression case: a data list with a regression line over
        // it — the fit rasterizes across the points, and before the
        // layering fix one of the four dots got buried. Observation
        // markers are redrawn after every stroke, so all four survive.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 2, 7, 10]").expect("data list");
        app.add_expression("y~mx+b").expect("regression");
        let buf = render_to_buffer(&mut app, 100, 30);
        let dots = count_in_plot(&buf, 100, 30, |c| c.symbol() == "●");
        assert_eq!(dots, 4, "all four data dots visible over the fit");
    }

    #[test]
    fn m4_set_param_clears_trace() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("a*x").expect("add");
        app.trace = Some((0, 1.0, 1.0));
        app.set_param("a", 2.0);
        assert!(app.trace.is_none(), "moved curve invalidates the trace");
    }

    /// Count cells matching `pred` inside the plot area only (the
    /// expression panel also uses curve-colored glyphs).
    fn count_in_plot(
        buf: &Buffer,
        width: u16,
        height: u16,
        pred: impl Fn(&ratatui::buffer::Cell) -> bool,
    ) -> usize {
        let l = compute_layout(Rect::new(0, 0, width, height));
        (l.plot_inner.y..l.plot_inner.y + l.plot_inner.height)
            .flat_map(|y| {
                (l.plot_inner.x..l.plot_inner.x + l.plot_inner.width).map(move |x| &buf[(x, y)])
            })
            .filter(|c| pred(c))
            .count()
    }

    #[test]
    fn m4_list_renders_points() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 2, 3]").expect("add");
        let buf = render_to_buffer(&mut app, 80, 24);
        // One ● marker per data point, in the curve's color.
        let dots = count_in_plot(&buf, 80, 24, |c| {
            c.symbol() == "●" && c.fg == CURVE_COLORS[0]
        });
        assert_eq!(dots, 3, "three data points drawn");
    }

    #[test]
    fn m4_regression_renders_fit_and_points() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 2, 3, 4, 5, 6, 7, 8]").expect("add");
        app.add_expression("y~mx+b").expect("add");
        let buf = render_to_buffer(&mut app, 80, 24);
        // The fitted line (y = x here) draws in the regression's own curve
        // color. The exact dot count is covered by m4_list_renders_points —
        // here the fit passes through the points and overwrites some cells.
        let color = app.curves[1].color;
        let line_cells = count_in_plot(&buf, 80, 24, |c| c.fg == color && c.symbol() != "●");
        assert!(line_cells > 5, "fit line drew {line_cells} cells");
    }

    #[test]
    fn m4_regression_without_data_is_skipped() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("y~mx+b").expect("add");
        // No list to fit: renders nothing, no panic.
        let buf = render_to_buffer(&mut app, 80, 24);
        let color = app.curves[0].color;
        let cells = count_in_plot(&buf, 80, 24, |c| c.fg == color);
        assert_eq!(cells, 0);
    }

    #[test]
    fn m4_regression_fits_point_list() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[(0, 1), (2, 5), (4, 9)]").expect("add");
        app.add_expression("y~mx+b").expect("add");
        // The regression must see the actual (x, y) pairs, not x = 1..n.
        let data = latest_regression_data(&app).expect("point list data");
        assert_eq!(data, vec![(0.0, 1.0), (2.0, 5.0), (4.0, 9.0)]);
        // On these collinear points the fit is exactly y = 2x + 1.
        let model = regression_model("y~mx+b");
        let fitted = fit_regression(&model, &data).expect("fit");
        for (x, expected) in [(0.0, 1.0), (1.0, 3.0), (5.0, 11.0)] {
            let y = parser::eval(&fitted, x);
            assert!(
                (y - expected).abs() < 1e-6,
                "fitted({x}) = {y}, want {expected}"
            );
        }
        // Both renderers draw the fitted curve.
        let buf = render_to_buffer(&mut app, 80, 24);
        let color = app.curves[1].color;
        let line_cells = count_in_plot(&buf, 80, 24, |c| c.fg == color && c.symbol() != "●");
        assert!(line_cells > 5, "fit line drew {line_cells} cells");
        let scene = build_scene(&app, 800, 600);
        let run_points: usize = scene
            .runs
            .iter()
            .filter(|(c, _)| *c == color)
            .map(|(_, pts)| pts.len())
            .sum();
        assert!(run_points > 0, "build_scene emitted the fitted polyline");
    }

    #[test]
    fn m5_export_csv_writes_point_list_pairs() {
        let tmp = TmpDir::new("csv_points");
        let path = tmp.0.join("points.csv");
        let mut app = App::empty();
        app.add_expression("[(0, 1), (2, 5), (4, 9)]")
            .expect("point list");
        let n = export_csv(&app, &path).expect("export");
        assert_eq!(n, 3);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "x,y\n0,1\n2,5\n4,9\n");
    }

    #[test]
    fn m4_fit_details_linear_letters_not_swapped() {
        // y~ax+b on exact data: a is the slope, b the intercept.
        let data = [(0.0, 1.0), (1.0, 3.0), (2.0, 5.0)];
        let model = regression_model("y~ax+b");
        let fit = fit_regression_details(&model, &data).expect("fit");
        let a = fit.params.iter().find(|(n, _)| n == "a").map(|(_, v)| *v);
        let b = fit.params.iter().find(|(n, _)| n == "b").map(|(_, v)| *v);
        assert!((a.expect("a") - 2.0).abs() < 1e-9, "a={a:?}");
        assert!((b.expect("b") - 1.0).abs() < 1e-9, "b={b:?}");
        assert!((fit.r2 - 1.0).abs() < 1e-9, "r2={}", fit.r2);
    }

    #[test]
    fn m4_fit_details_quadratic_letters() {
        // y~ax^2+bx+c on y = 2x^2 - 3x + 4: every letter lands on its own
        // coefficient (the old free-polynomial path could not report them).
        let data: Vec<(f64, f64)> = (-1..=3)
            .map(|i| {
                let x = i as f64;
                (x, 2.0 * x * x - 3.0 * x + 4.0)
            })
            .collect();
        let model = regression_model("y~ax^2+bx+c");
        let fit = fit_regression_details(&model, &data).expect("fit");
        let get = |n: &str| fit.params.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
        assert!(
            (get("a").expect("a") - 2.0).abs() < 1e-8,
            "a={:?}",
            get("a")
        );
        assert!(
            (get("b").expect("b") + 3.0).abs() < 1e-8,
            "b={:?}",
            get("b")
        );
        assert!(
            (get("c").expect("c") - 4.0).abs() < 1e-8,
            "c={:?}",
            get("c")
        );
        assert!((fit.r2 - 1.0).abs() < 1e-8, "r2={}", fit.r2);
    }

    #[test]
    fn m4_fit_details_numeric_factor_folds_into_scale() {
        // y~2*a*x+b on y = 6x + 1: the 2 belongs to the basis column, so
        // a = 3 (not 6).
        let data = [(0.0, 1.0), (1.0, 7.0), (2.0, 13.0)];
        let model = regression_model("y~2*a*x+b");
        let fit = fit_regression_details(&model, &data).expect("fit");
        let a = fit
            .params
            .iter()
            .find(|(n, _)| n == "a")
            .map(|(_, v)| *v)
            .expect("a");
        let b = fit
            .params
            .iter()
            .find(|(n, _)| n == "b")
            .map(|(_, v)| *v)
            .expect("b");
        assert!((a - 3.0).abs() < 1e-9, "a={a}");
        assert!((b - 1.0).abs() < 1e-9, "b={b}");
    }

    #[test]
    fn m4_fit_details_noisy_r2() {
        // Near-miss data around y = x: R² lands strictly between 0 and 1.
        let data = [(0.0, 0.2), (1.0, 0.9), (2.0, 2.2), (3.0, 2.9)];
        let model = regression_model("y~mx+b");
        let fit = fit_regression_details(&model, &data).expect("fit");
        assert!(fit.r2.is_finite(), "r2={}", fit.r2);
        assert!(fit.r2 > 0.0 && fit.r2 < 1.0, "r2={}", fit.r2);
    }

    #[test]
    fn m4_regression_readout_in_sidebar() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 3, 2, 5, 4]").expect("add");
        app.add_expression("y~mx+b").expect("add");
        let buf = render_to_buffer(&mut app, 80, 24);
        // The sidebar shows the R² line in full (never truncated).
        let rows: Vec<String> = (0..24)
            .map(|row| (0..80).map(|col| buf[(col, row)].symbol()).collect())
            .collect();
        let has_r2 = rows.iter().any(|l| l.contains("R² = 0.64"));
        assert!(
            has_r2,
            "sidebar shows the full untruncated R² readout: {rows:?}"
        );
        // The fit cache is populated for the regression curve.
        let reg = app
            .curves
            .iter()
            .find(|c| matches!(c.kind, parser::Parsed::Regression(_)));
        assert!(
            reg.and_then(|c| c.fit_cache.as_ref()).is_some(),
            "regression fit cached after render"
        );
    }

    /// Stage 3: regression rows render bracketed stat pills, every line of
    /// a multi-line row still maps to its curve in `sidebar_hit`, and the
    /// sidebar border shows REC while a macro is recording.
    #[test]
    fn regression_pills_row_hits_and_rec_indicator() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 3, 2, 5, 4]").expect("data");
        app.add_expression("y~mx+b").expect("regression");
        render_to_buffer(&mut app, 80, 30);
        // Bracketed stat pills in the row model: R² first, then m, b.
        let (rows, start) = sidebar_window(&app, 28);
        assert_eq!(start, 0, "everything fits at 80x30");
        let reg = rows
            .iter()
            .position(|r| r.curve == 1)
            .expect("regression row");
        let reg_lines = &rows[reg].lines;
        assert!(
            reg_lines.iter().any(|l| l.starts_with("[R² = ")),
            "R² pill: {reg_lines:?}"
        );
        // The expression header stays the row title; every stat line below
        // it is a bracketed pill.
        assert!(
            reg_lines[1..]
                .iter()
                .all(|l| l.starts_with('[') && l.ends_with(']')),
            "stat lines are pills: {reg_lines:?}"
        );
        assert!(
            reg_lines.iter().any(|l| l.starts_with("[m = ")),
            "m pill: {reg_lines:?}"
        );
        assert!(
            reg_lines.iter().any(|l| l.starts_with("[b = ")),
            "b pill: {reg_lines:?}"
        );
        // Hit mapping stays aligned: the swatch column toggles, and every
        // line of the multi-line row selects the curve.
        let sidebar = app.layout().sidebar;
        let inner = Rect::new(
            sidebar.x + 1,
            sidebar.y + 1,
            sidebar.width.saturating_sub(2),
            sidebar.height.saturating_sub(2),
        );
        let list_h = usize::from(inner.height).saturating_sub(1);
        let (rows, start) = sidebar_window(&app, list_h);
        assert_eq!(start, 0);
        let reg = rows
            .iter()
            .position(|r| r.curve == 1)
            .expect("regression row");
        let off: usize = rows[..reg].iter().map(|r| r.lines.len().max(1)).sum();
        let y0 = inner.y + off as u16;
        assert_eq!(
            app.sidebar_hit(inner.x + 1, y0),
            Some(SidebarHit::Swatch(1)),
            "swatch on the regression row's first line"
        );
        for dy in 0..rows[reg].lines.len() {
            assert_eq!(
                app.sidebar_hit(inner.x + 3, y0 + dy as u16),
                Some(SidebarHit::Curve(1)),
                "line {dy} of the regression row maps to curve 1"
            );
        }
        // REC indicator on the sidebar border while recording.
        app.macro_recording = true;
        let buf = render_to_buffer(&mut app, 80, 30);
        let border_y = sidebar.y + sidebar.height - 1;
        let row_text: String = (sidebar.x..sidebar.x + sidebar.width)
            .map(|x| buf[(x, border_y)].symbol())
            .collect();
        assert!(
            row_text.contains("REC"),
            "REC indicator missing: {row_text:?}"
        );
    }

    #[test]
    fn m4_regression_cache_reused_when_data_unchanged() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("[1, 3, 2, 5, 4]").expect("add");
        app.add_expression("y~mx+b").expect("add");
        // First render populates the cache.
        render_to_buffer(&mut app, 80, 24);
        // Plant a sentinel: any refit would replace it.
        let sentinel = FitResult {
            expr: parser::Expr::Num(0.0),
            params: vec![("sentinel".to_string(), 0.0)],
            r2: f64::NAN,
        };
        let key = app.curves[1]
            .fit_cache
            .as_ref()
            .map(|(k, _)| k.clone())
            .expect("cache populated");
        app.curves[1].fit_cache = Some((key, sentinel));
        // Panning changes the viewport, not the data: cache survives.
        app.viewport.x_min -= 1.0;
        render_to_buffer(&mut app, 80, 24);
        let (_, fit) = app.curves[1].fit_cache.as_ref().expect("cache kept");
        assert_eq!(fit.params[0].0, "sentinel", "unchanged data must not refit");
        // Editing the data invalidates the cache and refits.
        app.replace_expression(0, "[2, 4, 6, 8, 10]").expect("edit");
        render_to_buffer(&mut app, 80, 24);
        let (_, fit) = app.curves[1].fit_cache.as_ref().expect("refit cached");
        assert_ne!(fit.params[0].0, "sentinel", "changed data must refit");
    }

    #[test]
    fn m4_root_and_intersection_markers() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x").expect("add"); // root at x = 0
        app.add_expression("2-x").expect("add"); // root at x = 2, crosses y=x at x=1
        let buf = render_to_buffer(&mut app, 80, 24);
        let diamonds = count_in_plot(&buf, 80, 24, |c| c.symbol() == "◇");
        let crosses = count_in_plot(&buf, 80, 24, |c| c.symbol() == "◆");
        assert_eq!(diamonds, 2, "roots of both lines marked");
        assert_eq!(crosses, 1, "the crossing marked");
    }

    #[test]
    fn m4_status_bar_shows_active_param() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("a*x+b").expect("add");
        app.set_param("a", 2.5);
        app.selected = 0;
        let buf = render_to_buffer(&mut app, 80, 24);
        let status_row: String = (0..80).map(|x| buf[(x, 23)].symbol()).collect();
        assert!(status_row.contains("a = 2.5"), "param chip: {status_row:?}");
    }

    #[test]
    fn m4_help_lists_analysis() {
        let mut app = App {
            help_visible: true,
            ..App::default()
        };
        // 54 rows: the help card content is 53 rows (the curve-reorder
        // keys were added since M6), so the window must cover it for the
        // bottom sections.
        let buf = render_to_buffer(&mut app, 80, 54);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("Analysis"), "analysis section rendered");
        assert!(text.contains("data list"), "list syntax documented");
        assert!(text.contains("sliders"), "slider keys documented");
    }

    // ---- M5: polish — sessions, CSV export, palettes, aspect, mouse ----

    /// Per-test temp directory under the system temp dir, removed on drop.
    struct TmpDir(std::path::PathBuf);
    impl TmpDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("graphrat-m5-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            TmpDir(dir)
        }
    }
    impl Drop for TmpDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn m5_session_round_trip() {
        let tmp = TmpDir::new("roundtrip");
        let path = tmp.0.join("session.gr");
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("sine");
        app.add_expression("a*x^2").expect("slider");
        app.add_expression("[1, 2, 3]").expect("list");
        app.set_param("a", 2.5);
        app.curves[1].visible = false;
        app.viewport.x_min = -5.0;
        app.viewport.x_max = 15.0;
        app.cycle_palette(); // -> palette 1, recolors every curve
        app.equal_aspect = true;
        app.selected = 2;
        let colors: Vec<_> = app.curves.iter().map(|c| c.color).collect();

        save_session(&app, &path).expect("save");
        let mut loaded = App::empty();
        load_session(&mut loaded, &path).expect("load");

        assert_eq!(loaded.curves.len(), 3);
        let inputs: Vec<&str> = loaded.curves.iter().map(|c| c.input.as_str()).collect();
        assert_eq!(inputs, ["sin(x)", "a*x^2", "[1, 2, 3]"]);
        assert!(loaded.curves[0].visible);
        assert!(!loaded.curves[1].visible, "hidden curve stays hidden");
        assert!(loaded.curves[2].visible);
        let loaded_colors: Vec<_> = loaded.curves.iter().map(|c| c.color).collect();
        assert_eq!(loaded_colors, colors, "palette-1 colors restored");
        assert_eq!(loaded.params.get("a"), Some(&2.5));
        assert_eq!((loaded.viewport.x_min, loaded.viewport.x_max), (-5.0, 15.0));
        assert_eq!(
            (loaded.viewport.y_min, loaded.viewport.y_max),
            (-10.0, 10.0)
        );
        assert_eq!(loaded.palette_idx, 1);
        assert!(loaded.equal_aspect);
        assert_eq!(loaded.selected, 2, "selected curve restored");
    }

    #[test]
    fn m5_session_bad_file_rejected_without_touching_app() {
        let tmp = TmpDir::new("badfile");
        let path = tmp.0.join("session.gr");
        std::fs::write(&path, "graphrat-session 1\nbogus directive\n").unwrap();
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("add");
        let err = load_session(&mut app, &path).expect_err("bogus directive rejected");
        assert!(err.contains("unknown directive"), "{err}");
        assert_eq!(app.curves.len(), 1, "app untouched after failed load");
    }

    #[test]
    fn m5_session_selected_out_of_range_clamped() {
        let tmp = TmpDir::new("clamp");
        let path = tmp.0.join("session.gr");
        std::fs::write(&path, "graphrat-session 1\ncurve 1 0 sin(x)\nselected 99\n").unwrap();
        let mut app = App::empty();
        load_session(&mut app, &path).expect("load");
        assert_eq!(app.selected, 0, "out-of-range selection clamped");
    }

    #[test]
    fn load_session_rejects_bad_curve_preserving_document_and_undo() {
        let tmp = TmpDir::new("rollback");
        let path = tmp.0.join("session.gr");
        // The curve references a circular definition (`a = a + 1` expands
        // forever), so the failure happens while curves are being applied —
        // past the parse-validation stage that rejects plain syntax errors.
        // The load must roll the app back: the pre-load document, defs, and
        // undo history survive intact.
        std::fs::write(&path, "graphrat-session 4\ndef v a a + 1\ncurve 1 0 2a\n").unwrap();
        let mut app = App::empty();
        app.add_expression("x^2").expect("add");
        let err = load_session(&mut app, &path).expect_err("circular def rejected");
        assert!(err.contains("2a"), "{err}");
        assert_eq!(app.curves.len(), 1, "pre-load curve untouched");
        assert_eq!(app.curves[0].input, "x^2");
        assert!(app.user_vars.is_empty(), "loaded defs rolled back");
        // Undo still steps back to the blank pre-add document: the failed
        // load neither pushed nor consumed an entry.
        assert!(app.undo(), "undo available");
        assert_eq!(app.curves.len(), 0, "undo restored the blank document");
    }

    #[test]
    fn session_v4_roundtrip_scale_and_angle() {
        let tmp = TmpDir::new("v4scale");
        let path = tmp.0.join("session.gr");
        let mut app = App::empty();
        app.viewport.scale = AxisScale::LogLog;
        app.angle_mode = parser::AngleMode::Degrees;
        parser::set_angle_mode(parser::AngleMode::Degrees);
        app.add_expression("log(x)").expect("add");
        save_session(&app, &path).unwrap();
        let mut app2 = App::empty();
        load_session(&mut app2, &path).unwrap();
        assert!(matches!(app2.viewport.scale, AxisScale::LogLog));
        assert!(matches!(app2.angle_mode, parser::AngleMode::Degrees));
        // One undo entry spans the whole load.
        assert!(app2.undo());
        assert_eq!(app2.curves.len(), 0);
        parser::set_angle_mode(parser::AngleMode::Radians);
    }

    // ---- M6: macro record / replay ----

    /// Normal-mode key event helper for macro tests.
    fn nk(code: KeyCode) -> KeyEvent {
        press(code, KeyModifiers::NONE)
    }

    #[test]
    fn m6_macro_record_and_replay() {
        let mut app = App::default();
        // Record: start, cycle the palette once, stop.
        app.handle_key(nk(KeyCode::Char('r')));
        assert!(app.macro_recording);
        app.handle_key(nk(KeyCode::Char('c')));
        app.handle_key(nk(KeyCode::Char('r')));
        assert!(!app.macro_recording);
        assert_eq!(app.macro_keys.len(), 1, "toggle keys are not recorded");
        assert_eq!(app.palette_idx, 1);
        // Replay runs the recorded 'c' again — the palette cycles back.
        app.handle_key(press(KeyCode::Char('R'), KeyModifiers::SHIFT));
        assert_eq!(app.palette_idx, 0);
        assert_eq!(app.macro_keys.len(), 1, "macro survives replay");
    }

    #[test]
    fn m6_macro_empty_replay_and_input_capture() {
        let mut app = App::default();
        // Replay with nothing recorded is a no-op note.
        app.handle_key(press(KeyCode::Char('R'), KeyModifiers::SHIFT));
        assert_eq!(app.status_note.as_deref(), Some("no macro recorded yet"));
        // Recording captures typed input too: add one curve, then replay.
        let baseline = app.curves.len();
        app.handle_key(nk(KeyCode::Char('r')));
        app.handle_key(nk(KeyCode::Char('i')));
        for ch in "x^2".chars() {
            app.handle_key(nk(KeyCode::Char(ch)));
        }
        app.handle_key(nk(KeyCode::Enter));
        // Enter stays in input mode for rapid entry — Esc exits so the
        // record toggle ('r', normal-mode only) can stop the capture.
        app.handle_key(nk(KeyCode::Esc));
        app.handle_key(nk(KeyCode::Char('r')));
        assert_eq!(app.curves.len(), baseline + 1);
        let recorded = app.macro_keys.len();
        assert!(
            recorded >= 6,
            "i, x, ^, 2, Enter, Esc captured, got {recorded}"
        );
        app.handle_key(press(KeyCode::Char('R'), KeyModifiers::SHIFT));
        assert_eq!(app.curves.len(), baseline + 2, "replay re-adds the curve");
        assert_eq!(app.macro_keys.len(), recorded);
    }

    #[test]
    fn m5_export_csv_writes_points() {
        let tmp = TmpDir::new("csv");
        let path = tmp.0.join("data.csv");
        let mut app = App::empty();
        app.add_expression("[1, 2, 7, 10]").expect("list");
        let n = export_csv(&app, &path).expect("export");
        assert_eq!(n, 4);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "x,y\n1,1\n2,2\n3,7\n4,10\n");
        // A workspace without a visible data list is an error, not a crash.
        let mut no_list = App::empty();
        no_list.add_expression("sin(x)").expect("add");
        assert!(export_csv(&no_list, &path).is_err());
    }

    #[test]
    fn m5_cycle_palette_recolors_and_wraps() {
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("add");
        app.add_expression("x^2").expect("add");
        let first: Vec<_> = app.curves.iter().map(|c| c.color).collect();
        assert_eq!(app.palette_idx, 0);
        app.cycle_palette();
        assert_eq!(app.palette_idx, 1);
        let second: Vec<_> = app.curves.iter().map(|c| c.color).collect();
        assert_ne!(first, second, "palette switch recolors curves");
        assert_eq!(app.status_note.as_deref(), Some("palette: colorblind-safe"));
        app.cycle_palette();
        assert_eq!(app.palette_idx, 0, "palette wraps");
        let third: Vec<_> = app.curves.iter().map(|c| c.color).collect();
        assert_eq!(first, third);
    }

    #[test]
    fn m5_equal_aspect_matches_cell_ratio() {
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("add");
        // x span 20 across 40 cols -> y span 20*(20*2)/40 = 20 across 20 rows
        // (terminal cells are ~2x taller than wide).
        app.enforce_aspect(Rect::new(0, 0, 40, 20));
        assert!((app.viewport.y_span() - 20.0).abs() < 1e-9);
        assert!(
            ((app.viewport.y_min + app.viewport.y_max) / 2.0).abs() < 1e-9,
            "y center preserved"
        );
    }

    #[test]
    fn m5_mouse_drag_pans_viewport() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("sin(x)").expect("add");
        let _buf = render_to_buffer(&mut app, 80, 24);
        let inner = compute_layout(Rect::new(0, 0, 80, 24)).plot_inner;
        let col = inner.x + inner.width / 2;
        let row = inner.y + inner.height / 2;
        let (x0, y0) = (app.viewport.x_min, app.viewport.y_min);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.drag.is_some());
        // Drag 6 cells right, 4 up: content follows the cursor, so the
        // viewport moves left and down.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: col + 6,
            row: row - 4,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.viewport.x_min < x0, "drag right pans viewport left");
        assert!(app.viewport.y_min < y0, "drag up pans viewport down");
        assert!(app.trace.is_none(), "dragging clears the trace");
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: col + 6,
            row: row - 4,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.drag.is_none());
    }

    #[test]
    fn m5_click_near_curve_selects_it() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("x^2 - 8").expect("add");
        app.add_expression("sin(x)").expect("add");
        let _buf = render_to_buffer(&mut app, 80, 24);
        app.selected = 0;
        let inner = compute_layout(Rect::new(0, 0, 80, 24)).plot_inner;
        // Click exactly on the sin(x) peak near x = pi/2.
        let col = inner.x
            + app
                .viewport
                .world_to_cell_x(inner, std::f64::consts::FRAC_PI_2);
        let row = inner.y + app.viewport.world_to_cell_y(inner, 1.0);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected, 1, "click selected the traced curve");
        assert!(app.drag.is_none());
    }

    #[test]
    fn m5_sidebar_click_selects_and_adds() {
        let mut app = App::default();
        app.delete_last();
        app.add_expression("sin(x)").expect("add");
        app.add_expression("x^2").expect("add");
        let _buf = render_to_buffer(&mut app, 80, 24);
        let sidebar = compute_layout(Rect::new(0, 0, 80, 24)).sidebar;
        // Text column (past the swatch) selects the curve row.
        let col = sidebar.x + 3;
        // First curve row (inner row 0, below the top border).
        let row = sidebar.y + 1;
        assert_eq!(app.sidebar_hit(col, row), Some(SidebarHit::Curve(0)));
        app.selected = 1;
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected, 0, "sidebar click selects the curve");
        // The add affordance lives at the bottom of the list.
        let add_row = (sidebar.y..sidebar.y + sidebar.height)
            .find(|&r| app.sidebar_hit(col, r) == Some(SidebarHit::Add))
            .expect("add row exists");
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row: add_row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.input_mode, "add row starts a new expression");
    }

    #[test]
    fn sidebar_swatch_click_toggles_visibility() {
        let mut app = App::default();
        let _buf = render_to_buffer(&mut app, 80, 24);
        let sidebar = compute_layout(Rect::new(0, 0, 80, 24)).sidebar;
        // The swatch column is one cell past the indent.
        let swatch_col = sidebar.x + 2;
        let row = sidebar.y + 1; // first curve row
        assert_eq!(
            app.sidebar_hit(swatch_col, row),
            Some(SidebarHit::Swatch(0))
        );
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: swatch_col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.curves[0].visible, "swatch click hides the curve");
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: swatch_col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.curves[0].visible, "swatch click again shows it");
    }

    #[test]
    fn sidebar_second_click_opens_edit() {
        let mut app = App::default();
        let _buf = render_to_buffer(&mut app, 80, 24);
        let sidebar = compute_layout(Rect::new(0, 0, 80, 24)).sidebar;
        let col = sidebar.x + 3; // text column
        let row = sidebar.y + 1; // first curve row
        app.selected = 0;
        // First click on an already-selected row: opens it for editing.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.input_mode, "re-click edits the selected curve");
        assert_eq!(app.editing, Some(0));
        assert_eq!(app.input_buffer, app.curves[0].input);
        // A click on a different row only selects (no edit).
        let mut app2 = App::default();
        app2.add_expression("cos(x)").expect("add");
        let _b = render_to_buffer(&mut app2, 80, 24);
        app2.selected = 0;
        app2.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row: sidebar.y + 2, // second curve row
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app2.selected, 1);
        assert!(!app2.input_mode, "selecting another row does not edit");
    }

    #[test]
    fn divider_drag_resizes_sidebar() {
        let mut app = App::default();
        let _buf = render_to_buffer(&mut app, 100, 24);
        let layout = app.layout();
        // Press on the divider (sidebar right border column).
        let divider_col = layout.plot.x; // == sidebar.x + sidebar.width - 1 + 1... plot.x
        let mid_row = layout.sidebar.y + layout.sidebar.height / 2;
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: divider_col,
            row: mid_row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.divider_drag, "divider press starts a resize drag");
        // Drag right: the sidebar widens to the cursor column.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 40,
            row: mid_row,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.sidebar_w, Some(40), "sidebar follows the drag");
        let widened = app.layout();
        assert_eq!(widened.sidebar.width, 40);
        assert_eq!(widened.plot.width, 60);
        // Release ends the drag.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 40,
            row: mid_row,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.divider_drag);
        // The override survives and keeps the plot usable on tiny terminals.
        app.sidebar_w = Some(999);
        let clamped = app.layout();
        assert!(clamped.plot.width >= 20 || clamped.sidebar.width <= 20);
    }

    // -- Stretch: undo / redo ----------------------------------------------

    #[test]
    fn undo_redo_add_and_delete() {
        let mut app = App::empty();
        assert!(!app.undo(), "nothing to undo on a fresh app");
        assert!(!app.redo(), "nothing to redo on a fresh app");
        app.add_expression("x^2").expect("add");
        app.add_expression("sin(x)").expect("add");
        assert_eq!(app.curves.len(), 2);
        assert!(app.undo(), "undo removes the last add");
        assert_eq!(app.curves.len(), 1);
        assert_eq!(app.curves[0].input, "x^2");
        assert!(app.redo(), "redo restores the removed curve");
        assert_eq!(app.curves.len(), 2);
        assert_eq!(app.curves[1].input, "sin(x)");
        assert!(app.undo(), "undo again");
        assert!(app.undo(), "undo removes the first add");
        assert_eq!(app.curves.len(), 0);
        assert!(app.redo(), "redo restores it");
        assert_eq!(app.curves.len(), 1);
    }

    #[test]
    fn undo_redo_via_keys() {
        let mut app = App::empty();
        app.add_expression("x^2").expect("add");
        app.add_expression("cos(x)").expect("add");
        let ctrl_z = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);
        let ctrl_y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);
        app.handle_key(ctrl_z);
        assert_eq!(app.curves.len(), 1, "Ctrl+Z undoes the last add");
        app.handle_key(key(KeyCode::Char('u')));
        assert_eq!(app.curves.len(), 0, "u also undoes");
        app.handle_key(key(KeyCode::Char('U')));
        assert_eq!(app.curves.len(), 1, "U redoes");
        app.handle_key(ctrl_y);
        assert_eq!(app.curves.len(), 2, "Ctrl+Y also redoes");
        assert_eq!(app.curves[1].input, "cos(x)");
    }

    #[test]
    fn shift_jk_reorders_selected_curve() {
        let mut app = App::empty();
        app.add_expression("x").expect("add x");
        app.add_expression("x^2").expect("add x^2");
        app.add_expression("x^3").expect("add x^3");
        app.selected = 1; // x^2

        // Shift+K moves x^2 up to slot 0; the selection follows it.
        app.handle_key(key(KeyCode::Char('K')));
        assert_eq!(app.curves[0].input, "x^2");
        assert_eq!(app.curves[1].input, "x");
        assert_eq!(app.curves[2].input, "x^3");
        assert_eq!(app.selected, 0);
        assert_eq!(app.status_note.as_deref(), Some("moved curve up"));

        // Shift+J moves it back down to slot 1.
        app.handle_key(key(KeyCode::Char('J')));
        assert_eq!(app.curves[0].input, "x");
        assert_eq!(app.curves[1].input, "x^2");
        assert_eq!(app.selected, 1);
        assert_eq!(app.status_note.as_deref(), Some("moved curve down"));

        // Undo reverts the last reorder (the Shift+J) cleanly.
        app.handle_key(key(KeyCode::Char('u')));
        assert_eq!(app.curves[0].input, "x^2", "undo restores the prior order");
        assert_eq!(app.curves[1].input, "x");
        assert_eq!(app.selected, 0, "selection follows the restored state");

        // Edges: no movement past index 0 or len - 1, no panic.
        app.selected = 0;
        assert!(!app.move_selected(false), "already at the top");
        assert_eq!(app.selected, 0);
        app.selected = app.curves.len() - 1;
        assert!(!app.move_selected(true), "already at the bottom");
        assert_eq!(app.selected, app.curves.len() - 1);

        // Fewer than two curves: nothing to reorder.
        let mut solo = App::empty();
        solo.add_expression("x").expect("add x");
        assert!(!solo.move_selected(true));
        assert!(!solo.move_selected(false));
        let mut none = App::empty();
        assert!(!none.move_selected(true));
    }

    /// The live cursor readout tracks the hovered plot cell and shows the
    /// world (x, y) in the plot corner — even far from any curve — and
    /// hides when the cursor leaves the plot area.
    #[test]
    fn cursor_readout_tracks_mouse_in_plot() {
        let mut app = App::default(); // sin(x)
        let _buf = render_to_buffer(&mut app, 100, 24); // sets last_area
        let inner = compute_layout(Rect::new(0, 0, 100, 24)).plot_inner;
        // Hover a point away from the curve: x = 5 is far from sin(x)'s
        // trace snap range for most y values.
        let col = inner.x + app.viewport.world_to_cell_x(inner, 5.0);
        let row = inner.y + inner.height / 4;
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.cursor_cell, Some((col, row)), "hover sets the cell");
        let (wx, wy) = app
            .viewport
            .cell_to_world(inner, col - inner.x, row - inner.y);
        let expected = format!("({wx:.3}, {wy:.3})");
        let buf = render_to_buffer(&mut app, 100, 24);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(
            text.contains(&expected),
            "readout shows the hovered world coords, want {expected}"
        );
        // Leaving the plot area (sidebar) hides the readout.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: 1,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.cursor_cell, None, "outside the plot clears the cell");
        let buf = render_to_buffer(&mut app, 100, 24);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(!text.contains(&expected), "readout gone off-plot");
    }

    #[test]
    fn sidebar_shows_inline_edit_line_with_caret() {
        let mut app = App::default(); // sin(x) in slot 0
        app.handle_key(key(KeyCode::Char('e'))); // edit the selected curve
        assert_eq!(app.editing, Some(0));
        app.input_caret = 3; // mid-buffer caret
        let buf = render_to_buffer(&mut app, 100, 24);
        // Scan the sidebar only — the status bar also shows the buffer.
        let sidebar = compute_layout(Rect::new(0, 0, 100, 24)).sidebar;
        let mut found_prompt = false;
        let mut caret_ok = false;
        for row in sidebar.y..sidebar.y + sidebar.height {
            for col in sidebar.x..sidebar.x + sidebar.width {
                if buf[(col, row)].symbol() == "❯" {
                    found_prompt = true;
                    // Layout: "❯ " + head(3 chars) + caret cell.
                    let caret_cell = &buf[(col + 5, row)];
                    caret_ok = caret_cell.symbol() == "("
                        && caret_cell.modifier.contains(Modifier::REVERSED);
                }
            }
        }
        assert!(found_prompt, "inline prompt renders in the sidebar");
        assert!(
            caret_ok,
            "caret cell is the reverse-video char under the caret"
        );

        // Adding (editing == None): the add row becomes the live line and
        // the static hint disappears.
        let mut app2 = App::empty();
        app2.input_mode = true;
        app2.input_buffer = "x^2".to_string();
        app2.input_caret = 1;
        let buf2 = render_to_buffer(&mut app2, 100, 24);
        let sidebar2 = compute_layout(Rect::new(0, 0, 100, 24)).sidebar;
        let mut text2 = String::new();
        for row in sidebar2.y..sidebar2.y + sidebar2.height {
            for col in sidebar2.x..sidebar2.x + sidebar2.width {
                text2.push_str(buf2[(col, row)].symbol());
            }
        }
        assert!(text2.contains('❯'), "add row shows the live prompt");
        assert!(
            !text2.contains("Add Expression"),
            "static hint replaced by the live line"
        );
    }

    #[test]
    fn table_step_and_column_cycle() {
        let mut app = App::default(); // sin(x)
        app.add_expression("x^2").expect("add");
        app.table_visible = true;

        // [ / ] resize the table step while the table is open (instead of
        // nudging sliders).
        app.adjust_table_step(true);
        let doubled = app.table_step.expect("step set");
        app.handle_key(key(KeyCode::Char(']')));
        let quadrupled = app.table_step.expect("step");
        assert!(quadrupled > doubled, "] doubles the step");
        app.handle_key(key(KeyCode::Char('[')));
        assert!(
            (app.table_step.expect("step") - doubled).abs() < 1e-12,
            "[ halves it back to the seeded step"
        );
        assert!(
            app.status_note
                .as_deref()
                .unwrap_or("")
                .starts_with("table step"),
            "status confirms the step"
        );

        // Tab cycles the active column: x, curve 1, curve 2, wrap.
        let n = app.table_visible_columns();
        assert_eq!(n, 3);
        app.table_col = 0;
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.table_col, 1);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.table_col, 2);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.table_col, 0, "wraps to the x column");

        // With the table closed, Tab selects curves again (unchanged).
        app.table_visible = false;
        let before = app.selected;
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.selected, (before + 1) % app.curves.len());
    }

    #[test]
    fn table_step_override_shapes_rows() {
        // sin(x) is the default curve set.
        let mut app = App {
            table_visible: true,
            ..App::default()
        };
        app.table_step = Some(2.5);
        let buf = render_to_buffer(&mut app, 100, 24);
        // The x-label field: panel right-anchored in the plot, x column
        // right-aligned in X_W = 9 cells at the panel's inner left edge.
        let plot = app.layout().plot_inner;
        let panel_w = 9 + (11 + 1) + 4;
        let field_x = plot.x + plot.width - panel_w + 1;
        let mut xs: Vec<f64> = Vec::new();
        for row in 0..24 {
            let token: String = (field_x..field_x + 9)
                .map(|col| buf[(col, row)].symbol())
                .collect();
            if let Ok(v) = token.trim().parse::<f64>() {
                xs.push(v);
            }
        }
        assert!(xs.len() >= 4, "table rows rendered: {xs:?}");
        // Consecutive rows differ by exactly the custom step.
        for pair in xs.windows(2) {
            let d = (pair[1] - pair[0]).abs();
            assert!((d - 2.5).abs() < 1e-9, "row step is 2.5, got {d}");
        }
    }

    #[test]
    fn definition_rows_focus_delete_and_edit() {
        let mut app = App::empty();
        app.add_expression("a = 3").expect("var def");
        app.add_expression("g(x) = x^2").expect("func def");
        assert_eq!(app.def_sel, None);

        // j focuses the first def (a), j again the second (g), k wraps.
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.def_sel, Some(0));
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.def_sel, Some(1));
        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(app.def_sel, Some(0));
        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(app.def_sel, Some(1), "k wraps to the last def");

        // d removes the focused definition (g), undoable.
        app.handle_key(key(KeyCode::Char('d')));
        assert!(!app.user_funcs.contains_key("g"));
        assert_eq!(app.user_vars.len(), 1, "the other def stays");
        assert_eq!(app.def_sel, None, "focus clears after removal");
        assert_eq!(
            app.status_note.as_deref(),
            Some("removed definition g"),
            "status confirms the removal"
        );
        app.handle_key(key(KeyCode::Char('u')));
        assert!(app.user_funcs.contains_key("g"), "undo restores the def");

        // e loads the focused def into the input bar for editing.
        app.handle_key(key(KeyCode::Char('j'))); // focus a
        app.handle_key(key(KeyCode::Char('e')));
        assert!(app.input_mode, "input bar opens");
        assert_eq!(app.input_buffer, "a = 3");
        assert_eq!(app.def_sel, None, "focus leaves with the editor");
        // Redefining through the input bar replaces the definition.
        app.input_buffer = "a = 7".to_string();
        app.input_caret = app.input_buffer.chars().count();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.user_vars.get("a").map(String::as_str), Some("7"));

        // Leave input mode (Enter keeps it open for rapid entry), then
        // Esc clears the def focus before quitting.
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.def_sel, Some(0));
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.def_sel, None);
    }

    #[test]
    fn definition_delete_falls_back_to_slider() {
        let mut app = App::empty();
        app.add_expression("a = 2").expect("def");
        app.add_expression("y = a*x").expect("curve");
        // The curve references a; removing the def turns `a` into a slider
        // parameter on refresh — an undefined name becomes free, Desmos
        // parity — instead of breaking the curve.
        assert!(app.delete_definition(0));
        assert!(app.user_vars.is_empty());
        assert!(
            app.curves[0].params.contains(&"a".to_string()),
            "referenced name falls back to a slider parameter"
        );
    }

    #[test]
    fn sidebar_click_focuses_definition_row() {
        let mut app = App::empty();
        app.add_expression("a = 3").expect("def");
        app.add_expression("x").expect("curve");
        let _buf = render_to_buffer(&mut app, 100, 24); // sets last_area
        let sidebar = compute_layout(Rect::new(0, 0, 100, 24)).sidebar;
        // First inner row is the def row; the placeholder/curve rows below.
        let hit = app.sidebar_hit(sidebar.x + 3, sidebar.y + 1);
        assert!(
            matches!(hit, Some(SidebarHit::Def(0))),
            "def row click focuses it, got {hit:?}"
        );
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sidebar.x + 3,
            row: sidebar.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.def_sel, Some(0), "click sets the focus");
    }

    #[test]
    fn domain_curve_parses_and_traces() {
        let mut app = App::empty();
        app.add_expression("(cos(t), sin(t)) [0, 2pi]")
            .expect("add");
        // The parsed kind carries the explicit domain bounds.
        let parser::Parsed::Domain(inner, lo, hi) = &app.curves[0].kind else {
            panic!("expected Domain kind, got {:?}", app.curves[0].kind);
        };
        assert!(matches!(inner.as_ref(), parser::Parsed::Parametric(_, _)));
        assert_eq!(*lo, 0.0);
        assert!((*hi - std::f64::consts::TAU).abs() < 1e-12, "{hi}");
        // point_at evaluates the inner form at a parameter value.
        let (x, y) = app.curves[0].point_at(0.0).expect("point at t=0");
        assert!((x - 1.0).abs() < 1e-12 && y.abs() < 1e-12, "({x}, {y})");
        let (x, y) = app.curves[0]
            .point_at(std::f64::consts::FRAC_PI_2)
            .expect("point at t=pi/2");
        assert!(x.abs() < 1e-12 && (y - 1.0).abs() < 1e-12, "({x}, {y})");
    }

    #[test]
    fn bounded_slider_param_definition() {
        let mut app = App::empty();
        // `a = 2 [0, 6.283, 0.1]` seeds a bounded slider, not a constant
        // definition: the name stays a free parameter.
        let input = format!("a = 2 [0, {}, 0.1]", std::f64::consts::TAU);
        app.add_expression(&input).expect("add");
        assert_eq!(app.params.get("a"), Some(&2.0));
        assert_eq!(
            app.param_bounds.get("a"),
            Some(&(0.0, std::f64::consts::TAU, 0.1))
        );
        assert!(!app.user_vars.contains_key("a"));
        // A curve using `a` keeps it as a slider parameter.
        app.add_expression("sin(a x)").expect("add");
        assert!(app.curves[0].params.contains(&"a".to_string()));
        // `]`-style nudges move by the configured step.
        let d = app.active_step();
        assert_eq!(d, 0.1);
        app.nudge_param(d);
        assert_eq!(app.params.get("a"), Some(&2.1));
    }

    #[test]
    fn circular_definitions_rejected_document_stays_valid() {
        let mut app = App::empty();
        app.add_expression("a = 5").expect("def a");
        app.add_expression("g(x) = x^2").expect("def g");
        app.add_expression("y = a*g(x)").expect("curve");
        // Self-references: the rhs must expand through the candidate defs
        // without looping, so both are rejected before anything commits.
        assert!(
            app.add_expression("a = a + 1").is_err(),
            "a = a + 1 rejected"
        );
        assert!(
            app.add_expression("g(x) = g(x) + 1").is_err(),
            "circular function rejected"
        );
        // Nothing was committed: the original definitions survive.
        assert_eq!(app.user_vars.get("a").map(String::as_str), Some("5"));
        // The document still resolves — a new curve through the defs parses.
        app.add_expression("z = a + g(2)").expect("defs intact");
    }

    #[test]
    fn bounded_slider_step_and_clamp() {
        let mut app = App::empty();
        app.add_expression("a = 1 [0, 2, 0.5]").expect("add");
        app.add_expression("a x").expect("add");
        assert_eq!(app.active_step(), 0.5);
        app.nudge_param(app.active_step());
        assert_eq!(app.params.get("a"), Some(&1.5));
        app.nudge_param(app.active_step());
        assert_eq!(app.params.get("a"), Some(&2.0));
        // Clamped at the max — repeated nudges stay put.
        app.nudge_param(app.active_step());
        assert_eq!(app.params.get("a"), Some(&2.0));
        // The animation ping-pongs within the custom bounds.
        app.toggle_animation();
        for _ in 0..40 {
            app.advance_animation();
            let v = *app.params.get("a").unwrap();
            assert!((0.0..=2.0).contains(&v), "{v} out of bounds");
        }
    }

    #[test]
    fn bounded_slider_errors_and_transitions() {
        let mut app = App::empty();
        // Non-constant seed.
        let err = app.add_expression("a = x [0, 10, 0.1]").unwrap_err();
        assert!(err.contains("constant"), "{err}");
        // min > max and non-positive step: suffix unrecognized, so the
        // body fails to parse as an expression.
        assert!(app.add_expression("a = 2 [10, 0, 0.1]").is_err());
        assert!(app.add_expression("a = 2 [0, 10, 0]").is_err());
        // A plain definition after a bounded one clears the bounds.
        app.add_expression("a = 2 [0, 10, 0.5]").expect("add");
        app.add_expression("a = 5").expect("add");
        assert!(!app.param_bounds.contains_key("a"));
        assert_eq!(app.user_vars.get("a"), Some(&"5".to_string()));
        // Undo of the plain definition restores the bounded slider.
        app.undo();
        assert_eq!(app.param_bounds.get("a"), Some(&(0.0, 10.0, 0.5)));
        assert!(!app.user_vars.contains_key("a"));
    }

    #[test]
    fn session_roundtrip_param_bounds() {
        let dir = TmpDir::new("pbound");
        let path = dir.0.join("session.gr");
        let mut app = App::empty();
        let input = format!("a = 2 [0, {}, 0.1]", std::f64::consts::TAU);
        app.add_expression(&input).expect("add");
        app.add_expression("sin(a x)").expect("add");
        save_session(&app, &path).unwrap();
        let mut app2 = App::empty();
        load_session(&mut app2, &path).unwrap();
        assert_eq!(
            app2.param_bounds.get("a"),
            Some(&(0.0, std::f64::consts::TAU, 0.1))
        );
        assert_eq!(app2.params.get("a"), Some(&2.0));
        assert!(app2.curves[0].params.contains(&"a".to_string()));
    }

    #[test]
    fn shift_d_duplicates_selected_curve() {
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("add");
        app.add_expression("x^2").expect("add");
        app.selected = 0;

        // Shift+D clones the selected curve into the slot right after it.
        app.handle_key(key(KeyCode::Char('D')));
        assert_eq!(app.curves.len(), 3);
        assert_eq!(app.curves[1].input, "sin(x)");
        assert_ne!(
            app.curves[1].color, app.curves[0].color,
            "copy gets a fresh palette color"
        );
        assert_eq!(app.selected, 1, "selection follows the copy");
        assert_eq!(app.status_note.as_deref(), Some("duplicated curve"));
        assert_eq!(app.curves[2].input, "x^2", "rest of the list shifts down");

        // Undo removes the copy and restores the selection.
        app.handle_key(key(KeyCode::Char('u')));
        assert_eq!(app.curves.len(), 2);
        assert_eq!(app.curves[1].input, "x^2");

        // Empty list: nothing to duplicate, no panic.
        let mut none = App::empty();
        assert!(!none.duplicate_selected());
    }

    #[test]
    fn delete_key_removes_selected_curve() {
        let mut app = App::empty();
        app.add_expression("x").expect("add");
        app.add_expression("x^2").expect("add");
        app.add_expression("x^3").expect("add");
        app.selected = 1;
        // A stale trace / param index must not survive the deletion.
        app.trace = Some((1, 2.0, 4.0));
        app.param_idx = 1;
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(app.curves.len(), 2, "d removes the selected curve");
        assert_eq!(app.curves[0].input, "x");
        assert_eq!(app.curves[1].input, "x^3", "x^2 went, not the last curve");
        assert!(app.trace.is_none(), "trace cleared with the deleted curve");
        assert_eq!(app.param_idx, 0);
        app.handle_key(key(KeyCode::Char('u')));
        assert_eq!(app.curves.len(), 3, "undo restores the deleted curve");
        assert_eq!(app.curves[1].input, "x^2", "restored at its original index");

        // Deleting the last item with `selected` at the end clamps safely.
        app.selected = 2;
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(app.curves.len(), 2);
        assert_eq!(app.selected, 1, "selected clamps to the new last index");
        // Even a stale out-of-range selection just removes the last curve.
        app.selected = 9;
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(app.curves.len(), 1);
        assert_eq!(app.curves[0].input, "x");
        assert!(app.selected < app.curves.len(), "selection stays in range");

        // Empty app: no panic, no snapshot.
        let mut empty = App::empty();
        assert!(empty.delete_selected().is_none());
        assert!(!empty.undo(), "the empty deletion pushed no undo entry");
    }

    #[test]
    fn undo_redo_visibility_and_params() {
        let mut app = App::empty();
        app.add_expression("a*sin(x)").expect("add");
        assert!(app.curves[0].visible);
        app.handle_key(key(KeyCode::Char('v')));
        assert!(!app.curves[0].visible, "v hides the selected curve");
        app.handle_key(key(KeyCode::Char('u')));
        assert!(app.curves[0].visible, "undo restores visibility");
        app.nudge_param(0.5);
        assert_eq!(app.params.get("a"), Some(&1.5));
        app.handle_key(key(KeyCode::Char('u')));
        assert_eq!(app.params.get("a"), Some(&1.0), "undo restores the slider");
    }

    #[test]
    fn redo_cleared_by_new_edit() {
        let mut app = App::empty();
        app.add_expression("x^2").expect("add");
        app.add_expression("sin(x)").expect("add");
        app.handle_key(key(KeyCode::Char('u'))); // undo the second add
        assert_eq!(app.curves.len(), 1);
        app.add_expression("cos(x)").expect("add");
        assert!(!app.redo(), "a new edit clears the redo stack");
        assert_eq!(app.curves.len(), 2);
        assert_eq!(app.curves[1].input, "cos(x)");
    }

    #[test]
    fn undo_spans_whole_session_load() {
        let dir = std::env::temp_dir().join(format!("graphrat-undo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("session.gr");
        let mut app = App::empty();
        app.add_expression("x^2").expect("add");
        save_session(&app, &path).expect("save");
        let mut loaded = App::empty();
        loaded.add_expression("sin(x)").expect("add");
        load_session(&mut loaded, &path).expect("load");
        assert_eq!(loaded.curves.len(), 1);
        assert_eq!(loaded.curves[0].input, "x^2");
        assert!(
            loaded.undo(),
            "one undo step restores the pre-load document"
        );
        assert_eq!(loaded.curves.len(), 1);
        assert_eq!(loaded.curves[0].input, "sin(x)");
        std::fs::remove_dir_all(&dir).ok();
    }

    // -- Stretch: image export ----------------------------------------------

    #[test]
    fn export_svg_writes_scene() {
        let dir = std::env::temp_dir().join(format!("graphrat-svg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("view.svg");
        let mut app = App::empty();
        app.add_expression("x^2").expect("add");
        app.add_expression("y > x^2 - 1").expect("add");
        app.add_expression("(2, 3)").expect("add");
        app.last_area = Rect::new(0, 0, 120, 36);
        let n = export_svg(&app, &path).expect("svg export");
        let svg = std::fs::read_to_string(&path).expect("read svg");
        assert!(svg.starts_with("<svg xmlns="), "svg header");
        assert!(svg.contains("</svg>"), "svg footer");
        assert!(svg.contains("<polyline"), "curve polylines");
        assert!(svg.contains("fill-opacity"), "shaded inequality region");
        assert!(svg.contains("<circle"), "point marker");
        assert!(svg.contains("x^2"), "legend carries the input text");
        assert!(svg.contains("<text"), "tick labels");
        assert_eq!(n, svg.len(), "reported byte count matches the file");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_png_writes_raster() {
        let dir = std::env::temp_dir().join(format!("graphrat-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("view.png");
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("add");
        app.add_expression("y < x").expect("add");
        app.last_area = Rect::new(0, 0, 120, 36);
        let (w, h) = export_png(&app, &path).expect("png export");
        assert_eq!(w, 1200);
        assert!((400..=2000).contains(&h), "height follows the view aspect");
        let bytes = std::fs::read(&path).expect("read png");
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n", "PNG magic");
        // Decode and confirm the curves actually rasterized: the canvas must
        // contain pixels that differ from the background.
        let img = image::open(&path).expect("decode png").to_rgb8();
        assert_eq!((img.width(), img.height()), (w, h));
        let corner = img.get_pixel(0, 0);
        let drawn = img.pixels().any(|p| p != corner);
        assert!(drawn, "curve pixels were rasterized");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Residuals ride in `scene.residuals` and render as `×` crosses —
    /// never as data-dot circles. The data list itself still draws its 4
    /// points as circles, so the count must stay at exactly 4 with
    /// residuals on (a regression into `dots` would add 4 more).
    #[test]
    fn export_svg_residuals_draw_crosses_not_circles() {
        let dir = std::env::temp_dir().join(format!("graphrat-res-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("residuals.svg");
        let mut app = App::empty();
        app.add_expression("[1, 3, 2, 5]").expect("data list");
        app.add_expression("y~mx+b").expect("regression");
        app.show_residuals = true;
        app.last_area = Rect::new(0, 0, 120, 36);
        export_svg(&app, &path).expect("svg export");
        let svg = std::fs::read_to_string(&path).expect("read svg");
        // Crosses: diagonal `<path d="M` entries at stroke-width 1.5 (the
        // only 1.5-width paths — axes are `<line>`, markers are width 2).
        let crosses = svg
            .lines()
            .filter(|l| l.contains("<path d=\"M") && l.contains("stroke-width=\"1.5\""))
            .count();
        assert_eq!(crosses, 4, "one cross per residual point");
        let circles = svg.matches("<circle").count();
        assert_eq!(circles, 4, "only the data points are circles");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The PNG residual crosses must actually change the raster: toggling
    /// the overlay on repaints pixels at the residual positions.
    #[test]
    fn export_png_residuals_change_pixels() {
        let dir = std::env::temp_dir().join(format!("graphrat-respng-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let mut app = App::empty();
        app.add_expression("[1, 3, 2, 5]").expect("data list");
        app.add_expression("y~mx+b").expect("regression");
        app.last_area = Rect::new(0, 0, 120, 36);
        app.show_residuals = false;
        let path_off = dir.join("off.png");
        export_png(&app, &path_off).expect("png export (residuals off)");
        app.show_residuals = true;
        let path_on = dir.join("on.png");
        export_png(&app, &path_on).expect("png export (residuals on)");
        let off = image::open(&path_off).expect("decode off").to_rgb8();
        let on = image::open(&path_on).expect("decode on").to_rgb8();
        let changed = off
            .pixels()
            .zip(on.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 0, "residual crosses repainted pixels");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Every legend entry rides an opaque background pill (canvas color)
    /// drawn under the swatch and text, so curves and tick labels below
    /// never bleed through the legend.
    #[test]
    fn export_svg_legend_uses_background_pill() {
        let dir = std::env::temp_dir().join(format!("graphrat-legend-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("legend.svg");
        let mut app = App::empty();
        app.add_expression("x^2").expect("add");
        app.add_expression("sin(x)").expect("add");
        export_svg(&app, &path).expect("svg export");
        let svg = std::fs::read_to_string(&path).expect("read svg");
        // rx="4" appears only on legend pills (background/curve rects are
        // square): one pill per legend entry.
        assert_eq!(svg.matches("rx=\"4\"").count(), 2, "one pill per entry");
        // The first pill is immediately followed by its swatch line —
        // opaque underlay, ink on top. (Axis lines elsewhere in the SVG
        // also use <line, so only look after the pill.)
        let pill_at = svg.find("rx=\"4\"").expect("pill rect");
        let after_pill = &svg[pill_at..];
        let swatch = after_pill.find("<line ").expect("swatch line");
        assert!(swatch < 300, "swatch follows its pill");
        // Pill fill is the theme canvas color.
        let (br, bgc, bb) = match app.theme.canvas() {
            Color::Rgb(r, g, b) => (r, g, b),
            _ => (17, 17, 27),
        };
        let pill = svg[pill_at..].find("/>").expect("pill end");
        let pill_tag = &svg[pill_at..pill_at + pill + 2];
        assert!(
            pill_tag.contains(&format!("{br:02x}{bgc:02x}{bb:02x}")),
            "pill uses the canvas background color"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Inequality shading samples on a 4 px grid: the shaded region stays
    /// substantial (the 25% blend hides the coarser step) while eval2 runs
    /// a quarter as often as the old 2 px step.
    #[test]
    fn export_png_shading_uses_4px_cells() {
        let dir = std::env::temp_dir().join(format!("graphrat-pngshade-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("shade.png");
        let mut app = App::empty();
        app.add_expression("y < x").expect("add");
        app.last_area = Rect::new(0, 0, 1200, 800);
        let (w, h) = export_png(&app, &path).expect("png export");
        let img = image::open(&path).expect("decode png").to_rgb8();
        // The 25%-blended curve color over the canvas bg: count exact hits.
        let pal = palette(app.palette_idx);
        let (cr, cg, cb) = color_hex(pal[0]);
        let bgc = match app.theme.canvas() {
            Color::Rgb(r, g, b) => (r, g, b),
            _ => (17, 17, 27),
        };
        let target = image::Rgb([
            ((u16::from(bgc.0) * 3 + u16::from(cr)) / 4) as u8,
            ((u16::from(bgc.1) * 3 + u16::from(cg)) / 4) as u8,
            ((u16::from(bgc.2) * 3 + u16::from(cb)) / 4) as u8,
        ]);
        let hits = img.pixels().filter(|p| **p == target).count() as u64;
        // y < x shades roughly half the canvas; the 4 px cells keep every
        // shaded pixel on-grid, so hits stay near half — never near zero,
        // never swallowing the whole canvas.
        let half = (u64::from(w) * u64::from(h)) / 2;
        assert!(hits > half / 4, "shaded region rasterized, got {hits}");
        assert!(hits < half, "shading does not swallow the whole canvas");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// On a log axis the viewport's y bounds are exponents, so the shaded
    /// inequality must be tested against world values: `y > 10` over
    /// exponents [0, 2] (world [1, 100]) shades only the top half of the
    /// canvas (world y > 10 ⇔ exponent > 1 ⇔ pixel y < h/2) and never the
    /// bottom quarter. A linear test against the raw bounds would shade
    /// nothing (10 > 2 is false everywhere).
    #[test]
    fn export_svg_log_scale_shading_uses_world_values() {
        let dir = std::env::temp_dir().join(format!("graphrat-logshade-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("logshade.svg");
        let mut app = App::empty();
        app.add_expression("y > 10").expect("inequality");
        app.viewport = Viewport {
            x_min: 0.0,
            x_max: 10.0,
            y_min: 0.0, // exponent -> world y = 1
            y_max: 2.0, // exponent -> world y = 100
            scale: AxisScale::SemiLogY,
        };
        app.last_area = Rect::new(0, 0, 120, 36);
        export_svg(&app, &path).expect("svg export");
        let svg = std::fs::read_to_string(&path).expect("read svg");
        // Canvas height from the header (`width="W" height="H" viewBox=...`).
        let h: f64 = svg
            .lines()
            .next()
            .expect("svg header")
            .split("height=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .and_then(|s| s.parse::<f64>().ok())
            .expect("canvas height");
        let mut upper = 0;
        let mut lower = 0;
        for line in svg.lines() {
            if !line.contains("fill-opacity") {
                continue;
            }
            let y: f64 = line
                .split("y=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .and_then(|s| s.parse().ok())
                .expect("rect y");
            if y < h / 2.0 {
                upper += 1;
            }
            if y > h * 0.75 {
                lower += 1;
            }
        }
        assert!(upper > 0, "shading exists in the upper half (world y > 10)");
        assert_eq!(lower, 0, "no shading near the bottom (world y < 10)");
        std::fs::remove_dir_all(&dir).ok();
    }

    // --- Stage D: user-defined variables and functions ---

    #[test]
    fn detect_definition_forms() {
        match detect_definition("a = 3") {
            Some(Definition::Var { name, rhs, .. }) => {
                assert_eq!(name, "a");
                assert_eq!(rhs, "3");
            }
            other => panic!("expected var def, got {other:?}"),
        }
        match detect_definition("g(x) = x^2") {
            Some(Definition::Func { name, param, rhs }) => {
                assert_eq!(name, "g");
                assert_eq!(param, "x");
                assert_eq!(rhs, "x^2");
            }
            other => panic!("expected func def, got {other:?}"),
        }
        // Greek letters work as definition names.
        assert!(matches!(
            detect_definition("α = 2"),
            Some(Definition::Var { .. })
        ));
        // Reserved names are never definitions.
        assert!(detect_definition("y = x^2").is_none());
        assert!(detect_definition("x^2+y^2=25").is_none());
        // Comparison operators are not definitions.
        assert!(detect_definition("x <= 3").is_none());
        assert!(detect_definition("x >= 3").is_none());
        assert!(detect_definition("x != 3").is_none());
        // Multi-character names are not definitions (they tokenize as
        // implicit products).
        assert!(detect_definition("ab = 3").is_none());
        // Plain curves and parenthesized lhs are not definitions.
        assert!(detect_definition("sin(x)").is_none());
        assert!(detect_definition("(x+1) = 3").is_none());
    }

    #[test]
    fn add_expression_registers_definitions() {
        let mut app = App::empty();
        app.add_expression("a = 3").expect("var def");
        assert!(app.curves.is_empty());
        assert_eq!(app.user_vars.get("a").map(String::as_str), Some("3"));
        app.add_expression("g(x) = x^2").expect("func def");
        assert_eq!(app.user_funcs.get("g").unwrap().0, "x");
        // Invalid rhs is rejected and nothing is stored.
        assert!(app.add_expression("b = 2 +").is_err());
        assert!(!app.user_vars.contains_key("b"));
        // Redefining replaces the old definition.
        app.add_expression("a = 5").expect("redefine");
        assert_eq!(app.user_vars.get("a").map(String::as_str), Some("5"));
    }

    #[test]
    fn add_expression_curves_use_definitions() {
        let mut app = App::empty();
        app.add_expression("a = 3").unwrap();
        app.add_expression("y = a*x").unwrap();
        app.add_expression("g(x) = x^2").unwrap();
        app.add_expression("y = g(2)").unwrap();
        // `a` and `g` resolved away — no slider params left over.
        assert!(!app.params.contains_key("a"));
        for c in &app.curves {
            assert!(!c.params.iter().any(|p| p == "a" || p == "g"));
        }
        // g(2) = 4 at every x.
        let last = app.curves.last().unwrap();
        match &last.kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 0.0) - 4.0).abs() < 1e-9);
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
        // Redefining a definition live-updates existing curves: with a = 10,
        // y = a*x passes through (2, 20).
        app.add_expression("a = 10").unwrap();
        let first = &app.curves[0];
        if let parser::Parsed::Explicit(e) = &first.kind {
            assert!((parser::eval(e, 2.0) - 20.0).abs() < 1e-9);
        } else {
            panic!("expected explicit curve");
        }
    }

    #[test]
    fn list_variables_in_statistics() {
        let mut app = App::empty();
        // A single uppercase letter holds a list; statistical functions can
        // reference it by name.
        app.add_expression("L = [2, 4, 6]").expect("list var def");
        assert!(app.curves.is_empty(), "definitions add no curves");
        app.add_expression("mean(L)").expect("mean of list var");
        assert_eq!(
            app.curves.last().expect("curve").constant_value(),
            Some(4.0)
        );
        app.add_expression("stdev(L)").expect("stdev of list var");
        assert_eq!(
            app.curves.last().expect("curve").constant_value(),
            Some(2.0),
            "sample stdev of [2, 4, 6]"
        );
        // Pairwise statistics take two list variables.
        app.add_expression("X = [1, 2, 3]").expect("X def");
        app.add_expression("Y = [2, 4, 6]").expect("Y def");
        app.add_expression("corr(X, Y)").expect("corr of list vars");
        let corr = app
            .curves
            .last()
            .expect("curve")
            .constant_value()
            .expect("constant");
        assert!(
            (corr - 1.0).abs() < 1e-9,
            "perfect linear correlation: {corr}"
        );
        // Redefining a list variable live-updates every curve using it.
        app.add_expression("L = [10, 20, 30]").expect("redefine");
        assert_eq!(
            app.curves[0].constant_value(),
            Some(20.0),
            "mean(L) live-updated"
        );
        // Scalars and multi-letter unknowns still fail to parse.
        assert!(app.add_expression("mean(5)").is_err(), "scalar rejected");
        assert!(
            app.add_expression("Foo").is_err(),
            "multi-letter unknown rejected"
        );
    }

    #[test]
    fn session_roundtrip_with_definitions() {
        let dir = std::env::temp_dir().join(format!("graphrat-defs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.txt");
        let mut app = App::empty();
        app.add_expression("a = 3").unwrap();
        app.add_expression("b = 1 [0, 4, 0.5]").unwrap();
        app.add_expression("g(x) = x^2").unwrap();
        app.add_expression("y = a*g(x)").unwrap();
        save_session(&app, &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("graphrat-session 4"));
        // v4 persists the axis scale and the angle mode.
        assert!(text.contains("angle radians"));
        assert!(text
            .lines()
            .any(|l| l.starts_with("viewport ") && l.ends_with(" lin")));
        assert!(text.contains("def v a 3"));
        assert!(text.contains("def f g x x^2"));
        assert!(text.contains("pbound b 0 4 0.5"));
        let mut app2 = App::empty();
        load_session(&mut app2, &path).unwrap();
        assert_eq!(app2.user_vars.get("a").map(String::as_str), Some("3"));
        assert_eq!(app2.user_funcs.get("g").unwrap().0, "x");
        assert_eq!(app2.curves.len(), 1);
        assert_eq!(app2.curves[0].input, "y = a*g(x)");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sidebar_shows_definition_rows() {
        let mut app = App::empty();
        app.add_expression("a = 3").unwrap();
        app.add_expression("g(x) = x^2").unwrap();
        app.add_expression("y = a*g(x)").unwrap();
        let buf = render_to_buffer(&mut app, 100, 30);
        let text: String = buf.content().iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("a = 3"), "sidebar missing var def row");
        assert!(text.contains("g(x) = x^2"), "sidebar missing func def row");
        // The curve re-resolved through the definitions: 3·x², not a·g(x).
        // pretty typesets 3·x² with the middle-dot product and superscript.
        assert!(text.contains("3·x²"), "sidebar missing resolved curve");
    }

    #[test]
    fn session_v1_loads_and_def_shaped_curves_rejected() {
        let dir = std::env::temp_dir().join(format!("graphrat-v1-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A hand-written v1 file (no def lines) must still load.
        let path = dir.join("v1.txt");
        std::fs::write(
            &path,
            "graphrat-session 1\nviewport -10 10 -10 10\npalette 0\nequal_aspect 0\ncurve 1 0 y = x^2\nselected 0\n",
        )
        .unwrap();
        let mut app = App::empty();
        load_session(&mut app, &path).unwrap();
        assert_eq!(app.curves.len(), 1);
        assert!(app.user_vars.is_empty());
        // Definition-shaped curve input is rejected.
        let path2 = dir.join("bad.txt");
        std::fs::write(&path2, "graphrat-session 1\ncurve 1 0 a = 3\n").unwrap();
        let mut app2 = App::empty();
        assert!(load_session(&mut app2, &path2).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn defined_variables_multiply_with_x() {
        let mut app = App::empty();
        app.add_expression("g=9.8").expect("definition");
        // `y=gx` is g*x (Desmos-style juxtaposition), and so is `g(x)`
        // when `g` is a number rather than a function.
        for input in ["y=gx", "y=g(x)", "y=g*x"] {
            app.add_expression(input).expect(input);
            let last = app.curves.last().unwrap();
            match &last.kind {
                parser::Parsed::Explicit(e) => {
                    let v = parser::eval(e, 1.0);
                    assert!((v - 9.8).abs() < 1e-12, "{input} gave {v}");
                }
                other => panic!("{input} did not parse explicit: {other:?}"),
            }
        }
        // Function notation still wins when the name is a function.
        app.add_expression("f(x)=x^2").expect("function definition");
        app.add_expression("y=f(3)").expect("f(3)");
        let last = app.curves.last().unwrap();
        match &last.kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 0.0) - 9.0).abs() < 1e-12);
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
    }

    #[test]
    fn single_letter_calls_are_slider_products() {
        let mut app = App::empty();
        // `a` is not defined yet: a(x+1) is the slider product a*(x+1)
        // (a defaults to 1.0), not an undefined-function Call.
        app.add_expression("y=a(x+1)").expect("slider product");
        match &app.curves[0].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 2.0) - 3.0).abs() < 1e-12);
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
        // A later function definition wins over the product reading:
        // a(x)=x^2 makes the first curve (x+1)^2, which is 9 at x=2.
        app.add_expression("a(x)=x^2").expect("function definition");
        match &app.curves[0].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 2.0) - 9.0).abs() < 1e-12);
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
    }

    #[test]
    fn refresh_curves_keeps_slider_values() {
        let mut app = App::empty();
        app.params.insert("a".to_string(), 2.0);
        app.add_expression("y = a*x").unwrap();
        // Adding a definition triggers refresh_curves; a curve using both a
        // slider and a user definition must keep both: a = 2, c = 3 → 2x + 3.
        app.add_expression("c = 3").unwrap();
        app.replace_expression(0, "y = a*x + c").unwrap();
        assert_eq!(app.curves[0].params, vec!["a".to_string()]);
        match &app.curves[0].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 3.0) - 9.0).abs() < 1e-9, "2*3 + 3 = 9");
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
        // A further definition change re-resolves without losing the slider
        // value: c = 4 → 2*3 + 4 = 10.
        app.add_expression("c = 4").unwrap();
        match &app.curves[0].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 3.0) - 10.0).abs() < 1e-9, "2*3 + 4 = 10");
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
    }

    #[test]
    fn replace_expression_resolves_definitions() {
        let mut app = App::empty();
        app.add_expression("a = 3").unwrap();
        app.add_expression("g(x) = x^2").unwrap();
        app.add_expression("y = x").unwrap();
        // Same pipeline as add_expression: definitions resolve at replace time.
        app.replace_expression(0, "y = a*g(2)").unwrap();
        match &app.curves[0].kind {
            parser::Parsed::Explicit(e) => {
                assert!((parser::eval(e, 0.0) - 12.0).abs() < 1e-9, "3 * 2^2 = 12");
            }
            other => panic!("expected explicit curve, got {other:?}"),
        }
    }

    #[test]
    fn export_png_splits_asymptote_runs() {
        let dir = std::env::temp_dir().join(format!("graphrat-png-asm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("inv.png");
        let mut app = App::empty();
        app.add_expression("y = 1/x").expect("add");
        // Shift the view by 0.001 so no sample lands exactly on x = 0: the
        // pole falls between samples, and only run-splitting (matching
        // export_svg) keeps the two branches from connecting vertically.
        app.viewport.x_max = 10.001;
        app.last_area = Rect::new(0, 0, 120, 36);
        let (w, h) = export_png(&app, &path).expect("png export");
        let img = image::open(&path).expect("decode png").to_rgb8();
        let curve_rgb = Rgb(color_hex(app.curves[0].color).into());
        // Sanity: the curve is rasterized somewhere.
        let mut drawn = 0usize;
        for y in 0..h {
            for x in 0..w {
                if *img.get_pixel(x, y) == curve_rgb {
                    drawn += 1;
                }
            }
        }
        assert!(drawn > 100, "curve rasterized ({drawn} px)");
        // Bands above/below the center, away from the analysis-marker diamond
        // at the pole (markers span ~±5 px): the real 1/x is off-screen near
        // the center column (|y| > 10 for |x| < 0.1), so any curve-colored
        // pixel here would be the forbidden vertical connector across the pole.
        let cx =
            ((0.0 - app.viewport.x_min) / app.viewport.x_span() * (w as f64 - 1.0)).round() as i64;
        let cy = (app.viewport.y_max / app.viewport.y_span() * (h as f64 - 1.0)).round() as i64;
        let mut connector = 0;
        for dy in (-20..=-11).chain(11..=20) {
            for dx in -3..=3i64 {
                if *img.get_pixel((cx + dx) as u32, (cy + dy) as u32) == curve_rgb {
                    connector += 1;
                }
            }
        }
        assert_eq!(connector, 0, "no vertical connector across the 1/x pole");
        std::fs::remove_dir_all(&dir).ok();
    }

    // -- Axis scales (Shift+L): Linear / SemiLogY / LogLog -----------------

    /// Count plot-area cells painted with `color` (curve strokes).
    fn count_color_cells(buf: &Buffer, width: u16, height: u16, color: Color) -> usize {
        let layout = compute_layout(Rect::new(0, 0, width, height));
        let inner = layout.plot_inner;
        (inner.y..inner.y + inner.height)
            .flat_map(|y| (inner.x..inner.x + inner.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                buf.content()[usize::from(y) * usize::from(width) + usize::from(x)].fg == color
            })
            .count()
    }

    #[test]
    fn axis_scale_cycle_restores_linear_viewport() {
        let mut app = App::default();
        let original = app.viewport.clone();
        assert_eq!(app.viewport.scale, AxisScale::Linear);
        assert!(app.pre_log_viewport.is_none());
        // Shift+L: Linear -> SemiLogY -> LogLog -> Linear.
        for expected in [AxisScale::SemiLogY, AxisScale::LogLog, AxisScale::Linear] {
            app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT));
            assert_eq!(app.viewport.scale, expected);
        }
        // Back to linear: the original viewport is restored and the saved
        // copy consumed.
        assert_eq!(app.viewport, original);
        assert!(app.pre_log_viewport.is_none());
    }

    #[test]
    fn semi_log_y_maps_decade_to_center_row() {
        // y in [1, 100] means exponents [0, 2]; y = 10 is exponent 1, the
        // exact vertical center.
        let vp = Viewport {
            x_min: -10.0,
            x_max: 10.0,
            y_min: 0.0,
            y_max: 2.0,
            scale: AxisScale::SemiLogY,
        };
        assert!(vp.log_y());
        assert!(!vp.log_x());
        assert!((vp.world_to_plot_y(10.0) - 1.0).abs() < 1e-12);
        assert!((vp.plot_to_world_y(1.0) - 10.0).abs() < 1e-9);
        assert!(vp.world_to_plot_y(-1.0).is_nan(), "non-positive clips away");
        let area = Rect::new(0, 0, 40, 20);
        assert_eq!(vp.world_to_cell_y(area, 10.0), area.height / 2);
        // Left-edge convention boundaries: the top decade (100) sits at
        // row 0, the bottom (1) at the last row (clamped).
        assert_eq!(vp.world_to_cell_y(area, 100.0), 0);
        assert_eq!(vp.world_to_cell_y(area, 1.0), area.height - 1);
    }

    #[test]
    fn log_axes_render_curves_without_panicking() {
        // SemiLogY: e^x sweeps through the log-y band [0.01, 100].
        let mut app = App::default();
        app.curves.clear();
        app.add_expression("e^x").expect("valid");
        app.cycle_axis_scale();
        assert_eq!(app.viewport.scale, AxisScale::SemiLogY);
        let curve_color = app.curves[0].color;
        let buf = render_to_buffer(&mut app, 100, 24);
        assert!(
            count_color_cells(&buf, 100, 24, curve_color) > 0,
            "e^x paints cells in semi-log y"
        );
        // LogLog: x^2 over x, y in [0.01, 100] (exponents [-2, 2]).
        let mut app = App::default();
        app.curves.clear();
        app.add_expression("x^2").expect("valid");
        app.cycle_axis_scale();
        app.cycle_axis_scale();
        assert_eq!(app.viewport.scale, AxisScale::LogLog);
        assert_eq!(app.viewport.x_min, -2.0);
        assert_eq!(app.viewport.y_min, -2.0);
        let curve_color = app.curves[0].color;
        let buf = render_to_buffer(&mut app, 100, 24);
        assert!(
            count_color_cells(&buf, 100, 24, curve_color) > 0,
            "x^2 paints cells in log-log"
        );
    }

    #[test]
    fn fast_eval_flag_reset_after_render() {
        // Part 16: rendering with an active drag enables fast evaluation
        // inside plot_curves; after render() returns the thread-local flag
        // must be back to false (no stale `true` leaking into later frames).
        let mut app = App::empty();
        app.add_expression("int(sin(t), t, 0, x)").expect("valid");
        app.drag = Some(Drag {
            last_col: 10,
            last_row: 5,
            moved: false,
        });
        assert!(!parser::fast_eval());
        let buf = render_to_buffer(&mut app, 100, 24);
        assert!(!parser::fast_eval(), "fast-eval flag cleared after render");
        // The drag frame still painted the integral curve (1-cos x).
        assert!(
            count_color_cells(&buf, 100, 24, app.curves[0].color) > 0,
            "drag frame paints the integral curve"
        );
        // And a normal (non-drag) frame also leaves the flag clear.
        app.drag = None;
        let _buf = render_to_buffer(&mut app, 100, 24);
        assert!(!parser::fast_eval());
    }

    /// Concatenated cell symbols of one buffer row, starting at column `x0`.
    fn row_text(buf: &Buffer, y: u16, x0: u16, width: u16) -> String {
        (0..width)
            .map(|i| {
                buf.cell((x0 + i, y))
                    .map(|c| c.symbol().to_string())
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn grid_crossings_upgrade_to_plus_junction() {
        // Part A: horizontal grid lines must not punch gaps through vertical
        // lines — crossings become '┼', and axis colour wins when either
        // side is an axis.
        let mut app = App::empty();
        let buf = render_to_buffer(&mut app, 100, 30);
        let inner = app.layout().plot_inner;
        let vp = &app.viewport;
        let col = inner.x + vp.world_to_cell_x(inner, 0.0);
        let row = inner.y + vp.world_to_cell_y(inner, 0.0);
        let cell = buf.cell((col, row)).expect("origin cell inside plot");
        assert_eq!(cell.symbol(), "┼", "origin crossing upgrades ─ to ┼");
        assert_eq!(cell.fg, AXIS_COLOR, "axis-on-both-sides crossing");
        // Vertical grid lines survive intact away from crossings (grid
        // step is 2 for a span-20 viewport, so x=6 is a grid line).
        let gx_col = inner.x + vp.world_to_cell_x(inner, 6.0);
        let mid = buf
            .cell((gx_col, inner.y + vp.world_to_cell_y(inner, 7.0)))
            .expect("cell on x=6 grid line");
        assert_eq!(mid.symbol(), "│", "vertical grid line unbroken");
    }

    #[test]
    fn top_row_point_label_moves_below_dot() {
        // Part A: a point at y_max lands on the top plot row; its label
        // must render on row 1 (below the dot) instead of overlapping it.
        let mut app = App::empty();
        app.add_expression("(0, 10)").expect("point parses");
        let buf = render_to_buffer(&mut app, 100, 30);
        let inner = app.layout().plot_inner;
        let vp = &app.viewport;
        let col = inner.x + vp.world_to_cell_x(inner, 0.0);
        let top_row = inner.y + vp.world_to_cell_y(inner, 10.0);
        assert_eq!(top_row, inner.y, "test sanity: y_max maps to row 0");
        let row0 = row_text(&buf, inner.y, inner.x, inner.width);
        let row1 = row_text(&buf, inner.y + 1, inner.x, inner.width);
        assert!(
            !row0.contains("(0, 10)"),
            "no label overlapping the top row: {row0}"
        );
        assert!(
            row1.contains("(0, 10)"),
            "label moved to row 1 below the dot: {row1}"
        );
        // The dot glyph itself stays on the top row.
        let dot = buf
            .cell((col, inner.y))
            .map(|c| c.symbol().to_string())
            .unwrap_or_default();
        assert_ne!(dot, "(0, 10)".to_string(), "dot cell is not label text");
    }

    #[test]
    fn help_modal_scrolls_on_short_terminal() {
        // Part B: on an 80×20 terminal the 63-line help body overflows;
        // Down scrolls it so the tail ("Session", line 54 of 63) becomes
        // visible.
        let mut app = App::empty();
        app.handle_key(key(KeyCode::Char('h')));
        assert!(app.help_visible);
        // Before scrolling, the Session section is clipped.
        let buf0 = render_to_buffer(&mut app, 80, 20);
        let clipped = (0..20).any(|y| row_text(&buf0, y, 0, 80).contains("Session"));
        assert!(!clipped, "Session must be clipped without scrolling");
        for _ in 0..40 {
            app.handle_key(key(KeyCode::Down));
        }
        assert_eq!(app.help_scroll, 40);
        let buf = render_to_buffer(&mut app, 80, 20);
        let found = (0..20).any(|y| row_text(&buf, y, 0, 80).contains("Session"));
        assert!(found, "Session section visible after scrolling down");
        // Up scrolls back, and toggling help closes resets the offset.
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.help_scroll, 39);
        app.handle_key(key(KeyCode::Char('h')));
        assert!(!app.help_visible);
        assert_eq!(app.help_scroll, 0);
    }

    /// With no curves but active definitions, the sidebar title says
    /// "Definitions · N" instead of the odd "Expressions · 0".
    #[test]
    fn sidebar_title_switches_to_definitions() {
        let mut app = App::empty();
        app.add_expression("a = 3").expect("var def");
        app.add_expression("g(x) = x^2").expect("func def");
        assert!(app.curves.is_empty(), "definitions are not curves");
        let buf = render_to_buffer(&mut app, 100, 30);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("Definitions · 2"), "title counts definitions");
        assert!(!text.contains("Expressions · 0"), "odd zero title is gone");
        app.add_expression("x").expect("curve");
        let buf = render_to_buffer(&mut app, 100, 30);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(
            text.contains("Expressions · 1"),
            "title returns with curves"
        );
    }

    #[test]
    fn header_shows_mode_badges() {
        // Part B: REC and 1:1 badges live on the header's left chunk, so
        // the viewport extents on the right never push them off-screen.
        let mut app = App::default();
        app.handle_key(key(KeyCode::Char('r'))); // start macro recording
        app.handle_key(key(KeyCode::Char('='))); // equal aspect on
        assert!(app.macro_recording);
        assert!(app.equal_aspect);
        let buf = render_to_buffer(&mut app, 100, 24);
        let header = row_text(&buf, 0, 0, 100);
        assert!(header.contains("REC"), "header shows REC: {header}");
        assert!(header.contains("1:1"), "header shows 1:1: {header}");
    }

    #[test]
    fn sidebar_shows_inline_slider_bars() {
        // Part C: a curve with a slider parameter gets a compact track
        // line in the sidebar: " a=1 ────●────".
        let mut app = App::empty();
        app.add_expression("a*x").expect("parametric expr");
        let buf = render_to_buffer(&mut app, 100, 24);
        let text: String = (0..24).map(|y| row_text(&buf, y, 0, 100) + "\n").collect();
        assert!(text.contains("a=1"), "slider value shown:\n{text}");
        assert!(text.contains('─'), "slider track drawn:\n{text}");
        assert!(text.contains('●'), "slider thumb drawn:\n{text}");
    }

    #[test]
    fn sidebar_scroll_indicators() {
        // Part C: 25 curves overflow a 100×16 sidebar — ▼ marks rows below;
        // after tabbing to the bottom curve the window slides down and ▲
        // marks rows above.
        let mut app = App::empty();
        for i in 0..25 {
            app.add_expression(&format!("x+{i}")).expect("expr");
        }
        let buf = render_to_buffer(&mut app, 100, 16);
        let text: String = (0..16).map(|y| row_text(&buf, y, 0, 100) + "\n").collect();
        assert!(text.contains('▼'), "▼ when list overflows below:\n{text}");
        assert!(!text.contains('▲'), "no ▲ at the top of the list:\n{text}");
        for _ in 0..24 {
            app.handle_key(key(KeyCode::Tab));
        }
        let buf = render_to_buffer(&mut app, 100, 16);
        let text: String = (0..16).map(|y| row_text(&buf, y, 0, 100) + "\n").collect();
        assert!(text.contains('▲'), "▲ when rows hide above:\n{text}");
    }

    #[test]
    fn sidebar_collapses_with_b() {
        // Part D: `b` collapses the sidebar — the plot takes the full body
        // width and everything still renders; Ctrl+B restores it.
        let mut app = App::default();
        let _buf = render_to_buffer(&mut app, 100, 24);
        assert!(app.sidebar_visible);
        app.handle_key(key(KeyCode::Char('b')));
        assert!(!app.sidebar_visible);
        let lay = app.layout();
        assert_eq!(lay.sidebar.width, 0, "sidebar collapses to zero width");
        assert_eq!(lay.plot.width, 100, "plot spans the full body");
        // Renders without panicking while collapsed.
        let _buf = render_to_buffer(&mut app, 100, 24);
        // Ctrl+B toggles it back.
        app.handle_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert!(app.sidebar_visible);
        assert!(app.layout().sidebar.width > 0);
    }

    #[test]
    fn divider_highlights_while_dragging() {
        // Part D: the divider column lights up in the accent color while
        // it is being dragged.
        let mut app = App::default();
        let _buf = render_to_buffer(&mut app, 100, 24);
        app.divider_drag = true;
        let buf = render_to_buffer(&mut app, 100, 24);
        let layout = app.layout();
        let col = layout.sidebar.x + layout.sidebar.width - 1;
        let mut found = false;
        for row in layout.sidebar.y + 1..layout.sidebar.y + layout.sidebar.height - 1 {
            if let Some(cell) = buf.cell((col, row)) {
                if cell.symbol() == "┃" && cell.fg == ACCENT_COLOR {
                    found = true;
                    break;
                }
            }
        }
        assert!(found, "divider column highlighted during drag");
    }

    #[test]
    fn parse_error_highlights_offending_char() {
        // Part E: "x @ 2" fails at byte 2 — the status bar highlights the
        // '@' cell in the error color; Backspace clears the highlight.
        let mut app = App::empty();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "x @ 2".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.last_error_pos, Some(2));
        assert!(app.last_error.is_some());
        let buf = render_to_buffer(&mut app, 80, 24);
        let status_y = 23;
        let mut found = false;
        for x in 0..80 {
            if let Some(cell) = buf.cell((x, status_y)) {
                if cell.symbol() == "@" && cell.fg == ERROR_COLOR {
                    found = true;
                    break;
                }
            }
        }
        assert!(found, "'@' highlighted in the error color");
        // Any buffer edit clears the error and its highlight position.
        app.handle_key(key(KeyCode::Backspace));
        assert!(app.last_error_pos.is_none());
        assert!(app.last_error.is_none());
    }

    #[test]
    fn end_of_input_error_reds_caret() {
        // Part E: "2+" fails at end of input — there is no offending
        // character to highlight, so the caret itself renders red.
        let mut app = App::empty();
        app.handle_key(key(KeyCode::Char('i')));
        for c in "2+".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.last_error_pos, Some(2));
        let buf = render_to_buffer(&mut app, 80, 24);
        let status_y = 23;
        let mut found = false;
        for x in 0..80 {
            if let Some(cell) = buf.cell((x, status_y)) {
                if cell.symbol() == "▏" && cell.fg == ERROR_COLOR {
                    found = true;
                    break;
                }
            }
        }
        assert!(found, "caret rendered in the error color");
    }

    // ---------------------------------------------------------------------
    // Part 7: CSV data import + table-step reset
    // ---------------------------------------------------------------------

    /// Unique temp path per test so parallel runs never collide.
    fn write_csv(tag: &str, content: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("graphrat_csv_{tag}_{}.csv", std::process::id()));
        std::fs::write(&path, content).expect("write csv");
        path
    }

    #[test]
    fn csv_load_parses_header_comments_and_skips_blanks() {
        let path = write_csv(
            "basic",
            "# sample data\n\nx,y\n1,2\n3,4\n# trailing comment\n\n5.5,-6\n",
        );
        let pts = load_csv_points(&path).expect("parse");
        assert_eq!(pts, vec![(1.0, 2.0), (3.0, 4.0), (5.5, -6.0)]);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn csv_load_without_header_works() {
        let path = write_csv("noheader", "0,0\n1,1\n");
        let pts = load_csv_points(&path).expect("parse");
        assert_eq!(pts, vec![(0.0, 0.0), (1.0, 1.0)]);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn csv_load_errors_on_malformed_and_empty() {
        // Malformed data row: 1-based line number in the error.
        let path = write_csv("bad", "x,y\n1,2\noops,3\n");
        let err = load_csv_points(&path).unwrap_err();
        assert!(err.contains(":3:"), "{err}");
        std::fs::remove_file(&path).ok();

        // Non-finite value in a data row.
        let path = write_csv("nan", "x,y\n1,2\nnan,3\n");
        assert!(load_csv_points(&path).is_err());
        std::fs::remove_file(&path).ok();

        // Only comments/blank lines: no points.
        let path = write_csv("empty", "# nothing here\n\n");
        let err = load_csv_points(&path).unwrap_err();
        assert!(err.contains("no points"), "{err}");
        std::fs::remove_file(&path).ok();

        // Missing file errors cleanly.
        let missing =
            std::env::temp_dir().join(format!("graphrat_csv_missing_{}.csv", std::process::id()));
        assert!(load_csv_points(&missing).is_err());
    }

    #[test]
    fn csv_add_file_imports_pointlist_fits_and_exports() {
        let path = write_csv("import", "x,y\n1,2\n2,4\n3,6\n4,8\n");
        let mut app = App::empty();
        let n = app.add_csv_file(&path).expect("import");
        assert_eq!(n, 4);
        // The import is a PointList curve.
        let last = app.curves.last().expect("curve");
        match &last.kind {
            parser::Parsed::PointList(pts) => assert_eq!(pts.len(), 4),
            other => panic!("expected PointList, got {other:?}"),
        }
        // The regression dataset sees the imported points.
        let data = latest_regression_data(&app).expect("data");
        assert_eq!(data, vec![(1.0, 2.0), (2.0, 4.0), (3.0, 6.0), (4.0, 8.0)]);
        // Regression fits against the imported points (y = 2x exactly).
        app.add_expression("y~mx+b").expect("regression");
        update_regression_caches(&mut app);
        let fitted = app
            .curves
            .iter()
            .rev()
            .find_map(|c| c.fit_cache.as_ref())
            .expect("regression fit ran on imported data");
        let m = fitted
            .1
            .params
            .iter()
            .find(|(k, _)| k == "m")
            .map(|(_, v)| *v);
        let b = fitted
            .1
            .params
            .iter()
            .find(|(k, _)| k == "b")
            .map(|(_, v)| *v);
        assert!((m.unwrap() - 2.0).abs() < 1e-6, "m = {m:?}");
        assert!(b.unwrap().abs() < 1e-6, "b = {b:?}");
        // Fit-to-data frames the imported points.
        app.zoom_to_fit();
        assert!(app.viewport.x_min < 1.0 && app.viewport.x_max > 4.0);
        // Export path sees the imported data.
        let out =
            std::env::temp_dir().join(format!("graphrat_csv_export_{}.csv", std::process::id()));
        let rows = export_csv(&app, &out).expect("export");
        assert_eq!(rows, 4);
        let text = std::fs::read_to_string(&out).expect("read export");
        assert!(text.contains("2,4"), "{text}");
        std::fs::remove_file(&out).ok();
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn table_step_reset_zero_key() {
        let mut app = App::empty();
        app.table_visible = true;
        app.adjust_table_step(true); // sets Some(step) + status note
        assert!(app.table_step.is_some());
        app.handle_key(key(KeyCode::Char('0')));
        assert_eq!(app.table_step, None);
        assert_eq!(app.status_note.as_deref(), Some("table step: auto"));
        // Without the table open, 0 is inert.
        app.table_visible = false;
        app.adjust_table_step(true);
        app.handle_key(key(KeyCode::Char('0')));
        assert!(app.table_step.is_some());
    }

    #[test]
    fn surface_shading_gradients_along_strokes() {
        // Part 2: per-cell ramp interpolation — a steep surface paints a
        // smooth gradient, so the wireframe glyphs span several distinct
        // ramp colors instead of one flat segment-average shade.
        let mut app = App::default();
        app.delete_last();
        app.add_expression("z = 8 * x").expect("add surface");
        let buf = render_to_buffer(&mut app, 80, 24);
        let mut colors: Vec<Color> = Vec::new();
        for c in buf.content() {
            if matches!(c.symbol(), "∙" | "•" | "●")
                && c.fg != Color::Reset
                && !colors.contains(&c.fg)
            {
                colors.push(c.fg);
            }
        }
        assert!(
            colors.len() >= 3,
            "expected a ramp gradient along the strokes, got {} distinct colors",
            colors.len()
        );
    }

    // ---------------------------------------------------------------------
    // Part 3: the `:` command prompt
    // ---------------------------------------------------------------------

    /// Type a `:` command into the app: open the prompt, push every
    /// character, commit with Enter.
    fn run_cmd(app: &mut App, cmd: &str) {
        app.handle_key(key(KeyCode::Char(':')));
        assert!(app.command_mode, "':' should open the command prompt");
        for c in cmd.chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.command_mode, "Enter should close the prompt");
    }

    #[test]
    fn command_prompt_fit_step_and_presets() {
        // :fit frames the data curves (list [1, 3] spans x 1..2, y 1..3).
        let mut app = App::empty();
        app.add_expression("[1, 3]").expect("add list");
        run_cmd(&mut app, "fit");
        assert!(app.viewport.x_min <= 1.0 && app.viewport.x_max >= 2.0);
        assert!(app.viewport.y_min <= 1.0 && app.viewport.y_max >= 3.0);

        // :step 0.5 sets a custom table step; :step auto clears it.
        run_cmd(&mut app, "step 0.5");
        assert_eq!(app.table_step, Some(0.5));
        run_cmd(&mut app, "step auto");
        assert_eq!(app.table_step, None);
        assert_eq!(app.status_note.as_deref(), Some("table step: auto"));

        // :preset trig frames two trig periods; :preset unit the unit box.
        run_cmd(&mut app, "preset trig");
        let pi = std::f64::consts::PI;
        assert!((app.viewport.x_min + 2.0 * pi).abs() < 1e-9);
        assert!((app.viewport.x_max - 2.0 * pi).abs() < 1e-9);
        assert_eq!(app.viewport.y_min, -2.0);
        assert_eq!(app.viewport.y_max, 2.0);
        assert_eq!(app.viewport.scale, AxisScale::Linear);
        run_cmd(&mut app, "preset unit");
        assert_eq!(
            (
                app.viewport.x_min,
                app.viewport.x_max,
                app.viewport.y_min,
                app.viewport.y_max
            ),
            (-2.0, 2.0, -2.0, 2.0)
        );
    }

    #[test]
    fn command_prompt_set_params() {
        let mut app = App::empty();
        app.add_expression("a*x^2").expect("add");
        run_cmd(&mut app, "set a 2.5");
        assert_eq!(app.params.get("a"), Some(&2.5));
        assert_eq!(app.status_note.as_deref(), Some("a = 2.5"));
        // Greek letters map to their identifier name (α → "alpha").
        run_cmd(&mut app, "set α 1.5");
        assert_eq!(app.params.get("alpha"), Some(&1.5));
        // Invalid names and non-finite values are rejected with usage notes.
        run_cmd(&mut app, "set AB 1");
        assert!(app.status_note.as_deref().unwrap().starts_with("usage:"));
        assert!(!app.params.contains_key("AB"));
        run_cmd(&mut app, "set a nan");
        assert!(app.status_note.as_deref().unwrap().starts_with("usage:"));
        assert_eq!(app.params.get("a"), Some(&2.5));
    }

    #[test]
    fn command_prompt_scale_roundtrip() {
        let mut app = App::empty();
        run_cmd(&mut app, "scale semilog");
        assert_eq!(app.viewport.scale, AxisScale::SemiLogY);
        // The default y span [-10, 10] includes negatives, so the log
        // bounds fall back to exponents [-2, 2].
        assert_eq!((app.viewport.y_min, app.viewport.y_max), (-2.0, 2.0));
        assert!(app.pre_log_viewport.is_some());
        run_cmd(&mut app, "scale linear");
        assert_eq!(app.viewport.scale, AxisScale::Linear);
        // Leaving log restores the viewport stashed on entry.
        assert_eq!((app.viewport.x_min, app.viewport.x_max), (-10.0, 10.0));
        assert!(app.pre_log_viewport.is_none());
    }

    #[test]
    fn command_prompt_clear_pins_undo_redo() {
        let mut app = App::empty();
        app.add_expression("sin(x)").expect("add");
        app.pinned_points.push((0, 1.0, 0.841));
        run_cmd(&mut app, "clear-pins");
        assert!(app.pinned_points.is_empty());
        assert_eq!(app.status_note.as_deref(), Some("1 pin cleared"));
        // :undo reverts the curve addition, :redo restores it.
        run_cmd(&mut app, "undo");
        assert!(app.curves.is_empty());
        assert_eq!(app.status_note.as_deref(), Some("undid"));
        run_cmd(&mut app, "redo");
        assert_eq!(app.curves.len(), 1);
        assert_eq!(app.status_note.as_deref(), Some("redid"));
    }

    #[test]
    fn command_prompt_unknown_and_cancel() {
        let mut app = App::empty();
        // Unknown commands set a status note instead of panicking.
        run_cmd(&mut app, "blah 123");
        assert_eq!(
            app.status_note.as_deref(),
            Some("unknown command: blah 123")
        );
        // Esc cancels the prompt without running anything.
        app.handle_key(key(KeyCode::Char(':')));
        app.handle_key(key(KeyCode::Char('x')));
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.command_mode);
        assert!(app.command_buffer.is_empty());
        // Backspace pops characters from the buffer.
        app.handle_key(key(KeyCode::Char(':')));
        app.handle_key(key(KeyCode::Char('a')));
        app.handle_key(key(KeyCode::Char('b')));
        app.handle_key(key(KeyCode::Backspace));
        assert_eq!(app.command_buffer, "a");
    }

    // ---------------------------------------------------------------------
    // Part 4: key-point readout + definite-integral area shading
    // ---------------------------------------------------------------------

    #[test]
    fn key_points_summary_formats_selection() {
        // x^2 - 1 has roots at ±1 and a minimum at (0, -1).
        let mut app = App::empty();
        app.add_expression("x^2 - 1").expect("add");
        let summary = app.format_key_points_summary().expect("summary");
        assert!(summary.starts_with("roots/ext/int: "), "{summary}");
        assert!(summary.contains("(-1, 0)"), "{summary}");
        assert!(summary.contains("(1, 0)"), "{summary}");
        // No curves → no summary.
        let mut empty = App::empty();
        assert_eq!(empty.format_key_points_summary(), None);
        // The summary only covers the selected curve.
        let mut two = App::empty();
        two.add_expression("x^2 - 1").expect("add");
        two.add_expression("sin(x)").expect("add");
        two.selected = 1;
        let summary = two.format_key_points_summary().expect("summary");
        assert!(!summary.contains("(-1, 0)"), "{summary}");
    }

    #[test]
    fn integral_area_shading_renders_under_integrand() {
        // A definite integral shades the region between y = 0 and the
        // integrand over [a, b] — light '░' in the curve's color.
        let mut app = App::empty();
        app.add_expression("int(x^2, x, 0, 3)")
            .expect("add integral");
        let buf = render_to_buffer(&mut app, 80, 24);
        let shaded = buf.content().iter().filter(|c| c.symbol() == "░").count();
        assert!(shaded > 0, "definite integral should shade its area");
    }

    #[test]
    fn integral_shading_never_blocks_curve_strokes() {
        // Pass-1 layering: shading is background — a point marker inside
        // the shaded region keeps its glyph.
        let mut app = App::empty();
        app.add_expression("int(x^2, x, 0, 3)")
            .expect("add integral");
        app.add_expression("(2, 2)").expect("add point");
        let layout = app.layout();
        let buf = render_to_buffer(&mut app, 80, 24);
        let col = app.viewport.world_to_cell_x(layout.plot_inner, 2.0);
        let row = app.viewport.world_to_cell_y(layout.plot_inner, 2.0);
        let cell = buf
            .cell((layout.plot_inner.x + col, layout.plot_inner.y + row))
            .expect("cell in plot area");
        assert_ne!(cell.symbol(), "░", "marker must not be shaded over");
        // ... and the region around it is still shaded.
        assert!(buf.content().iter().any(|c| c.symbol() == "░"));
    }

    #[test]
    fn help_modal_fits_without_clipping() {
        // Part 6: on a tall terminal the whole help body renders — every
        // section including the Part 3/5 additions — with nothing scrolled
        // out of view.
        let mut app = App::empty();
        app.handle_key(key(KeyCode::Char('h')));
        assert!(app.help_visible);
        let buf = render_to_buffer(&mut app, 80, 70);
        let rows: Vec<String> = (0..70)
            .map(|y| {
                (0..80)
                    .map(|x| {
                        buf.cell((x, y))
                            .map(|c| c.symbol().to_string())
                            .unwrap_or_default()
                    })
                    .collect::<String>()
            })
            .collect();
        let joined = rows.join("\n");
        for needle in [
            "Commands",
            ":preset trig|unit|default",
            ":set a 2.5",
            "0 resets table step",
            "--export-svg",
            "--export-png",
            "--csv",
            "Press h or Esc to close",
        ] {
            assert!(joined.contains(needle), "help modal clipped: {needle}");
        }
    }
}
