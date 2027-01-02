//! The demonstrations: what a host has to get right around the editor.

use super::*;
use gpui::{EntityInputHandler as _, TestAppContext, VisualTestContext};
use gpui_component::Root;
use onnode_editor::{Completion, LanguageHost, Request};

fn desk(cx: &mut TestAppContext) -> (Entity<Desk>, &mut VisualTestContext) {
    desk_of(&[("A", "가"), ("B", "나")], cx)
}

fn desk_of<'a>(
    texts: &[(&str, &str)],
    cx: &'a mut TestAppContext,
) -> (Entity<Desk>, &'a mut VisualTestContext) {
    cx.update(init);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let desk = cx.new(|cx| Desk::new(texts, window, cx));
        made = Some(desk.clone());
        Root::new(desk, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (made.unwrap(), cx)
}

fn go(desk: &Entity<Desk>, cx: &mut VisualTestContext, to: usize) {
    desk.update_in(cx, |desk, window, cx| desk.go(to, window, cx));
    cx.run_until_parked();
}

fn answer(desk: &Entity<Desk>, cx: &mut VisualTestContext, stored: bool) {
    desk.update_in(cx, |desk, window, cx| desk.answer(0, stored, window, cx));
    cx.run_until_parked();
}

/// The document shown, what the server has of A, and whether A is modified.
fn seen(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> (usize, String, bool) {
    desk.read_with(cx, |desk, cx| {
        let sheet = &desk.sheets[0];
        (
            desk.shown,
            sheet.stored.clone(),
            sheet.editor.read(cx).is_modified(),
        )
    })
}

#[gpui::test]
fn what_is_typed_during_a_save_stays_a_change(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    cx.simulate_input("x");
    cx.simulate_keystrokes("ctrl-s");
    cx.simulate_input("y");
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (0, "x가".into(), true));
    let b = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
    let b = b.update_in(cx, |editor, _, cx| {
        (editor.snapshot(cx).unwrap(), editor.is_modified())
    });
    assert_eq!((b.0.text.as_str(), b.0.version.0, b.1), ("나", 0, false));
}

#[gpui::test]
fn a_document_is_left_only_when_its_last_letter_is_saved(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    cx.simulate_input("x");
    go(&desk, cx, 1);
    cx.simulate_input("y");
    answer(&desk, cx, true);
    // The first answer did not cover the y: a second save is under way.
    assert_eq!(seen(&desk, cx), (0, "x가".into(), true));
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (1, "xy가".into(), false));
    cx.simulate_input("z");
    assert_eq!(seen(&desk, cx).1, "xy가");
    // Back again: the caret and the history are still there.
    desk.update_in(cx, |desk, window, cx| desk.show(0, window, cx));
    cx.run_until_parked();
    let a = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    assert_eq!(a.read_with(cx, |editor, cx| editor.selection(cx)), 2..2);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(
        a.update_in(cx, |editor, _, cx| editor.snapshot(cx).unwrap().text),
        "가"
    );
}

#[gpui::test]
fn a_failed_save_keeps_the_document_and_can_be_tried_again(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    cx.simulate_input("x");
    go(&desk, cx, 1);
    answer(&desk, cx, false);
    assert_eq!(seen(&desk, cx), (0, "가".into(), true));
    go(&desk, cx, 1);
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (1, "x가".into(), false));
}

#[gpui::test]
fn saving_twice_saves_what_came_between(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    cx.simulate_input("x");
    cx.simulate_keystrokes("ctrl-s");
    cx.simulate_input("y");
    cx.simulate_keystrokes("ctrl-s");
    answer(&desk, cx, true);
    assert!(desk.read_with(cx, |desk, _| desk.is_saving(0)));
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (0, "xy가".into(), false));
    // A failure forgets the second request; the change stays.
    cx.simulate_input("z");
    cx.simulate_keystrokes("ctrl-s ctrl-s");
    answer(&desk, cx, false);
    assert!(!desk.read_with(cx, |desk, _| desk.is_saving(0)));
    assert_eq!(seen(&desk, cx), (0, "xy가".into(), true));
}

/// Who types Korean nearly always has a letter that is not finished, and a click at the button of the window does not end it.
#[gpui::test]
fn a_window_closed_with_an_unfinished_letter_saves_it(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "한", None, window, cx)
    });
    assert!(!desk.update_in(cx, |desk, window, cx| desk.may_close(window, cx)));
    assert!(desk.read_with(cx, |desk, _| desk.is_saving(0)));
    desk.update_in(cx, |desk, window, cx| desk.answer(0, true, window, cx));
    let stored = desk.read_with(&cx.cx, |desk, _| desk.sheets[0].stored.clone());
    assert_eq!(stored, "한가");
    assert!(cx.cx.windows().is_empty());
}

