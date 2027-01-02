//! What a host of 0.4.2 has written against. It has to compile as it is with every later 0.4: a change that breaks it breaks the hosts.
//! Nothing here runs an editor; the compiler is the test.

#![allow(dead_code, clippy::single_range_in_vec_init)]

use gpui::{App, AppContext as _, Context, Entity, Task, Window};
use onnode_editor::*;
use std::rc::Rc;

/// A match without a wildcard: a new variant is a change the hosts have to hear of.
fn every_event(event: &EditorEvent) -> &'static str {
    match event {
        EditorEvent::Edited(Version(_)) => "edited",
        EditorEvent::ModifiedChanged(_) => "modified",
        EditorEvent::SelectionChanged => "selection",
        EditorEvent::CaretMoved(LineColumn { .. }) => "caret",
        EditorEvent::GoTo(Location { .. }) => "go to",
        EditorEvent::Jumped(_) => "jumped",
        EditorEvent::ChangesProposed(_) => "changes",
        EditorEvent::BreakpointToggled {
            line: _,
            version: _,
        } => "breakpoint",
        EditorEvent::BreakpointsMoved(_) => "breakpoints",
        EditorEvent::LensTaken { id: _, version: _ } => "lens",
        EditorEvent::CommandFailed { command, reason } => every_failure(*command, reason),
    }
}

fn every_failure(command: Command, reason: &Failure) -> &'static str {
    match command {
        Command::Format | Command::FormatSelection | Command::Fix => {}
        Command::Rename | Command::ToggleComments => {}
    }
    match reason {
        Failure::NothingSelected | Failure::TimedOut | Failure::OutsideSelection => "no",
        Failure::NoName | Failure::OtherPlaces => "no name",
        Failure::Host(_) => "host",
        Failure::Edit(error) => every_error(error),
    }
}

fn every_error(error: &EditError) -> &'static str {
    match error {
        EditError::Composing | EditError::ReadOnly | EditError::Stale => "later",
        EditError::OutOfBounds | EditError::SplitsCharacter | EditError::Overlapping => "wrong",
        EditError::Unsaved | EditError::OutsidePart | EditError::NotCompared => "refused",
        EditError::NestedComment | EditError::NotOpen | EditError::Duplicate => "refused",
    }
}

fn every_other(save: SaveState, diff: &DiffEvent, preview: &PreviewEvent, severity: Severity) {
    match save {
        SaveState::Current | SaveState::Modified | SaveState::Ignored => {}
    }
    match diff {
        DiffEvent::Compared | DiffEvent::RestoreFailed(_) => {}
    }
    match preview {
        PreviewEvent::Apply | PreviewEvent::Cancel => {}
    }
    match severity {
        Severity::Error | Severity::Warning | Severity::Information | Severity::Hint => {}
    }
    match BreakpointState::Set {
        BreakpointState::Disabled | BreakpointState::Unverified | BreakpointState::Set => {}
    }
    match Pane::First {
        Pane::First | Pane::Second => {}
    }
    match SplitDirection::LeftRight {
        SplitDirection::LeftRight | SplitDirection::TopBottom => {}
    }
    match DiffLayout::default() {
        DiffLayout::SideBySide | DiffLayout::Inline => {}
    }
    match (CompletionTrigger::Invoked, HintKind::Parameter) {
        // These two may grow: a host has a wildcard arm.
        (CompletionTrigger::Character(_), _) | (_, HintKind::Type) => {}
        _ => {}
    }
    match Language::Html {
        Language::TypeScript | Language::JavaScript | Language::Html | Language::Css => {}
        Language::Plain => {}
    }
}

/// A host that answers everything, with the signatures as they are.
struct Service;

