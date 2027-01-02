//! The scripts and styles in an HTML text: what is asked in one stays in it.

use crate::{split_tests::*, testing::*, *};
use gpui::{
    App, Entity, EntityInputHandler as _, Focusable as _, Task, TestAppContext, VisualTestContext,
};
use std::{cell::RefCell, rc::Rc};

const PAGE: &str = "한😀<script>app.</script>\n<style>.a{color:r}</style>";

/// Answers with what it is told to, and remembers what it was asked.
#[derive(Default)]
struct Host {
    asked: RefCell<Vec<Request>>,
    completions: RefCell<Vec<TextEdit>>,
    edits: RefCell<Vec<TextEdit>>,
    places: RefCell<Vec<Utf16Range>>,
    tokens: RefCell<Vec<Utf16Range>>,
}

impl LanguageHost for Host {
    fn completions(&self, request: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        self.asked.borrow_mut().push(request.clone());
        let edits = self.completions.borrow().clone();
        let found = edits
            .into_iter()
            .map(|edit| Completion::new(format!("{:?}", request.language()), edit));
        Task::ready(Ok(found.collect()))
    }

    fn format(
        &self,
        request: Request,
        _: Option<Utf16Range>,
        _: &mut App,
    ) -> Answer<Vec<TextEdit>> {
        self.asked.borrow_mut().push(request);
        Task::ready(Ok(Some(self.edits.borrow().clone())))
    }

    fn fixes(&self, request: Request, _: Utf16Range, _: &mut App) -> Answer<Vec<Fix>> {
        self.asked.borrow_mut().push(request);
        let edits = self.edits.borrow().clone();
        Task::ready(Ok(Some(vec![Fix {
            title: "mend".into(),
            changes: FixChanges::Here(edits),
            is_preferred: false,
        }])))
    }

    fn prepare_rename(&self, _: Request, _: &mut App) -> Answer<Rename> {
        let places = self.places.borrow().clone();
        Task::ready(Ok(Some(Rename {
            range: places[0].clone(),
            places,
        })))
    }

    fn tokens(&self, _: Request, _: &mut App) -> Answer<Vec<Token>> {
        let token = |range| Token {
            range,
            kind: TokenKind::Function,
        };
        let tokens = self.tokens.borrow().iter().cloned().map(token).collect();
        Task::ready(Ok(Some(tokens)))
    }
}

fn hosted(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Rc<Host> {
    let host = Rc::new(Host::default());
    with(editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx)
    });
    host
}

/// The UTF-16 place of the first `piece`.
fn at(text: &str, piece: &str) -> Utf16Range {
    let start = text[..text.find(piece).unwrap()].encode_utf16().count();
    start..start + piece.encode_utf16().count()
}

fn end(text: &str, piece: &str) -> usize {
    at(text, piece).end
}

fn put(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, at: Utf16Range) {
    with(editor, cx, |editor, _, cx| editor.select(at, cx).unwrap());
}

