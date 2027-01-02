//! Places the user may want to come back to. The host has the order of them, for it knows the way between documents; the editor keeps each one where
//! it belongs while the text changes.

use crate::{
    anchors::Lines,
    document::is_same,
    view::{CodeEditor, EditorEvent},
};
use gpui::{Context, Pixels, Point, Window};
use gpui_component::input::{EditorState, InputEditsEvent, Rope, RopeExt as _};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

/// What is replaced in a text, and by what.
pub(crate) type Pieces = Vec<(Range<usize>, String)>;

/// More than anybody goes back. The oldest go first, when a host never forgets any.
const MOST: usize = 200;
/// In bytes. What differs in more than this is taken for one piece: comparing it letter by letter would keep the user waiting.
const LONG: usize = 4000;

/// A place in this editor. It is of no use to another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MarkId(u64);

/// What is seen: how far to the side, and how high in the window the line of the active selection is. Lines come and go before it, and folds.
pub(crate) type Sight = Point<Pixels>;

#[derive(Clone)]
struct Mark {
    /// The selections in bytes with their directions, the active one first.
    places: Vec<(Range<usize>, bool)>,
    sight: Sight,
    /// The text it was made in, until the edits before it have been told of.
    of: Option<Rope>,
    /// How many ways to it are still to be gone at the end of the update.
    awaited: usize,
    /// It goes as soon as nobody waits for it.
    forgotten: bool,
}

pub(crate) struct Marks {
    /// The text that the places are of, but for those with a text of their own.
    text: Rope,
    /// The text has a letter in it that the library has not told of.
    ahead: bool,
    last: u64,
    all: BTreeMap<MarkId, Mark>,
    /// Everything that was replaced since the other pane of a split view was last brought up to the text, in that order. None: there is none.
    pub(crate) missed: Option<Missed>,
    /// What is beside the lines.
    pub(crate) lines: Lines,
}

/// One range that is replaced.
pub(crate) struct Step {
    pub(crate) before: Rope,
    pub(crate) after: Rope,
    pub(crate) old: Range<usize>,
    pub(crate) new: usize,
    /// What was said to be replaced, for `old` may leave out what is equal on both sides by chance. Letters outside of this one are the same ones.
    pub(crate) given: Range<usize>,
}

/// From one text to another, when nobody has told what was done to it.
pub(crate) fn steps(before: &Rope, after: &Rope) -> Vec<Step> {
    let mut text = before.clone();
    let (mut gone, mut come) = (0, 0);
    let steps = differences(before, after).into_iter().map(|(old, new)| {
        let start = old.start - gone + come;
        let at = start..start + old.len();
        gone += old.len();
        come += new;
        let before = text.clone();
        text.replace(at.clone(), &after.slice(start..start + new).to_string());
        Step {
            before,
            after: text.clone(),
            given: at.clone(),
            old: at,
            new,
        }
    });
    steps.collect()
}

/// Ranges that were replaced one after the other, and how long the new text is.
pub(crate) type Missed = Vec<(Range<usize>, usize)>;

/// Where a place of the other pane is after that. It lives on when its text goes.
pub(crate) fn carried(mut place: Range<usize>, missed: &Missed) -> Range<usize> {
    for (old, new) in missed {
        place = moved(&place, old, *new).unwrap_or(old.start..old.start);
    }
    place
}

/// Where a place is after `old` was replaced by something of the length `new`. None: it was within what is gone.
fn moved(place: &Range<usize>, old: &Range<usize>, new: usize) -> Option<Range<usize>> {
    let by = |at: usize| at - old.len() + new;
    if old.end <= place.start {
        return Some(by(place.start)..by(place.end));
    }
    if place.end <= old.start {
        return Some(place.clone());
    }
    if old.start <= place.start && place.end <= old.end {
        return None;
    }
    let start = match place.start {
        start if start <= old.start => start,
        _ => old.start + new,
    };
    let end = match place.end {
        end if end >= old.end => by(end),
        _ => old.start,
    };
    Some(start..end)
}

