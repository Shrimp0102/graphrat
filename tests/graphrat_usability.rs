//! Terminal interactions with the real application state and rendered cells.

use graphrat::{render, App};
use ratatui::{
    backend::TestBackend,
    buffer::Buffer,
    crossterm::event::{
        KeyCode as K, KeyEvent, KeyModifiers, MouseButton as B, MouseEvent, MouseEventKind as M,
    },
    Terminal,
};
fn key(a: &mut App, k: K) {
    a.handle_key(KeyEvent::new(k, KeyModifiers::NONE));
}
fn keys(a: &mut App, s: &str) {
    for c in s.chars() {
        key(
            a,
            match c {
                '\n' => K::Enter,
                '\t' => K::Tab,
                '\x1b' => K::Esc,
                _ => K::Char(c),
            },
        )
    }
}
fn mouse(a: &mut App, kind: M, x: u16, y: u16) {
    a.handle_mouse(MouseEvent {
        kind,
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    });
}
fn click(a: &mut App, x: u16, y: u16) {
    mouse(a, M::Down(B::Left), x, y);
    mouse(a, M::Up(B::Left), x, y);
}
fn app(expr: &str) -> App {
    let mut a = App::empty();
    for e in expr.split(';') {
        if !e.is_empty() {
            a.add_expression(e).unwrap();
        }
    }
    a
}
fn draw(a: &mut App, w: u16, h: u16) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| render(a, f)).unwrap();
    t.backend().buffer().clone()
}
fn row(buf: &Buffer, y: u16, x1: u16, x2: u16) -> String {
    (x1..x2).map(|x| buf[(x, y)].symbol()).collect::<String>()
}
fn text(b: &Buffer) -> String {
    b.content.iter().map(|c| c.symbol()).collect()
}

#[test]
fn control_keyboard_adjustment_works_on_selected_curve() {
    let mut a = app("a*x+b");
    keys(&mut a, ".]");
    assert_eq!((a.params["a"], a.params["b"]), (1.0, 1.1));
    keys(&mut a, "[,");
    assert_eq!(a.active_param(), Some(("a", 1.0)));
    keys(&mut a, "a");
    assert!(a.animation.is_some());
    keys(&mut a, "a");
    assert!(a.animation.is_none());
}

#[test]
fn control_library_arrow_navigation_keeps_a_highlight() {
    use ratatui::style::Modifier;
    let mut a = App::default();
    keys(&mut a, "l");
    for _ in 0..20 {
        key(&mut a, K::Down);
    }
    let b = draw(&mut a, 80, 24);
    assert_eq!(a.library_sel, 20);
    assert!((1..23).any(|y| (9..71).any(|x| b[(x, y)].modifier.contains(Modifier::REVERSED))));
}

#[test]
fn help_blocks_delete_behind_overlay() {
    let mut a = App::default();
    keys(&mut a, "h");
    draw(&mut a, 80, 24);
    keys(&mut a, "d");
    assert_eq!(
        a.curves.len(),
        1,
        "d reached the graph while Help was visible"
    );
}

#[test]
fn escape_closes_help_even_after_mouse_motion() {
    let mut a = App::default();
    keys(&mut a, "h");
    draw(&mut a, 80, 24);
    mouse(&mut a, M::Moved, 49, 11);
    key(&mut a, K::Esc);
    assert!(!a.help_visible, "Esc consumed a trace under Help");
}

#[test]
fn switching_from_definition_to_curve_changes_delete_target() {
    let mut a = app("a=2;x;x^2");
    keys(&mut a, "j\t");
    assert_eq!(a.selected, 1);
    keys(&mut a, "d");
    assert!(
        a.user_vars.contains_key("a"),
        "d deleted a after Tab selected a curve"
    );
    assert_eq!(a.curves.len(), 1);
}

