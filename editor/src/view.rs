use crate::document::{
    Document, DocumentKey, EditError, Language, SaveState, Snapshot, TextEdit, Utf16Range, Version,
    is_same, lf,
};
use crate::{
    beside::Beside,
    blocks::{Block, Step},
    changes::ChangeSet,
    fixes::{Command, Failure, Fixes},
    go_to_line,
    input::Composition,
    language::{Location, Questions},
    lenses::Lenses,
    looks::EditorFont,
    marks::{MarkId, Marks},
    meaning::Meaning,
    parts::Parts,
    peek::Pane,
    problem_popup,
    problems::Problems,
    proposals::{Proposals, Propose},
    references::References,
    rename::Renaming,
    run::LineColumn,
    split::Copied,
    structure::Structure,
    symbols::Symbols,
    templates::Template,
    wrap::Wrap,
};
use gpui::{
    Action, App, AppContext as _, Bounds, Context, CursorStyle, DispatchPhase, ElementInputHandler,
    Entity, EntityInputHandler as _, EventEmitter, FocusHandle, Focusable, Hitbox, HitboxBehavior,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, Styled as _, Window, actions, canvas, div, point,
    px,
};
use gpui_component::Theme;
use gpui_component::input::{
    AutoClosingPair, Copy, CopyLineDown, CopyLineUp, Cut, DeleteLine, Editor, EditorState, Enter,
    Escape, InputEditsEvent, InputEvent, InputState, MoveLineDown, MoveLineUp, Paste, Redo,
    Replace, ReplaceAll, ReplaceNext, Rope, RopeExt as _, Search, SyntaxContext, ToggleComments,
    Undo, language_config::LanguageConfig, set_language_config,
};
use std::{collections::BTreeSet, ops::Range, rc::Rc};

pub(crate) const CONTEXT: &str = "OnnodeEditor";
/// For keys that the library has a use for too: its context is the inner one and would win. The fields of the search are not meant.
pub(crate) const INNER: &str = "OnnodeEditor > Input && mode == editor";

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

