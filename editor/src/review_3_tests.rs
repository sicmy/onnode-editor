//! What the third review of these found, with the tests it was found with.
use crate::{review_1_tests::*, tests::*, *};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use gpui_component::input::RopeExt as _;
use std::{rc::Rc, time::Instant};

fn lens(range: std::ops::Range<usize>) -> Lens {
    Lens {
        range,
        title: "title".into(),
        id: "1".into(),
    }
}

fn show_lenses(editor: &Entity<CodeEditor>, lenses: Vec<Lens>, cx: &mut VisualTestContext) {
    let host = Rc::new(Host {
        lenses,
        ..Host::default()
    });
    editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
    rest(cx);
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
fn passed_false_positive_blank_line_moved_down(cx: &mut TestAppContext) {
    // Two unchanged lines ("let b1;", "let b2;") between the blank lines so Myers diffs the blank line.
    let before = "let a;\n\nlet b1;\nlet b2;\n  let c;\nlet d = 1;\n";
    let after = "let a;\nlet b1;\nlet b2;\n\n  let c;\nlet d = 2;\n";
    let whole = vec![change(0..before.len(), after)];
    let two_edits = vec![change(7..8, ""), change(24..24, "\n")];

    for (kind, src, dst, edits) in [
        ("whole_by_lines", before, after, whole),
        (
            "two_edits",
            "let a;\n\nlet b1;\nlet b2;\n  let c;\n",
            "let a;\nlet b1;\nlet b2;\n\n  let c;\n",
            two_edits,
        ),
    ] {
        let (editor, _, cx) = open(src, false, cx);
        set(&editor, &[1, 4], cx);
        run_at(&editor, 4, cx);
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edits, window, cx).unwrap();
        });
        cx.run_until_parked();
        assert_eq!(text(&editor, cx), dst, "{kind}");

        let bp_lines = lines(&editor, cx);
        let run_line = running(&editor, cx);
        let anchor_row_mismatch = editor.read_with(cx, |editor, cx| {
            let text = editor.state.read(cx).text().clone();
            editor
                .lines_shown(false, cx)
                .iter()
                .any(|one| text.offset_to_point(one.at).row != one.row)
        });
        assert_eq!(bp_lines, vec![4], "{kind}: bp_lines");
        assert_eq!(run_line, Some(4), "{kind}: run_line");
        assert!(!anchor_row_mismatch, "{kind}");
    }
}

#[gpui::test]
fn passed_false_positive_blank_line_moved_up(cx: &mut TestAppContext) {
    let before = "let a;\nlet b;\n\n  let c;\nlet d = 1;\n";
    let after = "let a;\n\nlet b;\n  let c;\nlet d = 2;\n";
    let whole = vec![change(0..before.len(), after)];
    let two_edits = vec![change(7..7, "\n"), change(14..15, "")];

    for (kind, src, dst, edits) in [
        ("whole_by_lines", before, after, whole),
        (
            "two_edits",
            "let a;\nlet b;\n\n  let c;\n",
            "let a;\n\nlet b;\n  let c;\n",
            two_edits,
        ),
    ] {
        let (editor, _, cx) = open(src, false, cx);
        set(&editor, &[3], cx);
        run_at(&editor, 3, cx);
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edits, window, cx).unwrap();
        });
        cx.run_until_parked();
        assert_eq!(text(&editor, cx), dst, "{kind}");
        assert_eq!(lines(&editor, cx), vec![3], "{kind}: bp_lines");
        assert_eq!(running(&editor, cx), Some(3), "{kind}: run_line");
    }
}

#[gpui::test]
fn passed_false_positive_utf8_midchar(cx: &mut TestAppContext) {
    let before = "let a;\n한;\n\n   let c;\nlet d = 1;\n";
    let after = "let a;\n\n한;\n   let c;\nlet d = 2;\n";
    let (editor, _, cx) = open(before, false, cx);
    set(&editor, &[3], cx);
    with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let len = before.encode_utf16().count();
        editor
            .edit(&key, version, &[change(0..len, after)], window, cx)
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), after);
    let (row, at, is_boundary) = editor.read_with(cx, |editor, cx| {
        let t = editor.state.read(cx).text();
        let a = editor.lines_shown(false, cx)[0];
        (a.row, a.at, t.is_char_boundary(a.at))
    });
    assert_eq!(row, 3);
    assert!(is_boundary, "{at}");
}

#[gpui::test]
fn passed_midline_rewrap_panics_on_move_line(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a = 1;\nlet b = 2;", false, cx);
    set(&editor, &[0], cx);
    with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        // Split line 0 mid-line and join its tail with line 1.
        editor
            .edit(
                &key,
                version,
                &[change(5..5, "\n"), change(10..11, "")],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "let a\n = 1;let b = 2;");
    editor.update(cx, |editor, cx| editor.select(0..0, cx).unwrap());
    cx.simulate_keystrokes("alt-down");
    cx.run_until_parked();
}

