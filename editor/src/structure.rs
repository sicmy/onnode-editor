//! The structure of the text: selections that grow with the syntax, the functions, and the names for the list of symbols.
//!
//! The library keeps its syntax tree to itself. So this one is made when a command needs it, in the background, and only that of the text as it is
//! now is kept.

use crate::{
    document::Language,
    folds::reveal,
    parts::{Parts, parse},
    view::CodeEditor,
};
use gpui::{AppContext as _, Context, Task};
use gpui_component::input::{Rope, RopeExt as _};
use std::{ops::Range, sync::Arc};
use tree_sitter::{Node, Tree};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Function,
    Class,
    Type,
    Variable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// The name in the text, in bytes.
    pub(crate) range: Range<usize>,
    /// The line, from 1.
    pub(crate) line: usize,
}

/// A script or a style in an HTML text.
struct Inner {
    language: Language,
    range: Range<usize>,
    /// None when it is empty or in a language that is not known here.
    tree: Option<Tree>,
}

/// Of one text. All places are bytes of it.
pub(crate) struct Outline {
    text: Rope,
    language: Language,
    tree: Tree,
    inner: Vec<Inner>,
    /// In the order of the text.
    pub(crate) symbols: Vec<Symbol>,
}

/// All selections with their directions, the active one first.
type Places = Vec<(Range<usize>, bool)>;

#[derive(Default)]
pub(crate) struct Structure {
    pub(crate) outline: Option<Arc<Outline>>,
    pub(crate) waiting: Option<Task<()>>,
    /// The selections before each growth, the first at the bottom.
    smaller: Vec<Places>,
    /// What the last command here has selected. Another selection is somebody else's, and has no way back.
    grown: Option<Places>,
}

pub(crate) fn is_name(letter: char) -> bool {
    let is_mark = |letter| unicode_bidi::bidi_class(letter) == unicode_bidi::BidiClass::NSM;
    letter.is_alphanumeric() || matches!(letter, '_' | '$') || is_mark(letter)
}

impl Outline {
    pub(crate) fn of(parts: &Parts) -> Option<Self> {
        let (text, language) = (parts.text.clone(), parts.language);
        let tree = parse(&text, language, None)?;
        let inner = parts.all().iter().map(|part| {
            let byte = |at| text.offset_utf16_to_offset(at);
            let range = byte(part.range.start)..byte(part.range.end);
            // No range at all would mean the whole text.
            let tree = match range.is_empty() {
                true => None,
                false => parse(&text, part.language, Some(&range)),
            };
            Inner {
                language: part.language,
                range,
                tree,
            }
        });
        let mut outline = Self {
            symbols: Vec::new(),
            inner: inner.collect(),
            language,
            tree,
            text,
        };
        let trees = std::iter::once(&outline.tree);
        let trees = trees.chain(outline.inner.iter().filter_map(|inner| inner.tree.as_ref()));
        outline.symbols = trees.flat_map(|tree| outline.find_symbols(tree)).collect();
        Some(outline)
    }

    fn inner_at(&self, range: &Range<usize>) -> Option<&Inner> {
        let mut inner = self.inner.iter();
        inner.find(|inner| inner.range.start <= range.start && range.end <= inner.range.end)
    }

    pub(crate) fn language_at(&self, range: &Range<usize>) -> Language {
        (self.inner_at(range)).map_or(self.language, |inner| inner.language)
    }

    /// The tree that has the syntax of this place.
    pub(crate) fn tree_at(&self, range: &Range<usize>) -> Option<&Tree> {
        match self.inner_at(range) {
            Some(inner) => inner.tree.as_ref(),
            None => Some(&self.tree),
        }
    }

    /// The comment that holds the range.
    pub(crate) fn comment_around(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let root = self.tree_at(range)?.root_node();
        let mut node = root.descendant_for_byte_range(range.start, range.end);
        while let Some(found) = node {
            if found.kind() == "comment" {
                return Some(found.byte_range());
            }
            node = found.parent();
        }
        None
    }

    fn find_symbols(&self, tree: &Tree) -> Vec<Symbol> {
        let mut found = Vec::new();
        let mut cursor = tree.walk();
        loop {
            if let Some((name, kind)) = symbol(cursor.node()) {
                let range = name.byte_range();
                // The parser makes up names that are missing.
                if !range.is_empty() {
                    found.push(Symbol {
                        name: self.text.slice(range.clone()).to_string(),
                        kind,
                        range,
                        line: name.start_position().row + 1,
                    });
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return found;
                }
            }
        }
    }

    /// Whether the place is in a regular expression, its slashes included.
    pub(crate) fn is_regex(&self, place: &Range<usize>) -> bool {
        let root = self.tree_at(place).map(|tree| tree.root_node());
        let mut node = root.and_then(|root| root.descendant_for_byte_range(place.start, place.end));
        while let Some(found) = node {
            if found.kind() == "regex" {
                return true;
            }
            node = found.parent();
        }
        false
    }

