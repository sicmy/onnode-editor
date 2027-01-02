//! Lines that are folded away, and what shows them again.

use crate::{CodeEditor, testing::*};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use gpui_component::input::RopeExt as _;

/// The icon beside the line numbers folds without the editor.
#[gpui::test]
fn no_caret_stays_in_a_line_that_is_folded_away(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    let fold = |cx: &mut VisualTestContext, line| {
        with(&editor, cx, |editor, _, cx| {
            editor
                .state
                .update(cx, |state, cx| assert!(state.set_folded(line, true, cx)))
        })
    };
    with(&editor, cx, |editor, _, cx| editor.select(30..30, cx)).unwrap();
    fold(cx, 0);
    assert_eq!(seen(&editor, cx).2, 14..14);
    cx.simulate_input("x");
    assert!(
        seen(&editor, cx)
            .0
            .starts_with("function a() {x\n  if (b) {")
    );
    cx.simulate_keystrokes("ctrl-z");
    // A match that was folded away again is shown when the search closes.
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("조회");
    fold(cx, 0);
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(&editor, cx).2, 30..32);
    assert!(folded(&editor, cx).is_empty());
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

fn check_anchor_invariant(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, label: &str) {
    editor.read_with(cx, |editor, cx| {
        let text = editor.state.read(cx).text().clone();
        for one in editor.lines_shown(false, cx).iter() {
            assert!(
                one.at <= text.len() && text.is_char_boundary(one.at),
                "{label}: invalid anchor.at={} (len={}) in {text:?}",
                one.at,
                text.len()
            );
            assert_eq!(
                text.offset_to_point(one.at).row,
                one.row,
                "{label}: anchor.row={} != offset_to_point({}).row={} in {text:?}",
                one.row,
                one.at,
                text.offset_to_point(one.at).row
            );
        }
    });
}

#[gpui::test]
fn stress_move_lines_folds_carets_blanks_no_trailing_lf(cx: &mut TestAppContext) {
    let code = "let a;\nfunction f() {\n  let x = 1;\n  let y = 2;\n}\nlet z;";
    type Fold = (
        &'static str,
        usize,
        &'static str,
        &'static [usize],
        &'static [usize],
    );
    let fold_cases: &[Fold] = &[
        (
            "line_down_past_fold",
            0,
            "alt-down",
            &[0, 1, 2, 3, 4, 5],
            &[4, 0, 1, 2, 3, 5],
        ),
        (
            "fold_down_past_last",
            7,
            "alt-down",
            &[0, 1, 2, 3, 4, 5],
            &[0, 2, 3, 4, 5, 1],
        ),
        (
            "fold_up_past_first",
            7,
            "alt-up",
            &[0, 1, 2, 3, 4, 5],
            &[4, 0, 1, 2, 3, 5],
        ),
        (
            "last_up_past_fold",
            code.len(),
            "alt-up",
            &[0, 1, 2, 3, 4, 5],
            &[0, 2, 3, 4, 5, 1],
        ),
    ];

    for (name, caret, key, froms, tos) in fold_cases {
        for (&from, &to) in froms.iter().zip(tos.iter()) {
            let (editor, _, cx) = open(code, false, cx);
            let state = editor.read_with(cx, |editor, _| editor.state.clone());
            assert!(
                state.update(cx, |state, cx| state.set_folded(1, true, cx)),
                "{name}"
            );
            state.update(cx, |state, cx| {
                state.set_selections(vec![(*caret..*caret, false)], cx)
            });
            cx.run_until_parked();
            set(&editor, &[from], cx);

            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            check_anchor_invariant(&editor, cx, name);
            assert_eq!(lines(&editor, cx), vec![to], "{name} move {from}->{to}");

            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            check_anchor_invariant(&editor, cx, name);
            assert_eq!(text(&editor, cx), code, "{name} undo text");
            assert_eq!(lines(&editor, cx), vec![from], "{name} undo {from}");

            cx.simulate_keystrokes("ctrl-y");
            cx.run_until_parked();
            check_anchor_invariant(&editor, cx, name);
            assert_eq!(lines(&editor, cx), vec![to], "{name} redo {to}");
        }
    }

    type Case = (
        &'static str,
        &'static [usize],
        &'static str,
        &'static [(usize, usize)],
        &'static str,
    );
    let cases: &[Case] = &[
        ("a\n", &[0], "alt-down", &[(0, 1), (1, 0)], "\na"),
        ("a\n", &[2], "alt-up", &[(0, 1), (1, 0)], "\na"),
        ("\na", &[0], "alt-down", &[(0, 1), (1, 0)], "a\n"),
        ("\na", &[1], "alt-up", &[(0, 1), (1, 0)], "a\n"),
        (
            "\na\n\nb",
            &[0, 3],
            "alt-down",
            &[(0, 1), (1, 0), (2, 3), (3, 2)],
            "a\n\nb\n",
        ),
        (
            "a\n\nb\n",
            &[2, 5],
            "alt-up",
            &[(0, 1), (1, 0), (2, 3), (3, 2)],
            "\na\n\nb",
        ),
        (
            "a\n\n\nb",
            &[0, 3],
            "alt-down",
            &[(0, 1), (1, 0), (2, 3), (3, 2)],
            "\na\nb\n",
        ),
        (
            "a\n\n\nb",
            &[2, 4],
            "alt-up",
            &[(0, 1), (1, 0), (2, 3), (3, 2)],
            "\na\nb\n",
        ),
        (
            "  한\n    😀\n  가\n    나",
            &[0, 15],
            "alt-down",
            &[(0, 1), (1, 0), (2, 3), (3, 2)],
            "    😀\n  한\n    나\n  가",
        ),
        (
            "  한\n    😀\n  가\n    나",
            &[6, 21],
            "alt-up",
            &[(0, 1), (1, 0), (2, 3), (3, 2)],
            "    😀\n  한\n    나\n  가",
        ),
        (
            "a\nX\nb\nX\nc\nX",
            &[0, 4, 8],
            "alt-down",
            &[(0, 1), (1, 0), (2, 3), (3, 2), (4, 5), (5, 4)],
            "X\na\nX\nb\nX\nc",
        ),
        (
            "X\na\nX\nb\nX\nc",
            &[2, 6, 10],
            "alt-up",
            &[(0, 1), (1, 0), (2, 3), (3, 2), (4, 5), (5, 4)],
            "a\nX\nb\nX\nc\nX",
        ),
        (
            "a\nb\n\nc",
            &[0],
            "alt-down",
            &[(0, 1), (1, 0), (2, 2), (3, 3)],
            "b\na\n\nc",
        ),
    ];
    for (code, carets, key, pairs, moved) in cases {
        for &(from, to) in *pairs {
            let (editor, _, cx) = open(code, false, cx);
            let state = editor.read_with(cx, |editor, _| editor.state.clone());
            let places = carets.iter().map(|at| (*at..*at, false)).collect();
            state.update(cx, |state, cx| state.set_selections(places, cx));
            cx.run_until_parked();
            set(&editor, &[from], cx);
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            assert_eq!(text(&editor, cx), *moved, "{code:?} {key}");
            check_anchor_invariant(&editor, cx, code);
            assert_eq!(lines(&editor, cx), vec![to], "{code:?} {key} {from}->{to}");
            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            assert_eq!(text(&editor, cx), *code, "undo text {code:?} {key}");
            check_anchor_invariant(&editor, cx, code);
            assert_eq!(lines(&editor, cx), vec![from], "undo {code:?} {key} {from}");
            cx.simulate_keystrokes("ctrl-y");
            cx.run_until_parked();
            check_anchor_invariant(&editor, cx, code);
            assert_eq!(lines(&editor, cx), vec![to], "redo {code:?} {key} {to}");
        }
    }
}

