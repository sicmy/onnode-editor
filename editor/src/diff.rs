//! The text of an editor beside an earlier one of it. The editor stays the only owner of its text: this view compares, draws what differs, and puts
//! single changes back through [`CodeEditor::edit`].

use crate::{
    document::*,
    keys::label,
    looks::EditorFont,
    marks::{compared, pieces},
    view::{CodeEditor, EditorEvent},
};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Task, Window, actions, canvas, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Selectable as _, Sizable as _, Theme,
    button::{Button, ButtonVariants as _},
    input::{
        EditorState, GutterDecoration, GutterDecorationCollection, LineDecoration,
        LineDecorationCollection, LineDecorationProvider, Rope, RopeExt as _, Spacer,
        SpacerProvider, TextDecoration, TextDecorationCollection,
    },
};
use std::{
    ops::Range,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

actions!(
    onnode_diff,
    [
        NextChange,
        PreviousChange,
        RestoreChange,
        ToggleLayout,
        ScrollRemovedDown,
        ScrollRemovedUp
    ]
);

pub(crate) const CONTEXT: &str = "OnnodeDiff";
/// Nobody waits for the comparison, but it is not to run with every letter.
const PAUSE: Duration = Duration::from_millis(100);
/// How long two texts are compared. Then the rest counts as one change.
const LIMIT: Duration = Duration::from_secs(1);
/// The letters within a change are compared up to this many bytes.
const LONG: usize = 20_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiffLayout {
    #[default]
    SideBySide,
    /// The editor alone, and under it what a change has taken away.
    Inline,
}

/// One change of one comparison. After the next comparison it means nothing any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeId {
    comparison: u64,
    index: usize,
}

/// Lines that differ, counted from 0. An empty range stands before the line it begins with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub original: Range<usize>,
    pub modified: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffEvent {
    /// The texts were compared anew. The changes can be others even if there are as many.
    Compared,
    /// A change that the user wanted back could not be put back.
    RestoreFailed(EditError),
}

/// The number of the last comparison of all views: a change of another view is none of this one.
static COMPARISONS: AtomicU64 = AtomicU64::new(0);

/// What is compared: the versions of both texts.
type Of = (DocumentKey, Version, u64);

#[derive(Default)]
struct Compared {
    of: Option<Of>,
    changes: Vec<Change>,
    /// The same changes in bytes.
    bytes: Vec<[Range<usize>; 2]>,
    /// The letters that differ, in bytes of either text.
    letters: [Vec<Range<usize>>; 2],
    lines: [usize; 2],
    /// There was no time to find out what exactly differs.
    is_coarse: bool,
}

pub struct DiffEditor {
    own: gpui::EntityId,
    editor: Entity<CodeEditor>,
    /// Only to be read. It is no `CodeEditor`: that would ask the host and take its keys.
    pub(crate) original: Entity<EditorState>,
    original_text: Rope,
    pub(crate) matches: crate::search_marks::SearchMarks,
    /// How often the original was set.
    originals: u64,
    layout: DiffLayout,
    compared: Rc<Compared>,
    comparison: u64,
    /// What is being compared, and the task that does it.
    asked: Option<Of>,
    comparing: Option<Task<()>>,
    letters: [Option<TextDecorationCollection>; 2],
    gutter: Option<GutterDecorationCollection>,
    /// The lines that are new or gone.
    pub(crate) backgrounds: [Option<LineDecorationCollection>; 2],
    /// The change the user went to, as long as the caret stays there: several can be at one line.
    chosen: Option<(ChangeId, usize)>,
    /// How far down either side was last.
    level: [f64; 2],
    /// The side that was told to follow. It gets there when it is drawn, and says nothing of it.
    following: Option<usize>,
    /// Those of the editor, for the original too.
    font: EditorFont,
    pub(crate) removed_scroll: ScrollHandle,
}

impl EventEmitter<DiffEvent> for DiffEditor {}

