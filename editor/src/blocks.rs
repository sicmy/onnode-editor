//! A block of columns selected with the keys. The library makes one with the mouse only.

use crate::{document::Version, view::CodeEditor};
use gpui::Context;
use gpui_component::input::{EditorState, RopeExt as _};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

/// A line, and a column in cells: a Korean letter takes two of them, and a tab goes to its next stop.
type Corner = (usize, usize);

pub(crate) struct Block {
    anchor: Corner,
    head: Corner,
    version: Version,
    /// What was selected for it. Anything else begins a new one.
    places: Vec<(Range<usize>, bool)>,
}

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Up,
    Down,
    Left,
    Right,
}

/// The end of each letter of a line: in bytes and in cells.
fn ends(line: &str, tab: usize) -> impl Iterator<Item = (usize, usize)> {
    let mut cell = 0;
    line.grapheme_indices(true).map(move |(byte, letter)| {
        cell += match letter {
            "\t" => tab - cell % tab,
            _ => letter.width(),
        };
        (byte + letter.len(), cell)
    })
}

fn line(state: &EditorState, row: usize) -> String {
    state.text().slice_line(row).to_string()
}

fn corner(state: &EditorState, byte: usize, tab: usize) -> Corner {
    let point = state.text().offset_to_point(byte);
    let line = line(state, point.row);
    let before = ends(&line, tab).take_while(|(end, _)| *end <= point.column);
    (point.row, before.last().map_or(0, |(_, cell)| cell))
}

impl CodeEditor {
    pub(crate) fn select_block(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        let (old, version) = (self.block.take(), self.version);
        self.block = Some(self.state.update(cx, |state, cx| {
            let tab = state.indent_tab_size().tab_size.max(1);
            let now = state.selections();
            let is_same = |block: &Block| block.places == now && block.version == version;
            let (anchor, mut head) = match old.filter(is_same) {
                Some(block) => (block.anchor, block.head),
                None => {
                    let (range, reversed) = now[0].clone();
                    let [start, end] = [range.start, range.end].map(|at| corner(state, at, tab));
                    if reversed { (end, start) } else { (start, end) }
                }
            };
            // What is folded away is not selected unseen.
            let hidden: Vec<_> = (state.display_map().folded_ranges().iter())
                .map(|fold| (fold.start_line, fold.end_line))
                .collect();
            let is_shown =
                |row: &usize| !hidden.iter().any(|(start, end)| start < row && row < end);
            let last = state.text().lines_len() - 1;
            match step {
                Step::Up => head.0 = (0..head.0).rev().find(is_shown).unwrap_or(head.0),
                Step::Down => head.0 = (head.0 + 1..=last).find(is_shown).unwrap_or(head.0),
                Step::Left => head.1 = head.1.saturating_sub(1),
                Step::Right => head.1 += 1,
            }
            let rows: Vec<_> = (anchor.0.min(head.0)..=anchor.0.max(head.0))
                .filter(is_shown)
                .map(|row| (row, line(state, row)))
                .collect();
            if let Step::Right = step {
                // Not beyond the longest line of the block.
                let longest = rows.iter().filter_map(|(_, line)| ends(line, tab).last());
                let longest = longest.map(|(_, cell)| cell).max().unwrap_or(0);
                head.1 = head.1.min(longest.max(anchor.1));
            }
            let (left, right) = (anchor.1.min(head.1), anchor.1.max(head.1));
            let mut places: Vec<_> = (rows.iter())
                .map(|(row, line)| {
                    let start = state.text().line_start_offset(*row);
                    // A wide letter that is only half in the block, at either side, is not in it.
                    let [mut from, mut to] = [0; 2];
                    let mut before = 0;
                    for (end, cell) in ends(line, tab) {
                        if before < left {
                            from = end;
                        }
                        if cell <= right {
                            to = end;
                        }
                        before = cell;
                    }
                    let from = if left == right { to } else { from };
                    (start + from..start + to.max(from), head.1 < anchor.1)
                })
                .collect();
            // The caret of the line that was gone to is the active one.
            if head.0 > anchor.0 {
                places.reverse();
            }
            state.set_selections(places, cx);
            Block {
                anchor,
                head,
                version,
                places: state.selections(),
            }
        }));
        cx.notify();
    }
}
