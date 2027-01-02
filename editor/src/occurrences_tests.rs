//! The places of the name at the caret, the marks beside the scrollbar, and all folds at once.

#![allow(clippy::single_range_in_vec_init)]

use crate::{testing::*, *};
use gpui::{
    App, AppContext as _, BorrowAppContext as _, Entity, Task, TestAppContext, VisualTestContext,
};
use gpui_component::input::{DocumentHighlightProvider as _, RopeExt as _};
use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

/// What the library gets to draw for the caret at the byte `at`.
fn places(editor: &Entity<CodeEditor>, at: usize, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    let (task, text) = with(editor, cx, |editor, window, cx| {
        editor
            .state
            .update(cx, |state, cx| state.set_selected_range(at..at, cx));
        editor.sync(cx);
        let text = editor.state.read(cx).text().clone();
        let asked = asked::Asked::new(cx.weak_entity());
        let (asked, given) = (Rc::new(asked), text.clone());
        let task = cx.spawn_in(window, async move |_, cx| {
            let task = cx.update(|window, cx| asked.document_highlights(&given, at, window, cx));
            task.unwrap().await.unwrap()
        });
        (task, text)
    });
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    let found = cx.foreground_executor().block_test(task).into_iter();
    let found = found.map(|one| {
        text.position_to_offset(&one.range.start)..text.position_to_offset(&one.range.end)
    });
    found.collect()
}

#[gpui::test]
fn without_an_answer_the_same_whole_words_are_shown(cx: &mut TestAppContext) {
    let text = "값 😀 값들 값;\n$a a $a";
    let (editor, _, cx) = open(text, false, cx);
    let all = |word: &str, skip: &[usize]| -> Vec<_> {
        let found = text.match_indices(word).enumerate();
        let found = found.filter(|(index, _)| !skip.contains(index));
        found.map(|(_, (at, word))| at..at + word.len()).collect()
    };
    assert_eq!(places(&editor, 0, cx), all("값", &[1]));
    assert_eq!(places(&editor, 3, cx), all("값", &[1]));
    let a = text.find("$a").unwrap();
    assert_eq!(places(&editor, a + 1, cx), all("$a", &[]));
    assert!(places(&editor, text.find(';').unwrap() + 1, cx).is_empty());
}

#[gpui::test]
fn a_word_of_a_script_is_not_looked_for_in_the_page(cx: &mut TestAppContext) {
    let text = "<p>a</p><script>a; a</script>";
    let (editor, _, cx) = open_as(Language::Html, text, false, cx);
    assert_eq!(places(&editor, 16, cx), [16..17, 19..20]);
    assert_eq!(places(&editor, 3, cx), [3..4]);
}

#[derive(Default)]
struct Names(RefCell<Option<Vec<Highlight>>>);

impl LanguageHost for Names {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }

    fn highlights(&self, _: Request, _: &mut App) -> Answer<Vec<Highlight>> {
        Task::ready(Ok(self.0.borrow().clone()))
    }
}

#[gpui::test]
fn the_host_knows_which_names_are_the_same(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가 a a a", false, cx);
    let host = Rc::new(Names::default());
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx)
    });
    assert_eq!(places(&editor, 4, cx), [4..5, 6..7, 8..9]);
    *host.0.borrow_mut() = Some(vec![Highlight::new(2..3).write(), Highlight::new(6..7)]);
    assert_eq!(places(&editor, 4, cx), [4..5, 8..9]);
    *host.0.borrow_mut() = Some(Vec::new());
    assert!(places(&editor, 4, cx).is_empty());
}

fn marks(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    editor.read_with(cx, |editor, cx| {
        let marks = editor.problems.marks.as_ref();
        marks.map_or(Vec::new(), |marks| marks.get_ranges(cx))
    })
}