#[gpui::test]
fn the_window_stays_until_everything_is_saved(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    let close = |cx: &mut VisualTestContext| {
        desk.update_in(cx, |desk, window, cx| desk.may_close(window, cx))
    };
    assert!(close(cx));
    cx.simulate_input("x");
    assert!(!close(cx));
    answer(&desk, cx, false);
    assert_eq!((seen(&desk, cx).2, cx.windows().len()), (true, 1));
    assert!(!close(cx));
    cx.simulate_input("y");
    answer(&desk, cx, true);
    assert_eq!(cx.windows().len(), 1);
    desk.update_in(cx, |desk, window, cx| desk.answer(0, true, window, cx));
    assert_eq!(
        desk.read_with(&cx.cx, |desk, _| desk.sheets[0].stored.clone()),
        "xy가"
    );
    assert!(cx.cx.windows().is_empty());
}

fn text(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> String {
    let editor = desk.read_with(cx, |desk, _| desk.sheets[desk.shown].editor.clone());
    editor.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text)
}

fn pause(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(PAUSE * 2);
    cx.run_until_parked();
}

const FORM: &str = "// 조회 버튼 😀\r\nfunction onclick() {\r\n  \r\n  trim();\r\n}\r\n";
const COMMON: &str = "// 공통\r\nexport function trim() {}\r\n";

/// A day with the editor, except that no input method of Windows takes part.
#[gpui::test]
fn the_first_demonstration(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("조회 버튼", FORM), ("공통 함수", COMMON)], cx);
    let form = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    cx.simulate_keystrokes("end");
    for letter in ["주", "석"] {
        form.update_in(cx, |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, letter, None, window, cx);
            editor.replace_text_in_range(None, letter, window, cx);
        });
    }
    cx.simulate_keystrokes("down down end");
    cx.simulate_input("app.g");
    cx.simulate_keystrokes("enter");
    assert!(text(&desk, cx)
        .starts_with("// 조회 버튼 😀주석\nfunction onclick() {\n  app.grdList\n  trim();"));
    // A wrong name is found, and gone to.
    cx.simulate_keystrokes("backspace");
    pause(cx);
    cx.simulate_keystrokes("ctrl-home f8");
    let caret = form.read_with(cx, |editor, cx| editor.selection(cx));
    assert_eq!(caret, 41..41);
    cx.simulate_keystrokes("ctrl-right");
    cx.simulate_input("t");
    // The declaration is in the other document, so this one is saved first.
    // The list is up again, and would take the arrow.
    cx.simulate_keystrokes("escape down left left left f12");
    assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 0);
    answer(&desk, cx, true);
    assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 1);
    let common = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
    let found = common.read_with(cx, |editor, cx| editor.selection(cx));
    assert_eq!(found, 22..26);
    // Back, a last letter, saved at once, and away and back again.
    go(&desk, cx, 0);
    cx.simulate_input("끝");
    cx.simulate_keystrokes("ctrl-s");
    let last = (
        text(&desk, cx),
        form.read_with(cx, |editor, cx| editor.selection(cx)),
    );
    go(&desk, cx, 1);
    answer(&desk, cx, true);
    assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 1);
    go(&desk, cx, 0);
    let now = (
        text(&desk, cx),
        form.read_with(cx, |editor, cx| editor.selection(cx)),
    );
    assert_eq!(now, last);
    assert_eq!(seen(&desk, cx), (0, last.0, false));
}

#[gpui::test]
fn a_service_that_hangs_stops_nothing_else(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("조회 버튼", ""), ("공통 함수", COMMON)], cx);
    desk.read_with(cx, |desk, _| desk.service.hangs.set(true));
    cx.simulate_input("app.g");
    cx.simulate_keystrokes("ctrl-space f12 ctrl-shift-space ctrl-k ctrl-i");
    cx.simulate_input("x");
    assert_eq!(text(&desk, cx), "app.gx");
    cx.simulate_keystrokes("ctrl-s");
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (0, "app.gx".into(), false));
    cx.simulate_keystrokes("f5");
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.ran.clone().unwrap().text),
        "app.gx"
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&desk, cx), "");
    // It answers again, and the next letter gets its list.
    desk.read_with(cx, |desk, _| desk.service.hangs.set(false));
    cx.simulate_input("app.g");
    cx.simulate_keystrokes("tab");
    assert_eq!(text(&desk, cx), "app.grdList");
}

