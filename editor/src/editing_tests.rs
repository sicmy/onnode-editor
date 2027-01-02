//! Typing, keys, the mouse and commands on the text.

#![allow(clippy::single_range_in_vec_init)]

use crate::{Version, testing::*, *};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use gpui_component::input::RopeExt as _;
use std::{cell::RefCell, rc::Rc};

#[gpui::test]
fn words_and_lines_are_reached_with_the_keys(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("const 조회 = 1;\n끝", false, cx);
    cx.simulate_keystrokes("ctrl-right ctrl-right");
    let caret = seen(&editor, cx).2;
    assert!(caret == (8..8) || caret == (9..9), "{caret:?}");
    cx.simulate_keystrokes("end shift-home");
    assert_eq!(seen(&editor, cx).2, 0..13);
    cx.simulate_keystrokes("ctrl-end");
    assert_eq!(seen(&editor, cx).2, 15..15);
    cx.simulate_keystrokes("ctrl-shift-home");
    assert_eq!(seen(&editor, cx).2, 0..15);
}

#[gpui::test]
fn the_mouse_selects_and_the_caret_stays_in_sight(cx: &mut TestAppContext) {
    let text = "한글\n".repeat(500);
    let (editor, _, cx) = open(&text, false, cx);
    // Letters have no width in a test, so only the lines tell places apart.
    let row = |cx: &mut VisualTestContext, row| {
        with(&editor, cx, |editor, _, cx| {
            editor.state.read(cx).row_bounds(row).unwrap().center()
        })
    };
    let (from, to) = (row(cx, 1), row(cx, 3));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    let selected = seen(&editor, cx).2;
    assert!(
        (3..=5).contains(&selected.start) && (9..=11).contains(&selected.end),
        "{selected:?}"
    );
    let top = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            editor.state.read(cx).visible_row_range().unwrap()
        })
    };
    assert_eq!(top(cx).start, 0);
    cx.simulate_keystrokes("ctrl-end");
    assert!(top(cx).contains(&499), "{:?}", top(cx));
}

#[gpui::test]
fn enter_goes_on_with_the_indent_and_brackets_come_in_pairs(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("  if (a) {\n  }", false, cx);
    cx.simulate_keystrokes("end enter");
    assert_eq!(seen(&editor, cx).0, "  if (a) {\n    \n  }");
    cx.simulate_input("f(");
    assert_eq!(seen(&editor, cx).0, "  if (a) {\n    f()\n  }");
    // The closing one is typed over.
    cx.simulate_input(") `");
    assert_eq!(seen(&editor, cx).0, "  if (a) {\n    f() ``\n  }");
}

/// The brackets close by themselves in code only, so they show what the parser takes a later line for.
#[gpui::test]
fn a_comment_opened_above_reaches_the_lines_below(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("\nlet a;\n\n*/", false, cx);
    let below = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| editor.select(8..8, cx)).unwrap();
        cx.simulate_input("(");
        let text = seen(&editor, cx).0;
        cx.simulate_keystrokes("ctrl-z");
        text.lines().nth(2).unwrap().to_string()
    };
    assert_eq!(below(cx), "()");
    with(&editor, cx, |editor, _, cx| editor.select(0..0, cx)).unwrap();
    finish(&editor, cx, "/*");
    with(&editor, cx, |editor, _, cx| editor.select(10..10, cx)).unwrap();
    cx.simulate_input("(");
    assert_eq!(seen(&editor, cx).0, "/*\nlet a;\n(\n*/");
}

#[gpui::test]
fn a_line_is_reached_by_its_number(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가\n😀나다\n끝", false, cx);
    for (typed, caret) in [
        ("2", 2),
        ("2:3", 5),
        ("2:99", 6),
        ("99", 7),
        ("x", 7),
        ("0", 7),
    ] {
        cx.simulate_keystrokes("ctrl-g");
        cx.simulate_input(typed);
        cx.simulate_keystrokes("enter");
        assert_eq!(
            seen(&editor, cx),
            ("가\n😀나다\n끝".into(), 0, caret..caret),
            "{typed}"
        );
    }
    cx.simulate_keystrokes("ctrl-g");
    cx.simulate_input("1");
    cx.simulate_keystrokes("escape left");
    assert_eq!(seen(&editor, cx).2, 6..6);
}

#[gpui::test]
fn two_places_are_edited_at_once(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("조회 a\n조회 b", false, cx);
    cx.simulate_keystrokes("ctrl-d ctrl-d");
    cx.simulate_input("저장");
    assert_eq!(seen(&editor, cx).0, "저장 a\n저장 b");
    // The letter that replaced the words is a step of its own, as with one caret.
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "조회 a\n조회 b");
    cx.simulate_keystrokes("escape ctrl-home ctrl-alt-down");
    cx.simulate_input("//");
    assert_eq!(seen(&editor, cx).0, "//조회 a\n//조회 b");
}

