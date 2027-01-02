//! Another name, from F2 to the text and its history.

use crate::{testing::*, *};
use futures::channel::oneshot;
use gpui::{
    App, Entity, EntityInputHandler as _, Focusable as _, Task, TestAppContext, VisualTestContext,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Places = Vec<(std::ops::Range<usize>, bool)>;

const TEXT: &str = "😀 let 값 = 1;\nf(값, \"값\"); // 값\n값;\n";
/// The declaration and the uses, and not the string and the comment.
const USES: [std::ops::Range<usize>; 3] = [7..8, 16..17, 30..31];

struct Namer {
    found: RefCell<Result<Option<language::Rename>, String>>,
    /// The answers in turn.
    renamed: RefCell<Vec<Result<Option<Renamed>, String>>>,
    asked: RefCell<Vec<String>>,
    waits: RefCell<bool>,
    waiting: RefCell<Vec<oneshot::Sender<()>>>,
}

impl Namer {
    fn answer<T: 'static>(&self, answer: Result<Option<T>, String>, cx: &mut App) -> Answer<T> {
        if !*self.waits.borrow() {
            return Task::ready(answer);
        }
        let (go, gone) = oneshot::channel();
        self.waiting.borrow_mut().push(go);
        cx.spawn(async move |_| {
            _ = gone.await;
            answer
        })
    }

    /// The last question is answered first.
    fn let_go(&self, cx: &mut VisualTestContext) {
        for go in self.waiting.take().into_iter().rev() {
            _ = go.send(());
            cx.run_until_parked();
        }
    }

    fn will(&self, answer: Renamed) {
        self.renamed.borrow_mut().push(Ok(Some(answer)));
    }
}

impl LanguageHost for Namer {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(vec![]))
    }

    fn prepare_rename(&self, _: Request, cx: &mut App) -> Answer<language::Rename> {
        self.answer(self.found.borrow().clone(), cx)
    }

    fn rename(&self, _: Request, name: String, cx: &mut App) -> Answer<Renamed> {
        self.asked.borrow_mut().push(name);
        self.answer(self.renamed.borrow_mut().remove(0), cx)
    }
}

fn found() -> language::Rename {
    language::Rename {
        range: USES[1].clone(),
        places: USES.into(),
    }
}

fn to(name: &str) -> Vec<TextEdit> {
    USES.map(|range| change(range, name)).into()
}

fn named(
    read_only: bool,
    cx: &mut TestAppContext,
) -> (Entity<CodeEditor>, Heard, Rc<Namer>, &mut VisualTestContext) {
    let (editor, heard, cx) = open(TEXT, read_only, cx);
    let host = Rc::new(Namer {
        found: RefCell::new(Ok(Some(found()))),
        renamed: RefCell::default(),
        asked: RefCell::default(),
        waits: RefCell::default(),
        waiting: RefCell::default(),
    });
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx);
        editor.select(USES[1].start..USES[1].start, cx).unwrap();
    });
    heard.borrow_mut().clear();
    (editor, heard, host, cx)
}

fn all(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> (String, Places) {
    with(editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        (state.text().to_string(), state.selections())
    })
}

/// The name in the field, what is framed, and the conflicts.
type Shown = (String, Vec<String>, Vec<(Option<usize>, String)>);

fn shown(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<Shown> {
    cx.run_until_parked();
    with(editor, cx, |editor, _, cx| {
        let renaming = editor.renaming.as_ref()?;
        let text = editor.state.read(cx).text().to_string();
        let frames = renaming.frames.get_ranges(cx).into_iter();
        Some((
            renaming.field.read(cx).value().to_string(),
            frames.map(|range| text[range].to_string()).collect(),
            renaming.conflicts.clone(),
        ))
    })
}

fn failures(heard: &Heard) -> Vec<Failure> {
    let heard = heard.borrow();
    let found = heard.iter().filter_map(|event| match event {
        EditorEvent::CommandFailed { reason, .. } => Some(reason.clone()),
        _ => None,
    });
    found.collect()
}

#[gpui::test]
fn only_the_places_of_the_host_get_the_name(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = named(false, cx);
    // A caret in the second use, a selection after the third, and a place to come back to.
    let end = TEXT.len();
    let caret = TEXT.find("값, ").unwrap() + 3;
    let before: Places = vec![(caret..caret, false), (end - 2..end, true)];
    with(&editor, cx, |editor, _, cx| {
        let before = before.clone();
        editor
            .state
            .update(cx, |state, cx| state.set_selections(before, cx))
    });
    let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
    cx.simulate_keystrokes("f2");
    let names = vec!["값".to_string(); 3];
    assert_eq!(shown(&editor, cx), Some(("값".into(), names, vec![])));
    // The old name is selected, so that typing replaces it.
    cx.simulate_input("금액😀");
    host.will(Renamed::Edits(to("금액😀")));
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("enter");
    assert_eq!(shown(&editor, cx), None);
    assert_eq!(*host.asked.borrow(), ["금액😀"]);
    let new = "😀 let 금액😀 = 1;\nf(금액😀, \"값\"); // 값\n금액😀;\n";
    let (text, places) = all(&editor, cx);
    assert_eq!(text, new);
    assert_eq!(places.len(), 2);
    assert_eq!(places[1], (new.len() - 2..new.len(), true));
    let edits = heard.borrow().clone();
    let edits = edits
        .iter()
        .filter(|event| matches!(event, EditorEvent::Edited(_)));
    assert_eq!(edits.count(), 1);
    assert!(with(&editor, cx, |editor, _, _| editor.has_mark(mark)));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx), (TEXT.into(), before));
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(all(&editor, cx), (new.into(), places));
}

