//! A code editor for GPUI that a host puts into its window.
//!
//! `EditorState` of gpui-component owns the text, the selections and the history; [`CodeEditor`] is the only way to it and keeps the rules of
//! docs/INTEGRATION.md. Call [`init`] once, and put the window's content into `gpui_component::Root`.

mod anchors;
#[cfg(test)]
mod anchors_tests;
mod asked;
mod beside;
#[cfg(test)]
mod beside_tests;
mod blocks;
#[cfg(test)]
mod blocks_tests;
mod brackets;
#[cfg(test)]
mod brackets_tests;
#[cfg(test)]
mod breakpoints_tests;
mod candidates;
mod changes;
#[cfg(test)]
mod changes_tests;
mod clipboard;
#[cfg(test)]
mod clipboard_tests;
mod commands;
mod comments;
#[cfg(test)]
mod comparison_tests;
#[cfg(test)]
mod composition_tests;
#[cfg(test)]
mod copying_tests;
mod diff;
#[cfg(test)]
mod diff_tests;
mod document;
#[cfg(test)]
mod document_tests;
#[cfg(test)]
mod editing_tests;
mod fixes;
#[cfg(test)]
mod fixes_tests;
mod folds;
#[cfg(test)]
mod folds_tests;
mod go_to_line;
#[cfg(test)]
mod helped_tests;
mod ime;
mod input;
mod keys;
#[cfg(test)]
mod keys_tests;
mod language;
#[cfg(test)]
mod language_tests;
#[cfg(test)]
mod large_tests;
mod lenses;
#[cfg(test)]
mod lenses_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod line_tests;
mod looks;
mod marks;
#[cfg(test)]
mod marks_tests;
mod meaning;
#[cfg(test)]
mod meaning_tests;
mod occurrences;
#[cfg(test)]
mod occurrences_tests;
mod parts;
#[cfg(test)]
mod parts_tests;
mod peek;
mod problem_popup;
#[cfg(test)]
mod problem_popup_tests;
mod problems;
mod proposals;
#[cfg(test)]
mod proposals_tests;
#[cfg(test)]
mod random_tests;
mod references;
mod rename;
#[cfg(test)]
mod rename_tests;
mod run;
#[cfg(test)]
mod run_tests;
mod search;
mod search_field;
mod search_marks;
#[cfg(test)]
mod search_marks_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod snippets_tests;
mod split;
#[cfg(test)]
mod split_tests;
mod structure;
#[cfg(test)]
mod structure_tests;
mod symbols;
mod templates;
#[cfg(test)]
mod templates_tests;
#[cfg(test)]
mod testing;
mod view;
mod wording;
mod wrap;
#[cfg(test)]
mod wrap_tests;

pub use beside::{Breakpoint, BreakpointState, LineValue, Running};
pub use changes::{
    ChangePreview, ChangeProblems, ChangeSet, DocumentChanges, PreviewEvent, apply_changes,
};
pub use diff::{Change, ChangeId, DiffEditor, DiffEvent, DiffLayout};
pub use document::{
    Document, DocumentKey, EditError, Language, LanguagePart, SaveState, Snapshot, TextEdit,
    Utf16Range, Version,
};
pub use fixes::{Command, Failure};
pub use keys::{CommandKeys, KeyProblem, KeySettings, keys, set_keys};
pub use language::{
    Answer, Completion, CompletionKind, CompletionTrigger, Conflict, Fix, FixChanges, Highlight,
    Hint, HintKind, Hover, LanguageHost, Location, Parameter, Peek, Proposal, Reference, Rename,
    Renamed, Request, Signature, SignatureHelp, Token, TokenKind,
};
pub use lenses::Lens;
pub use looks::EditorFont;
pub use marks::MarkId;
pub use problems::{Diagnostic, Severity};
pub use run::LineColumn;
pub use split::{Pane, SplitDirection, SplitEditor};
pub use templates::Template;
pub use view::{CodeEditor, EditorEvent};

pub fn init(cx: &mut gpui::App) {
    if keys::init_library(cx) {
        keys::init(cx);
        view::init(cx);
        references::init(cx);
    }
}
