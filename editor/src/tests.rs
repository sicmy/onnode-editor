//! The rules of docs/INTEGRATION.md that the text state of the library does not keep by itself.

use crate::{
    CodeEditor, Document, DocumentKey, EditError, EditorEvent, Language, SaveState, TextEdit,
    Version,
};
use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, EntityInputHandler as _, Focusable as _,
    Modifiers, MouseButton, TestAppContext, VisualTestContext, Window,
};
use gpui_component::Root;
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(crate) type Heard = Rc<RefCell<Vec<EditorEvent>>>;

pub(crate) fn key() -> DocumentKey {
    DocumentKey {
        id: "A".into(),
        generation: 1,
    }
}

pub(crate) fn open<'a>(
    text: &str,
    read_only: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<CodeEditor>, Heard, &'a mut VisualTestContext) {
    open_as(Language::TypeScript, text, read_only, cx)
}

pub(crate) fn open_as<'a>(
    language: Language,
    text: &str,
    read_only: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<CodeEditor>, Heard, &'a mut VisualTestContext) {
    cx.update(crate::init);
    let heard = Heard::default();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let document = Document {
            key: key(),
            text: text.into(),
            language,
            read_only,
        };
        let editor = cx.new(|cx| CodeEditor::new(document, window, cx));
        let log = heard.clone();
        cx.subscribe(&editor, move |_, _, event, _| {
            // Those have a test of their own.
            if !matches!(event, EditorEvent::CaretMoved(_)) {
                log.borrow_mut().push(event.clone())
            }
        })
        .detach();
        editor.focus_handle(cx).focus(window, cx);
        made = Some(editor.clone());
        Root::new(editor, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (made.unwrap(), heard, cx)
}

pub(crate) fn with<R>(
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut CodeEditor, &mut Window, &mut Context<CodeEditor>) -> R,
) -> R {
    let result = editor.update_in(cx, act);
    cx.run_until_parked();
    result
}

/// The text, the version and the selection.
pub(crate) fn seen(
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
) -> (String, u64, Range<usize>) {
    with(editor, cx, |editor, _, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        (snapshot.text, snapshot.version.0, editor.selection(cx))
    })
}

/// The call with which GPUI passes a composition of Windows on: the letter so far, or nothing when it is cancelled.
pub(crate) fn compose(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, letter: &str) {
    with(editor, cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, letter, None, window, cx)
    });
}

/// The call for a letter that is finished.
pub(crate) fn finish(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, letter: &str) {
    with(editor, cx, |editor, window, cx| {
        editor.replace_text_in_range(None, letter, window, cx)
    });
}

pub(crate) fn change(range: Range<usize>, text: &str) -> TextEdit {
    TextEdit {
        range,
        text: text.into(),
    }
}

#[gpui::test]
fn opening_is_no_edit_and_typing_undo_and_redo_are(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open("한\r\nA\r😀", false, cx);
    assert_eq!(seen(&editor, cx), ("한\nA\n😀".into(), 0, 0..0));
    assert!(heard.borrow().is_empty());
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx), ("x한\nA\n😀".into(), 1, 1..1));
    assert!(heard.borrow().contains(&EditorEvent::Edited(Version(1))));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx), ("한\nA\n😀".into(), 2, 0..0));
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(seen(&editor, cx), ("x한\nA\n😀".into(), 3, 1..1));
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("left");
    assert_eq!(seen(&editor, cx).1, 3);
    assert_eq!(*heard.borrow(), [EditorEvent::SelectionChanged]);
}

#[gpui::test]
fn edits_of_the_host_are_one_step_or_nothing(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("A한😀B", false, cx);
    let edit = |cx: &mut VisualTestContext, key: DocumentKey, version, edits: &[TextEdit]| {
        with(&editor, cx, |editor, window, cx| {
            editor.edit(&key, Version(version), edits, window, cx)
        })
    };
    let before = seen(&editor, cx);
    assert_eq!(
        edit(cx, key(), 0, &[change(3..3, "x")]),
        Err(EditError::SplitsCharacter)
    );
    assert_eq!(
        edit(cx, key(), 0, &[change(0..1, "x"), change(4..6, "y")]),
        Err(EditError::OutOfBounds)
    );
    assert_eq!(
        edit(cx, key(), 0, &[change(0..2, "x"), change(1..4, "y")]),
        Err(EditError::Overlapping)
    );
    assert_eq!(
        edit(cx, key(), 1, &[change(0..1, "x")]),
        Err(EditError::Stale)
    );
    assert_eq!(
        edit(
            cx,
            DocumentKey {
                generation: 2,
                ..key()
            },
            0,
            &[change(0..1, "x")]
        ),
        Err(EditError::Stale)
    );
    assert_eq!(seen(&editor, cx), before);
    // The version is there at once, not only after the events were sent.
    assert_eq!(
        edit(cx, key(), 0, &[change(4..5, "나\r\n"), change(2..4, "")]),
        Ok(Version(1))
    );
    assert_eq!(seen(&editor, cx).0, "A한나\n");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(
        (seen(&editor, cx).0, seen(&editor, cx).1),
        ("A한😀B".into(), 2)
    );
}

