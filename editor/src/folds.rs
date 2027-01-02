//! Lines that are folded away: the commands, and the rule that no caret stays in a hidden line.

use crate::view::CodeEditor;
use gpui::{Context, Pixels, point, px};
use gpui_component::input::{EditorState, RopeExt as _};
use std::{collections::BTreeSet, ops::Range};

impl CodeEditor {
    /// Folds the innermost block around the caret, or opens what is folded at its line.
    pub(crate) fn fold(&mut self, fold: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let text = state.text();
            let line = text.offset_to_point(state.cursor()).row;
            if !fold {
                state.set_folded(line, false, cx);
                return;
            }
            let block = state
                .fold_candidates()
                .iter()
                .filter(|block| block.start_line <= line && line <= block.end_line);
            let Some(start) = block.map(|block| block.start_line).max() else {
                return;
            };
            state.set_folded(start, true, cx);
        });
    }

    /// Folds every block, so that only the outermost lines are left, or opens all.
    pub(crate) fn fold_all(&mut self, folds: bool, cx: &mut Context<Self>) {
        // The line of the caret stays where it is in the window, though many lines above it come or go. When it is not in sight, the first line that is.
        let state = self.state.read(cx);
        let scroll = state.scroll_offset();
        let height = state.line_height().unwrap_or_default();
        let shown = state
            .text_bounds()
            .map_or(px(0.), |bounds| bounds.size.height);
        let at = row_depth(state, state.cursor()) + scroll.y;
        let is_in_sight = at > -height && at < shown;
        let row = (-scroll.y / height.max(px(1.))).max(0.) as usize;
        let first = state.display_map().display_row_to_buffer_line(row);
        let first = state.text().line_start_offset(first);
        let first = (!is_in_sight).then(|| (first, row_depth(state, first) + scroll.y));
        self.state.update(cx, |state, cx| match folds {
            true => state.fold_all(cx),
            false => state.unfold_all(cx),
        });
        // No caret stays in a hidden line.
        self.sync(cx);
        self.state.update(cx, |state, cx| {
            let (byte, at) = first.unwrap_or((state.cursor(), at));
            let y = at - row_depth(state, byte);
            state.set_scroll_offset(point(scroll.x, y), cx);
        });
    }
}

/// How far below the beginning of the text the row of this place is, also within a line that goes on in several rows.
pub(crate) fn row_depth(state: &EditorState, byte: usize) -> Pixels {
    let row = state.display_map().offset_to_display_row(byte, false);
    state.line_height().unwrap_or_default() * row as f32
}

/// Opens the folds that hide an end of the range.
pub(crate) fn reveal(state: &mut EditorState, range: &Range<usize>, cx: &mut Context<EditorState>) {
    for at in [range.start, range.end] {
        // Only the line counts, and it can be long.
        let row = state.text().offset_to_point(at).row;
        state.unfold_at(gpui_component::input::Position::new(row as u32, 0), cx);
    }
}

/// No caret stays in a line that a fold hides. One that went there opens the fold, and one that was there when its lines were folded goes to the
/// line that is left of them.
pub(crate) fn show_carets(state: &mut EditorState, went: bool, cx: &mut Context<EditorState>) {
    let folds = state.display_map().folded_ranges();
    let text = state.text();
    // The outermost fold, for the first line of an inner one is hidden too.
    if folds.is_empty() {
        return;
    }
    let mut folds: Vec<_> = (folds.iter().map(|fold| (fold.start_line, fold.end_line))).collect();
    folds.sort_by_key(|(start, end)| (*start, std::cmp::Reverse(*end)));
    folds.dedup_by(|inner, outer| inner.1 <= outer.1);
    let left = |at: usize| {
        let line = text.offset_to_point(at).row;
        let next = folds.partition_point(|(start, _)| *start < line);
        let (start, end) = folds[next.checked_sub(1)?];
        (line < end).then(|| text.line_end_offset(start))
    };
    let old = state.selections();
    let new: Vec<_> = old
        .iter()
        .map(|(range, reversed)| {
            let shown = |at| left(at).unwrap_or(at);
            (shown(range.start)..shown(range.end), *reversed)
        })
        .collect();
    if new == old {
        return;
    }
    if went {
        // Many can be in one line.
        let hidden = old.iter().zip(&new).filter(|(old, new)| old != new);
        let hidden = hidden.flat_map(|((range, _), _)| [range.start, range.end]);
        let rows: BTreeSet<_> = hidden.map(|at| text.offset_to_point(at).row).collect();
        for row in rows {
            state.unfold_at(gpui_component::input::Position::new(row as u32, 0), cx);
        }
    } else {
        state.set_selections(new, cx);
    }
}
