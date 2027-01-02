//! A stand-in for a language service: a few fixed objects under `app`, and declarations found by their keyword. It can stop answering.

use crate::wording::t;
use futures::channel::oneshot;
use gpui::{App, AppContext as _, Task};
use onnode_editor::{
    Answer, ChangeSet, Completion, CompletionKind, Conflict, Diagnostic, DocumentChanges,
    DocumentKey, Fix, FixChanges, Hint, HintKind, Hover, Language, LanguageHost, Lens, Location,
    Parameter, Peek, Proposal, Reference, Rename, Renamed, Request, Severity, Signature,
    SignatureHelp, Snapshot, Template, TextEdit, Token, TokenKind, Version,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Range,
    sync::Arc,
    time::Duration,
};

const OBJECTS: [(&str, &str); 4] = [
    ("dsOrder", "Dataset"),
    ("grdList", "Grid"),
    ("trace", "(message: string) => void"),
    ("화면", "Form"),
];

/// A text, and which one it is.
#[derive(Clone)]
struct Known {
    of: (u64, Version),
    text: Arc<str>,
}

/// How late, and what to do when the answer has gone off, whether anybody still waits for it or not.
pub struct Late {
    pub after: Duration,
    pub sent: Box<dyn FnOnce(&mut App)>,
}

#[derive(Default)]
pub struct Service {
    /// The last text of every document.
    texts: RefCell<BTreeMap<String, Known>>,
    /// It takes questions and never answers.
    pub hangs: Cell<bool>,
    /// The next question for candidates is answered late, and those after it at once.
    pub late: RefCell<Option<Late>>,
}

fn is_name(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '$')
}

fn utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let at = |byte: usize| text[..byte].encode_utf16().count();
    at(range.start)..at(range.end)
}

/// The byte of a UTF-16 place.
fn byte(text: &str, at: usize) -> usize {
    let mut units = 0;
    for (byte, letter) in text.char_indices() {
        if units >= at {
            return byte;
        }
        units += letter.len_utf16();
    }
    text.len()
}

fn name_at(text: &str, at: usize) -> Range<usize> {
    let rest = text[at..].find(|letter| !is_name(letter));
    let before = text[..at].trim_end_matches(is_name).len();
    before..rest.map_or(text.len(), |rest| at + rest)
}

fn declaration(text: &str, name: &str) -> Option<Range<usize>> {
    ["function ", "const ", "let ", "var "]
        .iter()
        .find_map(|keyword| {
            text.match_indices(keyword).find_map(|(found, _)| {
                let range = name_at(text, found + keyword.len());
                (text[range.clone()] == *name).then_some(range)
            })
        })
}

/// Whether this knows the language.
fn is_script(language: Language) -> bool {
    matches!(language, Language::TypeScript | Language::JavaScript)
}

/// Of all scripts in a page, each by itself, or of a text that is one.
fn of_scripts<T>(request: &Request, find: impl Fn(&str) -> Vec<T>) -> Vec<T> {
    if request.document_language != Language::Html {
        return find(&request.text());
    }
    let scripts = request.parts().iter();
    let scripts = scripts.filter(|part| is_script(part.language));
    let found = scripts.flat_map(|part| {
        let mut one = request.clone();
        one.part = Some(part.clone());
        find(&one.masked_text())
    });
    found.collect()
}

/// The wrong names in all scripts of a page, or in a text that is one.
pub fn analyze_all(snapshot: &Snapshot, language: Language) -> Vec<Diagnostic> {
    if language != Language::Html {
        return analyze(&snapshot.text);
    }
    let scripts = snapshot.parts().iter();
    let scripts = scripts.filter(|part| is_script(part.language));
    let found = scripts.flat_map(|part| {
        let mut found = analyze(&snapshot.masked_text(part));
        for problem in &mut found {
            problem.part = Some(part.clone());
        }
        found
    });
    found.collect()
}

