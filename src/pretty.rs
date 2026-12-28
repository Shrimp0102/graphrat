//! Desmos-style display rendering of parsed expressions.
//!
//! Turns an [`Expr`] tree into display lines: division always renders
//! inline on one line (`(x + 1)/(x − 1)`, via `inline_div`), with
//! superscript exponents, Greek letters, and Unicode operators (· − ≤ ≥ ≠).
//! The big operators (∑ ∏ ∫) stack their bounds in [`curve_lines`] and
//! collapse to single-line forms in [`compact_curve`]. Purely for display —
//! parsing and evaluation always use the raw input text.
//!
//! The renderer builds small rectangular text blocks (`Blk`) and combines
//! them with horizontal stacking, so multi-part expressions — products,
//! derivatives, stacked sums — align correctly.

use crate::parser::{CmpOp, Expr, Parsed};

/// A rectangular block of display lines. Lines may be ragged on the right;
/// combinators pad as needed.
#[derive(Debug, Clone, PartialEq)]
struct Blk {
    lines: Vec<String>,
}

impl Blk {
    fn text(s: &str) -> Blk {
        Blk {
            lines: vec![s.to_string()],
        }
    }

    fn width(&self) -> usize {
        self.lines
            .iter()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0)
    }

    fn height(&self) -> usize {
        self.lines.len()
    }
}

fn pad_right(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

/// Center a string within width `w`.
fn center_str(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.to_string()
    } else {
        let left = (w - n) / 2;
        format!("{}{}{}", " ".repeat(left), s, " ".repeat(w - n - left))
    }
}

/// Stack two blocks side by side, vertically centering the shorter one.
fn hstack(a: &Blk, b: &Blk, gap: &str) -> Blk {
    let wa = a.width();
    let h = a.height().max(b.height());
    let oa = (h - a.height()) / 2;
    let ob = (h - b.height()) / 2;
    let mut lines = Vec::with_capacity(h);
    for i in 0..h {
        let la = if (oa..oa + a.height()).contains(&i) {
            pad_right(&a.lines[i - oa], wa)
        } else {
            " ".repeat(wa)
        };
        let lb = if (ob..ob + b.height()).contains(&i) {
            &b.lines[i - ob]
        } else {
            ""
        };
        lines.push(format!("{la}{gap}{lb}"));
    }
    Blk { lines }
}

/// Wrap a block in parentheses (first line gets `(`, last gets `)`).
fn parens(b: &Blk) -> Blk {
    let w = b.width();
    let last = b.height() - 1;
    let lines = b
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let open = if i == 0 { "(" } else { "" };
            let close = if i == last { ")" } else { "" };
            format!("{open}{}{close}", pad_right(l, w))
        })
        .collect();
    Blk { lines }
}

/// Precedence for parenthesization decisions (higher binds tighter).
fn prec(e: &Expr) -> u8 {
    match e {
        Expr::Add(..) | Expr::Sub(..) => 1,
        Expr::Mul(..) | Expr::Div(..) | Expr::Neg(..) => 2,
        Expr::Pow(..) | Expr::Fact(..) | Expr::Percent(..) => 3,
        Expr::Num(..)
        | Expr::Var(..)
        | Expr::Call(..)
        | Expr::Sum { .. }
        | Expr::Integral { .. }
        | Expr::Prod { .. }
        | Expr::Deriv { .. }
        | Expr::ListLit(..)
        | Expr::Piecewise { .. } => 4,
    }
}

/// Render `e`, wrapping it in parentheses when its precedence is below
/// `min_prec`. `stack_ops` selects the operator-stacking mode (see
/// [`expr_block_ops`]).
fn child_ops(e: &Expr, min_prec: u8, stack_ops: bool) -> Blk {
    let b = expr_block_ops(e, stack_ops);
    if prec(e) < min_prec {
        parens(&b)
    } else {
        b
    }
}

/// Superscript mapping for exponents that can be rendered inline.
fn superscript(s: &str) -> Option<String> {
    let mut out = String::new();
    for c in s.chars() {
        let su = match c {
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            '+' => '⁺',
            '-' => '⁻',
            'n' => 'ⁿ',
            _ => return None,
        };
        out.push(su);
    }
    Some(out)
}

