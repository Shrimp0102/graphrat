//! Place in tests/ and run cargo test --locked --test graphrat_everyday
//! Checks both metadata and the actual plotted values.
use graphrat::{demos, load_session, parser, render, save_session, App};
use ratatui::{
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    Terminal,
};
fn keys(app: &mut App, input: &str) {
    for ch in input.chars() {
        let key = match ch {
            '\n' => KeyCode::Enter,
            '\x1b' => KeyCode::Esc,
            _ => KeyCode::Char(ch),
        };
        app.handle_key(KeyEvent::new(key, KeyModifiers::NONE));
    }
}
fn app_for(expr: &str) -> App {
    let mut app = App::empty();
    app.add_expression(expr).unwrap();
    app
}
fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-7,
        "expected {expected}, got {actual}"
    );
}
fn y(app: &App, x: f64) -> f64 {
    app.curves[0].point_at(x).unwrap().1
}
fn tmp(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("graphrat-everyday-{}-{tag}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    dir.join("session.gr")
}
fn clean(path: &std::path::Path) {
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(path.parent().unwrap()).unwrap();
}
fn plot_cells(app: &mut App) -> usize {
    let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
    terminal.draw(|frame| render(app, frame)).unwrap();
    let r = app.layout().plot_inner;
    let buf = terminal.backend().buffer();
    let mut n = 0;
    for row in r.top()..r.bottom() {
        for col in r.left()..r.right() {
            let c = &buf[(col, row)];
            if c.fg == app.curves[0].color && c.symbol() != " " {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn undo_and_redo_restore_the_graph_and_the_slider() {
    let mut a = app_for("a*x");
    let mut values = vec![];
    for input in ["", "]", "u", "U"] {
        keys(&mut a, input);
        values.push((a.params["a"], y(&a, 2.0)));
    }
    assert_eq!(values, [(1., 2.), (1.1, 2.2), (1., 2.), (1.1, 2.2)]);
}

#[test]
fn a_rejected_load_preserves_the_actual_graph() {
    let mut a = app_for("a*x");
    a.set_param("a", 4.0);
    let path = tmp("rollback");
    std::fs::write(
        &path,
        "graphrat-session 4\nparam a 7\ndef v b b+1\ncurve 1 0 b*x\n",
    )
    .unwrap();
    let result = load_session(&mut a, &path);
    clean(&path);
    assert!(result.is_err());
    close(a.params["a"], 4.);
    close(y(&a, 2.), 8.);
}

#[test]
fn correcting_an_invalid_edit_replaces_the_original_curve() {
    let mut a = app_for("x");
    keys(&mut a, "e+\n");
    assert!(a.last_error.is_some());
    keys(&mut a, "2\n");
    assert_eq!(
        a.curves
            .iter()
            .map(|c| c.input.as_str())
            .collect::<Vec<_>>(),
        ["x+2"]
    );
    close(y(&a, 2.), 4.);
}

#[test]
fn explicit_horizontal_line_draws_but_bare_number_stays_a_value() {
    assert_eq!(plot_cells(&mut app_for("3")), 0);
    let reference = plot_cells(&mut app_for("y=3+0*x"));
    assert!(reference > 40);
    let actual = plot_cells(&mut app_for("y=3"));
    assert!(
        actual > 40,
        "only {actual} curve cells for y=3, versus {reference} for y=3+0*x"
    );
}

#[test]
fn slider_keyboard_step_matches_animation_from_its_minimum() {
    let scenario = || {
        let mut a = app_for("a=1 [1,9,2]");
        a.add_expression("a*x").unwrap();
        a
    };
    let mut manual = scenario();
    keys(&mut manual, "]");
    let mut animated = scenario();
    animated.toggle_animation();
    animated.advance_animation();
    close(animated.params["a"], 3.);
    close(manual.params["a"], animated.params["a"]);
}

#[test]
fn divergent_integral_through_zero_never_gets_a_finite_answer() {
    let a = app_for("int(1/x^2,x,-1,2)");
    let v = y(&a, 0.);
    assert!(!v.is_finite(), "divergent integral evaluated to {v}");
}

#[test]
fn integral_of_sqrt_stays_visible_during_pan() {
    let mut a = app_for("int(sqrt(t),t,0,x)");
    close(y(&a, 1.), 2. / 3.);
    a.input_hot = 4;
    let active = plot_cells(&mut a);
    a.input_hot = 0;
    let idle = plot_cells(&mut a);
    let prev = parser::fast_eval();
    parser::set_fast_eval(true);
    let moving_y = y(&a, 1.);
    parser::set_fast_eval(prev);
    assert!(
        (moving_y - 2. / 3.).abs() < 0.001,
        "moving y(1)={moving_y}, occupied cells during movement = {active}, idle = {idle}"
    );
    assert!(idle > 5, "idle view has only {idle} cells");
    assert!(
        active > 5,
        "moving view has {active} cells versus {idle} idle"
    );
}

#[test]
fn wave_formula_matches_its_caption_away_from_phase_zero() {
    let t = std::f64::consts::FRAC_PI_2;
    let a = demos::interference_document(t);
    let parser::Parsed::Implicit(expr) = &a.curves[0].kind else {
        panic!("first contour missing")
    };
    let p = 2.0 * t;
    let q = 1.35 * t.sin();
    // At the origin both distances equal 3. First contour is at +0.63.
    let expected = (9.0 - p).cos() + (9.0 - p + q).cos() - 0.63;
    let actual = parser::eval2(expr, 0., 0.);
    assert!(
        (actual - expected).abs() < 3e-6,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn euler_constant_survives_slider_substitution() {
    let a = app_for("e^x");
    let logarithm = app_for("ln(e)");
    let exponential = app_for("exp(x)");
    let direct = parser::eval(&parser::parse_expression("e^x").unwrap(), 1.);
    close(direct, std::f64::consts::E);
    close(y(&exponential, 1.), direct);
    assert!(
        (y(&a, 1.) - direct).abs() < 1e-10
            && (y(&logarithm, 0.) - 1.).abs() < 1e-10
            && !a.params.contains_key("e"),
        "e^1 = {}, ln(e) = {}, slider e = {:?}",
        y(&a, 1.),
        y(&logarithm, 0.),
        a.params.get("e")
    );
}

#[test]
fn common_math_controls() {
    for (expr, x, expected) in [
        ("x^2+2x+1", 2., 9.),
        ("2(x+1)", 2., 6.),
        ("-x^2", 3., -9.),
        ("2^3^2", 0., 512.),
        ("2^-1", 0., 0.5),
        ("sin(pi/2)", 0., 1.),
        ("exp(1)", 0., std::f64::consts::E),
        ("log(100)", 0., 2.),
        ("|x|", -2., 2.),
        ("sqrt(x)", 4., 2.),
        ("d/dx (x^2)", 3., 6.),
        ("int(x^2,x,0,1)", 0., 1. / 3.),
        ("int(sin(x),x,0,pi)", 0., 2.),
        ("sum(k=1..5,k)", 0., 15.),
        ("{x<0:-x,x}", -3., 3.),
    ] {
        let a = app_for(expr);
        let val = y(&a, x);
        assert!(
            (val - expected).abs() < 1e-7,
            "{expr} at {x} expected {expected}, got {val}"
        );
    }
}

#[test]
fn save_load_preserves_definition_and_slider_values() {
    let mut a = app_for("f(x)=a*x+1");
    a.add_expression("f(x)").unwrap();
    a.set_param("a", 2.5);
    close(y(&a, 2.), 6.);
    let path = tmp("valid");
    save_session(&a, &path).unwrap();
    let mut b = App::empty();
    load_session(&mut b, &path).unwrap();
    clean(&path);
    close(y(&b, 2.), 6.);
    close(b.params["a"], 2.5);
}

#[test]
fn ordinary_curves_and_visibility_controls() {
    for expr in [
        "2x+1",
        "x^2",
        "sin(x)",
        "x=3",
        "x^2+y^2=9",
        "r=3*cos(2*theta)",
        "(cos(t),sin(t))",
    ] {
        let mut a = app_for(expr);
        let on = plot_cells(&mut a);
        assert!(on > 4, "{expr} has {on} cells");
        keys(&mut a, "v");
        assert_eq!(plot_cells(&mut a), 0);
        keys(&mut a, "v");
        assert_eq!(plot_cells(&mut a), on);
    }
}
