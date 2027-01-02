//! What a host does with its own buttons, and what it shows in its status line.

use crate::{testing::*, *};
use gpui::{
    App, AppContext as _, Entity, Focusable as _, ParentElement as _, Styled as _, Task,
    TestAppContext, VisualTestContext, div,
};
use std::{cell::RefCell, rc::Rc};

fn run(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, command: &str) -> bool {
    with(editor, cx, |editor, window, cx| {
        editor.run(command, window, cx)
    })
}

/// As when the user has pressed a button that takes the focus.
fn leave(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
}

fn has_focus(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| editor.focus_handle(cx).is_focused(window))
}

fn query(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> (bool, bool, String) {
    with(editor, cx, |editor, _, cx| {
        let session = editor.state.read(cx).search_session();
        let query = session.query.to_string();
        (session.open, session.replace_mode, query)
    })
}

struct Host;

impl LanguageHost for Host {
    fn completions(&self, request: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(vec![Completion::new(
            "조회",
            change(request.at..request.at, "조회"),
        )]))
    }

    fn definition(&self, _: Request, _: &mut App) -> Answer<Location> {
        Task::ready(Ok(Some(Location {
            document: "other".into(),
            range: 0..0,
            of: None,
        })))
    }
}

#[gpui::test]
fn buttons_search_as_the_keys_do(cx: &mut TestAppContext) {
    let text = "ab 한 ab 한 ab";
    let (editor, _, cx) = open(text, false, cx);
    leave(cx);
    assert!(run(&editor, cx, "find"));
    cx.simulate_input("ab");
    assert_eq!(query(&editor, cx), (true, false, "ab".into()));
    assert_eq!(seen(&editor, cx).0, text);
    // The user stays in the field of the search.
    assert!(run(&editor, cx, "find-next"));
    assert_eq!(seen(&editor, cx).2, 5..7);
    cx.simulate_input("x");
    assert_eq!(query(&editor, cx).2, "abx");
    assert_eq!(seen(&editor, cx).0, text);
    cx.simulate_keystrokes("backspace escape");
    with(&editor, cx, |editor, _, cx| {
        editor.select(0..2, cx).unwrap()
    });
    leave(cx);
    run(&editor, cx, "find-next");
    assert_eq!(seen(&editor, cx).2, 5..7);
    assert!(has_focus(&editor, cx));
    leave(cx);
    run(&editor, cx, "find-previous");
    assert_eq!(seen(&editor, cx).2, 0..2);
    assert!(run(&editor, cx, "replace"));
    assert_eq!(query(&editor, cx), (true, true, "ab".into()));
}

#[gpui::test]
fn buttons_ask_the_language_service(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open("", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(Rc::new(Host)), cx)
    });
    leave(cx);
    assert!(run(&editor, cx, "complete"));
    assert!(has_focus(&editor, cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, "조회");
    heard.borrow_mut().clear();
    leave(cx);
    assert!(run(&editor, cx, "go-to-definition"));
    assert!(matches!(heard.borrow()[..], [EditorEvent::GoTo(_)]));
}

#[gpui::test]
fn every_command_with_keys_can_be_run_and_no_other(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a", false, cx);
    for command in cx.update(|_, cx| keys(cx)) {
        assert!(run(&editor, cx, command.command), "{}", command.command);
    }
    leave(cx);
    assert!(!run(&editor, cx, "Find") && !run(&editor, cx, ""));
    assert!(!has_focus(&editor, cx));
}

#[gpui::test]
fn a_command_finishes_the_letter_first(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(Rc::new(Host)), cx)
    });
    compose(&editor, cx, "한");
    run(&editor, cx, "complete");
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, "한조회");
    compose(&editor, cx, "글");
    run(&editor, cx, "find");
    cx.simulate_input("x");
    assert_eq!(seen(&editor, cx).0, "한조회글");
    assert_eq!(query(&editor, cx).2, "x");
}

