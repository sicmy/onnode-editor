//! What stands beside the lines: it goes with its line, and only the host puts it there or takes it away.

use crate::{split_tests::*, testing::*, *};
use gpui::{
    App, AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, Pixels, Point, Task,
    TestAppContext, VisualTestContext, point, px,
};
use gpui_component::input::{EditorState, GutterColumn, InputHitArea};
use std::{cell::RefCell, rc::Rc};

const TEXT: &str = "one\n  two\nthree\n\nfive\n";

fn at(line: usize) -> Breakpoint {
    Breakpoint {
        line,
        state: BreakpointState::Set,
    }
}

fn set(editor: &Entity<CodeEditor>, lines: &[usize], cx: &mut VisualTestContext) {
    let breakpoints: Vec<_> = lines.iter().copied().map(at).collect();
    editor.update(cx, |editor, cx| {
        editor.set_margin(true, cx);
        let (key, version) = (editor.key().clone(), editor.version());
        let result = editor.set_breakpoints(&key, version, &breakpoints, cx);
        assert_eq!(result, Ok(()));
    });
    cx.run_until_parked();
}

fn lines(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<usize> {
    let all = editor.update(cx, |editor, cx| editor.breakpoints(cx));
    all.into_iter().map(|one| one.line).collect()
}

fn run_at(editor: &Entity<CodeEditor>, line: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let value = LineValue {
            line,
            text: "a = 1\n b".into(),
        };
        let values = vec![value];
        let running = Running { line, values };
        assert_eq!(editor.set_running(&key, version, running, cx), Ok(()));
    });
    cx.run_until_parked();
}

