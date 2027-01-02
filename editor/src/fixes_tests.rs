//! What the host changes for the user, from the key to the text and its history.

use crate::{testing::*, *};
use futures::channel::oneshot;
use gpui::{App, Entity, EntityInputHandler as _, Task, TestAppContext, VisualTestContext};
use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

type Places = Vec<(Range<usize>, bool)>;

/// Gives the prepared answer, at once or when it is let go.
#[derive(Default)]
struct Mender {
    format: RefCell<Option<Result<Vec<TextEdit>, String>>>,
    fixes: RefCell<Vec<Fix>>,
    asked: RefCell<Vec<Option<Utf16Range>>>,
    waits: RefCell<bool>,
    waiting: RefCell<Vec<oneshot::Sender<()>>>,
}

impl Mender {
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

    fn let_go(&self, cx: &mut VisualTestContext) {
        for go in self.waiting.take() {
            _ = go.send(());
        }
        cx.run_until_parked();
    }
}

impl LanguageHost for Mender {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(vec![]))
    }

    fn format(&self, _: Request, range: Option<Utf16Range>, cx: &mut App) -> Answer<Vec<TextEdit>> {
        self.asked.borrow_mut().push(range);
        let answer = self.format.borrow().clone().transpose();
        self.answer(answer, cx)
    }

    fn fixes(&self, _: Request, range: Utf16Range, cx: &mut App) -> Answer<Vec<Fix>> {
        self.asked.borrow_mut().push(Some(range));
        let fixes = self.fixes.borrow().clone();
        self.answer(Ok(Some(fixes)), cx)
    }
}

fn mended<'a>(
    text: &str,
    read_only: bool,
    cx: &'a mut TestAppContext,
) -> (
    Entity<CodeEditor>,
    Heard,
    Rc<Mender>,
    &'a mut VisualTestContext,
) {
    let (editor, heard, cx) = open(text, read_only, cx);
    let host = Rc::new(Mender::default());
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx)
    });
    (editor, heard, host, cx)
}

fn set(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, places: &Places) {
    with(editor, cx, |editor, _, cx| {
        editor
            .state
            .update(cx, |state, cx| state.set_selections(places.clone(), cx))
    });
}

/// The text and all selections, in bytes.
fn all(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> (String, Places) {
    with(editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        (state.text().to_string(), state.selections())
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

fn edits(heard: &Heard) -> usize {
    let is_edit = |event: &&EditorEvent| matches!(event, EditorEvent::Edited(_));
    heard.borrow().iter().filter(is_edit).count()
}

fn listed(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<(usize, usize)> {
    cx.run_until_parked();
    with(editor, cx, |editor, _, _| {
        let fixes = editor.fixes.as_ref()?;
        Some((fixes.found.len(), fixes.chosen))
    })
}

fn fix(title: &str, edits: Vec<TextEdit>, is_preferred: bool) -> Fix {
    Fix {
        title: title.into(),
        changes: FixChanges::Here(edits),
        is_preferred,
    }
}

#[gpui::test]
fn a_whole_text_laid_out_anew_keeps_everybody_in_place(cx: &mut TestAppContext) {
    let old = "a=1;\n가나 = 😀;\n다 = 2;\nb=3;\n";
    let new = "a = 1;\r\n가나 = 😀;\r\n다 = 2;\r\nb = 3;\r\n";
    let (editor, heard, host, cx) = mended(old, false, cx);
    // Backwards over the second name, and a caret in the last line.
    let before: Places = vec![(5..11, true), (old.len() - 5..old.len() - 5, false)];
    set(&editor, cx, &before);
    let mark = with(&editor, cx, |editor, _, cx| editor.mark(cx));
    cx.simulate_keystrokes("end");
    cx.simulate_input("x");
    let typed = all(&editor, cx);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx).0, old);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(all(&editor, cx).0, typed.0);
    cx.simulate_keystrokes("ctrl-z");
    set(&editor, cx, &before);
    let whole = change(0..old.encode_utf16().count(), new);
    *host.format.borrow_mut() = Some(Ok(vec![whole]));
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("shift-alt-f");
    cx.run_until_parked();
    let new = new.replace('\r', "");
    let b = new.len() - 7;
    let after: Places = vec![(7..13, true), (b..b, false)];
    assert_eq!(all(&editor, cx), (new.clone(), after.clone()));
    assert_eq!((edits(&heard), failures(&heard)), (1, vec![]));
    assert_eq!(*host.asked.borrow(), [None]);
    // One step, and the carets come along both ways.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx), (old.into(), before));
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(all(&editor, cx), (new, after));
    assert!(with(&editor, cx, |editor, _, cx| editor.go_to_mark(mark, cx)));
    assert_eq!(all(&editor, cx).1[0], (7..13, true));
}

#[gpui::test]
fn undo_of_a_change_leaves_what_was_typed_before(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = mended("a;\n", false, cx);
    cx.simulate_input("x");
    *host.format.borrow_mut() = Some(Ok(vec![change(2..2, " "), change(3..3, " ")]));
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("shift-alt-f");
    cx.run_until_parked();
    assert_eq!(all(&editor, cx).0, "xa ; \n");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx).0, "xa;\n");
    // A text that is laid out already is no step.
    *host.format.borrow_mut() = Some(Ok(vec![change(0..3, "xa;")]));
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("shift-alt-f");
    cx.run_until_parked();
    assert_eq!((edits(&heard), failures(&heard)), (0, vec![]));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx).0, "a;\n");
}

