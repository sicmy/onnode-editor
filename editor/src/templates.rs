//! Tab right behind the name of a template puts its text there. The host gives the templates beforehand, for Tab waits for nobody.

use crate::{Language, view::CodeEditor};
use gpui::{Context, Focusable as _, Window};
use gpui_component::input::{IndentInline, RopeExt as _};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    /// Letters, digits, `_` and `$` only: it has to be a word of the text.
    pub name: String,
    /// A snippet in the syntax of the Language Server Protocol.
    pub text: String,
    /// Where it is of use: in documents of the language, and in such parts of an HTML text. `None`: everywhere.
    pub language: Option<Language>,
    /// It goes behind an expression and a dot, as in `list.if`, and takes the place of both: `${EXPR}` in the text stands for the expression. Only
    /// in TypeScript and JavaScript, and where these are a statement by themselves.
    pub postfix: bool,
}

/// The template with the expression in it. An escaped `${EXPR}` stays.
fn filled(template: &str, expression: &str) -> String {
    let mut filled = String::with_capacity(template.len() + expression.len());
    let mut rest = template;
    let mut is_choice = false;
    while let Some(letter) = rest.chars().next() {
        if let Some(behind) = rest.strip_prefix("${EXPR}") {
            filled.push_str(&escaped(expression, is_choice));
            rest = behind;
            continue;
        }
        let mut count = letter.len_utf8();
        if letter == '\\' {
            count += rest[count..].chars().next().map_or(0, char::len_utf8);
        } else if is_choice {
            is_choice = !rest.starts_with("|}");
        } else if let Some(field) = rest.strip_prefix("${") {
            is_choice = field
                .trim_start_matches(|one: char| one.is_ascii_digit())
                .starts_with('|');
            // Up to its first choice.
            count = match is_choice {
                true => rest.len() - field.len() + field.find('|').unwrap_or(0) + 1,
                false => count,
            };
        }
        let (one, behind) = rest.split_at(count);
        filled.push_str(one);
        rest = behind;
    }
    filled
}

/// So that a snippet has it as it is. Among choices more signs mean something, and elsewhere those would keep their backslash.
fn escaped(text: &str, is_choice: bool) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        if matches!(letter, '$' | '}' | '\\') || is_choice && matches!(letter, ',' | '|') {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}

impl CodeEditor {
    /// In place of the earlier ones. Of two with one name the first counts.
    pub fn set_templates(&mut self, templates: Vec<Template>, cx: &mut Context<Self>) {
        self.templates = templates;
        self.sync(cx);
    }

    /// The name of a template that ends at the only caret, in bytes. Behind a dot it is one for that.
    fn template_here(&self, cx: &Context<Self>) -> Option<(Range<usize>, &Template)> {
        let state = self.state.read(cx);
        let (text, caret) = (state.text(), state.selected_range());
        let is_alone = caret.is_empty() && state.selections().len() == 1;
        if self.templates.is_empty() || self.read_only || !is_alone || state.is_composing() {
            return None;
        }
        let is_name = crate::structure::is_name;
        let longest = self.templates.iter().map(|template| template.name.len());
        let longest = longest.max()?;
        let (mut start, mut before) = (caret.start, None);
        for letter in text.chars_at(caret.start).reversed() {
            if !is_name(letter) {
                before = Some(letter);
                break;
            }
            start -= letter.len_utf8();
            if caret.start - start > longest {
                return None;
            }
        }
        let after = text.chars_at(caret.start).next();
        if start == caret.start || after.is_some_and(is_name) {
            return None;
        }
        let name = text.slice(start..caret.start).to_string();
        // In an HTML text it takes the syntax to know the part.
        let language = match (&self.structure.outline, self.language) {
            (Some(outline), Language::Html) => Some(outline.language_at(&(start..caret.start))),
            (None, Language::Html) => None,
            (_, language) => Some(language),
        };
        let found = self.templates.iter().find(|found| {
            let is_here = |of| language.is_none_or(|language| language == of);
            let is_kind = found.postfix == (before == Some('.'));
            is_kind && found.name == name && found.language.is_none_or(is_here)
        })?;
        Some((start..caret.start, found))
    }

    /// Whether the name stands in a string or a comment is known from the syntax. That is worked out as soon as a name is there, before Tab.
    pub(crate) fn look_at_name(&mut self, cx: &mut Context<Self>) {
        let is_known = self.structure.outline.is_some() || self.structure.waiting.is_some();
        if !is_known && self.template_here(cx).is_some() {
            self.find_outline(cx, |_, _, _| {});
        }
    }

    /// Tab goes to the library in any case. In a field of a snippet it goes on to the next one there, and the text stays the same. Only the library
    /// knows whether there is such a field. Where it has indented the template takes the place of that.
    pub(crate) fn template_tab(
        &mut self,
        _: &IndentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_composing(cx) || !self.focus_handle(cx).is_focused(window) {
            return;
        }
        self.sync(cx);
        let Some((mut range, template)) = self.template_here(cx) else {
            return;
        };
        let mut text = template.text.clone();
        let is_postfix = template.postfix;
        // Without the syntax nobody knows, and then Tab indents.
        let outline = &self.structure.outline;
        let is_code = self.language == Language::Plain
            || (outline.as_ref()).is_some_and(|outline| outline.is_code(&range));
        if !is_code {
            return;
        }
        if is_postfix {
            let object = outline
                .as_ref()
                .and_then(|outline| outline.receiver(&range));
            let Some(object) = object else {
                return;
            };
            let expression = self.settled.slice(object.clone()).to_string();
            text = filled(&text, &expression);
            range.start = object.start;
        }
        let before = self.settled.clone();
        self.state.update(cx, |state, _| state.begin_undo_group());
        cx.defer_in(window, move |editor, window, cx| {
            let is_put = editor.state.update(cx, |state, cx| {
                let grown = state.text().len().saturating_sub(before.len());
                let range = range.start..range.end + grown;
                let is_indented = grown > 0
                    && state.selected_range() == (range.end..range.end)
                    && state.text().slice(..range.end - grown) == before.slice(..range.end - grown);
                if is_indented {
                    put_snippet(state, range, text, window, cx);
                }
                state.end_undo_group();
                is_indented
            });
            if is_put {
                editor.snippet_begins();
            }
            editor.sync(cx);
        });
    }
}

/// Puts a snippet in the place of a range and selects its first field.
pub(crate) fn put_snippet(
    state: &mut gpui_component::input::EditorState,
    range: Range<usize>,
    snippet: String,
    window: &mut Window,
    cx: &mut Context<gpui_component::input::EditorState>,
) {
    let place = |at| state.text().offset_to_position(at);
    let edit = lsp_types::TextEdit::new(
        lsp_types::Range::new(place(range.start), place(range.end)),
        crate::document::lf(&snippet),
    );
    let item = lsp_types::CompletionItem {
        text_edit: Some(lsp_types::CompletionTextEdit::Edit(edit)),
        insert_text_format: Some(lsp_types::InsertTextFormat::SNIPPET),
        ..Default::default()
    };
    state.begin_undo_group();
    // In a repeated field of an earlier snippet the library would do the same in all its places. A selection beyond that snippet leaves it.
    state.set_selected_range(0..state.text().len(), cx);
    state.insert_completion(&item, range, window, cx);
    state.end_undo_group();
}
