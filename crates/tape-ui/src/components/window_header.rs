use gpui::prelude::*;
use gpui::{Context, MouseButton, WindowControlArea, div, px};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_window_header(&self, _cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        // Keep the draggable zone isolated from the system buttons; mixing them caused
        // click handling glitches on some platforms.
        div()
            .id("window-header")
            .w_full()
            .h(px(36.))
            .px_3()
            .bg(t.bg_header)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .child(
                div()
                    .id("window-drag-area")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, move |event, window, _| {
                        if event.click_count != 2 {
                            window.start_window_move();
                        }
                    })
                    .on_click(|event, window, _| {
                        if event.click_count() == 2 {
                            window.zoom_window();
                        }
                    })
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child("Tape"),
                    ),
            )
            .when(cfg!(not(target_os = "macos")), |this| {
                this.child(
                    div()
                        .flex_none()
                        .h_full()
                        .flex()
                        .items_center()
                        .child(Self::window_button(
                            "window-minimize",
                            Icon::WindowMinimize,
                            WindowControlArea::Min,
                            |_, window, _| window.minimize_window(),
                        ))
                        .child(Self::window_button(
                            "window-maximize",
                            Icon::WindowMaximize,
                            WindowControlArea::Max,
                            |_, window, _| window.zoom_window(),
                        ))
                        .child(Self::window_button(
                            "window-close",
                            Icon::WindowClose,
                            WindowControlArea::Close,
                            |_, window, _| window.remove_window(),
                        )),
                )
            })
            .into_any_element()
    }
}
