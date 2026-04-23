use gpui::prelude::*;
use gpui::{Context, Decorations, MouseButton, Window, WindowControlArea, div, px};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Corner radius shared with the root element so both halves of the window
/// chrome agree on the same curvature (top corners here, bottom in root.rs).
const APP_ROUNDING: gpui::Pixels = px(8.0);

impl TapeRoot {
    pub(crate) fn render_window_header(
        &self,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let decorations = window.window_decorations();

        // The header is the topmost visual band of the window. Because we use
        // client-side decorations, it is responsible for:
        //   1. Rounding its top corners to match the window shape.
        //   2. Providing a drag area so the user can move the window.
        //   3. Hosting the window control buttons (minimize / maximize / close)
        //      on non-macOS platforms.
        //
        // Top-corner rounding is tiling-aware: when the window is tiled or
        // maximised, the compositor sets `tiling` flags and the corresponding
        // corners become square so the header sits flush against the screen
        // edge.  The bottom corners are handled by the root element.
        div()
            .id("window-header")
            .w_full()
            .h(px(36.))
            .px_3()
            .bg(t.bg_header)
            .border_b_1()
            .border_color(t.border)
            .map(|d| match decorations {
                Decorations::Server => d,
                Decorations::Client { tiling } => d
                    .when(!(tiling.top || tiling.left), |d| d.rounded_tl(APP_ROUNDING))
                    .when(!(tiling.top || tiling.right), |d| {
                        d.rounded_tr(APP_ROUNDING)
                    }),
            })
            .flex()
            .items_center()
            .child(
                div()
                    .id("window-drag-area")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    // Make the drag area behave like a native titlebar: single
                    // click-and-drag moves the window, double-click toggles
                    // maximise.  `WindowControlArea::Drag` tells the compositor
                    // this region is the drag handle (needed for CSD on Wayland).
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