#[gpui::test]
fn a_late_answer_does_not_replace_a_newer_list(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("조회 버튼", "")], cx);
    cx.simulate_input("app");
    cx.simulate_keystrokes("ctrl-k ctrl-a");
    cx.simulate_input(".");
    let labels = |cx: &mut VisualTestContext| -> Vec<String> {
        desk.read_with(cx, |desk, cx| {
            let found = desk.sheets[0].editor.read(cx).completions().iter();
            found.map(|item| item.label.clone()).collect()
        })
    };
    assert!(labels(cx).is_empty());
    cx.simulate_input("g");
    assert_eq!(labels(cx), ["grdList"]);
    let note = |cx: &mut VisualTestContext| desk.read_with(cx, |desk, _| desk.note.clone());
    assert_eq!(note(cx), "The next completions will be late");
    cx.executor().advance_clock(LATE * 2);
    cx.run_until_parked();
    assert_eq!(note(cx), "The late completions were sent");
    assert_eq!(labels(cx), ["grdList"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(text(&desk, cx), "app.grdList");
}

#[gpui::test]
fn what_is_saved_can_be_read_from_outside(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    let folder = std::env::temp_dir().join(format!("onnode-stored-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    desk.update(cx, |desk, _| desk.folder = Some(folder.clone()));
    cx.simulate_input("x");
    cx.simulate_keystrokes("ctrl-s");
    answer(&desk, cx, true);
    let written = std::fs::read_to_string(folder.join("1.txt"));
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(written.unwrap(), "x가");
    // The folder is gone, so this is not saved.
    cx.simulate_input("y");
    cx.simulate_keystrokes("ctrl-s");
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (0, "x가".into(), true));
}

#[gpui::test]
fn a_change_elsewhere_during_the_preview_changes_no_document(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("조회 버튼", "trim(1);\n"), ("공통 함수", COMMON)], cx);
    go(&desk, cx, 1);
    let at = crate::place_of_byte(COMMON, COMMON.find("trim").unwrap()).unwrap();
    desk.update(cx, |desk, cx| {
        desk.sheets[1]
            .editor
            .update(cx, |editor, cx| editor.select(at..at, cx).unwrap())
    });
    cx.simulate_keystrokes("ctrl-k ctrl-m f4");
    cx.simulate_input("clean");
    cx.simulate_keystrokes("enter");
    assert!(desk.read_with(cx, |desk, _| desk.preview.is_some()));
    cx.simulate_keystrokes("ctrl-k ctrl-o enter");
    let texts = desk.update(cx, |desk, cx| {
        let editors = desk.editors().into_iter();
        let texts =
            editors.map(|one| one.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text));
        texts.collect::<Vec<_>>()
    });
    let common = crate::with_lf(COMMON);
    assert_eq!(texts, ["// 다른 곳\ntrim(1);\n", common.as_str()]);
    // It was tried, and the user is told.
    desk.read_with(cx, |desk, _| {
        assert_eq!(desk.note, "No document was changed");
        assert!(desk.preview.is_some());
    });
    cx.simulate_keystrokes("escape ctrl-k ctrl-m");
    let keys = cx.update(|_, cx| onnode_editor::keys(cx));
    assert!(keys.iter().all(|one| one.keys == one.defaults));
}

#[gpui::test]
fn nothing_runs_without_the_letter_being_composed(cx: &mut TestAppContext) {
    let (desk, cx) = desk(cx);
    let a = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    a.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "하", None, window, cx)
    });
    cx.simulate_keystrokes("f5");
    assert!(desk.read_with(cx, |desk, _| desk.ran.is_none()));
}

/// Where the selection of the shown document is.
fn caret(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    let editor = desk.read_with(cx, |desk, _| desk.sheets[desk.shown].editor.clone());
    editor.read_with(cx, |editor, cx| editor.selection(cx))
}

#[gpui::test]
fn f12_during_a_save_waits_for_the_last_letter(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("A", "trim"), ("공통 함수", COMMON)], cx);
    let shown = |cx: &mut VisualTestContext| desk.read_with(cx, |desk, _| desk.shown);
    cx.simulate_input(";");
    cx.simulate_keystrokes("ctrl-s");
    cx.simulate_input(";");
    cx.simulate_keystrokes("f12");
    assert_eq!(shown(cx), 0);
    // The first answer is about the text before the second letter.
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (0, ";trim".into(), true));
    // The second fails: nothing is left, and nothing is gone to later either.
    answer(&desk, cx, false);
    assert_eq!(seen(&desk, cx), (0, ";trim".into(), true));
    cx.simulate_keystrokes("ctrl-s");
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (0, ";;trim".into(), false));
    go(&desk, cx, 1);
    assert_eq!(caret(&desk, cx), 0..0);
    // Asked for again, it goes to the place.
    go(&desk, cx, 0);
    cx.simulate_input(";");
    cx.simulate_keystrokes("f12");
    answer(&desk, cx, false);
    cx.simulate_keystrokes("f12");
    answer(&desk, cx, true);
    assert_eq!(seen(&desk, cx), (1, ";;;trim".into(), false));
    assert_eq!(caret(&desk, cx), 22..26);
}

/// Hands every question on and notes whether the answer was there at once.
struct Watched(Rc<Service>, std::cell::Cell<Option<bool>>);

impl LanguageHost for Watched {
    fn completions(&self, request: Request, cx: &mut App) -> Task<Result<Vec<Completion>, String>> {
        let answer = self.0.completions(request, cx);
        self.1.set(Some(answer.is_ready()));
        answer
    }
}

#[gpui::test]
fn the_service_works_apart_from_the_typing(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("A", ""), ("B", "")], cx);
    let watched = desk.update(cx, |desk, cx| {
        let watched = Rc::new(Watched(desk.service.clone(), Default::default()));
        desk.sheets[0].editor.update(cx, |editor, cx| {
            editor.set_language_host(Some(watched.clone()), cx)
        });
        watched
    });
    cx.simulate_input("app.");
    assert_eq!(watched.1.get(), Some(false));
    let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    editor.read_with(cx, |editor, _| assert_eq!(editor.completions().len(), 4));
}

