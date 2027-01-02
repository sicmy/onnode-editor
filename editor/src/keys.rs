//! The commands that a host can give other keys, and what stands against that. Where the settings are kept is the host's business.

use crate::{commands::*, diff, fixes, proposals::Propose, references, split, view::*};
use gpui::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, KeyBindingMetaIndex, KeyContext,
    Keymap, Keystroke,
};
use gpui_component::{
    input::{
        CopyLineDown, CopyLineUp, DeleteLine, GoToDefinition, MoveLineDown, MoveLineUp, Replace,
        ReplaceAll, ReplaceNext, Search, SelectAllOccurrences, SelectNextOccurrence, ShowHover,
        ShowSignatureHelp, ToggleComments,
    },
    kbd::Kbd,
};
use std::{collections::BTreeMap, fmt, rc::Rc};

struct Entry {
    name: &'static str,
    keys: &'static [&'static str],
    context: &'static str,
    action: fn() -> Box<dyn Action>,
}

macro_rules! entries {
    ($($name:literal $keys:expr, $context:expr, $action:expr;)*) => {
        &[$(Entry { name: $name, keys: &$keys, context: $context, action: || Box::new($action) }),*]
    };
}

/// The names are in the settings of users: they stay.
const ENTRIES: &[Entry] = entries![
    "find-next" ["f3"], CONTEXT, FindNext;
    "select-all-matches" ["alt-enter"], CONTEXT, SelectAllMatches;
    "find-previous" ["shift-f3"], CONTEXT, FindPrevious;
    "replace-next" ["ctrl-shift-enter"], CONTEXT, ReplaceNext;
    "replace-all" ["ctrl-alt-enter"], CONTEXT, ReplaceAll;
    "go-to-line" ["ctrl-g"], CONTEXT, GoToLine;
    "select-next-occurrence" ["ctrl-d"], CONTEXT, SelectNextOccurrence;
    "select-all-occurrences" ["ctrl-shift-l"], CONTEXT, SelectAllOccurrences;
    "select-block-up" ["ctrl-alt-shift-up"], CONTEXT, SelectBlockUp;
    "select-block-down" ["ctrl-alt-shift-down"], CONTEXT, SelectBlockDown;
    "select-block-left" ["ctrl-alt-shift-left"], CONTEXT, SelectBlockLeft;
    "select-block-right" ["ctrl-alt-shift-right"], CONTEXT, SelectBlockRight;
    "move-line-up" ["alt-up"], INNER, MoveLineUp;
    "move-line-down" ["alt-down"], INNER, MoveLineDown;
    "copy-line-up" ["shift-alt-up"], CONTEXT, CopyLineUp;
    "copy-line-down" ["shift-alt-down"], CONTEXT, CopyLineDown;
    "delete-line" ["ctrl-shift-k"], CONTEXT, DeleteLine;
    "toggle-comments" ["ctrl-/"], CONTEXT, ToggleComments;
    "toggle-block-comment" ["shift-alt-a"], CONTEXT, ToggleBlockComment;
    "complete" ["ctrl-space"], CONTEXT, Complete;
    "propose" ["alt-\\"], INNER, Propose;
    "signature-help" ["ctrl-shift-space"], CONTEXT, ShowSignatureHelp;
    "hover" ["ctrl-k ctrl-i"], CONTEXT, ShowHover;
    "go-to-definition" ["f12"], CONTEXT, GoToDefinition;
    "peek-definition" ["alt-f12"], CONTEXT, PeekDefinition;
    "find-references" ["shift-f12"], CONTEXT, FindReferences;
    "format" ["shift-alt-f"], CONTEXT, Format;
    "format-selection" ["ctrl-k ctrl-f"], CONTEXT, FormatSelection;
    "show-fixes" ["ctrl-."], INNER, ShowFixes;
    "rename" ["f2"], CONTEXT, Rename;
    "toggle-breakpoint" ["f9"], CONTEXT, ToggleBreakpoint;
    "show-lenses" ["ctrl-k ctrl-l"], INNER, ShowLenses;
    "next-problem" ["f8"], CONTEXT, NextProblem;
    "previous-problem" ["shift-f8"], CONTEXT, PreviousProblem;
    "expand-selection" ["shift-alt-right"], INNER, ExpandSelection;
    "shrink-selection" ["shift-alt-left"], INNER, ShrinkSelection;
    "next-function" ["ctrl-shift-down"], CONTEXT, NextFunction;
    "previous-function" ["ctrl-shift-up"], CONTEXT, PreviousFunction;
    "go-to-symbol" ["ctrl-shift-o"], CONTEXT, GoToSymbol;
    "go-to-bracket" ["ctrl-shift-\\"], CONTEXT, GoToBracket;
    "fold" ["ctrl-shift-["], CONTEXT, Fold;
    "unfold" ["ctrl-shift-]"], CONTEXT, Unfold;
    "fold-all" ["ctrl-k ctrl-0"], CONTEXT, FoldAll;
    "unfold-all" ["ctrl-k ctrl-j"], CONTEXT, UnfoldAll;
    "next-change" ["f7"], diff::CONTEXT, diff::NextChange;
    "previous-change" ["shift-f7"], diff::CONTEXT, diff::PreviousChange;
    "restore-change" ["ctrl-alt-z"], diff::CONTEXT, diff::RestoreChange;
    "toggle-diff-layout" ["ctrl-alt-v"], diff::CONTEXT, diff::ToggleLayout;
    "scroll-removed-down" ["alt-pagedown"], diff::CONTEXT, diff::ScrollRemovedDown;
    "scroll-removed-up" ["alt-pageup"], diff::CONTEXT, diff::ScrollRemovedUp;
    "split-editor" ["ctrl-\\"], split::CONTEXT, split::ToggleSplit;
    "turn-split" ["ctrl-k ctrl-\\"], split::CONTEXT, split::TurnSplit;
    "other-pane" ["shift-f6"], split::CONTEXT, split::OtherPane;
];