    /// Whether a word stands in none of the strings and comments. Where the syntax is broken it is only taken for code if its line opens none.
    pub(crate) fn is_code(&self, word: &Range<usize>) -> bool {
        let tree = match self.inner_at(word) {
            None => &self.tree,
            Some(Inner {
                tree: Some(tree), ..
            }) => tree,
            Some(_) => return true,
        };
        let root = tree.root_node();
        let mut node = root.descendant_for_byte_range(word.start, word.end);
        let mut is_broken = false;
        while let Some(found) = node {
            match found.kind() {
                // Code again, within a string.
                "template_substitution" => break,
                "comment"
                | "string"
                | "template_string"
                | "regex"
                | "string_value"
                | "attribute_value"
                | "quoted_attribute_value" => return false,
                _ => is_broken |= found.is_error(),
            }
            node = found.parent();
        }
        if !is_broken {
            return true;
        }
        let line = self.text.offset_to_point(word.start).row;
        let line = self
            .text
            .slice(self.text.line_start_offset(line)..word.start);
        let (mut quote, mut last) = (None, ' ');
        for letter in line.chars() {
            match quote {
                None if last == '/' && matches!(letter, '/' | '*') => return false,
                None if matches!(letter, '"' | '\'' | '`') => quote = Some(letter),
                Some(open) if open == letter && last != '\\' => quote = None,
                _ => {}
            }
            last = letter;
        }
        quote.is_none()
    }

    /// The expression before the dot, when it and the name behind the dot are a statement by themselves: `list.length.if`, but not
    /// `a + list.length.if`. On one line, for a snippet would indent the others.
    pub(crate) fn receiver(&self, name: &Range<usize>) -> Option<Range<usize>> {
        let is_script = |of| matches!(of, Language::TypeScript | Language::JavaScript);
        let tree = match self.inner_at(name) {
            Some(inner) => inner.tree.as_ref().filter(|_| is_script(inner.language)),
            None => is_script(self.language).then_some(&self.tree),
        };
        let root = tree?.root_node();
        let node = root.descendant_for_byte_range(name.start, name.end)?;
        let member = node.parent()?;
        let object = member.child_by_field_name("object")?.byte_range();
        let whole = object.start..name.end;
        let is_alone = node.byte_range() == *name
            && member.kind() == "member_expression"
            && !member.has_error()
            && object.end + 1 == name.start
            && member.parent().is_some_and(|around| {
                around.kind() == "expression_statement" && around.byte_range() == whole
            });
        let is_one_line = || {
            !self
                .text
                .slice(object.clone())
                .chars()
                .any(|one| one == '\n')
        };
        (is_alone && is_one_line()).then_some(object)
    }

    /// The smallest piece of syntax around `range` that is larger than it.
    fn around(&self, range: &Range<usize>) -> Range<usize> {
        let (mut start, end) = (range.start, range.end);
        // At the end of a word the word is meant, not what comes after it.
        if start == end {
            let after = self.text.slice(start..).chars().next();
            let before = self.text.slice(..start).chars_at(start).prev();
            if let Some(before) = before.filter(|before| is_name(*before))
                && !after.is_some_and(is_name)
            {
                start -= before.len_utf8();
            }
        }
        let is_larger = |piece: &Range<usize>| {
            piece.start <= range.start && range.end <= piece.end && piece.len() > range.len()
        };
        let larger = |tree: &Tree| {
            let root = tree.root_node();
            let mut node = root.named_descendant_for_byte_range(start, end);
            while let Some(found) = node {
                let piece = found.byte_range();
                if is_larger(&piece) && !found.is_error() {
                    return Some(piece);
                }
                node = found.parent();
            }
            None
        };
        // From within a part to all of it, and then to the tags around it.
        let inner = self.inner_at(range).and_then(|inner| {
            let piece = inner.tree.as_ref().and_then(larger);
            piece.or_else(|| Some(inner.range.clone()).filter(is_larger))
        });
        inner
            .or_else(|| larger(&self.tree))
            .unwrap_or(0..self.text.len())
    }
}

/// The node of the name, when something is declared here that one looks for by its name.
fn symbol(node: Node) -> Option<(Node, Kind)> {
    let name = |field| node.child_by_field_name(field);
    let is_function = |field| {
        name(field).is_some_and(|value| {
            matches!(
                value.kind(),
                "arrow_function" | "function_expression" | "generator_function"
            )
        })
    };
    let (field, kind) = match node.kind() {
        "function_declaration"
        | "generator_function_declaration"
        | "function_signature"
        | "method_definition" => ("name", Kind::Function),
        "class_declaration" | "abstract_class_declaration" => ("name", Kind::Class),
        "interface_declaration"
        | "enum_declaration"
        | "type_alias_declaration"
        | "internal_module" => ("name", Kind::Type),
        "variable_declarator" if is_function("value") => ("name", Kind::Function),
        "public_field_definition" if is_function("value") => ("name", Kind::Function),
        "field_definition" if is_function("value") => ("property", Kind::Function),
        "pair" if is_function("value") => ("key", Kind::Function),
        "assignment_expression" if is_function("right") => ("left", Kind::Function),
        // With a name of its own. After a bracket that is left open, declarations are taken for these.
        "function_expression" | "generator_function" | "class" if name("name").is_some() => {
            if node.parent().and_then(symbol).is_some() {
                return None;
            }
            let kind = match node.kind() {
                "class" => Kind::Class,
                _ => Kind::Function,
            };
            ("name", kind)
        }
        // The function whose bracket that is.
        "function" if !node.is_named() && node.parent()?.is_error() => {
            let name = node.next_sibling()?;
            return (name.kind() == "identifier").then_some((name, Kind::Function));
        }
        // Those within functions are too many to be of use.
        "variable_declarator" => {
            let mut around = node.parent()?.parent()?;
            if around.kind() == "export_statement" {
                around = around.parent()?;
            }
            if around.kind() != "program" {
                return None;
            }
            ("name", Kind::Variable)
        }
        _ => return None,
    };
    Some((name(field)?, kind))
}