impl LanguageHost for Service {
    fn completions(&self, request: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let _: (&DocumentKey, Version, u64, usize) =
            (&request.key, request.version, request.id, request.at);
        let _: (String, Language, &[LanguagePart], String) = (
            request.text(),
            request.language(),
            request.parts(),
            request.masked_text(),
        );
        let _: Option<CompletionTrigger> = request.completion_trigger();
        let edit = TextEdit {
            range: 0..0,
            text: "name".into(),
        };
        let one = Completion::new("name", edit)
            .detail("a name")
            .kind(CompletionKind::Function)
            .snippet();
        Task::ready(Ok(vec![one]))
    }

    fn completion_triggers(&self) -> &[char] {
        &['.', '"']
    }

    fn proposal(&self, _: Request, _: &mut App) -> Answer<Proposal> {
        Task::ready(Ok(None))
    }

    fn signature_help(&self, _: Request, _: &mut App) -> Answer<SignatureHelp> {
        let parameter = Parameter::new("a: number").documentation("the first");
        let signature = Signature::new("f(a: number)", vec![parameter], 0).documentation("does");
        Task::ready(Ok(Some(SignatureHelp::new(vec![signature], 0))))
    }

    fn hover(&self, _: Request, _: &mut App) -> Answer<Hover> {
        Task::ready(Ok(Some(Hover {
            range: 0..1,
            text: "text".into(),
        })))
    }

    fn definition(&self, request: Request, _: &mut App) -> Answer<Location> {
        Task::ready(Ok(Some(Location {
            document: request.key.id.clone(),
            range: 0..1,
            of: Some((request.key.generation, request.version)),
        })))
    }

    fn peek_definition(&self, _: Request, _: &mut App) -> Answer<Peek> {
        Task::ready(Ok(None))
    }

    fn format(&self, _: Request, _: Option<Utf16Range>, _: &mut App) -> Answer<Vec<TextEdit>> {
        Task::ready(Ok(Some(Vec::new())))
    }

    fn fixes(&self, _: Request, _: Utf16Range, _: &mut App) -> Answer<Vec<Fix>> {
        Task::ready(Ok(Some(vec![Fix {
            title: "Mend".into(),
            changes: FixChanges::Here(Vec::new()),
            is_preferred: true,
        }])))
    }

    fn prepare_rename(&self, _: Request, _: &mut App) -> Answer<Rename> {
        Task::ready(Ok(Some(Rename {
            range: 0..1,
            places: vec![0..1],
        })))
    }

    fn rename(&self, _: Request, _: String, _: &mut App) -> Answer<Renamed> {
        let conflict = Conflict {
            range: None,
            message: "taken".into(),
        };
        Task::ready(Ok(Some(Renamed::Conflicts(vec![conflict]))))
    }

    fn highlights(&self, _: Request, _: &mut App) -> Answer<Vec<Highlight>> {
        Task::ready(Ok(Some(vec![Highlight::new(0..1).write()])))
    }

    fn hints(&self, _: Request, _: &mut App) -> Answer<Vec<Hint>> {
        Task::ready(Ok(Some(vec![Hint {
            at: 0,
            label: "a:".into(),
            kind: HintKind::Parameter,
        }])))
    }

    fn tokens(&self, _: Request, _: &mut App) -> Answer<Vec<Token>> {
        Task::ready(Ok(None))
    }

    fn lenses(&self, _: Request, _: &mut App) -> Answer<Vec<Lens>> {
        Task::ready(Ok(None))
    }

    fn references(&self, _: Request, _: &mut App) -> Answer<Vec<Reference>> {
        Task::ready(Ok(None))
    }
}

/// The smallest host: everything else has an answer already.
struct Small;

impl LanguageHost for Small {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }
}

