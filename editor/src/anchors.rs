//! The places of what stands beside the lines, and how they follow the text: each one stays with its line while letters and lines come and go.

use crate::{
    beside::BreakpointState,
    document::*,
    marks::{Marks, Step, compared, narrowed},
};
use gpui_component::input::{Rope, RopeExt as _};
use std::{
    borrow::Cow,
    ops::Range,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum What {
    Break(BreakpointState),
    Running,
    /// The number of the lens.
    Lens(usize),
}

/// At the first letter of its line, for that goes down when something is put before it. A line without letters has its beginning.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    pub(crate) at: usize,
    /// The line. There can be thousands, and to look it up takes a while.
    pub(crate) row: usize,
    pub(crate) what: What,
}

pub(crate) type Anchors = Vec<Anchor>;

impl Anchor {
    pub(crate) fn new(text: &Rope, row: usize, what: What) -> Self {
        let at = first_letter(text, row);
        Self { at, row, what }
    }
}

/// They follow the text as the marks do.
#[derive(Default)]
pub(crate) struct Lines {
    pub(crate) all: Anchors,
    /// What was put among them, until the edits before that have been told of: a guess where all are, in the text now and in the settled one.
    /// Only those who ask before that see it.
    pub(crate) shown: Vec<(Rope, Anchors)>,
    /// How many of these are still to come.
    pub(crate) awaited: usize,
    /// The text before the letter that is being composed, and where they were in it: the letter can take several lines away that are still there
    /// for everybody else.
    pub(crate) before: Option<(Rope, Anchors)>,
    /// Counts how often the document was opened anew.
    pub(crate) opened: u64,
}

pub(crate) fn first_letter(text: &Rope, line: usize) -> usize {
    let (start, end) = (text.line_start_offset(line), text.line_end_offset(line));
    let mut at = start;
    for letter in text.slice(start..end).chars() {
        if !letter.is_whitespace() {
            return at;
        }
        at += letter.len_utf8();
    }
    start
}

/// Where an anchor in the lines from `first` on is after the step, which ends in the line `end`. None: its line is gone.
fn place(anchor: &Anchor, step: &Step, first: usize, end: usize) -> Option<Anchor> {
    let Step {
        before,
        after,
        old,
        new,
        ..
    } = step;
    // The letter goes on being followed, also when others are written before it, for they may get a line of their own. A line without letters
    // has none to follow.
    let is_letter = before
        .char_at(anchor.at)
        .is_some_and(|letter| !letter.is_whitespace());
    let line = if anchor.at < old.start {
        if is_letter {
            return Some(*anchor);
        }
        first
    } else if old.end <= anchor.at {
        if is_letter {
            return Some(Anchor {
                at: anchor.at - old.len() + new,
                row: end,
                ..*anchor
            });
        }
        end
    } else {
        let start = before.line_start_offset(anchor.row);
        let stop = before.line_end_offset(anchor.row);
        // With all of its letters and one of the line breaks around them. Others may have been written before the one that is followed.
        let is_whole = old.start <= first_letter(before, anchor.row);
        if *new == 0 && is_whole && (stop < old.end || old.start < start && stop <= old.end) {
            return None;
        }
        anchor.row.min(end)
    };
    Some(Anchor::new(after, line, anchor.what))
}

/// What became of a line when several were replaced at once.
enum Fate {
    /// It is there, but for the blanks around it.
    Same(usize),
    /// It is another one now, or not all of it is as it was.
    Near(usize),
    Gone,
}

