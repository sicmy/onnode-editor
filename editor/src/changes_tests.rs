//! Several documents are changed together or not at all, and only as they were shown.

use crate::{testing::*, *};
use gpui::{App, AppContext as _, Entity, Focusable as _, Task, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc, time::Duration};

const A: &str = "let 값 = 1;\n";
const B: &str = "😀 f(값);\n값;\n";

type Texts = Rc<RefCell<Vec<String>>>;

/// The document A, which has the window, and B beside it.
fn two(
    read_only: bool,
    cx: &mut TestAppContext,
) -> ([Entity<CodeEditor>; 2], Texts, &mut VisualTestContext) {
    let (a, _, cx) = open(A, false, cx);
    let b = cx.update(|window, cx| {
        let document = Document {
            key: DocumentKey {
                id: "B".into(),
                generation: 1,
            },
            text: B.into(),
            language: Language::TypeScript,
            read_only,
        };
        cx.new(|cx| CodeEditor::new(document, window, cx))
    });
    // What both texts are whenever one of them is told to be another.
    let heard = Texts::default();
    for editor in [&a, &b] {
        let (log, a, b) = (heard.clone(), a.clone(), b.clone());
        cx.update(|_, cx| {
            cx.subscribe(editor, move |_, event, cx| {
                if matches!(event, EditorEvent::Edited(_)) {
                    let texts = [&a, &b].map(|one| one.read(cx).settled.to_string());
                    log.borrow_mut().push(texts.concat());
                }
            })
            .detach()
        });
    }
    ([a, b], heard, cx)
}

fn of(editor: &Entity<CodeEditor>, cx: &VisualTestContext, edits: &[TextEdit]) -> DocumentChanges {
    editor.read_with(cx, |editor, _| DocumentChanges {
        key: editor.key().clone(),
        version: editor.version(),
        edits: edits.into(),
    })
}

/// Another name in both.
fn set(editors: &[Entity<CodeEditor>; 2], cx: &VisualTestContext) -> ChangeSet {
    let b = [change(5..6, "금액"), change(9..10, "금액")];
    let documents = vec![
        of(&editors[0], cx, &[change(4..5, "금액")]),
        of(&editors[1], cx, &b),
    ];
    ChangeSet { documents }
}

fn apply(
    set: &ChangeSet,
    editors: &[Entity<CodeEditor>],
    cx: &mut VisualTestContext,
) -> Result<Vec<u64>, Vec<EditError>> {
    let done = cx.update(|window, cx| apply_changes(set, editors, window, cx));
    cx.run_until_parked();
    let versions = |done: Vec<(DocumentKey, Version)>| done.iter().map(|one| one.1.0).collect();
    done.map(versions)
        .map_err(|problems| problems.iter().map(|one| one.1).collect())
}

fn texts(editors: &[Entity<CodeEditor>; 2], cx: &VisualTestContext) -> [String; 2] {
    editors
        .each_ref()
        .map(|editor| editor.read_with(cx, |editor, cx| editor.state.read(cx).text().to_string()))
}

fn preview(
    set: &ChangeSet,
    editors: &[Entity<CodeEditor>; 2],
    cx: &mut VisualTestContext,
) -> Result<Entity<ChangePreview>, ChangeProblems> {
    let sources = editors
        .each_ref()
        .map(|editor| editor.update(cx, |editor, cx| editor.snapshot(cx).unwrap()));
    cx.update(|window, cx| ChangePreview::new(set.clone(), &sources, window, cx))
}

fn wait(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
}

#[gpui::test]
fn all_documents_change_as_they_were_shown(cx: &mut TestAppContext) {
    let (editors, heard, cx) = two(false, cx);
    let set = set(&editors, cx);
    let preview = preview(&set, &editors, cx).unwrap();
    let mut shown = Vec::new();
    for index in 0..2 {
        preview.update_in(cx, |preview, window, cx| preview.choose(index, window, cx));
        wait(cx);
        shown.push(preview.read_with(cx, |preview, cx| {
            let diff = preview.diff().read(cx);
            assert!(diff.changes().count() > 0);
            diff.editor().read(cx).settled.to_string()
        }));
    }
    assert_eq!(apply(&set, &editors, cx), Ok(vec![1, 1]));
    let after = texts(&editors, cx);
    assert_eq!(after.as_slice(), shown);
    assert_eq!(after, ["let 금액 = 1;\n", "😀 f(금액);\n금액;\n"]);
    // Whoever heard of the first one found the second one done.
    assert_eq!(*heard.borrow(), vec![after.concat(); 2]);
    // One step in each, and each for itself.
    let undo = |editor: &Entity<CodeEditor>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.replace_root(cx, |window, cx| {
                gpui_component::Root::new(editor.clone(), window, cx)
            });
            editor.focus_handle(cx).focus(window, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-z");
    };
    undo(&editors[1], cx);
    assert_eq!(texts(&editors, cx), [after[0].as_str(), B]);
    undo(&editors[0], cx);
    assert_eq!(texts(&editors, cx), [A, B]);
}