fn scroll_here(a: &mut App, x: u16, y: u16, height: u16, panel: &str) {
    let b = draw(a, 80, height);
    let span = a.viewport.x_span();
    mouse(a, M::ScrollDown, x, y);
    let c = draw(a, 80, height);
    assert_eq!(
        a.viewport.x_span(),
        span,
        "wheel over {panel} changed graph zoom"
    );
    assert!(
        b != c,
        "wheel over {panel} did not move its content or selection"
    );
}
#[test]
fn wheel_scrolls_help() {
    let mut a = App::default();
    keys(&mut a, "h");
    scroll_here(&mut a, 40, 8, 24, "Help");
}
#[test]
fn wheel_scrolls_library() {
    let mut a = App::default();
    keys(&mut a, "l");
    scroll_here(&mut a, 40, 8, 24, "library");
}
#[test]
fn wheel_scrolls_overflowing_sidebar() {
    let mut a = App::empty();
    for i in 0..15 {
        a.add_expression(&format!("a*x+{i}")).unwrap();
    }
    scroll_here(&mut a, 10, 6, 16, "sidebar");
}
#[test]
fn first_up_moves_help_after_page_down_reaches_end() {
    let mut a = App::default();
    keys(&mut a, "h");
    let mut last = draw(&mut a, 80, 24);
    for _ in 0..5 {
        key(&mut a, K::PageDown);
        last = draw(&mut a, 80, 24);
    }
    key(&mut a, K::Up);
    assert!(
        last != draw(&mut a, 80, 24),
        "the first Up left the screen unchanged"
    );
}
#[test]
fn visible_add_opens_editor() {
    let mut a = App::default();
    let b = draw(&mut a, 80, 24);
    let (x, y) = (0..24)
        .find_map(|y| {
            row(&b, y, 0, 20).find("+ Add").map(|x| {
                let chars = row(&b, y, 0, 20)[..x].chars().count() as u16;
                (chars + 2, y)
            })
        })
        .expect("missing visible Add action");
    click(&mut a, x, y);
    assert!(
        a.input_mode && a.editing.is_none(),
        "click on the visible + Add label did nothing"
    );
}
#[test]
fn dragging_b_moves_b_without_editing_formula() {
    let mut a = app("a*x+b");
    let b = draw(&mut a, 80, 24);
    let y = (0..24).find(|&y| row(&b, y, 0, 20).contains("b=")).unwrap();
    let x = (0..20)
        .find(|&x| b[(x, y)].symbol() == "●")
        .expect("missing slider handle");
    mouse(&mut a, M::Down(B::Left), x, y);
    mouse(&mut a, M::Drag(B::Left), x + 3, y);
    mouse(&mut a, M::Up(B::Left), x + 3, y);
    assert!(
        !a.input_mode,
        "dragging parameter b opened the expression editor"
    );
    assert!(a.params["b"] > 1.0);
    assert_eq!(a.params["a"], 1.0);
    assert_eq!(a.active_param().unwrap().0, "b");
}
#[test]
fn newest_curve_is_ready_after_leaving_add_mode() {
    let mut a = App::default();
    keys(&mut a, "ia*x+b\n");
    if a.input_mode {
        key(&mut a, K::Esc);
    }
    keys(&mut a, "]");
    assert_eq!(
        a.params["a"], 1.1,
        "new slider needs an extra Tab from the stock launch"
    );
}
#[test]
fn active_param_is_distinguishable_without_color() {
    let mut a = app("a*x+b");
    let b = draw(&mut a, 60, 18);
    keys(&mut a, ".");
    let c = draw(&mut a, 60, 18);
    assert_eq!(a.active_param().unwrap().0, "b");
    assert!(
        text(&b) != text(&c),
        "switching from a to b changed no text at 60x18"
    );
}
#[test]
fn library_card_clears_plot_symbols() {
    let mut a = App::default();
    keys(&mut a, "lsliders");
    let b = draw(&mut a, 80, 24);
    let y = (0..24)
        .find(|&y| row(&b, y, 0, 80).contains("function library"))
        .unwrap();
    let left = (0..80).find(|&x| b[(x, y)].symbol() == "╭").unwrap();
    let right = (left + 1..80).find(|&x| b[(x, y)].symbol() == "╮").unwrap();
    let end = (y + 1..24).find(|&r| b[(left, r)].symbol() == "╰").unwrap();
    let dots = (y + 1..end)
        .flat_map(|r| row(&b, r, left + 1, right).chars().collect::<Vec<_>>())
        .filter(|c| ('\u{2801}'..='\u{28ff}').contains(c))
        .count();
    assert_eq!(
        dots, 0,
        "plotted curve characters inside the filtered library card"
    );
}
#[test]
fn long_input_keeps_typed_suffix_visible() {
    let mut a = App::default();
    keys(
        &mut a,
        "isin(sqrt((x-3)^2+y^2)-a)+sin(sqrt((x+3)^2+y^2)-a)=0+12345",
    );
    draw(&mut a, 60, 18);
    keys(&mut a, "+98765");
    let b = draw(&mut a, 60, 18);
    assert!(a.input_buffer.ends_with("+98765"));
    assert!(
        (0..18).any(|y| row(&b, y, 0, 60).contains("98765")),
        "neither input view shows the new digits"
    );
}
#[test]
fn stopping_animation_takes_one_undo() {
    let mut a = app("a*x+b");
    keys(&mut a, "a");
    for _ in 0..5 {
        a.advance_animation();
    }
    keys(&mut a, "a");
    assert!(a.params["a"] > 1.0);
    keys(&mut a, "u");
    assert_eq!(
        a.params.get("a"),
        Some(&1.0),
        "one undo should undo one animation run"
    );
}

