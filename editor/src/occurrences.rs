//! The other places of the name at the caret. The library asks when the caret has rested there, and draws them.

use crate::{asked::Asked, asked::lines, language::*, parts::Parts, structure::is_name};
use gpui::{App, AppContext as _, Result, Task, Window};
use gpui_component::input::{DocumentHighlightProvider, Rope, RopeExt as _};
use lsp_types as lsp;
use std::ops::Range;

fn shown(text: &Rope, highlight: &Highlight) -> Option<lsp::DocumentHighlight> {
    Some(lsp::DocumentHighlight {
        range: lines(text, &highlight.range)?,
        kind: Some(match highlight.is_write {
            true => lsp::DocumentHighlightKind::WRITE,
            false => lsp::DocumentHighlightKind::READ,
        }),
    })
}

/// Where the word at the byte `at` stands as a whole word within the same script, style or page.
pub(crate) fn same_words(parts: &Parts, at: usize) -> Vec<lsp::DocumentHighlight> {
    let text = &parts.text;
    let unit = text.offset_to_offset_utf16(at);
    let part = parts.around(&(unit..unit)).map(|part| {
        text.offset_utf16_to_offset(part.range.start)..text.offset_utf16_to_offset(part.range.end)
    });
    // What stands in the scripts and styles is no word of the page.
    let others = match part {
        Some(_) => &[],
        None => parts.all(),
    };
    let others = others.iter().map(|part| {
        text.offset_utf16_to_offset(part.range.start)..text.offset_utf16_to_offset(part.range.end)
    });
    let others: Vec<_> = others.collect();
    let within = part.unwrap_or(0..text.len());
    let whole = text.slice(within.clone()).to_string();
    let whole_of = whole.as_str();
    let at = at - within.start;
    let start = whole[..at].trim_end_matches(is_name).len();
    let end = whole[at..].find(|letter| !is_name(letter));
    let word = &whole[start..end.map_or(whole.len(), |end| at + end)];
    if word.is_empty() {
        return Vec::new();
    }
    let is_whole = |found: &Range<usize>| {
        !whole[..found.start].ends_with(is_name) && !whole[found.end..].starts_with(is_name)
    };
    let found = whole.match_indices(word);
    let found = found.map(|(start, word)| start..start + word.len());
    let found = found.filter(is_whole).filter(|found| {
        let next = others.partition_point(|part| part.end <= found.start);
        others.get(next).is_none_or(|part| found.end <= part.start)
    });
    // Counted on from place to place: a line can be very long, and from its start each time would take ever longer.
    let mut last = text.offset_to_position(within.start);
    let mut counted = 0;
    let mut place = move |at: usize| {
        let passed = &whole_of[counted..at];
        if let Some(end) = passed.rfind('\n') {
            last.line += passed.matches('\n').count() as u32;
            last.character = passed[end + 1..].chars().count() as u32;
        } else {
            last.character += passed.chars().count() as u32;
        }
        counted = at;
        last
    };
    let found = found.map(|found| lsp::DocumentHighlight {
        range: lsp::Range::new(place(found.start), place(found.end)),
        kind: Some(lsp::DocumentHighlightKind::TEXT),
    });
    found.collect()
}

impl DocumentHighlightProvider for Asked {
    fn document_highlights(
        &self,
        text: &Rope,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp::DocumentHighlight>>> {
        // That the host leaves it to the editor is an answer too, unlike one that fails or comes too late.
        let call = |host: &dyn LanguageHost, request, cx: &mut App| {
            let answer = host.highlights(request, cx);
            cx.spawn(async move |_| answer.await.map(Some))
        };
        let editor = self.editor.upgrade();
        let has_host = editor.is_some_and(|editor| editor.read(cx).questions.host.is_some());
        let answer = has_host.then(|| {
            let window = window.window_handle();
            self.ask(text, offset, true, window, cx, call)
        });
        let parts = self.parts(text, cx);
        cx.spawn(async move |cx| {
            let parts = match answer {
                None => parts,
                Some(answer) => match answer.await {
                    Some((Some(found), parts)) => {
                        let at = parts.text.offset_to_offset_utf16(offset);
                        let found = found.iter();
                        let found = found.filter(|one| parts.allows(Some(&(at..at)), &one.range));
                        let found = found.filter_map(|one| shown(&parts.text, one));
                        return Ok(found.collect());
                    }
                    Some((None, parts)) => Some(parts),
                    None => None,
                },
            };
            let Some(parts) = parts else {
                return Ok(Vec::new());
            };
            let work = cx.background_spawn(async move { same_words(&parts, offset) });
            Ok(work.await)
        })
    }
}