/// Subscript mapping for log bases and similar.
fn subscript(s: &str) -> Option<String> {
    let mut out = String::new();
    for c in s.chars() {
        let su = match c {
            '0' => '₀',
            '1' => '₁',
            '2' => '₂',
            '3' => '₃',
            '4' => '₄',
            '5' => '₅',
            '6' => '₆',
            '7' => '₇',
            '8' => '₈',
            '9' => '₉',
            'a' => 'ₐ',
            'e' => 'ₑ',
            'h' => 'ₕ',
            'k' => 'ₖ',
            'l' => 'ₗ',
            'm' => 'ₘ',
            'n' => 'ₙ',
            'o' => 'ₒ',
            'p' => 'ₚ',
            'r' => 'ᵣ',
            's' => 'ₛ',
            't' => 'ₜ',
            'x' => 'ₓ',
            _ => return None,
        };
        out.push(su);
    }
    Some(out)
}

/// Greek letters and constants for display (Desmos shows symbols, not words).
fn display_name(name: &str) -> String {
    match name {
        "alpha" => "α".into(),
        "beta" => "β".into(),
        "gamma" => "γ".into(),
        "delta" => "δ".into(),
        "epsilon" => "ε".into(),
        "zeta" => "ζ".into(),
        "eta" => "η".into(),
        "theta" => "θ".into(),
        "iota" => "ι".into(),
        "kappa" => "κ".into(),
        "lambda" => "λ".into(),
        "mu" => "μ".into(),
        "nu" => "ν".into(),
        "xi" => "ξ".into(),
        "rho" => "ρ".into(),
        "sigma" => "σ".into(),
        "tau" => "τ".into(),
        "upsilon" => "υ".into(),
        "phi" => "φ".into(),
        "chi" => "χ".into(),
        "psi" => "ψ".into(),
        "omega" => "ω".into(),
        "pi" => "π".into(),
        other => other.to_string(),
    }
}

/// Number formatting for display: integers stay integers, fractions get up
/// to four decimals with trailing zeros trimmed (Desmos-style). A value
/// whose coefficient the four-decimal rounding would erase (0.00001) falls
/// back to scientific notation — the display never claims a zero that
/// isn't there.
fn fmt_num(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 {
            "∞".into()
        } else {
            "−∞".into()
        };
    }
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{:.0}", n)
    } else {
        let s = format!("{:.4}", n);
        let t = s.trim_end_matches('0').trim_end_matches('.');
        if t.is_empty() || t == "-" || t == "0" || t == "-0" {
            format!("{:e}", n)
        } else {
            t.to_string()
        }
    }
}

fn cmp_sym(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Lt => "<",
        CmpOp::Le => "≤",
        CmpOp::Gt => ">",
        CmpOp::Ge => "≥",
        CmpOp::Ne => "≠",
    }
}

/// Render an expression as a (possibly multi-line) display block.
fn expr_block(e: &Expr) -> Blk {
    expr_block_ops(e, true)
}

