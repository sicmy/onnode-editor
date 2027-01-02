//! Blocks of columns by Ctrl+Alt+Shift and the arrows.

use crate::{CodeEditor, testing::*};
use gpui::{Entity, TestAppContext, VisualTestContext};

/// The selected text of each line, from the first.
fn block(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<String> {
    editor.read_with(cx, |editor, cx| {
        let state = editor.state.read(cx);
        let mut places = state.selections();
        places.sort_by_key(|(range, _)| range.start);
        let places = places.into_iter();
        places
            .map(|(range, _)| state.text().slice(range).to_string())
            .collect()
    })
}

fn put(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, at: usize) {
    with(editor, cx, |editor, _, cx| editor.select(at..at, cx)).unwrap();
}

const DOWN: &str = "ctrl-alt-shift-down";
const UP: &str = "ctrl-alt-shift-up";
const LEFT: &str = "ctrl-alt-shift-left";
const RIGHT: &str = "ctrl-alt-shift-right";

#[gpui::test]
fn a_block_goes_over_short_lines_and_is_one_step(cx: &mut TestAppContext) {
    let text = "abcdef\nab\n\nabcdef";
    let (editor, _, cx) = open(text, false, cx);
    put(&editor, cx, 1);
    for key in [RIGHT, RIGHT, RIGHT, DOWN, DOWN, DOWN] {
        cx.simulate_keystrokes(key);
    }
    assert_eq!(block(&editor, cx), ["bcd", "b", "", "bcd"]);
    cx.simulate_keystrokes(UP);
    assert_eq!(block(&editor, cx), ["bcd", "b", ""]);
    cx.simulate_keystrokes(DOWN);
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "axef\nax\nx\naxef");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, text);
    // To the other side of where it began, and not before the line.
    put(&editor, cx, 1);
    for key in [DOWN, LEFT, LEFT, LEFT] {
        cx.simulate_keystrokes(key);
    }
    assert_eq!(block(&editor, cx), ["a", "a"]);
    // An arrow alone ends it, and the next begins at the caret.
    cx.simulate_keystrokes("escape end");
    cx.simulate_keystrokes(LEFT);
    assert_eq!(block(&editor, cx).len(), 1);
}

#[gpui::test]
fn the_columns_are_those_that_are_seen(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("abcdef\n가나다\n😀cdef\n\tef", false, cx);
    put(&editor, cx, 2);
    for key in [RIGHT, RIGHT, DOWN, DOWN, DOWN] {
        cx.simulate_keystrokes(key);
    }
    // The tab is as wide as two letters.
    assert_eq!(block(&editor, cx), ["cd", "나", "cd", "ef"]);
    // Half a wide letter is none.
    cx.simulate_keystrokes(LEFT);
    assert_eq!(block(&editor, cx), ["c", "", "c", "e"]);
    // Beyond the longest line there is nothing to go back from.
    for key in [RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, LEFT] {
        cx.simulate_keystrokes(key);
    }
    assert_eq!(block(&editor, cx), ["cde", "나", "cde", "ef"]);
}

#[gpui::test]
fn a_block_ends_the_letter_and_leaves_out_what_is_folded(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("{\n  a;\n}\nb", false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    state.update(cx, |state, cx| assert!(state.set_folded(0, true, cx)));
    put(&editor, cx, 0);
    for key in [RIGHT, DOWN, DOWN] {
        cx.simulate_keystrokes(key);
    }
    assert_eq!(block(&editor, cx), ["{", "}", "b"]);
    put(&editor, cx, 10);
    compose(&editor, cx, "한");
    cx.simulate_keystrokes(LEFT);
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "{\n  a;\n}\nb한");
}

#[gpui::test]
fn what_is_half_before_the_block_stays(cx: &mut TestAppContext) {
    let text = "ab\n가a\n\ta";
    let (editor, _, cx) = open(text, false, cx);
    put(&editor, cx, 1);
    for key in [RIGHT, DOWN, DOWN] {
        cx.simulate_keystrokes(key);
    }
    assert_eq!(block(&editor, cx), ["b", "", ""]);
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "ax\n가xa\n\txa");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, text);
    // From the other side.
    put(&editor, cx, 2);
    for key in [LEFT, DOWN, DOWN] {
        cx.simulate_keystrokes(key);
    }
    assert_eq!(block(&editor, cx), ["b", "", ""]);
}

#[gpui::test]
fn a_block_is_not_one_of_another_text(cx: &mut TestAppContext) {
    // A tab is as wide as four letters: the same letters stand in other columns.
    let (editor, _, cx) = open("abcdef\nabcdef", false, cx);
    cx.simulate_keystrokes(RIGHT);
    assert_eq!(block(&editor, cx), ["a"]);
    let document = crate::Document {
        key: crate::DocumentKey {
            generation: 2,
            ..key()
        },
        text: "\tbcdef\n\tbcdef".into(),
        language: crate::Language::TypeScript,
        read_only: false,
    };
    with(&editor, cx, |editor, window, cx| {
        editor.reload(document, window, cx)
    })
    .unwrap();
    // The text begins with version 0 again, and the selection is where it was.
    assert_eq!(block(&editor, cx), ["\t"]);
    cx.simulate_keystrokes(RIGHT);
    assert_eq!(block(&editor, cx), ["\tb"]);
}