fn thumb(a: &mut App, name: &str, w: u16, h: u16) -> (u16, u16) {
    let buf = draw(a, w, h);
    let end = a.layout().sidebar.right();
    let y = (0..h)
        .find(|&y| row(&buf, y, 0, end).contains(name))
        .expect("parameter is visible");
    let x = (0..end)
        .find(|&x| buf[(x, y)].symbol() == "●")
        .expect("thumb is visible");
    (x, y)
}

#[test]
fn mouse_works_in_empty_add_prompt_but_protects_drafts() {
    let mut a = App::default();
    keys(&mut a, "ia*x+b\n");
    let (x, y) = thumb(&mut a, "b=", 80, 24);
    click(&mut a, x, y);
    assert_eq!(a.active_param(), Some(("b", 1.0)));
    assert!(!a.input_mode);
    keys(&mut a, "ix+2");
    click(&mut a, x, y);
    assert_eq!(a.input_buffer, "x+2");
}

#[test]
fn responsive_controls_and_resize() {
    for (w, h) in [
        (40, 12),
        (60, 18),
        (80, 24),
        (100, 24),
        (120, 32),
        (160, 45),
    ] {
        let mut a = app("a*x+b");
        let (x, y) = thumb(&mut a, "b=", w, h);
        click(&mut a, x, y);
        assert_eq!(a.active_param(), Some(("b", 1.0)));
        let buf = draw(&mut a, w, h);
        let end = a.layout().sidebar.right();
        assert!(row(&buf, y, 0, end).contains(">b="));
        let add = (0..h)
            .find(|&r| row(&buf, r, 0, end).contains("+ Add"))
            .unwrap();
        click(&mut a, 4, add);
        assert!(a.input_mode);
        key(&mut a, K::Esc);
        click(&mut a, 4, h - 3);
        assert!(!a.input_mode);
        keys(&mut a, "h");
        draw(&mut a, w, h);
        key(&mut a, K::End);
        draw(&mut a, 120, 32);
        let offset = a.help_scroll;
        key(&mut a, K::Up);
        assert_eq!(a.help_scroll + 1, offset);
    }
}

#[test]
fn bounded_drag_is_one_edit_and_release_ends_it() {
    let mut a = app("b=2 [0,10,0.5];a*x+b");
    let (x, y) = thumb(&mut a, "b=", 100, 24);
    let view = a.viewport.clone();
    mouse(&mut a, M::Down(B::Left), x, y);
    assert_eq!(a.params["b"], 2.);
    for dest in [x + 1, 0, 90] {
        mouse(&mut a, M::Drag(B::Left), dest, y);
        assert_eq!((a.params["b"] * 2.).fract(), 0.);
        draw(&mut a, 100, 24);
    }
    mouse(&mut a, M::Up(B::Left), 90, y);
    mouse(&mut a, M::Drag(B::Left), 0, y);
    assert_eq!(a.params["b"], 10.);
    assert_eq!(a.params["a"], 1.);
    assert_eq!(a.viewport, view);
    assert!(a.undo());
    assert_eq!(a.params["b"], 2.);
    assert!(a.redo());
    assert_eq!(a.params["b"], 10.);
}