#[gpui::test]
fn with_a_conflict_nothing_changes_until_another_name(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = named(false, cx);
    let before = all(&editor, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("f");
    host.will(Renamed::Conflicts(vec![
        Conflict {
            range: Some(14..15),
            message: "있는 이름".into(),
        },
        Conflict {
            range: None,
            message: "다른 문서".into(),
        },
    ]));
    cx.simulate_keystrokes("enter");
    let conflicts = vec![
        (Some(2), "있는 이름".to_string()),
        (None, "다른 문서".to_string()),
    ];
    assert_eq!(shown(&editor, cx).unwrap().2, conflicts);
    assert_eq!(all(&editor, cx), before);
    assert!(heard.borrow().is_empty());
    // They were about the other name.
    cx.simulate_input("2");
    assert_eq!(shown(&editor, cx).unwrap().2, []);
    host.will(Renamed::Edits(to("f2")));
    cx.simulate_keystrokes("enter");
    assert_eq!(shown(&editor, cx), None);
    assert!(all(&editor, cx).0.contains("let f2 = 1;\nf(f2, \"값\")"));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx), before);
    // Escape, no name and the old name ask nothing.
    for keys in ["escape", "backspace enter", "enter"] {
        cx.simulate_keystrokes("f2");
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        assert_eq!(shown(&editor, cx), None, "{keys}");
        assert_eq!(all(&editor, cx), before, "{keys}");
    }
    assert_eq!(host.asked.borrow().len(), 2);
    cx.simulate_input("!");
    assert!(all(&editor, cx).0.contains("f(!값"));
}

#[gpui::test]
fn edits_elsewhere_are_turned_down(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = named(false, cx);
    let before = all(&editor, cx);
    let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
    let other = Failure::OtherPlaces;
    let missing = to("x")[..2].to_vec();
    let more = [to("x"), vec![change(20..21, "x")]].concat();
    let whole = vec![change(0..TEXT.encode_utf16().count(), "x")];
    let twice = [to("x"), vec![change(USES[0].clone(), "x")]].concat();
    let split = vec![change(1..2, "x")];
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("x");
    for (edits, failure) in [
        (missing, other.clone()),
        (more, other.clone()),
        (whole, other.clone()),
        (vec![], other),
        (twice, Failure::Edit(EditError::Overlapping)),
        (split, Failure::Edit(EditError::SplitsCharacter)),
    ] {
        heard.borrow_mut().clear();
        host.will(Renamed::Edits(edits));
        cx.simulate_keystrokes("enter");
        assert_eq!(failures(&heard), [failure]);
        // The user can still try another name.
        assert!(shown(&editor, cx).is_some());
        assert_eq!(all(&editor, cx), before);
    }
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(all(&editor, cx), before);
    assert!(with(&editor, cx, |editor, _, _| editor.has_mark(mark)));
}

#[gpui::test]
fn without_sound_places_no_name_is_asked_for(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = named(false, cx);
    let places = |places: Vec<Utf16Range>| {
        Ok(Some(language::Rename {
            range: USES[1].clone(),
            places,
        }))
    };
    let out = Failure::Edit(EditError::OutOfBounds);
    for (answer, failure) in [
        (Ok(None), Failure::NoName),
        (Err("고장".into()), Failure::Host("고장".into())),
        (places(vec![]), out.clone()),
        (places(vec![USES[0].clone()]), out.clone()),
        (places(vec![USES[1].clone(), 3..3]), out.clone()),
        (places(vec![USES[1].clone(), 90..91]), out),
        (
            places(vec![USES[1].clone(), USES[1].clone()]),
            Failure::Edit(EditError::Overlapping),
        ),
        (
            places(vec![USES[1].clone(), 0..1]),
            Failure::Edit(EditError::SplitsCharacter),
        ),
    ] {
        heard.borrow_mut().clear();
        *host.found.borrow_mut() = answer;
        cx.simulate_keystrokes("f2");
        assert_eq!(shown(&editor, cx), None);
        assert_eq!(failures(&heard), [failure]);
    }
    *host.waits.borrow_mut() = true;
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("f2");
    cx.executor().advance_clock(Duration::from_secs(6));
    assert_eq!(shown(&editor, cx), None);
    assert_eq!(failures(&heard), [Failure::TimedOut]);
}

