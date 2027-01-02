//! Letters that are composed: counted once, at every caret, and ended by whatever else happens.

#![allow(clippy::single_range_in_vec_init)]

use crate::{CodeEditor, EditError, Version, testing::*};
use gpui::{
    ClipboardItem, Entity, EntityInputHandler as _, Focusable as _, Modifiers, MouseButton,
    TestAppContext, VisualTestContext,
};
use std::ops::Range;

#[gpui::test]
fn a_composed_letter_counts_once_and_only_when_it_is_finished(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open("ab", false, cx);
    with(&editor, cx, |editor, _, cx| editor.select(1..1, cx)).unwrap();
    heard.borrow_mut().clear();
    for letter in ["ㅎ", "하", "한"] {
        compose(&editor, cx, letter);
        with(&editor, cx, |editor, window, cx| {
            assert!(editor.is_composing(cx));
            assert_eq!(editor.snapshot(cx), Err(EditError::Composing));
            assert_eq!(
                editor.edit(&key(), Version(0), &[change(0..1, "")], window, cx),
                Err(EditError::Composing)
            );
            assert_eq!(editor.select(0..0, cx), Err(EditError::Composing));
        });
    }
    assert!(heard.borrow().is_empty());
    finish(&editor, cx, "한");
    assert_eq!(seen(&editor, cx), ("a한b".into(), 1, 2..2));
    compose(&editor, cx, "ㄱ");
    with(&editor, cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
    assert_eq!(seen(&editor, cx), ("a한ㄱb".into(), 2, 3..3));
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "ab");
}

#[gpui::test]
fn escape_and_undo_only_take_a_composed_letter_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    cx.simulate_input("a");
    for keys in ["escape", "ctrl-z", "ctrl-y"] {
        compose(&editor, cx, "하");
        cx.simulate_keystrokes(keys);
        assert_eq!(seen(&editor, cx), ("a".into(), 1, 1..1), "{keys}");
    }
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(seen(&editor, cx).0, "a");
}

#[gpui::test]
fn a_selection_under_a_cancelled_letter_comes_back_with_undo(cx: &mut TestAppContext) {
    // By the key, and by the empty composition that Windows sends.
    for by_key in [true, false] {
        let (editor, _, cx) = open("A한😀B", false, cx);
        with(&editor, cx, |editor, _, cx| editor.select(1..4, cx)).unwrap();
        compose(&editor, cx, "ㅎ");
        if by_key {
            cx.simulate_keystrokes("escape");
        } else {
            compose(&editor, cx, "");
        }
        assert_eq!(seen(&editor, cx), ("AB".into(), 1, 1..1));
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx), ("A한😀B".into(), 2, 1..4));
    }
}

#[gpui::test]
fn a_letter_is_kept_once_when_the_focus_goes(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    compose(&editor, cx, "한");
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx), ("한".into(), 1, 1..1));
}