#[gpui::test]
fn what_is_to_be_mended_is_marked_beside_the_scrollbar(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("한글 b c d", false, cx);
    let found = [
        Diagnostic::new(0..2, Severity::Error, "1"),
        Diagnostic::new(3..4, Severity::Warning, "2").deprecated(),
        Diagnostic::new(5..6, Severity::Hint, "3").unnecessary(),
        Diagnostic::new(7..8, Severity::Information, "4"),
    ];
    let set = |id, found: &[Diagnostic], cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let version = editor.version();
            editor.set_diagnostics(&key(), version, id, found, cx)
        })
        .unwrap()
    };
    set(1, &found, cx);
    // The worst one is painted last.
    assert_eq!(marks(&editor, cx), [11..12, 7..8, 0..6]);
    let tags = editor.read_with(cx, |editor, cx| {
        let found = editor.state.read(cx).diagnostics().unwrap();
        let tags = found
            .iter()
            .map(|one| one.tags.as_ref().map_or(0, Vec::len));
        tags.collect::<Vec<_>>()
    });
    assert_eq!(tags, [0, 1, 1, 0]);
    // What is only faded is nothing to go to.
    for caret in [3, 7, 0] {
        cx.simulate_keystrokes("f8");
        assert_eq!(seen(&editor, cx).2, caret..caret);
    }
    set(2, &[], cx);
    assert!(marks(&editor, cx).is_empty());
    set(3, &found[..1], cx);
    cx.simulate_input("x");
    assert!(marks(&editor, cx).is_empty());
}

#[gpui::test]
fn all_blocks_are_folded_and_opened_at_once(cx: &mut TestAppContext) {
    let text = "function f() {\n  if (a) {\n    b;\n  }\n}\nfunction g() {\n  c;\n}\n";
    let (editor, _, cx) = open(text, false, cx);
    let inside = text.find("b;").unwrap();
    with(&editor, cx, |editor, _, cx| {
        editor.select(inside..inside, cx)
    })
    .unwrap();
    // The lines that are left, found by going down from the first one.
    let left = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-home");
        let mut rows = vec![0];
        for _ in 0..12 {
            cx.simulate_keystrokes("down");
            let row = text[..seen(&editor, cx).2.start].matches('\n').count();
            rows.push(row);
        }
        rows.dedup();
        rows
    };
    cx.simulate_keystrokes("ctrl-k ctrl-0");
    let (now, _, caret) = seen(&editor, cx);
    assert_eq!(now, text);
    let row = text[..caret.start].matches('\n').count();
    assert!([0, 4].contains(&row), "{row}");
    assert_eq!(left(cx), [0, 4, 5, 7, 8]);
    cx.simulate_keystrokes("ctrl-k ctrl-j");
    assert_eq!(left(cx), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
}

#[gpui::test]
fn all_that_is_found_is_selected_or_only_what_is_found_in_the_selection(cx: &mut TestAppContext) {
    let text = "한 a\nA b\na c\na";
    let chosen = |editor: &Entity<CodeEditor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, cx| {
            let places = editor.state.read(cx).selections().into_iter();
            let mut places: Vec<_> = places.map(|(range, _)| range).collect();
            places.sort_by_key(|range| range.start);
            places
        })
    };
    let (editor, _, cx) = open(text, false, cx);
    // Nothing was ever looked for.
    cx.simulate_keystrokes("alt-enter");
    assert_eq!(seen(&editor, cx), (text.into(), 0, 0..0));
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("a");
    cx.simulate_keystrokes("alt-enter");
    let all = chosen(&editor, cx);
    assert!(all.len() == 4 && all[0] == (4..5), "{all:?}");
    // The focus is in the text again.
    cx.simulate_input("나");
    assert_eq!(seen(&editor, cx).0, "한 나\n나 b\n나 c\n나");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(
        (seen(&editor, cx).0, chosen(&editor, cx)),
        (text.into(), all)
    );

    // From the second line to the third, also when the search is closed.
    for closes in [false, true] {
        if closes {
            cx.simulate_keystrokes("ctrl-f escape");
        }
        with(&editor, cx, |editor, _, cx| editor.select(4..11, cx)).unwrap();
        cx.simulate_keystrokes("alt-enter");
        let found = chosen(&editor, cx);
        assert_eq!(found, [6..7, 10..11], "{closes}");
        cx.simulate_keystrokes("x");
        assert_eq!(seen(&editor, cx).0, "한 a\nx b\nx c\na");
        cx.simulate_keystrokes("ctrl-z");
    }
    // Nothing of it is in there.
    with(&editor, cx, |editor, _, cx| editor.select(0..1, cx)).unwrap();
    cx.simulate_keystrokes("alt-enter");
    assert_eq!(chosen(&editor, cx), [0..3]);
}

