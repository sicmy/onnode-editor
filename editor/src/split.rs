//! One text in two panes. The editor stays the only owner of the text and its history. The pane without it shows a copy that is only to be read and
//! follows; when the user goes there, the two change places, and each pane keeps its selections, its folds and what is seen in it.

use crate::{
    document::{DocumentKey, Version, lf},
    marks::{carried, depth, differences},
    view::{CodeEditor, EditorEvent},
};
use gpui::{
    App, AppContext as _, Context, Entity, EntityInputHandler as _, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseUpEvent, ParentElement as _, Pixels,
    Point, Render, Styled as _, Window, actions, canvas, div,
};
use gpui_component::{
    ActiveTheme as _,
    input::{
        Editor, EditorState, LineDecorationCollection, OverviewRulerDecorationCollection,
        RopeExt as _, TextDecorationCollection,
    },
};
use std::ops::Range;

actions!(onnode_split, [ToggleSplit, TurnSplit, OtherPane]);

pub(crate) const CONTEXT: &str = "OnnodeSplit";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitDirection {
    #[default]
    LeftRight,
    TopBottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    First,
    Second,
}

pub struct SplitEditor {
    editor: Entity<CodeEditor>,
    /// Where the editor is.
    active: Pane,
    direction: SplitDirection,
    /// The mouse went down in the copy and is not up again.
    is_pressed: bool,
    /// In the copy.
    pointer_inside: crate::problem_popup::PointerInside,
    /// The text that the copy has.
    has: (DocumentKey, Version),
}

/// What the pane without the editor shows. Nothing is ever taken from its text.
pub(crate) struct Copied {
    pub(crate) state: Entity<EditorState>,
    pub(crate) colours: Option<TextDecorationCollection>,
    pub(crate) marks: Option<OverviewRulerDecorationCollection>,
    pub(crate) matches: crate::search_marks::SearchMarks,
    pub(crate) decorated: Option<LineDecorationCollection>,
}

/// What a pane has for itself.
struct Sight {
    places: Vec<(Range<usize>, bool)>,
    /// The first lines of what is folded.
    folds: Vec<usize>,
    scroll: Point<Pixels>,
}

fn sight(state: &EditorState) -> Sight {
    let folds = state.display_map().folded_ranges().iter();
    Sight {
        places: state.selections(),
        folds: folds.map(|fold| fold.start_line).collect(),
        scroll: state.scroll_offset(),
    }
}

fn show(state: &mut EditorState, sight: Sight, cx: &mut Context<EditorState>) {
    let folded = state.display_map().folded_ranges().iter();
    let folded: Vec<_> = folded.map(|fold| fold.start_line).collect();
    for line in folded.iter().filter(|line| !sight.folds.contains(line)) {
        state.set_folded(*line, false, cx);
    }
    let mut later = Vec::new();
    for line in sight.folds {
        if !folded.contains(&line) && !state.set_folded(line, true, cx) {
            later.push(line);
        }
    }
    // The text has not been analysed yet.
    if !later.is_empty() {
        state.set_initial_folded_lines(later, cx);
    }
    state.set_selections(sight.places, cx);
    // The selections scroll too.
    state.set_scroll_offset(sight.scroll, cx);
}

impl SplitEditor {
    /// The editor alone, until it is [`split`](Self::split).
    pub fn new(editor: Entity<CodeEditor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe_in(&editor, window, |split, _, event, window, cx| {
            if matches!(event, EditorEvent::Edited(_)) {
                split.follow(window, cx);
            }
        })
        .detach();
        // An edit in the update of another one is told of later than its event.
        let state = editor.read(cx).state.clone();
        cx.observe_in(&state, window, |split, _, window, cx| {
            split.follow(window, cx)
        })
        .detach();
        cx.observe_in(&editor, window, |split, editor, window, cx| {
            let editor = editor.read(cx);
            if editor.is_compared {
                // A comparison moves the lines and scrolls by itself.
                split.unsplit(cx);
            } else if split.has.0 != editor.key {
                split.reopen(window, cx);
            }
        })
        .detach();
        cx.on_release(|split, cx| {
            split.editor.update(cx, |editor, cx| editor.drop_copy(cx));
        })
        .detach();
        let shown = editor.read(cx);
        let has = (shown.key.clone(), shown.version);
        Self {
            editor,
            active: Pane::default(),
            direction: SplitDirection::default(),
            is_pressed: false,
            pointer_inside: Default::default(),
            has,
        }
    }

