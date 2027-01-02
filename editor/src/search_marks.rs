//! Where in all of the text the search has found something, beside the scrollbar.

use crate::{document::is_same, view::CodeEditor};
use gpui::{App, Context, Entity, Hsla};
use gpui_component::{
    ActiveTheme as _,
    input::{
        EditorState, OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane,
        Rope, RopeExt as _,
    },
};
use std::{ops::Range, rc::Rc};

/// The text is taken in so many parts, by its lines and by its letters, when there are more matches. More marks do not stand apart on any screen, and
/// each of them takes time with every letter that is typed.
const PARTS: usize = 1000;

/// The marks of one view of a text. Each has a search of its own.
#[derive(Default)]
pub(crate) struct SearchMarks {
    /// What they were made of, and their colour. The library makes another list with every search.
    made_of: Option<(Rc<Vec<Range<usize>>>, Hsla)>,
    /// Where they were put. The library moves them with the text.
    put: Vec<Range<usize>>,
    pub(crate) marks: Option<OverviewRulerDecorationCollection>,
    /// The text they are for.
    text: Rope,
}

impl SearchMarks {
    /// To be called whenever something about the view is new, which is often.
    pub(crate) fn follow(&mut self, state: &Entity<EditorState>, cx: &mut App) {
        let colour = cx.theme().blue;
        let found = |cx: &App| {
            let session = state.read(cx).search_session();
            (session.is_active()).then(|| (session.matcher.matched_ranges(), colour))
        };
        let is_same_search =
            |one: &Option<(Rc<_>, Hsla)>, other: &Option<(Rc<_>, Hsla)>| match (one, other) {
                (Some(one), Some(other)) => Rc::ptr_eq(&one.0, &other.0) && one.1 == other.1,
                (one, other) => one.is_none() && other.is_none(),
            };
        let new = found(cx);
        let text = state.read(cx).text().clone();
        let is_composing = state.read(cx).is_composing();
        let is_known = is_same_search(&new, &self.made_of)
            && (new.is_none() || is_composing || is_same(&text, &self.text));
        // The same text put in the place of the text moves them, and there is nothing else to tell of it.
        let has_moved = || {
            let marks = self.marks.as_ref();
            !is_composing && marks.is_some_and(|marks| marks.get_ranges(cx) != self.put)
        };
        if is_known && !has_moved() {
            if !is_composing {
                // The next comparison reads nothing then.
                self.text = text;
            }
            return;
        }
        let places = new.as_ref().map_or(Vec::new(), |_| {
            // The library does not search again when a letter is left as it is. Another search there would lose the match it stands at.
            let mut matcher = state.read(cx).search_session().matcher.clone();
            matcher.update(&text);
            thinned(&matcher.matched_ranges(), &text)
        });
        self.text = text;
        self.made_of = new;
        if places.is_empty() && self.marks.is_none() {
            return;
        }
        let marks = places.into_iter().map(|range| {
            let mark = OverviewRulerDecoration::new(range);
            mark.with_lane(OverviewRulerLane::Center).with_color(colour)
        });
        let marks: Vec<_> = marks.collect();
        let shown = self.marks.get_or_insert_with(|| {
            state.update(cx, |state, cx| {
                state.create_overview_ruler_decorations_collection(Vec::new(), cx)
            })
        });
        shown.set(marks, cx);
        self.put = shown.get_ranges(cx);
    }
}

/// The places, or if there are too many of them, one from the first to the last in each part of the text that has any.
fn thinned(found: &[Range<usize>], text: &Rope) -> Vec<Range<usize>> {
    if found.len() <= PARTS {
        return found.to_vec();
    }
    // A mark is as high as its lines, so none may reach over many of them. A line that is wrapped is high by its letters.
    let lines = text.lines_len() / PARTS + 1;
    let letters = text.len() / PARTS + 1;
    let mut places = Vec::new();
    let mut rest = found;
    while let Some(first) = rest.first() {
        let line = (text.offset_to_point(first.start).row / lines + 1) * lines;
        let mut end = (first.start / letters + 1) * letters;
        if line < text.lines_len() {
            end = end.min(text.line_start_offset(line));
        }
        let (these, others) = rest.split_at(rest.partition_point(|range| range.start < end));
        places.push(first.start..these[these.len() - 1].end);
        rest = others;
    }
    places
}

impl CodeEditor {
    pub(crate) fn mark_matches(&mut self, cx: &mut Context<Self>) {
        self.matches.follow(&self.state, cx);
        if let Some(copy) = &mut self.copy {
            copy.matches.follow(&copy.state, cx);
        }
    }
}
