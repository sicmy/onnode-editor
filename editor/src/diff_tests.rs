//! Two texts side by side: what counts as a change, that the lines stand level, and that one change is put back and nothing else.

use crate::{testing::*, *};
use gpui::{
    AppContext as _, Entity, EntityInputHandler as _, Focusable as _, TestAppContext,
    VisualTestContext,
};
use gpui_component::Root;
use std::{cell::RefCell, rc::Rc, time::Duration};

type Told = Rc<RefCell<Vec<DiffEvent>>>;

fn beside<'a>(
    original: &str,
    modified: &str,
    read_only: bool,
    cx: &'a mut TestAppContext,
) -> (
    Entity<DiffEditor>,
    Entity<CodeEditor>,
    Told,
    &'a mut VisualTestContext,
) {
    cx.update(crate::init);
    let told = Told::default();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let document = Document {
            key: key(),
            text: modified.into(),
            language: Language::TypeScript,
            read_only,
        };
        let editor = cx.new(|cx| CodeEditor::new(document, window, cx));
        let diff = cx.new(|cx| DiffEditor::new(original, editor.clone(), window, cx));
        let log = told.clone();
        cx.subscribe(&diff, move |_, _, event, _| {
            log.borrow_mut().push(event.clone())
        })
        .detach();
        editor.focus_handle(cx).focus(window, cx);
        made = Some((diff.clone(), editor));
        Root::new(diff, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    wait(cx);
    let (diff, editor) = made.unwrap();
    (diff, editor, told, cx)
}

fn wait(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
}

type Lines = (std::ops::Range<usize>, std::ops::Range<usize>);

fn changes(diff: &Entity<DiffEditor>, cx: &mut VisualTestContext) -> Vec<Lines> {
    diff.read_with(cx, |diff, _| {
        let changes = diff.changes();
        changes
            .map(|(_, change)| (change.original.clone(), change.modified.clone()))
            .collect()
    })
}

fn restore(
    diff: &Entity<DiffEditor>,
    cx: &mut VisualTestContext,
    index: usize,
) -> Result<Version, EditError> {
    let id = diff.read_with(cx, |diff, _| diff.changes().nth(index).unwrap().0);
    let done = diff.update_in(cx, |diff, window, cx| diff.restore_change(id, window, cx));
    wait(cx);
    done
}

fn text(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    seen(editor, cx).0
}

#[gpui::test]
fn the_middle_one_of_three_changes_is_put_back(cx: &mut TestAppContext) {
    let original = "하나 😀\r\n둘\r\n셋\r\n넷\r\n다섯\r\n";
    let now = "하나 😀!\n둘\n삼\n새 줄\n넷\n";
    let (diff, editor, told, cx) = beside(original, now, false, cx);
    assert_eq!(
        changes(&diff, cx),
        [(0..1, 0..1), (2..3, 2..4), (4..5, 5..5)]
    );
    assert_eq!(*told.borrow(), [DiffEvent::Compared]);
    restore(&diff, cx, 1).unwrap();
    let after = "하나 😀!\n둘\n셋\n넷\n";
    assert_eq!(text(&editor, cx), after);
    assert_eq!(changes(&diff, cx), [(0..1, 0..1), (4..5, 4..4)]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), now);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(text(&editor, cx), after);
    wait(cx);
    // All of them, from the last: the texts are the same then.
    restore(&diff, cx, 1).unwrap();
    restore(&diff, cx, 0).unwrap();
    assert_eq!(text(&editor, cx), original.replace("\r\n", "\n"));
    assert_eq!(changes(&diff, cx), []);
}