    pub fn editor(&self) -> &Entity<CodeEditor> {
        &self.editor
    }

    pub fn is_split(&self, cx: &App) -> bool {
        self.editor.read(cx).copy.is_some()
    }

    pub(crate) fn copy(&self, cx: &App) -> Option<Entity<EditorState>> {
        let copy = self.editor.read(cx).copy.as_ref();
        copy.map(|copy| copy.state.clone())
    }

    /// Where the user works, also while the focus is elsewhere.
    pub fn active_pane(&self) -> Pane {
        self.active
    }

    pub fn direction(&self) -> SplitDirection {
        self.direction
    }

    pub fn set_direction(&mut self, direction: SplitDirection, cx: &mut Context<Self>) {
        if self.direction != direction {
            self.direction = direction;
            cx.notify();
        }
    }

    /// A second pane that shows at first what the editor shows. The user stays in the first one. Returns false, and does nothing, while the editor is
    /// compared with another text.
    pub fn split(
        &mut self,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.editor.read(cx).is_compared {
            return false;
        }
        self.set_direction(direction, cx);
        if !self.is_split(cx) {
            self.active = Pane::First;
            // The copy has no letter that is still composed. When it ends, the carets come back that it was composed at.
            self.editor.update(cx, |editor, cx| {
                editor.commit_composition(window, cx);
                editor.sync(cx);
            });
            let seen = sight(self.editor.read(cx).state.read(cx));
            self.make_copy(seen, window, cx);
        }
        true
    }

