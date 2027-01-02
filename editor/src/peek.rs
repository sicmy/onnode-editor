//! Alt+F12: the declaration in a pane under the text, without going there.

use crate::{
    language::{PATIENCE, Peek},
    view::CodeEditor,
};
use gpui::{
    AnyWindowHandle, AppContext as _, Context, Entity, Focusable as _, FutureExt as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Subscription, Window,
    div, px,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Editor, EditorState, Enter, Escape, InputEvent, RangeDecoration},
};

pub(crate) struct Pane {
    window: AnyWindowHandle,
    /// A text of its own, only to be read. It is no `CodeEditor`: that would ask the host and take the keys of this one.
    pub(crate) state: Entity<EditorState>,
    peek: Peek,
    _left: Subscription,
}

impl CodeEditor {
    /// Asks the host for the declaration of the name at the caret, and shows the answer.
    pub fn peek_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.drop_questions(cx);
        self.drop_references(cx);
        let at = self.selection(cx).start;
        let answer = self.ask(at, Some(at..at), cx, |host, request, cx| {
            host.peek_definition(request, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        self.questions.listing = Some(cx.spawn_in(window, async move |editor, cx| {
            let found = answer.await.ok().and_then(Result::ok).flatten();
            _ = editor.update_in(cx, |editor, window, cx| {
                // A change that nobody has told of yet drops the question here.
                editor.sync(cx);
                if editor.questions.listing.take().is_some()
                    && !editor.is_composing(cx)
                    && let Some(peek) = found
                {
                    editor.open_pane(peek, window, cx);
                }
            });
        }));
    }

    fn open_pane(&mut self, peek: Peek, window: &mut Window, cx: &mut Context<Self>) {
        let text = crate::document::lf(&peek.text);
        let Ok(range) = crate::view::bytes(&text.as_str().into(), &peek.location.range) else {
            return;
        };
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(self.language.name())
                .searchable(false)
                .soft_wrap(false);
            state.set_value(text, window, cx);
            state.set_readonly(true, cx);
            state.set_selected_range(range.start..range.start, cx);
            state.create_range_decorations_collection(vec![RangeDecoration::new(range)], cx);
            state
        });
        state.focus_handle(cx).focus(window, cx);
        let left = cx.subscribe(&state, |editor, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Blur) {
                editor.drop_references(cx);
            }
        });
        self.pane = Some(Pane {
            window: window.window_handle(),
            state,
            peek,
            _left: left,
        });
        cx.notify();
    }

    pub(crate) fn drop_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pane.take() {
            self.focus_text_after(pane.window, pane.state.focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(crate) fn render_pane(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let pane = self.pane.as_ref()?;
        Some(
            div()
                .absolute()
                .bottom_1()
                .left_4()
                .right_4()
                .h(px(220.))
                .flex()
                .flex_col()
                .occlude()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .capture_action(cx.listener(|editor, _: &Enter, window, cx| {
                    cx.stop_propagation();
                    if let Some(pane) = &editor.pane {
                        let place = pane.peek.location.clone();
                        editor.drop_pane(cx);
                        editor.focus_handle(cx).focus(window, cx);
                        editor.go_to(place, window, cx);
                    }
                }))
                .capture_action(cx.listener(|editor, _: &Escape, _, cx| {
                    cx.stop_propagation();
                    editor.drop_pane(cx);
                }))
                .child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::wording::wording().peek(&pane.peek.location.document)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(
                            Editor::new(&pane.state)
                                .h_full()
                                .appearance(false)
                                .bordered(false)
                                .readonly(true),
                        )
                        .child(crate::view::text_pointer(&pane.state)),
                ),
        )
    }
}