/// The document shown, its selection, and how high the caret is in the window.
fn place(desk: &Entity<Desk>, cx: &mut VisualTestContext) -> (usize, usize, Option<f32>) {
    cx.run_until_parked();
    let (shown, editor) = desk.read_with(cx, |desk, _| {
        (desk.shown, desk.sheets[desk.shown].editor.clone())
    });
    editor.update_in(cx, |editor, window, cx| {
        let at = editor.selection(cx).start;
        let bounds = editor.bounds_for_range(at..at, Default::default(), window, cx);
        (shown, at, bounds.map(|bounds| f32::from(bounds.top())))
    })
}

fn long(name: &str) -> String {
    let lines = (0..200).map(|line| format!("function {name}{line}() {{}}\n"));
    lines.collect()
}

fn line(desk: &Entity<Desk>, cx: &mut VisualTestContext, line: usize) {
    cx.simulate_keystrokes("ctrl-g");
    cx.simulate_input(&line.to_string());
    cx.simulate_keystrokes("enter");
    // So that the line is not where a jump would put it.
    cx.simulate_keystrokes("up up up up up up up up up up up up down");
    place(desk, cx);
}

fn there(desk: &Entity<Desk>, cx: &mut VisualTestContext, to: usize, name: &str) {
    desk.update_in(cx, |desk, window, cx| {
        let editor = desk.sheets[to].editor.clone();
        let text = editor.update(cx, |editor, cx| editor.snapshot(cx)).unwrap();
        let start = text.text.find(name).unwrap();
        let start = text.text[..start].encode_utf16().count();
        let place = Location {
            document: text.key.id.clone(),
            range: start..start,
            of: Some((text.key.generation, text.version)),
        };
        desk.go_to(place, window, cx)
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_way_back_goes_through_both_documents(cx: &mut TestAppContext) {
    let (a, b) = (long("가"), long("b"));
    let (desk, cx) = desk_of(&[("A", &a), ("B", &b)], cx);
    line(&desk, cx, 100);
    let a1 = place(&desk, cx);
    line(&desk, cx, 40);
    let a2 = place(&desk, cx);
    assert!(a1.2.is_some() && a2.2.is_some() && a1.1 != a2.1);
    there(&desk, cx, 1, "b150");
    line(&desk, cx, 90);
    let b1 = place(&desk, cx);
    line(&desk, cx, 10);
    let b2 = place(&desk, cx);
    // The jump of `line` came from b1, and that into the document from a2.
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx), b1);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx).0, 1);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx), a2);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx), a1);
    for _ in 0..4 {
        cx.simulate_keystrokes("alt-right");
    }
    assert_eq!(place(&desk, cx), b2);
    // A jump from the middle of the way ends what was ahead.
    for _ in 0..3 {
        cx.simulate_keystrokes("alt-left");
    }
    assert_eq!(place(&desk, cx), a2);
    cx.simulate_keystrokes("ctrl-shift-down");
    let next = place(&desk, cx);
    assert_ne!(next, a2);
    cx.simulate_keystrokes("alt-right");
    assert_eq!(place(&desk, cx), next);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx), a2);
}

#[gpui::test]
fn a_place_moves_with_its_text_or_goes(cx: &mut TestAppContext) {
    let text = long("가");
    let (desk, cx) = desk_of(&[("A", &text), ("B", "")], cx);
    line(&desk, cx, 100);
    let from = place(&desk, cx);
    there(&desk, cx, 0, "function 가0(");
    // The jump within the document is that of the host here, and no command. So it takes one.
    cx.simulate_keystrokes("ctrl-shift-down");
    cx.simulate_keystrokes("ctrl-home");
    cx.simulate_input("한😀\n\n");
    cx.simulate_keystrokes("alt-left alt-left");
    let now = place(&desk, cx);
    assert_eq!((now.1, now.2), (from.1 + 5, from.2));
    // Undo takes the lines away again, and forward and back is where it was.
    cx.simulate_keystrokes("ctrl-shift-down");
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(self::text(&desk, cx), text);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx), from);
    // With the text gone, the place is no more.
    cx.simulate_keystrokes("ctrl-shift-down");
    cx.simulate_keystrokes("ctrl-a delete");
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx).1, 0);
    assert!(desk.read_with(cx, |desk, _| desk.back.is_empty()));
}