/// Render `e` as a (possibly multi-line) display block. `stack_ops` selects
/// whether the big operators (∑, ∏, ∫) get stacked limits; `false` collapses
/// them to single-line forms for compact displays. Division never stacks —
/// it renders inline on one line via [`inline_div`] in both modes.
fn expr_block_ops(e: &Expr, stack_ops: bool) -> Blk {
    match e {
        Expr::Num(n) => Blk::text(&fmt_num(*n)),
        Expr::Var(name) => Blk::text(&display_name(name)),
        Expr::Neg(a) => {
            let mut b = child_ops(a, 2, stack_ops);
            // Prepend − to the first line.
            if let Some(first) = b.lines.first_mut() {
                *first = format!("−{first}");
            }
            b
        }
        Expr::Add(a, b) => hstack(
            &child_ops(a, 1, stack_ops),
            &child_ops(b, 1, stack_ops),
            " + ",
        ),
        Expr::Sub(a, b) => hstack(
            &child_ops(a, 1, stack_ops),
            &child_ops(b, 2, stack_ops),
            " − ",
        ),
        Expr::Mul(a, b) => {
            // Desmos juxtaposes a numeric coefficient with a variable
            // (2x); everything else gets an explicit middot. A scientific-
            // notation coefficient is NOT juxtaposed: "1e-5x" reads as
            // 1e-5·x but looks like the x belongs in the exponent.
            let juxtapose = matches!(**a, Expr::Num(n) if !fmt_num(n).contains('e'))
                && matches!(**b, Expr::Var(_) | Expr::Fact(_));
            if juxtapose {
                hstack(&child_ops(a, 3, stack_ops), &child_ops(b, 3, stack_ops), "")
            } else {
                hstack(
                    &child_ops(a, 2, stack_ops),
                    &child_ops(b, 2, stack_ops),
                    "·",
                )
            }
        }
        Expr::Div(a, b) => {
            // Division stays on one line — `(x + 1)/(x − 1)` — with
            // parentheses where precedence demands them (inline_div).
            Blk::text(&inline_div(a, b))
        }
        Expr::Pow(a, b) => {
            let base = child_ops(a, 3, stack_ops);
            // Try an inline superscript exponent for single-line exponents;
            // otherwise fall back to a single-line base^(exp) — never stack a
            // fraction inside an exponent.
            let exp_blk = expr_block_ops(b, stack_ops);
            let sup = if exp_blk.height() == 1 {
                superscript(&exp_blk.lines[0])
            } else {
                None
            };
            match sup {
                Some(sup) => {
                    // A power base that is itself a power must stay
                    // parenthesized: `(x^2)^3` rendered as `x²³` reads as
                    // x^(23).
                    let mut b2 = if matches!(**a, Expr::Pow(..)) {
                        parens(&base)
                    } else {
                        base
                    };
                    if let Some(last) = b2.lines.last_mut() {
                        *last = format!("{last}{sup}");
                    }
                    b2
                }
                None => Blk::text(&format!("{}^({})", base.lines.join(""), inline(b))),
            }
        }
        Expr::Call(name, args) => call_block(name, args),
        Expr::Piecewise { branches, default } => {
            // Inline: {cond: val, ...}. Chained comparisons (consecutive
            // checks sharing a middle value) re-join: `-1 <= x <= 1` renders
            // as `−1 ≤ x ≤ 1`; genuinely separate checks join with " and ".
            let mut parts: Vec<String> = branches
                .iter()
                .map(|(cond, val)| {
                    let mut s = String::new();
                    for (i, (l, op, r)) in cond.checks.iter().enumerate() {
                        let chained = i > 0 && *l == cond.checks[i - 1].2;
                        if i > 0 {
                            if chained {
                                s.push(' ');
                            } else {
                                s.push_str(" and ");
                            }
                        }
                        if chained {
                            s.push_str(&format!("{} {}", cmp_sym(*op), inline(r)));
                        } else {
                            s.push_str(&format!("{} {} {}", inline(l), cmp_sym(*op), inline(r)));
                        }
                    }
                    format!("{s}: {}", inline(val))
                })
                .collect();
            if let Some(d) = default {
                parts.push(inline(d));
            }
            Blk::text(&format!("{{{}}}", parts.join(", ")))
        }
        Expr::Fact(a) => {
            let mut b = child_ops(a, 3, stack_ops);
            if let Some(last) = b.lines.last_mut() {
                last.push('!');
            }
            b
        }
        Expr::Percent(a) => {
            let mut b = child_ops(a, 3, stack_ops);
            if let Some(last) = b.lines.last_mut() {
                last.push('%');
            }
            b
        }
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => {
            if stack_ops {
                big_operator("∑", var, from, to, body)
            } else {
                // Compact: one line — ∑(k=1..4, k²). The bounds stay
                // readable without eating two extra rows.
                Blk::text(&inline(e))
            }
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            if stack_ops {
                big_operator("∏", var, from, to, body)
            } else {
                Blk::text(&inline(e))
            }
        }
        Expr::Integral {
            var,
            from,
            to,
            body,
        } => {
            if stack_ops {
                // ∫ with bounds stacked around the symbol, body to the right.
                let f = inline(from);
                let t = inline(to);
                let w = "∫"
                    .chars()
                    .count()
                    .max(f.chars().count())
                    .max(t.chars().count());
                let left = Blk {
                    lines: vec![center_str(&t, w), "∫".to_string(), center_str(&f, w)],
                };
                hstack(&left, &expr_block_ops(body, stack_ops), " ")
            } else {
                // Compact: paper form on one line — ∫₀¹ x² dx when the
                // bounds fit sub/superscripts, else ∫(x², x, 0, 1).
                Blk::text(&integral_inline(var, body, from, to))
            }
        }
        Expr::Deriv { var, body, .. } => {
            // Leibniz d/dx stays on one line like every other division,
            // with the body trailing it.
            let head = Blk::text(&format!("d/d{var}"));
            hstack(&head, &expr_block_ops(body, stack_ops), " ")
        }
        Expr::ListLit(items) => {
            let parts: Vec<String> = items.iter().map(inline).collect();
            Blk::text(&format!("[{}]", parts.join(", ")))
        }
    }
}