#[gpui::test]
fn a_very_long_line_does_not_take_ever_longer(cx: &mut TestAppContext) {
    let text = "e.한=1;".repeat(30_000);
    let (editor, _, cx) = open(&text, false, cx);
    let parts = editor.read_with(cx, |editor, _| editor.parts.clone());
    let start = std::time::Instant::now();
    let found = occurrences::same_words(&parts, 0);
    // From the start of the line each time it took a minute and more.
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(found.len(), 30_000);
    assert_eq!(found[29_999].range.start.character, 29_999 * 6);
}

#[gpui::test]
fn what_is_found_in_a_fold_is_shown_when_it_is_selected(cx: &mut TestAppContext) {
    let text = "foo;\nfunction f() {\n  foo;\n  b;\n}\nfoo\n";
    for keys in ["alt-enter", "ctrl-shift-l"] {
        let (editor, _, cx) = open(text, false, cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("foo");
        // The first one is selected now.
        cx.simulate_keystrokes("escape ctrl-k ctrl-0");
        cx.simulate_keystrokes(keys);
        cx.simulate_input("Z");
        assert_eq!(seen(&editor, cx).0, text.replace("foo", "Z"), "{keys}");
    }
}

#[gpui::test]
fn no_mark_outlasts_its_finding_while_a_letter_is_composed(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab cd", false, cx);
    let set = |id, found: &[Diagnostic], cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            editor.set_diagnostics(&key(), Version(0), id, found, cx)
        })
        .unwrap()
    };
    set(1, &[Diagnostic::new(3..5, Severity::Error, "1")], cx);
    compose(&editor, cx, "한");
    set(2, &[], cx);
    cx.simulate_keystrokes("escape");
    assert!(marks(&editor, cx).is_empty());
}

#[gpui::test]
fn the_marks_of_both_panes_are_the_same(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab cd", false, cx);
    let split = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| SplitEditor::new(editor, window, cx))
    });
    split.update_in(cx, |split, window, cx| {
        split.split(SplitDirection::default(), window, cx);
    });
    cx.run_until_parked();
    with(&editor, cx, |editor, window, cx| {
        let edit = [change(0..0, "xx")];
        let version = editor.edit(&key(), Version(0), &edit, window, cx).unwrap();
        let found = [Diagnostic::new(5..7, Severity::Error, "1")];
        editor
            .set_diagnostics(&key(), version, 1, &found, cx)
            .unwrap();
    });
    cx.run_until_parked();
    let other = editor.read_with(cx, |editor, cx| {
        let copy = editor.copy.as_ref().unwrap();
        copy.marks.as_ref().unwrap().get_ranges(cx)
    });
    assert_eq!((marks(&editor, cx), other), (vec![5..7], vec![5..7]));
    // Nothing is left in either one when the findings go while a letter is composed.
    compose(&editor, cx, "한");
    with(&editor, cx, |editor, _, cx| {
        let version = editor.version();
        editor.set_diagnostics(&key(), version, 2, &[], cx)
    })
    .unwrap();
    cx.simulate_keystrokes("escape");
    let left = editor.read_with(cx, |editor, cx| {
        let copy = &editor.copy.as_ref().unwrap().state;
        [&editor.state, copy].map(|state| state.read(cx).diagnostics().unwrap().len())
    });
    assert_eq!(left, [0, 0]);
}