#[gpui::test]
fn the_way_is_as_it_was_when_a_document_is_not_left(cx: &mut TestAppContext) {
    let (a, b) = (long("가"), long("b"));
    let (desk, cx) = desk_of(&[("A", &a), ("B", &b)], cx);
    there(&desk, cx, 1, "b150");
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx).0, 0);
    cx.simulate_input("x");
    for stored in [false, true] {
        cx.simulate_keystrokes("alt-right");
        assert_eq!(place(&desk, cx).0, 0);
        answer(&desk, cx, stored);
        assert_eq!(place(&desk, cx).0, stored as usize);
    }
    cx.simulate_keystrokes("alt-left");
    assert_eq!(place(&desk, cx).0, 0);
    // A place found in a text that has changed since is not gone to.
    let place_then = desk.read_with(cx, |_, _| Location {
        document: "B".into(),
        range: 3..3,
        of: Some((1, onnode_editor::Version(5))),
    });
    desk.update_in(cx, |desk, window, cx| desk.go_to(place_then, window, cx));
    assert_eq!(place(&desk, cx).0, 0);
    assert!(desk.read_with(cx, |desk, _| desk.note.contains("has changed")));
}

#[gpui::test]
fn references_lead_to_the_other_document(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("조회", "trim(1); // trim\n"), ("공통 함수", COMMON)], cx);
    cx.simulate_keystrokes("shift-f12");
    // The call here and the declaration there, and not the comment.
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    let shown = desk.read_with(cx, |desk, _| desk.shown);
    assert_eq!((shown, caret(&desk, cx)), (1, 22..26));
    cx.simulate_keystrokes("alt-left");
    assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 0);
}

#[gpui::test]
fn the_other_document_is_asked_about_as_it_was_left(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("A", "trim(1);"), ("공통 함수", COMMON)], cx);
    go(&desk, cx, 1);
    cx.simulate_input("한😀");
    desk.update_in(cx, |desk, window, cx| desk.go(0, window, cx));
    desk.update_in(cx, |desk, window, cx| desk.answer(1, true, window, cx));
    // At once, before the pause after which a text is analysed.
    cx.simulate_keystrokes("f12");
    assert_eq!(desk.read_with(cx, |desk, _| desk.shown), 1);
    assert_eq!(caret(&desk, cx), 25..29);
}

#[gpui::test]
fn a_jump_while_a_document_is_saved_stays_there(cx: &mut TestAppContext) {
    let (a, b) = (long("가"), long("b"));
    for ahead in [false, true] {
        let (desk, cx) = desk_of(&[("A", &a), ("B", &b)], cx);
        line(&desk, cx, 100);
        let first = place(&desk, cx);
        there(&desk, cx, 1, "b150");
        let mut other = 0;
        if ahead {
            // Forward to B from A, and so A is the one that is saved.
            cx.simulate_keystrokes("alt-left");
            other = 1;
        }
        cx.simulate_input("x");
        cx.simulate_keystrokes(if ahead { "alt-right" } else { "alt-left" });
        line(&desk, cx, 40);
        let here = place(&desk, cx);
        desk.update_in(cx, |desk, window, cx| desk.answer(here.0, true, window, cx));
        assert_eq!(place(&desk, cx), here);
        assert_eq!(here.0, 1 - other);
        // The way back begins with the last jump and still leads to the first document.
        cx.simulate_keystrokes("alt-left");
        assert_eq!(place(&desk, cx).0, 1 - other);
        cx.simulate_keystrokes("alt-left");
        if !ahead {
            assert_eq!(place(&desk, cx), first);
        }
    }
}

#[gpui::test]
fn a_failed_save_forgets_where_the_user_was_going(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("A", &long("가")), ("B", &long("b"))], cx);
    there(&desk, cx, 1, "b150");
    cx.simulate_input("x");
    cx.simulate_keystrokes("alt-left");
    desk.update_in(cx, |desk, window, cx| desk.answer(1, false, window, cx));
    assert!(desk.read_with(cx, |desk, _| desk.going.is_none()));
    // The window that waits to be closed is not kept open by what was asked before.
    cx.simulate_keystrokes("alt-left");
    desk.update_in(cx, |desk, window, cx| assert!(!desk.may_close(window, cx)));
    assert!(desk.read_with(cx, |desk, _| desk.going.is_none() && desk.leaving.is_some()));
}

#[gpui::test]
fn the_host_lays_out_and_mends(cx: &mut TestAppContext) {
    let messy = "function 가() {\ntrim(app.grd);  \n}\n";
    let (desk, cx) = desk_of(&[("A", messy), ("공통 함수", COMMON)], cx);
    cx.simulate_keystrokes("shift-alt-f");
    cx.run_until_parked();
    let laid = "function 가() {\n  trim(app.grd);\n}\n";
    assert_eq!(text(&desk, cx), laid);
    // The import, and then another name.
    cx.simulate_keystrokes("down home right right right");
    cx.simulate_keystrokes("ctrl-.");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let import = "import { trim } from \"공통 함수\";\n";
    assert_eq!(text(&desk, cx), format!("{import}{laid}"));
    cx.simulate_keystrokes("end left left");
    cx.simulate_keystrokes("ctrl-.");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let mended = laid.replace("app.grd", "app.grdList");
    assert_eq!(text(&desk, cx), format!("{import}{mended}"));
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
    assert_eq!(text(&desk, cx), messy);
    cx.simulate_keystrokes("ctrl-k ctrl-f");
    assert!(desk.read_with(cx, |desk, _| desk.note.contains("Select something")));
}

