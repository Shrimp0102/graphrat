//! Run with cargo test --locked --test graphrat_round4
use graphrat::{fractal, parser, save_session, App};

fn integral(src: &str) -> f64 {
    parser::eval(&parser::parse_expression(src).unwrap(), 0.0)
}

#[test]
fn adding_a_constant_preserves_the_area_of_a_narrow_peak() {
    let area = integral("int(1+exp(-100000000*(x-0.37)^2), x, 0, 1)");
    let expected = 1.0 + std::f64::consts::PI.sqrt() / 10000.0;
    assert!(
        (area - expected).abs() < 1e-9,
        "expected {expected}, got {area}"
    );
}

#[test]
fn divergent_integral_with_off_grid_pole_is_unresolved() {
    let area = integral("int(1/(x-0.3)^2, x, 0, 1)");
    assert!(!area.is_finite(), "divergent integral returned {area}");
}

#[test]
fn scaled_fractal_handles_a_one_pixel_viewport() {
    let state = fractal::FractalState::mandelbrot();
    let rgb = fractal::render(&state, 1, 1, 2, None);
    assert_eq!(rgb.len(), 3);
}

#[test]
fn saving_a_session_preserves_an_unrelated_sibling() {
    let dir = std::env::temp_dir().join(format!("graphrat-sibling-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let sibling = dir.join("graph.gr.tmp");
    std::fs::write(&sibling, b"keep me").unwrap();
    let result = save_session(&App::empty(), &dir.join("graph.gr"));
    let preserved = std::fs::read(&sibling).ok();
    std::fs::remove_dir_all(dir).unwrap();
    result.unwrap();
    assert_eq!(preserved.as_deref(), Some(b"keep me".as_slice()));
}

#[test]
fn an_asymmetric_step_is_not_a_root() {
    let roots = graphrat::find_roots(|x| if x < 0.1 { -1.0 } else { 1e-12 }, -1.0, 1.0, 8);
    assert!(roots.is_empty(), "step produced {roots:?}");
}

#[test]
fn left_boundary_zero_is_found() {
    let roots = graphrat::find_roots(|x| -x, 0.0, 1.0, 8);
    assert_eq!(roots, vec![0.0]);
}

#[test]
fn cli_exports_three_distinct_fractals() {
    let dir = std::env::temp_dir().join(format!("graphrat-png-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut frames = Vec::new();
    for (i, expr) in ["mandelbrot()", "julia(-0.8,0.156)", "burningship()"]
        .iter()
        .enumerate()
    {
        let path = dir.join(format!("{i}.png"));
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_graphrat"))
            .arg("--export-png")
            .arg(&path)
            .arg(expr)
            .output()
            .unwrap();
        assert!(output.status.success(), "{expr} failed: {output:?}");
        frames.push(image::open(path).unwrap().to_rgb8());
    }
    std::fs::remove_dir_all(dir).unwrap();
    for i in 0..frames.len() {
        for j in 0..i {
            assert!(
                frames[i] != frames[j],
                "fractal PNGs {j} and {i} are identical"
            );
        }
    }
}
