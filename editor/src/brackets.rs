//! Brackets and quotes: around what is selected when one is typed, and the way from one to its partner.

use crate::{
    document::Language,
    structure::Outline,
    view::{CodeEditor, reveal},
};
use gpui::{Context, Window};
use tree_sitter::{Node, Tree};

/// How many pieces of syntax are looked at where it is broken.
const MOST: usize = 50_000;

/// What closes this one, when typing it over a selection puts the two around it.
fn surrounding(open: char, language: Language) -> Option<char> {
    let has_tags = !matches!(language, Language::Css | Language::Plain);
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' | '\'' => open,
        '`' if has_tags => '`',
        '<' if has_tags => '>',
        _ => return None,
    })
}

fn is_quote(text: &str) -> bool {
    matches!(text, "\"" | "'" | "`")
}

/// The kinds that go together, and whether `kind` is the one that opens.
fn pair(kind: &str) -> Option<(&'static [&'static str], &'static str, bool)> {
    Some(match kind {
        "(" => (&["("], ")", true),
        ")" => (&["("], ")", false),
        "[" => (&["["], "]", true),
        "]" => (&["["], "]", false),
        // Both end in the same way.
        "{" | "${" => (&["{", "${"], "}", true),
        "}" => (&["{", "${"], "}", false),
        _ => return None,
    })
}

fn leaf_beside(node: Node, forward: bool) -> Option<Node> {
    let mut node = node;
    let mut next = loop {
        let beside = match forward {
            true => node.next_sibling(),
            false => node.prev_sibling(),
        };
        match beside {
            Some(next) => break next,
            None => node = node.parent()?,
        }
    };
    while next.child_count() > 0 {
        let child = match forward {
            true => 0,
            false => next.child_count() - 1,
        };
        next = next.child(child as _)?;
    }
    Some(next)
}

/// The bracket that belongs to this one.
fn partner(node: Node) -> Option<Node> {
    let (opens, closes, forward) = pair(node.kind())?;
    let is_open = |node: &Node| opens.contains(&node.kind());
    let is_there = |node: &Node| !node.is_missing();
    // They are children of the same piece, unless the syntax is broken.
    if let Some(around) = node.parent().filter(|around| !around.is_error()) {
        let mut cursor = around.walk();
        let mut beside = around.children(&mut cursor).filter(is_there);
        let found = match forward {
            true => beside.find(|one| one.start_byte() > node.start_byte() && one.kind() == closes),
            false => beside
                .take_while(|one| one.start_byte() < node.start_byte())
                .filter(is_open)
                .last(),
        };
        if found.is_some() {
            return found;
        }
    }
    let mut depth = 0;
    let mut next = node;
    for _ in 0..MOST {
        next = leaf_beside(next, forward)?;
        if !is_there(&next) {
            continue;
        }
        let (deeper, back) = match forward {
            true => (is_open(&next), next.kind() == closes),
            false => (next.kind() == closes, is_open(&next)),
        };
        if back && depth == 0 {
            return Some(next);
        }
        depth = depth + usize::from(deeper) - usize::from(back);
    }
    None
}

/// Where to go from `at`: from a bracket it touches to the partner, else to the one that opens around it.
fn way(tree: &Tree, at: usize) -> Option<usize> {
    let root = tree.root_node();
    let token = |start: usize| {
        let node = root.descendant_for_byte_range(start, start + 1)?;
        (node.end_byte() > start && node.start_byte() <= start).then_some(node)
    };
    // The one after the caret first, as in Monaco.
    let touching = [Some(at), at.checked_sub(1)].into_iter().flatten();
    if let Some(found) = touching.filter_map(token).find_map(partner) {
        return Some(found.start_byte());
    }
    let mut node = root.descendant_for_byte_range(at, at);
    while let Some(around) = node {
        let mut cursor = around.walk();
        let before = around.children(&mut cursor);
        let before = before.take_while(|one| one.end_byte() <= at);
        let opens = before.filter(|one| pair(one.kind()).is_some_and(|(.., opens)| opens));
        let opens = opens.filter(|one| partner(*one).is_some_and(|end| end.start_byte() >= at));
        if let Some(open) = opens.last() {
            return Some(open.start_byte());
        }
        node = around.parent();
    }
    None
}

impl Outline {
    pub(crate) fn way_to_bracket(&self, at: usize) -> Option<usize> {
        way(self.tree_at(&(at..at))?, at)
    }
}

impl CodeEditor {
    /// Puts the bracket or quote that was typed and its partner around all selections, in one step of the history. False: it is typed as ever.
    pub(crate) fn surround(
        &mut self,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut letters = typed.chars();
        let (Some(open), None) = (letters.next(), letters.next()) else {
            return false;
        };
        let Some(close) = surrounding(open, self.language) else {
            return false;
        };
        let state = self.state.read(cx);
        if !state.is_editable() {
            return false;
        }
        let mut pieces = Vec::new();
        let mut selections = state.selections();
        // Where one ends and the next begins, its end comes first.
        selections.sort_by_key(|(range, _)| range.start);
        for (range, _) in selections {
            let chosen = state.text().slice(range.clone());
            // One quote is to take the place of another.
            let is_replaced = is_quote(typed) && range.len() == 1 && is_quote(&chosen.to_string());
            if is_replaced || chosen.chars().all(char::is_whitespace) {
                return false;
            }
            pieces.push((range.start..range.start, open.to_string()));
            pieces.push((range.end..range.end, close.to_string()));
        }
        self.change(&pieces, window, cx);
        true
    }

    /// From a bracket to its partner, or to the one that opens around the caret.
    pub(crate) fn go_to_bracket(&mut self, cx: &mut Context<Self>) {
        self.at_caret(cx, |editor, outline, cx| {
            let places = editor.state.read(cx).selections();
            let heads = places.iter().map(|(range, reversed)| match reversed {
                true => range.start,
                false => range.end,
            });
            let ways: Vec<_> = heads.map(|at| outline.way_to_bracket(at)).collect();
            if ways.iter().all(Option::is_none) {
                return;
            }
            if let [Some(to)] = ways[..] {
                return editor.put_caret(to, cx);
            }
            let places = places.into_iter().zip(ways).map(|(place, way)| match way {
                Some(to) => (to..to, false),
                None => place,
            });
            let places: Vec<_> = places.collect();
            editor.state.update(cx, |state, cx| {
                for (range, _) in &places {
                    reveal(state, range, cx);
                }
                state.set_selections(places, cx);
            });
            editor.sync(cx);
        });
    }
}