#[gpui::test]
fn a_read_only_document_changes_for_nobody(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("한글", true, cx);
    cx.simulate_input("x");
    compose(&editor, cx, "ㅎ");
    cx.simulate_keystrokes("delete enter");
    let result = with(&editor, cx, |editor, window, cx| {
        editor.edit(&key(), Version(0), &[change(0..1, "")], window, cx)
    });
    assert_eq!(result, Err(EditError::ReadOnly));
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("한글".into())
    );
    assert_eq!(seen(&editor, cx), ("한글".into(), 0, 0..2));
}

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

/// One line of fixtures/edits.json. Places are UTF-16 units in the text with LF. Without `insert`, Backspace is pressed.
#[derive(serde::Deserialize)]
struct Case {
    name: String,
    language: String,
    source: String,
    text: String,
    select: [usize; 2],
    insert: Option<String>,
    after: String,
    caret: usize,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("../fixtures/edits.json")).unwrap()
}

/// Checks the expected values against each other, without the editor.
#[test]
fn the_fixtures_agree_with_themselves() {
    for case in cases() {
        assert_eq!(
            case.source.replace("\r\n", "\n").replace('\r', "\n"),
            case.text,
            "{}",
            case.name
        );
        if let Some(insert) = &case.insert {
            let mut units: Vec<u16> = case.text.encode_utf16().collect();
            units.splice(case.select[0]..case.select[1], insert.encode_utf16());
            assert_eq!(
                String::from_utf16(&units).unwrap(),
                case.after,
                "{}",
                case.name
            );
            assert_eq!(
                case.select[0] + insert.encode_utf16().count(),
                case.caret,
                "{}",
                case.name
            );
        }
    }
}

#[gpui::test]
fn the_fixtures_go_forth_and_back_with_their_selections(cx: &mut TestAppContext) {
    for case in cases() {
        let language = match case.language.as_str() {
            "typescript" => Language::TypeScript,
            "javascript" => Language::JavaScript,
            "plain" => Language::Plain,
            other => panic!("{other}"),
        };
        let (editor, _, cx) = open_as(language, &case.source, false, cx);
        assert_eq!(
            with(&editor, cx, |editor, _, cx| editor
                .state
                .read(cx)
                .language_name()),
            language.name()
        );
        let selected = case.select[0]..case.select[1];
        with(&editor, cx, |editor, _, cx| {
            editor.select(selected.clone(), cx)
        })
        .unwrap();
        match &case.insert {
            Some(text) => finish(&editor, cx, text),
            None => cx.simulate_keystrokes("backspace"),
        }
        let caret = case.caret..case.caret;
        assert_eq!(
            seen(&editor, cx),
            (case.after.clone(), 1, caret.clone()),
            "{}",
            case.name
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(
            seen(&editor, cx),
            (case.text.clone(), 2, selected),
            "undo: {}",
            case.name
        );
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(
            seen(&editor, cx),
            (case.after, 3, caret),
            "redo: {}",
            case.name
        );
    }
}

#[gpui::test]
fn the_clipboard_brings_lf(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab", false, cx);
    let clip = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|item| item.text());
    cx.write_to_clipboard(ClipboardItem::new_string("가\r\n나\r다".into()));
    cx.simulate_keystrokes("right ctrl-v");
    assert_eq!(seen(&editor, cx), ("a가\n나\n다b".into(), 1, 6..6));
    cx.simulate_keystrokes("shift-left ctrl-x");
    assert_eq!(
        (seen(&editor, cx).0, clip(cx)),
        ("a가\n나\nb".into(), Some("다".into()))
    );
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "ab");
}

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
fn a_letter_is_kept_once_when_the_focus_goes(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    compose(&editor, cx, "한");
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx), ("한".into(), 1, 1..1));
}

