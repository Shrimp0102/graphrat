//! Expression parser for graphrat (M1–M3).
//!
//! A Pratt (top-down operator precedence) parser producing an AST, with
//! Desmos-style syntax:
//!
//! - implicit multiplication: `2x`, `3(x+1)`, `(x+1)(x-1)`, `x sin(x)`
//! - right-associative `^` with `2^-1` and `-x^2 == -(x^2)` conventions
//! - standard functions (single-argument): sin cos tan exp ln log sqrt abs
//!   floor ceil asin acos atan
//! - constants `pi` and `e`; the variable `x`
//!
//! Curve forms ([`parse_curve`]): explicit `y = f(x)` (or bare `f(x)`),
//! points `(a, b)` of constants, polar `r = f(theta)`, parametric
//! `(x(t), y(t))`, implicit `F(x, y) = 0` equations (e.g. `x^2+y^2=1`),
//! inequalities (`y > x^2`), and `{...}` restrictions on any form
//! (`x^2 {x >= 0}`, piecewise `x^2 {-1 <= x <= 1}`, holes `{x != 1}`).
//! `theta` is only valid inside polar expressions, `t` only inside
//! parametric components; `y` only inside equations/inequalities.
//!
//! Implicit multiplication binds at the `*` level, so `x^2x` parses as
//! `(x^2)*x` (the `^` grabs `2` first because implicit-mul binds looser).
//!
//! Evaluation walks the AST (`eval`/`eval_var`); NaN/Inf propagate naturally
//! for asymptotes and undefined values — callers break segments on those.

use std::fmt;

/// Parsed expression tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Var(String),
    Neg(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Pow(Box<Expr>, Box<Expr>),
    /// Single-argument function call (arity validated at parse time).
    Call(String, Vec<Expr>),
    /// M6 summation `sum(k=1..n, f(k))`: the body at integer steps of the
    /// index variable from `from` to `to` (inclusive), added up.
    Sum {
        var: String,
        from: Box<Expr>,
        to: Box<Expr>,
        body: Box<Expr>,
    },
    /// M6 definite integral `int(f(x), x, a, b)`: composite Simpson
    /// quadrature of `body` over the integration variable between the
    /// bounds (numeric expressions; they may reference the curve variable,
    /// giving variable-limit integrals for free).
    Integral {
        var: String,
        body: Box<Expr>,
        from: Box<Expr>,
        to: Box<Expr>,
    },
    /// M6 derivative `d/dx f` or postfix `f'`: central differences of
    /// `body` with respect to `var` at its current value.
    ///
    /// `point` carries the evaluation point when the derivative came from
    /// applying a function whose parameter is the differentiation variable
    /// (`g(x) = d/dx(x^2)` applied at `a`): the capture-avoidance rename
    /// would otherwise detach the variable from its value, so the argument
    /// travels with the node. `None` means "look `var` up in the
    /// evaluation environment".
    Deriv {
        var: String,
        body: Box<Expr>,
        point: Option<Box<Expr>>,
    },
    /// Desmos-style product operator: `prod(k=1..n, f(k))`.
    Prod {
        var: String,
        from: Box<Expr>,
        to: Box<Expr>,
        body: Box<Expr>,
    },
    /// Postfix factorial `n!` — integers 0..=170, NaN otherwise.
    Fact(Box<Expr>),
    /// Postfix percent `x%` = x/100 (Desmos-style).
    Percent(Box<Expr>),
    /// Literal list for list functions: `mean([1, 2, 3])`.
    ListLit(Vec<Expr>),
    /// Desmos-style piecewise expression: `{cond1: expr1, cond2: expr2,
    /// default}` (e.g. `{x < 0: -x, x}`). The first branch whose condition
    /// holds wins; a trailing entry without `:` is the fallback/default;
    /// with no matching branch and no default, evaluation is NaN. A
    /// trailing `{...}` WITHOUT a `:` stays a `Constraint` restriction —
    /// only braces containing a top-level `:` parse as piecewise.
    Piecewise {
        branches: Vec<(Constraint, Expr)>,
        default: Option<Box<Expr>>,
    },
}

/// What a top-level expression describes (M3). The curve model keys
/// rendering, tracing, and sampling off this.
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    /// Explicit curve y = f(x), sampled along the visible x range.
    Explicit(Expr),
    /// M6 isometric surface z = f(x, y), drawn as a wireframe mesh
    /// projected over the visible x/y domain.
    Surface(Expr),
    /// Constant point (a, b), rendered as a labeled marker.
    Point(Expr, Expr),
    /// M6 point list `[(1, 2), (3, 4)]`: static scatter points — CSV-style
    /// data import. Every entry is a constant (x, y) pair.
    PointList(Vec<(Expr, Expr)>),
    /// Polar curve r = f(theta), sampled over theta in [-4pi, 4pi].
    Polar(Expr),
    /// Parametric curve (x(t), y(t)), sampled over t in [-4pi, 4pi].
    Parametric(Expr, Expr),
    /// Implicit curve F(x, y) = 0 (e.g. `x^2+y^2=1`), drawn with marching
    /// squares over the visible region.
    Implicit(Expr),
    /// Inequality `lhs <op> rhs`: the region where it holds is shaded and
    /// the boundary `lhs - rhs = 0` is drawn (dashed when `<`/`>`).
    Inequality(Expr, CmpOp, Expr),
    /// M4 data list `[1, 2, 7, 10]`: y values at x = 1..n, plotted as
    /// points and used as regression data.
    List(Vec<f64>),
    /// M4 regression model `y~mx+b`: least-squares fit of the model shape
    /// (in x) to the most recent list; drawn as the fitted curve.
    Regression(Expr),
    /// Any form with a trailing `{...}` restriction, e.g. `x^2 {x >= 0}`
    /// or the piecewise `x^2 {-1 <= x <= 1}`.
    Constrained(Box<Parsed>, Constraint),
    /// Polar/parametric curve with an explicit parameter domain, e.g.
    /// `(cos(t), sin(t)) [0, 2pi]`: samples the parameter over
    /// [min, max] instead of the default [-4pi, 4pi]. Bounds are constant
    /// expressions (`pi`/`e` allowed), evaluated at parse time.
    Domain(Box<Parsed>, f64, f64),
}

/// Comparison operators for inequalities and `{...}` restrictions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Ne,
}

impl CmpOp {
    /// Evaluate `lhs op rhs`. NaN operands make every comparison false (the
    /// `Ne` tolerance is NaN too), so undefined points stay out of shaded
    /// regions and restricted curves.
    pub fn test(self, lhs: f64, rhs: f64) -> bool {
        match self {
            CmpOp::Lt => lhs < rhs,
            CmpOp::Le => lhs <= rhs,
            CmpOp::Gt => lhs > rhs,
            CmpOp::Ge => lhs >= rhs,
            CmpOp::Ne => (lhs - rhs).abs() > 1e-12,
        }
    }
}

/// A `{...}` restriction: one or more comparisons that must all hold at the
/// sample point. Chained forms like `{-1 <= x <= 1}` become two checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    pub checks: Vec<(Expr, CmpOp, Expr)>,
}

impl Constraint {
    /// True when every comparison holds at (x, y).
    pub fn holds(&self, x: f64, y: f64) -> bool {
        self.checks
            .iter()
            .all(|(lhs, op, rhs)| op.test(eval2(lhs, x, y), eval2(rhs, x, y)))
    }
}

/// Hard limits that keep pathological input from overflowing the stack in
/// the recursive parser, evaluator, pretty-printer and drop glue. Stress
/// testing (Dec 2026) measured real crashes at ~3.3k `sin(` nesting levels,
/// ~8.3k paren levels, ~4.2k unary-negation levels, and ~16k-term
/// `x+x+...` chains (pretty-print), ~50k terms (eval), ~200k (drop).
///
/// `MAX_PARSE_DEPTH` is sized for the smallest stack this code can run on:
/// debug-build nesting costs roughly 8-16 KB of stack per level, so 64
/// levels peak around ~1 MB — safe inside libtest's 2 MB thread stack and
/// the 8 MB main thread, in debug and release alike. It is still far above
/// anything a human types (Desmos-style nesting rarely exceeds ~8 levels).
/// `MAX_TOKENS` keeps flat chains well inside the downstream recursion
/// limits. Oversized input gets a clean `ParseError` instead of a
/// SIGSEGV/SIGABRT.
const MAX_PARSE_DEPTH: usize = 64;
const MAX_TOKENS: usize = 8192;
/// Maximum `Expr` tree depth, measured at parse time. `MAX_PARSE_DEPTH`
/// caps *nesting* depth, but flat chains (`1+1+1+...`) build left-leaning
/// trees whose depth grows with the token count — and every recursive walk
/// of the tree (eval, pretty-print, drop) costs stack per level. A
/// 1000-term chain overflowed the ~2 MB libtest thread stack in the
/// pretty-printer despite the expression being under the 8192-token cap.
/// 256 keeps every recursive consumer within half the smallest stack this
/// code runs on.
const MAX_EXPR_DEPTH: usize = 256;

/// Parse failure with a byte position into the input.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub position: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at position {})", self.message, self.position)
    }
}

impl std::error::Error for ParseError {}

/// Single-argument math function pointer.
type MathFn = fn(f64) -> f64;

/// Angle unit for circular trig functions — Desmos' radians/degrees toggle.
///
/// Thread-local on purpose: every thread (the TUI render thread, each test)
/// carries its own mode, defaulting to radians, so tests can flip it without
/// racing each other. Hyperbolic functions are unitless and never convert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AngleMode {
    #[default]
    Radians,
    Degrees,
}

thread_local! {
    static ANGLE_MODE: std::cell::Cell<AngleMode> =
        const { std::cell::Cell::new(AngleMode::Radians) };
    /// Fast-evaluation mode: when set, heavy calculus (numerical integration)
    /// uses a coarse-but-display-accurate path instead of full precision.
    /// The TUI sets this during active drags and slider animations so panning
    /// stays responsive on `int(...)`-heavy plots; mirrors [`ANGLE_MODE`].
    static FAST_EVAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Set this thread's fast-evaluation flag (see [`FAST_EVAL`]).
pub fn set_fast_eval(fast: bool) {
    FAST_EVAL.set(fast);
}

/// This thread's current fast-evaluation flag.
pub fn fast_eval() -> bool {
    FAST_EVAL.get()
}

/// Set this thread's angle mode (affects [`eval`] and friends' circular
/// trig: arguments are read in the mode's unit, inverse-trig results are
/// reported in it).
pub fn set_angle_mode(mode: AngleMode) {
    ANGLE_MODE.set(mode);
}

/// This thread's current angle mode.
pub fn angle_mode() -> AngleMode {
    ANGLE_MODE.get()
}

fn deg2rad(v: f64) -> f64 {
    v * std::f64::consts::PI / 180.0
}

fn rad2deg(v: f64) -> f64 {
    v * 180.0 / std::f64::consts::PI
}

/// Single-argument functions available to expressions. Multi-argument and
/// list functions live in [`NARY`].
const FUNCTIONS: [(&str, MathFn); 32] = [
    ("sin", f64::sin),
    ("cos", f64::cos),
    ("tan", f64::tan),
    ("sec", |v| 1.0 / v.cos()),
    ("csc", |v| 1.0 / v.sin()),
    ("cot", |v| v.cos() / v.sin()),
    ("sinh", f64::sinh),
    ("cosh", f64::cosh),
    ("tanh", f64::tanh),
    ("csch", |v| 1.0 / v.sinh()),
    ("sech", |v| 1.0 / v.cosh()),
    ("coth", |v| v.cosh() / v.sinh()),
    ("asinh", f64::asinh),
    ("acosh", f64::acosh),
    ("atanh", f64::atanh),
    ("exp", f64::exp),
    ("ln", f64::ln),
    ("sqrt", f64::sqrt),
    ("cbrt", f64::cbrt),
    ("abs", f64::abs),
    ("floor", f64::floor),
    ("ceil", f64::ceil),
    ("asin", f64::asin),
    ("acos", f64::acos),
    ("atan", f64::atan),
    ("arcsin", f64::asin),
    ("arccos", f64::acos),
    ("arctan", f64::atan),
    ("arcsec", |v| (1.0 / v).acos()),
    ("arccsc", |v| (1.0 / v).asin()),
    ("arccot", |v| {
        let r = (1.0 / v).atan();
        if v >= 0.0 {
            r
        } else {
            r + std::f64::consts::PI
        }
    }),
    ("sign", |v| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            0.0
        }
    }),
];

/// Functions with two or more (or flexible) argument shapes: (name, min,
/// max) with `max == 0` meaning unbounded. Validation happens in
/// `parse_call`; evaluation in `eval_call`.
const NARY: &[(&str, usize, usize)] = &[
    // Number theory and rounding (Desmos argument order).
    ("log", 1, 2),     // log(x) = log10(x); log(base, x) = log_base(x)
    ("mod", 2, 2),     // floored remainder: mod(-17, 5) == 3
    ("round", 1, 2),   // round(x) / round(x, places)
    ("gcd", 2, 0),     // greatest common divisor of 2+ integers
    ("lcm", 2, 0),     // least common multiple of 2+ integers
    ("nthroot", 2, 2), // nthroot(index, value): nthroot(4, 16) == 2
    ("atan2", 2, 2),   // atan2(y, x): angle of point (x, y), full circle
    ("hypot", 2, 2),   // hypot(a, b): sqrt(a² + b²), overflow-safe
    ("nCr", 2, 2),
    ("nPr", 2, 2),
    ("min", 1, 0), // variadic numbers, or a single list
    ("max", 1, 0),
    // List statistics (argument must be a literal list).
    ("mean", 1, 1),
    ("median", 1, 1),
    ("total", 1, 1),
    ("count", 1, 1),
    ("stdev", 1, 1),    // sample standard deviation (n - 1)
    ("stdevp", 1, 1),   // population standard deviation (n)
    ("var", 1, 1),      // sample variance (n - 1)
    ("mad", 1, 1),      // mean absolute deviation (Desmos description)
    ("quartile", 2, 2), // quartile(list, q), q in [0, 4]
    ("quantile", 2, 2), // quantile(list, q), q in [0, 1]
    ("cov", 2, 2),      // sample covariance
    ("covp", 2, 2),     // population covariance
    ("corr", 2, 2),     // Pearson correlation
    ("spearman", 2, 2), // Spearman rank correlation
];

/// Functions whose arguments may be literal lists (min/max also accept
/// plain variadic numbers).
const LIST_FNS: &[&str] = &[
    "mean", "median", "total", "count", "stdev", "stdevp", "var", "mad", "quartile", "quantile",
    "cov", "covp", "corr", "spearman", "min", "max",
];

/// Greek-letter variable names (slider-eligible, Desmos-style). `pi` and
/// `tau` are constants; `theta`/`phi` stay the polar variable.
pub(crate) const GREEK_VARS: [&str; 19] = [
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "iota", "kappa", "lambda", "mu",
    "nu", "xi", "rho", "sigma", "upsilon", "chi", "psi", "omega",
];

/// Numeric constants built into the evaluator. These are never slider
/// parameters and are never replaced by parameter substitution — even when
/// a stale session or a hand-edited parameter map contains a colliding
/// name (`e` used to become a slider defaulting to 1, so `e^x` plotted
/// the horizontal line `1^x` and `ln(e)` evaluated to 0).
pub(crate) const BUILTIN_CONSTANTS: [&str; 3] = ["e", "pi", "tau"];

/// Trig/hyperbolic names that support the Desmos `sin^-1(x)` inverse syntax.
fn inverse_trig_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "sin" => "asin",
        "cos" => "acos",
        "tan" => "atan",
        "sec" => "arcsec",
        "csc" => "arccsc",
        "cot" => "arccot",
        "sinh" => "asinh",
        "cosh" => "acosh",
        "tanh" => "atanh",
        _ => return None,
    })
}

/// Map a Unicode Greek letter to its identifier name. Σ and Π are the
/// sum/product operator keywords; φ and Φ are theta aliases (Desmos-style
/// alternative). Returns `None` for anything not mapped.
pub(crate) fn greek_ident(s: &str) -> Option<&'static str> {
    Some(match s {
        "α" => "alpha",
        "β" => "beta",
        "γ" => "gamma",
        "δ" => "delta",
        "ε" => "epsilon",
        "ζ" => "zeta",
        "η" => "eta",
        "ι" => "iota",
        "κ" => "kappa",
        "λ" => "lambda",
        "μ" => "mu",
        "ν" => "nu",
        "ξ" => "xi",
        "ρ" => "rho",
        "σ" => "sigma",
        "τ" => "tau",
        "υ" => "upsilon",
        "φ" => "theta",
        "χ" => "chi",
        "ψ" => "psi",
        "ω" => "omega",
        "Α" => "alpha",
        "Β" => "beta",
        "Γ" => "gamma",
        "Δ" => "delta",
        "Ε" => "epsilon",
        "Ζ" => "zeta",
        "Η" => "eta",
        "Ι" => "iota",
        "Κ" => "kappa",
        "Λ" => "lambda",
        "Μ" => "mu",
        "Ν" => "nu",
        "Ξ" => "xi",
        "Ρ" => "rho",
        "Σ" => "sum",
        "Τ" => "tau",
        "Υ" => "upsilon",
        "Φ" => "theta",
        "Χ" => "chi",
        "Ψ" => "psi",
        "Ω" => "omega",
        "Π" => "prod",
        _ => return None,
    })
}

// Binding powers: (left, right). `^` is right-associative (right < left).
fn binding_power(kind: &TokenKind) -> Option<(u8, u8)> {
    match kind {
        TokenKind::Plus | TokenKind::Minus => Some((10, 11)),
        TokenKind::Star | TokenKind::Slash => Some((20, 21)),
        TokenKind::Caret => Some((31, 30)),
        _ => None,
    }
}

/// Minimum precedence for the operand of a unary +/-, chosen between `*`
/// (20) and `^` (31) so that `-x^2 == -(x^2)` while `-2*3 == (-2)*3`.
const UNARY_MIN_PREC: u8 = 26;

#[derive(Debug, Clone, PartialEq)]
enum TokenKind {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
    Comma,
    Eq,
    Lt,
    Gt,
    Le,
    Ge,
    Ne,
    /// `~` — regression model separator (`y~mx+b`, M4).
    Tilde,
    /// `[` / `]` — data-list delimiters (`[1, 2, 7, 10]`, M4).
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    /// `..` — summation bound range (`sum(k=1..n, k)`, M6).
    DotDot,
    /// `'` — postfix derivative (`x^2'`, M6).
    Prime,
    /// `!` — postfix factorial (`5!`), Desmos number theory.
    Bang,
    /// `%` — postfix percent (`50%` = 0.5), Desmos-style.
    Percent,
    /// `|` — absolute-value bars (`|-5|`).
    Pipe,
    /// `:` — piecewise branch separator (`{x < 0: -x, 1}`).
    Colon,
    /// `√` — Desmos radical sign; prefix unary operator.
    Sqrt,
}

impl TokenKind {
    /// The comparison this operator token represents, if any.
    fn as_cmp(&self) -> Option<CmpOp> {
        match self {
            TokenKind::Lt => Some(CmpOp::Lt),
            TokenKind::Le => Some(CmpOp::Le),
            TokenKind::Gt => Some(CmpOp::Gt),
            TokenKind::Ge => Some(CmpOp::Ge),
            TokenKind::Ne => Some(CmpOp::Ne),
            _ => None,
        }
    }

    fn is_cmp(&self) -> bool {
        self.as_cmp().is_some()
    }
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    /// Byte offset of the token start in the input.
    pos: usize,
}

/// Tokenize with byte positions. Whitespace is skipped; unknown characters
/// are errors.
fn tokenize(input: &str) -> Result<Vec<Token>, ParseError> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        // M6 range operator `..` (sum bounds) — checked before numbers so
        // `1..n` tokenizes as 1, .., n.
        if c == '.' && matches!(chars.peek(), Some((_, '.'))) {
            chars.next();
            tokens.push(Token {
                kind: TokenKind::DotDot,
                pos: i,
            });
            continue;
        }
        // Numbers: digits with an optional single dot; a leading dot only
        // starts a number when followed by a digit (".5").
        if c.is_ascii_digit()
            || (c == '.' && matches!(chars.peek(), Some((_, d)) if d.is_ascii_digit()))
        {
            let mut full = String::new();
            full.push(c);
            let mut seen_dot = c == '.';
            while let Some((_, d)) = chars.peek() {
                if d.is_ascii_digit() {
                    full.push(*d);
                    chars.next();
                } else if *d == '.' && !seen_dot {
                    // A dot continues a number only when a digit follows
                    // (1.5) or when it ends the input ("1." == 1.0); `1..n`
                    // must leave the `..` range operator intact.
                    let mut ahead = chars.clone();
                    ahead.next(); // the dot itself
                    match ahead.peek() {
                        Some((_, e)) if e.is_ascii_digit() => {}
                        None => {}
                        _ => break,
                    }
                    full.push('.');
                    seen_dot = true;
                    chars.next();
                } else {
                    break;
                }
            }
            let n: f64 = full.parse().map_err(|_| ParseError {
                message: format!("invalid number '{full}'"),
                position: i,
            })?;
            tokens.push(Token {
                kind: TokenKind::Number(n),
                pos: i,
            });
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut s = String::from(c);
            while let Some((_, d)) = chars.peek() {
                if d.is_alphanumeric() || *d == '_' {
                    s.push(*d);
                    chars.next();
                } else {
                    break;
                }
            }
            // Unicode aliases (paste-friendly — the TUI displays the
            // symbol forms for the words): Greek letters map to their
            // names (Σ/Π are the sum/product keywords, φ/Φ are theta
            // aliases), and the word `phi` means theta.
            let s = match greek_ident(&s) {
                Some(name) => name.to_string(),
                None => match s.as_str() {
                    "π" => "pi".to_string(),
                    "θ" => "theta".to_string(),
                    "phi" => "theta".to_string(),
                    other => other.to_string(),
                },
            };
            tokens.push(Token {
                kind: TokenKind::Ident(s),
                pos: i,
            });
            continue;
        }
        // Comparisons: `<`, `>`, and their `=`-attached forms; `!=`.
        if c == '<' || c == '>' {
            let attached = matches!(chars.peek(), Some((_, '=')));
            if attached {
                chars.next();
            }
            let kind = match (c, attached) {
                ('<', true) => TokenKind::Le,
                ('<', false) => TokenKind::Lt,
                ('>', true) => TokenKind::Ge,
                ('>', false) => TokenKind::Gt,
                _ => unreachable!("handled above"),
            };
            tokens.push(Token { kind, pos: i });
            continue;
        }
        if c == '!' {
            if matches!(chars.peek(), Some((_, '='))) {
                chars.next();
                tokens.push(Token {
                    kind: TokenKind::Ne,
                    pos: i,
                });
            } else {
                // Lone `!` is the postfix factorial (Desmos number theory).
                tokens.push(Token {
                    kind: TokenKind::Bang,
                    pos: i,
                });
            }
            continue;
        }
        let kind = match c {
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '^' => TokenKind::Caret,
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            ',' => TokenKind::Comma,
            '=' => TokenKind::Eq,
            '~' => TokenKind::Tilde,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '\'' => TokenKind::Prime,
            '|' => TokenKind::Pipe,
            '%' => TokenKind::Percent,
            ':' => TokenKind::Colon,
            '√' => TokenKind::Sqrt,
            // Desmos-style paste-friendly operators. The big-operator
            // symbols become their word forms so the existing sum/prod/
            // int grammars handle them.
            '∫' => TokenKind::Ident("int".to_string()),
            '∑' => TokenKind::Ident("sum".to_string()),
            '∏' => TokenKind::Ident("prod".to_string()),
            '·' | '×' => TokenKind::Star,
            '−' => TokenKind::Minus,
            '≤' => TokenKind::Le,
            '≥' => TokenKind::Ge,
            '≠' => TokenKind::Ne,
            _ => {
                return Err(ParseError {
                    message: format!("unexpected character '{c}'"),
                    position: i,
                })
            }
        };
        tokens.push(Token { kind, pos: i });
    }
    Ok(tokens)
}

