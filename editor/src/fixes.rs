//! What the host changes for the user: the layout of the text, and what it knows to mend. The host says what to change; that it is done as one
//! step, or not at all, and that nobody loses their place is up to the editor.

use crate::{
    changes::ChangeSet,
    document::*,
    language::{Fix, FixChanges, PATIENCE},
    marks::{Pieces, pieces},
    parts::Parts,
    references::{Close, Down, Take, Up},
    view::{CodeEditor, EditorEvent, bytes},
};
use gpui::{
    AnyWindowHandle, AppContext as _, Context, FocusHandle, Focusable as _, FutureExt as _,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, ScrollStrategy,
    Styled as _, Subscription, UniformListScrollHandle, Window, div, prelude::FluentBuilder as _,
    px, uniform_list,
};
use gpui_component::{ActiveTheme as _, input::Rope};
use std::{collections::HashMap, ops::Range};

pub(crate) const CONTEXT: &str = "OnnodeFixes";
const ROW: f32 = 24.;
const ROWS: usize = 8;

/// What the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Format,
    FormatSelection,
    Fix,
    Rename,
    ToggleComments,
}

/// Why nothing was changed. That there is nothing to change is no failure, and neither is an answer that the user no longer waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    NothingSelected,
    TimedOut,
    /// In the words of the host.
    Host(String),
    /// The host wants to change something outside the selection.
    OutsideSelection,
    /// There is nothing at the caret that can get another name.
    NoName,
    /// The host wants to change other places than those it has named, or not all of them.
    OtherPlaces,
    /// The edits of the host do not fit the text, or it is only to be read.
    Edit(EditError),
}

/// What a fix does when it is taken.
pub(crate) enum Taken {
    Change(Pieces),
    Propose(ChangeSet),
    /// The number of the lens. The same list serves for these.
    Lens(usize),
}

pub(crate) struct Fixes {
    window: AnyWindowHandle,
    focus: FocusHandle,
    title: String,
    /// It is of lenses, also when it says that there are none.
    pub(crate) of_lenses: bool,
    pub(crate) found: Vec<(String, Result<Taken, EditError>)>,
    pub(crate) chosen: usize,
    scroll: UniformListScrollHandle,
    _left: Subscription,
}

/// The edits in bytes and in the order of the text. All of them fit it, or it is an error. Insertions at one place stay in the order given.
pub(crate) fn fitting(text: &Rope, edits: &[TextEdit]) -> Result<Pieces, EditError> {
    let mut changes = Vec::with_capacity(edits.len());
    for edit in edits {
        changes.push((bytes(text, &edit.range)?, lf(&edit.text)));
    }
    // Before they are cut down: what is left of two neighbours can be at one place.
    changes.sort_by_key(|(range, _)| (range.start, range.end));
    if (changes.windows(2)).any(|pair| pair[0].0.end > pair[1].0.start) {
        return Err(EditError::Overlapping);
    }
    Ok(changes)
}

/// Deletions that touch as one. Done one after the other, the line break between them could go first, and its line would seem to live on. Others
/// stay as they are: the place between them is one for a caret, and which lines they mean is only clear while they are apart.
pub(crate) fn joined(changes: Pieces) -> Pieces {
    let mut whole: Pieces = Vec::with_capacity(changes.len());
    for (range, new) in changes {
        match whole.last_mut() {
            Some((last, text)) if last.end == range.start && text.is_empty() && new.is_empty() => {
                last.end = range.end;
            }
            _ => whole.push((range, new)),
        }
    }
    whole
}

/// Of the edits in an answer to a question about `about`.
fn reduced(
    parts: &Parts,
    about: Option<&Utf16Range>,
    edits: &[TextEdit],
) -> Result<Pieces, EditError> {
    let changes = joined(fitting(&parts.text, edits)?);
    if !edits.iter().all(|edit| parts.allows(about, &edit.range)) {
        return Err(EditError::OutsidePart);
    }
    Ok(pieces(&parts.text, changes))
}

/// Tells where places are after the changes. There can be many thousands of both.
struct Carrier<'a> {
    /// From the first place to the last, each with what the ones before it have taken away and brought.
    changes: Vec<(&'a Range<usize>, &'a str, usize, usize)>,
}

impl<'a> Carrier<'a> {
    fn new(changes: &'a Pieces) -> Self {
        let mut changes: Vec<_> = (changes.iter())
            .map(|(old, new)| (old, new.as_str(), 0, 0))
            .collect();
        changes.sort_by_key(|(old, ..)| (old.start, old.end));
        let (mut gone, mut come) = (0, 0);
        for (old, new, gone_before, come_before) in &mut changes {
            (*gone_before, *come_before) = (gone, come);
            gone += old.len();
            come += new.len();
        }
        Self { changes }
    }

