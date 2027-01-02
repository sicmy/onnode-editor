//! What opens the candidates, and the several ways a call can be made.

use crate::{testing::*, *};
use gpui::{App, AppContext as _, Entity, Task, TestAppContext, VisualTestContext};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

/// Names two signatures, the second one from the second argument on.
#[derive(Default)]
struct Told {
    asked: RefCell<Vec<(CompletionTrigger, usize)>>,
    is_slow: Cell<bool>,
}

impl LanguageHost for Told {
    fn completions(&self, request: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let trigger = request.completion_trigger().unwrap();
        self.asked.borrow_mut().push((trigger, request.at));
        let edit = change(request.at..request.at, "조회");
        Task::ready(Ok(vec![
            Completion::new("조회", edit.clone()).kind(CompletionKind::Function),
            Completion::new("없음", edit),
        ]))
    }

    fn completion_triggers(&self) -> &[char] {
        &['.', '"', '(']
    }

    fn signature_help(&self, request: Request, cx: &mut App) -> Answer<SignatureHelp> {
        assert_eq!(request.completion_trigger(), None);
        let text = request.text();
        let given = text.split_once('(').map(|(_, given)| given);
        let help = given.map(|given| {
            let active = given.matches(',').count();
            let id = || Parameter::new("id").documentation("**번호**");
            let signatures = vec![
                Signature::new("f(id)", vec![id()], active).documentation("하나"),
                Signature::new("f(id, 이름)", vec![id(), Parameter::new("이름")], active),
                Signature::new("f(id, 이름, 값)", vec![id()], active),
            ];
            SignatureHelp::new(signatures, active.min(1))
        });
        if !self.is_slow.get() {
            return Task::ready(Ok(help));
        }
        let wait = cx.background_executor().timer(Duration::from_millis(500));
        cx.background_spawn(async move {
            wait.await;
            Ok(help)
        })
    }
}

fn told<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<CodeEditor>, Rc<Told>, &'a mut VisualTestContext) {
    let (editor, _, cx) = open(text, false, cx);
    let host = Rc::new(Told::default());
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx)
    });
    (editor, host, cx)
}

#[gpui::test]
fn the_host_says_what_opens_the_candidates_and_hears_what_has(cx: &mut TestAppContext) {
    let (editor, host, cx) = told("", cx);
    for letter in ["a", ".", " ", "'", "\"", "한", "$"] {
        cx.simulate_input(letter);
    }
    cx.simulate_keystrokes("ctrl-space");
    with(&editor, cx, |editor, _, cx| editor.ask_completions(cx));
    use CompletionTrigger::*;
    let asked = host.asked.take();
    let triggers: Vec<_> = asked.iter().map(|(trigger, _)| *trigger).collect();
    assert_eq!(
        triggers,
        [
            Typing,
            Character('.'),
            Character('"'),
            Typing,
            Typing,
            Invoked,
            Invoked
        ]
    );
    // Behind what was typed, and not behind the quote that the editor has added.
    assert_eq!(asked[2].1, 5);
}

#[gpui::test]
fn a_letter_that_is_composed_opens_nothing_before_its_end(cx: &mut TestAppContext) {
    let (editor, host, cx) = told("", cx);
    compose(&editor, cx, "ㅎ");
    compose(&editor, cx, "한");
    assert!(host.asked.borrow().is_empty());
    finish(&editor, cx, "한");
    assert_eq!(host.asked.take(), [(CompletionTrigger::Typing, 1)]);
}

/// The label that is shown, its parameter, and what is told of it.
fn help(
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
) -> Option<(String, Option<u32>, bool)> {
    with(editor, cx, |editor, _, cx| {
        let help = editor.state.read(cx).signature_help()?;
        let shown = &help.signatures[help.active_signature? as usize];
        Some((
            shown.label.clone(),
            shown.active_parameter,
            shown.documentation.is_some(),
        ))
    })
}

#[gpui::test]
fn the_signature_the_user_goes_to_stays_while_the_call_goes_on(cx: &mut TestAppContext) {
    let (editor, _, cx) = told("f\nx", cx);
    with(&editor, cx, |editor, _, cx| editor.select(1..1, cx)).unwrap();
    cx.simulate_input("(");
    assert_eq!(help(&editor, cx), Some(("f(id)".into(), Some(0), true)));
    // The list of candidates is open too, and has the keys first.
    cx.simulate_keystrokes("down");
    assert_eq!(help(&editor, cx), Some(("f(id)".into(), Some(0), true)));
    // Another question for the candidates follows each letter.
    with(&editor, cx, |editor, _, cx| editor.drop_questions(cx));
    cx.simulate_keystrokes("up");
    let last = Some(("f(id, 이름, 값)".into(), Some(0), false));
    assert_eq!(help(&editor, cx), last);
    cx.simulate_input("1");
    assert_eq!(help(&editor, cx), last);
    assert_eq!(seen(&editor, cx).0, "f(1)\nx");
    // The host names another one now.
    cx.simulate_input(",");
    let second = Some(("f(id, 이름)".into(), Some(1), false));
    assert_eq!(help(&editor, cx), second);
    // One that is closed and opened again begins anew.
    with(&editor, cx, |editor, _, cx| editor.drop_questions(cx));
    cx.simulate_keystrokes("down escape");
    assert_eq!(help(&editor, cx), None);
    cx.simulate_keystrokes("ctrl-shift-space");
    assert_eq!(help(&editor, cx), second);
    // The keys that move lines still do.
    cx.simulate_keystrokes("alt-down");
    assert_eq!(seen(&editor, cx).0, "x\nf(1,)");
}

#[gpui::test]
fn the_signature_the_user_goes_to_before_the_answer_stays(cx: &mut TestAppContext) {
    let (editor, host, cx) = told("f\nx", cx);
    with(&editor, cx, |editor, _, cx| editor.select(1..1, cx)).unwrap();
    cx.simulate_input("(");
    host.is_slow.set(true);
    cx.simulate_input("1");
    with(&editor, cx, |editor, _, cx| editor.drop_questions(cx));
    cx.simulate_keystrokes("up");
    let last = Some(("f(id, 이름, 값)".into(), Some(0), false));
    assert_eq!(help(&editor, cx), last);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(help(&editor, cx), last);
}

#[gpui::test]
fn a_quote_that_is_there_already_opens_nothing(cx: &mut TestAppContext) {
    let (editor, host, cx) = told("", cx);
    cx.simulate_input("\"");
    cx.simulate_input("a");
    host.asked.take();
    cx.simulate_input("\"");
    assert_eq!(seen(&editor, cx).0, "\"a\"");
    assert_eq!(host.asked.take(), []);
}
