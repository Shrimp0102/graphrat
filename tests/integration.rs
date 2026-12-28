//! Numerical-integration regression tests (M6 `int(...)`).
//!
//! These pin the behaviours the adaptive Simpson + alternate-grid
//! cross-check must have: oscillatory integrands that alias on whole-cycle
//! grids, exact polynomial/exponential values, reversed bounds, degenerate
//! bounds, and a narrow Gaussian peak that naive uniform sampling misses.

use graphrat::parser::{eval, parse};

fn integral(expr: &str) -> f64 {
    let e = parse(expr).unwrap_or_else(|e| panic!("parse {expr}: {e:?}"));
    eval(&e, 0.0)
}

#[test]
fn oscillatory_integrals_cancel() {
    // cos(k*pi*x) over [0,1] integrates to sin(k*pi)/(k*pi) = 0 for every
    // integer k — including the aliasing-prone whole-cycle cases (k even)
    // and the half-period-mismatch case k = 65.
    for k in [65usize, 130, 256, 512] {
        let v = integral(&format!("int(cos({k}*pi*x), x, 0, 1)"));
        assert!(v.abs() < 1e-8, "int(cos({k}*pi*x)) = {v}, expected ~0");
    }
    // Sanity: a non-cancelling integrand is really being sampled.
    let v = integral("int(sin(pi*x), x, 0, 1)");
    assert!(
        (v - 2.0 / std::f64::consts::PI).abs() < 1e-6,
        "int(sin(pi*x)) = {v}, expected 2/pi"
    );
}

#[test]
fn polynomial_and_exponential_integrals() {
    assert!((integral("int(x^2, x, 0, 3)") - 9.0).abs() < 1e-9);
    // Odd function over a symmetric interval.
    assert!(integral("int(x^3, x, -1, 1)").abs() < 1e-9);
    let e_minus_1 = std::f64::consts::E - 1.0;
    assert!((integral("int(exp(x), x, 0, 1)") - e_minus_1).abs() < 1e-8);
    // Reversed bounds negate the integral.
    assert!((integral("int(x^2, x, 3, 0)") + 9.0).abs() < 1e-9);
    // Degenerate bounds are exactly zero.
    assert_eq!(integral("int(x^2, x, 2, 2)"), 0.0);
}

#[test]
fn narrow_peak_integral() {
    // Gaussian exp(-500*(x-0.5)^2): peak width ~0.045, exact integral over
    // [0,1] ~= sqrt(pi/500) (tails negligible). Uniform sampling that never
    // refines near the peak misses it; adaptive Simpson must find it.
    let exact = (std::f64::consts::PI / 500.0).sqrt();
    let v = integral("int(exp(-500*(x-0.5)^2), x, 0, 1)");
    assert!(
        (v - exact).abs() < 1e-3 * exact,
        "narrow peak: {v} vs exact {exact}"
    );
}
