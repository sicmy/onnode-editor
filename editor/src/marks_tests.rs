//! Places the host has marked, and how they stay with their letters.

#![allow(clippy::single_range_in_vec_init)]

use crate::{CodeEditor, Document, DocumentKey, Language, testing::*, *};
use gpui::{Context, Entity, EntityInputHandler as _, TestAppContext, VisualTestContext, Window};
use std::ops::Range;

#[gpui::test]
fn a_mark_follows_letters_that_are_composed(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가 나", false, cx);
    with(&editor, cx, |editor, _, cx| editor.select(2..3, cx)).unwrap();
    let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
    cx.simulate_keystrokes("home");
    compose(&editor, cx, "ㅎ");
    compose(&editor, cx, "한");
    assert!(!with(&editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx)));
    finish(&editor, cx, "한");
    compose(&editor, cx, "ㄱ");
    cx.simulate_keystrokes("escape");
    assert!(with(&editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx)));
    assert_eq!(seen(&editor, cx), ("한가 나".into(), 1, 3..4));
    // Its text is another one.
    cx.simulate_input("x");
    assert!(!with(&editor, cx, |editor, _, _| editor.has_mark(mark)));
}

/// Marks a range, does something, and gives what the mark stands for then.
fn marked_through(
    text: &str,
    range: Range<usize>,
    cx: &mut TestAppContext,
    act: impl FnOnce(&Entity<CodeEditor>, &mut VisualTestContext),
) -> Option<(String, Range<usize>)> {
    let (editor, _, cx) = open(text, false, cx);
    with(&editor, cx, |editor, _, cx| editor.select(range, cx)).unwrap();
    let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
    act(&editor, cx);
    let there = with(&editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx));
    let (text, _, range) = seen(&editor, cx);
    there.then_some((text, range))
}

fn select(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, range: Range<usize>) {
    with(editor, cx, |editor, _, cx| editor.select(range, cx)).unwrap();
}

#[gpui::test]
fn a_mark_follows_a_composition_that_is_taken_back(cx: &mut TestAppContext) {
    // The library deletes the selection and tells nobody.
    let found = marked_through("abcde", 3..4, cx, |editor, cx| {
        select(editor, cx, 0..2);
        compose(editor, cx, "ㅎ");
        compose(editor, cx, "");
    });
    assert_eq!(found, Some(("cde".into(), 1..2)));
    let found = marked_through("abcde", 3..4, cx, |editor, cx| {
        select(editor, cx, 0..2);
        compose(editor, cx, "ㅎ");
        compose(editor, cx, "");
        cx.simulate_input("dd");
        cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
    });
    assert_eq!(found, Some(("abcde".into(), 3..4)));
}

#[gpui::test]
fn a_mark_stays_with_its_letter_among_equal_ones(cx: &mut TestAppContext) {
    let put = |at: usize| {
        move |editor: &Entity<CodeEditor>, cx: &mut VisualTestContext| {
            select(editor, cx, at..at);
            compose(editor, cx, "ㄱ");
            compose(editor, cx, "가");
            finish(editor, cx, "가");
        }
    };
    let found = marked_through("가나", 0..1, cx, put(0));
    assert_eq!(found, Some(("가가나".into(), 1..2)));
    let found = marked_through("가가가", 1..2, cx, put(1));
    assert_eq!(found, Some(("가가가가".into(), 2..3)));
    let found = marked_through("가가가", 1..2, cx, put(2));
    assert_eq!(found, Some(("가가가가".into(), 1..2)));
    let found = marked_through("가나", 0..1, cx, |editor, cx| {
        put(0)(editor, cx);
        cx.simulate_keystrokes("ctrl-z");
    });
    assert_eq!(found, Some(("가나".into(), 0..1)));
    // A letter in the place of an equal one, and one that is ended by a command.
    let found = marked_through("가가나", 1..2, cx, |editor, cx| {
        select(editor, cx, 0..1);
        compose(editor, cx, "가");
        with(editor, cx, |editor, window, cx| {
            editor.commit_composition(window, cx)
        });
    });
    assert_eq!(found, Some(("가가나".into(), 1..2)));
}