fn labels(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<String> {
    editor.read_with(cx, |editor, _| {
        let found = editor.completions().iter();
        found.map(|item| item.label.clone()).collect()
    })
}

fn parts(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<LanguagePart> {
    with(editor, cx, |editor, _, cx| {
        editor.snapshot(cx).unwrap().parts().to_vec()
    })
}

#[gpui::test]
fn completion_and_diagnostics_stay_in_their_own_part(cx: &mut TestAppContext) {
    let (editor, _, cx) = open_as(Language::Html, PAGE, false, cx);
    let host = hosted(&editor, cx);
    let script = at(PAGE, "app.");
    let style = at(PAGE, ".a{color:r}");
    let dot = script.end;
    *host.completions.borrow_mut() = vec![
        change(script.start..dot, "app.save"),
        change(dot..dot + 1, "over the edge"),
        change(style.start..style.start, "in the style"),
        change(0..1, "in the page"),
    ];
    put(&editor, cx, dot..dot);
    with(&editor, cx, |editor, _, cx| editor.ask_completions(cx));
    let found = editor.read_with(cx, |editor, _| editor.completions().to_vec());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].label, "JavaScript");
    let request = host.asked.borrow().last().unwrap().clone();
    let expected = [
        LanguagePart {
            language: Language::JavaScript,
            range: script.clone(),
        },
        LanguagePart {
            language: Language::Css,
            range: style.clone(),
        },
    ];
    assert_eq!(request.parts(), expected);
    assert_eq!(request.part.as_ref(), Some(&expected[0]));
    assert_eq!(request.document_language, Language::Html);
    let masked = format!(
        "{}app.{}\n{}",
        " ".repeat(11),
        " ".repeat(9),
        " ".repeat(26)
    );
    assert_eq!(request.masked_text(), masked);
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, PAGE.replace("app.", "app.save"));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, PAGE);

    let told = |id, found: Vec<(Utf16Range, Option<usize>)>, cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let snapshot = editor.snapshot(cx).unwrap();
            let found = found.into_iter().map(|(range, part)| {
                let found = Diagnostic::new(range, Severity::Error, "");
                match part {
                    Some(part) => found.part(snapshot.parts()[part].clone()),
                    None => found,
                }
            });
            let found: Vec<_> = found.collect();
            editor.set_diagnostics(&snapshot.key, snapshot.version, id, &found, cx)
        })
    };
    let shown = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).diagnostics().unwrap().len()
        })
    };
    let good = vec![
        (script.clone(), Some(0)),
        (style.clone(), Some(1)),
        (0..3, None),
        // All of an element, seen from the page.
        (3..dot + 9, None),
    ];
    assert_eq!(told(1, good, cx), Ok(()));
    assert_eq!(shown(cx), 4);
    let wrong = [
        (script.start..dot + 1, Some(0)),
        (style.clone(), Some(0)),
        (script.clone(), None),
        (0..script.start + 1, None),
        (dot..dot, None),
    ];
    for wrong in wrong {
        let found = vec![(script.clone(), Some(0)), wrong.clone()];
        assert_eq!(told(2, found, cx), Err(EditError::OutsidePart), "{wrong:?}");
        assert_eq!(shown(cx), 4);
    }
    // The number was not used up.
    assert_eq!(told(2, Vec::new(), cx), Ok(()));
    // A part of an earlier version is none.
    let old = LanguagePart {
        language: Language::JavaScript,
        range: script.start..dot + 3,
    };
    let result = with(&editor, cx, |editor, _, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        let found = Diagnostic::new(script.clone(), Severity::Error, "").part(old);
        editor.set_diagnostics(&snapshot.key, snapshot.version, 3, &[found], cx)
    });
    assert_eq!(result, Err(EditError::OutsidePart));
}

#[gpui::test]
fn a_part_has_the_language_its_tag_names(cx: &mut TestAppContext) {
    use Language::*;
    let cases: &[(&str, &[Language])] = &[
        ("<script></script><style></style>", &[JavaScript, Css]),
        ("<SCRIPT TYPE='Module'>x</Script>", &[JavaScript]),
        ("<script lang=ts>x</script>", &[TypeScript]),
        (
            "<script type=module lang=\"TypeScript\">x</script>",
            &[TypeScript],
        ),
        ("<script type=\"\">x</script>", &[JavaScript]),
        (
            "<script defer src=a.js type=\"text/javascript\"></script>",
            &[JavaScript],
        ),
        ("<script type=\"application/json\">{}</script>", &[Plain]),
        (
            "<script type=\"application/json\" lang=ts>{}</script>",
            &[Plain],
        ),
        (
            "<script type=\"text/x-template\"><b></b></script>",
            &[Plain],
        ),
        (
            "<style lang=scss>x</style><style type=\"text/css\">x</style>",
            &[Plain, Css],
        ),
        (
            "<div><p>글</p><script>a < b && '<b>'</script></div>",
            &[JavaScript],
        ),
        // Neither of them is a script of the page.
        ("<!-- <script>x</script> --><p title=\"<script>\"></p>", &[]),
        // Nobody knows how far these go.
        ("<script>app.", &[]),
        ("<p>text</p>", &[]),
    ];
    for (text, languages) in cases {
        let (editor, _, cx) = open_as(Html, text, false, cx);
        let found = parts(&editor, cx);
        let found: Vec<_> = found.iter().map(|part| part.language).collect();
        assert_eq!(found, *languages, "{text}");
    }
    let (editor, _, cx) = open_as(TypeScript, "'<script>x</script>'", false, cx);
    assert!(parts(&editor, cx).is_empty());
    // A string of the script does not keep its end from being one.
    let text = "<script>let a = '</script>';</script>";
    let (editor, _, cx) = open_as(Html, text, false, cx);
    assert_eq!(parts(&editor, cx)[0].range, at(text, "let a = '"));
}