/// Paper-form single-line integral: `∫₀¹ x² dx` when the bounds map to
/// sub/superscripts, else the argument-list form `∫(x², x, 0, 1)`.
fn integral_inline(var: &str, body: &Expr, from: &Expr, to: &Expr) -> String {
    match (subscript(&inline(from)), superscript(&inline(to))) {
        (Some(lo), Some(hi)) => {
            format!("∫{lo}{hi} {} d{}", inline(body), display_name(var))
        }
        _ => format!(
            "∫({}, {}, {}, {})",
            inline(body),
            display_name(var),
            inline(from),
            inline(to)
        ),
    }
}

/// ∑/∏ with index bounds stacked around the symbol.
fn big_operator(sym: &str, var: &str, from: &Expr, to: &Expr, body: &Expr) -> Blk {
    let f = format!("{var}={}", inline(from));
    let t = inline(to);
    let w = sym
        .chars()
        .count()
        .max(f.chars().count())
        .max(t.chars().count());
    let left = Blk {
        lines: vec![center_str(&t, w), sym.to_string(), center_str(&f, w)],
    };
    hstack(&left, &expr_block(body), " ")
}

fn call_block(name: &str, args: &[Expr]) -> Blk {
    match (name, args) {
        ("sqrt", [a]) => {
            // √x for atoms, √(x+1) otherwise.
            let atom = matches!(a, Expr::Num(_) | Expr::Var(_));
            if atom {
                Blk::text(&format!("√{}", inline(a)))
            } else {
                Blk::text(&format!("√({})", inline(a)))
            }
        }
        ("abs", [a]) => {
            let atom = matches!(a, Expr::Num(_) | Expr::Var(_));
            if atom {
                Blk::text(&format!("|{}|", inline(a)))
            } else {
                Blk::text(&format!("|({})|", inline(a)))
            }
        }
        ("log", [base, x]) => {
            let b = inline(base);
            match subscript(&b) {
                Some(sub) => Blk::text(&format!("log{sub}({})", inline(x))),
                None => Blk::text(&format!("log({b}, {})", inline(x))),
            }
        }
        _ => {
            let parts: Vec<String> = args.iter().map(inline).collect();
            Blk::text(&format!("{name}({})", parts.join(", ")))
        }
    }
}

/// Single-line division with precedence-driven grouping: additive numerators
/// and non-atomic denominators get parentheses — "(x + 1)/(x − 1)",
/// "2/(x + 3)" — so the division can't be misread. Division never stacks;
/// this one form is used everywhere, block and inline paths alike.
fn inline_div(a: &Expr, b: &Expr) -> String {
    let num = inline(a);
    let den = inline(b);
    let num = if prec(a) < 2 { format!("({num})") } else { num };
    let den = if prec(b) < 3 { format!("({den})") } else { den };
    format!("{num}/{den}")
}

