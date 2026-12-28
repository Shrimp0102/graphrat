//! Additional integration tests for the revised Graphrat sources.
//! Save under tests/ and run cargo test --locked --test graphrat_followup.
//! These assertions express desired behavior, so failures reproduce review findings.
use graphrat::{find_roots, load_session, parser, App};
use std::fs;

fn load_text(app: &mut App, tag: &str, text: &str) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("graphrat-followup-{}-{tag}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("case.gr");
    fs::write(&path, text).unwrap();
    let result = load_session(app, &path);
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
    result
}

#[test]
fn empty_session_cannot_erase_curves() {
    let mut app = App::empty();
    app.add_expression("x^2").unwrap();
    let result = load_text(&mut app, "empty", "");
    assert_eq!(app.curves.len(), 1, "load returned {result:?}");
    assert!(result.is_err());
}

#[test]
fn invalid_slider_range_rejected_before_nudging() {
    let mut app = App::empty();
    let text = "graphrat-session 4\nparam a 1\npbound a 5 0 1\ncurve 1 0 a*x\n";
    if load_text(&mut app, "bounds", text).is_ok() {
        app.nudge_param(1.0);
        panic!("accepted reversed slider limits");
    }
}

#[test]
fn alternate_grid_must_not_overrule_correct_integral() {
    let e = parser::parse_expression("int(cos(130*pi*x), x, 0, 1)").unwrap();
    let v = parser::eval(&e, 0.0);
    assert!(v.abs() < 1e-8, "expected 0 over 65 cycles, got {v}");
}

#[test]
fn index_conversion_cannot_collapse_an_oversized_sum() {
    // The range spans more than the 100,000-term cap and exceeds i64.
    let e = parser::parse_expression("sum(k=10^20..10^21, 1)").unwrap();
    let v = parser::eval(&e, 0.0);
    assert!(v.is_nan(), "expected an invalid range, got {v}");
}

#[test]
fn small_jump_is_not_a_root() {
    let roots = find_roots(|x| if x < 0.1 { -1e-10 } else { 1e-10 }, -1.0, 1.0, 8);
    assert!(roots.is_empty(), "jump with no zero produced {roots:?}");
}

#[test]
fn derivative_inside_function_uses_argument() {
    let mut app = App::empty();
    app.add_expression("g(x)=d/dx (x^2)").unwrap();
    app.add_expression("g(x)").unwrap();
    let (_, y) = app.curves[0].point_at(3.0).unwrap();
    assert!((y - 6.0).abs() < 1e-6, "expected 6, got {y}");
}

#[test]
fn table_step_at_deep_zoom_stays_valid() {
    let mut app = App::empty();
    app.viewport.zoom(1e-12);
    app.adjust_table_step(false);
    let step = app.table_step.unwrap();
    assert!(step > 0.0 && step <= app.viewport.x_span());
}

#[test]
fn demo_rgb_reaches_the_last_row() {
    use graphrat::demos::{cube_document, frame_to_rgb, DEMO_HEIGHT};
    let rgb = frame_to_rgb(&mut cube_document());
    let height = DEMO_HEIGHT as usize * graphrat::demos::BLOCK_H as usize;
    let stride = rgb.len() / height;
    let blank_rows = rgb
        .chunks_exact(stride)
        .rev()
        .take_while(|row| row.iter().all(|&x| x == 0))
        .count();
    assert_eq!(
        blank_rows, 0,
        "unexpected black rows at bottom of cube frame"
    );
}
