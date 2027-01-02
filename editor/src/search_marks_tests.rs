//! The marks for what the search has found, beside the scrollbar.

#![allow(clippy::single_range_in_vec_init)]

use crate::{testing::*, *};
use gpui::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext};
use std::ops::Range;

type Editor = Entity<CodeEditor>;

fn marks(editor: &Editor, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    cx.run_until_parked();
    editor.read_with(cx, |editor, cx| {
        let marks = editor.matches.marks.as_ref();
        marks.map_or(Vec::new(), |marks| marks.get_ranges(cx))
    })
}

fn back_to_the_text(editor: &Editor, cx: &mut VisualTestContext) {
    with(editor, cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx)
    });
    cx.run_until_parked();
}

#[gpui::test]
fn what_is_found_is_marked_as_long_as_the_search_is_open(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("한 foo\nbar\nfoo bar", false, cx);
    assert!(marks(&editor, cx).is_empty());
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("foo");
    assert_eq!(marks(&editor, cx), [4..7, 12..15]);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("bar");
    assert_eq!(marks(&editor, cx), [8..11, 16..19]);
    cx.simulate_input("x");
    assert!(marks(&editor, cx).is_empty());
    cx.simulate_keystrokes("backspace");
    assert_eq!(marks(&editor, cx), [8..11, 16..19]);
    cx.simulate_keystrokes("escape");
    assert!(marks(&editor, cx).is_empty());
    // And when it is opened again.
    cx.simulate_keystrokes("ctrl-f");
    assert_eq!(marks(&editor, cx).len(), 2);
}

#[gpui::test]
fn the_marks_follow_the_text(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo foo", false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("foo");
    back_to_the_text(&editor, cx);
    cx.simulate_keystrokes("home");
    cx.simulate_input("foo ");
    assert_eq!(marks(&editor, cx), [0..3, 4..7, 8..11]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(marks(&editor, cx), [0..3, 4..7]);
    compose(&editor, cx, "한");
    assert_eq!(marks(&editor, cx), [3..6, 7..10]);
    finish(&editor, cx, "한");
    assert_eq!(marks(&editor, cx), [3..6, 7..10]);
    cx.simulate_keystrokes("backspace");
    assert_eq!(marks(&editor, cx), [0..3, 4..7]);
}

/// The findings of the host have their marks beside these.
#[gpui::test]
fn the_marks_of_a_search_leave_those_of_the_findings(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo bar", false, cx);
    with(&editor, cx, |editor, _, cx| {
        let found = [Diagnostic::new(0..3, Severity::Error, "1")];
        (editor.set_diagnostics(&key(), Version(0), 1, &found, cx)).unwrap();
    });
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("bar");
    assert_eq!(marks(&editor, cx), [4..7]);
    cx.simulate_keystrokes("escape");
    assert!(marks(&editor, cx).is_empty());
    let problems = editor.read_with(cx, |editor, cx| {
        editor.problems.marks.as_ref().unwrap().get_ranges(cx)
    });
    assert_eq!(problems, [0..3]);
}

#[gpui::test]
fn many_matches_get_few_marks_from_the_first_to_the_last(cx: &mut TestAppContext) {
    let text = format!("{}{}{}", "a\n".repeat(30_000), "b\n".repeat(30_000), "a\n");
    let (editor, _, cx) = open(&text, false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("a");
    let found = marks(&editor, cx);
    assert!((400..=2002).contains(&found.len()), "{}", found.len());
    assert_eq!(found[0].start, 0);
    assert_eq!(found[found.len() - 1], text.len() - 2..text.len() - 1);
    // Nothing is marked where nothing is.
    assert_eq!(found[found.len() - 2].end, 59_999);
    assert!(found.windows(2).all(|pair| pair[0].end <= pair[1].start));
}

#[gpui::test]
fn each_pane_has_the_marks_of_its_own_search(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo bar", false, cx);
    let split = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| SplitEditor::new(editor, window, cx))
    });
    split.update_in(cx, |split, window, cx| {
        split.split(SplitDirection::default(), window, cx)
    });
    cx.run_until_parked();
    let other = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            let marks = editor.copy.as_ref().unwrap().matches.marks.as_ref();
            marks.map_or(Vec::new(), |marks| marks.get_ranges(cx))
        })
    };
    let copy = editor.read_with(cx, |editor, _| editor.copy.as_ref().unwrap().state.clone());
    copy.update(cx, |copy, cx| copy.set_search_query("bar", true, cx));
    assert_eq!(other(cx), [4..7]);
    assert!(marks(&editor, cx).is_empty());
    with(&editor, cx, |editor, window, cx| {
        (editor.edit(&key(), Version(0), &[change(0..0, "bar ")], window, cx)).unwrap()
    });
    assert_eq!(other(cx), [0..3, 8..11]);
    copy.update(cx, |copy, cx| copy.close_search(cx));
    assert!(other(cx).is_empty());
}