/// Windows can speak of a letter once more after the editor has ended it: with nothing, or with the finished letter.
#[gpui::test]
fn what_windows_says_late_about_a_letter_changes_nothing(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("A한😀B", false, cx);
    let settled = |cx: &mut VisualTestContext| {
        let before = seen(&editor, cx);
        compose(&editor, cx, "");
        finish(&editor, cx, "");
        assert_eq!(seen(&editor, cx), before);
        before
    };
    with(&editor, cx, |editor, _, cx| editor.select(1..4, cx)).unwrap();
    compose(&editor, cx, "하");
    cx.simulate_keystrokes("escape");
    finish(&editor, cx, "하");
    assert_eq!(settled(cx).0, "AB");
    // The selection is back, and an empty message must not delete it.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(settled(cx), ("A한😀B".into(), 2, 1..4));
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(seen(&editor, cx).0, "AB");

    compose(&editor, cx, "글");
    with(&editor, cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
    finish(&editor, cx, "글");
    assert_eq!(settled(cx).0, "A글B");
    // Also when the focus ended it. The next letter counts, even the same one.
    compose(&editor, cx, "글");
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    finish(&editor, cx, "글");
    assert_eq!(settled(cx).0, "A글글B");
    compose(&editor, cx, "글");
    finish(&editor, cx, "글");
    assert_eq!(settled(cx).0, "A글글글B");
}

/// The empty message may come first, and the finished letter may come twice. What the user types is no such message.
#[gpui::test]
fn a_letter_typed_after_the_same_one_was_ended_counts(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    compose(&editor, cx, "글");
    with(&editor, cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
    for late in ["", "글", "", "글"] {
        finish(&editor, cx, late);
        assert_eq!(seen(&editor, cx).0, "글");
    }
    compose(&editor, cx, "a");
    cx.simulate_keystrokes("escape");
    finish(&editor, cx, "");
    cx.simulate_input("a");
    assert_eq!(seen(&editor, cx).0, "글a");
}

#[gpui::test]
fn a_letter_is_composed_at_every_caret(cx: &mut TestAppContext) {
    let start = "조회 a\n조회 b";
    for keys in ["ctrl-d ctrl-d", "ctrl-shift-l"] {
        let (editor, _, cx) = open(start, false, cx);
        cx.simulate_keystrokes("ctrl-d");
        cx.simulate_keystrokes(keys);
        for (letter, text, version) in [("저", "저 a\n저 b", 1), ("장", "저장 a\n저장 b", 2)]
        {
            compose(&editor, cx, "ㅈ");
            compose(&editor, cx, letter);
            finish(&editor, cx, letter);
            let now = seen(&editor, cx);
            assert_eq!((now.0.as_str(), now.1), (text, version), "{keys}");
        }
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(seen(&editor, cx).0, start);
        // Both selections are back.
        cx.simulate_input("x");
        assert_eq!(seen(&editor, cx).0, "x a\nx b");
        // Ended by the host, by Escape and by the focus.
        compose(&editor, cx, "가");
        with(&editor, cx, |editor, window, cx| {
            editor.commit_composition(window, cx)
        });
        assert_eq!(seen(&editor, cx).0, "x가 a\nx가 b");
        compose(&editor, cx, "나");
        cx.simulate_keystrokes("escape");
        assert_eq!(seen(&editor, cx).0, "x가 a\nx가 b");
        // Every caret is still there.
        compose(&editor, cx, "다");
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        assert_eq!(seen(&editor, cx).0, "x가다 a\nx가다 b");
        cx.update(|window, cx| editor.focus_handle(cx).focus(window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, "x가 a\nx가 b");
    }
}

/// Whatever else happens while a letter is composed at several carets, the letter is finished first.
#[gpui::test]
fn another_edit_or_a_click_finishes_the_letter_at_every_caret(cx: &mut TestAppContext) {
    let start = |cx: &mut VisualTestContext, editor: &Entity<CodeEditor>| {
        with(editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| {
                state.set_selections(vec![(0..1, false), (2..3, false)], cx)
            })
        });
        compose(editor, cx, "한");
    };
    let (editor, _, cx) = open("a b\ncd", false, cx);
    start(cx, &editor);
    cx.write_to_clipboard(ClipboardItem::new_string("한X".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "한한X 한한X\ncd");
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "a b\ncd");

    // An edit nobody announces must not put the letter in a wrong place.
    start(cx, &editor);
    with(&editor, cx, |editor, window, cx| {
        editor.state.update(cx, |state, cx| {
            state.replace_text_in_range(None, "한X", window, cx)
        })
    });
    assert_eq!(seen(&editor, cx).0, "한X b\ncd");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "a b\ncd");

    // A click with Alt adds a caret; Enter and what follows are steps of their own.
    start(cx, &editor);
    let place = with(&editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        let end = state.text().len();
        state.range_to_bounds(&(end..end)).unwrap().center()
    });
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    cx.simulate_click(place, alt);
    assert_eq!(seen(&editor, cx).0, "한 한\ncd");
    cx.simulate_keystrokes("enter");
    let entered = seen(&editor, cx).0;
    assert_eq!(entered, "한\n 한\n\ncd\n");
    cx.simulate_input("z");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, entered);

    // A plain click: the caret goes there.
    let (editor, _, cx) = open("a b\ncd", false, cx);
    start(cx, &editor);
    let place = with(&editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        let end = state.text().len();
        state.range_to_bounds(&(end..end)).unwrap().center()
    });
    cx.simulate_click(place, Modifiers::default());
    cx.simulate_input("!");
    assert_eq!(seen(&editor, cx).0, "한 한\ncd!");
}