fn compare(texts: [Rope; 2]) -> Compared {
    let until = Instant::now() + LIMIT;
    let whole = texts.each_ref().map(|text| text.to_string());
    let lines = (whole.each_ref()).map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
    let found = compared(&lines[0], &lines[1], until);
    let is_coarse = Instant::now() >= until;
    let starts = lines.each_ref().map(|lines| {
        let mut starts = vec![0];
        starts.extend(lines.iter().scan(0, |end, line| {
            *end += line.len();
            Some(*end)
        }));
        starts
    });
    let changes: Vec<_> = found
        .into_iter()
        .filter(|(tag, _, _)| *tag != similar::DiffTag::Equal)
        .map(|(_, original, modified)| Change { original, modified })
        .collect();
    let bytes: Vec<_> = changes
        .iter()
        .map(|change| {
            let of = |side: usize, lines: &Range<usize>| {
                starts[side][lines.start]..starts[side][lines.end]
            };
            [of(0, &change.original), of(1, &change.modified)]
        })
        .collect();
    let mut letters = [Vec::new(), Vec::new()];
    for [old, new] in &bytes {
        // All of the lines are new or gone, or too much is.
        let is_long = old.len() + new.len() > LONG;
        if old.is_empty() || new.is_empty() || is_long || Instant::now() >= until {
            continue;
        }
        for (side, (own, other)) in [(old, new), (new, old)].into_iter().enumerate() {
            let other = whole[1 - side][other.clone()].to_string();
            let differing = pieces(&texts[side], vec![(own.clone(), other)]).into_iter();
            let differing = differing.map(|(range, _)| range);
            letters[side].extend(differing.filter(|range| !range.is_empty()));
        }
    }
    Compared {
        of: None,
        changes,
        bytes,
        letters,
        lines: texts.each_ref().map(|text| text.lines_len()),
        is_coarse,
    }
}

/// Draws one side of what was compared.
struct Side {
    compared: Rc<Compared>,
    side: usize,
}

impl Side {
    fn lines<'a>(&self, change: &'a Change) -> (&'a Range<usize>, &'a Range<usize>) {
        match self.side {
            0 => (&change.original, &change.modified),
            _ => (&change.modified, &change.original),
        }
    }
}

fn colour(side: usize, cx: &App) -> Hsla {
    match side {
        0 => cx.theme().danger,
        _ => cx.theme().success,
    }
}

impl LineDecorationProvider for Side {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let changes = &self.compared.changes;
        let first = changes.partition_point(|change| self.lines(change).0.end <= rows.start);
        let shown = changes[first..]
            .iter()
            .map(|change| self.lines(change).0)
            .take_while(|lines| lines.start < rows.end);
        let colour = colour(self.side, cx).opacity(0.12);
        let lines = shown.flat_map(|lines| lines.start.max(rows.start)..lines.end.min(rows.end));
        lines
            .map(|line| LineDecoration::new(line).with_background(colour))
            .collect()
    }
}

/// Room for the lines that only the other side has.
impl SpacerProvider for Side {
    fn spacers(&self, _: Range<usize>, cx: &App) -> Vec<Spacer> {
        let colour = cx.theme().muted.opacity(0.5);
        let room = |line: usize, rows| match line.checked_sub(1) {
            Some(line) => Spacer::below(line, rows),
            None => Spacer::above(0, rows),
        };
        let mut rows = self.compared.lines[self.side];
        let mut other_rows = self.compared.lines[1 - self.side];
        let mut found = Vec::new();
        for change in &self.compared.changes {
            let (own, other) = self.lines(change);
            let missing = other.len().saturating_sub(own.len());
            if missing > 0 {
                found.push(room(own.end, missing).with_background(colour));
                rows += missing;
            }
            other_rows += own.len().saturating_sub(other.len());
        }
        // The empty line behind a last newline is no line of the comparison. Both sides are to end level.
        if rows < other_rows {
            let last = self.compared.lines[self.side];
            found.push(room(last, other_rows - rows));
        }
        found
    }
}

