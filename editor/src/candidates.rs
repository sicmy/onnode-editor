//! The list of candidates at the caret. The menu of the library accepts a candidate in a task of its own, without looking at the text again.

use crate::{
    asked::lines,
    language::{Completion, CompletionKind},
    view::CodeEditor,
};
use gpui::{
    App, Bounds, Context, EntityInputHandler as _, Focusable as _, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, ScrollStrategy, Styled as _, Window,
    anchored, deferred, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Enter, Escape, IndentInline, MoveDown, MoveUp},
};
use lsp_types as lsp;

const ROW: f32 = 24.;
const ROWS: usize = 8;

/// A letter in a colour of its own. All rows have the room for it when one has a kind, so that the names stand below one another.
fn badge(kind: Option<CompletionKind>, cx: &App) -> impl IntoElement {
    use CompletionKind::*;
    let theme = cx.theme();
    let (letter, colour) = match kind {
        Some(Method) => ("M", theme.magenta),
        Some(Function) => ("ƒ", theme.magenta),
        Some(Property) => ("P", theme.blue),
        Some(Variable) => ("V", theme.blue),
        Some(Constant) => ("C", theme.blue),
        Some(Class) => ("C", theme.yellow),
        Some(Interface) => ("I", theme.cyan),
        Some(Enum) => ("E", theme.yellow),
        Some(Module) => ("N", theme.cyan),
        Some(Keyword) => ("K", theme.muted_foreground),
        Some(Snippet) => ("S", theme.green),
        Some(Value) => ("=", theme.green),
        None => ("", theme.muted_foreground),
    };
    div()
        .flex_none()
        .w(px(16.))
        .text_center()
        .text_xs()
        .text_color(colour)
        .child(letter)
}

impl CodeEditor {
    /// Where the caret is on the screen, when it is there and there are candidates. Without it nobody sees the list, and it takes no keys.
    fn list_place(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.questions.completions.is_empty() {
            return None;
        }
        let at = self.selection(cx).start;
        self.bounds_for_range(at..at, Default::default(), window, cx)
    }

    fn has_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.focus_handle(cx).is_focused(window) && self.list_place(window, cx).is_some()
    }

    fn choose(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.questions.completions.len() as isize;
        let chosen = (self.questions.chosen as isize + step).rem_euclid(count) as usize;
        self.questions.chosen = chosen;
        self.questions
            .scroll
            .scroll_to_item(chosen, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Puts a candidate in as one step of the history. The list is of the text as it is now, for it goes away with every change.
    fn accept(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        let found = self.questions.completions.get(index).cloned();
        self.drop_questions(cx);
        let Some(Completion { edit, snippet, .. }) = found else {
            return;
        };
        let Some(range) = lines(&self.settled, &edit.range) else {
            return;
        };
        if self.read_only || self.is_composing(cx) {
            return;
        }
        let format = match snippet {
            true => lsp::InsertTextFormat::SNIPPET,
            false => lsp::InsertTextFormat::PLAIN_TEXT,
        };
        let text = crate::document::lf(&edit.text);
        let item = lsp::CompletionItem {
            text_edit: Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit::new(
                range, text,
            ))),
            insert_text_format: Some(format),
            ..Default::default()
        };
        self.state.update(cx, |state, cx| {
            state.begin_undo_group();
            state.insert_completion(&item, 0..0, window, cx);
            state.end_undo_group();
        });
        if snippet {
            self.snippet_begins();
        }
        self.sync(cx);
    }

    pub(crate) fn list_down(&mut self, _: &MoveDown, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_list(window, cx) {
            cx.stop_propagation();
            self.choose(1, cx);
        }
    }

    pub(crate) fn list_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_list(window, cx) {
            cx.stop_propagation();
            self.choose(-1, cx);
        }
    }

    pub(crate) fn list_enter(
        &mut self,
        enter: &Enter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if Enter::is_primary(enter) && self.has_list(window, cx) {
            cx.stop_propagation();
            self.accept(self.questions.chosen, window, cx);
        }
    }

    pub(crate) fn list_tab(
        &mut self,
        _: &IndentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_list(window, cx) {
            cx.stop_propagation();
            self.accept(self.questions.chosen, window, cx);
        }
    }

    pub(crate) fn list_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_list(window, cx) {
            cx.stop_propagation();
        }
        // Also a list that is still waited for.
        self.drop_questions(cx);
    }

    pub(crate) fn render_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let caret = self.list_place(window, cx)?;
        let count = self.questions.completions.len();
        let chosen = self.questions.completions.get(self.questions.chosen);
        let chosen = chosen.map(|item| format!("{} {}", item.label, item.detail));
        let editor = cx.entity();
        let rows = uniform_list("candidates", count, move |shown, _, cx| {
            let this = editor.read(cx);
            let (found, chosen) = (&this.questions.completions, this.questions.chosen);
            let has_kinds = found.iter().any(|item| item.kind.is_some());
            let rows = shown.filter_map(|index| {
                let item = found.get(index)?;
                let editor = editor.clone();
                Some(
                    crate::looks::row(
                        div().id(index),
                        format!("{} {}", item.label, item.detail),
                        index == chosen,
                    )
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(index == chosen, |row| {
                        row.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .when(has_kinds, |row| row.child(badge(item.kind, cx)))
                    .child(div().flex_1().child(item.label.clone()))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(item.detail.clone()),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        editor.update(cx, |editor, cx| editor.accept(index, window, cx));
                    }),
                )
            });
            rows.collect::<Vec<_>>()
        });
        let list = crate::looks::list(
            div().id("candidates-list"),
            crate::wording::wording().completions(),
        )
        .occlude()
        .w(px(360.))
        .h(px(ROW * count.min(ROWS) as f32 + 2.))
        .text_sm()
        .bg(cx.theme().popover)
        .text_color(cx.theme().popover_foreground)
        .border_1()
        .border_color(cx.theme().border)
        .child(rows.track_scroll(&self.questions.scroll).size_full())
        .children(chosen.map(|chosen| crate::looks::said("candidate-chosen", chosen)));
        Some(deferred(
            anchored()
                .position(caret.bottom_left())
                .snap_to_window_with_margin(px(4.))
                .child(list),
        ))
    }
}
