//! What the host knows, from the question to what the user sees.

use crate::{testing::*, *};
use gpui::{App, Entity, Modifiers, Task, TestAppContext, VisualTestContext};
use std::rc::Rc;

const TEXT: &str = "// 한글 😀\nfunction 조회(id, name) {}\napp.\n😀조회(\nother\n";
/// The declaration, the end of `app.`, and the call after the emoji.
const DECLARED: std::ops::Range<usize> = 18..20;
const AFTER_DOT: usize = 38;
const CALLED: std::ops::Range<usize> = 41..43;

struct Known;

/// The word at a place, and its range.
fn word(request: &Request) -> Option<(String, std::ops::Range<usize>)> {
    let text = request.text();
    for word in ["조회", "other"] {
        for (byte, _) in text.match_indices(word) {
            let start = text[..byte].encode_utf16().count();
            let range = start..start + word.encode_utf16().count();
            if range.contains(&request.at) || range.end == request.at {
                return Some((word.into(), range));
            }
        }
    }
    None
}

impl LanguageHost for Known {
    fn completions(&self, request: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let text: Vec<u16> = request.text().encode_utf16().take(request.at).collect();
        let text = String::from_utf16(&text).unwrap();
        let Some((_, typed)) = text.rsplit_once("app.") else {
            return Task::ready(Ok(vec![]));
        };
        let start = request.at - typed.encode_utf16().count();
        let names = ["화면", "save", "search", "each"].into_iter();
        let found = names.filter(|name| name.starts_with(typed)).map(|name| {
            match name {
                "each" => {
                    Completion::new(name, change(start..request.at, "each(${1:row})$0")).snippet()
                }
                _ => Completion::new(name, change(start..request.at, name)),
            }
            .detail("object")
        });
        Task::ready(Ok(found.collect()))
    }

    fn signature_help(&self, request: Request, _: &mut App) -> Answer<SignatureHelp> {
        let text: Vec<u16> = request.text().encode_utf16().take(request.at).collect();
        let text = String::from_utf16(&text).unwrap();
        let line = text.rsplit('\n').next().unwrap_or_default();
        let open = line
            .rsplit_once('(')
            .filter(|(_, rest)| !rest.contains(')'));
        Task::ready(Ok(open.map(|(_, given)| {
            let parameters = vec![Parameter::new("id"), Parameter::new("name")];
            Signature::new("조회(id, name)", parameters, given.matches(',').count()).into()
        })))
    }

    fn hover(&self, request: Request, _: &mut App) -> Answer<Hover> {
        Task::ready(Ok(word(&request).map(|(text, range)| Hover { range, text })))
    }

    fn peek_definition(&self, request: Request, _: &mut App) -> Answer<Peek> {
        Task::ready(Ok(word(&request).map(|(word, _)| Peek {
            location: Location {
                document: "폼 B/공통".into(),
                range: match word.as_str() {
                    "조회" => 12..14,
                    // Within the emoji.
                    _ => 1..2,
                },
                of: Some((7, Version(9))),
            },
            text: "😀\r\nfunction 조회() {}\r\n".into(),
        })))
    }

    fn references(&self, request: Request, _: &mut App) -> Answer<Vec<Reference>> {
        let reference = |document: &str, range, line: &str, is_definition| Reference {
            location: Location {
                document: document.into(),
                range,
                of: Some((7, Version(9))),
            },
            line: line.into(),
            line_number: 1,
            is_definition,
        };
        // Not the parameter `id` in the text, and a place that is within the emoji.
        Task::ready(Ok(word(&request).map(|_| {
            vec![
                reference("A", DECLARED, "function 조회(id, name) {}", true),
                reference("A", CALLED, "😀조회(", false),
                reference("A", CALLED.start - 1..CALLED.end, "", false),
                reference("폼 B/공통", 3..5, "  조회();", false),
            ]
        })))
    }

