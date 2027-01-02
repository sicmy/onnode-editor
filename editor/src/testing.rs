//! What the tests of the editor share.

#![allow(clippy::single_range_in_vec_init)]

use crate::*;
use gpui::{
    App, AppContext as _, Context, Entity, EntityInputHandler as _, Focusable as _, Modifiers,
    MouseButton, Pixels, Point, Task, TestAppContext, VisualTestContext, Window,
};
use gpui_component::{Root, WindowExt as _, input::AnyInputState, input::InputState};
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

pub(crate) const NESTED: &str = "function a() {\n  if (b) {\n    조회();\n  }\n}\n조회();\n";

pub(crate) fn folded(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<usize> {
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

pub(crate) fn at(line: usize) -> Breakpoint {
    Breakpoint {
        line,
        state: BreakpointState::Set,
    }
}

pub(crate) fn set(editor: &Entity<CodeEditor>, lines: &[usize], cx: &mut VisualTestContext) {
    let all: Vec<_> = lines.iter().copied().map(at).collect();
    editor.update(cx, |editor, cx| {
        editor.set_margin(true, cx);
        let (key, version) = (editor.key().clone(), editor.version());
        assert_eq!(editor.set_breakpoints(&key, version, &all, cx), Ok(()));
    });
    cx.run_until_parked();
}

pub(crate) fn lines(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<usize> {
    let all = editor.update(cx, |editor, cx| editor.breakpoints(cx));
    all.into_iter().map(|one| one.line).collect()
}

pub(crate) fn run_at(editor: &Entity<CodeEditor>, line: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let values = vec![LineValue {
            line,
            text: "a = 1".into(),
        }];
        assert_eq!(
            editor.set_running(&key, version, Running { line, values }, cx),
            Ok(())
        );
    });
    cx.run_until_parked();
}

pub(crate) fn running(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<usize> {
    editor.update(cx, |editor, cx| editor.running_line(cx))
}

pub(crate) fn text(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, cx| editor.state.read(cx).text().to_string())
}

pub(crate) fn click(place: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(place, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(place, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

pub(crate) fn toggled(heard: &Heard) -> Vec<(usize, Version)> {
    heard
        .borrow()
        .iter()
        .filter_map(|event| match event {
            EditorEvent::BreakpointToggled { line, version } => Some((*line, *version)),
            _ => None,
        })
        .collect()
}

pub(crate) fn rest(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

#[derive(Default)]
pub(crate) struct Host {
    pub(crate) lenses: Vec<Lens>,
    pub(crate) hangs: std::cell::Cell<bool>,
}

impl LanguageHost for Host {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }
    fn lenses(&self, _: Request, cx: &mut App) -> Answer<Vec<Lens>> {
        if self.hangs.get() {
            let wait = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(3600));
            return cx.spawn(async move |_| {
                wait.await;
                Ok(None)
            });
        }
        Task::ready(Ok(Some(self.lenses.clone())))
    }
}

pub(crate) fn lens(range: std::ops::Range<usize>) -> Lens {
    Lens {
        range,
        title: "title".into(),
        id: "1".into(),
    }
}

pub(crate) fn show(editor: &Entity<CodeEditor>, lenses: Vec<Lens>, cx: &mut VisualTestContext) {
    let host = Rc::new(Host {
        lenses,
        ..Host::default()
    });
    editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
    rest(cx);
}

pub(crate) struct Answers(pub(crate) RefCell<Vec<Lens>>);

impl LanguageHost for Answers {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }

    fn lenses(&self, _: Request, _: &mut App) -> Answer<Vec<Lens>> {
        Task::ready(Ok(Some(self.0.borrow().clone())))
    }
}

pub(crate) type Editor = Entity<CodeEditor>;

pub(crate) fn put(editor: &Editor, cx: &mut VisualTestContext, places: &[Range<usize>]) {
    let places = places.iter().map(|range| (range.clone(), false)).collect();
    with(editor, cx, |editor, _, cx| {
        (editor.state).update(cx, |state, cx| state.set_selections(places, cx));
        editor.sync(cx);
    });
}

pub(crate) fn focus(editor: &Editor, cx: &mut VisualTestContext) {
    with(editor, cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx)
    });
    cx.run_until_parked();
}

/// Looks for it, and goes back to the text. The search stays open.
pub(crate) fn search(editor: &Editor, cx: &mut VisualTestContext, query: &str) {
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input(query);
    focus(editor, cx);
}

pub(crate) fn field(cx: &mut VisualTestContext) -> Entity<InputState> {
    match cx.update(|window, cx| window.focused_input(cx)) {
        Some(AnyInputState::Input(field)) => field,
        _ => panic!("no field"),
    }
}

pub(crate) fn compose_in(field: &Entity<InputState>, cx: &mut VisualTestContext, letter: &str) {
    field.update_in(cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, letter, None, window, cx)
    });
    cx.run_until_parked();
}

pub(crate) fn snippet(editor: &Editor, cx: &mut VisualTestContext, text: &str) {
    with(editor, cx, |editor, window, cx| {
        let version = editor.snapshot(cx).unwrap().version;
        (editor.insert_snippet(&key(), version, &change(0..0, text), window, cx)).unwrap()
    });
}

pub(crate) fn commit(editor: &Editor, cx: &mut VisualTestContext) {
    with(editor, cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
}
