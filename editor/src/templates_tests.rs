//! Tab behind the name of a template.

use crate::{testing::*, *};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn templates() -> Vec<Template> {
    let template = |name: &str, text: &str| Template {
        name: name.into(),
        text: text.into(),
        language: None,
        postfix: false,
    };
    vec![
        template("fn", "function ${1:name}(${2}) {\r\n\t$0\r\n}"),
        template("log", "app.trace($1);$0"),
        template("log", "second"),
        template("조회", "search()$0"),
    ]
}

fn with_templates<'a>(
    text: &str,
    read_only: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<CodeEditor>, &'a mut VisualTestContext) {
    let (editor, _, cx) = open(text, read_only, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_templates(templates(), cx)
    });
    (editor, cx)
}

/// Tab with the caret at `|`, and the text that comes of it with the caret in it.
fn tab(marked: &str, cx: &mut TestAppContext) -> String {
    let at = marked.find('|').unwrap();
    let (editor, cx) = with_templates(&marked.replace('|', ""), false, cx);
    let at = marked[..at].encode_utf16().count();
    with(&editor, cx, |editor, _, cx| editor.select(at..at, cx)).unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    shown(&editor, cx)
}

fn shown(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> String {
    let (text, _, range) = seen(editor, cx);
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.insert(range.end, '|' as u16);
    if !range.is_empty() {
        units.insert(range.start, '|' as u16);
    }
    String::from_utf16(&units).unwrap()
}

#[gpui::test]
fn a_name_becomes_its_text_in_one_step(cx: &mut TestAppContext) {
    let (editor, cx) = with_templates("if (x) {\n  \n}\n", false, cx);
    with(&editor, cx, |editor, _, cx| editor.select(11..11, cx)).unwrap();
    cx.simulate_input("fn");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    let text = "if (x) {\n  function |name|() {\n    \n  }\n}\n";
    assert_eq!(shown(&editor, cx), text);
    // The fields, and a template within one of another.
    cx.simulate_input("조회");
    cx.simulate_keystrokes("tab");
    assert_eq!(
        shown(&editor, cx),
        "if (x) {\n  function 조회(|) {\n    \n  }\n}\n"
    );
    cx.simulate_keystrokes("tab");
    cx.simulate_input("log");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    let text = "if (x) {\n  function 조회() {\n    app.trace(|);\n  }\n}\n";
    assert_eq!(shown(&editor, cx), text);
    cx.simulate_keystrokes("ctrl-z");
    let text = "if (x) {\n  function 조회() {\n    log|\n  }\n}\n";
    assert_eq!(shown(&editor, cx), text);
    cx.simulate_keystrokes("ctrl-y");
    assert!(shown(&editor, cx).contains("app.trace("));
}

#[gpui::test]
fn going_on_to_a_field_leaves_no_step_behind(cx: &mut TestAppContext) {
    let (editor, cx) = with_templates("fn", false, cx);
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.simulate_input("log");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    assert_eq!(shown(&editor, cx), "function log(|) {\n  \n}");
    cx.simulate_keystrokes("ctrl-z");
    assert!(!seen(&editor, cx).0.contains("log"));
    while seen(&editor, cx).0 != "fn" {
        let before = seen(&editor, cx).0;
        cx.simulate_keystrokes("ctrl-z");
        assert_ne!(seen(&editor, cx).0, before);
    }
}

#[gpui::test]
fn code_only_and_whole_words_only(cx: &mut TestAppContext) {
    for (before, after) in [
        ("log|", "app.trace(|);"),
        ("😀 log|\n", "😀 app.trace(|);\n"),
        ("조회|", "search()|"),
        ("x = `${log|}`;", "x = `${app.trace(|);}`;"),
        ("if (x) { log|\n", "if (x) { app.trace(|);\n"),
    ] {
        assert_eq!(tab(before, cx), after, "{before}");
    }
    for before in [
        "xlog|",
        "log|x",
        "app.log|",
        "lo|g",
        "'log|'",
        "\"log|\"",
        "`log|`",
        "// log|\n",
        "/* log| */",
        "x = 'log|\n",
        "f(\"a\", \"log|\n",
        "/log|/.test(x)",
        "log |",
        "|log",
    ] {
        let after = tab(before, cx);
        assert!(!after.contains("trace"), "{before}");
        // It indents as ever.
        assert_ne!(after, before, "{before}");
        assert_eq!(after.replace([' ', '\t'], ""), before.replace(' ', ""));
    }
}

#[gpui::test]
fn a_letter_a_selection_and_more_carets_have_their_tab(cx: &mut TestAppContext) {
    let (editor, cx) = with_templates("", false, cx);
    compose(&editor, cx, "조");
    finish(&editor, cx, "조");
    compose(&editor, cx, "회");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    let text = with(&editor, cx, |editor, _, cx| {
        editor.state.read(cx).text().to_string()
    });
    assert!(text.starts_with("조회") && !text.contains("search"));
    with(&editor, cx, |editor, window, cx| {
        editor.commit_composition(window, cx)
    });

    let (editor, cx) = with_templates("log\nlog", false, cx);
    with(&editor, cx, |editor, _, cx| {
        let carets = vec![(3..3, false), (7..7, false)];
        editor
            .state
            .update(cx, |state, cx| state.set_selections(carets, cx))
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    assert!(!seen(&editor, cx).0.contains("trace"));

    let (editor, cx) = with_templates("log", true, cx);
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).0, "log");
}

#[gpui::test]
fn a_text_that_is_loaded_under_the_caret_is_known(cx: &mut TestAppContext) {
    let (editor, cx) = with_templates("abc", false, cx);
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    with(&editor, cx, |editor, window, cx| {
        let mut key = key();
        key.generation = 2;
        let document = Document {
            key,
            text: "log".into(),
            language: Language::JavaScript,
            read_only: false,
        };
        editor.reload(document, window, cx).unwrap()
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    assert_eq!(shown(&editor, cx), "app.trace(|);");
}

#[gpui::test]
fn a_letter_that_is_cancelled_does_not_stop_the_look_at_the_name(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("log", false, cx);
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    // The syntax is worked out while the letter is composed.
    with(&editor, cx, |editor, window, cx| {
        use gpui::EntityInputHandler as _;
        editor.set_templates(templates(), cx);
        assert!(editor.structure.waiting.is_some());
        editor.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
    });
    cx.run_until_parked();
    with(&editor, cx, |editor, window, cx| {
        editor.cancel_composition(window, cx)
    });
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "log");
    cx.simulate_keystrokes("tab");
    assert_eq!(shown(&editor, cx), "app.trace(|);");
}

#[gpui::test]
fn a_postfix_template_takes_the_expression_before_it(cx: &mut TestAppContext) {
    let postfix = |name: &str, text: &str| Template {
        name: name.into(),
        text: text.into(),
        language: None,
        postfix: true,
    };
    let mut both = templates();
    both.push(postfix("if", "if (${EXPR}) {\n\t$0\n}"));
    both.push(postfix("log", "log(${1:${EXPR}});$0"));
    let mut tab = |language, marked: &str| {
        let at = marked.find('|').unwrap();
        let (editor, _, cx) = open_as(language, &marked.replace('|', ""), false, cx);
        with(&editor, cx, |editor, _, cx| {
            editor.set_templates(both.clone(), cx)
        });
        let at = marked[..at].encode_utf16().count();
        with(&editor, cx, |editor, _, cx| editor.select(at..at, cx)).unwrap();
        cx.run_until_parked();
        let before = seen(&editor, cx).0;
        cx.simulate_keystrokes("tab");
        let after = shown(&editor, cx);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, before);
        after
    };
    let cases = [
        ("값.b.if|", "if (값.b) {\n  |\n}"),
        ("  f(1, 'x').if|\n", "  if (f(1, 'x')) {\n    |\n  }\n"),
        ("(await f()).if|", "if ((await f())) {\n  |\n}"),
        ("a.log|", "log(|a|);"),
        // As it stands there, whatever a snippet would make of it.
        ("$a[`${b}\\\\$1`].log|", "log(|$a[`${b}\\\\$1`]|);"),
        ("if (x) {\n  a.if|\n", "if (x) {\n  if (a) {\n    |\n  }\n"),
    ];
    for (before, after) in cases {
        assert_eq!(tab(Language::TypeScript, before), after);
    }
    let page = tab(Language::Html, "<script>a.if|</script>");
    assert_eq!(page, "<script>if (a) {\n  |\n}</script>");
    let others = [
        "a + b.c.if|",
        "await f().if|",
        "x = y.if|",
        "// a.if|",
        "'a.if|'",
        "a\n.if|",
        "a?.if|",
        "a.fn|",
        "if|",
        "f(`\n`).if|",
    ];
    for before in others {
        let after = tab(Language::TypeScript, before);
        assert_eq!(
            after.replace([' ', '|'], ""),
            before.replace([' ', '|'], "")
        );
    }
    let style = tab(Language::Html, "<style>a.if|</style>");
    assert!(!style.contains("if ("), "{style}");
}

#[gpui::test]
fn an_expression_is_whole_among_choices_too(cx: &mut TestAppContext) {
    let template = |name: &str, text: &str| Template {
        name: name.into(),
        text: text.into(),
        language: None,
        postfix: true,
    };
    let templates = vec![
        template("log", "log(${1|${EXPR},fallback|});$0"),
        template("both", "${1|a,${EXPR}|} \\${EXPR} ${EXPR}$0"),
    ];
    let cases = [
        ("f(a, b).log", "log(f(a, b));"),
        ("f(a | b, '|},$1\\\\').log", "log(f(a | b, '|},$1\\\\'));"),
        ("f(a, b | c).both", "a ${EXPR} f(a, b | c)"),
    ];
    for (before, after) in cases {
        let (editor, _, cx) = open(before, false, cx);
        with(&editor, cx, |editor, _, cx| {
            editor.set_templates(templates.clone(), cx);
            let end = before.len();
            editor.select(end..end, cx).unwrap();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        assert_eq!(seen(&editor, cx).0, after);
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, before);
    }
}