    fn definition(&self, request: Request, _: &mut App) -> Answer<Location> {
        Task::ready(Ok(word(&request).map(|(word, _)| match word.as_str() {
            "조회" => Location {
                document: "A".into(),
                range: DECLARED,
                of: None,
            },
            _ => Location {
                document: "폼 B/공통".into(),
                range: 3..5,
                of: Some((7, Version(9))),
            },
        })))
    }
}

fn known(cx: &mut TestAppContext) -> (Entity<CodeEditor>, Heard, &mut VisualTestContext) {
    let (editor, heard, cx) = open(TEXT, false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(Rc::new(Known)), cx)
    });
    (editor, heard, cx)
}

fn at(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, place: usize) {
    with(editor, cx, |editor, _, cx| editor.select(place..place, cx)).unwrap();
}

fn labels(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<String> {
    with(editor, cx, |editor, _, _| {
        editor
            .completions()
            .iter()
            .map(|found| found.label.clone())
            .collect()
    })
}

fn line(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, line: usize) -> String {
    seen(editor, cx).0.lines().nth(line).unwrap().into()
}

#[test]
fn the_places_of_this_file_are_right() {
    let text: Vec<u16> = TEXT.encode_utf16().collect();
    let cut = |range: std::ops::Range<usize>| String::from_utf16(&text[range]).unwrap();
    assert_eq!((cut(DECLARED), cut(CALLED)), ("조회".into(), "조회".into()));
    assert_eq!(cut(AFTER_DOT - 4..AFTER_DOT), "app.");
}

#[gpui::test]
fn a_candidate_is_taken_with_the_keyboard_as_one_step(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    at(&editor, cx, AFTER_DOT);
    cx.simulate_keystrokes("ctrl-space");
    assert_eq!(labels(&editor, cx), ["화면", "save", "search", "each"]);
    cx.simulate_keystrokes("escape");
    assert!(labels(&editor, cx).is_empty());
    cx.simulate_input("s");
    assert_eq!(labels(&editor, cx), ["save", "search"]);
    cx.simulate_keystrokes("down down down enter");
    assert_eq!(line(&editor, cx, 2), "app.search");
    assert_eq!(seen(&editor, cx).2, AFTER_DOT + 6..AFTER_DOT + 6);
    assert!(labels(&editor, cx).is_empty());
    // The typed letter is a step of its own.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(line(&editor, cx, 2), "app.s");
    cx.simulate_keystrokes("ctrl-z ctrl-space");
    cx.simulate_keystrokes("up tab");
    assert_eq!(line(&editor, cx, 2), "app.each(row)");
    // The field of the snippet is selected.
    cx.simulate_input("x");
    assert_eq!(line(&editor, cx, 2), "app.each(x)");
}

#[gpui::test]
fn without_a_list_the_keys_do_what_they_always_do(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    at(&editor, cx, AFTER_DOT);
    cx.simulate_keystrokes("ctrl-space");
    cx.simulate_keystrokes("down enter");
    assert_eq!(line(&editor, cx, 2), "app.save");
    cx.simulate_keystrokes("enter");
    assert_eq!(line(&editor, cx, 3), "");
    // The list goes when the search is opened, and Enter there is the search's.
    at(&editor, cx, AFTER_DOT);
    cx.simulate_keystrokes("ctrl-space");
    assert!(!labels(&editor, cx).is_empty());
    cx.simulate_keystrokes("ctrl-f");
    let before = seen(&editor, cx).0;
    cx.simulate_input("app");
    cx.simulate_keystrokes("enter");
    assert_eq!(seen(&editor, cx).0, before);
    assert!(labels(&editor, cx).is_empty());
}

#[gpui::test]
fn a_candidate_is_taken_with_the_mouse(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    at(&editor, cx, AFTER_DOT);
    cx.simulate_keystrokes("ctrl-space");
    cx.run_until_parked();
    let caret = with(&editor, cx, |editor, window, cx| {
        use gpui::EntityInputHandler as _;
        editor
            .bounds_for_range(AFTER_DOT..AFTER_DOT, Default::default(), window, cx)
            .unwrap()
    });
    // The second row.
    let row = caret.bottom_left() + gpui::point(gpui::px(20.), gpui::px(36.));
    cx.simulate_click(row, Modifiers::default());
    assert_eq!(line(&editor, cx, 2), "app.save");
    cx.simulate_input("!");
    assert_eq!(line(&editor, cx, 2), "app.save!");
}

#[gpui::test]
fn f12_goes_to_the_declaration_or_tells_the_host(cx: &mut TestAppContext) {
    let (editor, heard, cx) = known(cx);
    at(&editor, cx, CALLED.start + 1);
    cx.simulate_keystrokes("f12");
    assert_eq!(seen(&editor, cx).2, DECLARED);
    let other = TEXT.encode_utf16().count() - 3;
    at(&editor, cx, other);
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("f12");
    let there = Location {
        document: "폼 B/공통".into(),
        range: 3..5,
        of: Some((7, Version(9))),
    };
    assert_eq!(*heard.borrow(), [EditorEvent::GoTo(there)]);
    assert_eq!(seen(&editor, cx).2, other..other);
}

#[gpui::test]
fn a_problem_after_hangul_and_an_emoji_is_underlined_where_it_is(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    let set = |cx: &mut VisualTestContext, version, id, range| {
        let found = [Diagnostic::new(range, Severity::Error, "없는 이름")];
        with(&editor, cx, |editor, _, cx| {
            editor.set_diagnostics(&key(), Version(version), id, &found, cx)
        })
    };
    let shown = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let state = editor.state.read(cx);
            let text = state.text().to_string();
            let found = state.diagnostics().unwrap().iter();
            found
                .map(|entry| text[entry.range.clone()].to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(set(cx, 0, 2, CALLED), Ok(()));
    assert_eq!(shown(cx), ["조회"]);
    // An older analysis, another version, and a place within the emoji.
    assert_eq!(set(cx, 0, 1, 0..1), Err(EditError::Stale));
    assert_eq!(set(cx, 1, 3, 0..1), Err(EditError::Stale));
    assert_eq!(
        set(cx, 0, 3, CALLED.start - 1..CALLED.end),
        Err(EditError::OutOfBounds)
    );
    assert_eq!(shown(cx), ["조회"]);
    cx.simulate_keystrokes("f8");
    assert_eq!(seen(&editor, cx).2, CALLED.start..CALLED.start);
    let message = with(&editor, cx, |editor, _, cx| {
        let shown = editor.state.read(cx).diagnostic_popover();
        shown.map(|entry| entry.diagnostic.message.to_string())
    });
    assert_eq!(message.as_deref(), Some("없는 이름"));
    // A letter that is taken back leaves the text, and so the finding.
    compose(&editor, cx, "ㅎ");
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(cx), ["조회"]);
    cx.simulate_input("x");
    assert!(shown(cx).is_empty());
    assert_eq!(set(cx, 1, 3, CALLED.start..CALLED.end + 1), Ok(()));
    assert_eq!(shown(cx), ["x조회"]);
}

#[gpui::test]
fn the_parameter_being_typed_and_the_word_at_the_caret_are_told(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    let help = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let help = editor.state.read(cx).signature_help();
            help.map(|help| {
                (
                    help.signatures[0].label.clone(),
                    help.signatures[0].active_parameter,
                )
            })
        })
    };
    let label = "조회(id, name)".to_string();
    at(&editor, cx, CALLED.end + 1);
    cx.simulate_keystrokes("ctrl-shift-space");
    assert_eq!(help(cx), Some((label.clone(), Some(0))));
    cx.simulate_input("1,");
    assert_eq!(help(cx), Some((label.clone(), Some(1))));
    cx.simulate_keystrokes("left");
    assert_eq!(help(cx), Some((label, Some(0))));
    cx.simulate_keystrokes("escape");
    assert_eq!(help(cx), None);

    at(&editor, cx, CALLED.start);
    cx.simulate_keystrokes("ctrl-k ctrl-i");
    let range = with(&editor, cx, |editor, _, cx| {
        let state = editor.state.read(cx);
        let text = state.text().to_string();
        state
            .hover_popover()
            .map(|shown| text[shown.symbol_range.clone()].to_string())
    });
    assert_eq!(range.as_deref(), Some("조회"));
}