/// Names under `app` that there are not.
pub fn analyze(text: &str) -> Vec<Diagnostic> {
    // Counted on from finding to finding: from the start each time would take ever longer.
    let (mut counted, mut units) = (0, 0);
    let mut problems = Vec::new();
    for (found, app) in text.match_indices("app.") {
        let line = text[..found].rsplit('\n').next().unwrap_or_default();
        let range = name_at(text, found + app.len());
        let name = &text[range.clone()];
        let known = name.is_empty() || OBJECTS.iter().any(|(object, _)| *object == name);
        if known || line.contains("//") || line.ends_with(is_name) {
            continue;
        }
        units += text[counted..range.start].encode_utf16().count();
        counted = range.start;
        problems.push(Diagnostic::new(
            units..units + name.encode_utf16().count(),
            Severity::Error,
            t(
                format!("app has no '{name}'"),
                format!("app에 '{name}'이(가) 없습니다"),
            ),
        ));
    }
    problems.extend(unused(text));
    problems
}

/// What a script declares and has nowhere else.
fn unused(text: &str) -> Vec<Diagnostic> {
    let mut words: HashMap<&str, usize> = HashMap::new();
    for word in text.split(|letter| !is_name(letter)) {
        *words.entry(word).or_default() += 1;
    }
    let (mut counted, mut units) = (0, 0);
    let mut found = Vec::new();
    for (start, keyword) in text.match_indices("const ") {
        let range = name_at(text, start + keyword.len());
        let name = &text[range.clone()];
        if name.is_empty() || words.get(name) != Some(&1) || text[..start].ends_with(is_name) {
            continue;
        }
        units += text[counted..range.start].encode_utf16().count();
        counted = range.start;
        let range = units..units + name.encode_utf16().count();
        let message = t(
            format!("'{name}' is never used"),
            format!("'{name}'을(를) 쓰는 곳이 없습니다"),
        );
        found.push(Diagnostic::new(range, Severity::Hint, message).unnecessary());
    }
    found
}

/// As in `let list: Grid = `.
fn wanted_type(before: &str) -> Option<&str> {
    let line = before.rsplit('\n').next()?;
    let (_, kind) = line.trim_end().strip_suffix('=')?.rsplit_once(':')?;
    Some(kind.trim())
}

/// How a line that has just been begun could go on.
fn proposal(request: Request) -> Option<Proposal> {
    let text = request.masked_text();
    let line = text[..byte(&text, request.at)].rsplit('\n').next()?;
    let known = [
        ("const row =", " app.dsOrder.first() ?? null;"),
        ("return", " app.dsOrder.count > 0;"),
    ];
    let mut known = known.into_iter();
    let (_, rest) = known.find(|(begun, _)| line.trim() == *begun)?;
    // The blank may be there already.
    let rest = if line.ends_with(' ') {
        rest.trim_start()
    } else {
        rest
    };
    Some(Proposal { text: rest.into() })
}

/// Of a style.
fn properties(request: Request) -> Vec<Completion> {
    let text = request.masked_text();
    let at = byte(&text, request.at);
    let start = name_at(&text, at).start;
    let names = ["background", "border", "color", "width"].into_iter();
    let found = names.filter(|name| start < at && name.starts_with(&text[start..at]));
    let found = found.map(|name| {
        let edit = TextEdit {
            range: utf16(&text, start..at),
            text: format!("{name}: "),
        };
        Completion::new(name, edit)
            .detail("CSS")
            .kind(CompletionKind::Property)
    });
    found.collect()
}

fn completions(request: Request) -> Vec<Completion> {
    if request.language() == Language::Css {
        return properties(request);
    }
    let text = request.masked_text();
    let at = byte(&text, request.at);
    let start = name_at(&text, at).start;
    let typed = &text[start..at];
    let is_member = text[..start].ends_with("app.");
    let mut objects = OBJECTS;
    // Those of the type that is wanted here come first.
    let wanted = wanted_type(text[..start].trim_end_matches("app."));
    objects.sort_by_key(|(_, kind)| Some(*kind) != wanted);
    let found = objects.iter();
    let found = found.filter(|(name, _)| is_member && name.starts_with(typed));
    let found = found.map(|(name, kind)| {
        let edit = TextEdit {
            range: utf16(&text, start..at),
            text: name.to_string(),
        };
        let is_function = kind.contains("=>");
        let what = match is_function {
            true => CompletionKind::Method,
            false => CompletionKind::Property,
        };
        Completion::new(*name, edit).detail(*kind).kind(what)
    });
    found.collect()
}

