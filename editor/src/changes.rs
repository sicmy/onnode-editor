//! Changes in several documents: looked at together, and done in all of them or in none. What is to change, the host says.

use crate::{
    diff::{self, DiffEditor, NextChange, PreviousChange},
    document::*,
    fixes::{fitting, joined},
    looks::{self, EditorFont},
    marks::{Pieces, pieces},
    references::{Close, Down, Take, Up},
    view::CodeEditor,
};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, ScrollStrategy,
    Styled as _, UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px,
    uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{Escape, Rope},
};
use std::ops::Range;

pub(crate) const CONTEXT: &str = "OnnodeChanges";
const ROW: f32 = 24.;
const ROWS: usize = 6;

/// What is to change in one document, and in which version of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentChanges {
    pub key: DocumentKey,
    pub version: Version,
    pub edits: Vec<TextEdit>,
}

/// One change for the user, however many documents it takes. A document is in it once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSet {
    pub documents: Vec<DocumentChanges>,
}

/// The documents that stand against a set, and why.
pub type ChangeProblems = Vec<(DocumentKey, EditError)>;

impl ChangeSet {
    /// What the set has for the document. That must be there once, and for this version.
    pub(crate) fn own(
        &self,
        key: &DocumentKey,
        version: Version,
    ) -> Result<&DocumentChanges, EditError> {
        let mut own = (self.documents.iter()).filter(|document| document.key.id == key.id);
        match (own.next(), own.next()) {
            (Some(_), Some(_)) => Err(EditError::Duplicate),
            (Some(own), None) if own.key == *key && own.version == version => Ok(own),
            _ => Err(EditError::Stale),
        }
    }

    /// One result for every document, or all that stands against the set.
    fn each<T>(
        &self,
        mut of: impl FnMut(&DocumentChanges) -> Result<T, EditError>,
    ) -> Result<Vec<T>, ChangeProblems> {
        let mut found = Vec::new();
        let mut problems = Vec::new();
        for document in &self.documents {
            let is_same = |other: &&DocumentChanges| other.key.id == document.key.id;
            let result = match self.documents.iter().filter(is_same).count() {
                1 => of(document),
                _ => Err(EditError::Duplicate),
            };
            match result {
                Ok(one) => found.push(one),
                Err(error) => problems.push((document.key.clone(), error)),
            }
        }
        problems.is_empty().then_some(found).ok_or(problems)
    }
}

