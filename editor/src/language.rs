//! What the host knows about the language, asked for without keeping anybody who types waiting.
//!
//! An answer counts only for the text and the caret it was asked for. So the editor drops the question, and with it the task of the host, as soon
//! as either changes: an answer that comes late has nobody to go to.

use crate::{changes::ChangeSet, document::*, lenses::Lens, parts::Parts, view::CodeEditor};
use gpui::{App, AppContext as _, Context, Task, UniformListScrollHandle};
use std::{rc::Rc, sync::Arc, time::Duration};

/// How long a list is waited for. After that a host that hangs is as good as one that knows nothing.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);

/// The place a question is about.
#[derive(Clone, Debug)]
pub struct Request {
    pub key: DocumentKey,
    pub version: Version,
    /// Another one for every question of this editor.
    pub id: u64,
    /// The caret, in UTF-16 units of the text with LF.
    pub at: usize,
    pub document_language: Language,
    /// The script or the style in an HTML text that the caret is in, or the selection as a whole. The answer may change nothing outside of it, and
    /// without a part nothing within one. In a question about all of the text there is none, and only the edges are not to be crossed.
    pub part: Option<LanguagePart>,
    pub(crate) parts: Parts,
    trigger: Option<CompletionTrigger>,
}

impl Request {
    /// What has opened the list, in a question for candidates.
    pub fn completion_trigger(&self) -> Option<CompletionTrigger> {
        self.trigger
    }

    /// The text of `version`. It is a copy: for a large text, make it on another thread. A request can be sent there.
    pub fn text(&self) -> String {
        self.parts.text.to_string()
    }

    /// The one to answer in: that of the part, or of the document.
    pub fn language(&self) -> Language {
        (self.part.as_ref()).map_or(self.document_language, |part| part.language)
    }

    /// All scripts and styles of an HTML text, in its order. What they have to do with one another is for the host to say.
    pub fn parts(&self) -> &[LanguagePart] {
        self.parts.all()
    }

    /// The text with blanks for all that is outside of the part, as in [`Snapshot::masked_text`]. Without a part, the text itself.
    pub fn masked_text(&self) -> String {
        match &self.part {
            Some(part) => crate::parts::masked(&self.parts.text, &part.range),
            None => self.text(),
        }
    }
}