#[gpui::test]
fn one_that_stands_against_it_stops_all(cx: &mut TestAppContext) {
    let (editors, heard, cx) = two(false, cx);
    let good = set(&editors, cx);
    let bad = |cx: &mut VisualTestContext, set: &ChangeSet, errors: &[EditError]| {
        assert_eq!(apply(set, &editors, cx), Err(errors.to_vec()));
        assert_eq!(texts(&editors, cx), [A, B]);
        assert!(heard.borrow().is_empty());
    };
    let with_edits = |edits: &[TextEdit]| {
        let mut set = good.clone();
        set.documents[1].edits = edits.into();
        set
    };
    let overlapping = with_edits(&[change(5..7, ""), change(6..8, "")]);
    bad(cx, &overlapping, &[EditError::Overlapping]);
    bad(
        cx,
        &with_edits(&[change(1..2, "")]),
        &[EditError::SplitsCharacter],
    );
    bad(
        cx,
        &with_edits(&[change(99..99, "")]),
        &[EditError::OutOfBounds],
    );
    let mut twice = good.clone();
    twice.documents.push(good.documents[1].clone());
    bad(cx, &twice, &[EditError::Duplicate; 2]);
    assert!(preview(&twice, &editors, cx).is_err());
    let mut other = good.clone();
    other.documents[1].version = Version(7);
    bad(cx, &other, &[EditError::Stale]);
    assert!(preview(&other, &editors, cx).is_err());
    let mut other = good.clone();
    other.documents[0].key.generation += 1;
    bad(cx, &other, &[EditError::Stale]);
    assert_eq!(
        apply(&good, &editors[..1], cx),
        Err(vec![EditError::NotOpen])
    );
    let three = [editors[0].clone(), editors[1].clone(), editors[1].clone()];
    assert_eq!(apply(&good, &three, cx), Err(vec![EditError::Duplicate]));
    assert_eq!(texts(&editors, cx), [A, B]);
    assert!(preview(&ChangeSet { documents: vec![] }, &editors, cx).is_err_and(|e| e.is_empty()));

    // A letter that is composed stays, and when it is taken back the set is right again.
    compose(&editors[1], cx, "ㅎ");
    assert_eq!(apply(&good, &editors, cx), Err(vec![EditError::Composing]));
    assert_eq!(texts(&editors, cx), [A.to_string(), format!("ㅎ{B}")]);
    with(&editors[1], cx, |editor, window, cx| {
        assert!(editor.is_composing(cx));
        editor.cancel_composition(window, cx);
    });
    assert_eq!(texts(&editors, cx), [A, B]);
    // Another text since.
    finish(&editors[1], cx, "x");
    heard.borrow_mut().clear();
    assert_eq!(apply(&good, &editors, cx), Err(vec![EditError::Stale]));
    assert_eq!(texts(&editors, cx), [A.to_string(), format!("x{B}")]);
    assert!(heard.borrow().is_empty());

    let (editors, _, cx) = two(true, cx);
    let good = set(&editors, cx);
    assert_eq!(apply(&good, &editors, cx), Err(vec![EditError::ReadOnly]));
    assert_eq!(texts(&editors, cx), [A, B]);
}