/// Changes all documents of the set in one go, each as one step of its own history, or none of them. `editors` are those the host has open; they
/// are not to be in use by the caller. Whoever hears of the first change finds the others done.
pub fn apply_changes(
    set: &ChangeSet,
    editors: &[Entity<CodeEditor>],
    window: &mut Window,
    cx: &mut App,
) -> Result<Vec<(DocumentKey, Version)>, ChangeProblems> {
    let ready = set.each(|document| {
        let mut open = editors
            .iter()
            .filter(|editor| editor.read(cx).key().id == document.key.id);
        let editor = open.next().ok_or(EditError::NotOpen)?.clone();
        if open.next().is_some() {
            return Err(EditError::Duplicate);
        }
        let changes = editor.update(cx, |editor, cx| {
            editor.check(&document.key, document.version, cx)?;
            let changes = joined(fitting(&editor.settled, &document.edits)?);
            Ok(pieces(&editor.settled, changes))
        })?;
        Ok((editor, changes))
    })?;
    // Nothing can fail any more.
    let done = ready.into_iter().map(|(editor, changes)| {
        editor.update(cx, |editor, cx| {
            editor.change(&changes, window, cx);
            (editor.key().clone(), editor.version())
        })
    });
    Ok(done.collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewEvent {
    /// The user wants [`ChangePreview::changes`]. Nothing has changed yet.
    Apply,
    Cancel,
}

/// The documents of a set, and what would change in the chosen one. It shows copies: the documents themselves are not touched.
pub struct ChangePreview {
    set: ChangeSet,
    /// In the order of the set, like the changes.
    sources: Vec<Snapshot>,
    changes: Vec<Pieces>,
    chosen: usize,
    /// Of the chosen document alone. The others are compared when they are looked at.
    diff: Entity<DiffEditor>,
    font: EditorFont,
    problems: ChangeProblems,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<PreviewEvent> for ChangePreview {}

impl Focusable for ChangePreview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What the text would be.
fn changed(text: &Rope, changes: &Pieces) -> String {
    let mut made = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new) in changes {
        made.push_str(&text.slice(at..range.start).to_string());
        made.push_str(new);
        at = range.end;
    }
    made.push_str(&text.slice(at..).to_string());
    made
}

fn compare(
    source: &Snapshot,
    changes: &Pieces,
    font: &EditorFont,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DiffEditor> {
    let parts = source.current();
    let document = Document {
        key: source.key.clone(),
        text: changed(&parts.text, changes),
        language: parts.language,
        read_only: true,
    };
    // It has no host of a language: nobody is to take it for the document.
    let editor = cx.new(|cx| {
        let mut editor = CodeEditor::new(document, window, cx);
        editor.set_font(font.clone(), cx);
        editor
    });
    cx.new(|cx| DiffEditor::new(&source.text, editor, window, cx))
}

impl ChangePreview {
    /// `sources` has the text of every document of the set, in the version the set is for. Without any document in the set there is nothing to look
    /// at, and the error is empty.
    pub fn new(
        set: ChangeSet,
        sources: &[Snapshot],
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>, ChangeProblems> {
        let found = set.each(|document| {
            let source = sources
                .iter()
                .find(|source| source.key.id == document.key.id);
            let source = source.ok_or(EditError::NotOpen)?;
            if (&source.key, source.version) != (&document.key, document.version) {
                return Err(EditError::Stale);
            }
            let changes = joined(fitting(&source.current().text, &document.edits)?);
            Ok((source.clone(), changes))
        })?;
        let (sources, changes): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let (Some(source), Some(first)) = (sources.first(), changes.first()) else {
            return Err(Vec::new());
        };
        let font = EditorFont::default();
        let diff = compare(source, first, &font, window, cx);
        Ok(cx.new(|cx| Self {
            set,
            sources,
            changes,
            chosen: 0,
            diff,
            font,
            problems: Vec::new(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::default(),
        }))
    }

    /// What is shown, and nothing else.
    pub fn changes(&self) -> &ChangeSet {
        &self.set
    }

    /// The chosen document beside what would become of it.
    pub fn diff(&self) -> &Entity<DiffEditor> {
        &self.diff
    }

    pub fn chosen(&self) -> usize {
        self.chosen
    }

    pub fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.chosen || index >= self.sources.len() {
            return;
        }
        self.chosen = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        let (source, changes) = (&self.sources[index], &self.changes[index]);
        self.diff = compare(source, changes, &self.font, window, cx);
        cx.notify();
    }

    fn step(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.sources.len() as isize;
        let next = (self.chosen as isize + step).rem_euclid(count);
        self.choose(next as usize, window, cx);
    }

    pub fn set_font(&mut self, font: EditorFont, cx: &mut Context<Self>) {
        let editor = self.diff.read(cx).editor().clone();
        editor.update(cx, |editor, cx| editor.set_font(font.clone(), cx));
        self.font = font;
    }

    /// Why the set was not applied. A letter that is composed will be finished; of anything else the set is no longer right.
    pub fn show_problems(&mut self, problems: ChangeProblems, cx: &mut Context<Self>) {
        self.problems = problems;
        cx.notify();
    }

    pub fn can_apply(&self) -> bool {
        let mut problems = self.problems.iter();
        problems.all(|(_, error)| *error == EditError::Composing)
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.can_apply() {
            cx.emit(PreviewEvent::Apply);
        }
    }

    fn problem(&self, index: usize) -> Option<&'static str> {
        let key = &self.sources[index].key;
        let mut problems = self.problems.iter();
        let found = problems.find(|(document, _)| document.id == key.id);
        found.map(|(_, error)| crate::wording::wording().problem(*error))
    }

    fn title(&self, index: usize) -> String {
        let count = self.changes[index].len();
        let title = crate::wording::wording().places_in(&self.sources[index].key.id, count);
        match self.problem(index) {
            Some(problem) => format!("{title} · {problem}"),
            None => title,
        }
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.sources.len();
        let places: usize = self.changes.iter().map(Vec::len).sum();
        let title = crate::wording::wording().preview(count, places);
        let preview = cx.entity();
        let rows = uniform_list("changes", count, move |shown: Range<usize>, _, cx| {
            let own = preview.read(cx);
            let rows = shown.map(|row| {
                let (title, is_chosen) = (own.title(row), row == own.chosen);
                let preview = preview.clone();
                looks::row(div().id(row), title.clone(), is_chosen)
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .when(own.problem(row).is_some(), |line| {
                        line.text_color(cx.theme().danger)
                    })
                    .when(is_chosen, |line| line.bg(cx.theme().accent))
                    .child(div().min_w_0().truncate().child(title))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        preview.update(cx, |preview, cx| preview.choose(row, window, cx));
                    })
            });
            rows.collect()
        });
        let problems = (0..count).filter(|index| self.problem(*index).is_some());
        let problems: Vec<_> = problems.map(|index| self.title(index)).collect();
        looks::list(div().id("changes-list"), title.clone())
            // The keys of the comparison are for the chosen document.
            .key_context(format!("{CONTEXT} {}", diff::CONTEXT).as_str())
            .track_focus(&self.focus)
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .on_action(cx.listener(|preview, _: &Down, window, cx| preview.step(1, window, cx)))
            .on_action(cx.listener(|preview, _: &Up, window, cx| preview.step(-1, window, cx)))
            .on_action(cx.listener(|preview, _: &Take, window, cx| {
                // The buttons are in here too, and one of them cancels.
                match preview.focus.is_focused(window) {
                    true => preview.apply(cx),
                    false => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(PreviewEvent::Cancel)))
            .on_action(cx.listener(|preview, _: &NextChange, _, cx| {
                preview
                    .diff
                    .update(cx, |diff, cx| diff.go_to_change(true, cx))
            }))
            .on_action(cx.listener(|preview, _: &PreviousChange, _, cx| {
                preview
                    .diff
                    .update(cx, |diff, cx| diff.go_to_change(false, cx))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .child(title)
                    .child(
                        Button::new("apply-changes")
                            .small()
                            .primary()
                            .disabled(!self.can_apply())
                            .label(crate::wording::wording().apply_all())
                            .on_click(cx.listener(|preview, _, _, cx| preview.apply(cx))),
                    )
                    .child(
                        Button::new("cancel-changes")
                            .small()
                            .ghost()
                            .label(crate::wording::wording().cancel())
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel))),
                    ),
            )
            .child(
                rows.track_scroll(&self.scroll)
                    .w_full()
                    .h(px(ROW * count.min(ROWS) as f32)),
            )
            .child(looks::said("change-problems", problems.join(". ")))
    }
}

impl Render for ChangePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            // From the texts too, when they have nothing to close themselves.
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(PreviewEvent::Cancel)))
            .child(self.render_list(cx))
            .child(div().flex_1().min_h_0().child(self.diff.clone()))
    }
}
