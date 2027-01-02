//! The places beside the lines, edit by edit: cases that once went wrong.

use crate::{testing::*, *};
use gpui::TestAppContext;
use gpui_component::input::RopeExt as _;

#[gpui::test]
fn insertions_at_one_place_keep_their_order(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab\ncd\n", false, cx);
    let set = editor.read_with(cx, |editor, _| ChangeSet {
        documents: vec![DocumentChanges {
            key: editor.key().clone(),
            version: editor.version(),
            edits: vec![
                change(3..3, "one\n"),
                change(3..3, "two\n"),
                change(0..3, "ab;\n"),
                change(3..5, "CDE"),
            ],
        }],
    });
    cx.update(|window, cx| apply_changes(&set, std::slice::from_ref(&editor), window, cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "ab;\none\ntwo\nCDE\n");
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