fn signature(request: Request) -> Option<SignatureHelp> {
    let text = request.masked_text();
    let line = text[..byte(&text, request.at)].rsplit('\n').next()?;
    let (_, given) = line
        .rsplit_once('(')
        .filter(|(name, given)| name.ends_with("trace") && !given.contains(')'))?;
    let active = given.matches(',').count();
    let message = || {
        Parameter::new("message: string")
            .documentation(t("What is written to the log", "기록에 남길 글"))
    };
    let level = Parameter::new("level: number").documentation(t(
        "From 0, the more important the higher",
        "0부터, 높을수록 중요",
    ));
    let what = t("Writes a line to the log.", "기록에 한 줄을 남깁니다.");
    let short = Signature::new("trace(message: string)", vec![message()], active);
    let long = Signature::new(
        "trace(message: string, level: number)",
        vec![message(), level],
        active,
    );
    let signatures = vec![short.documentation(what), long.documentation(what)];
    Some(SignatureHelp::new(signatures, active.min(1)))
}

fn hover(request: Request) -> Option<Hover> {
    let text = request.masked_text();
    let range = name_at(&text, byte(&text, request.at));
    let (name, kind) = OBJECTS
        .iter()
        .find(|(name, _)| *name == &text[range.clone()])?;
    Some(Hover {
        range: utf16(&text, range),
        text: format!("**{name}**: `{kind}`"),
    })
}

/// Its own text first, as it is now, and then the others as they were learnt.
fn all_texts(request: &Request, texts: BTreeMap<String, Known>) -> Vec<(Arc<str>, Known)> {
    let own = Known {
        of: (request.key.generation, request.version),
        text: request.masked_text().into(),
    };
    let others = texts
        .into_iter()
        .filter(|(document, _)| **document != *request.key.id)
        .map(|(document, known)| (document.into(), known));
    std::iter::once((request.key.id.clone(), own))
        .chain(others)
        .collect()
}

/// Wherever the word stands outside of comments. It knows nothing of scopes; a real analysis does.
fn references(request: Request, texts: BTreeMap<String, Known>) -> Option<Vec<Reference>> {
    let texts = all_texts(&request, texts);
    let own = &texts[0].1.text;
    let name = &own[name_at(own, byte(own, request.at))];
    if name.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    for (document, Known { of, text }) in &texts {
        let declared = declaration(text, name);
        let mut start = 0;
        for (index, line) in text.split_inclusive('\n').enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            for (at, _) in code.match_indices(name) {
                let range = start + at..start + at + name.len();
                if name_at(text, range.start) == range {
                    found.push(Reference {
                        is_definition: declared.as_ref() == Some(&range),
                        location: Location {
                            document: document.clone(),
                            range: utf16(text, range),
                            of: Some(*of),
                        },
                        line: line.trim_end().into(),
                        line_number: index + 1,
                    });
                }
            }
            start += line.len();
        }
    }
    Some(found)
}

/// In this document, or else in another one.
fn definition(request: Request, texts: BTreeMap<String, Known>) -> Option<Peek> {
    let texts = all_texts(&request, texts);
    let own = &texts[0].1.text;
    let name = &own[name_at(own, byte(own, request.at))];
    if name.is_empty() {
        return None;
    }
    texts.iter().find_map(|(document, known)| {
        Some(Peek {
            location: Location {
                document: document.clone(),
                range: utf16(&known.text, declaration(&known.text, name)?),
                of: Some(known.of),
            },
            text: known.text.to_string(),
        })
    })
}

/// Two spaces for every open brace, and nothing at the end of a line. It takes braces in strings for real ones.
fn format(request: Request, range: Option<Range<usize>>) -> Vec<TextEdit> {
    let text = request.masked_text();
    let (mut depth, mut start, mut units) = (0usize, 0, 0);
    let mut edits = Vec::new();
    for line in text.split_inclusive('\n') {
        let code = line.trim();
        let closes = code.starts_with('}') as usize;
        let laid = match code {
            "" => String::new(),
            _ => format!("{}{code}", "  ".repeat(depth.saturating_sub(closes))),
        };
        let old = line.trim_end_matches('\n');
        let place = units..units + old.encode_utf16().count();
        // Only whole lines.
        let is_asked = (range.as_ref())
            .is_none_or(|range| range.start <= place.start && place.end <= range.end);
        if laid != old && is_asked {
            edits.push(TextEdit {
                range: place,
                text: laid,
            });
        }
        depth = (depth + code.matches('{').count()).saturating_sub(code.matches('}').count());
        start += line.len();
        units += line.encode_utf16().count();
    }
    debug_assert_eq!(start, text.len());
    edits
}

