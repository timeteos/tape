use gpui::prelude::*;
use gpui::{Context, Decorations, MouseButton, Window, WindowControlArea, div, px};
use tape_app::PeerStatus;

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
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let decorations = window.window_decorations();
        let library_name = self.library_info_view.library_name.clone();
        let status = self.header_library_status();
        let connected_to_main_node = self.connected_to_main_node();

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
                    .id("settings-menu-button")
                    .flex_none()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded_md()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|style| style.bg(theme().bg_muted))
                    .child(Self::icon_image(Icon::Menu, 20.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_settings_modal();
                        cx.notify();
                    })),
            )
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
                    .h(px(30.))
                    .px_3()
                    .rounded_md()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .hover(|style| style.bg(theme().bg_muted))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_library_info_modal();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(library_name),
                    )
                    .child(
                        div()
                            .id("main-node-connection-dot")
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(if connected_to_main_node {
                                gpui::rgb(0x4ade80)
                            } else {
                                t.text_error
                            }),
                    )
                    .child(div().text_sm().text_color(t.text_muted).child(status)),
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

    fn header_library_status(&self) -> String {
        if self.library_info_view.last_error.is_some()
            || self.library_info_view.replication.last_error.is_some()
        {
            return "Needs attention".to_owned();
        }

        if !self.library_info_view.replication.active_tasks.is_empty() {
            return "Working".to_owned();
        }

        if self
            .library_info_view
            .replication
            .peers
            .iter()
            .any(|peer| peer.status == PeerStatus::Available)
        {
            return "Connected".to_owned();
        }

        if !self.library_info_view.replication.peers.is_empty() {
            return "Offline".to_owned();
        }

        "Local".to_owned()
    }

    fn connected_to_main_node(&self) -> bool {
        !self.library_info_view.is_main_node
            && self
                .library_info_view
                .replication
                .peers
                .iter()
                .any(|peer| peer.status == PeerStatus::Available)
    }
}
