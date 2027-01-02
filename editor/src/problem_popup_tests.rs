//! When the message of a finding shows, which the library opens for the pointer.

#![allow(clippy::single_range_in_vec_init)]

use crate::{testing::*, *};
use gpui::{Entity, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use std::ops::Range;

type Editor = Entity<CodeEditor>;

/// Nothing ends the last line, and the finding is on its only letter.
const TEXT: &str = "function f() {\n  const a = 1;\n}";

fn opened<'a>(
    text: &str,
    found: Range<usize>,
    cx: &'a mut TestAppContext,
) -> (Editor, &'a mut VisualTestContext) {
    let (editor, _, cx) = open(text, false, cx);
    with(&editor, cx, |editor, _, cx| {
        let found = [Diagnostic::new(found, Severity::Error, "expected")];
        (editor.set_diagnostics(&key(), Version(0), 1, &found, cx)).unwrap();
    });
    cx.run_until_parked();
    (editor, cx)
}

fn shows(editor: &Editor, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).diagnostic_popover().is_some()
    })
}

/// The pointer goes there, and whether the message shows then.
fn at(editor: &Editor, to: Point<Pixels>, cx: &mut VisualTestContext) -> bool {
    cx.simulate_mouse_move(to, None, Modifiers::default());
    shows(editor, cx)
}

fn middle(editor: &Editor, range: Range<usize>, cx: &mut VisualTestContext) -> Point<Pixels> {
    let bounds = editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).range_to_bounds(&range)
    });
    let bounds = bounds.unwrap();
    // The library takes the nearer side of a letter.
    bounds.origin + point(bounds.size.width * 0.4, bounds.size.height * 0.5)
}

#[gpui::test]
fn the_message_shows_over_the_text_it_is_about_and_nowhere_else(cx: &mut TestAppContext) {
    let end = TEXT.len();
    let (editor, cx) = opened(TEXT, end - 1..end, cx);
    let mark = middle(&editor, end - 1..end, cx);
    for away in [
        point(px(0.), px(200.)),
        point(px(300.), px(0.)),
        point(px(300.), px(200.)),
    ] {
        assert!(!at(&editor, mark + away, cx), "opened at {away:?}");
        assert!(at(&editor, mark, cx));
        assert!(!at(&editor, mark + away, cx), "stayed at {away:?}");
    }
}

#[gpui::test]
fn the_end_of_a_line_in_the_middle_is_no_text_either(cx: &mut TestAppContext) {
    let (editor, cx) = opened("ab한\ncd", 1..3, cx);
    let mark = middle(&editor, 1..2, cx);
    assert!(at(&editor, mark, cx));
    assert!(!at(&editor, mark + point(px(300.), px(0.)), cx));
    let letter = middle(&editor, 2..5, cx);
    assert!(at(&editor, letter, cx));
}

/// Such as a bracket that is missing at the end.
#[gpui::test]
fn a_finding_without_a_letter_shows_just_behind_the_text(cx: &mut TestAppContext) {
    let (editor, cx) = opened("f(", 2..2, cx);
    let last = middle(&editor, 1..2, cx);
    let bounds = editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).range_to_bounds(&(1..2))
    });
    let behind = point(bounds.unwrap().right() + px(3.), last.y);
    assert!(at(&editor, behind, cx));
    assert!(!at(&editor, behind + point(px(300.), px(0.)), cx));
}

#[gpui::test]
fn the_message_goes_when_the_pointer_leaves_the_editor(cx: &mut TestAppContext) {
    let end = TEXT.len();
    let (editor, cx) = opened(TEXT, end - 1..end, cx);
    let mark = middle(&editor, end - 1..end, cx);
    assert!(at(&editor, mark, cx));
    assert!(!at(&editor, point(px(-20.), px(-20.)), cx));
}

/// One may go into the message and copy from it.
#[gpui::test]
fn the_message_stays_while_the_pointer_is_over_it(cx: &mut TestAppContext) {
    let end = TEXT.len();
    let (editor, cx) = opened(TEXT, end - 1..end, cx);
    let mark = middle(&editor, end - 1..end, cx);
    assert!(at(&editor, mark, cx));
    // There is no room for it above the third line.
    assert!(at(&editor, mark + point(px(5.), px(25.)), cx));
}