pub(crate) fn init(cx: &mut App) {
    // The library does not know the template strings of these languages.
    for language in [Language::TypeScript, Language::JavaScript] {
        let mut config = LanguageConfig::default();
        let quote =
            AutoClosingPair::new("`", "`").not_in([SyntaxContext::String, SyntaxContext::Comment]);
        config
            .auto_closing_pairs
            .get_or_insert_default()
            .push(quote);
        set_language_config(language.name(), config, cx);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    /// The settled text is another one.
    Edited(Version),
    /// Whether the text differs from the saved one.
    ModifiedChanged(bool),
    /// The caret or the selection is elsewhere.
    SelectionChanged,
    /// The caret is at another place for a status line, also while a letter is being composed. [`SelectionChanged`](Self::SelectionChanged) waits
    /// for the end of that.
    CaretMoved(LineColumn),
    /// The user wants to see a place in another document.
    GoTo(Location),
    /// The user went elsewhere in this document with a command, and was here before. Moving the caret is no such thing.
    Jumped(MarkId),
    /// The user has chosen a change that is to be looked at before it is made, as with [`ChangePreview`](crate::ChangePreview). Nothing has changed
    /// yet, and nothing will if the host does nothing.
    ChangesProposed(ChangeSet),
    /// The user wants a breakpoint in this line, or none any more. Nothing is shown before [`CodeEditor::set_breakpoints`].
    BreakpointToggled { line: usize, version: Version },
    /// An edit has put breakpoints into other lines, or taken them away with their lines. Undoing it does not bring those back.
    BreakpointsMoved(Version),
    /// The user has chosen a [`Lens`](crate::Lens).
    LensTaken { id: String, version: Version },
    /// Nothing was changed, and the user should hear why.
    CommandFailed { command: Command, reason: Failure },
}

/// One view of one document.
pub struct CodeEditor {
    pub(crate) state: Entity<EditorState>,
    pub(crate) composition: Composition,
    pub(crate) questions: Questions,
    pub(crate) problems: Problems,
    pub(crate) matches: crate::search_marks::SearchMarks,
    pointer_inside: problem_popup::PointerInside,
    pub(crate) proposals: Proposals,
    pub(crate) meaning: Meaning,
    pub(crate) beside: Beside,
    pub(crate) lenses: Lenses,
    pub(crate) templates: Vec<Template>,
    pub(crate) font: EditorFont,
    pub(crate) wrap: Wrap,
    pub(crate) caret_told: LineColumn,
    /// The answer to the last question of `run`.
    pub(crate) is_searched: bool,
    pub(crate) block: Option<Block>,
    /// Counts the changes of the selection.
    pub(crate) moves: u64,
    pub(crate) key: DocumentKey,
    pub(crate) read_only: bool,
    pub(crate) language: Language,
    pub(crate) structure: Structure,
    pub(crate) symbols: Option<Symbols>,
    pub(crate) marks: Marks,
    pub(crate) references: Option<References>,
    pub(crate) fixes: Option<Fixes>,
    pub(crate) renaming: Option<Renaming>,
    pub(crate) pane: Option<Pane>,
    pub(crate) version: Version,
    /// The settled text that `version` stands for. A rope shares its nodes, so this is no second copy.
    pub(crate) settled: Rope,
    /// The scripts and styles in it.
    pub(crate) parts: Parts,
    pub(crate) saved: Rope,
    saved_version: Version,
    modified: bool,
    selected: Range<usize>,
    /// All selections with their directions.
    places: Vec<(Range<usize>, bool)>,
    /// The match an open search stands at, until the caret goes elsewhere.
    pub(crate) found: Option<Range<usize>>,
    at_match: Option<Range<usize>>,
    searching: bool,
    /// While a command or a button of the search runs. An edit then is a replacement.
    is_replacing: bool,
    pub(crate) search_field: Option<crate::search_field::SearchField>,
    going: Option<Entity<InputState>>,
    /// What the other pane of a split view shows.
    pub(crate) copy: Option<Copied>,
    /// A comparison has it. The lines are to stand level there, so nothing is folded.
    pub(crate) is_compared: bool,
    /// Whether the library was told that lines can be folded.
    pub(crate) is_foldable: bool,
}

impl EventEmitter<EditorEvent> for CodeEditor {}

impl Focusable for CodeEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl CodeEditor {
    pub fn new(document: Document, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let asked = Rc::new(crate::asked::Asked::new(cx.weak_entity()));
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(document.language.name())
                .soft_wrap(false);
            state.lsp_mut().document_highlight_provider = Some(asked);
            state.set_value(lf(&document.text), window, cx);
            state.set_readonly(document.read_only, cx);
            state
        });
        // Every change of the state notifies, also those that send no event, such as a composition the system has cancelled.
        cx.observe_in(&state, window, |editor, _, window, cx| {
            editor.end_composition(window, cx);
            editor.sync(cx);
            editor.mark_matches(cx);
            // The list is for what is being typed, and the message would lie over that.
            if editor.state.read(cx).completion_menu_state().open {
                problem_popup::close(&editor.state, cx);
            }
            editor.tell_caret(cx);
        })
        .detach();
        // GPUI tells of a lost focus while it draws, and a notification from there does not reach the observer. The event does.
        cx.subscribe_in(
            &state,
            window,
            |editor, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) {
                    editor.end_composition(window, cx);
                    editor.sync(cx);
                    editor.mark_matches(cx);
                    editor.drop_questions(cx);
                }
            },
        )
        .detach();
        cx.subscribe(&state, |editor, _, event: &InputEditsEvent, cx| {
            editor.marks.follow(event);
            editor.tell_lines(cx);
        })
        .detach();
        // The colours of the words are those of the theme.
        cx.observe_global::<Theme>(|editor, cx| {
            editor.mark_problems(cx);
            editor.mark_matches(cx);
            for state in editor.shown() {
                state.update(cx, |state, cx| state.refresh(cx));
            }
        })
        .detach();
        let settled = state.read(cx).text().clone();
        Self {
            state,
            composition: Composition::new(crate::ime::handle(window)),
            questions: Questions::default(),
            problems: Problems::default(),
            matches: Default::default(),
            pointer_inside: Default::default(),
            proposals: Proposals::default(),
            meaning: Meaning::default(),
            beside: Beside::default(),
            lenses: Lenses::default(),
            templates: Vec::new(),
            font: EditorFont::default(),
            wrap: Wrap::default(),
            caret_told: LineColumn::default(),
            is_searched: false,
            block: None,
            moves: 0,
            key: document.key,
            read_only: document.read_only,
            language: document.language,
            structure: Structure::default(),
            symbols: None,
            marks: Marks::new(settled.clone()),
            references: None,
            fixes: None,
            renaming: None,
            pane: None,
            version: Version::default(),
            saved: settled.clone(),
            parts: Parts::new(document.language, settled.clone()),
            settled,
            saved_version: Version::default(),
            modified: false,
            selected: 0..0,
            places: vec![(0..0, false)],
            found: None,
            at_match: None,
            searching: false,
            is_replacing: false,
            search_field: None,
            going: None,
            copy: None,
            is_compared: false,
            is_foldable: true,
        }
    }

    pub fn key(&self) -> &DocumentKey {
        &self.key
    }

    /// That of the last settled text.
    pub fn version(&self) -> Version {
        self.version
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        self.state.read(cx).is_composing()
    }

    /// The text and its version. Fails while a letter is being composed, for then neither is settled.
    pub fn snapshot(&mut self, cx: &mut Context<Self>) -> Result<Snapshot, EditError> {
        if self.is_composing(cx) {
            return Err(EditError::Composing);
        }
        self.sync(cx);
        Ok(Snapshot {
            key: self.key.clone(),
            version: self.version,
            text: self.settled.to_string(),
            parts: self.parts.clone(),
        })
    }

    /// Whether the text differs from the saved one. Undoing back to the saved text counts as unmodified.
    pub fn is_modified(&self) -> bool {
        self.modified
    }

    fn compare_saved(&mut self, cx: &mut Context<Self>) {
        let modified = !is_same(&self.settled, &self.saved);
        if modified != self.modified {
            self.modified = modified;
            cx.emit(EditorEvent::ModifiedChanged(modified));
        }
    }

    /// The host has saved this snapshot. What was typed since stays a change.
    pub fn mark_saved(
        &mut self,
        snapshot: &Snapshot,
        cx: &mut Context<Self>,
    ) -> Result<SaveState, EditError> {
        self.sync(cx);
        if snapshot.key != self.key || snapshot.version > self.version {
            return Err(EditError::Stale);
        }
        if snapshot.version < self.saved_version {
            return Ok(SaveState::Ignored);
        }
        self.saved_version = snapshot.version;
        // The one of the snapshot is a clone of ours, and those are compared at once. A host can have written another text into it.
        self.saved = match snapshot.parts.text == *snapshot.text.as_str() {
            true => snapshot.parts.text.clone(),
            false => Rope::from(snapshot.text.as_str()),
        };
        self.compare_saved(cx);
        // A letter that is being composed is more than was saved.
        let current = !self.modified && !self.is_composing(cx);
        Ok(if current {
            SaveState::Current
        } else {
            SaveState::Modified
        })
    }

    /// Another text for the same document from outside, such as a file that was changed. It counts as saved, begins a new history and keeps the
    /// caret as far as the text goes. Refused while the editor has something of its own.
    pub fn reload(
        &mut self,
        document: Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if self.is_composing(cx) {
            return Err(EditError::Composing);
        }
        self.sync(cx);
        if document.key.id != self.key.id || document.key.generation <= self.key.generation {
            return Err(EditError::Stale);
        }
        if self.modified {
            return Err(EditError::Unsaved);
        }
        let caret = self.selection(cx);
        self.state.update(cx, |state, cx| {
            let sight = state.scroll_offset();
            state.set_highlighter(document.language.name(), cx);
            state.set_value(lf(&document.text), window, cx);
            state.set_readonly(document.read_only, cx);
            // A place within a character goes to its beginning.
            let place = |at: usize| state.text().offset_utf16_to_offset(at);
            let range = place(caret.start)..place(caret.end);
            state.set_selected_range(range, cx);
            state.set_scroll_offset(sight, cx);
        });
        self.drop_questions(cx);
        self.key = document.key;
        self.read_only = document.read_only;
        self.language = document.language;
        self.drop_structure(cx);
        self.drop_references(cx);
        self.restart_marks(cx);
        // The library moves decorations along, even into another text.
        if let Some(colours) = &self.meaning.colours {
            colours.clear(cx);
        }
        self.watch_meaning(cx);
        self.version = Version::default();
        self.saved_version = Version::default();
        self.settled = self.state.read(cx).text().clone();
        self.parts = Parts::new(self.language, self.settled.clone());
        self.saved = self.settled.clone();
        self.drop_problems(true, cx);
        self.sync(cx);
        cx.notify();
        Ok(())
    }

    /// Takes the letter that is being composed as it is.
    pub fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            let start = self.replaced(None, window, cx).start;
            let letter = self.composition.letter.clone().unwrap_or_default();
            self.end_letter(start, &letter, window, cx, |state, window, cx| {
                state.unmark_text(window, cx)
            });
            self.end_composition(window, cx);
            self.sync(cx);
        }
    }

    /// Drops the letter that is being composed. A selection it was typed over stays deleted, and undo brings it back.
    pub fn cancel_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            // An empty composition is how the platforms report a cancelled one. `unmark_text` would keep the letter.
            let old = self.replaced(None, window, cx);
            self.follow_letter(old.clone(), "", cx);
            self.end_letter(old.start, "", window, cx, |state, window, cx| {
                state.replace_and_mark_text_in_range(None, "", None, window, cx);
                state.unmark_text(window, cx);
            });
            self.letter_ended(cx);
            self.follow_caret(cx);
            self.spread("", window, cx);
            self.end_composition(window, cx);
            self.sync(cx);
        }
    }

    pub fn selection(&self, cx: &App) -> Utf16Range {
        let state = self.state.read(cx);
        let range = state.selected_range();
        state.text().offset_to_offset_utf16(range.start)
            ..state.text().offset_to_offset_utf16(range.end)
    }

    pub fn select(&mut self, range: Utf16Range, cx: &mut Context<Self>) -> Result<(), EditError> {
        if self.is_composing(cx) {
            return Err(EditError::Composing);
        }
        let range = bytes(self.state.read(cx).text(), &range)?;
        self.state.update(cx, |state, cx| {
            reveal(state, &range, cx);
            state.set_selected_range(range, cx);
        });
        self.sync(cx);
        Ok(())
    }

    /// Edits of the host, as one step of the history. The ranges mean the text of `version`. All are applied or none.
    pub fn edit(
        &mut self,
        key: &DocumentKey,
        version: Version,
        edits: &[TextEdit],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Version, EditError> {
        self.check(key, version, cx)?;
        let changes = crate::fixes::joined(crate::fixes::fitting(&self.settled, edits)?);
        let before = self.settled.clone();
        let edits = changes.iter().map(|(old, new)| (old.clone(), new.len()));
        let edits = edits.collect();
        self.state
            .update(cx, |state, cx| state.replace_ranges(changes, window, cx));
        self.foresee(&before, edits, cx);
        self.sync(cx);
        Ok(self.version)
    }

    /// Puts a snippet in the place of a range, as one step of the history, and selects its first field. Tab and Shift+Tab go through the fields,
    /// `$0` is the last. The syntax is the one of the Language Server Protocol.
    pub fn insert_snippet(
        &mut self,
        key: &DocumentKey,
        version: Version,
        snippet: &TextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Version, EditError> {
        self.check(key, version, cx)?;
        let range = bytes(&self.settled, &snippet.range)?;
        self.snippet_begins();
        let before = self.settled.clone();
        self.state.update(cx, |state, cx| {
            crate::templates::put_snippet(state, range.clone(), snippet.text.clone(), window, cx)
        });
        let after = self.state.read(cx).text().len();
        let new = (after + range.len()).checked_sub(before.len());
        if let Some(new) = new {
            self.foresee(&before, vec![(range, new)], cx);
        }
        self.sync(cx);
        Ok(self.version)
    }

    /// Whether an edit made for this version may still be applied.
    pub(crate) fn check(
        &mut self,
        key: &DocumentKey,
        version: Version,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if self.is_composing(cx) {
            return Err(EditError::Composing);
        }
        self.sync(cx);
        if *key != self.key || version != self.version {
            return Err(EditError::Stale);
        }
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        Ok(())
    }

    /// Folds the innermost block around the caret, or opens what is folded at its line.
    fn fold(&mut self, fold: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let text = state.text();
            let line = text.offset_to_point(state.cursor()).row;
            if !fold {
                state.set_folded(line, false, cx);
                return;
            }
            let block = state
                .fold_candidates()
                .iter()
                .filter(|block| block.start_line <= line && line <= block.end_line);
            let Some(start) = block.map(|block| block.start_line).max() else {
                return;
            };
            state.set_folded(start, true, cx);
        });
    }

    /// Folds every block, so that only the outermost lines are left, or opens all.
    fn fold_all(&mut self, folds: bool, cx: &mut Context<Self>) {
        // The line of the caret stays where it is in the window, though many lines above it come or go. When it is not in sight, the first line that is.
        let state = self.state.read(cx);
        let scroll = state.scroll_offset();
        let height = state.line_height().unwrap_or_default();
        let shown = state
            .text_bounds()
            .map_or(px(0.), |bounds| bounds.size.height);
        let at = row_depth(state, state.cursor()) + scroll.y;
        let is_in_sight = at > -height && at < shown;
        let row = (-scroll.y / height.max(px(1.))).max(0.) as usize;
        let first = state.display_map().display_row_to_buffer_line(row);
        let first = state.text().line_start_offset(first);
        let first = (!is_in_sight).then(|| (first, row_depth(state, first) + scroll.y));
        self.state.update(cx, |state, cx| match folds {
            true => state.fold_all(cx),
            false => state.unfold_all(cx),
        });
        // No caret stays in a hidden line.
        self.sync(cx);
        self.state.update(cx, |state, cx| {
            let (byte, at) = first.unwrap_or((state.cursor(), at));
            let y = at - row_depth(state, byte);
            state.set_scroll_offset(point(scroll.x, y), cx);
        });
    }

    /// Brings the version and the selection up to the state and tells the host what is new.
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.is_composing() {
            return;
        }
        let edited = !is_same(state.text(), &self.settled);
        // Any of them, for the others can have gone where the first one has always been.
        let went = edited || state.selections() != self.places;
        self.state
            .update(cx, |state, cx| show_carets(state, went, cx));
        let selected = self.state.read(cx).selected_range();
        let places = self.state.read(cx).selections();
        let mut proposal = None;
        // The match that the search stood at is nothing to go back to when any of them went.
        if went && places != self.places {
            self.found = None;
        }
        if edited || places != self.places {
            self.places = places;
            proposal = self.follow_proposal(cx);
            self.moves += 1;
            self.drop_kept();
            self.drop_fixes(cx);
            self.drop_rename(cx);
            self.check_growth(cx);
            self.drop_questions(cx);
        }
        if edited {
            self.drop_problems(false, cx);
            self.drop_structure(cx);
            self.drop_references(cx);
        } else {
            self.show_problems(false, cx);
        }
        let state = self.state.read(cx);
        if edited {
            self.settled = state.text().clone();
            self.parts = Parts::new(self.language, self.settled.clone());
            self.version.0 += 1;
            self.drop_values();
            self.keep_proposal(proposal, cx);
            cx.emit(EditorEvent::Edited(self.version));
            self.compare_saved(cx);
        }
        if selected != self.selected {
            self.selected = selected;
            cx.emit(EditorEvent::SelectionChanged);
        }
        self.tell_caret(cx);
        if edited {
            self.tell_lines(cx);
        }
        self.follow_search(edited, cx);
        self.ask_meaning_due(cx);
        self.look_at_name(cx);
    }

    /// When the search is closed, the match it stood at is selected, as in Monaco. The library leaves the caret where the search began.
    fn follow_search(&mut self, edited: bool, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let session = state.search_session();
        let searching = session.is_active();
        if searching {
            let current = session_match(self.state.read(cx));
            if edited && !self.is_replacing {
                // Somebody types in the text, or the host changes it. The library begins at the first match again, and nobody has gone there.
                self.at_match = current;
                self.found = None;
            } else if current != self.at_match || (edited && self.is_replacing) {
                self.at_match = current.clone();
                if let Some(range) = &current {
                    self.state.update(cx, |state, cx| reveal(state, range, cx));
                }
                self.found = current;
            }
        } else if self.searching {
            self.at_match = None;
            if let Some(range) = self.found.take() {
                self.state.update(cx, |state, cx| {
                    reveal(state, &range, cx);
                    state.set_selected_range(range, cx);
                });
            }
        }
        self.searching = searching;
    }

    /// To be called just before something that can replace a match.
    fn replaces(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_replacing = true;
        cx.defer_in(window, |editor, _, cx| {
            editor.sync(cx);
            editor.is_replacing = false;
        });
    }

    /// The next match of the last search, selected. Opens the search when there was none.
    fn find(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let session = state.search_session();
            if session.is_active() && !session.query.is_empty() {
                // The open search goes along, so that it replaces the match that is selected here.
                let range = if forward {
                    state.next_search_match(cx)
                } else {
                    state.previous_search_match(cx)
                };
                if let Some(range) = range {
                    reveal(state, &range, cx);
                    state.set_selected_range(range, cx);
                }
                return;
            }
            if session.query.is_empty() {
                return state.open_search(false, cx);
            }
            // A closed search has the matches of an older text.
            let (query, case) = (session.query.clone(), session.case_insensitive);
            state.set_search_query(query, case, cx);
            let ranges = state.search_session().matcher.matched_ranges();
            let at = state.selected_range();
            let range = if forward {
                ranges
                    .iter()
                    .find(|range| range.start >= at.end && **range != at)
                    .or(ranges.first())
            } else {
                ranges
                    .iter()
                    .rev()
                    .find(|range| range.end <= at.start && **range != at)
                    .or(ranges.last())
            };
            let range = range.cloned();
            state.close_search(cx);
            if let Some(range) = range {
                reveal(state, &range, cx);
                state.set_selected_range(range, cx);
            }
        });
        self.sync(cx);
    }

    /// Selects all that the search finds, to be typed over at once. Where more than a match is selected, only what is found in there.
    fn select_matches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let session = state.search_session();
            let (query, case, active) = (
                session.query.clone(),
                session.case_insensitive,
                session.is_active(),
            );
            if query.is_empty() {
                return;
            }
            // A closed search has the matches of an older text, and an open one may not know of a letter that was just finished.
            state.set_search_query(query, case, cx);
            let found = state.search_session().matcher.matched_ranges();
            if !active {
                state.close_search(cx);
            }
            let chosen = state.selections().into_iter().map(|(range, _)| range);
            let mut within: Vec<_> = chosen.filter(|range| !range.is_empty()).collect();
            let is_match = |range: &Range<usize>| {
                let at = found.binary_search_by_key(&range.start, |found| found.start);
                at.is_ok_and(|at| found[at] == *range)
            };
            if within.iter().all(is_match) {
                within.clear();
            }
            within.sort_by_key(|range| range.start);
            let is_within = |found: &Range<usize>| {
                let next = within.partition_point(|range| range.end < found.end);
                let range = within.get(next);
                range.is_some_and(|range| range.start <= found.start)
            };
            let found = found
                .iter()
                .filter(|found| within.is_empty() || is_within(found));
            let places: Vec<_> = found.map(|found| (found.clone(), false)).collect();
            if !places.is_empty() {
                // Nobody has gone to the one the search is at, which is to take the place of these when it is closed.
                let current = session_match(state);
                self.at_match = current.filter(|_| active);
                state.set_selections(places, cx);
                state.focus(window, cx);
            }
        });
        self.sync(cx);
    }

    pub(crate) fn go_to(&mut self, place: Location, window: &mut Window, cx: &mut Context<Self>) {
        if place.document != self.key.id {
            cx.emit(EditorEvent::GoTo(place));
            return;
        }
        let mut there = false;
        self.jump(cx, |editor, cx| {
            there = editor.select(place.range, cx).is_ok()
        });
        if there {
            self.focus_handle(cx).focus(window, cx);
        }
    }

    fn go_to_line(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        self.going = Some(go_to_line::field(window, cx));
        cx.notify();
    }

    pub(crate) fn finish_go_to_line(
        &mut self,
        go: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.going.take() else {
            return;
        };
        if go && let Some((line, column)) = go_to_line::parse(&field.read(cx).value()) {
            let text = self.state.read(cx).text();
            let line = line.min(text.lines_len().saturating_sub(1));
            let (start, end) = (text.line_start_offset(line), text.line_end_offset(line));
            let at = text
                .slice(start..end)
                .chars()
                .take(column)
                .map(char::len_utf8)
                .sum::<usize>()
                + start;
            self.jump(cx, |editor, cx| editor.put_caret(at, cx));
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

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
}

/// To be put above an editor of the library, which shows a cross for the pointer as long as Alt is held. That is a key of many commands.
pub(crate) fn text_pointer(state: &Entity<EditorState>) -> impl IntoElement {
    let state = state.clone();
    let place = move |_, window: &mut Window, cx: &mut App| {
        let is_cross = window.modifiers().alt;
        let bounds = state.read(cx).text_bounds().filter(|_| is_cross);
        bounds.map(|bounds| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    };
    let paint = |_, hitbox: Option<Hitbox>, window: &mut Window, _: &mut App| {
        if let Some(hitbox) = hitbox {
            window.set_cursor_style(CursorStyle::IBeam, &hitbox);
        }
    };
    canvas(place, paint).absolute().size_0()
}

/// The match the search is at.
fn session_match(state: &EditorState) -> Option<Range<usize>> {
    let matcher = &state.search_session().matcher;
    let found = matcher.matched_ranges();
    found.get(matcher.current_match_index()).cloned()
}

/// How far below the beginning of the text the row of this place is, also within a line that goes on in several rows.
fn row_depth(state: &EditorState, byte: usize) -> Pixels {
    let row = state.display_map().offset_to_display_row(byte, false);
    state.line_height().unwrap_or_default() * row as f32
}

/// Opens the folds that hide an end of the range.
pub(crate) fn reveal(state: &mut EditorState, range: &Range<usize>, cx: &mut Context<EditorState>) {
    for at in [range.start, range.end] {
        // Only the line counts, and it can be long.
        let row = state.text().offset_to_point(at).row;
        state.unfold_at(gpui_component::input::Position::new(row as u32, 0), cx);
    }
}

/// No caret stays in a line that a fold hides. One that went there opens the fold, and one that was there when its lines were folded goes to the
/// line that is left of them.
fn show_carets(state: &mut EditorState, went: bool, cx: &mut Context<EditorState>) {
    let folds = state.display_map().folded_ranges();
    let text = state.text();
    // The outermost fold, for the first line of an inner one is hidden too.
    if folds.is_empty() {
        return;
    }
    let mut folds: Vec<_> = (folds.iter().map(|fold| (fold.start_line, fold.end_line))).collect();
    folds.sort_by_key(|(start, end)| (*start, std::cmp::Reverse(*end)));
    folds.dedup_by(|inner, outer| inner.1 <= outer.1);
    let left = |at: usize| {
        let line = text.offset_to_point(at).row;
        let next = folds.partition_point(|(start, _)| *start < line);
        let (start, end) = folds[next.checked_sub(1)?];
        (line < end).then(|| text.line_end_offset(start))
    };
    let old = state.selections();
    let new: Vec<_> = old
        .iter()
        .map(|(range, reversed)| {
            let shown = |at| left(at).unwrap_or(at);
            (shown(range.start)..shown(range.end), *reversed)
        })
        .collect();
    if new == old {
        return;
    }
    if went {
        // Many can be in one line.
        let hidden = old.iter().zip(&new).filter(|(old, new)| old != new);
        let hidden = hidden.flat_map(|((range, _), _)| [range.start, range.end]);
        let rows: BTreeSet<_> = hidden.map(|at| text.offset_to_point(at).row).collect();
        for row in rows {
            state.unfold_at(gpui_component::input::Position::new(row as u32, 0), cx);
        }
    } else {
        state.set_selections(new, cx);
    }
}

/// The library moves a place that does not fit to one that does. Here it is turned down.
pub(crate) fn bytes(text: &Rope, range: &Utf16Range) -> Result<Range<usize>, EditError> {
    if range.start > range.end || range.end > text.len_utf16() {
        return Err(EditError::OutOfBounds);
    }
    let bytes = text.offset_utf16_to_offset(range.start)..text.offset_utf16_to_offset(range.end);
    if (
        text.offset_to_offset_utf16(bytes.start),
        text.offset_to_offset_utf16(bytes.end),
    ) != (range.start, range.end)
    {
        return Err(EditError::SplitsCharacter);
    }
    Ok(bytes)
}

impl Render for CodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_foldable == self.is_compared {
            self.is_foldable = !self.is_compared;
            let is_foldable = self.is_foldable;
            self.state.update(cx, |state, cx| {
                state.set_folding(is_foldable, window, cx);
                // What can be folded was not followed meanwhile.
                state.refresh(cx);
            });
            self.make_room(cx);
        }
        self.follow_wrap(window, cx);
        self.follow_field(window, cx);
        let list = self.render_list(window, cx);
        let editor = cx.weak_entity();
        // Painted after the editor of the library, so that this handler is the one the platform gets.
        let input = {
            let (editor, focus) = (cx.entity(), self.focus_handle(cx));
            let (this, pressed) = (cx.weak_entity(), cx.weak_entity());
            let paint = move |bounds: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
                // The buttons of the search stand above the text and act when the mouse is let go. They hide it from the elements under them.
                let is_above = move |editor: &Self, at: Point<Pixels>, cx: &App| {
                    let state = editor.state.read(cx);
                    bounds.contains(&at)
                        && state.search_session().is_active()
                        && at.y < state.input_bounds().top()
                };
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        _ = pressed.update(cx, |editor, cx| {
                            if is_above(editor, event.position, cx) {
                                editor.search_pressed(event.position, window, cx);
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        _ = this.update(cx, |editor, cx| {
                            if is_above(editor, event.position, cx) {
                                editor.replaces(window, cx);
                            }
                        });
                    }
                });
                editor.update(cx, |editor, cx| editor.wrapped(window, cx));
                window.handle_input(&focus, ElementInputHandler::new(bounds, editor), cx)
            };
            canvas(|_, _, _| (), paint).absolute().inset_0()
        };
        let text = div()
            .size_full()
            .key_context(CONTEXT)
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
            .capture_action(cx.listener(Self::settle_first::<FoldAll>))
            .capture_action(cx.listener(Self::settle_first::<SelectAllMatches>))
            .on_action(cx.listener(|editor, _: &SelectAllMatches, window, cx| {
                editor.select_matches(window, cx)
            }))
            .capture_action(cx.listener(Self::settle_first::<UnfoldAll>))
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
            )
            .capture_action(cx.listener(Self::settle_first::<Copy>))
            .capture_action(cx.listener(Self::settle_first::<Cut>))
            .capture_action(cx.listener(Self::settle_first::<Paste>))
            .capture_action(cx.listener(Self::copy))
            .capture_action(cx.listener(Self::cut))
            .capture_action(cx.listener(Self::settle_first::<GoToBracket>))
            .capture_action(cx.listener(Self::settle_first::<ToggleBlockComment>))
            .on_action(cx.listener(|editor, _: &GoToBracket, _, cx| editor.go_to_bracket(cx)))
            .on_action(cx.listener(|editor, _: &ToggleBlockComment, window, cx| {
                editor.toggle_block_comment(window, cx)
            }))
            .capture_action(cx.listener(Self::settle_first::<Search>))
            .capture_action(cx.listener(Self::settle_first::<Replace>))
            .capture_action(cx.listener(Self::settle_first::<GoToLine>))
            .capture_action(cx.listener(Self::settle_first::<ExpandSelection>))
            .capture_action(cx.listener(Self::settle_first::<ShrinkSelection>))
            .capture_action(cx.listener(Self::settle_first::<NextFunction>))
            .capture_action(cx.listener(Self::settle_first::<PreviousFunction>))
            .capture_action(cx.listener(Self::settle_first::<GoToSymbol>))
            .capture_action(cx.listener(Self::settle_first::<FindReferences>))
            .capture_action(cx.listener(Self::settle_first::<Format>))
            .capture_action(cx.listener(Self::settle_first::<FormatSelection>))
            .capture_action(cx.listener(Self::settle_first::<ShowFixes>))
            .capture_action(cx.listener(Self::settle_first::<Rename>))
            .capture_action(cx.listener(Self::settle_first::<ToggleBreakpoint>))
            .capture_action(cx.listener(Self::settle_first::<ShowLenses>))
            .capture_action(cx.listener(Self::settle_first::<PeekDefinition>))
            .capture_action(cx.listener(Self::settle_first::<MoveLineUp>))
            .capture_action(cx.listener(Self::settle_first::<MoveLineDown>))
            .capture_action(cx.listener(Self::settle_first::<CopyLineUp>))
            .capture_action(cx.listener(Self::settle_first::<CopyLineDown>))
            .capture_action(cx.listener(Self::settle_first::<DeleteLine>))
            .capture_action(cx.listener(Self::settle_first::<ToggleComments>))
            .capture_action(cx.listener(Self::toggle_comments))
            .capture_action(cx.listener(Self::settle_first::<SelectBlockUp>))
            .capture_action(cx.listener(Self::settle_first::<SelectBlockDown>))
            .capture_action(cx.listener(Self::settle_first::<SelectBlockLeft>))
            .capture_action(cx.listener(Self::settle_first::<SelectBlockRight>))
            .capture_action(cx.listener(Self::settle_first::<ReplaceNext>))
            .capture_action(cx.listener(Self::settle_first::<ReplaceAll>))
            .capture_action(
                cx.listener(|editor, _: &ReplaceNext, window, cx| editor.replaces(window, cx)),
            )
            .capture_action(
                cx.listener(|editor, _: &ReplaceAll, window, cx| editor.replaces(window, cx)),
            )
            .capture_action(cx.listener(Self::settle_first::<FindNext>))
            .capture_action(cx.listener(Self::settle_first::<FindPrevious>))
            .capture_action(cx.listener(Self::cancel_first::<Escape>))
            .capture_action(cx.listener(Self::end_letter_in_field))
            .capture_action(cx.listener(Self::cancel_first::<Undo>))
            .capture_action(cx.listener(Self::cancel_first::<Redo>))
            .child(
                self.font
                    .on(Editor::new(&self.state))
                    .h_full()
                    .appearance(false)
                    .bordered(false)
                    .readonly(self.read_only)
                    .on_paste(move |item, window, cx| {
                        let pasted = editor.update(cx, |editor, cx| editor.paste(item, window, cx));
                        pasted.unwrap_or(false)
                    }),
            )
            .child(text_pointer(&self.state))
            .child(problem_popup::watch(&self.state, &self.pointer_inside))
            .child(input)
            .children(self.render_beside(false, cx))
            .children(self.render_proposal(cx))
            .children(list)
            .children(
                self.going
                    .clone()
                    .map(|field| go_to_line::render(&field, cx)),
            );
        // The keys of the text are not those of the lists.
        div()
            .relative()
            .size_full()
            .child(text)
            .children(self.render_symbols(cx))
            .children(self.render_references(cx))
            .children(self.render_fixes(cx))
            .children(self.render_rename(cx))
            .children(self.render_pane(cx))
    }
}