/// Single-line inline rendering, used where stacked blocks cannot appear
/// (list items, constraint checks, point coordinates, big-operator bounds).
fn inline(e: &Expr) -> String {
    match e {
        Expr::Div(a, b) => inline_div(a, b),
        Expr::Neg(a) => {
            let s = inline(a);
            if prec(a) < 2 {
                format!("−({s})")
            } else {
                format!("−{s}")
            }
        }
        Expr::Pow(a, b) => {
            let base = inline(a);
            // Group composite bases: "(x + 1)²", not "x + 1²". A base that
            // is itself a power also stays grouped: "(x²)³", not "x²³"
            // (which reads as x^23).
            let base = if prec(a) < 3 || matches!(**a, Expr::Pow(..)) {
                format!("({base})")
            } else {
                base
            };
            let exp = inline(b);
            match superscript(&exp) {
                Some(sup) => format!("{base}{sup}"),
                None => format!("{base}^({exp})"),
            }
        }
        Expr::Sum {
            var,
            from,
            to,
            body,
        } => {
            format!(
                "∑({var}={}..{}, {})",
                inline(from),
                inline(to),
                inline(body)
            )
        }
        Expr::Prod {
            var,
            from,
            to,
            body,
        } => {
            format!(
                "∏({var}={}..{}, {})",
                inline(from),
                inline(to),
                inline(body)
            )
        }
        Expr::Integral {
            var,
            body,
            from,
            to,
        } => {
            format!(
                "∫({}, {var}, {}, {})",
                inline(body),
                inline(from),
                inline(to)
            )
        }
        Expr::Deriv { var, body, .. } => format!("d/d{var}({})", inline(body)),
        other => expr_block(other).lines.join(""),
    }
}

/// Render a parsed curve as display lines. The big operators (∑, ∏, ∫)
/// stack their bounds around the symbol (the paper look); division still
/// renders inline on one line. Falls back to the raw input text for forms
/// that do not pretty-render faithfully (implicit curves, data lists,
/// regressions).
pub fn curve_lines(parsed: &Parsed, fallback: &str) -> Vec<String> {
    curve_lines_ops(parsed, fallback, true)
}

/// Compact display lines: division renders inline on one line and the big
/// operators (∑, ∏, ∫) collapse to single-line forms — `∫₀¹ x² dx`,
/// `∑(k=1..4, k²)` — so every curve fits one sidebar row. Used by the
/// expressions list.
pub fn compact_curve(parsed: &Parsed, fallback: &str) -> Vec<String> {
    curve_lines_ops(parsed, fallback, false)
}