#[gpui::test]
fn the_way_back_right_after_an_edit_leads_to_the_text(cx: &mut TestAppContext) {
    let text = long("가");
    let (desk, cx) = desk_of(&[("A", &text), ("B", "")], cx);
    line(&desk, cx, 100);
    let from = place(&desk, cx).1;
    cx.simulate_keystrokes("ctrl-shift-down");
    desk.update_in(cx, |desk, window, cx| {
        let editor = desk.sheets[0].editor.clone();
        editor.update(cx, |editor, cx| {
            let text = editor.snapshot(cx).unwrap();
            let edit = onnode_editor::TextEdit {
                range: 0..0,
                text: "한\n".into(),
            };
            editor
                .edit(&text.key, text.version, &[edit], window, cx)
                .unwrap();
        });
        desk.travel(true, window, cx);
    });
    assert_eq!(place(&desk, cx).1, from + 2);
}

#[gpui::test]
fn a_name_is_changed_where_nothing_stands_against_it(cx: &mut TestAppContext) {
    let own = "let 값 = 1;\nlet b = '값';\nf(값);\n";
    let (desk, cx) = desk_of(&[("A", own), ("공통 함수", COMMON)], cx);
    cx.simulate_keystrokes("right right right right");
    for (name, expected) in [
        ("b", own.to_string()),
        ("1a", own.to_string()),
        (
            "금액",
            "let 금액 = 1;\nlet b = '값';\nf(금액);\n".to_string(),
        ),
    ] {
        cx.simulate_keystrokes("f2");
        cx.run_until_parked();
        cx.simulate_input(name);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert_eq!(text(&desk, cx), expected);
    }
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&desk, cx), own);
    // On a keyword.
    cx.simulate_keystrokes("ctrl-home f2");
    cx.run_until_parked();
    assert!(desk.read_with(cx, |desk, _| desk.note.contains("Rename")));
}

#[gpui::test]
fn a_name_is_changed_in_code_and_nowhere_else(cx: &mut TestAppContext) {
    let own = "let x = 1; /* x\nx */ const r = /x/; const s = `x${x}`; o = { x: 2 }; o.x;\n";
    let (desk, cx) = desk_of(&[("A", own), ("B", "`${y}`")], cx);
    let rename = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-home right right right right f2");
        cx.run_until_parked();
        cx.simulate_input("z");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
    };
    rename(cx);
    let changed = own.replace("let x", "let z").replace("${x}", "${z}");
    assert_eq!(text(&desk, cx), changed);

    // Used in the other document, and where another name would change the object too.
    for own in ["let y = 1;\n", "let x = 1; o = { x };\n"] {
        let (desk, cx) = desk_of(&[("A", own), ("B", "`${y}`")], cx);
        rename(cx);
        assert_eq!(text(&desk, cx), own);
    }
}

#[gpui::test]
fn a_name_is_changed_in_all_documents_or_in_none(cx: &mut TestAppContext) {
    let (own, other) = ("let 값 = 1;\n값;\n", "// 값\nf(값, '값');\n");
    let (desk, cx) = desk_of(&[("A", own), ("B", other), ("C", "c")], cx);
    let texts = |cx: &mut VisualTestContext| {
        desk.update(cx, |desk, cx| {
            let texts = desk.sheets.iter().map(|sheet| {
                let editor = sheet.editor.clone();
                editor.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text)
            });
            texts.collect::<Vec<_>>()
        })
    };
    let rename = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-home right right right right f2");
        cx.run_until_parked();
        cx.simulate_input("금액");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let preview = desk.read_with(cx, |desk, _| desk.preview.clone());
        preview.unwrap()
    };
    let preview = rename(cx);
    assert_eq!(texts(cx), [own, other, "c"]);
    cx.simulate_keystrokes("escape");
    assert!(desk.read_with(cx, |desk, _| desk.preview.is_none()));
    drop(preview);
    // The other document changes while the user looks.
    rename(cx);
    let b = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
    let put = |text: &str, cx: &mut VisualTestContext| {
        b.update_in(cx, |editor, window, cx| {
            editor.replace_text_in_range(None, text, window, cx)
        });
        cx.run_until_parked();
    };
    put("x", cx);
    cx.simulate_keystrokes("enter");
    let changed = format!("x{other}");
    assert_eq!(texts(cx), [own, changed.as_str(), "c"]);
    assert!(desk.read_with(cx, |desk, cx| {
        desk.preview
            .as_ref()
            .is_some_and(|preview| !preview.read(cx).can_apply())
    }));
    cx.simulate_keystrokes("enter escape");
    assert_eq!(texts(cx)[0], own);
    pause(cx);
    // Asked again, it is right.
    rename(cx);
    cx.simulate_keystrokes("enter");
    let changed = "x// 값\nf(금액, '값');\n";
    assert_eq!(texts(cx), ["let 금액 = 1;\n금액;\n", changed, "c"]);
    assert!(desk.read_with(cx, |desk, _| desk.preview.is_none()));
    // The window closes only when the other document is saved too.
    let close = |cx: &mut VisualTestContext| {
        desk.update_in(cx, |desk, window, cx| desk.may_close(window, cx))
    };
    assert!(!close(cx));
    answer(&desk, cx, true);
    assert!(desk.read_with(cx, |desk, _| desk.is_saving(1)));
    desk.update_in(cx, |desk, window, cx| desk.answer(1, false, window, cx));
    let stored =
        |cx: &mut VisualTestContext| desk.read_with(cx, |desk, _| desk.sheets[1].stored.clone());
    assert_eq!(stored(cx), other);
    assert!(!close(cx));
    assert!(desk.read_with(cx, |desk, _| !desk.is_saving(0) && desk.is_saving(1)));
    desk.update_in(cx, |desk, _, cx| desk.stay(cx));
    desk.update_in(cx, |desk, window, cx| desk.answer(1, true, window, cx));
    assert_eq!(stored(cx), changed);
    assert!(close(cx));
}