#[gpui::test]
fn passed_midline_out_of_bounds_anchor(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("        a\nb", false, cx);
    set(&editor, &[0], cx);
    with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(8..10, ""), change(11..11, "\na")],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "        b\na");
    // All of its letters are gone, and the line break.
    assert_eq!(lines(&editor, cx), Vec::<usize>::new());
}

#[gpui::test]
fn lines_before_leaks_on_commit_when_empty(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("한\nbbb\nccc\n", false, cx);
    set(&editor, &[], cx);
    editor.update(cx, |editor, cx| editor.select(0..6, cx).unwrap());
    compose(&editor, cx, "한");
    set(&editor, &[1], cx);
    run_at(&editor, 1, cx);
    assert_eq!(lines(&editor, cx), vec![1]);
    assert_eq!(running(&editor, cx), Some(1));

    // User finishes composing "한" normally; line 1 ("bbb") is deleted.
    finish(&editor, cx, "한");
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "한ccc\n");
    // The two lines are one now.
    assert_eq!(lines(&editor, cx), [0]);
    assert_eq!(running(&editor, cx), Some(0));

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "한\nbbb\nccc\n");

    assert_eq!(lines(&editor, cx), [0]);
    assert_eq!(running(&editor, cx), Some(0));
    let painted_rows = editor.read_with(cx, |editor, cx| editor.break_rows_shown(false, cx));
    assert_eq!(painted_rows, [0]);
}

#[gpui::test]
fn lines_in_disagrees_with_by_lines_and_put_lines_bakes_it(cx: &mut TestAppContext) {
    let mut code = String::new();
    let mut made = String::new();
    for i in 0..250 {
        code.push_str(&format!("let variable_name_{i:03} = {i};\n"));
        if i == 10 {
            made.push('\n');
        }
        made.push_str(&format!("    let variable_name_{i:03} = {i};\n"));
    }
    assert!(code.len() > 4000);

    let (editor, _, cx) = open(&code, false, cx);
    set(&editor, &[100, 200], cx);
    run_at(&editor, 100, cx);

    let (at_once, after_end_running) = with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(&key, version, &[change(0..code.len(), &made)], window, cx)
            .unwrap();
        let at_once: Vec<_> = editor.breakpoints(cx).into_iter().map(|b| b.line).collect();
        editor.end_running(cx);
        let after: Vec<_> = editor.breakpoints(cx).into_iter().map(|b| b.line).collect();
        (at_once, after)
    });
    cx.run_until_parked();
    let final_lines = lines(&editor, cx);
    assert_eq!(at_once, vec![101, 201]);
    assert_eq!(after_end_running, vec![101, 201]);
    assert_eq!(final_lines, vec![101, 201]);
}

#[gpui::test]
fn by_lines_migrates_breakpoint_of_deleted_line_before_suffix(cx: &mut TestAppContext) {
    let code = "function a() {\n  foo();\n  stop();\n}\n";
    let made = "function a() {\n    foo();\n}\n";

    let (editor_each, _, cx) = open(code, false, cx);
    set(&editor_each, &[2], cx);
    run_at(&editor_each, 2, cx);
    with(&editor_each, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(15..15, "  "), change(24..34, "")],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor_each, cx), made);
    assert_eq!(lines(&editor_each, cx), Vec::<usize>::new());
    assert_eq!(running(&editor_each, cx), None);

    let (editor_all, _, cx) = open(code, false, cx);
    set(&editor_all, &[2], cx);
    run_at(&editor_all, 2, cx);
    with(&editor_all, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(&key, version, &[change(0..code.len(), made)], window, cx)
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor_all, cx), made);
    assert_eq!(lines(&editor_all, cx), Vec::<usize>::new());
    assert_eq!(running(&editor_all, cx), None);
}

