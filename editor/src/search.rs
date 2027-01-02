//! The search of the library, as the editor goes along with it: F3, the match that stays selected when the search is closed, and all matches
//! selected at once.

use crate::{folds::reveal, view::CodeEditor};
use gpui::{Context, Window};
use gpui_component::input::EditorState;
use std::ops::Range;

/// Where the search of the library is, as far as the editor has seen.
#[derive(Default)]
pub(crate) struct Searching {
    /// The match an open search stands at, until the caret goes elsewhere.
    pub(crate) found: Option<Range<usize>>,
    at_match: Option<Range<usize>>,
    is_open: bool,
    /// While a command or a button of the search runs. An edit then is a replacement.
    is_replacing: bool,
}

impl CodeEditor {
    /// When the search is closed, the match it stood at is selected, as in Monaco. The library leaves the caret where the search began.
    pub(crate) fn follow_search(&mut self, edited: bool, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let session = state.search_session();
        let searching = session.is_active();
        if searching {
            let current = session_match(self.state.read(cx));
            if edited && !self.search.is_replacing {
                // Somebody types in the text, or the host changes it. The library begins at the first match again, and nobody has gone there.
                self.search.at_match = current;
                self.search.found = None;
            } else if current != self.search.at_match || (edited && self.search.is_replacing) {
                self.search.at_match = current.clone();
                if let Some(range) = &current {
                    self.state.update(cx, |state, cx| reveal(state, range, cx));
                }
                self.search.found = current;
            }
        } else if self.search.is_open {
            self.search.at_match = None;
            if let Some(range) = self.search.found.take() {
                self.state.update(cx, |state, cx| {
                    reveal(state, &range, cx);
                    state.set_selected_range(range, cx);
                });
            }
        }
        self.search.is_open = searching;
    }

    /// To be called just before something that can replace a match.
    pub(crate) fn replaces(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.is_replacing = true;
        cx.defer_in(window, |editor, _, cx| {
            editor.sync(cx);
            editor.search.is_replacing = false;
        });
    }

    /// The next match of the last search, selected. Opens the search when there was none.
    pub(crate) fn find(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let session = state.search_session();
            if session.is_active() && !session.query.is_empty() {
                // The open search goes along, so that it replaces the match that is selected here.
                let range = if forward {
                    state.next_search_match(cx)
                } else {
                    state.previous_search_match(cx)
                };
                if let Some(range) = range {
                    reveal(state, &range, cx);
                    state.set_selected_range(range, cx);
                }
                return;
            }
            if session.query.is_empty() {
                return state.open_search(false, cx);
            }
            // A closed search has the matches of an older text.
            let (query, case) = (session.query.clone(), session.case_insensitive);
            state.set_search_query(query, case, cx);
            let ranges = state.search_session().matcher.matched_ranges();
            let at = state.selected_range();
            let range = if forward {
                ranges
                    .iter()
                    .find(|range| range.start >= at.end && **range != at)
                    .or(ranges.first())
            } else {
                ranges
                    .iter()
                    .rev()
                    .find(|range| range.end <= at.start && **range != at)
                    .or(ranges.last())
            };
            let range = range.cloned();
            state.close_search(cx);
            if let Some(range) = range {
                reveal(state, &range, cx);
                state.set_selected_range(range, cx);
            }
        });
        self.sync(cx);
    }

    /// Selects all that the search finds, to be typed over at once. Where more than a match is selected, only what is found in there.
    pub(crate) fn select_matches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let session = state.search_session();
            let (query, case, active) = (
                session.query.clone(),
                session.case_insensitive,
                session.is_active(),
            );
            if query.is_empty() {
                return;
            }
            // A closed search has the matches of an older text, and an open one may not know of a letter that was just finished.
            state.set_search_query(query, case, cx);
            let found = state.search_session().matcher.matched_ranges();
            if !active {
                state.close_search(cx);
            }
            let chosen = state.selections().into_iter().map(|(range, _)| range);
            let mut within: Vec<_> = chosen.filter(|range| !range.is_empty()).collect();
            let is_match = |range: &Range<usize>| {
                let at = found.binary_search_by_key(&range.start, |found| found.start);
                at.is_ok_and(|at| found[at] == *range)
            };
            if within.iter().all(is_match) {
                within.clear();
            }
            within.sort_by_key(|range| range.start);
            let is_within = |found: &Range<usize>| {
                let next = within.partition_point(|range| range.end < found.end);
                let range = within.get(next);
                range.is_some_and(|range| range.start <= found.start)
            };
            let found = found
                .iter()
                .filter(|found| within.is_empty() || is_within(found));
            let places: Vec<_> = found.map(|found| (found.clone(), false)).collect();
            if !places.is_empty() {
                // Nobody has gone to the one the search is at, which is to take the place of these when it is closed.
                let current = session_match(state);
                self.search.at_match = current.filter(|_| active);
                state.set_selections(places, cx);
                state.focus(window, cx);
            }
        });
        self.sync(cx);
    }
}

/// The match the search is at.
fn session_match(state: &EditorState) -> Option<Range<usize>> {
    let matcher = &state.search_session().matcher;
    let found = matcher.matched_ranges();
    found.get(matcher.current_match_index()).cloned()
}