/// Knows what `Known` does, and tells it only when it is let go.
#[derive(Default)]
struct Slow(std::cell::RefCell<Vec<futures::channel::oneshot::Sender<()>>>);

impl Slow {
    fn later<T: 'static>(&self, answer: Task<T>, cx: &mut App) -> Task<T> {
        let (to, wait) = futures::channel::oneshot::channel();
        self.0.borrow_mut().push(to);
        cx.spawn(async move |_| {
            _ = wait.await;
            answer.await
        })
    }

    fn let_go(&self, cx: &mut VisualTestContext) {
        for to in self.0.take() {
            _ = to.send(());
        }
        cx.run_until_parked();
    }
}

impl LanguageHost for Slow {
    fn completions(&self, request: Request, cx: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let answer = Known.completions(request, cx);
        self.later(answer, cx)
    }

    fn signature_help(&self, request: Request, cx: &mut App) -> Answer<SignatureHelp> {
        let answer = Known.signature_help(request, cx);
        self.later(answer, cx)
    }

    fn hover(&self, request: Request, cx: &mut App) -> Answer<Hover> {
        let answer = Known.hover(request, cx);
        self.later(answer, cx)
    }

    fn peek_definition(&self, request: Request, cx: &mut App) -> Answer<Peek> {
        let answer = Known.peek_definition(request, cx);
        self.later(answer, cx)
    }