#[gpui::test]
fn by_lines_large_text_ui_thread_cost(cx: &mut TestAppContext) {
    let old_diff: String = (0..20_000).map(|i| format!("let a_{i} = {i};\n")).collect();
    let new_diff: String = (0..20_000).map(|i| format!("let b_{i} = {i};\n")).collect();

    let (e_base, _, cx) = open(&old_diff, false, cx);
    let t0 = Instant::now();
    with(&e_base, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_diff.len(), &new_diff)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let diff_0bp = t0.elapsed().as_millis();

    let (e_bp, _, cx) = open(&old_diff, false, cx);
    set(&e_bp, &[10], cx);
    let t1 = Instant::now();
    with(&e_bp, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_diff.len(), &new_diff)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let diff_1bp = t1.elapsed().as_millis();

    let old_ind: String = (0..20_000).map(|i| format!("let x_{i} = {i};\n")).collect();
    let new_ind: String = (0..20_000)
        .map(|i| format!("  let x_{i} = {i};\n"))
        .collect();

    let (e_ind0, _, cx) = open(&old_ind, false, cx);
    let t2 = Instant::now();
    with(&e_ind0, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_ind.len(), &new_ind)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let ind_0bp = t2.elapsed().as_millis();

    let (e_ind1, _, cx) = open(&old_ind, false, cx);
    set(&e_ind1, &[10], cx);
    let t3 = Instant::now();
    with(&e_ind1, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_ind.len(), &new_ind)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let ind_1bp = t3.elapsed().as_millis();

    let t4 = Instant::now();
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undo_1bp = t4.elapsed().as_millis();

    println!(
        "by_lines_isolated_20k: diff(0bp={diff_0bp}ms, 1bp={diff_1bp}ms) indent(0bp={ind_0bp}ms, 1bp={ind_1bp}ms, undo_1bp={undo_1bp}ms)"
    );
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

#[gpui::test]
fn verify_a09_search_panel_clipping_geometry(cx: &mut TestAppContext) {
    let code: String = (0..100).map(|i| format!("let line_{i} = {i};\n")).collect();
    let (editor, _, cx) = open(&code, false, cx);
    set(&editor, &[0, 1], cx);
    run_at(&editor, 0, cx);
    show_lenses(&editor, vec![lens(0..10)], cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let before_y = state.read_with(cx, |state, _| state.input_bounds().origin.y);

    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    let with_search = state.read_with(cx, |state, _| state.input_bounds());
    assert!(
        with_search.origin.y > before_y + px(20.),
        "search panel should push input_bounds down: before={before_y:?}, after={:?}",
        with_search.origin.y
    );

    state.update(cx, |state, cx| {
        state.set_scroll_offset(point(px(0.), px(-8.)), cx)
    });
    cx.run_until_parked();
    let lens_place = editor.read_with(cx, |editor, _| editor.lens_places(false).borrow()[0].0);
    assert!(
        lens_place.origin.y >= with_search.origin.y,
        "lens hitbox must not extend above input_bounds into search panel: {lens_place:?} vs {with_search:?}"
    );
}

/// Texts of a few lines that are alike, for there a comparison is hardest.
fn alike(next: &mut impl FnMut(usize) -> usize) -> String {
    let lines = ["한;\n", "a;\n", "  a;\n", "}\n", "\n", "  \n"];
    (0..next(9)).map(|_| lines[next(lines.len())]).collect()
}

fn numbers(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |count| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % count
    }
}

/// Whatever differs, and in whatever order it is put back, the original comes of it. The other pane goes along, and undo leads back.
#[gpui::test]
fn all_changes_put_back_make_the_original(cx: &mut TestAppContext) {
    let mut next = numbers(88172645463325252);
    for _ in 0..40 {
        let (original, modified) = (alike(&mut next), alike(&mut next));
        let (editor, _, cx) = open(&modified, false, cx);
        let shown = editor.clone();
        let diff = cx.update(|window, cx| {
            gpui::AppContext::new(cx, |cx| DiffEditor::new(&original, shown, window, cx))
        });
        rest(cx);
        let mut count = 0;
        loop {
            let all: Vec<_> =
                diff.read_with(cx, |diff, _| diff.changes().map(|one| one.0).collect());
            if all.is_empty() {
                break;
            }
            let id = all[next(all.len())];
            let done = diff.update_in(cx, |diff, window, cx| diff.restore_change(id, window, cx));
            assert!(done.is_ok(), "{original:?} {modified:?}");
            rest(cx);
            count += 1;
            assert!(count < 20, "{original:?} {modified:?}");
        }
        assert_eq!(text(&editor, cx), original, "from {modified:?}");
        for _ in 0..count {
            cx.simulate_keystrokes("ctrl-z");
        }
        assert_eq!(text(&editor, cx), modified);
    }
}

/// A host that gives the whole text anew gets that text, in both panes and with one undo.
#[gpui::test]
fn a_whole_text_anew_is_that_text(cx: &mut TestAppContext) {
    let mut next = numbers(1181783497276652981);
    for _ in 0..40 {
        let (before, after) = (alike(&mut next), alike(&mut next));
        let (split, editor, _, cx) =
            crate::split_tests::panes_as(Language::TypeScript, &before, cx);
        let set = editor.read_with(cx, |editor, _| ChangeSet {
            documents: vec![DocumentChanges {
                key: editor.key().clone(),
                version: editor.version(),
                edits: vec![change(0..before.encode_utf16().count(), &after)],
            }],
        });
        let editors = [editor.clone()];
        cx.update(|window, cx| apply_changes(&set, &editors, window, cx))
            .unwrap();
        cx.run_until_parked();
        let copy = crate::split_tests::copy(&split, cx);
        let shown = copy.read_with(cx, |state, _| state.text().to_string());
        assert_eq!((text(&editor, cx), shown), (after.clone(), after.clone()));
        if before != after {
            cx.simulate_keystrokes("ctrl-z");
        }
        let shown = copy.read_with(cx, |state, _| state.text().to_string());
        assert_eq!((text(&editor, cx), shown), (before.clone(), before));
    }
}
