//! `onnode-editor-demo --measure <file>`: opens documents of several sizes and types into them. The times end when the frame is painted by the CPU;
//! what the graphics card and the screen add is not in them. `frame` begins with the edit and has the wait for the next frame in it, which Windows
//! sets and which is long on a hidden desktop. `draw` begins when the frame does. `edit` is the call alone, `done` also what it sets off before
//! anything else can happen, such as bringing the other pane up to the text. All are times that went by, not times of the processor.

use crate::{service::Service, wording::t};
use futures::channel::oneshot;
use gpui::{
    canvas, div, App, AppContext as _, AsyncWindowContext, Context, Entity,
    EntityInputHandler as _, Focusable as _, IntoElement, ParentElement as _, Render, Styled as _,
    Task, WeakEntity, Window,
};
use onnode_editor::{
    Answer, CodeEditor, Completion, Document, DocumentKey, Language, LanguageHost, Lens, Request,
    SplitDirection, SplitEditor,
};
use std::{
    cell::Cell,
    fmt::Write as _,
    rc::Rc,
    time::{Duration, Instant},
};

const OPENS: usize = 5;
const LETTERS: usize = 100;

/// Gets the beginning and the end of the next frame.
type Painted = oneshot::Sender<(Instant, Instant)>;

pub struct Measure {
    editor: Option<Entity<CodeEditor>>,
    split: Option<Entity<SplitEditor>>,
    painted: Rc<Cell<Option<Painted>>>,
}

impl Render for Measure {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (begun, painted) = (Instant::now(), self.painted.clone());
        let probe = canvas(
            |_, _, _| (),
            move |_, _, _, _| {
                if let Some(to) = painted.take() {
                    _ = to.send((begun, Instant::now()));
                }
            },
        );
        // Painted last.
        div()
            .size_full()
            .children(self.editor.clone().filter(|_| self.split.is_none()))
            .children(self.split.clone())
            .child(probe.absolute())
    }
}

/// What the editor has beside the text.
#[derive(Clone, Copy)]
enum With {
    Nothing,
    Service,
    /// One for each function, and nothing else of a service: what they cost in the editor.
    Lenses,
    Panes,
}

struct Lenses;

impl LanguageHost for Lenses {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }

    fn lenses(&self, request: Request, cx: &mut App) -> Answer<Vec<Lens>> {
        cx.background_spawn(async move {
            let text = request.text();
            let mut at = 0;
            let lenses = text.split_inclusive('\n').filter_map(|line| {
                let start = at;
                at += line.encode_utf16().count();
                line.contains("function ").then(|| Lens {
                    range: start..at - 1,
                    title: t("0 references", "참조 0개").into(),
                    id: String::new(),
                })
            });
            Ok(Some(lenses.collect()))
        })
    }
}

fn source(lines: usize) -> String {
    let mut text = String::new();
    for line in 0..lines {
        _ = match line % 5 {
            0 => writeln!(text, "// {line}번째 조회 함수 😀"),
            1 => writeln!(text, "function search{line}(id: number, name: string) {{"),
            2 => writeln!(text, "  const row = {{ id, name, at: `${{id}}:{line}` }};"),
            3 => writeln!(text, "  return row.id + {line};"),
            _ => writeln!(text, "}}"),
        };
    }
    text
}

/// The bytes only this process has.
fn memory() -> usize {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::GetCurrentProcess,
        };
        let mut found: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        let size = std::mem::size_of_val(&found) as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut found).cast(), size) != 0 {
            return found.PrivateUsage;
        }
    }
    0
}

fn list(times: &[Duration]) -> String {
    let times = times
        .iter()
        .map(|time| format!("{:.3}", time.as_secs_f64() * 1000.));
    format!("[{}]", times.collect::<Vec<_>>().join(","))
}

fn summary(times: &[Duration]) -> String {
    let mut times = times.to_vec();
    times.sort();
    let at = |part: f64| times[((times.len() as f64 * part).ceil() as usize).max(1) - 1];
    format!(
        "{{\"median\":{:.3},\"p95\":{:.3},\"max\":{:.3}}}",
        at(0.5).as_secs_f64() * 1000.,
        at(0.95).as_secs_f64() * 1000.,
        at(1.).as_secs_f64() * 1000.
    )
}