/// How the three views are made.
fn made(window: &mut Window, cx: &mut App) {
    let document = || Document {
        key: DocumentKey {
            id: "a.ts".into(),
            generation: 1,
        },
        text: "let a;".into(),
        language: Language::TypeScript,
        read_only: false,
    };
    let editor: Entity<CodeEditor> = cx.new(|cx| CodeEditor::new(document(), window, cx));
    editor.update(cx, |editor, cx| {
        editor.set_language_host(Some(Rc::new(Small)), cx)
    });
    let _: Entity<SplitEditor> = cx.new(|cx| SplitEditor::new(editor.clone(), window, cx));
    let other: Entity<CodeEditor> = cx.new(|cx| CodeEditor::new(document(), window, cx));
    let _: Entity<DiffEditor> = cx.new(|cx| DiffEditor::new("let b;", other, window, cx));
    let _ = cx.subscribe(&editor, |_, event: &EditorEvent, _| {
        every_event(event);
    });
    let lens = Lens {
        range: 0..3,
        title: "Run".into(),
        id: "run".into(),
    };
    let template = Template {
        name: "if".into(),
        text: "if ($1) {\n\t$0\n}".into(),
        language: Some(Language::TypeScript),
        postfix: false,
    };
    let font = EditorFont {
        family: Some("Consolas".into()),
        size: Some(14.),
        line_height: Some(20.),
    };
    let _ = (lens, template, font);
}

/// What a host calls on one editor.
fn one_editor(
    editor: &mut CodeEditor,
    document: Document,
    window: &mut Window,
    cx: &mut Context<CodeEditor>,
) -> Result<(), EditError> {
    let key: DocumentKey = editor.key().clone();
    let version: Version = editor.version();
    let _: (bool, bool, bool) = (
        editor.is_read_only(),
        editor.is_composing(cx),
        editor.is_modified(),
    );
    let snapshot: Snapshot = editor.snapshot(cx)?;
    let _: (&DocumentKey, Version, &String) = (&snapshot.key, snapshot.version, &snapshot.text);
    let _: &[LanguagePart] = snapshot.parts();
    let _: Snapshot = Snapshot::new(key.clone(), version, "text", Language::TypeScript);
    let _: SaveState = editor.mark_saved(&snapshot, cx)?;
    editor.reload(document, window, cx)?;
    editor.commit_composition(window, cx);
    editor.cancel_composition(window, cx);
    let selection: Utf16Range = editor.selection(cx);
    editor.select(selection, cx)?;
    let edit = TextEdit {
        range: 0..0,
        text: "a".into(),
    };
    let _: Version = editor.edit(&key, version, std::slice::from_ref(&edit), window, cx)?;
    let _: Version = editor.insert_snippet(&key, version, &edit, window, cx)?;

    editor.set_language_host(Some(Rc::new(Service)), cx);
    let _: &[Completion] = editor.completions();
    editor.ask_completions(cx);
    let part = LanguagePart {
        language: Language::JavaScript,
        range: 0..1,
    };
    let found = Diagnostic::new(0..1, Severity::Hint, "unused")
        .unnecessary()
        .part(part);
    editor.set_diagnostics(&key, version, 1, &[found.deprecated()], cx)?;
    editor.set_hints(true, cx);
    editor.set_proposals(true, cx);
    let _: (bool, bool, Option<&str>) = (
        editor.shows_hints(),
        editor.asks_proposals(),
        editor.proposal(),
    );
    editor.ask_proposal(cx);
    editor.take_proposal(true, window, cx);
    editor.format(window, cx);
    editor.format_selection(window, cx);
    editor.show_fixes(window, cx);
    editor.rename(window, cx);
    editor.find_references(window, cx);
    editor.peek_definition(window, cx);
    editor.show_lenses(window, cx);
    editor.expand_selection(cx);
    editor.shrink_selection(cx);
    editor.go_to_function(true, cx);

    editor.set_margin(true, cx);
    let breakpoint = Breakpoint {
        line: 0,
        state: BreakpointState::Set,
    };
    editor.set_breakpoints(&key, version, &[breakpoint], cx)?;
    let _: Vec<Breakpoint> = editor.breakpoints(cx);
    editor.toggle_breakpoint(cx);
    let value = LineValue {
        line: 0,
        text: "1".into(),
    };
    let running = Running {
        line: 0,
        values: vec![value],
    };
    editor.set_running(&key, version, running, cx)?;
    let _: Option<usize> = editor.running_line(cx);
    editor.end_running(cx);
    let _: bool = editor.has_margin();

    let mark: MarkId = editor.mark(cx);
    let _: bool = editor.has_mark(mark) && editor.go_to_mark(mark, cx);
    editor.forget_mark(mark);
    let font: EditorFont = editor.font().clone();
    editor.set_font(font, cx);
    editor.set_tab_size(4, cx);
    editor.set_soft_wrap(!editor.soft_wrap(), window, cx);
    editor.set_templates(Vec::<Template>::new(), cx);
    let _: bool = editor.run("find", window, cx);
    let _: LineColumn = editor.caret(cx);
    Ok(())
}

