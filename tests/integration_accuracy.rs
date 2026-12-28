//! New checks for the 64, 128, 130 panel integration scheme.
use graphrat::parser;

fn integral(src: &str) -> f64 {
    let expression = parser::parse_expression(src).unwrap();
    parser::eval(&expression, 0.0)
}

#[test]
fn oscillation_at_common_grid_frequency() {
    // The sample counts 64, 128 and 130 all divide 8,320.
    let result = integral("int(cos(16640*pi*x), x, 0, 1)");
    assert!(
        result.abs() < 1e-8,
        "expected zero over 8,320 cycles, got {result}"
    );
}

#[test]
fn narrow_gaussian_off_the_sampling_grid() {
    // After u = 10000(x - 0.37), both omitted tails are negligible.
    let expected = std::f64::consts::PI.sqrt() / 10000.0;
    let result = integral("int(exp(-100000000*(x-0.37)^2), x, 0, 1)");
    assert!(
        (result - expected).abs() < 1e-9,
        "expected {expected}, got {result}"
    );
}