/// How long a bracket takes at so many matches. `cargo test --release -- --ignored many_matches`.
#[gpui::test]
#[ignore = "measures"]
fn a_bracket_at_many_matches(cx: &mut TestAppContext) {
    for count in [10_000, 20_000, 40_000] {
        let (editor, _, cx) = open(&"foo bar = some(1);\n".repeat(count), false, cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("foo");
        cx.simulate_keystrokes("alt-enter");
        let start = std::time::Instant::now();
        cx.simulate_input("(");
        println!("{count}: {:?}", start.elapsed());
        assert!(seen(&editor, cx).0.starts_with("(foo) bar"));
    }
}

#[gpui::test]
fn a_host_that_fails_or_names_another_part_shows_nothing_wrong(cx: &mut TestAppContext) {
    struct Wrong(Option<Vec<Highlight>>);
    impl LanguageHost for Wrong {
        fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
            Task::ready(Ok(Vec::new()))
        }
        fn highlights(&self, _: Request, _: &mut App) -> Answer<Vec<Highlight>> {
            Task::ready(self.0.clone().map(Some).ok_or("no".into()))
        }
    }
    let text = "<p>a</p><script>a; a</script>";
    let (editor, _, cx) = open_as(Language::Html, text, false, cx);
    let other = [3..4, 16..17].map(Highlight::new).to_vec();
    for (answer, expected) in [(None, vec![]), (Some(other), vec![16..17])] {
        with(&editor, cx, |editor, _, cx| {
            editor.set_language_host(Some(Rc::new(Wrong(answer))), cx)
        });
        assert_eq!(places(&editor, 16, cx), expected);
    }
}

#[gpui::test]
fn what_was_selected_stays_when_the_search_is_closed(cx: &mut TestAppContext) {
    for keys in ["alt-enter", "enter alt-enter"] {
        let (editor, _, cx) = open("foo bar foo", false, cx);
        with(&editor, cx, |editor, _, cx| editor.select(0..3, cx)).unwrap();
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_keystrokes(keys);
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| state.close_search(cx))
        });
        cx.simulate_input("x");
        assert_eq!(seen(&editor, cx).0, "x bar x", "{keys}");
    }
}

#[gpui::test]
fn the_other_pane_keeps_up_while_a_letter_is_composed(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("aaaa\nbbbb", false, cx);
    let split = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| SplitEditor::new(editor, window, cx))
    });
    split.update_in(cx, |split, window, cx| {
        split.split(SplitDirection::default(), window, cx);
    });
    let set = |id, range, cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let found = [Diagnostic::new(range, Severity::Error, "1")];
            editor.set_diagnostics(&key(), Version(0), id, &found, cx)
        })
        .unwrap()
    };
    let other = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, cx| {
            let copy = editor.copy.as_ref().unwrap();
            let lines = copy.state.read(cx).diagnostics().unwrap();
            let lines: Vec<_> = lines.iter().map(|one| one.range.clone()).collect();
            (lines, copy.marks.as_ref().unwrap().get_ranges(cx))
        })
    };
    set(1, 3..4, cx);
    compose(&editor, cx, "한");
    cx.update(|_, cx| cx.update_global(|_: &mut gpui_component::Theme, _| {}));
    cx.run_until_parked();
    assert_eq!(other(cx), (vec![3..4], vec![3..4]));
    set(2, 5..7, cx);
    assert_eq!(other(cx), (vec![5..7], vec![5..7]));
    cx.simulate_keystrokes("escape");
    assert_eq!(marks(&editor, cx), [5..7]);
}

#[gpui::test]
fn the_caret_stays_in_sight_when_all_is_opened(cx: &mut TestAppContext) {
    let text = "function f() {\n  a;\n  b;\n  c;\n}\n".repeat(80) + "end";
    for (keys, is_reversed) in [("ctrl-end", false), ("ctrl-end shift-left", true)] {
        let (editor, _, cx) = open(&text, false, cx);
        cx.simulate_keystrokes("ctrl-k ctrl-0");
        cx.simulate_keystrokes(keys);
        cx.simulate_keystrokes("ctrl-k ctrl-j");
        let mut all = Vec::new();
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let state = editor.read_with(cx, |editor, _| editor.state.clone());
            let now = state.read_with(cx, |state, _| {
                let rows = state.visible_row_range().unwrap();
                (rows, state.is_selection_reversed(), state.scroll_offset())
            });
            all.push(now);
        }
        let (rows, reversed, _) = all.last().unwrap();
        assert!(
            *reversed == is_reversed && rows.contains(&400),
            "{keys} {all:?}"
        );
    }
}