/// Tells the bindings made here from those of the library and the host. GPUI does nothing with it but rank them.
const OURS: KeyBindingMetaIndex = KeyBindingMetaIndex(0x0e71);

/// What is bound here now.
struct Ours(Vec<KeyBinding>);

impl Global for Ours {}

/// A host may have the number too, and even the command.
fn is_ours(binding: &KeyBinding, ours: &[KeyBinding]) -> bool {
    binding.meta() == Some(OURS) && ours.iter().any(|one| is_same(one, binding))
}

/// What the library has bound.
struct Library(Vec<KeyBinding>);

impl Global for Library {}

/// To be called instead of the library's own: what it binds is told from what a host has bound before. Returns false when that was done already.
pub(crate) fn init_library(cx: &mut App) -> bool {
    if cx.has_global::<Library>() {
        return false;
    }
    let count = cx.key_bindings().borrow().bindings().len();
    gpui_component::init(cx);
    let bound = {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap.bindings().skip(count).cloned().collect()
    };
    cx.set_global(Library(bound));
    true
}

fn is_same(one: &KeyBinding, other: &KeyBinding) -> bool {
    one.keystrokes().len() == other.keystrokes().len()
        && meet(one, other)
        && one.action().partial_eq(other.action())
        && one.predicate() == other.predicate()
}

fn strokes(binding: &KeyBinding) -> Vec<Keystroke> {
    let strokes = binding.keystrokes().iter();
    strokes.map(|stroke| stroke.inner().clone()).collect()
}

fn is_off(binding: &KeyBinding) -> bool {
    gpui::is_no_action(binding.action()) || gpui::is_unbind(binding.action())
}

/// Whether nobody has switched it off there.
fn comes(keymap: &Keymap, binding: &KeyBinding, stack: &[KeyContext]) -> bool {
    let (found, _) = keymap.bindings_for_input(&strokes(binding), stack);
    found.iter().any(|one| is_same(one, binding))
}

/// Whether the keys lead to it there, one after the other.
fn is_reached(keymap: &Keymap, binding: &KeyBinding, stack: &[KeyContext]) -> bool {
    let strokes = strokes(binding);
    let waits = |count| keymap.bindings_for_input(&strokes[..count], stack).1;
    (1..strokes.len()).all(waits) && comes(keymap, binding, stack)
}

