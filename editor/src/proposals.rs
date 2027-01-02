//! What the host proposes to go on with, shown faintly behind the caret and no part of the text. The library has such a thing too, but takes it
//! as a whole or not at all, and tells nobody what is left of it. Only its sense of time is of use: it says when the typing pauses, and says
//! nothing in the fields of a snippet, where Tab goes to the next one.

use crate::{
    document::{LanguagePart, lf},
    language::PATIENCE,
    structure::is_name,
    view::CodeEditor,
};
use gpui::{
    App, AppContext as _, Bounds, Context, EntityInputHandler as _, Focusable as _, FutureExt as _,
    Hsla, IntoElement, Pixels, Result, SharedString, Styled as _, Task, TextAlign, TextRun,
    WeakEntity, Window, actions, canvas, point,
};
use gpui_component::ActiveTheme as _;
use gpui_component::input::{
    CompletionProvider, Escape, IndentInline, MoveToNextWord, Rope, RopeExt as _,
};
use lsp_types as lsp;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation as _;

actions!(onnode_editor, [Propose]);

#[derive(Default)]
pub(crate) struct Proposals {
    is_off: bool,
    shown: Option<Rest>,
    waiting: Option<Task<()>>,
    /// The typing has paused while the candidates were awaited. If there are none, it is time to ask.
    is_due: bool,
    /// Escape was pressed: nothing is asked by itself until more is typed.
    is_unwanted: bool,
    /// A snippet was put in, and the library has not said since that it is over. Its fields want Tab.
    is_snippet: bool,
    /// The change that is being made is one that can leave a rest.
    is_followed: bool,
}

/// What is not taken yet.
pub(crate) struct Rest {
    text: String,
    /// The caret, in bytes.
    at: usize,
    /// The script or the style it is for, as it must be in the text as it is now.
    part: Option<LanguagePart>,
    /// Whether that is known. Until then nobody sees it.
    is_sound: bool,
    checking: Option<Task<()>>,
    /// What was last read out. It is not said anew with every letter.
    said: SharedString,
}

struct Pausing(WeakEntity<CodeEditor>);