#[gpui::test]
fn a_mark_shows_its_line_where_it_was_whatever_is_folded(cx: &mut TestAppContext) {
    let block = |name: &str| format!("function {name}() {{\n{}}}\n", "  x;\n".repeat(30));
    let text = format!("{}{}{}", block("a"), block("b"), "y;\n".repeat(80));
    let (editor, _, cx) = open(&text, false, cx);
    cx.run_until_parked();
    let fold = |cx: &mut VisualTestContext, line, on| {
        with(&editor, cx, |editor, _, cx| {
            editor
                .state
                .update(cx, |state, cx| assert!(state.set_folded(line, on, cx)))
        });
        cx.run_until_parked();
    };
    let top = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        with(&editor, cx, |editor, window, cx| {
            let at = editor.selection(cx).start;
            let bounds = editor.bounds_for_range(at..at, Default::default(), window, cx);
            bounds.map(|bounds| f32::from(bounds.top()))
        })
    };
    // Below the blocks, and within the second one.
    for (byte, inside) in [
        (text.len() - 90, false),
        (text.find("b()").unwrap() + 60, true),
    ] {
        select(&editor, cx, byte..byte);
        cx.run_until_parked();
        let seen_at = top(cx);
        assert!(seen_at.is_some());
        let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
        select(&editor, cx, 0..0);
        fold(cx, 0, true);
        if inside {
            fold(cx, 32, true);
        }
        assert!(with(&editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx)));
        assert_eq!(top(cx), seen_at, "{inside}");
        fold(cx, 0, false);
        select(&editor, cx, 0..0);
        assert!(with(&editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx)));
        assert_eq!(top(cx), seen_at, "{inside}");
    }
}

/// What is selected at the mark, once everything has been heard of.
fn at_mark(
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
    mark: crate::MarkId,
) -> Option<String> {
    cx.run_until_parked();
    let there = with(editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx));
    there.then(|| {
        with(editor, cx, |editor, _, cx| {
            let state = editor.state.read(cx);
            let range = state.selected_range();
            format!("{}|{}", range.start, state.text().slice(range.clone()))
        })
    })
}

#[gpui::test]
fn a_mark_between_the_places_of_a_snippet_stays(cx: &mut TestAppContext) {
    for (snippet, end) in [("${1:a}${2:M}$1", "3|M"), ("$1.${1:a}${2:M}$1.$1", "7|M")] {
        for finished in [true, false] {
            let (editor, _, cx) = open("", false, cx);
            with(&editor, cx, |editor, window, cx| {
                let version = editor.snapshot(cx).unwrap().version;
                editor
                    .insert_snippet(&key(), version, &change(0..0, snippet), window, cx)
                    .unwrap();
            });
            cx.simulate_keystrokes("tab");
            let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
            cx.simulate_keystrokes("shift-tab");
            compose(&editor, cx, "ㅎ");
            if finished {
                finish(&editor, cx, "한");
                assert_eq!(
                    at_mark(&editor, cx, mark).as_deref(),
                    Some(end),
                    "{snippet}"
                );
            } else {
                with(&editor, cx, |editor, window, cx| {
                    editor.cancel_composition(window, cx)
                });
                let found = at_mark(&editor, cx, mark);
                assert!(
                    found.is_some_and(|found| found.ends_with("|M")),
                    "{snippet}"
                );
            }
        }
    }
}

