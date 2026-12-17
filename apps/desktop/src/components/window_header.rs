use gpui::prelude::*;
use gpui::{
    Context, Div, MouseButton, Pixels, Point, SharedString, Stateful, Window, WindowControlArea,
    div, px, rems,
};
use tape_app::TapeMode;

use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    WindowCorners, ghost_icon_button, h_flex, icon, link_button, v_flex, window_button,
};
use crate::icons::Icon;
use crate::root::{LibraryOnboardingModal, Overlay, TapeRoot};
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
        let update_button = self.render_update_header_button(cx);
        // The update button sits next to the window buttons on every platform
        // (right of the traffic lights on macOS, left of min/max/close elsewhere),
        // opposite the header actions so it never shifts them.
        let (leading_actions, trailing_actions) = if macos {
            (update_button, Some(actions))
        } else {
            (Some(actions), update_button)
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
            .when(
                self.app_mode == TapeMode::App
                    && self.current_track_title().is_none()
                    && self.has_player_choices(),
                |header| {
                    let label = match self.remote_player_name() {
                        Some(name) if !self.remote.connected => format!("{name} · Disconnected"),
                        Some(name) => name.to_owned(),
                        None => "Choose player".to_owned(),
                    };
                    header.child(
                        h_flex()
                            .id("idle-player-picker")
                            .gap_2()
                            .px_2()
                            .mr_2()
                            .h(px(26.))
                            .rounded_md()
                            .text_xs()
                            .text_color(if self.remote.device.is_some() {
                                t.accent
                            } else {
                                t.text_muted
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(theme().ghost_hover))
                            .child(icon(Icon::AudioOn, 14., t.icon_muted))
                            .child(div().max_w(px(210.)).truncate().child(label))
                            .child(icon(Icon::ChevronDown, 10., t.icon_muted))
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                                this.open_output_menu(event.position(), window, cx)
                            })),
                    )
                },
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
        let importing = self.shows_import_button();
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
            .when(importing && macos, |d| {
                d.child(self.render_import_button(cx))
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
            .when(importing && !macos, |d| {
                d.child(self.render_import_button(cx))
            })
            .when(downloads && !macos, |d| {
                d.child(self.render_downloads_button(cx))
            })
            .into_any_element()
    }

    fn render_update_header_button(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let crate::updater::UpdateState::ReadyToRestart { release, .. } = &self.update_state else {
            return None;
        };

        let lines: Vec<SharedString> = vec!["Click to restart and apply the update".into()];
        let title: SharedString = format!("Tape {} ready", release.tag).into();
        let t = theme();

        Some(
            h_flex()
                .id("header-restart-update")
                .flex_none()
                .h(px(22.))
                .px(px(8.))
                .gap(px(5.))
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(t.accent)
                .bg(t.ghost_selected)
                .hover(|style| style.bg(theme().ghost_hover))
                .tooltip(Tooltip::builder(title, lines))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.restart_for_update(cx);
                }))
                .child(icon(Icon::ArrowDown, 12., t.accent))
                .child("Restart to update")
                .into_any_element(),
        )
    }
}

/// A header button showing how far something is, the downloads or the
/// import: `ring` around `glyph`, a tooltip of a title and lines. It opens
/// `popover` centered under it, below the header (the menu snaps inside the
/// window near its edges), or closes it if `open`.
pub(crate) fn header_progress_button(
    id: &'static str,
    ring: gpui::AnyElement,
    glyph: impl IntoElement,
    tooltip: (&'static str, Vec<SharedString>),
    open: bool,
    popover: fn(Point<Pixels>) -> Overlay,
    cx: &mut Context<TapeRoot>,
) -> Stateful<Div> {
    let t = theme();
    h_flex()
        .id(id)
        .flex_none()
        .w(px(22.))
        .h(px(22.))
        .relative()
        .rounded_sm()
        .cursor_pointer()
        .justify_center()
        .when(open, |this| this.bg(t.ghost_selected))
        .hover(|style| style.bg(theme().ghost_hover))
        .active(|style| style.bg(theme().ghost_selected))
        .child(ring)
        .child(
            h_flex()
                .absolute()
                .size_full()
                .justify_center()
                .child(glyph),
        )
        .tooltip(Tooltip::builder(tooltip.0.into(), tooltip.1))
        .on_click(
            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                if open {
                    this.close_overlay(window, cx);
                    return;
                }
                let position = gpui::point(
                    event.position().x - px(POPOVER_WIDTH / 2.),
                    theme().title_bar_height + px(4.),
                );
                this.open_overlay(popover(position), window, cx);
            }),
        )
}

/// The width of a header button's popover.
const POPOVER_WIDTH: f32 = 280.;

/// The card of a header button's popover, a little less padded at the
/// bottom when its last row is a [`header_popover_footer`].
pub(crate) fn header_popover(id: &'static str, footer: bool) -> Stateful<Div> {
    let t = theme();
    v_flex()
        .id(id)
        .w(px(POPOVER_WIDTH))
        .px(px(12.))
        .pt(px(10.))
        .pb(px(if footer { 4. } else { 10. }))
        .gap(px(12.))
        .bg(t.bg_surface)
        .border_1()
        .border_color(t.border_modal)
        .rounded_lg()
        .shadow_lg()
        .text_size(rems(13. / 16.))
        .text_color(t.text_primary)
}

/// The last row of a header button's popover: its links, at the right,
/// under a divider.
pub(crate) fn header_popover_footer(links: impl IntoElement) -> Div {
    h_flex()
        .justify_end()
        .pt(px(6.))
        .mr(px(-6.))
        .border_t_1()
        .border_color(theme().divider)
        .child(links)
}