/// Insert implicit-multiplication `Star` tokens between adjacent value
/// atoms: number/ident/rparen followed by number/ident/lparen — except
/// `Ident (` which is function-call syntax, not multiplication.
fn with_implicit_multiplication(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len() * 2);
    let mut prev_ends_value = false;
    for tok in tokens {
        // Note: Pipe (absolute-value bars) is deliberately excluded —
        // treating it as a value atom would insert a Star before the
        // closing bar of `|-5|`.
        let starts_value = matches!(
            tok.kind,
            TokenKind::Number(_) | TokenKind::Ident(_) | TokenKind::LParen | TokenKind::Sqrt
        );
        let ends_value = matches!(
            tok.kind,
            TokenKind::Number(_)
                | TokenKind::Ident(_)
                | TokenKind::RParen
                | TokenKind::Bang
                | TokenKind::Percent
        );
        if prev_ends_value && starts_value {
            // `ident(` is call syntax unless the identifier is a curve
            // variable or constant (`x(x+1)`, `pi(x)`); those read as
            // multiplication. Single-letter names (`a(x+1)`) and unknown
            // names (`f(x)`) become Call nodes: the editor rewrites
            // single-letter/Greek calls to multiplication when they name a
            // slider, and reports unknown multi-letter names as
            // undefined-function errors.
            let prev_is_mult = match out.last() {
                Some(Token {
                    kind: TokenKind::Ident(name),
                    ..
                }) => matches!(name.as_str(), "x" | "y" | "pi" | "e" | "tau" | "theta"),
                _ => false,
            };
            let prev_is_ident = matches!(out.last().map(|t| &t.kind), Some(TokenKind::Ident(_)));
            let is_call = prev_is_ident && !prev_is_mult && matches!(tok.kind, TokenKind::LParen);
            if !is_call {
                out.push(Token {
                    kind: TokenKind::Star,
                    pos: tok.pos,
                });
            }
        }
        prev_ends_value = ends_value;
        out.push(tok);
    }
    out
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    input_len: usize,
    /// Extra variable names accepted in this context beyond `x`, `pi`, `e`
    /// (`theta` for polar right-hand sides, `t` for parametric components).
    allowed: &'static [&'static str],
    /// Variable a postfix `'` differentiates with respect to: the form's
    /// curve variable (theta for polar, t for parametric, x otherwise).
    prime_var: &'static str,
    /// Current recursion depth, guarded by [`MAX_PARSE_DEPTH`].
    depth: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>, input_len: usize, allowed: &'static [&'static str]) -> Self {
        Self {
            tokens,
            pos: 0,
            input_len,
            allowed,
            // The form's variable: polar parses with ["theta"], parametric
            // with ["t"], everything else with none (x).
            prime_var: allowed.first().copied().unwrap_or("x"),
            depth: 0,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_pos(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.input_len, |t| t.pos)
    }

    /// Index of the `}` matching the `{` just consumed (current `pos` is
    /// one past the `{`), tracking nested parens and braces. `None` when
    /// unclosed.
    fn matching_rbrace(&self) -> Option<usize> {
        let mut depth = 0i32;
        let mut i = self.pos;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::LParen | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBrace => {
                    if depth == 0 {
                        return Some(i);
                    }
                    depth -= 1;
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Recursion-guarded entry point. Every nested sub-expression
    /// (parentheses, function arguments, `sum`/`int` bodies, unary chains)
    /// re-enters through here, so counting depth bounds the parser's stack
    /// use; past [`MAX_PARSE_DEPTH`] the input is rejected with a clean
    /// error instead of overflowing the stack (stress-tested crashes at
    /// ~3.3k `sin(` levels and ~8.3k paren levels).
    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            self.depth -= 1;
            return Err(ParseError {
                message: format!("expression nested too deeply (limit {MAX_PARSE_DEPTH})"),
                position: self.peek_pos(),
            });
        }
        let out = self.parse_expr_inner(min_prec);
        self.depth -= 1;
        out
    }

    fn parse_expr_inner(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_prefix()?;
        while let Some(current) = self.peek().cloned() {
            // M6 postfix prime: `f'` differentiates what is to its left
            // with respect to the form's variable. Chains work: `x''` is
            // the second derivative. Left binding power 25: tighter than
            // `+`/`-`/`*`/`/` (so `x + 2'` is `x + (2')`) but looser than
            // `^` (so `x^2'` differentiates the whole `x^2`, not just the
            // exponent).
            // Desmos postfix operators: `!` factorial and `%` percent bind
            // tighter than `^` (lbp 32 vs 31), so `2^3!` is `2^(3!)`.
            if matches!(current.kind, TokenKind::Bang | TokenKind::Percent) {
                const POSTFIX_LBP: u8 = 32;
                if POSTFIX_LBP < min_prec {
                    break;
                }
                self.pos += 1;
                lhs = if current.kind == TokenKind::Bang {
                    Expr::Fact(Box::new(lhs))
                } else {
                    Expr::Percent(Box::new(lhs))
                };
                continue;
            }
            if current.kind == TokenKind::Prime {
                const PRIME_LBP: u8 = 25;
                if PRIME_LBP < min_prec {
                    break;
                }
                self.pos += 1;
                lhs = Expr::Deriv {
                    var: self.prime_var.to_string(),
                    body: Box::new(lhs),
                    point: None,
                };
                continue;
            }
            let (lbp, rbp) = match binding_power(&current.kind) {
                Some(bp) => bp,
                None => break,
            };
            if lbp < min_prec {
                break;
            }
            let kind = current.kind;
            let op_pos = current.pos;
            self.pos += 1;
            let rhs = self.parse_expr(rbp)?;
            if matches!(lhs, Expr::ListLit(_)) || matches!(rhs, Expr::ListLit(_)) {
                return Err(ParseError {
                    message: "lists can only be used with list functions".into(),
                    position: op_pos,
                });
            }
            lhs = match kind {
                TokenKind::Plus => Expr::Add(Box::new(lhs), Box::new(rhs)),
                TokenKind::Minus => Expr::Sub(Box::new(lhs), Box::new(rhs)),
                TokenKind::Star => Expr::Mul(Box::new(lhs), Box::new(rhs)),
                TokenKind::Slash => Expr::Div(Box::new(lhs), Box::new(rhs)),
                TokenKind::Caret => Expr::Pow(Box::new(lhs), Box::new(rhs)),
                _ => break,
            };
        }
        Ok(lhs)
    }

    fn parse_prefix(&mut self) -> Result<Expr, ParseError> {
        let tok = self
            .peek()
            .ok_or_else(|| ParseError {
                message: "unexpected end of input".into(),
                position: self.peek_pos(),
            })?
            .clone();
        match tok.kind {
            TokenKind::Number(n) => {
                self.pos += 1;
                Ok(Expr::Num(n))
            }
            TokenKind::Ident(name) => {
                self.pos += 1;
                if self.peek().is_some_and(|t| t.kind == TokenKind::LParen) {
                    // M6: sum/int have dedicated grammars; everything else
                    // is a single-argument function call.
                    return match name.as_str() {
                        "sum" => self.parse_sum(),
                        "prod" => self.parse_prod(),
                        "int" => self.parse_int(),
                        _ => self.parse_call(name, tok.pos),
                    };
                }
                // M6 `d/dx expr` derivative prefix: `d` followed by `/` and
                // a variable name. Checked before the parameter branch so
                // `d` is not read as a slider parameter here.
                if name == "d"
                    && self.peek().is_some_and(|t| t.kind == TokenKind::Slash)
                    && matches!(
                        self.tokens.get(self.pos + 1),
                        Some(t) if matches!(t.kind, TokenKind::Ident(_))
                    )
                {
                    self.pos += 1; // '/'
                                   // The tokenizer merges `dx` into one identifier, so the
                                   // denominator token is `d<var>`; strip the leading `d`
                                   // to recover the variable (`dx`->`x`, `dt`->`t`,
                                   // `dtheta`->`theta`).
                    let denom = match &self.tokens[self.pos].kind {
                        TokenKind::Ident(v) => v.clone(),
                        _ => unreachable!("checked above"),
                    };
                    self.pos += 1;
                    let var = match denom.strip_prefix('d') {
                        Some(rest) if !rest.is_empty() => rest.to_string(),
                        _ => denom.clone(),
                    };
                    // Skip an implicit-multiplication `*` the tokenizer
                    // inserts between the derivative variable and the body
                    // (`d/dx x^2` tokenizes as d / dx * x ^ 2).
                    if self.peek().is_some_and(|t| t.kind == TokenKind::Star) {
                        self.pos += 1;
                    }
                    // The body binds tighter than `+`/`-` so `d/dx x + 1`
                    // means (d/dx x) + 1, while `d/dx x^2` is d/dx(x^2).
                    let body = self.parse_expr(11)?;
                    return Ok(Expr::Deriv {
                        var,
                        body: Box::new(body),
                        point: None,
                    });
                }
                // Desmos inverse-trig syntax: `sin^-1(x)` (also `cos^-1`
                // etc.). Checked before the constant/parameter branches.
                if let Some(inv) = inverse_trig_name(&name) {
                    let tk = |o: usize| self.tokens.get(self.pos + o).map(|t| t.kind.clone());
                    // `sin^-1(x)` tokenizes with an implicit-multiplication
                    // Star between the `1` and the `(`, so allow either.
                    let lparen_ahead = tk(3) == Some(TokenKind::LParen)
                        || (tk(3) == Some(TokenKind::Star) && tk(4) == Some(TokenKind::LParen));
                    let is_inv = tk(0) == Some(TokenKind::Caret)
                        && tk(1) == Some(TokenKind::Minus)
                        && matches!(tk(2), Some(TokenKind::Number(n)) if (n - 1.0).abs() < f64::EPSILON)
                        && lparen_ahead;
                    if is_inv {
                        self.pos += 3; // leave pos at the '(' (or its Star)
                        if self.peek().is_some_and(|t| t.kind == TokenKind::Star) {
                            self.pos += 1;
                        }
                        let args = self.parse_call_args(tok.pos)?;
                        return Ok(Expr::Call(inv.to_string(), args));
                    }
                }
                {
                    if name == "x" || name == "pi" || name == "e" || name == "tau" {
                        return Ok(Expr::Var(name));
                    }
                    // M4 parameters: any single lowercase letter is a slider
                    // parameter (Desmos-style), except `y` — that stays
                    // reserved for equation/implicit forms (bare `y` must
                    // keep erroring with the y = f(x) hint). Forms that
                    // don't allow parameters (polar, tuples) reject them in
                    // their own variable checks; multi-letter unknowns still
                    // error below.
                    if name.len() == 1 && name.as_bytes()[0].is_ascii_lowercase() && name != "y" {
                        return Ok(Expr::Var(name));
                    }
                    // Single ASCII uppercase letters are list variables
                    // (`L = [1, 2, 7, 10]`, then `mean(L)`). They are never
                    // slider parameters — those are single lowercase letters.
                    if name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase() {
                        return Ok(Expr::Var(name));
                    }
                    // Desmos-style Greek-letter variables (sliders).
                    if GREEK_VARS.contains(&name.as_str()) {
                        return Ok(Expr::Var(name));
                    }
                    if self.allowed.contains(&name.as_str()) {
                        return Ok(Expr::Var(name));
                    }
                    let mut available = "x, pi, e, tau".to_string();
                    if !self.allowed.is_empty() {
                        available.push_str(", ");
                        available.push_str(&self.allowed.join(", "));
                    }
                    Err(ParseError {
                        message: format!("unknown identifier '{name}' (available: {available})"),
                        position: tok.pos,
                    })
                }
            }
            TokenKind::LParen => {
                self.pos += 1;
                let inner = self.parse_expr(0)?;
                match self.peek().map(|t| t.kind.clone()) {
                    Some(TokenKind::RParen) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err(ParseError {
                        message: "expected ')'".into(),
                        position: self.peek_pos(),
                    }),
                }
            }
            TokenKind::Minus => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.parse_expr(UNARY_MIN_PREC)?)))
            }
            TokenKind::Plus => {
                self.pos += 1;
                // Unary plus is the identity.
                self.parse_expr(UNARY_MIN_PREC)
            }
            TokenKind::Pipe => {
                // Desmos absolute-value bars: |expr| -> abs(expr).
                self.pos += 1;
                let inner = self.parse_expr(0)?;
                self.expect(TokenKind::Pipe, "expected closing '|'")?;
                Ok(Expr::Call("abs".to_string(), vec![inner]))
            }
            TokenKind::Sqrt => {
                // Desmos radical: √9 = 3, √(x+1) = sqrt(x+1). Binding
                // power 32 (tighter than ^) so √x^2 means (√x)^2.
                self.pos += 1;
                let inner = self.parse_expr(32)?;
                Ok(Expr::Call("sqrt".to_string(), vec![inner]))
            }
            TokenKind::LBracket => {
                // Literal list for list functions: [1, 2, 3].
                self.pos += 1;
                let mut elems = Vec::new();
                if !self.peek().is_some_and(|t| t.kind == TokenKind::RBracket) {
                    loop {
                        elems.push(self.parse_expr(0)?);
                        match self.peek().map(|t| t.kind.clone()) {
                            Some(TokenKind::Comma) => {
                                self.pos += 1;
                            }
                            Some(TokenKind::RBracket) => {
                                self.pos += 1;
                                break;
                            }
                            _ => {
                                return Err(ParseError {
                                    message: "expected ',' or ']' in list".into(),
                                    position: self.peek_pos(),
                                })
                            }
                        }
                    }
                }
                Ok(Expr::ListLit(elems))
            }
            TokenKind::LBrace => {
                // Desmos-style piecewise: {cond1: expr1, cond2: expr2,
                // default}. Items are split at top-level commas; an item
                // with a top-level `:` is a branch (condition parsed via
                // `parse_constraint`, value via the normal expression
                // grammar); a trailing item without `:` is the default.
                self.pos += 1; // '{'
                let Some(close) = self.matching_rbrace() else {
                    return Err(ParseError {
                        message: "unclosed '{' in piecewise expression".into(),
                        position: tok.pos,
                    });
                };
                let mut branches: Vec<(Constraint, Expr)> = Vec::new();
                let mut default: Option<Box<Expr>> = None;
                let mut start = self.pos;
                let mut depth = 0i32;
                let mut items: Vec<(usize, usize)> = Vec::new();
                for (j, t) in self.tokens[self.pos..close].iter().enumerate() {
                    match t.kind {
                        TokenKind::LParen | TokenKind::LBrace => depth += 1,
                        TokenKind::RParen | TokenKind::RBrace => depth -= 1,
                        TokenKind::Comma if depth == 0 => {
                            items.push((start, self.pos + j));
                            start = self.pos + j + 1;
                        }
                        _ => {}
                    }
                }
                items.push((start, close));
                for (s, e) in items {
                    if s >= e {
                        continue; // tolerate a trailing comma
                    }
                    let mut id = 0i32;
                    let mut colon = None;
                    for (j, t) in self.tokens[s..e].iter().enumerate() {
                        match t.kind {
                            TokenKind::LParen | TokenKind::LBrace => id += 1,
                            TokenKind::RParen | TokenKind::RBrace => id -= 1,
                            TokenKind::Colon if id == 0 => {
                                colon = Some(s + j);
                                break;
                            }
                            _ => {}
                        }
                    }
                    match colon {
                        Some(c) => {
                            let cond = parse_constraint(&self.tokens[s..c], self.input_len)?;
                            self.pos = c + 1;
                            let val = self.parse_expr(0)?;
                            branches.push((cond, val));
                        }
                        None => {
                            self.pos = s;
                            let val = self.parse_expr(0)?;
                            default = Some(Box::new(val));
                        }
                    }
                }
                if branches.is_empty() && default.is_none() {
                    return Err(ParseError {
                        message: "piecewise expression is empty — e.g. {x < 0: -x, x}".into(),
                        position: tok.pos,
                    });
                }
                self.pos = close + 1; // consume '}'
                Ok(Expr::Piecewise { branches, default })
            }
            _ => Err(ParseError {
                message: format!("unexpected token at position {}", tok.pos),
                position: tok.pos,
            }),
        }
    }

    fn parse_call(&mut self, name: String, call_pos: usize) -> Result<Expr, ParseError> {
        let args = self.parse_call_args(call_pos)?;
        // Arity validation: NARY functions first, then single-arg
        // built-ins. Unknown names pass through — the editor resolves
        // user-defined functions and rewrites slider-name calls.
        if let Some((min, max)) = NARY
            .iter()
            .find(|(n, _, _)| *n == name.as_str())
            .map(|(_, mi, ma)| (*mi, *ma))
        {
            let ok = args.len() >= min && (max == 0 || args.len() <= max);
            if !ok {
                let shape = if max == 0 {
                    format!("{min} or more")
                } else if min == max {
                    format!("exactly {min}")
                } else {
                    format!("{min}..{max}")
                };
                return Err(ParseError {
                    message: format!("function '{name}' takes {shape} arguments"),
                    position: call_pos,
                });
            }
        } else if FUNCTIONS.iter().any(|(n, _)| *n == name.as_str()) && args.len() != 1 {
            return Err(ParseError {
                message: format!("function '{name}' takes exactly 1 argument"),
                position: call_pos,
            });
        }
        // List-literal rules: lists only inside list functions, and the
        // strict list functions require their list argument(s) — a list
        // literal or a variable that may hold one (`mean(L)`).
        if LIST_FNS.contains(&name.as_str()) && name != "min" && name != "max" {
            let pair = matches!(name.as_str(), "cov" | "covp" | "corr" | "spearman");
            if !matches!(args.first(), Some(Expr::ListLit(_) | Expr::Var(_))) {
                return Err(ParseError {
                    message: format!("'{name}' needs a list argument, e.g. {name}([1, 2, 3])"),
                    position: call_pos,
                });
            }
            if pair && !matches!(args.get(1), Some(Expr::ListLit(_) | Expr::Var(_))) {
                return Err(ParseError {
                    message: format!("'{name}' needs two list arguments"),
                    position: call_pos,
                });
            }
        }
        for a in &args {
            if expr_has_list_lit(a) && !LIST_FNS.contains(&name.as_str()) {
                return Err(ParseError {
                    message: format!(
                        "lists are only allowed inside list functions ({})",
                        LIST_FNS.join(", ")
                    ),
                    position: call_pos,
                });
            }
        }
        Ok(Expr::Call(name, args))
    }

    /// Parse `( arg, arg, ... )` — shared by built-in calls, the `sin^-1`
    /// inverse syntax, and user-function calls. Expects `pos` at the `(`.
    fn parse_call_args(&mut self, _call_pos: usize) -> Result<Vec<Expr>, ParseError> {
        self.pos += 1; // '('
        let mut args = Vec::new();
        if self.peek().is_some_and(|t| t.kind == TokenKind::RParen) {
            self.pos += 1;
            return Ok(args); // zero-argument call (e.g. a constant function)
        }
        loop {
            args.push(self.parse_expr(0)?);
            match self.peek().map(|t| t.kind.clone()) {
                Some(TokenKind::Comma) => {
                    self.pos += 1;
                }
                Some(TokenKind::RParen) => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(ParseError {
                        message: "expected ',' or ')' in call".into(),
                        position: self.peek_pos(),
                    })
                }
            }
        }
        Ok(args)
    }

    /// M6: `sum(` var `=` from `..` to `,` body `)`. The index variable is
    /// local to the sum — it never becomes a slider parameter.
    fn parse_sum(&mut self) -> Result<Expr, ParseError> {
        self.pos += 1; // '('
        let var = match self.peek() {
            Some(Token {
                kind: TokenKind::Ident(v),
                ..
            }) if !v.is_empty() => v.clone(),
            _ => {
                return Err(ParseError {
                    message: "sum needs an index variable: sum(k=1..n, f(k))".into(),
                    position: self.peek_pos(),
                })
            }
        };
        self.pos += 1;
        self.expect(TokenKind::Eq, "sum: expected '=' after the index variable")?;
        let from = self.parse_expr(0)?;
        self.expect(TokenKind::DotDot, "sum: expected '..' between the bounds")?;
        let to = self.parse_expr(0)?;
        self.expect(TokenKind::Comma, "sum: expected ',' after the upper bound")?;
        let body = self.parse_expr(0)?;
        self.expect(TokenKind::RParen, "sum: expected ')'")?;
        Ok(Expr::Sum {
            var,
            from: Box::new(from),
            to: Box::new(to),
            body: Box::new(body),
        })
    }

    /// Desmos-style product: `prod(` var `=` from `..` to `,` body `)`.
    /// Same grammar and index locality as [`Parser::parse_sum`].
    fn parse_prod(&mut self) -> Result<Expr, ParseError> {
        self.pos += 1; // '('
        let var = match self.peek() {
            Some(Token {
                kind: TokenKind::Ident(v),
                ..
            }) if !v.is_empty() => v.clone(),
            _ => {
                return Err(ParseError {
                    message: "prod needs an index variable: prod(k=1..n, f(k))".into(),
                    position: self.peek_pos(),
                })
            }
        };
        self.pos += 1;
        self.expect(TokenKind::Eq, "prod: expected '=' after the index variable")?;
        let from = self.parse_expr(0)?;
        self.expect(TokenKind::DotDot, "prod: expected '..' between the bounds")?;
        let to = self.parse_expr(0)?;
        self.expect(TokenKind::Comma, "prod: expected ',' after the upper bound")?;
        let body = self.parse_expr(0)?;
        self.expect(TokenKind::RParen, "prod: expected ')'")?;
        Ok(Expr::Prod {
            var,
            from: Box::new(from),
            to: Box::new(to),
            body: Box::new(body),
        })
    }

    /// M6: `int(` body `,` var `,` from `,` to `)` — Simpson quadrature of
    /// `body` over `var` between the bounds.
    fn parse_int(&mut self) -> Result<Expr, ParseError> {
        self.pos += 1; // '('
        let body = self.parse_expr(0)?;
        self.expect(TokenKind::Comma, "int: expected ',' after the integrand")?;
        let var = match self.peek() {
            Some(Token {
                kind: TokenKind::Ident(v),
                ..
            }) => v.clone(),
            _ => {
                return Err(ParseError {
                    message: "int needs the variable of integration: int(f(x), x, a, b)".into(),
                    position: self.peek_pos(),
                })
            }
        };
        self.pos += 1;
        self.expect(TokenKind::Comma, "int: expected ',' after the variable")?;
        let from = self.parse_expr(0)?;
        self.expect(TokenKind::Comma, "int: expected ',' after the lower bound")?;
        let to = self.parse_expr(0)?;
        self.expect(TokenKind::RParen, "int: expected ')'")?;
        Ok(Expr::Integral {
            var,
            body: Box::new(body),
            from: Box::new(from),
            to: Box::new(to),
        })
    }

    /// Consume the next token if it is `kind`, else fail with `msg`.
    fn expect(&mut self, kind: TokenKind, msg: &str) -> Result<(), ParseError> {
        if self.peek().is_some_and(|t| t.kind == kind) {
            self.pos += 1;
            Ok(())
        } else {
            Err(ParseError {
                message: msg.into(),
                position: self.peek_pos(),
            })
        }
    }
}

/// Parse an expression string into an AST (explicit `y = f(x)` form only;
/// use [`parse_curve`] for the full M2 grammar).
pub fn parse(input: &str) -> Result<Expr, ParseError> {
    parse_with(tokenize(input)?, &[], input.len())
}

/// Parse a full top-level expression and classify it (M3):
///
/// - `y = f(x)` or bare `f(x)` -> [`Parsed::Explicit`]
/// - `r = f(theta)`            -> [`Parsed::Polar`]
/// - `(a, b)` of constants     -> [`Parsed::Point`]
/// - `(x(t), y(t))` in `t`     -> [`Parsed::Parametric`]
/// - any equation with both variables, e.g. `x^2+y^2=1`
///   -> [`Parsed::Implicit`] (F = lhs - rhs = 0)
/// - top-level comparison, e.g. `y > x^2` -> [`Parsed::Inequality`]
/// - any form with a trailing `{...}` restriction, e.g. `x^2 {x >= 0}`
///   or the piecewise `x^2 {-1 <= x <= 1}` -> [`Parsed::Constrained`]
pub fn parse_curve(input: &str) -> Result<Parsed, ParseError> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Err(ParseError {
            message: "empty expression".into(),
            position: 0,
        });
    }
    let (expr_tokens, restriction) = extract_restriction(tokens, input.len())?;
    if expr_tokens.is_empty() {
        return Err(ParseError {
            message: "expression is empty before the restriction '{...}'".into(),
            position: 0,
        });
    }
    // Trailing `[min, max]` parameter domain (polar/parametric only).
    let (body_tokens, domain) = extract_domain(expr_tokens, input.len())?;
    let parsed = parse_form(&body_tokens, input.len())?;
    if restriction.is_some() && matches!(parsed, Parsed::List(_) | Parsed::PointList(_)) {
        return Err(ParseError {
            message: "lists don't take restrictions".into(),
            position: 0,
        });
    }
    if restriction.is_some() && matches!(parsed, Parsed::Surface(_)) {
        return Err(ParseError {
            message: "surfaces don't take restrictions".into(),
            position: 0,
        });
    }
    let parsed = match domain {
        Some((lo, hi)) => {
            if !matches!(parsed, Parsed::Polar(_) | Parsed::Parametric(_, _)) {
                return Err(ParseError {
                    message: "domain bounds [min, max] apply to polar and parametric curves only"
                        .into(),
                    position: 0,
                });
            }
            if lo > hi {
                return Err(ParseError {
                    message: "domain min must be <= max".into(),
                    position: 0,
                });
            }
            Parsed::Domain(Box::new(parsed), lo, hi)
        }
        None => parsed,
    };
    Ok(match restriction {
        Some(c) => Parsed::Constrained(Box::new(parsed), c),
        None => parsed,
    })
}

/// Result of splitting a trailing parameter domain off a token stream.
type DomainSplit = Result<(Vec<Token>, Option<(f64, f64)>), ParseError>;

