# Putting the editor into an application

The application is called the host here. The editor owns the text, the history, the selections and the letter that is being composed. The host owns the names of documents, files, language services and everything around the editor.

Call `onnode_editor::init` once, and put the content of the window into `gpui_component::Root`.

## Documents and versions

- A `Document` has a `DocumentKey`: an id and a generation. Raise the generation when you open the same document again, so that answers for the earlier opening no longer fit.
- Every settled change of the text raises the `Version`, undo and redo included. Moving the caret does not.
- The editor holds LF. Keep the line ends and the encoding of the file yourself.
- Places are UTF-16 code units from 0 in the text with LF, and the end is exclusive. In `A한😀B` the `B` is at 4. An edit that would cut a surrogate pair is refused.

## What you hear, and in which order

One change tells of itself in this order, and leaves out what did not change:

1. `EditorEvent::Edited` with the new version.
2. `EditorEvent::ModifiedChanged`, when the text now differs from the saved one, or no longer does.
3. `EditorEvent::SelectionChanged`.
4. `EditorEvent::CaretMoved`.

While a letter is being composed only `CaretMoved` comes. The letter is one edit when it is finished. One that is taken back is none, unless it was typed over a selection: that stays deleted, and is an edit. `mark_saved` sends `ModifiedChanged` alone. `reload` is no edit: the version begins at 0 again, and you hear of the selection and the caret if they are elsewhere. After `edit` read the selections anew: the carets are where the changes left them.

`SelectionChanged` is about the selection the user works at, the one `selection` gives. With several carets the others can change without it.

## Saving without losing anything

1. Take `snapshot`. It fails with `EditError::Composing` while a letter is being composed: wait, or call `commit_composition`. If you write another text into its `text`, that text is the one that counts from then on, with LF for its line ends. `parts` still tells of the text it was taken with, so make a new `Snapshot` when scripts or styles may be elsewhere.
2. Save the text of the snapshot. Send one save at a time for a document.
3. Call `mark_saved` with the same snapshot. Leave the document only when it returns `SaveState::Current`. With `Modified` more was typed meanwhile, so save again.
4. When saving fails, keep the document open. Its text and history are untouched.

`EditorEvent::ModifiedChanged` tells whether the text differs from the saved one. For a file that was changed from outside there is `reload`. Ask the user first when `is_modified` is true.

The Korean input method of Windows commits the letter when Esc is pressed. The editor does not take such a letter back.

## Language services

Implement `LanguageHost` and give it to `set_language_host`. Only `completions` is required.

- The functions are called on the thread that handles typing. Return a task at once and do the work in the background.
- The editor discards an answer that can no longer be used, so a late answer changes nothing. Do not count on your task being dropped at once: some are left to finish, and their answer is looked at then.
  - Answers about the place of the caret, such as candidates, help for a call, fixes, a new name and references: when the text, the selection or the focus changes.
  - A hover is about the place of the pointer: when the text changes, and not when the caret moves.
  - Answers about the whole text, such as hints, colours by meaning and lenses: when the text changes.
  - All of them: when the document is opened anew or another host is set.
- No answer within 5 seconds counts as no answer.
- `completion_triggers` names the letters that open the candidates, `.` when you say nothing. They count in strings and comments too, so look at `completion_trigger` and the text before you answer.
- Without `highlights` the editor shows every place with the same word as the name at the caret. An empty list shows none, and so does an error or no answer. Places outside of the part you were asked about are left out. At a `$` that touches no letter nothing is asked.
- The editor knows the syntax but not the meaning. Hover, definitions, references, renaming and formatting need answers from you, for example from the TypeScript language service.
- Return only candidates that fit what has been typed. The editor keeps your order.
- Diagnostics are not asked for. Send them with `set_diagnostics` and a number that rises. An empty list removes them. A `Severity::Hint` that is `unnecessary` or `deprecated` only changes the look of the text.
- For a place in another document you get `EditorEvent::GoTo`. Fill `Location::of` so that you can see whether that document has changed since.
- When a command cannot be carried out you get `EditorEvent::CommandFailed` with the reason. Show it to the user.

### HTML

Scripts and styles are `LanguagePart`s. A `Request` has the part the caret is in, and `masked_text` gives the text with blanks for everything else, so places need no conversion. An answer about a part may change only that part.

## Changes in several documents

A rename or a fix can answer with a `ChangeSet`. The editor then sends `EditorEvent::ChangesProposed` and changes nothing.

1. Show a `ChangePreview`.
2. On `PreviewEvent::Apply`, call `apply_changes` with the set and all open editors. It changes all documents or none. None is changed when one of them is read-only, composing, not open or of another version.
3. If it fails, pass the problems to `show_problems`.
4. Save every document that was changed, also those that are not shown.

## Other views

- `DiffEditor` shows an original beside your `CodeEditor`, which stays the same editor with the same history. An editor has one comparison at a time. You may make the next one before the last one is gone: the editor belongs to the one that was made last.
- `SplitEditor` shows your `CodeEditor` in two panes. There is still one text, one history and one version. It cannot be used together with a comparison.

## Breakpoints and running

The host keeps the breakpoints. After `set_margin(true)` a click or F9 sends `EditorEvent::BreakpointToggled`, and nothing is drawn until you answer with `set_breakpoints`. Breakpoints move with their lines; read them with `breakpoints` after `EditorEvent::BreakpointsMoved`. `set_running` shows the line a program has stopped in and values beside lines, `end_running` removes them. Lines are counted from 0.

## Language of the texts

The editor's own texts are English or Korean. They follow `gpui_component::set_locale`, as the texts of gpui-component do. `ko` and tags such as `ko-KR` are Korean, and every other locale is English here, even where gpui-component has the language.

Set the locale before you open editors. It can be changed later, but nothing is drawn again by that alone, and what is open then can have texts in both languages until it is opened again.

What you send, such as the messages of diagnostics and the titles of fixes, is shown as it is. `EditError` and `Failure` are for you to put into words.

To add a language, add it in [`editor/src/wording.rs`](../editor/src/wording.rs). The compiler finds every text that is missing.

## Buttons, menus and the status line

- `run` carries out a command as its key would, and gives the editor the keyboard: `editor.run("find", window, cx)`. The names are those that `keys` lists, and `find` and `replace` for the search. It returns false for a name that does not exist. The command itself runs after the update, in an editor that is drawn.
- `set_soft_wrap` lets long lines go on in the next row, in both panes of a split view. In a comparison no line wraps, and the setting holds again after it. Turning it on goes through the whole text at once: about 0.03 s for 1,000 lines and 0.3 s for 10,000.
- `selections` gives every caret and selection in the order of the text, and `selection` the one the user works at.
- `caret` gives the line and the column from 0, in characters. Show them after `EditorEvent::CaretMoved`, which also comes while a letter is being composed. Use `selection` for places that you send back to the editor.

## Keys

`set_keys` changes the keys of all editors in the application, or changes nothing and returns every problem. Pass the key contexts your editors stand in, so that your own keys are checked too. Store the settings yourself.

The [demo](../demo/src/desk.rs) does all of this with documents in memory.
