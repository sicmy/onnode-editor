//! What the host shows beside the lines while a program runs: breakpoints in the margin, the running line, and values behind the lines. The host
//! has them. The editor keeps each one with its line while the text changes, until the host says it anew.

use crate::{
    document::*,
    folds::reveal,
    marks::{Marks, Step, compared, narrowed},
    view::{CodeEditor, EditorEvent},
};
use gpui::{
    AnyElement, App, Bounds, Context, Entity, Font, Hsla, IntoElement as _, MouseButton,
    MouseDownEvent, PathBuilder, Pixels, SharedString, Styled as _, TextAlign, TextRun, WeakEntity,
    Window, canvas, fill, font, outline, point, px, size,
};
use gpui_component::{
    ActiveTheme as _,
    input::{
        EditorState, GutterColumn, InputHitArea, LineDecoration, LineDecorationCollection,
        LineDecorationProvider, Rope, RopeExt as _,
    },
};
use std::{
    borrow::Cow,
    cell::Cell,
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

/// More of a value is of no use behind a line.
const LONGEST: usize = 300;

/// Of several that come to one line the last one here stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BreakpointState {
    Disabled,
    /// Whoever runs the program has not taken it, or not yet.
    Unverified,
    Set,
}

/// Lines are counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub line: usize,
    pub state: BreakpointState,
}

/// Shown behind the end of the line, in one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineValue {
    pub line: usize,
    pub text: String,
}

/// Where a program has stopped, and what is known of its values there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub line: usize,
    pub values: Vec<LineValue>,
}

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
    all: Anchors,
    /// What was put among them, until the edits before that have been told of: a guess where all are, in the text now and in the settled one.
    /// Only those who ask before that see it.
    shown: Vec<(Rope, Anchors)>,
    /// How many of these are still to come.
    awaited: usize,
    /// The text before the letter that is being composed, and where they were in it: the letter can take several lines away that are still there
    /// for everybody else.
    before: Option<(Rope, Anchors)>,
    /// Counts how often the document was opened anew.
    opened: u64,
}

#[derive(Default)]
pub(crate) struct Beside {
    /// The library asks for it while the editor is at work.
    has_margin: Rc<Cell<bool>>,
    /// By line. An edit takes them away, for they may be wrong then.
    values: BTreeMap<usize, SharedString>,
    /// The breakpoints as the host knows them.
    told: Vec<Breakpoint>,
    decorated: Option<LineDecorationCollection>,
}