/// Split a trailing depth-0 `[min, max]` parameter domain off the token
/// stream: the `]` must be the last token and the brackets must hold
/// exactly one top-level comma. Both bounds must be constant expressions
/// (`pi`/`e` allowed); they become the parameter sampling range for polar
/// and parametric curves.
fn extract_domain(tokens: Vec<Token>, input_len: usize) -> DomainSplit {
    if tokens.last().map(|t| &t.kind) != Some(&TokenKind::RBracket) {
        return Ok((tokens, None));
    }
    // Walk backwards to the `[` matching the final `]`.
    let mut depth = 0i32;
    let mut open = None;
    for (i, t) in tokens.iter().enumerate().rev() {
        match t.kind {
            TokenKind::RBracket => depth += 1,
            TokenKind::LBracket => {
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
        return Ok((tokens, None));
    };
    if open == 0 {
        // A leading `[...]` is the list form, not a domain suffix.
        return Ok((tokens, None));
    }
    let inner = &tokens[open + 1..tokens.len() - 1];
    // Split on top-level commas: exactly two bounds.
    let mut parts: Vec<Vec<Token>> = Vec::new();
    let mut cur: Vec<Token> = Vec::new();
    let mut depth = 0i32;
    for t in inner {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Comma if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(t.clone());
    }
    parts.push(cur);
    if parts.len() != 2 {
        return Err(ParseError {
            message: "domain suffix must be [min, max]".into(),
            position: tokens[open].pos,
        });
    }
    let mut bounds = [0.0f64; 2];
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            return Err(ParseError {
                message: "empty domain bound".into(),
                position: tokens[open].pos,
            });
        }
        let expr = parse_with(part.clone(), &[], input_len)?;
        let mut vars = Vec::new();
        collect_vars(&expr, &mut vars);
        let bad: Vec<&str> = vars
            .iter()
            .map(String::as_str)
            .filter(|v| !matches!(*v, "pi" | "e"))
            .collect();
        if !bad.is_empty() {
            return Err(ParseError {
                message: format!("domain bounds must be constants (found {bad:?})"),
                position: tokens[open].pos,
            });
        }
        bounds[i] = eval(&expr, 0.0);
    }
    Ok((tokens[..open].to_vec(), Some((bounds[0], bounds[1]))))
}

/// Split a trailing depth-0 `{...}` restriction off the token stream. The
/// braces must come last; everything inside becomes a [`Constraint`].
fn extract_restriction(
    tokens: Vec<Token>,
    input_len: usize,
) -> Result<(Vec<Token>, Option<Constraint>), ParseError> {
    let mut depth = 0i32;
    let mut open = None;
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            TokenKind::LParen => depth += 1,
            TokenKind::RParen => depth -= 1,
            TokenKind::LBrace if depth == 0 => {
                open = Some(i);
                break;
            }
            _ => {}
        }
    }
    let Some(open) = open else {
        return Ok((tokens, None));
    };
    let mut depth = 0i32;
    let mut close = None;
    for (i, t) in tokens[open..].iter().enumerate() {
        match t.kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return Err(ParseError {
            message: "unclosed '{' in restriction".into(),
            position: tokens[open].pos,
        });
    };
    let inner = tokens[open + 1..close].to_vec();
    // A `{...}` whose interior holds a top-level `:` is a piecewise
    // expression, not a restriction — leave the tokens alone so the
    // expression parser can handle it (e.g. `{x < 0: -x, x}`), anywhere
    // an expression is expected.
    if braces_contain_colon(&inner) {
        return Ok((tokens, None));
    }
    if close + 1 != tokens.len() {
        return Err(ParseError {
            message: "restriction '{...}' must come last".into(),
            position: tokens[close + 1].pos,
        });
    }
    let constraint = parse_constraint(&inner, input_len)?;
    Ok((tokens[..open].to_vec(), Some(constraint)))
}

/// Whether `{...}`-interior tokens contain a `:` at brace/paren depth 0 —
/// i.e. a top-level colon belonging to this brace pair, not a nested one.
fn braces_contain_colon(toks: &[Token]) -> bool {
    let mut depth = 0i32;
    for t in toks {
        match t.kind {
            TokenKind::LParen | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBrace => depth -= 1,
            TokenKind::Colon if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Parse the inside of a `{...}` restriction: one comparison, or a chained
/// pair sharing a middle value (`-1 <= x <= 1` becomes two checks). All
/// curve variables (x, y, theta, t) are accepted; a name that is not a
/// variable of the curve evaluates to NaN, which fails the comparison.
fn parse_constraint(toks: &[Token], input_len: usize) -> Result<Constraint, ParseError> {
    if toks.is_empty() {
        return Err(ParseError {
            message: "restriction is empty — e.g. {x > 0}".into(),
            position: 0,
        });
    }
    let mut checks = Vec::new();
    let mut rest = toks;
    let mut lhs: Option<Expr> = None;
    let mut op: Option<CmpOp> = None;
    while let Some(p) = top_level_pos(rest, TokenKind::is_cmp) {
        let value = parse_with(rest[..p].to_vec(), &["x", "y", "theta", "t"], input_len)?;
        match (lhs.take(), op) {
            (Some(prev_lhs), Some(prev_op)) => {
                // Chained: `value` closes the previous comparison and
                // becomes the left side of the next one.
                checks.push((prev_lhs, prev_op, value.clone()));
                lhs = Some(value);
            }
            _ => lhs = Some(value),
        }
        op = Some(rest[p].kind.as_cmp().expect("is_cmp checked"));
        rest = &rest[p + 1..];
    }
    let (Some(lhs), Some(op)) = (lhs, op) else {
        return Err(ParseError {
            message: "restriction needs a comparison, e.g. {x > 0}".into(),
            position: toks[0].pos,
        });
    };
    let rhs = parse_with(rest.to_vec(), &["x", "y", "theta", "t"], input_len)?;
    checks.push((lhs, op, rhs));
    Ok(Constraint { checks })
}

/// Index of the first token satisfying `pred` outside any parentheses or
/// braces (both group sub-expressions: restrictions and piecewise arms).
fn top_level_pos(toks: &[Token], pred: impl Fn(&TokenKind) -> bool) -> Option<usize> {
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            TokenKind::LParen | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBrace => depth -= 1,
            _ => {
                if depth == 0 && pred(&t.kind) {
                    return Some(i);
                }
            }
        }
    }
    None
}

/// True when the input takes the explicit function declaration form
/// (`y = ...`).
///
/// This distinguishes a horizontal line like `y = 3` — a declared
/// function whose value happens to be constant, and one that should
/// render like any other curve — from a bare constant expression (a
/// number, a definite integral, a sum), which is a *value*: it shows
/// "= value" in the sidebar and draws no curve.
pub fn declares_explicit_form(input: &str) -> bool {
    let Ok(toks) = tokenize(input) else {
        return false;
    };
    // Mirrors parse_form's `y =` branch: first token the identifier `y`,
    // second the equality.
    matches!(
        toks.first(),
        Some(Token {
            kind: TokenKind::Ident(n),
            ..
        }) if n == "y"
    ) && matches!(
        toks.get(1),
        Some(Token {
            kind: TokenKind::Eq,
            ..
        })
    )
}

/// Classify the expression part of a curve (everything before any
/// `{...}` restriction).
fn parse_form(toks: &[Token], input_len: usize) -> Result<Parsed, ParseError> {
    // `lhs = rhs` form: `y = f(x)` (explicit) or `r = f(theta)` (polar).
    if let Some(Token {
        kind: TokenKind::Ident(lhs),
        ..
    }) = toks.first()
    {
        if matches!(
            toks.get(1),
            Some(Token {
                kind: TokenKind::Eq,
                ..
            })
        ) {
            let rhs = &toks[2..];
            match lhs.as_str() {
                "y" => return Ok(Parsed::Explicit(parse_with(rhs.to_vec(), &[], input_len)?)),
                // M6: `z = f(x, y)` — isometric 3D surface. `y` joins the
                // allowed variables here (elsewhere a bare `y` stays
                // reserved); unknown names still error in the expression
                // parser, single letters stay slider parameters.
                "z" => {
                    return Ok(Parsed::Surface(parse_with(
                        rhs.to_vec(),
                        &["y"],
                        input_len,
                    )?));
                }
                "r" => {
                    let expr = parse_with(rhs.to_vec(), &["theta"], input_len)?;
                    let mut vars = Vec::new();
                    collect_vars(&expr, &mut vars);
                    let bad: Vec<&str> = vars
                        .iter()
                        .map(String::as_str)
                        .filter(|v| !matches!(*v, "theta" | "pi" | "e"))
                        .collect();
                    if !bad.is_empty() {
                        return Err(ParseError {
                            message: format!(
                                "polar r = f(theta) takes theta as its variable (found {bad:?})"
                            ),
                            position: toks[0].pos,
                        });
                    }
                    return Ok(Parsed::Polar(expr));
                }
                // Any other `lhs = rhs` (e.g. `x=3`) is an implicit equation
                // and falls through to the equation handling below.
                _ => {}
            }
        }
    }

    // M4 data list: `[1, 2, 7, 10]` — constants only, plotted at x = 1..n
    // and used as regression data. Flat lists; nested brackets are errors.
    if toks[0].kind == TokenKind::LBracket {
        if !matches!(toks.last().map(|t| &t.kind), Some(TokenKind::RBracket)) {
            return Err(ParseError {
                message: "unmatched '[' — lists close with ']'".into(),
                position: toks[0].pos,
            });
        }
        let inner = &toks[1..toks.len() - 1];
        if inner.is_empty() {
            return Err(ParseError {
                message: "empty list — give it values, e.g. [1, 2, 3]".into(),
                position: toks[0].pos,
            });
        }
        let mut parts: Vec<Vec<Token>> = Vec::new();
        let mut depth = 0i32;
        let mut current: Vec<Token> = Vec::new();
        for t in inner {
            match t.kind {
                // Parens stay in the part (M6 point lists need them); depth
                // still gates splitting so `(1, 2)` is one entry.
                TokenKind::LParen | TokenKind::RParen => {
                    depth += if matches!(t.kind, TokenKind::LParen) {
                        1
                    } else {
                        -1
                    };
                    current.push(t.clone());
                }
                TokenKind::Comma if depth == 0 => parts.push(std::mem::take(&mut current)),
                _ => current.push(t.clone()),
            }
        }
        parts.push(current);
        // M6 point list: every entry is an (a, b) pair of constants —
        // `[(1, 2), (3, 4)]` plots static scatter points (CSV-style data
        // import). Flat pairs only; mixed or malformed lists error out.
        let all_pairs = parts.iter().all(|p| {
            matches!(p.first().map(|t| &t.kind), Some(TokenKind::LParen))
                && matches!(p.last().map(|t| &t.kind), Some(TokenKind::RParen))
        });
        if all_pairs {
            let mut pts = Vec::with_capacity(parts.len());
            for part in parts {
                // Exactly one top-level comma: (x, y).
                let mut depth = 0i32;
                let mut comma = None;
                for (i, t) in part.iter().enumerate() {
                    match t.kind {
                        TokenKind::LParen => depth += 1,
                        TokenKind::RParen => depth -= 1,
                        TokenKind::Comma if depth == 1 && comma.is_none() => comma = Some(i),
                        _ => {}
                    }
                }
                let Some(c) = comma else {
                    return Err(ParseError {
                        message: "point entries need exactly one comma: (x, y)".into(),
                        position: toks[0].pos,
                    });
                };
                let left = parse_with(part[1..c].to_vec(), &[], input_len)?;
                let right = parse_with(part[c + 1..part.len() - 1].to_vec(), &[], input_len)?;
                let mut vars = Vec::new();
                collect_vars(&left, &mut vars);
                collect_vars(&right, &mut vars);
                let bad: Vec<&str> = vars
                    .iter()
                    .map(String::as_str)
                    .filter(|v| !matches!(*v, "pi" | "e"))
                    .collect();
                if !bad.is_empty() {
                    return Err(ParseError {
                        message: format!("point list entries must be numbers (found {bad:?})"),
                        position: toks[0].pos,
                    });
                }
                pts.push((left, right));
            }
            return Ok(Parsed::PointList(pts));
        }
        let mut values = Vec::with_capacity(parts.len());
        for part in parts {
            if part.is_empty() {
                return Err(ParseError {
                    message: "empty list entry".into(),
                    position: toks[0].pos,
                });
            }
            let expr = parse_with(part, &[], input_len)?;
            let mut vars = Vec::new();
            collect_vars(&expr, &mut vars);
            let bad: Vec<&str> = vars
                .iter()
                .map(String::as_str)
                .filter(|v| !matches!(*v, "pi" | "e"))
                .collect();
            if !bad.is_empty() {
                return Err(ParseError {
                    message: format!("list entries must be numbers (found {bad:?})"),
                    position: toks[0].pos,
                });
            }
            values.push(eval(&expr, 0.0));
        }
        return Ok(Parsed::List(values));
    }

    // Parenthesized tuple form: `(a, b)` point or `(x(t), y(t))` parametric.
    if toks[0].kind == TokenKind::LParen {
        // Scan for the first comma at depth 1 and the matching close paren.
        let mut depth = 1usize; // we are inside the opening paren
        let mut comma = None;
        let mut close = None;
        for (i, tok) in toks.iter().enumerate().skip(1) {
            match tok.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                TokenKind::Comma if depth == 1 && comma.is_none() => comma = Some(i),
                _ => {}
            }
        }
        if let (Some(comma), Some(close)) = (comma, close) {
            if close + 1 != toks.len() {
                return Err(ParseError {
                    message: "unexpected trailing input".into(),
                    position: toks[close + 1].pos,
                });
            }
            let left = parse_with(toks[1..comma].to_vec(), &["t"], input_len)?;
            let right = parse_with(toks[comma + 1..close].to_vec(), &["t"], input_len)?;
            let mut vars = Vec::new();
            collect_vars(&left, &mut vars);
            collect_vars(&right, &mut vars);
            let has_t = vars.iter().any(|v| v == "t");
            // Tuple parts may use slider parameters (single lowercase
            // letters except x/y, Greek-letter names) plus the constants
            // and the parametric variable `t`. Multi-letter unknowns
            // (theta, phi, ...) never tokenize as variables here.
            let bad: Vec<&str> = vars
                .iter()
                .map(String::as_str)
                .filter(|v| {
                    !(matches!(*v, "t" | "pi" | "e" | "tau")
                        || GREEK_VARS.contains(v)
                        || (v.len() == 1
                            && v.as_bytes()[0].is_ascii_lowercase()
                            && *v != "x"
                            && *v != "y"))
                })
                .collect();
            if !bad.is_empty() {
                let msg = if bad.contains(&"x") {
                    "point (a, b) takes constants (no x); parametric uses t in both parts"
                } else {
                    "tuple parts must be constants or use t"
                };
                return Err(ParseError {
                    message: msg.into(),
                    position: 0,
                });
            }
            return Ok(if has_t {
                Parsed::Parametric(left, right)
            } else {
                Parsed::Point(left, right)
            });
        }
    }

    // M4 regression: `y ~ model(x)` — least-squares fit of the model shape
    // to the most recent data list. Exactly one top-level '~', lhs must be
    // `y`; the model's letters (m, b, a, c, ...) are fit coefficients, not
    // sliders.
    let is_tilde = |k: &TokenKind| matches!(k, TokenKind::Tilde);
    if let Some(p) = top_level_pos(toks, is_tilde) {
        if top_level_pos(&toks[p + 1..], is_tilde).is_some() {
            return Err(ParseError {
                message: "regression takes exactly one '~'".into(),
                position: toks[p].pos,
            });
        }
        if p == 0 || !matches!(&toks[0].kind, TokenKind::Ident(n) if n == "y") {
            return Err(ParseError {
                message: "regression takes the form y~mx+b (lhs must be y)".into(),
                position: toks.first().map_or(0, |t| t.pos),
            });
        }
        if p + 1 == toks.len() {
            return Err(ParseError {
                message: "regression needs a model, e.g. y~mx+b".into(),
                position: toks[p].pos,
            });
        }
        let model = parse_with(toks[p + 1..].to_vec(), &[], input_len)?;
        return Ok(Parsed::Regression(model));
    }

    // Top-level comparison -> inequality (M3): `y > x^2`, `x^2+y^2 < 4`.
    if let Some(p) = top_level_pos(toks, TokenKind::is_cmp) {
        let op = toks[p].kind.as_cmp().expect("is_cmp checked");
        if p == 0 {
            return Err(ParseError {
                message: "comparison is missing a left side".into(),
                position: toks[p].pos,
            });
        }
        if top_level_pos(&toks[p + 1..], TokenKind::is_cmp).is_some() {
            return Err(ParseError {
                message: "chained comparison — wrap restrictions in braces, e.g. {2 < x < 5}"
                    .into(),
                position: toks[p].pos,
            });
        }
        let lhs = parse_with(toks[..p].to_vec(), &["x", "y"], input_len)?;
        let rhs = parse_with(toks[p + 1..].to_vec(), &["x", "y"], input_len)?;
        return Ok(Parsed::Inequality(lhs, op, rhs));
    }

    // Top-level '=' -> implicit equation F(x, y) = 0 (M3), normalized to
    // lhs - rhs = 0. Both sides may use x and y (e.g. `x^2+y^2=1`).
    let mut depth = 0i32;
    let mut eq_positions = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            TokenKind::LParen | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBrace => depth -= 1,
            TokenKind::Eq if depth == 0 => eq_positions.push(i),
            _ => {}
        }
    }
    match eq_positions.len() {
        1 => {
            let p = eq_positions[0];
            if p == 0 || p + 1 == toks.len() {
                return Err(ParseError {
                    message: "equation needs both sides".into(),
                    position: toks[p].pos,
                });
            }
            let lhs = parse_with(toks[..p].to_vec(), &["x", "y"], input_len)?;
            let rhs = parse_with(toks[p + 1..].to_vec(), &["x", "y"], input_len)?;
            return Ok(Parsed::Implicit(Expr::Sub(Box::new(lhs), Box::new(rhs))));
        }
        n if n > 1 => {
            return Err(ParseError {
                message: "equations take exactly one '='".into(),
                position: toks[eq_positions[1]].pos,
            });
        }
        _ => {}
    }

    // Bare `y` without an equation: point at the valid forms.
    if let Some(i) = toks
        .iter()
        .position(|t| matches!(&t.kind, TokenKind::Ident(n) if n == "y"))
    {
        return Err(ParseError {
            message: "'y' is only valid inside equations: y = f(x), F(x, y) = 0, or F(x, y) < 0"
                .into(),
            position: toks[i].pos,
        });
    }

    // Bare explicit expression: f(x).
    Ok(Parsed::Explicit(parse_with(toks.to_vec(), &[], input_len)?))
}

/// Parse a token slice as one complete expression (nothing trailing), with
/// `allowed` extra variable names for this context. Implicit multiplication
/// is inserted here, so slices work standalone. `input_len` anchors the
/// position reported for end-of-input errors.
fn parse_with(
    tokens: Vec<Token>,
    allowed: &'static [&'static str],
    input_len: usize,
) -> Result<Expr, ParseError> {
    if tokens.is_empty() {
        return Err(ParseError {
            message: "empty expression".into(),
            position: 0,
        });
    }
    let tokens = split_product_runs(tokens);
    let tokens = with_implicit_multiplication(tokens);
    if tokens.len() > MAX_TOKENS {
        return Err(ParseError {
            message: format!("expression too long (limit {MAX_TOKENS} tokens)"),
            position: tokens.get(MAX_TOKENS).map_or(input_len, |t| t.pos),
        });
    }
    let mut parser = Parser::new(tokens, input_len, allowed);
    let expr = parser.parse_expr(0)?;
    if parser.pos < parser.tokens.len() {
        return Err(ParseError {
            message: "unexpected trailing input".into(),
            position: parser.peek_pos(),
        });
    }
    // Depth guard: a flat chain nests no calls, so MAX_PARSE_DEPTH never
    // fires, but the left-leaning tree it builds is as deep as the chain
    // is long — and every recursive walk of it (eval, pretty-print, drop)
    // costs stack per level.
    if expr_depth(&expr) > MAX_EXPR_DEPTH {
        return Err(ParseError {
            message: format!("expression too deep (limit {MAX_EXPR_DEPTH} levels)"),
            position: 0,
        });
    }
    Ok(expr)
}

/// Tree depth of `expr`, measured iteratively: an explicit stack, because
/// the measurement itself must not recurse into a possibly-deep tree.
/// Early-exits as soon as the cap is exceeded.
fn expr_depth(expr: &Expr) -> usize {
    let mut stack: Vec<(&Expr, usize)> = vec![(expr, 1)];
    let mut max = 1;
    while let Some((node, depth)) = stack.pop() {
        if depth > max {
            max = depth;
        }
        if max > MAX_EXPR_DEPTH {
            return max;
        }
        match node {
            Expr::Num(_) | Expr::Var(_) => {}
            Expr::Neg(a) => stack.push((a, depth + 1)),
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Pow(a, b) => {
                stack.push((a, depth + 1));
                stack.push((b, depth + 1));
            }
            Expr::Call(_, args) => {
                for a in args {
                    stack.push((a, depth + 1));
                }
            }
            Expr::ListLit(items) => {
                for it in items {
                    stack.push((it, depth + 1));
                }
            }
            Expr::Piecewise { branches, default } => {
                for (cond, expr) in branches {
                    for (lhs, _, rhs) in &cond.checks {
                        stack.push((lhs, depth + 1));
                        stack.push((rhs, depth + 1));
                    }
                    stack.push((expr, depth + 1));
                }
                if let Some(d) = default {
                    stack.push((d, depth + 1));
                }
            }
            Expr::Sum { from, to, body, .. } | Expr::Prod { from, to, body, .. } => {
                stack.push((from, depth + 1));
                stack.push((to, depth + 1));
                stack.push((body, depth + 1));
            }
            Expr::Integral { from, to, body, .. } => {
                stack.push((from, depth + 1));
                stack.push((to, depth + 1));
                stack.push((body, depth + 1));
            }
            Expr::Deriv { body, .. } => stack.push((body, depth + 1)),
            Expr::Fact(a) | Expr::Percent(a) => stack.push((a, depth + 1)),
        }
    }
    max
}

/// Collect every variable name in `expr` (for curve-form validation:
/// points take constants, polar takes theta, parametric takes t).
fn collect_vars(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Num(_) => {}
        Expr::Var(name) => out.push(name.clone()),
        Expr::Neg(a) => collect_vars(a, out),
        Expr::Call(_, args) => {
            for a in args {
                collect_vars(a, out);
            }
        }
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) | Expr::Pow(a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        Expr::Sum { from, to, body, .. } => {
            collect_vars(from, out);
            collect_vars(to, out);
            collect_vars(body, out);
        }
        Expr::Integral { from, to, body, .. } => {
            collect_vars(from, out);
            collect_vars(to, out);
            collect_vars(body, out);
        }
        Expr::Deriv { body, .. } => collect_vars(body, out),
        Expr::Prod { from, to, body, .. } => {
            collect_vars(from, out);
            collect_vars(to, out);
            collect_vars(body, out);
        }
        Expr::Fact(a) | Expr::Percent(a) => collect_vars(a, out),
        Expr::ListLit(elems) => {
            for e in elems {
                collect_vars(e, out);
            }
        }
        Expr::Piecewise { branches, default } => {
            for (cond, val) in branches {
                for (l, _, r) in &cond.checks {
                    collect_vars(l, out);
                    collect_vars(r, out);
                }
                collect_vars(val, out);
            }
            if let Some(d) = default {
                collect_vars(d, out);
            }
        }
    }
}

/// Collect variable names for slider-parameter detection, excluding names
/// bound by an enclosing `sum`/`int`/derivative (those are local to their
/// expression — `sum(k=1..n, k)` exposes only `n`, never `k`).
fn collect_param_vars(expr: &Expr, bound: &[&str], out: &mut Vec<String>) {
    match expr {
        Expr::Num(_) => {}
        Expr::Var(name) => {
            if !bound.contains(&name.as_str()) {
                out.push(name.clone());
            }
        }
        Expr::Neg(a) => collect_param_vars(a, bound, out),
        Expr::Call(_, args) => {
            for a in args {
                collect_param_vars(a, bound, out);
            }
        }
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) | Expr::Pow(a, b) => {
            collect_param_vars(a, bound, out);
            collect_param_vars(b, bound, out);
        }
        Expr::Sum {
            from,
            to,
            body,
            var,
        } => {
            collect_param_vars(from, bound, out);
            collect_param_vars(to, bound, out);
            let mut nb: Vec<&str> = bound.to_vec();
            nb.push(var.as_str());
            collect_param_vars(body, &nb, out);
        }
        Expr::Integral {
            from,
            to,
            body,
            var,
        } => {
            collect_param_vars(from, bound, out);
            collect_param_vars(to, bound, out);
            let mut nb: Vec<&str> = bound.to_vec();
            nb.push(var.as_str());
            collect_param_vars(body, &nb, out);
        }
        Expr::Deriv { var, body, .. } => {
            let mut nb: Vec<&str> = bound.to_vec();
            nb.push(var.as_str());
            collect_param_vars(body, &nb, out);
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            collect_param_vars(from, bound, out);
            collect_param_vars(to, bound, out);
            let mut nb: Vec<&str> = bound.to_vec();
            nb.push(var.as_str());
            collect_param_vars(body, &nb, out);
        }
        Expr::Fact(a) | Expr::Percent(a) => collect_param_vars(a, bound, out),
        Expr::ListLit(elems) => {
            for e in elems {
                collect_param_vars(e, bound, out);
            }
        }
        Expr::Piecewise { branches, default } => {
            for (cond, val) in branches {
                for (l, _, r) in &cond.checks {
                    collect_param_vars(l, bound, out);
                    collect_param_vars(r, bound, out);
                }
                collect_param_vars(val, bound, out);
            }
            if let Some(d) = default {
                collect_param_vars(d, bound, out);
            }
        }
    }
}

/// M6 cap on summation terms: `sum(k=1..n, ...)` with more than this many
/// terms evaluates to NaN (keeps rendering responsive; generous for
/// interactive use).
const SUM_MAX_TERMS: i64 = 100_000;

/// Work budgets (in operator terms) for the shared evaluation budget: a
/// sum nested inside a sum cannot multiply two large iteration counts into
/// a stall even when each operator is individually within `SUM_MAX_TERMS`.
const FULL_WORK_BUDGET: i64 = 4_000_000;
const FAST_WORK_BUDGET: i64 = 50_000;

