//! Expression parser for graphrat (M1).
//!
//! A Pratt (top-down operator precedence) parser producing an AST for
//! explicit graphing expressions in `x`, with Desmos-style syntax:
//!
//! - implicit multiplication: `2x`, `3(x+1)`, `(x+1)(x-1)`, `x sin(x)`
//! - right-associative `^` with `2^-1` and `-x^2 == -(x^2)` conventions
//! - standard functions (single-argument): sin cos tan exp ln log sqrt abs
//!   floor ceil asin acos atan
//! - constants `pi` and `e`; the variable `x`
//!
//! Implicit multiplication binds at the `*` level, so `x^2x` parses as
//! `(x^2)*x` (the `^` grabs `2` first because implicit-mul binds looser).
//!
//! Evaluation walks the AST (`eval`); NaN/Inf propagate naturally for
//! asymptotes and undefined values — callers break segments on those.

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
}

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

/// Single-argument functions available to expressions.
const FUNCTIONS: [(&str, fn(f64) -> f64); 13] = [
    ("sin", f64::sin),
    ("cos", f64::cos),
    ("tan", f64::tan),
    ("exp", f64::exp),
    ("ln", f64::ln),
    ("log", f64::log10),
    ("sqrt", f64::sqrt),
    ("abs", f64::abs),
    ("floor", f64::floor),
    ("ceil", f64::ceil),
    ("asin", f64::asin),
    ("acos", f64::acos),
    ("atan", f64::atan),
];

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
            tokens.push(Token {
                kind: TokenKind::Ident(s),
                pos: i,
            });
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
        let starts_value = matches!(
            tok.kind,
            TokenKind::Number(_) | TokenKind::Ident(_) | TokenKind::LParen
        );
        let ends_value = matches!(
            tok.kind,
            TokenKind::Number(_) | TokenKind::Ident(_) | TokenKind::RParen
        );
        if prev_ends_value && starts_value {
            // `ident(` is call syntax only for known function names; for
            // variables/constants (`x(x+1)`, `pi(x)`) it is multiplication.
            let prev_is_known_fn = match out.last() {
                Some(Token {
                    kind: TokenKind::Ident(name),
                    ..
                }) => FUNCTIONS.iter().any(|(n, _)| *n == name.as_str()),
                _ => false,
            };
            let is_call = prev_is_known_fn && matches!(tok.kind, TokenKind::LParen);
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
}

impl Parser {
    fn new(tokens: Vec<Token>, input_len: usize) -> Self {
        Self {
            tokens,
            pos: 0,
            input_len,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_pos(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.input_len, |t| t.pos)
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_prefix()?;
        loop {
            let current = match self.peek() {
                Some(t) => t,
                None => break,
            };
            let (lbp, rbp) = match binding_power(&current.kind) {
                Some(bp) => bp,
                None => break,
            };
            if lbp < min_prec {
                break;
            }
            let kind = current.kind.clone();
            self.pos += 1;
            let rhs = self.parse_expr(rbp)?;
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
                if self
                    .peek()
                    .is_some_and(|t| t.kind == TokenKind::LParen)
                {
                    self.parse_call(name, tok.pos)
                } else {
                    match name.as_str() {
                        "x" | "pi" | "e" => Ok(Expr::Var(name)),
                        _ => Err(ParseError {
                            message: format!(
                                "unknown identifier '{name}' (M1 supports x, pi, e)"
                            ),
                            position: tok.pos,
                        }),
                    }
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
            _ => Err(ParseError {
                message: format!("unexpected token at position {}", tok.pos),
                position: tok.pos,
            }),
        }
    }

    fn parse_call(&mut self, name: String, call_pos: usize) -> Result<Expr, ParseError> {
        let known = FUNCTIONS
            .iter()
            .any(|(n, _)| *n == name.as_str())
            .then_some(name.clone())
            .ok_or_else(|| ParseError {
                message: format!("unknown function '{name}'"),
                position: call_pos,
            })?;
        self.pos += 1; // '('
        let mut args = Vec::new();
        if self.peek().is_some_and(|t| t.kind == TokenKind::RParen) {
            return Err(ParseError {
                message: format!("function '{known}' needs 1 argument"),
                position: call_pos,
            });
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
                        message: format!("expected ',' or ')' in call to '{known}'"),
                        position: self.peek_pos(),
                    })
                }
            }
        }
        if args.len() != 1 {
            return Err(ParseError {
                message: format!("function '{known}' takes exactly 1 argument"),
                position: call_pos,
            });
        }
        Ok(Expr::Call(known, args))
    }
}

