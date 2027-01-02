//! Lenses: what the host has to say about a piece of the text, in a row of its own above it, and what a click there or a choice in the list does is
//! up to the host. They stay with their lines while the text changes, for the lines below would jump with every letter otherwise.

use crate::{
    anchors::{Anchor, What},
    document::*,
    fixes::Taken,
    parts::Parts,
    view::{CodeEditor, EditorEvent, bytes},
};
use gpui::{App, Bounds, Context, Pixels, Point, SharedString, WeakEntity, Window, px};
use gpui_component::input::{RopeExt as _, Spacer, SpacerProvider};
use std::{cell::RefCell, ops::Range, rc::Rc};

/// Stands above the line that the range begins in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lens {
    /// What it is about, such as a function: with the caret in there it can be chosen with the keys.
    pub range: Utf16Range,
    pub title: String,
    /// The host hears it when the lens is taken, and nobody else reads it.
    pub id: String,
}

/// The range is in bytes, and of the text of `of`.
pub(crate) type Found = Vec<(Range<usize>, SharedString, String)>;

/// Where the lenses of a pane were painted last.
pub(crate) type Places = Rc<RefCell<Vec<(Bounds<Pixels>, usize)>>>;

#[derive(Default)]
pub(crate) struct Lenses {
    found: Found,
    of: Version,
    places: [Places; 2],
}

impl Lenses {
    pub(crate) fn forget(&mut self) {
        self.found.clear();
        for places in &self.places {
            places.borrow_mut().clear();
        }
    }
}

/// None: one of the places is wrong, and then the others are not to be trusted either.
pub(crate) fn placed(parts: &Parts, lenses: Vec<Lens>) -> Option<Found> {
    let place = |lens: Lens| {
        let range = bytes(&parts.text, &lens.range).ok();
        let range = range.filter(|_| parts.allows(None, &lens.range))?;
        let title = lens.title.split_whitespace().collect::<Vec<_>>().join(" ");
        Some((range, title.into(), lens.id))
    };
    lenses.into_iter().map(place).collect()
}

struct Rows {
    editor: WeakEntity<CodeEditor>,
    is_copy: bool,
}

impl SpacerProvider for Rows {
    fn spacers(&self, lines: Range<usize>, cx: &App) -> Vec<Spacer> {
        let Some(editor) = self.editor.upgrade() else {
            return Vec::new();
        };
        let rows = editor.read(cx).lens_rows(self.is_copy, cx);
        let rows = rows.into_iter().filter(|row| lines.contains(row));
        rows.map(|row| Spacer::above(row, 1)).collect()
    }
}

impl CodeEditor {
    /// The lines that have lenses, in their order.
    fn lens_rows(&self, is_copy: bool, cx: &App) -> Vec<usize> {
        if self.is_compared {
            return Vec::new();
        }
        let all = self.lines_shown(is_copy, cx);
        let lenses = all.iter().filter(|one| matches!(one.what, What::Lens(_)));
        let mut rows: Vec<_> = lenses.map(|one| one.row).collect();
        rows.dedup();
        rows
    }