#[test]
fn long_animation_preserves_history_and_cannot_change_targets() {
    let mut a = app("a*x+b");
    keys(&mut a, "a");
    for _ in 0..105 {
        a.advance_animation();
    }
    keys(&mut a, ".");
    assert!(a.animation.is_none());
    a.advance_animation();
    assert_eq!(a.params["b"], 1.);
    assert!(a.undo());
    assert_eq!(a.params["a"], 1.);
    assert!(a.undo());
    assert!(a.curves.is_empty());
}

#[test]
fn wheel_does_not_leave_a_hidden_delete_target() {
    let mut a = App::empty();
    for i in 0..16 {
        a.add_expression(&format!("x+{i}")).unwrap();
    }
    let first = draw(&mut a, 80, 12);
    assert!(row(&first, 2, 0, 20).contains("0"));
    mouse(&mut a, M::ScrollDown, 4, 6);
    let after = draw(&mut a, 80, 12);
    assert_ne!(row(&first, 2, 0, 20), row(&after, 2, 0, 20));
    keys(&mut a, "d");
    assert_eq!(a.curves.len(), 16);
    assert_eq!(row(&draw(&mut a, 80, 12), 2, 0, 20), row(&first, 2, 0, 20));
}

#[test]
fn table_exposes_later_columns_and_scrolls_independently() {
    let mut a = app("x;x+1;x+2;sin(x)");
    let view = a.viewport.clone();
    keys(&mut a, "t\t\t\t\t");
    let first = draw(&mut a, 60, 18);
    assert!(row(&first, 3, 20, 60).contains("sin(x)"));
    mouse(&mut a, M::ScrollDown, 50, 6);
    assert!(draw(&mut a, 60, 18) != first);
    assert_eq!(a.viewport, view);
    mouse(&mut a, M::ScrollUp, 50, 6);
    assert!(draw(&mut a, 60, 18) == first);
    key(&mut a, K::Esc);
    assert!(!a.table_visible);
}

#[test]
fn precise_readout_and_bounded_command() {
    let mut a = app("a=0 [0,1,0.0001];a*x");
    keys(&mut a, "]");
    assert!(row(&draw(&mut a, 100, 24), 23, 0, 100).contains("0.0001"));
    keys(&mut a, ":set a 12\n");
    assert_eq!(a.params["a"], 0.0001);
}

#[test]
fn library_click_loads_the_displayed_result() {
    let mut a = App::default();
    keys(&mut a, "lsliders");
    let b = draw(&mut a, 80, 24);
    let y = (0..24)
        .find(|&r| row(&b, r, 0, 80).contains("a*sin(b*x)"))
        .unwrap();
    click(&mut a, 26, y);
    assert!(!a.library_visible && a.input_mode);
    assert_eq!(a.input_buffer, "a*sin(b*x)");
    assert_eq!(a.curves.len(), 1);
}

#[test]
fn release_does_not_repeat_delete() {
    use ratatui::crossterm::event::KeyEventKind;
    let mut a = app("x;x^2");
    keys(&mut a, "d");
    a.handle_key(KeyEvent::new_with_kind(
        K::Char('d'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));
    assert_eq!(a.curves.len(), 1);
}

#[test]
fn keyboard_reveals_parameters_beyond_the_bottom() {
    let mut a = app("a*x+b+c+d+f+g+h+j+k");
    keys(&mut a, ",");
    assert_eq!(a.active_param().unwrap().0, "k");
    let (x, y) = thumb(&mut a, ">k=", 60, 12);
    click(&mut a, x, y);
    assert_eq!(a.active_param(), Some(("k", 1.0)));
}

#[test]
fn resize_or_opening_help_cancels_a_drag() {
    for resize in [false, true] {
        let mut a = app("a*x");
        let (x, y) = thumb(&mut a, "a=", 80, 24);
        mouse(&mut a, M::Down(B::Left), x, y);
        if resize {
            draw(&mut a, 100, 30);
        } else {
            keys(&mut a, "h");
        }
        mouse(&mut a, M::Drag(B::Left), 60, 7);
        assert_eq!(a.params["a"], 1.0);
        assert_eq!(a.viewport.x_span(), 20.);
    }
}
