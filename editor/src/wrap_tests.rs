//! Long lines go on in the next row, and what the user looks at stays where it is.

use crate::{split_tests::*, testing::*, *};
use gpui::{AppContext as _, Entity, Pixels, TestAppContext, VisualTestContext, px};
use gpui_component::{
    Root,
    input::{EditorState, RopeExt as _},
};

/// Every line needs several rows.
fn long() -> String {
    let line = |number| format!("{number} {}\n", "한글 word ".repeat(60));
    (0..200).map(line).collect()
}

/// The rows of a long text are found out in several frames, and nothing else asks for those here.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn wrap(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, wraps: bool) {
    with(editor, cx, |editor, window, cx| {
        editor.set_soft_wrap(wraps, window, cx)
    });
    settle(cx);
}

fn rows(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> usize {
    state.read_with(cx, |state, _| state.display_map().wrap_row_count())
}

fn own(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Entity<EditorState> {
    editor.read_with(cx, |editor, _| editor.state.clone())
}

/// How far below the upper edge a line is.
fn below(state: &Entity<EditorState>, line: usize, cx: &mut VisualTestContext) -> Pixels {
    state.read_with(cx, |state, _| {
        let place = state.row_bounds(line).expect("seen");
        place.top() - state.input_bounds().top()
    })
}

#[gpui::test]
fn long_lines_wrap_and_the_caret_stays_where_it_is_seen(cx: &mut TestAppContext) {
    let text = long();
    let (editor, heard, cx) = open(&text, false, cx);
    let state = own(&editor, cx);
    let lines = rows(&state, cx);
    let at = text[..text.find("\n100 ").unwrap() + 1]
        .encode_utf16()
        .count();
    with(&editor, cx, |editor, _, cx| {
        editor.select(at..at, cx).unwrap()
    });
    // In the middle of the view.
    state.update(cx, |state, cx| {
        let mut sight = state.scroll_offset();
        sight.y = -state.line_height().unwrap() * 92.5;
        state.set_scroll_offset(sight, cx);
    });
    cx.run_until_parked();
    let before = below(&state, 100, cx);
    assert!(before > px(50.), "{before:?}");
    heard.borrow_mut().clear();
    for _ in 0..2 {
        wrap(&editor, cx, true);
        assert!(rows(&state, cx) > 2 * lines);
        assert!((below(&state, 100, cx) - before).abs() < px(1.));
        wrap(&editor, cx, false);
        assert_eq!(rows(&state, cx), lines);
        assert!((below(&state, 100, cx) - before).abs() < px(1.));
    }
    // No edit and no other selection.
    assert!(heard.borrow().is_empty());
    assert_eq!(seen(&editor, cx), (text, 0, at..at));
}

#[gpui::test]
fn the_first_line_stays_when_the_caret_is_out_of_sight(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(&long(), false, cx);
    let state = own(&editor, cx);
    state.update(cx, |state, cx| {
        let mut sight = state.scroll_offset();
        sight.y = -state.line_height().unwrap() * 50.;
        state.set_scroll_offset(sight, cx);
    });
    cx.run_until_parked();
    let first = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| state.visible_row_range().unwrap().start)
    };
    let before = first(cx);
    assert!(before > 40);
    wrap(&editor, cx, true);
    assert_eq!(first(cx), before);
    wrap(&editor, cx, false);
    assert_eq!(first(cx), before);
}

#[gpui::test]
fn both_panes_wrap(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes_as(Language::TypeScript, &long(), cx);
    let state = own(&editor, cx);
    let other = copy(&split, cx);
    let lines = rows(&state, cx);
    wrap(&editor, cx, true);
    assert!(rows(&state, cx) > 2 * lines);
    assert_eq!(rows(&other, cx), rows(&state, cx));
    // A pane that is opened later does too.
    split.update_in(cx, |split, window, cx| {
        split.unsplit(cx);
        split.split(SplitDirection::TopBottom, window, cx);
    });
    cx.run_until_parked();
    let other = copy(&split, cx);
    assert!(rows(&other, cx) > 2 * lines);
    wrap(&editor, cx, false);
    assert_eq!([rows(&state, cx), rows(&other, cx)], [lines; 2]);
}