#[gpui::test]
fn statements_become_a_function_here_or_elsewhere(cx: &mut TestAppContext) {
    let own = "function 가() {\n  app.trace('$1');\n}\n";
    let extract = |choice: &str, cx: &mut TestAppContext| {
        let (desk, cx) = desk_of(&[("A", own), ("공통 함수", COMMON)], cx);
        cx.simulate_keystrokes("down home shift-end ctrl-.");
        cx.run_until_parked();
        cx.simulate_keystrokes(choice);
        cx.run_until_parked();
        assert_eq!(text(&desk, cx), own);
        assert!(desk.read_with(cx, |desk, _| desk.preview.is_some()));
        cx.simulate_keystrokes("enter");
        let other = desk.read_with(cx, |desk, _| desk.sheets[1].editor.clone());
        let other = other.update(cx, |editor, cx| editor.snapshot(cx).unwrap().text);
        let own = text(&desk, cx);
        cx.simulate_keystrokes("ctrl-z");
        (own, other, text(&desk, cx))
    };
    let called = "function 가() {\n  newFunction();\n}\n";
    let made = "function newFunction() {\n  app.trace('$1');\n}\n";
    let common = COMMON.replace('\r', "");
    let here = extract("enter", cx);
    assert_eq!(
        here,
        (format!("{called}\n{made}"), common.clone(), own.into())
    );
    let there = extract("down enter", cx);
    let import = "import { newFunction } from \"공통 함수\";\n";
    let moved = format!("{common}\nexport {made}");
    assert_eq!(there, (format!("{import}{called}"), moved, own.into()));
}

#[gpui::test]
fn a_change_since_the_last_save_is_put_back(cx: &mut TestAppContext) {
    let own = "하나\n둘\n셋\n";
    let (desk, cx) = desk_of(&[("A", own), ("B", "")], cx);
    cx.simulate_input("1");
    cx.simulate_keystrokes("ctrl-end");
    cx.simulate_input("3");
    cx.simulate_keystrokes("ctrl-k ctrl-d");
    let wait = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
    };
    wait(cx);
    cx.simulate_keystrokes("f7 ctrl-alt-z");
    assert_eq!(text(&desk, cx), "하나\n둘\n셋\n3");
    // After a save there is nothing to put back.
    cx.simulate_keystrokes("ctrl-s");
    answer(&desk, cx, true);
    wait(cx);
    cx.simulate_keystrokes("f7 ctrl-alt-z");
    assert_eq!(text(&desk, cx), "하나\n둘\n셋\n3");
    cx.simulate_keystrokes("ctrl-k ctrl-d");
    assert!(desk.read_with(cx, |desk, _| desk.diff.is_none()));
    cx.simulate_input("4");
    assert_eq!(text(&desk, cx), "하나\n4둘\n셋\n3");
}

#[gpui::test]
fn the_keys_of_the_host_and_the_editor_go_together(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("A", "")], cx);
    let set = |cx: &mut VisualTestContext, keys: &str| {
        let settings = [("rename".to_string(), vec![keys.to_string()])];
        cx.update(|_, cx| onnode_editor::set_keys(settings.into(), &[CONTEXT], cx))
    };
    assert_eq!(set(cx, "f2"), Ok(()));
    assert!(set(cx, "ctrl-s").is_err());
    assert!(set(cx, "ctrl-k").is_err());
    cx.simulate_keystrokes("ctrl-= ctrl-= ctrl--");
    let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    let size = editor.read_with(cx, |editor, _| editor.font().size);
    let own = cx.update(|_, cx| f32::from(cx.theme().mono_font_size));
    assert_eq!(size, Some(own + 1.));
    let is_dark = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().mode.is_dark());
    let before = is_dark(cx);
    cx.simulate_keystrokes("ctrl-k ctrl-t");
    assert_ne!(is_dark(cx), before);
}