/// Finds the lines from `first` to `last` again in those that took their place. Whoever gives many lines anew may have changed few of them, or
/// only how far they are indented. The user waits for it, so it gives up soon and takes the rest for other lines.
fn fates(step: &Step, first: usize, last: usize, end: usize) -> Vec<Fate> {
    let lines = |text: &Rope, last| {
        let range = text.line_start_offset(first)..text.line_end_offset(last);
        text.slice(range).to_string()
    };
    let texts = [lines(&step.before, last), lines(&step.after, end)];
    let bare = texts.each_ref().map(|text| {
        let bare = text.split('\n').map(str::trim);
        bare.collect::<Vec<_>>()
    });
    // Letters outside of what was replaced say which line theirs is, however many others are like it. Only the lines between are compared.
    let is_blank = |text: &Rope, range: Range<usize>| {
        range.is_empty() || text.slice(range).to_string().trim().is_empty()
    };
    let (before, after) = (&step.before, &step.after);
    let given = &step.given;
    let came = given.start..given.end + after.len() - before.len();
    let (begin, stop) = (
        before.line_start_offset(first),
        before.line_end_offset(last),
    );
    let keeps_first = !is_blank(before, begin..given.start.max(begin));
    let keeps_last = first < last && !is_blank(before, given.end.min(stop)..stop);
    // Nothing else is in that line now, so none of the others can be there.
    let is_full = |row: usize| {
        let start = after.line_start_offset(row).max(came.start);
        let stop = after.line_end_offset(row).min(came.end);
        is_blank(after, start..stop.max(start))
    };
    let from = (keeps_first && is_full(first)) as usize;
    let to = bare[1].len() - (keeps_last && is_full(end)) as usize;
    let (from, to) = (from.min(to), to);
    let olds = keeps_first as usize..bare[0].len() - keeps_last as usize;
    let until = Instant::now() + Duration::from_millis(50);
    let mut fates = Vec::with_capacity(bare[0].len());
    if keeps_first {
        fates.push(Fate::Near(first));
    }
    for (tag, old, new) in compared(&bare[0][olds], &bare[1][from..to], until) {
        let new = new.start + from..new.end + from;
        for index in 0..old.len() {
            fates.push(match tag {
                similar::DiffTag::Equal => Fate::Same(first + new.start + index),
                _ if new.is_empty() => Fate::Gone,
                _ => Fate::Near(first + (new.start + index).min(new.end - 1)),
            });
        }
    }
    if keeps_last {
        fates.push(Fate::Near(end));
    }
    fates
}

/// Like `place`, when the step replaced several lines.
fn find(anchor: &Anchor, step: &Step, first: usize, end: usize, fate: &Fate) -> Option<Anchor> {
    let Step { before, after, .. } = step;
    let is_letter = (before.char_at(anchor.at)).is_some_and(|one| !one.is_whitespace());
    let is_out_of = |range: &Range<usize>| anchor.at < range.start || range.end <= anchor.at;
    if is_letter && is_out_of(&step.given) {
        return place(anchor, step, first, end);
    }
    match fate {
        Fate::Gone => None,
        Fate::Same(row) => {
            let blanks = anchor.at.checked_sub(first_letter(before, anchor.row));
            Some(Anchor {
                at: first_letter(after, *row) + blanks.unwrap_or(0),
                row: *row,
                ..*anchor
            })
        }
        Fate::Near(row) => match is_letter && is_out_of(&step.old) {
            true => place(anchor, step, first, end),
            false => Some(Anchor::new(after, *row, anchor.what)),
        },
    }
}

/// Where they are in another text, when nobody has told yet what was done.
pub(crate) fn guess(all: &mut Anchors, before: &Rope, after: &Rope) {
    if all.is_empty() || is_same(before, after) {
        return;
    }
    let (old, new) = narrowed(before, after, 0..before.len(), 0..after.len());
    let step = Step {
        before: before.clone(),
        after: after.clone(),
        old,
        new,
        given: 0..before.len(),
    };
    shift(all, &[step], true);
}

