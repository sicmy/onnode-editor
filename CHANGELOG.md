# Changelog

Before 1.0 a new minor version (0.2, 0.3) may change the API. A patch version (0.1.1) does not.

## 0.4.3 · 2027-01-02

The API of 0.4.2 is unchanged: a test that is written against it compiles with both.

New:

- `CodeEditor::selections` gives every caret and selection.

Repaired:

- A line end that an input method or a tool types for the user is LF in the text, as every other one.
- A comparison that is closed after the next one for the same editor was made no longer takes the level rows of that one away, and marks nothing in the editor from then on.
- A preview of changes for a snapshot that the host wrote another text into shows the changes of that text on both sides.
- A block of columns is not carried over into a text that is opened anew.
- `SelectionChanged` comes when a text that is opened anew leaves the selection at another place, also when that is the same number of bytes.
- The caret stays where the input method put it in a letter that has a line end.

Inside, with no change for the user: the code of the editor is in smaller files, the order of what the host hears is tested, and the tests are named after what they test.

## 0.4.2 · 2027-01-02

Repaired:

- The message of a finding shows only while the pointer is over the text it is about, or over the message. It no longer opens over empty space, goes when the pointer leaves the editor, and gives way to the list of candidates.

## 0.4.1 · 2027-01-02

- What the search finds is marked beside the scrollbar for as long as the search is open.

## 0.4.0 · 2027-01-02

What is used every day in Monaco and was missing here.

Editing:

- Copy and cut take the whole line when nothing is selected, and paste puts it above the line of the caret.
- A bracket or quote typed over a selection goes around it.
- `go-to-bracket` (Ctrl+Shift+\) goes to the partner of a bracket, and `toggle-block-comment` (Shift+Alt+A) makes a comment of the selection.
- `select-all-matches` (Alt+Enter) selects all that the search finds, or only what it finds in the selection. The buttons of the search still replace in the whole document.
- `fold-all` (Ctrl+K Ctrl+0) and `unfold-all` (Ctrl+K Ctrl+J).

Looks:

- The other places of the name at the caret are shown. `LanguageHost::highlights` can tell them. Without it every place with the same word counts.
- Errors and warnings are marked beside the scrollbar. `Diagnostic::unnecessary` fades a text and `deprecated` strikes it out.
- Candidates can have a kind, and signatures can have several forms and documentation.

For hosts:

- `LanguageHost::completion_triggers` names the letters that open the candidates, and `Request::completion_trigger` tells what has opened them.
- **Changed:** `LanguageHost::signature` is now `signature_help` and answers with a `SignatureHelp`. A single signature becomes one with `.into()`.
- **Changed:** `Completion`, `Signature`, `Parameter` and `Diagnostic` are made with `new`, for example `Diagnostic::new(range, severity, message)`. New fields will not break hosts any more.
- **Changed:** the new commands have keys. `set_keys` refuses settings that give these keys to another command, until the new command gets other keys or none.

Repaired:

- Korean and other composed letters no longer get lost in the field of the search.
- Cutting one of the repeated fields of a snippet leaves the others alone.
- The pointer over the text no longer turns into a cross while Alt is held.

## 0.3.0 · 2027-01-01

For hosts that have their own buttons, menus and status line.

- `CodeEditor::run` runs a command by its name, such as `find`, `find-next`, `complete` or `go-to-definition`.
- `CodeEditor::set_soft_wrap` lets long lines go on in the next row.
- `CodeEditor::caret` gives the line and the column of the caret, and `EditorEvent::CaretMoved` tells when they change.
- **Changed:** `EditorEvent` has a new variant, so a `match` that names all of them needs another arm.

## 0.2.0 · 2027-01-01

- The editor speaks English and Korean. It follows `gpui_component::set_locale`.
- **Changed:** the texts are English when no locale is set. For the Korean ones of 0.1.0 call `gpui_component::set_locale("ko")` before you open an editor.

## 0.1.0 · 2027-01-01

The first version: editing with Korean input, TypeScript, JavaScript, HTML and CSS, language services through `LanguageHost`, comparison, split view, changes in several documents, breakpoints and values, and key settings. For GPUI 0.3.0 and gpui-component 1.2.0.
