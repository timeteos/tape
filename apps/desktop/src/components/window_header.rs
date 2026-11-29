use gpui::prelude::*;
use gpui::{Context, MouseButton, Window, WindowControlArea, div, px};
use tape_app::TapeMode;

use crate::components::ui::{
    WindowCorners, ghost_icon_button, h_flex, icon, link_button, window_button,
};
use crate::icons::Icon;
use crate::root::{LibraryOnboardingModal, TapeRoot};
use crate::theme::theme;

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
        // macOS draws its window buttons on the left (hidden in full screen),
        // so the header actions sit at the right end there, and at the left
        // end elsewhere.
        let macos = cfg!(target_os = "macos");
        let traffic_lights = macos && !window.is_fullscreen();
        let actions = self.render_header_actions(cx);
        let (leading_actions, trailing_actions) = if macos {
            (None, Some(actions))
        } else {
            (Some(actions), None)
        };

        // The header is the topmost visual band of the window. Because we use
        // client-side decorations, it is responsible for:
        //   1. Rounding its top corners to match the window shape.
        //   2. Providing a drag area so the user can move the window.
        //   3. Hosting the app/library actions (render_header_actions).
        //   4. Hosting the window control buttons (minimize / maximize / close)
        //      on non-macOS platforms, and leaving room for the native ones
        //      on macOS.
        //
        // Top-corner rounding is tiling-aware (`WindowCorners`): a corner
        // against a tiled screen edge stays square.
        h_flex()
            .id("window-header")
            .w_full()
            .h(t.title_bar_height)
            .map(|d| {
                if traffic_lights {
                    d.pl(TRAFFIC_LIGHT_PADDING)
                } else {
                    d.pl(px(8.))
                }
            })
            .when(macos, |d| d.pr(px(8.)))
            .bg(t.bg_title_bar)
            .border_b_1()
            .border_color(t.border)
            .map(|d| WindowCorners::current().top().round(d))
            .children(leading_actions)
            .child(
                h_flex()
                    .id("window-drag-area")
                    .flex_1()
                    .h_full()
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
            .children(trailing_actions)
            .when(cfg!(not(target_os = "macos")), |this| {
                let maximize_icon = if window.is_maximized() {
                    Icon::GenericRestore
                } else {
                    Icon::GenericMaximize
                };
                this.child(
                    h_flex()
                        .flex_none()
                        .h_full()
                        .px(px(12.))
                        .gap_3()
                        .child(window_button(
                            "window-minimize",
                            Icon::GenericMinimize,
                            WindowControlArea::Min,
                            |_, window, _| window.minimize_window(),
                        ))
                        .child(window_button(
                            "window-maximize",
                            maximize_icon,
                            WindowControlArea::Max,
                            |_, window, _| window.zoom_window(),
                        ))
                        .child(window_button(
                            "window-close",
                            Icon::GenericClose,
                            WindowControlArea::Close,
                            |_, window, _| window.remove_window(),
                        )),
                )
            })
            .into_any_element()
    }

    /// App settings, music import, library care and the library: the same order on every
    /// platform, whichever end of the header they sit at.
    fn render_header_actions(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        // The library actions need an open library: none in onboarding.
        let library_open = self.app_mode == TapeMode::App;
        // Only a device with an importer can import (ADR 0006).
        let can_import = library_open && self.status_view.can_import;
        let downloads = self.downloads_view.active;
        let macos = cfg!(target_os = "macos");

        h_flex()
            .id("header-actions")
            .flex_none()
            .gap_1()
            // On the outer side of the actions (right-aligned on macOS, left
            // elsewhere), so that its coming and going moves no other button.
            .when(downloads && macos, |d| {
                d.child(self.render_downloads_button(cx))
            })
            .when(
                matches!(self.app_mode, TapeMode::App | TapeMode::Onboarding),
                |d| {
                    d.child(ghost_icon_button(
                        "header-app-settings",
                        Icon::Settings,
                        cx.listener(|this, _, window, cx| this.open_settings_modal(window, cx)),
                    ))
                },
            )
            .when(can_import, |d| {
                d.child(ghost_icon_button(
                    "header-import-music",
                    Icon::FolderPlus,
                    cx.listener(|this, _, window, cx| {
                        this.open_library_onboarding_modal(
                            LibraryOnboardingModal::ImportMusic,
                            window,
                            cx,
                        );
                    }),
                ))
            })
            .when(library_open, |d| {
                d.child(link_button(
                    "header-library-care",
                    "Library care",
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.open_library_care(window, cx);
                    }))),
                ))
            })
            // The library name with a chevron, so it reads as a button that
            // opens the library settings.
            .when(library_open, |d| {
                d.child(
                    h_flex()
                        .id("header-library-settings")
                        .flex_none()
                        .h(px(22.))
                        .pl(px(6.))
                        .pr(px(4.))
                        .gap(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(t.text_primary)
                        .hover(|style| style.bg(theme().ghost_hover))
                        .active(|style| style.bg(theme().ghost_selected))
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_library_info_modal(window, cx);
                        }))
                        .child(icon(Icon::RecordStack, 14., t.icon))
                        .child(self.library_info_view.library_name.clone())
                        .child(icon(Icon::ChevronDown, 12., t.icon)),
                )
            })
            .when(downloads && !macos, |d| {
                d.child(self.render_downloads_button(cx))
            })
            .into_any_element()
    }
}
