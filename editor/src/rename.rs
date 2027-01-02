//! F2: another name for what is at the caret, in all the places that the host says are the same. The host knows what a name means; the editor
//! sees to it that nothing but the places the user was shown is changed.

use crate::{
    document::*,
    fixes::{Command, Failure, fitting},
    language::{Conflict, PATIENCE, Rename, Renamed},
    marks::{Pieces, pieces},
    parts::Parts,
    view::{CodeEditor, EditorEvent},
};
use gpui::{
    AnyWindowHandle, AppContext as _, Context, Entity, Focusable as _, FutureExt as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Subscription, Task,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _,
    input::{
        Enter, Escape, Input, InputEvent, InputState, RangeDecoration, RangeDecorationCollection,
        Rope, RopeExt as _,
    },
};
use std::ops::Range;

pub(crate) struct Renaming {
    window: AnyWindowHandle,
    pub(crate) field: Entity<InputState>,
    old: String,
    /// In bytes and in the order of the text.
    places: Vec<Range<usize>>,
    pub(crate) frames: RangeDecorationCollection,
    /// What was asked about, for the next question.
    at: usize,
    asking: Option<Task<()>>,
    /// What stands against the name in the field, and the line it is in.
    pub(crate) conflicts: Vec<(Option<usize>, String)>,
    _heard: Subscription,
}

impl Renaming {
    /// Whether the edits are for the places that were shown, and for all of them.
    fn fits(&self, text: &Rope, edits: &[TextEdit]) -> Result<Pieces, Failure> {
        let changes = fitting(text, edits).map_err(Failure::Edit)?;
        let is_same = changes.iter().map(|(range, _)| range).eq(&self.places);
        is_same.then_some(changes).ok_or(Failure::OtherPlaces)
    }
}

/// The places in bytes. If one of them is wrong the others are not to be trusted: a part of them would get the new name, and the rest not.
fn places(parts: &Parts, at: usize, found: &Rename) -> Result<Vec<Range<usize>>, EditError> {
    let text = &parts.text;
    let edits = found.places.iter().map(|range| TextEdit {
        range: range.clone(),
        text: String::new(),
    });
    let places = fitting(text, &edits.collect::<Vec<_>>())?;
    let places: Vec<_> = places.into_iter().map(|(range, _)| range).collect();
    let own = crate::view::bytes(text, &found.range)?;
    let is_sound = places.iter().all(|range| !range.is_empty()) && places.contains(&own);
    if !is_sound {
        return Err(EditError::OutOfBounds);
    }
    let is_here = (found.places.iter()).all(|range| parts.allows(Some(&(at..at)), range));
    is_here.then_some(places).ok_or(EditError::OutsidePart)
}

