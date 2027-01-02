//! The commands of the editor and what carries them out.

use crate::{blocks::Step, proposals::Propose, view::CodeEditor};
use gpui::{
    Action, Context, Div, InteractiveElement as _, MouseButton, MouseDownEvent, Window, actions,
};
use gpui_component::input::{
    Copy, CopyLineDown, CopyLineUp, Cut, DeleteLine, Enter, Escape, MoveLineDown, MoveLineUp,
    Paste, Redo, Replace, ReplaceAll, ReplaceNext, Search, ToggleComments, Undo,
};

actions!(
    onnode_editor,
    [
        FindNext,
        FindPrevious,
        GoToLine,
        Fold,
        Unfold,
        FoldAll,
        SelectAllMatches,
        UnfoldAll,
        Complete,
        NextProblem,
        PreviousProblem,
        ExpandSelection,
        ShrinkSelection,
        NextFunction,
        PreviousFunction,
        GoToSymbol,
        GoToBracket,
        ToggleBlockComment,
        FindReferences,
        Format,
        FormatSelection,
        ShowFixes,
        Rename,
        ToggleBreakpoint,
        ShowLenses,
        PeekDefinition,
        SelectBlockUp,
        SelectBlockDown,
        SelectBlockLeft,
        SelectBlockRight
    ]
);

/// Registers a handler that runs before the command itself, for each of them.
macro_rules! before_each {
    ($element:expr, $cx:expr, $handler:ident, [$($action:ty),* $(,)?]) => {
        $element$(.capture_action($cx.listener(Self::$handler::<$action>)))*
    };
}

impl CodeEditor {
    /// A field that opens while a letter is being composed would get what Windows still says about the letter, and a command would change the text
    /// under it. So they wait until it is finished.
    fn settle_first<A: Action + Clone>(
        &mut self,
        action: &A,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_composing(cx) {
            cx.stop_propagation();
            self.commit_composition(window, cx);
            let action = action.clone();
            cx.spawn_in(window, async move |_, cx| {
                _ = cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
            })
            .detach();
        }
    }