    fn make_copy(&mut self, seen: Sight, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        self.has = (editor.key.clone(), editor.version);
        let (language, text) = (editor.language.name(), editor.settled.to_string());
        let tab = editor.state.read(cx).indent_tab_size();
        let wraps = editor.wrap.is_on;
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language)
                .active_line_only_when_focused(true)
                .soft_wrap(wraps);
            state.set_value(lf(&text), window, cx);
            // It keeps no history then.
            state.set_readonly(true, cx);
            state.set_tab_size(tab, cx);
            show(&mut state, seen, cx);
            state
        });
        self.editor.update(cx, |editor, cx| {
            // It has a search of its own.
            cx.observe(&state, |editor, _, cx| editor.mark_matches(cx))
                .detach();
            editor.copy = Some(Copied {
                state,
                colours: None,
                marks: None,
                matches: Default::default(),
                decorated: None,
            });
            if editor.is_decorated() {
                editor.decorate(cx);
            }
            editor.make_room(cx);
            // From here on, and not what the library has yet to tell of.
            editor.in_turn(cx, |marks| marks.missed = Some(Vec::new()));
            editor.show_problems(true, cx);
            editor.repeat_meaning(cx);
        });
        cx.notify();
    }

    /// Another text for the same document. Each pane stays where it is as far as the text goes.
    fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        self.has = (editor.key.clone(), editor.version);
        if let Some(copy) = self.copy(cx) {
            let mut seen = sight(copy.read(cx));
            // What is folded is not at these lines any more.
            seen.folds.clear();
            self.make_copy(seen, window, cx);
        }
    }

    /// Leaves the pane the user works in.
    pub fn unsplit(&mut self, cx: &mut Context<Self>) {
        if self.is_split(cx) {
            self.editor.update(cx, |editor, cx| editor.drop_copy(cx));
            self.active = Pane::First;
            self.is_pressed = false;
            cx.notify();
        }
    }

    /// Brings the copy up to the settled text. Its selections stay at their letters, and the first line that is seen stays where it is.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copy) = self.copy(cx) else {
            return;
        };
        let now = self.editor.read(cx);
        let now = (now.key.clone(), now.version);
        if now.0 != self.has.0 {
            return;
        }
        if now == self.has {
            // A letter that was put in its own place, or taken back, has moved nothing.
            self.editor.update(cx, |editor, _| {
                let is_told = editor.marks.is_of(&editor.settled);
                if let Some(missed) = editor.marks.missed.as_mut().filter(|_| is_told) {
                    missed.clear();
                }
            });
            return;
        }
        let told = self.editor.update(cx, |editor, _| {
            // Else there is more to come, and this is done then.
            let is_told = editor.marks.is_of(&editor.settled);
            let missed = editor.marks.missed.as_mut().filter(|_| is_told)?;
            Some((editor.settled.clone(), std::mem::take(missed)))
        });
        let Some((text, missed)) = told else {
            return;
        };
        self.has = now;
        copy.update(cx, |state, cx| {
            let edits = differences(state.text(), &text);
            let mut longer = 0isize;
            let edits: Vec<_> = (edits.into_iter())
                .map(|(old, new)| {
                    let start = old.start.strict_add_signed(longer);
                    longer += new as isize - old.len() as isize;
                    (old, text.slice(start..start + new).to_string())
                })
                .collect();
            let mut seen = sight(state);
            for (place, _) in &mut seen.places {
                *place = carried(place.clone(), &missed);
            }
            let top = state.visible_row_range().map_or(0, |lines| lines.start);
            let top = state.text().line_start_offset(top);
            seen.scroll.y += depth(state, top);
            state.replace_ranges(edits, window, cx);
            let top = carried(top..top, &missed).start;
            seen.scroll.y -= depth(state, top);
            state.set_selections(seen.places, cx);
            state.set_scroll_offset(seen.scroll, cx);
        });
        self.editor.update(cx, |editor, cx| {
            editor.draw_problems(&copy, cx);
            // They were set when the copy had the text from before.
            editor.mark_problems(cx);
        });
    }

    /// The user goes on in the other pane.
    pub fn activate(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_split(cx) || self.active == pane {
            return;
        }
        self.editor
            .update(cx, |editor, cx| editor.commit_composition(window, cx));
        let editor = self.editor.read(cx);
        if editor.marks.is_of(editor.state.read(cx).text()) {
            self.change_places(pane, window, cx);
        } else {
            // What was done to the text is told of at the end of the update.
            cx.defer_in(window, move |split, window, cx| {
                split.change_places(pane, window, cx)
            });
        }
    }

    fn change_places(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copy) = self.copy(cx).filter(|_| self.active != pane) else {
            return;
        };
        self.editor.update(cx, |editor, cx| editor.sync(cx));
        self.follow(window, cx);
        let editor = self.editor.read(cx);
        if self.has != (editor.key.clone(), editor.version) || editor.is_composing(cx) {
            return;
        }
        let state = editor.state.clone();
        let is_here =
            state.focus_handle(cx).is_focused(window) || copy.focus_handle(cx).is_focused(window);
        let (own, other) = (sight(state.read(cx)), sight(copy.read(cx)));
        state.update(cx, |state, cx| show(state, other, cx));
        copy.update(cx, |state, cx| show(state, own, cx));
        self.active = pane;
        self.editor.update(cx, |editor, cx| editor.pane_changed(cx));
        if is_here {
            self.editor.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn other(&self) -> Pane {
        match self.active {
            Pane::First => Pane::Second,
            Pane::Second => Pane::First,
        }
    }

    /// The copy has selected what the user wanted by itself, and the rest is for the editor. A press that did not take the focus was for something else,
    /// such as the scrollbar.
    fn released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.is_pressed) && self.has_focus_in_copy(window, cx) {
            self.activate(self.other(), window, cx);
        }
    }

    fn has_focus_in_copy(&self, window: &Window, cx: &App) -> bool {
        (self.copy(cx)).is_some_and(|copy| copy.focus_handle(cx).is_focused(window))
    }

    /// Before the button is up, or when something else than the mouse has given the copy the focus. It would do nothing with the key.
    fn key_in_copy(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        const HELD: &[&str] = &["shift", "control", "alt", "platform", "function"];
        if !self.has_focus_in_copy(window, cx) || HELD.contains(&event.keystroke.key.as_str()) {
            return;
        }
        cx.stop_propagation();
        self.is_pressed = false;
        self.activate(self.other(), window, cx);
        let stroke = event.keystroke.clone();
        cx.defer_in(window, move |split, window, cx| {
            let held = stroke.modifiers;
            let is_command = held.control || held.alt || held.platform;
            match &stroke.key_char {
                // GPUI would still give it to the copy, which was drawn last with the focus.
                // Enter and Tab have one too.
                Some(letter) if !is_command && !letter.contains(char::is_control) => {
                    split.editor.update(cx, |editor, cx| {
                        editor.replace_text_in_range(None, letter, window, cx)
                    })
                }
                _ => window.defer(cx, move |window, cx| {
                    window.dispatch_keystroke(stroke, cx);
                }),
            }
        });
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.is_split(cx) {
            true => self.unsplit(cx),
            false => _ = self.split(self.direction, window, cx),
        }
        self.editor.focus_handle(cx).focus(window, cx);
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        let direction = match self.direction {
            SplitDirection::LeftRight => SplitDirection::TopBottom,
            SplitDirection::TopBottom => SplitDirection::LeftRight,
        };
        self.set_direction(direction, cx);
    }

    fn go_to_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(self.other(), window, cx);
        self.editor.focus_handle(cx).focus(window, cx);
    }
}

