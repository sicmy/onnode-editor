//! The message of a finding shows over the text it is about. The library opens it for the letter next to the pointer, however far away that is, and
//! leaves it open when the pointer leaves the editor.

use gpui::{
    App, Entity, HitboxBehavior, IntoElement, MouseMoveEvent, Pixels, Point, Styled as _, Window,
    canvas,
};
use gpui_component::input::{EditorState, RopeExt as _};
use std::{cell::Cell, ops::Range, rc::Rc};

/// Where the pointer was when it last moved. A message that a key has opened stays when it was never in this view of the text.
#[derive(Clone, Copy, Default)]
pub(crate) struct Seen {
    is_inside: bool,
    /// Not every system tells whether the pointer is in the window.
    is_in_window: bool,
}

pub(crate) type PointerInside = Rc<Cell<Seen>>;

/// To be drawn with the text and after it.
pub(crate) fn watch(state: &Entity<EditorState>, inside: &PointerInside) -> impl IntoElement {
    let (state, inside) = (state.clone(), inside.clone());
    let place = {
        let state = state.clone();
        move |_, window: &mut Window, cx: &mut App| {
            let bounds = state.read(cx).input_bounds();
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        }
    };
    let paint = move |_, hitbox: gpui::Hitbox, window: &mut Window, cx: &mut App| {
        // The window is drawn again when the pointer leaves it, and no move tells of that.
        let seen = inside.get();
        if seen.is_inside && seen.is_in_window && !window.is_window_hovered() {
            inside.take();
            let state = state.clone();
            cx.defer(move |cx| close(&state, cx));
        }
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let at = event.position;
            let is_inside = hitbox.bounds.contains(&at);
            let seen = Seen {
                is_inside,
                is_in_window: window.is_window_hovered(),
            };
            let was_inside = inside.replace(seen).is_inside;
            // The message itself and the lists lie over the text. One may go into them.
            let is_over_text = is_inside && hitbox.is_hovered(window);
            if is_over_text || (was_inside && !is_inside) {
                let state = state.clone();
                // The library has yet to hear of this move.
                cx.defer(move |cx| {
                    let shown = state.read(cx).diagnostic_popover();
                    let is_about =
                        |range: &Range<usize>| is_inside && is_at(state.read(cx), range, at);
                    if shown.is_some_and(|shown| !is_about(&shown.range)) {
                        close(&state, cx);
                    }
                });
            }
        });
    };
    canvas(place, paint).absolute().size_0()
}

pub(crate) fn close(state: &Entity<EditorState>, cx: &mut App) {
    state.update(cx, |state, cx| state.clear_diagnostic_popover(cx));
}

/// Whether the pointer is over the text of this range. What has no letter at the end of a line gets a little room behind it.
fn is_at(state: &EditorState, range: &Range<usize>, pointer: Point<Pixels>) -> bool {
    let (text, (near, is_row_end)) = (state.text(), state.index_for_mouse_position(pointer));
    if near < range.start || near > range.end {
        return false;
    }
    let row = text.offset_to_point(near).row;
    let (start, end) = (text.line_start_offset(row), text.line_end_offset(row));
    // Where a line goes on in the next row, the place behind the last letter is at the beginning of that one.
    let is_wrapped = is_row_end && near > start && near < end;
    let place = match is_wrapped {
        true => text.char_to_byte_idx(text.byte_to_char_idx(near) - 1),
        false => near,
    };
    let Some(caret) = state.range_to_bounds(&(place..place)) else {
        return false;
    };
    let height = caret.size.height;
    let room = if is_wrapped {
        height
    } else if near < end {
        Pixels::MAX
    } else if range.is_empty() || range.end > near {
        height * 0.5
    } else {
        Pixels::ZERO
    };
    let is_in_row = pointer.y >= caret.top() && pointer.y < caret.bottom();
    let is_behind = pointer.x - caret.left() > room;
    let is_before = near == start && pointer.x < caret.left();
    is_in_row && !is_behind && !is_before
}
