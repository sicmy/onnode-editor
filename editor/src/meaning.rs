//! What the host knows about all of the text: the hints between the letters, and colours by meaning. The library says when it is time to ask, a
//! moment after the text has changed. It draws the hints and keeps them out of the text; the colours are decorations, as those of the library
//! stand in the wrong place after an edit until the next answer.

use crate::{asked::lines, document::is_same, language::*, lenses::placed, parts::Parts, view::*};
use gpui::{
    App, AppContext as _, Context, Entity, FutureExt as _, HighlightStyle, Result, Task,
    WeakEntity, Window,
};
use gpui_component::{
    ActiveTheme as _,
    input::{EditorState, InlayHintProvider, Rope, TextDecoration, TextDecorationCollection},
};
use lsp_types as lsp;
use std::{cell::RefCell, ops::Range, rc::Rc};

/// Of the last answer. It moves with the text until the next one.
#[derive(Default)]
pub(crate) struct Meaning {
    pub(crate) colours: Option<TextDecorationCollection>,
    hides_hints: bool,
    /// For the other pane of a split view, and the text they are of.
    hinted: Option<(Rope, Vec<lsp::InlayHint>)>,
    /// It was time to ask while a letter was composed.
    is_due: bool,
}

enum Found<T> {
    Known(T),
    /// There is no answer to be had: what is shown is of no use any more.
    Nothing,
    /// It is about another text, and the next answer is on its way.
    Stale,
}

struct Watching {
    editor: WeakEntity<CodeEditor>,
    /// The hints do not wait for the colours.
    colouring: RefCell<Option<Task<()>>>,
    lensing: RefCell<Option<Task<()>>>,
}

fn name_of(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Function => "function",
        TokenKind::Type => "type",
        TokenKind::Variable => "variable",
        TokenKind::Parameter => "variable.special",
        TokenKind::Property => "property",
        TokenKind::Constant => "constant",
    }
}

/// None: one of the places is wrong, and then the others are not to be trusted either.
fn coloured(parts: &Parts, found: Vec<Token>) -> Option<Vec<(Range<usize>, TokenKind)>> {
    let place = |token: Token| {
        let is_sound = parts.allows(None, &token.range);
        let range = bytes(&parts.text, &token.range).ok();
        Some((range.filter(|_| is_sound)?, token.kind))
    };
    let mut places: Vec<_> = found.into_iter().map(place).collect::<Option<_>>()?;
    places.sort_by_key(|(range, _)| range.start);
    let is_apart = places.windows(2).all(|two| two[0].0.end <= two[1].0.start);
    let is_sound = is_apart && places.iter().all(|(range, _)| !range.is_empty());
    is_sound.then_some(places)
}

fn hinted(parts: &Parts, found: Vec<Hint>) -> Option<Vec<lsp::InlayHint>> {
    let hint = |hint: Hint| {
        let names_what_follows = hint.kind == HintKind::Parameter;
        Some(lsp::InlayHint {
            position: lines(&parts.text, &(hint.at..hint.at))?.start,
            label: lsp::InlayHintLabel::String(hint.label),
            kind: Some(match names_what_follows {
                true => lsp::InlayHintKind::PARAMETER,
                false => lsp::InlayHintKind::TYPE,
            }),
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: Some(names_what_follows),
            data: None,
        })
    };
    found.into_iter().map(hint).collect()
}

/// Asks about all of `text`. The answer of a large one is long, so `turn` works in the background.
fn ask<T: Send + 'static, R: Send + 'static>(
    editor: WeakEntity<CodeEditor>,
    text: Rope,
    cx: &mut App,
    call: impl FnOnce(&dyn LanguageHost, Request, &mut App) -> Answer<T> + 'static,
    turn: impl FnOnce(&Parts, T) -> Option<R> + Send + 'static,
) -> Task<Found<R>> {
    cx.spawn(async move |cx| {
        let asked = editor.update(cx, |editor, cx| {
            if editor.is_composing(cx) {
                editor.meaning.is_due = true;
                return Err(Found::Stale);
            }
            editor.sync(cx);
            if !is_same(&editor.settled, &text) {
                return Err(Found::Stale);
            }
            let answer = editor.ask(0, None, cx, call).ok_or(Found::Nothing)?;
            let of = (editor.key.clone(), editor.version);
            Ok((of, editor.questions.hosts, editor.parts.clone(), answer))
        });
        let (of, hosts, parts, answer) = match asked {
            Ok(Ok(asked)) => asked,
            Ok(Err(found)) => return found,
            Err(_) => return Found::Stale,
        };
        let answer = answer
            .with_timeout(PATIENCE, cx.background_executor())
            .await;
        let found = match answer {
            Ok(Ok(Some(found))) => {
                let turned = cx.background_spawn(async move { turn(&parts, found) });
                turned.await
            }
            _ => None,
        };
        let holds = editor.update(cx, |editor, cx| {
            if editor.is_composing(cx) {
                editor.meaning.is_due = true;
                return false;
            }
            editor.sync(cx);
            editor.questions.hosts == hosts && editor.key == of.0 && editor.version == of.1
        });
        match (holds, found) {
            (Ok(true), Some(found)) => Found::Known(found),
            (Ok(true), None) => Found::Nothing,
            _ => Found::Stale,
        }
    })
}

