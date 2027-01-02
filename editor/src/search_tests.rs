//! The search: where it goes, what it selects and replaces, and a letter composed in its field.

#![allow(clippy::single_range_in_vec_init)]

use crate::{CodeEditor, Document, DocumentKey, Language, testing::*, *};
use gpui::{
    AppContext as _, Entity, EntityInputHandler as _, Modifiers, TestAppContext, VisualTestContext,
    point, px,
};
use std::rc::Rc;

#[gpui::test]
fn a_search_wraps_and_leaves_its_match_selected(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("조회 a\n조회 b\n조회", false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("조회");
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).2, 0..0);
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(&editor, cx).2, 5..7);
    let mut places = vec![];
    for key in ["f3", "f3", "f3", "shift-f3", "shift-f3"] {
        cx.simulate_keystrokes(key);
        places.push(seen(&editor, cx).2.start);
    }
    assert_eq!(places, [10, 0, 5, 0, 10]);
    // A caret that was moved during the search stays.
    cx.simulate_keystrokes("ctrl-f");
    with(&editor, cx, |editor, _, cx| editor.select(4..4, cx)).unwrap();
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(&editor, cx).2, 4..4);
}

#[gpui::test]
fn replacing_all_is_one_step(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("조회 a\n조회 b", false, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("조회");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("저장하기");
    // The fields of the search cut for themselves.
    cx.simulate_keystrokes("shift-left ctrl-x");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("기".into())
    );
    cx.dispatch_action(gpui_component::input::ReplaceAll);
    assert_eq!(seen(&editor, cx).0, "저장하 a\n저장하 b");
    assert_eq!(seen(&editor, cx).1, 1);
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(
        (seen(&editor, cx).0, seen(&editor, cx).1),
        ("조회 a\n조회 b".into(), 2)
    );
}

#[gpui::test]
fn a_match_and_a_line_in_a_fold_are_shown(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    let at = |editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, place| {
        with(editor, cx, |editor, _, cx| editor.select(place..place, cx)).unwrap()
    };
    at(&editor, cx, 28);
    cx.simulate_keystrokes("ctrl-shift-[");
    assert_eq!(folded(&editor, cx), [1]);
    assert_eq!(seen(&editor, cx).2, 25..25);
    cx.simulate_keystrokes("ctrl-shift-]");
    assert!(folded(&editor, cx).is_empty());
    for keys in ["search", "f3", "line"] {
        at(&editor, cx, 0);
        cx.simulate_keystrokes("ctrl-shift-[");
        assert_eq!(folded(&editor, cx), [0], "{keys}");
        match keys {
            "search" => {
                cx.simulate_keystrokes("ctrl-f");
                cx.simulate_input("조회");
            }
            "f3" => cx.simulate_keystrokes("f3"),
            _ => {
                cx.simulate_keystrokes("ctrl-g");
                cx.simulate_input("3");
                cx.simulate_keystrokes("enter");
            }
        }
        assert!(folded(&editor, cx).is_empty(), "{keys}");
        if keys == "search" {
            cx.simulate_keystrokes("escape");
        }
        if keys != "line" {
            assert_eq!(seen(&editor, cx).2, 30..32, "{keys}");
        }
    }
    assert_eq!(seen(&editor, cx).1, 0);
}

#[gpui::test]
fn the_open_search_replaces_the_match_f3_went_to(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a a a", false, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("a");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("b");
    for (keys, after) in [("f3 f3", "a a b"), ("shift-f3", "b a b")] {
        cx.simulate_keystrokes(keys);
        let at = seen(&editor, cx).2;
        cx.dispatch_action(gpui_component::input::ReplaceNext);
        let text = seen(&editor, cx).0;
        assert_eq!(&text[at], "b", "{keys}: {text}");
        if keys == "f3 f3" {
            assert_eq!(text, after);
        }
    }
}

