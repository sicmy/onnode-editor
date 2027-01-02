//! The smallest host: one document in a window, and its text on the console after every change.
//!
//! cargo run -p onnode-editor --example minimal

use gpui::{App, AppContext as _, Focusable as _, TitlebarOptions, WindowOptions};
use gpui_component::Root;
use onnode_editor::{CodeEditor, Document, DocumentKey, EditorEvent, Language};

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        onnode_editor::init(cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("OnNode Editor example".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let document = Document {
                key: DocumentKey {
                    id: "hello.ts".into(),
                    generation: 1,
                },
                text: "const greeting = '안녕하세요';\n".into(),
                language: Language::TypeScript,
                read_only: false,
            };
            let editor = cx.new(|cx| CodeEditor::new(document, window, cx));
            cx.subscribe(&editor, |editor, event, cx| {
                if let EditorEvent::Edited(_) = event
                    && let Ok(snapshot) = editor.update(cx, |editor, cx| editor.snapshot(cx))
                {
                    println!("version {}: {}", snapshot.version.0, snapshot.text);
                }
            })
            .detach();
            editor.focus_handle(cx).focus(window, cx);
            cx.new(|cx| Root::new(editor, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("window: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}
