//! What the host hears, and in which order, when the text changes, is saved, opened anew or composed in. A host relies on that order, so it
//! is written down here as it is: the text first, then whether it differs from the saved one, then the selection, then the caret.

use crate::{testing::*, *};
use gpui::{App, Entity, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc};

type All = Rc<RefCell<Vec<EditorEvent>>>;

/// Hears everything, also where the caret is.
fn listen(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> All {
    let all = All::default();
    let log = all.clone();
    cx.update(|_, cx| {
        let hear = move |_, event: &EditorEvent, _: &mut App| log.borrow_mut().push(event.clone());
        cx.subscribe(editor, hear).detach()
    });
    all
}

/// What was heard since the last time, in short: `edited 3`, `modified true`, `selection`, `caret 0:4`.
fn took(all: &All) -> Vec<String> {
    let events = std::mem::take(&mut *all.borrow_mut());
    let short = |event: &EditorEvent| match event {
        EditorEvent::Edited(version) => format!("edited {}", version.0),
        EditorEvent::ModifiedChanged(modified) => format!("modified {modified}"),
        EditorEvent::SelectionChanged => "selection".into(),
        EditorEvent::CaretMoved(at) => format!("caret {}:{}", at.line, at.column),
        other => format!("{other:?}"),
    };
    events.iter().map(short).collect()
}

fn save(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) {
    let snapshot = with(editor, cx, |editor, _, cx| editor.snapshot(cx).unwrap());
    with(editor, cx, |editor, _, cx| editor.mark_saved(&snapshot, cx)).unwrap();
}

#[gpui::test]
fn typing_tells_of_the_text_then_the_change_then_the_selection_then_the_caret(
    cx: &mut TestAppContext,
) {
    let (editor, _, cx) = open("ab\ncd", false, cx);
    let all = listen(&editor, cx);
    cx.simulate_input("x");
    assert_eq!(
        took(&all),
        ["edited 1", "modified true", "selection", "caret 0:1"]
    );
    cx.simulate_keystrokes("right");
    assert_eq!(took(&all), ["selection", "caret 0:2"]);
    cx.simulate_keystrokes("shift-right");
    assert_eq!(took(&all), ["selection", "caret 0:3"]);
    // The caret is where the end of the selection was.
    cx.simulate_input("y");
    assert_eq!(took(&all), ["edited 2", "selection"]);
}

#[gpui::test]
fn a_save_tells_only_when_the_text_is_the_saved_one(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab", false, cx);
    let all = listen(&editor, cx);
    cx.simulate_input("x");
    let old = with(&editor, cx, |editor, _, cx| editor.snapshot(cx).unwrap());
    // Undo takes back what was typed in one go, and the caret going elsewhere ends that.
    cx.simulate_keystrokes("right");
    cx.simulate_input("y");
    cx.simulate_keystrokes("right");
    took(&all);
    with(&editor, cx, |editor, _, cx| editor.mark_saved(&old, cx)).unwrap();
    assert_eq!(took(&all), [] as [&str; 0]);
    save(&editor, cx);
    assert_eq!(took(&all), ["modified false"]);
    cx.simulate_input("z");
    assert_eq!(
        took(&all),
        ["edited 3", "modified true", "selection", "caret 0:5"]
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(
        took(&all),
        ["edited 4", "modified false", "selection", "caret 0:4"]
    );
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(
        took(&all),
        ["edited 5", "modified true", "selection", "caret 0:5"]
    );
}

#[gpui::test]
fn the_host_hears_of_its_own_edits_and_selections(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab\ncd", false, cx);
    let all = listen(&editor, cx);
    cx.simulate_input("x");
    took(&all);
    let (own, version) = with(&editor, cx, |editor, _, _| {
        (editor.key().clone(), editor.version())
    });
    let edits = [change(0..1, "Q"), change(2..2, "\n")];
    with(&editor, cx, |editor, window, cx| {
        editor.edit(&own, version, &edits, window, cx)
    })
    .unwrap();
    assert_eq!(took(&all), ["edited 2"]);
    with(&editor, cx, |editor, _, cx| editor.select(0..2, cx)).unwrap();
    assert_eq!(took(&all), ["selection", "caret 0:2"]);
}

#[gpui::test]
fn a_letter_is_told_of_when_it_is_finished(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab", false, cx);
    let all = listen(&editor, cx);
    with(&editor, cx, |editor, _, cx| editor.select(0..2, cx)).unwrap();
    took(&all);
    // The status line follows the caret meanwhile.
    compose(&editor, cx, "ㅎ");
    assert_eq!(took(&all), ["caret 0:1"]);
    compose(&editor, cx, "하");
    assert_eq!(took(&all), [] as [&str; 0]);
    finish(&editor, cx, "한");
    assert_eq!(took(&all), ["edited 1", "modified true", "selection"]);
    // One that is taken back was never in the text.
    compose(&editor, cx, "ㄱ");
    compose(&editor, cx, "");
    assert_eq!(took(&all), ["caret 0:2", "caret 0:1"]);
}

#[gpui::test]
fn a_text_from_outside_is_no_edit(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab\ncd", false, cx);
    let all = listen(&editor, cx);
    cx.simulate_keystrokes("down right");
    cx.simulate_input("x");
    save(&editor, cx);
    took(&all);
    let document = Document {
        key: DocumentKey {
            generation: 2,
            ..key()
        },
        text: "new".into(),
        language: Language::TypeScript,
        read_only: false,
    };
    with(&editor, cx, |editor, window, cx| {
        editor.reload(document, window, cx)
    })
    .unwrap();
    // The caret was behind the end of the new text.
    assert_eq!(took(&all), ["selection", "caret 0:3"]);
    cx.simulate_input("1");
    assert_eq!(
        took(&all),
        ["edited 1", "modified true", "selection", "caret 0:4"]
    );
}

#[gpui::test]
fn a_selection_that_is_elsewhere_for_the_host_is_told_of(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab", false, cx);
    with(&editor, cx, |editor, _, cx| editor.select(2..2, cx)).unwrap();
    let all = listen(&editor, cx);
    let document = Document {
        key: DocumentKey {
            generation: 2,
            ..key()
        },
        text: "é".into(),
        language: Language::TypeScript,
        read_only: false,
    };
    with(&editor, cx, |editor, window, cx| {
        editor.reload(document, window, cx)
    })
    .unwrap();
    // Behind the two bytes of the letter as it was behind those of the two before: for the host it moved from 2 to 1.
    assert_eq!(
        with(&editor, cx, |editor, _, cx| editor.selection(cx)),
        1..1
    );
    assert_eq!(took(&all), ["selection", "caret 0:1"]);
}