/// Parse an expression string into an AST.
pub fn parse(input: &str) -> Result<Expr, ParseError> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Err(ParseError {
            message: "empty expression".into(),
            position: 0,
        });
    }
    let tokens = with_implicit_multiplication(tokens);
    let mut parser = Parser::new(tokens, input.len());
    let expr = parser.parse_expr(0)?;
    if parser.pos < parser.tokens.len() {
        return Err(ParseError {
            message: "unexpected trailing input".into(),
            position: parser.peek_pos(),
        });
    }
    Ok(expr)
}

/// Evaluate a parsed expression at `x`. NaN/Inf propagate for undefined
/// values (asymptotes, domain errors); callers break curve segments there.
pub fn eval(expr: &Expr, x: f64) -> f64 {
    match expr {
        Expr::Num(n) => *n,
        Expr::Var(name) => match name.as_str() {
            "x" => x,
            "pi" => std::f64::consts::PI,
            "e" => std::f64::consts::E,
            _ => f64::NAN, // unreachable: validated at parse time
        },
        Expr::Neg(a) => -eval(a, x),
        Expr::Add(a, b) => eval(a, x) + eval(b, x),
        Expr::Sub(a, b) => eval(a, x) - eval(b, x),
        Expr::Mul(a, b) => eval(a, x) * eval(b, x),
        Expr::Div(a, b) => eval(a, x) / eval(b, x),
        Expr::Pow(a, b) => eval(a, x).powf(eval(b, x)),
        Expr::Call(name, args) => {
            let v = eval(&args[0], x);
            FUNCTIONS
                .iter()
                .find(|(n, _)| *n == name.as_str())
                .map(|(_, f)| f(v))
                .unwrap_or(f64::NAN)
        }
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
        let err = parse(input).err().expect("expected parse error");
        assert!(!err.message.is_empty());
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
        check("x sin(x)", std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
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
            Expr::Mul(
                Box::new(Expr::Num(2.0)),
                Box::new(Expr::Var("x".into()))
            )
        );
        // sin(x) -> Call
        let expr = parse_ok("sin(x)");
        assert_eq!(
            expr,
            Expr::Call(
                "sin".into(),
                vec![Expr::Var("x".into())]
            )
        );
    }

    #[test]
    fn error_cases() {
        let bad = [
            "",              // empty
            "   ",           // whitespace only
            "2+",            // missing operand
            "*2",            // leading operator
            "x^",            // missing exponent
            "sin",           // bare function name -> unknown identifier
            "foo(x)",        // unknown function
            "foo",           // unknown identifier
            "y",             // only x supported in M1
            "(x+1",          // missing closing paren
            "x+)",           // stray closing paren
            "sin()",         // empty argument list
            "sin(x,y)",      // arity: functions take exactly 1 argument
            "@)",            // invalid character
            "2 ** 3",        // double operator
            "2+-",           // dangling unary minus
            "((",            // unclosed parens
            "1+",            // missing operand
            "abs",           // bare function name
            "x @ 2",         // invalid character
            "2..3+)",        // malformed
            "log(,)",        // empty first argument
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
        // "foo(x)" — unknown function at position 0
        let err = parse("foo(x)").unwrap_err();
        assert_eq!(err.position, 0);
    }

    #[test]
    fn display_shows_message_and_position() {
        let err = parse("2+").unwrap_err();
        let text = err.to_string();
        assert!(text.contains("unexpected end of input"), "{text}");
        assert!(text.contains("position 2"), "{text}");
    }
}