#[gpui::test]
fn the_candidates_come_before_the_message(cx: &mut TestAppContext) {
    let (editor, cx) = opened("ab cd", 3..5, cx);
    let mark = middle(&editor, 3..4, cx);
    assert!(at(&editor, mark, cx));
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    state.update(cx, |state, cx| {
        let item = lsp_types::CompletionItem {
            label: "abc".into(),
            ..Default::default()
        };
        state.present_completion_items(0, "a", vec![item], cx);
    });
    assert!(!shows(&editor, cx));
    assert!(!at(&editor, mark + point(px(1.), px(0.)), cx));
    state.update(cx, |state, cx| state.dismiss_completion_overlay(cx));
    assert!(at(&editor, mark, cx));
}

#[gpui::test]
fn a_message_that_a_key_has_opened_does_not_need_the_pointer(cx: &mut TestAppContext) {
    let (editor, cx) = opened("ab cd", 3..5, cx);
    let outside = point(px(-20.), px(-20.));
    assert!(!at(&editor, outside, cx));
    cx.simulate_keystrokes("f8");
    assert!(shows(&editor, cx));
    assert!(at(&editor, outside - point(px(5.), px(5.)), cx));
}

#[gpui::test]
fn the_numbers_of_the_lines_are_no_text(cx: &mut TestAppContext) {
    let (editor, cx) = opened("ab cd", 0..2, cx);
    let mark = middle(&editor, 0..1, cx);
    assert!(at(&editor, mark, cx));
    assert!(!at(&editor, mark - point(px(25.), px(0.)), cx));
}

fn caret(editor: &Editor, at: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    let bounds = editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).range_to_bounds(&(at..at))
    });
    let bounds = bounds.unwrap();
    bounds.origin + point(px(0.), bounds.size.height * 0.5)
}

#[gpui::test]
fn the_letters_beside_it_are_not_the_text_it_is_about(cx: &mut TestAppContext) {
    let (editor, cx) = opened("abcd", 1..2, cx);
    let (start, end) = (caret(&editor, 1, cx), caret(&editor, 2, cx));
    let a_little = point(px(2.), px(0.));
    assert!(!at(&editor, start - a_little, cx));
    assert!(at(&editor, start + a_little, cx));
    assert!(at(&editor, end - a_little, cx));
    assert!(!at(&editor, end + a_little, cx));
}

#[gpui::test]
fn the_ends_of_the_rows_of_a_wrapped_line_are_no_text(cx: &mut TestAppContext) {
    let text = format!("        {}", "a".repeat(600));
    let (editor, cx) = opened(&text, 8..608, cx);
    with(&editor, cx, |editor, window, cx| {
        editor.set_soft_wrap(true, window, cx)
    });
    cx.run_until_parked();
    let top = caret(&editor, 8, cx).y;
    let next = (9..600).find(|place| caret(&editor, *place, cx).y > top);
    let next = next.expect("no second row");
    let (begin, last) = (caret(&editor, next, cx), caret(&editor, next - 1, cx));
    let width = caret(&editor, 10, cx).x - caret(&editor, 9, cx).x;
    assert!(at(&editor, last + point(width * 0.7, px(0.)), cx));
    assert!(!at(&editor, last + point(width + px(6.), px(0.)), cx));
    assert!(at(&editor, begin + point(px(2.), px(0.)), cx));
    assert!(!at(&editor, begin - point(px(4.), px(0.)), cx));
}

#[gpui::test]
fn each_of_two_findings_side_by_side_has_its_message(cx: &mut TestAppContext) {
    let (editor, cx) = opened("abcd", 1..2, cx);
    with(&editor, cx, |editor, _, cx| {
        let found = [
            Diagnostic::new(0..1, Severity::Error, "first"),
            Diagnostic::new(1..2, Severity::Error, "second"),
            Diagnostic::new(4..4, Severity::Error, "third"),
            Diagnostic::new(3..4, Severity::Error, "fourth"),
        ];
        (editor.set_diagnostics(&key(), Version(0), 2, &found, cx)).unwrap();
    });
    let message = |to, cx: &mut VisualTestContext| {
        at(&editor, to, cx);
        let shown = editor.read_with(cx, |editor, cx| editor.state.read(cx).diagnostic_popover());
        shown.map(|shown| shown.message.to_string())
    };
    let a_little = point(px(2.), px(0.));
    let border = caret(&editor, 1, cx);
    assert_eq!(message(border - a_little, cx).as_deref(), Some("first"));
    assert_eq!(message(border + a_little, cx).as_deref(), Some("second"));
    let end = caret(&editor, 4, cx);
    assert_eq!(message(end - a_little, cx).as_deref(), Some("fourth"));
    assert_eq!(message(end + a_little, cx).as_deref(), Some("third"));
}