/// Takes them through steps that were done one after the other. A command can have one for each line and there can be as many anchors, so those
/// behind a step are not touched: they are kept apart, last one first, with one distance for all. Steps in either direction pass each only once.
pub(crate) fn shift(all: &mut Anchors, steps: &[Step], is_guess: bool) {
    let mut behind: Anchors = Vec::new();
    // To be added to what is behind: letters and lines. They wrap, for either can be less than nothing.
    let (mut far, mut down) = (0usize, 0usize);
    let mut gone = Vec::new();
    let passed = passed(steps);
    let mut is_shared = false;
    for (index, step) in steps.iter().enumerate() {
        let row = |text: &Rope, at| text.offset_to_point(at).row;
        // The lines that the edit begins and ends in, before and after it.
        let first = row(&step.before, step.old.start);
        let last = row(&step.before, step.old.end);
        let end = row(&step.after, step.old.start + step.new);
        while let Some(anchor) = all.pop_if(|anchor| first <= anchor.row) {
            behind.push(Anchor {
                at: anchor.at.wrapping_sub(far),
                row: anchor.row.wrapping_sub(down),
                ..anchor
            });
        }
        let mut touched = Vec::new();
        // What only takes away or only adds says itself which lines are meant, when it was told and not guessed.
        let by_lines = match is_guess {
            true => first < last || first < end,
            false => first < last && step.new > 0,
        };
        let mut found = None;
        while let Some(anchor) = behind.pop() {
            let now = Anchor {
                at: anchor.at.wrapping_add(far),
                row: anchor.row.wrapping_add(down),
                ..anchor
            };
            if last < now.row {
                behind.push(anchor);
                break;
            }
            // Those before the step too, when the one before it was further down.
            if now.row < first {
                all.push(now);
                continue;
            }
            let moved = match &passed[index] {
                Some(Passed::Out(rows)) if rows.contains(&now.row) => None,
                // The lines around them are as they were.
                Some(Passed::Out(rows) | Passed::In(rows)) if now.row < rows.start => Some(now),
                Some(_) => Some(Anchor {
                    at: now.at - step.old.len() + step.new,
                    row: now.row + end - last,
                    ..now
                }),
                None if by_lines => {
                    let found = found.get_or_insert_with(|| fates(step, first, last, end));
                    find(&now, step, first, end, &found[now.row - first])
                }
                None => place(&now, step, first, end),
            };
            match moved {
                Some(now) => touched.push(now),
                None => gone.push((index, now)),
            }
        }
        // Two lines can be one for a moment, so nothing is dropped before the last step.
        sort(&mut touched);
        is_shared |= touched.len() > 1;
        all.append(&mut touched);
        far = far.wrapping_add(step.new).wrapping_sub(step.old.len());
        down = down.wrapping_add(end).wrapping_sub(last);
    }
    all.extend(behind.into_iter().rev().map(|anchor| Anchor {
        at: anchor.at.wrapping_add(far),
        row: anchor.row.wrapping_add(down),
        ..anchor
    }));
    let back = come_back(&gone, &passed, steps);
    if is_shared || !back.is_empty() {
        all.extend(back);
        settle(all);
    }
}

/// Whole lines that a step takes out or puts in again, when others are moved past them. In the text that has them.
enum Passed {
    Out(Range<usize>),
    In(Range<usize>),
}

/// The library moves lines by taking the ones they pass out and putting them in on the other side, one right after the other. With which line break
/// it does so says which side that is. Anything else that is taken out and put in is of whole lines too, or it is not one of these.
fn passed(steps: &[Step]) -> Vec<Option<Passed>> {
    let mut found: Vec<_> = steps.iter().map(|_| None).collect();
    let mut index = 0;
    while index + 1 < steps.len() {
        let (one, next) = (&steps[index], &steps[index + 1]);
        let is_out = |step: &Step| step.new == 0 && !step.old.is_empty();
        let is_in = |step: &Step| step.new > 0 && step.old.is_empty();
        let (out, put) = match () {
            _ if is_out(one) && is_in(next) => (index, index + 1),
            _ if is_in(one) && is_out(next) => (index + 1, index),
            _ => {
                index += 1;
                continue;
            }
        };
        let (gone, come) = (&steps[out], &steps[put]);
        let start = come.old.start;
        let old = gone.before.slice(gone.old.clone()).to_string();
        let new = come.after.slice(start..start + come.new).to_string();
        // Taken from behind the others and put before them, or the other way round. Blank lines fit both.
        let begins = |text: &Rope, at| text.offset_to_point(at).column == 0;
        let ends = |text: &Rope, at| at == text.len() || text.char_at(at) == Some('\n');
        let is_up = old
            .strip_prefix('\n')
            .is_some_and(|lines| new.strip_suffix('\n') == Some(lines))
            && ends(&gone.before, gone.old.end)
            && begins(&come.before, start);
        let is_down = old
            .strip_suffix('\n')
            .is_some_and(|lines| new.strip_prefix('\n') == Some(lines))
            && begins(&gone.before, gone.old.start)
            && ends(&come.before, start);
        let is_up = is_up && (!is_down || start <= gone.old.start);
        if !is_up && !is_down {
            index += 1;
            continue;
        }
        let count = old.matches('\n').count();
        let out_row = gone.before.offset_to_point(gone.old.start).row + is_up as usize;
        let in_row = come.after.offset_to_point(start).row + !is_up as usize;
        found[out] = Some(Passed::Out(out_row..out_row + count));
        found[put] = Some(Passed::In(in_row..in_row + count));
        index += 2;
    }
    found
}

