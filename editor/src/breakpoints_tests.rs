//! Breakpoints that stay with their lines through edits, compositions and panes.

use crate::{split_tests::*, testing::*, *};
use gpui::{AppContext as _, Entity, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use gpui_component::{input::EditorState, input::GutterColumn, input::InputHitArea};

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

#[gpui::test]
fn the_copy_has_all_breakpoints_while_a_letter_is_composed(cx: &mut TestAppContext) {
    let (_split, editor, _, cx) = panes_as(Language::TypeScript, "aaa\nbbb\nccc\nddd\neee", cx);
    set(&editor, &[0, 1, 3], cx);
    editor.update(cx, |editor, cx| editor.select(0..8, cx).unwrap());
    compose(&editor, cx, "한");
    let rows = editor.read_with(cx, |editor, cx| editor.break_rows_shown(true, cx));
    assert_eq!(rows, [0, 1, 3]);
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

/// The place before a letter that came to nothing is of no use to the same text later.
#[gpui::test]
fn a_cancelled_letter_brings_no_breakpoint_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("aaa\nbbb\nccc\n", false, cx);
    set(&editor, &[0, 1], cx);
    compose(&editor, cx, "하");
    compose(&editor, cx, "");
    editor.update_in(cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down ctrl-shift-k");
    assert_eq!(lines(&editor, cx), [0]);
    let at_once = with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        let back = [change(4..4, "bbb\n")];
        editor.edit(&key, version, &back, window, cx).unwrap();
        let at_once = editor.breakpoints(cx);
        editor.end_running(cx);
        at_once
    });
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "aaa\nbbb\nccc\n");
    assert_eq!((at_once.len(), lines(&editor, cx)), (1, vec![0]));
}

/// The text, the carets, the key, the line of the breakpoint, and both after that.
type Move = (
    &'static str,
    &'static [usize],
    &'static str,
    usize,
    &'static str,
    usize,
);

#[gpui::test]
fn every_line_takes_its_breakpoint_along(cx: &mut TestAppContext) {
    let cases: &[Move] = &[
        // Two equal lines are passed.
        ("a\nX\nb\nX\n", &[0, 4], "alt-down", 1, "X\na\nX\nb\n", 0),
        ("a\nX\nb\nX\n", &[0, 4], "alt-down", 3, "X\na\nX\nb\n", 2),
        ("X\na\nX\nb\n", &[2, 6], "alt-up", 0, "a\nX\nb\nX\n", 1),
        ("X\na\nX\nb\n", &[2, 6], "alt-up", 2, "a\nX\nb\nX\n", 3),
        // A blank line is passed.
        ("aaa\n\nbbb\n", &[5], "alt-up", 1, "aaa\nbbb\n\n", 2),
        ("aaa\n\nbbb\n", &[5], "alt-up", 2, "aaa\nbbb\n\n", 1),
        ("aaa\n\nbbb\n", &[0], "alt-down", 1, "\naaa\nbbb\n", 0),
        ("aaa\n\nbbb\n", &[0], "alt-down", 0, "\naaa\nbbb\n", 1),
        // A blank line is moved.
        ("a\n\nb", &[2], "alt-down", 1, "a\nb\n", 2),
        ("a\n\nb", &[2], "alt-down", 2, "a\nb\n", 1),
        ("a\n\nb", &[2], "alt-up", 1, "\na\nb", 0),
        ("a\n\nb", &[2], "alt-up", 0, "\na\nb", 1),
    ];
    for (code, carets, key, from, moved, to) in cases {
        let (editor, _, cx) = open(code, false, cx);
        let state = editor.read_with(cx, |editor, _| editor.state.clone());
        let places = carets.iter().map(|at| (*at..*at, false)).collect();
        state.update(cx, |state, cx| state.set_selections(places, cx));
        cx.run_until_parked();
        set(&editor, &[*from], cx);
        cx.simulate_keystrokes(key);
        assert_eq!(text(&editor, cx), *moved);
        assert_eq!(lines(&editor, cx), [*to], "{code:?} {key} {from}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), *code);
        assert_eq!(lines(&editor, cx), [*from], "undone: {code:?} {key} {from}");
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(lines(&editor, cx), [*to], "redone: {code:?} {key} {from}");
    }
}

#[gpui::test]
fn what_is_set_under_a_letter_is_there_for_everybody_else(cx: &mut TestAppContext) {
    let (_split, editor, _, cx) = panes_as(Language::TypeScript, "한\nbbb\nccc\n", cx);
    set(&editor, &[], cx);
    editor.update(cx, |editor, cx| editor.select(0..6, cx).unwrap());
    compose(&editor, cx, "한");
    set(&editor, &[1], cx);
    run_at(&editor, 1, cx);
    assert_eq!(lines(&editor, cx), [1]);
    assert_eq!(running(&editor, cx), Some(1));
    let rows = editor.read_with(cx, |editor, cx| editor.break_rows_shown(true, cx));
    assert_eq!(rows, [1]);
}

#[gpui::test]
fn a_line_with_code_left_keeps_its_breakpoint(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("foo();\nbar();\n", false, cx);
    set(&editor, &[0], cx);
    for edit in [change(0..0, "baz(); "), change(7..14, "")] {
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &[edit], window, cx).unwrap();
        });
        cx.run_until_parked();
    }
    assert_eq!(text(&editor, cx), "baz(); bar();\n");
    assert_eq!(lines(&editor, cx), [0]);
}