#[gpui::test]
fn what_is_only_to_be_read_is_searched_and_not_replaced(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab", true, cx);
    leave(cx);
    run(&editor, cx, "replace");
    assert_eq!(query(&editor, cx), (true, false, String::new()));
    run(&editor, cx, "delete-line");
    assert_eq!(seen(&editor, cx).0, "ab");
}

#[gpui::test]
fn the_status_line_knows_where_the_caret_is(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가😀b\ncd", false, cx);
    let told = Rc::new(RefCell::new(Vec::new()));
    let log = told.clone();
    let _told = cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event, _| {
            if let EditorEvent::CaretMoved(place) = event {
                log.borrow_mut().push((place.line, place.column));
            }
        })
    });
    let caret = |cx: &mut VisualTestContext| {
        let LineColumn { line, column } = editor.read_with(cx, |editor, cx| editor.caret(cx));
        assert_eq!(
            told.borrow_mut().drain(..).next_back(),
            Some((line, column))
        );
        (line, column)
    };
    with(&editor, cx, |editor, _, cx| {
        editor.select(3..3, cx).unwrap()
    });
    assert_eq!(caret(cx), (0, 2));
    cx.simulate_keystrokes("down");
    assert_eq!(caret(cx), (1, 2));
    // Backwards the caret is at the start of the same selection.
    cx.simulate_keystrokes("shift-home");
    assert_eq!(caret(cx), (1, 0));
    with(&editor, cx, |editor, _, cx| {
        let range = editor.state.read(cx).selected_range();
        (editor.state).update(cx, |state, cx| {
            state.set_selections(vec![(range, false)], cx)
        });
    });
    assert_eq!(caret(cx), (1, 2));
    cx.simulate_keystrokes("right");
    compose(&editor, cx, "ㅎ");
    assert_eq!(caret(cx), (1, 3));
    compose(&editor, cx, "");
    assert_eq!(caret(cx), (1, 2));
}

#[gpui::test]
fn the_field_of_another_editor_does_not_keep_the_keyboard(cx: &mut TestAppContext) {
    let (first, _, cx) = open("ab ab", false, cx);
    let (shown, second) = (first.clone(), Rc::new(RefCell::new(None)));
    let made = second.clone();
    cx.update(|window, cx| {
        window.replace_root(cx, |window, cx| {
            let mut document = Document {
                key: key(),
                text: "ab ab".into(),
                language: Language::Plain,
                read_only: false,
            };
            document.key.id = "B".into();
            let other = cx.new(|cx| CodeEditor::new(document, window, cx));
            *made.borrow_mut() = Some(other.clone());
            gpui_component::Root::new(cx.new(|_| Two(shown, other)), window, cx)
        });
    });
    cx.run_until_parked();
    let second = second.borrow_mut().take().unwrap();
    for editor in [&first, &second] {
        run(editor, cx, "find");
        cx.simulate_input("ab");
    }
    assert_eq!(query(&second, cx).2, "ab");
    run(&first, cx, "find-next");
    assert!(has_focus(&first, cx));
    assert!(query(&first, cx).0);
}

struct Two(Entity<CodeEditor>, Entity<CodeEditor>);

impl gpui::Render for Two {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let half = |editor: &Entity<CodeEditor>| div().h_1_2().child(editor.clone());
        div().size_full().children([half(&self.0), half(&self.1)])
    }
}

#[gpui::test]
fn candidates_are_chosen_with_the_keys_after_a_search(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(Rc::new(Host)), cx)
    });
    run(&editor, cx, "find");
    assert!(!has_focus(&editor, cx));
    run(&editor, cx, "complete");
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, "조회");
}

#[gpui::test]
fn no_other_field_keeps_the_keyboard(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab ab", false, cx);
    run(&editor, cx, "find");
    cx.simulate_input("ab");
    run(&editor, cx, "go-to-line");
    assert!(!has_focus(&editor, cx));
    run(&editor, cx, "find-next");
    assert!(has_focus(&editor, cx));
}
