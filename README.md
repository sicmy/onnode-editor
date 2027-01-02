# OnNode Editor

[![CI](https://github.com/sicmy/onnode-editor/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/sicmy/onnode-editor/actions/workflows/ci.yml)
[![Version](https://img.shields.io/github/v/tag/sicmy/onnode-editor?label=version)](https://github.com/sicmy/onnode-editor/tags)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
![Rust 1.100.1+](https://img.shields.io/badge/Rust-1.100.1%2B-b7410e?logo=rust)
![GPUI 0.3.0](https://img.shields.io/badge/GPUI-0.3.0-4b5563)
![Windows](https://img.shields.io/badge/platform-Windows-0078d4)

![TypeScript](https://img.shields.io/badge/TypeScript-3178c6?logo=typescript&logoColor=white)
![JavaScript](https://img.shields.io/badge/JavaScript-f7df1e?logo=javascript&logoColor=black)
![HTML](https://img.shields.io/badge/HTML-e34f26?logo=html5&logoColor=white)
![CSS](https://img.shields.io/badge/CSS-663399?logo=css&logoColor=white)

**English** · [한국어](README.ko.md)

A code editor library for Rust desktop applications built with [GPUI](https://crates.io/crates/gpui). What Monaco Editor is to a web page, this is to a GPUI window: a component that you put into your own application.

![The demo comparing the saved text with the edited one](docs/screenshot.png)

> This is an early version. It is tested on Windows only, and the API may change before 1.0.

## Features

| | |
|---|---|
| **Editing** | Several carets, column selection, folding, soft wrap, search and replace, snippets, templates, and Korean through the Windows input method |
| **Languages** | TypeScript, JavaScript, HTML and CSS, including the scripts and styles inside an HTML page |
| **Language services** | Completion, signature help, hover, definition, references, rename, quick fixes, formatting, inlay hints, semantic colours, code lenses and inline proposals |
| **Comparison** | Side by side or inline, with every change to be undone on its own |
| **Split view** | Two panes of one document, with one text and one history |
| **Changes in several documents** | A preview first, then all of them or none |
| **Debugging** | Breakpoints, the line that is running, and values beside the lines |
| **Settings** | Keys, font, tab size and theme. The texts of the editor are in English and Korean |

The editor does the editing. Files, language servers and debuggers stay in your application, which answers the questions of the editor through one trait, `LanguageHost`.

## Installation

```toml
[dependencies]
onnode-editor = { git = "https://github.com/sicmy/onnode-editor", tag = "v0.4.3" }
gpui = "=0.3.0"
gpui_platform = "=0.3.0"
gpui-component = "=1.2.0"
```

- Rust 1.100.1 or later, and on Windows the Visual Studio C++ build tools
- The same versions of GPUI and gpui-component as above, because GPUI changes between versions

## Usage

```rust
// Once, when the application starts.
onnode_editor::init(cx);

// In the function that opens the window.
let document = Document {
    key: DocumentKey { id: "hello.ts".into(), generation: 1 },
    text: "const greeting = 'hello';\n".into(),
    language: Language::TypeScript,
    read_only: false,
};
let editor = cx.new(|cx| CodeEditor::new(document, window, cx));

// The content of the window has to be in a Root of gpui-component.
cx.new(|cx| Root::new(editor, window, cx))
```

The whole program is in [`editor/examples/minimal.rs`](editor/examples/minimal.rs). For saving, language services and late answers read the [integration guide](docs/INTEGRATION.md).

The editor speaks English. For Korean call `gpui_component::set_locale("ko")` before you open it.

## Demo

```powershell
git clone https://github.com/sicmy/onnode-editor
cd onnode-editor
cargo run -p onnode-editor-demo
```

The first build takes some minutes. The demo has documents in memory and a stand-in for a language service:

- Type `app.` for completion.
- On `trim`, press F12 for its definition or F2 to rename it.
- Press Ctrl+K Ctrl+D to compare with the saved text, and Ctrl+\ for two panes.

## Keys

| Keys | Command |
|---|---|
| Ctrl+Space / Ctrl+Shift+Space | Completion / signature help |
| F12 / Alt+F12 / Shift+F12 | Definition / peek / references |
| F2 / Ctrl+. | Rename / quick fixes |
| F8 / F9 | Next problem / breakpoint |
| Ctrl+D / Ctrl+Shift+L | Select the next / all occurrences |
| Ctrl+Alt+Shift+arrows | Column selection |
| Alt+Enter | Select all that the search finds, within the selection if there is one |
| Ctrl+/ / Shift+Alt+A | Line comment / block comment |
| Ctrl+Shift+\\ | Go to the matching bracket |
| Ctrl+K Ctrl+0 / Ctrl+K Ctrl+J | Fold / unfold everything |
| Ctrl+Shift+O / Ctrl+G | Go to symbol / go to line |
| Ctrl+\\ / Shift+F6 | Two panes / the other pane |

While the search is open, blue marks beside the scrollbar show where the matches are. Alt+Enter selects all matches of the search. If a larger region is selected, only the matches in it are selected. Type to replace them. The Replace All button of the search always works on the whole document.

`keys` lists all commands and `set_keys` changes their keys.

## Contributing

Issues and pull requests are welcome. Before you send one, run what CI runs:

```powershell
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

The library is in [`editor`](editor) and the demo in [`demo`](demo). Changes between versions are in the [changelog](CHANGELOG.md).

## License

Copyright 2026-2027 OnNode. Licensed under the [Apache License 2.0](LICENSE).

Dependencies have licenses of their own, mostly MIT or Apache-2.0. One of them, `option-ext`, is under MPL-2.0: say where its source is when you distribute a program that contains it.
