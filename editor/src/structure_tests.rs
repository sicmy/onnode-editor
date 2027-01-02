//! Selections by syntax, the way from function to function, and the list of symbols.

use crate::{testing::*, *};
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};

/// Selects these pieces of the text, the first one being the active one. `reversed`: the caret is at the start.
fn select(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, pieces: &[(&str, bool)]) {
    with(editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            let text = state.text().to_string();
            let places = pieces.iter().map(|(piece, reversed)| {
                let start = text.find(piece).unwrap();
                (start..start + piece.len(), *reversed)
            });
            state.set_selections(places.collect(), cx)
        })
    });
}

/// The selected pieces of the text and whether they are reversed.
fn selected(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
    with(editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        let text = state.text().to_string();
        let places = state.selections().into_iter();
        places
            .map(|(range, reversed)| (text[range].to_string(), reversed))
            .collect()
    })
}

fn one(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    let mut all = selected(editor, cx);
    assert_eq!(all.len(), 1);
    all.remove(0).0
}

fn caret_before(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, piece: &str) -> bool {
    with(editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        state.selected_range().is_empty()
            && state.text().to_string()[state.cursor()..].starts_with(piece)
    })
}

const NESTED: &str = "// 😀\nfunction 조회(id) {\n  save(trim(find(이름, 1)), 2);\n}\nlet z;\n";

#[gpui::test]
fn a_selection_grows_from_an_argument_to_the_function_and_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    // The caret stands behind the name.
    select(&editor, cx, &[("이름", false)]);
    cx.simulate_keystrokes("right");
    let start = seen(&editor, cx);
    let steps = [
        "이름",
        "(이름, 1)",
        "find(이름, 1)",
        "(find(이름, 1))",
        "trim(find(이름, 1))",
        "(trim(find(이름, 1)), 2)",
        "save(trim(find(이름, 1)), 2)",
        "save(trim(find(이름, 1)), 2);",
        "{\n  save(trim(find(이름, 1)), 2);\n}",
        "function 조회(id) {\n  save(trim(find(이름, 1)), 2);\n}",
        NESTED,
    ];
    for step in steps {
        cx.simulate_keystrokes("shift-alt-right");
        assert_eq!(one(&editor, cx), step);
    }
    // There is nothing larger, and this leaves no step behind.
    cx.simulate_keystrokes("shift-alt-right");
    for step in steps.iter().rev().skip(1) {
        cx.simulate_keystrokes("shift-alt-left");
        assert_eq!(one(&editor, cx), *step);
    }
    cx.simulate_keystrokes("shift-alt-left");
    // The same caret, the same text, and no step of the history.
    assert_eq!(seen(&editor, cx), start);
    cx.simulate_keystrokes("shift-alt-left ctrl-z");
    assert_eq!(seen(&editor, cx), start);
}

#[gpui::test]
fn carets_that_grow_into_one_come_back_as_they_were(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    let start = [("이름", true), ("trim", false), ("z", true)];
    select(&editor, cx, &start);
    let before = selected(&editor, cx);
    assert_eq!(before.len(), 3);
    for _ in 0..7 {
        cx.simulate_keystrokes("shift-alt-right");
    }
    assert!(selected(&editor, cx).len() < 3);
    for _ in 0..7 {
        cx.simulate_keystrokes("shift-alt-left");
    }
    assert_eq!(selected(&editor, cx), before);
}

#[gpui::test]
fn another_selection_or_text_has_no_way_back(cx: &mut TestAppContext) {
    for keys in ["left right", "x", "ctrl-z", "ctrl-alt-down"] {
        let (editor, _, cx) = open(NESTED, false, cx);
        cx.simulate_input("y");
        select(&editor, cx, &[("이름", false)]);
        cx.simulate_keystrokes("shift-alt-right shift-alt-right");
        cx.simulate_keystrokes(keys);
        let before = selected(&editor, cx);
        cx.simulate_keystrokes("shift-alt-left");
        assert_eq!(selected(&editor, cx), before, "{keys}");
    }
}