impl DiffEditor {
    /// Beside `editor` the text it is compared with. While this view lasts nothing is folded in the editor: the lines are to stand level.
    pub fn new(
        original: &str,
        editor: Entity<CodeEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = editor.read(cx).language.name();
        let text = lf(original);
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language)
                .folding(false)
                // Its caret would hide that the first line is gone.
                .active_line_only_when_focused(true)
                .soft_wrap(false);
            state.set_value(text, window, cx);
            state.set_readonly(true, cx);
            state
        });
        let modified = editor.read(cx).state.clone();
        modified.update(cx, |state, cx| state.set_folding(false, window, cx));
        cx.observe(&state, |diff, state, cx| {
            diff.scroll_along(false, cx);
            diff.matches.follow(&state, cx);
        })
        .detach();
        cx.observe_global::<Theme>(|diff, cx| diff.matches.follow(&diff.original, cx))
            .detach();
        cx.observe(&modified, |diff, _, cx| diff.scroll_along(false, cx))
            .detach();
        cx.subscribe(&editor, |diff, _, event, cx| match event {
            EditorEvent::Edited(_) => diff.compare(PAUSE, cx),
            // The buttons are for the change at the caret.
            EditorEvent::SelectionChanged => cx.notify(),
            _ => {}
        })
        .detach();
        // Another text is no edit.
        cx.observe(&editor, |diff, editor, cx| {
            // Another comparison was made for the editor: what this one marked there goes, and it says nothing of the text any more.
            if !diff.has_editor(cx) {
                if diff.asked.take().is_some() {
                    diff.comparing = None;
                    diff.wipe(cx);
                    cx.notify();
                }
                return;
            }
            diff.follow_looks(cx);
            let is_other = (diff.asked.as_ref()).is_some_and(|of| of.0 != *editor.read(cx).key());
            if is_other {
                diff.wipe(cx);
                diff.compare(Duration::ZERO, cx);
            }
        })
        .detach();
        let own = cx.entity_id();
        editor.update(cx, |editor, cx| {
            editor.is_compared = true;
            editor.compared_by = Some(own);
            editor.is_foldable = false;
            cx.notify();
        });
        // The window may be gone before, and the editor live on in another one.
        cx.on_release({
            let (editor, modified) = (editor.downgrade(), modified.clone());
            move |diff, cx| {
                diff.wipe(cx);
                if let Some(lines) = &diff.backgrounds[1] {
                    lines.dispose(cx);
                }
                if let Some(gutter) = &diff.gutter {
                    gutter.dispose(cx);
                }
                // Another comparison may have the editor by now, with rows of its own.
                let is_ours = editor.update(cx, |editor, cx| {
                    let is_ours = editor.compared_by == Some(own);
                    if is_ours {
                        editor.is_compared = false;
                        editor.compared_by = None;
                        cx.notify();
                    }
                    is_ours
                });
                if is_ours.unwrap_or(true) {
                    modified.update(cx, |state, cx| state.set_spacer_provider(None, cx));
                }
            }
        })
        .detach();
        let original_text = state.read(cx).text().clone();
        let empty = Rc::new(Compared::default());
        let mut diff = Self {
            own,
            original: state,
            original_text,
            matches: Default::default(),
            originals: 0,
            layout: DiffLayout::default(),
            compared: empty.clone(),
            comparison: 0,
            asked: None,
            comparing: None,
            letters: [None, None],
            gutter: None,
            backgrounds: [None, None],
            chosen: None,
            level: [0.; 2],
            following: None,
            font: EditorFont::default(),
            removed_scroll: ScrollHandle::new(),
            editor,
        };
        diff.follow_looks(cx);
        diff.compare(Duration::ZERO, cx);
        diff
    }

    pub fn editor(&self) -> &Entity<CodeEditor> {
        &self.editor
    }

    /// The original is written as the text of the editor is, or the lines would not stand level.
    fn follow_looks(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let (font, tab) = (editor.font.clone(), editor.state.read(cx).indent_tab_size());
        if self.font != font {
            self.font = font;
            cx.notify();
        }
        if self.original.read(cx).indent_tab_size().tab_size != tab.tab_size {
            self.original
                .update(cx, |state, cx| state.set_tab_size(tab, cx));
            cx.notify();
        }
    }

    pub fn layout(&self) -> DiffLayout {
        self.layout
    }

    pub fn set_layout(&mut self, layout: DiffLayout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            self.make_room(cx);
            self.level_sides(cx);
            cx.notify();
        }
    }

    /// Another text to compare with, such as the one that was just saved.
    pub fn set_original(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = lf(text);
        if self.original_text == text.as_str() {
            return;
        }
        self.original.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_readonly(true, cx);
        });
        self.original_text = self.original.read(cx).text().clone();
        self.originals += 1;
        self.wipe(cx);
        self.compare(Duration::ZERO, cx);
    }

    /// The changes in the order of the text. They are those of the last comparison: see [`is_current`](Self::is_current).
    pub fn changes(&self) -> impl Iterator<Item = (ChangeId, &Change)> {
        let comparison = self.comparison;
        let changes = self.compared.changes.iter().enumerate();
        changes.map(move |(index, change)| (ChangeId { comparison, index }, change))
    }

    /// Whether the changes are those of the texts as they are now. Never again once another comparison was made for the editor.
    pub fn is_current(&self, cx: &App) -> bool {
        self.has_editor(cx) && self.compared.of.is_some() && self.compared.of == Some(self.now(cx))
    }

    fn now(&self, cx: &App) -> Of {
        let editor = self.editor.read(cx);
        (editor.key().clone(), editor.version(), self.originals)
    }

    /// Whether the editor is still this one's to mark, move and change: it is the last comparison that was made for it.
    fn has_editor(&self, cx: &App) -> bool {
        self.editor.read(cx).compared_by == Some(self.own)
    }

    fn compare(&mut self, pause: Duration, cx: &mut Context<Self>) {
        if !self.has_editor(cx) {
            return;
        }
        let of = self.now(cx);
        self.asked = Some(of.clone());
        let texts = [
            self.original_text.clone(),
            self.editor.read(cx).settled.clone(),
        ];
        self.comparing = Some(cx.spawn(async move |diff, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let found = cx.background_spawn(async move { compare(texts) }).await;
            _ = diff.update(cx, |diff, cx| {
                diff.comparing = None;
                // The next comparison is on its way.
                if of == diff.now(cx) {
                    let of = Some(of);
                    diff.show(Compared { of, ..found }, cx);
                }
            });
        }));
    }

    /// Another text has come: what was marked in the ones before means nothing now. The library moves decorations along even then. The empty rows stay
    /// until the next comparison, or what is seen would jump there and back.
    fn wipe(&mut self, cx: &mut App) {
        for letters in self.letters.iter().flatten() {
            letters.clear(cx);
        }
        for lines in self.backgrounds.iter().flatten() {
            lines.clear(cx);
        }
        if let Some(gutter) = &self.gutter {
            gutter.clear(cx);
        }
        self.compared = Rc::default();
        self.chosen = None;
    }

    fn show(&mut self, compared: Compared, cx: &mut Context<Self>) {
        if !self.has_editor(cx) {
            return;
        }
        self.compared = Rc::new(compared);
        self.comparison = COMPARISONS.fetch_add(1, Ordering::Relaxed) + 1;
        self.chosen = None;
        let states = self.states(cx);
        for (side, state) in states.iter().enumerate() {
            let style = gpui::HighlightStyle {
                background_color: Some(colour(side, cx).opacity(0.25)),
                ..Default::default()
            };
            let ranges = self.compared.letters[side].iter().cloned();
            let letters: Vec<_> = ranges
                .map(|range| TextDecoration::new(range, style))
                .collect();
            let compared = self.compared.clone();
            let lines = Rc::new(Side { compared, side });
            match &self.backgrounds[side] {
                Some(shown) => shown.set_provider(lines, cx),
                None => {
                    self.backgrounds[side] = Some(state.update(cx, |state, cx| {
                        state.create_line_decorations_collection(lines, cx)
                    }))
                }
            }
            match &self.letters[side] {
                Some(shown) => shown.set(letters, cx),
                None => {
                    self.letters[side] = Some(state.update(cx, |state, cx| {
                        state.create_decorations_collection(letters, cx)
                    }))
                }
            }
        }
        // A change that has only taken something away is to be seen too.
        let marks = self.compared.changes.iter().zip(&self.compared.bytes);
        let marks = marks.map(|(change, [_, new])| {
            let colour = match (change.original.is_empty(), change.modified.is_empty()) {
                (true, _) => cx.theme().success,
                (_, true) => cx.theme().danger,
                _ => cx.theme().warning,
            };
            GutterDecoration::new(new.clone()).with_color(colour)
        });
        let marks: Vec<_> = marks.collect();
        match &self.gutter {
            Some(gutter) => gutter.set(marks, cx),
            None => {
                self.gutter = Some(states[1].update(cx, |state, cx| {
                    state.create_gutter_decorations_collection(marks, cx)
                }))
            }
        }
        self.make_room(cx);
        self.level_sides(cx);
        cx.emit(DiffEvent::Compared);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn marks(&self) -> Marks {
        Marks(self.letters.clone(), self.gutter.clone())
    }

    pub(crate) fn states(&self, cx: &App) -> [Entity<EditorState>; 2] {
        [self.original.clone(), self.editor.read(cx).state.clone()]
    }

    fn make_room(&self, cx: &mut Context<Self>) {
        let is_ours = self.has_editor(cx);
        for (side, state) in self.states(cx).into_iter().enumerate() {
            // The editor has the rows of the comparison that came after this one.
            if side == 1 && !is_ours {
                continue;
            }
            let compared = self.compared.clone();
            let provider = Rc::new(Side { compared, side });
            let provider = (self.layout == DiffLayout::SideBySide).then_some(provider as _);
            state.update(cx, |state, cx| state.set_spacer_provider(provider, cx));
        }
    }

    /// The side that has moved takes the other one with it. `is_drawn`: both have been drawn since the last call.
    fn scroll_along(&mut self, is_drawn: bool, cx: &mut Context<Self>) {
        if self.layout != DiffLayout::SideBySide || !self.has_editor(cx) {
            return;
        }
        let states = self.states(cx);
        let now = (states.each_ref()).map(|state| state.read(cx).scroll_y_f64());
        let followed = self.following.take_if(|_| is_drawn);
        // One that could not follow all the way takes the other back.
        let short = followed.filter(|side| now[*side] != now[1 - side]);
        let has_moved = |side: &usize| {
            now[*side] != self.level[*side] && Some(*side) != self.following.or(followed)
        };
        let moved = [1, 0].into_iter().find(has_moved).or(short);
        self.level = now;
        if let Some(moved) = moved
            && now[1 - moved] != now[moved]
        {
            self.following = Some(1 - moved);
            states[1 - moved].update(cx, |state, cx| state.set_scroll_y_f64(now[moved], cx));
        }
    }

    /// The original goes to where the editor is.
    fn level_sides(&mut self, cx: &mut Context<Self>) {
        self.level[1] = f64::NAN;
        self.following = None;
        self.scroll_along(false, cx);
    }

    /// The change the user went to, or the one the caret is in.
    pub fn change_at_caret(&self, cx: &App) -> Option<ChangeId> {
        let editor = self.editor.read(cx);
        let state = editor.state.read(cx);
        let caret = state.cursor();
        if let Some((id, at)) = self.chosen
            && at == caret
        {
            return Some(id);
        }
        let line = state.text().offset_to_point(caret).row;
        let find = |fits: &dyn Fn(&Range<usize>) -> bool| {
            self.changes().find(|(_, change)| fits(&change.modified))
        };
        let found = find(&|lines| lines.contains(&line))
            .or_else(|| find(&|lines| lines.is_empty() && lines.start == line));
        found.map(|(id, _)| id)
    }

    /// Goes to the next change behind the caret, or the one before it, and around at the end.
    pub fn go_to_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.compared.changes.len();
        if count == 0 || !self.is_current(cx) || self.editor.read(cx).is_composing(cx) {
            return;
        }
        let caret = self.editor.read(cx).state.read(cx).cursor();
        let starts = self.compared.bytes.iter().map(|[_, new]| new.start);
        let next = match self.change_at_caret(cx) {
            Some(id) if forward => (id.index + 1) % count,
            Some(id) => (id.index + count - 1) % count,
            None => {
                let before = starts.filter(|start| *start <= caret).count();
                match forward {
                    true => before % count,
                    false => (before + count - 1) % count,
                }
            }
        };
        let at = self.compared.bytes[next][1].start;
        let id = ChangeId {
            comparison: self.comparison,
            index: next,
        };
        self.chosen = Some((id, at));
        self.editor
            .update(cx, |editor, cx| editor.put_caret(at, cx));
        cx.notify();
    }

    /// Puts the lines of the original in the place of one change, as one step of the history.
    pub fn restore_change(
        &mut self,
        id: ChangeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Version, EditError> {
        self.editor.update(cx, |editor, cx| editor.sync(cx));
        let Some((key, version, _)) = self.compared.of.clone() else {
            return Err(EditError::Stale);
        };
        if id.comparison != self.comparison || !self.is_current(cx) {
            return Err(EditError::Stale);
        }
        if self.compared.is_coarse {
            return Err(EditError::NotCompared);
        }
        let Some([old, new]) = self.compared.bytes.get(id.index).cloned() else {
            return Err(EditError::Stale);
        };
        let text = self.original_text.slice(old).to_string();
        self.editor.update(cx, |editor, cx| {
            let at = |byte| editor.settled.offset_to_offset_utf16(byte);
            let range = at(new.start)..at(new.end);
            editor.edit(&key, version, &[TextEdit { range, text }], window, cx)
        })
    }

    fn restore_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.change_at_caret(cx) else {
            return;
        };
        if let Err(error) = self.restore_change(id, window, cx) {
            cx.emit(DiffEvent::RestoreFailed(error));
        }
        self.editor.focus_handle(cx).focus(window, cx);
    }

    fn toggle_layout(&mut self, cx: &mut Context<Self>) {
        let layout = match self.layout {
            DiffLayout::Inline => DiffLayout::SideBySide,
            DiffLayout::SideBySide => DiffLayout::Inline,
        };
        self.set_layout(layout, cx);
    }

    /// By as much as is seen of the removed lines.
    fn scroll_removed(&mut self, is_down: bool, cx: &mut Context<Self>) {
        let scroll = &self.removed_scroll;
        let page = scroll.bounds().size.height;
        let mut offset = scroll.offset();
        offset.y += if is_down { -page } else { page };
        offset.y = offset.y.clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(offset);
        cx.notify();
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.change_at_caret(cx);
        let count = self.compared.changes.len();
        let wording = crate::wording::wording();
        let title = match self.compared.of {
            None => wording.comparing().to_string(),
            Some(_) => wording.changes(current.map(|id| id.index + 1), count),
        };
        let is_coarse = self.compared.is_coarse;
        let is_inline = self.layout == DiffLayout::Inline;
        let is_read_only = self.editor.read(cx).read_only;
        let button = |id: &'static str, label: String| Button::new(id).small().ghost().label(label);
        div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(title)
            .when(is_coarse, |bar| bar.child(wording.coarse()))
            .child(
                button(
                    "previous-change",
                    wording.previous(&label("previous-change", cx)),
                )
                .on_click(cx.listener(|diff, _, _, cx| diff.go_to_change(false, cx))),
            )
            .child(
                button("next-change", wording.next(&label("next-change", cx)))
                    .on_click(cx.listener(|diff, _, _, cx| diff.go_to_change(true, cx))),
            )
            .when(current.is_some() && !is_coarse && !is_read_only, |bar| {
                bar.child(
                    button(
                        "restore-change",
                        wording.restore(&label("restore-change", cx)),
                    )
                    .on_click(cx.listener(|diff, _, window, cx| diff.restore_at_caret(window, cx))),
                )
            })
            .child(
                button("inline", wording.inline(&label("toggle-diff-layout", cx)))
                    .selected(is_inline)
                    .on_click(cx.listener(|diff, _, _, cx| diff.toggle_layout(cx))),
            )
    }

    /// What the change at the caret has taken away, for the layout that does not show the original.
    pub(crate) fn removed(&self, cx: &App) -> Option<String> {
        let id = self.change_at_caret(cx)?;
        let [old, _] = self.compared.bytes.get(id.index)?;
        let text = self.original_text.slice(old.clone()).to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// What was drawn into the texts, to see what is left of it.
#[cfg(test)]
pub(crate) struct Marks(
    [Option<TextDecorationCollection>; 2],
    Option<GutterDecorationCollection>,
);

#[cfg(test)]
impl Marks {
    pub(crate) fn ranges(&self, cx: &App) -> [Vec<Range<usize>>; 3] {
        let letters = |side: usize| (self.0[side].as_ref()).map(|all| all.get_ranges(cx));
        let gutter = self.1.as_ref().map(|all| all.get_ranges(cx));
        [letters(0), letters(1), gutter].map(Option::unwrap_or_default)
    }
}

impl Render for DiffEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_level = self.layout == DiffLayout::SideBySide;
        let original = is_level.then(|| {
            let editor = (self.font.on(crate::looks::bare(&self.original, true)))
                .aria_label(crate::wording::wording().original());
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .border_r_1()
                .border_color(cx.theme().border)
                .child(editor)
                .child(crate::view::text_pointer(&self.original))
        });
        let removed = (!is_level).then(|| self.removed(cx)).flatten();
        let removed = removed.map(|text| {
            // A long one is not all worth the room and the time.
            const MOST: usize = 200;
            let tab = " ".repeat(self.original.read(cx).indent_tab_size().tab_size);
            let count = text.lines().count();
            let lines = text.lines().take(MOST).map(|line| {
                let line = line.replace('\t', &tab);
                div().whitespace_nowrap().child(match line.is_empty() {
                    true => " ".to_string(),
                    false => line,
                })
            });
            let lines: Vec<_> = lines.collect();
            let list = div()
                .id("removed")
                .role(Role::Group)
                .aria_label(crate::wording::wording().removed(&text))
                .track_scroll(&self.removed_scroll)
                .max_h(px(200.))
                .overflow_y_scroll()
                .p_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .bg(colour(0, cx).opacity(0.12))
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(cx.theme().mono_font_size);
            (self.font.on(list))
                .children(lines)
                .when(count > MOST, |list| {
                    list.child(crate::wording::wording().more_lines(count - MOST))
                })
        });
        // Painted after both sides.
        let drawn = {
            let diff = cx.weak_entity();
            let paint = move |_, _, _: &mut Window, cx: &mut App| {
                cx.defer(move |cx| _ = diff.update(cx, |diff, cx| diff.scroll_along(true, cx)));
            };
            canvas(|_, _, _| (), paint).absolute()
        };
        div()
            .key_context(CONTEXT)
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|diff, _: &ToggleLayout, _, cx| diff.toggle_layout(cx)))
            .on_action(
                cx.listener(|diff, _: &ScrollRemovedDown, _, cx| diff.scroll_removed(true, cx)),
            )
            .on_action(
                cx.listener(|diff, _: &ScrollRemovedUp, _, cx| diff.scroll_removed(false, cx)),
            )
            .on_action(cx.listener(|diff, _: &NextChange, _, cx| diff.go_to_change(true, cx)))
            .on_action(cx.listener(|diff, _: &PreviousChange, _, cx| diff.go_to_change(false, cx)))
            .on_action(
                cx.listener(|diff, _: &RestoreChange, window, cx| {
                    diff.restore_at_caret(window, cx)
                }),
            )
            .child(self.render_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .children(original)
                    .child(div().flex_1().min_w_0().h_full().child(self.editor.clone())),
            )
            .child(drawn)
            .children(removed)
    }
}