fn first_letter(text: &Rope, line: usize) -> usize {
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
fn guess(all: &mut Anchors, before: &Rope, after: &Rope) {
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
fn shift(all: &mut Anchors, steps: &[Step], is_guess: bool) {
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
fn settle(all: &mut Anchors) {
    sort(all);
    all.dedup_by(|one, kept| one.row == kept.row && is_break(&one.what) && is_break(&kept.what));
}

impl Lines {
    fn has(&self, is: impl Fn(&What) -> bool) -> bool {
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
    fn told(&mut self, opened: u64) {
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
fn among<'a>(all: &'a [Anchor], rows: &Range<usize>) -> &'a [Anchor] {
    let first = all.partition_point(|one| one.row < rows.start);
    let count = all[first..].partition_point(|one| one.row < rows.end);
    &all[first..first + count]
}

fn is_break(what: &What) -> bool {
    matches!(what, What::Break(_))
}

impl Marks {
    /// Where they are in another text than the one the library has last told of.
    fn lines_in(&self, text: &Rope) -> Cow<'_, [Anchor]> {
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

/// Asked by the library with every frame.
struct Decorating {
    editor: WeakEntity<CodeEditor>,
    is_copy: bool,
    has_margin: Rc<Cell<bool>>,
}

impl LineDecorationProvider for Decorating {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Some(editor) = self.editor.upgrade() else {
            return Vec::new();
        };
        let editor = editor.read(cx);
        let color = cx.theme().warning.opacity(0.18);
        let all = editor.lines_shown(self.is_copy, cx);
        let running = among(&all, &rows)
            .iter()
            .filter(|one| one.what == What::Running);
        running
            .map(|one| LineDecoration::new(one.row).with_background(color))
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        self.has_margin.get()
    }
}

/// What is painted over a pane, in this order.
enum Drawn {
    Quad(gpui::PaintQuad),
    Arrow(Bounds<Pixels>, Hsla),
}

impl CodeEditor {
    /// What is beside the lines of a pane. The other one has no letter that is still composed.
    pub(crate) fn lines_shown(&self, is_copy: bool, cx: &App) -> Cow<'_, [Anchor]> {
        match is_copy && self.is_composing(cx) {
            true => self.marks.lines_in(&self.settled),
            false => {
                let lines = &self.marks.lines;
                Cow::Borrowed(lines.shown.first().map_or(&lines.all, |(_, all)| all))
            }
        }
    }

    /// Puts others in the place of those that `is` names. The new ones are of the settled text.
    pub(crate) fn put_lines(
        &mut self,
        is: fn(&What) -> bool,
        mut new: Anchors,
        cx: &mut Context<Self>,
    ) {
        settle(&mut new);
        let among = move |kept: &[Anchor], new: &Anchors| {
            let kept = kept.iter().filter(|one| !is(&one.what));
            let mut all: Anchors = new.iter().chain(kept).copied().collect();
            settle(&mut all);
            all
        };
        let text = self.state.read(cx).text().clone();
        let settled = self.settled.clone();
        let of_settled = new.clone();
        guess(&mut new, &settled, &text);
        let marks = &self.marks;
        let mut shown = vec![(text.clone(), among(&marks.lines_in(&text), &new))];
        if !is_same(&settled, &text) {
            let all = among(&marks.lines_in(&settled), &of_settled);
            shown.push((settled.clone(), all));
        }
        let lines = &mut self.marks.lines;
        lines.shown = shown;
        lines.awaited += 1;
        let opened = lines.opened;
        // Those that stay may have edits before them that are still to be told of.
        self.in_turn(cx, move |marks| {
            if marks.lines.opened != opened {
                return;
            }
            let mut kept = std::mem::take(&mut marks.lines.all);
            guess(&mut kept, marks.text(), &text);
            let is_ahead = marks.is_ahead();
            let lines = &mut marks.lines;
            lines.all = among(&kept, &new);
            if is_ahead {
                let kept = match &lines.before {
                    Some((of, all)) if is_same(of, &settled) => all.clone(),
                    _ => {
                        guess(&mut kept, &text, &settled);
                        kept
                    }
                };
                lines.before = Some((settled, among(&kept, &of_settled)));
            }
            lines.told(opened);
            marks.set_text(text);
        });
        self.repaint(cx);
    }

    /// To be called right after an edit of our own, for the library tells of it only later and what it was would have to be guessed until then.
    /// `edits` are of `before`, with the length of what came in their place.
    pub(crate) fn foresee(
        &mut self,
        before: &Rope,
        mut edits: Vec<(Range<usize>, usize)>,
        cx: &mut Context<Self>,
    ) {
        let mut all = self.marks.lines_in(before).into_owned();
        if all.is_empty() {
            return;
        }
        // In the order the library does them: from the end, and of several at one place the last one first.
        edits.reverse();
        edits.sort_by_key(|(old, _)| std::cmp::Reverse((old.start, old.end)));
        let after = self.state.read(cx).text().clone();
        // What comes in the place of the later ones is there already when an earlier one is done.
        let mut text = before.clone();
        let mut longer = edits.iter().fold(0isize, |longer, (old, new)| {
            longer + *new as isize - old.len() as isize
        });
        let mut steps = Vec::with_capacity(edits.len());
        for (old, new) in edits {
            longer -= new as isize - old.len() as isize;
            let start = old.start.strict_add_signed(longer);
            let old_text = text.clone();
            text.replace(old.clone(), &after.slice(start..start + new).to_string());
            let given = old.clone();
            // As `Marks::follow` does, or the answer would be another one later.
            let came = old.start..old.start + new;
            let (old, new) = narrowed(&old_text, &text, old, came);
            steps.push(Step {
                before: old_text,
                after: text.clone(),
                given,
                old,
                new,
            });
        }
        shift(&mut all, &steps, false);
        let lines = &mut self.marks.lines;
        lines.shown = vec![(after, all)];
        lines.awaited += 1;
        let opened = lines.opened;
        self.in_turn(cx, move |marks| marks.lines.told(opened));
    }

    fn repaint(&self, cx: &mut Context<Self>) {
        for state in self.shown() {
            state.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Whether there is room for breakpoints beside the numbers of the lines, and whether they can be asked for. There is none at first.
    pub fn set_margin(&mut self, shows: bool, cx: &mut Context<Self>) {
        self.beside.has_margin.set(shows);
        self.decorate(cx);
        self.repaint(cx);
    }

    pub fn has_margin(&self) -> bool {
        self.beside.has_margin.get()
    }

    /// Tells the library what to ask, once for each pane.
    pub(crate) fn decorate(&mut self, cx: &mut Context<Self>) {
        let editor = cx.weak_entity();
        let has_margin = self.beside.has_margin.clone();
        let decorate = |state: &Entity<EditorState>, is_copy, cx: &mut Context<Self>| {
            let asked = Rc::new(Decorating {
                editor: editor.clone(),
                is_copy,
                has_margin: has_margin.clone(),
            });
            state.update(cx, |state, cx| {
                // Outermost, so that what is drawn there is easy to place.
                let order = [
                    GutterColumn::FoldIcons,
                    GutterColumn::LineNumbers,
                    GutterColumn::Decorations,
                    GutterColumn::Icons,
                ];
                state.set_gutter_order(order, cx);
                state.create_line_decorations_collection(asked, cx)
            })
        };
        if self.beside.decorated.is_none() {
            self.beside.decorated = Some(decorate(&self.state, false, cx));
        }
        if let Some(copy) = &mut self.copy
            && copy.decorated.is_none()
        {
            copy.decorated = Some(decorate(&copy.state, true, cx));
        }
    }

    pub(crate) fn is_decorated(&self) -> bool {
        self.beside.decorated.is_some()
    }

    /// All breakpoints of the text, in the place of those before. With one wrong line, or two for one line, none is taken.
    pub fn set_breakpoints(
        &mut self,
        key: &DocumentKey,
        version: Version,
        breakpoints: &[Breakpoint],
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        self.fits(key, version, breakpoints.iter().map(|one| one.line), cx)?;
        let anchor =
            |one: &Breakpoint| Anchor::new(&self.settled, one.line, What::Break(one.state));
        let anchors = breakpoints.iter().map(anchor).collect();
        self.beside.told = breakpoints.to_vec();
        self.beside.told.sort_by_key(|one| one.line);
        self.put_lines(is_break, anchors, cx);
        Ok(())
    }

    fn fits(
        &mut self,
        key: &DocumentKey,
        version: Version,
        lines: impl Iterator<Item = usize>,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        self.sync(cx);
        if *key != self.key || version != self.version {
            return Err(EditError::Stale);
        }
        let mut lines: Vec<_> = lines.collect();
        lines.sort();
        let last = self.settled.offset_to_point(self.settled.len()).row;
        if lines.last().is_some_and(|line| *line > last) {
            return Err(EditError::OutOfBounds);
        }
        match lines.windows(2).any(|two| two[0] == two[1]) {
            true => Err(EditError::Duplicate),
            false => Ok(()),
        }
    }

    /// Where they are now, in the settled text: what a host keeps, and gives to whoever runs the program.
    pub fn breakpoints(&mut self, cx: &mut Context<Self>) -> Vec<Breakpoint> {
        self.sync(cx);
        self.breakpoints_now()
    }

    fn breakpoints_now(&self) -> Vec<Breakpoint> {
        let all = self.marks.lines_in(&self.settled);
        let found = all.iter().filter_map(|one| match one.what {
            What::Break(state) => Some(Breakpoint {
                line: one.row,
                state,
            }),
            _ => None,
        });
        found.collect()
    }

    /// To be called when the text and what the library has told of may have come together.
    pub(crate) fn tell_lines(&mut self, cx: &mut Context<Self>) {
        let lines = &self.marks.lines;
        if lines.awaited > 0
            || self.beside.told.is_empty() && !lines.has(is_break)
            || self.is_composing(cx)
            || !self.marks.is_of(&self.settled)
        {
            return;
        }
        let now = self.breakpoints_now();
        if now != self.beside.told {
            self.beside.told = now;
            cx.emit(EditorEvent::BreakpointsMoved(self.version));
        }
    }

    /// Asks the host for a breakpoint at the caret, or to take it away.
    pub fn toggle_breakpoint(&mut self, cx: &mut Context<Self>) {
        if !self.has_margin() || self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        let caret = match self.state.read(cx).selections().first() {
            Some((range, true)) => range.start,
            Some((range, false)) => range.end,
            None => return,
        };
        self.ask_breakpoint(self.settled.offset_to_point(caret).row, cx);
    }

    fn ask_breakpoint(&mut self, line: usize, cx: &mut Context<Self>) {
        let version = self.version;
        cx.emit(EditorEvent::BreakpointToggled { line, version });
    }

    /// The program has stopped at a line. It is scrolled to, and the caret stays where it is.
    pub fn set_running(
        &mut self,
        key: &DocumentKey,
        version: Version,
        running: Running,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        self.fits(key, version, [running.line].into_iter(), cx)?;
        let lines = running.values.iter().map(|value| value.line);
        self.fits(key, version, lines, cx)?;
        let shown = |value: LineValue| {
            let text: String = value.text.chars().take(LONGEST).collect();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (value.line, text.into())
        };
        self.beside.values = running.values.into_iter().map(shown).collect();
        self.decorate(cx);
        let anchor = Anchor::new(&self.settled, running.line, What::Running);
        self.put_lines(|what| *what == What::Running, vec![anchor], cx);
        // A letter that is composed may have taken lines away above it.
        let all = self.lines_shown(false, cx);
        let running = all.iter().find(|one| one.what == What::Running);
        if let Some(row) = running.map(|one| one.row) {
            self.show_line(row, cx);
        }
        Ok(())
    }

    /// The program goes on or has ended: the line and the values go, whatever the text is by now, and nothing else.
    pub fn end_running(&mut self, cx: &mut Context<Self>) {
        self.beside.values.clear();
        self.put_lines(|what| *what == What::Running, Vec::new(), cx);
    }

    /// The line the program has stopped at, as long as it is in the text.
    pub fn running_line(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        self.sync(cx);
        let all = self.marks.lines_in(&self.settled);
        let running = all.iter().find(|one| one.what == What::Running)?;
        Some(running.row)
    }

    pub(crate) fn drop_values(&mut self) {
        self.beside.values.clear();
    }

    /// The document was opened anew.
    pub(crate) fn drop_lines(&mut self) {
        self.beside.told.clear();
        self.drop_values();
        self.lenses.forget();
        self.marks.lines.clear();
    }

    fn show_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let at = state.text().line_start_offset(line);
            let folds = state.display_map().folded_ranges().len();
            reveal(state, &(at..at), cx);
            // Which lines are seen was found out with the fold.
            let is_opened = state.display_map().folded_ranges().len() != folds;
            let (Some(rows), Some(height)) = (state.visible_row_range(), state.line_height())
            else {
                return;
            };
            // The first and the last one may be cut.
            if !is_opened && rows.start < line && line + 2 < rows.end {
                return;
            }
            let shown = state.input_bounds().size.height;
            let mut sight = state.scroll_offset();
            let above = crate::marks::depth(state, at) - (shown - height) / 2.;
            sight.y = -above.max(px(0.));
            state.set_scroll_offset(sight, cx);
        });
    }

    /// How text is painted that is not of the document.
    pub(crate) fn faint(&self, cx: &App) -> (Font, Pixels, Hsla) {
        let theme = cx.theme();
        let family = self.font.family.clone().map(SharedString::from);
        let family = family.unwrap_or_else(|| theme.mono_font_family.clone());
        let size = self.font.size.map_or(theme.mono_font_size, px);
        (font(family), size, theme.muted_foreground.opacity(0.7))
    }

    /// Takes a click that is not one into the text. The editor of the library does not hear of it then.
    pub(crate) fn pressed_beside(
        &mut self,
        is_copy: bool,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = match (&self.copy, is_copy) {
            (Some(copy), true) => copy.state.clone(),
            _ => self.state.clone(),
        };
        if event.button != MouseButton::Left {
            return false;
        }
        let lens = self.lens_at(is_copy, event.position);
        let hit = state.read(cx).hit_test(event.position);
        let line = hit.filter(|hit| {
            let icons = Some(GutterColumn::Icons);
            let is_margin =
                matches!(hit.area, InputHitArea::Gutter { column, .. } if column == icons);
            is_margin && !hit.spacer && self.has_margin()
        });
        let line = line.and_then(|hit| hit.row);
        if lens.is_none() && line.is_none() {
            return false;
        }
        cx.stop_propagation();
        window.prevent_default();
        let shown = state.read(cx).text().clone();
        self.commit_composition(window, cx);
        self.sync(cx);
        // The letter can have taken lines away that this pane still had.
        let line = line.and_then(|line| {
            let mut pressed = vec![Anchor::new(&shown, line, What::Running)];
            guess(&mut pressed, &shown, &self.settled);
            pressed.first().map(|one| one.row)
        });
        match (lens, line) {
            (Some(lens), _) => self.take_lens(lens, cx),
            (_, Some(line)) => self.ask_breakpoint(line, cx),
            _ => {}
        }
        true
    }

    /// The breakpoints, the arrow, the values and the lenses of a pane. Only when the text is painted is it known where they belong.
    pub(crate) fn render_beside(
        &self,
        is_copy: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.lines_shown(is_copy, cx).is_empty() {
            // Nothing will be painted, so nothing is there to be pressed.
            self.lens_places(is_copy).borrow_mut().clear();
            return None;
        }
        let editor = cx.weak_entity();
        let paint = move |bounds, _, window: &mut Window, cx: &mut App| {
            if let Some(editor) = editor.upgrade() {
                paint(&editor, is_copy, bounds, window, cx);
            }
        };
        let painted = canvas(|_, _, _| (), paint).absolute().top_0().left_0();
        Some(painted.size_full().into_any_element())
    }
}

/// The lines of a pane that have a breakpoint, and the one the program has stopped at. The line that is left of a fold stands for all in it.
fn rows_in_margin(
    editor: &CodeEditor,
    state: &EditorState,
    is_copy: bool,
    cx: &App,
) -> (BTreeMap<usize, BreakpointState>, Option<usize>) {
    let all = editor.lines_shown(is_copy, cx);
    let folds = state.display_map().folded_ranges();
    let mut breaks = BTreeMap::new();
    let mut running = None;
    for Anchor { row, what, .. } in all.iter().copied() {
        if let What::Lens(_) = what {
            continue;
        }
        let hiding = folds
            .iter()
            .filter(|fold| fold.start_line < row && row < fold.end_line);
        let row = hiding.map(|fold| fold.start_line).min().unwrap_or(row);
        match what {
            What::Break(state) => {
                let shown = breaks.entry(row).or_insert(state);
                *shown = (*shown).max(state);
            }
            _ => running = Some(row),
        }
    }
    (breaks, running)
}

#[cfg(test)]
impl CodeEditor {
    pub(crate) fn values_shown(&self) -> Vec<(usize, String)> {
        let values = self.beside.values.iter();
        values
            .map(|(line, value)| (*line, value.to_string()))
            .collect()
    }

    pub(crate) fn break_rows_shown(&self, is_copy: bool, cx: &App) -> Vec<usize> {
        let state = match (&self.copy, is_copy) {
            (Some(copy), true) => copy.state.read(cx),
            _ => self.state.read(cx),
        };
        let (breaks, _) = rows_in_margin(self, state, is_copy, cx);
        breaks.into_keys().collect()
    }
}

fn paint(
    entity: &Entity<CodeEditor>,
    is_copy: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let editor = entity.read(cx);
    let state = match (&editor.copy, is_copy) {
        (Some(copy), true) => copy.state.read(cx),
        (None, true) => return,
        _ => editor.state.read(cx),
    };
    let (Some(rows), Some(height)) = (state.visible_row_range(), state.line_height()) else {
        return;
    };
    let area = state.input_bounds().intersect(&bounds);
    let theme = cx.theme();
    let all = editor.lines_shown(is_copy, cx);
    let text = state.text();
    let folds = state.display_map().folded_ranges();
    let mut drawn = Vec::new();
    if editor.has_margin() {
        let (breaks, running) = rows_in_margin(editor, state, is_copy, cx);
        let breaks = breaks.into_iter().filter(|(row, _)| rows.contains(row));
        // As wide as the library makes the column.
        let middle = |row| {
            let place = state.row_bounds(row)?;
            Some(point(
                place.origin.x + height * 0.4,
                place.origin.y + height / 2.,
            ))
        };
        let around = |middle: gpui::Point<Pixels>, side: Pixels| {
            Bounds::new(middle - point(side / 2., side / 2.), size(side, side))
        };
        for (row, state) in breaks {
            let Some(middle) = middle(row) else {
                continue;
            };
            let side = height * 0.55;
            let place = around(middle, side);
            let quad = match state {
                BreakpointState::Set => fill(place, theme.danger),
                BreakpointState::Disabled => fill(place, theme.muted_foreground.opacity(0.6)),
                BreakpointState::Unverified => {
                    let line = gpui::BorderStyle::default();
                    outline(place, theme.danger, line).border_widths(px(1.5))
                }
            };
            drawn.push(Drawn::Quad(quad.corner_radii(side / 2.)));
        }
        if let Some(middle) = running.and_then(middle) {
            drawn.push(Drawn::Arrow(around(middle, height * 0.5), theme.warning));
        }
    }
    // Behind the lines, and not over their numbers.
    let mut within = area;
    let numbers = state.line_number_width();
    within.origin.x += numbers;
    within.size.width -= numbers;
    let (font, letters, color) = editor.faint(cx);
    let mut words = Vec::new();
    let is_settled = is_copy || !editor.is_composing(cx);
    for (row, value) in editor.beside.values.range(rows.clone()) {
        let is_free = editor.proposal_line() != Some(*row)
            && folds.iter().all(|fold| fold.start_line != *row);
        if !is_settled || !is_free || state.row_bounds(*row).is_none() {
            continue;
        }
        let end = text.line_end_offset(*row);
        if let Some(end) = state.range_to_bounds(&(end..end)) {
            let place = point(end.origin.x + letters * 2., end.origin.y);
            words.push((place, value.clone(), color, None));
        }
    }
    let separator = SharedString::from("|");
    let mut row_before = None;
    for Anchor { row, what, .. } in among(&all, &rows).iter().copied() {
        let What::Lens(index) = what else {
            continue;
        };
        if editor.is_compared {
            continue;
        }
        let (Some(lens), Some(line)) = (editor.lens(index), state.row_bounds(row)) else {
            continue;
        };
        let Some(letter) = state.range_to_bounds(&{
            let at = first_letter(text, row);
            at..at
        }) else {
            continue;
        };
        let place = point(letter.origin.x, line.origin.y - height);
        // Those of one line stand side by side, and where the first one ends is known only when it has its letters.
        if row_before == Some(row) {
            words.push((place, separator.clone(), color.opacity(0.6), None));
        }
        row_before = Some(row);
        let color = match editor.are_lenses_current() {
            true => color,
            false => color.opacity(0.5),
        };
        words.push((place, lens, color, Some(index)));
    }
    let places = editor.lens_places(is_copy);
    places.borrow_mut().clear();
    // A line can be half out of sight, and the search is above the first one.
    window.with_content_mask(Some(gpui::ContentMask { bounds: area }), |window| {
        for drawn in drawn {
            match drawn {
                Drawn::Quad(quad) => window.paint_quad(quad),
                Drawn::Arrow(place, color) => {
                    let mut arrow = PathBuilder::fill();
                    arrow.move_to(place.origin);
                    arrow.line_to(point(place.right(), place.center().y));
                    arrow.line_to(place.bottom_left());
                    arrow.close();
                    if let Ok(arrow) = arrow.build() {
                        window.paint_path(arrow, color);
                    }
                }
            }
        }
    });
    window.with_content_mask(Some(gpui::ContentMask { bounds: within }), |window| {
        let mut ends = None;
        for (mut place, text, color, lens) in words {
            let is_lens = lens.is_some() || text == separator;
            let letters = if is_lens { letters * 0.85 } else { letters };
            // Behind the one before in the same row.
            if is_lens && let Some((y, end)) = ends.filter(|(y, _)| *y == place.y) {
                _ = y;
                place.x = end + letters * 0.6;
            }
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, letters, &[run], None);
            if is_lens {
                ends = Some((place.y, place.x + line.width));
            }
            if let Some(index) = lens {
                let place = Bounds::new(place, size(line.width, height)).intersect(&within);
                places.borrow_mut().push((place, index));
            }
            _ = line.paint(place, height, TextAlign::Left, None, window, cx);
        }
    });
}
