//! Whether long lines go on in the next row, and where the text stays when that changes.

use crate::view::CodeEditor;
use gpui::{App, Context, Entity, KeyDownEvent, MouseDownEvent, Pixels, ScrollEvent, Window, px};
use gpui_component::input::{DisplayPoint, EditorState, RopeExt as _};

#[derive(Default)]
pub(crate) struct Wrap {
    is_wanted: bool,
    /// Whether the lines wrap now. In a comparison they do not: both sides are to stand level.
    pub(crate) is_on: bool,
    kept: Vec<Kept>,
}

/// What is to stay where it is. The library knows how wide the lines may be only when it has drawn them once, and then goes through a long text in
/// several frames. So the place is put right when that is over.
struct Kept {
    state: Entity<EditorState>,
    at: usize,
    /// How far the row is below the upper edge.
    place: Pixels,
    is_caret: bool,
    /// Counts what the library has changed in the rows.
    version: Option<usize>,
}

/// How far the row with this byte is below the upper edge.
fn below(state: &EditorState, at: usize) -> Pixels {
    let row = state.display_map().offset_to_display_row(at, false);
    state.scroll_offset().y + state.line_height().unwrap_or_default() * row as f32
}

/// The row of the caret if it is seen, else the first one that is, and whether it is that of the caret.
fn to_keep(state: &EditorState) -> Option<(usize, Pixels, bool)> {
    let height = state.line_height().filter(|height| *height > px(0.))?;
    let caret = state.cursor();
    let is_seen =
        |place: &Pixels| *place >= px(0.) && *place + height <= state.input_bounds().size.height;
    // Between two rows of a line it can be drawn at the end of the first one or at the start of the second. The library does not tell which.
    let rows = [false, true].map(|is_end| state.display_map().offset_to_display_row(caret, is_end));
    let places = rows.map(|row| state.scroll_offset().y + height * row as f32);
    if let Some(place) = places.into_iter().find(is_seen) {
        return Some((caret, place, true));
    }
    let row = (-state.scroll_offset().y / height).max(0.) as usize;
    let first = (state.display_map()).display_pos_to_buffer_pos(DisplayPoint::new(row, 0));
    let text = state.text();
    let at = (text.line_start_offset(first.line) + first.col).min(text.len());
    Some((at, below(state, at), false))
}

fn keep(state: &mut EditorState, at: usize, place: Pixels, cx: &mut Context<EditorState>) {
    let mut sight = state.scroll_offset();
    sight.y = (sight.y + place - below(state, at)).min(px(0.));
    state.set_scroll_offset(sight, cx);
}

/// A caret that was seen in a later row of its line can be far to the right when the line is one row again.
fn keep_across(state: &mut EditorState, at: usize, cx: &mut Context<EditorState>) {
    let Some(caret) = state.range_to_bounds(&(at..at)) else {
        return;
    };
    let area = state.input_bounds();
    let (left, right) = (area.left() + state.line_number_width(), area.right());
    if caret.left() < left || caret.left() > right - px(20.) {
        let mut sight = state.scroll_offset();
        sight.x = (sight.x + left + (right - left) / 2. - caret.left()).min(px(0.));
        state.set_scroll_offset(sight, cx);
    }
}

impl CodeEditor {
    /// Whether lines that are too long for the view go on in the next row. They do not at first.
    pub fn soft_wrap(&self) -> bool {
        self.wrap.is_wanted
    }

    /// For both panes of a split view. In a comparison no line wraps, and this holds again after it.
    pub fn set_soft_wrap(&mut self, wraps: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.wrap.is_wanted = wraps;
        self.follow_wrap(window, cx);
    }

    pub(crate) fn follow_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_on = self.wrap.is_wanted && !self.is_compared;
        if self.wrap.is_on == is_on {
            return;
        }
        self.wrap.is_on = is_on;
        self.wrap.kept.clear();
        for state in self.shown() {
            let kept = state.update(cx, |state, cx| {
                let kept = to_keep(state);
                state.set_soft_wrap(is_on, window, cx);
                if let Some((at, place, _)) = kept {
                    keep(state, at, place, cx);
                }
                kept
            });
            self.wrap
                .kept
                .extend(kept.map(|(at, place, is_caret)| Kept {
                    state,
                    at,
                    place,
                    is_caret,
                    version: None,
                }));
        }
        cx.notify();
    }

    /// To be called while the text is painted.
    pub(crate) fn wrapped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wrap.kept.is_empty() {
            return;
        }
        // Whoever goes elsewhere meanwhile wants to be there.
        let forget = {
            let editor = cx.weak_entity();
            move |cx: &mut App| {
                _ = editor.update(cx, |editor, _| editor.wrap.kept.clear());
            }
        };
        let (wheel, button, key) = (forget.clone(), forget.clone(), forget);
        window.on_mouse_event(move |_: &ScrollEvent, _, _, cx| wheel(cx));
        window.on_mouse_event(move |_: &MouseDownEvent, _, _, cx| button(cx));
        window.on_key_event(move |_: &KeyDownEvent, _, _, cx| key(cx));
        cx.defer_in(window, |editor, _, cx| {
            let is_on = editor.wrap.is_on;
            editor.wrap.kept.retain_mut(|kept| {
                let version = kept.state.read(cx).display_map().version();
                if kept.version == Some(version) {
                    let (at, place) = (kept.at, kept.place);
                    let is_across = kept.is_caret && !is_on;
                    (kept.state).update(cx, |state, cx| {
                        keep(state, at, place, cx);
                        if is_across {
                            keep_across(state, at, cx);
                        }
                    });
                    return false;
                }
                kept.version = Some(version);
                true
            });
            // For another frame.
            cx.notify();
        });
    }

    /// The text or the caret is another.
    pub(crate) fn drop_kept(&mut self) {
        self.wrap.kept.clear();
    }
}