#[gpui::test]
fn a_mark_is_of_the_text_it_was_made_in(cx: &mut TestAppContext) {
    let insert =
        |editor: &mut CodeEditor, text: &str, window: &mut Window, cx: &mut Context<CodeEditor>| {
            let version = editor.snapshot(cx).unwrap().version;
            editor
                .edit(&key(), version, &[change(0..0, text)], window, cx)
                .unwrap();
        };
    // All of it before anybody hears of the edits.
    let (editor, _, cx) = open("abc", false, cx);
    let (first, second) = editor.update_in(cx, |editor, window, cx| {
        editor.select(1..2, cx).unwrap();
        let first = editor.mark(cx);
        insert(editor, "X", window, cx);
        editor.select(2..3, cx).unwrap();
        let second = editor.mark(cx);
        insert(editor, "YZ", window, cx);
        editor.select(0..0, cx).unwrap();
        // The way there waits for the edit to be told of.
        assert!(editor.go_to_mark(first, cx));
        (first, second)
    });
    assert_eq!(seen(&editor, cx).2, 4..5);
    assert_eq!(at_mark(&editor, cx, first).as_deref(), Some("4|b"));
    assert_eq!(at_mark(&editor, cx, second).as_deref(), Some("4|b"));
    // An edit, a letter, another edit and another letter.
    editor.update_in(cx, |editor, window, cx| {
        for _ in 0..2 {
            insert(editor, "가", window, cx);
            editor.select(0..0, cx).unwrap();
            editor.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
            editor.replace_and_mark_text_in_range(None, "가", None, window, cx);
            editor.commit_composition(window, cx);
        }
    });
    assert_eq!(at_mark(&editor, cx, first).as_deref(), Some("16|b"));
    // Another document with the same words has none of them, and has its own.
    let own = editor.update_in(cx, |editor, window, cx| {
        insert(editor, "가", window, cx);
        let snapshot = editor.snapshot(cx).unwrap();
        editor.mark_saved(&snapshot, cx).unwrap();
        let document = Document {
            key: DocumentKey {
                id: "A".into(),
                generation: 2,
            },
            text: "abc".into(),
            language: Language::TypeScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap();
        editor.select(1..2, cx).unwrap();
        editor.mark(cx)
    });
    assert_eq!(at_mark(&editor, cx, first), None);
    assert_eq!(at_mark(&editor, cx, own).as_deref(), Some("1|b"));
}

#[gpui::test]
fn a_letter_that_is_taken_back_leaves_nothing_to_guess(cx: &mut TestAppContext) {
    // The same letter pasted right after.
    let found = marked_through("가나", 0..1, cx, |editor, cx| {
        select(editor, cx, 0..0);
        compose(editor, cx, "ㅎ");
        compose(editor, cx, "");
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("가".into()));
        cx.simulate_keystrokes("ctrl-v");
    });
    assert_eq!(found, Some(("가가나".into(), 1..2)));
    let found = marked_through("가나다", 0..1, cx, |editor, cx| {
        select(editor, cx, 1..2);
        compose(editor, cx, "ㅎ");
        compose(editor, cx, "");
        select(editor, cx, 0..0);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("가".into()));
        cx.simulate_keystrokes("ctrl-v");
    });
    assert_eq!(found, Some(("가가다".into(), 1..2)));
    // Places between the selections that go.
    for by_platform in [true, false] {
        let found = marked_through("aXbYcZd", 3..4, cx, |editor, cx| {
            with(editor, cx, |editor, _, cx| {
                let places = [0..1, 2..3, 4..5, 6..7].map(|range| (range, false));
                editor
                    .state
                    .update(cx, |state, cx| state.set_selections(places.into(), cx))
            });
            compose(editor, cx, "ㅎ");
            match by_platform {
                true => compose(editor, cx, ""),
                false => with(editor, cx, |editor, window, cx| {
                    editor.cancel_composition(window, cx)
                }),
            }
        });
        assert_eq!(found, Some(("XYZ".into(), 1..2)));
    }
}

#[gpui::test]
fn a_letter_put_in_the_place_of_the_same_one_leaves_nothing_to_guess(cx: &mut TestAppContext) {
    // The library tells of nothing here, for the text is as before.
    for by_platform in [true, false] {
        let found = marked_through("가가나", 1..2, cx, |editor, cx| {
            select(editor, cx, 0..1);
            compose(editor, cx, "가");
            with(editor, cx, |editor, window, cx| match by_platform {
                true => editor.unmark_text(window, cx),
                false => editor.commit_composition(window, cx),
            });
            select(editor, cx, 0..0);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("가".into()));
            cx.simulate_keystrokes("ctrl-v");
        });
        assert_eq!(found, Some(("가가가나".into(), 2..3)));
    }
}

#[gpui::test]
fn a_mark_is_gone_to_right_after_an_edit(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가나", false, cx);
    let mark = editor.update_in(cx, |editor, window, cx| {
        editor.select(0..1, cx).unwrap();
        let mark = editor.mark(cx);
        let version = editor.snapshot(cx).unwrap().version;
        let edit = change(0..0, "가");
        editor.edit(&key(), version, &[edit], window, cx).unwrap();
        assert!(editor.go_to_mark(mark, cx));
        mark
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).2, 1..2);
    // What it stood for goes in the same update.
    editor.update_in(cx, |editor, window, cx| {
        let version = editor.snapshot(cx).unwrap().version;
        let edit = change(0..3, "");
        editor.edit(&key(), version, &[edit], window, cx).unwrap();
        editor.go_to_mark(mark, cx);
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).2, 0..0);
    assert!(!with(&editor, cx, |editor, _, _| editor.has_mark(mark)));
}

