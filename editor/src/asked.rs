//! Hover, definition and signature help: the library asks when it is time and shows the answer. This turns its bytes and lines into the places of
//! docs/INTEGRATION.md and back, and drops an answer about another text.

use crate::{document::*, language::*, parts::Parts, view::*};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, FutureExt as _, Result, Task, WeakEntity,
    Window,
};
use gpui_component::input::{
    DefinitionProvider, HoverProvider, Rope, RopeExt as _, SignatureHelpProvider,
};
use lsp_types as lsp;
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone)]
pub(crate) struct Asked {
    pub(crate) editor: WeakEntity<CodeEditor>,
    /// Which signature the host has named last, and among which ones.
    told: Rc<RefCell<(Vec<String>, u32)>>,
}

impl Asked {
    pub(crate) fn new(editor: WeakEntity<CodeEditor>) -> Self {
        Self {
            editor,
            told: Rc::default(),
        }
    }
}

/// Lets the library ask through the editor, or nobody when there is no host.
pub(crate) fn connect(editor: &mut CodeEditor, has_host: bool, cx: &mut Context<CodeEditor>) {
    let asked = Rc::new(Asked::new(cx.weak_entity()));
    let to = cx.weak_entity();
    editor.state.update(cx, |state, cx| {
        let lsp = state.lsp_mut();
        // It has an answer without a host too.
        lsp.document_highlight_provider = Some(asked.clone());
        let asked = has_host.then_some(asked);
        lsp.hover_provider = asked.clone().map(|asked| asked as _);
        lsp.definition_provider = asked.clone().map(|asked| asked as _);
        lsp.signature_help_provider = asked.map(|asked| asked as _);
        lsp.show_document = Some(Rc::new(move |shown, window, cx| {
            let (Some(place), to) = (unpack(shown), to.clone()) else {
                return true;
            };
            // The library still holds its state here.
            window.defer(cx, move |window, cx| {
                _ = to.update(cx, |editor, cx| editor.go_to(place, window, cx));
            });
            true
        }));
        state.dismiss_lsp_overlays(cx);
        cx.notify();
    });
}

impl Asked {
    /// The parts of this text, if it is still the one of the editor.
    pub(crate) fn parts(&self, text: &Rope, cx: &App) -> Option<Parts> {
        let editor = self.editor.upgrade()?;
        let parts = &editor.read(cx).parts;
        is_same(&parts.text, text).then(|| parts.clone())
    }

    /// `of_caret`: the answer is of no use either when the caret has gone, even if it came back.
    pub(crate) fn ask<T: 'static>(
        &self,
        text: &Rope,
        offset: usize,
        of_caret: bool,
        window: AnyWindowHandle,
        cx: &mut App,
        call: impl FnOnce(&dyn LanguageHost, Request, &mut App) -> Answer<T> + 'static,
    ) -> Task<Option<(T, Parts)>> {
        let (editor, text) = (self.editor.clone(), text.clone());
        // The library asks in the middle of an edit. The version is settled after it.
        cx.spawn(async move |cx| {
            let ask = editor.update(cx, |editor, cx| {
                editor.sync(cx);
                if editor.is_composing(cx) || !is_same(&editor.settled, &text) {
                    return None;
                }
                let at = text.offset_to_offset_utf16(offset);
                let of = (editor.key.clone(), editor.version);
                let asked = (editor.questions.hosts, editor.moves, editor.parts.clone());
                Some((of, asked, editor.ask(at, Some(at..at), cx, call)?))
            });
            let (of, (hosts, moves, parts), answer) = ask.ok()??;
            let found = answer
                .with_timeout(PATIENCE, cx.background_executor())
                .await;
            let found = found.ok()?.ok()??;
            let holds = cx.update_window(window, |_, _, cx| {
                editor.update(cx, |editor, cx| {
                    editor.sync(cx);
                    !editor.is_composing(cx)
                        && editor.questions.hosts == hosts
                        && editor.key == of.0
                        && editor.version == of.1
                        && (!of_caret || editor.moves == moves)
                })
            });
            holds.ok()?.ok()?.then_some((found, parts))
        })
    }
}

/// None: the host has named a place that is not there.
pub(crate) fn lines(text: &Rope, range: &Utf16Range) -> Option<lsp::Range> {
    let range = bytes(text, range).ok()?;
    Some(lsp::Range::new(
        position(text, range.start),
        position(text, range.end),
    ))
}

/// As `offset_to_position` of the library, which counts the letters from the start of the line each time. A long line can have thousands of places.
fn position(text: &Rope, at: usize) -> lsp::Position {
    let point = text.offset_to_point(at);
    let column = text.slice_line(point.row).byte_to_char_idx(point.column);
    lsp::Position::new(point.row as u32, column as u32)
}