#[gpui::test]
fn by_lines_migrates_breakpoint_of_deleted_line_before_suffix(cx: &mut TestAppContext) {
    let code = "function a() {\n  foo();\n  stop();\n}\n";
    let made = "function a() {\n    foo();\n}\n";

    let (editor_each, _, cx) = open(code, false, cx);
    set(&editor_each, &[2], cx);
    run_at(&editor_each, 2, cx);
    with(&editor_each, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(15..15, "  "), change(24..34, "")],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor_each, cx), made);
    assert_eq!(lines(&editor_each, cx), Vec::<usize>::new());
    assert_eq!(running(&editor_each, cx), None);

    let (editor_all, _, cx) = open(code, false, cx);
    set(&editor_all, &[2], cx);
    run_at(&editor_all, 2, cx);
    with(&editor_all, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(&key, version, &[change(0..code.len(), made)], window, cx)
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(text(&editor_all, cx), made);
    assert_eq!(lines(&editor_all, cx), Vec::<usize>::new());
    assert_eq!(running(&editor_all, cx), None);
}

/// Of two equal lines the first one goes. Who asks before the library has told of it hears the same as later.
#[gpui::test]
fn a_breakpoint_is_gone_at_once_with_its_line(cx: &mut TestAppContext) {
    for snippet in [false, true] {
        let (editor, _, cx) = open("x\nx\ny", false, cx);
        set(&editor, &[0, 2], cx);
        let at_once = with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            let gone = change(0..2, "");
            match snippet {
                true => editor.insert_snippet(&key, version, &gone, window, cx),
                false => editor.edit(&key, version, &[gone], window, cx),
            }
            .unwrap();
            let all = editor.breakpoints(cx);
            let version = editor.version();
            editor.set_breakpoints(&key, version, &all, cx).unwrap();
            all.into_iter().map(|one| one.line).collect::<Vec<_>>()
        });
        cx.run_until_parked();
        assert_eq!(
            (at_once, lines(&editor, cx)),
            (vec![1], vec![1]),
            "{snippet}"
        );
    }
}

/// The first letter of the line is not in what is replaced.
#[gpui::test]
fn a_letter_outside_of_a_selection_keeps_its_breakpoint(cx: &mut TestAppContext) {
    let code = "foo(1);\nfoo(2);\nbar(3);";
    let (editor, _, cx) = open(code, false, cx);
    set(&editor, &[0], cx);
    editor.update(cx, |editor, cx| editor.select(4..21, cx).unwrap());
    cx.simulate_input("2");
    assert_eq!(text(&editor, cx), "foo(2);");
    assert_eq!(lines(&editor, cx), [0]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), code);
    assert_eq!(lines(&editor, cx), [0]);
}

/// Breakpoints, edits, and where the breakpoints belong then, at once and later.
#[gpui::test]
fn a_breakpoint_stays_with_its_own_line(cx: &mut TestAppContext) {
    type Case = (
        &'static str,
        &'static [usize],
        &'static [(std::ops::Range<usize>, &'static str)],
        &'static str,
        &'static [usize],
    );
    let cases: &[Case] = &[
        // Two lines are one for a moment, between two edits of one command.
        (
            "a\nb",
            &[0, 1],
            &[(1..1, "!\n"), (1..2, "")],
            "a!\nb",
            &[0, 1],
        ),
        (
            "a\nb\nc",
            &[0, 1, 2],
            &[(1..2, ""), (3..3, "\n")],
            "ab\n\nc",
            &[0, 2],
        ),
        // Told in two pieces it is the same as in one.
        ("a\nb", &[0], &[(0..1, ""), (1..2, "")], "b", &[]),
        ("a\nb", &[0, 1], &[(0..1, ""), (1..2, "")], "b", &[0]),
        (
            "a\nb",
            &[0],
            &[(0..1, ""), (1..1, ""), (1..2, "")],
            "b",
            &[],
        ),
        // The next line is changed by an edit that touches the one that takes this line away.
        ("x\nx!", &[0], &[(0..2, ""), (2..4, "x")], "x", &[]),
        ("x\nx!", &[1], &[(0..2, ""), (2..4, "x")], "x", &[0]),
        // Of two equal lines the first one goes, and only blanks come.
        ("x\nx\ny", &[0], &[(0..2, "  ")], "  x\ny", &[]),
        ("x\nx\ny", &[1], &[(0..2, "  ")], "  x\ny", &[0]),
        ("x\nx\nx\ny", &[0, 2], &[(0..4, "\t")], "\tx\ny", &[0]),
        ("y\nx\nx", &[2], &[(3..5, "  ")], "y\nx  ", &[]),
        ("y\nx\nx", &[1], &[(3..5, "  ")], "y\nx  ", &[1]),
        // Another line comes in its place.
        ("x\nx\ny", &[0, 1], &[(0..2, "z\n  ")], "z\n  x\ny", &[0, 1]),
    ];
    for (code, marked, edits, wanted, places) in cases {
        let (editor, _, cx) = open(code, false, cx);
        set(&editor, marked, cx);
        let edits: Vec<_> = edits
            .iter()
            .map(|(at, new)| change(at.clone(), new))
            .collect();
        let at_once = with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edits, window, cx).unwrap();
            let all = editor.breakpoints(cx).into_iter();
            all.map(|one| one.line).collect::<Vec<_>>()
        });
        cx.run_until_parked();
        assert_eq!(text(&editor, cx), *wanted);
        let seen = (at_once, lines(&editor, cx));
        let wanted = (places.to_vec(), places.to_vec());
        assert_eq!(seen, wanted, "{code:?} {marked:?} {edits:?}");
    }
}

