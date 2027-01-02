//! What a host sets for one editor beside the theme, and what assistive technology is told of the lists.

use crate::view::CodeEditor;
use gpui::{
    Context, Entity, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement, Styled, div, px, relative,
};
use gpui_component::{
    input::{Editor, EditorState, TabSize},
    live_region::LiveRegion,
};

/// What is not given is as the theme has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorFont {
    pub family: Option<String>,
    /// In pixels, from 6 to 100.
    pub size: Option<f32>,
    /// As a multiple of the size, from 1 to 3.
    pub line_height: Option<f32>,
}

impl EditorFont {
    pub(crate) fn on<E: Styled>(&self, mut element: E) -> E {
        if let Some(family) = &self.family {
            element = element.font_family(family.clone());
        }
        if let Some(size) = self.size {
            element = element.text_size(px(size));
        }
        if let Some(height) = self.line_height {
            element = element.line_height(relative(height));
        }
        element
    }
}

impl CodeEditor {
    pub fn font(&self) -> &EditorFont {
        &self.font
    }

    pub fn set_font(&mut self, font: EditorFont, cx: &mut Context<Self>) {
        let within = |value: Option<f32>, least: f32, most: f32| {
            let value = value.filter(|value| value.is_finite());
            value.map(|value| value.clamp(least, most))
        };
        self.font = EditorFont {
            family: font.family.filter(|family| !family.trim().is_empty()),
            size: within(font.size, 6., 100.),
            line_height: within(font.line_height, 1., 3.),
        };
        cx.notify();
    }

    /// How many spaces the Tab key makes, and how wide a tab in the text is. From 1 to 16.
    pub fn set_tab_size(&mut self, size: usize, cx: &mut Context<Self>) {
        let tab_size = size.clamp(1, 16);
        for state in self.shown() {
            state.update(cx, |state, cx| {
                let tab = TabSize {
                    tab_size,
                    ..state.indent_tab_size()
                };
                state.set_tab_size(tab, cx);
            });
        }
        cx.notify();
    }
}

/// Tells assistive technology which row is chosen while the focus is not above the list: GPUI passes `aria_active_descendant` on only from there.
pub(crate) fn said(id: &'static str, chosen: impl Into<SharedString>) -> impl IntoElement {
    let region = div().absolute().size_0().overflow_hidden();
    region.child(LiveRegion::new(id, chosen))
}

/// A list whose rows are chosen with the keys while the focus stays elsewhere.
pub(crate) fn list<E: StatefulInteractiveElement>(element: E, label: impl Into<SharedString>) -> E {
    element.role(Role::ListBox).aria_label(label)
}

pub(crate) fn row<E: StatefulInteractiveElement>(
    element: E,
    label: impl Into<SharedString>,
    is_chosen: bool,
) -> E {
    let element = element
        .role(Role::ListBoxOption)
        .aria_label(label)
        .aria_selected(is_chosen);
    if is_chosen {
        element.aria_active_descendant()
    } else {
        element
    }
}

/// The text of a state as every view of the editor shows it: all of the room, and no frame of its own.
pub(crate) fn bare(state: &Entity<EditorState>, read_only: bool) -> Editor {
    Editor::new(state)
        .h_full()
        .appearance(false)
        .bordered(false)
        .readonly(read_only)
}