impl CompletionProvider for Pausing {
    fn completions(
        &self,
        _: &Rope,
        _: usize,
        _: lsp::CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<lsp::CompletionResponse>> {
        Task::ready(Ok(lsp::CompletionResponse::Array(Vec::new())))
    }

    fn inline_completion(
        &self,
        _: &Rope,
        _: usize,
        _: lsp::InlineCompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<lsp::InlineCompletionResponse>> {
        // The library still holds its state here.
        let editor = self.0.clone();
        cx.defer(move |cx| {
            _ = editor.update(cx, |editor, cx| editor.paused(cx));
        });
        Task::ready(Ok(lsp::InlineCompletionResponse::Array(Vec::new())))
    }

    fn is_completion_trigger(&self, _: usize, _: &str, _: &mut App) -> bool {
        false
    }
}

/// How much Ctrl+Right takes: the blanks and the word or the sign behind them. No letter is cut.
fn step(text: &str) -> usize {
    let blanks = text.len() - text.trim_start().len();
    let starts_name = |piece: &str| piece.chars().next().is_some_and(is_name);
    let mut pieces = text[blanks..].graphemes(true).peekable();
    let is_word = pieces.peek().is_some_and(|piece| starts_name(piece));
    let taken: usize = match is_word {
        true => pieces
            .take_while(|piece| starts_name(piece))
            .map(str::len)
            .sum(),
        false => pieces.next().map_or(0, str::len),
    };
    blanks + taken
}

impl CodeEditor {
    /// Lets the library say when the typing pauses, or not.
    pub(crate) fn watch_pauses(&mut self, cx: &mut Context<Self>) {
        let is_wanted = !self.proposals.is_off && self.questions.host.is_some();
        let pausing = is_wanted.then(|| Rc::new(Pausing(cx.weak_entity())) as _);
        self.state
            .update(cx, |state, _| state.lsp_mut().completion_provider = pausing);
    }

    /// Whether the host is asked for proposals. It is at first.
    pub fn set_proposals(&mut self, asks: bool, cx: &mut Context<Self>) {
        self.proposals.is_off = !asks;
        self.drop_proposal(cx);
        self.watch_pauses(cx);
    }

    pub fn asks_proposals(&self) -> bool {
        !self.proposals.is_off
    }

    /// What is proposed at the caret and not taken yet. It is no part of the text.
    pub fn proposal(&self) -> Option<&str> {
        let rest = self.proposals.shown.as_ref();
        rest.filter(|rest| rest.is_sound)
            .map(|rest| rest.text.as_str())
    }

    pub(crate) fn has_proposal(&self) -> bool {
        self.proposals.shown.is_some()
    }

    /// The only caret, when there is nothing behind it in its line that would be painted over.
    fn place_for_proposal(&self, cx: &App) -> Option<usize> {
        let state = self.state.read(cx);
        let at = state.selected_range();
        if self.read_only || !at.is_empty() || state.selections().len() > 1 {
            return None;
        }
        let text = state.text();
        let end = text.line_end_offset(text.offset_to_point(at.start).row);
        let mut behind = text.slice(at.start..end).chars();
        behind.all(char::is_whitespace).then_some(at.start)
    }

    fn paused(&mut self, cx: &mut Context<Self>) {
        self.proposals.is_snippet = false;
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        if self.proposals.is_unwanted
            || self.proposals.is_off
            || self.has_proposal()
            || !self.completions().is_empty()
        {
            return;
        }
        match self.awaits_completions() {
            true => self.proposals.is_due = true,
            false => self.ask_proposal(cx),
        }
    }

    /// The host has no candidates for the caret.
    pub(crate) fn no_candidates(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.proposals.is_due) {
            self.ask_proposal(cx);
        }
    }

    /// Asks the host how to go on at the caret, without waiting for a pause.
    pub fn ask_proposal(&mut self, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.drop_questions(cx);
        if self.proposals.is_off || self.proposals.is_snippet {
            return;
        }
        let Some(at) = self.place_for_proposal(cx) else {
            return;
        };
        let units = self.settled.offset_to_offset_utf16(at);
        let answer = self.ask(units, Some(units..units), cx, |host, request, cx| {
            host.proposal(request, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        self.proposals.waiting = Some(cx.spawn(async move |editor, cx| {
            // A host that fails has none.
            let found = answer.await.ok().and_then(Result::ok).flatten();
            _ = editor.update(cx, |editor, cx| {
                // A change that nobody has told of yet drops the question here.
                editor.sync(cx);
                let is_awaited = editor.proposals.waiting.take().is_some();
                let Some(found) = found.filter(|_| is_awaited && !editor.is_composing(cx)) else {
                    return;
                };
                let text = lf(&found.text);
                // Several lines cannot be shown, and what is not shown is not taken either.
                if text.is_empty() || text.contains(|letter: char| letter.is_control()) {
                    return;
                }
                let part = editor.parts.around(&(units..units)).cloned();
                let said = said(&text);
                editor.proposals.shown = Some(Rest {
                    text,
                    at,
                    part,
                    is_sound: true,
                    checking: None,
                    said,
                });
                cx.notify();
            });
        }));
    }

    pub(crate) fn drop_proposal(&mut self, cx: &mut Context<Self>) {
        self.proposals.waiting = None;
        self.proposals.is_due = false;
        if self.proposals.shown.take().is_some() {
            cx.notify();
        }
    }

    /// To be called when a snippet is put in.
    pub(crate) fn snippet_begins(&mut self) {
        self.proposals.is_snippet = true;
    }

    /// Settles a letter that was typed. Anything else that puts the same in, as pasting, leaves no rest.
    pub(crate) fn sync_typed(&mut self, cx: &mut Context<Self>) {
        self.proposals.is_unwanted = false;
        self.sync_followed(cx);
    }

    fn sync_followed(&mut self, cx: &mut Context<Self>) {
        self.proposals.is_followed = true;
        self.sync(cx);
        self.proposals.is_followed = false;
    }

    /// What is left after a change of the text that has put the beginning of the proposal at the caret, by typing or by taking it, and nothing
    /// else. To be called before the change is settled.
    pub(crate) fn follow_proposal(&mut self, cx: &App) -> Option<Rest> {
        let rest = self.proposals.shown.take();
        let mut rest = rest.filter(|_| self.proposals.is_followed)?;
        let state = self.state.read(cx);
        let (now, before) = (state.text(), &self.settled);
        let more = now.len().checked_sub(before.len())?;
        let (at, end) = (rest.at, rest.at + more);
        let piece = rest.text.get(..more).filter(|piece| !piece.is_empty())?;
        let is_taken = state.selections() == [(end..end, false)]
            && now.is_char_boundary(at)
            && now.is_char_boundary(end)
            && now.slice(at..end) == piece
            && now.slice(..at) == before.slice(..at)
            && now.slice(end..) == before.slice(at..);
        if !is_taken {
            return None;
        }
        if let Some(part) = &mut rest.part {
            part.range.end += piece.encode_utf16().count();
        }
        rest.text.drain(..more);
        rest.at = end;
        rest.is_sound = false;
        (!rest.text.is_empty()).then_some(rest)
    }

    /// To be called when the change is settled.
    pub(crate) fn keep_proposal(&mut self, rest: Option<Rest>, cx: &mut Context<Self>) {
        self.proposals.shown = rest;
        let parts = self.parts.clone();
        if !self.has_proposal() || parts.is_ready() {
            return self.check_proposal(cx);
        }
        // What was put in can have ended the script.
        let checking = cx.spawn(async move |editor, cx| {
            cx.background_spawn(async move { _ = parts.all() }).await;
            _ = editor.update(cx, |editor, cx| {
                editor.sync(cx);
                if editor.parts.is_ready() {
                    editor.check_proposal(cx);
                }
            });
        });
        if let Some(rest) = &mut self.proposals.shown {
            rest.checking = Some(checking);
        }
    }

    fn check_proposal(&mut self, cx: &mut Context<Self>) {
        let Some(rest) = &mut self.proposals.shown else {
            return;
        };
        let at = self.settled.offset_to_offset_utf16(rest.at);
        rest.is_sound = self.parts.around(&(at..at)) == rest.part.as_ref();
        if !rest.is_sound {
            self.proposals.shown = None;
        }
        cx.notify();
    }

    /// Puts all of the proposal in, or the next word of it, as one step of the history.
    pub fn take_proposal(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        let Some(rest) = self.proposals.shown.as_ref().filter(|rest| rest.is_sound) else {
            return;
        };
        let count = if all {
            rest.text.len()
        } else {
            step(&rest.text)
        };
        let (at, piece) = (rest.at, rest.text[..count].to_string());
        self.proposals.is_followed = true;
        self.change(&vec![(at..at, piece)], window, cx);
        self.sync_followed(cx);
        self.state.update(cx, |state, cx| {
            let caret = state.selected_range();
            crate::folds::reveal(state, &caret, cx);
        });
        if let Some(rest) = &mut self.proposals.shown {
            rest.said = said(&rest.text);
        }
    }

    /// Whether the keys are for the proposal.
    fn is_proposing(&self, window: &Window, cx: &App) -> bool {
        self.proposal().is_some()
            && !self.is_composing(cx)
            && self.focus_handle(cx).is_focused(window)
    }

    pub(crate) fn proposal_tab(
        &mut self,
        _: &IndentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_proposing(window, cx) {
            cx.stop_propagation();
            self.take_proposal(true, window, cx);
        }
    }

    pub(crate) fn proposal_word(
        &mut self,
        _: &MoveToNextWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_proposing(window, cx) {
            cx.stop_propagation();
            self.take_proposal(false, window, cx);
        }
    }

    pub(crate) fn proposal_escape(
        &mut self,
        _: &Escape,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_proposing(window, cx) {
            cx.stop_propagation();
        }
        self.drop_proposal(cx);
        self.proposals.is_unwanted = true;
    }

    /// The line that a proposal is shown in.
    pub(crate) fn proposal_line(&self) -> Option<usize> {
        self.proposal()?;
        let at = self.proposals.shown.as_ref()?.at;
        Some(self.settled.offset_to_point(at).row)
    }

    pub(crate) fn render_proposal(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let (Some(text), Some(rest)) = (self.proposal(), &self.proposals.shown) else {
            return Vec::new();
        };
        if self.is_composing(cx) {
            return Vec::new();
        }
        let (font, size, color) = self.faint(cx);
        let run = TextRun {
            len: text.len(),
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = SharedString::from(text.to_string());
        let (editor, at) = (cx.weak_entity(), rest.at);
        let (wraps, back) = (self.wrap.is_on, cx.theme().popover);
        // Only when the text is painted is it known where the caret is.
        let paint = move |bounds, _, window: &mut Window, cx: &mut App| {
            let places = editor.update(cx, |editor, cx| {
                let at = editor.settled.offset_to_offset_utf16(at);
                let caret = editor.bounds_for_range(at..at, bounds, window, cx)?;
                let state = editor.state.read(cx);
                let mut area = state.input_bounds().intersect(&bounds);
                // Not over the numbers of the lines.
                let numbers = state.line_number_width();
                area.origin.x += numbers;
                area.size.width -= numbers;
                Some((caret, area))
            });
            let Some((caret, bounds)) = places.ok().flatten() else {
                return;
            };
            let shaped = [run.clone()];
            let line = (window.text_system()).shape_line(text.clone(), size, &shaped, None);
            if wraps && caret.origin.x + line.width > bounds.right() {
                return paint_apart(text, size, run, back, caret, bounds, window, cx);
            }
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                let height = caret.size.height;
                _ = line.paint(caret.origin, height, TextAlign::Left, None, window, cx);
            });
        };
        vec![
            canvas(|_, _, _| (), paint)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .into_any_element(),
            crate::looks::said("proposal", rest.said.clone()).into_any_element(),
        ]
    }
}

fn said(rest: &str) -> SharedString {
    crate::wording::wording().proposal(rest).into()
}

#[cfg(test)]
pub(crate) fn steps(mut text: &str) -> Vec<&str> {
    let mut steps = Vec::new();
    while !text.is_empty() {
        let (one, rest) = text.split_at(step(text));
        steps.push(one);
        text = rest;
    }
    steps
}

/// Below the caret, or above it when there is more room. What is too high for both loses its end and not its beginning.
fn place_apart(height: Pixels, caret: Bounds<Pixels>, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let (above, below) = (caret.top() - bounds.top(), bounds.bottom() - caret.bottom());
    let is_below = height <= below || below >= above;
    let height = height.min(if is_below { below } else { above });
    let top = if is_below {
        caret.bottom()
    } else {
        caret.top() - height
    };
    Bounds::new(
        point(bounds.left(), top),
        gpui::size(bounds.size.width, height),
    )
}

#[test]
fn a_proposal_with_rows_of_its_own_is_seen() {
    let rows = |top: f32, height: f32| {
        let size = gpui::size(gpui::px(100.), gpui::px(height));
        Bounds::new(point(gpui::px(0.), gpui::px(top)), size)
    };
    let place = |caret, height| {
        let place = place_apart(gpui::px(height), rows(caret, 20.), rows(0., 200.));
        (f32::from(place.top()), f32::from(place.size.height))
    };
    assert_eq!(place(0., 40.), (20., 40.));
    assert_eq!(place(180., 40.), (140., 40.));
    // Higher than the view.
    assert_eq!(place(180., 400.), (0., 180.));
    assert_eq!(place(20., 400.), (40., 160.));
}

/// Where lines wrap nobody can scroll to the end of a proposal that does not fit behind the caret. It stands in rows of its own below the caret, or
/// above it when there is no room.
#[allow(clippy::too_many_arguments)]
fn paint_apart(
    text: SharedString,
    size: Pixels,
    run: TextRun,
    back: Hsla,
    caret: Bounds<Pixels>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let height = caret.size.height;
    let width = Some(bounds.size.width);
    let Ok(lines) = (window.text_system()).shape_text(text, size, &[run], width, None) else {
        return;
    };
    let all: Pixels = lines.iter().map(|line| line.size(height).height).sum();
    let place = place_apart(all, caret, bounds);
    window.with_content_mask(Some(gpui::ContentMask { bounds: place }), |window| {
        window.paint_quad(gpui::fill(place, back));
        let mut origin = place.origin;
        for line in lines {
            _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
            origin.y += line.size(height).height;
        }
    });
}