impl InlayHintProvider for Watching {
    fn inlay_hints(
        &self,
        text: &Rope,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp::InlayHint>>> {
        let call = |host: &dyn LanguageHost, request, cx: &mut App| host.tokens(request, cx);
        let found = ask(self.editor.clone(), text.clone(), cx, call, coloured);
        let editor = self.editor.clone();
        *self.colouring.borrow_mut() = Some(cx.spawn(async move |cx| {
            let places = match found.await {
                Found::Known(places) => places,
                Found::Nothing => Vec::new(),
                Found::Stale => return,
            };
            _ = editor.update(cx, |editor, cx| editor.colour(places, cx));
        }));
        let call = |host: &dyn LanguageHost, request, cx: &mut App| host.lenses(request, cx);
        let found = ask(self.editor.clone(), text.clone(), cx, call, placed);
        let editor = self.editor.clone();
        *self.lensing.borrow_mut() = Some(cx.spawn(async move |cx| {
            let lenses = match found.await {
                Found::Known(lenses) => lenses,
                Found::Nothing => Vec::new(),
                Found::Stale => return,
            };
            _ = editor.update(cx, |editor, cx| editor.set_lenses(lenses, cx));
        }));
        let is_hidden = (self.editor)
            .read_with(cx, |editor, _| editor.meaning.hides_hints)
            .unwrap_or(true);
        let (editor, of) = (self.editor.clone(), text.clone());
        if is_hidden {
            _ = editor.update(cx, |editor, cx| editor.repeat_hints(of, Vec::new(), cx));
            return Task::ready(Ok(Vec::new()));
        }
        let call = |host: &dyn LanguageHost, request, cx: &mut App| host.hints(request, cx);
        let found = ask(self.editor.clone(), text.clone(), cx, call, hinted);
        cx.spawn(async move |cx| {
            let hints = match found.await {
                Found::Known(hints) => hints,
                Found::Nothing => Vec::new(),
                // With an error the library keeps what it has.
                Found::Stale => return Err(std::io::Error::other("another text").into()),
            };
            _ = editor.update(cx, |editor, cx| editor.repeat_hints(of, hints.clone(), cx));
            Ok(hints)
        })
    }
}

/// Gives the other pane what the host has said for the first one.
struct Repeating(WeakEntity<CodeEditor>);

impl InlayHintProvider for Repeating {
    fn inlay_hints(
        &self,
        text: &Rope,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp::InlayHint>>> {
        let hints = self.0.read_with(cx, |editor, _| {
            let hinted = editor.meaning.hinted.as_ref();
            let hinted = hinted.filter(|(of, _)| is_same(of, text));
            hinted.map(|(_, hints)| hints.clone())
        });
        let hints = hints.ok().flatten();
        Task::ready(hints.ok_or_else(|| std::io::Error::other("another text").into()))
    }
}

impl CodeEditor {
    /// Asks anew, also without a host: what the last one has said goes then.
    pub(crate) fn watch_meaning(&mut self, cx: &mut Context<Self>) {
        let watching = Rc::new(Watching {
            editor: cx.weak_entity(),
            colouring: RefCell::default(),
            lensing: RefCell::default(),
        });
        self.state.update(cx, |state, cx| {
            state.lsp_mut().inlay_hint_provider = Some(watching);
            state.refresh(cx);
        });
    }

    fn repeat_hints(&mut self, of: Rope, hints: Vec<lsp::InlayHint>, cx: &mut Context<Self>) {
        self.meaning.hinted = self.copy.as_ref().map(|_| (of, hints));
        if let Some(copy) = &self.copy {
            copy.state.update(cx, |state, cx| state.refresh(cx));
        }
    }

    /// The other pane is new: what the host knows is asked for once more, for both.
    pub(crate) fn repeat_meaning(&mut self, cx: &mut Context<Self>) {
        if let Some(copy) = &self.copy {
            let repeating = Rc::new(Repeating(cx.weak_entity()));
            copy.state.update(cx, |state, _| {
                state.lsp_mut().inlay_hint_provider = Some(repeating)
            });
        }
        self.state.update(cx, |state, cx| state.refresh(cx));
    }

    /// Whether the hints of the host are shown between the letters. They are at first.
    pub fn set_hints(&mut self, shows: bool, cx: &mut Context<Self>) {
        if self.meaning.hides_hints == shows {
            self.meaning.hides_hints = !shows;
            self.state.update(cx, |state, cx| state.refresh(cx));
        }
    }

    pub fn shows_hints(&self) -> bool {
        !self.meaning.hides_hints
    }

    /// The letter is finished. When the text is as before, the library does not ask by itself.
    pub(crate) fn ask_meaning_due(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.meaning.is_due) {
            self.state.update(cx, |state, cx| state.refresh(cx));
        }
    }

    fn colour(&mut self, places: Vec<(Range<usize>, TokenKind)>, cx: &mut Context<Self>) {
        let theme = cx.theme().highlight_theme.clone();
        let style = |kind| -> Option<HighlightStyle> { theme.style(name_of(kind)) };
        let colours = places
            .into_iter()
            .filter_map(|(range, kind)| Some(TextDecoration::new(range, style(kind)?)));
        let colours: Vec<_> = colours.collect();
        // The other pane may not have the text yet, and then it is told again when the host has answered about that.
        if let Some(copy) = &mut self.copy
            && is_same(copy.state.read(cx).text(), &self.settled)
        {
            draw(&mut copy.colours, &copy.state, colours.clone(), cx);
        }
        draw(&mut self.meaning.colours, &self.state, colours, cx);
    }
}

fn draw(
    shown: &mut Option<TextDecorationCollection>,
    state: &Entity<EditorState>,
    colours: Vec<TextDecoration>,
    cx: &mut App,
) {
    match shown {
        Some(shown) => shown.set(colours, cx),
        None if colours.is_empty() => {}
        None => {
            *shown = Some(state.update(cx, |state, cx| {
                state.create_decorations_collection(colours, cx)
            }))
        }
    }
}