/// As Windows does it: the finished letter and the next one come together, before anything is drawn.
#[gpui::test]
fn korean_is_typed_into_the_search(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    use gpui_component::{WindowExt as _, input::AnyInputState};
    let (editor, _, cx) = open("한글 가 한글", false, cx);
    let field = |cx: &mut VisualTestContext| {
        let Some(AnyInputState::Input(field)) = cx.update(|window, cx| window.focused_input(cx))
        else {
            panic!("no field")
        };
        field
    };
    let put = |finished: Option<&str>, letter: &str, cx: &mut VisualTestContext| {
        let field = field(cx);
        cx.update(|window, cx| {
            if let Some(finished) = finished {
                field.update(cx, |field, cx| {
                    field.replace_text_in_range(None, finished, window, cx)
                });
            }
            let letter = letter.to_string();
            // After what the first one has set off.
            window.defer(cx, move |window, cx| {
                field.update(cx, |field, cx| {
                    field.replace_and_mark_text_in_range(None, &letter, None, window, cx)
                })
            });
        });
        cx.run_until_parked();
    };
    let now = |cx: &mut VisualTestContext| {
        let field = field(cx).read_with(cx, |field, _| {
            (field.value().to_string(), field.selected_range())
        });
        let query = editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).search_session().query.to_string()
        });
        (field.0, field.1, query)
    };
    let is = |text: &str| (text.to_string(), text.len()..text.len(), text.to_string());
    cx.simulate_keystrokes("ctrl-f");
    for (finished, letter, text) in [
        (None, "ㅎ", "ㅎ"),
        (None, "한", "한"),
        (Some("한"), "ㄱ", "한ㄱ"),
        (None, "글", "한글"),
        (Some("글"), "ㅇ", "한글ㅇ"),
        (None, "", "한글"),
        (None, "ㅇ", "한글ㅇ"),
        (None, "", "한글"),
    ] {
        put(finished, letter, cx);
        assert_eq!(now(cx), is(text));
    }
    // What was selected when the search was opened gives way to the letter.
    cx.simulate_keystrokes("escape");
    with(&editor, cx, |editor, _, cx| editor.select(3..4, cx)).unwrap();
    cx.simulate_keystrokes("ctrl-f");
    put(None, "한", cx);
    put(Some("한"), "글", cx);
    assert_eq!(now(cx), is("한글"));
    // All that is found is selected while the letter is not finished.
    cx.simulate_keystrokes("escape escape");
    with(&editor, cx, |editor, _, cx| editor.select(0..0, cx)).unwrap();
    cx.simulate_keystrokes("ctrl-f");
    put(None, "한", cx);
    put(Some("한"), "글", cx);
    cx.simulate_keystrokes("alt-enter");
    cx.run_until_parked();
    // Windows may tell of that letter once more, and then that there is none.
    with(&editor, cx, |editor, window, cx| {
        editor.replace_text_in_range(None, "글", window, cx);
        editor.replace_text_in_range(None, "", window, cx);
    });
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "x 가 x");
    // Escape ends the letter, and then the search.
    cx.simulate_keystrokes("escape ctrl-f");
    put(None, "가", cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(now(cx), is("가"));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!editor.read_with(cx, |editor, cx| {
        editor.state.read(cx).search_session().is_active()
    }));
}

