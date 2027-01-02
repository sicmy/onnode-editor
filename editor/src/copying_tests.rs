//! Copying, cutting and pasting at one caret and at many.

#![allow(clippy::single_range_in_vec_init)]

use crate::{TextEdit, testing::*, *};
use gpui::{ClipboardItem, TestAppContext, VisualTestContext};

#[gpui::test]
fn the_clipboard_brings_lf(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab", false, cx);
    let clip = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|item| item.text());
    cx.write_to_clipboard(ClipboardItem::new_string("가\r\n나\r다".into()));
    cx.simulate_keystrokes("right ctrl-v");
    assert_eq!(seen(&editor, cx), ("a가\n나\n다b".into(), 1, 6..6));
    cx.simulate_keystrokes("shift-left ctrl-x");
    assert_eq!(
        (seen(&editor, cx).0, clip(cx)),
        ("a가\n나\nb".into(), Some("다".into()))
    );
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "ab");
}

#[gpui::test]
fn several_carets_paste_a_line_each_or_all_lines(cx: &mut TestAppContext) {
    for (clipboard, after) in [
        ("1\r\n2", "a1\nb2"),
        ("1\r\n2\r\n3", "a1\n2\n3\nb1\n2\n3"),
        ("1\r2\r", "a1\nb2"),
    ] {
        let (editor, _, cx) = open("a한\nb😀", false, cx);
        // The caret that was added last is not the first in the text.
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| {
                state.set_selections(vec![(6..10, false), (1..4, false)], cx)
            })
        });
        cx.write_to_clipboard(ClipboardItem::new_string(clipboard.into()));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(seen(&editor, cx).0, after);
        cx.simulate_input("!");
        let part = clipboard.replace("\r\n", "\n");
        let typed = if after == "a1\nb2" {
            "a1!\nb2!".into()
        } else {
            format!("a{part}!\nb{part}!")
        };
        assert_eq!(seen(&editor, cx).0, typed);
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(seen(&editor, cx).0, "a한\nb😀");
        let selections = with(&editor, cx, |editor, _, cx| {
            editor.state.read(cx).selections()
        });
        assert_eq!(selections, [(6..10, false), (1..4, false)]);
    }
}

/// One line that ends goes to every caret, with its end.
#[gpui::test]
fn a_single_ended_line_is_pasted_whole_at_every_caret(cx: &mut TestAppContext) {
    let mut results = vec![];
    for clipboard in ["A\n", "A\r\n", "A\r"] {
        let (editor, _, cx) = open("12", false, cx);
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| {
                state.set_selections(vec![(0..1, false), (1..2, false)], cx)
            })
        });
        cx.write_to_clipboard(ClipboardItem::new_string(clipboard.into()));
        cx.simulate_keystrokes("ctrl-v");
        results.push(seen(&editor, cx).0);
    }
    assert_eq!(results, ["A\nA\n"; 3]);
}

#[gpui::test]
fn a_cut_deletes_only_what_the_clipboard_has_taken(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("한글\n코드", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            state.set_selections(vec![(7..10, false), (0..3, false)], cx)
        })
    });
    let before = seen(&editor, cx);
    with(&editor, cx, |editor, window, cx| {
        editor.cut_to(|_, _| false, window, cx)
    });
    assert_eq!(seen(&editor, cx), before);
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(
        (seen(&editor, cx).0, seen(&editor, cx).1),
        ("글\n드".into(), 1)
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("한\n코".into())
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "한글\n코드");
    // In a read-only document it copies.
    let (editor, _, cx) = open("가나", true, cx);
    cx.simulate_keystrokes("shift-right ctrl-x");
    assert_eq!(seen(&editor, cx).0, "가나");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("가".into())
    );
}

#[gpui::test]
fn a_cut_takes_what_is_copied_and_no_more(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    with(&editor, cx, |editor, window, cx| {
        let version = editor.snapshot(cx).unwrap().version;
        let snippet = TextEdit {
            range: 0..0,
            text: "f(${1:abc}, ${1:secret})$0".into(),
        };
        (editor.insert_snippet(&key(), version, &snippet, window, cx)).unwrap();
        editor.select(2..5, cx).unwrap();
    });
    assert_eq!(seen(&editor, cx).0, "f(abc, secret)");
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(seen(&editor, cx).0, "f(, secret)");
    let held = cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(held, "abc");
    // A line that goes in two parts takes its breakpoint along.
    let (editor, _, cx) = open("a\nb", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_margin(true, cx);
        let first = Breakpoint {
            line: 0,
            state: BreakpointState::Set,
        };
        let version = editor.version();
        (editor.set_breakpoints(&key(), version, &[first], cx)).unwrap();
    });
    assert_eq!(
        with(&editor, cx, |editor, _, cx| editor.breakpoints(cx).len()),
        1
    );
    put(&editor, cx, &[0..1, 1..2]);
    cx.simulate_keystrokes("ctrl-x");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "b");
    assert_eq!(
        with(&editor, cx, |editor, _, cx| editor.breakpoints(cx).len()),
        0
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "a\nb");
}

#[gpui::test]
fn a_cut_of_fields_that_touch_leaves_the_snippet(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    snippet(&editor, cx, "f(${1:a}${1:b}, ${2:next})$0");
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(seen(&editor, cx).0, "f(, next)");
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).2, 4..8);
}
