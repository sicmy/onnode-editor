//! What the host shows beside the lines while a program runs: breakpoints in the margin, the running line, and values behind the lines. The host
//! has them. The editor keeps each one with its line while the text changes, until the host says it anew.

use crate::{
    anchors::*,
    document::*,
    folds::reveal,
    marks::{Step, narrowed},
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
use std::{borrow::Cow, cell::Cell, collections::BTreeMap, ops::Range, rc::Rc};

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