/// The selected statements as a function of their own, here or in another document. Only those that need nothing from around them.
fn extractions(request: &Request, range: Range<usize>, texts: BTreeMap<String, Known>) -> Vec<Fix> {
    let texts = all_texts(request, texts);
    let own = &texts[0].1.text;
    let selected = byte(own, range.start)..byte(own, range.end);
    let body = own[selected.clone()].trim();
    let start = selected.start + own[selected.clone()].find(body).unwrap_or(0);
    let place = start..start + body.len();
    let opens = |sign: char| body.matches(sign).count();
    let is_whole = body.ends_with([';', '}'])
        && own[..start].trim_end().ends_with([';', '{', '}'])
        && ["{}", "()", "[]"].iter().all(|pair| {
            let mut signs = pair.chars();
            signs.next().map(opens) == signs.next().map(opens)
        });
    let words = [
        "return", "await", "this", "break", "continue", "import", "export",
    ];
    let mut around = String::from(&own[..start]);
    around.push_str(&own[place.end..]);
    let mut used = names(body).into_iter().map(|name| &body[name]);
    // Also what it declares and somebody else uses.
    let needs =
        used.any(|name| declaration(own, name).is_some() && !uses(&around, name).is_empty());
    let has_word = |word: &&str| body.split(|one| !is_name(one)).any(|one| one == *word);
    if !is_whole || needs || words.iter().any(has_word) {
        return Vec::new();
    }
    let is_free = |name: &String| {
        texts
            .iter()
            .all(|(_, known)| !known.text.contains(name.as_str()))
    };
    let tries = (1..).map(|count| match count {
        1 => "newFunction".to_string(),
        _ => format!("newFunction{count}"),
    });
    let mut tries = tries;
    let Some(name) = tries.find(is_free) else {
        return Vec::new();
    };
    let call = TextEdit {
        range: utf16(own, place),
        text: format!("{name}();"),
    };
    let whole =
        (request.part.as_ref()).map_or(0..own.encode_utf16().count(), |part| part.range.clone());
    let insertion = |at: usize, text: String| TextEdit {
        range: at..at,
        text,
    };
    let changes = |of: (u64, onnode_editor::Version), id: &str, edits| DocumentChanges {
        key: DocumentKey {
            id: id.into(),
            generation: of.0,
        },
        version: of.1,
        edits,
    };
    let here = insertion(whole.end, format!("\nfunction {name}() {{\n  {body}\n}}\n"));
    let id = &request.key.id;
    let own_of = texts[0].1.of;
    let mut found = vec![Fix {
        title: t("Extract function", "함수로 추출").into(),
        changes: FixChanges::Proposed(ChangeSet {
            documents: vec![changes(own_of, id, vec![call.clone(), here])],
        }),
        is_preferred: true,
    }];
    found.extend(texts[1..].iter().map(|(document, known)| {
        let import = format!("import {{ {name} }} from \"{document}\";\n");
        let end = known.text.encode_utf16().count();
        let there = format!("\nexport function {name}() {{\n  {body}\n}}\n");
        let documents = vec![
            changes(
                own_of,
                id,
                vec![insertion(whole.start, import), call.clone()],
            ),
            changes(known.of, document, vec![insertion(end, there)]),
        ];
        Fix {
            title: t(
                format!("Extract function to '{document}'"),
                format!("'{document}'에 함수로 추출"),
            ),
            changes: FixChanges::Proposed(ChangeSet { documents }),
            is_preferred: false,
        }
    }));
    found
}

