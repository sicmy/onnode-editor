//! A language service that answers when it is told to, so that late, swapped and missing answers can be played.

use crate::wording::t;
use futures::channel::oneshot;
use gpui::{App, Task};
use onnode_editor::{Completion, LanguageHost, Request, TextEdit};
use std::cell::RefCell;

type Answer = Result<Vec<Completion>, String>;

#[derive(Default)]
pub struct Answers {
    asked: RefCell<Vec<(Request, Option<oneshot::Sender<Answer>>)>>,
}

impl Answers {
    /// All questions so far, the oldest first.
    pub fn asked(&self) -> Vec<Request> {
        let asked = self.asked.borrow();
        asked.iter().map(|(request, _)| request.clone()).collect()
    }

    /// Whether the editor still waits for the answer to this question.
    pub fn is_awaited(&self, index: usize) -> bool {
        let asked = self.asked.borrow();
        asked[index].1.as_ref().is_some_and(|to| !to.is_canceled())
    }

    /// Answers a question with one candidate that is put in at the caret. Returns whether anybody was waiting.
    pub fn answer(&self, index: usize, label: &str) -> bool {
        let at = self.asked.borrow()[index].0.at;
        let edit = TextEdit {
            range: at..at,
            text: label.into(),
        };
        let found = Completion::new(label, edit);
        self.send(index, Ok(vec![found]))
    }

    pub fn fail(&self, index: usize) -> bool {
        self.send(
            index,
            Err(t(
                "The language service of the demo has stopped",
                "시험용 언어 서비스 중단",
            )
            .into()),
        )
    }

    fn send(&self, index: usize, answer: Answer) -> bool {
        let to = self.asked.borrow_mut()[index].1.take();
        to.is_some_and(|to| to.send(answer).is_ok())
    }
}

impl LanguageHost for Answers {
    fn completions(&self, request: Request, cx: &mut App) -> Task<Answer> {
        let (to, answer) = oneshot::channel();
        self.asked.borrow_mut().push((request, Some(to)));
        cx.spawn(async move |_| {
            answer
                .await
                .unwrap_or_else(|_| Err(t("Stopped", "중단").into()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        AppContext as _, Entity, EntityInputHandler as _, Focusable as _, TestAppContext,
        VisualTestContext,
    };
    use gpui_component::Root;
    use onnode_editor::{CodeEditor, Document, DocumentKey, Language};
    use std::{rc::Rc, time::Duration};

    fn document(generation: u64, text: &str) -> Document {
        Document {
            key: DocumentKey {
                id: "A".into(),
                generation,
            },
            text: text.into(),
            language: Language::TypeScript,
            read_only: false,
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<CodeEditor>, Rc<Answers>, &mut VisualTestContext) {
        cx.update(onnode_editor::init);
        let answers = Rc::new(Answers::default());
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| {
                let mut editor = CodeEditor::new(document(1, ""), window, cx);
                editor.set_language_host(Some(answers.clone()), cx);
                editor
            });
            editor.focus_handle(cx).focus(window, cx);
            made = Some(editor.clone());
            Root::new(editor, window, cx)
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (made.unwrap(), answers, cx)
    }

    fn list(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<String> {
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            let labels = editor.completions().iter().map(|found| found.label.clone());
            labels.collect()
        })
    }

    #[gpui::test]
    fn an_older_answer_does_not_cover_a_newer_list(cx: &mut TestAppContext) {
        let (editor, answers, cx) = open(cx);
        cx.simulate_input("😀한.");
        let asked = answers.asked();
        let last = asked.len() - 1;
        assert_eq!((asked[last].at, asked[last].version.0), (4, 3));
        assert_eq!(asked[last].text(), "😀한.");
        assert!(answers.answer(last, "new"));
        assert_eq!(list(&editor, cx), ["new"]);
        assert!(!answers.answer(last - 1, "old"));
        assert_eq!(list(&editor, cx), ["new"]);
        // The other way round: the older one comes while the newer is awaited.
        cx.simulate_input("ab");
        assert!(list(&editor, cx).is_empty());
        assert!(!answers.answer(last + 1, "old"));
        assert!(list(&editor, cx).is_empty());
        assert!(answers.answer(last + 2, "new"));
        assert_eq!(list(&editor, cx), ["new"]);
    }

    #[gpui::test]
    fn an_answer_from_before_does_not_reach_a_reopened_document(cx: &mut TestAppContext) {
        let (editor, answers, cx) = open(cx);
        // The same text, version and caret as before, but opened again.
        editor.update(cx, |editor, cx| editor.ask_completions(cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.reload(document(2, ""), window, cx).unwrap();
            editor.ask_completions(cx);
        });
        let asked = answers.asked();
        assert_eq!(
            (asked[0].version, asked[0].at),
            (asked[1].version, asked[1].at)
        );
        // It may still be sent, for the dropped task is cleared away later. It must not arrive.
        answers.answer(0, "old");
        assert!(list(&editor, cx).is_empty());
        assert!(answers.answer(1, "new"));
        assert_eq!(list(&editor, cx), ["new"]);
        editor.update_in(cx, |editor, window, cx| {
            editor.reload(document(3, ""), window, cx).unwrap()
        });
        assert!(list(&editor, cx).is_empty());
    }

    #[gpui::test]
    fn a_caret_that_went_and_came_back_does_not_get_the_old_answer(cx: &mut TestAppContext) {
        let (editor, answers, cx) = open(cx);
        let ask = |cx: &mut VisualTestContext| {
            editor.update(cx, |editor, cx| editor.ask_completions(cx));
            cx.run_until_parked();
            let last = answers.asked().len() - 1;
            assert!(answers.is_awaited(last));
            last
        };
        cx.simulate_input("ab");
        let old = ask(cx);
        cx.simulate_keystrokes("left right");
        assert!(!answers.answer(old, "old"));
        // A letter that is being composed, and a focus that is lost.
        let old = ask(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "하", None, window, cx)
        });
        cx.run_until_parked();
        assert!(!answers.answer(old, "old"));
        cx.simulate_keystrokes("escape");
        let old = ask(cx);
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        assert!(!answers.answer(old, "old"));
        assert!(list(&editor, cx).is_empty());
    }

    #[gpui::test]
    fn typing_goes_on_when_the_service_fails_or_hangs(cx: &mut TestAppContext) {
        let (editor, answers, cx) = open(cx);
        cx.simulate_input("a");
        assert!(answers.fail(0));
        assert!(list(&editor, cx).is_empty());
        cx.simulate_input("b");
        cx.executor().advance_clock(Duration::from_secs(6));
        cx.run_until_parked();
        assert!(!answers.is_awaited(1));
        cx.simulate_input("c");
        assert!(answers.answer(2, "new"));
        assert_eq!(list(&editor, cx), ["new"]);
        cx.simulate_keystrokes("ctrl-z");
        assert!(list(&editor, cx).is_empty());
        let text = editor.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text);
        assert_eq!(text, "");
    }
}
