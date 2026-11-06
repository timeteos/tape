use gpui::prelude::*;
use gpui::{Context, Decorations, MouseButton, Window, WindowControlArea, div, px};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Corner radius shared with the root element so both halves of the window
/// chrome agree on the same curvature (top corners here, bottom in root.rs).
const APP_ROUNDING: gpui::Pixels = px(8.0);

/// Room for the macOS window buttons drawn over the left of the header
/// (positioned in lib.rs). Same value as Zed on macOS 26.
const TRAFFIC_LIGHT_PADDING: gpui::Pixels = px(78.0);

impl TapeRoot {
    pub(crate) fn render_window_header(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let decorations = window.window_decorations();
        let library_name = self.library_info_view.library_name.clone();
        // macOS draws its window buttons on the left (hidden in full screen),
        // so the menu button moves to the right end of the header there.
        let macos = cfg!(target_os = "macos");
        let traffic_lights = macos && !window.is_fullscreen();
        let settings_button = |cx: &mut Context<Self>| {
            Self::ghost_icon_button(
                "settings-menu-button",
                Icon::Menu,
                cx.listener(|this, _, _, cx| {
                    this.open_settings_modal();
                    cx.notify();
                }),
            )
        };

        // The header is the topmost visual band of the window. Because we use
        // client-side decorations, it is responsible for:
        //   1. Rounding its top corners to match the window shape.
        //   2. Providing a drag area so the user can move the window.
        //   3. Hosting the window control buttons (minimize / maximize / close)
        //      on non-macOS platforms, and leaving room for the native ones
        //      on macOS.
        //
        // Top-corner rounding is tiling-aware: when the window is tiled or
        // maximised, the compositor sets `tiling` flags and the corresponding
        // corners become square so the header sits flush against the screen
        // edge.  The bottom corners are handled by the root element.
        div()
            .id("window-header")
            .w_full()
            .h(t.title_bar_height)
            .map(|d| {
                if traffic_lights {
                    d.pl(TRAFFIC_LIGHT_PADDING)
                } else {
                    d.pl_2()
                }
            })
            .when(macos, |d| d.pr_2())
            .bg(t.bg_title_bar)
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
            .when(!macos, |d| d.child(settings_button(cx)))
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
                    .child(div()),
            )
            .child(
                div()
                    .id("library-header-info")
                    .flex_none()
                    .h(px(22.))
                    .px(px(6.))
                    .rounded_sm()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(t.text_primary)
                    .hover(|style| style.bg(theme().ghost_hover))
                    .active(|style| style.bg(theme().ghost_selected))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_library_info_modal();
                        cx.notify();
                    }))
                    .child(library_name),
            )
            .when(macos, |d| d.child(settings_button(cx)))
            .when(cfg!(not(target_os = "macos")), |this| {
                let maximize_icon = if window.is_maximized() {
                    Icon::GenericRestore
                } else {
                    Icon::GenericMaximize
                };
                this.child(
                    div()
                        .flex_none()
                        .h_full()
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(Self::window_button(
                            "window-minimize",
                            Icon::GenericMinimize,
                            WindowControlArea::Min,
                            |_, window, _| window.minimize_window(),
                        ))
                        .child(Self::window_button(
                            "window-maximize",
                            maximize_icon,
                            WindowControlArea::Max,
                            |_, window, _| window.zoom_window(),
                        ))
                        .child(Self::window_button(
                            "window-close",
                            Icon::GenericClose,
                            WindowControlArea::Close,
                            |_, window, _| window.remove_window(),
                        )),
                )
            })
            .into_any_element()
    }
}
