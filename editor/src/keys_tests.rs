//! Other keys for the commands, and the work that is to be done without a mouse.

use crate::{testing::*, *};
use gpui::{AppContext as _, Focusable as _, KeyBinding, TestAppContext, actions, px};
use gpui_component::input::{Cut, DeleteLine};

actions!(host, [HostSave, HostOther]);

fn settings(all: &[(&str, &[&str])]) -> KeySettings {
    let own = |keys: &[&str]| keys.iter().map(|keys| keys.to_string()).collect();
    all.iter()
        .map(|(command, keys)| (command.to_string(), own(keys)))
        .collect()
}

#[gpui::test]
fn the_keys_of_the_editor_do_not_stand_against_each_other(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        assert_eq!(set_keys(KeySettings::new(), &[], cx), Ok(()));
        let mut names: Vec<_> = keys(cx).iter().map(|keys| keys.command).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    });
}

#[gpui::test]
fn a_command_gets_other_keys_and_its_own_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb\nc", false, cx);
    let count = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| cx.key_bindings().borrow().bindings().len())
    };
    let before = count(cx);
    let text = |cx: &mut gpui::VisualTestContext| seen(&editor, cx).0;
    for _ in 0..3 {
        let other = settings(&[
            ("delete-line", &["ctrl-k ctrl-d", "f5"]),
            ("move-line-down", &[]),
        ]);
        cx.update(|_, cx| set_keys(other, &[], cx)).unwrap();
        assert_eq!(count(cx), before);
    }
    cx.simulate_keystrokes("ctrl-shift-k alt-down");
    assert_eq!(text(cx), "a\nb\nc");
    cx.simulate_keystrokes("ctrl-k ctrl-d");
    assert_eq!(text(cx), "b\nc");
    cx.simulate_keystrokes("f5");
    assert_eq!(text(cx), "c");
    let own = |cx: &mut gpui::VisualTestContext| {
        let all = cx.update(|_, cx| keys(cx));
        let found = all.into_iter().find(|keys| keys.command == "delete-line");
        found.unwrap()
    };
    assert_eq!(own(cx).keys, ["ctrl-k ctrl-d", "f5"]);
    assert_eq!(own(cx).defaults, ["ctrl-shift-k"]);
    cx.update(|_, cx| set_keys(KeySettings::new(), &[], cx))
        .unwrap();
    assert_eq!(own(cx).keys, ["ctrl-shift-k"]);
    cx.simulate_keystrokes("ctrl-z f5");
    assert_eq!(text(cx), "b\nc");
    // The library's own use of the keys does not come before this one.
    cx.simulate_keystrokes("alt-down");
    assert_eq!(text(cx), "c\nb");
    cx.simulate_keystrokes("ctrl-shift-k");
    assert_eq!(text(cx), "c");
}

#[gpui::test]
fn what_stands_against_keys_is_told_and_nothing_changed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-s", HostSave, Some("Host")),
            KeyBinding::new("f6", HostSave, None),
            KeyBinding::new("f10", HostSave, Some("Elsewhere")),
        ]);
        let before = keys(cx);
        let mut problem = |command: &'static str, keys: &str| {
            let given = settings(&[(command, &[keys])]);
            let problems = set_keys(given, &["Host"], cx).unwrap_err();
            assert!(!problems.is_empty());
            problems[0].to_string()
        };
        assert!(problem("no-such", "f5").contains("no such command"));
        for keys in ["", "  ", "ctrl-", "ctrl-k  ctrl-", "ctrl-entr", "f99"] {
            assert!(problem("rename", keys).ends_with("are no keys"), "{keys}");
        }
        for keys in ["a", "shift-a", "space"] {
            assert!(
                problem("rename", keys).ends_with("writes a letter"),
                "{keys}"
            );
        }
        // Another command, the beginning of a chord, the library, the search, and the host.
        assert!(problem("find-next", "f2").ends_with("belongs to find-next"));
        assert!(problem("go-to-line", "ctrl-k").contains("belongs to"));
        assert!(problem("rename", "f8 f3").contains("belongs to"));
        assert!(problem("rename", "ctrl-z").ends_with("Undo"));
        assert!(problem("rename", "alt-r").ends_with("ToggleSearchRegex"));
        assert!(problem("rename", "ctrl-s").ends_with("HostSave"));
        assert!(problem("rename", "f6").ends_with("HostSave"));
        let two = settings(&[("rename", &["f5"]), ("fold", &["ctrl-z"])]);
        assert!(set_keys(two, &[], cx).is_err());
        assert_eq!(keys(cx), before);
        // Not where the text is.
        assert_eq!(
            set_keys(settings(&[("rename", &["f10"])]), &["Host"], cx),
            Ok(())
        );
        // Two that change places.
        let swapped = settings(&[("rename", &["f3"]), ("find-next", &["f2"])]);
        assert_eq!(set_keys(swapped, &[], cx), Ok(()));
    });
}

