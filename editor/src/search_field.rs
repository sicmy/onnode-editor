//! The field of the search, while a letter is composed in it. The library looks for what is finished only. When the next letter begins before the
//! window is drawn, as Korean does, it takes the field for one whose query came from elsewhere, and puts the finished text back, selected.

use crate::view::CodeEditor;
use gpui::{Context, Entity, EntityInputHandler as _, Pixels, Point, Subscription, Window};
use gpui_component::{
    WindowExt as _,
    input::{AnyInputState, Escape, InputEvent, InputState},
};

pub(crate) struct SearchField {
    field: Entity<InputState>,
    /// The letter that is being composed in it.
    letter: Option<String>,
    _told: [Subscription; 2],
}

impl CodeEditor {
    /// The library does not give the field away, but it is the one that has the focus there.
    pub(crate) fn follow_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).search_session().is_active() {
            self.field_left(window, cx);
            self.search_field = None;
            return;
        }
        let Some(AnyInputState::Input(field)) = window.focused_input(cx) else {
            return;
        };
        let is_known = (self.search_field.as_ref()).is_some_and(|known| known.field == field);
        let mut around = window.context_stack().into_iter();
        // With two searches open it may be that of the other editor, which is then told twice and no more.
        if is_known || !around.any(|context| context.contains("SearchPanel")) {
            return;
        }
        let told = [
            cx.observe_in(&field, window, Self::field_changed),
            cx.subscribe_in(
                &field,
                window,
                |editor, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Blur) {
                        editor.field_left(window, cx);
                    }
                },
            ),
        ];
        self.search_field = Some(SearchField {
            field,
            letter: None,
            _told: told,
        });
    }

    /// Looks for the letter too, as it is now.
    fn field_changed(
        &mut self,
        field: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let letter = field.update(cx, |field, cx| {
            let range = field.marked_text_range(window, cx)?;
            field.text_for_range(range, &mut None, window, cx)
        });
        let Some(known) = &mut self.search_field else {
            return;
        };
        let was = std::mem::replace(&mut known.letter, letter);
        let session = self.state.read(cx).search_session();
        if (was.is_some() || known.letter.is_some())
            && session.is_active()
            && session.query != field.read(cx).value()
        {
            field.update(cx, |_, cx| cx.emit(InputEvent::Change));
        }
    }

    /// Closing the search with the letter would open it again, for the library looks for that letter afterwards.
    pub(crate) fn end_letter_in_field(
        &mut self,
        _: &Escape,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.end_field_letter(window, cx) {
            cx.stop_propagation();
        }
    }

    /// False: none is being composed there.
    fn end_field_letter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let known = self.search_field.as_mut();
        let Some(known) = known.filter(|known| known.field.read(cx).is_composing()) else {
            return false;
        };
        let letter = known.letter.take().unwrap_or_default();
        let field = known.field.clone();
        field.update(cx, |field, cx| field.unmark_text(window, cx));
        self.forget_letter(letter, window, cx);
        true
    }

    /// The mouse goes down at the search, whose buttons do not take the focus. As with the keys the letter is finished before they do anything.
    /// A click in the field that composes is the matter of that field: it has the focus still, and gets what the platform says about the letter.
    pub(crate) fn search_pressed(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition(window, cx);
        let known = self.search_field.as_ref();
        if known.is_some_and(|known| known.field.read(cx).input_bounds().contains(&at)) {
            return;
        }
        self.end_field_letter(window, cx);
    }

    /// The field keeps its letter. What the platform still says about it is for nobody, whether a text or another field has the focus now.
    fn field_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.search_field.as_mut();
        if let Some(letter) = known.and_then(|known| known.letter.take()) {
            self.forget_letter(letter, window, cx);
        }
    }
}
