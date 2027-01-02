//! Two documents in memory, and saves whose answers can be late or a failure. The order of saving, typing and leaving is what this tests.

use crate::{
    service::{analyze_all, Late, Service},
    wording::{refusal, t},
};
use gpui::{
    actions, div, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, Role, StatefulInteractiveElement as _,
    Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    ActiveTheme as _, Selectable as _, Sizable as _, Theme, ThemeMode,
};
use onnode_editor::{
    apply_changes, Breakpoint, BreakpointState, ChangePreview, ChangeSet, CodeEditor, Command,
    DiffEditor, DiffEvent, Document, DocumentKey, EditError, EditorEvent, Failure, Language,
    LineValue, Location, MarkId, PreviewEvent, Running, SaveState, Snapshot, SplitEditor, TextEdit,
    Version,
};
use std::{path::PathBuf, rc::Rc, time::Duration};

actions!(
    onnode_desk,
    [
        Save,
        Run,
        Back,
        Forward,
        Compare,
        Larger,
        Smaller,
        SwitchTheme,
        SwitchFont,
        SwitchKeys,
        AnswerLate,
        ChangeElsewhere,
        Continue,
        Stop
    ]
);

const CONTEXT: &str = "OnnodeDesk";
/// The analysis waits until nobody types for this long.
const PAUSE: Duration = Duration::from_millis(300);
/// Long enough to type on meanwhile.
const LATE: Duration = Duration::from_millis(1500);

pub fn init(cx: &mut App) {
    onnode_editor::init(cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-s", Save, Some(CONTEXT)),
        KeyBinding::new("f5", Run, Some(CONTEXT)),
        KeyBinding::new("ctrl-f5", Continue, Some(CONTEXT)),
        KeyBinding::new("shift-f5", Stop, Some(CONTEXT)),
        KeyBinding::new("ctrl-k ctrl-d", Compare, Some(CONTEXT)),
        KeyBinding::new("ctrl-=", Larger, Some(CONTEXT)),
        KeyBinding::new("ctrl--", Smaller, Some(CONTEXT)),
        KeyBinding::new("ctrl-k ctrl-t", SwitchTheme, Some(CONTEXT)),
        KeyBinding::new("ctrl-k ctrl-e", SwitchFont, Some(CONTEXT)),
        KeyBinding::new("ctrl-k ctrl-m", SwitchKeys, Some(CONTEXT)),
        KeyBinding::new("ctrl-k ctrl-a", AnswerLate, Some(CONTEXT)),
        KeyBinding::new("ctrl-k ctrl-o", ChangeElsewhere, Some(CONTEXT)),
        KeyBinding::new("alt-left", Back, Some(CONTEXT)),
        KeyBinding::new("alt-right", Forward, Some(CONTEXT)),
    ]);
}

pub struct Sheet {
    pub editor: Entity<CodeEditor>,
    /// Where it is shown, but for a comparison.
    split: Entity<SplitEditor>,
    /// What the server has.
    pub stored: String,
    /// The save under way. There is one at a time, so that an older text never overwrites a newer one.
    saving: Option<Snapshot>,
    /// Saving was asked for again meanwhile.
    again: bool,
    analysis: Task<()>,
    analyses: u64,
}

/// Where to go once everything of the shown document is saved.
#[derive(Clone, Copy)]
enum Leave {
    To(usize),
    /// The window closes.
    Out,
}

fn language_of(id: &str) -> Language {
    match id.ends_with(".html") {
        true => Language::Html,
        false => Language::TypeScript,
    }
}

fn failure(command: Command, reason: &Failure) -> String {
    let command = match command {
        Command::Format => t("Format document", "문서 서식"),
        Command::FormatSelection => t("Format selection", "선택 서식"),
        Command::Fix => t("Quick fix", "빠른 수정"),
        Command::ToggleComments => t("Comment", "주석"),
        Command::Rename => t("Rename", "이름 바꾸기"),
    };
    let reason = match reason {
        Failure::NothingSelected => t("Select something first", "먼저 범위를 선택하세요").into(),
        Failure::TimedOut => t(
            "The language service does not answer",
            "언어 서비스가 응답하지 않습니다",
        )
        .into(),
        Failure::Host(error) => error.clone(),
        Failure::OutsideSelection => t(
            "Not applied: it would change text outside the selection",
            "선택 밖을 바꾸려 해서 적용하지 않았습니다",
        )
        .into(),
        Failure::NoName => t(
            "This is not a name that can be changed",
            "바꿀 수 있는 이름이 아닙니다",
        )
        .into(),
        Failure::OtherPlaces => t(
            "Not applied: it would change places that were not shown",
            "표시한 곳과 다른 곳을 바꾸려 해서 적용하지 않았습니다",
        )
        .into(),
        Failure::Edit(EditError::OutsidePart) => t(
            "Not applied: it crosses the edge of a script or style",
            "스크립트나 스타일의 경계를 넘어서 적용하지 않았습니다",
        )
        .into(),
        Failure::Edit(EditError::NestedComment) => t(
            "Not changed: there is another comment inside",
            "안에 다른 주석이 있어 바꾸지 않았습니다",
        )
        .into(),
        Failure::Edit(EditError::ReadOnly) => {
            t("The document is read-only", "읽기 전용 문서입니다").into()
        }
        Failure::Edit(error) => format!(
            "{}{}",
            t(
                "The changes do not fit the text: ",
                "수정안이 본문과 맞지 않습니다: "
            ),
            refusal(error)
        ),
    };
    format!("{command}: {reason}")
}

enum Aim {
    Place(Location),
    Back,
    Forward,
}

struct Going {
    aim: Aim,
    /// Where the user was when they asked.
    from: (usize, MarkId),
}

pub struct Desk {
    pub sheets: Vec<Sheet>,
    pub shown: usize,
    leaving: Option<Leave>,
    pub note: String,
    /// The shown document beside what the server has of it.
    pub diff: Option<Entity<DiffEditor>>,
    /// What the user is asked about before it is done, in the place of the document.
    pub preview: Option<Entity<ChangePreview>>,
    /// How long the window waits for the answer. None: `answer` is called by hand, as in the tests.
    pub delay: Option<Duration>,
    /// What is saved is also written here, as 1.txt for the first document, so that it can be looked at from outside and after the end.
    pub folder: Option<PathBuf>,
    pub fails: bool,
    pub service: Rc<Service>,
    /// What to show once its document is shown.
    going: Option<Going>,
    /// The way here, and the way forward after going back. A place is the number of the document and the mark in it.
    back: Vec<(usize, MarkId)>,
    forward: Vec<(usize, MarkId)>,
    /// The text that was run last.
    pub ran: Option<Snapshot>,
}

impl Desk {
    pub fn new(texts: &[(&str, &str)], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let service = Rc::new(Service::default());
        let sheets = texts
            .iter()
            .enumerate()
            .map(|(index, (id, text))| {
                let document = Document {
                    key: DocumentKey {
                        id: (*id).into(),
                        generation: 1,
                    },
                    text: text.to_string(),
                    language: language_of(id),
                    read_only: false,
                };
                let editor = cx.new(|cx| {
                    let mut editor = CodeEditor::new(document, window, cx);
                    editor.set_language_host(Some(service.clone()), cx);
                    editor.set_templates(crate::service::templates(), cx);
                    editor.set_margin(true, cx);
                    editor
                });
                cx.subscribe_in(
                    &editor,
                    window,
                    move |desk, _, event, window, cx| match event {
                        EditorEvent::ModifiedChanged(_) => cx.notify(),
                        EditorEvent::Edited(_) => desk.analyze(index, cx),
                        EditorEvent::GoTo(place) => desk.go_to(place.clone(), window, cx),
                        EditorEvent::Jumped(from) => {
                            // Whoever goes elsewhere here does not want to leave any more.
                            if desk.going.is_some() {
                                desk.stay(cx);
                            }
                            desk.back.push((index, *from));
                            desk.forget_forward(cx);
                        }
                        EditorEvent::CommandFailed { command, reason } => {
                            desk.note = failure(*command, reason);
                            cx.notify();
                        }
                        EditorEvent::ChangesProposed(set) => desk.preview(set.clone(), window, cx),
                        EditorEvent::BreakpointToggled { line, version } => {
                            desk.toggle_breakpoint(index, *line, *version, cx)
                        }
                        // The editor is asked where they are when it matters.
                        EditorEvent::BreakpointsMoved(_) => {}
                        EditorEvent::LensTaken { id, .. } => {
                            desk.note = t(format!("Lens: {id}"), format!("렌즈: {id}"));
                            cx.notify();
                        }
                        EditorEvent::SelectionChanged => {}
                        EditorEvent::CaretMoved(_) => cx.notify(),
                    },
                )
                .detach();
                let split = cx.new(|cx| SplitEditor::new(editor.clone(), window, cx));
                Sheet {
                    editor,
                    split,
                    stored: text.to_string(),
                    saving: None,
                    again: false,
                    analysis: Task::ready(()),
                    analyses: 0,
                }
            })
            .collect::<Vec<_>>();
        sheets[0].editor.focus_handle(cx).focus(window, cx);
        let mut desk = Self {
            sheets,
            shown: 0,
            leaving: None,
            note: String::new(),
            diff: None,
            preview: None,
            delay: None,
            folder: None,
            fails: false,
            service,
            going: None,
            back: Vec::new(),
            forward: Vec::new(),
            ran: None,
        };
        for index in 0..desk.sheets.len() {
            desk.learn(index, cx);
            desk.analyze(index, cx);
        }
        desk
    }