/// Another name for a wrong one under `app`, and an import for a name that another document declares.
fn fixes(request: Request, range: Range<usize>, texts: BTreeMap<String, Known>) -> Vec<Fix> {
    if !range.is_empty() {
        return extractions(&request, range, texts);
    }
    let texts = all_texts(&request, texts);
    let own = &texts[0].1.text;
    let range = name_at(own, byte(own, request.at));
    let name = &own[range.clone()];
    if name.is_empty() {
        return Vec::new();
    }
    let place = utf16(own, range.clone());
    if own[..range.start].ends_with("app.") {
        if OBJECTS.iter().any(|(object, _)| *object == name) {
            return Vec::new();
        }
        let fixes = OBJECTS.iter().map(|(object, _)| Fix {
            title: t(
                format!("Change to '{object}'"),
                format!("'{object}'(으)로 바꾸기"),
            ),
            changes: FixChanges::Here(vec![TextEdit {
                range: place.clone(),
                text: object.to_string(),
            }]),
            is_preferred: object.chars().next() == name.chars().next(),
        });
        return fixes.collect();
    }
    if declaration(own, name).is_some() || own.contains(&format!("import {{ {name} }}")) {
        return Vec::new();
    }
    // Before all else, or in a page before all else in the script.
    let start = request.part.as_ref().map_or(0, |part| part.range.start);
    let others = texts[1..].iter();
    let others = others.filter(|(_, known)| declaration(&known.text, name).is_some());
    let fixes = others.map(|(document, _)| Fix {
        title: t(
            format!("Import {name} from '{document}'"),
            format!("'{document}'에서 {name} 가져오기"),
        ),
        changes: FixChanges::Here(vec![TextEdit {
            range: start..start,
            text: format!("import {{ {name} }} from \"{document}\";\n"),
        }]),
        is_preferred: true,
    });
    fixes.collect()
}

pub fn templates() -> Vec<Template> {
    let templates = [
        ("fn", "function ${1:name}(${2}) {\n\t$0\n}", false),
        ("log", "app.trace(${1:message}, ${2:1});$0", false),
        ("조회", "app.dsOrder.${1:search}();$0", false),
        ("if", "if (${EXPR}) {\n\t$0\n}", true),
        ("log", "app.trace(${EXPR}, ${1:1});$0", true),
    ];
    let templates = templates.map(|(name, text, postfix)| Template {
        name: name.into(),
        text: text.into(),
        language: None,
        postfix,
    });
    templates.into()
}

/// The UTF-16 units of places in bytes. It is quick when they come in about the order of the text.
fn counting(text: &str) -> impl FnMut(usize) -> usize + use<'_> {
    let (mut counted, mut units) = (0, 0);
    move |at| {
        match at < counted {
            true => units -= text[at..counted].encode_utf16().count(),
            false => units += text[counted..at].encode_utf16().count(),
        }
        counted = at;
        units
    }
}

/// The functions that are declared here and what is used of `app`.
fn tokens(text: &str) -> Vec<Token> {
    let names = names(text);
    let declared = |range: &Range<usize>| text[..range.start].ends_with("function ");
    let functions = names.iter().filter(|range| declared(range));
    let functions: BTreeSet<_> = functions.map(|range| &text[range.clone()]).collect();
    let mut units = counting(text);
    let found = names.into_iter().filter_map(|range| {
        let kind = match text[..range.start].ends_with('.') {
            true if text[..range.start].ends_with("app.") => TokenKind::Property,
            false if functions.contains(&text[range.clone()]) => TokenKind::Function,
            _ => return None,
        };
        let range = units(range.start)..units(range.end);
        Some(Token { range, kind })
    });
    found.collect()
}

/// The types of numbers and strings, and the parameters of `trace`.
fn hints(text: &str) -> Vec<Hint> {
    let mut units = counting(text);
    let mut found = Vec::new();
    for range in names(text) {
        let (before, rest) = (&text[..range.start], &text[range.end..]);
        if before.ends_with("app.") && text[range.clone()] == *"trace" && rest.starts_with('(') {
            let given = &rest[1..rest.find([')', '\n']).unwrap_or(rest.len())];
            let mut at = range.end + 1;
            for (value, name) in given.split(',').zip(["message:", "level:"]) {
                let start = at + value.len() - value.trim_start().len();
                at += value.len() + 1;
                if !value.trim().is_empty() {
                    found.push(Hint {
                        at: units(start),
                        label: name.into(),
                        kind: HintKind::Parameter,
                    });
                }
            }
        }
        let is_new = ["let ", "const "].iter().any(|word| before.ends_with(word));
        let kind = match rest
            .strip_prefix(" = ")
            .and_then(|value| value.chars().next())
        {
            Some('0'..='9') if is_new => ": number",
            Some('"' | '\'') if is_new => ": string",
            _ => continue,
        };
        found.push(Hint {
            at: units(range.end),
            label: kind.into(),
            kind: HintKind::Type,
        });
    }
    found
}