#[gpui::test]
fn an_edit_during_the_search_keeps_the_caret_when_it_closes(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo a\nfoo b\nfoo c\n", false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("foo");
    cx.simulate_keystrokes("enter");
    with(&editor, cx, |editor, window, cx| {
        gpui::Focusable::focus_handle(editor, cx).focus(window, cx);
        editor.select(18..18, cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_input("z");
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_keystrokes("escape");
    cx.simulate_input("!");
    assert_eq!(seen(&editor, cx).0, "foo a\nfoo b\nfoo c\nz!");
}

#[gpui::test]
fn what_is_looked_at_stays_when_all_is_folded(cx: &mut TestAppContext) {
    let text = "function f() {\n  a;\n  b;\n  c;\n}\n".repeat(400) + "end";
    let (editor, _, cx) = open(&text, false, cx);
    // The line of the text at the top, and where the caret is under it.
    let top = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            let state = editor.state.read(cx);
            let row = (-state.scroll_offset().y / state.line_height().unwrap()).round() as usize;
            let map = state.display_map();
            let caret = state.text().offset_to_point(state.cursor()).row;
            let caret = map.buffer_line_to_display_row(caret) as isize - row as isize;
            (map.display_row_to_buffer_line(row), caret)
        })
    };
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            let y = state.line_height().unwrap() * -302.;
            state.set_scroll_offset(gpui::point(gpui::px(0.), y), cx)
        })
    });
    assert_eq!(top(cx).0, 302);
    cx.simulate_keystrokes("ctrl-k ctrl-0");
    assert_eq!(top(cx).0, 300);
    cx.simulate_keystrokes("ctrl-k ctrl-j");
    assert_eq!(top(cx).0, 300);
    // A caret at the far end of a selection is in sight, its start is not.
    cx.simulate_keystrokes("ctrl-k ctrl-0 ctrl-home ctrl-shift-end");
    let before = top(cx).1;
    cx.simulate_keystrokes("ctrl-k ctrl-j");
    assert_eq!(top(cx).1, before);
}

#[gpui::test]
fn places_of_the_host_in_one_long_line_take_no_time(cx: &mut TestAppContext) {
    let text = gpui_component::input::Rope::from("한 foo = bar(1); ".repeat(8000));
    let started = std::time::Instant::now();
    for at in 0..8000 {
        let at = at * 16 + 2;
        let found = crate::asked::lines(&text, &(at..at + 3)).unwrap();
        assert_eq!(found.start.character as usize, at);
    }
    let _ = cx;
    assert!(
        started.elapsed().as_millis() < 2000,
        "{:?}",
        started.elapsed()
    );
}

#[gpui::test]
fn replacing_from_the_text_goes_to_the_next_match(cx: &mut TestAppContext) {
    let folded = "foo a\nfunction f() {\n  foo b\n  c\n}\nfoo d\n";
    for (text, by, next) in [
        (folded, "x", 21..24),
        (folded, "food", 24..27),
        ("foofoo x\ny", "", 0..3),
    ] {
        let (editor, _, cx) = open(text, false, cx);
        cx.simulate_keystrokes("ctrl-k ctrl-0 ctrl-h");
        cx.simulate_input("foo");
        cx.simulate_keystrokes("tab");
        cx.simulate_input(by);
        with(&editor, cx, |editor, window, cx| {
            gpui::Focusable::focus_handle(editor, cx).focus(window, cx)
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-shift-enter");
        assert_eq!(seen(&editor, cx).0, text.replacen("foo", by, 1));
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| state.close_search(cx))
        });
        assert_eq!(seen(&editor, cx).2, next, "{by}");
    }
}

/// A click is no replacement, and neither is what comes after one.
#[gpui::test]
fn an_edit_after_a_click_or_a_replacement_forgets_the_match(cx: &mut TestAppContext) {
    for replaces in [false, true] {
        let (editor, _, cx) = open("aa foo\nbb foo\ncc foo", false, cx);
        cx.simulate_keystrokes("ctrl-h");
        cx.simulate_input("foo");
        cx.simulate_keystrokes("enter");
        let at = editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).text_bounds().unwrap().center()
        });
        cx.simulate_click(at, gpui::Modifiers::default());
        cx.run_until_parked();
        if replaces {
            cx.simulate_keystrokes("ctrl-shift-enter");
        }
        with(&editor, cx, |editor, window, cx| {
            editor.select(0..0, cx).unwrap();
            editor.state.update(cx, |state, cx| {
                state.replace_ranges(vec![(0..0, "zz ")], window, cx);
            })
        });
        cx.run_until_parked();
        let before = seen(&editor, cx).2;
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| state.close_search(cx))
        });
        assert_eq!(seen(&editor, cx).2, before);
    }
}

