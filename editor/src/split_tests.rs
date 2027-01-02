//! One text in two panes: one history, and each pane keeps its own selections and place.

use crate::{testing::*, *};
use gpui::{
    AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use gpui_component::{Root, input::EditorState};
use std::{cell::RefCell, ops::Range, rc::Rc};

fn panes<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<SplitEditor>,
    Entity<CodeEditor>,
    Heard,
    &'a mut VisualTestContext,
) {
    panes_as(Language::TypeScript, text, cx)
}

pub(crate) fn panes_as<'a>(
    language: Language,
    text: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<SplitEditor>,
    Entity<CodeEditor>,
    Heard,
    &'a mut VisualTestContext,
) {
    cx.update(crate::init);
    let heard: Heard = Rc::new(RefCell::default());
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let document = Document {
            key: key(),
            text: text.into(),
            language,
            read_only: false,
        };
        let editor = cx.new(|cx| CodeEditor::new(document, window, cx));
        let log = heard.clone();
        cx.subscribe(&editor, move |_, _, event, _| {
            // Those have a test of their own.
            if !matches!(event, EditorEvent::CaretMoved(_)) {
                log.borrow_mut().push(event.clone())
            }
        })
        .detach();
        editor.focus_handle(cx).focus(window, cx);
        let split = cx.new(|cx| {
            let mut split = SplitEditor::new(editor.clone(), window, cx);
            split.split(SplitDirection::LeftRight, window, cx);
            split
        });
        made = Some((split.clone(), editor));
        Root::new(split, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (split, editor) = made.unwrap();
    (split, editor, heard, cx)
}

type Places = Vec<(Range<usize>, bool)>;

pub(crate) fn copy(split: &Entity<SplitEditor>, cx: &mut VisualTestContext) -> Entity<EditorState> {
    split.read_with(cx, |split, cx| split.copy(cx).unwrap())
}

fn state(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Entity<EditorState> {
    editor.read_with(cx, |editor, _| editor.state.clone())
}

fn places(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> (String, Places) {
    state.read_with(cx, |state, _| {
        (state.text().to_string(), state.selections())
    })
}

pub(crate) fn go(split: &Entity<SplitEditor>, pane: Pane, cx: &mut VisualTestContext) {
    split.update_in(cx, |split, window, cx| split.activate(pane, window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn editing_in_one_pane_preserves_the_other_panes_selection_and_uses_one_history(
    cx: &mut TestAppContext,
) {
    let (split, editor, heard, cx) = panes("abc\n한😀글\nxyz", cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    let select = |state: &Entity<EditorState>, places: Places, cx: &mut VisualTestContext| {
        state.update(cx, |state, cx| state.set_selections(places, cx));
        cx.run_until_parked();
    };
    select(&own, vec![(3..3, false)], cx);
    select(&other, vec![(7..11, true), (15..18, false)], cx);
    cx.simulate_input("1");
    cx.simulate_input("2");
    let moved = vec![(9..13, true), (17..20, false)];
    assert_eq!(
        places(&other, cx),
        ("abc12\n한😀글\nxyz".into(), moved.clone())
    );
    go(&split, Pane::Second, cx);
    assert_eq!(places(&own, cx).1, moved);
    assert_eq!(places(&other, cx).1, [(5..5, false)]);
    assert_eq!(seen(&editor, cx).1, 2);
    cx.simulate_input("Q");
    let changed = "abc12\n한Q글\nQ";
    assert_eq!(places(&own, cx).0, changed);
    assert_eq!(places(&other, cx), (changed.into(), vec![(5..5, false)]));
    go(&split, Pane::First, cx);
    let texts = [
        ("ctrl-z", "abc12\n한😀글\nxyz", true),
        ("ctrl-z", "abc\n한😀글\nxyz", false),
        ("ctrl-y", "abc12\n한😀글\nxyz", true),
        ("ctrl-y", changed, true),
    ];
    for (keys, text, is_modified) in texts {
        cx.simulate_keystrokes(keys);
        assert_eq!(places(&own, cx).0, text);
        assert_eq!(places(&other, cx).0, text);
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.is_modified()),
            is_modified
        );
    }
    let heard = heard.borrow();
    let edits = heard
        .iter()
        .filter(|event| matches!(event, EditorEvent::Edited(_)));
    assert_eq!(edits.count(), 7);
    let jumps = |event: &EditorEvent| matches!(event, EditorEvent::Jumped(_));
    assert!(!heard.iter().any(jumps));
}

/// The middle of the letter at this byte, in the window.
fn spot(state: &Entity<EditorState>, byte: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    state.read_with(cx, |state, _| {
        let bounds = state.range_to_bounds(&(byte..byte + 1)).unwrap();
        bounds.origin + point(px(1.), bounds.size.height / 2.)
    })
}

fn scroll(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> f64 {
    state.read_with(cx, |state, _| state.scroll_y_f64())
}

#[gpui::test]
fn a_click_into_the_other_pane_is_where_the_next_letter_goes(cx: &mut TestAppContext) {
    let text: String = (0..10_000)
        .map(|line| format!("word{line:05} end\n"))
        .collect();
    let line = |line: usize| line * 14;
    let (split, editor, _, cx) = panes(&text, cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    own.update(cx, |state, cx| {
        state.set_selected_range(line(10)..line(10), cx)
    });
    other.update(cx, |state, cx| {
        let height = f64::from(f32::from(state.line_height().unwrap()));
        state.set_scroll_y_f64(-9000. * height, cx)
    });
    cx.run_until_parked();
    let (near, far) = (scroll(&own, cx), scroll(&other, cx));
    assert!(far < near - 1000.);

    let at = spot(&other, line(9005) + 4, cx);
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_input("x");
    let at_far = line(9005) + 4;
    let mut changed = text.clone();
    changed.insert(at_far, 'x');
    assert!(places(&own, cx).0 == changed);
    assert!(places(&other, cx).0 == changed);
    assert_eq!(
        split.read_with(cx, |split, _| split.active_pane()),
        Pane::Second
    );
    // Each pane still shows what it did, though the two have changed places.
    assert_eq!((scroll(&own, cx), scroll(&other, cx)), (far, near));

    go(&split, Pane::First, cx);
    assert_eq!((scroll(&own, cx), scroll(&other, cx)), (near, far));
    cx.simulate_keystrokes("ctrl-z");
    assert!(places(&own, cx).0 == text);
    assert_eq!(scroll(&other, cx), far);

    // A word by a double click.
    let at = spot(&other, line(9006) + 2, cx);
    for count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: count,
        });
    }
    let word = line(9006)..line(9006) + 9;
    assert_eq!(places(&own, cx).1, [(word, false)]);
    go(&split, Pane::First, cx);

    // Letters by dragging, with the button let go over the first pane.
    let (from, to) = (
        spot(&other, line(9004) + 6, cx),
        spot(&other, line(9004) + 2, cx),
    );
    let left = MouseButton::Left;
    cx.simulate_mouse_down(from, left, Modifiers::none());
    cx.simulate_mouse_move(to, left, Modifiers::none());
    cx.simulate_mouse_up(point(px(5.), to.y), left, Modifiers::none());
    assert_eq!(places(&own, cx).1, [(line(9004) + 2..line(9004) + 6, true)]);
    cx.simulate_input("-");
    assert!(places(&other, cx).0.contains("wo-5004") || places(&other, cx).0.contains("wo-"));
}

fn put(state: &Entity<EditorState>, at: usize, cx: &mut VisualTestContext) {
    state.update(cx, |state, cx| state.set_selected_range(at..at, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_click_into_the_other_pane_ends_a_letter_where_it_was(cx: &mut TestAppContext) {
    // The letter is the same as the ones around it, so the texts alone do not tell where it went.
    let (split, editor, _, cx) = panes("한한 end", cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    put(&own, 3, cx);
    compose(&editor, cx, "ㅎ");
    compose(&editor, cx, "한");
    assert_eq!(places(&other, cx).0, "한한 end");
    let at = spot(&other, 8, cx);
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_input("x");
    assert_eq!(places(&own, cx).0, "한한한 exnd");
    assert_eq!(
        places(&other, cx),
        ("한한한 exnd".into(), vec![(6..6, false)])
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(places(&own, cx).0, "한한한 end");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(places(&own, cx).0, "한한 end");
    assert_eq!(places(&other, cx).0, "한한 end");
}

#[gpui::test]
fn a_cancelled_letter_is_nothing_to_the_other_pane(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("ab cd", cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    put(&own, 1, cx);
    put(&other, 4, cx);
    compose(&editor, cx, "ㅎ");
    cx.simulate_keystrokes("escape");
    assert_eq!(places(&other, cx), ("ab cd".into(), vec![(4..4, false)]));
    // Over a selection it stays deleted.
    own.update(cx, |state, cx| state.set_selected_range(0..2, cx));
    cx.run_until_parked();
    compose(&editor, cx, "ㅎ");
    cx.simulate_keystrokes("escape");
    assert_eq!(places(&own, cx).0, " cd");
    assert_eq!(places(&other, cx), (" cd".into(), vec![(2..2, false)]));
    cx.simulate_input("z");
    assert_eq!(places(&other, cx), ("z cd".into(), vec![(3..3, false)]));
}

#[gpui::test]
fn a_letter_composed_while_the_view_is_split_is_kept(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("ab", cx);
    split.update(cx, |split, cx| split.unsplit(cx));
    cx.run_until_parked();
    let own = state(&editor, cx);
    put(&own, 0, cx);
    compose(&editor, cx, "한");
    split.update_in(cx, |split, window, cx| {
        assert!(split.split(SplitDirection::TopBottom, window, cx));
        assert!(split.is_split(cx));
    });
    cx.run_until_parked();
    let other = copy(&split, cx);
    assert_eq!(places(&other, cx).0, "한ab");
    put(&other, 5, cx);
    cx.simulate_input("1");
    assert_eq!(places(&other, cx), ("한1ab".into(), vec![(6..6, false)]));
}

#[gpui::test]
fn a_key_before_the_button_is_up_is_not_lost(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("ab cde\n  f", cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    let left = MouseButton::Left;
    let at = spot(&other, 4, cx);
    cx.simulate_mouse_down(at, left, Modifiers::none());
    cx.simulate_keystrokes("x");
    assert_eq!(places(&own, cx).0, "ab cxde\n  f");
    cx.simulate_mouse_up(at, left, Modifiers::none());
    cx.simulate_input("y");
    assert_eq!(places(&own, cx).0, "ab cxyde\n  f");
    assert_eq!(
        split.read_with(cx, |split, _| split.active_pane()),
        Pane::Second
    );
    let at = spot(&other, 1, cx);
    cx.simulate_mouse_down(at, left, Modifiers::none());
    cx.simulate_keystrokes("backspace");
    cx.simulate_mouse_up(at, left, Modifiers::none());
    assert_eq!(places(&own, cx).0, "b cxyde\n  f");
    // These are commands, though they have a letter too.
    let at = spot(&other, 10, cx);
    cx.simulate_mouse_down(at, left, Modifiers::none());
    cx.simulate_keystrokes("enter");
    cx.simulate_mouse_up(at, left, Modifiers::none());
    assert_eq!(places(&own, cx).0, "b cxyde\n  f\n  ");
}

#[gpui::test]
fn what_is_seen_stays_when_lines_come_before_it(cx: &mut TestAppContext) {
    let text = "line\n".repeat(1000);
    let (split, editor, _, cx) = panes(&text, cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    let height = other.read_with(cx, |state, _| {
        f64::from(f32::from(state.line_height().unwrap()))
    });
    other.update(cx, |state, cx| state.set_scroll_y_f64(-500.5 * height, cx));
    put(&own, 0, cx);
    let before = scroll(&other, cx);
    let top = |cx: &mut VisualTestContext| {
        other.read_with(cx, |state, _| state.visible_row_range().unwrap().start)
    };
    let first = top(cx);
    cx.simulate_keystrokes("enter enter enter");
    assert_eq!(top(cx), first + 3);
    assert!((scroll(&other, cx) - (before - 3. * height)).abs() < 0.5);
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
    assert_eq!(top(cx), first);
    // What is gone was before it, around it and behind it.
    own.update(cx, |state, cx| state.set_selected_range(0..text.len(), cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    assert_eq!(places(&other, cx), ("".into(), vec![(0..0, false)]));
    cx.simulate_input("new");
    assert_eq!(places(&other, cx).0, "new");
}

#[gpui::test]
fn each_pane_folds_for_itself(cx: &mut TestAppContext) {
    let text = "function a() {\n  1\n}\nfunction b() {\n  2\n}\n";
    let (split, editor, _, cx) = panes(text, cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    assert!(own.update(cx, |state, cx| state.set_folded(0, true, cx)));
    assert!(other.update(cx, |state, cx| state.set_folded(3, true, cx)));
    put(&other, text.len(), cx);
    let folds = |state: &Entity<EditorState>, cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| {
            let folds = state.display_map().folded_ranges().iter();
            folds.map(|fold| fold.start_line).collect::<Vec<_>>()
        })
    };
    go(&split, Pane::Second, cx);
    assert_eq!((folds(&own, cx), folds(&other, cx)), (vec![3], vec![0]));
    go(&split, Pane::First, cx);
    assert_eq!((folds(&own, cx), folds(&other, cx)), (vec![0], vec![3]));
}

#[gpui::test]
fn both_panes_show_another_text_that_is_loaded(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("one two", cx);
    put(&copy(&split, cx), 5, cx);
    editor.update_in(cx, |editor, window, cx| {
        let mut key = key();
        key.generation = 2;
        let document = Document {
            key,
            text: "three four".into(),
            language: Language::JavaScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap()
    });
    cx.run_until_parked();
    let other = copy(&split, cx);
    assert_eq!(
        places(&other, cx),
        ("three four".into(), vec![(5..5, false)])
    );
    cx.simulate_input("x");
    assert_eq!(
        places(&other, cx),
        ("xthree four".into(), vec![(6..6, false)])
    );
}

#[gpui::test]
fn a_comparison_and_two_panes_do_not_go_together(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("one", cx);
    let diff = cx.update(|window, cx| {
        let editor = editor.clone();
        cx.new(|cx| DiffEditor::new("two", editor, window, cx))
    });
    cx.run_until_parked();
    let again = |cx: &mut VisualTestContext| {
        split.update_in(cx, |split, window, cx| {
            assert!(!split.is_split(cx));
            split.split(SplitDirection::LeftRight, window, cx)
        })
    };
    assert!(!again(cx));
    drop(diff);
    cx.update(|_, _| {});
    cx.run_until_parked();
    assert!(again(cx));
}

#[gpui::test]
fn findings_and_sizes_are_those_of_both_panes(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("one two", cx);
    let (own, other) = (state(&editor, cx), copy(&split, cx));
    let found = |cx: &mut VisualTestContext| {
        [&own, &other].map(|state| {
            state.read_with(cx, |state, _| {
                let found = state.diagnostics().unwrap().iter();
                found
                    .map(|entry| (entry.range.start, entry.range.end))
                    .collect::<Vec<_>>()
            })
        })
    };
    let problem = Diagnostic::new(4..7, Severity::Error, "no");
    // After an edit in the same update the other pane does not have the text yet.
    with(&editor, cx, |editor, window, cx| {
        let version = editor
            .edit(&key(), Version(0), &[change(0..0, "x ")], window, cx)
            .unwrap();
        let problem = Diagnostic {
            range: 6..9,
            ..problem.clone()
        };
        editor
            .set_diagnostics(&key(), version, 1, &[problem], cx)
            .unwrap();
        editor.set_tab_size(7, cx);
    });
    assert_eq!(found(cx), [vec![(6, 9)], vec![(6, 9)]]);
    assert_eq!(
        other.read_with(cx, |state, _| state.indent_tab_size().tab_size),
        7
    );
    cx.simulate_input("y");
    assert!(found(cx).iter().all(Vec::is_empty));
}

#[gpui::test]
fn the_keys_split_turn_and_go_across(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("one", cx);
    let own = state(&editor, cx);
    let shown = |cx: &mut VisualTestContext| {
        split.read_with(cx, |split, cx| {
            (split.is_split(cx), split.direction(), split.active_pane())
        })
    };
    use {Pane::*, SplitDirection::*};
    cx.simulate_keystrokes("shift-f6");
    assert_eq!(shown(cx), (true, LeftRight, Second));
    cx.simulate_keystrokes("ctrl-k ctrl-\\");
    assert_eq!(shown(cx), (true, TopBottom, Second));
    cx.simulate_input("x");
    cx.simulate_keystrokes("ctrl-\\");
    assert_eq!(shown(cx), (false, TopBottom, First));
    cx.simulate_input("y");
    cx.simulate_keystrokes("ctrl-\\");
    cx.simulate_input("z");
    assert_eq!(places(&own, cx).0, "xyzone");
    assert_eq!(places(&copy(&split, cx), cx).0, "xyzone");
}

#[gpui::test]
fn what_is_typed_after_undo_in_another_pane_ends_redo(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("", cx);
    let own = state(&editor, cx);
    cx.simulate_input("abc");
    go(&split, Pane::Second, cx);
    cx.simulate_input("xy");
    // The caret of the other pane was where these letters came, and is behind them.
    assert_eq!(places(&own, cx).0, "abcxy");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(places(&own, cx).0, "abc");
    go(&split, Pane::First, cx);
    cx.simulate_input("1");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(places(&own, cx).0, "abc1");
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(places(&own, cx).0, "");
    assert_eq!(places(&copy(&split, cx), cx).0, "");
}

#[gpui::test]
fn a_letter_put_in_its_own_place_moves_nothing_later(cx: &mut TestAppContext) {
    for is_cancelled in [false, true] {
        let (split, editor, _, cx) = panes("한ab", cx);
        let (own, other) = (state(&editor, cx), copy(&split, cx));
        let select = |cx: &mut VisualTestContext| {
            own.update(cx, |state, cx| {
                state.set_selections(vec![(0..3, false)], cx)
            });
            cx.run_until_parked();
        };
        // What is selected goes with a letter that is cancelled.
        match is_cancelled {
            true => put(&own, 0, cx),
            false => select(cx),
        }
        compose(&editor, cx, "한");
        match is_cancelled {
            true => with(&editor, cx, |editor, window, cx| {
                editor.cancel_composition(window, cx)
            }),
            false => finish(&editor, cx, "한"),
        }
        select(cx);
        go(&split, Pane::Second, cx);
        assert_eq!(places(&other, cx).1, [(0..3, false)]);
        put(&own, 5, cx);
        cx.simulate_input("x");
        assert_eq!(places(&other, cx), ("한abx".into(), vec![(0..3, false)]));
    }
}

#[gpui::test]
fn all_carets_of_a_composed_letter_are_in_the_new_pane(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes("ab", cx);
    split.update(cx, |split, cx| split.unsplit(cx));
    cx.run_until_parked();
    let own = state(&editor, cx);
    own.update(cx, |state, cx| {
        state.set_selections(vec![(0..0, false), (2..2, false)], cx)
    });
    cx.run_until_parked();
    compose(&editor, cx, "한");
    split.update_in(cx, |split, window, cx| {
        split.split(SplitDirection::LeftRight, window, cx)
    });
    cx.run_until_parked();
    let other = copy(&split, cx);
    assert_eq!(places(&other, cx), places(&own, cx));
    go(&split, Pane::Second, cx);
    cx.simulate_input("x");
    assert_eq!(places(&own, cx).0, "한xab한x");
}