/// How often each function that is declared here is used here.
fn lenses(text: &str) -> Vec<Lens> {
    let mut units = counting(text);
    let names = names(text);
    let mut counts = BTreeMap::new();
    for range in &names {
        if !text[..range.start].ends_with('.') {
            *counts.entry(&text[range.clone()]).or_insert(0) += 1;
        }
    }
    let declared = names
        .into_iter()
        .filter(|range| text[..range.start].ends_with("function "));
    let lens = |range: Range<usize>| {
        let name = &text[range.clone()];
        // Without the declaration.
        let count = counts.get(name).map_or(0, |count| count - 1);
        let start = range.start - "function ".len();
        // As far as its braces go, when there are any.
        let mut depth = 0;
        let end = text[range.end..].char_indices().find(|(_, letter)| {
            depth += match letter {
                '{' => 1,
                '}' => -1,
                _ => return false,
            };
            depth <= 0
        });
        let end = end.map_or(range.end, |(at, _)| range.end + at + 1);
        // They are counted from the front.
        let start = units(start);
        Lens {
            range: start
                ..start
                    + text[range.start - "function ".len()..end]
                        .encode_utf16()
                        .count(),
            title: told_references(count),
            id: format!("{name} {}", told_references(count)),
        }
    };
    declared.map(lens).collect()
}

/// What the numbers and strings are that were declared in the lines before.
pub fn values(text: &str, line: usize) -> Vec<(usize, String)> {
    let lines = text.split('\n').enumerate().take(line);
    let value = |(line, text): (usize, &str)| {
        let text = text.trim_start();
        let text = text
            .strip_prefix("const ")
            .or_else(|| text.strip_prefix("let "))?;
        let (name, value) = text.split_once(" = ")?;
        let value = value.split(';').next()?.trim();
        let is_known = value.starts_with(|letter: char| letter.is_ascii_digit() || letter == '"');
        is_known.then(|| (line, format!("{name} = {value}")))
    };
    lines.filter_map(value).collect()
}

/// Where the name stands for a value or a type, not for a property. It knows nothing of scopes.
fn uses(text: &str, name: &str) -> Vec<Range<usize>> {
    let mut found = parsed(text, |kind| match kind {
        "property_identifier" | "private_property_identifier" => false,
        kind => kind.contains("identifier"),
    });
    found.retain(|range| text[range.clone()] == *name);
    found
}

/// All names in the code, in the order of the text.
fn names(text: &str) -> Vec<Range<usize>> {
    parsed(text, |kind| kind.contains("identifier"))
}