    /// Where a place is after the changes. One within a piece that is replaced stays as far from its start. With `behind` it goes behind what is
    /// inserted right there.
    fn carried(&self, at: usize, behind: bool) -> usize {
        let is_before =
            |old: &Range<usize>| old.end < at || (old.end == at && (behind || !old.is_empty()));
        let next = self.changes.partition_point(|(old, ..)| is_before(old));
        if let Some((old, new, gone, come)) = self.changes.get(next)
            && old.start < at
        {
            let mut within = new.len().min(at - old.start);
            while !new.is_char_boundary(within) {
                within -= 1;
            }
            return old.start - gone + come + within;
        }
        match next.checked_sub(1).map(|last| &self.changes[last]) {
            Some((old, new, gone, come)) => at - gone - old.len() + come + new.len(),
            None => at,
        }
    }
}

impl CodeEditor {
    /// Has the host lay out the whole text.
    pub fn format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.format_range(Command::Format, None, window, cx);
    }

    /// Has the host lay out the active selection, and nothing beyond it.
    pub fn format_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection(cx);
        if range.is_empty() {
            self.fail(Command::FormatSelection, Failure::NothingSelected, cx);
        } else {
            self.format_range(Command::FormatSelection, Some(range), window, cx);
        }
    }

    pub(crate) fn fail(&mut self, command: Command, reason: Failure, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::CommandFailed { command, reason });
    }

    /// Whether the text may be changed now. An earlier question is dropped.
    pub(crate) fn may_change(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        if self.is_composing(cx) {
            return false;
        }
        self.sync(cx);
        self.drop_questions(cx);
        self.drop_references(cx);
        if self.read_only {
            self.fail(command, Failure::Edit(EditError::ReadOnly), cx);
        }
        !self.read_only
    }

    fn format_range(
        &mut self,
        command: Command,
        range: Option<Utf16Range>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_change(command, cx) {
            return;
        }
        let (at, asked) = (self.selection(cx).start, range.clone());
        let answer = self.ask(at, range.clone(), cx, |host, request, cx| {
            host.format(request, asked, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        let parts = self.parts.clone();
        self.questions.listing = Some(cx.spawn_in(window, async move |editor, cx| {
            let found = match answer.await {
                Err(_) => Err(Failure::TimedOut),
                Ok(Err(error)) => Err(Failure::Host(error)),
                Ok(Ok(edits)) => {
                    // To compare a large text takes a while.
                    let work = cx.background_spawn(async move {
                        let edits = edits.unwrap_or_default();
                        let is_within = |edit: &TextEdit, range: &Utf16Range| {
                            range.start <= edit.range.start && edit.range.end <= range.end
                        };
                        match &range {
                            Some(range) if !edits.iter().all(|edit| is_within(edit, range)) => {
                                Err(Failure::OutsideSelection)
                            }
                            _ => reduced(&parts, range.as_ref(), &edits).map_err(Failure::Edit),
                        }
                    });
                    work.await
                }
            };
            _ = editor.update_in(cx, |editor, window, cx| {
                // A change that nobody has told of yet drops the question here.
                editor.sync(cx);
                if editor.questions.listing.take().is_none() || editor.is_composing(cx) {
                    return;
                }
                match found {
                    Ok(changes) => editor.change(&changes, window, cx),
                    Err(reason) => editor.fail(command, reason, cx),
                }
            });
        }));
    }

    /// Asks the host what it can mend at the selection, and lists the answer.
    pub fn show_fixes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_change(Command::Fix, cx) {
            return;
        }
        let range = self.selection(cx);
        let asked = range.clone();
        let answer = self.ask(range.start, Some(range.clone()), cx, |host, request, cx| {
            host.fixes(request, asked, cx)
        });
        let Some(answer) = answer else {
            return;
        };
        let answer = answer.with_timeout(PATIENCE, cx.background_executor());
        let parts = self.parts.clone();
        let (key, version) = (self.key.clone(), self.version);
        self.questions.listing = Some(cx.spawn_in(window, async move |editor, cx| {
            let found = match answer.await {
                Err(_) => Err(Failure::TimedOut),
                Ok(Err(error)) => Err(Failure::Host(error)),
                Ok(Ok(fixes)) => {
                    let work = cx.background_spawn(async move {
                        let fixes = fixes.unwrap_or_default();
                        let chosen = fixes.iter().position(|fix| fix.is_preferred);
                        let reduced = |edits: &[TextEdit]| reduced(&parts, Some(&range), edits);
                        let found = fixes.into_iter().map(|Fix { title, changes, .. }| {
                            let taken = match changes {
                                FixChanges::Here(edits) => reduced(&edits).map(Taken::Change),
                                FixChanges::Proposed(set) => set
                                    .own(&key, version)
                                    .and_then(|own| reduced(&own.edits))
                                    .map(|_| Taken::Propose(set)),
                            };
                            (title, taken)
                        });
                        (found.collect::<Vec<_>>(), chosen.unwrap_or(0))
                    });
                    Ok(work.await)
                }
            };
            _ = editor.update_in(cx, |editor, window, cx| {
                editor.sync(cx);
                if editor.questions.listing.take().is_none() || editor.is_composing(cx) {
                    return;
                }
                match found {
                    Ok((found, chosen)) => {
                        let title = crate::wording::wording().fixes(found.len());
                        editor.list_fixes(title, found, chosen, window, cx)
                    }
                    Err(reason) => editor.fail(Command::Fix, reason, cx),
                }
            });
        }));
    }

    /// Changes the text in one step of the history. The carets and what is seen stay with the text around them, also after undo and redo.
    pub(crate) fn change(&mut self, changes: &Pieces, window: &mut Window, cx: &mut Context<Self>) {
        self.change_within(changes, &[], window, cx);
    }

    /// As `change`, and the carets that stand at one of the places `within` go back by so many bytes, into what comes there.
    pub(crate) fn change_within(
        &mut self,
        changes: &Pieces,
        within: &[(usize, usize)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if changes.is_empty() {
            return;
        }
        let sight = self.sight(cx);
        let before = self.state.read(cx).text().clone();
        let carrier = Carrier::new(changes);
        let within: HashMap<usize, usize> = within.iter().copied().collect();
        self.state.update(cx, |state, cx| {
            let places = state.selections().into_iter().map(|(range, reversed)| {
                let start = carrier.carried(range.start, true);
                let end = carrier.carried(range.end, range.is_empty());
                let back = within.get(&range.start).filter(|_| range.is_empty());
                if let Some(back) = back {
                    return (start - back..start - back, false);
                }
                (start..end.max(start), reversed)
            });
            let places = places.collect();
            state.begin_undo_group();
            state.replace_ranges(changes.iter().cloned(), window, cx);
            // The library leaves a caret at every edit.
            state.set_selections(places, cx);
            state.end_undo_group();
        });
        let edits = changes.iter().map(|(old, new)| (old.clone(), new.len()));
        self.foresee(&before, edits.collect(), cx);
        self.sync(cx);
        self.show_sight(sight, cx);
    }

    pub(crate) fn list_fixes(
        &mut self,
        title: String,
        found: Vec<(String, Result<Taken, EditError>)>,
        chosen: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        // This is told while GPUI draws, when nothing may be changed that is drawn.
        let left = cx.on_blur(&focus, window, |_, window, cx| {
            cx.defer_in(window, |editor, _, cx| editor.drop_fixes(cx));
        });
        focus.focus(window, cx);
        let scroll = UniformListScrollHandle::default();
        scroll.scroll_to_item(chosen, ScrollStrategy::Nearest);
        self.fixes = Some(Fixes {
            window: window.window_handle(),
            focus,
            title,
            of_lenses: false,
            found,
            chosen,
            scroll,
            _left: left,
        });
        cx.notify();
    }

    /// The list is of another text or place, or nobody looks at it any more.
    pub(crate) fn drop_fixes(&mut self, cx: &mut Context<Self>) {
        if let Some(fixes) = self.fixes.take() {
            self.focus_text_after(fixes.window, fixes.focus, cx);
            cx.notify();
        }
    }

    fn choose_fix(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(fixes) = &mut self.fixes
            && !fixes.found.is_empty()
        {
            let count = fixes.found.len() as isize;
            fixes.chosen = (fixes.chosen as isize + step).rem_euclid(count) as usize;
            fixes
                .scroll
                .scroll_to_item(fixes.chosen, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn take_fix(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A change of the text or the caret takes the list away here.
        self.sync(cx);
        let fix = self
            .fixes
            .as_mut()
            .and_then(|fixes| (row < fixes.found.len()).then(|| fixes.found.swap_remove(row).1));
        self.close_fixes(window, cx);
        match fix {
            Some(_) if self.is_composing(cx) => {}
            Some(Ok(Taken::Change(changes))) => self.change(&changes, window, cx),
            Some(Ok(Taken::Propose(set))) => cx.emit(EditorEvent::ChangesProposed(set)),
            Some(Ok(Taken::Lens(index))) => self.take_lens(index, cx),
            Some(Err(error)) => self.fail(Command::Fix, Failure::Edit(error), cx),
            None => {}
        }
    }

    fn close_fixes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_fixes(cx);
        self.focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn render_fixes(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let fixes = self.fixes.as_ref()?;
        let count = fixes.found.len();
        let title = fixes.title.clone();
        let editor = cx.entity();
        let rows = uniform_list("fixes", count, move |shown: Range<usize>, _, cx| {
            let Some(fixes) = &editor.read(cx).fixes else {
                return Vec::new();
            };
            let rows = shown.filter_map(|row| {
                let (title, _) = fixes.found.get(row)?;
                let editor = editor.clone();
                Some(
                    crate::looks::row(div().id(row), title.clone(), row == fixes.chosen)
                        .w_full()
                        .h(px(ROW))
                        .px_2()
                        .flex()
                        .items_center()
                        .when(row == fixes.chosen, |line| {
                            line.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .child(div().min_w_0().truncate().child(title.clone()))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            editor.update(cx, |editor, cx| editor.take_fix(row, window, cx));
                        }),
                )
            });
            rows.collect()
        });
        let list = div().id("fixes-list");
        Some(
            crate::looks::list(list, title.clone())
                .key_context(CONTEXT)
                .track_focus(&fixes.focus)
                .absolute()
                .bottom_1()
                .left_4()
                .right_4()
                .occlude()
                .text_sm()
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .border_1()
                .border_color(cx.theme().border)
                .on_action(cx.listener(|editor, _: &Down, _, cx| editor.choose_fix(1, cx)))
                .on_action(cx.listener(|editor, _: &Up, _, cx| editor.choose_fix(-1, cx)))
                .on_action(cx.listener(|editor, _: &Take, window, cx| {
                    let chosen = editor.fixes.as_ref().map_or(0, |list| list.chosen);
                    editor.take_fix(chosen, window, cx);
                }))
                .on_action(
                    cx.listener(|editor, _: &Close, window, cx| editor.close_fixes(window, cx)),
                )
                .child(
                    div()
                        .px_2()
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
                .child(
                    rows.track_scroll(&fixes.scroll)
                        .w_full()
                        .h(px(ROW * count.min(ROWS) as f32)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_carried_by_the_changes_around_it() {
        let changes = vec![
            (0..0, "ab".to_string()),
            (4..6, "가".into()),
            (8..8, "x".into()),
        ];
        for (at, behind, expected) in [
            (0, true, 2),
            (0, false, 0),
            (4, true, 6),
            // Within a letter there is no place.
            (5, true, 6),
            (6, true, 9),
            (8, false, 11),
            (8, true, 12),
            (9, true, 13),
        ] {
            assert_eq!(
                Carrier::new(&changes).carried(at, behind),
                expected,
                "{at} {behind}"
            );
        }
    }

    fn plain(text: &str) -> Parts {
        Parts::new(Language::Plain, text.into())
    }

    #[test]
    fn edits_are_cut_down_or_turned_down() {
        let edit = |range, text: &str| TextEdit {
            range,
            text: text.into(),
        };
        let text = "a=1;\n가 = 😀;\n b=2;\n";
        let whole = 0..text.encode_utf16().count();
        let laid = "a = 1;\r\n가 = 😀;\r\nb = 2;\r\n";
        let changes = reduced(&plain(text), None, &[edit(whole.clone(), laid)]).unwrap();
        // The second line is not touched.
        assert!(
            changes
                .iter()
                .all(|(old, _)| old.end <= 5 || old.start >= 17)
        );
        let mut made = text.to_string();
        for (old, new) in changes.iter().rev() {
            made.replace_range(old.clone(), new);
        }
        assert_eq!(made, "a = 1;\n가 = 😀;\nb = 2;\n");
        assert_eq!(
            reduced(&plain(text), None, &[edit(whole, text)]),
            Ok(vec![])
        );
        for (edits, error) in [
            (
                vec![edit(0..2, "x"), edit(1..3, "y")],
                EditError::Overlapping,
            ),
            (
                vec![edit(0..1, "x"), edit(10..11, "y")],
                EditError::SplitsCharacter,
            ),
            (vec![edit(0..99, "x")], EditError::OutOfBounds),
        ] {
            assert_eq!(fitting(&text.into(), &edits), Err(error));
        }
    }
}
