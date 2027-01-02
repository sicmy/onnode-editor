//! What a review of the whole of 0.4.0 has found.

#![allow(clippy::single_range_in_vec_init)]

use crate::{tests::*, *};
use gpui::{
    AppContext as _, Entity, EntityInputHandler as _, Focusable as _, Modifiers, TestAppContext,
    VisualTestContext, point, px,
};
use gpui_component::{
    WindowExt as _,
    input::{AnyInputState, InputState, RopeExt as _},
};
use std::{ops::Range, time::Instant};

type Editor = Entity<CodeEditor>;

fn put(editor: &Editor, cx: &mut VisualTestContext, places: &[Range<usize>]) {
    let places = places.iter().map(|range| (range.clone(), false)).collect();
    with(editor, cx, |editor, _, cx| {
        (editor.state).update(cx, |state, cx| state.set_selections(places, cx));
        editor.sync(cx);
    });
}

fn focus(editor: &Editor, cx: &mut VisualTestContext) {
    with(editor, cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx)
    });
    cx.run_until_parked();
}

/// Looks for it, and goes back to the text. The search stays open.
fn search(editor: &Editor, cx: &mut VisualTestContext, query: &str) {
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input(query);
    focus(editor, cx);
}

fn field(cx: &mut VisualTestContext) -> Entity<InputState> {
    match cx.update(|window, cx| window.focused_input(cx)) {
        Some(AnyInputState::Input(field)) => field,
        _ => panic!("no field"),
    }
}

fn compose_in(field: &Entity<InputState>, cx: &mut VisualTestContext, letter: &str) {
    field.update_in(cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, letter, None, window, cx)
    });
    cx.run_until_parked();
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
fn marks_that_share_a_letter_are_left(cx: &mut TestAppContext) {
    let text = "const s = '/* 한 */* 한 */';";
    let (editor, _, cx) = open(text, false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_margin(true, cx);
        let first = Breakpoint {
            line: 0,
            state: BreakpointState::Set,
        };
        let version = editor.version();
        (editor.set_breakpoints(&key(), version, &[first], cx)).unwrap();
    });
    let places: Vec<_> = text.match_indices('한').map(|(at, _)| at..at + 3).collect();
    put(&editor, cx, &places);
    cx.simulate_keystrokes("shift-alt-a");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, text);
    let now = editor.read_with(cx, |editor, cx| editor.state.read(cx).selections());
    let now: Vec<_> = now.into_iter().map(|(range, _)| range).collect();
    assert_eq!(now, places);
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

#[gpui::test]
fn a_comment_behind_a_slash_is_refused(cx: &mut TestAppContext) {
    for (text, place) in [
        ("x /2; run();", 3..4),
        ("x /2; run();", 3..3),
        ("/abc/.test(s); run();", 1..4),
    ] {
        let (editor, _, cx) = open(text, false, cx);
        put(&editor, cx, &[place]);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(seen(&editor, cx).0, text);
    }
}

#[gpui::test]
fn a_caret_below_the_window_does_not_move_it(cx: &mut TestAppContext) {
    let text = format!(
        "function f() {{\n{}}}\n{}",
        "  a;\n".repeat(400),
        "b;\n".repeat(600)
    );
    let (editor, _, cx) = open(&text, false, cx);
    cx.simulate_keystrokes("ctrl-k ctrl-0");
    let below = with(&editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        let height = state.text_bounds().unwrap().size.height;
        402 + (height / state.line_height().unwrap()) as usize + 5
    });
    with(&editor, cx, |editor, _, cx| {
        let text = editor.state.read(cx).text().clone();
        let at = text.offset_to_offset_utf16(text.line_start_offset(below));
        editor.select(at..at, cx).unwrap();
        (editor.state).update(cx, |state, cx| {
            state.set_scroll_offset(point(px(0.), px(0.)), cx)
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-k ctrl-j");
    cx.run_until_parked();
    let top = editor.read_with(cx, |editor, cx| editor.state.read(cx).scroll_offset().y);
    assert_eq!(top, px(0.));
}

/// Each of these took time by the square of the number of places.
#[gpui::test]
fn many_places_take_little_time(cx: &mut TestAppContext) {
    let mut took = Vec::new();
    let (editor, _, cx) = open(&"foo\n".repeat(20_000), false, cx);
    let places: Vec<_> = (0..20_000).map(|at| at * 4..at * 4 + 3).collect();
    put(&editor, cx, &places);
    compose(&editor, cx, "한");
    let started = Instant::now();
    finish(&editor, cx, "한");
    took.push(("letter", started.elapsed()));
    assert_eq!(seen(&editor, cx).0, "한\n".repeat(20_000));

    let line = "한foo();".repeat(20_000);
    let text = format!("foo\nfunction f() {{\n{line}\n}}\n");
    let (editor, _, cx) = open(&text, false, cx);
    search(&editor, cx, "foo");
    cx.simulate_keystrokes("ctrl-k ctrl-0");
    let started = Instant::now();
    cx.simulate_keystrokes("alt-enter");
    took.push(("fold", started.elapsed()));

    let text = format!(
        "/* {} */",
        "token one two three four five six\n".repeat(10_000)
    );
    let (editor, _, cx) = open(&text, false, cx);
    cx.run_until_parked();
    let places = text.match_indices("token").map(|(at, _)| at..at + 5);
    put(&editor, cx, &places.collect::<Vec<_>>());
    let started = Instant::now();
    cx.simulate_keystrokes("shift-alt-a");
    took.push(("comment", started.elapsed()));
    assert!(seen(&editor, cx).0.starts_with("token"));
    // About a second now, and a minute and a half before.
    let all: std::time::Duration = took.iter().map(|(_, took)| *took).sum();
    assert!(all.as_secs() < 30, "{took:?}");
}

#[gpui::test]
fn a_mark_over_a_letter_is_part_of_the_name(cx: &mut TestAppContext) {
    let text = "const cafe\u{301} = 1;\nconst cafe = 2;\ncafe\u{301};";
    let (editor, _, cx) = open(text, false, cx);
    let found = editor.read_with(cx, |editor, _| {
        crate::occurrences::same_words(&editor.parts, 8).len()
    });
    assert_eq!(found, 2);
}

#[gpui::test]
fn a_message_goes_when_its_finding_is_a_hint_now(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("abc", false, cx);
    let tell = |id, found: Diagnostic, cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            (editor.set_diagnostics(&key(), Version(0), id, &[found], cx)).unwrap()
        })
    };
    let shown = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).diagnostic_popover().is_some()
        })
    };
    tell(1, Diagnostic::new(0..3, Severity::Error, "m"), cx);
    cx.simulate_keystrokes("f8");
    assert!(shown(cx));
    tell(
        2,
        Diagnostic::new(0..3, Severity::Hint, "m").unnecessary(),
        cx,
    );
    assert!(!shown(cx));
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

