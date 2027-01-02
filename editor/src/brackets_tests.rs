//! Brackets, quotes and comments around a selection.

use crate::{testing::*, *};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::ops::Range;

/// The text with all selections in `⟦ ⟧`, or `|` for a caret.
fn drawn(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    with(editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        let mut text = state.text().to_string();
        let mut places = state.selections();
        places.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        for (range, _) in places {
            if range.is_empty() {
                text.insert(range.start, '|');
            } else {
                text.insert(range.end, '⟧');
                text.insert(range.start, '⟦');
            }
        }
        text
    })
}

/// Opens what `drawn` tells of.
fn draw<'a>(
    language: Language,
    drawn: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<CodeEditor>, Heard, &'a mut VisualTestContext) {
    let (mut text, mut places, mut start) = (String::new(), Vec::<(Range<usize>, bool)>::new(), 0);
    for letter in drawn.chars() {
        match letter {
            '⟦' => start = text.len(),
            '⟧' => places.push((start..text.len(), false)),
            '|' => places.push((text.len()..text.len(), false)),
            _ => text.push(letter),
        }
    }
    let (editor, heard, cx) = open_as(language, &text, false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor
            .state
            .update(cx, |state, cx| state.set_selections(places, cx));
        editor.sync(cx);
    });
    (editor, heard, cx)
}

#[gpui::test]
fn a_bracket_or_quote_goes_around_what_is_selected(cx: &mut TestAppContext) {
    use Language::*;
    for (language, before, typed, after) in [
        (TypeScript, "a ⟦한글 😀⟧ b", "(", "a (⟦한글 😀⟧) b"),
        (TypeScript, "⟦a⟧ ⟦b⟧⟦c⟧", "\"", "\"⟦a⟧\" \"⟦b⟧\"\"⟦c⟧\""),
        (TypeScript, "⟦a\nb⟧", "`", "`⟦a\nb⟧`"),
        (Html, "⟦b⟧", "<", "<⟦b⟧>"),
        (Css, "⟦b⟧", "{", "{⟦b⟧}"),
        // As it is typed.
        (Css, "⟦b⟧", "<", "<|"),
        (TypeScript, "⟦a⟧", ")", ")|"),
        (TypeScript, "⟦  ⟧", "'", "'|"),
        (TypeScript, "⟦'⟧a'", "\"", "\"|a'"),
    ] {
        let (editor, _, cx) = draw(language, before, cx);
        cx.simulate_input(typed);
        assert_eq!(drawn(&editor, cx), after, "{before} {typed}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(drawn(&editor, cx), before, "{before} {typed}");
    }
}

#[gpui::test]
fn what_is_composed_or_only_read_gets_nothing_around(cx: &mut TestAppContext) {
    let (editor, _, cx) = draw(Language::TypeScript, "⟦a⟧b", cx);
    compose(&editor, cx, "ㅎ");
    finish(&editor, cx, "하");
    assert_eq!(drawn(&editor, cx), "하|b");
    let (editor, _, cx) = open("ab", true, cx);
    with(&editor, cx, |editor, _, cx| editor.select(0..1, cx)).unwrap();
    cx.simulate_input("(");
    assert_eq!(drawn(&editor, cx), "⟦a⟧b");
}

#[gpui::test]
fn a_field_of_a_snippet_gets_quotes_around_and_tab_goes_on(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    with(&editor, cx, |editor, window, cx| {
        let snippet = change(0..0, "f(${1:a}, ${2:b})$0");
        editor.insert_snippet(&key(), Version(0), &snippet, window, cx)
    })
    .unwrap();
    assert_eq!(drawn(&editor, cx), "f(⟦a⟧, b)");
    cx.simulate_input("'");
    assert_eq!(drawn(&editor, cx), "f('⟦a⟧', b)");
    cx.simulate_keystrokes("tab");
    assert_eq!(drawn(&editor, cx), "f('a', ⟦b⟧)");
}

#[gpui::test]
fn the_way_leads_from_bracket_to_bracket(cx: &mut TestAppContext) {
    for (before, after) in [
        ("f|(a, ')', (b))", "f(a, ')', (b)|)"),
        ("f(a, (b)|)", "f|(a, (b))"),
        ("f(a, (b))|", "f|(a, (b))"),
        // Nothing is touched: to the one around.
        ("if (x) { a; |b; }", "if (x) |{ a; b; }"),
        ("// (한|글)\n", "// (한|글)\n"),
        ("x = `a${|b}c`", "x = `a${b|}c`"),
        ("x = `a${b|}c`", "x = `a|${b}c`"),
        ("x = `a|${b}c`", "x = `a${b|}c`"),
        ("x = |[/]/, [1]]", "x = [/]/, [1]|]"),
        // Broken before and after it.
        ("g({ ;\nf|(a[1]);\n} ) )", "g({ ;\nf(a[1]|);\n} ) )"),
        ("|(a) b (c|)", "(a|) b |(c)"),
        ("a|b", "a|b"),
    ] {
        let (editor, _, cx) = draw(Language::TypeScript, before, cx);
        cx.simulate_keystrokes("ctrl-shift-\\");
        assert_eq!(drawn(&editor, cx), after, "{before}");
        assert_eq!(seen(&editor, cx).1, 0);
    }
    let page = "<p>(</p><script>f|({})</script><style>a { b: c }</style>";
    let (editor, _, cx) = draw(Language::Html, page, cx);
    cx.simulate_keystrokes("ctrl-shift-\\");
    let after = "<p>(</p><script>f({}|)</script><style>a { b: c }</style>";
    assert_eq!(drawn(&editor, cx), after);
}

#[gpui::test]
fn a_comment_goes_around_just_what_is_selected_and_away_again(cx: &mut TestAppContext) {
    use Language::*;
    for (language, before, after) in [
        (TypeScript, "f(⟦한글⟧, b)", "f(/* ⟦한글⟧ */, b)"),
        (TypeScript, "⟦a\nb⟧", "/* ⟦a\nb⟧ */"),
        (TypeScript, "⟦a⟧ + ⟦b⟧", "/* ⟦a⟧ */ + /* ⟦b⟧ */"),
        (TypeScript, "a|b", "a/* | */b"),
        (Css, "a { ⟦b: c;⟧ }", "a { /* ⟦b: c;⟧ */ }"),
        (Html, "<p>⟦x⟧</p>", "<p><!-- ⟦x⟧ --></p>"),
        (Html, "<script>⟦x⟧</script>", "<script>/* ⟦x⟧ */</script>"),
    ] {
        let (editor, _, cx) = draw(language, before, cx);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), after, "{before}");
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), before, "{before}");
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(
            drawn(&editor, cx).replace(['⟦', '⟧', '|'], ""),
            before.replace(['⟦', '⟧', '|'], "")
        );
    }
}

