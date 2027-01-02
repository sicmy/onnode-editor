//! Snippets and their fields.

#![allow(clippy::single_range_in_vec_init)]

use crate::{EditError, Version, testing::*};
use gpui::{TestAppContext, VisualTestContext};

#[gpui::test]
fn tab_goes_through_the_fields_of_a_snippet(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("  😀for", false, cx);
    let put = |cx: &mut VisualTestContext, version, range| {
        let snippet = change(range, "for (const ${1:행} of ${2:rows}) {\r\n\t$0\r\n}");
        with(&editor, cx, |editor, window, cx| {
            editor.insert_snippet(&key(), Version(version), &snippet, window, cx)
        })
    };
    assert_eq!(put(cx, 0, 3..7), Err(EditError::SplitsCharacter));
    assert_eq!(put(cx, 1, 4..7), Err(EditError::Stale));
    assert_eq!(put(cx, 0, 4..7), Ok(Version(1)));
    assert_eq!(
        seen(&editor, cx),
        ("  😀for (const 행 of rows) {\n    \n  }".into(), 1, 15..16)
    );
    finish(&editor, cx, "항목");
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).2, 21..25);
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(seen(&editor, cx).2, 15..17);
    cx.simulate_keystrokes("tab tab");
    assert_eq!(
        seen(&editor, cx),
        (
            "  😀for (const 항목 of rows) {\n    \n  }".into(),
            2,
            33..33
        )
    );
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(seen(&editor, cx).0, "  😀for");
}

#[gpui::test]
fn repeated_fields_of_any_length_take_the_letter_once(cx: &mut TestAppContext) {
    for is_told in [true, false] {
        let (editor, _, cx) = open("", false, cx);
        snippet(&editor, cx, "f(${1:a}, ${1:b}, ${1:ccccc})$0");
        let before = seen(&editor, cx).0;
        compose(&editor, cx, "한");
        match is_told {
            true => finish(&editor, cx, "한"),
            false => commit(&editor, cx),
        }
        assert_eq!(seen(&editor, cx).0, "f(한, 한, 한)", "{is_told}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, before);
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(seen(&editor, cx).0, "f(한, 한, 한)");
    }
}