/// Where a breakpoint belongs is worked out from the letters that are left: with the first letter of its line, when that is there still. And a line
/// that has only letters of lines without one gets none.
#[gpui::test]
fn breakpoints_go_with_the_letters_that_are_left(cx: &mut TestAppContext) {
    let mut seed = 1181783497276652981u64;
    let mut next = |count: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % count
    };
    let lines_of = ["x", "x", "  y;", "", "z;", "  "];
    let put = ["", "", " ", "\n", "  \n", "w", "x\n"];
    let mut wrong = 0;
    for turn in 0..60 {
        let parts: Vec<_> = (0..2 + next(6)).map(|_| lines_of[next(6)]).collect();
        let code = parts.join("\n");
        let marked: Vec<_> = (0..parts.len()).filter(|_| next(2) == 0).collect();
        let mut places: Vec<_> = (0..2 * (1 + next(3)))
            .map(|_| next(code.len() + 1))
            .collect();
        places.sort();
        let edits: Vec<_> = places
            .as_chunks::<2>()
            .0
            .iter()
            .map(|place| (place[0]..place[1], put[next(7)]))
            .collect();
        // Every letter with the line it was in and whether it was the first there. None: it is new.
        let mut row = 0;
        let mut is_first = true;
        let mut letters: Vec<(char, Option<(usize, bool)>)> = Vec::new();
        for letter in code.chars() {
            let is_letter = !letter.is_whitespace();
            letters.push((letter, is_letter.then_some((row, is_letter && is_first))));
            is_first &= !is_letter;
            if letter == '\n' {
                row += 1;
                is_first = true;
            }
        }
        for (at, new) in edits.iter().rev() {
            letters.splice(at.clone(), new.chars().map(|letter| (letter, None)));
        }
        let wanted: String = letters.iter().map(|one| one.0).collect();
        let now: Vec<_> = letters.split(|one| one.0 == '\n').collect();
        let (editor, _, cx) = open(&code, false, cx);
        set(&editor, &marked, cx);
        let changes: Vec<_> = edits
            .iter()
            .map(|(at, new)| change(at.clone(), new))
            .collect();
        let at_once = with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &changes, window, cx).unwrap();
            let all = editor.breakpoints(cx).into_iter();
            all.map(|one| one.line).collect::<Vec<_>>()
        });
        cx.run_until_parked();
        assert_eq!(text(&editor, cx), wanted, "{code:?} {edits:?}");
        let later = lines(&editor, cx);
        // A blank line has no letter to go by, so nothing is said about the ones it may have joined.
        let is_clear = marked.iter().all(|line| !parts[*line].trim().is_empty());
        for (row, line) in now.iter().enumerate() {
            let mut olds = line.iter().filter_map(|one| one.1);
            let must = olds
                .clone()
                .any(|(old, first)| first && marked.contains(&old));
            let is_new = line
                .iter()
                .any(|one| one.1.is_none() && !one.0.is_whitespace());
            let has_letters = olds.clone().next().is_some();
            let must_not =
                is_clear && has_letters && !is_new && !olds.any(|(old, _)| marked.contains(&old));
            for seen in [&at_once, &later] {
                if must && !seen.contains(&row) || must_not && seen.contains(&row) {
                    wrong += 1;
                    eprintln!(
                        "WRONG {turn} {code:?} {marked:?} {edits:?} {wanted:?}: {seen:?}, line {row}"
                    );
                    break;
                }
            }
        }
    }
    assert_eq!(wrong, 0);
}