/// What really differs in an edit, as its range in `before` and the length it has in `after`. A letter that was composed is told of as if all of
/// the text were replaced.
pub(crate) fn narrowed(
    before: &Rope,
    after: &Rope,
    mut old: Range<usize>,
    mut new: Range<usize>,
) -> (Range<usize>, usize) {
    // Chunk by chunk, for the text may be large.
    while !old.is_empty() && !new.is_empty() {
        let ((a, a_start), (b, b_start)) = (before.chunk(old.start), after.chunk(new.start));
        let a = &a.as_bytes()[old.start - a_start..];
        let b = &b.as_bytes()[new.start - b_start..];
        let most = a.len().min(b.len()).min(old.len()).min(new.len());
        let same = match a[..most] == b[..most] {
            true => most,
            false => a.iter().zip(b).take_while(|(a, b)| a == b).count(),
        };
        old.start += same;
        new.start += same;
        if same < most {
            break;
        }
    }
    while !before.is_char_boundary(old.start) || !after.is_char_boundary(new.start) {
        old.start -= 1;
        new.start -= 1;
    }
    while !old.is_empty() && !new.is_empty() {
        let ((a, a_start), (b, b_start)) = (before.chunk(old.end - 1), after.chunk(new.end - 1));
        let a = &a.as_bytes()[..old.end - a_start];
        let b = &b.as_bytes()[..new.end - b_start];
        let most = a.len().min(b.len()).min(old.len()).min(new.len());
        let same = match a[a.len() - most..] == b[b.len() - most..] {
            true => most,
            false => (a.iter().rev().zip(b.iter().rev()))
                .take_while(|(a, b)| a == b)
                .count(),
        };
        old.end -= same;
        new.end -= same;
        if same < most {
            break;
        }
    }
    while !before.is_char_boundary(old.end) || !after.is_char_boundary(new.end) {
        old.end += 1;
        new.end += 1;
    }
    (old, new.len())
}

/// The pieces that differ, in the order of the text: more than one where the library has changed several places at once.
pub(crate) fn differences(before: &Rope, after: &Rope) -> Vec<(Range<usize>, usize)> {
    let (old, new) = narrowed(before, after, 0..before.len(), 0..after.len());
    if old.is_empty() && new == 0 {
        return Vec::new();
    }
    if old.is_empty() || new == 0 || old.len() + new > LONG {
        return vec![(old, new)];
    }
    let start = old.start;
    let a = before.slice(old).to_string();
    let b = after.slice(start..start + new).to_string();
    let differing = letters(&a, &b).into_iter();
    let differing = differing.map(|(old, new)| (start + old.start..start + old.end, new.len()));
    differing.collect()
}

/// The pieces of two short texts that differ, letter by letter.
fn letters(a: &str, b: &str) -> Vec<(Range<usize>, Range<usize>)> {
    fn split(text: &str) -> Vec<&str> {
        let letters = text.char_indices();
        let letters = letters.map(|(at, letter)| &text[at..at + letter.len_utf8()]);
        letters.collect()
    }
    differing(&split(a), &split(b))
}

/// What two lists have in common and what not, one after the other, as well as it can be found out until then.
///
/// The places the library says are not always right: when it moves a piece it leaves some of them behind (similar 2.7.0, `compact.rs`). Its lengths
/// are, and they come in order, so the places are counted here. Nobody else is to ask it.
pub(crate) fn compared(
    a: &[&str],
    b: &[&str],
    until: Instant,
) -> Vec<(similar::DiffTag, Range<usize>, Range<usize>)> {
    let myers = similar::Algorithm::Myers;
    let (mut old, mut new) = (0, 0);
    let found = similar::capture_diff_slices_deadline(myers, a, b, Some(until));
    let found = found.iter().map(|piece| {
        let (from, to) = (old, new);
        old += piece.old_range().len();
        new += piece.new_range().len();
        (piece.tag(), from..old, to..new)
    });
    found.collect()
}

/// The pieces that differ, in bytes. What takes too long is taken for one piece.
fn differing(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let ends = |parts: &[&str]| {
        let mut ends = vec![0];
        ends.extend(parts.iter().scan(0, |end, part| {
            *end += part.len();
            Some(*end)
        }));
        ends
    };
    let (a_ends, b_ends) = (ends(a), ends(b));
    let until = Instant::now() + Duration::from_millis(300);
    let found = compared(a, b, until).into_iter();
    let found = found.filter(|(tag, _, _)| *tag != similar::DiffTag::Equal);
    let found = found.map(|(_, old, new)| {
        (
            a_ends[old.start]..a_ends[old.end],
            b_ends[new.start]..b_ends[new.end],
        )
    });
    found.collect()
}

