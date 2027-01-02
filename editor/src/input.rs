//! What the platform types goes through here before the library gets it. The library takes an empty composition for a deletion of the selection
//! when nothing is being composed, and a letter that comes late for a new one.

use crate::view::CodeEditor;
use gpui::{
    App, Bounds, Context, EntityInputHandler, Focusable as _, Global, KeyDownEvent, Pixels, Point,
    TextInputConfiguration, UTF16Selection, Window, WindowId,
};
use gpui_component::input::{Rope, RopeExt as _};
use std::{borrow::Cow, collections::HashMap, ops::Range};

/// The last letter that was ended without the platform, for each window. All editors in it share that: the platform tells whoever has the focus
/// by then.
#[derive(Default)]
struct Ended(HashMap<WindowId, String>);

impl Global for Ended {}

fn set_ended(letter: Option<String>, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let ended = &mut cx.default_global::<Ended>().0;
    match letter {
        Some(letter) => ended.insert(id, letter),
        None => ended.remove(&id),
    };
}

fn is_ended(text: &str, window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id();
    let ended = cx.try_global::<Ended>();
    ended
        .and_then(|ended| ended.0.get(&id))
        .is_some_and(|letter| letter == text)
}

/// The letter that is being composed.
pub(crate) struct Composition {
    handle: crate::ime::Handle,
    pub(crate) letter: Option<String>,
    /// How long the text was, in bytes, that the letter has taken the place of.
    pub(crate) over: usize,
    /// The selections when it began, if there were several: the library composes at the first of them only.
    places: Vec<(Range<usize>, bool)>,
    /// The text when it began.
    before: Rope,
    /// Where the library has its caret for all of them, until the user puts it elsewhere.
    caret: Option<Range<usize>>,
}

impl Composition {
    pub(crate) fn new(handle: crate::ime::Handle) -> Self {
        Self {
            handle,
            letter: None,
            over: 0,
            places: Vec::new(),
            before: Rope::new(),
            caret: None,
        }
    }
}

