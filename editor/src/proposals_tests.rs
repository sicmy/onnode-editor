//! What is proposed is no part of the text until it is taken, and only as much of it as was taken.

use crate::{proposals::steps, split_tests::*, testing::*, *};
use gpui::{App, Entity, Task, TestAppContext, VisualTestContext};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

/// Proposes always the same.
#[derive(Default)]
struct Host {
    text: RefCell<String>,
    asked: Cell<usize>,
    candidates: RefCell<Vec<&'static str>>,
    /// Answers after a while.
    is_slow: Cell<bool>,
}

impl LanguageHost for Host {
    fn completions(&self, request: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let found = self.candidates.borrow().clone().into_iter();
        let found = found.map(|name| Completion::new(name, change(request.at..request.at, name)));
        Task::ready(Ok(found.collect()))
    }

    fn proposal(&self, _: Request, cx: &mut App) -> Answer<Proposal> {
        self.asked.set(self.asked.get() + 1);
        let text = self.text.borrow().clone();
        let answer = Ok(Some(Proposal { text }));
        if !self.is_slow.get() {
            return Task::ready(answer);
        }
        let timer = cx.background_executor().timer(Duration::from_secs(1));
        cx.background_spawn(async move {
            timer.await;
            answer
        })
    }
}

use gpui::AppContext as _;

fn proposing(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, text: &str) -> Rc<Host> {
    let host = Rc::new(Host::default());
    *host.text.borrow_mut() = text.into();
    with(editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx);
        let end = editor.snapshot(cx).unwrap().text.encode_utf16().count();
        editor.select(end..end, cx).unwrap();
    });
    host
}

fn pause(cx: &mut VisualTestContext, milliseconds: u64) {
    cx.run_until_parked();
    let wait = Duration::from_millis(milliseconds);
    cx.executor().advance_clock(wait);
    cx.run_until_parked();
}

fn left(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| editor.proposal().map(String::from))
}

fn ask(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<String> {
    cx.simulate_keystrokes("alt-\\");
    left(editor, cx)
}

#[gpui::test]
fn a_part_is_taken_and_the_rest_dropped(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("x = ", false, cx);
    proposing(&editor, cx, "alpha beta gamma");
    assert_eq!(ask(&editor, cx).as_deref(), Some("alpha beta gamma"));
    assert_eq!(seen(&editor, cx), ("x = ".into(), 0, 4..4));
    // At once one after the other, and two steps all the same.
    cx.simulate_keystrokes("ctrl-right ctrl-right");
    assert_eq!(left(&editor, cx).as_deref(), Some(" gamma"));
    assert_eq!(seen(&editor, cx), ("x = alpha beta".into(), 2, 14..14));
    cx.simulate_keystrokes("escape");
    assert_eq!(left(&editor, cx), None);
    let steps = [
        ("ctrl-z", "x = alpha", 9),
        ("ctrl-z", "x = ", 4),
        ("ctrl-y", "x = alpha", 9),
        ("ctrl-y", "x = alpha beta", 14),
        ("ctrl-z", "x = alpha", 9),
        ("ctrl-z", "x = ", 4),
    ];
    for (index, (keys, text, at)) in steps.into_iter().enumerate() {
        cx.simulate_keystrokes(keys);
        let version = index as u64 + 3;
        assert_eq!(seen(&editor, cx), (text.into(), version, at..at));
        assert_eq!(left(&editor, cx), None);
    }
    // Undo right after a word drops the rest, and Tab takes all in one step.
    ask(&editor, cx);
    cx.simulate_keystrokes("ctrl-right ctrl-z");
    assert_eq!(left(&editor, cx), None);
    ask(&editor, cx);
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).0, "x = alpha beta gamma");
    assert_eq!(left(&editor, cx), None);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, "x = ");
    // Without a proposal the keys are what they were.
    cx.simulate_keystrokes("home ctrl-right");
    assert_ne!(seen(&editor, cx).2, 0..0);
}

