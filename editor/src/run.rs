//! What a host needs for its buttons, menus and status line.

use crate::{
    keys,
    view::{CodeEditor, EditorEvent},
};
use gpui::{App, Context, Focusable as _, Window, actions};
use gpui_component::input::RopeExt as _;

actions!(onnode_run, [TellSearched]);

/// Both from 0. The column counts characters, not UTF-16 units, as the field of Ctrl+G does from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineColumn {
    pub line: usize,
    pub column: usize,
}

impl CodeEditor {
    /// Runs a command as its key would, and gives the editor the keyboard. The names are those of [`keys`](crate::keys()), and `find` and `replace`
    /// for the search. Returns false when there is no such command. True does not mean that it has done something: all of this happens after this update, and an
    /// editor that is not drawn or only to be read does not carry out every command. A letter that is being composed is finished before.
    pub fn run(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(action) = keys::action(command) else {
            return false;
        };
        self.commit_composition(window, cx);
        let focus = self.focus_handle(cx);
        let is_step = matches!(
            command,
            "find-next" | "find-previous" | "replace-next" | "replace-all"
        );
        // Windows still has something to say about the letter, and that is not for a field that opens.
        cx.spawn_in(window, async move |editor, cx| {
            _ = cx.update(|window, cx| {
                // Whoever steps through the matches from the field of the search stays in it. Only an action can tell whose field it is.
                _ = editor.update(cx, |editor, _| editor.is_searched = false);
                if is_step && let Some(focused) = window.focused(cx) {
                    focused.dispatch_action(&TellSearched, window, cx);
                }
                let is_searched = editor.read_with(cx, |editor, _| editor.is_searched);
                if !is_searched.unwrap_or(true) {
                    focus.focus(window, cx);
                }
                focus.dispatch_action(&*action, window, cx);
            });
        })
        .detach();
        true
    }

    /// The focus is somewhere in this editor. Whether it is in the field of the search is to be known.
    pub(crate) fn tell_searched(
        &mut self,
        _: &TellSearched,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // There are other fields too, such as that for a line.
        let contexts = window.context_stack();
        self.is_searched = self.state.read(cx).search_session().open
            && (contexts.iter()).any(|context| context.contains("SearchPanel"));
    }

    /// Where the caret is, also while a letter is being composed: behind it then. [`EditorEvent::CaretMoved`] tells when it is elsewhere.
    pub fn caret(&self, cx: &App) -> LineColumn {
        let state = self.state.read(cx);
        let place = state.text().offset_to_position(state.cursor());
        LineColumn {
            line: place.line as usize,
            column: place.character as usize,
        }
    }

    pub(crate) fn tell_caret(&mut self, cx: &mut Context<Self>) {
        let caret = self.caret(cx);
        if self.caret_told != caret {
            self.caret_told = caret;
            cx.emit(EditorEvent::CaretMoved(caret));
        }
    }
}