/// In a test the platform answers as Windows does when a composition is cancelled: with an empty text for whoever has the focus.
#[gpui::test]
fn a_cancelled_letter_deletes_nothing_in_the_next_field(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    use gpui_component::{WindowExt as _, input::AnyInputState};
    let field = |cx: &mut VisualTestContext| {
        let Some(AnyInputState::Input(field)) = cx.update(|window, cx| window.focused_input(cx))
        else {
            panic!("no field")
        };
        field
    };
    let (_editor, _, cx) = open("a", false, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("ab");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("xyz");
    cx.simulate_keystrokes("ctrl-a");
    let other = field(cx);
    cx.simulate_keystrokes("tab");
    let search = field(cx);
    assert_ne!(search, other);
    search.update_in(cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "한", None, window, cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(field(cx), other);
    let now = other.read_with(cx, |field, _| (field.value(), field.selected_range()));
    assert_eq!(now, ("xyz".into(), 0..3));
    assert_eq!(search.read_with(cx, |field, _| field.value()), "ab한");
}

#[gpui::test]
fn an_edit_that_leaves_the_caret_forgets_the_match(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가나다 foo\n가나다 foo", false, cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("foo");
    cx.simulate_keystrokes("enter");
    with(&editor, cx, |editor, window, cx| {
        gpui::Focusable::focus_handle(editor, cx).focus(window, cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| state.close_search(cx))
    });
    assert_eq!(seen(&editor, cx).2, 0..0);
}

/// Windows still tells of the letter when the field has lost the focus to the other pane.
#[gpui::test]
fn a_letter_of_the_search_stays_out_of_the_other_pane(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    use gpui_component::{WindowExt as _, input::AnyInputState};
    let (editor, _, cx) = open("ab cd\nef", false, cx);
    let split = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| SplitEditor::new(editor, window, cx))
    });
    split.update_in(cx, |split, window, cx| {
        split.split(SplitDirection::default(), window, cx);
    });
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.update(|window, cx| {
        let Some(AnyInputState::Input(field)) = window.focused_input(cx) else {
            panic!("no field")
        };
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "한", None, window, cx)
        });
    });
    cx.run_until_parked();
    with(&editor, cx, |editor, window, cx| {
        let copy = editor.copy.as_ref().unwrap().state.clone();
        copy.update(cx, |state, cx| state.focus(window, cx));
    });
    cx.run_until_parked();
    with(&editor, cx, |editor, window, cx| {
        editor.replace_text_in_range(None, "한", window, cx)
    });
    assert_eq!(seen(&editor, cx).0, "ab cd\nef");
}

#[gpui::test]
fn the_button_that_replaces_goes_to_the_next_match(cx: &mut TestAppContext) {
    let text = "foo a\nfoo b\nfoo c\nfoo d\n";
    let (editor, _, cx) = open(text, false, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("foo");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("x");
    let focus = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, window, cx| {
            gpui::Focusable::focus_handle(editor, cx).focus(window, cx)
        });
        cx.run_until_parked();
    };
    let bounds = editor.read_with(cx, |editor, cx| editor.state.read(cx).input_bounds());
    // The buttons stand at the right of the last row above the text. The one for all matches is the last.
    let mut at = bounds.top_right() - gpui::point(gpui::px(2.), gpui::px(20.));
    while seen(&editor, cx).0 == text {
        assert!(at.x > bounds.left(), "no button was hit");
        // A click beside the buttons takes it away.
        focus(cx);
        cx.simulate_click(at, gpui::Modifiers::default());
        cx.run_until_parked();
        if !seen(&editor, cx).0.contains("foo") {
            focus(cx);
            cx.simulate_keystrokes("ctrl-z");
        }
        at.x -= gpui::px(4.);
    }
    assert_eq!(seen(&editor, cx).0, text.replacen("foo", "x", 1));
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| state.close_search(cx))
    });
    assert_eq!(seen(&editor, cx).2, 4..7);
}