#[gpui::test]
fn who_types_the_same_keeps_the_rest_and_the_usual_history(cx: &mut TestAppContext) {
    let mut undone = Vec::new();
    for proposes in [true, false] {
        let (editor, _, cx) = open("", false, cx);
        proposing(&editor, cx, "alpha beta");
        with(&editor, cx, |editor, _, cx| {
            editor.set_proposals(proposes, cx)
        });
        let shown = ask(&editor, cx);
        assert_eq!(shown.is_some(), proposes);
        for letter in ["a", "l", "p", "h", "a", " "] {
            cx.simulate_input(letter);
        }
        let rest = left(&editor, cx);
        assert_eq!(rest.as_deref(), proposes.then_some("beta"));
        cx.simulate_input("x");
        assert_eq!(left(&editor, cx), None);
        let mut texts = Vec::new();
        for _ in 0..4 {
            cx.simulate_keystrokes("ctrl-z");
            texts.push(seen(&editor, cx).0);
        }
        undone.push(texts);
    }
    assert_eq!(undone[0], undone[1]);
    // What is typed and what is taken are different steps.
    let (editor, _, cx) = open("", false, cx);
    proposing(&editor, cx, "alpha beta");
    ask(&editor, cx);
    cx.simulate_input("al");
    cx.simulate_keystrokes("ctrl-right");
    cx.simulate_input(" b");
    assert_eq!(left(&editor, cx).as_deref(), Some("eta"));
    for text in ["alpha", "al", ""] {
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, text);
    }
    // The same put in by others is no typing.
    ask(&editor, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("al".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen(&editor, cx).0, "al");
    assert_eq!(left(&editor, cx), None);
    cx.simulate_keystrokes("ctrl-z");
    ask(&editor, cx);
    with(&editor, cx, |editor, window, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        let edits = [change(0..0, "al")];
        let edited = editor.edit(&snapshot.key, snapshot.version, &edits, window, cx);
        edited.unwrap();
    });
    assert_eq!(left(&editor, cx), None);
    cx.simulate_keystrokes("ctrl-z");
    // To the last letter, and nothing is left.
    ask(&editor, cx);
    cx.simulate_input("alpha beta");
    assert_eq!(left(&editor, cx), None);
}

#[gpui::test]
fn it_is_asked_for_when_the_typing_pauses(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    let host = proposing(&editor, cx, "!");
    cx.simulate_input("a");
    pause(cx, 200);
    cx.simulate_input("b");
    pause(cx, 200);
    assert_eq!(host.asked.get(), 0);
    pause(cx, 200);
    assert_eq!(left(&editor, cx).as_deref(), Some("!"));
    assert_eq!(host.asked.get(), 1);
    // Escape is for the one that would come too.
    cx.simulate_keystrokes("escape");
    cx.simulate_input("b");
    pause(cx, 200);
    cx.simulate_keystrokes("escape");
    pause(cx, 900);
    assert_eq!((left(&editor, cx), host.asked.get()), (None, 1));
    // Not while there are candidates.
    *host.candidates.borrow_mut() = vec!["c"];
    cx.simulate_input("c");
    pause(cx, 900);
    assert_eq!((left(&editor, cx), host.asked.get()), (None, 1));
    host.candidates.borrow_mut().clear();
    // Not in front of something, nor for several carets, nor when it is switched off.
    cx.simulate_keystrokes("escape left");
    cx.simulate_input("d");
    pause(cx, 900);
    assert_eq!(ask(&editor, cx), None);
    cx.simulate_keystrokes("end enter ctrl-alt-up");
    assert_eq!(ask(&editor, cx), None);
    cx.simulate_keystrokes("escape ctrl-end");
    with(&editor, cx, |editor, _, cx| editor.set_proposals(false, cx));
    cx.simulate_input("e");
    pause(cx, 900);
    assert_eq!((ask(&editor, cx), host.asked.get()), (None, 1));
    // Of several lines nothing is shown, and of none neither.
    with(&editor, cx, |editor, _, cx| editor.set_proposals(true, cx));
    for text in ["one\ntwo", "one\r\n", "", "a\tb"] {
        *host.text.borrow_mut() = text.into();
        assert_eq!(ask(&editor, cx), None, "{text:?}");
    }
    let (editor, _, cx) = open("a", true, cx);
    proposing(&editor, cx, "!");
    assert_eq!(ask(&editor, cx), None);
}

#[gpui::test]
fn tab_goes_through_a_snippet_first(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    let host = proposing(&editor, cx, "!");
    with(&editor, cx, |editor, window, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        let snippet = change(0..0, "f\n$1\n$2\n$0");
        editor
            .insert_snippet(&snapshot.key, snapshot.version, &snippet, window, cx)
            .unwrap();
    });
    // Nor when it is asked for.
    assert_eq!(ask(&editor, cx), None);
    cx.simulate_input("a");
    pause(cx, 900);
    assert_eq!((ask(&editor, cx), host.asked.get()), (None, 0));
    cx.simulate_keystrokes("tab");
    pause(cx, 900);
    assert_eq!(left(&editor, cx), None);
    cx.simulate_input("b");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("c");
    pause(cx, 900);
    assert_eq!(left(&editor, cx).as_deref(), Some("!"));
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).0, "f\na\nb\nc!");
}

