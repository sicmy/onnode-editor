//! Comparisons and previews: cases that once went wrong.

use crate::{testing::*, *};
use gpui::{TestAppContext, VisualTestContext};
use std::rc::Rc;

/// Tab goes to the button that cancels, and Enter presses it.
#[gpui::test]
fn enter_on_the_cancel_button_of_a_preview(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("let a;\n", false, cx);
    let (set, source) = editor.update(cx, |editor, cx| {
        let documents = vec![DocumentChanges {
            key: editor.key().clone(),
            version: editor.version(),
            edits: vec![change(4..5, "b")],
        }];
        (ChangeSet { documents }, editor.snapshot(cx).unwrap())
    });
    let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = heard.clone();
    let preview = cx.update(|window, cx| {
        let preview = ChangePreview::new(set, &[source], window, cx).unwrap();
        cx.subscribe(&preview, move |_, event: &PreviewEvent, _| {
            log.borrow_mut().push(*event)
        })
        .detach();
        let shown = preview.clone();
        window.replace_root(cx, |window, cx| {
            gpui_component::Root::new(shown, window, cx)
        });
        gpui::Focusable::focus_handle(preview.read(cx), cx).focus(window, cx);
        preview
    });
    rest(cx);
    for count in 1..=4 {
        cx.update(|window, cx| {
            gpui::Focusable::focus_handle(preview.read(cx), cx).focus(window, cx)
        });
        cx.run_until_parked();
        for _ in 0..count {
            cx.simulate_keystrokes("tab");
        }
        heard.borrow_mut().clear();
        press("space", cx);
        let space = std::mem::take(&mut *heard.borrow_mut());
        press("enter", cx);
        let enter = heard.borrow().clone();
        if space == [PreviewEvent::Cancel] {
            assert_eq!(enter, [PreviewEvent::Cancel], "after {count} tabs");
        }
    }
}

/// Down and up, as a keyboard does it: a button is pressed when the key comes up.
fn press(key: &'static str, cx: &mut VisualTestContext) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_keystrokes(key);
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
}

/// Texts of a few lines that are alike, for there a comparison is hardest.
fn alike(next: &mut impl FnMut(usize) -> usize) -> String {
    let lines = ["한;\n", "a;\n", "  a;\n", "}\n", "\n", "  \n"];
    (0..next(9)).map(|_| lines[next(lines.len())]).collect()
}

fn numbers(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |count| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % count
    }
}

/// Whatever differs, and in whatever order it is put back, the original comes of it. The other pane goes along, and undo leads back.
#[gpui::test]
fn all_changes_put_back_make_the_original(cx: &mut TestAppContext) {
    let mut next = numbers(88172645463325252);
    for _ in 0..40 {
        let (original, modified) = (alike(&mut next), alike(&mut next));
        let (editor, _, cx) = open(&modified, false, cx);
        let shown = editor.clone();
        let diff = cx.update(|window, cx| {
            gpui::AppContext::new(cx, |cx| DiffEditor::new(&original, shown, window, cx))
        });
        rest(cx);
        let mut count = 0;
        loop {
            let all: Vec<_> =
                diff.read_with(cx, |diff, _| diff.changes().map(|one| one.0).collect());
            if all.is_empty() {
                break;
            }
            let id = all[next(all.len())];
            let done = diff.update_in(cx, |diff, window, cx| diff.restore_change(id, window, cx));
            assert!(done.is_ok(), "{original:?} {modified:?}");
            rest(cx);
            count += 1;
            assert!(count < 20, "{original:?} {modified:?}");
        }
        assert_eq!(text(&editor, cx), original, "from {modified:?}");
        for _ in 0..count {
            cx.simulate_keystrokes("ctrl-z");
        }
        assert_eq!(text(&editor, cx), modified);
    }
}

/// A host that gives the whole text anew gets that text, in both panes and with one undo.
#[gpui::test]
fn a_whole_text_anew_is_that_text(cx: &mut TestAppContext) {
    let mut next = numbers(1181783497276652981);
    for _ in 0..40 {
        let (before, after) = (alike(&mut next), alike(&mut next));
        let (split, editor, _, cx) =
            crate::split_tests::panes_as(Language::TypeScript, &before, cx);
        let set = editor.read_with(cx, |editor, _| ChangeSet {
            documents: vec![DocumentChanges {
                key: editor.key().clone(),
                version: editor.version(),
                edits: vec![change(0..before.encode_utf16().count(), &after)],
            }],
        });
        let editors = [editor.clone()];
        cx.update(|window, cx| apply_changes(&set, &editors, window, cx))
            .unwrap();
        cx.run_until_parked();
        let copy = crate::split_tests::copy(&split, cx);
        let shown = copy.read_with(cx, |state, _| state.text().to_string());
        assert_eq!((text(&editor, cx), shown), (after.clone(), after.clone()));
        if before != after {
            cx.simulate_keystrokes("ctrl-z");
        }
        let shown = copy.read_with(cx, |state, _| state.text().to_string());
        assert_eq!((text(&editor, cx), shown), (before.clone(), before));
    }
}