fn signature(signature: Signature) -> lsp::SignatureInformation {
    let told = |text: String| {
        (!text.trim().is_empty()).then(|| lsp::Documentation::MarkupContent(markdown(text)))
    };
    let parameters = signature.parameters.into_iter();
    let parameters = parameters.map(|parameter| lsp::ParameterInformation {
        label: lsp::ParameterLabel::Simple(parameter.label),
        documentation: told(parameter.documentation),
    });
    lsp::SignatureInformation {
        label: signature.label,
        documentation: told(signature.documentation),
        parameters: Some(parameters.collect()),
        active_parameter: Some(signature.active as u32),
    }
}

fn markdown(value: String) -> lsp::MarkupContent {
    lsp::MarkupContent {
        kind: lsp::MarkupKind::Markdown,
        value,
    }
}

impl HoverProvider for Asked {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<lsp::Hover>>> {
        let call = |host: &dyn LanguageHost, request, cx: &mut App| host.hover(request, cx);
        let at = text.offset_to_offset_utf16(offset);
        let answer = self.ask(text, offset, false, window.window_handle(), cx, call);
        cx.spawn(async move |_| {
            Ok(answer.await.and_then(|(hover, parts)| {
                if !parts.allows(Some(&(at..at)), &hover.range) {
                    return None;
                }
                Some(lsp::Hover {
                    range: Some(lines(&parts.text, &hover.range)?),
                    contents: lsp::HoverContents::Markup(markdown(hover.text)),
                })
            }))
        })
    }
}

impl SignatureHelpProvider for Asked {
    fn signature_help(
        &self,
        text: &Rope,
        offset: usize,
        context: lsp::SignatureHelpContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<lsp::SignatureHelp>>> {
        let call =
            |host: &dyn LanguageHost, request, cx: &mut App| host.signature_help(request, cx);
        let answer = self.ask(text, offset, true, window.window_handle(), cx, call);
        let (is_shown, told) = (context.active_signature_help.is_some(), self.told.clone());
        let editor = self.editor.clone();
        cx.spawn(async move |cx| {
            let answer = answer.await;
            // The user may have gone to another one while the host was thinking.
            let chosen = editor.read_with(cx, |editor, cx| {
                let shown = editor.state.read(cx).signature_help();
                shown.filter(|_| is_shown)?.active_signature
            });
            let chosen = chosen.ok().flatten();
            Ok(answer.map(|(found, _)| {
                let labels: Vec<_> = (found.signatures.iter())
                    .map(|signature| signature.label.clone())
                    .collect();
                let mut active = found.active as u32;
                let now = (labels, active);
                let before = told.replace(now.clone());
                if before == now
                    && let Some(chosen) = chosen
                {
                    active = chosen;
                }
                lsp::SignatureHelp {
                    signatures: found.signatures.into_iter().map(signature).collect(),
                    active_signature: Some(active),
                    active_parameter: None,
                }
            }))
        })
    }

    fn is_signature_help_trigger(&self, _: usize, text: &str, _: &mut App) -> bool {
        text.ends_with(['(', ','])
    }
}

impl DefinitionProvider for Asked {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp::LocationLink>>> {
        let call = |host: &dyn LanguageHost, request, cx: &mut App| host.definition(request, cx);
        let answer = self.ask(text, offset, true, window.window_handle(), cx, call);
        cx.spawn(async move |_| {
            Ok(answer
                .await
                .and_then(|(place, _)| pack(&place))
                .into_iter()
                .collect())
        })
    }
}

/// The library only hands the place on, to `show_document`. So the units need no line, and a document need not be open: the address holds its ID in
/// hexadecimal and the text it is of, and the range the UTF-16 offsets.
fn pack(place: &Location) -> Option<lsp::LocationLink> {
    let id: String = place
        .document
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let of = place.of.map_or(String::new(), |(generation, version)| {
        format!("-{generation}-{}", version.0)
    });
    let at = |at: usize| Some(lsp::Position::new(0, u32::try_from(at).ok()?));
    let range = lsp::Range::new(at(place.range.start)?, at(place.range.end)?);
    Some(lsp::LocationLink {
        origin_selection_range: None,
        target_uri: format!("onnode:x{id}{of}").parse().ok()?,
        target_range: range,
        target_selection_range: range,
    })
}

fn unpack(shown: &lsp::ShowDocumentParams) -> Option<Location> {
    let mut parts = shown.uri.as_str().strip_prefix("onnode:x")?.split('-');
    let id = parts.next()?.as_bytes();
    let mut number = || parts.next()?.parse::<u64>().ok();
    let of = number()
        .zip(number())
        .map(|(generation, version)| (generation, Version(version)));
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    let id = String::from_utf8(id.chunks(2).map(byte).collect::<Option<_>>()?).ok()?;
    let range = shown.selection?;
    Some(Location {
        document: Arc::from(id),
        range: range.start.character as usize..range.end.character as usize,
        of,
    })
}