impl CodeEditor {
    /// To be called when the state has changed: a composition that is over although the platform did not end it, as when the focus went away, is
    /// ended there too.
    pub(crate) fn end_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composition.letter.is_some() && !self.is_composing(cx) {
            self.letter_ended(cx);
            let letter = self.composition.letter.take().unwrap_or_default();
            set_ended(Some(letter.clone()), window, cx);
            self.spread(&letter, window, cx);
            crate::ime::forget(self.composition.handle, window, cx);
        }
    }

    /// A letter that ended in a field of the editor.
    pub(crate) fn forget_letter(
        &mut self,
        letter: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        set_ended(Some(letter), window, cx);
        crate::ime::forget(self.composition.handle, window, cx);
    }

    /// A key that types something is no late message about the letter before.
    pub(crate) fn key_pressed(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let held = event.keystroke.modifiers;
        if !held.control && !held.alt && !held.platform {
            set_ended(None, window, cx);
        }
    }

    /// The end of the letter has moved the caret of the library, not the user.
    pub(crate) fn follow_caret(&mut self, cx: &Context<Self>) {
        if self.composition.caret.is_some() {
            self.composition.caret = Some(self.state.read(cx).selected_range());
        }
    }

    /// The user has clicked while a letter was composed. With Alt the click adds a caret, else it is the only one.
    pub(crate) fn clicked(&mut self, adds: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !adds && self.focus_handle(cx).is_focused(window) {
            self.composition.caret = None;
        }
        self.commit_composition(window, cx);
    }

    /// For what edits or moves carets in its own way: the letter is put at every caret before.
    pub(crate) fn finish_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.composition.places.is_empty() {
            self.commit_composition(window, cx);
        }
    }

    /// The bytes that the library puts a text from the platform in the place of.
    pub(crate) fn replaced(
        &self,
        range: Option<&Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        self.state.update(cx, |state, cx| {
            let marked = state.marked_text_range(window, cx);
            match range.cloned().or(marked) {
                Some(range) => {
                    let text = state.text();
                    text.offset_utf16_to_offset(range.start)..text.offset_utf16_to_offset(range.end)
                }
                None => state.selected_range(),
            }
        })
    }

    /// Puts the letter that was composed at the first selection in the place of the others too, and ends the step of the history they share.
    pub(crate) fn spread(&mut self, letter: &str, window: &mut Window, cx: &mut Context<Self>) {
        let places = std::mem::take(&mut self.composition.places);
        let caret = self.composition.caret.take();
        let Some((first, _)) = places.first().cloned() else {
            return;
        };
        self.state.update(cx, |state, cx| {
            let end = first.start + letter.len();
            let text = state.text();
            // Any other edit has moved the places.
            let before = &self.composition.before;
            let is_there = text.len() + first.len() == before.len() + letter.len()
                && end <= text.len()
                && text.is_char_boundary(first.start)
                && text.is_char_boundary(end)
                && text.slice(first.start..end) == letter
                // In a repeated field of a snippet the library has done it itself. Then more is new than this letter, though the length can be the same.
                && text.slice(..first.start) == before.slice(..first.start)
                && text.slice(end..) == before.slice(first.end..);
            if is_there {
                // How many bytes each of them and those before it take away. They are in the order of the text, and can be many.
                let removed = |places: &[(Range<usize>, bool)]| {
                    let mut all = vec![0];
                    for (range, _) in places {
                        all.push(all[all.len() - 1] + range.len());
                    }
                    all
                };
                let removed_first = removed(&places[..1]);
                // Where a place before the edits is after them.
                let moved = |at: usize, places: &[(Range<usize>, bool)], removed: &[usize]| {
                    let count = places.partition_point(|(range, _)| range.end <= at);
                    let start = at - removed[count] + letter.len() * count;
                    // A place within what is replaced goes to the end of the letter there.
                    match places.get(count).filter(|(range, _)| range.start < at) {
                        Some((range, _)) => start - (at - range.start) + letter.len(),
                        None => start,
                    }
                };
                let edits = places[1..].iter().map(|(range, _)| {
                    let first = &places[..1];
                    let moved = |at| moved(at, first, &removed_first);
                    (moved(range.start)..moved(range.end), false)
                });
                let edits: Vec<_> = edits.collect();
                let removed = removed(&edits);
                let moved = |at| moved(at, &edits, &removed);
                let carets = edits.iter().map(|(range, _)| {
                    let at = moved(range.end);
                    (at..at, false)
                });
                // The caret at the letter stands for all of them. Others, as of a click meanwhile, stay where they are in the text.
                let mut selections = Vec::new();
                for (range, reversed) in state.selections() {
                    if caret.as_ref() == Some(&range) {
                        // After the letter, as at the other places.
                        selections.push((moved(end)..moved(end), false));
                        selections.extend(carets.clone());
                        continue;
                    }
                    selections.push((moved(range.start)..moved(range.end), reversed));
                }
                let edits = edits.iter().map(|(range, _)| (range.clone(), letter));
                state.replace_ranges(edits.collect::<Vec<_>>(), window, cx);
                state.set_selections(selections, cx);
            }
            state.end_undo_group();
        });
    }
}

/// What the system types, with LF for every line end.
fn line_ends(text: &str) -> Cow<'_, str> {
    match text.contains('\r') {
        true => Cow::Owned(crate::document::lf(text)),
        false => Cow::Borrowed(text),
    }
}

/// Where a place of a text, in UTF-16 units, is once every line end is LF: CR and LF together become one unit.
fn without_cr(text: &str, at: usize) -> usize {
    let mut units = text.encode_utf16().take(at).peekable();
    let mut gone = 0;
    while let Some(unit) = units.next() {
        if unit == '\r' as u16 && units.next_if_eq(&('\n' as u16)).is_some() {
            gone += 1;
        }
    }
    at - gone
}