    fn references(&self, request: Request, cx: &mut App) -> Answer<Vec<Reference>> {
        let answer = Known.references(request, cx);
        self.later(answer, cx)
    }

    fn definition(&self, request: Request, cx: &mut App) -> Answer<Location> {
        let answer = Known.definition(request, cx);
        self.later(answer, cx)
    }
}

fn slow(cx: &mut TestAppContext) -> (Entity<CodeEditor>, Rc<Slow>, &mut VisualTestContext) {
    let (editor, _, cx) = open(TEXT, false, cx);
    let host = Rc::new(Slow::default());
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx)
    });
    (editor, host, cx)
}

#[gpui::test]
fn another_caret_ends_the_list_and_the_wait_for_it(cx: &mut TestAppContext) {
    let (editor, host, cx) = slow(cx);
    let both = "app.\n\n😀조회\n(";
    for shown in [false, true] {
        at(&editor, cx, AFTER_DOT);
        cx.simulate_keystrokes("ctrl-space");
        if shown {
            host.let_go(cx);
            assert!(!labels(&editor, cx).is_empty());
        }
        cx.simulate_keystrokes("ctrl-alt-down");
        host.let_go(cx);
        assert!(labels(&editor, cx).is_empty(), "shown: {shown}");
        cx.simulate_keystrokes("enter");
        let text = seen(&editor, cx).0;
        assert!(text.contains(both), "shown: {shown}, {text:?}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(seen(&editor, cx).0, TEXT);
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn the_answers_of_a_host_that_was_replaced_are_dropped(cx: &mut TestAppContext) {
    let (editor, host, cx) = slow(cx);
    let hosts: [Option<Rc<dyn LanguageHost>>; 2] = [None, Some(Rc::new(Known))];
    for new in hosts {
        for keys in ["f12", "ctrl-k ctrl-i", "ctrl-shift-space"] {
            // Asked and not answered, and already shown.
            for shown in [false, true] {
                if shown && keys == "f12" {
                    continue;
                }
                with(&editor, cx, |editor, _, cx| {
                    editor.set_language_host(Some(host.clone()), cx)
                });
                let place = CALLED.end + if keys == "ctrl-shift-space" { 1 } else { 0 };
                at(&editor, cx, place);
                cx.simulate_keystrokes(keys);
                assert!(!host.0.borrow().is_empty(), "{keys}");
                if shown {
                    host.let_go(cx);
                }
                with(&editor, cx, |editor, _, cx| {
                    editor.set_language_host(new.clone(), cx)
                });
                host.let_go(cx);
                assert_eq!(seen(&editor, cx).2, place..place, "{keys}");
                let rest = with(&editor, cx, |editor, _, cx| {
                    let state = editor.state.read(cx);
                    (
                        state.hover_popover().is_some(),
                        state.signature_help().is_some(),
                    )
                });
                assert_eq!(rest, (false, false), "{keys}, shown: {shown}");
            }
        }
    }
}

#[gpui::test]
fn escape_ends_the_wait_for_the_list(cx: &mut TestAppContext) {
    let (editor, host, cx) = slow(cx);
    at(&editor, cx, AFTER_DOT);
    cx.simulate_keystrokes("ctrl-space");
    cx.simulate_keystrokes("escape");
    host.let_go(cx);
    assert!(labels(&editor, cx).is_empty());
    cx.simulate_keystrokes("enter");
    assert_eq!(line(&editor, cx, 3), "");
}

#[gpui::test]
fn a_message_goes_with_its_finding(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    let found = |message: &str| Diagnostic::new(CALLED, Severity::Error, message);
    let set = |cx: &mut VisualTestContext, id, found: &[Diagnostic]| {
        with(&editor, cx, |editor, _, cx| {
            editor.set_diagnostics(&key(), Version(0), id, found, cx)
        })
        .unwrap()
    };
    let message = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let shown = editor.state.read(cx).diagnostic_popover();
            shown.map(|entry| entry.diagnostic.message.to_string())
        })
    };
    set(cx, 1, &[found("하나")]);
    cx.simulate_keystrokes("f8");
    assert_eq!(message(cx).as_deref(), Some("하나"));
    // The same finding again: whoever reads it is not disturbed.
    set(cx, 2, &[found("하나")]);
    assert_eq!(message(cx).as_deref(), Some("하나"));
    set(cx, 3, &[found("둘")]);
    assert_eq!(message(cx), None);
    cx.simulate_keystrokes("f8");
    assert_eq!(message(cx).as_deref(), Some("둘"));
    set(cx, 4, &[]);
    assert_eq!(message(cx), None);
}