#[gpui::test]
fn the_keys_choose_apply_and_cancel(cx: &mut TestAppContext) {
    let (editors, heard, cx) = two(false, cx);
    let set = set(&editors, cx);
    let preview = preview(&set, &editors, cx).unwrap();
    let told = Rc::<RefCell<Vec<PreviewEvent>>>::default();
    let log = told.clone();
    cx.update(|window, cx| {
        cx.subscribe(&preview, move |_, event, _| log.borrow_mut().push(*event))
            .detach();
        window.replace_root(cx, |window, cx| {
            gpui_component::Root::new(preview.clone(), window, cx)
        });
        preview.focus_handle(cx).focus(window, cx);
    });
    wait(cx);
    let first = preview.read_with(cx, |preview, _| preview.diff().downgrade());
    cx.simulate_keystrokes("down");
    wait(cx);
    assert_eq!(preview.read_with(cx, |preview, _| preview.chosen()), 1);
    // The copy of the first one is gone.
    assert!(first.upgrade().is_none());
    let caret = |cx: &mut VisualTestContext| {
        preview.read_with(cx, |preview, cx| {
            let editor = preview.diff().read(cx).editor().read(cx);
            editor.selection(cx).start
        })
    };
    let before = caret(cx);
    cx.simulate_keystrokes("f7 f7");
    wait(cx);
    // Neither restoring nor typing does anything to the copy or to the documents.
    let copy = preview.read_with(cx, |preview, cx| preview.diff().read(cx).editor().clone());
    copy.update_in(cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx)
    });
    let shown = seen(&copy, cx).0;
    cx.simulate_keystrokes("ctrl-alt-z enter backspace");
    cx.simulate_input("x");
    assert_eq!(seen(&copy, cx).0, shown);
    assert_eq!(caret(cx), before);
    assert!(told.borrow().is_empty());
    cx.simulate_keystrokes("escape");
    assert_eq!(told.take(), [PreviewEvent::Cancel]);
    preview.update_in(cx, |preview, window, cx| {
        preview.focus_handle(cx).focus(window, cx)
    });
    cx.simulate_keystrokes("enter escape");
    assert_eq!(told.take(), [PreviewEvent::Apply, PreviewEvent::Cancel]);
    // After a refusal: only a letter that is composed passes.
    let key = set.documents[1].key.clone();
    for (error, applies) in [(EditError::Composing, true), (EditError::Stale, false)] {
        preview.update(cx, |preview, cx| {
            preview.show_problems(vec![(key.clone(), error)], cx)
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        assert_eq!(!told.take().is_empty(), applies);
    }
    assert_eq!(texts(&editors, cx), [A, B]);
    assert!(heard.borrow().is_empty());
}

/// Has one fix, and one other name for the first word.
struct Host(RefCell<Option<ChangeSet>>);

impl LanguageHost for Host {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(vec![]))
    }

    fn fixes(&self, _: Request, _: Utf16Range, _: &mut App) -> Answer<Vec<Fix>> {
        Task::ready(Ok(Some(vec![Fix {
            title: "extract".into(),
            changes: FixChanges::Proposed(self.0.borrow().clone().unwrap()),
            is_preferred: true,
        }])))
    }

    fn prepare_rename(&self, _: Request, _: &mut App) -> Answer<Rename> {
        Task::ready(Ok(Some(Rename {
            range: 9..10,
            places: vec![9..10, 12..13],
        })))
    }

    fn rename(&self, _: Request, _: String, _: &mut App) -> Answer<Renamed> {
        Task::ready(Ok(self.0.borrow().clone().map(Renamed::Changes)))
    }
}

#[gpui::test]
fn only_a_sound_set_is_proposed(cx: &mut TestAppContext) {
    let page = "<script> a; a;</script><p>x</p>";
    let (editor, heard, cx) = open_as(Language::Html, page, false, cx);
    let host = Rc::new(Host(RefCell::default()));
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx);
        editor.select(9..9, cx).unwrap();
    });
    cx.run_until_parked();
    let own = |edits: &[TextEdit], cx: &VisualTestContext| of(&editor, cx, edits);
    let other = DocumentChanges {
        key: DocumentKey {
            id: "B".into(),
            generation: 1,
        },
        version: Version(3),
        edits: vec![change(0..0, "x")],
    };
    let both = [change(9..10, "b"), change(12..13, "b")];
    let mut old = own(&both, cx);
    old.version = Version(9);
    let set = |documents: &[DocumentChanges]| ChangeSet {
        documents: documents.into(),
    };
    // What is proposed, and why it is not.
    let told = |keys: &str, set: &ChangeSet, cx: &mut VisualTestContext| {
        *host.0.borrow_mut() = Some(set.clone());
        heard.borrow_mut().clear();
        for keys in keys.split('|') {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        }
        cx.simulate_keystrokes("escape");
        assert_eq!(seen(&editor, cx).0, page);
        let heard = heard.borrow();
        let found = heard.iter().find_map(|event| match event {
            EditorEvent::ChangesProposed(set) => Some(Ok(set.clone())),
            EditorEvent::CommandFailed { reason, .. } => Some(Err(reason.clone())),
            _ => None,
        });
        found.unwrap()
    };
    let rename = "f2|b|enter";
    let good = set(&[other.clone(), own(&both, cx)]);
    assert_eq!(told(rename, &good, cx), Ok(good.clone()));
    let stale = Failure::Edit(EditError::Stale);
    let duplicate = Failure::Edit(EditError::Duplicate);
    let bad = [
        (
            set(&[own(&both[..1], cx), other.clone()]),
            Failure::OtherPlaces,
        ),
        (set(std::slice::from_ref(&other)), stale.clone()),
        (set(&[old.clone(), other.clone()]), stale.clone()),
        (set(&[own(&both, cx), own(&both, cx)]), duplicate.clone()),
    ];
    for (set, reason) in bad {
        assert_eq!(told(rename, &set, cx), Err(reason));
    }

    // Within the script a function may be put anywhere, but not beyond it.
    let fix = "ctrl-.|enter";
    let within = [change(9..11, "f();"), change(14..14, "function f() {}")];
    let good = set(&[own(&within, cx), other.clone()]);
    assert_eq!(told(fix, &good, cx), Ok(good.clone()));
    let beyond = [change(9..11, "f();"), change(26..26, "function f() {}")];
    let outside = Failure::Edit(EditError::OutsidePart);
    let bad = [
        (set(&[own(&beyond, cx), other.clone()]), outside),
        (set(&[other]), stale.clone()),
        (set(&[old]), stale),
    ];
    for (set, reason) in bad {
        assert_eq!(told(fix, &set, cx), Err(reason));
    }
}
