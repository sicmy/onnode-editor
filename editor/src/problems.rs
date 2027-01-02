//! The findings of the host's analysis, underlined in the text.

use crate::{asked::lines, document::*, view::CodeEditor};
use gpui::{App, AppContext as _, Context, Entity, Hsla, Task};
use gpui_component::{
    ActiveTheme as _,
    input::{
        EditorState, OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane,
        RopeExt as _,
    },
};
use lsp_types as lsp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Diagnostic {
    pub range: Utf16Range,
    pub severity: Severity,
    pub message: String,
    /// The script or the style in an HTML text it was found in, as the snapshot names it. The range must lie within it, and without a part outside
    /// of all of them.
    pub part: Option<LanguagePart>,
    /// Nobody uses it: it is faded. As a [`Severity::Hint`] it gets no line below.
    pub is_unnecessary: bool,
    /// Not to be used any more: it is struck out. As a [`Severity::Hint`] it gets no line below.
    pub is_deprecated: bool,
}

impl Diagnostic {
    pub fn new(range: Utf16Range, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            range,
            severity,
            message: message.into(),
            part: None,
            is_unnecessary: false,
            is_deprecated: false,
        }
    }

    pub fn part(mut self, part: LanguagePart) -> Self {
        self.part = Some(part);
        self
    }

    pub fn unnecessary(mut self) -> Self {
        self.is_unnecessary = true;
        self
    }

    pub fn deprecated(mut self) -> Self {
        self.is_deprecated = true;
        self
    }
}

#[derive(Default)]
pub(crate) struct Problems {
    /// The number of the last analysis that was taken.
    last: Option<u64>,
    found: Vec<lsp::Diagnostic>,
    /// An analysis that waits for the parts of the text, and its number.
    waiting: Option<(u64, Task<()>)>,
    /// Where they are in all of the text, beside the scrollbar.
    pub(crate) marks: Option<OverviewRulerDecorationCollection>,
}

impl CodeEditor {
    /// What the analysis `id` has found in `version`, in all of its parts. A later analysis has a greater number. They go away with the next edit.
    /// With one wrong place none is taken, and those from before stay. In a page whose scripts nobody has looked for yet that is found out later, and
    /// then `Ok` only says that they are of this text.
    pub fn set_diagnostics(
        &mut self,
        key: &DocumentKey,
        version: Version,
        id: u64,
        found: &[Diagnostic],
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        self.sync(cx);
        let waiting = self.problems.waiting.as_ref().map(|(waiting, _)| *waiting);
        if *key != self.key
            || version != self.version
            || self.problems.last.max(waiting) >= Some(id)
        {
            return Err(EditError::Stale);
        }
        if !found.is_empty() && !self.parts.is_ready() {
            // Nobody who types waits for that.
            let (parts, key, found) = (self.parts.clone(), key.clone(), found.to_vec());
            let task = cx.spawn(async move |editor, cx| {
                cx.background_spawn(async move { _ = parts.all() }).await;
                _ = editor.update(cx, |editor, cx| {
                    editor.sync(cx);
                    // An edit or a later analysis has taken its place.
                    let waiting = editor
                        .problems
                        .waiting
                        .take_if(|(waiting, _)| *waiting == id);
                    if waiting.is_some() {
                        _ = editor.set_diagnostics(&key, version, id, &found, cx);
                    }
                });
            });
            self.problems.waiting = Some((id, task));
            return Ok(());
        }
        let mut new = Vec::with_capacity(found.len());
        for Diagnostic {
            range,
            severity,
            message,
            part,
            is_unnecessary,
            is_deprecated,
        } in found
        {
            let is_known = part
                .as_ref()
                .is_none_or(|part| self.parts.all().contains(part));
            let about = part.as_ref().map_or(range, |part| &part.range);
            let is_apart = part.is_some() || self.parts.around(range).is_none();
            if !is_known || !is_apart || !self.parts.allows(Some(about), range) {
                return Err(EditError::OutsidePart);
            }
            let severity = match severity {
                Severity::Error => lsp::DiagnosticSeverity::ERROR,
                Severity::Warning => lsp::DiagnosticSeverity::WARNING,
                Severity::Information => lsp::DiagnosticSeverity::INFORMATION,
                Severity::Hint => lsp::DiagnosticSeverity::HINT,
            };
            let tags = [
                is_unnecessary.then_some(lsp::DiagnosticTag::UNNECESSARY),
                is_deprecated.then_some(lsp::DiagnosticTag::DEPRECATED),
            ];
            let tags = tags.into_iter().flatten();
            new.push(lsp::Diagnostic {
                range: lines(&self.settled, range).ok_or(EditError::OutOfBounds)?,
                severity: Some(severity),
                message: message.clone(),
                tags: Some(tags.collect()).filter(|tags: &Vec<_>| !tags.is_empty()),
                ..Default::default()
            });
        }
        self.problems.last = Some(id);
        self.problems.found = new;
        self.problems.waiting = None;
        self.show_problems(true, cx);
        Ok(())
    }

    /// The findings were about a text that is gone, and with `reopened` the analyses are counted anew.
    pub(crate) fn drop_problems(&mut self, reopened: bool, cx: &mut Context<Self>) {
        self.problems.found.clear();
        self.problems.waiting = None;
        if reopened {
            self.problems.last = None;
        }
        self.show_problems(true, cx);
        self.mark_problems(cx);
    }