#[gpui::test]
fn a_text_to_be_read_keeps_its_names(cx: &mut TestAppContext) {
    let (editor, heard, _, cx) = named(true, cx);
    cx.simulate_keystrokes("f2");
    assert_eq!(shown(&editor, cx), None);
    assert_eq!(failures(&heard), [Failure::Edit(EditError::ReadOnly)]);
}

#[gpui::test]
fn an_answer_for_another_name_or_text_is_dropped(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = named(false, cx);
    let before = all(&editor, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    *host.waits.borrow_mut() = true;
    // The name goes and comes back, and is asked for again: the first answer is not the one.
    cx.simulate_input("x");
    host.will(Renamed::Edits(to("first")));
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("y backspace");
    host.let_go(cx);
    assert_eq!(all(&editor, cx), before);
    assert_eq!(shown(&editor, cx).unwrap().0, "x");
    for name in ["old", "new"] {
        host.will(Renamed::Edits(to(name)));
        cx.simulate_keystrokes("enter");
    }
    host.let_go(cx);
    assert!(all(&editor, cx).0.contains("let new = 1"));
    cx.simulate_keystrokes("ctrl-z");
    // Closed, and with another host.
    for close in ["escape", ""] {
        *host.waits.borrow_mut() = false;
        cx.simulate_keystrokes("f2");
        cx.run_until_parked();
        cx.simulate_input("x");
        *host.waits.borrow_mut() = true;
        host.will(Renamed::Edits(to("late")));
        cx.simulate_keystrokes("enter");
        match close {
            "" => with(&editor, cx, |editor, _, cx| {
                editor.set_language_host(Some(host.clone()), cx)
            }),
            keys => cx.simulate_keystrokes(keys),
        }
        host.let_go(cx);
        assert_eq!(shown(&editor, cx), None);
        assert_eq!(all(&editor, cx).0, TEXT);
    }
    assert_eq!(failures(&heard), []);
}

#[gpui::test]
fn the_field_goes_with_the_text_and_the_focus(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = named(false, cx);
    type Act = fn(&mut CodeEditor, &mut gpui::Window, &mut gpui::Context<CodeEditor>);
    let acts: [Act; 4] = [
        |editor, _, cx| editor.select(0..0, cx).unwrap(),
        |editor, window, cx| {
            let version = editor.snapshot(cx).unwrap().version;
            let edit = change(0..0, "/");
            editor.edit(&key(), version, &[edit], window, cx).unwrap();
        },
        |editor, _, cx| editor.set_language_host(None, cx),
        |editor, window, cx| editor.focus_handle(cx).focus(window, cx),
    ];
    for (index, act) in acts.into_iter().enumerate() {
        with(&editor, cx, |editor, _, cx| {
            editor.set_language_host(Some(host.clone()), cx)
        });
        cx.simulate_keystrokes("f2");
        assert!(shown(&editor, cx).is_some(), "{index}");
        with(&editor, cx, act);
        assert_eq!(shown(&editor, cx), None, "{index}");
        // Typing goes on in the text.
        cx.simulate_input("k");
        assert!(all(&editor, cx).0.contains('k'), "{index}");
        cx.simulate_keystrokes("ctrl-z");
        with(&editor, cx, |editor, _, cx| {
            let text = editor.state.read(cx).text().to_string();
            let shift = text.len() - TEXT.len();
            editor.select(16 + shift..16 + shift, cx).unwrap()
        });
        // The answers of the host are for the text as it was.
        if index == 1 {
            cx.simulate_keystrokes("ctrl-z");
        }
    }
}

#[gpui::test]
fn a_letter_that_is_composed_in_the_field_has_its_keys(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = named(false, cx);
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    let field = with(&editor, cx, |editor, _, _| {
        editor.renaming.as_ref().unwrap().field.clone()
    });
    for key in ["enter", "escape"] {
        field.update_in(cx, |field, window, cx| {
            field.replace_and_mark_text_in_range(None, "금", None, window, cx)
        });
        cx.simulate_keystrokes(key);
        assert!(shown(&editor, cx).is_some(), "{key}");
        assert!(host.asked.borrow().is_empty(), "{key}");
        field.update_in(cx, |field, window, cx| field.unmark_text(window, cx));
    }
}