#[gpui::test]
fn a_list_out_of_sight_takes_no_keys(cx: &mut TestAppContext) {
    let (editor, _, cx) = known(cx);
    with(&editor, cx, |editor, _, cx| {
        editor.state.update(cx, |state, cx| {
            let end = state.text().len();
            state.set_selected_range(end..end, cx);
        });
    });
    cx.simulate_input(&"\n".repeat(200));
    at(&editor, cx, AFTER_DOT);
    cx.simulate_keystrokes("ctrl-space");
    assert!(!labels(&editor, cx).is_empty());
    with(&editor, cx, |editor, _, cx| {
        editor
            .state
            .update(cx, |state, cx| state.set_scroll_y_f64(-3000., cx))
    });
    cx.run_until_parked();
    let place = with(&editor, cx, |editor, window, cx| {
        use gpui::EntityInputHandler as _;
        editor.bounds_for_range(AFTER_DOT..AFTER_DOT, Default::default(), window, cx)
    });
    println!("place {place:?}");
    cx.simulate_keystrokes("enter");
    assert_eq!(line(&editor, cx, 2), "app.");
    assert_eq!(line(&editor, cx, 3), "");
}

/// The listed places and the framed pieces of the text.
fn references(
    editor: &Entity<CodeEditor>,
    cx: &mut VisualTestContext,
) -> Option<(usize, Vec<String>)> {
    cx.run_until_parked();
    with(editor, cx, |editor, _, cx| {
        let list = editor.references.as_ref()?;
        let text = editor.state.read(cx).text().to_string();
        let frames = list.frames.get_ranges(cx).into_iter();
        Some((
            list.found.len(),
            frames.map(|range| text[range].to_string()).collect(),
        ))
    })
}