#[gpui::test]
fn a_search_opened_while_composing_waits_for_the_letter(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    compose(&editor, cx, "글");
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "글");
    assert!(with(&editor, cx, |editor, _, cx| {
        editor.state.read(cx).search_session().is_active()
    }));
}

#[gpui::test]
fn a_match_that_f3_selected_and_a_fold_hid_is_shown_again(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("조회");
    cx.simulate_keystrokes("f3 f3");
    assert_eq!(seen(&editor, cx).2, 30..32);
    with(&editor, cx, |editor, _, cx| {
        editor
            .state
            .update(cx, |state, cx| assert!(state.set_folded(0, true, cx)))
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(&editor, cx).2, 30..32);
    assert!(folded(&editor, cx).is_empty());
}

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

fn close(editor: &Editor, cx: &mut VisualTestContext) {
    with(editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| state.close_search(cx))
    });
    cx.run_until_parked();
}

fn is_searching(editor: &Editor, cx: &mut VisualTestContext) -> bool {
    editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).search_session().is_active()
    })
}

/// Clicks along a row above the text, from the right, until it has done something.
fn click_above(
    editor: &Editor,
    up: f32,
    cx: &mut VisualTestContext,
    mut is_done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let bounds = editor.read_with(cx, |editor, cx| editor.state.read(cx).input_bounds());
    let mut at = bounds.top_right() - point(px(2.), px(up));
    while !is_done(cx) {
        assert!(at.x > bounds.left(), "nothing was hit");
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        at.x -= px(4.);
    }
}

#[gpui::test]
fn all_matches_are_those_of_the_text_with_the_letter(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("abcd foo", false, cx);
    search(&editor, cx, "foo");
    put(&editor, cx, &[0..0]);
    compose(&editor, cx, "한");
    cx.simulate_keystrokes("alt-enter");
    cx.run_until_parked();
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "한abcd x");
}

#[gpui::test]
fn a_button_of_the_search_waits_for_the_letter_at_all_carets(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo foo", false, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("foo");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("x");
    focus(&editor, cx);
    // Where the button is.
    let bounds = editor.read_with(cx, |editor, cx| editor.state.read(cx).input_bounds());
    let mut at = bounds.top_right() - point(px(2.), px(20.));
    while seen(&editor, cx).0 == "foo foo" {
        assert!(at.x > bounds.left(), "no button was hit");
        at.x -= px(4.);
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    focus(&editor, cx);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "foo foo");
    cx.simulate_keystrokes("alt-enter");
    cx.run_until_parked();
    compose(&editor, cx, "한");
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "한 한");
}

#[gpui::test]
fn a_letter_of_a_search_stays_out_of_another_editor(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("abc", false, cx);
    let other = cx.update(|window, cx| {
        cx.new(|cx| {
            let document = Document {
                key: DocumentKey {
                    id: "other".into(),
                    ..key()
                },
                text: "abc".into(),
                language: Language::TypeScript,
                read_only: false,
            };
            CodeEditor::new(document, window, cx)
        })
    });
    cx.simulate_keystrokes("ctrl-f");
    let field = field(cx);
    compose_in(&field, cx, "한");
    focus(&other, cx);
    finish(&other, cx, "한");
    assert_eq!(seen(&other, cx).0, "abc");
    // What is typed there counts, the same letter too.
    compose(&other, cx, "한");
    finish(&other, cx, "한");
    assert_eq!(seen(&other, cx).0, "한abc");
    let _ = editor;
}

#[gpui::test]
fn the_button_that_closes_the_search_ends_its_letter(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("abc", false, cx);
    cx.simulate_keystrokes("ctrl-f");
    let field = field(cx);
    compose_in(&field, cx, "한");
    let mut last = 0;
    click_above(&editor, 20., cx, |cx| {
        last += 1;
        !is_searching(&editor, cx) || last > 200
    });
    finish(&editor, cx, "한");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "abc");
    assert!(!is_searching(&editor, cx));
}