#[gpui::test]
fn one_types_at_both_ends_of_a_part_and_in_an_empty_one(cx: &mut TestAppContext) {
    let text = "<script></script><style></style>";
    let (editor, _, cx) = open_as(Language::Html, text, false, cx);
    let host = hosted(&editor, cx);
    let ask = |place: usize, cx: &mut VisualTestContext| {
        *host.completions.borrow_mut() = vec![change(place..place, "a")];
        put(&editor, cx, place..place);
        with(&editor, cx, |editor, _, cx| editor.ask_completions(cx));
        labels(&editor, cx)
    };
    assert_eq!(ask(8, cx), ["JavaScript"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, "<script>a</script><style></style>");
    assert_eq!(ask(8, cx), ["JavaScript"]);
    assert_eq!(ask(9, cx), ["JavaScript"]);
    assert_eq!(ask(7, cx), ["Html"]);
    assert_eq!(ask(10, cx), ["Html"]);
    assert_eq!(ask(25, cx), ["Css"]);
    // Typing the end of the script takes the rest out of it.
    put(&editor, cx, 8..8);
    cx.simulate_input("</script>");
    assert_eq!(ask(8, cx), ["JavaScript"]);
    assert_eq!(ask(18, cx), ["Html"]);
}

#[gpui::test]
fn a_waiting_completion_does_not_follow_the_other_pane(cx: &mut TestAppContext) {
    let (split, editor, _, cx) = panes_as(Language::Html, PAGE, cx);
    let host = hosted(&editor, cx);
    let (script, style) = (at(PAGE, "app.").end, end(PAGE, "color:r"));
    *host.completions.borrow_mut() = vec![change(script..script, "x"), change(style..style, "x")];
    put(&editor, cx, script..script);
    let other = copy(&split, cx);
    other.update(cx, |state, cx| {
        let byte = PAGE.find("color:r").unwrap() + 7;
        state.set_selected_range(byte..byte, cx)
    });
    // Another version, of which nobody knows the parts yet.
    cx.simulate_input("1");
    cx.simulate_keystrokes("ctrl-z");
    host.asked.borrow_mut().clear();
    editor.update(cx, |editor, cx| editor.ask_completions(cx));
    assert!(host.asked.borrow().is_empty());
    split.update_in(cx, |split, window, cx| {
        split.activate(Pane::Second, window, cx)
    });
    editor.update(cx, |editor, cx| editor.ask_completions(cx));
    cx.run_until_parked();
    let asked: Vec<_> = host.asked.borrow().iter().map(Request::language).collect();
    assert_eq!(asked, [Language::Css]);
    assert_eq!(labels(&editor, cx), ["Css"]);
    // The same place means something else when the tag is another.
    go(&split, Pane::First, cx);
    with(&editor, cx, |editor, window, cx| {
        let snapshot = editor.snapshot(cx).unwrap();
        let edit = change(at(PAGE, "<script>"), "<script type=\"application/json\">");
        let edits = [edit];
        editor
            .edit(&snapshot.key, snapshot.version, &edits, window, cx)
            .unwrap();
        editor.ask_completions(cx);
    });
    let last = host.asked.borrow().last().unwrap().language();
    assert_eq!(last, Language::Plain);
}

#[gpui::test]
fn what_the_host_changes_stays_in_the_part_or_is_not_done(cx: &mut TestAppContext) {
    let text = "<p>a</p><script>a;a</script><script>a</script>";
    let (editor, heard, cx) = open_as(Language::Html, text, false, cx);
    let host = hosted(&editor, cx);
    let script = at(text, "a;a");
    let failed = |heard: &Heard| {
        heard.borrow_mut().drain(..).any(|event| {
            matches!(
                event,
                EditorEvent::CommandFailed {
                    reason: Failure::Edit(EditError::OutsidePart),
                    ..
                }
            )
        })
    };
    // From the first script: both of its own names, or one in another place as well.
    let (first, second) = (script.start..script.start + 1, script.end - 1..script.end);
    for (other, is_good) in [(second.clone(), true), (3..4, false), (36..37, false)] {
        put(&editor, cx, first.clone());
        *host.places.borrow_mut() = vec![first.clone(), other.clone()];
        cx.simulate_keystrokes("f2");
        let is_open = editor.read_with(cx, |editor, _| editor.renaming.is_some());
        assert_eq!(is_open, is_good, "{other:?}");
        assert_eq!(failed(&heard), !is_good);
        with(&editor, cx, |editor, window, cx| {
            editor.focus_handle(cx).focus(window, cx)
        });
        *host.edits.borrow_mut() = vec![change(first.clone(), "b"), change(other, "b")];
        with(&editor, cx, |editor, window, cx| {
            editor.show_fixes(window, cx)
        });
        cx.simulate_keystrokes("enter");
        assert_eq!(failed(&heard), !is_good);
        assert_eq!(seen(&editor, cx).0 != text, is_good);
        if is_good {
            cx.simulate_keystrokes("ctrl-z");
        }
    }
    // The layout of all of the text may change every part, and no tag together with what is in it.
    put(&editor, cx, 3..3);
    let cases = [
        (vec![change(3..4, "b"), change(first.clone(), "b")], true),
        (vec![change(script.start - 1..first.end, "b")], false),
        (vec![change(0..text.len(), "b")], true),
    ];
    for (edits, is_good) in cases {
        *host.edits.borrow_mut() = edits;
        with(&editor, cx, |editor, window, cx| editor.format(window, cx));
        assert!(host.asked.borrow().last().unwrap().part.is_none());
        assert_eq!(failed(&heard), !is_good);
        assert_eq!(seen(&editor, cx).0 != text, is_good);
        if is_good {
            cx.simulate_keystrokes("ctrl-z");
        }
    }
    // With a token across an edge none is shown.
    let coloured = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| editor.watch_meaning(cx));
        let wait = std::time::Duration::from_millis(300);
        cx.executor().advance_clock(wait);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            let colours = editor.meaning.colours.as_ref();
            colours.map_or(0, |colours| colours.get_ranges(cx).len())
        })
    };
    *host.tokens.borrow_mut() = vec![3..4, first.clone()];
    assert_eq!(coloured(cx), 2);
    *host.tokens.borrow_mut() = vec![3..4, script.start - 1..first.end];
    assert_eq!(coloured(cx), 0);
}