#[gpui::test]
fn only_a_real_comment_is_taken_away(cx: &mut TestAppContext) {
    let globs = "a('**/*.ts'); ⟦b⟧; c('**/*.js')";
    let (editor, _, cx) = draw(Language::TypeScript, globs, cx);
    cx.simulate_keystrokes("shift-alt-a");
    let after = "a('**/*.ts'); /* ⟦b⟧ */; c('**/*.js')";
    assert_eq!(drawn(&editor, cx), after);

    // All of it, with the blanks around.
    let (editor, _, cx) = draw(Language::TypeScript, "a⟦ /*b*/ ⟧c", cx);
    cx.simulate_keystrokes("shift-alt-a");
    assert_eq!(drawn(&editor, cx), "a⟦ b ⟧c");

    let (editor, heard, cx) = draw(Language::TypeScript, "⟦a /* b */ c⟧", cx);
    cx.simulate_keystrokes("shift-alt-a");
    assert_eq!(drawn(&editor, cx), "⟦a /* b */ c⟧");
    let failed = EditorEvent::CommandFailed {
        command: Command::ToggleComments,
        reason: Failure::Edit(EditError::NestedComment),
    };
    assert!(heard.borrow().contains(&failed));
}

#[gpui::test]
fn selections_side_by_side_each_get_their_own(cx: &mut TestAppContext) {
    let (editor, _, cx) = draw(Language::TypeScript, "a b", cx);
    // Chosen from the back to the front.
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            state.set_selections(vec![(1..3, false), (0..1, true)], cx)
        });
        editor.sync(cx);
    });
    cx.simulate_input("(");
    assert_eq!(drawn(&editor, cx), "(⟦a⟧)(⟦ b⟧)");
}