impl CodeEditor {
    /// Asks the host what is at the caret, and the user for another name.
    pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_change(Command::Rename, cx) {
            return;
        }
        let at = self.selection(cx).start;
        let answer = self.ask(at, Some(at..at), cx, |host, request, cx| {
            host.prepare_rename(request, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        self.questions.listing = Some(cx.spawn_in(window, async move |editor, cx| {
            let found = match answer.await {
                Err(_) => Err(Failure::TimedOut),
                Ok(Err(error)) => Err(Failure::Host(error)),
                Ok(Ok(None)) => Err(Failure::NoName),
                Ok(Ok(Some(found))) => Ok(found),
            };
            _ = editor.update_in(cx, |editor, window, cx| {
                // A change that nobody has told of yet drops the question here.
                editor.sync(cx);
                if editor.questions.listing.take().is_none() || editor.is_composing(cx) {
                    return;
                }
                let places = found
                    .and_then(|found| places(&editor.parts, at, &found).map_err(Failure::Edit));
                match places {
                    Ok(places) => editor.open_rename(at, places, window, cx),
                    Err(reason) => editor.fail(Command::Rename, reason, cx),
                }
            });
        }));
    }

    fn open_rename(
        &mut self,
        at: usize,
        places: Vec<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.settled.slice(places[0].clone()).to_string();
        let field = cx.new(|cx| {
            let mut field =
                InputState::new(window, cx).placeholder(crate::wording::wording().new_name());
            field.set_value(old.clone(), window, cx);
            field.set_selected_range(0..old.len(), cx);
            field
        });
        field.focus_handle(cx).focus(window, cx);
        let heard = cx.subscribe(&field, |editor, _, event: &InputEvent, cx| match event {
            // The answer would be about another name.
            InputEvent::Change => {
                if let Some(renaming) = &mut editor.renaming {
                    renaming.asking = None;
                    renaming.conflicts.clear();
                    cx.notify();
                }
            }
            InputEvent::Blur => editor.drop_rename(cx),
            _ => {}
        });
        let frames = self.state.update(cx, |state, cx| {
            let frames = places.iter().cloned().map(RangeDecoration::new).collect();
            state.create_range_decorations_collection(frames, cx)
        });
        self.renaming = Some(Renaming {
            window: window.window_handle(),
            field,
            old,
            places,
            frames,
            at,
            asking: None,
            conflicts: Vec::new(),
            _heard: heard,
        });
        cx.notify();
    }

    /// The text, the caret or the host is another, or nobody looks at the field any more.
    pub(crate) fn drop_rename(&mut self, cx: &mut Context<Self>) {
        if let Some(renaming) = self.renaming.take() {
            renaming.frames.dispose(cx);
            self.focus_text_after(renaming.window, renaming.field.focus_handle(cx), cx);
            cx.notify();
        }
    }

    fn close_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_rename(cx);
        self.focus_handle(cx).focus(window, cx);
    }

    fn ask_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A change of the text or the caret takes the field away here.
        self.sync(cx);
        let Some(renaming) = &self.renaming else {
            return;
        };
        let name = renaming.field.read(cx).value().to_string();
        let at = renaming.at;
        if name.is_empty() || name == renaming.old {
            self.close_rename(window, cx);
            return;
        }
        let answer = self.ask(at, Some(at..at), cx, |host, request, cx| {
            host.rename(request, name, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        let asking = cx.spawn_in(window, async move |editor, cx| {
            let found = match answer.await {
                Err(_) => Err(Failure::TimedOut),
                Ok(Err(error)) => Err(Failure::Host(error)),
                Ok(Ok(None)) => Err(Failure::NoName),
                Ok(Ok(Some(found))) => Ok(found),
            };
            _ = editor.update_in(cx, |editor, window, cx| {
                editor.sync(cx);
                let Some(renaming) = &mut editor.renaming else {
                    return;
                };
                // Another letter is on its way into the field.
                let is_asked = renaming.asking.take().is_some();
                if !is_asked || renaming.field.read(cx).is_composing() {
                    return;
                }
                let found = found.and_then(|found| editor.renamed(found, window, cx));
                if let Err(reason) = found {
                    editor.fail(Command::Rename, reason, cx);
                }
            });
        });
        if let Some(renaming) = &mut self.renaming {
            renaming.conflicts.clear();
            renaming.asking = Some(asking);
            cx.notify();
        }
    }

    fn renamed(
        &mut self,
        found: Renamed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Failure> {
        let Some(renaming) = &mut self.renaming else {
            return Ok(());
        };
        match found {
            Renamed::Conflicts(conflicts) => {
                let text = &self.settled;
                let conflicts = conflicts.into_iter().map(|Conflict { range, message }| {
                    // One without a place, or with a wrong one, still stands against the name.
                    let place = range.and_then(|range| crate::view::bytes(text, &range).ok());
                    let line = place.map(|place| text.offset_to_point(place.start).row + 1);
                    (line, message)
                });
                renaming.conflicts = conflicts.collect();
                if renaming.conflicts.is_empty() {
                    let unknown = crate::wording::wording().unusable_name().to_string();
                    renaming.conflicts.push((None, unknown));
                }
                cx.notify();
            }
            Renamed::Changes(set) => {
                let own = set.own(&self.key, self.version).map_err(Failure::Edit)?;
                renaming.fits(&self.settled, &own.edits)?;
                self.close_rename(window, cx);
                cx.emit(EditorEvent::ChangesProposed(set));
            }
            Renamed::Edits(edits) => {
                let changes = renaming.fits(&self.settled, &edits)?;
                let changes = pieces(&self.settled, changes);
                self.close_rename(window, cx);
                self.change(&changes, window, cx);
            }
        }
        Ok(())
    }

    /// Whether the keys are for the letter that is being composed in the field.
    fn is_composing_name(&self, cx: &Context<Self>) -> bool {
        (self.renaming.as_ref()).is_some_and(|renaming| renaming.field.read(cx).is_composing())
    }

    pub(crate) fn render_rename(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let renaming = self.renaming.as_ref()?;
        let conflicts = renaming.conflicts.iter().map(|(line, message)| {
            let text = match line {
                Some(line) => crate::wording::wording().at_line(*line, message),
                None => message.clone(),
            };
            div().px_2().text_color(cx.theme().danger).child(text)
        });
        let conflicts: Vec<_> = conflicts.collect();
        Some(
            div()
                .absolute()
                .top_1()
                .right_4()
                .w(px(360.))
                .occlude()
                .text_sm()
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .border_1()
                .border_color(cx.theme().border)
                .capture_action(cx.listener(|editor, _: &Enter, window, cx| {
                    if !editor.is_composing_name(cx) {
                        cx.stop_propagation();
                        editor.ask_rename(window, cx);
                    }
                }))
                .capture_action(cx.listener(|editor, _: &Escape, window, cx| {
                    if !editor.is_composing_name(cx) {
                        cx.stop_propagation();
                        editor.close_rename(window, cx);
                    }
                }))
                .child(Input::new(&renaming.field).aria_label(crate::wording::wording().new_name()))
                .child(
                    div()
                        .px_2()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::wording::wording().rename(renaming.places.len())),
                )
                .children(conflicts),
        )
    }
}
