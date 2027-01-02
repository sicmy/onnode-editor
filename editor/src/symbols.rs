//! Ctrl+Shift+O: the names that are declared in the document, found by a part of them.

use crate::{
    structure::{Outline, Symbol},
    view::CodeEditor,
};
use gpui::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, ScrollStrategy, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp},
};
use std::sync::Arc;

const ROW: f32 = 24.;
const ROWS: usize = 12;

pub(crate) struct Symbols {
    pub(crate) field: Entity<InputState>,
    /// None while the text is still analysed.
    outline: Option<Arc<Outline>>,
    /// Those that fit, by their number in the outline.
    pub(crate) found: Vec<usize>,
    pub(crate) chosen: usize,
    scroll: UniformListScrollHandle,
    _heard: Subscription,
}

/// What a symbol is, and its line.
fn place(symbol: &Symbol) -> String {
    crate::wording::wording().symbol(symbol.kind, symbol.line)
}

impl CodeEditor {
    pub(crate) fn open_symbols(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::wording::wording().symbol_field())
        });
        field.focus_handle(cx).focus(window, cx);
        let heard = cx.subscribe(&field, |editor, _, event: &InputEvent, cx| match event {
            InputEvent::Change => editor.filter_symbols(cx),
            InputEvent::Blur => {
                editor.symbols = None;
                cx.notify();
            }
            _ => {}
        });
        self.symbols = Some(Symbols {
            field,
            outline: None,
            found: Vec::new(),
            chosen: 0,
            scroll: UniformListScrollHandle::default(),
            _heard: heard,
        });
        self.list_symbols(cx);
        cx.notify();
    }

    /// Fills the open list from the present text.
    pub(crate) fn list_symbols(&mut self, cx: &mut Context<Self>) {
        let Some(symbols) = &mut self.symbols else {
            return;
        };
        symbols.outline = None;
        symbols.found.clear();
        // The text may be about to change its version: ask when that is done.
        let editor = cx.weak_entity();
        cx.defer(move |cx| {
            _ = editor.update(cx, |editor, cx| {
                editor.with_outline(cx, |editor, outline, cx| {
                    if let Some(symbols) = &mut editor.symbols {
                        symbols.outline = Some(outline);
                        editor.filter_symbols(cx);
                    }
                })
            });
        });
    }

    fn filter_symbols(&mut self, cx: &mut Context<Self>) {
        let Some(symbols) = &mut self.symbols else {
            return;
        };
        let Some(outline) = &symbols.outline else {
            return;
        };
        let part = symbols.field.read(cx).value().trim().to_lowercase();
        let all = outline.symbols.iter().enumerate();
        symbols.found = all
            .filter(|(_, symbol)| symbol.name.to_lowercase().contains(&part))
            .map(|(index, _)| index)
            .collect();
        symbols.chosen = 0;
        symbols.scroll = UniformListScrollHandle::default();
        cx.notify();
    }

    /// Whether the keys are for the letter in the field, and not for the list.
    fn is_naming(&self, cx: &Context<Self>) -> bool {
        (self.symbols.as_ref()).is_some_and(|symbols| symbols.field.read(cx).is_composing())
    }

    fn choose_symbol(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.is_naming(cx) {
            return;
        }
        cx.stop_propagation();
        if let Some(symbols) = &mut self.symbols
            && !symbols.found.is_empty()
        {
            let count = symbols.found.len() as isize;
            symbols.chosen = (symbols.chosen as isize + step).rem_euclid(count) as usize;
            symbols
                .scroll
                .scroll_to_item(symbols.chosen, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Goes to the row. When nothing fits, the list stays for another name.
    fn take_symbol(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // An edit of the host empties the list here.
        self.sync(cx);
        let start = self.symbols.as_ref().and_then(|symbols| {
            let index = *symbols.found.get(row)?;
            Some(symbols.outline.as_ref()?.symbols.get(index)?.range.start)
        });
        if let Some(start) = start {
            self.jump(cx, |editor, cx| editor.put_caret(start, cx));
            self.close_symbols(window, cx);
        }
    }

    fn close_symbols(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.symbols = None;
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(crate) fn render_symbols(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let symbols = self.symbols.as_ref()?;
        let count = symbols.found.len();
        let editor = cx.entity();
        let rows = uniform_list("symbols", count, move |shown, _, cx| {
            let Some(symbols) = &editor.read(cx).symbols else {
                return Vec::new();
            };
            let Some(outline) = &symbols.outline else {
                return Vec::new();
            };
            let rows = shown.filter_map(|row| {
                let symbol = outline.symbols.get(*symbols.found.get(row)?)?;
                let place = place(symbol);
                let editor = editor.clone();
                Some(
                    crate::looks::row(
                        div().id(row),
                        format!("{} {place}", symbol.name),
                        row == symbols.chosen,
                    )
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .when(row == symbols.chosen, |line| {
                        line.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .child(symbol.name.clone())
                    .child(div().text_color(cx.theme().muted_foreground).child(place))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        editor.update(cx, |editor, cx| editor.take_symbol(row, window, cx));
                    }),
                )
            });
            rows.collect()
        });
        let list = div().id("symbols-list");
        let chosen = symbols.outline.as_ref().and_then(|outline| {
            let symbol = outline.symbols.get(*symbols.found.get(symbols.chosen)?)?;
            let name = format!("{} {}", symbol.name, place(symbol));
            Some(crate::looks::said("symbol-chosen", name))
        });
        Some(
            crate::looks::list(list, crate::wording::wording().symbols())
                .absolute()
                .top_1()
                .right_4()
                .w(px(360.))
                .occlude()
                .text_sm()
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .border_1()
                .border_color(cx.theme().border)
                .capture_action(cx.listener(|editor, _: &MoveDown, _, cx| {
                    editor.choose_symbol(1, cx);
                }))
                .capture_action(cx.listener(|editor, _: &MoveUp, _, cx| {
                    editor.choose_symbol(-1, cx);
                }))
                .capture_action(cx.listener(|editor, _: &Enter, window, cx| {
                    if editor.is_naming(cx) {
                        return;
                    }
                    cx.stop_propagation();
                    let row = editor.symbols.as_ref().map_or(0, |symbols| symbols.chosen);
                    editor.take_symbol(row, window, cx);
                }))
                .capture_action(cx.listener(|editor, _: &Escape, window, cx| {
                    if editor.is_naming(cx) {
                        return;
                    }
                    cx.stop_propagation();
                    editor.close_symbols(window, cx);
                }))
                .child(
                    Input::new(&symbols.field)
                        .aria_label(crate::wording::wording().symbol_search()),
                )
                .child(
                    rows.track_scroll(&symbols.scroll)
                        .w_full()
                        .h(px(ROW * count.min(ROWS) as f32)),
                )
                .children(chosen),
        )
    }
}