fn is_at(binding: &KeyBinding, stack: &[KeyContext]) -> bool {
    match binding.predicate() {
        Some(predicate) => predicate.depth_of(stack).is_some(),
        None => true,
    }
}

/// Other keys by the name of the command. A command that is not named keeps its own, one with an empty list has none.
pub type KeySettings = BTreeMap<String, Vec<String>>;

#[derive(Default)]
struct Settings(KeySettings);

impl Global for Settings {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandKeys {
    pub command: &'static str,
    pub keys: Vec<String>,
    pub defaults: &'static [&'static str],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyProblem {
    UnknownCommand(String),
    Unreadable {
        command: &'static str,
        keys: String,
    },
    /// The key writes a letter.
    Types {
        command: &'static str,
        keys: String,
    },
    /// Another command or action has the keys, or keys that begin with them, or that they begin with.
    Taken {
        command: &'static str,
        keys: String,
        by: String,
    },
}

impl fmt::Display for KeyProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(command) => write!(f, "{command}: no such command"),
            Self::Unreadable { command, keys } => write!(f, "{command}: {keys:?} are no keys"),
            Self::Types { command, keys } => write!(f, "{command}: {keys} writes a letter"),
            Self::Taken { command, keys, by } => write!(f, "{command}: {keys} belongs to {by}"),
        }
    }
}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Settings::default());
    let made: Vec<_> = made(&KeySettings::new(), &mut Vec::new(), cx);
    let made: Vec<_> = made.into_iter().map(|(_, _, binding)| binding).collect();
    cx.bind_keys(made.clone());
    cx.set_global(Ours(made));
}

/// The library has keys for the first two that no setting takes away, so they are none of the commands above.
pub(crate) fn action(command: &str) -> Option<Box<dyn Action>> {
    match command {
        "find" => Some(Box::new(Search)),
        "replace" => Some(Box::new(Replace)),
        _ => {
            let entry = ENTRIES.iter().find(|entry| entry.name == command)?;
            Some((entry.action)())
        }
    }
}

/// The keys that the commands have now.
pub fn keys(cx: &App) -> Vec<CommandKeys> {
    let settings = &cx.global::<Settings>().0;
    let commands = ENTRIES.iter().map(|entry| CommandKeys {
        command: entry.name,
        keys: keys_of(entry, settings),
        defaults: entry.keys,
    });
    commands.collect()
}

