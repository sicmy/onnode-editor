//! What the second review of these found.
use crate::{review_1_tests::*, split_tests::*, tests::*, *};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use std::rc::Rc;

fn lens(range: std::ops::Range<usize>) -> Lens {
    Lens {
        range,
        title: "title".into(),
        id: "1".into(),
    }
}

fn show(editor: &Entity<CodeEditor>, lenses: Vec<Lens>, cx: &mut VisualTestContext) {
    let host = Rc::new(Host {
        lenses,
        ..Host::default()
    });
    editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
    rest(cx);
}

#[gpui::test]
fn a_lens_is_there_after_scrolling_to_the_side(cx: &mut TestAppContext) {
    let far = " ".repeat(400);
    let code = format!("{far}let a;\nlet b;");
    let (editor, _, cx) = open(&code, false, cx);
    show(&editor, vec![lens(400..406)], cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let area = state.read_with(cx, |state, _| state.input_bounds());
    let at = state.read_with(cx, |state, _| state.range_to_bounds(&(400..400)).unwrap());
    let to = at.origin.x - area.center().x;
    assert!(to > area.size.width, "{to:?}");
    state.update(cx, |state, cx| {
        state.set_scroll_offset(point(-to, px(0.)), cx)
    });
    cx.run_until_parked();
    let place = editor.read_with(cx, |editor, _| editor.lens_places(false).borrow()[0].0);
    assert!(
        place.size.width > px(10.) && area.contains(&place.center()),
        "{place:?}"
    );
}

/// The place before a letter that came to nothing is of no use to the same text later.
#[gpui::test]
fn a_cancelled_letter_brings_no_breakpoint_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("aaa\nbbb\nccc\n", false, cx);
    set(&editor, &[0, 1], cx);
    compose(&editor, cx, "하");
    compose(&editor, cx, "");
    editor.update_in(cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down ctrl-shift-k");
    assert_eq!(lines(&editor, cx), [0]);
    let at_once = with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let back = [change(4..4, "bbb\n")];
        editor.edit(&key, version, &back, window, cx).unwrap();
        let at_once = editor.breakpoints(cx);
        editor.end_running(cx);
        at_once
    });
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "aaa\nbbb\nccc\n");
    assert_eq!((at_once.len(), lines(&editor, cx)), (1, vec![0]));
}

/// The text, the carets, the key, the line of the breakpoint, and both after that.
type Move = (
    &'static str,
    &'static [usize],
    &'static str,
    usize,
    &'static str,
    usize,
);