impl Measure {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, file: String) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            let done = Self::run(&this, cx).await;
            let failed = match done {
                Ok(report) => std::fs::write(&file, report)
                    .err()
                    .map(|error| error.to_string()),
                Err(error) => Some(error),
            };
            if let Some(error) = &failed {
                _ = std::fs::write(&file, format!("failed: {error}"));
            }
            std::process::exit(failed.is_some() as i32);
        })
        .detach();
        Self {
            editor: None,
            split: None,
            painted: Default::default(),
        }
    }

    /// Does something and waits for the frame that shows it: the times of the act alone, of the drawing, of all, and of the act with what
    /// it sets off.
    async fn frame(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
        act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Result<[Duration; 4], String> {
        let (to, painted) = oneshot::channel();
        let acted = this.update_in(cx, |this, window, cx| {
            let start = Instant::now();
            this.painted.set(Some(to));
            act(this, window, cx);
            cx.notify();
            (start, start.elapsed())
        });
        let (start, act) = acted.map_err(|error| error.to_string())?;
        let done = start.elapsed();
        let (begun, end) = painted.await.map_err(|error| error.to_string())?;
        Ok([act, end - begun, end - start, done])
    }

    fn selection(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<std::ops::Range<usize>, String> {
        let found = this.update_in(cx, |this, _, cx| {
            let editor = this.editor.as_ref();
            editor.map(|editor| editor.read(cx).selection(cx))
        });
        found.ok().flatten().ok_or("no editor".into())
    }

    async fn run(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) -> Result<String, String> {
        Self::frame(this, cx, |_, _, _| ()).await?;
        let mut report = format!("{{\"empty_window_bytes\":{},\"cases\":[", memory());
        let long = source(1000).replace('\n', " ").replace("//", "  ");
        let cases = [
            ("1000 lines", source(1_000), With::Nothing),
            ("10000 lines", source(10_000), With::Nothing),
            ("100000 lines", source(100_000), With::Nothing),
            ("one line", long, With::Nothing),
            // Every letter asks for candidates.
            (
                "100000 lines, language service",
                source(100_000),
                With::Service,
            ),
            ("100000 lines, lenses", source(100_000), With::Lenses),
            ("100000 lines, two panes", source(100_000), With::Panes),
        ];
        // One case alone, when only that is of interest.
        let only = std::env::var("ONNODE_CASE").ok();
        let cases = cases
            .into_iter()
            .filter(|(name, ..)| only.as_ref().is_none_or(|only| only == name));
        for (index, (name, text, with)) in cases.enumerate() {
            let mut opens = Vec::new();
            let mut first_draws = Vec::new();
            for generation in 0..OPENS {
                Self::frame(this, cx, |this, _, _| {
                    this.editor = None;
                    this.split = None;
                })
                .await?;
                let document = Document {
                    key: DocumentKey {
                        id: name.into(),
                        generation: generation as u64,
                    },
                    text: text.clone(),
                    language: Language::TypeScript,
                    read_only: false,
                };
                let open = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    let editor = cx.new(|cx| {
                        let mut editor = CodeEditor::new(document, window, cx);
                        let host: Option<Rc<dyn LanguageHost>> = match with {
                            With::Service => Some(Rc::new(Service::default())),
                            With::Lenses => Some(Rc::new(Lenses)),
                            _ => None,
                        };
                        if host.is_some() {
                            editor.set_language_host(host, cx);
                        }
                        editor
                    });
                    editor.focus_handle(cx).focus(window, cx);
                    if let With::Panes = with {
                        this.split = Some(cx.new(|cx| {
                            let mut split = SplitEditor::new(editor.clone(), window, cx);
                            split.split(SplitDirection::LeftRight, window, cx);
                            split
                        }));
                    }
                    this.editor = Some(editor);
                };
                let [act, draw, ..] = Self::frame(this, cx, open).await?;
                opens.push(act);
                first_draws.push(draw);
            }
            // The colours of a large text come later.
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let idle = memory();
            // Until then the text is looked at in the background, by the editor and by the service, and that takes room for a while.
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let settled = memory();
            let units = |text: &str| text.encode_utf16().count();
            let middle = (text.len() / 2..)
                .find(|at| text.is_char_boundary(*at))
                .unwrap_or_default();
            // The letters typed before a place move it on.
            let marks = [
                ("start", 0),
                ("middle", LETTERS + units(&text[..middle])),
                ("end", 2 * LETTERS + units(&text)),
            ];
            let mut places = String::new();
            for (place, at) in marks {
                let mut acts = Vec::new();
                let mut draws = Vec::new();
                let mut frames = Vec::new();
                let mut dones = Vec::new();
                let go = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    if let Some(editor) = &this.editor {
                        editor.update(cx, |editor, cx| {
                            _ = editor.select(at..at, cx);
                        });
                    }
                };
                Self::frame(this, cx, go).await?;
                for _ in 0..LETTERS {
                    let letter = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        if let Some(editor) = &this.editor {
                            editor.update(cx, |editor, cx| {
                                editor.replace_text_in_range(None, "x", window, cx)
                            });
                        }
                    };
                    let [act, draw, frame, done] = Self::frame(this, cx, letter).await?;
                    acts.push(act);
                    draws.push(draw);
                    frames.push(frame);
                    dones.push(done);
                }
                _ = write!(
                    places,
                    "{}{{\"place\":\"{place}\",\"edit_ms\":{},\"done_ms\":{},\"draw_ms\":{},\"frame_ms\":{},\"edits\":{},\"draws\":{},\"frames\":{}}}",
                    if places.is_empty() { "" } else { "," },
                    summary(&acts),
                    summary(&dones),
                    summary(&draws),
                    summary(&frames),
                    list(&acts),
                    list(&draws),
                    list(&frames),
                );
            }
            // Every letter must be there, and where it was typed.
            let typed = "x".repeat(LETTERS);
            let expected = [&typed, &text[..middle], &typed, &text[middle..], &typed].concat();
            let now = this.update_in(cx, |this, _, cx| {
                let editor = this.editor.clone()?;
                let now = editor.update(cx, |editor, cx| editor.snapshot(cx));
                Some(now.ok()?.text)
            });
            if now.ok().flatten() != Some(expected) {
                return Err(format!("{name}: letters are missing or misplaced"));
            }
            let edited = memory();
            // A letter composed in the middle, without a place to come back to and with one: the calls of the platform, and what they set off.
            let mut composed = String::new();
            for marked in [false, true] {
                let mut acts = Vec::new();
                for letter in 0..LETTERS {
                    let act = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                        let editor = this.editor.as_ref()?;
                        editor.update(cx, |editor, cx| {
                            if letter == 0 {
                                _ = editor.select(marks[1].1..marks[1].1, cx);
                                if marked {
                                    editor.mark(cx);
                                }
                            }
                        });
                        let editor = editor.clone();
                        Some(editor)
                    };
                    let editor = this.update_in(cx, act).ok().flatten();
                    let editor = editor.ok_or("no editor")?;
                    let start = Instant::now();
                    for step in ["ㅎ", "하", "한", ""] {
                        let call = this.update_in(cx, |_, window, cx| {
                            editor.update(cx, |editor, cx| match step {
                                "" => editor.replace_text_in_range(None, "한", window, cx),
                                _ => editor
                                    .replace_and_mark_text_in_range(None, step, None, window, cx),
                            })
                        });
                        call.map_err(|error| error.to_string())?;
                    }
                    acts.push(start.elapsed());
                    Self::frame(this, cx, |_, _, _| ()).await?;
                }
                _ = write!(
                    composed,
                    "{}{{\"marked\":{marked},\"letter_ms\":{},\"letters\":{}}}",
                    if marked { "," } else { "" },
                    summary(&acts),
                    list(&acts),
                );
            }
            let go = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                if let Some(editor) = &this.editor {
                    editor.update(cx, |editor, cx| {
                        _ = editor.select(0..0, cx);
                    });
                }
            };
            Self::frame(this, cx, go).await?;
            // The first growth of a selection has the text analysed in the background; the caret is at the end of a name.
            let mut structure = Vec::new();
            for _ in 0..2 {
                let start = Instant::now();
                let before = Self::selection(this, cx)?;
                let act = this.update_in(cx, |this, _, cx| {
                    if let Some(editor) = &this.editor {
                        editor.update(cx, |editor, cx| editor.expand_selection(cx));
                    }
                    start.elapsed()
                });
                structure.push(act.map_err(|error| error.to_string())?);
                while Self::selection(this, cx)? == before {
                    if start.elapsed() > Duration::from_secs(10) {
                        return Err(format!("{name}: the selection does not grow"));
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await;
                }
                structure.push(start.elapsed());
            }
            _ = write!(
                report,
                "{}{{\"name\":\"{name}\",\"bytes\":{},\"opens_ms\":{},\"first_draws_ms\":{},\"idle_bytes\":{idle},\"settled_bytes\":{settled},\"edited_bytes\":{edited},\"structure_ms\":{},\"structure_bytes\":{},\"composed\":[{composed}],\"typing\":[{places}]}}",
                if index == 0 { "\n" } else { ",\n" },
                text.len(),
                list(&opens),
                list(&first_draws),
                list(&structure),
                memory(),
            );
        }
        report.push_str("\n]}\n");
        Ok(report)
    }
}