/// Where what was beside passed lines is after all steps.
fn come_back(gone: &[(usize, Anchor)], passed: &[Option<Passed>], steps: &[Step]) -> Anchors {
    let back = gone.iter().filter_map(|(out, anchor)| {
        let Some(Passed::Out(from)) = &passed[*out] else {
            return None;
        };
        // Its other half is right before or behind it, and pairs do not overlap.
        let before = passed[..*out].iter().rev().take_while(|one| one.is_some());
        let put = match before.count() % 2 {
            0 => out + 1,
            _ => out - 1,
        };
        let Some(Passed::In(to)) = &passed[put] else {
            return None;
        };
        let column = anchor.at - steps[*out].before.line_start_offset(anchor.row);
        let row = to.start + anchor.row - from.start;
        let mut at = steps[put].after.line_start_offset(row) + column;
        for later in &steps[put + 1..] {
            if later.old.end <= at {
                at = at - later.old.len() + later.new;
            }
        }
        let row = steps[steps.len() - 1].after.offset_to_point(at).row;
        Some(Anchor { at, row, ..*anchor })
    });
    back.collect()
}

/// In the order of the text.
fn sort(all: &mut Anchors) {
    all.sort_by_key(|Anchor { row, what, .. }| match what {
        What::Break(state) => (*row, 0, 2 - *state as usize),
        What::Running => (*row, 1, 0),
        What::Lens(index) => (*row, 2, *index),
    });
}

/// In the order of the text, and one breakpoint in a line.
pub(crate) fn settle(all: &mut Anchors) {
    sort(all);
    all.dedup_by(|one, kept| one.row == kept.row && is_break(&one.what) && is_break(&kept.what));
}

impl Lines {
    pub(crate) fn has(&self, is: impl Fn(&What) -> bool) -> bool {
        self.all.iter().any(|anchor| is(&anchor.what))
    }

    /// Whether an edit is nothing to them.
    pub(crate) fn is_idle(&self) -> bool {
        self.all.is_empty()
    }

    pub(crate) fn follow(&mut self, steps: &[Step]) {
        if !self.is_idle() {
            shift(&mut self.all, steps, false);
        }
    }

    /// To be called before the first letter of a composition comes into the text.
    pub(crate) fn keep(&mut self, text: &Rope) {
        if !self.is_idle() {
            self.before = Some((text.clone(), self.all.clone()));
        }
    }

    /// The letter is one of the text now.
    pub(crate) fn drop_kept(&mut self) {
        self.before = None;
    }

    /// One of those that were awaited has come, and with the last one nothing is guessed any more.
    pub(crate) fn told(&mut self, opened: u64) {
        if self.opened == opened {
            self.awaited -= 1;
            if self.awaited == 0 {
                self.shown.clear();
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            opened: self.opened + 1,
            ..Self::default()
        };
    }
}

/// Those of these lines. They are in the order of the text.
pub(crate) fn among<'a>(all: &'a [Anchor], rows: &Range<usize>) -> &'a [Anchor] {
    let first = all.partition_point(|one| one.row < rows.start);
    let count = all[first..].partition_point(|one| one.row < rows.end);
    &all[first..first + count]
}

pub(crate) fn is_break(what: &What) -> bool {
    matches!(what, What::Break(_))
}

impl Marks {
    /// Where they are in another text than the one the library has last told of.
    pub(crate) fn lines_in(&self, text: &Rope) -> Cow<'_, [Anchor]> {
        let lines = &self.lines;
        let known = match lines.shown.is_empty() {
            true => &lines.before,
            false => &None,
        };
        let mut known = lines.shown.iter().chain(known);
        if let Some((_, all)) = known.find(|(of, _)| is_same(of, text)) {
            return Cow::Borrowed(all);
        }
        let (own, all) = match lines.shown.first() {
            Some((of, all)) => (of, all),
            None => (self.text(), &lines.all),
        };
        if all.is_empty() || is_same(own, text) {
            return Cow::Borrowed(all);
        }
        let mut all = all.clone();
        guess(&mut all, own, text);
        Cow::Owned(all)
    }
}
