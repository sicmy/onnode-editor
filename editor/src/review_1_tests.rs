//! What a review of breakpoints, lenses and large texts found, and random work that looks for more of it.
use crate::{split_tests::*, tests::*, *};
use gpui::{
    App, AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, Task, TestAppContext,
    VisualTestContext, point, px,
};
use gpui_component::input::{EditorState, GutterColumn, InputHitArea};
use std::rc::Rc;

fn at(line: usize) -> Breakpoint {
    Breakpoint {
        line,
        state: BreakpointState::Set,
    }
}
pub(crate) fn set(editor: &Entity<CodeEditor>, lines: &[usize], cx: &mut VisualTestContext) {
    let all: Vec<_> = lines.iter().copied().map(at).collect();
    editor.update(cx, |editor, cx| {
        editor.set_margin(true, cx);
        let (key, version) = (editor.key().clone(), editor.version());
        assert_eq!(editor.set_breakpoints(&key, version, &all, cx), Ok(()));
    });
    cx.run_until_parked();
}
pub(crate) fn lines(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<usize> {
    let all = editor.update(cx, |editor, cx| editor.breakpoints(cx));
    all.into_iter().map(|one| one.line).collect()
}
pub(crate) fn run_at(editor: &Entity<CodeEditor>, line: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let values = vec![LineValue {
            line,
            text: "a = 1".into(),
        }];
        assert_eq!(
            editor.set_running(&key, version, Running { line, values }, cx),
            Ok(())
        );
    });
    cx.run_until_parked();
}
pub(crate) fn running(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<usize> {
    editor.update(cx, |editor, cx| editor.running_line(cx))
}
pub(crate) fn text(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, cx| editor.state.read(cx).text().to_string())
}
fn beside(state: &Entity<EditorState>, line: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    state.read_with(cx, |state, _| {
        let row = state.row_bounds(line).unwrap();
        let mut found = Vec::new();
        for step in 0..400 {
            let place = point(row.origin.x + px(step as f32 / 2.), row.center().y);
            if let Some(hit) = state.hit_test(place)
                && let InputHitArea::Gutter { column, .. } = hit.area
                && column == Some(GutterColumn::Icons)
            {
                found.push(place);
            }
        }
        found[found.len() / 2]
    })
}
fn click(place: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(place, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(place, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}
fn toggled(heard: &Heard) -> Vec<(usize, Version)> {
    heard
        .borrow()
        .iter()
        .filter_map(|event| match event {
            EditorEvent::BreakpointToggled { line, version } => Some((*line, *version)),
            _ => None,
        })
        .collect()
}
pub(crate) fn rest(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

#[gpui::test]
fn moved_past_a_breakpoint(cx: &mut TestAppContext) {
    // The caret's line goes down past the line with the breakpoint.
    let (editor, _, cx) = open("aaa\nbbb\nccc\n", false, cx);
    set(&editor, &[1], cx);
    run_at(&editor, 1, cx);
    cx.simulate_keystrokes("alt-down");
    assert_eq!(text(&editor, cx), "bbb\naaa\nccc\n");
    let down = (lines(&editor, cx), running(&editor, cx));
    let (editor, _, cx) = open("aaa\nbbb\nccc\n", false, cx);
    set(&editor, &[0], cx);
    cx.simulate_keystrokes("down alt-up");
    assert_eq!(text(&editor, cx), "bbb\naaa\nccc\n");
    let up = lines(&editor, cx);
    // The moved line has it.
    let (editor, _, cx) = open("aaa\nbbb\nccc\n", false, cx);
    set(&editor, &[0], cx);
    cx.simulate_keystrokes("alt-down");
    let own = lines(&editor, cx);
    cx.simulate_keystrokes("ctrl-z");
    let undone = lines(&editor, cx);
    assert_eq!(
        (down, up, own, undone),
        ((vec![0], Some(0)), vec![1], vec![1], vec![0])
    );
}

#[gpui::test]
fn margin_of_the_copy_while_composing_over_lines(cx: &mut TestAppContext) {
    let (split, editor, heard, cx) = panes_as(Language::TypeScript, "aaa\nbbb\nccc\nddd\neee", cx);
    set(&editor, &[], cx);
    editor.update(cx, |editor, cx| editor.select(0..8, cx).unwrap());
    compose(&editor, cx, "한");
    let copy = copy(&split, cx);
    let place = beside(&copy, 3, cx);
    click(place, cx);
    let now = text(&editor, cx);
    let line = toggled(&heard)[0].0;
    assert_eq!(now.split('\n').nth(line), Some("ddd"));
}

#[gpui::test]
fn margin_with_several_selections_while_composing(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open("aaa\nbbb\nccc\nddd\neee", false, cx);
    set(&editor, &[], cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    state.update(cx, |state, cx| {
        state.set_selections(vec![(0..1, false), (4..12, false)], cx)
    });
    cx.run_until_parked();
    compose(&editor, cx, "한");
    let place = beside(&state, 3, cx);
    click(place, cx);
    let now = text(&editor, cx);
    let line = toggled(&heard)[0].0;
    // The letter is in each selection, and the last one ends in this line.
    assert_eq!(now.split('\n').nth(line), Some("한ddd"));
}

#[gpui::test]
fn stops_while_the_text_is_shorter(cx: &mut TestAppContext) {
    let long: String = (0..200).map(|n| format!("line{n};\n")).collect();
    let (editor, _, cx) = open(&long, false, cx);
    set(&editor, &[150], cx);
    cx.simulate_keystrokes("ctrl-a");
    compose(&editor, cx, "한");
    run_at(&editor, 150, cx);
    assert_eq!(lines(&editor, cx).len(), 1);
    // Lines above are gone: what is scrolled to?
    let (editor, _, cx) = open(&long, false, cx);
    let to = long.find("line100;").unwrap();
    editor.update(cx, |editor, cx| editor.select(0..to, cx).unwrap());
    compose(&editor, cx, "한");
    run_at(&editor, 150, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let row = editor.read_with(cx, |editor, cx| editor.lines_shown(false, cx)[0].row);
    let seen = state.read_with(cx, |state, _| state.visible_row_range().unwrap());
    assert!(seen.contains(&row));
}

#[derive(Default)]
pub(crate) struct Host {
    pub(crate) lenses: Vec<Lens>,
    pub(crate) hangs: std::cell::Cell<bool>,
}
impl LanguageHost for Host {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }
    fn lenses(&self, _: Request, cx: &mut App) -> Answer<Vec<Lens>> {
        if self.hangs.get() {
            let wait = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(3600));
            return cx.spawn(async move |_| {
                wait.await;
                Ok(None)
            });
        }
        Task::ready(Ok(Some(self.lenses.clone())))
    }
}

#[gpui::test]
fn a_lens_that_is_gone_takes_no_click(cx: &mut TestAppContext) {
    let code = "let a;\nfunction b() {}\nlet c;\nlet dddddddddddd;";
    let (editor, _, cx) = open(code, false, cx);
    let host = Rc::new(Host {
        lenses: vec![Lens {
            range: 7..22,
            title: "a long title of it".into(),
            id: "1".into(),
        }],
        ..Host::default()
    });
    let given = host.clone();
    editor.update(cx, |editor, cx| editor.set_language_host(Some(given), cx));
    rest(cx);
    let place = editor.read_with(cx, |editor, _| {
        editor.lens_places(false).borrow()[0].0.center()
    });
    host.hangs.set(true);
    cx.simulate_keystrokes("down ctrl-shift-k ctrl-home");
    cx.run_until_parked();
    click(place, cx);
    let caret = editor.read_with(cx, |editor, cx| editor.selection(cx));
    assert_ne!(caret, 0..0, "the click went nowhere");
}

#[gpui::test]
fn insertions_at_one_place_keep_their_order(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("ab\ncd\n", false, cx);
    let set = editor.read_with(cx, |editor, _| ChangeSet {
        documents: vec![DocumentChanges {
            key: editor.key().clone(),
            version: editor.version(),
            edits: vec![
                change(3..3, "one\n"),
                change(3..3, "two\n"),
                change(0..3, "ab;\n"),
                change(3..5, "CDE"),
            ],
        }],
    });
    cx.update(|window, cx| apply_changes(&set, std::slice::from_ref(&editor), window, cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "ab;\none\ntwo\nCDE\n");
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

fn fuzz(cx: &mut TestAppContext, ops: &[&str], rounds: u64) {
    let mut bad: std::collections::BTreeMap<String, (usize, String)> = Default::default();
    for seed in 1..=rounds {
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        let source: String = (0..12)
            .map(|n| {
                format!(
                    "{}tok{n:02}();\n{}",
                    "  ".repeat(n % 3),
                    if n % 4 == 3 { "\n" } else { "" }
                )
            })
            .collect();
        let (editor, _, cx) = open(&source, false, cx);
        let rows: Vec<_> = source.split('\n').collect();
        let mut followed: Vec<(String, BreakpointState)> = Vec::new();
        for n in 0..12 {
            if rng.next(3) == 0 {
                followed.push((format!("tok{n:02}();"), BreakpointState::Set));
            }
        }
        let row = |rows: &[&str], token: &str| rows.iter().position(|row| row.contains(token));
        let first: Vec<_> = followed
            .iter()
            .map(|(t, _)| row(&rows, t).unwrap())
            .collect();
        set(&editor, &first, cx);
        for _ in 0..25 {
            let op = ops[rng.next(ops.len())];
            let before = text(&editor, cx);
            match op {
                "compose" => {
                    compose(&editor, cx, "ㅎ");
                    compose(&editor, cx, "하");
                    finish(&editor, cx, "한");
                }
                "cancel" => {
                    compose(&editor, cx, "ㅎ");
                    compose(&editor, cx, "하");
                    compose(&editor, cx, "");
                }
                "escape-letter" => {
                    compose(&editor, cx, "하");
                    cx.simulate_keystrokes("escape");
                }
                "x" => cx.simulate_input("x"),
                keys => cx.simulate_keystrokes(keys),
            }
            cx.run_until_parked();
            let after = text(&editor, cx);
            let rows: Vec<_> = after.split('\n').collect();
            followed.retain(|(token, _)| after.matches(token.as_str()).count() == 1);
            let mut wanted: Vec<_> = followed
                .iter()
                .map(|(t, _)| row(&rows, t).unwrap())
                .collect();
            wanted.sort();
            wanted.dedup();
            let found = lines(&editor, cx);
            let missing: Vec<_> = wanted
                .iter()
                .filter(|row| !found.contains(row))
                .copied()
                .collect();
            if !missing.is_empty() {
                let entry = bad.entry(op.to_string()).or_insert_with(|| {
                    (0, format!("seed {seed}\nbefore {before:?}\nafter {after:?}\nwanted {wanted:?} found {found:?}"))
                });
                entry.0 += 1;
                break;
            }
            let state = editor.read_with(cx, |editor, _| editor.state.clone());
            let len = state.read_with(cx, |state, _| state.text().len());
            editor.read_with(cx, |editor, cx| {
                for one in editor.lines_shown(false, cx).iter() {
                    assert!(one.at <= len);
                }
            });
        }
    }
    for (op, (count, first)) in &bad {
        println!("== {op}: {count}\n{first}");
    }
    assert!(bad.is_empty());
}

const OPS: &[&str] = &[
    "enter",
    "enter",
    "x",
    "backspace",
    "delete",
    "ctrl-z",
    "ctrl-z",
    "ctrl-y",
    "ctrl-shift-k",
    "up",
    "down",
    "home",
    "end",
    "tab",
    "shift-tab",
    "left",
    "right",
    "shift-down",
    "shift-up",
    "ctrl-/",
    "compose",
    "cancel",
    "escape-letter",
    "ctrl-alt-shift-down",
    "escape",
    "shift-alt-down",
    "shift-alt-up",
    "down",
    "down",
];

#[gpui::test]
fn fuzz_without_moves(cx: &mut TestAppContext) {
    fuzz(cx, OPS, 30);
}

#[gpui::test]
fn fuzz_with_moves(cx: &mut TestAppContext) {
    let mut ops = OPS.to_vec();
    ops.extend(["alt-down", "alt-up", "alt-down", "alt-up"]);
    fuzz(cx, &ops, 40);
}

#[gpui::test]
fn the_same_click_without_a_lens(cx: &mut TestAppContext) {
    let code = "let a;\nfunction b() {}\nlet c;\nlet dddddddddddd;";
    let (editor, _, cx) = open(code, false, cx);
    let lens = Lens {
        range: 7..22,
        title: "a long title of it".into(),
        id: "1".into(),
    };
    let host = Rc::new(Host {
        lenses: vec![lens],
        ..Host::default()
    });
    editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
    rest(cx);
    let place = editor.read_with(cx, |editor, _| {
        editor.lens_places(false).borrow()[0].0.center()
    });
    cx.simulate_keystrokes("down ctrl-shift-k ctrl-home");
    editor.update(cx, |editor, cx| editor.set_language_host(None, cx));
    rest(cx);
    click(place, cx);
    let caret = editor.read_with(cx, |editor, cx| editor.selection(cx));
    assert_ne!(caret, 0..0);
}

#[gpui::test]
fn the_copy_has_all_breakpoints_while_a_letter_is_composed(cx: &mut TestAppContext) {
    let (_split, editor, _, cx) = panes_as(Language::TypeScript, "aaa\nbbb\nccc\nddd\neee", cx);
    set(&editor, &[0, 1, 3], cx);
    editor.update(cx, |editor, cx| editor.select(0..8, cx).unwrap());
    compose(&editor, cx, "한");
    let rows = editor.read_with(cx, |editor, cx| editor.break_rows_shown(true, cx));
    assert_eq!(rows, [0, 1, 3]);
}

/// Tab goes to the button that cancels, and Enter presses it.
#[gpui::test]
fn enter_on_the_cancel_button_of_a_preview(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\n", false, cx);
    let (set, source) = editor.update(cx, |editor, cx| {
        let documents = vec![DocumentChanges {
            key: editor.key().clone(),
            version: editor.version(),
            edits: vec![change(4..5, "b")],
        }];
        (ChangeSet { documents }, editor.snapshot(cx).unwrap())
    });
    let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = heard.clone();
    let preview = cx.update(|window, cx| {
        let preview = ChangePreview::new(set, &[source], window, cx).unwrap();
        cx.subscribe(&preview, move |_, event: &PreviewEvent, _| {
            log.borrow_mut().push(*event)
        })
        .detach();
        let shown = preview.clone();
        window.replace_root(cx, |window, cx| {
            gpui_component::Root::new(shown, window, cx)
        });
        gpui::Focusable::focus_handle(preview.read(cx), cx).focus(window, cx);
        preview
    });
    rest(cx);
    for count in 1..=4 {
        cx.update(|window, cx| {
            gpui::Focusable::focus_handle(preview.read(cx), cx).focus(window, cx)
        });
        cx.run_until_parked();
        for _ in 0..count {
            cx.simulate_keystrokes("tab");
        }
        heard.borrow_mut().clear();
        press("space", cx);
        let space = std::mem::take(&mut *heard.borrow_mut());
        press("enter", cx);
        let enter = heard.borrow().clone();
        if space == [PreviewEvent::Cancel] {
            assert_eq!(enter, [PreviewEvent::Cancel], "after {count} tabs");
        }
    }
}

/// Down and up, as a keyboard does it: a button is pressed when the key comes up.
fn press(key: &'static str, cx: &mut VisualTestContext) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_keystrokes(key);
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
}

/// Whatever is done, every place is at a letter in its row, and nothing panics.
#[gpui::test]
fn fuzz_panes_1(cx: &mut TestAppContext) {
    fuzz_panes(cx, 1..=15);
}

#[gpui::test]
fn fuzz_panes_2(cx: &mut TestAppContext) {
    fuzz_panes(cx, 16..=30);
}

#[gpui::test]
fn fuzz_panes_3(cx: &mut TestAppContext) {
    fuzz_panes(cx, 31..=45);
}

#[gpui::test]
fn fuzz_panes_4(cx: &mut TestAppContext) {
    fuzz_panes(cx, 46..=60);
}

fn fuzz_panes(cx: &mut TestAppContext, seeds: std::ops::RangeInclusive<u64>) {
    use gpui_component::input::RopeExt as _;
    let ops = [
        "enter",
        "x",
        "backspace",
        "delete",
        "ctrl-z",
        "ctrl-y",
        "ctrl-shift-k",
        "up",
        "down",
        "home",
        "end",
        "tab",
        "shift-down",
        "shift-up",
        "ctrl-/",
        "compose",
        "letter",
        "finish",
        "cancel",
        "escape",
        "ctrl-alt-shift-down",
        "shift-alt-down",
        "alt-down",
        "alt-up",
        "ctrl-d",
        "ctrl-shift-l",
        "ctrl-shift-[",
        "ctrl-shift-]",
        "ctrl-\\",
        "shift-f6",
        "click",
        "click-copy",
        "run",
        "reload",
        "rest",
        "ctrl-a",
        "f9",
        "snippet",
        "toggle",
        "ctrl-end",
        "ctrl-home",
        "anew",
        "anew",
    ];
    for seed in seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        let source: String = (0..8)
            .map(|n| format!("function f{n}() {{\n  가😀{n}();\n\n  b;\n}}\n"))
            .collect();
        let (split, editor, heard, cx) = panes_as(Language::TypeScript, &source, cx);
        let lens = |n: usize| {
            let at = source.find(&format!("function f{n}")).unwrap();
            let at = source[..at].encode_utf16().count();
            Lens {
                range: at..at + 3,
                title: "t".into(),
                id: format!("{n}"),
            }
        };
        let host = Rc::new(Host {
            lenses: (0..8).map(lens).collect(),
            ..Host::default()
        });
        editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
        rest(cx);
        set(&editor, &[1, 3, 5, 11, 20], cx);
        let mut trail = Vec::new();
        for _ in 0..40 {
            let op = ops[rng.next(ops.len())];
            trail.push(op);
            match op {
                "compose" | "letter" => compose(&editor, cx, "하"),
                "finish" => finish(&editor, cx, "한"),
                "cancel" => compose(&editor, cx, ""),
                "x" => cx.simulate_input("x"),
                "rest" => rest(cx),
                "click" | "click-copy" => {
                    let place = point(px(rng.next(1000) as f32), px(rng.next(600) as f32));
                    click(place, cx);
                }
                "toggle" => {
                    let last = toggled(&heard).last().copied();
                    editor.update(cx, |editor, cx| {
                        let mut all = editor.breakpoints(cx);
                        if let Some((line, version)) = last {
                            all.retain(|one| one.line != line);
                            all.push(at(line));
                            let key = editor.key().clone();
                            _ = editor.set_breakpoints(&key, version, &all, cx);
                        }
                    });
                }
                "run" => editor.update(cx, |editor, cx| {
                    let (key, version) = (editor.key().clone(), editor.version());
                    let line = rng.next(30);
                    _ = editor.set_running(
                        &key,
                        version,
                        Running {
                            line,
                            values: vec![LineValue {
                                line,
                                text: "v".into(),
                            }],
                        },
                        cx,
                    );
                }),
                // The whole text with some lines gone, doubled or indented, and something set before the library tells of it.
                "anew" => {
                    let old = editor.read_with(cx, |editor, _| editor.settled.to_string());
                    let mut new = String::new();
                    for line in old.split_inclusive('\n') {
                        match rng.next(12) {
                            0 => {}
                            1 => new.push_str(&line.repeat(2)),
                            2 => new.push_str(&format!("\n   {line}")),
                            3 => new.push_str(line.trim_start_matches(' ')),
                            _ => new.push_str(line),
                        }
                    }
                    let line = rng.next(5);
                    with(&editor, cx, |editor, window, cx| {
                        let (key, version) = (editor.key().clone(), editor.version());
                        let all = change(0..old.encode_utf16().count(), &new);
                        if editor.edit(&key, version, &[all], window, cx).is_ok() {
                            let version = editor.version();
                            let values = Vec::new();
                            _ = editor.set_running(&key, version, Running { line, values }, cx);
                        }
                    });
                }
                "snippet" => with(&editor, cx, |editor, window, cx| {
                    let (key, version, at) = (
                        editor.key().clone(),
                        editor.version(),
                        editor.selection(cx).start,
                    );
                    _ = editor.insert_snippet(
                        &key,
                        version,
                        &change(at..at, "for (${1:i} of $2) {\n  $1;\n}$0"),
                        window,
                        cx,
                    );
                }),
                "reload" => with(&editor, cx, |editor, window, cx| {
                    let mut key = editor.key().clone();
                    key.generation += 1;
                    let document = Document {
                        key,
                        text: source.clone(),
                        language: Language::TypeScript,
                        read_only: false,
                    };
                    _ = editor.reload(document, window, cx);
                }),
                keys => cx.simulate_keystrokes(keys),
            }
            cx.run_until_parked();
            editor.read_with(cx, |editor, cx| {
                for is_copy in [false, true] {
                    let text = match (is_copy, &editor.copy) {
                        (true, Some(copy)) => copy.state.read(cx).text().clone(),
                        (true, None) => continue,
                        _ => editor.state.read(cx).text().clone(),
                    };
                    if is_copy {
                        assert_eq!(
                            text.to_string(),
                            editor.settled.to_string(),
                            "{seed} {trail:?}"
                        );
                    }
                    for one in editor.lines_shown(is_copy, cx).iter() {
                        assert!(
                            one.at <= text.len() && text.is_char_boundary(one.at),
                            "{seed} {trail:?}"
                        );
                        assert_eq!(
                            text.offset_to_point(one.at).row,
                            one.row,
                            "copy {is_copy} {seed} {trail:?} {one:?}"
                        );
                    }
                }
            });
        }
        let _ = split;
    }
}

/// A formatter gives an edit for each line, or the whole text anew. Either way what is beside a line stays with its code.
#[gpui::test]
fn formatting_leaves_the_breakpoints_with_the_code(cx: &mut TestAppContext) {
    let code = "function a() {\nlet one = 1;\n\n\nif (one) {\nstop();\n}\n}\nlet last;\n";
    let made = "function a() {\n    let one = 1;\n\n    if (one) {\n        stop();\n    }\n}\n\nlet last;\n";
    let all = vec![change(0..code.len(), made)];
    let each = vec![
        change(15..15, "    "),
        change(28..29, ""),
        change(30..30, "    "),
        change(41..41, "        "),
        change(49..49, "    "),
        change(53..53, "\n"),
    ];
    for edits in [all, each] {
        let (editor, _, cx) = open(code, false, cx);
        set(&editor, &[1, 5, 8], cx);
        run_at(&editor, 5, cx);
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edits, window, cx).unwrap();
        });
        cx.run_until_parked();
        assert_eq!(text(&editor, cx), made);
        assert_eq!(lines(&editor, cx), [1, 4, 8]);
        assert_eq!(running(&editor, cx), Some(4));
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), code);
        assert_eq!(lines(&editor, cx), [1, 5, 8]);
    }
}

#[gpui::test]
fn restoring_a_change_moves_the_breakpoints_below(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a;\nnew;\nb;\nc;\nd;\n", false, cx);
    set(&editor, &[0, 1, 3, 4], cx);
    let diff = cx.update(|window, cx| {
        let shown = editor.clone();
        cx.new(|cx| DiffEditor::new("a;\nb;\nold;\nolder;\nc;\nd;\n", shown, window, cx))
    });
    rest(cx);
    // The one that adds lines, then the one that takes one away with its breakpoint.
    for (index, wanted) in [(1, vec![0, 1, 5, 6]), (0, vec![0, 4, 5])] {
        diff.update_in(cx, |diff, window, cx| {
            let id = diff.changes().nth(index).unwrap().0;
            diff.restore_change(id, window, cx).unwrap()
        });
        rest(cx);
        assert_eq!(lines(&editor, cx), wanted);
    }
    assert_eq!(text(&editor, cx), "a;\nb;\nold;\nolder;\nc;\nd;\n");
}
