//! Regression cases for Graphrat 0.17.3. Place this file under tests/.
//! Run cargo test --locked --test graphrat_review
//! Assertions describe desired behavior. The baseline is expected to fail.
use graphrat::{find_roots, load_session, parser, pretty, save_session, App, AxisScale};
use std::fs;
use std::path::PathBuf;

fn session_file(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("graphrat-review-{}-{tag}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    dir.join("test.gr")
}

fn remove_session(path: &std::path::Path) {
    fs::remove_file(path).unwrap();
    fs::remove_dir(path.parent().unwrap()).unwrap();
}

#[test]
fn failed_load_preserves_document() {
    let path = session_file("atomic");
    let mut app = App::empty();
    app.add_expression("x^2").unwrap();
    fs::write(&path, "graphrat-session 3\ndef v a a+1\ncurve 1 0 a*x\n").unwrap();
    let result = load_session(&mut app, &path);
    remove_session(&path);
    assert!(result.is_err());
    assert_eq!(app.curves.len(), 1, "original curve was lost");
    assert_eq!(app.curves[0].input, "x^2");
    assert!(app.user_vars.is_empty());
}

#[test]
fn failed_load_preserves_future_undo() {
    let path = session_file("undo");
    let mut app = App::empty();
    fs::write(&path, "graphrat-session 3\ndef v a a+1\ncurve 1 0 a*x\n").unwrap();
    let result = load_session(&mut app, &path);
    remove_session(&path);
    assert!(result.is_err());
    app.add_expression("x").unwrap();
    app.add_expression("x^2").unwrap();
    assert!(app.undo());
    assert_eq!(app.curves.len(), 1);
    assert_eq!(app.curves[0].input, "x");
}

#[test]
fn log_session_preserves_world_window() {
    let path = session_file("log");
    let mut app = App::empty();
    app.viewport.scale = AxisScale::LogLog;
    app.viewport.x_min = -2.0;
    app.viewport.x_max = 2.0;
    save_session(&app, &path).unwrap();
    let mut loaded = App::empty();
    load_session(&mut loaded, &path).unwrap();
    remove_session(&path);
    assert_eq!(loaded.viewport, app.viewport);
}

#[test]
fn redefinition_must_not_silently_keep_old_graph() {
    let mut app = App::empty();
    app.add_expression("a=2").unwrap();
    app.add_expression("a*x").unwrap();
    let result = app.add_expression("a=a+1");
    let point = app.curves[0].point_at(3.0);
    assert!(
        result.is_err(),
        "accepted a=a+1, a={:?}, point at 3={point:?}",
        app.user_vars["a"]
    );
    assert_eq!(app.user_vars["a"], "2");
}

#[test]
fn pole_is_not_a_root() {
    let roots = find_roots(|x| 1.0 / (x - 0.1), -1.0, 1.0, 8);
    assert!(roots.is_empty(), "false roots: {roots:?}");
}

#[test]
fn oscillatory_integral_does_not_alias_to_a_constant() {
    let e = parser::parse_expression("int(cos(256*pi*x), x, 0, 1)").unwrap();
    let v = parser::eval(&e, 0.0);
    assert!(
        v.abs() < 1e-7,
        "128 full cycles should integrate to zero, got {v}"
    );
}

#[test]
fn function_argument_avoids_capture_by_inner_sum() {
    let mut app = App::empty();
    app.add_expression("g(x)=sum(k=1..2,x)").unwrap();
    app.add_expression("sum(k=1..3,g(k))").unwrap();
    assert_eq!(app.curves[0].constant_value(), Some(12.0));
}

#[test]
fn caller_binder_cannot_hide_function_parameter() {
    let mut app = App::empty();
    app.add_expression("g(x)=x^2").unwrap();
    app.add_expression("int(g(2), x, 0, 1)").unwrap();
    let v = app.curves[0].constant_value().unwrap();
    assert!((v - 4.0).abs() < 1e-7, "expected 4, got {v}");
}

#[test]
fn nested_powers_keep_grouping() {
    let src = "(x^2)^3";
    let displayed = pretty::compact_curve(&parser::parse_curve(src).unwrap(), src).join("");
    assert_ne!(displayed, "x²³", "displayed as x to the 23rd power");
}

#[test]
fn tiny_coefficient_does_not_display_as_zero() {
    let show = |s: &str| pretty::compact_curve(&parser::parse_curve(s).unwrap(), s);
    assert_ne!(show("0.00001*x"), show("0*x"));
}

#[test]
fn oversized_ranges_do_not_overflow() {
    // NaN body exits on the first term even on a release build with a broken cap.
    for op in ["sum", "prod"] {
        let src = format!("{op}(k=0..10^20, sqrt(-1))");
        let e = parser::parse_expression(&src).unwrap();
        assert!(parser::eval(&e, 0.0).is_nan());
    }
}

#[test]
fn help_card_clears_underlying_graph() {
    use ratatui::backend::TestBackend;
    let mut app = App::empty();
    app.add_expression("sin(x)").unwrap();
    app.help_visible = true;
    let mut term = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    term.draw(|frame| graphrat::render(&mut app, frame))
        .unwrap();
    let buf = term.backend().buffer();
    let mut leaked = 0;
    for y in 1..23 {
        for x in 20..80 {
            if buf[(x, y)]
                .symbol()
                .chars()
                .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
            {
                leaked += 1;
            }
        }
    }
    assert_eq!(leaked, 0, "braille cells left inside the help card");
}

#[test]
fn regression_keeps_visible_observations() {
    use ratatui::backend::TestBackend;
    let mut app = App::empty();
    for expr in ["[1,2,7,10]", "y~mx+b", "0.5*x^2-2"] {
        app.add_expression(expr).unwrap();
    }
    let mut term = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    term.draw(|frame| graphrat::render(&mut app, frame))
        .unwrap();
    let buf = term.backend().buffer();
    let plot = app.layout().plot_inner;
    let mut dots = 0;
    for y in plot.top()..plot.bottom() {
        for x in plot.left()..plot.right() {
            if buf[(x, y)].symbol() == "●" {
                dots += 1;
            }
        }
    }
    assert_eq!(dots, 4, "data dots after rendering the fit");
}

#[test]
fn long_flat_expression_exits_cleanly() {
    // Use a subprocess so a stack overflow cannot terminate the test runner.
    let path = session_file("flat").with_extension("svg");
    let expr = vec!["1"; 1000].join("+");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_graphrat"))
        .current_dir(path.parent().unwrap())
        .env("HOME", path.parent().unwrap())
        .env("XDG_CONFIG_HOME", path.parent().unwrap())
        .args(["--export-svg", "test.svg", &expr])
        .output()
        .unwrap();
    if path.exists() {
        fs::remove_file(&path).unwrap();
    }
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
    let error = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success()
            || (run.status.code() == Some(1) && error.contains("invalid expression")),
        "{error}"
    );
}