    /// The library forgets them with every letter that is composed, also when the letter is cancelled and the text is as before.
    pub(crate) fn show_problems(&mut self, new: bool, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            // The library has forgotten them only where the letter is.
            if let Some(copy) = self.copy.as_ref().filter(|_| new) {
                self.draw_problems(&copy.state, cx);
            }
            if new {
                self.mark_problems(cx);
            }
            return;
        }
        let found = &self.problems.found;
        let told = self.state.read(cx).diagnostic_popover();
        let gone = told.is_some_and(|told| {
            let told = &told.diagnostic;
            !found.iter().any(|entry| {
                lsp::Range::new(told.range.start, told.range.end) == entry.range
                    && *entry.message == *told.message
                    && entry
                        .severity
                        .is_some_and(|one| told.severity == one.into())
            })
        });
        if gone {
            self.state
                .update(cx, |state, cx| state.clear_diagnostic_popover(cx));
        }
        let shown = self
            .state
            .read(cx)
            .diagnostics()
            .map_or(0, |shown| shown.len());
        if !new && shown == found.len() || new && shown == 0 && found.is_empty() {
            return;
        }
        self.draw_problems(&self.state, cx);
        if let Some(copy) = &self.copy {
            self.draw_problems(&copy.state, cx);
        }
        self.mark_problems(cx);
    }

    /// Those to be mended, beside the scrollbars of both panes.
    pub(crate) fn mark_problems(&mut self, cx: &mut App) {
        let theme = cx.theme();
        let found = self.problems.found.iter();
        let found = found.filter(|problem| problem.severity != Some(lsp::DiagnosticSeverity::HINT));
        let marks = found.map(|problem| {
            let colour = match problem.severity {
                Some(lsp::DiagnosticSeverity::ERROR) => theme.danger,
                Some(lsp::DiagnosticSeverity::WARNING) => theme.warning,
                _ => theme.info,
            };
            (problem.range, colour)
        });
        let mut marks: Vec<_> = marks.collect();
        // Of two in one place the worse one is seen, for it is drawn last.
        let rank = |(_, colour): &(lsp::Range, Hsla)| match *colour {
            colour if colour == theme.danger => 2,
            colour if colour == theme.warning => 1,
            _ => 0,
        };
        marks.sort_by_key(rank);
        let put = |shown: &mut Option<OverviewRulerDecorationCollection>,
                   state: &Entity<EditorState>,
                   cx: &mut App| {
            // Each pane by its own text: one of them may have a letter that is not finished.
            let text = state.read(cx).text();
            let marks = marks.iter().map(|(range, colour)| {
                let range =
                    text.position_to_offset(&range.start)..text.position_to_offset(&range.end);
                let mark = OverviewRulerDecoration::new(range);
                mark.with_lane(OverviewRulerLane::Right).with_color(*colour)
            });
            let marks: Vec<_> = marks.collect();
            match shown {
                // Every letter that is typed comes here.
                Some(shown) if marks.is_empty() && shown.get_ranges(cx).is_empty() => {}
                Some(shown) => shown.set(marks.clone(), cx),
                None if marks.is_empty() => {}
                None => {
                    *shown = Some(state.update(cx, |state, cx| {
                        state.create_overview_ruler_decorations_collection(marks.clone(), cx)
                    }))
                }
            }
        };
        // Their places are those of the text without that letter. It is done when the letter is.
        if marks.is_empty() || !self.state.read(cx).is_composing() {
            put(&mut self.problems.marks, &self.state, cx);
        }
        if let Some(copy) = &mut self.copy {
            put(&mut copy.marks, &copy.state, cx);
        }
    }

    pub(crate) fn draw_problems(&self, state: &Entity<EditorState>, cx: &mut App) {
        state.update(cx, |state, cx| {
            let text = state.text().clone();
            if let Some(shown) = state.diagnostics_mut() {
                shown.reset(&text);
                shown.extend(self.problems.found.iter().cloned());
                cx.notify();
            }
        });
    }

    /// The caret goes to the next finding, and its message is shown.
    pub(crate) fn next_problem(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        let state = self.state.read(cx);
        let Some(found) = state.diagnostics() else {
            return;
        };
        let at = state.cursor();
        // Where the text is only faded or struck out there is nothing to be mended.
        let hint = lsp::DiagnosticSeverity::HINT;
        let found = found
            .iter()
            .filter(|entry| entry.tags.is_none() || entry.severity != hint.into());
        let found: Vec<_> = found.collect();
        let starts: Vec<_> = found.iter().map(|entry| entry.range.start).collect();
        let starts = starts.into_iter();
        let next = match forward {
            true => starts
                .clone()
                .filter(|start| *start > at)
                .min()
                .or(starts.min()),
            false => starts
                .clone()
                .filter(|start| *start < at)
                .max()
                .or(starts.max()),
        };
        let Some(entry) = found
            .iter()
            .find(|entry| Some(entry.range.start) == next)
            .map(|entry| (*entry).clone())
        else {
            return;
        };
        let start = entry.range.start;
        self.state.update(cx, |state, cx| {
            crate::folds::reveal(state, &(start..start), cx);
            state.set_selected_range(start..start, cx);
            state.present_diagnostic(entry, cx);
        });
        self.sync(cx);
    }
}