fn running(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<usize> {
    editor.update(cx, |editor, cx| editor.running_line(cx))
}

/// The middle of a column beside a line, as the library has laid it out.
fn beside(
    state: &Entity<EditorState>,
    line: usize,
    column: Option<GutterColumn>,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    state.read_with(cx, |state, _| {
        let row = state.row_bounds(line).unwrap();
        let y = row.center().y;
        let mut found = Vec::new();
        for step in 0..400 {
            let place = point(row.origin.x + px(step as f32 / 2.), y);
            if let Some(hit) = state.hit_test(place)
                && let InputHitArea::Gutter { column: over, .. } = hit.area
                && over == column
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

fn toggled(heard: &Heard) -> Vec<usize> {
    let heard = heard.borrow();
    let lines = heard.iter().filter_map(|event| match event {
        EditorEvent::BreakpointToggled { line, .. } => Some(*line),
        _ => None,
    });
    lines.collect()
}

fn moves(heard: &Heard) -> usize {
    let heard = heard.borrow();
    let moved = |event: &&EditorEvent| matches!(event, EditorEvent::BreakpointsMoved(_));
    heard.iter().filter(moved).count()
}

#[gpui::test]
fn a_click_in_the_margin_and_f9_only_ask(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open_as(Language::TypeScript, TEXT, false, cx);
    cx.simulate_keystrokes("f9");
    // A host that knows of no breakpoints is not asked for any.
    assert!(toggled(&heard).is_empty());
    editor.update(cx, |editor, cx| editor.set_margin(true, cx));
    cx.run_until_parked();
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let place = beside(&state, 2, Some(GutterColumn::Icons), cx);
    click(place, cx);
    assert_eq!(toggled(&heard), [2]);
    // The caret did not go there.
    cx.simulate_keystrokes("down f9");
    assert_eq!(toggled(&heard), [2, 1]);
    assert!(lines(&editor, cx).is_empty());
    let number = beside(&state, 2, Some(GutterColumn::LineNumbers), cx);
    click(number, cx);
    let below = point(place.x, place.y + px(300.));
    click(below, cx);
    cx.simulate_mouse_down(place, MouseButton::Right, Modifiers::default());
    assert_eq!(toggled(&heard), [2, 1]);
}

#[gpui::test]
fn wrong_breakpoints_leave_those_before(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(TEXT, false, cx);
    set(&editor, &[0, 2], cx);
    editor.update(cx, |editor, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let other = DocumentKey {
            generation: key.generation + 1,
            ..key.clone()
        };
        for (key, version, given, error) in [
            (&other, version, vec![at(1)], EditError::Stale),
            (&key, Version(version.0 + 1), vec![at(1)], EditError::Stale),
            (&key, version, vec![at(1), at(6)], EditError::OutOfBounds),
            (&key, version, vec![at(1), at(1)], EditError::Duplicate),
        ] {
            let result = editor.set_breakpoints(key, version, &given, cx);
            assert_eq!(result, Err(error));
        }
        // The last line is empty, and there.
        assert_eq!(editor.set_breakpoints(&key, version, &[at(5)], cx), Ok(()));
    });
    assert_eq!(lines(&editor, cx), [5]);
}

#[gpui::test]
fn a_breakpoint_goes_with_its_line(cx: &mut TestAppContext) {
    type Case = (&'static [usize], Utf16Range, &'static str, &'static [usize]);
    let cases: &[Case] = &[
        // Before the letters of the line, with and without its spaces.
        (&[0], 0..0, "x", &[0]),
        (&[0], 0..0, "\n", &[1]),
        (&[1], 4..4, "\n", &[2]),
        (&[1], 6..6, "\n  ", &[2]),
        // Behind and within them.
        (&[1], 7..7, "\n", &[1]),
        (&[1], 9..9, "\n", &[1]),
        // Another word in the place of the first, and other lines in the place of these.
        (&[1], 6..9, "zwei", &[1]),
        (&[0, 1, 2], 0..15, "a\nb", &[0, 1]),
        // All of the line, with the line break before it or behind it.
        (&[1, 2], 4..10, "", &[1]),
        (&[1, 2], 3..9, "", &[1]),
        // Only its letters.
        (&[1], 6..9, "", &[1]),
        // Two lines become one.
        (&[0, 1], 3..6, "", &[0]),
        (&[4], 0..16, "", &[1]),
        (&[4], 0..22, "", &[]),
    ];
    for (before, range, text, after) in cases {
        let (editor, heard, cx) = open(TEXT, false, cx);
        set(&editor, before, cx);
        with(&editor, cx, |editor, window, cx| {
            let edit = [change(range.clone(), text)];
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edit, window, cx).unwrap();
            // Also before the library has told of it.
            let found = editor.breakpoints(cx);
            let found: Vec<_> = found.into_iter().map(|one| one.line).collect();
            assert_eq!(found, *after, "{range:?} {text:?} at once");
        });
        cx.run_until_parked();
        assert_eq!(lines(&editor, cx), *after, "{range:?} {text:?}");
        assert_eq!(moves(&heard), (before != after) as usize, "{range:?}");
    }
}

#[gpui::test]
fn undo_brings_no_breakpoint_back(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open(TEXT, false, cx);
    set(&editor, &[0, 2], cx);
    cx.simulate_keystrokes("ctrl-shift-k");
    cx.run_until_parked();
    assert_eq!((lines(&editor, cx), moves(&heard)), (vec![1], 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!((lines(&editor, cx), moves(&heard)), (vec![2], 2));
}

#[gpui::test]
fn the_strongest_of_two_breakpoints_stays(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    editor.update(cx, |editor, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let given = [
            Breakpoint {
                line: 0,
                state: BreakpointState::Disabled,
            },
            Breakpoint {
                line: 1,
                state: BreakpointState::Unverified,
            },
        ];
        let result = editor.set_breakpoints(&key, version, &given, cx);
        assert_eq!(result, Ok(()));
    });
    cx.simulate_keystrokes("delete");
    cx.simulate_keystrokes("delete");
    let left = editor.update(cx, |editor, cx| editor.breakpoints(cx));
    let state = BreakpointState::Unverified;
    assert_eq!(left, [Breakpoint { line: 0, state }]);
}

#[gpui::test]
fn a_letter_that_is_composed_takes_the_lines_along(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open(TEXT, false, cx);
    set(&editor, &[2], cx);
    // Over a line and its break.
    with(&editor, cx, |editor, _, cx| {
        editor.select(0..4, cx).unwrap();
    });
    compose(&editor, cx, "하");
    // Set while it is composed, and of the text without it.
    run_at(&editor, 2, cx);
    assert_eq!(moves(&heard), 0);
    compose(&editor, cx, "한");
    finish(&editor, cx, "한");
    cx.run_until_parked();
    assert_eq!((lines(&editor, cx), moves(&heard)), (vec![1], 1));
    assert_eq!(running(&editor, cx), Some(1));
}

#[gpui::test]
fn the_end_of_a_run_takes_the_line_and_the_values_and_nothing_else(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open(TEXT, false, cx);
    set(&editor, &[1, 2], cx);
    let values = |editor: &Entity<CodeEditor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.values_shown())
    };
    run_at(&editor, 2, cx);
    assert_eq!(values(&editor, cx), [(2, "a = 1 b".to_string())]);
    let caret = editor.update(cx, |editor, cx| editor.selection(cx));
    assert_eq!(caret, 0..0);
    // What was typed may have made them wrong. The line is still that line.
    cx.simulate_input("x\n");
    assert_eq!(values(&editor, cx), []);
    assert_eq!(running(&editor, cx), Some(3));
    set(&editor, &[1], cx);
    assert_eq!(running(&editor, cx), Some(3));
    editor.update(cx, |editor, cx| editor.end_running(cx));
    cx.run_until_parked();
    assert_eq!(running(&editor, cx), None);
    assert_eq!(lines(&editor, cx), [1]);
    // None of it is in the text or the history.
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    let (text, modified) = editor.update(cx, |editor, cx| {
        (editor.snapshot(cx).unwrap().text, editor.is_modified())
    });
    assert_eq!((text.as_str(), modified), (TEXT, false));
    assert!(toggled(&heard).is_empty());
}

#[gpui::test]
fn the_running_line_is_scrolled_to_out_of_its_fold(cx: &mut TestAppContext) {
    let mut text = String::from("function a() {\n  let b = 1;\n  b;\n}\n");
    text.extend((0..300).map(|line| format!("let n{line};\n")));
    let (editor, _, cx) = open(&text, false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    for line in [280, 1, 150] {
        cx.simulate_keystrokes("ctrl-home ctrl-shift-[");
        cx.run_until_parked();
        run_at(&editor, line, cx);
        let is_seen = state.read_with(cx, |state, _| {
            let place = state.row_bounds(line);
            place.is_some_and(|place| state.input_bounds().contains(&place.center()))
        });
        assert!(is_seen, "{line}");
        let caret = editor.update(cx, |editor, cx| editor.selection(cx));
        assert_eq!(caret, 0..0);
    }
}

#[gpui::test]
fn another_text_has_none_of_it(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(TEXT, false, cx);
    set(&editor, &[1], cx);
    run_at(&editor, 1, cx);
    with(&editor, cx, |editor, window, cx| {
        let mut key = editor.key().clone();
        key.generation += 1;
        let document = Document {
            key: key.clone(),
            text: "x\ny\nz".into(),
            language: Language::TypeScript,
            read_only: true,
        };
        editor.reload(document, window, cx).unwrap();
        assert_eq!(editor.breakpoints(cx), []);
        // A text that is only read can have them.
        let version = editor.version();
        let result = editor.set_breakpoints(&key, version, &[at(2)], cx);
        assert_eq!(result, Ok(()));
    });
    cx.run_until_parked();
    assert_eq!(lines(&editor, cx), [2]);
    assert_eq!(running(&editor, cx), None);
}

/// Says of each line with "function" what it is told to.
#[derive(Default)]
struct Host {
    lenses: RefCell<Vec<Lens>>,
    fails: std::cell::Cell<bool>,
}

impl LanguageHost for Host {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }

    fn lenses(&self, _: Request, _: &mut App) -> Answer<Vec<Lens>> {
        Task::ready(match self.fails.get() {
            true => Err("no".into()),
            false => Ok(Some(self.lenses.borrow().clone())),
        })
    }
}

fn lens(text: &str, piece: &str, id: &str) -> Lens {
    let start = text[..text.find(piece).unwrap()].encode_utf16().count();
    Lens {
        range: start..start + piece.encode_utf16().count(),
        title: format!("title of {id}"),
        id: id.into(),
    }
}

fn hosted(editor: &Entity<CodeEditor>, lenses: Vec<Lens>, cx: &mut VisualTestContext) -> Rc<Host> {
    let host = Rc::new(Host::default());
    *host.lenses.borrow_mut() = lenses;
    let given = host.clone();
    editor.update(cx, |editor, cx| editor.set_language_host(Some(given), cx));
    rest(cx);
    host
}

fn rest(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

fn taken(heard: &Heard) -> Vec<String> {
    let heard = heard.borrow();
    let ids = heard.iter().filter_map(|event| match event {
        EditorEvent::LensTaken { id, .. } => Some(id.clone()),
        _ => None,
    });
    ids.collect()
}

/// Where the lenses of a pane were painted.
fn painted(
    editor: &Entity<CodeEditor>,
    is_copy: bool,
    cx: &mut VisualTestContext,
) -> Vec<Point<Pixels>> {
    editor.read_with(cx, |editor, _| {
        let places = editor.lens_places(is_copy);
        let places = places.borrow();
        places.iter().map(|(bounds, _)| bounds.center()).collect()
    })
}

const CODE: &str = "let a;\nfunction b() {\n  a;\n}\nlet c;";

#[gpui::test]
fn a_lens_stands_above_its_line_and_is_taken_when_it_is_true(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open_as(Language::TypeScript, CODE, false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let top = |line, cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| state.row_bounds(line).unwrap().origin.y)
    };
    let (before, height) = (top(1, cx), top(1, cx) - top(0, cx));
    let function = "function b() {\n  a;\n}";
    let lenses = vec![lens(CODE, function, "1"), lens(CODE, function, "2")];
    let host = hosted(&editor, lenses, cx);
    assert_eq!(top(1, cx), before + height);
    let places = painted(&editor, false, cx);
    assert_eq!(places.len(), 2);
    assert!(places[0].x < places[1].x && places[0].y == places[1].y);
    assert!(top(0, cx) + height < places[0].y && places[0].y < top(1, cx));
    click(places[1], cx);
    assert_eq!(taken(&heard), ["2"]);
    // With the keys, from within the function.
    cx.simulate_keystrokes("down down ctrl-k ctrl-l enter");
    assert_eq!(taken(&heard), ["2", "1"]);
    // After an edit it is still there, but not true any more until the host has answered.
    cx.simulate_keystrokes("ctrl-home enter");
    let places = painted(&editor, false, cx);
    assert_eq!(top(2, cx), before + height * 2.);
    click(places[0], cx);
    assert_eq!(taken(&heard), ["2", "1"]);
    // One that is wrong takes all away, and so do a failure and another host.
    host.lenses.borrow_mut()[0].range = 5..900;
    rest(cx);
    assert_eq!(top(2, cx), before + height);
    *host.lenses.borrow_mut() = vec![lens(CODE, "let a", "3")];
    cx.simulate_input("x");
    rest(cx);
    assert_eq!(painted(&editor, false, cx).len(), 1);
    host.fails.set(true);
    cx.simulate_input("x");
    rest(cx);
    assert_eq!(painted(&editor, false, cx).len(), 0);
    host.fails.set(false);
    cx.simulate_input("x");
    rest(cx);
    assert_eq!(painted(&editor, false, cx).len(), 1);
    editor.update(cx, |editor, cx| editor.set_language_host(None, cx));
    cx.run_until_parked();
    assert_eq!(painted(&editor, false, cx).len(), 0);
}

#[gpui::test]
fn the_lenses_of_the_smallest_piece_are_listed(cx: &mut TestAppContext) {
    let page = "<p>가</p><script>function a() { function b() {} }</script>";
    let (editor, heard, cx) = open_as(Language::Html, page, false, cx);
    let lenses = vec![
        lens(page, "function a() { function b() {} }", "a"),
        lens(page, "function b() {}", "b"),
    ];
    let host = hosted(&editor, lenses, cx);
    let inner = page[..page.find("{} }").unwrap()].encode_utf16().count();
    editor.update(cx, |editor, cx| editor.select(inner..inner, cx).unwrap());
    cx.simulate_keystrokes("ctrl-k ctrl-l enter");
    assert_eq!(taken(&heard), ["b"]);
    editor.update(cx, |editor, cx| editor.select(1..1, cx).unwrap());
    cx.simulate_keystrokes("ctrl-k ctrl-l enter");
    assert_eq!(taken(&heard), ["b"]);
    // One that leaves its script is wrong.
    host.lenses.borrow_mut()[0].range.start = 0;
    cx.simulate_keystrokes("escape");
    cx.simulate_input(" ");
    rest(cx);
    assert_eq!(painted(&editor, false, cx).len(), 0);
}

#[gpui::test]
fn what_is_looked_at_stays_when_lenses_come(cx: &mut TestAppContext) {
    let text: String = (0..300).map(|line| format!("let n{line};\n")).collect();
    let (editor, _, cx) = open(&text, false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let end = text.len();
    editor.update(cx, |editor, cx| editor.select(end..end, cx).unwrap());
    cx.simulate_keystrokes("pageup pageup");
    cx.run_until_parked();
    let first = state.read_with(cx, |state, _| state.visible_row_range().unwrap().start) + 5;
    let top = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| state.row_bounds(first).unwrap().origin.y)
    };
    let before = top(cx);
    let lenses = [3, 40, 90].map(|line| lens(&text, &format!("let n{line};"), "x"));
    hosted(&editor, lenses.to_vec(), cx);
    assert_eq!(top(cx), before);
    editor.update(cx, |editor, cx| editor.set_language_host(None, cx));
    cx.run_until_parked();
    assert_eq!(top(cx), before);
}

#[gpui::test]
fn both_panes_have_it_and_each_its_own_folds(cx: &mut TestAppContext) {
    let (split, editor, heard, cx) = panes_as(Language::TypeScript, CODE, cx);
    set(&editor, &[2], cx);
    let function = "function b() {\n  a;\n}";
    hosted(&editor, vec![lens(CODE, function, "1")], cx);
    let copy = copy(&split, cx);
    let place = beside(&copy, 1, Some(GutterColumn::Icons), cx);
    click(place, cx);
    assert_eq!(toggled(&heard), [1]);
    // The pane that was clicked at did not become the active one.
    assert_eq!(
        split.read_with(cx, |split, _| split.active_pane()),
        Pane::First
    );
    let places = painted(&editor, true, cx);
    assert_eq!(places.len(), 1);
    click(places[0], cx);
    assert_eq!(taken(&heard), ["1"]);
    // Folded in one pane, the line that is left has the breakpoint there.
    cx.simulate_keystrokes("down ctrl-shift-[");
    cx.run_until_parked();
    let shown = |is_copy, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, cx| editor.break_rows_shown(is_copy, cx))
    };
    assert_eq!((shown(false, cx), shown(true, cx)), (vec![1], vec![2]));
    assert_eq!(lines(&editor, cx), [2]);
}