thread_local! {
    /// Shared evaluation work budget: every sum/prod operator charges its
    /// term count against it, and an exhausted budget makes the operator
    /// return NaN instead of iterating. [`eval_bind`] resets it per
    /// top-level evaluation; internal recursion ([`eval_env`]) shares it,
    /// so nested operators draw from the same pool.
    static WORK_BUDGET: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// Charge `terms` units against the shared work budget; false when the
/// budget is exhausted (callers return NaN/identity instead of iterating).
fn charge_work(terms: i128) -> bool {
    WORK_BUDGET.with(|b| {
        let left = b.get().saturating_sub(terms as i64);
        b.set(left);
        left >= 0
    })
}

/// Evaluate `expr` with a variable environment. Names resolve innermost-
/// first (a `sum`/`int`/derivative index shadows an outer binding), then
/// `pi`/`e` as constants; anything else is NaN. NaN/Inf propagate for
/// undefined values (asymptotes, domain errors) — callers break segments.
pub fn eval_bind<'a>(expr: &'a Expr, binds: &[(&'a str, f64)]) -> f64 {
    // Top-level evaluation: reset the shared work budget so an earlier
    // pathological expression cannot poison later evaluations. Internal
    // recursion goes through eval_env and draws from the same pool, so
    // nested operators are charged against one budget per top-level call.
    let budget = if FAST_EVAL.with(|f| f.get()) {
        FAST_WORK_BUDGET
    } else {
        FULL_WORK_BUDGET
    };
    WORK_BUDGET.with(|b| b.set(budget));
    let mut env = binds.to_vec();
    eval_env(expr, &mut env)
}

/// Internal evaluator over a mutable binder stack: `sum`/`prod`/`d/dx`/
/// `int` push their index variable once and mutate it in place per
/// iteration instead of copying the environment every time. Every push
/// is paired with a pop, including the early NaN exits.
fn eval_env<'a>(expr: &'a Expr, env: &mut Vec<(&'a str, f64)>) -> f64 {
    match expr {
        Expr::Num(n) => *n,
        Expr::Var(n) => {
            if let Some((_, v)) = env.iter().rev().find(|(name, _)| *name == n.as_str()) {
                *v
            } else if n == "pi" {
                std::f64::consts::PI
            } else if n == "e" {
                std::f64::consts::E
            } else if n == "tau" {
                2.0 * std::f64::consts::PI
            } else {
                f64::NAN // unreachable: validated at parse time
            }
        }
        Expr::Neg(a) => -eval_env(a, env),
        Expr::Add(a, b) => eval_env(a, env) + eval_env(b, env),
        Expr::Sub(a, b) => eval_env(a, env) - eval_env(b, env),
        Expr::Mul(a, b) => eval_env(a, env) * eval_env(b, env),
        Expr::Div(a, b) => eval_env(a, env) / eval_env(b, env),
        Expr::Pow(a, b) => eval_env(a, env).powf(eval_env(b, env)),
        Expr::Call(fname, args) => eval_call(fname, args, env),
        Expr::Fact(a) => {
            let v = eval_env(a, env);
            if v.fract() == 0.0 && (0.0..=170.0).contains(&v) {
                let mut acc = 1.0;
                for i in 1..=v as u32 {
                    acc *= i as f64;
                }
                acc
            } else {
                f64::NAN
            }
        }
        Expr::Percent(a) => eval_env(a, env) / 100.0,
        Expr::ListLit(_) => f64::NAN, // validated away at parse time
        Expr::Piecewise { branches, default } => {
            // First branch whose condition holds wins; the trailing
            // default applies otherwise; no match and no default is NaN.
            for (cond, val) in branches {
                if cond
                    .checks
                    .iter()
                    .all(|(l, op, r)| op.test(eval_env(l, env), eval_env(r, env)))
                {
                    return eval_env(val, env);
                }
            }
            match default {
                Some(d) => eval_env(d, env),
                None => f64::NAN,
            }
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            let a = eval_env(from, env);
            let b = eval_env(to, env);
            if !a.is_finite() || !b.is_finite() {
                return f64::NAN;
            }
            // Reject unrepresentable bounds BEFORE conversion: `as i64`
            // saturates, so 10^20..10^21 would collapse into the
            // single-element range i64::MAX..i64::MAX and silently
            // evaluate. 2^63 is one past i64::MAX; -2^63 is i64::MIN.
            const I64_HI: f64 = 9223372036854775808.0;
            let a_ceil = a.ceil();
            let b_floor = b.floor();
            if a_ceil >= I64_HI || a_ceil < -I64_HI || b_floor >= I64_HI || b_floor < -I64_HI {
                return f64::NAN;
            }
            let (lo, hi) = (a_ceil as i64, b_floor as i64);
            if hi < lo {
                return 1.0; // empty product
            }
            // Inclusive term count in i128: bounds like 1e20 saturate to
            // the i64 extremes, and `hi - lo + 1` overflows i64 (panic in
            // debug, wrap in release) before the cap comparison runs. The
            // shared work budget stops nested operators from multiplying
            // their iteration counts into a stall.
            let terms = (hi as i128) - (lo as i128) + 1;
            if terms > SUM_MAX_TERMS as i128 || !charge_work(terms) {
                return f64::NAN;
            }
            // Push the index once; the loop mutates it in place. A NaN
            // term stops the walk and the entry is still popped below.
            env.push((var.as_str(), 0.0));
            let idx = env.len() - 1;
            let mut total = 1.0;
            for k in lo..=hi {
                env[idx].1 = k as f64;
                let term = eval_env(body, env);
                if term.is_nan() {
                    total = f64::NAN;
                    break;
                }
                total *= term;
            }
            env.pop();
            total
        }
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => {
            let a = eval_env(from, env);
            let b = eval_env(to, env);
            if !a.is_finite() || !b.is_finite() {
                return f64::NAN;
            }
            // Reject unrepresentable bounds BEFORE conversion: `as i64`
            // saturates, so 10^20..10^21 would collapse into the
            // single-element range i64::MAX..i64::MAX and silently
            // evaluate. 2^63 is one past i64::MAX; -2^63 is i64::MIN.
            const I64_HI: f64 = 9223372036854775808.0;
            let a_ceil = a.ceil();
            let b_floor = b.floor();
            if a_ceil >= I64_HI || a_ceil < -I64_HI || b_floor >= I64_HI || b_floor < -I64_HI {
                return f64::NAN;
            }
            let (lo, hi) = (a_ceil as i64, b_floor as i64);
            if hi < lo {
                return 0.0; // empty sum
            }
            // Inclusive term count in i128: bounds like 1e20 saturate to
            // the i64 extremes, and `hi - lo + 1` overflows i64 (panic in
            // debug, wrap in release) before the cap comparison runs. The
            // shared work budget stops nested operators from multiplying
            // their iteration counts into a stall.
            let terms = (hi as i128) - (lo as i128) + 1;
            if terms > SUM_MAX_TERMS as i128 || !charge_work(terms) {
                return f64::NAN;
            }
            // Push the index once; the loop mutates it in place. A NaN
            // term stops the walk and the entry is still popped below.
            env.push((var.as_str(), 0.0));
            let idx = env.len() - 1;
            let mut total = 0.0;
            for k in lo..=hi {
                env[idx].1 = k as f64;
                let term = eval_env(body, env);
                if term.is_nan() {
                    total = f64::NAN;
                    break;
                }
                total += term;
            }
            env.pop();
            total
        }
        Expr::Integral {
            var,
            body,
            from,
            to,
        } => {
            let a = eval_env(from, env);
            let b = eval_env(to, env);
            if !a.is_finite() || !b.is_finite() {
                return f64::NAN;
            }
            adaptive_integrate(body, var.as_str(), env, a, b)
        }
        Expr::Deriv { var, body, point } => {
            // Central difference at the variable's current value: exact for
            // polynomials up to cubic order; h scaled with |v| to keep the
            // truncation/cancellation balance reasonable near zero.
            //
            // The evaluation point is the call argument baked into the node
            // (function application renames the derivative variable, so the
            // argument has to travel with it) or the variable's current
            // environment value.
            let v = match point {
                Some(p) => eval_env(p, env),
                None => match env.iter().rev().find(|(n, _)| *n == var.as_str()) {
                    Some((_, v)) => *v,
                    None => return f64::NAN, // e.g. d/dt with no t in scope
                },
            };
            if !v.is_finite() {
                return f64::NAN;
            }
            let h = 1e-6 * v.abs().max(1.0);
            // One env entry, moved to v+h then v-h — no per-side copies.
            env.push((var.as_str(), v + h));
            let idx = env.len() - 1;
            let f_plus = eval_env(body, env);
            env[idx].1 = v - h;
            let f_minus = eval_env(body, env);
            env.pop();
            (f_plus - f_minus) / (2.0 * h)
        }
    }
}

/// Evaluate a multi-argument or list function (Desmos semantics).
/// Single-argument built-ins dispatch directly by name (see the `_` arm);
/// unknown names (user functions the editor has not defined yet) evaluate
/// to NaN. [`FUNCTIONS`] stays the source of truth for parser validation.
fn eval_call<'a>(fname: &str, args: &'a [Expr], env: &mut Vec<(&'a str, f64)>) -> f64 {
    // A closure would hold a mutable capture of the binder stack for its
    // whole lifetime and block the eval_list calls below; the macro
    // reborrows per invocation instead.
    macro_rules! ev {
        ($i:expr) => {
            eval_env(&args[$i], env)
        };
    }
    match fname {
        "log" if args.len() == 1 => ev!(0).log10(),
        "log" if args.len() == 2 => {
            let (b, v) = (ev!(0), ev!(1));
            if b <= 0.0 || (b - 1.0).abs() < f64::EPSILON {
                f64::NAN
            } else {
                v.ln() / b.ln()
            }
        }
        "mod" => {
            let (a, b) = (ev!(0), ev!(1));
            if !a.is_finite() || !b.is_finite() || b == 0.0 {
                f64::NAN
            } else {
                a.rem_euclid(b)
            }
        }
        "atan2" => {
            let (y, x) = (ev!(0), ev!(1));
            if !y.is_finite() || !x.is_finite() {
                f64::NAN
            } else {
                y.atan2(x)
            }
        }
        "hypot" => {
            let (a, b) = (ev!(0), ev!(1));
            if !a.is_finite() || !b.is_finite() {
                f64::NAN
            } else {
                a.hypot(b)
            }
        }
        "round" if args.len() == 1 => ev!(0).round(),
        "round" if args.len() == 2 => {
            let (v, p) = (ev!(0), ev!(1));
            if !v.is_finite() || !p.is_finite() || p < 0.0 || p > 15.0 {
                f64::NAN
            } else {
                let m = 10f64.powi(p as i32);
                (v * m).round() / m
            }
        }
        "gcd" | "lcm" => {
            let mut vals: Vec<i64> = Vec::with_capacity(args.len());
            for a in args {
                let v = eval_env(a, env);
                if !v.is_finite() || v.fract() != 0.0 || v.abs() > 9e15 {
                    return f64::NAN;
                }
                vals.push(v as i64);
            }
            if fname == "gcd" {
                let mut g = vals[0].abs();
                for v in &vals[1..] {
                    g = gcd_i64(g, v.abs());
                }
                g as f64
            } else {
                let mut l = vals[0].abs().max(1);
                for v in &vals[1..] {
                    let v = v.abs();
                    l = match l.checked_mul(v / gcd_i64(l, v)) {
                        Some(x) => x,
                        None => return f64::NAN,
                    };
                }
                l as f64
            }
        }
        "nthroot" => {
            let (n, x) = (ev!(0), ev!(1));
            if !n.is_finite() || !x.is_finite() || n < 1.0 || n.fract() != 0.0 || n > 64.0 {
                f64::NAN
            } else if x < 0.0 {
                // Real odd roots only.
                if (n as i64) % 2 == 1 {
                    -((-x).powf(1.0 / n))
                } else {
                    f64::NAN
                }
            } else {
                x.powf(1.0 / n)
            }
        }
        "nCr" | "nPr" => {
            let (n, r) = (ev!(0), ev!(1));
            if !n.is_finite()
                || !r.is_finite()
                || n.fract() != 0.0
                || r.fract() != 0.0
                || n < 0.0
                || r < 0.0
                || r > n
                || n > 170.0
            {
                return f64::NAN;
            }
            let (n, r) = (n as u32, r as u32);
            // nCr via the symmetry trick (r minimized), nPr = nCr * r!.
            let mut acc = 1.0;
            for i in 0..r.min(n - r) {
                acc = acc * (n - i) as f64 / (i + 1) as f64;
            }
            if fname == "nPr" {
                for i in 1..=r {
                    acc *= i as f64;
                }
            }
            acc
        }
        "min" | "max" => {
            // One list argument, or variadic numbers.
            let vals: Vec<f64> = if args.len() == 1 {
                match eval_list(&args[0], env) {
                    Some(v) => v,
                    None => return f64::NAN,
                }
            } else {
                args.iter().map(|a| eval_env(a, env)).collect()
            };
            if vals.is_empty() {
                return f64::NAN;
            }
            if fname == "min" {
                vals.iter().copied().fold(f64::INFINITY, f64::min)
            } else {
                vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            }
        }
        "mean" | "median" | "total" | "count" | "stdev" | "stdevp" | "var" | "mad" => {
            let v = match eval_list(&args[0], env) {
                Some(v) if !v.is_empty() => v,
                _ => return f64::NAN,
            };
            match fname {
                "mean" => mean_of(&v),
                "total" => v.iter().sum(),
                "count" => v.len() as f64,
                "median" => {
                    let mut s = v.clone();
                    s.sort_by(cmp_f64);
                    median_sorted(&s)
                }
                "stdev" | "stdevp" | "var" => {
                    let n = v.len() as f64;
                    let m = mean_of(&v);
                    let ss: f64 = v.iter().map(|x| (x - m) * (x - m)).sum();
                    match fname {
                        "var" => {
                            if v.len() < 2 {
                                f64::NAN
                            } else {
                                ss / (n - 1.0)
                            }
                        }
                        "stdev" => {
                            if v.len() < 2 {
                                f64::NAN
                            } else {
                                (ss / (n - 1.0)).sqrt()
                            }
                        }
                        _ => (ss / n).sqrt(),
                    }
                }
                _ => {
                    // mad: mean absolute deviation from the mean (the
                    // Desmos description of mad).
                    let m = mean_of(&v);
                    v.iter().map(|x| (x - m).abs()).sum::<f64>() / v.len() as f64
                }
            }
        }
        "quartile" | "quantile" => {
            let v = match eval_list(&args[0], env) {
                Some(v) if !v.is_empty() => v,
                _ => return f64::NAN,
            };
            let q = ev!(1);
            let scale = if fname == "quartile" { 4.0 } else { 1.0 };
            if !q.is_finite() || q < 0.0 || q > scale {
                return f64::NAN;
            }
            let mut s = v;
            s.sort_by(cmp_f64);
            quantile_sorted(&s, q / scale)
        }
        "cov" | "covp" | "corr" | "spearman" => {
            let xs = match eval_list(&args[0], env) {
                Some(v) if !v.is_empty() => v,
                _ => return f64::NAN,
            };
            let ys = match eval_list(&args[1], env) {
                Some(v) if !v.is_empty() => v,
                _ => return f64::NAN,
            };
            if xs.len() != ys.len() || xs.len() < 2 {
                return f64::NAN;
            }
            match fname {
                "cov" | "covp" => {
                    let (mx, my) = (mean_of(&xs), mean_of(&ys));
                    let n = xs.len() as f64;
                    let ss: f64 = xs.iter().zip(&ys).map(|(a, b)| (a - mx) * (b - my)).sum();
                    if fname == "cov" {
                        ss / (n - 1.0)
                    } else {
                        ss / n
                    }
                }
                "corr" => pearson(&xs, &ys),
                _ => {
                    // spearman: Pearson correlation of the ranks.
                    pearson(&ranks(&xs), &ranks(&ys))
                }
            }
        }
        _ => {
            // Single-argument built-ins dispatch directly by name — no
            // linear scan over `FUNCTIONS`, no second ANGLE_MODE match.
            // `FUNCTIONS` remains the source of truth for parser
            // validation (`parse_call`, `is_known_ident`); the
            // `eval_call_covers_every_builtin` test pins the two in sync.
            // Degrees mode: circular trig reads its argument in degrees,
            // circular inverse trig reports degrees; hyperbolics and
            // everything else are unitless.
            let Some(arg) = args.first() else {
                return f64::NAN;
            };
            let v = eval_env(arg, env);
            let deg = ANGLE_MODE.get() == AngleMode::Degrees;
            match fname {
                // Circular trig: argument read in the current angle mode.
                "sin" => {
                    let a = if deg { deg2rad(v) } else { v };
                    a.sin()
                }
                "cos" => {
                    let a = if deg { deg2rad(v) } else { v };
                    a.cos()
                }
                "tan" => {
                    let a = if deg { deg2rad(v) } else { v };
                    a.tan()
                }
                "sec" => {
                    let a = if deg { deg2rad(v) } else { v };
                    1.0 / a.cos()
                }
                "csc" => {
                    let a = if deg { deg2rad(v) } else { v };
                    1.0 / a.sin()
                }
                "cot" => {
                    let a = if deg { deg2rad(v) } else { v };
                    a.cos() / a.sin()
                }
                // Circular inverse trig (plus Desmos aliases): result
                // reported in the current angle mode.
                "asin" | "arcsin" => {
                    let r = v.asin();
                    if deg {
                        rad2deg(r)
                    } else {
                        r
                    }
                }
                "acos" | "arccos" => {
                    let r = v.acos();
                    if deg {
                        rad2deg(r)
                    } else {
                        r
                    }
                }
                "atan" | "arctan" => {
                    let r = v.atan();
                    if deg {
                        rad2deg(r)
                    } else {
                        r
                    }
                }
                "arcsec" => {
                    let r = (1.0 / v).acos();
                    if deg {
                        rad2deg(r)
                    } else {
                        r
                    }
                }
                "arccsc" => {
                    let r = (1.0 / v).asin();
                    if deg {
                        rad2deg(r)
                    } else {
                        r
                    }
                }
                "arccot" => {
                    let r = (1.0 / v).atan();
                    let r = if v >= 0.0 {
                        r
                    } else {
                        r + std::f64::consts::PI
                    };
                    if deg {
                        rad2deg(r)
                    } else {
                        r
                    }
                }
                // Unitless: hyperbolics and everything else never convert.
                "sinh" => v.sinh(),
                "cosh" => v.cosh(),
                "tanh" => v.tanh(),
                "csch" => 1.0 / v.sinh(),
                "sech" => 1.0 / v.cosh(),
                "coth" => v.cosh() / v.sinh(),
                "asinh" => v.asinh(),
                "acosh" => v.acosh(),
                "atanh" => v.atanh(),
                "exp" => v.exp(),
                "ln" => v.ln(),
                "sqrt" => v.sqrt(),
                "cbrt" => v.cbrt(),
                "abs" => v.abs(),
                "floor" => v.floor(),
                "ceil" => v.ceil(),
                "sign" => {
                    if v > 0.0 {
                        1.0
                    } else if v < 0.0 {
                        -1.0
                    } else {
                        0.0
                    }
                }
                // Unknown name (e.g. a user function the editor has not
                // defined yet): NaN, as before.
                _ => f64::NAN,
            }
        }
    }
}

/// Evaluate a literal-list argument; `None` for non-list expressions.
fn eval_list<'a>(expr: &'a Expr, env: &mut Vec<(&'a str, f64)>) -> Option<Vec<f64>> {
    match expr {
        Expr::ListLit(elems) => Some(elems.iter().map(|e| eval_env(e, env)).collect()),
        _ => None,
    }
}

/// Whether an expression tree contains a list literal anywhere.
fn expr_has_list_lit(expr: &Expr) -> bool {
    match expr {
        Expr::ListLit(_) => true,
        Expr::Num(_) | Expr::Var(_) => false,
        Expr::Neg(a) | Expr::Fact(a) | Expr::Percent(a) => expr_has_list_lit(a),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) | Expr::Pow(a, b) => {
            expr_has_list_lit(a) || expr_has_list_lit(b)
        }
        Expr::Call(_, args) => args.iter().any(expr_has_list_lit),
        Expr::Sum { from, to, body, .. }
        | Expr::Prod { from, to, body, .. }
        | Expr::Integral { from, to, body, .. } => {
            expr_has_list_lit(from) || expr_has_list_lit(to) || expr_has_list_lit(body)
        }
        Expr::Deriv { body, .. } => expr_has_list_lit(body),
        Expr::Piecewise { branches, default } => {
            branches.iter().any(|(cond, val)| {
                cond.checks
                    .iter()
                    .any(|(l, _, r)| expr_has_list_lit(l) || expr_has_list_lit(r))
                    || expr_has_list_lit(val)
            }) || default.as_ref().is_some_and(|d| expr_has_list_lit(d))
        }
    }
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.abs()
}

fn mean_of(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

fn cmp_f64(a: &f64, b: &f64) -> std::cmp::Ordering {
    a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
}

fn median_sorted(s: &[f64]) -> f64 {
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// Linear interpolation between order statistics at quantile `q` in [0,1].
fn quantile_sorted(s: &[f64], q: f64) -> f64 {
    let h = (s.len() - 1) as f64 * q;
    let lo = h.floor() as usize;
    let hi = (h.ceil() as usize).min(s.len() - 1);
    let frac = h - lo as f64;
    s[lo] * (1.0 - frac) + s[hi] * frac
}

/// Average ranks for ties (Spearman correlation).
fn ranks(v: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| cmp_f64(&v[a], &v[b]));
    let mut out = vec![0.0; v.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && v[idx[j + 1]] == v[idx[i]] {
            j += 1;
        }
        let avg = (i + j) as f64 / 2.0 + 1.0;
        for k in i..=j {
            out[idx[k]] = avg;
        }
        i = j + 1;
    }
    out
}

fn pearson(xs: &[f64], ys: &[f64]) -> f64 {
    let (mx, my) = (mean_of(xs), mean_of(ys));
    let mut sxy = 0.0;
    let (mut sxx, mut syy) = (0.0, 0.0);
    for (a, b) in xs.iter().zip(ys) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
        syy += (b - my) * (b - my);
    }
    if sxx == 0.0 || syy == 0.0 {
        f64::NAN
    } else {
        sxy / (sxx.sqrt() * syy.sqrt())
    }
}

/// Gauss–Kronrod 15-point rule (K15) with its embedded 7-point rule (K7).
///
/// The K7 nodes are a subset of the K15 nodes, so one panel costs 15
/// evaluations and yields both estimates; `|K15 - K7|` drives adaptive
/// subdivision.  The K15 weights were re-derived from the standard node set
/// by exact even-moment matching (degrees 0..=14), which keeps the rule
/// consistent to machine precision (the weights sum to 2).
// Published quadrature constants: keep the tabulated digits verbatim.
#[allow(clippy::excessive_precision)]
#[rustfmt::skip]
const GK15_X: [f64; 15] = [
    0.9914553711208126, 0.9491079123427585, 0.8648648087003540,
    0.7415311855993945, 0.5860872354676911, 0.4058451513773972,
    0.2077849550078985, 0.0,
    -0.2077849550078985, -0.4058451513773972, -0.5860872354676911,
    -0.7415311855993945, -0.8648648087003540, -0.9491079123427585,
    -0.9914553711208126,
];
#[rustfmt::skip]
const GK15_W: [f64; 15] = [
    0.0229353870644542, 0.0630918030428646, 0.1047899271717811,
    0.1406537275222138, 0.1690044481484785, 0.1903507968748937,
    0.2044327467460078, 0.2094823268586126,
    0.2044327467460078, 0.1903507968748937, 0.1690044481484785,
    0.1406537275222138, 0.1047899271717811, 0.0630918030428646,
    0.0229353870644542,
];
/// The K7 weight carried by each K15 node (0 where the node is not a K7
/// node), so both estimates come from a single pass of evaluations.
#[rustfmt::skip]
const K15_TO_K7_W: [f64; 15] = [
    0.0, 0.1294849661688697, 0.0, 0.2797053914892767, 0.0,
    0.3818300505051189, 0.0, 0.4179591836734694, 0.0,
    0.3818300505051189, 0.0, 0.2797053914892767, 0.0,
    0.1294849661688697, 0.0,
];

/// Adaptive-subdivision parameters shared across the recursion; `budget`
/// is decremented as evaluations are consumed.  `scale` is the pre-scan's
/// max |y| times the interval span — the natural magnitude of the integral
/// — used to tell a cap-depth panel that hides a pole from one whose
/// estimate is negligibly small.
struct GkCfg {
    tol: f64,
    max_depth: usize,
    budget: i64,
    scale: f64,
}

/// One Gauss–Kronrod panel, subdividing recursively while the embedded
/// error estimate exceeds the tolerance.  Returns NaN when the evaluation
/// budget is exhausted (an unresolved integral) rather than a misleading
/// number.
fn gk_subdivide<'a>(
    body: &'a Expr,
    var: &'a str,
    env: &mut Vec<(&'a str, f64)>,
    a: f64,
    b: f64,
    depth: usize,
    cfg: &mut GkCfg,
) -> f64 {
    if cfg.budget <= 0 {
        return f64::NAN;
    }
    let (mid, half) = ((a + b) / 2.0, (b - a) / 2.0);
    env.push((var, a));
    let idx = env.len() - 1;
    let mut k15 = 0.0;
    let mut k7 = 0.0;
    let mut exhausted = false;
    for i in 0..15 {
        if cfg.budget <= 0 {
            exhausted = true;
            break;
        }
        cfg.budget -= 1;
        env[idx].1 = mid + half * GK15_X[i];
        let v = eval_env(body, env);
        k15 += GK15_W[i] * v;
        k7 += K15_TO_K7_W[i] * v;
    }
    if exhausted {
        env.pop();
        return f64::NAN;
    }
    let converged = (k15 - k7).abs() <= cfg.tol * k15.abs().max(1.0);
    let value = if converged {
        k15 * half
    } else if depth >= cfg.max_depth {
        // The error test still fails at the depth cap.  Decide by the
        // panel's own estimate against the pre-scan's scale: a panel
        // whose estimate is large relative to that scale hides a pole —
        // the integral is unresolved (int(1/x^2) through 0 used to
        // return 2.6e9 from cap-depth panels).  A panel whose estimate
        // is negligible against the scale contributes nothing either
        // way — accept it (an integrable endpoint singularity like
        // sqrt(t) reaches the cap with a tiny, harmless estimate, and
        // NaN-ing it would lose the whole integral).
        if (k15 * half).abs() > 1e-4 * cfg.scale {
            f64::NAN
        } else {
            k15 * half
        }
    } else {
        let l = gk_subdivide(body, var, env, a, mid, depth + 1, cfg);
        let r = gk_subdivide(body, var, env, mid, b, depth + 1, cfg);
        if l.is_nan() || r.is_nan() {
            f64::NAN
        } else {
            l + r
        }
    };
    env.pop();
    value
}

/// M6 definite integral: adaptive Gauss–Kronrod quadrature with a uniform
/// pre-scan.
///
/// Fixed-step Simpson aliases when the integrand oscillates faster than the
/// grid (`int(cos(16640*pi*x), x, 0, 1)` returned 1: every 64/128/256-panel
/// grid sampled at identical phases) or when a narrow peak falls between
/// grid nodes (`int(exp(-1e8*(x-0.37)^2), x, 0, 1)` returned 0).  Two
/// mechanisms fix that here:
///
/// 1. A uniform pre-scan (2048 intervals, endpoints + midpoints) detects
///    localized peaks and rapid variation; hot scan intervals are split out
///    into their own segments so no quadrature panel can miss them.
/// 2. Panels are refined with the embedded K15/K7 error estimate, which is
///    immune to power-of-two phase aliasing because the nodes sit at
///    incommensurate positions.
///
/// Subdivision stops at the tolerance, the depth cap, or the evaluation
/// budget; budget exhaustion (poles, sub-noise oscillation) yields NaN —
/// an explicit "unresolved" result — instead of a misleading estimate.
/// In `FAST_EVAL` mode (interactive dragging) the scan and budget shrink so
/// `int()` stays responsive; the full-precision path runs on release.
fn adaptive_integrate<'a>(
    body: &'a Expr,
    var: &'a str,
    env: &mut Vec<(&'a str, f64)>,
    a: f64,
    b: f64,
) -> f64 {
    if a == b {
        return 0.0;
    }
    if a > b {
        // Reverse orientation: integrate forwards and negate.
        return -adaptive_integrate(body, var, env, b, a);
    }
    let fast = FAST_EVAL.get();
    let (scan_n, tol, max_depth, budget0): (usize, f64, usize, i64) = if fast {
        // Budget must cover the pre-scan plus the subdivision chain
        // around endpoint singularities (sqrt(t): the panels containing
        // 0 refine one per level until the cap, ~25 panels ≈ 400 evals).
        // At 500 the pre-scan alone ate a quarter of it, the chain ran
        // out of budget, and the curve vanished to NaN while panning.
        (64, 1e-5, 12, 8192)
    } else {
        (2048, 1e-12, 26, 4_000_000)
    };
    let mut cfg = GkCfg {
        tol,
        max_depth,
        budget: budget0,
        scale: 0.0,
    };
    let span = b - a;
    let steps = 2 * scan_n;

    // --- uniform pre-scan (interval endpoints + midpoints) ---
    let mut ys: Vec<f64> = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = a + span * (i as f64) / (steps as f64);
        env.push((var, t));
        cfg.budget -= 1;
        let y = eval_env(body, env);
        env.pop();
        if cfg.budget <= 0 {
            return f64::NAN;
        }
        if !y.is_finite() {
            // Pole or undefined region inside the range: unresolved.
            return f64::NAN;
        }
        ys.push(y);
    }
    let max_abs = ys.iter().fold(0.0f64, |m, &y| m.max(y.abs()));
    cfg.scale = max_abs * span;

    // Mark hot scan intervals: rapid variation between adjacent samples
    // or a sign flip across the interval (both indicate structure a
    // coarse panel could miss). The old criterion also fired on any
    // `|y| > tau`, which over-marked on a non-zero background: the whole
    // domain merged into one run, the depth-0 panel's nodes missed the
    // narrow peak entirely (k15 ≈ k7 ≈ background), and it "converged"
    // without the peak — `int(1 + exp(-1e8*(x-0.37)^2), x, 0, 1)` lost
    // the peak's area. Variation and sign-flip tests are scale-relative,
    // so they still catch peaks on zero backgrounds.
    let mut runs: Vec<(f64, f64)> = Vec::new();
    for i in 0..steps {
        let hot = (ys[i + 1] - ys[i]).abs() > 1e-3 * max_abs || (ys[i] > 0.0) != (ys[i + 1] > 0.0);
        if !hot {
            continue;
        }
        let lo = a + span * (i as f64) / (steps as f64);
        let hi = a + span * ((i + 1) as f64) / (steps as f64);
        if let Some(last) = runs.last_mut() {
            if lo <= last.1 {
                last.1 = last.1.max(hi);
                continue;
            }
        }
        runs.push((lo, hi));
    }

    // --- integrate: complement gaps + hot runs, covering [a, b] ---
    let mut total = 0.0;
    let mut cur = a;
    for (lo, hi) in runs {
        if lo > cur {
            let v = gk_subdivide(body, var, env, cur, lo, 0, &mut cfg);
            if v.is_nan() {
                return f64::NAN;
            }
            total += v;
        }
        let v = gk_subdivide(body, var, env, lo, hi, 0, &mut cfg);
        if v.is_nan() {
            return f64::NAN;
        }
        total += v;
        cur = hi;
    }
    if cur < b {
        let v = gk_subdivide(body, var, env, cur, b, 0, &mut cfg);
        if v.is_nan() {
            return f64::NAN;
        }
        total += v;
    }
    total
}