fn snippet(editor: &Editor, cx: &mut VisualTestContext, text: &str) {
    with(editor, cx, |editor, window, cx| {
        let version = editor.snapshot(cx).unwrap().version;
        (editor.insert_snippet(&key(), version, &change(0..0, text), window, cx)).unwrap()
    });
}

fn commit(editor: &Editor, cx: &mut VisualTestContext) {
    with(editor, cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
}

#[gpui::test]
fn repeated_fields_of_any_length_take_the_letter_once(cx: &mut TestAppContext) {
    for is_told in [true, false] {
        let (editor, _, cx) = open("", false, cx);
        snippet(&editor, cx, "f(${1:a}, ${1:b}, ${1:ccccc})$0");
        let before = seen(&editor, cx).0;
        compose(&editor, cx, "한");
        match is_told {
            true => finish(&editor, cx, "한"),
            false => commit(&editor, cx),
        }
        assert_eq!(seen(&editor, cx).0, "f(한, 한, 한)", "{is_told}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, before);
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(seen(&editor, cx).0, "f(한, 한, 한)");
    }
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

#[gpui::test]
fn a_cut_of_fields_that_touch_leaves_the_snippet(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    snippet(&editor, cx, "f(${1:a}${1:b}, ${2:next})$0");
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(seen(&editor, cx).0, "f(, next)");
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).2, 4..8);
}

#[gpui::test]
fn a_caret_far_down_a_wrapped_line_does_not_move_the_window(cx: &mut TestAppContext) {
    let text = format!(
        "function f() {{\n{}}}\n{}",
        "  a;\n".repeat(400),
        "word ".repeat(4_000)
    );
    let (editor, _, cx) = open(&text, false, cx);
    with(&editor, cx, |editor, window, cx| {
        editor.set_soft_wrap(true, window, cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-k ctrl-0");
    cx.run_until_parked();
    with(&editor, cx, |editor, _, cx| {
        editor.select(text.len()..text.len(), cx).unwrap();
        (editor.state).update(cx, |state, cx| {
            state.set_scroll_offset(point(px(0.), px(0.)), cx)
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-k ctrl-j");
    cx.run_until_parked();
    let top = editor.read_with(cx, |editor, cx| editor.state.read(cx).scroll_offset().y);
    assert_eq!(top, px(0.));
}

#[gpui::test]
fn a_slash_that_is_no_code_is_no_hindrance(cx: &mut TestAppContext) {
    for (text, place, after) in [
        ("/* n */run();", 7..13, "/* n *//* run(); */"),
        ("const s = 'a/b';", 13..14, "const s = 'a//* b */';"),
    ] {
        let (editor, _, cx) = open(text, false, cx);
        put(&editor, cx, &[place]);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(seen(&editor, cx).0, after);
    }
}

/// Alt is held for many keys, and in Monaco the pointer over the text stays as it is.
#[gpui::test]
fn the_pointer_stays_the_one_for_text_while_alt_is_held(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo foo", false, cx);
    let pointer = |cx: &mut VisualTestContext| {
        cx.run_until_parked();

        // Not through the window, which would be missing in there.
        TestAppContext::update(cx, |cx| cx.debug_state())["windows"][0]["cursor_style"].clone()
    };
    let bounds = editor.read_with(cx, |editor, cx| editor.state.read(cx).text_bounds());
    cx.simulate_mouse_move(bounds.unwrap().center(), None, Modifiers::default());
    let usual = pointer(cx);
    assert!(!usual.is_null());
    cx.simulate_modifiers_change(Modifiers::alt());
    assert_eq!(pointer(cx), usual);
}