impl CodeEditor {
    /// Hands the outline of the present text to `then`, at once when it is there. It is not called when the text changes before.
    pub(crate) fn with_outline(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Arc<Outline>, &mut Context<Self>) + 'static,
    ) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.find_outline(cx, then);
    }

    /// The part of `with_outline` for `sync`, which has settled the text.
    pub(crate) fn find_outline(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Arc<Outline>, &mut Context<Self>) + 'static,
    ) {
        if let Some(outline) = self.structure.outline.clone() {
            then(self, outline, cx);
            return;
        }
        let parts = self.parts.clone();
        let of = (self.key.clone(), self.version);
        let work = cx.background_spawn(async move { Outline::of(&parts) });
        self.structure.waiting = Some(cx.spawn(async move |editor, cx| {
            let Some(outline) = work.await.map(Arc::new) else {
                return;
            };
            _ = editor.update(cx, |editor, cx| {
                // A change that nobody has told of yet ends the waiting here.
                editor.sync(cx);
                // It may have begun another one for the new text, which is not to be taken for this one.
                if of != (editor.key.clone(), editor.version) {
                    return;
                }
                if editor.structure.waiting.take().is_none() || editor.is_composing(cx) {
                    return;
                }
                editor.structure.outline = Some(outline.clone());
                then(editor, outline, cx);
            });
        }));
    }

    /// The text is another one.
    pub(crate) fn drop_structure(&mut self, cx: &mut Context<Self>) {
        let Structure { outline, .. } = std::mem::take(&mut self.structure);
        if let Some(outline) = outline {
            // The tree of a large text takes a while to take apart.
            cx.background_spawn(async move { drop(outline) }).detach();
        }
        self.list_symbols(cx);
    }

    /// The selection is another one. When it is not of this file, there is nothing to go back to.
    pub(crate) fn check_growth(&mut self, cx: &mut Context<Self>) {
        if self.structure.grown.is_some()
            && self.structure.grown != Some(self.state.read(cx).selections())
        {
            self.structure.grown = None;
            self.structure.smaller.clear();
        }
    }

    /// Like `with_outline`, and not called either when the caret goes elsewhere before.
    pub(crate) fn at_caret(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Arc<Outline>, &mut Context<Self>) + 'static,
    ) {
        self.sync(cx);
        let moves = self.moves;
        self.with_outline(cx, move |editor, outline, cx| {
            if editor.moves == moves {
                then(editor, outline, cx);
            }
        });
    }

    /// Every selection grows to the piece of syntax around it.
    pub fn expand_selection(&mut self, cx: &mut Context<Self>) {
        self.at_caret(cx, |editor, outline, cx| {
            editor.check_growth(cx);
            let before = editor.state.read(cx).selections();
            let after: Places = before
                .iter()
                .map(|(range, reversed)| (outline.around(range), *reversed))
                .collect();
            if after != before {
                editor.structure.smaller.push(before);
                editor.select_places(after, cx);
            }
        });
    }

    /// Takes the last growth back.
    pub fn shrink_selection(&mut self, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.check_growth(cx);
        if let Some(before) = self.structure.smaller.pop() {
            self.select_places(before, cx);
        }
    }

    /// What is seen stays where it is.
    fn select_places(&mut self, places: Places, cx: &mut Context<Self>) {
        let now = self.state.update(cx, |state, cx| {
            let sight = state.scroll_offset();
            state.set_selections(places, cx);
            state.set_scroll_offset(sight, cx);
            state.selections()
        });
        self.structure.grown = Some(now);
        self.sync(cx);
    }

    /// The caret goes to the name of the next function, or stays at the last one.
    pub fn go_to_function(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.at_caret(cx, move |editor, outline, cx| {
            let at = editor.state.read(cx).cursor();
            let mut starts = outline
                .symbols
                .iter()
                .filter(|symbol| symbol.kind == Kind::Function)
                .map(|symbol| symbol.range.start);
            let to = match forward {
                true => starts.find(|start| *start > at),
                false => starts.take_while(|start| *start < at).last(),
            };
            if let Some(to) = to {
                editor.jump(cx, |editor, cx| editor.put_caret(to, cx));
            }
        });
    }

    pub(crate) fn put_caret(&mut self, at: usize, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            reveal(state, &(at..at), cx);
            state.set_selected_range(at..at, cx);
        });
        self.sync(cx);
    }
}