/// Evaluate `expr` substituting variable `name` for `value` (polar/parametric
/// sampling); see [`eval_bind`].
pub fn eval_var(expr: &Expr, name: &str, value: f64) -> f64 {
    eval_bind(expr, &[(name, value)])
}

/// Evaluate a parsed expression at `x` (the explicit-curve variable).
pub fn eval(expr: &Expr, x: f64) -> f64 {
    eval_bind(expr, &[("x", x)])
}

/// Evaluate an expression at both `x` and `y` (implicit curves, inequality
/// shading, restrictions); see [`eval_bind`].
pub fn eval2(expr: &Expr, x: f64, y: f64) -> f64 {
    eval_bind(expr, &[("x", x), ("y", y)])
}

/// M4: names of the slider parameters in a parsed curve — single lowercase
/// letters other than x/y, in first-appearance order, deduplicated.
/// Regression models are excluded (the fit determines their coefficients);
/// polar/list forms have no parameters, and parametric forms never expose
/// `t` (it is the curve variable, not a slider).
pub fn param_names(kind: &Parsed) -> Vec<String> {
    // `t` is the parametric variable: on Parametric forms it must never
    // become a slider parameter. Constrained wraps recurse, so the
    // recursive call sees an inner Parametric directly.
    let exclude_t = matches!(kind, Parsed::Parametric(..));
    let exprs: Vec<&Expr> = match kind {
        Parsed::Explicit(e) | Parsed::Implicit(e) | Parsed::Surface(e) => vec![e],
        Parsed::Inequality(a, _, b) => vec![a, b],
        Parsed::Point(a, b) | Parsed::Parametric(a, b) => vec![a, b],
        Parsed::Constrained(inner, _) => return param_names(inner),
        Parsed::Domain(inner, _, _) => return param_names(inner),
        _ => Vec::new(),
    };
    let mut vars = Vec::new();
    for e in exprs {
        collect_param_vars(e, &[], &mut vars);
    }
    let mut out: Vec<String> = Vec::new();
    for v in vars {
        // Slider-eligible: single lowercase letters (except x/y) and
        // Desmos-style Greek-letter names; `t` stays the parametric
        // variable.
        let is_param = !(exclude_t && v == "t")
            && !BUILTIN_CONSTANTS.contains(&v.as_str())
            && ((v.len() == 1 && v.as_bytes()[0].is_ascii_lowercase() && v != "x" && v != "y")
                || GREEK_VARS.contains(&v.as_str()));
        if is_param && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// Desmos-style juxtaposition: split unknown multi-letter lowercase runs
/// into single-letter identifiers so implicit multiplication applies —
/// `gx` becomes `g*x`, `mx` becomes `m*x`.
///
/// Known names are never split: every built-in function (single-arg and
/// n-ary), the big operators, constants, and Greek-letter slider names.
/// The `d/dx` derivative denominator (the token right after `d /`) also
/// stays joined so the derivative grammar keeps seeing `dx`.
fn split_product_runs(toks: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(toks.len());
    for (i, tok) in toks.iter().enumerate() {
        if let TokenKind::Ident(name) = &tok.kind {
            let after_d_slash = i >= 2
                && matches!(toks[i - 1].kind, TokenKind::Slash)
                && matches!(&toks[i - 2].kind, TokenKind::Ident(d) if d == "d");
            if !after_d_slash
                && name.len() > 1
                && name.chars().all(|c| c.is_ascii_lowercase())
                && !is_known_ident(name)
            {
                for (k, c) in name.chars().enumerate() {
                    if k > 0 {
                        out.push(Token {
                            kind: TokenKind::Star,
                            pos: tok.pos,
                        });
                    }
                    out.push(Token {
                        kind: TokenKind::Ident(c.to_string()),
                        pos: tok.pos,
                    });
                }
                continue;
            }
        }
        out.push(tok.clone());
    }
    out
}

/// Names the product-run split must leave alone.
fn is_known_ident(name: &str) -> bool {
    FUNCTIONS.iter().any(|(n, _)| *n == name)
        || NARY.iter().any(|(n, _, _)| *n == name)
        || matches!(
            name,
            "sum" | "int" | "prod" | "pi" | "e" | "tau" | "theta" | "phi"
        )
        || GREEK_VARS.contains(&name)
}

/// M4: replace slider parameters with their current values (`Var` -> `Num`).
/// Names absent from `params` are left as-is (they evaluate to NaN until
/// set), so partial substitution is safe. M6: variables bound by an
/// enclosing `sum`/`int`/derivative are never substituted (a slider named
/// `k` does not leak into `sum(k=1..n, ...)`).
pub fn subst_params(expr: &Expr, params: &std::collections::HashMap<String, f64>) -> Expr {
    subst_inner(expr, params, &[])
}

fn subst_inner(
    expr: &Expr,
    params: &std::collections::HashMap<String, f64>,
    skip: &[&str],
) -> Expr {
    match expr {
        Expr::Num(n) => Expr::Num(*n),
        Expr::Var(n) => {
            // Bound variables and built-in constants are never substituted:
            // a stale parameter named `e` must not override Euler's number.
            if skip.contains(&n.as_str()) || BUILTIN_CONSTANTS.contains(&n.as_str()) {
                Expr::Var(n.clone())
            } else {
                params
                    .get(n)
                    .map_or_else(|| Expr::Var(n.clone()), |v| Expr::Num(*v))
            }
        }
        Expr::Neg(a) => Expr::Neg(Box::new(subst_inner(a, params, skip))),
        Expr::Add(a, b) => Expr::Add(
            Box::new(subst_inner(a, params, skip)),
            Box::new(subst_inner(b, params, skip)),
        ),
        Expr::Sub(a, b) => Expr::Sub(
            Box::new(subst_inner(a, params, skip)),
            Box::new(subst_inner(b, params, skip)),
        ),
        Expr::Mul(a, b) => Expr::Mul(
            Box::new(subst_inner(a, params, skip)),
            Box::new(subst_inner(b, params, skip)),
        ),
        Expr::Div(a, b) => Expr::Div(
            Box::new(subst_inner(a, params, skip)),
            Box::new(subst_inner(b, params, skip)),
        ),
        Expr::Pow(a, b) => Expr::Pow(
            Box::new(subst_inner(a, params, skip)),
            Box::new(subst_inner(b, params, skip)),
        ),
        Expr::Call(name, args) => Expr::Call(
            name.clone(),
            args.iter().map(|a| subst_inner(a, params, skip)).collect(),
        ),
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => Expr::Sum {
            var: var.clone(),
            from: Box::new(subst_inner(from, params, skip)),
            to: Box::new(subst_inner(to, params, skip)),
            body: Box::new({
                let mut nb: Vec<&str> = skip.to_vec();
                nb.push(var.as_str());
                subst_inner(body, params, &nb)
            }),
        },
        Expr::Integral {
            var,
            from,
            to,
            body,
        } => Expr::Integral {
            var: var.clone(),
            from: Box::new(subst_inner(from, params, skip)),
            to: Box::new(subst_inner(to, params, skip)),
            body: Box::new({
                let mut nb: Vec<&str> = skip.to_vec();
                nb.push(var.as_str());
                subst_inner(body, params, &nb)
            }),
        },
        Expr::Deriv { var, body, point } => Expr::Deriv {
            var: var.clone(),
            body: Box::new({
                let mut nb: Vec<&str> = skip.to_vec();
                nb.push(var.as_str());
                subst_inner(body, params, &nb)
            }),
            point: point
                .as_ref()
                .map(|p| Box::new(subst_inner(p, params, skip))),
        },
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => Expr::Prod {
            var: var.clone(),
            from: Box::new(subst_inner(from, params, skip)),
            to: Box::new(subst_inner(to, params, skip)),
            body: Box::new({
                let mut nb: Vec<&str> = skip.to_vec();
                nb.push(var.as_str());
                subst_inner(body, params, &nb)
            }),
        },
        Expr::Fact(a) => Expr::Fact(Box::new(subst_inner(a, params, skip))),
        Expr::Percent(a) => Expr::Percent(Box::new(subst_inner(a, params, skip))),
        Expr::ListLit(elems) => {
            Expr::ListLit(elems.iter().map(|e| subst_inner(e, params, skip)).collect())
        }
        Expr::Piecewise { branches, default } => Expr::Piecewise {
            branches: branches
                .iter()
                .map(|(cond, val)| {
                    (
                        Constraint {
                            checks: cond
                                .checks
                                .iter()
                                .map(|(l, op, r)| {
                                    (
                                        subst_inner(l, params, skip),
                                        *op,
                                        subst_inner(r, params, skip),
                                    )
                                })
                                .collect(),
                        },
                        subst_inner(val, params, skip),
                    )
                })
                .collect(),
            default: default
                .as_ref()
                .map(|d| Box::new(subst_inner(d, params, skip))),
        },
    }
}

/// M4: substitute slider parameters throughout a parsed curve form.
pub fn subst_params_kind(kind: &Parsed, params: &std::collections::HashMap<String, f64>) -> Parsed {
    match kind {
        Parsed::Explicit(e) => Parsed::Explicit(subst_params(e, params)),
        Parsed::Surface(e) => Parsed::Surface(subst_params(e, params)),
        Parsed::Implicit(e) => Parsed::Implicit(subst_params(e, params)),
        Parsed::Inequality(a, op, b) => {
            Parsed::Inequality(subst_params(a, params), *op, subst_params(b, params))
        }
        Parsed::Constrained(inner, c) => {
            // Restrictions carry their own comparisons — substitute there too.
            let checks = c
                .checks
                .iter()
                .map(|(lhs, op, rhs)| (subst_params(lhs, params), *op, subst_params(rhs, params)))
                .collect();
            Parsed::Constrained(
                Box::new(subst_params_kind(inner, params)),
                Constraint { checks },
            )
        }
        Parsed::Point(x, y) => Parsed::Point(subst_params(x, params), subst_params(y, params)),
        Parsed::Parametric(x, y) => {
            Parsed::Parametric(subst_params(x, params), subst_params(y, params))
        }
        Parsed::Domain(inner, lo, hi) => {
            Parsed::Domain(Box::new(subst_params_kind(inner, params)), *lo, *hi)
        }
        other => other.clone(),
    }
}

/// Depth limit for user-definition expansion. Exceeding it means a circular
/// definition (`g(x) = g(x) + 1`, `a = b` + `b = a`); we error instead of
/// looping — Desmos reports the same class of failure.
const DEF_DEPTH_LIMIT: u8 = 32;

/// Parse `input` as a bare expression — the right-hand side of a user-defined
/// variable (`a = 3`) or function body (`g(x) = x^2`).
pub fn parse_expression(input: &str) -> Result<Expr, ParseError> {
    let tokens = tokenize(input)?;
    parse_with(tokens, &[], input.len())
}

/// Substitute user-defined variables and functions into `e`.
///
/// - `vars`: variable name → expression (`a = 3`).
/// - `funcs`: function name → (parameter, body) (`g(x) = x^2`).
///
/// Binder names (`sum`/`prod`/`int`/`d/dx` indices, and function parameters
/// inside bodies) shadow definitions, so a sum index named `k` is never
/// replaced by a user variable `k`. Nested calls inline recursively;
/// circular definitions error instead of looping.
pub fn subst_defs(
    e: &Expr,
    vars: &std::collections::BTreeMap<String, Expr>,
    funcs: &std::collections::BTreeMap<String, (String, Expr)>,
) -> Result<Expr, ParseError> {
    sd(e, vars, funcs, &[], 0)
}

/// [`subst_defs`] over a whole curve form. Forms without expressions
/// (list, regression) pass through unchanged.
pub fn subst_defs_kind(
    kind: &Parsed,
    vars: &std::collections::BTreeMap<String, Expr>,
    funcs: &std::collections::BTreeMap<String, (String, Expr)>,
) -> Result<Parsed, ParseError> {
    let empty: Vec<String> = Vec::new();
    Ok(match kind {
        Parsed::Explicit(e) => Parsed::Explicit(sd(e, vars, funcs, &empty, 0)?),
        Parsed::Surface(e) => Parsed::Surface(sd(e, vars, funcs, &empty, 0)?),
        Parsed::Point(x, y) => Parsed::Point(
            sd(x, vars, funcs, &empty, 0)?,
            sd(y, vars, funcs, &empty, 0)?,
        ),
        Parsed::PointList(pts) => Parsed::PointList(
            pts.iter()
                .map(|(x, y)| {
                    Ok((
                        sd(x, vars, funcs, &empty, 0)?,
                        sd(y, vars, funcs, &empty, 0)?,
                    ))
                })
                .collect::<Result<Vec<_>, ParseError>>()?,
        ),
        Parsed::Polar(e) => Parsed::Polar(sd(e, vars, funcs, &empty, 0)?),
        Parsed::Parametric(x, y) => Parsed::Parametric(
            sd(x, vars, funcs, &empty, 0)?,
            sd(y, vars, funcs, &empty, 0)?,
        ),
        Parsed::Domain(inner, lo, hi) => {
            Parsed::Domain(Box::new(subst_defs_kind(inner, vars, funcs)?), *lo, *hi)
        }
        Parsed::Implicit(e) => Parsed::Implicit(sd(e, vars, funcs, &empty, 0)?),
        Parsed::Inequality(l, op, r) => Parsed::Inequality(
            sd(l, vars, funcs, &empty, 0)?,
            *op,
            sd(r, vars, funcs, &empty, 0)?,
        ),
        Parsed::Constrained(inner, c) => {
            // Restriction comparisons carry their own expressions — resolve
            // definitions inside the checks too.
            let checks = c
                .checks
                .iter()
                .map(|(lhs, op, rhs)| {
                    Ok((
                        sd(lhs, vars, funcs, &empty, 0)?,
                        *op,
                        sd(rhs, vars, funcs, &empty, 0)?,
                    ))
                })
                .collect::<Result<Vec<_>, ParseError>>()?;
            Parsed::Constrained(
                Box::new(subst_defs_kind(inner, vars, funcs)?),
                Constraint { checks },
            )
        }
        other => other.clone(),
    })
}

/// Recursive definition substitution. `binds` are binder names in scope
/// (sum/product/integral indices, derivative variables) that shadow `vars`.
fn sd(
    e: &Expr,
    vars: &std::collections::BTreeMap<String, Expr>,
    funcs: &std::collections::BTreeMap<String, (String, Expr)>,
    binds: &[String],
    depth: u8,
) -> Result<Expr, ParseError> {
    if depth > DEF_DEPTH_LIMIT {
        return Err(ParseError {
            message: "circular definition".into(),
            position: 0,
        });
    }
    let d = depth + 1;
    Ok(match e {
        Expr::Num(n) => Expr::Num(*n),
        Expr::Var(name) => {
            if binds.iter().any(|b| b == name) {
                e.clone()
            } else if let Some(v) = vars.get(name) {
                sd(v, vars, funcs, binds, d)?
            } else {
                e.clone()
            }
        }
        Expr::Neg(a) => Expr::Neg(Box::new(sd(a, vars, funcs, binds, depth)?)),
        Expr::Add(a, b) => Expr::Add(
            Box::new(sd(a, vars, funcs, binds, depth)?),
            Box::new(sd(b, vars, funcs, binds, depth)?),
        ),
        Expr::Sub(a, b) => Expr::Sub(
            Box::new(sd(a, vars, funcs, binds, depth)?),
            Box::new(sd(b, vars, funcs, binds, depth)?),
        ),
        Expr::Mul(a, b) => Expr::Mul(
            Box::new(sd(a, vars, funcs, binds, depth)?),
            Box::new(sd(b, vars, funcs, binds, depth)?),
        ),
        Expr::Div(a, b) => Expr::Div(
            Box::new(sd(a, vars, funcs, binds, depth)?),
            Box::new(sd(b, vars, funcs, binds, depth)?),
        ),
        Expr::Pow(a, b) => Expr::Pow(
            Box::new(sd(a, vars, funcs, binds, depth)?),
            Box::new(sd(b, vars, funcs, binds, depth)?),
        ),
        Expr::Call(name, args) => {
            let args2: Vec<Expr> = args
                .iter()
                .map(|a| sd(a, vars, funcs, binds, depth))
                .collect::<Result<_, _>>()?;
            if let Some((param, body)) = funcs.get(name.as_str()) {
                // User functions are defined with exactly one parameter
                // (`name(param) = rhs`), so a call with any other arity is
                // an error — never silently drop extra args or accept an
                // empty call.
                if args2.len() != 1 {
                    return Err(ParseError {
                        message: format!("function '{name}' takes 1 argument"),
                        position: 0,
                    });
                }
                // Capture-avoiding substitution: the argument is evaluated
                // in the CALLER's scope, so every name it references must
                // not be captured by a binder in the body. Rename those
                // binders to fresh `#`-prefixed names first, then
                // substitute against an EMPTY caller-binder scope: only
                // binders written inside the body shadow the parameter
                // (`sp` tracks those itself), so a caller-local variable of
                // the same name no longer blocks the substitution
                // (`int(g(2), x, 0, 1)` with `g(x)=x^2` is 4, not x^2).
                let mut captures = Vec::new();
                collect_ref_names(&args2[0], &mut captures);
                let mut renames = Vec::new();
                let body = rename_captures(body, &captures, &mut renames);
                let inlined = sp(&body, param, &args2[0], &[]);
                return sd(&inlined, vars, funcs, binds, d);
            }
            // Not a user function: a call on a variable name reads as
            // multiplication — `g(x)` with `g = 9.8` is g*x, and
            // single-letter/Greek names (`a(x+1)` on slider `a`) are
            // products too. Multi-letter unknown names stay Call nodes:
            // a function defined later still resolves on refresh, and
            // undefined ones evaluate to NaN.
            if args2.len() == 1 {
                let is_letter = GREEK_VARS.contains(&name.as_str())
                    || (name.chars().count() == 1
                        && name.as_bytes()[0].is_ascii_lowercase()
                        && name != "y");
                let base = vars
                    .get(name.as_str())
                    .cloned()
                    .or_else(|| is_letter.then(|| Expr::Var(name.clone())));
                if let Some(base) = base {
                    let arg = args2.into_iter().next().expect("length checked");
                    let mul = Expr::Mul(Box::new(base), Box::new(arg));
                    return sd(&mul, vars, funcs, binds, d);
                }
            }
            Expr::Call(name.clone(), args2)
        }
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => {
            let binds2 = push_bind(binds, var);
            Expr::Sum {
                var: var.clone(),
                from: Box::new(sd(from, vars, funcs, binds, depth)?),
                to: Box::new(sd(to, vars, funcs, binds, depth)?),
                body: Box::new(sd(body, vars, funcs, &binds2, depth)?),
            }
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            let binds2 = push_bind(binds, var);
            Expr::Prod {
                var: var.clone(),
                from: Box::new(sd(from, vars, funcs, binds, depth)?),
                to: Box::new(sd(to, vars, funcs, binds, depth)?),
                body: Box::new(sd(body, vars, funcs, &binds2, depth)?),
            }
        }
        Expr::Integral {
            var,
            body,
            from,
            to,
        } => {
            let binds2 = push_bind(binds, var);
            Expr::Integral {
                var: var.clone(),
                body: Box::new(sd(body, vars, funcs, &binds2, depth)?),
                from: Box::new(sd(from, vars, funcs, binds, depth)?),
                to: Box::new(sd(to, vars, funcs, binds, depth)?),
            }
        }
        Expr::Deriv { var, body, point } => {
            let binds2 = push_bind(binds, var);
            Expr::Deriv {
                var: var.clone(),
                body: Box::new(sd(body, vars, funcs, &binds2, depth)?),
                point: match point {
                    Some(p) => Some(Box::new(sd(p, vars, funcs, binds, depth)?)),
                    None => None,
                },
            }
        }
        Expr::Fact(a) => Expr::Fact(Box::new(sd(a, vars, funcs, binds, depth)?)),
        Expr::Percent(a) => Expr::Percent(Box::new(sd(a, vars, funcs, binds, depth)?)),
        Expr::ListLit(items) => Expr::ListLit(
            items
                .iter()
                .map(|i| sd(i, vars, funcs, binds, depth))
                .collect::<Result<_, _>>()?,
        ),
        Expr::Piecewise { branches, default } => {
            let mut out_branches = Vec::with_capacity(branches.len());
            for (cond, val) in branches {
                let mut checks = Vec::with_capacity(cond.checks.len());
                for (l, op, r) in &cond.checks {
                    checks.push((
                        sd(l, vars, funcs, binds, depth)?,
                        *op,
                        sd(r, vars, funcs, binds, depth)?,
                    ));
                }
                out_branches.push((Constraint { checks }, sd(val, vars, funcs, binds, depth)?));
            }
            let out_default = match default {
                Some(d) => Some(Box::new(sd(d, vars, funcs, binds, depth)?)),
                None => None,
            };
            Expr::Piecewise {
                branches: out_branches,
                default: out_default,
            }
        }
    })
}

/// Every name `expr` references: variable references (whether or not an
/// enclosing binder happens to bind them — a reference the argument makes
/// to an outer binder is exactly what must not be captured by the body)
/// and call targets. Used to pick which body binders to rename before
/// inlining a user-function call.
fn collect_ref_names(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Num(_) => {}
        Expr::Var(name) => out.push(name.clone()),
        Expr::Neg(a) => collect_ref_names(a, out),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) | Expr::Pow(a, b) => {
            collect_ref_names(a, out);
            collect_ref_names(b, out);
        }
        Expr::Call(name, args) => {
            out.push(name.clone());
            for a in args {
                collect_ref_names(a, out);
            }
        }
        Expr::ListLit(items) => {
            for it in items {
                collect_ref_names(it, out);
            }
        }
        Expr::Piecewise { branches, default } => {
            for (cond, expr) in branches {
                for (lhs, _, rhs) in &cond.checks {
                    collect_ref_names(lhs, out);
                    collect_ref_names(rhs, out);
                }
                collect_ref_names(expr, out);
            }
            if let Some(d) = default {
                collect_ref_names(d, out);
            }
        }
        Expr::Sum { from, to, body, .. } | Expr::Prod { from, to, body, .. } => {
            collect_ref_names(from, out);
            collect_ref_names(to, out);
            collect_ref_names(body, out);
        }
        Expr::Integral { from, to, body, .. } => {
            collect_ref_names(from, out);
            collect_ref_names(to, out);
            collect_ref_names(body, out);
        }
        Expr::Deriv { body, .. } => collect_ref_names(body, out),
        Expr::Fact(a) | Expr::Percent(a) => collect_ref_names(a, out),
    }
}