#[gpui::test]
fn a_command_does_not_act_on_a_later_caret_or_text(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NESTED, false, cx);
    // The analysis is still under way when the caret goes, and when the text is another.
    editor.update(cx, |editor, cx| {
        editor.expand_selection(cx);
        editor.select(3..3, cx).unwrap();
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).2, 3..3);
    cx.simulate_input("x");
    editor.update(cx, |editor, cx| {
        editor.go_to_function(true, cx);
        editor.select(1..1, cx).unwrap();
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).2, 1..1);
    cx.simulate_keystrokes("ctrl-z");
    with(&editor, cx, |editor, _, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        editor.mark_saved(&snapshot, cx).unwrap();
        editor.select(3..3, cx).unwrap();
    });
    editor.update_in(cx, |editor, window, cx| {
        editor.go_to_function(true, cx);
        let document = Document {
            key: DocumentKey {
                id: "A".into(),
                generation: 2,
            },
            text: "a b\nfunction c() {}".into(),
            language: Language::JavaScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap();
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).2, 3..3);
    cx.simulate_keystrokes("ctrl-shift-down");
    assert!(caret_before(&editor, cx, "c() {}"));
}

const NAMES: &str = "// 😀 function 주석() {}
const 상수 = 1;
class 화면 {
  열기() { let 안 = 2; }
  닫기 = () => {};
}
interface 형식 {}
app.조회 = function () {};
const 저장 = async () => {};
const 목록 = { 추가: function () {} };
function 조회(a) { broken( }
function 끝() {}
";

#[gpui::test]
fn the_caret_goes_from_function_to_function(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NAMES, false, cx);
    let names = ["열기()", "닫기 =", "app.조회", "저장 =", "추가:", "조회(a)"];
    for name in names {
        cx.simulate_keystrokes("ctrl-shift-down");
        assert!(caret_before(&editor, cx, name), "{name}");
    }
    for name in names.iter().rev().skip(1) {
        cx.simulate_keystrokes("ctrl-shift-up");
        assert!(caret_before(&editor, cx, name), "{name}");
    }
    cx.simulate_keystrokes("ctrl-shift-up");
    assert!(caret_before(&editor, cx, names[0]));
    // Past the broken one, the last is found, and it is the end.
    cx.simulate_keystrokes("ctrl-end ctrl-shift-up");
    assert!(caret_before(&editor, cx, "끝()"));
    cx.simulate_keystrokes("ctrl-shift-down");
    assert!(caret_before(&editor, cx, "끝()"));
    assert_eq!(seen(&editor, cx).1, 0);
}

fn listed(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let symbols = editor.symbols.as_ref()?;
        let outline = editor.structure.outline.as_ref()?;
        let found = symbols.found.iter();
        Some(
            found
                .map(|index| outline.symbols[*index].name.clone())
                .collect(),
        )
    })
}

#[gpui::test]
fn a_symbol_is_found_by_a_part_of_its_name(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(NAMES, false, cx);
    cx.simulate_keystrokes("ctrl-shift-o");
    let all = listed(&editor, cx).unwrap();
    let first = [
        "상수",
        "화면",
        "열기",
        "닫기",
        "형식",
        "app.조회",
        "저장",
        "목록",
        "추가",
    ];
    assert_eq!(all[..first.len()], first);
    assert_eq!(all.last().unwrap(), "끝");
    // What is typed goes into the field and not into the text.
    cx.simulate_input("기");
    assert_eq!(listed(&editor, cx).unwrap(), ["열기", "닫기"]);
    cx.simulate_keystrokes("down enter");
    assert_eq!(listed(&editor, cx), None);
    assert!(caret_before(&editor, cx, "닫기 ="));
    assert_eq!(seen(&editor, cx).0, NAMES);
    // Nothing fits: the list stays. Escape leaves the caret.
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.simulate_input("없음");
    cx.simulate_keystrokes("enter");
    assert_eq!(listed(&editor, cx), Some(vec![]));
    cx.simulate_keystrokes("escape");
    assert!(caret_before(&editor, cx, "닫기 ="));
    cx.simulate_input("!");
    assert!(seen(&editor, cx).0.contains("!닫기 ="));
}

