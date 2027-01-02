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
                cx.defer(move |cx| correct(&state, at, is_inside, cx));
            }
        });
    };
    canvas(place, paint).absolute().size_0()
}

/// The library has opened the first finding that touches the place next to the pointer. The one under the pointer can be another, or none.
fn correct(state: &Entity<EditorState>, pointer: Point<Pixels>, is_inside: bool, cx: &mut App) {
    let here = state.read(cx);
    let Some(shown) = here.diagnostic_popover() else {
        return;
    };
    let (near, _) = here.index_for_mouse_position(pointer);
    let found = here.diagnostics().filter(|_| is_inside);
    let right = found.and_then(|found| {
        let mut found = found.range(near..near + 1);
        found
            .find(|entry| is_at(here, &entry.range, pointer))
            .cloned()
    });
    match right {
        Some(right) if right == *shown => {}
        Some(right) => state.update(cx, |state, cx| state.present_diagnostic(right, cx)),
        None => close(state, cx),
    }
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
    let caret = |place: usize| state.range_to_bounds(&(place..place));
    let before = || text.char_to_byte_idx(text.byte_to_char_idx(near) - 1);
    let is_in_row = |top: Pixels, bottom: Pixels| pointer.y >= top && pointer.y < bottom;
    if is_row_end && near > start && near < end {
        // The line goes on in the next row, and there is the place behind this letter. How wide it is nobody tells.
        let last = before();
        let Some(caret) = caret(last).filter(|_| last >= range.start) else {
            return false;
        };
        let is_narrow = text.char(text.byte_to_char_idx(last)).is_ascii();
        let width = caret.size.height * if is_narrow { 0.4 } else { 0.8 };
        return is_in_row(caret.top(), caret.bottom()) && pointer.x <= caret.left() + width;
    }
    let Some(here) = caret(near) else {
        return false;
    };
    if !is_in_row(here.top(), here.bottom()) {
        return false;
    }
    if pointer.x < here.left() {
        // What is left of the place is the letter before it, if that is in the range and in this row.
        return near > range.start
            && near > start
            && caret(before()).is_some_and(|before| before.top() == here.top());
    }
    if near == end {
        let has_no_letter = range.is_empty() || range.end > near;
        let room = here.size.height * if has_no_letter { 0.5 } else { 0. };
        return pointer.x <= here.left() + room;
    }
    near < range.end || range.is_empty()
}
