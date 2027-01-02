use crate::document::{
    Document, DocumentKey, EditError, Language, SaveState, Snapshot, TextEdit, Utf16Range, Version,
    is_same, lf,
};
use crate::{
    beside::Beside,
    blocks::Block,
    changes::ChangeSet,
    fixes::{Command, Failure, Fixes},
    folds::{reveal, show_carets},
    go_to_line,
    input::Composition,
    language::{Location, Questions},
    lenses::Lenses,
    looks::{EditorFont, bare},
    marks::{MarkId, Marks},
    meaning::Meaning,
    parts::Parts,
    peek::Pane,
    problem_popup,
    problems::Problems,
    proposals::{Proposals, Rest},
    references::References,
    rename::Renaming,
    run::LineColumn,
    search::Searching,
    split::Copied,
    structure::Structure,
    symbols::Symbols,
    templates::Template,
    wrap::Wrap,
};
use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, DispatchPhase, ElementInputHandler, Entity,
    EntityInputHandler as _, EventEmitter, FocusHandle, Focusable, Hitbox, HitboxBehavior,
    InteractiveElement as _, IntoElement, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels,
    Point, Render, Styled as _, Window, canvas, div,
};
use gpui_component::Theme;
use gpui_component::input::{
    AutoClosingPair, EditorState, InputEditsEvent, InputEvent, InputState, Rope, RopeExt as _,
    SyntaxContext, language_config::LanguageConfig, set_language_config,
};
use std::{ops::Range, rc::Rc};

pub(crate) const CONTEXT: &str = "OnnodeEditor";
/// For keys that the library has a use for too: its context is the inner one and would win. The fields of the search are not meant.
pub(crate) const INNER: &str = "OnnodeEditor > Input && mode == editor";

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
    pub(crate) search: Searching,
    pub(crate) search_field: Option<crate::search_field::SearchField>,
    pub(crate) going: Option<Entity<InputState>>,
    /// What the other pane of a split view shows.
    pub(crate) copy: Option<Copied>,
    /// A comparison has it. The lines are to stand level there, so nothing is folded.
    pub(crate) is_compared: bool,
    /// The comparison that has it: the last one that was made. One that was made before it leaves the editor alone when it goes.
    pub(crate) compared_by: Option<gpui::EntityId>,
    /// Whether the library was told that lines can be folded.
    pub(crate) is_foldable: bool,
}

/// What [`CodeEditor::sync`] finds changed in the state.
struct Seen {
    /// The text is another one than the settled one.
    edited: bool,
    /// A caret or a selection went elsewhere, or the text changed.
    went: bool,
    /// The selections are others than before, after the carets were taken out of the folds.
    moved: bool,
    selected: Range<usize>,
    /// All selections with their directions.
    places: Vec<(Range<usize>, bool)>,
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
            search: Searching::default(),
            search_field: None,
            going: None,
            copy: None,
            is_compared: false,
            compared_by: None,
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
        self.saved = snapshot.current().text.clone();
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
        self.close_lists(cx);
        self.restart_marks(cx);
        // Its columns were those of the text before.
        self.block = None;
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

    /// Every caret and selection, in the order of the text. A caret is an empty range. [`selection`](Self::selection) is the one among
    /// them that the user works at.
    pub fn selections(&self, cx: &App) -> Vec<Utf16Range> {
        let state = self.state.read(cx);
        let text = state.text();
        let mut all: Vec<_> = (state.selections().into_iter())
            .map(|(range, _)| {
                text.offset_to_offset_utf16(range.start)..text.offset_to_offset_utf16(range.end)
            })
            .collect();
        all.sort_by_key(|range| (range.start, range.end));
        all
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

    /// Brings the version and the selection up to the state and tells the host what is new. The order is one a host relies on: what was for
    /// the text and the selection before goes first, then the text, whether it is the saved one, the selection, and the caret.
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(mut seen) = self.see(cx) else {
            return;
        };
        let proposal = self.forget_the_old(&mut seen, cx);
        if seen.edited {
            self.settle(proposal, cx);
        }
        if seen.selected != self.selected {
            self.selected = seen.selected;
            cx.emit(EditorEvent::SelectionChanged);
        }
        self.tell_caret(cx);
        if seen.edited {
            self.tell_lines(cx);
        }
        self.follow_search(seen.edited, cx);
        self.ask_meaning_due(cx);
        self.look_at_name(cx);
    }

    /// What has changed in the state since the last time. Nothing while a letter is being composed: neither the text nor the selection is
    /// settled then. No caret is left in a line that is folded away.
    fn see(&mut self, cx: &mut Context<Self>) -> Option<Seen> {
        let state = self.state.read(cx);
        if state.is_composing() {
            return None;
        }
        let edited = !is_same(state.text(), &self.settled);
        // Any of them, for the others can have gone where the first one has always been.
        let went = edited || state.selections() != self.places;
        self.state
            .update(cx, |state, cx| show_carets(state, went, cx));
        let state = self.state.read(cx);
        let places = state.selections();
        Some(Seen {
            edited,
            went,
            moved: places != self.places,
            // As the host counts it: the same bytes are another place in another text.
            selected: {
                let (range, text) = (state.selected_range(), state.text());
                text.offset_to_offset_utf16(range.start)..text.offset_to_offset_utf16(range.end)
            },
            places,
        })
    }

    /// Drops what was found, asked and shown for the text and the selection before. Gives what is left of a proposal that was typed into.
    fn forget_the_old(&mut self, seen: &mut Seen, cx: &mut Context<Self>) -> Option<Rest> {
        let mut proposal = None;
        // The match that the search stood at is nothing to go back to when any of them went.
        if seen.went && seen.moved {
            self.search.found = None;
        }
        if seen.edited || seen.moved {
            self.places = std::mem::take(&mut seen.places);
            // Before the text is settled: it looks at what was typed since.
            proposal = self.follow_proposal(cx);
            self.moves += 1;
            self.drop_kept();
            self.drop_fixes(cx);
            self.drop_rename(cx);
            self.check_growth(cx);
            self.drop_questions(cx);
        }
        if seen.edited {
            self.drop_problems(false, cx);
            self.drop_structure(cx);
            self.close_lists(cx);
        } else {
            self.show_problems(false, cx);
        }
        proposal
    }

    /// The text of the state is the settled one from here on: a new version, which the host hears of before anything else.
    fn settle(&mut self, proposal: Option<Rest>, cx: &mut Context<Self>) {
        self.settled = self.state.read(cx).text().clone();
        self.parts = Parts::new(self.language, self.settled.clone());
        self.version.0 += 1;
        self.drop_values();
        self.keep_proposal(proposal, cx);
        cx.emit(EditorEvent::Edited(self.version));
        self.compare_saved(cx);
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
        let text = div().size_full().key_context(CONTEXT);
        let text = Self::with_commands(text, cx)
            .child(self.font.on(bare(&self.state, self.read_only)).on_paste(
                move |item, window, cx| {
                    let pasted = editor.update(cx, |editor, cx| editor.paste(item, window, cx));
                    pasted.unwrap_or(false)
                },
            ))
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