#[gpui::test]
fn every_change_leads_back_to_the_original(cx: &mut TestAppContext) {
    let texts = [
        "",
        "a",
        "a\n",
        "\n",
        "a\nb",
        "a\nb\n",
        "b\na\nb\n",
        "a\na\na\n",
        "한\n😀\n",
    ];
    let (diff, editor, _, cx) = beside("", "", false, cx);
    for original in texts {
        diff.update_in(cx, |diff, window, cx| {
            diff.set_original(original, window, cx)
        });
        for modified in texts {
            with(&editor, cx, |editor, window, cx| {
                let Snapshot {
                    key, version, text, ..
                } = editor.snapshot(cx).unwrap();
                let all = change(0..text.encode_utf16().count(), modified);
                editor.edit(&key, version, &[all], window, cx).unwrap();
            });
            wait(cx);
            let count = changes(&diff, cx).len();
            assert_eq!(count == 0, original == modified);
            for left in (0..count).rev() {
                restore(&diff, cx, left).unwrap();
                assert_eq!(changes(&diff, cx).len(), left, "{original:?} {modified:?}");
            }
            assert_eq!(text(&editor, cx), original);
        }
    }
}

/// How high the rows of both sides stand.
fn heights(
    diff: &Entity<DiffEditor>,
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
    rows: [usize; 2],
) -> [Option<f32>; 2] {
    cx.run_until_parked();
    let original = diff.read_with(cx, |diff, _| diff.original.clone());
    let modified = editor.read_with(cx, |editor, _| editor.state.clone());
    let top = |state: Entity<gpui_component::input::EditorState>, row, cx: &VisualTestContext| {
        state.read_with(cx, |state, _| {
            state.row_bounds(row).map(|bounds| f32::from(bounds.top()))
        })
    };
    [top(original, rows[0], cx), top(modified, rows[1], cx)]
}

#[gpui::test]
fn the_same_lines_stand_level_and_scroll_together(cx: &mut TestAppContext) {
    let line = |range: std::ops::Range<usize>| -> String {
        range.map(|line| format!("line {line};\n")).collect()
    };
    let original = format!(
        "gone\ngone\n{}old\nold\nold\n{}",
        line(0..100),
        line(100..200)
    );
    let modified = format!("{}new\n{}end\n", line(0..100), line(100..200));
    let (diff, editor, _, cx) = beside(&original, &modified, false, cx);
    let level = |cx: &mut VisualTestContext, rows| {
        let [old, new] = heights(&diff, &editor, cx, rows);
        assert!(old.is_some(), "{rows:?}");
        assert_eq!(old, new, "{rows:?}");
    };
    level(cx, [2, 0]);
    let scroll = |cx: &mut VisualTestContext, side: usize, to: f64| {
        let states = diff.read_with(cx, |diff, cx| diff.states(cx));
        states[side].update(cx, |state, cx| state.set_scroll_y_f64(to, cx));
        cx.run_until_parked();
        cx.run_until_parked();
        states
            .each_ref()
            .map(|state| state.read_with(cx, |state, _| state.scroll_y_f64()))
    };
    let row = {
        let [_, first] = heights(&diff, &editor, cx, [2, 0]);
        let [_, second] = heights(&diff, &editor, cx, [3, 1]);
        f64::from(second.unwrap() - first.unwrap())
    };
    for side in [0, 1] {
        let now = scroll(cx, side, -100. * row);
        assert_eq!(now, [-100. * row; 2]);
        level(cx, [106, 102]);
        // Beyond the end both stop at the same place.
        let now = scroll(cx, side, -10_000. * row);
        assert_eq!(now[0], now[1]);
        assert!(now[0] > -300. * row);
        level(cx, [203, 199]);
        assert_eq!(scroll(cx, side, 0.), [0.; 2]);
    }
    // F7 takes both along. The caret is at the first change already.
    cx.simulate_keystrokes("f7");
    wait(cx);
    level(cx, [102, 100]);
    // An edit moves the lines, and they are level again.
    with(&editor, cx, |editor, _, cx| editor.select(0..0, cx)).unwrap();
    cx.simulate_input("x\nx\nx\nx\n");
    wait(cx);
    level(cx, [2, 4]);
}