#[gpui::test]
fn a_comment_is_that_of_the_part_and_leaves_the_tags(cx: &mut TestAppContext) {
    // `|` for the ends of the selection.
    let cases = [
        (
            "<script>let |x = 1;</script>",
            "<script>// let |x = 1;</script>",
        ),
        ("<style>.a|{}</style>", "<style>/* .a|{} */</style>"),
        ("<p>한|글</p>", "<!-- <p>한|글</p> -->"),
        (
            "<script>\n  |a();\n\n    b();|\n</script>",
            "<script>\n  // |a();\n\n  //   b();|\n</script>",
        ),
        (
            "<style>\n  .a {}\n  |.b {|}\n</style>",
            "<style>\n  .a {}\n  /* |.b {|} */\n</style>",
        ),
        // The page around the script, all of it.
        ("|<script>x</script>", "<!-- |<script>x</script> -->"),
    ];
    let split = |text: &str| {
        let start = text.find('|').unwrap();
        let end = text.rfind('|').unwrap().max(start + 1) - 1;
        let bare = text.replace('|', "");
        let units = |byte: usize| bare[..byte].encode_utf16().count();
        let range = match text.matches('|').count() {
            1 => units(start)..units(start),
            _ => units(start)..units(end),
        };
        (bare, range)
    };
    for (before, after) in cases {
        let (text, range) = split(before);
        let (editor, _, cx) = open_as(Language::Html, &text, false, cx);
        put(&editor, cx, range.clone());
        cx.simulate_keystrokes("ctrl-/");
        let (commented, moved) = split(after);
        let now = seen(&editor, cx);
        assert_eq!((now.0, now.2), (commented, moved), "{before}");
        cx.simulate_keystrokes("ctrl-/");
        let now = seen(&editor, cx);
        assert_eq!((now.0, now.2), (text.clone(), range), "{before}");
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(seen(&editor, cx).0, text);
    }
    // From the tag into the script, and JSON, which has no comments.
    let unchanged = [
        ("<scr|ipt>\nx|\n</script>", true),
        ("<script type=json>{|}</script>", false),
        ("<p>|a</p><script>x\ny</script>", true),
    ];
    for (before, tells) in unchanged {
        let (text, range) = split(before);
        let (editor, heard, cx) = open_as(Language::Html, &text, false, cx);
        put(&editor, cx, range);
        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(seen(&editor, cx).0, text);
        let failed = EditorEvent::CommandFailed {
            command: Command::ToggleComments,
            reason: Failure::Edit(EditError::OutsidePart),
        };
        assert_eq!(heard.borrow().contains(&failed), tells, "{before}");
    }
}