#[gpui::test]
fn every_line_takes_its_breakpoint_along(cx: &mut TestAppContext) {
    let cases: &[Move] = &[
        // Two equal lines are passed.
        ("a\nX\nb\nX\n", &[0, 4], "alt-down", 1, "X\na\nX\nb\n", 0),
        ("a\nX\nb\nX\n", &[0, 4], "alt-down", 3, "X\na\nX\nb\n", 2),
        ("X\na\nX\nb\n", &[2, 6], "alt-up", 0, "a\nX\nb\nX\n", 1),
        ("X\na\nX\nb\n", &[2, 6], "alt-up", 2, "a\nX\nb\nX\n", 3),
        // A blank line is passed.
        ("aaa\n\nbbb\n", &[5], "alt-up", 1, "aaa\nbbb\n\n", 2),
        ("aaa\n\nbbb\n", &[5], "alt-up", 2, "aaa\nbbb\n\n", 1),
        ("aaa\n\nbbb\n", &[0], "alt-down", 1, "\naaa\nbbb\n", 0),
        ("aaa\n\nbbb\n", &[0], "alt-down", 0, "\naaa\nbbb\n", 1),
        // A blank line is moved.
        ("a\n\nb", &[2], "alt-down", 1, "a\nb\n", 2),
        ("a\n\nb", &[2], "alt-down", 2, "a\nb\n", 1),
        ("a\n\nb", &[2], "alt-up", 1, "\na\nb", 0),
        ("a\n\nb", &[2], "alt-up", 0, "\na\nb", 1),
    ];
    for (code, carets, key, from, moved, to) in cases {
        let (editor, _, cx) = open(code, false, cx);
        let state = editor.read_with(cx, |editor, _| editor.state.clone());
        let places = carets.iter().map(|at| (*at..*at, false)).collect();
        state.update(cx, |state, cx| state.set_selections(places, cx));
        cx.run_until_parked();
        set(&editor, &[*from], cx);
        cx.simulate_keystrokes(key);
        assert_eq!(text(&editor, cx), *moved);
        assert_eq!(lines(&editor, cx), [*to], "{code:?} {key} {from}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), *code);
        assert_eq!(lines(&editor, cx), [*from], "undone: {code:?} {key} {from}");
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(lines(&editor, cx), [*to], "redone: {code:?} {key} {from}");
    }
}

#[gpui::test]
fn what_is_set_under_a_letter_is_there_for_everybody_else(cx: &mut TestAppContext) {
    let (_split, editor, _, cx) = panes_as(Language::TypeScript, "한\nbbb\nccc\n", cx);
    set(&editor, &[], cx);
    editor.update(cx, |editor, cx| editor.select(0..6, cx).unwrap());
    compose(&editor, cx, "한");
    set(&editor, &[1], cx);
    run_at(&editor, 1, cx);
    assert_eq!(lines(&editor, cx), [1]);
    assert_eq!(running(&editor, cx), Some(1));
    let rows = editor.read_with(cx, |editor, cx| editor.break_rows_shown(true, cx));
    assert_eq!(rows, [1]);
}

#[gpui::test]
fn a_line_deep_in_a_large_fold_is_scrolled_to(cx: &mut TestAppContext) {
    let body = "  a();\n".repeat(195);
    let code = format!(
        "let a;\nfunction b() {{\n{body}}}\n{}",
        "c();\n".repeat(100)
    );
    let (editor, _, cx) = open(&code, false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    assert!(state.update(cx, |state, cx| state.set_folded(1, true, cx)));
    cx.run_until_parked();
    run_at(&editor, 150, cx);
    let shown = state.read_with(cx, |state, _| state.visible_row_range().unwrap());
    assert!(shown.start < 150 && 150 < shown.end, "{shown:?}");
}

#[gpui::test]
fn lenses_in_a_fold_do_not_move_what_is_seen(cx: &mut TestAppContext) {
    let body = "  a();\n".repeat(50);
    let code = format!("function b() {{\n{body}}}\n{}", "c();\n".repeat(200));
    let (editor, _, cx) = open(&code, false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    assert!(state.update(cx, |state, cx| state.set_folded(0, true, cx)));
    cx.run_until_parked();
    state.update(cx, |state, cx| {
        state.set_scroll_offset(point(px(0.), px(-800.)), cx)
    });
    cx.run_until_parked();
    let before = state.read_with(cx, |state, _| state.visible_row_range().unwrap());
    let hidden = (0..20).map(|line| lens(15 + line * 7..18 + line * 7));
    show(&editor, hidden.collect(), cx);
    let after = state.read_with(cx, |state, _| state.visible_row_range().unwrap());
    assert_eq!(before, after);
}

#[gpui::test]
fn a_line_with_code_left_keeps_its_breakpoint(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo();\nbar();\n", false, cx);
    set(&editor, &[0], cx);
    for edit in [change(0..0, "baz(); "), change(7..14, "")] {
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &[edit], window, cx).unwrap();
        });
        cx.run_until_parked();
    }
    assert_eq!(text(&editor, cx), "baz(); bar();\n");
    assert_eq!(lines(&editor, cx), [0]);
}

#[gpui::test]
fn the_saved_text_is_the_one_of_the_snapshot(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a", false, cx);
    cx.simulate_input("b");
    editor.update(cx, |editor, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        editor.mark_saved(&snapshot, cx).unwrap();
        // Else every edit of the same length compares all of a large text.
        assert!(ropey::extra::esoterica::ropes_are_instances(
            &editor.saved,
            &editor.settled
        ));
    });
}