#[gpui::test]
fn several_carets_paste_a_line_each_or_all_lines(cx: &mut TestAppContext) {
    for (clipboard, after) in [
        ("1\r\n2", "a1\nb2"),
        ("1\r\n2\r\n3", "a1\n2\n3\nb1\n2\n3"),
        ("1\r2\r", "a1\nb2"),
    ] {
        let (editor, _, cx) = open("a한\nb😀", false, cx);
        // The caret that was added last is not the first in the text.
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| {
                state.set_selections(vec![(6..10, false), (1..4, false)], cx)
            })
        });
        cx.write_to_clipboard(ClipboardItem::new_string(clipboard.into()));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(seen(&editor, cx).0, after);
        cx.simulate_input("!");
        let part = clipboard.replace("\r\n", "\n");
        let typed = if after == "a1\nb2" {
            "a1!\nb2!".into()
        } else {
            format!("a{part}!\nb{part}!")
        };
        assert_eq!(seen(&editor, cx).0, typed);
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(seen(&editor, cx).0, "a한\nb😀");
        let selections = with(&editor, cx, |editor, _, cx| {
            editor.state.read(cx).selections()
        });
        assert_eq!(selections, [(6..10, false), (1..4, false)]);
    }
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
fn a_save_only_covers_what_it_was_given(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open("a", false, cx);
    let snapshot = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| editor.snapshot(cx).unwrap())
    };
    let saved = |cx: &mut VisualTestContext, snapshot: &crate::Snapshot| {
        with(&editor, cx, |editor, _, cx| {
            (editor.mark_saved(snapshot, cx), editor.is_modified())
        })
    };
    cx.simulate_input("x");
    let first = snapshot(cx);
    cx.simulate_input("y");
    let second = snapshot(cx);
    // The answer to the first save comes when more was typed.
    assert_eq!(saved(cx, &first), (Ok(SaveState::Modified), true));
    assert_eq!(saved(cx, &second), (Ok(SaveState::Current), false));
    assert_eq!(saved(cx, &first), (Ok(SaveState::Ignored), false));
    let modified = |heard: &Heard| {
        heard
            .borrow()
            .iter()
            .filter_map(|event| match event {
                EditorEvent::ModifiedChanged(modified) => Some(*modified),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(modified(&heard), [true, false]);
    // Away from the saved text and back to it.
    cx.simulate_keystrokes("ctrl-z");
    assert!(with(&editor, cx, |editor, _, _| editor.is_modified()));
    cx.simulate_keystrokes("ctrl-y");
    assert!(!with(&editor, cx, |editor, _, _| editor.is_modified()));
    let last = snapshot(cx);
    compose(&editor, cx, "ㅎ");
    assert_eq!(saved(cx, &last), (Ok(SaveState::Modified), false));
    let other = crate::Snapshot {
        key: DocumentKey {
            generation: 2,
            ..key()
        },
        ..last.clone()
    };
    assert_eq!(saved(cx, &other).0, Err(EditError::Stale));
    assert_eq!(
        saved(
            cx,
            &crate::Snapshot {
                version: Version(99),
                ..last
            }
        )
        .0,
        Err(EditError::Stale)
    );
}

#[gpui::test]
fn a_text_from_outside_never_covers_unsaved_changes(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가나다", false, cx);
    let outside = |generation, text: &str| Document {
        key: DocumentKey {
            generation,
            ..key()
        },
        text: text.into(),
        language: Language::JavaScript,
        read_only: false,
    };
    let reload = |cx: &mut VisualTestContext, document| {
        with(&editor, cx, |editor, window, cx| {
            editor.reload(document, window, cx)
        })
    };
    cx.simulate_keystrokes("end");
    assert_eq!(reload(cx, outside(1, "x")), Err(EditError::Stale));
    assert_eq!(reload(cx, outside(2, "a😀\r\n")), Ok(()));
    // 3 is the end of the emoji.
    assert_eq!(seen(&editor, cx), ("a😀\n".into(), 0, 3..3));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).1, 0);
    cx.simulate_input("!");
    assert_eq!(reload(cx, outside(3, "x")), Err(EditError::Unsaved));
    assert_eq!(seen(&editor, cx), ("a😀!\n".into(), 1, 4..4));
    compose(&editor, cx, "ㅎ");
    assert_eq!(reload(cx, outside(3, "x")), Err(EditError::Composing));
}