#[gpui::test]
fn stress_move_multiline_selection_and_two_folds(cx: &mut TestAppContext) {
    let code = "a\nb\n\nc";
    for (from, to) in [(0, 1), (1, 2), (2, 0), (3, 3)] {
        let (editor, _, cx) = open(code, false, cx);
        let state = editor.read_with(cx, |editor, _| editor.state.clone());
        state.update(cx, |state, cx| {
            state.set_selections(vec![(0..3, false)], cx)
        });
        cx.run_until_parked();
        set(&editor, &[from], cx);
        cx.simulate_keystrokes("alt-down");
        cx.run_until_parked();
        assert_eq!(text(&editor, cx), "\na\nb\nc");
        assert_eq!(lines(&editor, cx), vec![to], "sel down {from}->{to}");
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        assert_eq!(lines(&editor, cx), vec![from], "sel down undo {from}");
        cx.simulate_keystrokes("ctrl-y");
        cx.run_until_parked();
        assert_eq!(lines(&editor, cx), vec![to], "sel down redo {to}");
    }

    let two_folds = "function a() {\n  x();\n}\nfunction b() {\n  y();\n}";
    for (key, caret) in [("alt-down", 0usize), ("alt-up", two_folds.len())] {
        for (from, to) in [(0, 3), (1, 4), (2, 5), (3, 0), (4, 1), (5, 2)] {
            let (editor, _, cx) = open(two_folds, false, cx);
            let state = editor.read_with(cx, |editor, _| editor.state.clone());
            assert!(state.update(cx, |state, cx| state.set_folded(0, true, cx)));
            assert!(state.update(cx, |state, cx| state.set_folded(3, true, cx)));
            state.update(cx, |state, cx| {
                state.set_selections(vec![(caret..caret, false)], cx)
            });
            cx.run_until_parked();
            set(&editor, &[from], cx);
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            check_anchor_invariant(&editor, cx, key);
            assert_eq!(lines(&editor, cx), vec![to], "two folds {key} {from}->{to}");
            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            assert_eq!(
                lines(&editor, cx),
                vec![from],
                "two folds undo {key} {from}"
            );
            cx.simulate_keystrokes("ctrl-y");
            cx.run_until_parked();
            assert_eq!(lines(&editor, cx), vec![to], "two folds redo {key} {to}");
        }
    }
}