#[gpui::test]
fn the_host_keeps_its_keys(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    let saves = std::rc::Rc::new(std::cell::Cell::new(0));
    cx.update(|_, cx| {
        let saves = saves.clone();
        cx.on_action(move |_: &HostSave, _| saves.set(saves.get() + 1));
        cx.bind_keys([KeyBinding::new("ctrl-s", HostSave, None)]);
        set_keys(settings(&[("rename", &["f5"])]), &[], cx).unwrap();
    });
    cx.simulate_keystrokes("ctrl-s");
    assert_eq!(saves.get(), 1);
    cx.simulate_keystrokes("ctrl-a delete");
    assert_eq!(seen(&editor, cx).0, "");
}

#[gpui::test]
fn matches_are_replaced_with_the_keys_alone(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가 1 가 2 가 3", false, cx);
    let text = |cx: &mut gpui::VisualTestContext| seen(&editor, cx).0;
    cx.simulate_keystrokes("ctrl-h");
    cx.run_until_parked();
    cx.simulate_input("가");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("나");
    cx.simulate_keystrokes("ctrl-shift-enter");
    cx.run_until_parked();
    assert_eq!(text(cx).matches('나').count(), 1);
    cx.simulate_keystrokes("ctrl-alt-enter");
    cx.run_until_parked();
    assert_eq!(text(cx), "나 1 나 2 나 3");
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(text(cx).matches('나').count(), 1);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(cx), "가 1 가 2 가 3");
}

#[gpui::test]
fn the_font_and_the_tab_are_those_that_were_set(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("\ta", false, cx);
    let height = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).line_height().unwrap()
        })
    };
    let set = |cx: &mut gpui::VisualTestContext, size, line_height| {
        let family = Some(" ".into());
        let font = EditorFont {
            family,
            size,
            line_height,
        };
        with(&editor, cx, |editor, _, cx| editor.set_font(font, cx));
    };
    let own = height(cx);
    set(cx, Some(20.), Some(2.));
    assert_eq!(height(cx), px(40.));
    // Nothing that could not be read or drawn.
    set(cx, Some(0.), Some(f32::NAN));
    let least = editor.read_with(cx, |editor, _| editor.font().clone());
    assert_eq!(
        (least.family, least.size, least.line_height),
        (None, Some(6.), None)
    );
    set(cx, None, None);
    assert_eq!(height(cx), own);
    with(&editor, cx, |editor, _, cx| editor.set_tab_size(3, cx));
    cx.simulate_keystrokes("tab");
    assert_eq!(seen(&editor, cx).0, "   \ta");
}

#[gpui::test]
fn the_keys_replace_nothing_that_is_not_searched_or_not_to_be_changed(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가 가", true, cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.run_until_parked();
    cx.simulate_input("가");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("나");
    cx.simulate_keystrokes("ctrl-shift-enter ctrl-alt-enter");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "가 가");
}

#[gpui::test]
fn without_a_search_the_keys_to_replace_do_nothing(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("가 가", false, cx);
    cx.simulate_keystrokes("ctrl-shift-enter ctrl-alt-enter");
    assert_eq!(seen(&editor, cx).0, "가 가");
    // A letter that is composed stays, once.
    compose(&editor, cx, "한");
    cx.simulate_keystrokes("ctrl-alt-enter");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "한가 가");
}

