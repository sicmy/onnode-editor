//! What the host and the editor tell each other about a document. No type of GPUI's component library appears here.

use crate::parts::{Parts, masked};
use gpui_component::input::Rope;
use std::{borrow::Cow, fmt, ops::Range, sync::Arc};

/// A document as the host opened it. Opening the same document again gives it another generation, so that answers to requests of the earlier
/// opening no longer fit.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DocumentKey {
    pub id: Arc<str>,
    pub generation: u64,
}

/// Goes up with every settled change of the text, undo and redo included. A letter that is still being composed is not settled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u64);

/// UTF-16 code units from 0 in the text with LF line ends. The end is exclusive.
pub type Utf16Range = Range<usize>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    TypeScript,
    JavaScript,
    /// Its scripts and styles are parts with a language of their own.
    Html,
    Css,
    Plain,
}

/// A piece of an HTML text in another language: what stands between the tags of a script or a style. Only of the version it was found in. One in a
/// language that is not known here is `Plain`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguagePart {
    pub language: Language,
    pub range: Utf16Range,
}

impl Language {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::Html => "html",
            Self::Css => "css",
            Self::Plain => "text",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Document {
    pub key: DocumentKey,
    /// Any line ends; the editor holds LF. The host remembers what the file had.
    pub text: String,
    pub language: Language,
    pub read_only: bool,
}

/// A text and the version it belongs to, taken together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub key: DocumentKey,
    pub version: Version,
    pub text: String,
    pub(crate) parts: Parts,
}

impl Snapshot {
    /// Of a document that no editor has. The version is the host's own count for it.
    pub fn new(key: DocumentKey, version: Version, text: &str, language: Language) -> Self {
        let text = lf(text);
        let parts = Parts::new(language, text.as_str().into());
        Self {
            key,
            version,
            text,
            parts,
        }
    }

    /// The text as the editor works with it, and what is in it. A host can have written another text into `text` than the one the snapshot
    /// was taken with: then that one counts, everywhere.
    pub(crate) fn current(&self) -> Cow<'_, Parts> {
        match self.parts.text == *self.text.as_str() {
            true => Cow::Borrowed(&self.parts),
            // Places count in the text with LF, whatever the host wrote.
            false => Cow::Owned(Parts::new(
                self.parts.language,
                Rope::from(lf(&self.text).as_str()),
            )),
        }
    }

    /// The scripts and styles of an HTML text, in its order. Those of the text the snapshot was taken with: for another text, make
    /// another snapshot with [`Snapshot::new`]. The first call for a text looks for them: for a large one, on another thread.
    pub fn parts(&self) -> &[LanguagePart] {
        self.parts.all()
    }

    /// Only the part, at the places it has in the text: blanks stand for the rest, one for every UTF-16 unit, and the lines stay. So a service for
    /// that language needs no places turned. Those in UTF-8 are others.
    pub fn masked_text(&self, part: &LanguagePart) -> String {
        masked(&self.current().text, &part.range)
    }
}

/// What an answer to a save means for the text as it stands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveState {
    /// The text in the editor is the saved one. Only now may the host leave the document.
    Current,
    /// There is more in the editor than was saved.
    Modified,
    /// A newer version was saved already; the answer changes nothing.
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Utf16Range,
    pub text: String,
}

/// Why a request was turned down. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    /// A letter is being composed. Commit or cancel it first.
    Composing,
    ReadOnly,
    /// The document was opened again or has changed since.
    Stale,
    /// Beyond the end of the text, or the end lies before the start.
    OutOfBounds,
    /// An end of the range lies within a surrogate pair.
    SplitsCharacter,
    Overlapping,
    /// The editor has changes that were not saved. They stay, and so does the text of the host.
    Unsaved,
    /// It reaches beyond the script or the style it is about, or from outside into one.
    OutsidePart,
    /// The texts differ too much to say in time what exactly a change is.
    NotCompared,
    /// There is a comment in what is to become one, or to be none any more.
    NestedComment,
    /// No editor has the document.
    NotOpen,
    /// The document is there twice.
    Duplicate,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Composing => "a letter is being composed",
            Self::ReadOnly => "the document is read-only",
            Self::Stale => "the document has changed since",
            Self::OutOfBounds => "the range lies outside the text",
            Self::SplitsCharacter => "the range splits a character",
            Self::Overlapping => "the edits overlap",
            Self::Unsaved => "the editor has unsaved changes",
            Self::OutsidePart => "the range lies outside its part of the text",
            Self::NotCompared => "the texts differ too much to compare them",
            Self::NestedComment => "there is a comment within",
            Self::NotOpen => "the document is not open",
            Self::Duplicate => "the document or the line is there twice",
        })
    }
}

impl std::error::Error for EditError {}

/// Whether two texts are the same. Mostly one is a clone of the other, and then nothing is read, however long they are.
pub(crate) fn is_same(one: &Rope, other: &Rope) -> bool {
    ropey::extra::esoterica::ropes_are_instances(one, other) || one == other
}

pub(crate) fn lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}
