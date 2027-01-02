//! What the last review of these found.
use crate::{review_1_tests::*, tests::*, *};
use gpui::{App, Task, TestAppContext};
use std::{cell::RefCell, rc::Rc};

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

struct Answers(RefCell<Vec<Lens>>);

impl LanguageHost for Answers {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(Vec::new()))
    }

    fn lenses(&self, _: Request, _: &mut App) -> Answer<Vec<Lens>> {
        Task::ready(Ok(Some(self.0.borrow().clone())))
    }
}

/// The list is open when the host says something else about the same text.
#[gpui::test]
fn the_list_takes_no_other_lens_than_it_shows(cx: &mut TestAppContext) {
    let lens = |id: &str| Lens {
        range: 0..6,
        title: format!("title {id}"),
        id: id.into(),
    };
    let taken = |heard: &Heard| {
        let heard = heard.borrow();
        let ids = heard.iter().filter_map(|event| match event {
            EditorEvent::LensTaken { id, .. } => Some(id.clone()),
            _ => None,
        });
        ids.collect::<Vec<_>>()
    };
    for (answer, wanted) in [("old", vec!["old"]), ("new", vec![])] {
        let (editor, heard, cx) = open("let a;\nlet b;", false, cx);
        let host = Rc::new(Answers(RefCell::new(vec![lens("old"), lens("second")])));
        let given = host.clone();
        editor.update(cx, |editor, cx| editor.set_language_host(Some(given), cx));
        rest(cx);
        cx.simulate_keystrokes("ctrl-k ctrl-l");
        assert!(editor.read_with(cx, |editor, _| editor.fixes.is_some()));
        *host.0.borrow_mut() = vec![lens(answer), lens("second")];
        editor.update(cx, |editor, cx| {
            let found = crate::lenses::placed(&editor.parts, host.0.borrow().clone()).unwrap();
            editor.set_lenses(found, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(taken(&heard), wanted, "{answer}");
        assert!(text(&editor, cx).ends_with("let a;\nlet b;"));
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

/// Whoever asks right after an edit hears what stays true, whatever was replaced and in however many places.
#[gpui::test]
fn the_answer_at_once_is_the_one_that_stays(cx: &mut TestAppContext) {
    let mut seed = 88172645463325252u64;
    let mut next = |count: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % count
    };
    let pieces = ["x\n", "x\n", "  y;\n", "\n", "한;\n", "z", "  "];
    for turn in 0..60 {
        let code: String = (0..2 + next(8)).map(|_| pieces[next(7)]).collect();
        let (editor, _, cx) = open(&code, false, cx);
        let count = code.split('\n').count();
        let marked: Vec<_> = (0..count).filter(|_| next(2) == 0).collect();
        set(&editor, &marked, cx);
        let length = code.encode_utf16().count();
        let mut places: Vec<_> = (0..2 * (1 + next(3))).map(|_| next(length + 1)).collect();
        places.sort();
        places.dedup();
        let edits: Vec<_> = places
            .as_chunks::<2>()
            .0
            .iter()
            .map(|place| {
                let new: String = (0..next(3)).map(|_| pieces[next(7)]).collect();
                change(place[0]..place[1], &new)
            })
            .collect();
        let at_once = with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &edits, window, cx).unwrap();
            let all = editor.breakpoints(cx).into_iter();
            all.map(|one| one.line).collect::<Vec<_>>()
        });
        cx.run_until_parked();
        let later = lines(&editor, cx);
        assert_eq!(at_once, later, "{turn}: {code:?} {marked:?} {edits:?}");
    }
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

/// Opened before the host has answered, the list says there are none. That is not to stay when there are.
#[gpui::test]
fn an_empty_list_does_not_outlast_the_answer(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\nlet b;", false, cx);
    let host = Rc::new(Answers(RefCell::new(Vec::new())));
    let given = host.clone();
    editor.update(cx, |editor, cx| editor.set_language_host(Some(given), cx));
    rest(cx);
    cx.simulate_keystrokes("ctrl-k ctrl-l");
    assert!(editor.read_with(cx, |editor, _| editor.fixes.is_some()));
    editor.update(cx, |editor, cx| {
        let lens = Lens {
            range: 0..6,
            title: "one".into(),
            id: "one".into(),
        };
        let found = crate::lenses::placed(&editor.parts, vec![lens]).unwrap();
        editor.set_lenses(found, cx);
    });
    assert!(editor.read_with(cx, |editor, _| editor.fixes.is_none()));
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

/// The lenses are out of date when the list is opened, and then the host says the same of the new text.
#[gpui::test]
fn an_empty_list_does_not_outlast_the_same_answer(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\nlet b;", false, cx);
    let lens = Lens {
        range: 0..6,
        title: "one".into(),
        id: "one".into(),
    };
    let host = Rc::new(Answers(RefCell::new(vec![lens.clone()])));
    editor.update(cx, |editor, cx| editor.set_language_host(Some(host), cx));
    rest(cx);
    with(&editor, cx, |editor, window, cx| {
        let (key, version) = (editor.key().clone(), editor.version());
        editor
            .edit(&key, version, &[change(13..13, " ")], window, cx)
            .unwrap();
        editor.show_lenses(window, cx);
        assert!(
            editor
                .fixes
                .as_ref()
                .is_some_and(|list| list.found.is_empty())
        );
        let found = crate::lenses::placed(&editor.parts, vec![lens]).unwrap();
        editor.set_lenses(found, cx);
        assert!(editor.fixes.is_none());
    });
}

/// The library leaves a caret at every edit, also where two of them touch, and comes back to them when it is done again.
#[gpui::test]
fn edits_that_touch_keep_their_carets(cx: &mut TestAppContext) {
    type Case = (
        &'static [(std::ops::Range<usize>, &'static str)],
        &'static str,
        &'static [usize],
    );
    let cases: &[Case] = &[
        (&[(0..1, "XY"), (1..2, "Z")], "XYZ", &[2, 3]),
        (&[(0..1, ""), (1..1, "Z")], "Zb", &[0, 1]),
        (&[(0..1, "XY"), (1..2, "")], "XY", &[2]),
        (&[(0..1, ""), (1..2, "")], "", &[0]),
    ];
    for (edits, wanted, carets) in cases {
        let (editor, _, cx) = open("ab", false, cx);
        let changes: Vec<_> = edits
            .iter()
            .map(|(at, new)| change(at.clone(), new))
            .collect();
        with(&editor, cx, |editor, window, cx| {
            let (key, version) = (editor.key().clone(), editor.version());
            editor.edit(&key, version, &changes, window, cx).unwrap();
        });
        cx.run_until_parked();
        let seen = |cx: &mut gpui::VisualTestContext| {
            editor.read_with(cx, |editor, cx| {
                let state = editor.state.read(cx);
                let all = state.selections().into_iter();
                let mut all: Vec<_> = all.map(|one| one.0.end).collect();
                all.sort();
                (state.text().to_string(), all)
            })
        };
        let wanted = (wanted.to_string(), carets.to_vec());
        assert_eq!(seen(cx), wanted, "{edits:?}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&editor, cx), "ab", "{edits:?}");
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(seen(cx), wanted, "again {edits:?}");
    }
}

/// Only what is taken away is joined, for then no place between two edits is lost.
#[test]
fn only_deletions_that_touch_are_joined() {
    let edits = |all: &[(std::ops::Range<usize>, &str)]| {
        let all = all.iter().map(|(at, new)| (at.clone(), new.to_string()));
        all.collect::<Vec<_>>()
    };
    let same = [
        (0..1, "XY"),
        (1..2, "Z"),
        (2..3, ""),
        (3..3, "a"),
        (3..3, "b"),
        (3..4, ""),
        (5..6, ""),
    ];
    assert_eq!(crate::fixes::joined(edits(&same)), edits(&same));
    let gone = [(0..1, ""), (1..2, ""), (2..4, ""), (5..6, "")];
    assert_eq!(
        crate::fixes::joined(edits(&gone)),
        edits(&[(0..4, ""), (5..6, "")])
    );
}
