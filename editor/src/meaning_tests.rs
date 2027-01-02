//! Hints and colours by meaning, from the text to the answer and what is left of it after an edit.

use crate::{testing::*, *};
use gpui::{App, Entity, Task, TestAppContext, VisualTestContext};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const TEXT: &str = "😀 let 값 = 조회(1);\n값;\n";

/// It finds its answers in the text, so that they fit every version.
#[derive(Default)]
struct Knowing {
    asked: Cell<usize>,
    /// Which of its answers are wrong, late or missing.
    fails: RefCell<&'static str>,
}

fn all(text: &str, word: &str) -> Vec<Utf16Range> {
    let at = |byte: usize| text[..byte].encode_utf16().count();
    let found = text.match_indices(word);
    found
        .map(|(byte, _)| at(byte)..at(byte + word.len()))
        .collect()
}

impl Knowing {
    fn answer<T: 'static>(&self, found: Vec<T>, wrong: T, cx: &mut App) -> Answer<Vec<T>> {
        match *self.fails.borrow() {
            "wrong" => Task::ready(Ok(Some(found.into_iter().chain([wrong]).collect()))),
            "error" => Task::ready(Err("고장".into())),
            "nothing" => Task::ready(Ok(None)),
            "hangs" => cx.spawn(async |_| std::future::pending().await),
            "slow" => {
                let timer = cx.background_executor().timer(Duration::from_secs(1));
                cx.spawn(async move |_| {
                    timer.await;
                    Ok(Some(found))
                })
            }
            _ => Task::ready(Ok(Some(found))),
        }
    }
}

impl LanguageHost for Knowing {
    fn completions(&self, _: Request, _: &mut App) -> Task<Result<Vec<Completion>, String>> {
        Task::ready(Ok(vec![]))
    }

    fn hints(&self, request: Request, cx: &mut App) -> Answer<Vec<Hint>> {
        let text = request.text();
        let hint = |at, label: &str, kind| Hint {
            at,
            label: label.into(),
            kind,
        };
        let names = all(&text, "값 =").into_iter();
        let names = names.map(|name| hint(name.start + 1, ": number", HintKind::Type));
        let calls = all(&text, "조회(").into_iter();
        let calls = calls.map(|call| hint(call.end, "id:", HintKind::Parameter));
        let wrong = hint(1, "?", HintKind::Type);
        self.answer(names.chain(calls).collect(), wrong, cx)
    }

    fn tokens(&self, request: Request, cx: &mut App) -> Answer<Vec<Token>> {
        self.asked.set(self.asked.get() + 1);
        let text = request.text();
        let token = |range, kind| Token { range, kind };
        let names = all(&text, "값").into_iter();
        let calls = all(&text, "조회").into_iter();
        // Not in the order of the text.
        let calls = calls.map(|range| token(range, TokenKind::Function));
        let names = names.map(|range| token(range, TokenKind::Property));
        let wrong = token(0..1, TokenKind::Type);
        self.answer(calls.chain(names).collect(), wrong, cx)
    }
}

fn knowing<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<CodeEditor>,
    Heard,
    Rc<Knowing>,
    &'a mut VisualTestContext,
) {
    let (editor, heard, cx) = open(text, false, cx);
    let host = Rc::new(Knowing::default());
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(Some(host.clone()), cx)
    });
    (editor, heard, host, cx)
}

fn wait(cx: &mut VisualTestContext, milliseconds: u64) {
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_millis(milliseconds));
    cx.run_until_parked();
}

/// The words that have a colour.
fn coloured(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext) -> Vec<String> {
    with(editor, cx, |editor, _, cx| {
        let text = editor.state.read(cx).text().to_string();
        let Some(colours) = &editor.meaning.colours else {
            return vec![];
        };
        let ranges = colours.get_ranges(cx).into_iter();
        ranges.map(|range| text[range].to_string()).collect()
    })
}

/// How far right a place in UTF-16 units is drawn. A hint before it takes room.
fn left(editor: &Entity<CodeEditor>, cx: &mut VisualTestContext, at: usize) -> f32 {
    use gpui::EntityInputHandler as _;
    with(editor, cx, |editor, window, cx| {
        let bounds = editor.bounds_for_range(at..at, Default::default(), window, cx);
        bounds.unwrap().left().into()
    })
}

#[gpui::test]
fn hints_take_room_and_are_no_text(cx: &mut TestAppContext) {
    let (editor, heard, _, cx) = knowing(TEXT, cx);
    cx.run_until_parked();
    let end = 17;
    let plain = left(&editor, cx, end);
    heard.borrow_mut().clear();
    wait(cx, 150);
    let hinted = left(&editor, cx, end);
    assert!(hinted > plain + 20., "{plain} {hinted}");
    // The text, its version and its history know nothing of them.
    assert_eq!(seen(&editor, cx), (TEXT.into(), 0, 0..0));
    assert!(heard.borrow().is_empty());
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(TEXT));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen(&editor, cx).0, TEXT);
    // Off and on again.
    with(&editor, cx, |editor, _, cx| editor.set_hints(false, cx));
    wait(cx, 150);
    assert_eq!(left(&editor, cx, end), plain);
    assert_eq!(coloured(&editor, cx).len(), 3);
    with(&editor, cx, |editor, _, cx| editor.set_hints(true, cx));
    wait(cx, 150);
    assert_eq!(left(&editor, cx, end), hinted);
}

