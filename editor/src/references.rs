//! Shift+F12: the places that the host says a name is used at, listed and framed in the text. The editor looks for nothing by itself.

use crate::{
    language::{PATIENCE, Reference},
    view::CodeEditor,
};
use gpui::{
    AnyWindowHandle, App, Context, FocusHandle, Focusable as _, FutureExt as _,
    InteractiveElement as _, IntoElement, KeyBinding, MouseButton, ParentElement as _,
    ScrollStrategy, Styled as _, Subscription, UniformListScrollHandle, Window, actions, div,
    prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _,
    input::{RangeDecoration, RangeDecorationCollection},
};

pub(crate) const CONTEXT: &str = "OnnodeReferences";
const ROW: f32 = 24.;
const ROWS: usize = 8;

// Those of the lists of fixes and of changes too.
actions!(onnode_references, [Down, Up, Take, Close]);

pub(crate) fn init(cx: &mut App) {
    for context in [CONTEXT, crate::fixes::CONTEXT, crate::changes::CONTEXT] {
        cx.bind_keys([
            KeyBinding::new("down", Down, Some(context)),
            KeyBinding::new("up", Up, Some(context)),
            KeyBinding::new("enter", Take, Some(context)),
            KeyBinding::new("escape", Close, Some(context)),
        ]);
    }
}

pub(crate) struct References {
    window: AnyWindowHandle,
    focus: FocusHandle,
    pub(crate) found: Vec<Reference>,
    chosen: usize,
    scroll: UniformListScrollHandle,
    pub(crate) frames: RangeDecorationCollection,
    _left: Subscription,
}

impl CodeEditor {
    /// Asks the host where the name at the caret is used, and lists the answer.
    pub fn find_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.put_all_aside(cx);
        let at = self.selection(cx).start;
        let answer = self.ask(at, Some(at..at), cx, |host, request, cx| {
            host.references(request, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        self.questions.listing = Some(cx.spawn_in(window, async move |editor, cx| {
            // A host that fails knows of none.
            let found = answer.await.ok().and_then(Result::ok).flatten();
            _ = editor.update_in(cx, |editor, window, cx| {
                // A change that nobody has told of yet drops the question here.
                editor.sync(cx);
                if editor.questions.listing.take().is_some() && !editor.is_composing(cx) {
                    editor.list_references(found.unwrap_or_default(), window, cx);
                }
            });
        }));
    }

    fn list_references(
        &mut self,
        mut found: Vec<Reference>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut ranges = Vec::new();
        // A place that is not in the text is none.
        found.retain(|reference| {
            let place = &reference.location;
            if place.document != self.key.id {
                return true;
            }
            let range = crate::view::bytes(&self.settled, &place.range);
            ranges.extend(range.clone());
            range.is_ok()
        });
        let frames = self.state.update(cx, |state, cx| {
            let frames = ranges.into_iter().map(RangeDecoration::new).collect();
            state.create_range_decorations_collection(frames, cx)
        });
        let focus = cx.focus_handle();
        // This is told while GPUI draws, when nothing may be changed that is drawn.
        let left = cx.on_blur(&focus, window, |_, window, cx| {
            cx.defer_in(window, |editor, _, cx| editor.close_lists(cx));
        });
        focus.focus(window, cx);
        self.references = Some(References {
            window: window.window_handle(),
            focus,
            found,
            chosen: 0,
            scroll: UniformListScrollHandle::default(),
            frames,
            _left: left,
        });
        cx.notify();
    }

    /// Before a command that asks or shows something new: what was asked and shown before is not for it.
    pub(crate) fn put_all_aside(&mut self, cx: &mut Context<Self>) {
        self.drop_questions(cx);
        self.close_lists(cx);
    }

    /// Closes what stands above the text, of which only one is open at a time: the list of references, the pane with a definition, the
    /// fixes and the field for a new name. They are of a text or a host that is gone, or nobody looks at them any more. The keyboard goes
    /// back to the text when one of them had it.
    pub(crate) fn close_lists(&mut self, cx: &mut Context<Self>) {
        self.questions.listing = None;
        self.drop_pane(cx);
        self.drop_fixes(cx);
        self.drop_rename(cx);
        if let Some(references) = self.references.take() {
            references.frames.dispose(cx);
            self.focus_text_after(references.window, references.focus, cx);
            cx.notify();
        }
    }

    /// Whoever had this before them, and it goes, goes on in the text.
    pub(crate) fn focus_text_after(
        &self,
        window: AnyWindowHandle,
        gone: FocusHandle,
        cx: &mut Context<Self>,
    ) {
        let text = self.focus_handle(cx);
        cx.defer(move |cx| {
            _ = window.update(cx, |_, window, cx| {
                if gone.is_focused(window) {
                    text.focus(window, cx);
                }
            });
        });
    }

    fn choose_reference(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(references) = &mut self.references
            && !references.found.is_empty()
        {
            let count = references.found.len() as isize;
            references.chosen = (references.chosen as isize + step).rem_euclid(count) as usize;
            references
                .scroll
                .scroll_to_item(references.chosen, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn take_reference(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // An edit of the host takes the list away here.
        self.sync(cx);
        let place = self
            .references
            .as_ref()
            .and_then(|references| Some(references.found.get(row)?.location.clone()));
        self.close_references(window, cx);
        if let Some(place) = place {
            self.go_to(place, window, cx);
        }
    }

    fn close_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_lists(cx);
        self.focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn render_references(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let references = self.references.as_ref()?;
        let count = references.found.len();
        let title = crate::wording::wording().references(count);
        let editor = cx.entity();
        let rows = uniform_list("references", count, move |shown, _, cx| {
            let Some(references) = &editor.read(cx).references else {
                return Vec::new();
            };
            let rows = shown.filter_map(|row| {
                let reference = references.found.get(row)?;
                let kind = if reference.is_definition {
                    crate::wording::wording().declaration()
                } else {
                    ""
                };
                let place = format!(
                    "{kind}{}:{}",
                    reference.location.document, reference.line_number
                );
                let editor = editor.clone();
                Some(
                    crate::looks::row(
                        div().id(row),
                        format!("{place} {}", reference.line.trim()),
                        row == references.chosen,
                    )
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .when(row == references.chosen, |line| {
                        line.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(reference.line.trim().to_string()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(cx.theme().muted_foreground)
                            .child(place),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        editor.update(cx, |editor, cx| editor.take_reference(row, window, cx));
                    }),
                )
            });
            rows.collect()
        });
        let list = div().id("references-list");
        Some(
            crate::looks::list(list, title.clone())
                .key_context(CONTEXT)
                .track_focus(&references.focus)
                .absolute()
                .bottom_1()
                .left_4()
                .right_4()
                .occlude()
                .text_sm()
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .border_1()
                .border_color(cx.theme().border)
                .on_action(cx.listener(|editor, _: &Down, _, cx| editor.choose_reference(1, cx)))
                .on_action(cx.listener(|editor, _: &Up, _, cx| editor.choose_reference(-1, cx)))
                .on_action(cx.listener(|editor, _: &Take, window, cx| {
                    let chosen = editor.references.as_ref().map_or(0, |list| list.chosen);
                    editor.take_reference(chosen, window, cx);
                }))
                .on_action(
                    cx.listener(|editor, _: &Close, window, cx| {
                        editor.close_references(window, cx)
                    }),
                )
                .child(
                    div()
                        .px_2()
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
                .child(
                    rows.track_scroll(&references.scroll)
                        .w_full()
                        .h(px(ROW * count.min(ROWS) as f32)),
                ),
        )
    }
}
