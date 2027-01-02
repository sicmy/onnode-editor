//! Commands on several lines and places at once: one step of the history each, and undo brings the selections back too.

use crate::{testing::*, *};
use gpui::{
    Entity, EntityInputHandler as _, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use std::ops::Range;

/// All selections, in bytes.
fn places(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    with(editor, cx, |editor, _, cx| {
        let places = editor.state.read(cx).selections();
        places.into_iter().map(|(range, _)| range).collect()
    })
}

fn select(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, places: &[Range<usize>]) {
    with(editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            state.set_selections(places.iter().map(|at| (at.clone(), false)).collect(), cx)
        })
    });
}

fn text(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    seen(editor, cx).0
}

/// The middle of the left edge of a letter.
fn at(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, place: usize) -> Point<Pixels> {
    with(editor, cx, |editor, window, cx| {
        let bounds = editor
            .bounds_for_range(place..place, Default::default(), window, cx)
            .unwrap();
        point(bounds.left() + px(1.), bounds.center().y)
    })
}

const TEXT: &str = "가\n  나😀\n  다\n라\n";

#[gpui::test]
fn lines_move_and_are_copied_in_one_step(cx: &mut TestAppContext) {
    // From within the second line to within the third.
    let selected: Range<usize> = 9..19;
    for (keys, expected) in [
        ("alt-up", "  나😀\n  다\n가\n라\n"),
        ("alt-down", "가\n라\n  나😀\n  다\n"),
        ("shift-alt-down", "가\n  나😀\n  다\n  나😀\n  다\n라\n"),
        ("shift-alt-up", "가\n  나😀\n  다\n  나😀\n  다\n라\n"),
        ("ctrl-/", "가\n  // 나😀\n  // 다\n라\n"),
        ("ctrl-shift-k", "가\n라\n"),
    ] {
        let (editor, heard, cx) = open(TEXT, false, cx);
        select(&editor, cx, std::slice::from_ref(&selected));
        heard.borrow_mut().clear();
        cx.simulate_keystrokes(keys);
        assert_eq!(text(&editor, cx), expected, "{keys}");
        let is_edit = |event: &&EditorEvent| matches!(event, EditorEvent::Edited(_));
        assert_eq!(heard.borrow().iter().filter(is_edit).count(), 1, "{keys}");
        let after = places(&editor, cx);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), TEXT, "{keys}");
        assert_eq!(
            places(&editor, cx),
            std::slice::from_ref(&selected),
            "{keys}"
        );
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(text(&editor, cx), expected, "{keys}");
        assert_eq!(places(&editor, cx), after, "{keys}");
    }
}

#[gpui::test]
fn commenting_twice_leaves_the_text_as_it_was(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(TEXT, false, cx);
    cx.simulate_keystrokes("ctrl-a ctrl-/");
    assert_eq!(text(&editor, cx), "// 가\n//   나😀\n//   다\n// 라\n");
    cx.simulate_keystrokes("ctrl-/");
    assert_eq!(text(&editor, cx), TEXT);
}

#[gpui::test]
fn line_commands_leave_a_read_only_text(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(TEXT, true, cx);
    with(&editor, cx, |editor, _, cx| editor.select(4..11, cx)).unwrap();
    cx.simulate_keystrokes("alt-up alt-down shift-alt-up shift-alt-down ctrl-/ ctrl-shift-k");
    assert_eq!(text(&editor, cx), TEXT);
}

#[gpui::test]
fn a_letter_being_composed_goes_with_its_line(cx: &mut TestAppContext) {
    for (keys, expected) in [
        ("alt-down", "나\n한가\n"),
        ("alt-up", "한가\n나\n"),
        ("shift-alt-down", "한가\n한가\n나\n"),
        ("ctrl-/", "// 한가\n나\n"),
    ] {
        let (editor, _, cx) = open("가\n나\n", false, cx);
        compose(&editor, cx, "한");
        cx.simulate_keystrokes(keys);
        // Windows may tell of the end of the letter only now.
        finish(&editor, cx, "한");
        assert_eq!(text(&editor, cx), expected, "{keys}");
    }
}

#[gpui::test]
fn a_block_is_selected_with_the_mouse_and_typed_over(cx: &mut TestAppContext) {
    let source = "aaXbb\ncc\nddYee\n";
    for modifiers in [
        Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        },
        // Alt alone adds a caret, and begins a block when it is dragged.
        Modifiers::alt(),
    ] {
        let (editor, _, cx) = open(source, false, cx);
        let (from, to) = (at(&editor, cx, 2), at(&editor, cx, 12));
        cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
        let block = places(&editor, cx);
        assert_eq!(block, [2..3, 8..8, 11..12], "{modifiers:?}");
        cx.simulate_input("한");
        assert_eq!(text(&editor, cx), "aa한bb\ncc한\ndd한ee\n");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), source);
        assert_eq!(places(&editor, cx), block);
    }
}

#[gpui::test]
fn the_same_word_is_selected_again_and_again(cx: &mut TestAppContext) {
    let source = "행 = 행 + 행렬; 행";
    let (editor, _, cx) = open(source, false, cx);
    cx.simulate_keystrokes("ctrl-d");
    cx.simulate_keystrokes("ctrl-d");
    let two = places(&editor, cx);
    assert_eq!(two.len(), 2);
    cx.simulate_keystrokes("ctrl-d");
    let words = places(&editor, cx);
    let found: Vec<_> = words.iter().map(|range| &source[range.clone()]).collect();
    assert_eq!(found, ["행"; 3]);
    cx.simulate_input("r");
    assert_eq!(text(&editor, cx), "r = r + 행렬; r");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), source);
    assert_eq!(places(&editor, cx), words);
}

#[gpui::test]
fn undo_brings_back_the_direction_and_leaves_the_letter(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nbc\nd\n", false, cx);
    let places = vec![(2..4, true)];
    let selections = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            editor.state.read(cx).selections()
        })
    };
    for keys in ["alt-down", "shift-alt-down", "ctrl-/", "ctrl-shift-k"] {
        let before = places.clone();
        with(&editor, cx, |editor, _, cx| {
            editor
                .state
                .update(cx, |state, cx| state.set_selections(before, cx))
        });
        cx.simulate_keystrokes(keys);
        assert_ne!(seen(&editor, cx).0, "a\nbc\nd\n", "{keys}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, "a\nbc\nd\n", "{keys}");
        assert_eq!(selections(cx), places, "{keys}");
    }
    // The command ends the letter, and is taken back without it.
    with(&editor, cx, |editor, _, cx| editor.select(4..4, cx)).unwrap();
    compose(&editor, cx, "한");
    cx.simulate_keystrokes("alt-down");
    assert_eq!(seen(&editor, cx).0, "a\nd\nbc한\n");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "a\nbc한\nd\n");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "a\nbc\nd\n");
}
