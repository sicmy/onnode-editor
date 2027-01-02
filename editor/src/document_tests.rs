//! The text, its versions, and what counts as saved.

use crate::{
    CodeEditor, Document, DocumentKey, EditError, EditorEvent, Language, SaveState, TextEdit,
    Version, testing::*,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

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

#[gpui::test]
fn the_saved_text_is_the_one_of_the_snapshot(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a", false, cx);
    cx.simulate_input("b");
    editor.update(cx, |editor, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        editor.mark_saved(&snapshot, cx).unwrap();
        // Else every edit of the same length compares all of a large text.
        assert!(ropey::extra::esoterica::ropes_are_instances(
            &editor.saved,
            &editor.settled
        ));
    });
}

#[gpui::test]
fn line_ends_that_the_system_types_become_lf(cx: &mut TestAppContext) {
    // An input method, a dictation or a tool that types for the user can send any line end.
    let (editor, _, cx) = open("ab", false, cx);
    finish(&editor, cx, "x\r\ny\rz");
    assert_eq!(seen(&editor, cx), ("x\ny\nzab".into(), 1, 5..5));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx), ("ab".into(), 2, 0..0));
    compose(&editor, cx, "q\r\n");
    finish(&editor, cx, "q\r\n");
    assert_eq!(seen(&editor, cx), ("q\nab".into(), 3, 2..2));
}

#[gpui::test]
fn a_snapshot_the_host_wrote_into_is_one_text(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\n", false, cx);
    let mut source = with(&editor, cx, |editor, _, cx| editor.snapshot(cx).unwrap());
    source.text = "var a;\n".into();
    let set = crate::ChangeSet {
        documents: vec![crate::DocumentChanges {
            key: key(),
            version: Version(0),
            edits: vec![change(4..5, "c")],
        }],
    };
    let made = cx.update(|window, cx| crate::ChangePreview::new(set, &[source], window, cx));
    let preview = made.unwrap();
    cx.run_until_parked();
    let sides = preview.update(cx, |preview, cx| {
        let diff = preview.diff().read(cx);
        let modified = diff.editor().read(cx).state.read(cx).text().to_string();
        (diff.original.read(cx).text().to_string(), modified)
    });
    // The change is one of the text the host gave.
    assert_eq!(sides, ("var a;\n".into(), "var c;\n".into()));
}

#[gpui::test]
fn a_text_the_host_wrote_into_a_snapshot_has_lf_too(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    let mut source = with(&editor, cx, |editor, _, cx| editor.snapshot(cx).unwrap());
    source.text = "a\r\nb".into();
    let set = crate::ChangeSet {
        documents: vec![crate::DocumentChanges {
            key: key(),
            version: Version(0),
            edits: vec![change(2..3, "X")],
        }],
    };
    let made = cx.update(|window, cx| crate::ChangePreview::new(set, &[source], window, cx));
    let preview = made.unwrap();
    cx.run_until_parked();
    let modified = preview.update(cx, |preview, cx| {
        let diff = preview.diff().read(cx);
        diff.editor().read(cx).state.read(cx).text().to_string()
    });
    // Places count in the text with LF, as everywhere.
    assert_eq!(modified, "a\nX");
}

#[gpui::test]
fn the_caret_in_a_letter_with_another_line_end_stays_where_it_was_put(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (editor, _, cx) = open("", false, cx);
    for (letter, at, found) in [("a\rb", 1, 1), ("a\r\nb", 3, 2), ("a\r\nb", 1, 1)] {
        with(&editor, cx, |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, letter, Some(at..at), window, cx)
        });
        let caret = with(&editor, cx, |editor, _, cx| editor.selection(cx));
        assert_eq!(caret, found..found, "{letter:?} at {at}");
        compose(&editor, cx, "");
    }
}