#[gpui::test]
fn a_field_that_is_repeated_gets_quotes_around_everywhere(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("", false, cx);
    with(&editor, cx, |editor, window, cx| {
        let snippet = change(0..0, "f(${1:a}, ${1:a}, ${2:b})$0");
        editor.insert_snippet(&key(), Version(0), &snippet, window, cx)
    })
    .unwrap();
    cx.simulate_input("'");
    assert_eq!(seen(&editor, cx).0, "f('a', 'a', b)");
    cx.simulate_input("c");
    assert_eq!(seen(&editor, cx).0, "f('c', 'c', b)");
    cx.simulate_keystrokes("tab");
    assert_eq!(drawn(&editor, cx), "f('c', 'c', ⟦b⟧)");
}

#[gpui::test]
fn a_selection_that_cuts_a_comment_is_left_alone(cx: &mut TestAppContext) {
    for before in [
        "⟦a /⟧⟦* b */⟧ c",
        "⟦a /⟧* b */ c",
        "/* a *⟦/ b⟧",
        "// a ⟦b\nc⟧",
        "// 한⟦\nc⟧",
    ] {
        let (editor, heard, cx) = draw(Language::TypeScript, before, cx);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), before);
        let failed = |event: &EditorEvent| matches!(event, EditorEvent::CommandFailed { .. });
        assert!(heard.borrow().iter().any(failed), "{before}");
    }
}

#[gpui::test]
fn the_carets_stand_within_new_comments_after_a_redo_too(cx: &mut TestAppContext) {
    for (before, after) in [("a|b", "a/* | */b"), ("a|b|", "a/* | */b/* | */")] {
        let (editor, _, cx) = draw(Language::TypeScript, before, cx);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), after);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(drawn(&editor, cx), before);
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(drawn(&editor, cx), after);
    }
}

#[gpui::test]
fn a_part_of_a_line_comment_is_left_alone(cx: &mut TestAppContext) {
    for before in ["⟦// foo⟧ bar", "/⟦/ foo⟧ bar", "// ⟦a⟧ b", "// |a"] {
        let (editor, _, cx) = draw(Language::TypeScript, before, cx);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), before);
    }
    let (editor, _, cx) = draw(Language::TypeScript, "⟦// a b⟧\nc", cx);
    cx.simulate_keystrokes("shift-alt-a");
    assert_eq!(drawn(&editor, cx), "/* ⟦// a b⟧ */\nc");
}

#[gpui::test]
fn marks_in_a_string_or_at_the_end_of_a_comment(cx: &mut TestAppContext) {
    for (before, after) in [
        ("// a|", "// a|"),
        ("a //|", "a //|"),
        ("⟦// a b ⟧\nc", "/* ⟦// a b ⟧ */\nc"),
        ("x = '⟦// a⟧'", "x = '/* ⟦// a⟧ */'"),
        ("x = '|'", "x = '/* | */'"),
    ] {
        let (editor, _, cx) = draw(Language::TypeScript, before, cx);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), after);
        cx.simulate_keystrokes("shift-alt-a");
        assert_eq!(drawn(&editor, cx), before);
    }
}

#[gpui::test]
fn marks_that_another_caret_stands_in_stay(cx: &mut TestAppContext) {
    let text = "x = '/* a */'";
    for places in [[7..7, 8..9], [6..8, 8..9], [8..9, 11..11]] {
        let (editor, _, cx) = open_as(Language::TypeScript, text, false, cx);
        let places = places.map(|range| (range, false)).to_vec();
        with(&editor, cx, |editor, _, cx| {
            let places = places.clone();
            (editor.state).update(cx, |state, cx| state.set_selections(places, cx))
        });
        cx.simulate_keystrokes("shift-alt-a");
        let now = editor.read_with(cx, |editor, cx| editor.state.read(cx).selections());
        assert_eq!((seen(&editor, cx).0.as_str(), now), (text, places));
    }
}
