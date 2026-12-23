//! Main window: header with device status, 5x3 key grid and key inspector.

use gpui::{Context, Hsla, SharedString, Window, div, prelude::*, px, rgb};

use crate::platform::{self, PlatformBackend};
use crate::protocol::{DEFAULT_BAUD, KEY_COUNT};

pub const GRID_COLS: usize = 5;
pub const GRID_ROWS: usize = 3;

mod theme {
    use gpui::{Rgba, rgb};

    pub fn bg() -> Rgba {
        rgb(0x16181d)
    }
    pub fn panel() -> Rgba {
        rgb(0x1e2128)
    }
    pub fn panel_alt() -> Rgba {
        rgb(0x252932)
    }
    pub fn border() -> Rgba {
        rgb(0x323743)
    }
    pub fn key() -> Rgba {
        rgb(0x2b303b)
    }
    pub fn key_hover() -> Rgba {
        rgb(0x363c49)
    }
    pub fn accent() -> Rgba {
        rgb(0x4f8cff)
    }
    pub fn text() -> Rgba {
        rgb(0xe6e8ee)
    }
    pub fn text_muted() -> Rgba {
        rgb(0x8b91a1)
    }
    pub fn offline() -> Rgba {
        rgb(0xe0a23a)
    }
}

/// Placeholder model of one key on the current page.
#[derive(Clone, Debug)]
pub struct KeyConfig {
    pub label: SharedString,
    pub color: Hsla,
}

impl KeyConfig {
    fn new(label: impl Into<SharedString>, color: u32) -> Self {
        Self {
            label: label.into(),
            color: rgb(color).into(),
        }
    }
}

pub struct WdeckApp {
    keys: Vec<KeyConfig>,
    selected: usize,
    /// Serial port of the connected device, if any.
    port: Option<SharedString>,
    backend: Box<dyn PlatformBackend>,
}

impl WdeckApp {
    pub fn new() -> Self {
        let labels = [
            "Mute Mic", "Camera", "Screen", "Record", "Stream", "Chat", "Music", "Vol -", "Vol +",
            "Mute", "Folder", "Browser", "Terminal", "Lock", "Settings",
        ];
        let palette = [
            0x3b5bdb, 0x7048e8, 0xae3ec9, 0xd6336c, 0xe8590c, 0xf08c00, 0x66a80f, 0x2f9e44,
            0x0ca678, 0x1098ad, 0x1c7ed6, 0x4263eb, 0x5f3dc4, 0x9c36b5, 0xc2255c,
        ];
        let keys = labels
            .iter()
            .zip(palette)
            .map(|(label, color)| KeyConfig::new(*label, color))
            .collect();
        debug_assert_eq!(labels.len(), KEY_COUNT);

        Self {
            keys,
            selected: 0,
            port: None,
            backend: platform::default_backend(),
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.keys.len() && index != self.selected {
            self.selected = index;
            cx.notify();
        }
    }

    fn render_header(&self) -> impl IntoElement {
        let (status_color, status_text) = match &self.port {
            Some(port) => (theme::accent(), format!("Connected on {port}")),
            None => (
                theme::offline(),
                format!("No device (USB serial @ {DEFAULT_BAUD} baud)"),
            ),
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(52.))
            .px_4()
            .bg(theme::panel())
            .border_b_1()
            .border_color(theme::border())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(div().text_lg().child("Wdeck"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme::text_muted())
                            .child("Page 1"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(theme::panel_alt())
                    .text_sm()
                    .child(div().size(px(8.)).rounded_full().bg(status_color))
                    .child(status_text),
            )
    }

    fn render_key(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let key = &self.keys[index];
        let selected = index == self.selected;

        div()
            .id(("key", index))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .rounded_lg()
            .bg(theme::key())
            .border_2()
            .border_color(if selected {
                theme::accent()
            } else {
                theme::border()
            })
            .cursor_pointer()
            .hover(|style| style.bg(theme::key_hover()))
            .on_click(cx.listener(move |this, _event, _window, cx| this.select(index, cx)))
            .child(div().size(px(28.)).rounded_md().bg(key.color))
            .child(div().text_sm().child(key.label.clone()))
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_muted())
                    .child(format!("#{index}")),
            )
    }

    fn render_grid(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut keys = Vec::with_capacity(self.keys.len());
        for index in 0..self.keys.len() {
            keys.push(self.render_key(index, cx));
        }
        div()
            .flex_1()
            .p_4()
            .grid()
            .grid_cols(GRID_COLS as u16)
            .grid_rows(GRID_ROWS as u16)
            .gap_3()
            .children(keys)
    }

    fn render_inspector(&self) -> impl IntoElement {
        let key = &self.keys[self.selected];
        let row = |name: &'static str, value: String| {
            div()
                .flex()
                .flex_row()
                .justify_between()
                .gap_2()
                .py_1()
                .border_b_1()
                .border_color(theme::border())
                .child(div().text_color(theme::text_muted()).child(name))
                .child(div().child(value))
        };
        let col = self.selected % GRID_COLS + 1;
        let row_idx = self.selected / GRID_COLS + 1;

        div()
            .flex()
            .flex_col()
            .w(px(260.))
            .p_4()
            .gap_2()
            .bg(theme::panel())
            .border_l_1()
            .border_color(theme::border())
            .text_sm()
            .child(div().text_base().child("Key inspector"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(96.))
                    .rounded_lg()
                    .bg(key.color)
                    .child(key.label.clone()),
            )
            .child(row("Index", self.selected.to_string()))
            .child(row("Position", format!("row {row_idx}, col {col}")))
            .child(row("Label", key.label.to_string()))
            .child(row("Action", "Not assigned".to_string()))
            .child(row("Platform", self.backend.name().to_string()))
            .child(
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(theme::text_muted())
                    .child("Click a key in the grid to select it."),
            )
    }
}

impl Render for WdeckApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .text_color(theme::text())
            .child(self.render_header())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_grid(cx))
                    .child(self.render_inspector()),
            )
    }
}