/// Compact rendering of a domain bound: six decimals, trailing zeros
/// trimmed (`6.283185`, not `6.283185307179586`).
fn fmt_bound(v: f64) -> String {
    let s = format!("{:.6}", v);
    let s = s.trim_end_matches('0');
    let s = s.trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn curve_lines_ops(parsed: &Parsed, fallback: &str, stack_ops: bool) -> Vec<String> {
    match parsed {
        Parsed::Explicit(e) => expr_block_ops(e, stack_ops).lines,
        Parsed::Surface(e) => hstack(&Blk::text("z ="), &expr_block_ops(e, stack_ops), " ").lines,
        Parsed::Polar(e) => hstack(&Blk::text("r ="), &expr_block_ops(e, stack_ops), " ").lines,
        Parsed::Point(x, y) => vec![format!("({}, {})", inline(x), inline(y))],
        Parsed::PointList(pts) => vec![format!(
            "[{}]",
            pts.iter()
                .map(|(x, y)| format!("({}, {})", inline(x), inline(y)))
                .collect::<Vec<_>>()
                .join(", ")
        )],
        Parsed::Parametric(x, y) => {
            let inner = hstack(
                &expr_block_ops(x, stack_ops),
                &expr_block_ops(y, stack_ops),
                ", ",
            );
            parens(&inner).lines
        }
        Parsed::Inequality(l, op, r) => {
            let gap = format!(" {} ", cmp_sym(*op));
            hstack(
                &expr_block_ops(l, stack_ops),
                &expr_block_ops(r, stack_ops),
                &gap,
            )
            .lines
        }
        Parsed::Constrained(inner, c) => {
            let mut lines = curve_lines_ops(inner, fallback, stack_ops);
            let checks: Vec<String> = c
                .checks
                .iter()
                .map(|(l, op, r)| format!("{} {} {}", inline(l), cmp_sym(*op), inline(r)))
                .collect();
            if let Some(last) = lines.last_mut() {
                *last = format!("{last}  {{{}}}", checks.join(", "));
            }
            lines
        }
        Parsed::Domain(inner, lo, hi) => {
            let mut lines = curve_lines_ops(inner, fallback, stack_ops);
            if let Some(last) = lines.last_mut() {
                *last = format!("{last}  [{}, {}]", fmt_bound(*lo), fmt_bound(*hi));
            }
            lines
        }
        Parsed::Implicit(_) | Parsed::List(_) | Parsed::Regression(_) => {
            vec![fallback.to_string()]
        }
    }
}

/// Single-line display form of a parsed curve — the compact sibling of
/// [`curve_lines`]. Fractions render inline (`1/x`), big operators keep
/// their symbol but drop the stacked bounds (`sum(k=1..4, k²)`), and
/// exponents stay superscripted. Used where vertical space is at a premium
/// (the expressions sidebar), so a stack of curves stays one row each.
pub fn inline_curve(parsed: &Parsed, fallback: &str) -> String {
    match parsed {
        Parsed::Explicit(e) => inline(e),
        Parsed::Surface(e) => format!("z = {}", inline(e)),
        Parsed::Polar(e) => format!("r = {}", inline(e)),
        Parsed::Point(x, y) => format!("({}, {})", inline(x), inline(y)),
        Parsed::PointList(pts) => format!(
            "[{}]",
            pts.iter()
                .map(|(x, y)| format!("({}, {})", inline(x), inline(y)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Parsed::Parametric(x, y) => format!("({}, {})", inline(x), inline(y)),
        Parsed::Domain(inner, lo, hi) => {
            format!(
                "{} [{}, {}]",
                inline_curve(inner, fallback),
                fmt_bound(*lo),
                fmt_bound(*hi)
            )
        }
        Parsed::Inequality(l, op, r) => {
            format!("{} {} {}", inline(l), cmp_sym(*op), inline(r))
        }
        Parsed::Constrained(inner, c) => {
            let checks: Vec<String> = c
                .checks
                .iter()
                .map(|(l, op, r)| format!("{} {} {}", inline(l), cmp_sym(*op), inline(r)))
                .collect();
            format!(
                "{}  {{{}}}",
                inline_curve(inner, fallback),
                checks.join(", ")
            )
        }
        Parsed::Implicit(e) => inline(e),
        Parsed::List(_) | Parsed::Regression(_) => fallback.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_curve;

    fn lines_of(src: &str) -> Vec<String> {
        let p = parse_curve(src).expect(src);
        curve_lines(&p, src)
    }

    #[test]
    fn division_is_one_line() {
        // Division renders inline on one line, grouped with parentheses —
        // never stacked over a bar.
        assert_eq!(lines_of("(x+1)/(x-1)"), vec!["(x + 1)/(x − 1)"]);
        assert_eq!(lines_of("1/2"), vec!["1/2"]);
        assert_eq!(lines_of("1/(x+1)"), vec!["1/(x + 1)"]);
        for src in ["(x+1)/(x-1)", "1/2", "1/(x+1)", "(x^2+1)/(x-2)"] {
            assert_eq!(lines_of(src).len(), 1, "{src} must be one line");
        }
    }

    #[test]
    fn inline_curve_is_single_line() {
        // Fractions inline, big operators keep their symbol, no stacked rows.
        let cases: Vec<(&str, &str)> = vec![
            ("1/x", "1/x"),
            ("x^2", "x²"),
            ("sin(x)", "sin(x)"),
            ("(x + 1)/(x - 1)", "(x + 1)/(x − 1)"),
            ("sum(k=1..4, k^2)", "∑(k=1..4, k²)"),
            ("int(x^2, x, 0, 1)", "∫(x², x, 0, 1)"),
            ("sqrt(x)", "√x"),
            ("pi*x", "π·x"),
        ];
        for (src, want) in cases {
            let parsed = parse_curve(src).expect(src);
            let line = inline_curve(&parsed, src);
            assert_eq!(line, want, "inline_curve({src:?})");
            assert!(!line.contains('\n'), "inline form must be one line");
        }
        // Curve kinds wrap the inline expression.
        let polar = parse_curve("r=cos(2theta)").expect("parse");
        assert_eq!(inline_curve(&polar, ""), "r = cos(2θ)");
        let pt = parse_curve("(2, 3)").expect("parse");
        assert_eq!(inline_curve(&pt, ""), "(2, 3)");
        let ineq = parse_curve("y > x^2").expect("parse");
        assert_eq!(inline_curve(&ineq, ""), "y > x²");
    }

    #[test]
    fn fraction_in_product() {
        // (1/2)x — inline fraction beside x, still one line.
        let l = lines_of("(1/2)x");
        assert_eq!(l.len(), 1);
        assert!(l[0].contains("1/2"));
    }

    #[test]
    fn superscripts() {
        assert_eq!(lines_of("x^2"), vec!["x²"]);
        assert_eq!(lines_of("x^3"), vec!["x³"]);
        // Non-mappable exponents fall back to ^(exp).
        assert_eq!(lines_of("x^(a+b)"), vec!["x^(a + b)"]);
        assert_eq!(lines_of("(x+1)^2"), vec!["(x + 1)²"]);
    }

    #[test]
    fn greek_letters() {
        assert_eq!(lines_of("alpha*x"), vec!["α·x"]);
        // phi is the parser's alias for theta; both display as θ.
        assert_eq!(lines_of("r = 2*phi"), vec!["r = 2θ"]);
        assert_eq!(lines_of("r = 2*phi"), lines_of("r = 2*θ"));
        assert_eq!(lines_of("2*pi"), vec!["2π"]);
    }

    #[test]
    fn sum_block() {
        let l = lines_of("sum(k=1..4, k^2)");
        assert_eq!(l.len(), 3);
        assert!(l[0].contains("4"));
        assert!(l[1].starts_with('∑'));
        assert_eq!(l[2].trim(), "k=1");
        assert!(l.iter().any(|x| x.contains("k²")));
    }

    #[test]
    fn product_block() {
        let l = lines_of("prod(k=1..4, k)");
        assert!(l[1].starts_with('∏'));
        assert_eq!(l[2].trim(), "k=1");
    }

    #[test]
    fn integral_block() {
        let l = lines_of("int(x^2, x, 0, 1)");
        assert_eq!(l.len(), 3);
        assert!(l[0].contains("1"));
        assert!(l[1].starts_with('∫'));
        assert!(l[2].contains("0"));
        assert!(l.iter().any(|x| x.contains("x²")));
    }

    #[test]
    fn derivative_is_one_line() {
        // Leibniz d/dx stays inline like every other division.
        let l = lines_of("d/dx(x^2)");
        assert_eq!(l.len(), 1);
        assert!(l[0].starts_with("d/dx"), "got {:?}", l[0]);
        assert!(l[0].contains("dx"));
        assert!(l[0].contains("x²"));
    }

    fn compact_of(src: &str) -> Vec<String> {
        let p = parse_curve(src).expect(src);
        crate::pretty::compact_curve(&p, src)
    }

    #[test]
    fn compact_fraction_is_one_line() {
        // Fractions are inline in every mode.
        assert_eq!(compact_of("(x+1)/(x-1)"), vec!["(x + 1)/(x − 1)"]);
    }

    #[test]
    fn compact_sum_is_one_line() {
        let l = compact_of("sum(k=1..4, k^2)");
        assert_eq!(l, vec!["∑(k=1..4, k²)"]);
    }

    #[test]
    fn compact_integral_paper_form() {
        // Numeric bounds become sub/superscripts: ∫₀¹ x² dx.
        let l = compact_of("int(x^2, x, 0, 1)");
        assert_eq!(l, vec!["∫₀¹ x² dx"]);
        // Non-mappable bounds fall back to the argument-list form.
        let l = compact_of("int(sin(x), x, 0, pi)");
        assert_eq!(l, vec!["∫(sin(x), x, 0, π)"]);
    }

    #[test]
    fn compact_derivative_is_one_line() {
        // d/dx is inline in compact mode too.
        let l = compact_of("d/dx(x^2)");
        assert_eq!(l.len(), 1);
        assert!(l[0].starts_with("d/dx"), "got {l:?}");
    }

    #[test]
    fn compact_nested_fraction_in_sum() {
        // Sum body stays on one line; the fraction inside renders inline.
        let l = compact_of("sum(k=1..3, k/x)");
        assert_eq!(l, vec!["∑(k=1..3, k/x)"]);
    }

    #[test]
    fn radicals_and_abs() {
        assert_eq!(lines_of("sqrt(x)"), vec!["√x"]);
        assert_eq!(lines_of("sqrt(x+1)"), vec!["√(x + 1)"]);
        assert_eq!(lines_of("abs(x)"), vec!["|x|"]);
        assert_eq!(lines_of("abs(x+1)"), vec!["|(x + 1)|"]);
        // The √ symbol parses too.
        assert_eq!(lines_of("√x"), vec!["√x"]);
    }

    #[test]
    fn factorial_and_percent() {
        assert_eq!(lines_of("5!"), vec!["5!"]);
        assert_eq!(lines_of("50%"), vec!["50%"]);
        assert_eq!(lines_of("(x+1)!"), vec!["(x + 1)!"]);
    }

    #[test]
    fn forms_and_fallbacks() {
        assert_eq!(lines_of("(2, 3)"), vec!["(2, 3)"]);
        assert_eq!(lines_of("r = cos(theta)"), vec!["r = cos(θ)"]);
        assert_eq!(lines_of("(cos(t), sin(t))"), vec!["(cos(t), sin(t))"]);
        assert_eq!(lines_of("x <= 3"), vec!["x ≤ 3"]);
        assert_eq!(lines_of("x > 2"), vec!["x > 2"]);
        // Implicit curves fall back to the raw input.
        let p = parse_curve("x^2+y^2=25").unwrap();
        assert_eq!(curve_lines(&p, "x^2+y^2=25"), vec!["x^2+y^2=25"]);
    }

    #[test]
    fn constrained_appends_restriction() {
        let l = lines_of("x^2 {x >= 0}");
        assert!(l[0].contains("x²"));
        assert!(l.last().unwrap().contains("{x ≥ 0}"));
    }

    #[test]
    fn unary_minus_and_parens() {
        assert_eq!(lines_of("-x"), vec!["−x"]);
        assert_eq!(lines_of("-(x+1)"), vec!["−(x + 1)"]);
        assert_eq!(lines_of("2*-3"), vec!["2·−3"]);
        assert_eq!(lines_of("x+1"), vec!["x + 1"]);
        assert_eq!(lines_of("x-alpha"), vec!["x − α"]);
    }

    #[test]
    fn list_literal_inline() {
        assert_eq!(lines_of("mean([1, 2, 3])"), vec!["mean([1, 2, 3])"]);
    }

    #[test]
    fn log_base_subscript() {
        assert_eq!(lines_of("log(2, 8)"), vec!["log₂(8)"]);
        assert_eq!(lines_of("log(a + b, 8)"), vec!["log(a + b, 8)"]);
    }

    #[test]
    fn number_formatting() {
        assert_eq!(fmt_num(2.0), "2");
        assert_eq!(fmt_num(-3.5), "-3.5");
        assert_eq!(fmt_num(0.333333), "0.3333");
        assert_eq!(fmt_num(f64::NAN), "NaN");
        assert_eq!(fmt_num(f64::INFINITY), "∞");
    }

    #[test]
    fn nested_fraction_in_sum() {
        // sum(k=1..3, 1/k^2) — bounds still stack around ∑, but the
        // fraction in the body renders inline (no bar).
        let l = lines_of("sum(k=1..3, 1/k^2)");
        assert_eq!(l.len(), 3);
        assert!(l.iter().any(|x| x.contains("∑")));
        assert!(l.iter().any(|x| x.contains("1/k²")), "got {l:?}");
        assert!(!l.iter().any(|x| x.contains('─')), "no fraction bar");
    }

    #[test]
    fn juxtaposed_coefficient() {
        assert_eq!(lines_of("2x"), vec!["2x"]);
        assert_eq!(lines_of("2*x"), vec!["2x"]);
        assert_eq!(lines_of("x*alpha"), vec!["x·α"]);
    }

    #[test]
    fn piecewise_inline() {
        // Braces render inline with comparison symbols; chained conditions
        // re-join into `-1 ≤ x ≤ 1`.
        assert_eq!(lines_of("{x < 0: -x, x}"), vec!["{x < 0: −x, x}"]);
        assert_eq!(
            lines_of("{-1 <= x <= 1: x^2, 1}"),
            vec!["{−1 ≤ x ≤ 1: x², 1}"]
        );
    }
}
