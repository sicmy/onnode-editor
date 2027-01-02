//! Whole lines through the clipboard.

#![allow(clippy::single_range_in_vec_init)]

use crate::{testing::*, *};
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};

fn places(
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
    places: &[std::ops::Range<usize>],
) {
    let places = places.iter().map(|range| (range.clone(), false)).collect();
    with(editor, cx, |editor, _, cx| {
        editor
            .state
            .update(cx, |state, cx| state.set_selections(places, cx));
        editor.sync(cx);
    });
}

fn carets(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<usize> {
    with(editor, cx, |editor, _, cx| {
        let places = editor.state.read(cx).selections().into_iter();
        let mut places: Vec<_> = places.map(|(range, _)| range.end).collect();
        places.sort();
        places
    })
}

fn held(cx: &mut VisualTestContext) -> String {
    cx.read_from_clipboard().unwrap().text().unwrap()
}

#[gpui::test]
fn without_a_selection_the_line_is_copied_and_put_above(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("  한글;\nab\n끝", false, cx);
    places(&editor, cx, &[5..5]);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(held(cx), "  한글;\n");
    assert_eq!(seen(&editor, cx).1, 0);
    // In the middle of another line, which stays whole.
    let b = "  한글;\na".len();
    places(&editor, cx, &[b..b]);
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "  한글;\n  한글;\nab\n끝");
    assert_eq!(carets(&editor, cx), [b + "  한글;\n".len()]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "  한글;\nab\n끝");
    assert_eq!(carets(&editor, cx), [b]);
    // Over a selection it is a text like any other.
    places(&editor, cx, &[b - 1..b]);
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "  한글;\n  한글;\nb\n끝");
}

#[gpui::test]
fn without_a_selection_the_line_is_cut_as_one_step(cx: &mut TestAppContext) {
    for (at, left, caret, text) in [
        (1, "b\nc", 0, "aa\n"),
        (3, "aa\nc", 3, "b\n"),
        // The last one has no end of its own.
        (6, "aa\nb", 4, "c\n"),
    ] {
        let (editor, _, cx) = open("aa\nb\nc", false, cx);
        places(&editor, cx, &[at..at]);
        cx.simulate_keystrokes("ctrl-x");
        assert_eq!(held(cx), text);
        assert_eq!(seen(&editor, cx), (left.into(), 1, caret..caret));
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx), ("aa\nb\nc".into(), 2, at..at));
    }
}

#[gpui::test]
fn several_carets_take_each_line_once(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("aa\nb\nc\nd", false, cx);
    places(&editor, cx, &[0..0, 1..1, 3..3, 7..7]);
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(held(cx), "aa\nb\nd\n");
    assert_eq!(seen(&editor, cx).0, "c");
    let (editor, _, cx) = open("x\ny\nz", false, cx);
    places(&editor, cx, &[1..1, 2..2, 5..5]);
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "aa\nx\nb\ny\nd\nz");
    places(&editor, cx, &[0..0, 1..1]);
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "aa\nb\nd\naa\nx\nb\ny\nd\nz");
}

#[gpui::test]
fn lines_of_another_program_are_pasted_at_the_caret(cx: &mut TestAppContext) {
    for text in ["1\n", "1\r\n"] {
        let (editor, _, cx) = open("ab", false, cx);
        places(&editor, cx, &[1..1]);
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(seen(&editor, cx), ("a1\nb".into(), 1, 3..3));
    }
}

#[gpui::test]
fn a_text_only_to_be_read_gives_its_lines_and_takes_none(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", true, cx);
    for keys in ["ctrl-c", "ctrl-x"] {
        cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
        cx.simulate_keystrokes(keys);
        assert_eq!(held(cx), "a\n");
    }
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "a\nb");
}

#[gpui::test]
fn a_line_stays_when_the_clipboard_does_not_take_it(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    with(&editor, cx, |editor, window, cx| {
        editor.cut_to(|_, _| false, window, cx)
    });
    assert_eq!(seen(&editor, cx), ("a\nb".into(), 0, 0..0));
}

#[gpui::test]
fn the_letter_being_composed_is_in_the_line(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    compose(&editor, cx, "한");
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(held(cx), "한a\n");
    assert_eq!(seen(&editor, cx).0, "한a\nb");
    // The fields of the search copy for themselves.
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("찾");
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(held(cx), "찾");
}

#[gpui::test]
fn lines_pasted_over_a_composed_letter_are_a_step_of_their_own(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    cx.simulate_keystrokes("ctrl-c");
    compose(&editor, cx, "한");
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "a\n한a\nb");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "한a\nb");
}

#[gpui::test]
fn a_caret_beside_a_selection_adds_no_line_to_what_is_cut(cx: &mut TestAppContext) {
    for keys in ["ctrl-c", "ctrl-x"] {
        let (editor, _, cx) = open("ab cd", false, cx);
        places(&editor, cx, &[0..2, 4..4]);
        cx.simulate_keystrokes(keys);
        assert_eq!(held(cx), "ab", "{keys}");
    }
}
