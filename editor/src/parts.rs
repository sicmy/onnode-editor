//! The scripts and styles within an HTML text. They stay parts of the one text: all places are those of the whole.
//!
//! They are looked for once for every version, by whoever needs them first. The questions, the snapshots and the editor have the answer in common.

use crate::document::{Language, LanguagePart, Utf16Range};
use gpui_component::input::{Rope, RopeExt as _};
use std::{
    fmt,
    sync::{Arc, OnceLock},
};
use tree_sitter::{Node, Parser, Tree};

/// Of one text. A copy shares what is found.
#[derive(Clone)]
pub(crate) struct Parts {
    pub(crate) language: Language,
    pub(crate) text: Rope,
    found: Arc<OnceLock<Found>>,
}

struct Found {
    parts: Vec<LanguagePart>,
    /// The same with their tags.
    elements: Vec<Utf16Range>,
}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Parts")
            .field(&self.found.get().map(|found| &found.parts))
            .finish()
    }
}

impl PartialEq for Parts {
    fn eq(&self, other: &Self) -> bool {
        self.language == other.language && self.text == other.text
    }
}

impl Eq for Parts {}

impl Parts {
    pub(crate) fn new(language: Language, text: Rope) -> Self {
        Self {
            language,
            text,
            found: Arc::default(),
        }
    }

    /// Whether `all` answers at once.
    pub(crate) fn is_ready(&self) -> bool {
        self.language != Language::Html || self.found.get().is_some()
    }

    /// In the order of the text. For a large text, call it on another thread first.
    pub(crate) fn all(&self) -> &[LanguagePart] {
        self.found().map_or(&[], |found| &found.parts)
    }

    fn found(&self) -> Option<&Found> {
        let is_page = self.language == Language::Html;
        is_page.then(|| self.found.get_or_init(|| find(&self.text)))
    }

    /// The part that `range` lies in, its ends included: that is where one goes on typing.
    pub(crate) fn around(&self, range: &Utf16Range) -> Option<&LanguagePart> {
        let mut near = self.near(range);
        near.find(|(part, _)| is_within(range, &part.range))
            .map(|(part, _)| part)
    }

    /// Those that the range touches, and where they are with their tags.
    fn near(&self, range: &Utf16Range) -> impl Iterator<Item = (&LanguagePart, &Utf16Range)> {
        let (parts, elements) = match self.found() {
            Some(found) => (&found.parts[..], &found.elements[..]),
            None => (&[][..], &[][..]),
        };
        let first = parts.partition_point(|part| part.range.end < range.start);
        let count = parts[first..].partition_point(|part| part.range.start <= range.end);
        let near = first..first + count;
        parts[near.clone()].iter().zip(&elements[near])
    }

    /// Whether what was asked about `about` may change or mark `range`: only its own part, or what is outside of all parts. What holds a part as a
    /// whole, with its tags, is outside. `None` is a question about all of the text, and then it may be in any part, but not across an edge.
    pub(crate) fn allows(&self, about: Option<&Utf16Range>, range: &Utf16Range) -> bool {
        if let Some(part) = about.and_then(|about| self.around(about)) {
            return is_within(range, &part.range);
        }
        self.near(range)
            .all(|(LanguagePart { range: part, .. }, element)| {
                let is_apart =
                    !range.is_empty() && (range.end == part.start || range.start == part.end);
                // Else a piece of a tag would go with it.
                let is_around = is_within(element, range);
                is_apart || is_around || about.is_none() && is_within(range, part)
            })
    }
}

fn is_within(range: &Utf16Range, part: &Utf16Range) -> bool {
    part.start <= range.start && range.start <= range.end && range.end <= part.end
}

/// The text at the same UTF-16 places and lines, with blanks for all that is outside of `range`.
pub(crate) fn masked(text: &Rope, range: &Utf16Range) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut at = 0;
    for letter in text.chars() {
        let units = letter.len_utf16();
        if letter == '\n' || range.start <= at && at + units <= range.end {
            masked.push(letter);
        } else {
            masked.extend(std::iter::repeat_n(' ', units));
        }
        at += units;
    }
    masked
}

pub(crate) fn grammar(language: Language) -> Option<tree_sitter::Language> {
    Some(match language {
        Language::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Language::Html => tree_sitter_html::LANGUAGE.into(),
        Language::Css => tree_sitter_css::LANGUAGE.into(),
        Language::Plain => return None,
    })
}