#[gpui::test]
fn a_command_of_the_host_forgets_the_match(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("top\nfoo\n", false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("foo");
    cx.run_until_parked();
    with(&editor, cx, |editor, window, cx| {
        editor.run("delete-line", window, cx)
    });
    cx.run_until_parked();
    close(&editor, cx);
    focus(&editor, cx);
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "xfoo\n");
}

#[gpui::test]
fn a_query_of_two_lines_stays_when_a_letter_is_cancelled(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb ab", false, cx);
    put(&editor, cx, &[0..3]);
    cx.simulate_keystrokes("ctrl-h");
    let query = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).search_session().query.to_string()
        })
    };
    assert_eq!(query(cx), "a\nb");
    cx.simulate_keystrokes("tab");
    let replacing = field(cx);
    compose_in(&replacing, cx, "한");
    cx.simulate_keystrokes("tab");
    assert_ne!(field(cx), replacing);
    assert_eq!(query(cx), "a\nb");
}

#[gpui::test]
fn a_selected_match_counts_beside_a_larger_selection(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo foo | foo | foo", false, cx);
    search(&editor, cx, "foo");
    put(&editor, cx, &[0..7, 10..13]);
    cx.simulate_keystrokes("alt-enter");
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "x x | x | foo");
}

fn another(cx: &mut VisualTestContext, text: &str) -> Editor {
    let text = text.to_string();
    cx.update(|window, cx| {
        cx.new(|cx| {
            let document = Document {
                key: DocumentKey {
                    id: "other".into(),
                    ..key()
                },
                text,
                language: Language::TypeScript,
                read_only: false,
            };
            CodeEditor::new(document, window, cx)
        })
    })
}

#[gpui::test]
fn all_matches_stay_selected_when_the_search_closes_after_a_letter(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("abcd foo foo", false, cx);
    search(&editor, cx, "foo");
    put(&editor, cx, &[0..0]);
    compose(&editor, cx, "한");
    cx.simulate_keystrokes("alt-enter");
    cx.run_until_parked();
    close(&editor, cx);
    focus(&editor, cx);
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "한abcd x x");
}

#[gpui::test]
fn a_cancelled_letter_leaves_the_search_at_its_match(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb ab a\nb", false, cx);
    put(&editor, cx, &[0..3]);
    cx.simulate_keystrokes("ctrl-h");
    cx.run_until_parked();
    let current = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            let session = editor.state.read(cx).search_session();
            let at = session.matcher.current_match_index();
            (
                session.query.to_string(),
                session.matcher.matched_ranges()[at].clone(),
            )
        })
    };
    while current(cx).1.start == 0 {
        cx.simulate_keystrokes("enter");
    }
    let second = ("a\nb".to_string(), 7..10);
    assert_eq!(current(cx), second);
    cx.simulate_keystrokes("tab");
    compose_in(&field(cx), cx, "한");
    cx.simulate_keystrokes("tab");
    assert_eq!(current(cx), second);
    // It can be changed again.
    cx.simulate_input("z");
    assert_eq!(
        field(cx).read_with(cx, |field, _| field.value().to_string()),
        "z"
    );
}

#[gpui::test]
fn a_cancelled_letter_leaves_the_search_of_another_editor(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb ab", false, cx);
    let other = another(cx, "abc");
    put(&editor, cx, &[0..3]);
    cx.simulate_keystrokes("ctrl-h");
    cx.run_until_parked();
    let field = field(cx);
    focus(&other, cx);
    compose(&other, cx, "한");
    field.update_in(cx, |field, window, cx| field.focus(window, cx));
    cx.run_until_parked();
    // The other one is not drawn here, so nobody tells it that the focus is gone.
    with(&other, cx, |other, window, cx| {
        other
            .state
            .update(cx, |state, cx| state.unmark_text(window, cx));
        other.end_composition(window, cx);
    });
    cx.run_until_parked();
    let query = editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).search_session().query.to_string()
    });
    assert_eq!(query, "a\nb");
}