/// One line that ends goes to every caret, with its end.
#[gpui::test]
fn a_single_ended_line_is_pasted_whole_at_every_caret(cx: &mut TestAppContext) {
    let mut results = vec![];
    for clipboard in ["A\n", "A\r\n", "A\r"] {
        let (editor, _, cx) = open("12", false, cx);
        with(&editor, cx, |editor, _, cx| {
            editor.state.update(cx, |state, cx| {
                state.set_selections(vec![(0..1, false), (1..2, false)], cx)
            })
        });
        cx.write_to_clipboard(ClipboardItem::new_string(clipboard.into()));
        cx.simulate_keystrokes("ctrl-v");
        results.push(seen(&editor, cx).0);
    }
    assert_eq!(results, ["A\nA\n"; 3]);
}

#[gpui::test]
fn a_cut_deletes_only_what_the_clipboard_has_taken(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("한글\n코드", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            state.set_selections(vec![(7..10, false), (0..3, false)], cx)
        })
    });
    let before = seen(&editor, cx);
    with(&editor, cx, |editor, window, cx| {
        editor.cut_to(|_, _| false, window, cx)
    });
    assert_eq!(seen(&editor, cx), before);
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(
        (seen(&editor, cx).0, seen(&editor, cx).1),
        ("글\n드".into(), 1)
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("한\n코".into())
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "한글\n코드");
    // In a read-only document it copies.
    let (editor, _, cx) = open("가나", true, cx);
    cx.simulate_keystrokes("shift-right ctrl-x");
    assert_eq!(seen(&editor, cx).0, "가나");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("가".into())
    );
}

const NESTED: &str = "function a() {\n  if (b) {\n    조회();\n  }\n}\n조회();\n";

fn folded(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<usize> {
    with(editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        state
            .display_map()
            .folded_ranges()
            .iter()
            .map(|fold| fold.start_line)
            .collect()
    })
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

#[gpui::test]
fn tab_goes_through_the_fields_of_a_snippet(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("  😀for", false, cx);
    let put = |cx: &mut VisualTestContext, version, range| {
        let snippet = change(range, "for (const ${1:행} of ${2:rows}) {\r\n\t$0\r\n}");
        with(&editor, cx, |editor, window, cx| {
            editor.insert_snippet(&key(), Version(version), &snippet, window, cx)
        })
    };
    assert_eq!(put(cx, 0, 3..7), Err(EditError::SplitsCharacter));
    assert_eq!(put(cx, 1, 4..7), Err(EditError::Stale));
    assert_eq!(put(cx, 0, 4..7), Ok(Version(1)));
    assert_eq!(
        seen(&editor, cx),
        ("  😀for (const 행 of rows) {\n    \n  }".into(), 1, 15..16)
    );
    finish(&editor, cx, "항목");
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).2, 21..25);
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(seen(&editor, cx).2, 15..17);
    cx.simulate_keystrokes("tab tab");
    assert_eq!(
        seen(&editor, cx),
        (
            "  😀for (const 항목 of rows) {\n    \n  }".into(),
            2,
            33..33
        )
    );
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "  😀for");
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

/// The icon beside the line numbers folds without the editor.
#[gpui::test]
fn no_caret_stays_in_a_line_that_is_folded_away(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    let fold = |cx: &mut VisualTestContext, line| {
        with(&editor, cx, |editor, _, cx| {
            editor
                .state
                .update(cx, |state, cx| assert!(state.set_folded(line, true, cx)))
        })
    };
    with(&editor, cx, |editor, _, cx| editor.select(30..30, cx)).unwrap();
    fold(cx, 0);
    assert_eq!(seen(&editor, cx).2, 14..14);
    cx.simulate_input("x");
    assert!(
        seen(&editor, cx)
            .0
            .starts_with("function a() {x\n  if (b) {")
    );
    cx.simulate_keystrokes("ctrl-z");
    // A match that was folded away again is shown when the search closes.
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("조회");
    fold(cx, 0);
    cx.simulate_keystrokes("escape");
    assert_eq!(seen(&editor, cx).2, 30..32);
    assert!(folded(&editor, cx).is_empty());
}