impl EntityInputHandler for CodeEditor {
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The editor holds LF, whatever types.
        let text = &*line_ends(text);
        if range.is_none()
            && !self.is_composing(cx)
            && (text.is_empty() || is_ended(text, window, cx))
        {
            return;
        }
        set_ended(None, window, cx);
        self.composition.letter = None;
        if self.is_composing(cx) {
            // The library tells of the letter first and then of the other places of a field, each for itself.
            let old = self.replaced(range.as_ref(), window, cx);
            self.follow_letter(old, text, cx);
        } else if range.is_none() && self.surround(text, window, cx) {
            return;
        }
        let version = self.version;
        self.state.update(cx, |state, cx| {
            state.replace_text_in_range(range, text, window, cx)
        });
        self.follow_caret(cx);
        self.spread(text, window, cx);
        self.sync_typed(cx);
        // The caret only goes over a quote that is there already.
        if self.version != version {
            self.typed(text, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected =
            selected.map(|range| without_cr(text, range.start)..without_cr(text, range.end));
        let text = &*line_ends(text);
        if text.is_empty() && !self.is_composing(cx) {
            return;
        }
        set_ended(None, window, cx);
        self.drop_questions(cx);
        if !self.is_composing(cx) && !self.read_only {
            self.composition.places = self.state.update(cx, |state, _| {
                let places = state.selections();
                if places.len() == 1 {
                    return Vec::new();
                }
                state.begin_undo_group();
                places
            });
            self.composition.before = self.state.read(cx).text().clone();
        }
        let old = self.replaced(range.as_ref(), window, cx);
        if !self.is_composing(cx) {
            self.composition.over = old.len();
        }
        self.follow_letter(old.clone(), text, cx);
        if text.is_empty() {
            self.end_letter(old.start, text, window, cx, |state, window, cx| {
                state.replace_and_mark_text_in_range(range, text, selected, window, cx);
                // The library tells of what is gone with the next edit only, and mixes the two up. This makes it tell now.
                state.unmark_text(window, cx);
            });
        } else {
            self.state.update(cx, |state, cx| {
                state.replace_and_mark_text_in_range(range, text, selected, window, cx)
            });
        }
        self.composition.letter = self.is_composing(cx).then(|| text.to_string());
        if !self.composition.places.is_empty() {
            self.composition.caret = Some(self.state.read(cx).selected_range());
        }
        if self.composition.letter.is_none() {
            self.letter_ended(cx);
            self.spread("", window, cx);
        }
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let letter = self.composition.letter.take().unwrap_or_default();
        let start = self.replaced(None, window, cx).start;
        self.end_letter(start, &letter, window, cx, |state, window, cx| {
            state.unmark_text(window, cx)
        });
        self.letter_ended(cx);
        self.spread(&letter, window, cx);
    }

    // The rest is the library's.

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.state.update(cx, |state, cx| {
            state.text_for_range(range, adjusted, window, cx)
        })
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.state.update(cx, |state, cx| {
            state.selected_text_range(ignore_disabled, window, cx)
        })
    }

    fn marked_text_range(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.state
            .update(cx, |state, cx| state.marked_text_range(window, cx))
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.state.update(cx, |state, cx| {
            let bounds = state.text_bounds().unwrap_or(bounds);
            state.bounds_for_range(range, bounds, window, cx)
        })
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.state.update(cx, |state, cx| {
            state.character_index_for_point(point, window, cx)
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| {
            state.set_selected_text_range(range, window, cx)
        })
    }

    fn text_length_utf16(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.state
            .update(cx, |state, cx| state.text_length_utf16(window, cx))
    }

    fn accepts_text_input(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.state
            .update(cx, |state, cx| state.accepts_text_input(window, cx))
    }

    fn text_input_configuration(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TextInputConfiguration {
        self.state.update(cx, |state, cx| {
            EntityInputHandler::text_input_configuration(state, window, cx)
        })
    }
}