#[gpui::test]
fn only_the_selection_is_laid_out(cx: &mut TestAppContext) {
    let text = "가=1;\n나=2;\n다=3;\n";
    let (editor, heard, host, cx) = mended(text, false, cx);
    cx.simulate_keystrokes("ctrl-k ctrl-f");
    assert_eq!(failures(&heard), [Failure::NothingSelected]);
    assert!(host.asked.borrow().is_empty());
    // The second line, without its end.
    let selected: Places = vec![(7..13, false)];
    set(&editor, cx, &selected);
    // One edit is within it, and the other beyond by a letter.
    let within = [change(6..6, " "), change(5..5, "\t"), change(9..9, "!")];
    let beyond = change(10..10, "?");
    heard.borrow_mut().clear();
    *host.format.borrow_mut() = Some(Ok([&within[..], &[beyond]].concat()));
    cx.simulate_keystrokes("ctrl-k ctrl-f");
    cx.run_until_parked();
    assert_eq!(failures(&heard), [Failure::OutsideSelection]);
    assert_eq!(all(&editor, cx), (text.into(), selected));
    assert_eq!(*host.asked.borrow(), [Some(5..9)]);
    *host.format.borrow_mut() = Some(Ok(within.into()));
    cx.simulate_keystrokes("ctrl-k ctrl-f");
    cx.run_until_parked();
    assert_eq!(all(&editor, cx).0, "가=1;\n\t나 =2;!\n다=3;\n");
    // Nothing of what was turned down is in the history.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx).0, text);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx).0, text);
}

#[gpui::test]
fn a_failure_is_told_and_changes_nothing(cx: &mut TestAppContext) {
    let text = "a😀b";
    let (editor, heard, host, cx) = mended(text, false, cx);
    for (answer, failure) in [
        (Err("고장".to_string()), Failure::Host("고장".into())),
        (
            Ok(vec![change(0..0, "x"), change(2..3, "y")]),
            Failure::Edit(EditError::SplitsCharacter),
        ),
        (
            Ok(vec![change(0..3, "x"), change(1..4, "y")]),
            Failure::Edit(EditError::Overlapping),
        ),
    ] {
        heard.borrow_mut().clear();
        *host.format.borrow_mut() = Some(answer);
        cx.simulate_keystrokes("shift-alt-f");
        cx.run_until_parked();
        assert_eq!(failures(&heard), [failure]);
        assert_eq!(edits(&heard), 0);
        assert_eq!(all(&editor, cx).0, text);
    }
    // A host that never answers.
    *host.waits.borrow_mut() = true;
    for keys in ["shift-alt-f", "ctrl-."] {
        heard.borrow_mut().clear();
        cx.simulate_keystrokes(keys);
        cx.executor().advance_clock(Duration::from_secs(6));
        cx.run_until_parked();
        assert_eq!(failures(&heard), [Failure::TimedOut], "{keys}");
    }
}

#[gpui::test]
fn a_text_to_be_read_is_not_changed(cx: &mut TestAppContext) {
    let (_, heard, host, cx) = mended("a", true, cx);
    cx.simulate_keystrokes("shift-alt-f");
    cx.simulate_keystrokes("ctrl-.");
    let read_only = Failure::Edit(EditError::ReadOnly);
    assert_eq!(failures(&heard), [read_only.clone(), read_only]);
    assert!(host.asked.borrow().is_empty());
}