/// Edits of a text cut down to what they really change, in the order of the text: a host may answer with all of the text anew, and what is in the
/// middle is to stay where it is. For a large text this belongs on another thread.
pub(crate) fn pieces(text: &Rope, edits: Vec<(Range<usize>, String)>) -> Pieces {
    let mut pieces = Vec::new();
    for (range, new) in edits {
        let old = text.slice(range.clone()).to_string();
        let lines = |text| str::split_inclusive(text, '\n').collect::<Vec<_>>();
        for (a, b) in differing(&lines(&old), &lines(&new)) {
            let start = range.start + a.start;
            if a.len() + b.len() > LONG {
                pieces.push((start..start + a.len(), new[b].to_string()));
                continue;
            }
            for (from, to) in letters(&old[a], &new[b.clone()]) {
                let to = new[b.start + to.start..b.start + to.end].to_string();
                pieces.push((start + from.start..start + from.end, to));
            }
        }
    }
    pieces.sort_by_key(|(range, _)| (range.start, range.end));
    pieces
}

impl Mark {
    /// Returns false when the text of the active place is gone. The other places may go before.
    fn shift(&mut self, old: &Range<usize>, new: usize) -> bool {
        let mut active = true;
        let mut index = 0;
        self.places.retain_mut(|(place, _)| {
            let now = moved(place, old, new);
            active &= index > 0 || now.is_some();
            index += 1;
            if let Some(now) = &now {
                *place = now.clone();
            }
            now.is_some()
        });
        active
    }

    /// From one text to another, when nobody has told what was done to it.
    fn carry(&mut self, before: &Rope, after: &Rope) -> bool {
        let pieces = differences(before, after);
        // From the end, so that the pieces before are still where they were.
        pieces.iter().rev().all(|(old, new)| self.shift(old, *new))
    }
}