/// The wheel over either side takes the other along, there and back.
#[gpui::test]
fn the_wheel_moves_both_sides(cx: &mut TestAppContext) {
    let original: String = (0..400).map(|line| format!("줄 {line}\n")).collect();
    let now = original.replace("줄 9\n", "새 줄\n줄 9\n");
    let (diff, _, _, cx) = beside(&original, &now, false, cx);
    let heights = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        diff.read_with(cx, |diff, cx| {
            (diff.states(cx).each_ref()).map(|state| state.read(cx).scroll_y_f64())
        })
    };
    let size = cx.update(|window, _| window.viewport_size());
    let mut before = heights(cx);
    assert_eq!(before, [0., 0.]);
    for (side, by) in [
        (0.25, -300.),
        (0.75, -500.),
        (0.25, -200.),
        (0.75, 400.),
        (0.25, 100.),
    ] {
        cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(size.width * side, size.height * 0.5),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(by))),
            ..Default::default()
        });
        let after = heights(cx);
        assert_eq!(after[0], after[1], "{side} {by}");
        assert_eq!(after[0], before[0] + f64::from(by), "{side} {by}");
        before = after;
    }
}

#[gpui::test]
fn the_keys_find_and_restore_without_a_mouse(cx: &mut TestAppContext) {
    let original = "a\ngone\nb\nc\nd\n";
    let modified = "a\nb\nC\nd\nnew\n";
    let (diff, editor, _, cx) = beside(original, modified, false, cx);
    let at = |cx: &mut VisualTestContext| {
        diff.read_with(cx, |diff, cx| {
            let id = diff.change_at_caret(cx)?;
            diff.changes().position(|(other, _)| other == id)
        })
    };
    assert_eq!(at(cx), None);
    let mut went = Vec::new();
    for _ in 0..4 {
        cx.simulate_keystrokes("f7");
        went.push((at(cx).unwrap(), seen(&editor, cx).2.start));
    }
    assert_eq!(went, [(0, 2), (1, 4), (2, 8), (0, 2)]);
    cx.simulate_keystrokes("shift-f7");
    assert_eq!(at(cx), Some(2));
    cx.simulate_keystrokes("shift-f7 shift-f7 ctrl-alt-z");
    assert_eq!(text(&editor, cx), "a\ngone\nb\nC\nd\nnew\n");
    wait(cx);
    // With the caret in a change that was not gone to.
    with(&editor, cx, |editor, _, cx| editor.select(9..9, cx)).unwrap();
    cx.simulate_keystrokes("ctrl-alt-z");
    assert_eq!(text(&editor, cx), "a\ngone\nb\nc\nd\nnew\n");
    // Nothing happens beside the changes.
    wait(cx);
    with(&editor, cx, |editor, _, cx| editor.select(0..0, cx)).unwrap();
    cx.simulate_keystrokes("ctrl-alt-z");
    assert_eq!(text(&editor, cx), "a\ngone\nb\nc\nd\nnew\n");
}

#[gpui::test]
fn an_old_comparison_changes_nothing(cx: &mut TestAppContext) {
    let (diff, editor, told, cx) = beside("a\nb\n", "a\nB\n", false, cx);
    let id = diff.read_with(cx, |diff, _| diff.changes().next().unwrap().0);
    let try_it = |cx: &mut VisualTestContext| {
        diff.update_in(cx, |diff, window, cx| diff.restore_change(id, window, cx))
    };
    // Typed since, and not compared yet.
    cx.simulate_input("x");
    assert_eq!(try_it(cx), Err(EditError::Stale));
    assert!(!diff.read_with(cx, |diff, cx| diff.is_current(cx)));
    cx.simulate_keystrokes("f7 ctrl-alt-z");
    wait(cx);
    // Compared again, and the number is of the comparison before.
    assert_eq!(try_it(cx), Err(EditError::Stale));
    assert_eq!(text(&editor, cx), "xa\nB\n");
    // The original is another one.
    let id = diff.read_with(cx, |diff, _| diff.changes().next().unwrap().0);
    let done = diff.update_in(cx, |diff, window, cx| {
        diff.set_original("xa\nc\n", window, cx);
        diff.restore_change(id, window, cx)
    });
    assert_eq!(done, Err(EditError::Stale));
    wait(cx);
    assert_eq!(changes(&diff, cx), [(1..2, 1..2)]);
    // While a letter is composed.
    compose(&editor, cx, "ㅎ");
    assert_eq!(restore(&diff, cx, 0), Err(EditError::Composing));
    with(&editor, cx, |editor, window, cx| {
        editor.cancel_composition(window, cx)
    });
    wait(cx);
    // The document is opened again under it.
    with(&editor, cx, |editor, window, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        editor.mark_saved(&snapshot, cx).unwrap();
        let mut key = key();
        key.generation = 2;
        let document = Document {
            key,
            text: "xa\nd\ne\n".into(),
            language: Language::TypeScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap()
    });
    wait(cx);
    assert_eq!(changes(&diff, cx), [(1..2, 1..3)]);
    restore(&diff, cx, 0).unwrap();
    assert_eq!(text(&editor, cx), "xa\nc\n");
    assert!(
        told.borrow()
            .iter()
            .all(|event| *event == DiffEvent::Compared)
    );
}