#[gpui::test]
fn a_snippet_of_the_host_changes_only_its_range(cx: &mut TestAppContext) {
    let put = |editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, range, text: &str| {
        with(editor, cx, |editor, window, cx| {
            let version = editor.snapshot(cx).unwrap().version;
            editor
                .insert_snippet(&key(), version, &change(range, text), window, cx)
                .unwrap()
        });
        seen(editor, cx).0
    };
    let (editor, _, cx) = open("", false, cx);
    put(&editor, cx, 0..0, "[$1, $1]$0");
    cx.simulate_input("f");
    assert_eq!(seen(&editor, cx).0, "[f, f]");
    assert_eq!(put(&editor, cx, 1..2, "g($1)"), "[g(), f]");
    assert_eq!(seen(&editor, cx).2, 3..3);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "[f, f]");

    let (editor, _, cx) = open("a a", false, cx);
    cx.simulate_keystrokes("ctrl-d ctrl-d");
    assert_eq!(put(&editor, cx, 0..1, "g($1)"), "g() a");
    cx.simulate_keystrokes("ctrl-z");
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "x x");

    let (editor, _, cx) = open("a", true, cx);
    let refused = with(&editor, cx, |editor, window, cx| {
        editor.insert_snippet(&key(), Version(0), &change(0..1, "$1"), window, cx)
    });
    assert_eq!(refused, Err(EditError::ReadOnly));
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
fn a_hundred_thousand_lines_are_edited_like_ten(cx: &mut TestAppContext) {
    for count in [10, 100_000] {
        // Without a line break at the end, so that the last place is the end of the text.
        let mut text: String = (0..count)
            .map(|line| format!("let 값{line} = {line}; // 😀\n"))
            .collect();
        text.pop();
        let bytes = |line: usize| {
            let before = text.split_inclusive('\n').take(line);
            before.map(str::len).sum::<usize>()
        };
        let units = |byte: usize| text[..byte].encode_utf16().count();
        let places = [0, bytes(count / 2), bytes(count - 1), text.len()];
        let (editor, _, cx) = open(&text, false, cx);
        let breaks = |cx: &mut VisualTestContext| {
            let all = with(&editor, cx, |editor, _, cx| editor.breakpoints(cx));
            all.into_iter().map(|one| one.line).collect::<Vec<_>>()
        };
        with(&editor, cx, |editor, _, cx| {
            let all = [0, count / 2, count - 1].map(|line| crate::Breakpoint {
                line,
                state: crate::BreakpointState::Set,
            });
            let (key, version) = (editor.key().clone(), editor.version());
            editor.set_breakpoints(&key, version, &all, cx).unwrap();
        });
        // From the end, so that the places before stay.
        let mut expected = text.clone();
        for place in places.into_iter().rev() {
            let at = units(place);
            with(&editor, cx, |editor, _, cx| editor.select(at..at, cx)).unwrap();
            cx.simulate_input("찾");
            compose(&editor, cx, "으");
            finish(&editor, cx, "을");
            cx.simulate_keystrokes("enter");
            expected.insert_str(place, "찾을\n");
        }
        // Not with assert_eq: the texts are long.
        let is_text = |expected: &str, cx: &mut VisualTestContext| seen(&editor, cx).0 == expected;
        assert!(is_text(&expected, cx), "{count}: letters are missing");
        assert_eq!(breaks(cx), [1, count / 2 + 2, count + 2]);
        // Every place is found, one after the other and around the end.
        with(&editor, cx, |editor, _, cx| editor.select(0..0, cx)).unwrap();
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("찾을");
        cx.simulate_keystrokes("escape");
        let mut found = vec![seen(&editor, cx).2.start];
        for _ in 0..places.len() {
            cx.simulate_keystrokes("f3");
            found.push(seen(&editor, cx).2.start);
        }
        let place = |index: usize| units(places[index]) + 3 * index;
        let around: Vec<_> = (0..=places.len()).map(|index| place(index % 4)).collect();
        assert_eq!(found, around, "{count}");
        // Back to the first text and forward again. The place typed at first comes back with it.
        let mut steps = 0;
        while !is_text(&text, cx) {
            cx.simulate_keystrokes("ctrl-z");
            steps += 1;
            assert!(steps < 20, "{count}: undo does not lead back");
        }
        assert_eq!(seen(&editor, cx).2, units(text.len())..units(text.len()));
        assert_eq!(breaks(cx), [0, count / 2, count - 1]);
        for _ in 0..steps {
            cx.simulate_keystrokes("ctrl-y");
        }
        assert!(is_text(&expected, cx), "{count}: redo");
        assert_eq!(seen(&editor, cx).2, 3..3);
        assert_eq!(breaks(cx), [1, count / 2 + 2, count + 2]);
    }
}
