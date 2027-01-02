//! Where in all of the text the search has found something, beside the scrollbar.

use crate::view::CodeEditor;
use gpui::{App, Context, Entity, Hsla};
use gpui_component::{
    ActiveTheme as _,
    input::{
        EditorState, OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane,
    },
};
use std::{ops::Range, rc::Rc};

/// More marks than this do not stand apart on any screen, and each of them takes time with every letter that is typed.
const MOST: usize = 1000;

/// The marks of one pane. Each has a search of its own.
#[derive(Default)]
pub(crate) struct SearchMarks {
    /// What they were made of. The library makes another list with every search.
    found: Option<Rc<Vec<Range<usize>>>>,
    pub(crate) marks: Option<OverviewRulerDecorationCollection>,
}

impl SearchMarks {
    /// To be called whenever something about the pane is new, which is often.
    fn follow(&mut self, state: &Entity<EditorState>, colour: Hsla, cx: &mut App) {
        let session = state.read(cx).search_session();
        let found = session
            .is_active()
            .then(|| session.matcher.matched_ranges())
            .filter(|found| !found.is_empty());
        let is_known = match (&found, &self.found) {
            (Some(found), Some(known)) => Rc::ptr_eq(found, known),
            (found, known) => found.is_none() && known.is_none(),
        };
        if is_known {
            return;
        }
        let places = found.as_ref().map_or(Vec::new(), |found| {
            thinned(found, state.read(cx).text().len())
        });
        self.found = found;
        let marks = places.into_iter().map(|range| {
            let mark = OverviewRulerDecoration::new(range);
            mark.with_lane(OverviewRulerLane::Center).with_color(colour)
        });
        let marks: Vec<_> = marks.collect();
        match &self.marks {
            Some(shown) => shown.set(marks, cx),
            None => {
                self.marks = Some(state.update(cx, |state, cx| {
                    state.create_overview_ruler_decorations_collection(marks, cx)
                }))
            }
        }
    }
}

/// The places, or if there are too many of them, one from the first to the last in each of the equal parts of the text that has any.
fn thinned(found: &[Range<usize>], length: usize) -> Vec<Range<usize>> {
    if found.len() <= MOST {
        return found.to_vec();
    }
    let part = length / MOST + 1;
    let mut places = Vec::with_capacity(MOST);
    let mut rest = found;
    while let Some(first) = rest.first() {
        let end = (first.start / part + 1) * part;
        let (these, others) = rest.split_at(rest.partition_point(|range| range.start < end));
        places.push(first.start..these[these.len() - 1].end);
        rest = others;
    }
    places
}

impl CodeEditor {
    pub(crate) fn mark_matches(&mut self, cx: &mut Context<Self>) {
        let colour = cx.theme().blue;
        self.matches.follow(&self.state, colour, cx);
        if let Some(copy) = &mut self.copy {
            copy.matches.follow(&copy.state, colour, cx);
        }
    }

    /// The colours are others now.
    pub(crate) fn mark_matches_anew(&mut self, cx: &mut Context<Self>) {
        self.matches.found = None;
        if let Some(copy) = &mut self.copy {
            copy.matches.found = None;
        }
        self.mark_matches(cx);
    }
}