/// The tree of a text, or that of a piece of it in bytes. The places in it are those of the text in any case.
pub(crate) fn parse(
    text: &Rope,
    language: Language,
    piece: Option<&std::ops::Range<usize>>,
) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&grammar(language)?).ok()?;
    if let Some(piece) = piece {
        let point = |at| {
            let row = text.offset_to_point(at).row;
            tree_sitter::Point::new(row, at - text.line_start_offset(row))
        };
        let range = tree_sitter::Range {
            start_byte: piece.start,
            end_byte: piece.end,
            start_point: point(piece.start),
            end_point: point(piece.end),
        };
        parser.set_included_ranges(&[range]).ok()?;
    }
    let mut read = |at: usize, _| {
        if at >= text.len() {
            return &[][..];
        }
        let (chunk, start) = text.chunk(at);
        &chunk.as_bytes()[at - start..]
    };
    parser.parse_with_options(&mut read, None, None)
}

fn find(text: &Rope) -> Found {
    let mut found = Found {
        parts: Vec::new(),
        elements: Vec::new(),
    };
    let Some(tree) = parse(text, Language::Html, None) else {
        return found;
    };
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        let is_script = node.kind() == "script_element";
        let is_leaf = is_script || node.kind() == "style_element";
        if is_leaf && let Some(part) = part(text, node, is_script) {
            let at = |byte| text.offset_to_offset_utf16(byte);
            found.parts.push(part);
            found
                .elements
                .push(at(node.start_byte())..at(node.end_byte()));
        }
        if !is_leaf && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// From the one tag to the other: the text between them has no node when it is empty. Without a sound end nobody knows how far it goes.
fn part(text: &Rope, element: Node, is_script: bool) -> Option<LanguagePart> {
    let mut cursor = element.walk();
    let mut child = |kind| {
        let mut children = element.children(&mut cursor);
        children.find(|child| child.kind() == kind && !child.is_missing())
    };
    let (open, close) = (child("start_tag")?, child("end_tag")?);
    if close.has_error() {
        return None;
    }
    let (kind, lang) = (value(text, open, "type"), value(text, open, "lang"));
    let language = match is_script {
        true => script(kind.as_deref(), lang.as_deref()),
        false => style(kind.as_deref(), lang.as_deref()),
    };
    let at = |byte| text.offset_to_offset_utf16(byte);
    Some(LanguagePart {
        language,
        range: at(open.end_byte())..at(close.start_byte()),
    })
}

/// In small letters. Nothing when it says nothing.
fn value(text: &Rope, tag: Node, name: &str) -> Option<String> {
    let read = |node: Node| text.slice(node.byte_range()).to_string();
    let mut cursor = tag.walk();
    // The first one counts.
    let attribute = tag.named_children(&mut cursor).find(|attribute| {
        let named = attribute.named_child(0);
        named.is_some_and(|named| read(named).eq_ignore_ascii_case(name))
    })?;
    let value = attribute.named_child(1)?;
    let value = match value.kind() {
        "quoted_attribute_value" => read(value.named_child(0)?),
        _ => read(value),
    };
    let value = value.trim().to_ascii_lowercase();
    (!value.is_empty()).then_some(value)
}

fn script(kind: Option<&str>, lang: Option<&str>) -> Language {
    use Language::*;
    let lang = lang.map(|lang| match lang {
        "ts" | "typescript" => TypeScript,
        "js" | "javascript" => JavaScript,
        _ => Plain,
    });
    let kind = match kind {
        None | Some("module") => return lang.unwrap_or(JavaScript),
        Some("text/typescript" | "application/typescript") => TypeScript,
        Some(
            "text/javascript"
            | "application/javascript"
            | "text/ecmascript"
            | "application/ecmascript"
            | "application/x-javascript"
            | "text/x-javascript",
        ) => JavaScript,
        _ => Plain,
    };
    // Two that do not agree say nothing.
    match lang {
        Some(lang) if lang != kind => Plain,
        _ => kind,
    }
}

fn style(kind: Option<&str>, lang: Option<&str>) -> Language {
    let is_css =
        kind.is_none_or(|kind| kind == "text/css") && lang.is_none_or(|lang| lang == "css");
    match is_css {
        true => Language::Css,
        false => Language::Plain,
    }
}