/// The pieces of the syntax that are wanted by their kind.
fn parsed(text: &str, wants: impl Fn(&str) -> bool) -> Vec<Range<usize>> {
    let mut parser = tree_sitter::Parser::new();
    let grammar = tree_sitter_typescript::LANGUAGE_TYPESCRIPT;
    let is_set = parser.set_language(&grammar.into()).is_ok();
    let Some(tree) = is_set.then(|| parser.parse(text, None)).flatten() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        // The parser makes up names that are missing.
        if wants(node.kind()) && !node.byte_range().is_empty() {
            found.push(node.byte_range());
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

fn prepare_rename(request: Request) -> Option<Rename> {
    let text = request.masked_text();
    let range = name_at(&text, byte(&text, request.at));
    let name = &text[range.clone()];
    declaration(&text, name)?;
    let places = uses(&text, name);
    let is_use = !name.is_empty() && places.contains(&range);
    is_use.then(|| Rename {
        range: utf16(&text, range),
        places: places
            .into_iter()
            .map(|place| utf16(&text, place))
            .collect(),
    })
}

fn rename(request: Request, new: String, texts: BTreeMap<String, Known>) -> Option<Renamed> {
    let found = prepare_rename(request.clone())?;
    let texts = all_texts(&request, texts);
    let text = &texts[0].1.text;
    let name = &text[name_at(text, byte(text, request.at))];
    let mut conflicts = Vec::new();
    if !new.chars().all(is_name) || new.starts_with(|first: char| first.is_ascii_digit()) {
        conflicts.push(Conflict {
            range: None,
            message: t(
                format!("'{new}' cannot be a name"),
                format!("'{new}'은(는) 이름으로 쓸 수 없습니다"),
            ),
        });
    }
    conflicts.extend(uses(text, &new).into_iter().map(|range| Conflict {
        range: Some(utf16(text, range)),
        message: t(
            format!("'{new}' is already used"),
            format!("'{new}'이(가) 이미 쓰이고 있습니다"),
        ),
    }));
    // `{ name }` names a property too, and that is not to change.
    let shorthands = |text: &str| {
        let mut found = parsed(text, |kind| kind.starts_with("shorthand"));
        found.retain(|range| text[range.clone()] == *name);
        found
    };
    conflicts.extend(shorthands(text).into_iter().map(|range| Conflict {
        range: Some(utf16(text, range)),
        message: t(
            format!("'{name}' is also the name of a property here"),
            format!("'{name}'은(는) 여기서 속성 이름이기도 합니다"),
        ),
    }));
    let others = texts[1..].iter();
    let others = others.filter(|(_, known)| !uses(&known.text, name).is_empty());
    let others: Vec<_> = others.collect();
    for (document, known) in &others {
        if !uses(&known.text, &new).is_empty() {
            conflicts.push(Conflict {
                range: None,
                message: t(
                    format!("'{document}' already uses '{new}'"),
                    format!("'{document}'에서 '{new}'을(를) 이미 씁니다"),
                ),
            });
        }
        if !shorthands(&known.text).is_empty() {
            conflicts.push(Conflict {
                range: None,
                message: t(
                    format!("'{name}' is also the name of a property in '{document}'"),
                    format!("'{document}'에서 '{name}'은(는) 속성 이름이기도 합니다"),
                ),
            });
        }
    }
    if !conflicts.is_empty() {
        return Some(Renamed::Conflicts(conflicts));
    }
    let edit = |range| TextEdit {
        range,
        text: new.clone(),
    };
    let edits: Vec<_> = found.places.into_iter().map(edit).collect();
    if others.is_empty() {
        return Some(Renamed::Edits(edits));
    }
    let own = DocumentChanges {
        key: request.key.clone(),
        version: request.version,
        edits,
    };
    let others = others.into_iter().map(|(document, known)| DocumentChanges {
        key: DocumentKey {
            id: document.clone(),
            generation: known.of.0,
        },
        version: known.of.1,
        edits: (uses(&known.text, name).into_iter())
            .map(|range| edit(utf16(&known.text, range)))
            .collect(),
    });
    let documents = std::iter::once(own).chain(others).collect();
    Some(Renamed::Changes(ChangeSet { documents }))
}

impl Service {
    pub fn learn(&self, snapshot: &Snapshot) {
        let known = Known {
            of: (snapshot.key.generation, snapshot.version),
            text: snapshot.text.as_str().into(),
        };
        self.texts
            .borrow_mut()
            .insert(snapshot.key.id.to_string(), known);
    }

    /// Like `answer`, for what it knows of scripts alone.
    fn answer_script<T: Send + 'static>(
        &self,
        request: Request,
        work: impl FnOnce(Request) -> Option<T> + Send + 'static,
        cx: &mut App,
    ) -> Answer<T> {
        let work = move || is_script(request.language()).then(|| work(request))?;
        self.answer(work, cx)
    }

    /// Works in the background: whoever types waits for nothing here.
    fn answer<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        cx: &mut App,
    ) -> Task<Result<T, String>> {
        if self.hangs.get() {
            return cx.spawn(async |_| std::future::pending().await);
        }
        cx.background_spawn(async move { Ok(work()) })
    }
}