/// The library tells of an edit at the end of the update it was made in, and what is done here must wait for its turn among these events: a
/// place that is marked after an edit must not follow that edit. GPUI keeps the events and what is deferred in one queue.
impl Marks {
    /// Whether the library has told of all that was done to the text.
    pub(crate) fn is_of(&self, text: &Rope) -> bool {
        is_same(&self.text, text)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub(crate) fn new(text: Rope) -> Self {
        Self {
            text,
            ahead: false,
            last: 0,
            all: BTreeMap::new(),
            missed: None,
            lines: Lines::default(),
        }
    }

    pub(crate) fn text(&self) -> &Rope {
        &self.text
    }

    pub(crate) fn is_ahead(&self) -> bool {
        self.ahead
    }

    pub(crate) fn set_text(&mut self, text: Rope) {
        self.text = text;
    }

    pub(crate) fn follow(&mut self, event: &InputEditsEvent) {
        // All of them at once: they can be many, and what one takes away another may put in again.
        let mut done = Vec::new();
        for (edit, after) in event.edits() {
            let before = std::mem::replace(&mut self.text, after.clone());
            let ahead = std::mem::take(&mut self.ahead);
            if ahead {
                self.lines.drop_kept();
            }
            if self.all.is_empty() && self.missed.is_none() && self.lines.is_idle() {
                continue;
            }
            if ahead {
                if !self.lines.is_idle() {
                    done.extend(steps(&before, after));
                }
                if let Some(missed) = &mut self.missed {
                    missed.extend(differences(&before, after).into_iter().rev());
                }
                // It tells of all since the composition began as if the whole text were another. The places have followed the letter already, and
                // what is left are the other places of a field in a snippet.
                (self.all).retain(|_, mark| mark.of.is_some() || mark.carry(&before, after));
                continue;
            }
            let (old, new) = narrowed(
                &before,
                after,
                edit.start_byte..edit.old_end_byte,
                edit.start_byte..edit.new_end_byte,
            );
            if !self.lines.is_idle() {
                done.push(Step {
                    before,
                    after: after.clone(),
                    old: old.clone(),
                    new,
                    given: edit.start_byte..edit.old_end_byte,
                });
            }
            self.shift(&old, new);
        }
        self.lines.follow(&done);
    }

    /// The letter was put in the place of `old`. Afterwards nobody can tell which one of several equal letters is the new one.
    fn composed(&mut self, old: Range<usize>, letter: &str) {
        let before = self.text.clone();
        if !self.ahead {
            self.lines.keep(&before);
        }
        self.text.replace(old.clone(), letter);
        self.lines.follow(&[Step {
            before,
            after: self.text.clone(),
            old: old.clone(),
            new: letter.len(),
            given: old.clone(),
        }]);
        self.ahead = true;
        self.shift(&old, letter.len());
    }

    /// The letter was put in the place of these pieces too, the other places of a field in a snippet, and `after` is what came of it.
    fn repeated(&mut self, places: &[Range<usize>], letter: &str, after: Rope) {
        let mut text = self.text.clone();
        for place in places.iter().rev() {
            let fits = place.start <= place.end
                && place.end <= text.len()
                && text.is_char_boundary(place.start)
                && text.is_char_boundary(place.end);
            if !fits {
                return;
            }
            text.replace(place.clone(), letter);
        }
        // Else something else was done, and the texts are compared when the library tells of it.
        if text == after {
            if !self.lines.is_idle() {
                self.lines.follow(&steps(&self.text, &after));
            }
            self.text = after;
            self.ahead = true;
            for place in places.iter().rev() {
                self.shift(place, letter.len());
            }
        }
    }

    fn shift(&mut self, old: &Range<usize>, new: usize) {
        if !old.is_empty() || new > 0 {
            if let Some(missed) = &mut self.missed {
                missed.push((old.clone(), new));
            }
            (self.all).retain(|_, mark| mark.of.is_some() || mark.shift(old, new));
        }
    }
}

/// How far below the beginning of the text the line is, without what is folded away.
pub(crate) fn depth(state: &EditorState, byte: usize) -> Pixels {
    let row = state.text().offset_to_point(byte).row;
    let row = state.display_map().buffer_line_to_display_row(row);
    state.line_height().unwrap_or_default() * row as f32
}

impl CodeEditor {
    pub(crate) fn in_turn(&self, cx: &mut Context<Self>, act: impl FnOnce(&mut Marks) + 'static) {
        let editor = cx.weak_entity();
        cx.defer(move |cx| {
            _ = editor.update(cx, |editor, cx| {
                act(&mut editor.marks);
                editor.tell_lines(cx);
            });
        });
    }

    /// To be called before the library puts the letter in the place of `old`, for it may tell of that at once.
    pub(crate) fn follow_letter(
        &mut self,
        old: Range<usize>,
        letter: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only {
            let letter = letter.to_string();
            self.in_turn(cx, move |marks| marks.composed(old, &letter));
        }
    }

    /// Ends the composition of a letter that begins at `start`. In a field of a snippet the library then puts it in the other places of the field too,
    /// and leaves a caret in each, as far from the letter as the active one.
    pub(crate) fn end_letter(
        &mut self,
        start: usize,
        letter: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut EditorState, &mut Window, &mut Context<EditorState>),
    ) {
        // The library tells of it in the call, and this must come before.
        let places = Rc::new(RefCell::new(None::<(Vec<Range<usize>>, String, Rope)>));
        let told = places.clone();
        self.in_turn(cx, move |marks| {
            if let Some((places, letter, after)) = told.take() {
                marks.repeated(&places, &letter, after);
            }
        });
        self.state.update(cx, |state, cx| act(state, window, cx));
        let state = self.state.read(cx);
        let carets = state.selections();
        let active = carets[0].0.start;
        let mut others: Vec<_> = carets[1..].iter().map(|(range, _)| range.start).collect();
        if others.is_empty() || self.read_only {
            return;
        }
        others.sort();
        let over = self.composition.over;
        // Where a place is after the ones before it have changed too, and before that.
        let later = |at: usize, count: usize| at + letter.len() * count - over * count;
        let earlier =
            |at: usize, count: usize| (at + over * count).checked_sub(letter.len() * count);
        let before = others.iter().filter(|caret| **caret < active).count();
        let Some(within) = (start + letter.len() * before >= over * before)
            .then(|| later(start, before))
            .and_then(|start| active.checked_sub(start))
        else {
            return;
        };
        let mut found = Vec::new();
        for (count, caret) in others.iter().enumerate() {
            let place = caret
                .checked_sub(within)
                .and_then(|place| earlier(place, count));
            let Some(place) = place else {
                return;
            };
            found.push(place..place + over);
        }
        *places.borrow_mut() = Some((found, letter.to_string(), state.text().clone()));
    }