fn split_view(split: &mut SplitEditor, window: &mut Window, cx: &mut Context<SplitEditor>) {
    let _: &Entity<CodeEditor> = split.editor();
    let _: bool = split.split(SplitDirection::TopBottom, window, cx) && split.is_split(cx);
    let _: (Pane, SplitDirection) = (split.active_pane(), split.direction());
    split.set_direction(SplitDirection::LeftRight, cx);
    split.activate(Pane::Second, window, cx);
    split.unsplit(cx);
}

fn comparison(diff: &mut DiffEditor, window: &mut Window, cx: &mut Context<DiffEditor>) {
    let _: &Entity<CodeEditor> = diff.editor();
    let layout: DiffLayout = diff.layout();
    diff.set_layout(layout, cx);
    diff.set_original("text", window, cx);
    let first: Option<ChangeId> = diff.changes().map(|(id, _): (ChangeId, &Change)| id).next();
    let _: bool = diff.is_current(cx);
    let at: Option<ChangeId> = diff.change_at_caret(cx);
    diff.go_to_change(true, cx);
    if let Some(id) = first.or(at) {
        let _: Result<Version, EditError> = diff.restore_change(id, window, cx);
    }
}

fn changes_of_many(
    set: ChangeSet,
    sources: &[Snapshot],
    editors: &[Entity<CodeEditor>],
    window: &mut Window,
    cx: &mut App,
) {
    let preview: Result<Entity<ChangePreview>, ChangeProblems> =
        ChangePreview::new(set.clone(), sources, window, cx);
    if let Ok(preview) = preview {
        preview.update(cx, |preview, cx| {
            let _: (&ChangeSet, &Entity<DiffEditor>, usize, bool) = (
                preview.changes(),
                preview.diff(),
                preview.chosen(),
                preview.can_apply(),
            );
            preview.choose(0, window, cx);
            preview.set_font(EditorFont::default(), cx);
            preview.show_problems(ChangeProblems::new(), cx);
        });
    }
    let one = DocumentChanges {
        key: sources[0].key.clone(),
        version: sources[0].version,
        edits: Vec::<TextEdit>::new(),
    };
    let set = ChangeSet {
        documents: vec![one],
    };
    let applied: Result<Vec<(DocumentKey, Version)>, ChangeProblems> =
        apply_changes(&set, editors, window, cx);
    let _ = applied;
}

fn keys_of_the_host(cx: &mut App) {
    init(cx);
    let known: Vec<CommandKeys> = keys(cx);
    let _: Option<(&'static str, &Vec<String>, &'static [&'static str])> =
        (known.first()).map(|one| (one.command, &one.keys, one.defaults));
    let mut settings = KeySettings::new();
    settings.insert("find-next".to_string(), vec!["f4".to_string()]);
    let problems: Result<(), Vec<KeyProblem>> = set_keys(settings, &["Host"], cx);
    for problem in problems.err().unwrap_or_default() {
        match problem {
            KeyProblem::UnknownCommand(_) => {}
            KeyProblem::Unreadable {
                command: _,
                keys: _,
            } => {}
            KeyProblem::Types {
                command: _,
                keys: _,
            } => {}
            KeyProblem::Taken {
                command: _,
                keys: _,
                by: _,
            } => {}
        }
    }
}

#[test]
fn the_contract_of_0_4_2_compiles() {}