#[gpui::test]
fn the_syntax_of_the_part_counts(cx: &mut TestAppContext) {
    let text = "<p>for</p>\n<script>\nfunction 조회() { save(1); }\nfor\n// for\n</script>\n<style>for</style>\n<script>function 저장() {}</script>";
    let (editor, _, cx) = open_as(Language::Html, text, false, cx);
    let chosen = |cx: &mut VisualTestContext| {
        let (text, _, range) = seen(&editor, cx);
        let units: Vec<_> = text.encode_utf16().collect();
        String::from_utf16(&units[range]).unwrap()
    };
    put(&editor, cx, at(text, "1"));
    let script = &text[text.find("\nfunction").unwrap()..text.find("</script>").unwrap()];
    let steps = ["(1)", "save(1)", "save(1);", "{ save(1); }"];
    for step in steps {
        cx.simulate_keystrokes("shift-alt-right");
        assert_eq!(chosen(cx), step);
    }
    // All of the script comes before its tags.
    let mut seen_script = false;
    for _ in 0..6 {
        cx.simulate_keystrokes("shift-alt-right");
        let now = chosen(cx);
        seen_script |= now == script;
        assert!(seen_script || !now.contains("<script>"), "{now}");
    }
    assert!(seen_script);
    assert_eq!(chosen(cx), text);
    put(&editor, cx, 0..0);
    let mut starts = Vec::new();
    for _ in 0..2 {
        with(&editor, cx, |editor, _, cx| editor.go_to_function(true, cx));
        starts.push(seen(&editor, cx).2.start);
    }
    assert_eq!(starts, [at(text, "조회").start, at(text, "저장").start]);

    let template = |text: &str, language| Template {
        name: "for".into(),
        text: text.into(),
        language,
        postfix: false,
    };
    with(&editor, cx, |editor, _, cx| {
        let templates = vec![
            template("JS", Some(Language::JavaScript)),
            template("CSS", Some(Language::Css)),
        ];
        editor.set_templates(templates, cx)
    });
    let comment = end(text, "// for");
    let cases = [
        (end(text, "\nfor"), "\nJS\n"),
        (end(text, "<style>for"), "<style>CSS<"),
    ];
    for (place, expected) in cases {
        put(&editor, cx, place..place);
        cx.simulate_keystrokes("tab");
        let now = seen(&editor, cx).0;
        assert!(now.contains(expected), "{now}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, text);
    }
    for place in [comment, end(text, "<p>for")] {
        put(&editor, cx, place..place);
        cx.simulate_keystrokes("tab");
        let now = seen(&editor, cx).0;
        assert!(!now.contains("JS") && !now.contains("CSS"), "{now}");
        cx.simulate_keystrokes("ctrl-z");
    }
}

#[gpui::test]
fn what_cuts_a_tag_is_neither_around_a_part_nor_beside_it(cx: &mut TestAppContext) {
    for name in ["script", "style"] {
        let text = format!("<{name}>x</{name}><p>");
        let (editor, _, cx) = open_as(Language::Html, &text, false, cx);
        let host = hosted(&editor, cx);
        let start = name.len() + 2;
        let whole = 0..text.len() - 3;
        *host.completions.borrow_mut() = vec![
            change(start - 1..start + 2, "!"),
            change(0..start + 2, "!"),
            change(start - 1..whole.end, "!"),
        ];
        put(&editor, cx, start - 1..start - 1);
        with(&editor, cx, |editor, _, cx| editor.ask_completions(cx));
        assert!(labels(&editor, cx).is_empty());
        // All of the element, or more.
        *host.completions.borrow_mut() = vec![change(whole.clone(), ""), change(0..text.len(), "")];
        with(&editor, cx, |editor, _, cx| editor.ask_completions(cx));
        assert_eq!(labels(&editor, cx).len(), 2);
    }
}

#[gpui::test]
fn findings_of_the_page_wait_for_its_parts(cx: &mut TestAppContext) {
    let (editor, _, cx) = open_as(Language::Html, PAGE, false, cx);
    let find = |id: u64, range: Utf16Range, cx: &mut VisualTestContext| {
        editor.update(cx, |editor, cx| {
            let found = Diagnostic::new(range, Severity::Error, "");
            let (key, version) = (editor.key().clone(), editor.version());
            let result = editor.set_diagnostics(&key, version, id, &[found], cx);
            (result, editor.parts.is_ready())
        })
    };
    let shown = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).diagnostics().unwrap().len()
        })
    };
    cx.simulate_input("a");
    // Whoever types does not wait until the parts are found.
    assert_eq!(find(1, 0..1, cx), (Ok(()), false));
    assert_eq!(find(1, 0..1, cx).0, Err(EditError::Stale));
    assert_eq!(shown(cx), 1);
    // The next letter comes first, and then they are of an old text.
    cx.simulate_input("b");
    assert_eq!(find(2, 0..1, cx), (Ok(()), false));
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_text_in_range(None, "c", window, cx)
    });
    assert_eq!(shown(cx), 0);
    // A wrong one is not shown afterwards either.
    let script = at(PAGE, "app.");
    cx.simulate_input("d");
    assert_eq!(
        find(3, script.start + 4..script.end + 4, cx),
        (Ok(()), false)
    );
    assert_eq!(shown(cx), 0);
}

