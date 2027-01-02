//! Random work on the text, the panes and what stands beside the lines, that looks for what nobody thought of.

use crate::{split_tests::*, testing::*, *};
use gpui::{TestAppContext, point, px};
use std::rc::Rc;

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