#[gpui::test]
fn lenses_give_way_to_a_comparison_and_come_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open_as(Language::TypeScript, CODE, false, cx);
    hosted(&editor, vec![lens(CODE, "let c;", "1")], cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let top = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| {
            state.row_bounds(4).unwrap().origin.y - state.row_bounds(3).unwrap().origin.y
        })
    };
    let with_lens = top(cx);
    let diff = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| DiffEditor::new(CODE, editor, window, cx))
    });
    cx.run_until_parked();
    assert_eq!(top(cx), with_lens / 2.);
    drop(diff);
    cx.update(|_, _| {});
    cx.run_until_parked();
    assert_eq!(top(cx), with_lens);
    let focus = editor.read_with(cx, |editor, cx| editor.focus_handle(cx));
    cx.update(|window, cx| focus.focus(window, cx));
}

#[gpui::test]
fn a_line_written_above_the_code_leaves_the_breakpoint_with_the_code(cx: &mut TestAppContext) {
    let (editor, heard, cx) = open(TEXT, false, cx);
    set(&editor, &[1, 3], cx);
    // Before the letters of the line, one after the other.
    editor.update(cx, |editor, cx| editor.select(6..6, cx).unwrap());
    cx.simulate_input("new();");
    assert_eq!(lines(&editor, cx), [1, 3]);
    cx.simulate_keystrokes("enter");
    assert_eq!((lines(&editor, cx), moves(&heard)), (vec![2, 4], 1));
    // What is written into an empty line is its code from then on.
    cx.simulate_keystrokes("down down");
    cx.simulate_input("four();");
    cx.simulate_keystrokes("enter");
    assert_eq!(lines(&editor, cx), [2, 4]);
}