/// Alpha-rename the binders in `expr` whose names appear in `captures` to
/// fresh `#`-prefixed names (references to them rename along), so an
/// expression substituted into the body cannot have its own references
/// captured by a body binder (`sum(k=1..3, g(k))` with `g(x)=sum(k=1..2, x)`
/// must not let the body's `k` swallow the argument's `k`). `#` is not
/// producible by the parser and `param_names` ignores names longer than one
/// character, so fresh binders never collide with user input or become
/// sliders. Non-capturing binders get an identity rename so inner
/// references still resolve through the same scope stack.
fn rename_captures(expr: &Expr, captures: &[String], renames: &mut Vec<(String, String)>) -> Expr {
    match expr {
        Expr::Num(_) => expr.clone(),
        Expr::Var(name) => match renames.iter().rev().find(|(old, _)| old == name) {
            Some((_, fresh)) => Expr::Var(fresh.clone()),
            None => Expr::Var(name.clone()),
        },
        Expr::Neg(a) => Expr::Neg(Box::new(rename_captures(a, captures, renames))),
        Expr::Add(a, b) => Expr::Add(
            Box::new(rename_captures(a, captures, renames)),
            Box::new(rename_captures(b, captures, renames)),
        ),
        Expr::Sub(a, b) => Expr::Sub(
            Box::new(rename_captures(a, captures, renames)),
            Box::new(rename_captures(b, captures, renames)),
        ),
        Expr::Mul(a, b) => Expr::Mul(
            Box::new(rename_captures(a, captures, renames)),
            Box::new(rename_captures(b, captures, renames)),
        ),
        Expr::Div(a, b) => Expr::Div(
            Box::new(rename_captures(a, captures, renames)),
            Box::new(rename_captures(b, captures, renames)),
        ),
        Expr::Pow(a, b) => Expr::Pow(
            Box::new(rename_captures(a, captures, renames)),
            Box::new(rename_captures(b, captures, renames)),
        ),
        Expr::Call(name, args) => Expr::Call(
            name.clone(),
            args.iter()
                .map(|a| rename_captures(a, captures, renames))
                .collect(),
        ),
        Expr::ListLit(items) => Expr::ListLit(
            items
                .iter()
                .map(|it| rename_captures(it, captures, renames))
                .collect(),
        ),
        Expr::Piecewise { branches, default } => Expr::Piecewise {
            branches: branches
                .iter()
                .map(|(cond, expr)| {
                    let checks = cond
                        .checks
                        .iter()
                        .map(|(l, op, r)| {
                            (
                                rename_captures(l, captures, renames),
                                *op,
                                rename_captures(r, captures, renames),
                            )
                        })
                        .collect();
                    (
                        Constraint { checks },
                        rename_captures(expr, captures, renames),
                    )
                })
                .collect(),
            default: default
                .as_ref()
                .map(|d| Box::new(rename_captures(d, captures, renames))),
        },
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => {
            let from2 = rename_captures(from, captures, renames);
            let to2 = rename_captures(to, captures, renames);
            let fresh = if captures.iter().any(|c| c == var) {
                format!("#{var}")
            } else {
                var.clone()
            };
            renames.push((var.clone(), fresh.clone()));
            let body2 = rename_captures(body, captures, renames);
            renames.pop();
            Expr::Sum {
                var: fresh,
                from: Box::new(from2),
                to: Box::new(to2),
                body: Box::new(body2),
            }
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            let from2 = rename_captures(from, captures, renames);
            let to2 = rename_captures(to, captures, renames);
            let fresh = if captures.iter().any(|c| c == var) {
                format!("#{var}")
            } else {
                var.clone()
            };
            renames.push((var.clone(), fresh.clone()));
            let body2 = rename_captures(body, captures, renames);
            renames.pop();
            Expr::Prod {
                var: fresh,
                from: Box::new(from2),
                to: Box::new(to2),
                body: Box::new(body2),
            }
        }
        Expr::Integral {
            var,
            from,
            to,
            body,
        } => {
            let from2 = rename_captures(from, captures, renames);
            let to2 = rename_captures(to, captures, renames);
            let fresh = if captures.iter().any(|c| c == var) {
                format!("#{var}")
            } else {
                var.clone()
            };
            renames.push((var.clone(), fresh.clone()));
            let body2 = rename_captures(body, captures, renames);
            renames.pop();
            Expr::Integral {
                var: fresh,
                from: Box::new(from2),
                to: Box::new(to2),
                body: Box::new(body2),
            }
        }
        Expr::Deriv { var, body, .. } => {
            let fresh = if captures.iter().any(|c| c == var) {
                format!("#{var}")
            } else {
                var.clone()
            };
            renames.push((var.clone(), fresh.clone()));
            let body2 = rename_captures(body, captures, renames);
            renames.pop();
            Expr::Deriv {
                var: fresh,
                body: Box::new(body2),
                // Definitions are pre-application: no evaluation point yet.
                // `sp` attaches one when the function is called.
                point: None,
            }
        }
        Expr::Fact(a) => Expr::Fact(Box::new(rename_captures(a, captures, renames))),
        Expr::Percent(a) => Expr::Percent(Box::new(rename_captures(a, captures, renames))),
    }
}

fn push_bind(binds: &[String], name: &str) -> Vec<String> {
    let mut b = binds.to_vec();
    b.push(name.to_string());
    b
}