#[gpui::test]
fn a_mark_among_far_or_equal_places_of_a_snippet_stays(cx: &mut TestAppContext) {
    let far = "x".repeat(2100);
    let cases = [
        // Far apart, and with the letter that is typed between the places.
        (["${1:a}-$1", &far, "${2:M}", &far, "$1"].concat(), "M"),
        ("${1:나}$1${2:한}$1$1".to_string(), "한"),
        ("$1${1:나}${2:한}$1한$1".to_string(), "한"),
    ];
    for (snippet, name) in cases {
        for end in 0..4 {
            let (editor, _, cx) = open("", false, cx);
            with(&editor, cx, |editor, window, cx| {
                let version = editor.snapshot(cx).unwrap().version;
                let snippet = change(0..0, &snippet);
                editor
                    .insert_snippet(&key(), version, &snippet, window, cx)
                    .unwrap();
            });
            cx.simulate_keystrokes("tab");
            let (mark, before) = with(&editor, cx, |editor, _, cx| {
                let state = editor.state.read(cx);
                let (text, at) = (state.text().to_string(), state.selected_range().start);
                (editor.mark(cx), text[..at].to_string())
            });
            cx.simulate_keystrokes("shift-tab");
            compose(&editor, cx, "ㅎ");
            compose(&editor, cx, "한");
            let letter = with(&editor, cx, |editor, window, cx| {
                match end {
                    0 => editor.replace_text_in_range(None, "한", window, cx),
                    1 => editor.unmark_text(window, cx),
                    2 => editor.commit_composition(window, cx),
                    _ => editor.cancel_composition(window, cx),
                }
                if end < 3 { "한" } else { "" }
            });
            // Only the places of the first field are before it, and their letters are nowhere else there.
            let before = before.replace(['a', '나'], letter);
            let expected = format!("{}|{name}", before.len());
            assert_eq!(at_mark(&editor, cx, mark), Some(expected), "{end}");
        }
    }
}

#[gpui::test]
fn a_mark_stays_when_a_caret_and_a_selection_are_cancelled(cx: &mut TestAppContext) {
    for by_platform in [true, false] {
        let found = marked_through("Xyaa", 3..4, cx, |editor, cx| {
            with(editor, cx, |editor, _, cx| {
                let places = vec![(0..0, false), (2..3, false)];
                editor
                    .state
                    .update(cx, |state, cx| state.set_selections(places, cx))
            });
            compose(editor, cx, "ㅎ");
            with(editor, cx, |editor, window, cx| match by_platform {
                true => editor.replace_and_mark_text_in_range(None, "", None, window, cx),
                false => editor.cancel_composition(window, cx),
            });
        });
        assert_eq!(found, Some(("Xya".into(), 2..3)));
    }
}

#[gpui::test]
fn a_mark_that_is_forgotten_on_the_way_is_still_gone_to(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가나", false, cx);
    // As a host does that goes back: there, and then the mark has served.
    let mark = editor.update_in(cx, |editor, window, cx| {
        editor.select(0..1, cx).unwrap();
        let mark = editor.mark(cx);
        let version = editor.snapshot(cx).unwrap().version;
        let edit = change(0..0, "가");
        editor.edit(&key(), version, &[edit], window, cx).unwrap();
        assert!(editor.go_to_mark(mark, cx));
        editor.forget_mark(mark);
        assert!(!editor.has_mark(mark));
        assert!(!editor.go_to_mark(mark, cx));
        mark
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).2, 1..2);
    assert_eq!(at_mark(&editor, cx, mark), None);
    assert!(with(&editor, cx, |editor, _, _| editor.marks.is_empty()));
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
fn a_mark_over_a_letter_is_part_of_the_name(cx: &mut TestAppContext) {
    let text = "const cafe\u{301} = 1;\nconst cafe = 2;\ncafe\u{301};";
    let (editor, _, cx) = open(text, false, cx);
    let found = editor.read_with(cx, |editor, _| {
        crate::occurrences::same_words(&editor.parts, 8).len()
    });
    assert_eq!(found, 2);
}
