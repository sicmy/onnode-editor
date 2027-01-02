//! The small field of Ctrl+G: a line, or a line and a column as `12:5`, both from 1.

use crate::view::CodeEditor;
use gpui::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Enter, Escape, Input, InputState},
};

pub(crate) fn field(window: &mut Window, cx: &mut Context<CodeEditor>) -> Entity<InputState> {
    let field = cx
        .new(|cx| InputState::new(window, cx).placeholder(crate::wording::wording().line_field()));
    field.focus_handle(cx).focus(window, cx);
    field
}

/// The line and the column from 0.
pub(crate) fn parse(text: &str) -> Option<(usize, usize)> {
    let (line, column) = text.trim().split_once(':').unwrap_or((text.trim(), "1"));
    let from_one = |number: &str| number.trim().parse::<usize>().ok()?.checked_sub(1);
    Some((from_one(line)?, from_one(column)?))
}

pub(crate) fn render(
    field: &Entity<InputState>,
    cx: &mut Context<CodeEditor>,
) -> impl IntoElement + use<> {
    div()
        .absolute()
        .top_1()
        .right_4()
        .w(px(180.))
        .occlude()
        .bg(cx.theme().popover)
        .capture_action(cx.listener(|editor, _: &Enter, window, cx| {
            cx.stop_propagation();
            editor.finish_go_to_line(true, window, cx);
        }))
        .capture_action(cx.listener(|editor, _: &Escape, window, cx| {
            cx.stop_propagation();
            editor.finish_go_to_line(false, window, cx);
        }))
        .child(Input::new(field).aria_label(crate::wording::wording().go_to_line()))
}
