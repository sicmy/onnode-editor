//! Lenses above the lines: where they are and what a click takes.

use crate::{testing::*, *};
use gpui::{TestAppContext, point, px};
use std::{cell::RefCell, rc::Rc};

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
fn a_lens_is_there_after_scrolling_to_the_side(cx: &mut TestAppContext) {
    let far = " ".repeat(400);
    let code = format!("{far}let a;\nlet b;");
    let (editor, _, cx) = open(&code, false, cx);
    show(&editor, vec![lens(400..406)], cx);
    let state = editor.read_with(cx, |editor, _| editor.state.clone());
    let area = state.read_with(cx, |state, _| state.input_bounds());
    let at = state.read_with(cx, |state, _| state.range_to_bounds(&(400..400)).unwrap());
    let to = at.origin.x - area.center().x;
    assert!(to > area.size.width, "{to:?}");
    state.update(cx, |state, cx| {
        state.set_scroll_offset(point(-to, px(0.)), cx)
    });
    cx.run_until_parked();
    let place = editor.read_with(cx, |editor, _| editor.lens_places(false).borrow()[0].0);
    assert!(
        place.size.width > px(10.) && area.contains(&place.center()),
        "{place:?}"
    );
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