/// Where the carets are after a letter was composed at two places and the user clicked, or the letter had its caret before it.
#[gpui::test]
fn carets_after_a_composition_are_where_the_user_put_them(cx: &mut TestAppContext) {
    let begin = |cx: &mut VisualTestContext, editor: &Entity<CodeEditor>, second: Range<usize>| {
        with(editor, cx, |editor, window, cx| {
            editor.state.update(cx, |state, cx| {
                state.set_selections(vec![(0..1, false), (second, false)], cx)
            });
            editor.replace_and_mark_text_in_range(None, "한", None, window, cx)
        });
    };
    let click = |cx: &mut VisualTestContext, editor: &Entity<CodeEditor>, at: usize| {
        let place = with(editor, cx, |editor, _, cx| {
            let state = editor.state.read(cx);
            state.range_to_bounds(&(at..at)).unwrap().center()
        });
        cx.simulate_click(place, Modifiers::default());
        cx.simulate_input("!");
    };
    let (editor, _, cx) = open("a b", false, cx);
    begin(cx, &editor, 2..3);
    click(cx, &editor, 3);
    assert_eq!(seen(&editor, cx).0, "한! 한");

    let (editor, _, cx) = open("a abcdefghij XYZ", false, cx);
    begin(cx, &editor, 2..12);
    click(cx, &editor, 12);
    assert_eq!(seen(&editor, cx).0, "한 한! XYZ");

    let (editor, _, cx) = open("a b", false, cx);
    begin(cx, &editor, 2..3);
    with(&editor, cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "한", Some(0..0), window, cx)
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, "한\n 한\n");
}

#[gpui::test]
fn another_mouse_button_leaves_the_carets(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a b", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            state.set_selections(vec![(0..1, false), (2..3, false)], cx)
        })
    });
    compose(&editor, cx, "한");
    let place = with(&editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        state.range_to_bounds(&(0..0)).unwrap().center()
    });
    cx.simulate_mouse_down(place, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(place, MouseButton::Middle, Modifiers::default());
    cx.simulate_input("!");
    assert_eq!(seen(&editor, cx).0, "한! 한!");
}

#[gpui::test]
fn a_click_in_the_field_that_composes_doubles_nothing(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo foo", false, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("foo");
    cx.simulate_keystrokes("tab");
    let field = field(cx);
    compose_in(&field, cx, "한");
    let at = field.read_with(cx, |field, _| field.input_bounds().center());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    field.update_in(cx, |field, window, cx| {
        field.replace_text_in_range(None, "한", window, cx)
    });
    let value = field.read_with(cx, |field, _| field.value().to_string());
    assert_eq!(value, "한");
    let _ = editor;
}

#[gpui::test]
fn windows_keep_their_late_letters_apart(cx: &mut TestAppContext) {
    let (first, _, one) = open("", false, cx);
    let one = &mut one.clone();
    let (second, _, two) = open("", false, cx);
    compose(&first, one, "한");
    commit(&first, one);
    finish(&second, two, "한");
    assert_eq!(seen(&second, two).0, "한");
    two.simulate_keystrokes("a");
    finish(&first, one, "한");
    assert_eq!(seen(&first, one).0, "한");
}