#[gpui::test]
fn only_the_references_of_the_host_are_listed_and_framed(cx: &mut TestAppContext) {
    let (editor, heard, cx) = known(cx);
    at(&editor, cx, CALLED.start);
    cx.simulate_keystrokes("shift-f12");
    // The one that is not a place of the text is left out.
    assert_eq!(
        references(&editor, cx),
        Some((3, vec!["조회".into(), "조회".into()]))
    );
    // The keys are the list's, and not the text's.
    cx.simulate_keystrokes("up up up enter");
    assert_eq!(references(&editor, cx), None);
    assert_eq!(seen(&editor, cx), (TEXT.into(), 0, DECLARED));
    cx.simulate_keystrokes("shift-f12");
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("up enter");
    let there = Location {
        document: "폼 B/공통".into(),
        range: 3..5,
        of: Some((7, Version(9))),
    };
    assert_eq!(*heard.borrow(), [EditorEvent::GoTo(there)]);
    // Escape leaves the caret, and typing goes on in the text.
    cx.simulate_keystrokes("shift-f12");
    cx.simulate_keystrokes("down escape");
    assert_eq!(references(&editor, cx), None);
    cx.simulate_input("새");
    let text = seen(&editor, cx).0;
    assert!(text.contains("function 새(id"), "{text}");
    // Without a name there is nothing, and that is said.
    at(&editor, cx, 0);
    cx.simulate_keystrokes("shift-f12");
    assert_eq!(references(&editor, cx), Some((0, vec![])));
}

#[gpui::test]
fn references_go_with_the_text_the_caret_and_the_host(cx: &mut TestAppContext) {
    let (editor, host, cx) = slow(cx);
    at(&editor, cx, CALLED.start);
    // Asked, and then something else happens.
    for change in ["right", "x", "ctrl-f"] {
        cx.simulate_keystrokes("shift-f12");
        cx.simulate_keystrokes(change);
        host.let_go(cx);
        assert_eq!(references(&editor, cx), None, "{change}");
        cx.simulate_keystrokes("escape");
    }
    at(&editor, cx, DECLARED.start);
    let edit = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, window, cx| {
            let version = editor.snapshot(cx).unwrap().version;
            editor
                .edit(&key(), version, &[change(0..0, "\n")], window, cx)
                .unwrap();
        })
    };
    let replace = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            editor.set_language_host(None, cx)
        })
    };
    let acts: [&dyn Fn(&mut VisualTestContext); 2] = [&edit, &replace];
    for act in acts {
        cx.simulate_keystrokes("shift-f12");
        host.let_go(cx);
        assert!(references(&editor, cx).is_some());
        act(cx);
        assert_eq!(references(&editor, cx), None);
        let text = seen(&editor, cx).0;
        // The focus is back in the text.
        cx.simulate_input("!");
        assert_eq!(seen(&editor, cx).0.len(), text.len() + 1);
        cx.simulate_keystrokes("ctrl-z");
        let caret = with(&editor, cx, |editor, _, cx| {
            let text = editor.snapshot(cx).unwrap().text;
            text[..text.find("조회").unwrap()].encode_utf16().count()
        });
        at(&editor, cx, caret);
    }
}

/// The text of the pane from its caret on.
fn peeked(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    with(editor, cx, |editor, _, cx| {
        let state = editor.pane.as_ref()?.state.read(cx);
        Some(state.text().to_string()[state.cursor()..].to_string())
    })
}