#[gpui::test]
fn comments_that_stand_side_by_side_stay_whole(cx: &mut TestAppContext) {
    let texts = [
        "<style>/* a */ .x{} /* b */</style>",
        "<style>\n/* a */\n.x{}\n/* b */\n</style>",
        "<style>.x{} /* b */</style>",
        "<p>\n<!-- a --> <b> <!-- b -->\n</p>",
    ];
    for text in texts {
        let (editor, heard, cx) = open_as(Language::Html, text, false, cx);
        let start = text
            .find("a -->")
            .or_else(|| text.find("/* a"))
            .or_else(|| text.find(".x"));
        let end = text.find("b */").or_else(|| text.find("b -->")).unwrap();
        put(&editor, cx, start.unwrap()..end);
        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(seen(&editor, cx).0, text);
        let is_told = |event: &EditorEvent| matches!(event, EditorEvent::CommandFailed { .. });
        assert!(heard.borrow().iter().any(is_told), "{text}");
    }
}

#[gpui::test]
fn findings_stay_with_another_host_whether_the_parts_were_known_or_not(cx: &mut TestAppContext) {
    // They are no answer of the host: the program has set them, was told `Ok`, and does not send them again.
    for is_known in [true, false] {
        let (editor, _, cx) = open_as(Language::Html, PAGE, false, cx);
        // Without a host, for its candidates would have the parts looked for.
        cx.simulate_input("a");
        if is_known {
            parts(&editor, cx);
        }
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.parts.is_ready(), is_known);
            let found = Diagnostic::new(0..1, Severity::Error, "");
            let (key, version) = (editor.key().clone(), editor.version());
            let taken = editor.set_diagnostics(&key, version, 1, &[found], cx);
            assert_eq!(taken, Ok(()));
            editor.set_language_host(Some(Rc::new(Host::default())), cx);
        });
        cx.run_until_parked();
        let shown = editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).diagnostics().unwrap().len()
        });
        assert_eq!(shown, 1, "{is_known}");
    }
}