/// Gives the commands of all editors these keys, or changes nothing and says all that stands against it. What was set before is forgotten.
/// `around`: the key contexts of the host that its editors stand in, from the outermost, so that its own keys are looked at too.
pub fn set_keys(
    settings: KeySettings,
    around: &[&str],
    cx: &mut App,
) -> Result<(), Vec<KeyProblem>> {
    let mut problems = Vec::new();
    for name in settings.keys() {
        if ENTRIES.iter().all(|entry| entry.name != name) {
            problems.push(KeyProblem::UnknownCommand(name.clone()));
        }
    }
    let made = made(&settings, &mut problems, cx);
    let others: Vec<KeyBinding> = {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap.bindings().cloned().collect()
    };
    let library = &cx.global::<Library>().0;
    let is_library = |binding: &KeyBinding| library.iter().any(|one| is_same(one, binding));
    let ours = cx.global::<Ours>().0.clone();
    // GPUI takes no single binding away. In the same place among the others these outrank the library, and what a host has bound since outranks
    // these. When there were none, that is after what the library has bound; a host may have bound the same once more.
    let first = (others.iter().position(|binding| is_ours(binding, &ours))).unwrap_or_else(|| {
        let places = library.iter();
        let places = places.filter_map(|one| others.iter().position(|other| is_same(one, other)));
        places.max().map_or(0, |last| last + 1)
    });
    let (before, after) = others.split_at(first);
    let is_kept = |binding: &&KeyBinding| !is_ours(binding, &ours);
    let all: Vec<_> = (before.iter().filter(is_kept).cloned())
        .chain(made.iter().map(|(_, _, binding)| binding.clone()))
        .chain(after.iter().filter(is_kept).cloned())
        .collect();
    let keymap = Keymap::new(all.clone());
    let stacks = stacks(around);
    // Whether both can come at one place.
    let is_near = |ours: &KeyBinding, theirs: &KeyBinding| {
        let mut stacks = stacks.iter();
        stacks.any(|stack| {
            is_at(ours, stack) && comes(&keymap, theirs, stack) && is_at(theirs, stack)
        })
    };
    for (index, (entry, keys, binding)) in made.iter().enumerate() {
        let taken = |by: &str| KeyProblem::Taken {
            command: entry.name,
            keys: keys.clone(),
            by: by.into(),
        };
        // Each two are told of once.
        for (other, _, theirs) in &made[..index] {
            // The shorter one would keep the longer one of the same command from coming.
            let is_double =
                other.name == entry.name && binding.keystrokes().len() == theirs.keystrokes().len();
            if !is_double && meet(binding, theirs) {
                problems.push(taken(other.name));
            }
        }
        // Where a key of its own is one of the library too, that is meant.
        let is_own = entry.keys.contains(&keys.as_str());
        let silences = |index: usize, theirs: &KeyBinding| {
            let mut two = vec![binding.clone(), theirs.clone()];
            if index < first {
                two.reverse();
            }
            let two = Keymap::new(two);
            let mut stacks = stacks.iter();
            stacks.any(|stack| is_at(binding, stack) && !is_reached(&two, binding, stack))
        };
        let theirs = others.iter().enumerate().filter(|(index, theirs)| {
            !is_ours(theirs, &ours)
                && meet(binding, theirs)
                && match is_off(theirs) {
                    // A host may switch such a key off too, but one that somebody has chosen is to come.
                    true => !is_own && silences(*index, theirs),
                    false => !(is_own && is_library(theirs)) && is_near(binding, theirs),
                }
        });
        for (_, theirs) in theirs {
            let problem = taken(theirs.action().name());
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    cx.clear_key_bindings();
    cx.bind_keys(all);
    let made: Vec<_> = made.into_iter().map(|(_, _, binding)| binding).collect();
    let chords = ours.into_iter().chain(made.iter().cloned());
    let chords: Vec<_> = chords
        .filter(|binding| binding.keystrokes().len() > 1)
        .collect();
    cx.set_global(Ours(made));
    // A chord that was begun with the old keys is not to end with the new ones. GPUI has this only as a part of losing the focus, and a window
    // that is being updated is not to be had before the end of that.
    cx.defer(move |cx| {
        for window in cx.windows() {
            _ = window.update(cx, |_, window, cx| {
                let stack = window.context_stack();
                let Some(begun) = window.pending_input_keystrokes().map(<[_]>::to_vec) else {
                    return;
                };
                let is_begun = |chord: &KeyBinding| {
                    is_at(chord, &stack) && chord.match_keystrokes(&begun) == Some(true)
                };
                let Some(focus) = window.focused(cx).filter(|_| chords.iter().any(is_begun)) else {
                    return;
                };
                window.blur(cx);
                focus.focus(window, cx);
                // The letters in it are what GPUI would have written when nothing had followed. No key means a command meanwhile, or a letter could
                // begin another chord and be held back again.
                let bound: Vec<_> = cx.key_bindings().borrow().bindings().cloned().collect();
                cx.clear_key_bindings();
                for stroke in begun {
                    let held = stroke.modifiers;
                    let is_letter = (stroke.key_char.as_ref())
                        .is_some_and(|letter| !letter.contains(char::is_control));
                    if is_letter && !(held.control || held.alt || held.platform) {
                        window.dispatch_keystroke(stroke, cx);
                    }
                }
                cx.bind_keys(bound);
            });
        }
    });
    cx.set_global(Settings(settings));
    Ok(())
}

/// The first keys of a command as they are written on a keyboard, with a space before them.
pub(crate) fn label(command: &str, cx: &App) -> String {
    let ours = &cx.global::<Ours>().0;
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let entry = ENTRIES.iter().find(|entry| entry.name == command);
    let binding = entry.and_then(|entry| {
        let action = (entry.action)();
        let binding = keymap
            .bindings_for_action(action.as_ref())
            .find(|binding| is_ours(binding, ours));
        binding.cloned()
    });
    let strokes = binding.iter().flat_map(|binding| binding.keystrokes());
    strokes
        .map(|stroke| format!(" {}", Kbd::format(stroke.inner())))
        .collect()
}

fn keys_of(entry: &Entry, settings: &KeySettings) -> Vec<String> {
    match settings.get(entry.name) {
        Some(keys) => keys.clone(),
        None => entry.keys.iter().map(|keys| keys.to_string()).collect(),
    }
}

fn made(
    settings: &KeySettings,
    problems: &mut Vec<KeyProblem>,
    cx: &App,
) -> Vec<(&'static Entry, String, KeyBinding)> {
    let mut made = Vec::new();
    for entry in ENTRIES {
        let context = KeyBindingContextPredicate::parse(entry.context).expect("a context");
        let context = Rc::new(context);
        for keys in keys_of(entry, settings) {
            let command = entry.name;
            let action = (entry.action)();
            let binding = KeyBinding::load(&keys, action, Some(context.clone()), false, None, cx);
            let Some((first, binding)) = binding
                .ok()
                .filter(|binding| {
                    (binding.keystrokes().iter()).all(|stroke| is_key(&stroke.inner().key))
                })
                .and_then(|binding| Some((binding.keystrokes().first()?.inner().clone(), binding)))
            else {
                problems.push(KeyProblem::Unreadable { command, keys });
                continue;
            };
            let held = first.modifiers;
            let is_letter = first.key == "space" || first.key.chars().count() == 1;
            if is_letter && !(held.control || held.alt || held.platform || held.function) {
                problems.push(KeyProblem::Types { command, keys });
                continue;
            }
            made.push((entry, keys, binding.with_meta(OURS)));
        }
    }
    made
}

/// GPUI takes every word for a key, and one that is misspelt would never come.
fn is_key(key: &str) -> bool {
    const NAMES: &[&str] = &[
        "space",
        "enter",
        "tab",
        "escape",
        "backspace",
        "delete",
        "insert",
        "home",
        "end",
        "pageup",
        "pagedown",
        "up",
        "down",
        "left",
        "right",
        "menu",
    ];
    let is_function =
        |number: &str| (number.parse()).is_ok_and(|number: u8| (1..=24).contains(&number));
    key.chars().count() == 1
        || NAMES.contains(&key)
        || key.strip_prefix('f').is_some_and(is_function)
}

/// Whether one of them is the beginning of the other, or the same.
fn meet(one: &KeyBinding, other: &KeyBinding) -> bool {
    let strokes = one.keystrokes().iter().zip(other.keystrokes());
    strokes.into_iter().all(|(one, other)| {
        let (one, other) = (one.inner(), other.inner());
        one.modifiers == other.modifiers && one.key == other.key
    })
}

/// Where the focus can be around these commands: in the text, the search over it, the field for a line, the other text of a comparison or a split
/// view, and the fields and lists over them.
fn stacks(around: &[&str]) -> Vec<Vec<KeyContext>> {
    const VIEWS: &[&[&str]] = &[&[], &[diff::CONTEXT], &[split::CONTEXT]];
    const PLACES: &[&[&str]] = &[
        &[CONTEXT, "Input mode=editor"],
        &[CONTEXT, "SearchPanel", "Input"],
        &[CONTEXT, "Input"],
        &["Input mode=editor"],
        &["Input"],
        &[references::CONTEXT],
        &[fixes::CONTEXT],
    ];
    let parse = |contexts: Vec<&&str>| {
        let contexts = contexts.into_iter();
        let contexts = contexts.filter_map(|context| KeyContext::parse(context).ok());
        contexts.collect()
    };
    let places = VIEWS
        .iter()
        .flat_map(|view| PLACES.iter().map(move |place| (view, place)));
    places
        .map(|(view, place)| parse(around.iter().chain(*view).chain(*place).collect()))
        .collect()
}