fn search(editor: &Editor, query: &str, cx: &mut VisualTestContext) {
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    state.update(cx, |state, cx| state.set_search_query(query, true, cx));
}

#[gpui::test]
fn the_marks_stay_when_the_same_text_is_opened_again(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("head\nfoo\ntail", false, cx);
    search(&editor, "foo", cx);
    assert_eq!(marks(&editor, cx), [5..8]);
    with(&editor, cx, |editor, window, cx| {
        let mut again = key();
        again.generation += 1;
        let text = "head\nfoo\ntail".into();
        let document = Document {
            key: again,
            text,
            language: editor.language,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap();
    });
    assert_eq!(marks(&editor, cx), [5..8]);
}

/// Some input methods end a letter without giving it once more.
#[gpui::test]
fn a_letter_that_is_left_as_it_is_gets_its_mark(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a", false, cx);
    search(&editor, "한", cx);
    compose(&editor, cx, "한");
    assert!(marks(&editor, cx).is_empty());
    with(&editor, cx, |editor, window, cx| {
        gpui::EntityInputHandler::unmark_text(editor, window, cx)
    });
    assert_eq!(marks(&editor, cx), [0..3]);
}

#[gpui::test]
fn no_mark_covers_lines_between_two_matches(cx: &mut TestAppContext) {
    let gap = "\n".repeat(500);
    let text = format!("x\n{gap}{}{}", "x".repeat(1000), "a".repeat(1_000_000));
    let (editor, _, cx) = open(&text, false, cx);
    search(&editor, "x", cx);
    let found = marks(&editor, cx);
    assert_eq!(found[0], 0..1);
    assert_eq!(found[1].start, 502);
}

#[gpui::test]
fn the_marks_go_when_the_colours_change_at_the_same_time(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo", false, cx);
    search(&editor, "foo", cx);
    assert_eq!(marks(&editor, cx).len(), 1);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    cx.update(|_, cx| {
        gpui_component::Theme::global_mut(cx);
        state.update(cx, |state, cx| state.close_search(cx));
    });
    assert!(marks(&editor, cx).is_empty());
}

#[gpui::test]
fn a_search_in_the_original_of_a_comparison_has_marks_too(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo", false, cx);
    let diff = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| DiffEditor::new("bar foo", editor, window, cx))
    });
    let original = diff.read_with(cx, |diff, _| diff.original.clone());
    original.update(cx, |state, cx| state.set_search_query("foo", true, cx));
    let found = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        diff.read_with(cx, |diff, cx| {
            let marks = diff.matches.marks.as_ref();
            marks.map_or(Vec::new(), |marks| marks.get_ranges(cx))
        })
    };
    assert_eq!(found(cx), [4..7]);
    assert!(marks(&editor, cx).is_empty());
    original.update(cx, |state, cx| state.close_search(cx));
    assert!(found(cx).is_empty());
}

#[gpui::test]
fn the_match_the_search_stands_at_stays_after_such_a_letter(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("x x ", false, cx);
    search(&editor, "x", cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let current = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        state.read_with(cx, |state, _| state.search_session().matcher.current())
    };
    state.update(cx, |state, cx| state.next_search_match(cx));
    while current(cx) != Some(1) {
        state.update(cx, |state, cx| state.next_search_match(cx));
    }
    back_to_the_text(&editor, cx);
    cx.simulate_keystrokes("ctrl-end");
    compose(&editor, cx, "한");
    with(&editor, cx, |editor, window, cx| {
        gpui::EntityInputHandler::unmark_text(editor, window, cx)
    });
    assert_eq!(current(cx), Some(1));
    assert_eq!(marks(&editor, cx), [0..1, 2..3]);
}

#[gpui::test]
fn such_a_letter_keeps_its_mark_when_the_colours_change_and_loses_it_when_undone(
    cx: &mut TestAppContext,
) {
    let (editor, _, cx) = open("a한", false, cx);
    search(&editor, "한", cx);
    compose(&editor, cx, "한");
    with(&editor, cx, |editor, window, cx| {
        gpui::EntityInputHandler::unmark_text(editor, window, cx)
    });
    assert_eq!(marks(&editor, cx), [0..3, 4..7]);
    cx.update(|_, cx| gpui_component::Theme::global_mut(cx).blue = gpui::red());
    assert_eq!(marks(&editor, cx), [0..3, 4..7]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(marks(&editor, cx), [1..4]);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(marks(&editor, cx), [0..3, 4..7]);
}
