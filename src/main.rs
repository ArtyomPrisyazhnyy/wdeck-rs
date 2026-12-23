//! Wdeck host application (Windows + macOS) built with GPUI.

mod platform;
mod protocol;
mod ui;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use ui::WdeckApp;

fn main() {
    application().run(|cx: &mut App| {
        // Quit when the last window is closed.
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Wdeck".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(|_| WdeckApp::new()),
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