/// Which of the host's own keys the keymap still has.
fn of_host(cx: &gpui::App) -> usize {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    keymap.bindings_for_action(&HostSave).count()
}

#[gpui::test]
fn no_key_of_the_host_is_taken_for_one_of_the_editor(cx: &mut TestAppContext) {
    cx.update(|cx| {
        // Before the editor is there, and with the number it uses itself.
        cx.bind_keys([KeyBinding::new("f2", HostSave, None)]);
        crate::init(cx);
        let same = KeyBinding::new("f6", HostSave, Some("Host"));
        cx.bind_keys([same.with_meta(gpui::KeyBindingMetaIndex(0x0e71))]);
        let problems = set_keys(KeySettings::new(), &["Host"], cx).unwrap_err();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].to_string().ends_with("HostSave"));
        let other = settings(&[("rename", &["f6"])]);
        assert!(set_keys(other, &["Host"], cx).is_err());
        assert_eq!(
            set_keys(settings(&[("rename", &["f5"])]), &["Host"], cx),
            Ok(())
        );
        assert_eq!(of_host(cx), 2);
    });
}

#[gpui::test]
fn a_chord_that_was_begun_ends_with_the_old_keys(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    cx.simulate_keystrokes("ctrl-k");
    cx.update(|_, cx| set_keys(settings(&[("delete-line", &["ctrl-k ctrl-y"])]), &[], cx).unwrap());
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.has_pending_keystrokes()));
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(seen(&editor, cx).0, "a\nb");
    cx.simulate_keystrokes("ctrl-k ctrl-y");
    assert_eq!(seen(&editor, cx).0, "b");
}

#[gpui::test]
fn keys_are_taken_only_where_both_can_come(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        cx.bind_keys([
            KeyBinding::new("f6", HostSave, None),
            KeyBinding::new("f6", gpui::NoAction {}, None),
            KeyBinding::new("f10", HostSave, Some("Host")),
            KeyBinding::new("f10", HostOther, Some("OnnodeEditor")),
            KeyBinding::new("ctrl-f10", HostSave, Some("!OnnodeDiff > OnnodeEditor")),
        ]);
        let mut told = |command: &str, keys: &[&str]| -> Vec<String> {
            match set_keys(settings(&[(command, keys)]), &["Host"], cx) {
                Ok(()) => vec![],
                Err(problems) => problems.iter().map(|problem| problem.to_string()).collect(),
            }
        };
        // Outside of a comparison only.
        assert_eq!(told("rename", &["ctrl-f10"]).len(), 1);
        // The search is not where this command is.
        assert_eq!(told("move-line-up", &["alt-r"]), [""; 0]);
        assert_eq!(told("rename", &["alt-r"]).len(), 1);
        // Nobody has it any more, but it is switched off for the editor too.
        let off = told("rename", &["f6"]);
        assert!(off.len() == 1 && off[0].ends_with("NoAction"), "{off:?}");
        // A command stands against itself, and all others are named.
        assert_eq!(told("rename", &["f4 f11", "f4"]).len(), 1);
        assert_eq!(told("rename", &["f10"]).len(), 2);
    });
}

#[gpui::test]
fn a_key_of_the_host_for_a_command_of_the_library_is_the_hosts(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys([KeyBinding::new("f2", Cut, Some("Input"))]));
    let (editor, _, cx) = open("ab", false, cx);
    let problems = cx.update(|_, cx| set_keys(KeySettings::new(), &[], cx).unwrap_err());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].to_string().starts_with("rename: f2"));
    // The library may be there twice.
    cx.update(|_, cx| {
        crate::init(cx);
        let other = settings(&[("rename", &["f4"])]);
        assert_eq!(set_keys(other, &[], cx), Ok(()));
    });
    with(&editor, cx, |editor, _, cx| {
        editor.select(0..1, cx).unwrap()
    });
    cx.simulate_keystrokes("f2");
    assert_eq!(seen(&editor, cx).0, "b");
}

