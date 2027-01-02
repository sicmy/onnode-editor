//! Texts of a hundred thousand lines: the same results, in little time.

#![allow(clippy::single_range_in_vec_init)]

use crate::testing::*;
use gpui::{TestAppContext, VisualTestContext};
use std::time::Instant;

#[gpui::test]
fn a_hundred_thousand_lines_are_edited_like_ten(cx: &mut TestAppContext) {
    for count in [10, 100_000] {
        // Without a line break at the end, so that the last place is the end of the text.
        let mut text: String = (0..count)
            .map(|line| format!("let 값{line} = {line}; // 😀\n"))
            .collect();
        text.pop();
        let bytes = |line: usize| {
            let before = text.split_inclusive('\n').take(line);
            before.map(str::len).sum::<usize>()
        };
        let units = |byte: usize| text[..byte].encode_utf16().count();
        let places = [0, bytes(count / 2), bytes(count - 1), text.len()];
        let (editor, _, cx) = open(&text, false, cx);
        let breaks = |cx: &mut VisualTestContext| {
            let all = with(&editor, cx, |editor, _, cx| editor.breakpoints(cx));
            all.into_iter().map(|one| one.line).collect::<Vec<_>>()
        };
        with(&editor, cx, |editor, _, cx| {
            let all = [0, count / 2, count - 1].map(|line| crate::Breakpoint {
                line,
                state: crate::BreakpointState::Set,
            });
            let (key, version) = (editor.key().clone(), editor.version());
            editor.set_breakpoints(&key, version, &all, cx).unwrap();
        });
        // From the end, so that the places before stay.
        let mut expected = text.clone();
        for place in places.into_iter().rev() {
            let at = units(place);
            with(&editor, cx, |editor, _, cx| editor.select(at..at, cx)).unwrap();
            cx.simulate_input("찾");
            compose(&editor, cx, "으");
            finish(&editor, cx, "을");
            cx.simulate_keystrokes("enter");
            expected.insert_str(place, "찾을\n");
        }
        // Not with assert_eq: the texts are long.
        let is_text = |expected: &str, cx: &mut VisualTestContext| seen(&editor, cx).0 == expected;
        assert!(is_text(&expected, cx), "{count}: letters are missing");
        assert_eq!(breaks(cx), [1, count / 2 + 2, count + 2]);
        // Every place is found, one after the other and around the end.
        with(&editor, cx, |editor, _, cx| editor.select(0..0, cx)).unwrap();
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("찾을");
        cx.simulate_keystrokes("escape");
        let mut found = vec![seen(&editor, cx).2.start];
        for _ in 0..places.len() {
            cx.simulate_keystrokes("f3");
            found.push(seen(&editor, cx).2.start);
        }
        let place = |index: usize| units(places[index]) + 3 * index;
        let around: Vec<_> = (0..=places.len()).map(|index| place(index % 4)).collect();
        assert_eq!(found, around, "{count}");
        // Back to the first text and forward again. The place typed at first comes back with it.
        let mut steps = 0;
        while !is_text(&text, cx) {
            cx.simulate_keystrokes("ctrl-z");
            steps += 1;
            assert!(steps < 20, "{count}: undo does not lead back");
        }
        assert_eq!(seen(&editor, cx).2, units(text.len())..units(text.len()));
        assert_eq!(breaks(cx), [0, count / 2, count - 1]);
        for _ in 0..steps {
            cx.simulate_keystrokes("ctrl-y");
        }
        assert!(is_text(&expected, cx), "{count}: redo");
        assert_eq!(seen(&editor, cx).2, 3..3);
        assert_eq!(breaks(cx), [1, count / 2 + 2, count + 2]);
    }
}

#[gpui::test]
fn by_lines_large_text_ui_thread_cost(cx: &mut TestAppContext) {
    let old_diff: String = (0..20_000).map(|i| format!("let a_{i} = {i};\n")).collect();
    let new_diff: String = (0..20_000).map(|i| format!("let b_{i} = {i};\n")).collect();

    let (e_base, _, cx) = open(&old_diff, false, cx);
    let t0 = Instant::now();
    with(&e_base, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_diff.len(), &new_diff)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let diff_0bp = t0.elapsed().as_millis();

    let (e_bp, _, cx) = open(&old_diff, false, cx);
    set(&e_bp, &[10], cx);
    let t1 = Instant::now();
    with(&e_bp, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_diff.len(), &new_diff)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let diff_1bp = t1.elapsed().as_millis();

    let old_ind: String = (0..20_000).map(|i| format!("let x_{i} = {i};\n")).collect();
    let new_ind: String = (0..20_000)
        .map(|i| format!("  let x_{i} = {i};\n"))
        .collect();

    let (e_ind0, _, cx) = open(&old_ind, false, cx);
    let t2 = Instant::now();
    with(&e_ind0, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_ind.len(), &new_ind)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let ind_0bp = t2.elapsed().as_millis();

    let (e_ind1, _, cx) = open(&old_ind, false, cx);
    set(&e_ind1, &[10], cx);
    let t3 = Instant::now();
    with(&e_ind1, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(
                &key,
                version,
                &[change(0..old_ind.len(), &new_ind)],
                window,
                cx,
            )
            .unwrap();
    });
    cx.run_until_parked();
    let ind_1bp = t3.elapsed().as_millis();

    let t4 = Instant::now();
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undo_1bp = t4.elapsed().as_millis();

    println!(
        "by_lines_isolated_20k: diff(0bp={diff_0bp}ms, 1bp={diff_1bp}ms) indent(0bp={ind_0bp}ms, 1bp={ind_1bp}ms, undo_1bp={undo_1bp}ms)"
    );
}

/// Each of these took time by the square of the number of places.
#[gpui::test]
fn many_places_take_little_time(cx: &mut TestAppContext) {
    let mut took = Vec::new();
    let (editor, _, cx) = open(&"foo\n".repeat(20_000), false, cx);
    let places: Vec<_> = (0..20_000).map(|at| at * 4..at * 4 + 3).collect();
    put(&editor, cx, &places);
    compose(&editor, cx, "한");
    let started = Instant::now();
    finish(&editor, cx, "한");
    took.push(("letter", started.elapsed()));
    assert_eq!(seen(&editor, cx).0, "한\n".repeat(20_000));

    let line = "한foo();".repeat(20_000);
    let text = format!("foo\nfunction f() {{\n{line}\n}}\n");
    let (editor, _, cx) = open(&text, false, cx);
    search(&editor, cx, "foo");
    cx.simulate_keystrokes("ctrl-k ctrl-0");
    let started = Instant::now();
    cx.simulate_keystrokes("alt-enter");
    took.push(("fold", started.elapsed()));

    let text = format!(
        "/* {} */",
        "token one two three four five six\n".repeat(10_000)
    );
    let (editor, _, cx) = open(&text, false, cx);
    cx.run_until_parked();
    let places = text.match_indices("token").map(|(at, _)| at..at + 5);
    put(&editor, cx, &places.collect::<Vec<_>>());
    let started = Instant::now();
    cx.simulate_keystrokes("shift-alt-a");
    took.push(("comment", started.elapsed()));
    assert!(seen(&editor, cx).0.starts_with("token"));
    // About a second now, and a minute and a half before.
    let all: std::time::Duration = took.iter().map(|(_, took)| *took).sum();
    assert!(all.as_secs() < 30, "{took:?}");
}
