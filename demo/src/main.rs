//! The window of the demo: three documents, one of them in the editor.

// Without this Windows opens a console window next to it.
#![windows_subsystem = "windows"]

use gpui::{px, size, App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_component::Root;
use onnode_editor_demo::{
    desk::{self, Desk},
    measure::Measure,
    wording::{set_language, t},
};
use std::time::Duration;

const EVENT: &str =
    "// 조회 버튼 😀\r\nfunction btnSearch_onclick() {\r\n  app.\r\n  trim(' a ');\r\n}\r\n/* 끝 */\r\n";
const COMMON: &str = "export function trim(value: string) {\r\n  return value.trim();\r\n}\r\n";

const PAGE: &str = "<!-- 화면 😀 -->\r\n<style>\r\n  .grid { color: red; }\r\n</style>\r\n<script>\r\n  const count = 1;\r\n  app.wrong;\r\n</script>\r\n<p>app.wrong</p>\r\n";

fn main() {
    let mut arguments = std::env::args().skip(1);
    let measure = arguments
        .next()
        .filter(|first| first == "--measure")
        .and_then(|_| arguments.next());
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx: &mut App| {
            set_language();
            desk::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(960.), px(640.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("OnNode Editor demo".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opened = cx.open_window(options, move |window, cx| {
                if let Some(file) = measure {
                    let measure = cx.new(|cx| Measure::new(window, cx, file));
                    return cx.new(|cx| Root::new(measure, window, cx));
                }
                let desk = cx.new(|cx| {
                    let texts = [
                        (t("Search button", "조회 버튼"), EVENT),
                        (t("Shared functions", "공통 함수"), COMMON),
                        (t("Page.html", "화면.html"), PAGE),
                    ];
                    let mut desk = Desk::new(&texts, window, cx);
                    desk.delay = Some(Duration::from_millis(800));
                    desk.folder = std::env::var_os("ONNODE_STORED").map(Into::into);
                    desk
                });
                window.on_window_should_close(cx, {
                    let desk = desk.clone();
                    move |window, cx| desk.update(cx, |desk, cx| desk.may_close(window, cx))
                });
                cx.new(|cx| Root::new(desk, window, cx))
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