#[gpui::test]
fn all_keys_can_be_taken_away_and_given_back(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    cx.update(|_, cx| {
        let none = keys(cx).into_iter();
        let none = none.map(|command| (command.command.to_string(), vec![]));
        assert_eq!(set_keys(none.collect(), &[], cx), Ok(()));
        assert_eq!(set_keys(KeySettings::new(), &[], cx), Ok(()));
    });
    cx.simulate_keystrokes("alt-down");
    assert_eq!(seen(&editor, cx).0, "b\na");
}

#[gpui::test]
fn what_is_switched_off_is_told_and_what_is_set_comes(cx: &mut TestAppContext) {
    let off = |key| KeyBinding::new(key, gpui::NoAction {}, None);
    let unbound = |key, of: &str| KeyBinding::new(key, gpui::Unbind(of.to_string().into()), None);
    // Before the editor and no deeper than it, that is nothing to it.
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("f4", gpui::NoAction {}, Some("OnnodeEditor")),
            KeyBinding::new(
                "f5",
                gpui::Unbind("input::DeleteLine".into()),
                Some("OnnodeEditor"),
            ),
        ])
    });
    let (editor, _, cx) = open("a\nb\nc\nd", false, cx);
    cx.update(|_, cx| cx.bind_keys([off("f6"), unbound("f10", "input::DeleteLine")]));
    let set = |key: &str, cx: &mut gpui::VisualTestContext| {
        let set = settings(&[("delete-line", &[key])]);
        let done = cx.update(|_, cx| set_keys(set, &[], cx));
        let before = seen(&editor, cx).0;
        cx.simulate_keystrokes(key);
        (done.is_ok(), seen(&editor, cx).0 != before)
    };
    assert_eq!(set("f4", cx), (true, true));
    assert_eq!(set("f5", cx), (true, true));
    assert_eq!(set("f6", cx), (false, false));
    assert_eq!(set("f10", cx), (false, false));
    // The host may switch off a key that a command has by itself.
    cx.update(|_, cx| {
        cx.bind_keys([off("f8")]);
        assert_eq!(set_keys(KeySettings::new(), &[], cx), Ok(()));
    });
}

#[gpui::test]
fn a_letter_that_waits_in_a_field_of_the_host_is_not_lost(cx: &mut TestAppContext) {
    let (_, _, cx) = open("a", false, cx);
    cx.update(|_, cx| cx.bind_keys([KeyBinding::new("j k", HostSave, Some("Input"))]));
    let mut field = None;
    let (_, other) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| gpui_component::input::InputState::new(window, cx));
        state.focus_handle(cx).focus(window, cx);
        field = Some(state.clone());
        let view = cx.new(|_| Field(state));
        gpui_component::Root::new(view, window, cx)
    });
    other.update(|window, _| window.activate_window());
    other.run_until_parked();
    other.simulate_keystrokes("j");
    assert!(other.update(|window, _| window.has_pending_keystrokes()));
    other.update(|_, cx| set_keys(settings(&[("rename", &["f4"])]), &[], cx).unwrap());
    other.run_until_parked();
    assert!(other.update(|window, _| window.has_pending_keystrokes()));
    other
        .executor()
        .advance_clock(std::time::Duration::from_secs(2));
    other.run_until_parked();
    let field = field.unwrap();
    assert_eq!(
        field.read_with(other, |field, _| field.value().to_string()),
        "j"
    );
}

struct Field(gpui::Entity<gpui_component::input::InputState>);

impl gpui::Render for Field {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui_component::input::Input::new(&self.0)
    }
}

#[gpui::test]
fn what_the_host_has_switched_off_stays_off(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    cx.update(|_, cx| {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-k", gpui::NoAction {}, Some("OnnodeEditor")),
            // The library has the very same.
            KeyBinding::new("ctrl-x", Cut, Some("Input")),
        ]);
        assert_eq!(set_keys(KeySettings::new(), &[], cx), Ok(()));
    });
    cx.simulate_keystrokes("ctrl-shift-k");
    assert_eq!(seen(&editor, cx).0, "a\nb");
}