#[gpui::test]
fn a_declaration_is_looked_at_without_going_there(cx: &mut TestAppContext) {
    let (editor, heard, cx) = known(cx);
    at(&editor, cx, CALLED.start);
    let before = seen(&editor, cx);
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("alt-f12");
    assert_eq!(peeked(&editor, cx).as_deref(), Some("조회() {}\n"));
    // It is only to be read, and the keys of the text do nothing in it or behind it.
    cx.simulate_input("x");
    cx.simulate_keystrokes("backspace alt-down ctrl-/ ctrl-shift-k ctrl-z f12 ctrl-space");
    assert!(peeked(&editor, cx).unwrap().contains("조회() {}\n"));
    cx.simulate_keystrokes("escape");
    assert_eq!(peeked(&editor, cx), None);
    assert_eq!(seen(&editor, cx), before);
    assert!(heard.borrow().is_empty());
    cx.simulate_input("새");
    assert!(seen(&editor, cx).0.contains("😀새조회("));
    cx.simulate_keystrokes("ctrl-z");
    // Enter goes there.
    cx.simulate_keystrokes("alt-f12");
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("enter");
    let there = Location {
        document: "폼 B/공통".into(),
        range: 12..14,
        of: Some((7, Version(9))),
    };
    assert_eq!(*heard.borrow(), [EditorEvent::GoTo(there)]);
    assert_eq!(seen(&editor, cx).0, TEXT);
    // A place that is none opens nothing.
    at(&editor, cx, TEXT.encode_utf16().count() - 3);
    cx.simulate_keystrokes("alt-f12");
    assert_eq!(peeked(&editor, cx), None);
}

#[gpui::test]
fn the_pane_goes_with_the_text_the_caret_and_the_host(cx: &mut TestAppContext) {
    let (editor, host, cx) = slow(cx);
    at(&editor, cx, CALLED.start);
    for change in ["right", "x"] {
        cx.simulate_keystrokes("alt-f12");
        cx.simulate_keystrokes(change);
        host.let_go(cx);
        assert_eq!(peeked(&editor, cx), None, "{change}");
    }
    at(&editor, cx, DECLARED.start);
    cx.simulate_keystrokes("alt-f12");
    host.let_go(cx);
    assert!(peeked(&editor, cx).is_some());
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(None, cx)
    });
    assert_eq!(peeked(&editor, cx), None);
    cx.simulate_input("!");
    assert!(seen(&editor, cx).0.contains("function !조회"));
}

/// Knows of one name in `LOCALS`: the function, and not the parameter, the word in the string and the one in the comment.
struct Scoped;

const LOCALS: &str = "function 값() {}\nfunction f(값) { return 값; }\n값(); // 값 😀 \"값\"\n";

impl LanguageHost for Scoped {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(vec![]))
    }

    fn references(&self, request: Request, _: &mut App) -> Answer<Vec<Reference>> {
        let place = |range: std::ops::Range<usize>| Reference {
            location: Location {
                document: request.key.id.clone(),
                range,
                of: None,
            },
            line: String::new(),
            line_number: 1,
            is_definition: false,
        };
        let call = LOCALS[..LOCALS.find("값();").unwrap()]
            .encode_utf16()
            .count();
        Task::ready(Ok(Some(vec![place(9..10), place(call..call + 1)])))
    }
}

#[gpui::test]
fn names_that_only_look_alike_are_no_references(cx: &mut TestAppContext) {
    let (editor, _, cx) = open(LOCALS, false, cx);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(Rc::new(Scoped)), cx)
    });
    at(&editor, cx, 9);
    cx.simulate_keystrokes("shift-f12");
    cx.run_until_parked();
    let frames = with(&editor, cx, |editor, _, cx| {
        let list = editor.references.as_ref().unwrap();
        assert_eq!(list.found.len(), 2);
        list.frames.get_ranges(cx)
    });
    let call = LOCALS.find("값();").unwrap();
    assert_eq!(frames, [9..12, call..call + 3]);
}
