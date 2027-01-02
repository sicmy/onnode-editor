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
#[path = "desk_tests.rs"]
mod tests;