    pub(crate) fn set_lenses(&mut self, found: Found, cx: &mut Context<Self>) {
        if self.lenses.found.is_empty() && found.is_empty() {
            return;
        }
        // An open list has their numbers, and those are of others now.
        let is_other = self.lenses.found != found || !self.are_lenses_current();
        if is_other && self.fixes.as_ref().is_some_and(|list| list.of_lenses) {
            self.drop_fixes(cx);
        }
        let seen = |editor: &Self, cx: &App| {
            let shown = editor.shown().into_iter().enumerate();
            let above = shown.map(|(pane, state)| {
                let first = state
                    .read(cx)
                    .visible_row_range()
                    .map_or(0, |rows| rows.start);
                let rows = editor.lens_rows(pane == 1, cx);
                let above = &rows[..rows.partition_point(|row| *row <= first)];
                // There is no row for a lens in a fold.
                let lines = state.read(cx).display_map();
                let hidden = above
                    .iter()
                    .filter(|row| lines.is_buffer_line_hidden(**row));
                above.len() - hidden.count()
            });
            above.collect::<Vec<_>>()
        };
        let before = seen(self, cx);
        let anchors = found.iter().enumerate();
        let anchors = anchors.map(|(index, (range, _, _))| {
            let line = self.settled.offset_to_point(range.start).row;
            Anchor::new(&self.settled, line, What::Lens(index))
        });
        let anchors = anchors.collect();
        self.lenses.forget();
        self.lenses.found = found;
        self.lenses.of = self.version;
        self.put_lines(|what| matches!(what, What::Lens(_)), anchors, cx);
        self.make_room(cx);
        let after = seen(self, cx);
        // What is looked at stays where it is.
        for (pane, state) in self.shown().into_iter().enumerate() {
            state.update(cx, |state, cx| {
                let mut sight = state.scroll_offset();
                let rows = after[pane] as f32 - before[pane] as f32;
                if let Some(height) = state.line_height()
                    && sight.y < px(0.)
                    && rows != 0.
                {
                    sight.y = (sight.y - height * rows).min(px(0.));
                    state.set_scroll_offset(sight, cx);
                }
            });
        }
    }

    /// Tells the library to ask for the rows of the lenses. While two texts are compared it has others to ask.
    pub(crate) fn make_room(&mut self, cx: &mut Context<Self>) {
        if self.is_compared || self.lenses.found.is_empty() {
            for state in self.shown() {
                state.update(cx, |state, cx| state.refresh_spacers(cx));
            }
            return;
        }
        for (pane, state) in self.shown().into_iter().enumerate() {
            let rows = Rc::new(Rows {
                editor: cx.weak_entity(),
                is_copy: pane == 1,
            });
            state.update(cx, |state, cx| state.set_spacer_provider(Some(rows), cx));
        }
    }

    pub(crate) fn lens(&self, index: usize) -> Option<SharedString> {
        (self.lenses.found.get(index)).map(|(_, title, _)| title.clone())
    }

    pub(crate) fn are_lenses_current(&self) -> bool {
        self.lenses.of == self.version
    }

    pub(crate) fn lens_places(&self, is_copy: bool) -> Places {
        self.lenses.places[is_copy as usize].clone()
    }

    pub(crate) fn lens_at(&self, is_copy: bool, place: Point<Pixels>) -> Option<usize> {
        if self.is_compared {
            return None;
        }
        let places = self.lenses.places[is_copy as usize].borrow();
        let found = places.iter().find(|(bounds, _)| bounds.contains(&place));
        found.map(|(_, index)| *index)
    }

    /// Nothing happens when the text is another one by now: the host has yet to say what is true of that.
    pub(crate) fn take_lens(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.are_lenses_current()
            && let Some((_, _, id)) = self.lenses.found.get(index)
        {
            let (id, version) = (id.clone(), self.version);
            cx.emit(EditorEvent::LensTaken { id, version });
        }
    }

    /// Lists the lenses of the smallest piece around the caret that has any.
    pub fn show_lenses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.drop_questions(cx);
        self.drop_references(cx);
        let caret = self.state.read(cx).selected_range().start;
        let is_current = self.are_lenses_current();
        let around = self.lenses.found.iter().enumerate();
        let around = around
            .filter(|(_, (range, _, _))| is_current && range.start <= caret && caret <= range.end);
        let around: Vec<_> = around.collect();
        let smallest = around.iter().map(|(_, (range, _, _))| range.len()).min();
        let found = around
            .into_iter()
            .filter(|(_, (range, _, _))| Some(range.len()) == smallest)
            .map(|(index, (_, title, _))| (title.to_string(), Ok(Taken::Lens(index))));
        let found: Vec<_> = found.collect();
        let title = crate::wording::wording().lenses(found.len());
        self.list_fixes(title, found, 0, window, cx);
        if let Some(list) = &mut self.fixes {
            list.of_lenses = true;
        }
    }
}