#[gpui::test]
fn a_script_in_a_page_is_edited_in_two_panes(cx: &mut TestAppContext) {
    let page = "<p>app.x 😀</p>\n<script>\n  app.g\n</script>\n<style>\n  .a { co }\n</style>\n";
    let (desk, cx) = desk_of(&[("화면.html", page), ("B", COMMON)], cx);
    let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    let place = |piece: &str| {
        let end = page.find(piece).unwrap() + piece.len();
        page[..end].encode_utf16().count()
    };
    let labels = |cx: &mut VisualTestContext| -> Vec<String> {
        editor.read_with(cx, |editor, _| {
            let found = editor.completions().iter();
            found.map(|item| item.label.clone()).collect()
        })
    };
    let ask = |at: usize, cx: &mut VisualTestContext| {
        editor.update(cx, |editor, cx| {
            editor.select(at..at, cx).unwrap();
            editor.ask_completions(cx);
        });
        cx.run_until_parked();
    };
    ask(place("app.x"), cx);
    assert!(labels(cx).is_empty());
    ask(place("co"), cx);
    assert_eq!(labels(cx), ["color"]);
    cx.simulate_keystrokes("escape ctrl-\\");
    ask(place("app.g"), cx);
    assert_eq!(labels(cx), ["grdList"]);
    cx.simulate_keystrokes("enter");
    let done = page.replace("app.g", "app.grdList");
    assert_eq!(text(&desk, cx), done);
    cx.simulate_input("x");
    pause(cx);
    // The wrong name in the script is found, and the same in the page is none.
    cx.simulate_keystrokes("ctrl-home f8");
    let caret = editor.read_with(cx, |editor, cx| editor.selection(cx).start);
    assert_eq!(caret, place("app.g") - 1);
    cx.simulate_keystrokes("f8");
    let caret = editor.read_with(cx, |editor, cx| editor.selection(cx).start);
    assert_eq!(caret, place("app.g") - 1);
    cx.simulate_keystrokes("shift-f6 ctrl-z ctrl-z");
    assert_eq!(text(&desk, cx), page);
    // A proposal in the script, a word of it taken, and the rest dropped: both panes have the word alone.
    let at = place("app.g");
    editor.update(cx, |editor, cx| editor.select(at..at, cx).unwrap());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("return");
    pause(cx);
    let left = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.proposal().map(String::from))
    };
    assert_eq!(left(cx).as_deref(), Some(" app.dsOrder.count > 0;"));
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    assert_eq!(left(cx).as_deref(), Some(".dsOrder.count > 0;"));
    cx.simulate_keystrokes("escape shift-f6");
    assert_eq!(left(cx), None);
    assert_eq!(
        text(&desk, cx),
        page.replace("app.g", "app.g\n  return app")
    );
}

#[gpui::test]
fn the_type_that_is_wanted_comes_first(cx: &mut TestAppContext) {
    let (desk, cx) = desk_of(&[("A", ""), ("B", "")], cx);
    let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
    for (kind, first) in [
        ("Dataset", "dsOrder"),
        ("Grid", "grdList"),
        ("Form", "화면"),
    ] {
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(&format!("let a: {kind} = app."));
        cx.run_until_parked();
        let labels = editor.read_with(cx, |editor, _| {
            let found = editor.completions().iter();
            found.map(|item| item.label.clone()).collect::<Vec<_>>()
        });
        assert_eq!((labels.len(), labels[0].as_str()), (4, first));
        cx.simulate_keystrokes("enter");
        assert_eq!(text(&desk, cx), format!("let a: {kind} = app.{first}"));
    }
}

#[gpui::test]
fn a_program_stops_at_the_breakpoints(cx: &mut TestAppContext) {
    let code = "const a = 1;\nfunction f() {\n  f();\n}\n\nf();";
    let (desk, cx) = desk_of(&[("A", code)], cx);
    let lines = |desk: &Entity<Desk>, cx: &mut VisualTestContext| {
        let editor = desk.read_with(cx, |desk, _| desk.sheets[0].editor.clone());
        editor.update(cx, |editor, cx| {
            let all = editor.breakpoints(cx);
            let lines: Vec<_> = all.into_iter().map(|one| (one.line, one.state)).collect();
            (lines, editor.running_line(cx))
        })
    };
    use BreakpointState::*;
    cx.simulate_keystrokes("down down f9 down down f9 down f9");
    let all = vec![(2, Set), (4, Unverified), (5, Set)];
    assert_eq!(lines(&desk, cx), (all.clone(), None));
    for stopped in [Some(2), Some(5), None, Some(2)] {
        cx.simulate_keystrokes("ctrl-f5");
        assert_eq!(lines(&desk, cx), (all.clone(), stopped));
    }
    cx.simulate_keystrokes("shift-f5 f9");
    assert_eq!(lines(&desk, cx), (all[..2].to_vec(), None));
    // What is said of the function around the caret.
    pause(cx);
    cx.simulate_keystrokes("up up up ctrl-k ctrl-l enter");
    let note = desk.read_with(cx, |desk, _| desk.note.clone());
    assert_eq!(note, "Lens: f 2 references");
}