#[gpui::test]
fn a_late_proposal_has_nobody_to_go_to(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes_as(Language::TypeScript, "ab", cx);
    let host = proposing(&editor, cx, "!");
    host.is_slow.set(true);
    let ask = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("alt-\\");
        cx.run_until_parked();
    };
    let gone = |cx: &mut VisualTestContext| {
        pause(cx, 1500);
        assert_eq!(left(&editor, cx), None);
    };
    ask(cx);
    pause(cx, 1500);
    assert!(left(&editor, cx).is_some());
    ask(cx);
    cx.simulate_keystrokes("escape");
    gone(cx);
    ask(cx);
    cx.simulate_keystrokes("left right");
    gone(cx);
    ask(cx);
    compose(&editor, cx, "ㅎ");
    gone(cx);
    with(&editor, cx, |editor, window, cx| {
        editor.cancel_composition(window, cx)
    });
    ask(cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(None, cx);
        editor.set_language_host(Some(host.clone()), cx);
    });
    gone(cx);
    // The other pane has its caret at the same place.
    let other = copy(&split, cx);
    other.update(cx, |state, cx| state.set_selected_range(2..2, cx));
    ask(cx);
    go(&split, Pane::Second, cx);
    gone(cx);
    // One that is there goes with the pane, with a letter that is composed, and with the focus.
    host.is_slow.set(false);
    for index in 0..3 {
        ask(cx);
        assert!(left(&editor, cx).is_some());
        match index {
            0 => go(&split, Pane::First, cx),
            1 => compose(&editor, cx, "ㅎ"),
            _ => cx.update(|window, cx| window.blur(cx)),
        }
        assert_eq!(left(&editor, cx), None, "{index}");
        with(&editor, cx, |editor, window, cx| {
            editor.cancel_composition(window, cx)
        });
    }
    assert_eq!(seen(&editor, cx).0, "ab");
}

#[gpui::test]
fn the_rest_stays_in_the_script_it_was_for(cx: &mut TestAppContext) {
    let page = "<script>\nlet a = \n</script>";
    let at = 17;
    let cases = [
        ("one two", Some(" two")),
        // The word that closes the tag takes the caret out of the script.
        ("</script> <b>", Some("/script> <b>")),
    ];
    for (text, rest) in cases {
        let (editor, _, cx) = open_as(Language::Html, page, false, cx);
        proposing(&editor, cx, text);
        with(&editor, cx, |editor, _, cx| {
            editor.select(at..at, cx).unwrap()
        });
        assert_eq!(ask(&editor, cx).as_deref(), Some(text));
        // Nobody knows the parts of the new text yet, and so the rest is not to be taken.
        editor.update_in(cx, |editor, window, cx| {
            editor.take_proposal(false, window, cx);
            assert_eq!(editor.proposal(), None);
        });
        assert_eq!(left(&editor, cx).as_deref(), rest);
        cx.simulate_input("#");
        assert_eq!(left(&editor, cx), None);
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(seen(&editor, cx).0, page);
    }
    let (editor, _, cx) = open_as(Language::Html, page, false, cx);
    proposing(&editor, cx, "</script> <b>");
    with(&editor, cx, |editor, _, cx| {
        editor.select(at..at, cx).unwrap()
    });
    ask(&editor, cx);
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    assert_eq!(left(&editor, cx).as_deref(), Some("script> <b>"));
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-right");
    assert_eq!(left(&editor, cx), None);
    assert!(
        seen(&editor, cx)
            .0
            .starts_with("<script>\nlet a = </script")
    );
}

#[test]
fn no_letter_is_cut() {
    let steps = steps("  조회1_a.b($c, \"👨‍👩‍👧é\")  ");
    let expected = [
        "  조회1_a",
        ".",
        "b",
        "(",
        "$c",
        ",",
        " \"",
        "👨‍👩‍👧",
        "é",
        "\"",
        ")",
        "  ",
    ];
    assert_eq!(steps, expected);
}

#[gpui::test]
fn tab_goes_through_a_snippet_of_the_list_first(cx: &mut TestAppContext) {
    /// Its only candidate is a snippet.
    struct Snippets(Host);

    impl LanguageHost for Snippets {
        fn completions(
            &self,
            request: Request,
            _: &mut App,
        ) -> Task<Result<Vec<Completion>, String>> {
            Task::ready(Ok(vec![
                Completion::new("f", change(request.at..request.at, "f\n$1\n$2\n$0")).snippet(),
            ]))
        }

        fn proposal(&self, request: Request, cx: &mut App) -> Answer<Proposal> {
            self.0.proposal(request, cx)
        }
    }

    for key in ["enter", "tab"] {
        let (editor, _, cx) = open("", false, cx);
        let host = Rc::new(Snippets(Host::default()));
        *host.0.text.borrow_mut() = "abc".into();
        with(&editor, cx, |editor, _, cx| {
            editor.set_language_host(Some(host.clone()), cx);
            editor.ask_completions(cx);
        });
        cx.simulate_keystrokes(key);
        assert_eq!(ask(&editor, cx), None);
        assert_eq!(host.0.asked.get(), 0);
        cx.simulate_keystrokes("tab");
        cx.simulate_input("x");
        assert_eq!(seen(&editor, cx).0, "f\n\nx\n");
    }
}