impl CodeEditor {
    /// All that shows the text.
    pub(crate) fn shown(&self) -> Vec<Entity<EditorState>> {
        let copy = self.copy.as_ref().map(|copy| copy.state.clone());
        [self.state.clone()].into_iter().chain(copy).collect()
    }

    fn drop_copy(&mut self, cx: &mut Context<Self>) {
        self.copy = None;
        self.in_turn(cx, |marks| marks.missed = None);
    }

    /// The user works elsewhere in the text now, even if it is the same place: what was asked for the other one is not for this one.
    fn pane_changed(&mut self, cx: &mut Context<Self>) {
        self.moves += 1;
        self.search.found = None;
        self.drop_questions(cx);
        self.drop_references(cx);
        self.state.update(cx, |state, cx| {
            state.clear_diagnostic_popover(cx);
        });
        self.sync(cx);
    }
}

impl Render for SplitEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.editor.clone());
        let panes = div()
            .relative()
            .size_full()
            .flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(|split, _: &ToggleSplit, window, cx| split.toggle(window, cx)))
            .on_action(cx.listener(|split, _: &TurnSplit, _, cx| split.turn(cx)))
            .on_action(
                cx.listener(|split, _: &OtherPane, window, cx| split.go_to_other(window, cx)),
            );
        let Some(copy) = self.copy(cx) else {
            return panes.child(editor);
        };
        let font = self.editor.read(cx).font.clone();
        let copy = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .capture_any_mouse_down(cx.listener(|split, event, window, cx| {
                let editor = split.editor.clone();
                if editor.update(cx, |editor, cx| {
                    editor.pressed_beside(true, event, window, cx)
                }) {
                    return;
                }
                split.is_pressed = true;
                // The place clicked at is of the text without the letter, and is carried over it.
                split
                    .editor
                    .update(cx, |editor, cx| editor.commit_composition(window, cx));
            }))
            .capture_key_down(cx.listener(Self::key_in_copy))
            .child(
                font.on(Editor::new(&copy))
                    .aria_label(crate::wording::wording().other_pane())
                    .context_menu(|menu, _, _| menu)
                    .tab_index(-1)
                    .h_full()
                    .appearance(false)
                    .bordered(false)
                    .readonly(true),
            )
            .child(crate::view::text_pointer(&copy))
            .child(crate::problem_popup::watch(&copy, &self.pointer_inside))
            .children(
                self.editor
                    .update(cx, |editor, cx| editor.render_beside(true, cx)),
            );
        // The button may come up anywhere.
        let released = {
            let split = cx.weak_entity();
            let paint = move |_, _, window: &mut Window, _: &mut App| {
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let split = split.clone();
                        window.defer(cx, move |window, cx| {
                            _ = split.update(cx, |split, cx| split.released(window, cx));
                        });
                    }
                });
            };
            canvas(|_, _, _| (), paint).absolute().size_0()
        };
        let is_row = self.direction == SplitDirection::LeftRight;
        let line = div().flex_none().bg(cx.theme().border);
        let (panes, line) = match is_row {
            true => (panes.flex_row(), line.w_px().h_full()),
            false => (panes.flex_col(), line.h_px().w_full()),
        };
        let panes = match self.active {
            Pane::First => panes.child(editor).child(line).child(copy),
            Pane::Second => panes.child(copy).child(line).child(editor),
        };
        panes.child(released)
    }
}