    /// Looks for wrong names once the typing pauses. A new edit starts the wait again.
    fn analyze(&mut self, index: usize, cx: &mut Context<Self>) {
        self.sheets[index].analysis = cx.spawn(async move |desk, cx| loop {
            cx.background_executor().timer(PAUSE).await;
            let taken = desk.update(cx, |desk, cx| {
                let editor = desk.sheets[index].editor.clone();
                let snapshot = match editor.update(cx, |editor, cx| editor.snapshot(cx)) {
                    Ok(snapshot) => snapshot,
                    // The letter may be taken back, and then there is no other edit.
                    Err(error) => return Err(error != EditError::Composing),
                };
                desk.learn_text(&snapshot);
                if desk.service.hangs.get() {
                    return Err(true);
                }
                let sheet = &mut desk.sheets[index];
                sheet.analyses += 1;
                Ok((editor, sheet.analyses, snapshot))
            });
            let (editor, id, snapshot) = match taken {
                Ok(Ok(taken)) => taken,
                Ok(Err(false)) => continue,
                _ => return,
            };
            // Nobody who types waits for this. An edit meanwhile ends this task and starts another.
            let (key, version) = (snapshot.key.clone(), snapshot.version);
            let work = async move { analyze_all(&snapshot, language_of(&snapshot.key.id)) };
            let found = cx.background_spawn(work).await;
            _ = editor.update(cx, |editor, cx| {
                editor.set_diagnostics(&key, version, id, &found, cx)
            });
            return;
        });
    }

    /// Answers the click: a line without a breakpoint gets one. Nothing could stop in an empty line.
    fn toggle_breakpoint(
        &mut self,
        index: usize,
        line: usize,
        version: Version,
        cx: &mut Context<Self>,
    ) {
        self.sheets[index].editor.update(cx, |editor, cx| {
            let Ok(snapshot) = editor.snapshot(cx) else {
                return;
            };
            let mut all = editor.breakpoints(cx);
            let count = all.len();
            all.retain(|one| one.line != line);
            if all.len() == count {
                let text = snapshot.text.split('\n').nth(line).unwrap_or_default();
                let state = match text.trim().is_empty() {
                    true => BreakpointState::Unverified,
                    false => BreakpointState::Set,
                };
                all.push(Breakpoint { line, state });
            }
            _ = editor.set_breakpoints(&snapshot.key, version, &all, cx);
        });
    }