/// Whoever asks right after an edit hears what stays true, whatever was replaced and in however many places.
#[gpui::test]
fn the_answer_at_once_is_the_one_that_stays(cx: &mut TestAppContext) {
    let mut seed = 88172645463325252u64;
    let mut next = |count: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % count
    };
    let pieces = ["x\n", "x\n", "  y;\n", "\n", "한;\n", "z", "  "];
    for turn in 0..60 {
        let code: String = (0..2 + next(8)).map(|_| pieces[next(7)]).collect();
        let (editor, _, cx) = open(&code, false, cx);
        let count = code.split('\n').count();
        let marked: Vec<_> = (0..count).filter(|_| next(2) == 0).collect();
        set(&editor, &marked, cx);
        let length = code.encode_utf16().count();
        let mut places: Vec<_> = (0..2 * (1 + next(3))).map(|_| next(length + 1)).collect();
        places.sort();
        places.dedup();
        let edits: Vec<_> = places
            .as_chunks::<2>()
            .0
            .iter()
            .map(|place| {
                let new: String = (0..next(3)).map(|_| pieces[next(7)]).collect();
                change(place[0]..place[1], &new)
            })
            .collect();
        let at_once = with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edits, window, cx).unwrap();
            let all = editor.breakpoints(cx).into_iter();
            all.map(|one| one.line).collect::<Vec<_>>()
        });
        cx.run_until_parked();
        let later = lines(&editor, cx);
        assert_eq!(at_once, later, "{turn}: {code:?} {marked:?} {edits:?}");
    }
}

/// Opened before the host has answered, the list says there are none. That is not to stay when there are.
#[gpui::test]
fn an_empty_list_does_not_outlast_the_answer(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\nlet b;", false, cx);
    let host = Rc::new(Answers(RefCell::new(Vec::new())));
    let given = host.clone();
    editor.update(cx, |editor, cx| editor.set_language_host(Some(given), cx));
    rest(cx);
    cx.simulate_keystrokes("ctrl-k ctrl-l");
    assert!(editor.read_with(cx, |editor, _| editor.fixes.is_some()));
    editor.update(cx, |editor, cx| {
        let lens = Lens {
            range: 0..6,
            title: "one".into(),
            id: "one".into(),
        };
        let found = crate::lenses::placed(&editor.parts, vec![lens]).unwrap();
        editor.set_lenses(found, cx);
    });
    assert!(editor.read_with(cx, |editor, _| editor.fixes.is_none()));
}

/// The lenses are out of date when the list is opened, and then the host says the same of the new text.
#[gpui::test]
fn an_empty_list_does_not_outlast_the_same_answer(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\nlet b;", false, cx);
    let lens = Lens {
        range: 0..6,
        title: "one".into(),
        id: "one".into(),
    };
    let host = Rc::new(Answers(RefCell::new(vec![lens.clone()])));
    editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
    rest(cx);
    with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(&key, version, &[change(13..13, " ")], window, cx)
            .unwrap();
        editor.show_lenses(window, cx);
        assert!(
            editor
                .fixes
                .as_ref()
                .is_some_and(|list| list.found.is_empty())
        );
        let found = crate::lenses::placed(&editor.parts, vec![lens]).unwrap();
        editor.set_lenses(found, cx);
        assert!(editor.fixes.is_none());
    });
}

/// The library leaves a caret at every edit, also where two of them touch, and comes back to them when it is done again.
#[gpui::test]
fn edits_that_touch_keep_their_carets(cx: &mut TestAppContext) {
    type Case = (
        &'static [(std::ops::Range<usize>, &'static str)],
        &'static str,
        &'static [usize],
    );
    let cases: &[Case] = &[
        (&[(0..1, "XY"), (1..2, "Z")], "XYZ", &[2, 3]),
        (&[(0..1, ""), (1..1, "Z")], "Zb", &[0, 1]),
        (&[(0..1, "XY"), (1..2, "")], "XY", &[2]),
        (&[(0..1, ""), (1..2, "")], "", &[0]),
    ];
    for (edits, wanted, carets) in cases {
        let (editor, _, cx) = open("ab", false, cx);
        let changes: Vec<_> = edits
            .iter()
            .map(|(at, new)| change(at.clone(), new))
            .collect();
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &changes, window, cx).unwrap();
        });
        cx.run_until_parked();
        let seen = |cx: &mut gpui::VisualTestContext| {
            editor.read_with(cx, |editor, cx| {
                let state = editor.state.read(cx);
                let all = state.selections().into_iter();
                let mut all: Vec<_> = all.map(|one| one.0.end).collect();
                all.sort();
                (state.text().to_string(), all)
            })
        };
        let wanted = (wanted.to_string(), carets.to_vec());
        assert_eq!(seen(cx), wanted, "{edits:?}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), "ab", "{edits:?}");
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(seen(cx), wanted, "again {edits:?}");
    }
}

/// Only what is taken away is joined, for then no place between two edits is lost.
#[test]
fn only_deletions_that_touch_are_joined() {
    let edits = |all: &[(std::ops::Range<usize>, &str)]| {
        let all = all.iter().map(|(at, new)| (at.clone(), new.to_string()));
        all.collect::<Vec<_>>()
    };
    let same = [
        (0..1, "XY"),
        (1..2, "Z"),
        (2..3, ""),
        (3..3, "a"),
        (3..3, "b"),
        (3..4, ""),
        (5..6, ""),
    ];
    assert_eq!(crate::fixes::joined(edits(&same)), edits(&same));
    let gone = [(0..1, ""), (1..2, ""), (2..4, ""), (5..6, "")];
    assert_eq!(
        crate::fixes::joined(edits(&gone)),
        edits(&[(0..4, ""), (5..6, "")])
    );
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

#[gpui::test]
fn the_host_reads_every_caret_in_the_order_of_the_text(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a한\nb😀", false, cx);
    assert_eq!(
        with(&editor, cx, |editor, _, cx| editor.selections(cx)),
        [0..0]
    );
    // The one that was added last is not the first in the text.
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            state.set_selections(vec![(6..10, true), (1..4, false)], cx)
        })
    });
    let all = with(&editor, cx, |editor, _, cx| {
        (editor.selections(cx), editor.selection(cx))
    });
    assert_eq!(all, (vec![1..2, 4..6], 4..6));
}