impl LanguageHost for Service {
    fn completions(&self, request: Request, cx: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let answer = self.answer(move || completions(request), cx);
        let Some(Late { after, sent }) = self.late.take() else {
            return answer;
        };
        let (to, waits) = oneshot::channel();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(after).await;
            _ = to.send(answer.await);
            cx.update(sent);
        })
        .detach();
        cx.background_spawn(async move { waits.await.unwrap_or_else(|gone| Err(gone.to_string())) })
    }

    fn proposal(&self, request: Request, cx: &mut App) -> Answer<Proposal> {
        self.answer_script(request, proposal, cx)
    }

    fn signature_help(&self, request: Request, cx: &mut App) -> Answer<SignatureHelp> {
        self.answer_script(request, signature, cx)
    }

    fn hover(&self, request: Request, cx: &mut App) -> Answer<Hover> {
        self.answer_script(request, hover, cx)
    }

    fn format(
        &self,
        request: Request,
        range: Option<Range<usize>>,
        cx: &mut App,
    ) -> Answer<Vec<TextEdit>> {
        self.answer_script(request, |request| Some(format(request, range)), cx)
    }

    fn fixes(&self, request: Request, range: Range<usize>, cx: &mut App) -> Answer<Vec<Fix>> {
        let texts = self.texts.borrow().clone();
        self.answer_script(request, |request| Some(fixes(request, range, texts)), cx)
    }

    fn hints(&self, request: Request, cx: &mut App) -> Answer<Vec<Hint>> {
        self.answer(move || Some(of_scripts(&request, hints)), cx)
    }

    fn lenses(&self, request: Request, cx: &mut App) -> Answer<Vec<Lens>> {
        self.answer(move || Some(of_scripts(&request, lenses)), cx)
    }

    fn tokens(&self, request: Request, cx: &mut App) -> Answer<Vec<Token>> {
        self.answer(move || Some(of_scripts(&request, tokens)), cx)
    }

    fn prepare_rename(&self, request: Request, cx: &mut App) -> Answer<Rename> {
        self.answer_script(request, prepare_rename, cx)
    }

    fn rename(&self, request: Request, name: String, cx: &mut App) -> Answer<Renamed> {
        let texts = self.texts.borrow().clone();
        self.answer_script(request, |request| rename(request, name, texts), cx)
    }

    fn references(&self, request: Request, cx: &mut App) -> Answer<Vec<Reference>> {
        let texts = self.texts.borrow().clone();
        self.answer_script(request, |request| references(request, texts), cx)
    }

    fn definition(&self, request: Request, cx: &mut App) -> Answer<Location> {
        let texts = self.texts.borrow().clone();
        let place = |request| definition(request, texts).map(|found| found.location);
        self.answer_script(request, place, cx)
    }

    fn peek_definition(&self, request: Request, cx: &mut App) -> Answer<Peek> {
        let texts = self.texts.borrow().clone();
        self.answer_script(request, |request| definition(request, texts), cx)
    }
}

fn told_references(count: usize) -> String {
    let references = if count == 1 {
        "reference"
    } else {
        "references"
    };
    t(format!("{count} {references}"), format!("참조 {count}개"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_names_are_found_where_they_are() {
        let text = "// app.x 😀\n/*😀*/ app.grdLst; app.화면; app.\n/*😀*/ app.없음\n";
        let found = analyze(text);
        assert_eq!(found.len(), 2);
        let units: Vec<u16> = text.encode_utf16().collect();
        let name = String::from_utf16(&units[found[0].range.clone()]).unwrap();
        assert_eq!(name, "grdLst");
        let second = String::from_utf16(&units[found[1].range.clone()]).unwrap();
        assert_eq!(second, "없음");
        assert_eq!(
            byte(text, found[0].range.start),
            text.find("grdLst").unwrap()
        );
    }

    #[test]
    fn a_declaration_is_the_name_after_the_keyword() {
        let text = "function trimAll() {}\nfunction trim() {}";
        assert_eq!(declaration(text, "trim"), Some(31..35));
        assert_eq!(declaration(text, "tri"), None);
    }

    #[test]
    fn a_name_is_used_where_it_is_code() {
        let text = "let 값 = '값'; // 값\n값.값(`\n값`, \"\\\"값\", 값들, 값);\n";
        let found = uses(text, "값");
        let before = found.iter().map(|range| &text[..range.start]);
        let before: Vec<_> = before.map(|text| text.chars().count()).collect();
        let last = text.chars().count() - 4;
        assert_eq!(before, [4, 18, last]);
    }

    #[test]
    fn hints_and_tokens_are_where_they_belong() {
        let text = "/*😀*/ let 값 = 1; // app.x\nfunction 조회() {}\n조회(); app.trace('a', 2); b.trace(1);\n";
        let units: Vec<u16> = text.encode_utf16().collect();
        let of = |range: Range<usize>| String::from_utf16(&units[range]).unwrap();
        let hints = hints(text).into_iter();
        let hints: Vec<_> = hints
            .map(|hint| (of(hint.at..hint.at + 3), hint.label))
            .collect();
        let expected = [(" = ", ": number"), ("'a'", "message:"), ("2);", "level:")];
        assert_eq!(hints, expected.map(|(at, label)| (at.into(), label.into())));
        let tokens: Vec<_> = tokens(text)
            .into_iter()
            .map(|token| (of(token.range), token.kind))
            .collect();
        let expected = [
            ("조회", TokenKind::Function),
            ("조회", TokenKind::Function),
            ("trace", TokenKind::Property),
        ];
        assert_eq!(tokens, expected.map(|(word, kind)| (word.into(), kind)));
    }
}