    /// Goes to the next breakpoint, as if a program had stopped there, or ends behind the last one.
    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        let editor = self.sheets[self.shown].editor.clone();
        self.note = editor.update(cx, |editor, cx| {
            let Ok(snapshot) = editor.snapshot(cx) else {
                return t(
                    "Cannot run while something is being typed",
                    "입력 중에는 실행할 수 없습니다",
                )
                .into();
            };
            let before = editor.running_line(cx);
            let next = editor.breakpoints(cx).into_iter().find(|one| {
                one.state == BreakpointState::Set && before.is_none_or(|line| line < one.line)
            });
            let Some(Breakpoint { line, .. }) = next else {
                editor.end_running(cx);
                return t("The program has ended", "실행이 끝났습니다").into();
            };
            let values = crate::service::values(&snapshot.text, line);
            let values = values
                .into_iter()
                .map(|(line, text)| LineValue { line, text });
            let running = Running {
                line,
                values: values.collect(),
            };
            match editor.set_running(&snapshot.key, snapshot.version, running, cx) {
                Ok(()) => t(
                    format!("Stopped at line {}", line + 1),
                    format!("{}번째 줄에서 멈췄습니다", line + 1),
                ),
                Err(error) => refusal(&error),
            }
        });
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        for sheet in &self.sheets {
            sheet.editor.update(cx, |editor, cx| editor.end_running(cx));
        }
        self.note = t("The program was stopped", "실행을 멈췄습니다").into();
        cx.notify();
    }

    /// Long lines go on in the next row, in all documents.
    fn wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wraps = !self.sheets[0].editor.read(cx).soft_wrap();
        for sheet in &self.sheets {
            sheet
                .editor
                .update(cx, |editor, cx| editor.set_soft_wrap(wraps, window, cx));
        }
        cx.notify();
    }

    /// A button for a command of the editor.
    fn command(
        &self,
        command: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Button {
        let run = move |desk: &mut Self, _: &_, window: &mut Window, cx: &mut Context<Self>| {
            let editor = desk.sheets[desk.shown].editor.clone();
            editor.update(cx, |editor, cx| editor.run(command, window, cx));
        };
        Button::new(command)
            .small()
            .ghost()
            .label(label)
            .on_click(cx.listener(run))
    }

    /// Runs what is in the editor, saved or not. A letter that is not finished would be missing.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let editor = self.sheets[self.shown].editor.clone();
        self.note = match editor.update(cx, |editor, cx| editor.snapshot(cx)) {
            Ok(snapshot) => {
                let (id, version) = (&snapshot.key.id, snapshot.version.0);
                let note = t(
                    format!("Run: {id} version {version}"),
                    format!("실행: {id} 버전 {version}"),
                );
                self.ran = Some(snapshot);
                note
            }
            Err(error) => format!("{}{}", t("Not run: ", "실행 보류: "), refusal(&error)),
        };
        cx.notify();
    }

    fn learn(&mut self, index: usize, cx: &mut Context<Self>) {
        let editor = &self.sheets[index].editor;
        if let Ok(snapshot) = editor.update(cx, |editor, cx| editor.snapshot(cx)) {
            self.learn_text(&snapshot);
        }
    }

    /// The names in a page are for the page alone.
    fn learn_text(&self, snapshot: &Snapshot) {
        if language_of(&snapshot.key.id) != Language::Html {
            self.service.learn(snapshot);
        }
    }

    /// Whether the place is of the text as it is now.
    fn holds(&self, index: usize, place: &Location, cx: &App) -> bool {
        let editor = self.sheets[index].editor.read(cx);
        let now = (editor.key().generation, editor.version());
        place.of.is_none_or(|of| of == now)
    }

    /// Shows a place in another document, after this one is saved.
    fn go_to(&mut self, place: Location, window: &mut Window, cx: &mut Context<Self>) {
        let index = self
            .sheets
            .iter()
            .position(|sheet| sheet.editor.read(cx).key().id == place.document);
        let Some(index) = index else {
            return;
        };
        if self.holds(index, &place, cx) {
            self.set_out(index, Aim::Place(place), window, cx);
        } else {
            self.note = t(
                "That document has changed. Search again",
                "그 문서가 바뀌었습니다. 다시 찾으세요",
            )
            .into();
            cx.notify();
        }
    }

    /// To the place before the last jump, or forward again.
    pub fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let way = if back {
            &mut self.back
        } else {
            &mut self.forward
        };
        // The text of some may be gone.
        while let Some((index, mark)) = way.last().copied() {
            if self.sheets[index].editor.read(cx).has_mark(mark) {
                let aim = if back { Aim::Back } else { Aim::Forward };
                self.set_out(index, aim, window, cx);
                return;
            }
            way.pop();
        }
    }

    /// The way is not written down before the arrival: the document may not be left after all.
    fn set_out(&mut self, to: usize, aim: Aim, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.sheets[self.shown].editor.clone();
        if editor.read(cx).is_composing(cx) {
            self.note = t(
                "Finish the letter that is being composed first",
                "조합 중인 글자를 먼저 확정하세요",
            )
            .into();
            cx.notify();
            return;
        }
        let from = (self.shown, editor.update(cx, |editor, cx| editor.mark(cx)));
        let going = Going { aim, from };
        self.go(to, window, cx);
        if self.shown == to {
            self.arrive(going, cx);
        } else if self.leaving.is_some() {
            self.going = Some(going);
        } else {
            self.forget(from, cx);
        }
    }

    fn arrive(&mut self, Going { aim, from }: Going, cx: &mut Context<Self>) {
        let index = self.shown;
        let editor = self.sheets[index].editor.clone();
        let (target, other) = match aim {
            Aim::Place(place) => {
                let there = self.holds(index, &place, cx)
                    && editor
                        .update(cx, |editor, cx| editor.select(place.range, cx))
                        .is_ok();
                if !there {
                    self.note = t(
                        "That document has changed. Search again",
                        "그 문서가 바뀌었습니다. 다시 찾으세요",
                    )
                    .into();
                }
                self.back.push(from);
                self.forget_forward(cx);
                return;
            }
            Aim::Back => (self.back.pop(), &mut self.forward),
            Aim::Forward => (self.forward.pop(), &mut self.back),
        };
        other.push(from);
        if let Some(target) = target {
            editor.update(cx, |editor, cx| editor.go_to_mark(target.1, cx));
            self.forget(target, cx);
        }
    }

    fn forget(&mut self, (index, mark): (usize, MarkId), cx: &mut Context<Self>) {
        self.sheets[index]
            .editor
            .update(cx, |editor, _| editor.forget_mark(mark));
    }

    fn forget_forward(&mut self, cx: &mut Context<Self>) {
        for place in std::mem::take(&mut self.forward) {
            self.forget(place, cx);
        }
    }

    pub fn is_saving(&self, index: usize) -> bool {
        self.sheets[index].saving.is_some()
    }

    /// Sends the shown document off to be saved. A second one waits for the answer to the first.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_sheet(self.shown, window, cx);
    }

    fn save_sheet(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving(index) {
            self.sheets[index].again = true;
            return;
        }
        match self.sheets[index]
            .editor
            .update(cx, |editor, cx| editor.snapshot(cx))
        {
            Ok(snapshot) => {
                self.sheets[index].saving = Some(snapshot);
                self.note = t("Saving", "저장 중").into();
                if let Some(delay) = self.delay {
                    let timer = cx.background_executor().timer(delay);
                    cx.spawn_in(window, async move |desk, cx| {
                        timer.await;
                        desk.update_in(cx, |desk, window, cx| {
                            desk.answer(index, !desk.fails, window, cx)
                        })
                        .ok();
                    })
                    .detach();
                }
            }
            Err(error) => {
                self.stay(cx);
                self.note = format!("{}{}", t("Not saved yet: ", "저장 보류: "), refusal(&error));
            }
        }
        cx.notify();
    }

    /// The server's answer to the save under way.
    pub fn answer(
        &mut self,
        index: usize,
        stored: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.sheets[index].saving.take() else {
            return;
        };
        let again = std::mem::take(&mut self.sheets[index].again) || self.leaving.is_some();
        cx.notify();
        let stored = stored
            && self.folder.as_ref().is_none_or(|folder| {
                std::fs::write(folder.join(format!("{}.txt", index + 1)), &snapshot.text).is_ok()
            });
        if !stored {
            self.stay(cx);
            self.note = t(
                "Saving failed. What was typed is still here",
                "저장 실패. 편집 내용은 그대로 있습니다",
            )
            .into();
            return;
        }
        let state = self.sheets[index]
            .editor
            .update(cx, |editor, cx| editor.mark_saved(&snapshot, cx));
        self.sheets[index].stored = snapshot.text;
        if let Some(diff) = self.diff.clone().filter(|_| index == self.shown) {
            let stored = self.sheets[index].stored.clone();
            diff.update(cx, |diff, cx| diff.set_original(&stored, window, cx));
        }
        self.note = t("Saved", "저장됨").into();
        match (state, self.leaving) {
            (Ok(SaveState::Current), Some(Leave::To(to))) if index == self.shown => {
                self.show(to, window, cx)
            }
            // The next one, until there is none.
            (Ok(SaveState::Current), Some(Leave::Out)) => {
                if self.can_leave(Leave::Out, window, cx) {
                    window.remove_window();
                }
            }
            // More was typed since, and that is to be saved too.
            (Ok(SaveState::Modified), _) if again => self.save_sheet(index, window, cx),
            _ => {}
        }
    }

    /// Goes to another document as soon as nothing of this one can be lost.
    pub fn go(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.stay(cx);
        if to == self.shown {
            return;
        }
        if self.can_leave(Leave::To(to), window, cx) {
            self.show(to, window, cx);
        }
    }

    /// Whether the window may close now. If not, it closes by itself once everything is saved, also what a change
    /// has done to the other documents.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.stay(cx);
        let editor = self.sheets[self.shown].editor.clone();
        editor.update(cx, |editor, cx| editor.commit_composition(window, cx));
        self.can_leave(Leave::Out, window, cx)
    }

    /// The document is not left after all.
    fn stay(&mut self, cx: &mut Context<Self>) {
        self.leaving = None;
        if let Some(going) = self.going.take() {
            self.forget(going.from, cx);
        }
    }

    fn can_leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut left = match leave {
            Leave::To(_) => self.shown..self.shown + 1,
            Leave::Out => 0..self.sheets.len(),
        };
        let is_unsaved = |index: &usize| {
            self.is_saving(*index) || self.sheets[*index].editor.read(cx).is_modified()
        };
        if self.sheets[self.shown].editor.read(cx).is_composing(cx) {
            self.note = t(
                "Finish the letter that is being composed first",
                "조합 중인 글자를 먼저 확정하세요",
            )
            .into();
            cx.notify();
        } else if let Some(index) = left.find(is_unsaved) {
            self.leaving = Some(leave);
            self.save_sheet(index, window, cx);
        } else {
            return true;
        }
        false
    }

    /// Larger or smaller letters in all documents.
    fn resize(&mut self, by: f32, cx: &mut Context<Self>) {
        for sheet in &self.sheets {
            sheet.editor.update(cx, |editor, cx| {
                let mut font = editor.font().clone();
                let own = f32::from(cx.theme().mono_font_size);
                font.size = Some(font.size.unwrap_or(own) + by);
                editor.set_font(font, cx);
            });
        }
    }

    /// Another family of letters in all documents, or that of the theme again.
    fn switch_font(&mut self, cx: &mut Context<Self>) {
        for sheet in &self.sheets {
            sheet.editor.update(cx, |editor, cx| {
                let mut font = editor.font().clone();
                font.family = match font.family {
                    Some(_) => None,
                    None => Some("Courier New".into()),
                };
                editor.set_font(font, cx);
            });
        }
    }

    /// Renaming with F4 in place of F2, or as it was.
    fn switch_keys(&mut self, cx: &mut Context<Self>) {
        let mut all = onnode_editor::keys(cx).into_iter();
        let is_own = all.any(|one| one.command == "rename" && one.keys != one.defaults);
        let settings = match is_own {
            true => Default::default(),
            false => [("rename".to_string(), vec!["f4".to_string()])].into(),
        };
        self.note = match onnode_editor::set_keys(settings, &[CONTEXT], cx) {
            Ok(()) if is_own => t("Rename: F2", "이름 바꾸기: F2").into(),
            Ok(()) => t("Rename: F4", "이름 바꾸기: F4").into(),
            Err(problems) => t(
                format!("The keys were not changed: {problems:?}"),
                format!("키를 바꾸지 못했습니다: {problems:?}"),
            ),
        };
        cx.notify();
    }

    /// As if somebody else had written into the first document that is not shown.
    fn change_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = usize::from(self.shown == 0);
        let Some(sheet) = self.sheets.get(index) else {
            return;
        };
        let changed = sheet.editor.update(cx, |editor, cx| {
            let snapshot = editor.snapshot(cx)?;
            let edit = TextEdit {
                range: 0..0,
                text: "// 다른 곳\n".into(),
            };
            editor.edit(&snapshot.key, snapshot.version, &[edit], window, cx)
        });
        self.note = match changed {
            Ok(_) => t("Another document was changed", "다른 문서가 바뀌었습니다").into(),
            Err(error) => refusal(&error),
        };
        cx.notify();
    }

    fn editors(&self) -> Vec<Entity<CodeEditor>> {
        let editors = self.sheets.iter().map(|sheet| sheet.editor.clone());
        editors.collect()
    }

    /// Shows what would change in all documents, for the user to say yes or no.
    fn preview(&mut self, set: ChangeSet, window: &mut Window, cx: &mut Context<Self>) {
        let mut sources = Vec::new();
        for editor in self.editors() {
            let id = editor.read(cx).key().id.clone();
            if !set.documents.iter().any(|document| document.key.id == id) {
                continue;
            }
            match editor.update(cx, |editor, cx| editor.snapshot(cx)) {
                Ok(snapshot) => sources.push(snapshot),
                Err(error) => {
                    self.note = format!(
                        "{}{}",
                        t("No preview: ", "미리 볼 수 없습니다: "),
                        refusal(&error)
                    );
                    cx.notify();
                    return;
                }
            }
        }
        let preview = match ChangePreview::new(set, &sources, window, cx) {
            Ok(preview) => preview,
            Err(problems) => {
                let names = problems.iter().map(|(key, _)| key.id.to_string());
                let names = names.collect::<Vec<_>>().join(", ");
                self.note = t(
                    format!("Changed meanwhile: {names}. Try again"),
                    format!("그사이 바뀐 문서가 있습니다: {names}. 다시 시도하세요"),
                );
                cx.notify();
                return;
            }
        };
        let font = self.sheets[self.shown].editor.read(cx).font().clone();
        preview.update(cx, |preview, cx| preview.set_font(font, cx));
        cx.subscribe_in(&preview, window, |desk, preview, event, window, cx| {
            // One that is no longer shown.
            if desk.preview.as_ref() != Some(preview) {
                return;
            }
            if *event == PreviewEvent::Apply {
                let set = preview.read(cx).changes().clone();
                match apply_changes(&set, &desk.editors(), window, cx) {
                    Ok(done) => {
                        desk.note = {
                            let count = done.len();
                            let documents = if count == 1 { "document" } else { "documents" };
                            t(
                                format!("Changed {count} {documents}. Nothing is saved yet"),
                                format!("문서 {count}개를 바꿨습니다. 아직 저장하지 않았습니다"),
                            )
                        };
                        for index in 0..desk.sheets.len() {
                            desk.learn(index, cx);
                        }
                    }
                    Err(problems) => {
                        desk.note =
                            t("No document was changed", "아무 문서도 바꾸지 않았습니다").into();
                        preview.update(cx, |preview, cx| preview.show_problems(problems, cx));
                        cx.notify();
                        return;
                    }
                }
            }
            desk.preview = None;
            desk.sheets[desk.shown]
                .editor
                .focus_handle(cx)
                .focus(window, cx);
            cx.notify();
        })
        .detach();
        preview.focus_handle(cx).focus(window, cx);
        self.preview = Some(preview);
        cx.notify();
    }

    /// Shows the document beside what the server has of it, or alone again.
    pub fn compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview = None;
        let sheet = &self.sheets[self.shown];
        self.diff = match self.diff.take() {
            Some(_) => None,
            None => {
                let (stored, editor) = (sheet.stored.clone(), sheet.editor.clone());
                let diff = cx.new(|cx| DiffEditor::new(&stored, editor, window, cx));
                cx.subscribe(&diff, |desk, _, event, cx| {
                    if let DiffEvent::RestoreFailed(error) = event {
                        desk.note = format!(
                            "{}{}",
                            t("Could not be undone: ", "되돌리지 못했습니다: "),
                            refusal(error)
                        );
                        cx.notify();
                    }
                })
                .detach();
                Some(diff)
            }
        };
        sheet.editor.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn show(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        // The others are asked about it from now on, as it was left.
        self.learn(self.shown, cx);
        self.shown = to;
        self.diff = None;
        self.preview = None;
        if let Some(going) = self.going.take() {
            self.arrive(going, cx);
        }
        self.sheets[to].editor.focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.sheets.iter().enumerate().map(|(index, sheet)| {
            let editor = sheet.editor.read(cx);
            let mark = if editor.is_modified() { " *" } else { "" };
            Button::new(("document", index))
                .small()
                .ghost()
                .selected(index == self.shown)
                .label(format!("{}{mark}", editor.key().id))
                .on_click(cx.listener(move |desk, _, window, cx| desk.go(index, window, cx)))
        });
        let tabs = tabs.collect::<Vec<_>>();
        let editor = self.sheets[self.shown].editor.read(cx);
        let (wraps, caret) = (editor.soft_wrap(), editor.caret(cx));
        let (line, column) = (caret.line + 1, caret.column + 1);
        let place = t(
            format!("Line {line}, column {column}"),
            format!("{line}줄 {column}칸"),
        );
        let commands = [
            self.command("find", t("Find", "찾기"), cx),
            self.command("complete", t("Complete", "완성"), cx),
        ];
        div()
            .flex()
            .flex_col()
            .size_full()
            .key_context(CONTEXT)
            .on_action(cx.listener(|desk, _: &Save, window, cx| desk.save(window, cx)))
            .on_action(cx.listener(|desk, _: &Run, _, cx| desk.run(cx)))
            .on_action(cx.listener(|desk, _: &Continue, _, cx| desk.go_on(cx)))
            .on_action(cx.listener(|desk, _: &Stop, _, cx| desk.stop(cx)))
            .on_action(cx.listener(|desk, _: &Larger, _, cx| desk.resize(1., cx)))
            .on_action(cx.listener(|desk, _: &Smaller, _, cx| desk.resize(-1., cx)))
            .on_action(|_: &SwitchTheme, window, cx| {
                let mode = match cx.theme().mode.is_dark() {
                    true => ThemeMode::Light,
                    false => ThemeMode::Dark,
                };
                Theme::change(mode, Some(window), cx);
            })
            .on_action(cx.listener(|desk, _: &SwitchFont, _, cx| desk.switch_font(cx)))
            .on_action(cx.listener(|desk, _: &SwitchKeys, _, cx| desk.switch_keys(cx)))
            .on_action(cx.listener(|desk, _: &AnswerLate, _, cx| {
                let this = cx.weak_entity();
                let sent = move |cx: &mut App| {
                    _ = this.update(cx, |desk, cx| {
                        desk.note = t(
                            "The late completions were sent",
                            "늦은 완성 목록을 보냈습니다",
                        )
                        .into();
                        cx.notify();
                    });
                };
                *desk.service.late.borrow_mut() = Some(Late {
                    after: LATE,
                    sent: Box::new(sent),
                });
                desk.note = t(
                    "The next completions will be late",
                    "다음 완성 목록은 늦게 옵니다",
                )
                .into();
                cx.notify();
            }))
            .on_action(cx.listener(|desk, _: &ChangeElsewhere, window, cx| {
                desk.change_elsewhere(window, cx)
            }))
            .on_action(cx.listener(|desk, _: &Compare, window, cx| desk.compare(window, cx)))
            .on_action(cx.listener(|desk, _: &Back, window, cx| desk.travel(true, window, cx)))
            .on_action(cx.listener(|desk, _: &Forward, window, cx| desk.travel(false, window, cx)))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .p_1()
                    .children(tabs)
                    .child(
                        Button::new("wrap")
                            .small()
                            .ghost()
                            .selected(wraps)
                            .label(t("Wrap lines", "자동 줄바꿈"))
                            .on_click(cx.listener(|desk, _, window, cx| desk.wrap(window, cx))),
                    )
                    .children(commands)
                    .child(
                        Button::new("fails")
                            .small()
                            .ghost()
                            .selected(self.fails)
                            .label(t("Saving fails", "저장 실패로 응답"))
                            .on_click(cx.listener(|desk, _, _, cx| {
                                desk.fails = !desk.fails;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("hangs")
                            .small()
                            .ghost()
                            .selected(self.service.hangs.get())
                            .label(t("Language service stops", "언어 서비스 멈춤"))
                            .on_click(cx.listener(|desk, _, _, cx| {
                                desk.service.hangs.set(!desk.service.hangs.get());
                                cx.notify();
                            })),
                    )
                    .child(div().id("caret").child(place))
                    .child(
                        div()
                            .id("note")
                            .role(Role::Status)
                            .aria_label(self.note.clone())
                            .child(self.note.clone()),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(match (&self.preview, &self.diff) {
                        (Some(preview), _) => preview.clone().into_any_element(),
                        (_, Some(diff)) => diff.clone().into_any_element(),
                        _ => self.sheets[self.shown].split.clone().into_any_element(),
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{EntityInputHandler as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use onnode_editor::{Completion, LanguageHost, Request};

    fn desk(cx: &mut TestAppContext) -> (Entity<Desk>, &mut VisualTestContext) {
        desk_of(&[("A", "가"), ("B", "나")], cx)
    }

    fn desk_of<'a>(
        texts: &[(&str, &str)],
        cx: &'a mut TestAppContext,
    ) -> (Entity<Desk>, &'a mut VisualTestContext) {
        cx.update(init);
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let desk = cx.new(|cx| Desk::new(texts, window, cx));
            made = Some(desk.clone());
            Root::new(desk, window, cx)
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (made.unwrap(), cx)
    }

    fn go(desk: &Entity<Desk>, cx: &mut VisualTestContext, to: usize) {
        desk.update_in(cx, |desk, window, cx| desk.go(to, window, cx));
        cx.run_until_parked();
    }

    fn answer(desk: &Entity<Desk>, cx: &mut VisualTestContext, stored: bool) {
        desk.update_in(cx, |desk, window, cx| desk.answer(0, stored, window, cx));
        cx.run_until_parked();
    }

    /// The document shown, what the server has of A, and whether A is modified.
    fn seen(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> (usize, String, bool) {
        desk.read_with(cx, |desk, cx| {
            let sheet = &desk.sheets[0];
            (
                desk.shown,
                sheet.stored.clone(),
                sheet.editor.read(cx).is_modified(),
            )
        })
    }

    #[gpui::test]
    fn what_is_typed_during_a_save_stays_a_change(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        cx.simulate_input("x");
        cx.simulate_keystrokes("ctrl-s");
        cx.simulate_input("y");
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (0, "x가".into(), true));
        let b = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
        let b = b.update_in(cx, |editor, _, cx| {
            (editor.snapshot(cx).unwrap(), editor.is_modified())
        });
        assert_eq!((b.0.text.as_str(), b.0.version.0, b.1), ("나", 0, false));
    }

    #[gpui::test]
    fn a_document_is_left_only_when_its_last_letter_is_saved(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        cx.simulate_input("x");
        go(&desk, cx, 1);
        cx.simulate_input("y");
        answer(&desk, cx, true);
        // The first answer did not cover the y: a second save is under way.
        assert_eq!(seen(&desk, cx), (0, "x가".into(), true));
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (1, "xy가".into(), false));
        cx.simulate_input("z");
        assert_eq!(seen(&desk, cx).1, "xy가");
        // Back again: the caret and the history are still there.
        desk.update_in(cx, |desk, window, cx| desk.show(0, window, cx));
        cx.run_until_parked();
        let a = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        assert_eq!(a.read_with(cx, |editor, cx| editor.selection(cx)), 2..2);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(
            a.update_in(cx, |editor, _, cx| editor.snapshot(cx).unwrap().text),
            "가"
        );
    }

    #[gpui::test]
    fn a_failed_save_keeps_the_document_and_can_be_tried_again(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        cx.simulate_input("x");
        go(&desk, cx, 1);
        answer(&desk, cx, false);
        assert_eq!(seen(&desk, cx), (0, "가".into(), true));
        go(&desk, cx, 1);
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (1, "x가".into(), false));
    }

    #[gpui::test]
    fn saving_twice_saves_what_came_between(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        cx.simulate_input("x");
        cx.simulate_keystrokes("ctrl-s");
        cx.simulate_input("y");
        cx.simulate_keystrokes("ctrl-s");
        answer(&desk, cx, true);
        assert!(desk.read_with(cx, |desk, _| desk.is_saving(0)));
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (0, "xy가".into(), false));
        // A failure forgets the second request; the change stays.
        cx.simulate_input("z");
        cx.simulate_keystrokes("ctrl-s ctrl-s");
        answer(&desk, cx, false);
        assert!(!desk.read_with(cx, |desk, _| desk.is_saving(0)));
        assert_eq!(seen(&desk, cx), (0, "xy가".into(), true));
    }

    /// Who types Korean nearly always has a letter that is not finished, and a click at the button of the window does not end it.
    #[gpui::test]
    fn a_window_closed_with_an_unfinished_letter_saves_it(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        editor.update_in(cx, |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "한", None, window, cx)
        });
        assert!(!desk.update_in(cx, |desk, window, cx| desk.may_close(window, cx)));
        assert!(desk.read_with(cx, |desk, _| desk.is_saving(0)));
        desk.update_in(cx, |desk, window, cx| desk.answer(0, true, window, cx));
        let stored = desk.read_with(&cx.cx, |desk, _| desk.sheets[0].stored.clone());
        assert_eq!(stored, "한가");
        assert!(cx.cx.windows().is_empty());
    }

    #[gpui::test]
    fn the_window_stays_until_everything_is_saved(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        let close = |cx: &mut VisualTestContext| {
            desk.update_in(cx, |desk, window, cx| desk.may_close(window, cx))
        };
        assert!(close(cx));
        cx.simulate_input("x");
        assert!(!close(cx));
        answer(&desk, cx, false);
        assert_eq!((seen(&desk, cx).2, cx.windows().len()), (true, 1));
        assert!(!close(cx));
        cx.simulate_input("y");
        answer(&desk, cx, true);
        assert_eq!(cx.windows().len(), 1);
        desk.update_in(cx, |desk, window, cx| desk.answer(0, true, window, cx));
        assert_eq!(
            desk.read_with(&cx.cx, |desk, _| desk.sheets[0].stored.clone()),
            "xy가"
        );
        assert!(cx.cx.windows().is_empty());
    }

    fn text(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> String {
        let editor = desk.read_with(cx, |desk, _| desk.sheets[desk.shown].editor.clone());
        editor.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text)
    }

    fn pause(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(PAUSE * 2);
        cx.run_until_parked();
    }

    const FORM: &str = "// 조회 버튼 😀\r\nfunction onclick() {\r\n  \r\n  trim();\r\n}\r\n";
    const COMMON: &str = "// 공통\r\nexport function trim() {}\r\n";

    /// A day with the editor, except that no input method of Windows takes part.
    #[gpui::test]
    fn the_first_demonstration(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("조회 버튼", FORM), ("공통 함수", COMMON)], cx);
        let form = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        cx.simulate_keystrokes("end");
        for letter in ["주", "석"] {
            form.update_in(cx, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(None, letter, None, window, cx);
                editor.replace_text_in_range(None, letter, window, cx);
            });
        }
        cx.simulate_keystrokes("down down end");
        cx.simulate_input("app.g");
        cx.simulate_keystrokes("enter");
        assert!(text(&desk, cx)
            .starts_with("// 조회 버튼 😀주석\nfunction onclick() {\n  app.grdList\n  trim();"));
        // A wrong name is found, and gone to.
        cx.simulate_keystrokes("backspace");
        pause(cx);
        cx.simulate_keystrokes("ctrl-home f8");
        let caret = form.read_with(cx, |editor, cx| editor.selection(cx));
        assert_eq!(caret, 41..41);
        cx.simulate_keystrokes("ctrl-right");
        cx.simulate_input("t");
        // The declaration is in the other document, so this one is saved first.
        // The list is up again, and would take the arrow.
        cx.simulate_keystrokes("escape down left left left f12");
        assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 0);
        answer(&desk, cx, true);
        assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 1);
        let common = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
        let found = common.read_with(cx, |editor, cx| editor.selection(cx));
        assert_eq!(found, 22..26);
        // Back, a last letter, saved at once, and away and back again.
        go(&desk, cx, 0);
        cx.simulate_input("끝");
        cx.simulate_keystrokes("ctrl-s");
        let last = (
            text(&desk, cx),
            form.read_with(cx, |editor, cx| editor.selection(cx)),
        );
        go(&desk, cx, 1);
        answer(&desk, cx, true);
        assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 1);
        go(&desk, cx, 0);
        let now = (
            text(&desk, cx),
            form.read_with(cx, |editor, cx| editor.selection(cx)),
        );
        assert_eq!(now, last);
        assert_eq!(seen(&desk, cx), (0, last.0, false));
    }

    #[gpui::test]
    fn a_service_that_hangs_stops_nothing_else(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("조회 버튼", ""), ("공통 함수", COMMON)], cx);
        desk.read_with(cx, |desk, _| desk.service.hangs.set(true));
        cx.simulate_input("app.g");
        cx.simulate_keystrokes("ctrl-space f12 ctrl-shift-space ctrl-k ctrl-i");
        cx.simulate_input("x");
        assert_eq!(text(&desk, cx), "app.gx");
        cx.simulate_keystrokes("ctrl-s");
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (0, "app.gx".into(), false));
        cx.simulate_keystrokes("f5");
        assert_eq!(
            desk.read_with(cx, |desk, _| desk.ran.clone().unwrap().text),
            "app.gx"
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&desk, cx), "");
        // It answers again, and the next letter gets its list.
        desk.read_with(cx, |desk, _| desk.service.hangs.set(false));
        cx.simulate_input("app.g");
        cx.simulate_keystrokes("tab");
        assert_eq!(text(&desk, cx), "app.grdList");
    }

    #[gpui::test]
    fn a_late_answer_does_not_replace_a_newer_list(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("조회 버튼", "")], cx);
        cx.simulate_input("app");
        cx.simulate_keystrokes("ctrl-k ctrl-a");
        cx.simulate_input(".");
        let labels = |cx: &mut VisualTestContext| -> Vec<String> {
            desk.read_with(cx, |desk, cx| {
                let found = desk.sheets[0].editor.read(cx).completions().iter();
                found.map(|item| item.label.clone()).collect()
            })
        };
        assert!(labels(cx).is_empty());
        cx.simulate_input("g");
        assert_eq!(labels(cx), ["grdList"]);
        let note = |cx: &mut VisualTestContext| desk.read_with(cx, |desk, _| desk.note.clone());
        assert_eq!(note(cx), "The next completions will be late");
        cx.executor().advance_clock(LATE * 2);
        cx.run_until_parked();
        assert_eq!(note(cx), "The late completions were sent");
        assert_eq!(labels(cx), ["grdList"]);
        cx.simulate_keystrokes("enter");
        assert_eq!(text(&desk, cx), "app.grdList");
    }

    #[gpui::test]
    fn what_is_saved_can_be_read_from_outside(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        let folder = std::env::temp_dir().join(format!("onnode-stored-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        desk.update(cx, |desk, _| desk.folder = Some(folder.clone()));
        cx.simulate_input("x");
        cx.simulate_keystrokes("ctrl-s");
        answer(&desk, cx, true);
        let written = std::fs::read_to_string(folder.join("1.txt"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(written.unwrap(), "x가");
        // The folder is gone, so this is not saved.
        cx.simulate_input("y");
        cx.simulate_keystrokes("ctrl-s");
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (0, "x가".into(), true));
    }

    #[gpui::test]
    fn a_change_elsewhere_during_the_preview_changes_no_document(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("조회 버튼", "trim(1);\n"), ("공통 함수", COMMON)], cx);
        go(&desk, cx, 1);
        let at = crate::place_of_byte(COMMON, COMMON.find("trim").unwrap()).unwrap();
        desk.update(cx, |desk, cx| {
            desk.sheets[1]
                .editor
                .update(cx, |editor, cx| editor.select(at..at, cx).unwrap())
        });
        cx.simulate_keystrokes("ctrl-k ctrl-m f4");
        cx.simulate_input("clean");
        cx.simulate_keystrokes("enter");
        assert!(desk.read_with(cx, |desk, _| desk.preview.is_some()));
        cx.simulate_keystrokes("ctrl-k ctrl-o enter");
        let texts = desk.update(cx, |desk, cx| {
            let editors = desk.editors().into_iter();
            let texts =
                editors.map(|one| one.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text));
            texts.collect::<Vec<_>>()
        });
        let common = crate::with_lf(COMMON);
        assert_eq!(texts, ["// 다른 곳\ntrim(1);\n", common.as_str()]);
        // It was tried, and the user is told.
        desk.read_with(cx, |desk, _| {
            assert_eq!(desk.note, "No document was changed");
            assert!(desk.preview.is_some());
        });
        cx.simulate_keystrokes("escape ctrl-k ctrl-m");
        let keys = cx.update(|_, cx| onnode_editor::keys(cx));
        assert!(keys.iter().all(|one| one.keys == one.defaults));
    }

    #[gpui::test]
    fn nothing_runs_without_the_letter_being_composed(cx: &mut TestAppContext) {
        let (desk, cx) = desk(cx);
        let a = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        a.update_in(cx, |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "하", None, window, cx)
        });
        cx.simulate_keystrokes("f5");
        assert!(desk.read_with(cx, |desk, _| desk.ran.is_none()));
    }

    /// Where the selection of the shown document is.
    fn caret(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
        let editor = desk.read_with(cx, |desk, _| desk.sheets[desk.shown].editor.clone());
        editor.read_with(cx, |editor, cx| editor.selection(cx))
    }

    #[gpui::test]
    fn f12_during_a_save_waits_for_the_last_letter(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("A", "trim"), ("공통 함수", COMMON)], cx);
        let shown = |cx: &mut VisualTestContext| desk.read_with(cx, |desk, _| desk.shown);
        cx.simulate_input(";");
        cx.simulate_keystrokes("ctrl-s");
        cx.simulate_input(";");
        cx.simulate_keystrokes("f12");
        assert_eq!(shown(cx), 0);
        // The first answer is about the text before the second letter.
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (0, ";trim".into(), true));
        // The second fails: nothing is left, and nothing is gone to later either.
        answer(&desk, cx, false);
        assert_eq!(seen(&desk, cx), (0, ";trim".into(), true));
        cx.simulate_keystrokes("ctrl-s");
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (0, ";;trim".into(), false));
        go(&desk, cx, 1);
        assert_eq!(caret(&desk, cx), 0..0);
        // Asked for again, it goes to the place.
        go(&desk, cx, 0);
        cx.simulate_input(";");
        cx.simulate_keystrokes("f12");
        answer(&desk, cx, false);
        cx.simulate_keystrokes("f12");
        answer(&desk, cx, true);
        assert_eq!(seen(&desk, cx), (1, ";;;trim".into(), false));
        assert_eq!(caret(&desk, cx), 22..26);
    }

    /// Hands every question on and notes whether the answer was there at once.
    struct Watched(Rc<Service>, std::cell::Cell<Option<bool>>);

    impl LanguageHost for Watched {
        fn completions(
            &self,
            request: Request,
            cx: &mut App,
        ) -> Task<Result<Vec<Completion>, String>> {
            let answer = self.0.completions(request, cx);
            self.1.set(Some(answer.is_ready()));
            answer
        }
    }

    #[gpui::test]
    fn the_service_works_apart_from_the_typing(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("A", ""), ("B", "")], cx);
        let watched = desk.update(cx, |desk, cx| {
            let watched = Rc::new(Watched(desk.service.clone(), Default::default()));
            desk.sheets[0].editor.update(cx, |editor, cx| {
                editor.set_language_host(Some(watched.clone()), cx)
            });
            watched
        });
        cx.simulate_input("app.");
        assert_eq!(watched.1.get(), Some(false));
        let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        editor.read_with(cx, |editor, _| assert_eq!(editor.completions().len(), 4));
    }

    /// The document shown, its selection, and how high the caret is in the window.
    fn place(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> (usize, usize, Option<f32>) {
        cx.run_until_parked();
        let (shown, editor) = desk.read_with(cx, |desk, _| {
            (desk.shown, desk.sheets[desk.shown].editor.clone())
        });
        editor.update_in(cx, |editor, window, cx| {
            let at = editor.selection(cx).start;
            let bounds = editor.bounds_for_range(at..at, Default::default(), window, cx);
            (shown, at, bounds.map(|bounds| f32::from(bounds.top())))
        })
    }

    fn long(name: &str) -> String {
        let lines = (0..200).map(|line| format!("function {name}{line}() {{}}\n"));
        lines.collect()
    }

    fn line(desk: &Entity<Desk>, cx: &mut VisualTestContext, line: usize) {
        cx.simulate_keystrokes("ctrl-g");
        cx.simulate_input(&line.to_string());
        cx.simulate_keystrokes("enter");
        // So that the line is not where a jump would put it.
        cx.simulate_keystrokes("up up up up up up up up up up up up down");
        place(desk, cx);
    }

    fn there(desk: &Entity<Desk>, cx: &mut VisualTestContext, to: usize, name: &str) {
        desk.update_in(cx, |desk, window, cx| {
            let editor = desk.sheets[to].editor.clone();
            let text = editor.update(cx, |editor, cx| editor.snapshot(cx)).unwrap();
            let start = text.text.find(name).unwrap();
            let start = text.text[..start].encode_utf16().count();
            let place = Location {
                document: text.key.id.clone(),
                range: start..start,
                of: Some((text.key.generation, text.version)),
            };
            desk.go_to(place, window, cx)
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_way_back_goes_through_both_documents(cx: &mut TestAppContext) {
        let (a, b) = (long("가"), long("b"));
        let (desk, cx) = desk_of(&[("A", &a), ("B", &b)], cx);
        line(&desk, cx, 100);
        let a1 = place(&desk, cx);
        line(&desk, cx, 40);
        let a2 = place(&desk, cx);
        assert!(a1.2.is_some() && a2.2.is_some() && a1.1 != a2.1);
        there(&desk, cx, 1, "b150");
        line(&desk, cx, 90);
        let b1 = place(&desk, cx);
        line(&desk, cx, 10);
        let b2 = place(&desk, cx);
        // The jump of `line` came from b1, and that into the document from a2.
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx), b1);
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx).0, 1);
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx), a2);
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx), a1);
        for _ in 0..4 {
            cx.simulate_keystrokes("alt-right");
        }
        assert_eq!(place(&desk, cx), b2);
        // A jump from the middle of the way ends what was ahead.
        for _ in 0..3 {
            cx.simulate_keystrokes("alt-left");
        }
        assert_eq!(place(&desk, cx), a2);
        cx.simulate_keystrokes("ctrl-shift-down");
        let next = place(&desk, cx);
        assert_ne!(next, a2);
        cx.simulate_keystrokes("alt-right");
        assert_eq!(place(&desk, cx), next);
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx), a2);
    }

    #[gpui::test]
    fn a_place_moves_with_its_text_or_goes(cx: &mut TestAppContext) {
        let text = long("가");
        let (desk, cx) = desk_of(&[("A", &text), ("B", "")], cx);
        line(&desk, cx, 100);
        let from = place(&desk, cx);
        there(&desk, cx, 0, "function 가0(");
        // The jump within the document is that of the host here, and no command. So it takes one.
        cx.simulate_keystrokes("ctrl-shift-down");
        cx.simulate_keystrokes("ctrl-home");
        cx.simulate_input("한😀\n\n");
        cx.simulate_keystrokes("alt-left alt-left");
        let now = place(&desk, cx);
        assert_eq!((now.1, now.2), (from.1 + 5, from.2));
        // Undo takes the lines away again, and forward and back is where it was.
        cx.simulate_keystrokes("ctrl-shift-down");
        cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z ctrl-z ctrl-z");
        assert_eq!(self::text(&desk, cx), text);
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx), from);
        // With the text gone, the place is no more.
        cx.simulate_keystrokes("ctrl-shift-down");
        cx.simulate_keystrokes("ctrl-a delete");
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx).1, 0);
        assert!(desk.read_with(cx, |desk, _| desk.back.is_empty()));
    }

    #[gpui::test]
    fn the_way_is_as_it_was_when_a_document_is_not_left(cx: &mut TestAppContext) {
        let (a, b) = (long("가"), long("b"));
        let (desk, cx) = desk_of(&[("A", &a), ("B", &b)], cx);
        there(&desk, cx, 1, "b150");
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx).0, 0);
        cx.simulate_input("x");
        for stored in [false, true] {
            cx.simulate_keystrokes("alt-right");
            assert_eq!(place(&desk, cx).0, 0);
            answer(&desk, cx, stored);
            assert_eq!(place(&desk, cx).0, stored as usize);
        }
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx).0, 0);
        // A place found in a text that has changed since is not gone to.
        let place_then = desk.read_with(cx, |_, _| Location {
            document: "B".into(),
            range: 3..3,
            of: Some((1, onnode_editor::Version(5))),
        });
        desk.update_in(cx, |desk, window, cx| desk.go_to(place_then, window, cx));
        assert_eq!(place(&desk, cx).0, 0);
        assert!(desk.read_with(cx, |desk, _| desk.note.contains("has changed")));
    }

    #[gpui::test]
    fn references_lead_to_the_other_document(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("조회", "trim(1); // trim\n"), ("공통 함수", COMMON)], cx);
        cx.simulate_keystrokes("shift-f12");
        // The call here and the declaration there, and not the comment.
        cx.simulate_keystrokes("up enter");
        cx.run_until_parked();
        let shown = desk.read_with(cx, |desk, _| desk.shown);
        assert_eq!((shown, caret(&desk, cx)), (1, 22..26));
        cx.simulate_keystrokes("alt-left");
        assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 0);
    }

    #[gpui::test]
    fn the_other_document_is_asked_about_as_it_was_left(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("A", "trim(1);"), ("공통 함수", COMMON)], cx);
        go(&desk, cx, 1);
        cx.simulate_input("한😀");
        desk.update_in(cx, |desk, window, cx| desk.go(0, window, cx));
        desk.update_in(cx, |desk, window, cx| desk.answer(1, true, window, cx));
        // At once, before the pause after which a text is analysed.
        cx.simulate_keystrokes("f12");
        assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 1);
        assert_eq!(caret(&desk, cx), 25..29);
    }

    #[gpui::test]
    fn a_jump_while_a_document_is_saved_stays_there(cx: &mut TestAppContext) {
        let (a, b) = (long("가"), long("b"));
        for ahead in [false, true] {
            let (desk, cx) = desk_of(&[("A", &a), ("B", &b)], cx);
            line(&desk, cx, 100);
            let first = place(&desk, cx);
            there(&desk, cx, 1, "b150");
            let mut other = 0;
            if ahead {
                // Forward to B from A, and so A is the one that is saved.
                cx.simulate_keystrokes("alt-left");
                other = 1;
            }
            cx.simulate_input("x");
            cx.simulate_keystrokes(if ahead { "alt-right" } else { "alt-left" });
            line(&desk, cx, 40);
            let here = place(&desk, cx);
            desk.update_in(cx, |desk, window, cx| desk.answer(here.0, true, window, cx));
            assert_eq!(place(&desk, cx), here);
            assert_eq!(here.0, 1 - other);
            // The way back begins with the last jump and still leads to the first document.
            cx.simulate_keystrokes("alt-left");
            assert_eq!(place(&desk, cx).0, 1 - other);
            cx.simulate_keystrokes("alt-left");
            if !ahead {
                assert_eq!(place(&desk, cx), first);
            }
        }
    }

    #[gpui::test]
    fn a_failed_save_forgets_where_the_user_was_going(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("A", &long("가")), ("B", &long("b"))], cx);
        there(&desk, cx, 1, "b150");
        cx.simulate_input("x");
        cx.simulate_keystrokes("alt-left");
        desk.update_in(cx, |desk, window, cx| desk.answer(1, false, window, cx));
        assert!(desk.read_with(cx, |desk, _| desk.going.is_none()));
        // The window that waits to be closed is not kept open by what was asked before.
        cx.simulate_keystrokes("alt-left");
        desk.update_in(cx, |desk, window, cx| assert!(!desk.may_close(window, cx)));
        assert!(desk.read_with(cx, |desk, _| desk.going.is_none() && desk.leaving.is_some()));
    }

    #[gpui::test]
    fn the_host_lays_out_and_mends(cx: &mut TestAppContext) {
        let messy = "function 가() {\ntrim(app.grd);  \n}\n";
        let (desk, cx) = desk_of(&[("A", messy), ("공통 함수", COMMON)], cx);
        cx.simulate_keystrokes("shift-alt-f");
        cx.run_until_parked();
        let laid = "function 가() {\n  trim(app.grd);\n}\n";
        assert_eq!(text(&desk, cx), laid);
        // The import, and then another name.
        cx.simulate_keystrokes("down home right right right");
        cx.simulate_keystrokes("ctrl-.");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let import = "import { trim } from \"공통 함수\";\n";
        assert_eq!(text(&desk, cx), format!("{import}{laid}"));
        cx.simulate_keystrokes("end left left");
        cx.simulate_keystrokes("ctrl-.");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let mended = laid.replace("app.grd", "app.grdList");
        assert_eq!(text(&desk, cx), format!("{import}{mended}"));
        cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
        assert_eq!(text(&desk, cx), messy);
        cx.simulate_keystrokes("ctrl-k ctrl-f");
        assert!(desk.read_with(cx, |desk, _| desk.note.contains("Select something")));
    }

    #[gpui::test]
    fn the_way_back_right_after_an_edit_leads_to_the_text(cx: &mut TestAppContext) {
        let text = long("가");
        let (desk, cx) = desk_of(&[("A", &text), ("B", "")], cx);
        line(&desk, cx, 100);
        let from = place(&desk, cx).1;
        cx.simulate_keystrokes("ctrl-shift-down");
        desk.update_in(cx, |desk, window, cx| {
            let editor = desk.sheets[0].editor.clone();
            editor.update(cx, |editor, cx| {
                let text = editor.snapshot(cx).unwrap();
                let edit = onnode_editor::TextEdit {
                    range: 0..0,
                    text: "한\n".into(),
                };
                editor
                    .edit(&text.key, text.version, &[edit], window, cx)
                    .unwrap();
            });
            desk.travel(true, window, cx);
        });
        assert_eq!(place(&desk, cx).1, from + 2);
    }

    #[gpui::test]
    fn a_name_is_changed_where_nothing_stands_against_it(cx: &mut TestAppContext) {
        let own = "let 값 = 1;\nlet b = '값';\nf(값);\n";
        let (desk, cx) = desk_of(&[("A", own), ("공통 함수", COMMON)], cx);
        cx.simulate_keystrokes("right right right right");
        for (name, expected) in [
            ("b", own.to_string()),
            ("1a", own.to_string()),
            (
                "금액",
                "let 금액 = 1;\nlet b = '값';\nf(금액);\n".to_string(),
            ),
        ] {
            cx.simulate_keystrokes("f2");
            cx.run_until_parked();
            cx.simulate_input(name);
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
            assert_eq!(text(&desk, cx), expected);
        }
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&desk, cx), own);
        // On a keyword.
        cx.simulate_keystrokes("ctrl-home f2");
        cx.run_until_parked();
        assert!(desk.read_with(cx, |desk, _| desk.note.contains("Rename")));
    }

    #[gpui::test]
    fn a_name_is_changed_in_code_and_nowhere_else(cx: &mut TestAppContext) {
        let own = "let x = 1; /* x\nx */ const r = /x/; const s = `x${x}`; o = { x: 2 }; o.x;\n";
        let (desk, cx) = desk_of(&[("A", own), ("B", "`${y}`")], cx);
        let rename = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("ctrl-home right right right right f2");
            cx.run_until_parked();
            cx.simulate_input("z");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
        };
        rename(cx);
        let changed = own.replace("let x", "let z").replace("${x}", "${z}");
        assert_eq!(text(&desk, cx), changed);

        // Used in the other document, and where another name would change the object too.
        for own in ["let y = 1;\n", "let x = 1; o = { x };\n"] {
            let (desk, cx) = desk_of(&[("A", own), ("B", "`${y}`")], cx);
            rename(cx);
            assert_eq!(text(&desk, cx), own);
        }
    }

    #[gpui::test]
    fn a_name_is_changed_in_all_documents_or_in_none(cx: &mut TestAppContext) {
        let (own, other) = ("let 값 = 1;\n값;\n", "// 값\nf(값, '값');\n");
        let (desk, cx) = desk_of(&[("A", own), ("B", other), ("C", "c")], cx);
        let texts = |cx: &mut VisualTestContext| {
            desk.update(cx, |desk, cx| {
                let texts = desk.sheets.iter().map(|sheet| {
                    let editor = sheet.editor.clone();
                    editor.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text)
                });
                texts.collect::<Vec<_>>()
            })
        };
        let rename = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("ctrl-home right right right right f2");
            cx.run_until_parked();
            cx.simulate_input("금액");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let preview = desk.read_with(cx, |desk, _| desk.preview.clone());
            preview.unwrap()
        };
        let preview = rename(cx);
        assert_eq!(texts(cx), [own, other, "c"]);
        cx.simulate_keystrokes("escape");
        assert!(desk.read_with(cx, |desk, _| desk.preview.is_none()));
        drop(preview);
        // The other document changes while the user looks.
        rename(cx);
        let b = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
        let put = |text: &str, cx: &mut VisualTestContext| {
            b.update_in(cx, |editor, window, cx| {
                editor.replace_text_in_range(None, text, window, cx)
            });
            cx.run_until_parked();
        };
        put("x", cx);
        cx.simulate_keystrokes("enter");
        let changed = format!("x{other}");
        assert_eq!(texts(cx), [own, changed.as_str(), "c"]);
        assert!(desk.read_with(cx, |desk, cx| {
            desk.preview
                .as_ref()
                .is_some_and(|preview| !preview.read(cx).can_apply())
        }));
        cx.simulate_keystrokes("enter escape");
        assert_eq!(texts(cx)[0], own);
        pause(cx);
        // Asked again, it is right.
        rename(cx);
        cx.simulate_keystrokes("enter");
        let changed = "x// 값\nf(금액, '값');\n";
        assert_eq!(texts(cx), ["let 금액 = 1;\n금액;\n", changed, "c"]);
        assert!(desk.read_with(cx, |desk, _| desk.preview.is_none()));
        // The window closes only when the other document is saved too.
        let close = |cx: &mut VisualTestContext| {
            desk.update_in(cx, |desk, window, cx| desk.may_close(window, cx))
        };
        assert!(!close(cx));
        answer(&desk, cx, true);
        assert!(desk.read_with(cx, |desk, _| desk.is_saving(1)));
        desk.update_in(cx, |desk, window, cx| desk.answer(1, false, window, cx));
        let stored = |cx: &mut VisualTestContext| {
            desk.read_with(cx, |desk, _| desk.sheets[1].stored.clone())
        };
        assert_eq!(stored(cx), other);
        assert!(!close(cx));
        assert!(desk.read_with(cx, |desk, _| !desk.is_saving(0) && desk.is_saving(1)));
        desk.update_in(cx, |desk, _, cx| desk.stay(cx));
        desk.update_in(cx, |desk, window, cx| desk.answer(1, true, window, cx));
        assert_eq!(stored(cx), changed);
        assert!(close(cx));
    }

    #[gpui::test]
    fn statements_become_a_function_here_or_elsewhere(cx: &mut TestAppContext) {
        let own = "function 가() {\n  app.trace('$1');\n}\n";
        let extract = |choice: &str, cx: &mut TestAppContext| {
            let (desk, cx) = desk_of(&[("A", own), ("공통 함수", COMMON)], cx);
            cx.simulate_keystrokes("down home shift-end ctrl-.");
            cx.run_until_parked();
            cx.simulate_keystrokes(choice);
            cx.run_until_parked();
            assert_eq!(text(&desk, cx), own);
            assert!(desk.read_with(cx, |desk, _| desk.preview.is_some()));
            cx.simulate_keystrokes("enter");
            let other = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
            let other = other.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text);
            let own = text(&desk, cx);
            cx.simulate_keystrokes("ctrl-z");
            (own, other, text(&desk, cx))
        };
        let called = "function 가() {\n  newFunction();\n}\n";
        let made = "function newFunction() {\n  app.trace('$1');\n}\n";
        let common = COMMON.replace('\r', "");
        let here = extract("enter", cx);
        assert_eq!(
            here,
            (format!("{called}\n{made}"), common.clone(), own.into())
        );
        let there = extract("down enter", cx);
        let import = "import { newFunction } from \"공통 함수\";\n";
        let moved = format!("{common}\nexport {made}");
        assert_eq!(there, (format!("{import}{called}"), moved, own.into()));
    }

    #[gpui::test]
    fn a_change_since_the_last_save_is_put_back(cx: &mut TestAppContext) {
        let own = "하나\n둘\n셋\n";
        let (desk, cx) = desk_of(&[("A", own), ("B", "")], cx);
        cx.simulate_input("1");
        cx.simulate_keystrokes("ctrl-end");
        cx.simulate_input("3");
        cx.simulate_keystrokes("ctrl-k ctrl-d");
        let wait = |cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(150));
            cx.run_until_parked();
        };
        wait(cx);
        cx.simulate_keystrokes("f7 ctrl-alt-z");
        assert_eq!(text(&desk, cx), "하나\n둘\n셋\n3");
        // After a save there is nothing to put back.
        cx.simulate_keystrokes("ctrl-s");
        answer(&desk, cx, true);
        wait(cx);
        cx.simulate_keystrokes("f7 ctrl-alt-z");
        assert_eq!(text(&desk, cx), "하나\n둘\n셋\n3");
        cx.simulate_keystrokes("ctrl-k ctrl-d");
        assert!(desk.read_with(cx, |desk, _| desk.diff.is_none()));
        cx.simulate_input("4");
        assert_eq!(text(&desk, cx), "하나\n4둘\n셋\n3");
    }

    #[gpui::test]
    fn the_keys_of_the_host_and_the_editor_go_together(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("A", "")], cx);
        let set = |cx: &mut VisualTestContext, keys: &str| {
            let settings = [("rename".to_string(), vec![keys.to_string()])];
            cx.update(|_, cx| onnode_editor::set_keys(settings.into(), &[CONTEXT], cx))
        };
        assert_eq!(set(cx, "f2"), Ok(()));
        assert!(set(cx, "ctrl-s").is_err());
        assert!(set(cx, "ctrl-k").is_err());
        cx.simulate_keystrokes("ctrl-= ctrl-= ctrl--");
        let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        let size = editor.read_with(cx, |editor, _| editor.font().size);
        let own = cx.update(|_, cx| f32::from(cx.theme().mono_font_size));
        assert_eq!(size, Some(own + 1.));
        let is_dark = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().mode.is_dark());
        let before = is_dark(cx);
        cx.simulate_keystrokes("ctrl-k ctrl-t");
        assert_ne!(is_dark(cx), before);
    }

    #[gpui::test]
    fn a_script_in_a_page_is_edited_in_two_panes(cx: &mut TestAppContext) {
        let page =
            "<p>app.x 😀</p>\n<script>\n  app.g\n</script>\n<style>\n  .a { co }\n</style>\n";
        let (desk, cx) = desk_of(&[("화면.html", page), ("B", COMMON)], cx);
        let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        let place = |piece: &str| {
            let end = page.find(piece).unwrap() + piece.len();
            page[..end].encode_utf16().count()
        };
        let labels = |cx: &mut VisualTestContext| -> Vec<String> {
            editor.read_with(cx, |editor, _| {
                let found = editor.completions().iter();
                found.map(|item| item.label.clone()).collect()
            })
        };
        let ask = |at: usize, cx: &mut VisualTestContext| {
            editor.update(cx, |editor, cx| {
                editor.select(at..at, cx).unwrap();
                editor.ask_completions(cx);
            });
            cx.run_until_parked();
        };
        ask(place("app.x"), cx);
        assert!(labels(cx).is_empty());
        ask(place("co"), cx);
        assert_eq!(labels(cx), ["color"]);
        cx.simulate_keystrokes("escape ctrl-\\");
        ask(place("app.g"), cx);
        assert_eq!(labels(cx), ["grdList"]);
        cx.simulate_keystrokes("enter");
        let done = page.replace("app.g", "app.grdList");
        assert_eq!(text(&desk, cx), done);
        cx.simulate_input("x");
        pause(cx);
        // The wrong name in the script is found, and the same in the page is none.
        cx.simulate_keystrokes("ctrl-home f8");
        let caret = editor.read_with(cx, |editor, cx| editor.selection(cx).start);
        assert_eq!(caret, place("app.g") - 1);
        cx.simulate_keystrokes("f8");
        let caret = editor.read_with(cx, |editor, cx| editor.selection(cx).start);
        assert_eq!(caret, place("app.g") - 1);
        cx.simulate_keystrokes("shift-f6 ctrl-z ctrl-z");
        assert_eq!(text(&desk, cx), page);
        // A proposal in the script, a word of it taken, and the rest dropped: both panes have the word alone.
        let at = place("app.g");
        editor.update(cx, |editor, cx| editor.select(at..at, cx).unwrap());
        cx.simulate_keystrokes("enter");
        cx.simulate_input("return");
        pause(cx);
        let left = |cx: &mut VisualTestContext| {
            editor.read_with(cx, |editor, _| editor.proposal().map(String::from))
        };
        assert_eq!(left(cx).as_deref(), Some(" app.dsOrder.count > 0;"));
        cx.simulate_keystrokes("ctrl-right");
        cx.run_until_parked();
        assert_eq!(left(cx).as_deref(), Some(".dsOrder.count > 0;"));
        cx.simulate_keystrokes("escape shift-f6");
        assert_eq!(left(cx), None);
        assert_eq!(
            text(&desk, cx),
            page.replace("app.g", "app.g\n  return app")
        );
    }

    #[gpui::test]
    fn the_type_that_is_wanted_comes_first(cx: &mut TestAppContext) {
        let (desk, cx) = desk_of(&[("A", ""), ("B", "")], cx);
        let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        for (kind, first) in [
            ("Dataset", "dsOrder"),
            ("Grid", "grdList"),
            ("Form", "화면"),
        ] {
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input(&format!("let a: {kind} = app."));
            cx.run_until_parked();
            let labels = editor.read_with(cx, |editor, _| {
                let found = editor.completions().iter();
                found.map(|item| item.label.clone()).collect::<Vec<_>>()
            });
            assert_eq!((labels.len(), labels[0].as_str()), (4, first));
            cx.simulate_keystrokes("enter");
            assert_eq!(text(&desk, cx), format!("let a: {kind} = app.{first}"));
        }
    }

    #[gpui::test]
    fn a_program_stops_at_the_breakpoints(cx: &mut TestAppContext) {
        let code = "const a = 1;\nfunction f() {\n  f();\n}\n\nf();";
        let (desk, cx) = desk_of(&[("A", code)], cx);
        let lines = |desk: &Entity<Desk>, cx: &mut VisualTestContext| {
            let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
            editor.update(cx, |editor, cx| {
                let all = editor.breakpoints(cx);
                let lines: Vec<_> = all.into_iter().map(|one| (one.line, one.state)).collect();
                (lines, editor.running_line(cx))
            })
        };
        use BreakpointState::*;
        cx.simulate_keystrokes("down down f9 down down f9 down f9");
        let all = vec![(2, Set), (4, Unverified), (5, Set)];
        assert_eq!(lines(&desk, cx), (all.clone(), None));
        for stopped in [Some(2), Some(5), None, Some(2)] {
            cx.simulate_keystrokes("ctrl-f5");
            assert_eq!(lines(&desk, cx), (all.clone(), stopped));
        }
        cx.simulate_keystrokes("shift-f5 f9");
        assert_eq!(lines(&desk, cx), (all[..2].to_vec(), None));
        // What is said of the function around the caret.
        pause(cx);
        cx.simulate_keystrokes("up up up ctrl-k ctrl-l enter");
        let note = desk.read_with(cx, |desk, _| desk.note.clone());
        assert_eq!(note, "Lens: f 2 references");
    }
}