    /// To be called after a composition has ended: the library has told of it, or never will when the text is as it was before.
    pub(crate) fn letter_ended(&mut self, cx: &mut Context<Self>) {
        self.in_turn(cx, |marks| {
            marks.ahead = false;
            // The library tells of nothing when the letter came to nothing.
            marks.lines.drop_kept();
        });
    }

    /// Another text from outside. The numbers go on, so that an old mark never means a new place.
    pub(crate) fn restart_marks(&mut self, cx: &mut Context<Self>) {
        self.marks.all.clear();
        self.drop_lines();
        let text = self.state.read(cx).text().clone();
        self.in_turn(cx, move |marks| {
            marks.text = text;
            marks.ahead = false;
            // The other pane begins anew too.
            marks.missed = None;
        });
    }

    pub(crate) fn sight(&self, cx: &Context<Self>) -> Sight {
        let state = self.state.read(cx);
        let mut sight = state.scroll_offset();
        sight.y += depth(state, state.selected_range().start);
        sight
    }

    pub(crate) fn show_sight(&mut self, mut sight: Sight, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            sight.y -= depth(state, state.selected_range().start);
            state.set_scroll_offset(sight, cx);
        });
    }

    /// Remembers the selections and what is seen of the text.
    pub fn mark(&mut self, cx: &mut Context<Self>) -> MarkId {
        let state = self.state.read(cx);
        let places = state.selections();
        let mark = Mark {
            places,
            sight: self.sight(cx),
            of: Some(state.text().clone()),
            awaited: 0,
            forgotten: false,
        };
        self.marks.last += 1;
        let id = MarkId(self.marks.last);
        self.marks.all.insert(id, mark);
        if self.marks.all.len() > MOST {
            self.marks.all.pop_first();
        }
        self.in_turn(cx, move |marks| {
            if let Some(mark) = marks.all.get_mut(&id)
                && let Some(text) = mark.of.take()
            {
                marks.text = text;
            }
        });
        id
    }

    /// Whether the text of the mark is still there.
    pub fn has_mark(&self, id: MarkId) -> bool {
        (self.marks.all.get(&id)).is_some_and(|mark| !mark.forgotten)
    }

    pub fn forget_mark(&mut self, id: MarkId) {
        if let Some(mark) = self.marks.all.get_mut(&id) {
            mark.forgotten = true;
            if mark.awaited == 0 {
                self.marks.all.remove(&id);
            }
        }
    }

    /// Selects what was selected and shows what was seen. Returns false, and does nothing, when the mark is gone or a letter is being composed.
    /// After an edit in the same update this is done at the end of the update: only then is it known where the text of the mark is, if anywhere.
    pub fn go_to_mark(&mut self, id: MarkId, cx: &mut Context<Self>) -> bool {
        if self.is_composing(cx) || !self.has_mark(id) {
            return false;
        }
        let Some(mark) = self.marks.all.get_mut(&id) else {
            return false;
        };
        if !is_same(
            mark.of.as_ref().unwrap_or(&self.marks.text),
            self.state.read(cx).text(),
        ) {
            mark.awaited += 1;
            let editor = cx.weak_entity();
            cx.defer(move |cx| {
                _ = editor.update(cx, |editor, cx| {
                    editor.show_mark(id, cx);
                    if let Some(mark) = editor.marks.all.get_mut(&id) {
                        mark.awaited -= 1;
                        if mark.forgotten {
                            editor.forget_mark(id);
                        }
                    }
                });
            });
            return true;
        }
        self.show_mark(id, cx)
    }

    fn show_mark(&mut self, id: MarkId, cx: &mut Context<Self>) -> bool {
        if self.is_composing(cx) {
            return false;
        }
        let Some(mark) = self.marks.all.get(&id) else {
            return false;
        };
        // Another edit may have been made since the last one that was told of.
        let mut mark = mark.clone();
        let of = mark.of.take();
        let of = of.as_ref().unwrap_or(&self.marks.text);
        if !mark.carry(of, self.state.read(cx).text()) {
            return false;
        }
        let Mark { places, sight, .. } = mark;
        self.state
            .update(cx, |state, cx| state.set_selections(places, cx));
        // This may open a fold, and so comes before the scrolling.
        self.sync(cx);
        self.show_sight(sight, cx);
        true
    }

    /// Does what takes the user elsewhere in this text, and tells the host where they come from.
    pub(crate) fn jump(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        let before = self.state.read(cx).selections();
        let from = self.mark(cx);
        act(self, cx);
        if self.state.read(cx).selections() == before {
            self.forget_mark(from);
        } else {
            cx.emit(EditorEvent::Jumped(from));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Rope, moved, narrowed, pieces, steps};

    #[test]
    fn a_place_follows_the_edits_around_it() {
        // An insertion before it, at its start, within it, at its end.
        assert_eq!(moved(&(4..6), &(1..1), 2), Some(6..8));
        assert_eq!(moved(&(4..6), &(4..4), 2), Some(6..8));
        assert_eq!(moved(&(4..6), &(5..5), 2), Some(4..8));
        assert_eq!(moved(&(4..6), &(6..6), 2), Some(4..6));
        // A replacement before it, over its start, over its end, over all of it.
        assert_eq!(moved(&(4..6), &(0..3), 1), Some(2..4));
        assert_eq!(moved(&(4..6), &(3..5), 1), Some(4..5));
        assert_eq!(moved(&(4..6), &(5..9), 1), Some(4..5));
        assert_eq!(moved(&(4..6), &(4..6), 1), None);
        // A caret beside what is gone stays, and one within it does not.
        assert_eq!(moved(&(4..4), &(4..6), 0), Some(4..4));
        assert_eq!(moved(&(4..4), &(2..4), 0), Some(2..2));
        assert_eq!(moved(&(4..4), &(3..5), 3), None);
    }

    #[test]
    fn a_replaced_text_is_narrowed_to_what_differs() {
        let long = "가나다😀\n".repeat(3000);
        for (before, after, old, new) in [
            ("가 나", "한가 나", 0..0, 3),
            ("한가 나", "가 나", 0..3, 0),
            // The bytes of these letters begin and end alike.
            ("a가b", "a각b", 1..4, 3),
            ("a😀b", "a😁b", 1..5, 4),
            ("같다", "같다", 6..6, 0),
            ("", "가", 0..0, 3),
        ] {
            assert_eq!(
                narrowed(
                    &before.into(),
                    &after.into(),
                    0..before.len(),
                    0..after.len()
                ),
                (old.clone(), new)
            );
            let around = |text: &str| format!("{long}{text}!{long}");
            let (before, after) = (around(before), around(after));
            let found = narrowed(
                &before.as_str().into(),
                &after.as_str().into(),
                0..before.len(),
                0..after.len(),
            );
            if !old.is_empty() || new > 0 {
                assert_eq!(found, (old.start + long.len()..old.end + long.len(), new));
            }
        }
    }

    /// Many short texts of few letters, for that is where a comparison goes wrong.
    #[test]
    fn the_pieces_that_differ_make_the_other_text() {
        let mut seed = 88172645463325252u64;
        let mut next = |count: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) % count
        };
        let mut text = || {
            let count = next(9);
            let letters = (0..count).map(|_| ["한", "a", " ", "\n"][next(4) as usize]);
            letters.collect::<String>()
        };
        for _ in 0..20_000 {
            let (before, after) = (text(), text());
            let rope = Rope::from(before.as_str());
            let mut made = before.clone();
            for (range, new) in pieces(&rope, vec![(0..before.len(), after.clone())])
                .iter()
                .rev()
            {
                made.replace_range(range.clone(), new);
            }
            assert_eq!(made, after, "pieces: {before:?}");
            let steps = steps(&rope, &Rope::from(after.as_str()));
            let made = steps.last().map_or(rope, |step| step.after.clone());
            assert_eq!(made.to_string(), after, "steps: {before:?}");
        }
    }
}