#[gpui::test]
fn a_late_answer_changes_nothing_and_is_not_told(cx: &mut TestAppContext) {
    let (editor, heard, host, cx) = mended("ab\ncd\n", false, cx);
    *host.waits.borrow_mut() = true;
    *host.format.borrow_mut() = Some(Ok(vec![change(0..0, "!")]));
    *host.fixes.borrow_mut() = vec![fix("!", vec![change(0..0, "!")], false)];
    for keys in ["shift-alt-f", "ctrl-."] {
        for meanwhile in ["right left", "x backspace", "shift-right left", "ctrl-g"] {
            heard.borrow_mut().clear();
            cx.simulate_keystrokes(keys);
            cx.simulate_keystrokes(meanwhile);
            host.let_go(cx);
            assert_eq!(all(&editor, cx).0, "ab\ncd\n", "{keys} {meanwhile}");
            assert_eq!(listed(&editor, cx), None, "{keys} {meanwhile}");
            assert_eq!(failures(&heard), [], "{keys} {meanwhile}");
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_keystrokes(keys);
        compose(&editor, cx, "ㅎ");
        host.let_go(cx);
        with(&editor, cx, |editor, window, cx| {
            editor.cancel_composition(window, cx)
        });
        assert_eq!(all(&editor, cx).0, "ab\ncd\n");
        cx.simulate_keystrokes(keys);
        with(&editor, cx, |editor, _, cx| {
            editor.set_language_host(Some(host.clone()), cx)
        });
        host.let_go(cx);
        assert_eq!(
            (all(&editor, cx).0.as_str(), listed(&editor, cx)),
            ("ab\ncd\n", None)
        );
    }
}

#[gpui::test]
fn a_fix_is_chosen_and_done_in_one_step(cx: &mut TestAppContext) {
    let text = "// 😀\n조희();\n";
    let (editor, heard, host, cx) = mended(text, false, cx);
    let called = 6..8;
    *host.fixes.borrow_mut() = vec![
        fix("이름 바꾸기", vec![change(called.clone(), "조회")], false),
        fix(
            "가져오기",
            vec![
                change(called.clone(), "조회"),
                change(0..0, "import { 조회 } from \"공통\";\n"),
            ],
            true,
        ),
        fix("틀린 수정", vec![change(0..999, "")], false),
    ];
    with(&editor, cx, |editor, _, cx| editor.select(7..7, cx)).unwrap();
    let before = all(&editor, cx);
    cx.simulate_keystrokes("ctrl-.");
    assert_eq!(listed(&editor, cx), Some((3, 1)));
    // The keys are the list's.
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("down down down x backspace escape");
    assert_eq!(listed(&editor, cx), None);
    assert_eq!(all(&editor, cx), before);
    assert!(heard.borrow().is_empty());
    cx.simulate_keystrokes("ctrl-.");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let import = "import { 조회 } from \"공통\";\n";
    let (now, places) = all(&editor, cx);
    assert_eq!(now, format!("{import}// 😀\n조회();\n"));
    // One caret, where it was.
    let at = before.1[0].0.start + import.len();
    assert_eq!(places, [(at..at, false)]);
    assert_eq!(edits(&heard), 1);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(all(&editor, cx), before);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(all(&editor, cx), (now, places));
    cx.simulate_keystrokes("ctrl-z");
    // One that does not fit is told of when it is chosen.
    cx.simulate_keystrokes("ctrl-.");
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    assert_eq!(failures(&heard), [Failure::Edit(EditError::OutOfBounds)]);
    assert_eq!(all(&editor, cx), before);
    // Typing goes on in the text.
    cx.simulate_input("!");
    assert!(all(&editor, cx).0.contains("조!희"));
}

#[gpui::test]
fn the_list_of_fixes_goes_with_what_it_was_for(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = mended("ab", false, cx);
    *host.fixes.borrow_mut() = vec![fix("!", vec![change(0..0, "!")], false)];
    type Act = fn(&mut CodeEditor, &mut gpui::Window, &mut gpui::Context<CodeEditor>);
    let acts: [Act; 4] = [
        |editor, _, cx| editor.select(1..1, cx).unwrap(),
        |editor, window, cx| {
            let version = editor.snapshot(cx).unwrap().version;
            let edit = change(2..2, "c");
            editor.edit(&key(), version, &[edit], window, cx).unwrap();
        },
        |editor, _, cx| editor.set_language_host(None, cx),
        |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
            editor.commit_composition(window, cx);
        },
    ];
    for (index, act) in acts.into_iter().enumerate() {
        with(&editor, cx, |editor, _, cx| {
            editor.set_language_host(Some(host.clone()), cx);
            editor.select(0..0, cx).unwrap();
        });
        cx.simulate_keystrokes("ctrl-.");
        assert_eq!(listed(&editor, cx), Some((1, 0)), "{index}");
        with(&editor, cx, act);
        assert_eq!(listed(&editor, cx), None, "{index}");
        cx.simulate_input("k");
        assert!(all(&editor, cx).0.contains('k'), "{index}");
        cx.simulate_keystrokes("backspace");
    }
}

#[gpui::test]
fn edits_side_by_side_keep_the_order_of_the_text(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = mended("ab", false, cx);
    let before = all(&editor, cx);
    let edits = [change(0..1, "aX"), change(1..2, "Yb")];
    for edits in [edits.to_vec(), edits.iter().rev().cloned().collect()] {
        *host.format.borrow_mut() = Some(Ok(edits));
        cx.simulate_keystrokes("shift-alt-f");
        cx.run_until_parked();
        let after = all(&editor, cx);
        assert_eq!(after.0, "aXYb");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(all(&editor, cx), before);
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(all(&editor, cx), after);
        cx.simulate_keystrokes("ctrl-z");
    }
    // Several insertions at one place come in the order of the host.
    *host.format.borrow_mut() = Some(Ok(vec![change(1..1, "1"), change(1..1, "2")]));
    cx.simulate_keystrokes("shift-alt-f");
    cx.run_until_parked();
    assert_eq!(all(&editor, cx).0, "a12b");
}
