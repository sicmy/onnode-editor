//! Copy, cut and paste. Without a selection they take whole lines, as in Monaco.

use crate::{document::lf, marks::Pieces, view::CodeEditor};
use gpui::{App, ClipboardItem, Context, Focusable as _, Window};
use gpui_component::input::{Copy, Cut, Rope, RopeExt as _};
use std::ops::Range;

/// What the clipboard tells beside the text when that is whole lines. Windows forgets it when another program writes there.
const LINES: &str = "onnode-editor:lines";

/// The lines with the carets, each once.
fn rows(text: &Rope, carets: &[Range<usize>]) -> Vec<usize> {
    let rows = carets
        .iter()
        .map(|caret| text.offset_to_point(caret.start).row);
    let mut rows: Vec<_> = rows.collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// What to take away so that these lines are gone. The last line of the text has no end, so the one before it goes.
fn without(text: &Rope, rows: &[usize]) -> Pieces {
    let mut gone: Vec<Range<usize>> = Vec::new();
    for &row in rows {
        let (start, end) = (text.line_start_offset(row), text.line_end_offset(row));
        let line = start..(end + 1).min(text.len());
        match gone.last_mut() {
            Some(last) if last.end == line.start => last.end = line.end,
            _ => gone.push(line),
        }
    }
    if let (Some(last), Some(&row)) = (gone.last_mut(), rows.last())
        && row + 1 == text.lines_len()
    {
        last.start = last.start.saturating_sub(1);
    }
    let gone = gone.into_iter().filter(|range| !range.is_empty());
    gone.map(|range| (range, String::new())).collect()
}

/// Whether the clipboard has it now.
fn keep(item: ClipboardItem, cx: &mut App) -> bool {
    let text = item.text().unwrap_or_default();
    cx.write_to_clipboard(item);
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .is_some_and(|kept| lf(&kept) == text)
}

impl CodeEditor {
    fn in_order(&self, cx: &App) -> Vec<Range<usize>> {
        let selections = self.state.read(cx).selections().into_iter();
        let mut ranges: Vec<_> = selections.map(|(range, _)| range).collect();
        ranges.sort_by_key(|range| range.start);
        ranges
    }

    /// The lines with the carets when nothing is selected.
    fn copied_lines(&self, cx: &App) -> Option<(Vec<usize>, ClipboardItem)> {
        let ranges = self.in_order(cx);
        if !ranges.iter().all(Range::is_empty) {
            return None;
        }
        let text = self.state.read(cx).text();
        let rows = rows(text, &ranges);
        let lines = rows.iter().map(|&row| {
            let line = text.slice(text.line_start_offset(row)..text.line_end_offset(row));
            format!("{line}\n")
        });
        let item = ClipboardItem::new_string_with_metadata(lines.collect(), LINES.into());
        Some((rows, item))
    }

    /// The library copies what is selected.
    pub(crate) fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        // The fields of the search stand in the editor too and copy for themselves.
        if self.focus_handle(cx).is_focused(window)
            && let Some((_, item)) = self.copied_lines(cx)
        {
            cx.stop_propagation();
            cx.write_to_clipboard(item);
        }
    }

    /// The library empties the clipboard when nothing is selected, and deletes the text also when the clipboard did not take it, as while another
    /// program holds it.
    pub(crate) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle(cx).is_focused(window) {
            return;
        }
        cx.stop_propagation();
        self.cut_to(keep, window, cx);
    }

    /// `keep` puts the text away and tells whether it is there.
    pub(crate) fn cut_to(
        &mut self,
        keep: impl FnOnce(ClipboardItem, &mut App) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((rows, item)) = self.copied_lines(cx) {
            if keep(item, cx) && !self.read_only {
                let gone = without(self.state.read(cx).text(), &rows);
                self.change(&gone, window, cx);
            }
            return;
        }
        let text = self.state.read(cx).text();
        // Where nothing is selected there is nothing to take.
        let ranges = self
            .in_order(cx)
            .into_iter()
            .filter(|range| !range.is_empty());
        let gone = ranges.clone();
        let texts: Vec<_> = ranges.map(|range| text.slice(range).to_string()).collect();
        if keep(ClipboardItem::new_string(texts.join("\n")), cx) && !self.read_only {
            // Just that: what is repeated elsewhere in a snippet was not copied.
            let mut gone: Vec<_> = gone.map(|range| (range, String::new())).collect();
            // A line that goes in parts takes along what is beside it. Else they stay apart, for fields of a snippet can touch.
            if texts.iter().any(|text| text.contains('\n')) {
                gone = crate::fixes::joined(gone);
            }
            self.change(&gone, window, cx);
        }
    }

    /// The clipboard of Windows ends its lines with CR LF, which the library would take as they are. As there, several carets get a line each when
    /// there are as many lines. False: the library may paste.
    pub(crate) fn paste(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(text) = item.text().map(|text| lf(&text)) else {
            return false;
        };
        let is_lines = item.metadata().is_some_and(|told| told == LINES) && text.ends_with('\n');
        let ranges = self.in_order(cx);
        if is_lines && ranges.iter().all(Range::is_empty) {
            if self.state.read(cx).is_editable() {
                self.paste_lines(&text, &ranges, window, cx);
            }
            return true;
        }
        if !item.text().is_some_and(|text| text.contains('\r')) {
            return false;
        }
        self.state.update(cx, |state, cx| {
            if !state.is_editable() {
                return;
            }
            let selections = state.selections();
            let mut order: Vec<usize> = (0..selections.len()).collect();
            order.sort_by_key(|index| selections[*index].0.start);
            let lines: Vec<&str> = text.split_terminator('\n').collect();
            let each = selections.len() > 1 && lines.len() == selections.len();
            let mut edits = Vec::new();
            let mut carets = selections.clone();
            let (mut added, mut removed) = (0, 0);
            for (place, index) in order.into_iter().enumerate() {
                let range = selections[index].0.clone();
                let part = if each { lines[place] } else { text.as_str() };
                added += part.len();
                let caret = range.start + added - removed;
                removed += range.len();
                carets[index] = (caret..caret, false);
                edits.push((range, part));
            }
            state.begin_undo_group();
            state.replace_ranges(edits, window, cx);
            state.set_selections(carets, cx);
            state.end_undo_group();
        });
        true
    }

    /// Above the lines with the carets, which stay at their letters.
    fn paste_lines(
        &mut self,
        lines: &str,
        carets: &[Range<usize>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.state.read(cx).text();
        let rows = rows(text, carets);
        let each: Vec<_> = lines.split_inclusive('\n').collect();
        let has_each = rows.len() > 1 && rows.len() == each.len();
        let pieces = rows.iter().enumerate().map(|(index, &row)| {
            let at = text.line_start_offset(row);
            let part = if has_each { each[index] } else { lines };
            (at..at, part.to_string())
        });
        let pieces = pieces.collect();
        self.change(&pieces, window, cx);
        // What was pasted may have pushed the caret out of sight.
        self.state.update(cx, |state, cx| {
            let places = state.selections();
            if let [(range, _)] = &places[..] {
                state.set_selected_range(range.clone(), cx);
            }
        });
    }
}