/// What has opened the list of candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionTrigger {
    /// The user has asked for it, or the host has with [`CodeEditor::ask_completions`].
    Invoked,
    /// A letter of a name was typed.
    Typing,
    /// One of [`LanguageHost::completion_triggers`] was typed.
    Character(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Completion {
    pub label: String,
    /// Shown beside the label, such as the type.
    pub detail: String,
    /// Shown before the label.
    pub kind: Option<CompletionKind>,
    /// What accepting it does to the text of the request.
    pub edit: TextEdit,
    /// The text of `edit` is a snippet in the syntax of the Language Server Protocol.
    pub snippet: bool,
}

impl Completion {
    pub fn new(label: impl Into<String>, edit: TextEdit) -> Self {
        Self {
            label: label.into(),
            detail: String::new(),
            kind: None,
            edit,
            snippet: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn kind(mut self, kind: CompletionKind) -> Self {
        self.kind = Some(kind);
        self
    }

    /// Says that the text of the edit is a snippet.
    pub fn snippet(mut self) -> Self {
        self.snippet = true;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionKind {
    Method,
    Function,
    Property,
    Variable,
    Constant,
    Class,
    Interface,
    Enum,
    Module,
    Keyword,
    Snippet,
    Value,
}

/// How the text could go on at the caret. It is shown there until the user takes it, word by word or as a whole, or does something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    /// One line: of more, nothing is shown.
    pub text: String,
}

/// The call the caret is in, in all the ways it can be made.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SignatureHelp {
    pub signatures: Vec<Signature>,
    /// The one that fits what is typed so far. When the user has gone to another one, that stays as long as the signatures and this are the same.
    pub active: usize,
}

impl SignatureHelp {
    pub fn new(signatures: Vec<Signature>, active: usize) -> Self {
        Self { signatures, active }
    }
}

impl From<Signature> for SignatureHelp {
    fn from(signature: Signature) -> Self {
        Self::new(vec![signature], 0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Signature {
    pub label: String,
    pub parameters: Vec<Parameter>,
    /// The parameter that is being typed.
    pub active: usize,
    /// In Markdown.
    pub documentation: String,
}

impl Signature {
    pub fn new(label: impl Into<String>, parameters: Vec<Parameter>, active: usize) -> Self {
        Self {
            label: label.into(),
            parameters,
            active,
            documentation: String::new(),
        }
    }

    pub fn documentation(mut self, text: impl Into<String>) -> Self {
        self.documentation = text.into();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Parameter {
    /// As it stands in the label of the signature.
    pub label: String,
    /// In Markdown. Shown while this one is typed.
    pub documentation: String,
}

impl Parameter {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            documentation: String::new(),
        }
    }

    pub fn documentation(mut self, text: impl Into<String>) -> Self {
        self.documentation = text.into();
        self
    }
}

/// What is known about the word at `range`, in Markdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub range: Utf16Range,
    pub text: String,
}

/// A place in a document that need not be open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub document: Arc<str>,
    pub range: Utf16Range,
    /// The generation and the version of the text that `range` is of, when the host knows them. For a place in another document: the host that is
    /// to go there compares them, as that text may have changed since. In the document that was asked from it is the text of the request.
    pub of: Option<(u64, Version)>,
}

/// A place where a name is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub location: Location,
    /// The line it is in, for the list: the document need not be open.
    pub line: String,
    /// From 1.
    pub line_number: usize,
    pub is_definition: bool,
}

/// A declaration together with the text it stands in. The two belong together, so they come in one answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peek {
    pub location: Location,
    /// All of the document as it is now, also what is not saved.
    pub text: String,
}

/// Something the host can mend, such as an import that is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub changes: FixChanges,
    /// The list begins at this one. It is not taken by itself.
    pub is_preferred: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixChanges {
    /// All of them in the document that was asked from. They are done as one step or not at all.
    Here(Vec<TextEdit>),
    /// To be looked at before: see [`EditorEvent::ChangesProposed`](crate::EditorEvent::ChangesProposed). The document that was asked from is one of
    /// them, in the version of the question.
    Proposed(ChangeSet),
}

/// What can get another name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rename {
    /// The name that was asked about. It is one of the places.
    pub range: Utf16Range,
    /// Every place in this document that is to change, the declaration too.
    pub places: Vec<Utf16Range>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Renamed {
    /// One for every place of [`Rename`], and no other: else nothing is changed.
    Edits(Vec<TextEdit>),
    /// The same when other documents have the name too: this one has an edit for every place, and the others have theirs. It is looked at before,
    /// see [`EditorEvent::ChangesProposed`](crate::EditorEvent::ChangesProposed).
    Changes(ChangeSet),
    /// Why the name cannot be used. Nothing is changed, and the user may try another one.
    Conflicts(Vec<Conflict>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// Where in this document, if it is there.
    pub range: Option<Utf16Range>,
    pub message: String,
}

/// Shown between the letters and no part of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub at: usize,
    /// As it is to be read, such as `name:` or `: string`.
    pub label: String,
    pub kind: HintKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintKind {
    /// It names what comes after it.
    Parameter,
    /// It belongs to what stands before it.
    Type,
}

/// A place of the name at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Highlight {
    pub range: Utf16Range,
    /// The name gets its value there. Shown stronger.
    pub is_write: bool,
}

impl Highlight {
    pub fn new(range: Utf16Range) -> Self {
        Self {
            range,
            is_write: false,
        }
    }

    pub fn write(mut self) -> Self {
        self.is_write = true;
        self
    }
}

/// A word that gets a colour by what it means. The syntax alone gives the others theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Utf16Range,
    pub kind: TokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Function,
    Type,
    Variable,
    Parameter,
    Property,
    Constant,
}

pub type Answer<T> = Task<Result<Option<T>, String>>;

/// These are called on the thread that handles the typing, some with every letter: do the work in a task of the background.
/// The editor drops the task when the answer is of no use any more. The candidates are to fit what is typed already: the list is asked for again with
/// every letter.
pub trait LanguageHost {
    ///
    /// The list keeps their order and begins at the first: put those first whose type is wanted at the place.
    fn completions(&self, request: Request, cx: &mut App) -> Task<Result<Vec<Completion>, String>>;

    /// What opens the list when it is typed, beside letters, digits, `_` and `$`. It is read with every letter, and is for all the languages of a
    /// document: where a letter means nothing, answer with no candidates.
    fn completion_triggers(&self) -> &[char] {
        &['.']
    }

    /// Asked for when the typing pauses at the end of a line and there are no candidates.
    fn proposal(&self, _: Request, _: &mut App) -> Answer<Proposal> {
        Task::ready(Ok(None))
    }

    fn signature_help(&self, _: Request, _: &mut App) -> Answer<SignatureHelp> {
        Task::ready(Ok(None))
    }

    /// The place is that of the mouse, or the caret.
    fn hover(&self, _: Request, _: &mut App) -> Answer<Hover> {
        Task::ready(Ok(None))
    }

    /// A place in this document is gone to. For another one the host hears [`EditorEvent::GoTo`](crate::EditorEvent::GoTo).
    fn definition(&self, _: Request, _: &mut App) -> Answer<Location> {
        Task::ready(Ok(None))
    }

    fn peek_definition(&self, _: Request, _: &mut App) -> Answer<Peek> {
        Task::ready(Ok(None))
    }

    /// How the text should be laid out. With a range, all edits must lie within it, or none is made. Small edits are better than all of the text anew.
    fn format(&self, _: Request, _: Option<Utf16Range>, _: &mut App) -> Answer<Vec<TextEdit>> {
        Task::ready(Ok(None))
    }

    /// What can be mended at the selection.
    fn fixes(&self, _: Request, _: Utf16Range, _: &mut App) -> Answer<Vec<Fix>> {
        Task::ready(Ok(None))
    }

    /// Where the name is used that is at the place.
    fn prepare_rename(&self, _: Request, _: &mut App) -> Answer<Rename> {
        Task::ready(Ok(None))
    }

    /// How the text gets the new name, or what stands against it. The place is that of [`prepare_rename`](Self::prepare_rename).
    fn rename(&self, _: Request, _: String, _: &mut App) -> Answer<Renamed> {
        Task::ready(Ok(None))
    }

    /// The places in this document that have the name at the caret, itself included. Asked for when the caret rests at a name. `None` leaves it to
    /// the editor, which takes every place with the same word. An empty list shows none.
    fn highlights(&self, _: Request, _: &mut App) -> Answer<Vec<Highlight>> {
        Task::ready(Ok(None))
    }

    /// Those of all the text, asked for a moment after it has changed. With one wrong place none is shown.
    fn hints(&self, _: Request, _: &mut App) -> Answer<Vec<Hint>> {
        Task::ready(Ok(None))
    }

    /// Like the hints. They must not overlap.
    fn tokens(&self, _: Request, _: &mut App) -> Answer<Vec<Token>> {
        Task::ready(Ok(None))
    }

    /// Like the hints, also while those are not shown. Several of one line stand side by side in this order.
    fn lenses(&self, _: Request, _: &mut App) -> Answer<Vec<Lens>> {
        Task::ready(Ok(None))
    }

    /// All of them, in the order of the list. The editor adds and leaves out nothing.
    fn references(&self, _: Request, _: &mut App) -> Answer<Vec<Reference>> {
        Task::ready(Ok(None))
    }
}

#[derive(Default)]
pub(crate) struct Questions {
    pub(crate) host: Option<Rc<dyn LanguageHost>>,
    /// How often the host was set. The answers of an earlier one are of no use.
    pub(crate) hosts: u64,
    pub(crate) last: u64,
    /// The question the list is waited for with.
    asked: u64,
    /// The task that waits for the host, and the one that ends the waiting.
    waiting: Option<[Task<()>; 2]>,
    /// Waits for the references or the declaration to be shown.
    pub(crate) listing: Option<Task<()>>,
    pub(crate) completions: Vec<Completion>,
    pub(crate) chosen: usize,
    pub(crate) scroll: UniformListScrollHandle,
}

impl CodeEditor {
    pub fn set_language_host(
        &mut self,
        host: Option<Rc<dyn LanguageHost>>,
        cx: &mut Context<Self>,
    ) {
        self.drop_questions(cx);
        self.drop_references(cx);
        crate::asked::connect(self, host.is_some(), cx);
        self.questions.host = host;
        self.questions.hosts += 1;
        // What the last one meant by them is nothing to this one.
        self.set_lenses(Vec::new(), cx);
        self.watch_pauses(cx);
        self.watch_meaning(cx);
    }

    /// Puts a question to the host, if there is one, about a range or, with `None`, about all of the text. In which part it is may have to be
    /// worked out first, in the background. The question has its number before that, and whoever drops the task takes it back.
    pub(crate) fn ask<T: 'static>(
        &mut self,
        at: usize,
        about: Option<Utf16Range>,
        cx: &mut Context<Self>,
        call: impl FnOnce(&dyn LanguageHost, Request, &mut App) -> Task<Result<T, String>> + 'static,
    ) -> Option<Task<Result<T, String>>> {
        let host = self.questions.host.clone()?;
        self.questions.last += 1;
        let mut request = Request {
            key: self.key.clone(),
            version: self.version,
            id: self.questions.last,
            at,
            document_language: self.language,
            part: None,
            parts: self.parts.clone(),
            trigger: None,
        };
        let part = move |parts: &Parts| parts.around(&about?).cloned();
        if self.parts.is_ready() {
            request.part = part(&self.parts);
            return Some(call(&*host, request, cx));
        }
        let hosts = self.questions.hosts;
        Some(cx.spawn(async move |editor, cx| {
            let work = cx.background_spawn(async move {
                request.part = part(&request.parts);
                request
            });
            let request = work.await;
            let answer = editor.update(cx, |editor, cx| {
                editor.sync(cx);
                let holds = !editor.is_composing(cx)
                    && editor.questions.hosts == hosts
                    && editor.key == request.key
                    && editor.version == request.version;
                holds.then(|| call(&*host, request, cx))
            });
            match answer {
                Ok(Some(answer)) => answer.await,
                _ => Err("the document has changed since".into()),
            }
        }))
    }

    /// The candidates for the caret, none while the host is still asked.
    pub fn completions(&self) -> &[Completion] {
        &self.questions.completions
    }

    /// Asks the host for the candidates at the caret. Typing a name or one of [`LanguageHost::completion_triggers`] does so too.
    pub fn ask_completions(&mut self, cx: &mut Context<Self>) {
        self.ask_candidates(CompletionTrigger::Invoked, cx);
    }

    fn ask_candidates(&mut self, trigger: CompletionTrigger, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.drop_questions(cx);
        let selection = self.selection(cx);
        if self.read_only || !selection.is_empty() || self.state.read(cx).selections().len() > 1 {
            return;
        }
        let call = move |host: &dyn LanguageHost, mut request: Request, cx: &mut App| {
            request.trigger = Some(trigger);
            host.completions(request, cx)
        };
        let answer = self.ask(selection.start, Some(selection), cx, call);
        let Some(answer) = answer else {
            return;
        };
        let id = self.questions.last;
        self.questions.asked = id;
        let wait = cx.spawn(async move |editor, cx| {
            // A host that fails has no candidates. That is no reason to disturb the user.
            let found = answer.await.unwrap_or_default();
            _ = editor.update(cx, |editor, cx| editor.answered(id, found, cx));
        });
        let timer = cx.background_executor().timer(PATIENCE);
        let end = cx.spawn(async move |editor, cx| {
            timer.await;
            _ = editor.update(cx, |editor, cx| editor.answered(id, Vec::new(), cx));
        });
        self.questions.waiting = Some([wait, end]);
    }

    fn answered(&mut self, id: u64, mut found: Vec<Completion>, cx: &mut Context<Self>) {
        // A change that nobody has told of yet drops the question here.
        self.sync(cx);
        if self.is_composing(cx) || id != self.questions.asked || self.questions.waiting.is_none() {
            return;
        }
        self.questions.waiting = None;
        // When the time is up nobody knows the parts, and there are no candidates either.
        if !found.is_empty() {
            let at = self.selection(cx);
            found.retain(|item| self.parts.allows(Some(&at), &item.edit.range));
        }
        self.questions.completions = found;
        self.questions.chosen = 0;
        self.questions.scroll = UniformListScrollHandle::default();
        cx.notify();
        if self.questions.completions.is_empty() {
            self.no_candidates(cx);
        }
    }

    pub(crate) fn awaits_completions(&self) -> bool {
        self.questions.waiting.is_some()
    }

    /// To be called when the text or the caret is another, or nobody looks at it any more.
    pub(crate) fn drop_questions(&mut self, cx: &mut Context<Self>) {
        self.questions.waiting = None;
        self.questions.listing = None;
        self.drop_proposal(cx);
        if !self.questions.completions.is_empty() {
            self.questions.completions.clear();
            cx.notify();
        }
    }

    /// The user has typed this, and the text has it.
    pub(crate) fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        // The user follows the proposal.
        if self.has_proposal() {
            return;
        }
        let (Some(letter), Some(host)) = (text.chars().next_back(), &self.questions.host) else {
            return;
        };
        if crate::structure::is_name(letter) {
            self.ask_candidates(CompletionTrigger::Typing, cx);
        } else if host.completion_triggers().contains(&letter) {
            self.ask_candidates(CompletionTrigger::Character(letter), cx);
        }
    }
}