#[gpui::test]
fn what_is_only_to_be_read_stays(cx: &mut TestAppContext) {
    let (diff, editor, told, cx) = beside("a\n", "b\n", true, cx);
    cx.simulate_keystrokes("f7 ctrl-alt-z");
    let failed = DiffEvent::RestoreFailed(EditError::ReadOnly);
    assert_eq!(told.borrow().last(), Some(&failed));
    assert_eq!(text(&editor, cx), "b\n");
    // The original takes no letter, whatever is tried.
    let original = diff.read_with(cx, |diff, _| diff.original.clone());
    cx.update(|window, cx| original.focus_handle(cx).focus(window, cx));
    cx.simulate_input("x");
    cx.simulate_keystrokes("backspace delete enter tab ctrl-x ctrl-z ctrl-/ alt-down ctrl-shift-k");
    original.update_in(cx, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
    });
    assert_eq!(
        original.read_with(cx, |state, _| state.text().to_string()),
        "a\n"
    );
}

#[gpui::test]
fn the_editor_is_as_before_when_the_view_goes(cx: &mut TestAppContext) {
    let (diff, editor, _, cx) = beside("a\ngone\nb\n", "a\nb\n", false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let rows = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| {
            let [first, second] = [0, 1].map(|row| state.row_bounds(row).unwrap());
            ((second.top() - first.bottom()) / first.size.height).round() as usize
        })
    };
    assert_eq!(rows(cx), 1);
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), 0);
    // The keys are the same in one pane, and what is gone is shown.
    cx.simulate_keystrokes("f7");
    let removed = diff.read_with(cx, |diff, cx| diff.removed(cx));
    assert_eq!(removed.as_deref(), Some("gone\n"));
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::SideBySide, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), 1);
    drop(diff);
    cx.update(|window, cx| {
        let editor = editor.clone();
        window.replace_root(cx, |window, cx| Root::new(editor, window, cx));
    });
    cx.run_until_parked();
    cx.run_until_parked();
    assert_eq!(rows(cx), 0);
    cx.simulate_input("x");
    assert_eq!(text(&editor, cx).len(), 5);
}

#[gpui::test]
fn both_sides_look_alike_and_the_keys_do_the_rest(cx: &mut TestAppContext) {
    let gone = "gone\n".repeat(60);
    let (diff, editor, _, cx) = beside(&format!("a\n{gone}\tb\n"), "a\n\tb\n", false, cx);
    let font = EditorFont {
        size: Some(24.),
        ..Default::default()
    };
    with(&editor, cx, |editor, _, cx| {
        editor.set_font(font, cx);
        editor.set_tab_size(4, cx);
    });
    let [old, new] = heights(&diff, &editor, cx, [0, 0]);
    assert_eq!(old, new);
    let states = diff.read_with(cx, |diff, cx| diff.states(cx));
    let look = |cx: &mut VisualTestContext, side: usize| {
        states[side].read_with(cx, |state, _| {
            (state.line_height(), state.indent_tab_size().tab_size)
        })
    };
    assert_eq!(look(cx, 0), look(cx, 1));
    assert_eq!(look(cx, 0).1, 4);
    cx.simulate_keystrokes("ctrl-alt-v f7");
    assert_eq!(
        diff.read_with(cx, |diff, _| diff.layout()),
        DiffLayout::Inline
    );
    cx.run_until_parked();
    let offset = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        diff.read_with(cx, |diff, _| f32::from(diff.removed_scroll.offset().y))
    };
    cx.simulate_keystrokes("alt-pagedown");
    let page = offset(cx);
    assert!(page < 0.);
    cx.simulate_keystrokes("alt-pagedown");
    assert!(offset(cx) < page);
    cx.simulate_keystrokes("alt-pageup alt-pageup alt-pageup");
    assert_eq!(offset(cx), 0.);
    cx.simulate_keystrokes("ctrl-alt-v");
    assert_eq!(
        diff.read_with(cx, |diff, _| diff.layout()),
        DiffLayout::SideBySide
    );
}