#[gpui::test]
fn the_list_follows_a_text_that_the_host_changes(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("function a() {}\n", false, cx);
    cx.simulate_keystrokes("ctrl-shift-o");
    assert_eq!(listed(&editor, cx).unwrap(), ["a"]);
    with(&editor, cx, |editor, window, cx| {
        let edits = [change(0..0, "function 새() {}\n")];
        editor.edit(&key(), Version(0), &edits, window, cx)
    })
    .unwrap();
    assert_eq!(listed(&editor, cx).unwrap(), ["새", "a"]);
    cx.simulate_keystrokes("down enter");
    assert!(caret_before(&editor, cx, "a() {}"));
}

#[gpui::test]
fn plain_text_has_no_structure(cx: &mut TestAppContext) {
    let (editor, _, cx) = open_as(Language::Plain, "function a() {}", false, cx);
    cx.simulate_keystrokes("shift-alt-right ctrl-shift-down");
    assert_eq!(seen(&editor, cx).2, 0..0);
}

#[test]
fn a_bracket_that_is_left_open_hides_nothing() {
    for text in [
        "function a() {}\nfunction b() { call(\nclass c {}\nfunction d() {}\n",
        "function a() {}\nfunction b( {\n x();\nfunction c() {}\nfunction d() {}\n",
        "function a() {}\nfunction b() { if (x) {\n}\nfunction c() {}\nfunction d() {}\n",
        // One name is enough for a function that has two.
        "function a() {}\nlet b = function x() {};\non(function c() {});\nfunction d() {}\n",
    ] {
        let outline = crate::structure::Outline::of(&crate::parts::Parts::new(
            Language::TypeScript,
            text.into(),
        ))
        .unwrap();
        let names: Vec<_> = outline.symbols.iter().map(|symbol| &*symbol.name).collect();
        assert_eq!(names, ["a", "b", "c", "d"], "{text}");
    }
}

#[gpui::test]
fn a_command_that_waits_is_for_the_selections_it_was_given_for(cx: &mut TestAppContext) {
    let text = "function f(alpha, beta) {}\n";
    let changes = [
        // The other way round, and another second selection.
        (vec![(11..13, false)], vec![(11..13, true)]),
        (
            vec![(11..13, false), (18..19, false)],
            vec![(11..13, false), (20..21, false)],
        ),
    ];
    for (before, after) in changes {
        let (editor, _, cx) = open(text, false, cx);
        // All in one go: else the analysis is done before the change.
        editor.update(cx, |editor, cx| {
            let state = editor.state.clone();
            state.update(cx, |state, cx| state.set_selections(before, cx));
            editor.expand_selection(cx);
            state.update(cx, |state, cx| state.set_selections(after.clone(), cx));
        });
        cx.run_until_parked();
        let now = with(&editor, cx, |editor, _, cx| {
            editor.state.read(cx).selections()
        });
        assert_eq!(now, after);
    }
}

#[gpui::test]
fn the_keys_belong_to_a_letter_that_is_composed_in_the_list(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("\nfunction 조회() {}\nfunction 조합() {}\n", false, cx);
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.run_until_parked();
    let field = with(&editor, cx, |editor, _, _| {
        editor.symbols.as_ref().unwrap().field.clone()
    });
    for key in ["enter", "escape", "down"] {
        field.update_in(cx, |field, window, cx| {
            field.replace_and_mark_text_in_range(None, "조", None, window, cx)
        });
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        let (is_open, chosen) = with(&editor, cx, |editor, _, _| {
            (
                editor.symbols.is_some(),
                editor.symbols.as_ref().map(|list| list.chosen),
            )
        });
        assert!(is_open, "{key}");
        assert_eq!(chosen, Some(0), "{key}");
        assert_eq!(seen(&editor, cx).2, 0..0, "{key}");
        field.update_in(cx, |field, window, cx| field.unmark_text(window, cx));
    }
}