#[gpui::test]
fn no_line_wraps_in_a_comparison(cx: &mut TestAppContext) {
    let text = long();
    let (editor, _, cx) = open(&text, false, cx);
    let state = own(&editor, cx);
    let lines = rows(&state, cx);
    wrap(&editor, cx, true);
    let wrapped = rows(&state, cx);
    let shown = editor.clone();
    cx.update(|window, cx| {
        window.replace_root(cx, |window, cx| {
            let diff = cx.new(|cx| DiffEditor::new(&text, shown, window, cx));
            Root::new(diff, window, cx)
        });
    });
    cx.run_until_parked();
    assert_eq!(rows(&state, cx), lines);
    assert!(editor.read_with(cx, |editor, _| editor.soft_wrap()));
    // Asked for meanwhile, it waits for the end of the comparison.
    wrap(&editor, cx, false);
    wrap(&editor, cx, true);
    assert_eq!(rows(&state, cx), lines);
    let shown = editor.clone();
    cx.update(|window, cx| {
        window.replace_root(cx, |window, cx| Root::new(shown, window, cx));
    });
    settle(cx);
    assert_eq!(rows(&state, cx), wrapped);
}

#[gpui::test]
fn lines_wrap_from_the_beginning(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let document = Document {
            key: key(),
            text: long(),
            language: Language::Plain,
            read_only: true,
        };
        let editor = cx.new(|cx| {
            let mut editor = CodeEditor::new(document, window, cx);
            editor.set_soft_wrap(true, window, cx);
            editor
        });
        made = Some(editor.clone());
        Root::new(editor, window, cx)
    });
    cx.run_until_parked();
    let state = own(&made.unwrap(), cx);
    assert!(rows(&state, cx) > 400);
    assert_eq!(below(&state, 0, cx), px(0.));
}

#[gpui::test]
fn who_scrolls_meanwhile_stays_there(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(&long(), false, cx);
    let state = own(&editor, cx);
    with(&editor, cx, |editor, window, cx| {
        editor.set_soft_wrap(true, window, cx)
    });
    let inside = state.read_with(cx, |state, _| state.input_bounds().center());
    cx.simulate_event(gpui::ScrollEvent {
        position: inside,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-700.))),
        ..Default::default()
    });
    let first = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| state.visible_row_range().unwrap().start)
    };
    let before = first(cx);
    assert!(before > 3, "{before}");
    settle(cx);
    assert_eq!(first(cx), before);
}

/// Where the caret is drawn, from the left upper corner of the text, and the size of the view.
fn caret(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> [Pixels; 4] {
    state.read_with(cx, |state, _| {
        let at = state.cursor();
        let (caret, area) = (
            state.range_to_bounds(&(at..at)).expect("drawn"),
            state.input_bounds(),
        );
        let place = caret.origin - area.origin;
        [place.x, place.y, area.size.width, area.size.height]
    })
}

#[gpui::test]
fn a_caret_at_the_end_of_a_very_long_line_stays_seen(cx: &mut TestAppContext) {
    let text = format!("a\nb\n{}\nc\n", "word ".repeat(2000));
    let (editor, _, cx) = open(&text, false, cx);
    let state = own(&editor, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.select(4..4, cx).unwrap()
    });
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    for wraps in [true, false, true] {
        wrap(&editor, cx, wraps);
        let [x, y, width, height] = caret(&state, cx);
        assert!(x > px(0.) && x < width, "{wraps}: {x:?} of {width:?}");
        assert!(y >= px(0.) && y < height, "{wraps}: {y:?} of {height:?}");
    }
}

#[gpui::test]
fn a_caret_just_out_of_sight_keeps_nothing(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(&long(), false, cx);
    let state = own(&editor, cx);
    // The line below the last one that is seen as a whole.
    let line = state.read_with(cx, |state, _| {
        (state.input_bounds().size.height / state.line_height().unwrap()).ceil() as usize
    });
    state.update(cx, |state, cx| {
        let at = state.text().line_start_offset(line);
        state.set_selected_range(at..at, cx);
        state.set_scroll_offset(Default::default(), cx);
    });
    cx.run_until_parked();
    assert_eq!(below(&state, 0, cx), px(0.));
    wrap(&editor, cx, true);
    assert_eq!(below(&state, 0, cx), px(0.));
}

#[gpui::test]
fn a_caret_between_two_rows_in_the_last_row_stays_seen(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(&"word ".repeat(4000), false, cx);
    let state = own(&editor, cx);
    wrap(&editor, cx, true);
    // End goes to the end of the row.
    cx.simulate_keystrokes("down down down down down down down down end");
    state.update(cx, |state, cx| {
        let height = state.line_height().unwrap();
        let row = state
            .display_map()
            .offset_to_display_row(state.cursor(), true);
        assert!(
            row < state
                .display_map()
                .offset_to_display_row(state.cursor(), false)
        );
        let mut sight = state.scroll_offset();
        sight.y = state.input_bounds().size.height - height * (row + 1) as f32;
        // Nothing is above the first row.
        sight.y = sight.y.min(px(0.));
        state.set_scroll_offset(sight, cx);
    });
    settle(cx);
    wrap(&editor, cx, false);
    let [x, y, width, height] = caret(&state, cx);
    assert!(x > px(0.) && x < width && y >= px(0.) && y < height);
}