#[gpui::test]
fn a_change_of_another_comparison_is_none_of_this_one(cx: &mut TestAppContext) {
    let (one, _, _, cx) = beside("a\nb\nc\n", "x\nb\ny\n", false, cx);
    let ids: Vec<_> = one.read_with(cx, |diff, _| diff.changes().map(|(id, _)| id).collect());
    let (other, editor) = cx.update(|window, cx| {
        let document = Document {
            key: key(),
            text: "q\nb\nc\n".into(),
            language: Language::TypeScript,
            read_only: false,
        };
        let editor = cx.new(|cx| CodeEditor::new(document, window, cx));
        let diff = cx.new(|cx| DiffEditor::new("a\nb\nc\n", editor.clone(), window, cx));
        (diff, editor)
    });
    wait(cx);
    assert_eq!(changes(&other, cx).len(), 1);
    for id in ids {
        let done = other.update_in(cx, |diff, window, cx| diff.restore_change(id, window, cx));
        assert_eq!(done, Err(EditError::Stale));
    }
    assert_eq!(text(&editor, cx), "q\nb\nc\n");
}

#[gpui::test]
fn what_was_removed_is_not_looked_for_in_another_original(cx: &mut TestAppContext) {
    let (diff, _, _, cx) = beside("a\n지워진 줄\n지워진 줄\nb\n", "a\nb\n", false, cx);
    diff.update(cx, |diff, cx| {
        diff.set_layout(DiffLayout::Inline, cx);
        diff.go_to_change(true, cx);
    });
    let removed = diff.read_with(cx, |diff, cx| diff.removed(cx));
    assert_eq!(removed.as_deref(), Some("지워진 줄\n지워진 줄\n"));
    diff.update_in(cx, |diff, window, cx| {
        diff.set_original("가나\n", window, cx);
        assert_eq!(diff.removed(cx), None);
    });
    wait(cx);
}