/// Replace the parameter `param` with `arg` inside a function body,
/// respecting binders in the body (a `sum(k=..)` index named like the
/// parameter shadows it). Infallible: pure structural replacement.
fn sp(e: &Expr, param: &str, arg: &Expr, binds: &[String]) -> Expr {
    match e {
        Expr::Var(name) => {
            if name == param && !binds.iter().any(|b| b == name) {
                arg.clone()
            } else {
                e.clone()
            }
        }
        Expr::Num(n) => Expr::Num(*n),
        Expr::Neg(a) => Expr::Neg(Box::new(sp(a, param, arg, binds))),
        Expr::Add(a, b) => Expr::Add(
            Box::new(sp(a, param, arg, binds)),
            Box::new(sp(b, param, arg, binds)),
        ),
        Expr::Sub(a, b) => Expr::Sub(
            Box::new(sp(a, param, arg, binds)),
            Box::new(sp(b, param, arg, binds)),
        ),
        Expr::Mul(a, b) => Expr::Mul(
            Box::new(sp(a, param, arg, binds)),
            Box::new(sp(b, param, arg, binds)),
        ),
        Expr::Div(a, b) => Expr::Div(
            Box::new(sp(a, param, arg, binds)),
            Box::new(sp(b, param, arg, binds)),
        ),
        Expr::Pow(a, b) => Expr::Pow(
            Box::new(sp(a, param, arg, binds)),
            Box::new(sp(b, param, arg, binds)),
        ),
        Expr::Call(name, args) => Expr::Call(
            name.clone(),
            args.iter().map(|a| sp(a, param, arg, binds)).collect(),
        ),
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => {
            let binds2 = push_bind(binds, var);
            Expr::Sum {
                var: var.clone(),
                from: Box::new(sp(from, param, arg, binds)),
                to: Box::new(sp(to, param, arg, binds)),
                body: Box::new(sp(body, param, arg, &binds2)),
            }
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            let binds2 = push_bind(binds, var);
            Expr::Prod {
                var: var.clone(),
                from: Box::new(sp(from, param, arg, binds)),
                to: Box::new(sp(to, param, arg, binds)),
                body: Box::new(sp(body, param, arg, &binds2)),
            }
        }
        Expr::Integral {
            var,
            body,
            from,
            to,
        } => {
            let binds2 = push_bind(binds, var);
            Expr::Integral {
                var: var.clone(),
                body: Box::new(sp(body, param, arg, &binds2)),
                from: Box::new(sp(from, param, arg, binds)),
                to: Box::new(sp(to, param, arg, binds)),
            }
        }
        Expr::Deriv { var, body, .. } => {
            let binds2 = push_bind(binds, var);
            // A derivative taken w.r.t. the function's own parameter is a
            // function generator: `g(x) = d/dx(x^2)` means "the derivative,
            // evaluated at the argument". The capture-avoidance rename
            // detaches the variable from its value, so carry the argument
            // in the node (Deriv::point) instead of relying on the env.
            let point = if var == param || *var == format!("#{param}") {
                Some(Box::new(arg.clone()))
            } else {
                None
            };
            Expr::Deriv {
                var: var.clone(),
                body: Box::new(sp(body, param, arg, &binds2)),
                point,
            }
        }
        Expr::Fact(a) => Expr::Fact(Box::new(sp(a, param, arg, binds))),
        Expr::Percent(a) => Expr::Percent(Box::new(sp(a, param, arg, binds))),
        Expr::ListLit(items) => {
            Expr::ListLit(items.iter().map(|i| sp(i, param, arg, binds)).collect())
        }
        Expr::Piecewise { branches, default } => Expr::Piecewise {
            branches: branches
                .iter()
                .map(|(cond, val)| {
                    let checks = cond
                        .checks
                        .iter()
                        .map(|(l, op, r)| (sp(l, param, arg, binds), *op, sp(r, param, arg, binds)))
                        .collect();
                    (Constraint { checks }, sp(val, param, arg, binds))
                })
                .collect(),
            default: default.as_ref().map(|d| Box::new(sp(d, param, arg, binds))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(input: &str) -> Expr {
        parse(input).unwrap_or_else(|e| panic!("parse '{input}' failed: {e}"))
    }

    fn eval_at(input: &str, x: f64) -> f64 {
        eval(&parse_ok(input), x)
    }

    fn check(input: &str, x: f64, expected: f64) {
        let got = eval_at(input, x);
        assert!(
            (got - expected).abs() < 1e-9,
            "'{input}' @ {x}: expected {expected}, got {got}"
        );
    }

    fn check_err(input: &str) {
        let err = parse(input).unwrap_err();
        assert!(!err.message.is_empty());
    }

    #[test]
    fn deep_nesting_is_rejected_not_fatal() {
        // Stress testing (Dec 2026): recursive descent overflowed the stack
        // at ~3.3k `sin(` levels, ~8.3k paren levels and ~4.2k unary-negation
        // levels — SIGSEGV/SIGABRT, uncatchable. Token counts here stay
        // under `MAX_TOKENS` so the depth guard is what fires.
        let deep_sin = "sin(".repeat(2_000) + "x" + &")".repeat(2_000);
        check_err(&deep_sin);
        let deep_paren = "(".repeat(3_000) + "x" + &")".repeat(3_000);
        check_err(&deep_paren);
        let deep_neg = "-".repeat(2_000) + "x";
        check_err(&deep_neg);
    }

    #[test]
    fn oversized_expressions_are_rejected_not_fatal() {
        // Long flat chains parse iteratively but overflow the recursive
        // evaluator (~50k terms), pretty-printer (~16k) and drop glue
        // (~200k) downstream; the token cap keeps all of those inside.
        let chain = "x".to_string() + &"+x".repeat(100_000);
        check_err(&chain);
        // A flat chain's tree is as deep as the chain is long, and every
        // recursive consumer (eval, pretty-print, drop) pays stack per
        // level — a 1000-term chain overflowed the debug pretty-printer
        // on SVG export (review, Dec 2026), so MAX_EXPR_DEPTH rejects
        // deep trees at parse time instead.
        let deep_chain = "x".to_string() + &"+x".repeat(1_000);
        check_err(&deep_chain);
        // The guards must not bite real input: far past anything a human
        // types, still fine.
        let ok_chain = "x".to_string() + &"+x".repeat(200);
        assert!(parse(&ok_chain).is_ok());
        let ok_nested = "sin(".repeat(50) + "x" + &")".repeat(50);
        assert!(parse(&ok_nested).is_ok());
    }

    #[test]
    fn arithmetic_precedence() {
        check("2+3", 0.0, 5.0);
        check("2+3*4", 0.0, 14.0);
        check("3*4+2", 0.0, 14.0);
        check("(2+3)*4", 0.0, 20.0);
        check("2*3+4*5", 0.0, 26.0);
        check("6/2", 0.0, 3.0);
        check("6/2/3", 0.0, 1.0); // left-associative
        check("2-3-4", 0.0, -5.0); // left-associative
        check("100-10*5+3", 0.0, 53.0);
    }

    #[test]
    fn exponentiation_rules() {
        check("2^3", 0.0, 8.0);
        check("2^3^2", 0.0, 512.0); // right-associative
        check("2^-1", 0.0, 0.5);
        check("-2^2", 0.0, -4.0); // -(2^2), not (-2)^2
        check("-x^2", 3.0, -9.0);
        check("(-x)^2", 3.0, 9.0);
        check("x^2", -3.0, 9.0);
        check("2^x", 10.0, 1024.0);
        check("e^2", 0.0, (std::f64::consts::E).powi(2));
        check("pi^2", 0.0, std::f64::consts::PI * std::f64::consts::PI);
    }

    #[test]
    fn unary_and_signs() {
        check("2*-3", 0.0, -6.0);
        check("-(2+3)", 0.0, -5.0);
        check("+3", 0.0, 3.0); // unary plus is identity
        check("2+-3", 0.0, -1.0);
        check("-x", 5.0, -5.0);
        check("--3", 0.0, 3.0);
    }

    #[test]
    fn implicit_multiplication() {
        check("2x", 3.0, 6.0);
        check("2(x+1)", 2.0, 6.0);
        check("(x+1)(x-1)", 3.0, 8.0);
        check("(2)(3)", 0.0, 6.0);
        check("x(x+1)", 3.0, 12.0);
        check("3(x)", 4.0, 12.0);
        check("2pi", 0.0, 2.0 * std::f64::consts::PI);
        check("pi x", 2.0, 2.0 * std::f64::consts::PI);
        check(
            "x sin(x)",
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        );
        check("sin(x)cos(x)", std::f64::consts::FRAC_PI_4, 0.5);
        check("sin(x)^2", std::f64::consts::FRAC_PI_2, 1.0);
        check("2x^2", 3.0, 18.0); // 2*(x^2), implicit-mul looser than ^
        check("pi(x)", 2.0, 2.0 * std::f64::consts::PI); // constant*paren is mul
        check("e(x)", 3.0, 3.0 * std::f64::consts::E);
    }

    #[test]
    fn functions_all() {
        check("sin(0)", 0.0, 0.0);
        check("cos(0)", 0.0, 1.0);
        check("tan(0)", 0.0, 0.0);
        check("exp(0)", 0.0, 1.0);
        check("ln(1)", 0.0, 0.0);
        check("ln(e)", 0.0, 1.0);
        check("log(100)", 0.0, 2.0);
        check("log(1000)", 0.0, 3.0);
        check("sqrt(4)", 0.0, 2.0);
        check("sqrt(x)", 9.0, 3.0);
        check("abs(-3)", 0.0, 3.0);
        check("abs(x)", -5.0, 5.0);
        check("floor(2.7)", 0.0, 2.0);
        check("floor(-x)", 2.5, -3.0);
        check("ceil(2.1)", 0.0, 3.0);
        check("ceil(-x)", 2.5, -2.0);
        check("asin(1)", 0.0, std::f64::consts::FRAC_PI_2);
        check("acos(1)", 0.0, 0.0);
        check("atan(0)", 0.0, 0.0);
        check("sin(x)", std::f64::consts::PI, 0.0); // sin(pi) ~ 1.2e-16
        check("sin(pi/2)", 0.0, 1.0); // pi/2 via implicit-mul
        check("cos(pi)", 0.0, -1.0);
    }

    #[test]
    fn special_values() {
        assert!(eval_at("1/x", 0.0).is_infinite(), "1/0 -> inf");
        assert!(eval_at("sqrt(-1)", 0.0).is_nan(), "sqrt(-1) -> NaN");
        assert!(eval_at("ln(-1)", 0.0).is_nan(), "ln(-1) -> NaN");
        assert!(eval_at("ln(0)", 0.0).is_infinite(), "ln(0) -> -inf");
        assert!((eval_at("0.5+0.25", 0.0) - 0.75).abs() < 1e-12);
        assert!((eval_at(".5+.25", 0.0) - 0.75).abs() < 1e-12);
        check("0.5x", 2.0, 1.0);
    }

    #[test]
    fn parse_tree_shapes() {
        // 2+3*4 -> Add(2, Mul(3, 4))
        let expr = parse_ok("2+3*4");
        assert_eq!(
            expr,
            Expr::Add(
                Box::new(Expr::Num(2.0)),
                Box::new(Expr::Mul(
                    Box::new(Expr::Num(3.0)),
                    Box::new(Expr::Num(4.0))
                ))
            )
        );
        // 2^3^2 -> Pow(2, Pow(3, 2)) (right-assoc)
        let expr = parse_ok("2^3^2");
        assert_eq!(
            expr,
            Expr::Pow(
                Box::new(Expr::Num(2.0)),
                Box::new(Expr::Pow(
                    Box::new(Expr::Num(3.0)),
                    Box::new(Expr::Num(2.0))
                ))
            )
        );
        // -x^2 -> Neg(Pow(x, 2))
        let expr = parse_ok("-x^2");
        assert_eq!(
            expr,
            Expr::Neg(Box::new(Expr::Pow(
                Box::new(Expr::Var("x".into())),
                Box::new(Expr::Num(2.0))
            )))
        );
        // 2x -> Mul(2, x) via implicit multiplication
        let expr = parse_ok("2x");
        assert_eq!(
            expr,
            Expr::Mul(Box::new(Expr::Num(2.0)), Box::new(Expr::Var("x".into())))
        );
        // sin(x) -> Call
        let expr = parse_ok("sin(x)");
        assert_eq!(expr, Expr::Call("sin".into(), vec![Expr::Var("x".into())]));
    }

    #[test]
    fn error_cases() {
        let bad = [
            "",         // empty
            "   ",      // whitespace only
            "2+",       // missing operand
            "*2",       // leading operator
            "x^",       // missing exponent
            "sin",      // bare function name -> unknown identifier
            "sin()",    // missing argument
            "Foo",      // unknown identifier (lowercase runs split into products)
            "y",        // bare y is not a variable (use y = f(x))
            "(x+1",     // missing closing paren
            "x+)",      // stray closing paren
            "sin()",    // empty argument list
            "sin(x,y)", // arity: functions take exactly 1 argument
            "@)",       // invalid character
            "2 ** 3",   // double operator
            "2+-",      // dangling unary minus
            "((",       // unclosed parens
            "1+",       // missing operand
            "abs",      // bare function name
            "x @ 2",    // invalid character
            "2..3+)",   // malformed
            "log(,)",   // empty first argument
        ];
        for input in bad {
            check_err(input);
        }
        assert!(bad.len() >= 20, "corpus must stay at 20+ error cases");
    }

    #[test]
    fn error_positions_point_at_the_problem() {
        // "2+" — error at end of input (position 2)
        let err = parse("2+").unwrap_err();
        assert_eq!(err.position, 2);
        // "x @ 2" — invalid char at position 2
        let err = parse("x @ 2").unwrap_err();
        assert_eq!(err.position, 2);
        // "(2+" — unexpected end of input at position 3
        let err = parse("(2+").unwrap_err();
        assert_eq!(err.position, 3);
    }

    #[test]
    fn display_shows_message_and_position() {
        let err = parse("2+").unwrap_err();
        let text = err.to_string();
        assert!(text.contains("unexpected end of input"), "{text}");
        assert!(text.contains("position 2"), "{text}");
    }

    // ---- M2: curve forms (parse_curve) ----

    fn curve(input: &str) -> Parsed {
        parse_curve(input).unwrap_or_else(|e| panic!("parse_curve '{input}' failed: {e}"))
    }

    #[test]
    fn explicit_forms() {
        // Bare f(x) and y = f(x) both parse as Explicit, identically.
        assert_eq!(curve("x^2"), Parsed::Explicit(parse_ok("x^2")));
        assert_eq!(curve("y=x^2"), Parsed::Explicit(parse_ok("x^2")));
        assert_eq!(curve(" y = sin(x) "), Parsed::Explicit(parse_ok("sin(x)")));
        // The y-prefix accepts everything bare does.
        assert_eq!(curve("y=1/x"), Parsed::Explicit(parse_ok("1/x")));
    }

    #[test]
    fn polar_forms() {
        let Parsed::Polar(expr) = curve("r=cos(theta)") else {
            panic!("expected polar")
        };
        assert_eq!(
            expr,
            Expr::Call("cos".into(), vec![Expr::Var("theta".into())])
        );
        // theta works through arithmetic and implicit multiplication.
        let Parsed::Polar(expr) = curve("r = 2theta + pi") else {
            panic!("expected polar")
        };
        let th = std::f64::consts::FRAC_PI_2;
        let got = eval_var(&expr, "theta", th);
        assert!((got - (2.0 * th + std::f64::consts::PI)).abs() < 1e-12);
    }

    #[test]
    fn point_forms() {
        assert_eq!(
            curve("(2, 3)"),
            Parsed::Point(Expr::Num(2.0), Expr::Num(3.0))
        );
        assert_eq!(
            curve("(pi, -e)"),
            Parsed::Point(
                Expr::Var("pi".into()),
                Expr::Neg(Box::new(Expr::Var("e".into())))
            )
        );
        // Expressions over constants are fine.
        let Parsed::Point(a, b) = curve("(1+1, 2*3)") else {
            panic!("expected point")
        };
        assert_eq!(eval(&a, 0.0), 2.0);
        assert_eq!(eval(&b, 0.0), 6.0);
    }

    #[test]
    fn parametric_forms() {
        // The M2 acceptance curve: a circle.
        let Parsed::Parametric(x, y) = curve("(cos(t), sin(t))") else {
            panic!("expected parametric")
        };
        assert_eq!(x, Expr::Call("cos".into(), vec![Expr::Var("t".into())]));
        assert_eq!(y, Expr::Call("sin".into(), vec![Expr::Var("t".into())]));
        // One side may be constant while the other is in t.
        assert!(matches!(curve("(2, t)"), Parsed::Parametric(_, _)));
        // Polynomial parametric works too.
        let Parsed::Parametric(x, y) = curve("(t, t^2)") else {
            panic!("expected parametric")
        };
        assert_eq!(eval_var(&x, "t", 2.5), 2.5);
        assert_eq!(eval_var(&y, "t", 2.5), 6.25);
    }

    #[test]
    fn tuple_slider_params() {
        // Slider parameters are allowed inside point/parametric tuples.
        let kind = curve("(a, a^2)");
        assert!(matches!(kind, Parsed::Point(..)), "expected point");
        assert_eq!(param_names(&kind), vec!["a".to_string()]);
        // Greek-letter parameters work the same way.
        let kind = curve("(alpha, alpha^2)");
        assert!(matches!(kind, Parsed::Point(..)));
        assert_eq!(param_names(&kind), vec!["alpha".to_string()]);
        // Parametric: sliders are exposed, but `t` never becomes one.
        let kind = curve("(a*cos(t), b*sin(t))");
        assert!(
            matches!(kind, Parsed::Parametric(..)),
            "expected parametric"
        );
        assert_eq!(
            param_names(&kind),
            vec!["a".to_string(), "b".to_string()],
            "t must not become a slider parameter"
        );
        // Constrained parametric unwraps to the same parameter set.
        let kind = curve("(a*cos(t), b*sin(t)) {t>=0}");
        assert!(matches!(kind, Parsed::Constrained(..)));
        assert_eq!(param_names(&kind), vec!["a".to_string(), "b".to_string()]);
        // Plain circles keep no parameters.
        let kind = curve("(cos(t), sin(t))");
        assert!(matches!(kind, Parsed::Parametric(..)));
        assert!(param_names(&kind).is_empty());
        // Constant-only tuples still parse with no parameters.
        let kind = curve("(2, 3)");
        assert!(matches!(kind, Parsed::Point(..)));
        assert!(param_names(&kind).is_empty());
        // The old validation still holds: x/y and unknown multi-letter
        // names are rejected.
        assert!(parse_curve("(x, 2)").is_err());
        assert!(parse_curve("(2, x)").is_err());
        assert!(parse_curve("(2, theta)").is_err());
    }

    #[test]
    fn builtin_constants_are_not_sliders() {
        // Regression: `e` was slider-eligible (single lowercase letter),
        // so `e^x` created a slider defaulting to 1 and plotted 1^x.
        for expr in ["e^x", "ln(e)", "e*x", "2^e"] {
            let kind = curve(expr);
            assert!(
                !param_names(&kind).contains(&"e".to_string()),
                "{expr} made `e` a slider: {:?}",
                param_names(&kind)
            );
        }
        // pi/tau were already multi-letter, but guard them too.
        let kind = curve("sin(pi*x) + tau*x");
        assert!(param_names(&kind).is_empty());
        // A stale parameter map (e.g. a hand-edited session) must not
        // substitute over the built-in constants.
        let mut params = std::collections::HashMap::new();
        params.insert("e".to_string(), 7.0);
        params.insert("pi".to_string(), 3.0);
        let e = parse_expression("e^x").unwrap();
        let sub = subst_params(&e, &params);
        assert!(
            (eval(&sub, 1.0) - std::f64::consts::E).abs() < 1e-12,
            "stale param `e` overrode Euler's number"
        );
        let ln_e = parse_expression("ln(e)").unwrap();
        assert!((eval(&ln_e, 0.0) - 1.0).abs() < 1e-12);
        // Real sliders still substitute.
        params.insert("a".to_string(), 2.5);
        let ax = parse_expression("a*x").unwrap();
        assert!((eval(&subst_params(&ax, &params), 2.0) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn curve_form_errors() {
        let bad = [
            "(x, 2)",     // x is not allowed in tuples
            "(2, x)",     // ditto
            "(2, theta)", // theta is polar-only
            "r=x",        // x is not a polar variable
            "r=t",        // t is not a polar variable
            "y=theta",    // theta is not an explicit variable
            "r =",        // empty rhs
            "(1, 2, 3)",  // three parts
            "(1,2)x",     // trailing input after tuple
        ];
        for input in bad {
            let err = parse_curve(input).unwrap_err();
            assert!(!err.message.is_empty(), "'{input}': empty error message");
        }
    }

    #[test]
    fn bare_paren_expression_still_explicit() {
        // (x+1)(x-1) has no comma: implicit multiplication, not a tuple.
        assert!(matches!(curve("(x+1)(x-1)"), Parsed::Explicit(_)));
        // (2) is just a parenthesized number.
        assert!(matches!(curve("(2)"), Parsed::Explicit(_)));
    }

    #[test]
    fn eval_var_substitutes_named_variables() {
        let Parsed::Polar(expr) = curve("r=cos(theta)") else {
            panic!("expected polar")
        };
        assert!((eval_var(&expr, "theta", 0.0) - 1.0).abs() < 1e-12);
        assert!(eval_var(&expr, "theta", std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        // eval() is eval_var with "x".
        assert_eq!(eval(&parse_ok("x+1"), 2.0), 3.0);
    }

    #[test]
    fn eval_env_binder_stack_balanced() {
        // Nested binders resolve innermost-first and stay balanced:
        // sum(k=1..3, sum(j=1..3, k*j)) = 6 + 12 + 18 = 36.
        let nested = parse_ok("sum(k=1..3, sum(j=1..3, k*j))");
        assert_eq!(eval_bind(&nested, &[]), 36.0);

        // A NaN term stops a sum early; the pushed index entry must still
        // be popped so the surrounding binding is untouched.
        let poisoned = parse_ok("x + sum(k=1..3, sqrt(-k))");
        assert!(eval_bind(&poisoned, &[("x", 2.0)]).is_nan());

        // Stronger: after an interrupted sum, a sibling evaluation must see
        // a clean stack — the outer `k` is unbound here, so a leaked index
        // entry would make this 6 + 3 = 9 instead of NaN.
        let leaked = parse_ok("sum(k=1..3, k) + k");
        assert!(eval_bind(&leaked, &[]).is_nan());
    }

    #[test]
    fn unicode_pi_theta_aliases() {
        // π tokenizes as pi, θ as theta (paste-friendly input).
        let a = format!("{:?}", parse("2π").expect("pi symbol"));
        let b = format!("{:?}", parse("2pi").expect("pi word"));
        assert_eq!(a, b);
        let p = curve("r=cos(θ)");
        let q = curve("r=cos(theta)");
        assert!(matches!(p, Parsed::Polar(_)), "θ accepted in polar");
        assert!(matches!(q, Parsed::Polar(_)));
        // A word that merely starts with π is not an alias.
        assert!(parse("πx").is_err() || format!("{:?}", parse("πx")).contains("unknown"));
    }

    #[test]
    fn implicit_equations() {
        // Any equation with both variables normalizes to F = lhs - rhs = 0.
        let circle = curve("x^2+y^2=1");
        assert!(matches!(circle, Parsed::Implicit(_)));
        assert!(matches!(curve("y^2=x"), Parsed::Implicit(_)));
        assert!(matches!(curve("x y=1"), Parsed::Implicit(_)));
        assert!(matches!(curve("x=3"), Parsed::Implicit(_)));
        // y = / r = prefixes still win.
        assert!(matches!(curve("y=x^2"), Parsed::Explicit(_)));
        assert!(matches!(curve("r=1+sin(theta)"), Parsed::Polar(_)));
        // theta/t are not allowed in equations.
        assert!(parse_curve("x^2+y^2=theta").is_err());
        // Multiple '=' is rejected (via a non-prefix form).
        let err = parse_curve("1=2=3").unwrap_err().message;
        assert!(err.contains("exactly one"), "{err}");
    }

    #[test]
    fn inequalities() {
        use Parsed::Inequality;
        assert!(matches!(curve("y>x^2"), Inequality(_, CmpOp::Gt, _)));
        assert!(matches!(curve("x^2+y^2<4"), Inequality(_, CmpOp::Lt, _)));
        assert!(matches!(curve("y>=sin(x)"), Inequality(_, CmpOp::Ge, _)));
        assert!(matches!(curve("x<=3"), Inequality(_, CmpOp::Le, _)));
        assert!(matches!(curve("y!=x"), Inequality(_, CmpOp::Ne, _)));
        // Chained comparisons point at the brace form.
        let err = parse_curve("2<x<5").unwrap_err().message;
        assert!(err.contains("{2 < x < 5}"), "{err}");
        // Missing sides.
        assert!(parse_curve("<5").is_err());
        assert!(parse_curve("x>").is_err());
        // A leading '!' is not an operator (it is the postfix factorial).
        assert!(parse_curve("!x").is_err());
    }

    #[test]
    fn restrictions() {
        // Simple restriction wraps the form.
        let c = curve("x^2 {x >= 0}");
        let Parsed::Constrained(inner, constraint) = c else {
            panic!("expected Constrained, got {c:?}")
        };
        assert!(matches!(*inner, Parsed::Explicit(_)));
        assert_eq!(constraint.checks.len(), 1);
        assert!(constraint.holds(1.0, 1.0));
        assert!(!constraint.holds(-1.0, 1.0));
        // Chained restriction becomes two checks.
        let c = curve("x^2 {-1<=x<=1}");
        let Parsed::Constrained(_, constraint) = c else {
            panic!("expected Constrained")
        };
        assert_eq!(constraint.checks.len(), 2);
        assert!(constraint.holds(0.0, 0.0));
        assert!(constraint.holds(1.0, 99.0));
        assert!(!constraint.holds(1.5, 0.0));
        assert!(!constraint.holds(-1.5, 0.0));
        // Hole restriction.
        let c = curve("(x^2-1)/(x-1) {x != 1}");
        let Parsed::Constrained(_, constraint) = c else {
            panic!("expected Constrained")
        };
        assert!(constraint.holds(0.0, 1.0));
        assert!(!constraint.holds(1.0, 2.0));
        // Restrictions on polar/parametric forms work too (theta/t allowed).
        assert!(matches!(curve("r=1 {theta<pi}"), Parsed::Constrained(..)));
        assert!(matches!(
            curve("(cos(t),sin(t)) {t>=0}"),
            Parsed::Constrained(..)
        ));
        // A restriction naming a variable the curve does not use parses;
        // the name evaluates to NaN, which fails the comparison.
        assert!(parse_curve("x^2 {theta>0}").is_ok());
    }

    #[test]
    fn piecewise_abs() {
        // {x < 0: -x, x} evaluates to |x|.
        check("{x < 0: -x, x}", -3.0, 3.0);
        check("{x < 0: -x, x}", 2.0, 2.0);
        check("{x < 0: -x, x}", 0.0, 0.0); // default branch `x`
    }

    #[test]
    fn piecewise_chained_condition() {
        // {-1 <= x <= 1: x^2, 1} — chained comparison inside a branch.
        check("{-1 <= x <= 1: x^2, 1}", 0.0, 0.0);
        check("{-1 <= x <= 1: x^2, 1}", 0.5, 0.25);
        check("{-1 <= x <= 1: x^2, 1}", -1.0, 1.0); // boundary: <= holds
        check("{-1 <= x <= 1: x^2, 1}", 1.0, 1.0);
        check("{-1 <= x <= 1: x^2, 1}", 2.0, 1.0); // default
        check("{-1 <= x <= 1: x^2, 1}", -2.0, 1.0); // default
    }

    #[test]
    fn piecewise_without_default_is_nan() {
        // No matching branch and no default -> NaN.
        assert!(eval_at("{x < 0: -x}", 5.0).is_nan());
        check("{x < 0: -x}", -2.0, 2.0);
    }

    #[test]
    fn piecewise_is_not_a_restriction() {
        // A `{...}` containing a top-level `:` is an expression, valid
        // anywhere an expression is expected — not stripped as a restriction.
        let e = parse_ok("{x < 0: -x, x}");
        assert!(matches!(e, Expr::Piecewise { .. }));
        // Composed with operators.
        check("{x < 0: -x, x} + 1", -3.0, 4.0);
        // Trailing `{...}` without a colon stays a restriction.
        assert!(matches!(curve("x^2 {x >= 0}"), Parsed::Constrained(..)));
        assert!(matches!(
            curve("x^2 {-1 <= x <= 1}"),
            Parsed::Constrained(..)
        ));
        // Piecewise as a whole curve.
        assert!(matches!(curve("{x < 0: -x, x}"), Parsed::Explicit(_)));
        // Unclosed brace is an error.
        assert!(parse("{x < 0: -x, x").is_err());
    }

    #[test]
    fn restriction_errors() {
        let unclosed = parse_curve("x^2 {x>0").unwrap_err().message;
        assert!(unclosed.contains("unclosed"), "{unclosed}");
        let empty = parse_curve("x^2 {}").unwrap_err().message;
        assert!(empty.contains("empty"), "{empty}");
        let no_cmp = parse_curve("x^2 {x}").unwrap_err().message;
        assert!(no_cmp.contains("comparison"), "{no_cmp}");
        let trailing = parse_curve("x^2 {x>0} x").unwrap_err().message;
        assert!(trailing.contains("must come last"), "{trailing}");
        let bare = parse_curve("{x>0} x^2").unwrap_err().message;
        assert!(bare.contains("must come last"), "{bare}");
    }

    #[test]
    fn bare_y_points_at_equation_forms() {
        let err = parse_curve("x+y").unwrap_err().message;
        assert!(err.contains("y = f(x)"), "{err}");
        assert!(err.contains("F(x, y) = 0"), "{err}");
    }

    #[test]
    fn eval2_and_cmpops() {
        // eval2 needs x and y, so build the expressions via equation forms.
        let Parsed::Implicit(e) = curve("x^2+y^2=0") else {
            panic!("expected implicit")
        };
        assert!((eval2(&e, 3.0, 4.0) - 25.0).abs() < 1e-12);
        let Parsed::Implicit(e) = curve("x-y=0") else {
            panic!("expected implicit")
        };
        assert!((eval2(&e, 3.0, 1.0) - 2.0).abs() < 1e-12);
        // NaN operands make every comparison false.
        assert!(!CmpOp::Lt.test(f64::NAN, 1.0));
        assert!(!CmpOp::Ne.test(f64::NAN, 1.0));
        assert!(CmpOp::Ne.test(2.0, 1.0));
        assert!(!CmpOp::Ne.test(1.0, 1.0 + 1e-15));
    }

    #[test]
    fn m6_point_lists() {
        // [(1, 2), (3, 4)] → static scatter points.
        let Parsed::PointList(pts) = curve("[(1, 2), (3, 4)]") else {
            panic!("expected PointList")
        };
        assert_eq!(pts.len(), 2);
        // Expressions are allowed inside pairs.
        let Parsed::PointList(pts) = curve("[(1+1, 2*3), (-1, 0.5)]") else {
            panic!("expected PointList")
        };
        assert_eq!(pts.len(), 2);
        // Constants pi/e are allowed; single-pair lists work too.
        assert!(matches!(curve("[(pi, 0), (0, e)]"), Parsed::PointList(_)));
        assert!(matches!(curve("[(2, 3)]"), Parsed::PointList(_)));
        // Mixed or malformed forms are errors (curve level).
        let bad = |s: &str| assert!(parse_curve(s).is_err(), "expected error for '{s}'");
        bad("[1, (2, 3)]");
        bad("[(1, 2), 5]");
        bad("[(1)]");
        bad("[(1, 2, 3)]");
        bad("[(x, 2)]");
        bad("[(1, 2)] {x > 0}");
    }

    #[test]
    fn m6_surface_forms() {
        // `z = f(x, y)` parses as an isometric 3D surface.
        let Parsed::Surface(e) = curve("z = x^2 + y^2") else {
            panic!("expected Surface")
        };
        // Constant surfaces (horizontal planes) are fine.
        assert!(matches!(curve("z=5"), Parsed::Surface(_)));
        // `y` is a surface variable here (elsewhere it stays reserved).
        assert!((eval2(&e, 1.0, 2.0) - 5.0).abs() < 1e-12);
        // Slider parameters are collected for the sidebar.
        assert_eq!(param_names(&curve("z = a*x^2 + b*y")), vec!["a", "b"]);
        // Surfaces don't take restrictions.
        assert!(parse_curve("z = x^2 {x >= 0}").is_err());
        // A bare `y = ...` stays an explicit curve, not a surface.
        assert!(matches!(curve("y = x^2"), Parsed::Explicit(_)));
    }

    // ---- M4: data lists, regression, slider parameters -----------------

    #[test]
    fn m4_data_lists() {
        let Parsed::List(values) = curve("[1, 2, 7, 10]") else {
            panic!("expected list")
        };
        assert_eq!(values, vec![1.0, 2.0, 7.0, 10.0]);
        let Parsed::List(values) = curve("[3.5, -2]") else {
            panic!("expected list")
        };
        assert_eq!(values, vec![3.5, -2.0]);
        // Constants are fine as entries.
        let Parsed::List(values) = curve("[pi, 2e]") else {
            panic!("expected list")
        };
        assert!((values[0] - std::f64::consts::PI).abs() < 1e-12);
        assert!((values[1] - 2.0 * std::f64::consts::E).abs() < 1e-12);
        // Whitespace and explicit signs are fine.
        let Parsed::List(values) = curve("[ +1 , -2.5]") else {
            panic!("expected list")
        };
        assert_eq!(values, vec![1.0, -2.5]);
    }

    #[test]
    fn m4_list_errors() {
        let err = parse_curve("[ ]").unwrap_err().message;
        assert!(err.contains("empty"), "{err}");
        let err = parse_curve("[1, x, 3]").unwrap_err().message;
        assert!(err.contains("numbers"), "{err}");
        // Unbalanced bracket.
        assert!(parse_curve("[1, 2").is_err());
        // Nested lists are not numbers either.
        assert!(parse_curve("[[1, 2]]").is_err());
        // Restrictions don't apply to lists.
        let err = parse_curve("[1, 2] {x > 0}").unwrap_err().message;
        assert!(err.contains("restrictions"), "{err}");
        // Trailing garbage.
        assert!(parse_curve("[1, 2] x").is_err());
    }

    #[test]
    fn m7_domain_bounds_parse() {
        // Parametric with a [min, max] parameter domain.
        let p = parse_curve("(cos(t), sin(t)) [0, 2pi]").unwrap();
        let Parsed::Domain(inner, lo, hi) = &p else {
            panic!("expected Domain, got {p:?}");
        };
        assert!(matches!(inner.as_ref(), Parsed::Parametric(_, _)));
        assert_eq!(*lo, 0.0);
        assert!((*hi - std::f64::consts::TAU).abs() < 1e-12, "{hi}");
        // Polar with a domain.
        let p = parse_curve("r = 1 + cos(theta) [0, pi]").unwrap();
        let Parsed::Domain(inner, lo, hi) = &p else {
            panic!("expected Domain, got {p:?}");
        };
        assert!(matches!(inner.as_ref(), Parsed::Polar(_)));
        assert_eq!(*lo, 0.0);
        assert!((*hi - std::f64::consts::PI).abs() < 1e-12, "{hi}");
        // Domain + restriction compose: Constrained wraps Domain.
        let p = parse_curve("(cos(t), sin(t)) [0, 2pi] {y >= 0}").unwrap();
        let Parsed::Constrained(inner, _) = &p else {
            panic!("expected Constrained, got {p:?}");
        };
        assert!(matches!(inner.as_ref(), Parsed::Domain(_, _, _)));
    }

    #[test]
    fn m7_domain_bounds_errors() {
        // Only polar/parametric take domains.
        let err = parse_curve("x^2 [0, 1]").unwrap_err().message;
        assert!(err.contains("polar and parametric"), "{err}");
        // Bounds must be constant expressions.
        let err = parse_curve("(cos(t), sin(t)) [0, x]").unwrap_err().message;
        assert!(err.contains("constants"), "{err}");
        // min <= max.
        let err = parse_curve("(cos(t), sin(t)) [2pi, 0]")
            .unwrap_err()
            .message;
        assert!(err.contains("min must be <= max"), "{err}");
        // Wrong arity.
        let err = parse_curve("(cos(t), sin(t)) [0, pi, 2]")
            .unwrap_err()
            .message;
        assert!(err.contains("[min, max]"), "{err}");
        // Empty bound.
        assert!(parse_curve("(cos(t), sin(t)) [0, ]").is_err());
        // Unbalanced bracket falls through to the list path and errors.
        assert!(parse_curve("(cos(t), sin(t)) [0, 2pi").is_err());
        // Plain lists are unaffected by the suffix detection.
        assert!(matches!(parse_curve("[1, 2]").unwrap(), Parsed::List(_)));
    }

    #[test]
    fn m4_regression_forms() {
        // y~mx+b: the model shape is m*x + b (coefficients are letters).
        let Parsed::Regression(model) = curve("y~mx+b") else {
            panic!("expected regression")
        };
        let Expr::Add(lhs, rhs) = model else {
            panic!("expected a sum model")
        };
        assert!(matches!(&*lhs, Expr::Mul(_, _)), "m*x term");
        assert!(matches!(&*rhs, Expr::Var(v) if v == "b"), "b term");
        // Quadratic and constant models parse.
        assert!(matches!(curve("y~ax^2+bx+c"), Parsed::Regression(_)));
        assert!(matches!(curve("y~5"), Parsed::Regression(_)));
        // Restrictions can wrap regressions.
        assert!(matches!(curve("y~mx+b {x>0}"), Parsed::Constrained(_, _)));
    }

    #[test]
    fn m4_regression_errors() {
        // The lhs must be y.
        let err = parse_curve("z~mx+b").unwrap_err().message;
        assert!(err.contains("y~"), "{err}");
        // Exactly one tilde.
        assert!(parse_curve("y~mx~b").is_err());
        // Missing model.
        assert!(parse_curve("y~").is_err());
    }

    #[test]
    fn m4_slider_parameters() {
        // Single lowercase letters (except x/y) are slider parameters, in
        // first-appearance order, deduplicated.
        let kind = curve("a*x+b");
        assert_eq!(param_names(&kind), vec!["a", "b"]);
        let kind = curve("b+a*b");
        assert_eq!(param_names(&kind), vec!["b", "a"]);
        // x and y are not parameters.
        assert!(param_names(&curve("2*x")).is_empty());
        // Restrictions are traversed.
        let kind = curve("a*x {x>0}");
        assert_eq!(param_names(&kind), vec!["a"]);
        // Regression models and lists expose no parameters.
        assert!(param_names(&curve("y~mx+b")).is_empty());
        assert!(param_names(&curve("[1, 2]")).is_empty());
        // Substitution replaces known parameters; unknown ones stay NaN.
        let kind = curve("a*x+b");
        let mut params = std::collections::HashMap::new();
        params.insert("a".to_string(), 2.0);
        params.insert("b".to_string(), -1.0);
        let Parsed::Explicit(e) = subst_params_kind(&kind, &params) else {
            panic!("expected explicit")
        };
        assert!((eval(&e, 1.0) - 1.0).abs() < 1e-12); // 2*1 - 1
        let Parsed::Explicit(e) = subst_params_kind(&kind, &std::collections::HashMap::new())
        else {
            panic!("expected explicit")
        };
        assert!(eval(&e, 1.0).is_nan());
        // Regression models are left untouched by substitution.
        let kind = curve("y~mx+b");
        assert!(matches!(
            subst_params_kind(&kind, &params),
            Parsed::Regression(_)
        ));
    }

    // ---- M6: calculus (summation, integrals, derivatives) ----

    #[test]
    fn m6_sum_acceptance_5050() {
        // Roadmap acceptance: sum(k=1..100, k) = 5050.
        check("sum(k=1..100, k)", 0.0, 5050.0);
    }

    #[test]
    fn m6_integral_acceptance_sin() {
        // Roadmap acceptance: int(sin(x), x, 0, pi) = 2.
        let v = eval_at("int(sin(x), x, 0, pi)", 0.0);
        assert!((v - 2.0).abs() < 1e-9, "got {v}");
    }

    #[test]
    fn fast_eval_simpson_keeps_integral_accurate() {
        // Part 16: fast-eval mode (16-panel Simpson, at most 2 refinements,
        // 1e-5 tolerance) must still land int(sin(x), x, 0, pi) within
        // 1e-4 of 2.0 — coarse enough to keep pans responsive, accurate
        // enough to display.
        set_fast_eval(true);
        let v = eval_at("int(sin(x), x, 0, pi)", 0.0);
        set_fast_eval(false);
        assert!((v - 2.0).abs() < 1e-4, "got {v}");
        assert!(!fast_eval(), "flag reset");
    }

    #[test]
    fn m6_derivative_acceptance_x2_at_3() {
        // Roadmap acceptance: derivative of x^2 at x=3 is 6 (prefix form).
        let v = eval_at("d/dx x^2", 3.0);
        assert!((v - 6.0).abs() < 1e-6, "got {v}");
    }

    #[test]
    fn m6_derivative_postfix_prime() {
        // Postfix form: (x^2)' at x=3 is 6.
        let v = eval_at("x^2'", 3.0);
        assert!((v - 6.0).abs() < 1e-6, "got {v}");
        // Chained primes: second derivative of x^3 at x=2 is 6x = 12.
        // Nested central differences lose ~8 digits to cancellation, so
        // the tolerance is loose (1e-3) — chained primes are indicative,
        // not high-precision.
        let v2 = eval_at("x^3''", 2.0);
        assert!((v2 - 12.0).abs() < 1e-3, "got {v2}");
    }

    #[test]
    fn m6_derivative_other_variable() {
        // d/dt t^2 at t=3 is 6 (t bound via eval_var).
        let e = parse_ok("d/dt t^2");
        let v = eval_var(&e, "t", 3.0);
        assert!((v - 6.0).abs() < 1e-6, "got {v}");
    }

    #[test]
    fn m6_derivative_unbound_var_is_nan() {
        // d/dt with no t in scope (eval binds only x) is NaN, not a panic.
        let e = parse_ok("d/dt t^2");
        assert!(eval(&e, 3.0).is_nan());
    }

    #[test]
    fn m6_polar_prime_uses_theta() {
        // In polar form `'` differentiates w.r.t. theta: r = theta' is the
        // constant 1 (a unit circle).
        let Parsed::Polar(e) = curve("r=theta'") else {
            panic!("expected polar")
        };
        let v = eval_var(&e, "theta", 1.0);
        assert!((v - 1.0).abs() < 1e-6, "got {v}");
    }

    #[test]
    fn m6_integral_of_polynomial_exact() {
        // Simpson is exact for cubics: int(x^2, x, 0, 3) = 9.
        check("int(x^2, x, 0, 3)", 0.0, 9.0);
        // int(cos(x), x, 0, 2pi) = 0 over a full period.
        let v = eval_at("int(cos(x), x, 0, 2*pi)", 0.0);
        assert!(v.abs() < 1e-9, "got {v}");
    }

    #[test]
    fn m6_variable_upper_limit_ftc() {
        // d/dx int(t^2, t, 0, x) = x^2 (fundamental theorem of calculus):
        // at x=2 the derivative is 4.
        let v = eval_at("d/dx int(t^2, t, 0, x)", 2.0);
        assert!((v - 4.0).abs() < 1e-6, "got {v}");
    }

    #[test]
    fn m6_sum_body_uses_curve_variable() {
        // The index is local; x stays the curve variable: sum(k=1..3, k*x)
        // at x=2 is 2*(1+2+3) = 12.
        check("sum(k=1..3, k*x)", 2.0, 12.0);
    }

    #[test]
    fn m6_sum_bound_edges() {
        // Non-integer bounds: ceil/floor. 1.5..3.7 → k = 2, 3.
        check("sum(k=1.5..3.7, k)", 0.0, 5.0);
        // Empty range sums to 0.
        check("sum(k=5..1, k)", 0.0, 0.0);
        // Reversed non-empty via float bounds: 2.9..3.1 → k = 3.
        check("sum(k=2.9..3.1, k)", 0.0, 3.0);
    }

    #[test]
    fn m6_sum_cap_is_nan() {
        // Absurd bounds hit the term cap instead of hanging the renderer.
        let v = eval_at("sum(k=1..10000000, k)", 0.0);
        assert!(v.is_nan());
    }

    #[test]
    fn m6_decimal_boundaries_tokenize() {
        // `1.5` stays one number; `1..n` keeps the range operator intact.
        check("sum(k=1.5..2.5, k)", 0.0, 2.0);
        check("1.5+1.5", 0.0, 3.0);
    }

    #[test]
    fn m6_bound_index_not_a_param() {
        // `k` bound by the sum is not a slider param; the free `k` after
        // the sum is — and substitution must not leak into the bound one.
        let kind = curve("y=sum(k=1..3, k^2) + k");
        assert_eq!(param_names(&kind), vec!["k".to_string()]);
        let mut params = std::collections::HashMap::new();
        params.insert("k".to_string(), 2.0);
        let Parsed::Explicit(e) = subst_params_kind(&kind, &params) else {
            panic!("expected explicit")
        };
        // sum(1..3, k^2) = 14 stays intact; the free k becomes 2 → 16.
        assert!(
            (eval(&e, 0.0) - 16.0).abs() < 1e-12,
            "got {}",
            eval(&e, 0.0)
        );
    }

    #[test]
    fn m6_explicit_form_with_sum() {
        let Parsed::Explicit(e) = curve("y=sum(k=1..3, k^2)") else {
            panic!("expected explicit")
        };
        assert!((eval(&e, 0.0) - 14.0).abs() < 1e-12);
    }

    #[test]
    fn m6_errors() {
        check_err("sum(k=1..100)"); // missing body/comma
        check_err("sum(k 1..100, k)"); // missing '='
        check_err("sum(k=1..100, k"); // missing ')'
        check_err("sum(1..2, k)"); // no index variable
        check_err("int(x, 0, pi)"); // no variable of integration
        check_err("int(x, x, 0)"); // missing upper bound
        check_err("1..2"); // bare range is not an expression
    }

    // ---- v0.11 Stage A: expanded function library & operators ----

    #[test]
    fn extended_trig_and_hyperbolic() {
        check("sec(0)", 0.0, 1.0);
        check("csc(pi/2)", 0.0, 1.0);
        check("cot(pi/4)", 0.0, 1.0);
        check("sinh(0)", 0.0, 0.0);
        check("cosh(0)", 0.0, 1.0);
        check("tanh(0)", 0.0, 0.0);
        check("sech(0)", 0.0, 1.0);
        check("coth(1)", 1.0, 1.0f64.cosh() / 1.0f64.sinh());
        check("csch(1)", 1.0, 1.0 / 1.0f64.sinh());
    }

    #[test]
    fn inverse_trig_both_ways() {
        check("arcsin(1)", 0.0, std::f64::consts::FRAC_PI_2);
        check("arccos(1)", 0.0, 0.0);
        check("arctan(0)", 0.0, 0.0);
        check("arcsec(1)", 0.0, 0.0);
        check("arccsc(1)", 0.0, std::f64::consts::FRAC_PI_2);
        check("arccot(1)", 0.0, std::f64::consts::FRAC_PI_4);
        // Desmos inverse syntax.
        check("sin^-1(1)", 0.0, std::f64::consts::FRAC_PI_2);
        check("cos^-1(0)", 0.0, std::f64::consts::FRAC_PI_2);
        check("tan^-1(1)", 0.0, std::f64::consts::FRAC_PI_4);
    }

    #[test]
    fn sign_and_cbrt() {
        check("sign(-20)", 0.0, -1.0);
        check("sign(0)", 0.0, 0.0);
        check("sign(3)", 0.0, 1.0);
        check("cbrt(27)", 0.0, 3.0);
        check("cbrt(-8)", 0.0, -2.0);
    }

    #[test]
    fn factorial_and_percent() {
        check("5!", 0.0, 120.0);
        check("0!", 0.0, 1.0);
        check("x!+1", 5.0, 121.0);
        check("2^3!", 0.0, 64.0); // 2^(3!)
        check("3!^2", 0.0, 36.0);
        check("50%", 0.0, 0.5);
        check("20%*50", 0.0, 10.0);
        // Non-integer factorial is NaN; `-1!` is -(1!) Desmos-style.
        assert!(eval_at("2.5!", 0.0).is_nan());
        check("-1!", 0.0, -1.0);
    }

    #[test]
    fn absolute_value_bars() {
        check("|-5|", 0.0, 5.0);
        check("|x+1|", 2.0, 3.0);
        check("|-x|", -3.0, 3.0);
        check("|-2|*|-3|", 0.0, 6.0);
    }

    #[test]
    fn unicode_operators() {
        check("3·4", 0.0, 12.0);
        check("2×3", 0.0, 6.0);
        check("−5", 0.0, -5.0);
        check("3−1", 0.0, 2.0);
        assert!(matches!(
            parse_curve("x≤3").unwrap(),
            Parsed::Inequality(_, CmpOp::Le, _)
        ));
        assert!(matches!(
            parse_curve("x≥2").unwrap(),
            Parsed::Inequality(_, CmpOp::Ge, _)
        ));
    }

    #[test]
    fn greek_letters_and_tau() {
        // tau is the full-turn constant.
        check("tau", 0.0, 2.0 * std::f64::consts::PI);
        check("tau/2", 0.0, std::f64::consts::PI);
        // Greek words parse as variables and become sliders.
        let parsed = parse_curve("alpha*x^2").unwrap();
        assert!(param_names(&parsed).contains(&"alpha".to_string()));
        let e = parse_ok("alpha*x^2");
        // Unicode Greek letters map to the same variables.
        let e2 = parse_ok("α*x^2"); // alpha
        assert_eq!(e, e2);
        // phi is an alias for theta (polar).
        let polar = parse_curve("r = 2*phi").unwrap();
        assert!(matches!(polar, Parsed::Polar(_)));
        let polar2 = parse_curve("r = 2*φ").unwrap(); // phi
        assert_eq!(polar, polar2);
    }

    #[test]
    fn list_literals_and_stats() {
        check("mean([2, 4, 6])", 0.0, 4.0);
        check("median([1, 3, 100])", 0.0, 3.0);
        check("total([1, 2, 3])", 0.0, 6.0);
        check("count([4, 5, 6])", 0.0, 3.0);
        check(
            "stdev([2, 4, 4, 4, 5, 5, 7, 9])",
            0.0,
            (32.0f64 / 7.0).sqrt(),
        );
        check("stdevp([2, 4, 4, 4, 5, 5, 7, 9])", 0.0, 2.0);
        check("var([2, 4, 4, 4, 5, 5, 7, 9])", 0.0, 32.0 / 7.0);
        check("mad([1, 2, 3])", 0.0, 2.0 / 3.0);
        check("quantile([1, 2, 3, 4], 0.5)", 0.0, 2.5);
        check("quartile([1, 2, 3, 4], 2)", 0.0, 2.5);
        check("min([5, 2, 8])", 0.0, 2.0);
        check("max([5, 2, 8])", 0.0, 8.0);
        check("max(3, 7, 2)", 0.0, 7.0);
        check("min(3, 7, 2)", 0.0, 2.0);
        check("cov([1, 2, 3], [2, 4, 6])", 0.0, 2.0);
        check("covp([1, 2, 3], [2, 4, 6])", 0.0, 4.0 / 3.0);
        check("corr([1, 2, 3], [2, 4, 6])", 0.0, 1.0);
        check("spearman([1, 2, 3], [2, 4, 6])", 0.0, 1.0);
        // Lists may contain expressions.
        check("mean([1+1, 3*2])", 0.0, 4.0); // [2, 6]
    }

    #[test]
    fn list_validation() {
        // Strict list functions reject non-list arguments.
        check_err("mean(5)");
        check_err("median(5)");
        check_err("corr([1, 2], 3)");
        // Lists are rejected outside list functions.
        check_err("sin([1, 2])");
        check_err("1 + [1, 2]");
        // Arity.
        check_err("mean([1, 2], 3)");
        check_err("mod(5)");
    }

    #[test]
    fn number_theory_and_mod() {
        check("mod(17, 5)", 0.0, 2.0);
        check("mod(-17, 5)", 0.0, 3.0); // floored remainder
        assert!(eval_at("mod(10, 0)", 0.0).is_nan());
        check("gcd(12, 18)", 0.0, 6.0);
        check("gcd(12, 18, 24)", 0.0, 6.0);
        check("lcm(4, 6)", 0.0, 12.0);
        check("lcm(2, 3, 4)", 0.0, 12.0);
        assert!(eval_at("gcd(2.5, 4)", 0.0).is_nan());
        check("nCr(6, 2)", 0.0, 15.0);
        check("nPr(6, 2)", 0.0, 30.0);
        check("nCr(6, 4)", 0.0, 15.0);
        assert!(eval_at("nCr(2, 5)", 0.0).is_nan());
    }

    #[test]
    fn atan2_and_hypot() {
        check("atan2(1, 1)", 0.0, std::f64::consts::FRAC_PI_4);
        check("atan2(0, 1)", 0.0, 0.0);
        check("atan2(1, 0)", 0.0, std::f64::consts::FRAC_PI_2);
        check("atan2(1, -1)", 0.0, 3.0 * std::f64::consts::FRAC_PI_4);
        check("atan2(-1, -1)", 0.0, -3.0 * std::f64::consts::FRAC_PI_4);
        check("atan2(x, 1)", 1.0, std::f64::consts::FRAC_PI_4);
        check("hypot(3, 4)", 0.0, 5.0);
        check("hypot(0, 0)", 0.0, 0.0);
        check("hypot(-3, 4)", 0.0, 5.0);
        check_err("atan2(1)");
        check_err("hypot(1, 2, 3)");
    }

    #[test]
    fn roots_and_logs() {
        check("nthroot(4, 16)", 0.0, 2.0);
        check("nthroot(3, 27)", 0.0, 3.0);
        check("nthroot(3, -27)", 0.0, -3.0); // real odd root
        assert!(eval_at("nthroot(2, -4)", 0.0).is_nan());
        check("log(2, 8)", 0.0, 3.0);
        check("log(10, 1000)", 0.0, 3.0);
        check("round(1.3254, 2)", 0.0, 1.33);
        check("round(2.5)", 0.0, 3.0);
        check("round(2.4, 0)", 0.0, 2.0);
    }

    #[test]
    fn product_operator() {
        check("prod(k=1..4, k)", 0.0, 24.0);
        check("prod(k=1..0, k)", 0.0, 1.0); // empty product
        check("prod(k=2..4, k^2)", 0.0, 576.0); // 4*9*16
                                                // Index variable is local.
        let e = parse_ok("prod(k=1..3, k*x)");
        let _ = e;
    }

    #[test]
    fn unknown_calls_pass_through() {
        // Unknown names parse (user-function resolution happens in the
        // editor); they evaluate to NaN until defined.
        let e = parse_ok("foo(x)");
        assert!(eval(&e, 1.0).is_nan());
        // Single-letter calls parse too; the editor rewrites slider-name
        // calls to multiplication.
        let e2 = parse_ok("a(x+1)");
        assert!(eval(&e2, 1.0).is_nan());
        // Curve variables and constants still multiply.
        check("x(x+1)", 3.0, 12.0);
        check("pi(x)", 2.0, 2.0 * std::f64::consts::PI);
        check("2(x+1)", 1.0, 4.0);
        check("(x+1)(x-1)", 3.0, 8.0);
    }

    #[test]
    fn product_runs_split_into_letters() {
        // Unknown lowercase runs become products of single-letter variables
        // (Desmos-style juxtaposition): `gx` is g*x, not one identifier.
        assert_eq!(
            parse_ok("gx"),
            Expr::Mul(
                Box::new(Expr::Var("g".into())),
                Box::new(Expr::Var("x".into()))
            )
        );
        // Numeric coefficients chain through the implicit-mul pass.
        assert_eq!(
            parse_ok("2gx"),
            Expr::Mul(
                Box::new(Expr::Mul(
                    Box::new(Expr::Num(2.0)),
                    Box::new(Expr::Var("g".into()))
                )),
                Box::new(Expr::Var("x".into()))
            )
        );
        // `g(x+1)` stays a Call at parse level; the editor's definition
        // pass rewrites it to g*(x+1) when `g` is a variable (lib.rs test).
        assert!(matches!(parse_ok("g(x+1)"), Expr::Call(ref n, _) if n == "g"));
        // Known names are never split: functions, constants, Greek letters.
        assert!(matches!(parse_ok("sin(x)"), Expr::Call(ref n, _) if n == "sin"));
        assert!(matches!(parse_ok("alpha*x"), Expr::Mul(..)));
        assert!(matches!(parse_ok("pi*x"), Expr::Mul(..)));
        // Derivative denominators stay joined: d/dx still parses as a
        // derivative, not d/(d*x).
        assert!(matches!(parse_ok("d/dx x^2"), Expr::Deriv { .. }));
    }

    #[test]
    fn radical_and_big_operator_symbols() {
        check("√9", 0.0, 3.0);
        check("√(x+1)", 3.0, 2.0);
        check("√x^2", 4.0, 4.0); // (√4)^2 = 4, Desmos-style
        check("2√4", 0.0, 4.0);
        check("√4!", 0.0, 24.0f64.sqrt());
        // Big-operator symbols are the word forms.
        check("∑(k=1..4, k)", 0.0, 10.0);
        check("∏(k=1..4, k)", 0.0, 24.0);
        check("∫(x, x, 0, 1)", 0.0, 0.5); // graphrat int grammar: f, var, a, b
    }

    #[test]
    fn angle_mode_degrees() {
        // Default: radians.
        assert!((eval(&parse_ok("sin(pi/2)"), 0.0) - 1.0).abs() < 1e-12);
        // Degrees: circular trig reads degrees, inverse trig reports degrees.
        set_angle_mode(AngleMode::Degrees);
        assert!((eval(&parse_ok("sin(90)"), 0.0) - 1.0).abs() < 1e-9);
        assert!((eval(&parse_ok("cos(60)"), 0.0) - 0.5).abs() < 1e-9);
        assert!((eval(&parse_ok("tan(45)"), 0.0) - 1.0).abs() < 1e-9);
        assert!((eval(&parse_ok("asin(1)"), 0.0) - 90.0).abs() < 1e-9);
        assert!((eval(&parse_ok("atan(1)"), 0.0) - 45.0).abs() < 1e-9);
        // Hyperbolics stay unitless.
        assert!((eval(&parse_ok("sinh(1)"), 0.0) - f64::sinh(1.0)).abs() < 1e-12);
        set_angle_mode(AngleMode::Radians);
        // Back to radians.
        assert!((eval(&parse_ok("sin(pi/2)"), 0.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn eval_call_covers_every_builtin() {
        // Every name in FUNCTIONS must dispatch directly in eval_call and
        // match the table in radians mode — pins the direct match against
        // the validation table (parse_call / is_known_ident).
        set_angle_mode(AngleMode::Radians);
        for (name, f) in FUNCTIONS {
            // acosh/arcsec/arccsc need |v| >= 1 for a real result.
            let v = if matches!(name, "acosh" | "arcsec" | "arccsc") {
                2.0
            } else {
                0.5
            };
            let got = eval(&parse_ok(&format!("{name}({v})")), 0.0);
            let want = f(v);
            assert!(got.is_finite(), "{name}({v}) not finite: {got}");
            assert!(
                (got - want).abs() < 1e-9,
                "{name}({v}): expected {want}, got {got}"
            );
        }
        // The Desmos aliases must convert in degrees mode too — the old
        // FUNCTIONS-scan degrees check listed only asin/acos/atan/arcsec/
        // arccsc/arccot, so arcsin/arccos/arctan silently slipped through
        // unconverted.
        set_angle_mode(AngleMode::Degrees);
        assert!((eval(&parse_ok("arcsin(1)"), 0.0) - 90.0).abs() < 1e-9);
        assert!((eval(&parse_ok("arccos(1)"), 0.0) - 0.0).abs() < 1e-9);
        assert!((eval(&parse_ok("arctan(1)"), 0.0) - 45.0).abs() < 1e-9);
        set_angle_mode(AngleMode::Radians);
    }

    #[test]
    fn inverse_hyperbolic_functions() {
        // asinh/acosh/atanh evaluate (Desmos parity).
        let y = eval(&parse_ok("asinh(1)"), 0.0);
        assert!((y - f64::asinh(1.0)).abs() < 1e-12);
        assert!((eval(&parse_ok("acosh(2)"), 0.0) - f64::acosh(2.0)).abs() < 1e-12);
        assert!((eval(&parse_ok("atanh(0.5)"), 0.0) - f64::atanh(0.5)).abs() < 1e-12);
        // Domain guards: atanh outside [-1, 1] and acosh below 1 are NaN.
        assert!(eval(&parse_ok("atanh(2)"), 0.0).is_nan());
        assert!(eval(&parse_ok("acosh(0.5)"), 0.0).is_nan());
        // Desmos inverse syntax works for hyperbolics too: sinh^-1(sinh(2)) = 2.
        let e = parse_ok("sinh^-1(x)");
        assert!((eval(&e, f64::sinh(2.0)) - 2.0).abs() < 1e-12);
        let e2 = parse_ok("tanh^-1(x)");
        assert!((eval(&e2, f64::tanh(0.25)) - 0.25).abs() < 1e-12);
    }

    #[test]
    fn subst_defs_variable() {
        use std::collections::BTreeMap;
        // y = a*x with a = 3 → 6 at x = 2.
        let mut vars = BTreeMap::new();
        vars.insert("a".to_string(), parse_expression("3").unwrap());
        let e = parse_expression("a*x").unwrap();
        let out = subst_defs(&e, &vars, &BTreeMap::new()).unwrap();
        assert!((eval(&out, 2.0) - 6.0).abs() < 1e-9);
    }

    #[test]
    fn subst_defs_function_inlining() {
        use std::collections::BTreeMap;
        // g(x) = x^2; g(3) + g(x) at x = 2 → 9 + 4 = 13.
        let mut funcs = BTreeMap::new();
        funcs.insert(
            "g".to_string(),
            ("x".to_string(), parse_expression("x^2").unwrap()),
        );
        let e = parse_expression("g(3) + g(x)").unwrap();
        let out = subst_defs(&e, &BTreeMap::new(), &funcs).unwrap();
        assert!((eval(&out, 2.0) - 13.0).abs() < 1e-9);
    }

    #[test]
    fn subst_defs_user_function_arity_is_validated() {
        use std::collections::BTreeMap;
        // g(x) = x^2 takes exactly one argument: g(3) = 9, while g(1, 2)
        // and g() are arity errors — never silently dropped.
        let mut funcs = BTreeMap::new();
        funcs.insert(
            "g".to_string(),
            ("x".to_string(), parse_expression("x^2").unwrap()),
        );
        let ok = parse_expression("g(3)").unwrap();
        let out = subst_defs(&ok, &BTreeMap::new(), &funcs).unwrap();
        assert!((eval(&out, 0.0) - 9.0).abs() < 1e-9, "g(3) = 9");
        let two = parse_expression("g(1, 2)").unwrap();
        let err = subst_defs(&two, &BTreeMap::new(), &funcs).expect_err("arity error for g(1, 2)");
        assert_eq!(err.message, "function 'g' takes 1 argument");
        let none = parse_expression("g()").unwrap();
        let err = subst_defs(&none, &BTreeMap::new(), &funcs).expect_err("arity error for g()");
        assert_eq!(err.message, "function 'g' takes 1 argument");
    }

    #[test]
    fn subst_defs_nested_and_binder_shadowing() {
        use std::collections::BTreeMap;
        // Nested: h(x) = g(x)*2 with g(x) = x^2 → h(3) = 18.
        let mut funcs = BTreeMap::new();
        funcs.insert(
            "g".to_string(),
            ("x".to_string(), parse_expression("x^2").unwrap()),
        );
        funcs.insert(
            "h".to_string(),
            ("x".to_string(), parse_expression("g(x)*2").unwrap()),
        );
        let e = parse_expression("h(3)").unwrap();
        let out = subst_defs(&e, &BTreeMap::new(), &funcs).unwrap();
        assert!((eval(&out, 0.0) - 18.0).abs() < 1e-9);
        // Binder shadowing: a user variable `k` must not clobber the sum
        // index — sum(k=1..2, k) stays 1 + 2 = 3.
        let mut vars = BTreeMap::new();
        vars.insert("k".to_string(), parse_expression("99").unwrap());
        let e2 = parse_expression("sum(k=1..2, k)").unwrap();
        let out2 = subst_defs(&e2, &vars, &funcs).unwrap();
        assert!((eval(&out2, 0.0) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn subst_defs_circular_errors() {
        use std::collections::BTreeMap;
        // g(x) = g(x) + 1 must error (depth limit), not loop.
        let mut funcs = BTreeMap::new();
        funcs.insert(
            "g".to_string(),
            ("x".to_string(), parse_expression("g(x)+1").unwrap()),
        );
        let e = parse_expression("g(1)").unwrap();
        assert!(subst_defs(&e, &BTreeMap::new(), &funcs).is_err());
    }

    #[test]
    fn subst_defs_kind_resolves_implicit_and_constrained() {
        use std::collections::BTreeMap;
        let mut vars = BTreeMap::new();
        vars.insert("a".to_string(), parse_expression("3").unwrap());
        let none = BTreeMap::new();
        // Implicit: x^2 + y^2 = a^2 with a = 3 is the circle of radius 3.
        let kind = subst_defs_kind(&curve("x^2+y^2=a^2"), &vars, &none).unwrap();
        let Parsed::Implicit(e) = &kind else {
            panic!("expected implicit form")
        };
        assert!(eval2(e, 0.0, 3.0).abs() < 1e-9, "(0,3) lies on the circle");
        assert!(
            (eval2(e, 0.0, 4.0) - 7.0).abs() < 1e-9,
            "16 - 9 = 7 off the circle"
        );
        // Constrained: the restriction's comparisons resolve too.
        let kind = subst_defs_kind(&curve("x^2 {x >= a}"), &vars, &none).unwrap();
        let Parsed::Constrained(inner, c) = &kind else {
            panic!("expected constrained form")
        };
        assert!(matches!(**inner, Parsed::Explicit(_)));
        assert_eq!(c.checks.len(), 1);
        let (lhs, op, rhs) = &c.checks[0];
        assert_eq!(*op, CmpOp::Ge);
        assert!(
            matches!(rhs, Expr::Num(n) if (*n - 3.0).abs() < 1e-9),
            "a resolved to 3 in the check"
        );
        // The check's lhs is `x` (from `x >= a`), evaluated at x = 2.
        assert!((eval2(lhs, 2.0, 0.0) - 2.0).abs() < 1e-9);
        // a = 3 → the restriction holds for x = 4 but not x = 2.
        assert!(c.holds(4.0, 0.0) && !c.holds(2.0, 0.0));
    }

    #[test]
    fn subst_params_kind_resolves_constrained_checks() {
        let kind = curve("x^2 {x >= a}");
        let mut params = std::collections::HashMap::new();
        params.insert("a".to_string(), 2.0);
        let kind = subst_params_kind(&kind, &params);
        let Parsed::Constrained(_, c) = &kind else {
            panic!("expected constrained form")
        };
        assert!(c.holds(3.0, 0.0), "3 >= 2");
        assert!(!c.holds(1.0, 0.0), "1 < 2");
    }
}