#[gpui::test]
fn colours_stay_at_their_words(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = knowing(TEXT, cx);
    wait(cx, 150);
    let words = ["값", "조회", "값"];
    assert_eq!(coloured(&editor, cx), words);
    // At once after an edit, and while the answer is waited for.
    *host.fails.borrow_mut() = "slow";
    cx.simulate_input("x\n값");
    assert_eq!(coloured(&editor, cx), words);
    wait(cx, 150);
    assert_eq!(coloured(&editor, cx), words);
    wait(cx, 1000);
    assert_eq!(coloured(&editor, cx), ["값", "값", "조회", "값"]);
    // An answer about an earlier text comes too late.
    wait(cx, 150);
    cx.simulate_input(" ");
    wait(cx, 150);
    cx.simulate_input("값");
    wait(cx, 950);
    assert_eq!(coloured(&editor, cx).len(), 4);
    wait(cx, 1100);
    assert_eq!(coloured(&editor, cx).len(), 5);
}

#[gpui::test]
fn without_a_sound_answer_nothing_is_left(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = knowing(TEXT, cx);
    let plain = left(&editor, cx, 17);
    for fails in ["wrong", "error", "nothing", "hangs"] {
        *host.fails.borrow_mut() = "";
        cx.simulate_input(" ");
        wait(cx, 150);
        assert_eq!(coloured(&editor, cx).len(), 3, "{fails}");
        *host.fails.borrow_mut() = fails;
        cx.simulate_keystrokes("backspace");
        wait(cx, 150);
        wait(cx, 5000);
        assert_eq!(coloured(&editor, cx), [""; 0], "{fails}");
        assert_eq!(left(&editor, cx, 17), plain, "{fails}");
    }
    // Without a host too.
    *host.fails.borrow_mut() = "";
    cx.simulate_input(" ");
    wait(cx, 150);
    assert_eq!(coloured(&editor, cx).len(), 3);
    with(&editor, cx, |editor, _, cx| {
        editor.set_language_host(None, cx)
    });
    wait(cx, 150);
    assert_eq!(coloured(&editor, cx), [""; 0]);
}

#[gpui::test]
fn a_letter_asks_when_it_is_finished(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = knowing(TEXT, cx);
    wait(cx, 150);
    let asked = host.asked.get();
    compose(&editor, cx, "ㄱ");
    wait(cx, 150);
    compose(&editor, cx, "값");
    wait(cx, 150);
    assert_eq!(host.asked.get(), asked);
    assert_eq!(coloured(&editor, cx).len(), 3);
    finish(&editor, cx, "값");
    wait(cx, 150);
    assert_eq!(coloured(&editor, cx).len(), 4);
    // Cancelled, the text is the one before.
    compose(&editor, cx, "ㄱ");
    wait(cx, 150);
    cx.simulate_keystrokes("escape");
    wait(cx, 150);
    assert_eq!(coloured(&editor, cx).len(), 4);
}

#[gpui::test]
fn another_text_and_another_theme_ask_anew(cx: &mut TestAppContext) {
    let (editor, _, host, cx) = knowing(TEXT, cx);
    wait(cx, 150);
    with(&editor, cx, |editor, window, cx| {
        let mut key = key();
        key.generation = 2;
        let document = Document {
            key,
            text: "값".into(),
            language: Language::TypeScript,
            read_only: true,
        };
        editor.reload(document, window, cx).unwrap()
    });
    wait(cx, 150);
    assert_eq!(coloured(&editor, cx), ["값"]);
    let asked = host.asked.get();
    cx.update(|window, cx| {
        gpui_component::Theme::change(gpui_component::ThemeMode::Dark, Some(window), cx)
    });
    wait(cx, 150);
    assert_eq!(host.asked.get(), asked + 1);
}

#[gpui::test]
fn the_other_pane_shows_the_same_and_nobody_asks_twice(cx: &mut TestAppContext) {
    use gpui::AppContext as _;
    let (editor, _, host, cx) = knowing(TEXT, cx);
    wait(cx, 150);
    let split = cx.update(|window, cx| {
        let editor = editor.clone();
        let split = cx.new(|cx| {
            let mut split = SplitEditor::new(editor, window, cx);
            split.split(SplitDirection::LeftRight, window, cx);
            split
        });
        let shown = split.clone();
        window.replace_root(cx, |window, cx| {
            gpui_component::Root::new(shown, window, cx)
        });
        split
    });
    wait(cx, 150);
    let words = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, _, cx| {
            let copy = editor.copy.as_ref().unwrap();
            let text = copy.state.read(cx).text().to_string();
            let ranges = copy.colours.as_ref().unwrap().get_ranges(cx).into_iter();
            ranges
                .map(|range| text[range].to_string())
                .collect::<Vec<_>>()
        })
    };
    let end = |cx: &mut VisualTestContext| -> f32 {
        let copy = split.read_with(cx, |split, cx| split.copy(cx).unwrap());
        copy.read_with(cx, |state, _| {
            let text = state.text().to_string();
            let (at, start) = (text.find(';').unwrap(), state.range_to_bounds(&(0..0)));
            let place = state.range_to_bounds(&(at..at)).unwrap();
            (place.left() - start.unwrap().left()).into()
        })
    };
    assert_eq!(words(cx), coloured(&editor, cx));
    assert_eq!(words(cx).len(), 3);
    // The library waits a moment before it asks for the hints, in either pane.
    wait(cx, 150);
    let (hinted, asked) = (end(cx), host.asked.get());
    cx.simulate_input("값 ");
    wait(cx, 150);
    assert_eq!(host.asked.get(), asked + 1);
    assert_eq!(words(cx), coloured(&editor, cx));
    assert_eq!(words(cx).len(), 4);
    cx.simulate_keystrokes("ctrl-z");
    with(&editor, cx, |editor, _, cx| editor.set_hints(false, cx));
    wait(cx, 150);
    wait(cx, 150);
    assert!(end(cx) < hinted - 20.);
}