#[gpui::test]
fn a_letter_within_a_chord_of_the_host_is_not_lost(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    cx.update(|_, cx| cx.bind_keys([KeyBinding::new("f4 j k", HostSave, Some("Input"))]));
    cx.simulate_keystrokes("f4 j");
    cx.update(|_, cx| set_keys(settings(&[("delete-line", &["f4 j l"])]), &[], cx).unwrap());
    cx.run_until_parked();
    // It was begun with the old keys, and does not become the new command.
    cx.simulate_keystrokes("l");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "jla\nb");
    cx.simulate_keystrokes("f4 j l");
    assert_eq!(seen(&editor, cx).0, "b");
}

#[gpui::test]
fn a_letter_that_was_held_back_begins_nothing(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    let host = [
        KeyBinding::new("f4 j k", HostSave, Some("Input")),
        KeyBinding::new("j l", DeleteLine, Some("Input")),
    ];
    cx.update(|_, cx| cx.bind_keys(host));
    cx.simulate_keystrokes("f4 j");
    cx.update(|_, cx| set_keys(settings(&[("delete-line", &["f4 j l"])]), &[], cx).unwrap());
    cx.run_until_parked();
    cx.simulate_keystrokes("l");
    cx.run_until_parked();
    assert_eq!(seen(&editor, cx).0, "jla\nb");
    // The keys of the host are there as before.
    cx.simulate_keystrokes("j l");
    assert_eq!(seen(&editor, cx).0, "b");
}

#[gpui::test]
fn a_command_of_the_editor_that_the_host_has_bound_stays_bound(cx: &mut TestAppContext) {
    let (editor, _, cx) = open("a\nb", false, cx);
    cx.update(|_, cx| {
        let same = KeyBinding::new("f6", DeleteLine, Some("OnnodeEditor"));
        cx.bind_keys([same.with_meta(gpui::KeyBindingMetaIndex(0x0e71))]);
        assert!(set_keys(settings(&[("rename", &["f6"])]), &[], cx).is_err());
        assert_eq!(set_keys(KeySettings::new(), &[], cx), Ok(()));
    });
    cx.simulate_keystrokes("f6");
    assert_eq!(seen(&editor, cx).0, "b");
}

#[gpui::test]
fn a_chord_that_cannot_begin_is_refused(cx: &mut TestAppContext) {
    let (_, _, cx) = open("a\nb", false, cx);
    cx.update(|_, cx| {
        cx.bind_keys([KeyBinding::new(
            "f4 f5",
            gpui::Unbind("input::Cut".into()),
            None,
        )]);
        assert!(set_keys(settings(&[("delete-line", &["f4 f5"])]), &[], cx).is_err());
        // Only what stands in the way is named.
        cx.bind_keys([
            KeyBinding::new("f6", gpui::NoAction {}, None),
            KeyBinding::new("f6", gpui::Unbind("input::Cut".into()), None),
            KeyBinding::new("f6", gpui::NoAction {}, Some("Elsewhere")),
        ]);
        let problems = set_keys(settings(&[("rename", &["f6"])]), &[], cx).unwrap_err();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].to_string().ends_with("NoAction"));
    });
}

#[gpui::test]
fn keys_are_looked_at_wherever_the_focus_can_be(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        cx.bind_keys([
            // The original of a comparison, and the field for a line.
            KeyBinding::new("f4", HostSave, Some("OnnodeDiff && !OnnodeEditor")),
            KeyBinding::new(
                "f5",
                HostSave,
                Some("OnnodeEditor > Input && mode != editor && !SearchPanel"),
            ),
        ]);
        assert!(set_keys(settings(&[("next-change", &["f4"])]), &[], cx).is_err());
        assert!(set_keys(settings(&[("rename", &["f5"])]), &[], cx).is_err());
        assert_eq!(set_keys(settings(&[("rename", &["f10"])]), &[], cx), Ok(()));
    });
}