    /// While a letter is being composed these keys only take that letter back.
    fn cancel_first<A>(&mut self, _: &A, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            self.cancel_composition(window, cx);
            cx.stop_propagation();
        }
    }

    /// Puts the commands on the element that holds the text.
    pub(crate) fn with_commands(text: Div, cx: &mut Context<Self>) -> Div {
        let text = text
            .on_action(cx.listener(|editor, _: &FindNext, _, cx| editor.find(true, cx)))
            .on_action(cx.listener(|editor, _: &FindPrevious, _, cx| editor.find(false, cx)))
            .on_action(cx.listener(Self::go_to_line))
            .on_action(cx.listener(Self::tell_searched))
            .on_action(
                cx.listener(|editor, _: &ExpandSelection, _, cx| editor.expand_selection(cx)),
            )
            .on_action(
                cx.listener(|editor, _: &ShrinkSelection, _, cx| editor.shrink_selection(cx)),
            )
            .on_action(
                cx.listener(|editor, _: &NextFunction, _, cx| editor.go_to_function(true, cx)),
            )
            .on_action(
                cx.listener(|editor, _: &PreviousFunction, _, cx| editor.go_to_function(false, cx)),
            )
            .on_action(
                cx.listener(|editor, _: &GoToSymbol, window, cx| editor.open_symbols(window, cx)),
            )
            .on_action(
                cx.listener(|editor, _: &SelectBlockUp, _, cx| editor.select_block(Step::Up, cx)),
            )
            .on_action(
                cx.listener(|editor, _: &SelectBlockDown, _, cx| {
                    editor.select_block(Step::Down, cx)
                }),
            )
            .on_action(
                cx.listener(|editor, _: &SelectBlockLeft, _, cx| {
                    editor.select_block(Step::Left, cx)
                }),
            )
            .on_action(cx.listener(|editor, _: &SelectBlockRight, _, cx| {
                editor.select_block(Step::Right, cx)
            }))
            .on_action(cx.listener(|editor, _: &Format, window, cx| editor.format(window, cx)))
            .on_action(cx.listener(|editor, _: &FormatSelection, window, cx| {
                editor.format_selection(window, cx)
            }))
            .on_action(
                cx.listener(|editor, _: &ShowFixes, window, cx| editor.show_fixes(window, cx)),
            )
            .on_action(cx.listener(|editor, _: &Rename, window, cx| editor.rename(window, cx)))
            .on_action(cx.listener(|editor, _: &FindReferences, window, cx| {
                editor.find_references(window, cx)
            }))
            .on_action(cx.listener(|editor, _: &PeekDefinition, window, cx| {
                editor.peek_definition(window, cx)
            }))
            .on_action(cx.listener(|editor, _: &Complete, _, cx| editor.ask_completions(cx)))
            .on_action(cx.listener(|editor, _: &NextProblem, _, cx| editor.next_problem(true, cx)))
            .on_action(
                cx.listener(|editor, _: &PreviousProblem, _, cx| editor.next_problem(false, cx)),
            )
            .capture_action(cx.listener(Self::list_down))
            .capture_action(cx.listener(Self::list_up))
            .capture_action(cx.listener(Self::list_enter))
            .capture_action(cx.listener(Self::list_tab))
            .capture_action(cx.listener(Self::proposal_tab))
            .capture_action(cx.listener(Self::proposal_word))
            .capture_action(cx.listener(Self::proposal_escape))
            .on_action(cx.listener(|editor, _: &Propose, _, cx| editor.ask_proposal(cx)))
            .on_action(cx.listener(|editor, _: &ToggleBreakpoint, _, cx| {
                match editor.has_margin() {
                    true => editor.toggle_breakpoint(cx),
                    // The key may mean something to the host.
                    false => cx.propagate(),
                }
            }))
            .on_action(
                cx.listener(|editor, _: &ShowLenses, window, cx| editor.show_lenses(window, cx)),
            )
            .capture_action(cx.listener(Self::template_tab))
            .capture_action(cx.listener(Self::list_escape))
            .on_action(cx.listener(|editor, _: &Fold, _, cx| editor.fold(true, cx)))
            .on_action(cx.listener(|editor, _: &Unfold, _, cx| editor.fold(false, cx)))
            .on_action(cx.listener(|editor, _: &FoldAll, _, cx| editor.fold_all(true, cx)))
            .on_action(cx.listener(|editor, _: &UnfoldAll, _, cx| editor.fold_all(false, cx)))
            .on_action(cx.listener(|editor, _: &SelectAllMatches, window, cx| {
                editor.select_matches(window, cx)
            }))
            .capture_key_down(
                cx.listener(|editor, event, window, cx| editor.key_pressed(event, window, cx)),
            )
            // A click ends the letter where it is. The place clicked at is of the text as it is drawn, so the letter comes after.
            .capture_any_mouse_down(cx.listener(|editor, event: &MouseDownEvent, window, cx| {
                if editor.pressed_beside(false, event, window, cx) {
                    return;
                }
                if editor.is_composing(cx) {
                    // Only the left button puts the caret elsewhere.
                    let adds = event.modifiers.alt || event.button != MouseButton::Left;
                    cx.defer_in(window, move |editor, window, cx| {
                        editor.clicked(adds, window, cx)
                    });
                }
            }))
            .capture_action(
                cx.listener(|editor, _: &Paste, window, cx| editor.finish_places(window, cx)),
            )
            .capture_action(
                cx.listener(|editor, _: &Enter, window, cx| editor.finish_places(window, cx)),
            );
        // Before the commands themselves, which come below.
        let text = before_each!(
            text,
            cx,
            settle_first,
            [
                FoldAll,
                SelectAllMatches,
                UnfoldAll,
                Copy,
                Cut,
                Paste,
                GoToBracket,
                ToggleBlockComment,
                Search,
                Replace,
                GoToLine,
                ExpandSelection,
                ShrinkSelection,
                NextFunction,
                PreviousFunction,
                GoToSymbol,
                FindReferences,
                Format,
                FormatSelection,
                ShowFixes,
                Rename,
                ToggleBreakpoint,
                ShowLenses,
                PeekDefinition,
                MoveLineUp,
                MoveLineDown,
                CopyLineUp,
                CopyLineDown,
                DeleteLine,
                ToggleComments,
                SelectBlockUp,
                SelectBlockDown,
                SelectBlockLeft,
                SelectBlockRight,
                ReplaceNext,
                ReplaceAll,
                FindNext,
                FindPrevious,
            ]
        );
        text.capture_action(cx.listener(Self::copy))
            .capture_action(cx.listener(Self::cut))
            .on_action(cx.listener(|editor, _: &GoToBracket, _, cx| editor.go_to_bracket(cx)))
            .on_action(cx.listener(|editor, _: &ToggleBlockComment, window, cx| {
                editor.toggle_block_comment(window, cx)
            }))
            .capture_action(cx.listener(Self::toggle_comments))
            .capture_action(
                cx.listener(|editor, _: &ReplaceNext, window, cx| editor.replaces(window, cx)),
            )
            .capture_action(
                cx.listener(|editor, _: &ReplaceAll, window, cx| editor.replaces(window, cx)),
            )
            .capture_action(cx.listener(Self::cancel_first::<Escape>))
            .capture_action(cx.listener(Self::end_letter_in_field))
            .capture_action(cx.listener(Self::cancel_first::<Undo>))
            .capture_action(cx.listener(Self::cancel_first::<Redo>))
    }
}