#[gpui::test]
fn nothing_of_an_old_comparison_is_left_in_another_text(cx: &mut TestAppContext) {
    let (diff, editor, _, cx) = beside("one 1\ntwo\n", "one 2\nnew\ntwo\n", false, cx);
    let old = diff.read_with(cx, |diff, _| diff.marks());
    let ranges = |cx: &mut VisualTestContext| cx.update(|_, cx| old.ranges(cx));
    assert!(ranges(cx).iter().all(|ranges| !ranges.is_empty()));
    with(&editor, cx, |editor, window, cx| {
        let mut key = key();
        key.generation = 2;
        let snapshot = editor.snapshot(cx).unwrap();
        editor.mark_saved(&snapshot, cx).unwrap();
        let document = Document {
            key,
            text: "one 3\ntwo\n".into(),
            language: Language::TypeScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap()
    });
    diff.update_in(cx, |diff, window, cx| {
        diff.set_original("one 3\ntwo\n", window, cx)
    });
    wait(cx);
    assert_eq!(changes(&diff, cx), []);
    assert_eq!(ranges(cx), <[Vec<std::ops::Range<usize>>; 3]>::default());
    let now = diff.read_with(cx, |diff, _| diff.marks());
    assert_eq!(
        cx.update(|_, cx| now.ranges(cx)),
        <[Vec<std::ops::Range<usize>>; 3]>::default()
    );
}

#[gpui::test]
fn lines_that_are_new_or_gone_have_a_background(cx: &mut TestAppContext) {
    let (diff, _, _, cx) = beside("a\ngone\nb\n", "a\nb\nnew\n", false, cx);
    let shown = |cx: &mut VisualTestContext| {
        diff.read_with(cx, |diff, cx| {
            diff.backgrounds
                .each_ref()
                .map(|lines| lines.as_ref().is_some_and(|lines| lines.has_provider(cx)))
        })
    };
    assert_eq!(shown(cx), [true, true]);
}

fn reopen(editor: &Entity<CodeEditor>, text: &str, cx: &mut VisualTestContext) {
    editor.update_in(cx, |editor, window, cx| {
        let mut key = key();
        key.generation = 2;
        let document = Document {
            key,
            text: text.into(),
            language: Language::TypeScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap()
    });
}

#[gpui::test]
fn nothing_of_an_old_comparison_is_seen_during_the_next(cx: &mut TestAppContext) {
    let (diff, editor, _, cx) = beside("gone\na 1\n", "a 2\nnew\n", false, cx);
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    cx.run_until_parked();
    let shown = |cx: &mut VisualTestContext| {
        diff.read_with(cx, |diff, cx| {
            let lines = diff.backgrounds.each_ref();
            let lines =
                lines.map(|lines| lines.as_ref().is_some_and(|lines| lines.has_provider(cx)));
            let ranges = diff.marks().ranges(cx).map(|ranges| ranges.len());
            (lines, ranges, diff.removed(cx).is_some())
        })
    };
    let nothing = ([false, false], [0, 0, 0], false);
    assert!(shown(cx).2);
    // The comparison waits for its thread, so this is before it.
    diff.update_in(cx, |diff, window, cx| diff.set_original("a\n", window, cx));
    assert_eq!(shown(cx), nothing);
    wait(cx);
    diff.update_in(cx, |diff, window, cx| {
        diff.set_original("gone\na 1\n", window, cx)
    });
    wait(cx);
    assert!(shown(cx).2);
    reopen(&editor, "gone\na 1\n", cx);
    assert_eq!(shown(cx), nothing);
    wait(cx);
    assert_eq!(changes(&diff, cx), []);
}

#[gpui::test]
fn the_editor_is_as_before_when_the_window_goes_first(cx: &mut TestAppContext) {
    let text = "function f() {\n  a\n}\n";
    let (diff, editor, _, cx) = beside("gone\n", text, false, cx);
    let lines = diff.read_with(cx, |diff, _| diff.backgrounds[1].clone().unwrap());
    let marks = diff.read_with(cx, |diff, _| diff.marks());
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    drop(diff);
    let mut app = cx.cx.clone();
    app.update(|_| {});
    app.run_until_parked();
    app.update(|cx| {
        assert!(!lines.has_provider(cx));
        assert!(marks.ranges(cx)[1..].iter().all(Vec::is_empty));
    });
    let shown = editor.clone();
    let (_, cx) = app.add_window_view(|window, cx| Root::new(shown, window, cx));
    cx.run_until_parked();
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    assert!(state.update(cx, |state, cx| state.set_folded(0, true, cx)));
}

#[gpui::test]
fn the_change_that_was_gone_to_ends_with_its_comparison(cx: &mut TestAppContext) {
    let (diff, _, _, cx) = beside("a\nb\n", "a\nc\n", false, cx);
    diff.update_in(cx, |diff, window, cx| {
        diff.go_to_change(true, cx);
        assert!(diff.change_at_caret(cx).is_some());
        diff.set_original("a\nd\n", window, cx);
        assert_eq!(diff.change_at_caret(cx), None);
    });
}

#[gpui::test]
fn a_comparison_that_is_never_drawn_leaves_the_folds(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("function f() {\n  a\n}\n", false, cx);
    cx.update(|window, cx| {
        let editor = editor.clone();
        drop(cx.new(|cx| DiffEditor::new("b", editor, window, cx)));
    });
    cx.run_until_parked();
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    assert!(state.update(cx, |state, cx| state.set_folded(0, true, cx)));
}

#[gpui::test]
fn a_view_that_goes_leaves_the_one_that_came_after_it(cx: &mut TestAppContext) {
    // A host that shows another comparison makes the new view before the old one is gone.
    let (old, editor, _, cx) = beside("a\ngone\nb\n", "a\nb\n", false, cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let rows = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| {
            let [first, second] = [0, 1].map(|row| state.row_bounds(row).unwrap());
            ((second.top() - first.bottom()) / first.size.height).round() as usize
        })
    };
    let new = cx.update(|window, cx| {
        let new = cx.new(|cx| DiffEditor::new("a\ngone\nb\n", editor.clone(), window, cx));
        let shown = new.clone();
        window.replace_root(cx, |window, cx| Root::new(shown, window, cx));
        new
    });
    wait(cx);
    drop(old);
    // An entity goes with the next update.
    cx.update(|_, _| ());
    wait(cx);
    assert!(editor.read_with(cx, |editor, _| editor.is_compared));
    assert_eq!(rows(cx), 1);
    // The last one leaves the editor as it was.
    drop(new);
    cx.update(|window, cx| {
        let editor = editor.clone();
        window.replace_root(cx, |window, cx| Root::new(editor, window, cx));
    });
    wait(cx);
    assert!(!editor.read_with(cx, |editor, _| editor.is_compared));
    assert_eq!(rows(cx), 0);
}

#[gpui::test]
fn a_view_that_another_one_followed_marks_nothing_in_the_editor(cx: &mut TestAppContext) {
    let (old, editor, _, cx) = beside("a\ngone\nb\n", "a\nb\n", false, cx);
    let marked = |diff: &Entity<DiffEditor>, cx: &mut VisualTestContext| {
        let marks = diff.read_with(cx, |diff, _| diff.marks());
        cx.update(|_, cx| marks.ranges(cx).iter().map(Vec::len).sum::<usize>())
    };
    assert!(marked(&old, cx) > 0);
    // The next one compares with the same text: nothing differs.
    let new = cx.update(|window, cx| {
        let new = cx.new(|cx| DiffEditor::new("a\nb\n", editor.clone(), window, cx));
        let shown = new.clone();
        window.replace_root(cx, |window, cx| Root::new(shown, window, cx));
        new
    });
    wait(cx);
    assert_eq!(marked(&old, cx), 0);
    // The old one is still there when the text changes, and says nothing about it.
    cx.simulate_input("x");
    wait(cx);
    assert_eq!(marked(&old, cx), 0);
    assert!(marked(&new, cx) > 0);
    let change = old.read_with(cx, |diff, _| diff.changes().next().map(|(id, _)| id));
    assert_eq!(change, None);
    // The one that has the editor goes first, and the editor is as it was.
    drop(new);
    cx.update(|window, cx| {
        let editor = editor.clone();
        window.replace_root(cx, |window, cx| Root::new(editor, window, cx));
    });
    wait(cx);
    assert!(!editor.read_with(cx, |editor, _| editor.is_compared));
    drop(old);
}

#[gpui::test]
fn a_view_that_another_one_followed_restores_nothing(cx: &mut TestAppContext) {
    let (old, editor, _, cx) = beside("a\ngone\nb\n", "a\nb\n", false, cx);
    let id = old.read_with(cx, |diff, _| diff.changes().next().unwrap().0);
    // At once, before the old one has heard of the next.
    let done = cx.update(|window, cx| {
        let _new = cx.new(|cx| DiffEditor::new("a\nb\n", editor.clone(), window, cx));
        old.update(cx, |diff, cx| {
            diff.go_to_change(true, cx);
            (diff.restore_change(id, window, cx), diff.is_current(cx))
        })
    });
    assert_eq!(done, (Err(EditError::Stale), false));
    assert_eq!(
        with(&editor, cx, |editor, _, cx| editor.selection(cx)),
        0..0
    );
    assert_eq!(text(&editor, cx), "a\nb\n");
}
