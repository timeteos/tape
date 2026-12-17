use gpui::prelude::*;
use gpui::{Context, CursorStyle, MouseButton, MouseDownEvent, Pixels, div, px, rems};
use tape_app::{CatalogViewModel, GroupBy, RequestType, TagSelection};
use tape_core::TagId;

use crate::components::drag;
use crate::components::progress::{fraction, progress_ring, spinner};
use crate::components::rail::HIT_WIDTH;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    WindowCorners, ghost_icon_button, h_flex, icon, link_button, mono, sidebar_row, v_flex,
};
use crate::helpers::{format_bytes, format_total_duration};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Bounds of the sidebar's width, in pixels.
const SIDEBAR_MIN_WIDTH: f32 = 180.;
const SIDEBAR_MAX_WIDTH: f32 = 400.;
/// The height of the sidebar's last line, the local data toggle.
const FOOTER_HEIGHT: f32 = 22.;
/// The height of the knob, centered on the line over the toggle.
const KNOB_HEIGHT: f32 = 22.;

impl TapeRoot {
    pub(crate) fn render_filter_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let tags = self.tags_view.tags.clone();
        let home = self.tags_view.request == RequestType::Home;
        let selected = self.tags_view.request.selected_tags();
        let has_active_filter = selected.is_some();
        let show_points = selected.is_some_and(|ids| !ids.is_empty());

        let library_collapsed = self.is_library_section_collapsed;
        let tags_collapsed = self.is_tags_section_collapsed;
        let library_rows = [
            ("Tracks", Icon::AudioOn, GroupBy::Track),
            ("Albums", Icon::RecordStack, GroupBy::Album),
            ("Artists", Icon::Person, GroupBy::Artist),
        ];
        let home_row = sidebar_row(
            "home-row",
            home,
            icon(Icon::Home, 14., if home { t.icon } else { t.icon_muted }),
        )
        .child(div().flex_1().min_w_0().truncate().child("Home"))
        .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, _| {
            if event.button == MouseButton::Left {
                window.prevent_default();
                this.pressed_sidebar_request = Some(RequestType::Home);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, _| {
                if this.pressed_sidebar_request.take() == Some(RequestType::Home) {
                    this.show_catalog(RequestType::Home);
                }
            }),
        );

        let search_header = Self::sidebar_section_header(
            "search-section-header",
            "Search",
            false,
            Icon::MagnifyingGlass,
            Some(
                mono(div())
                    .flex_none()
                    .text_xs()
                    .font_weight(gpui::FontWeight::NORMAL)
                    .text_color(t.text_muted)
                    .child(if cfg!(target_os = "macos") {
                        "⌘P"
                    } else {
                        "Ctrl-P"
                    })
                    .into_any_element(),
            ),
            cx.listener(|this, _, window, cx| this.open_search_modal(window, cx)),
        );
        let width = self.sidebar_width();
        // The right edge, dragged to resize; the global mouse handlers follow
        // the drag (`root/input.rs`). Last, to be over the rows.
        let resize_edge = div()
            .id("sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(4.))
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(|style| style.bg(theme().border_modal))
            .when(self.sidebar_resize.is_some(), |edge| {
                edge.bg(t.border_modal)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.sidebar_resize = Some((event.position.x, width));
                    cx.notify();
                }),
            );
        v_flex()
            .relative()
            .w(width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .bg(t.bg_panel)
            // Not padded above the corner: its last line, the toggle, is
            // centered text, which the curve does not reach.
            .map(|panel| WindowCorners::current().bottom_left().round(panel))
            .border_r_1()
            .border_color(t.border)
            .child(search_header)
            .child(home_row)
            .child(Self::sidebar_divider())
            .child(Self::sidebar_section_header(
                "library-section-header",
                "All Music",
                true,
                Self::disclosure_icon(library_collapsed),
                None,
                cx.listener(|this, _, _, cx| {
                    this.is_library_section_collapsed = !this.is_library_section_collapsed;
                    cx.notify();
                }),
            ))
            .when(!library_collapsed, |this| {
                this.child(v_flex().children(library_rows.into_iter().enumerate().map(
                    |(index, (label, row_icon, group))| {
                        let request = RequestType::FullLibrary(group);
                        let is_selected = self.tags_view.request == request;
                        let down_request = request.clone();
                        sidebar_row(
                            ("library-row", index),
                            is_selected,
                            icon(
                                row_icon,
                                14.,
                                if is_selected { t.icon } else { t.icon_muted },
                            ),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .capture_any_mouse_down(cx.listener(
                            move |this, event: &MouseDownEvent, window, _| {
                                if event.button == MouseButton::Left {
                                    window.prevent_default();
                                    this.pressed_sidebar_request = Some(down_request.clone());
                                }
                            },
                        ))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, _| {
                                if this.pressed_sidebar_request.take().as_ref() == Some(&request) {
                                    this.show_catalog(request.clone());
                                }
                            }),
                        )
                    },
                )))
            })
            .child(Self::sidebar_divider())
            .child(
                v_flex()
                    .when(!tags_collapsed, |this| this.flex_1().min_h_0())
                    .child(Self::sidebar_section_header(
                        "tags-section-header",
                        "Tags",
                        true,
                        Self::disclosure_icon(tags_collapsed),
                        Some(
                            h_flex()
                                .gap_1()
                                .when(has_active_filter, |this| {
                                    this.child(link_button(
                                        "tag-reset",
                                        "Reset",
                                        Some(Box::new(cx.listener(|this, _, _, _| {
                                            this.set_tag_filter(None);
                                        }))),
                                    ))
                                })
                                .child(ghost_icon_button(
                                    "new-tag-panel-button",
                                    Icon::Plus,
                                    cx.listener(|this, _, window, cx| {
                                        this.open_new_tag_modal(None, window, cx);
                                    }),
                                ))
                                .into_any_element(),
                        ),
                        cx.listener(|this, _, _, cx| {
                            this.is_tags_section_collapsed = !this.is_tags_section_collapsed;
                            cx.notify();
                        }),
                    ))
                    .when(!tags_collapsed, |this| {
                        this.child(
                            div()
                                .id("tag-panel-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(v_flex().children(tags.into_iter().enumerate().map(
                                    |(index, tag)| {
                                        let tag_id = tag.id.clone();
                                        let point_tag_id = tag.id.clone();
                                        let drop_tag_id = tag.id.clone();
                                        let drag_tag_id = tag.id.clone();
                                        let drag_tag_name = tag.name.clone();
                                        let is_selected =
                                            selected.is_some_and(|ids| ids.contains(&tag.id));
                                        let open_menu = Self::tag_context_menu_opener(&tag, cx);
                                        let files = tag.files;
                                        sidebar_row(
                                            ("tag-panel-row", index),
                                            is_selected,
                                            icon(Icon::Hash, 14., t.icon_muted),
                                        )
                                        // The whole row filters by the tag; only the
                                        // trailing dot has the "add to selection" click.
                                        .on_click(cx.listener(move |this, _, _, _| {
                                            if let Some(next) = next_tag_filter(
                                                TagClickField::Text,
                                                tag_id.clone(),
                                                this.requested_view().selected_tags(),
                                            ) {
                                                this.set_tag_filter(next);
                                            }
                                        }))
                                        .on_mouse_down(gpui::MouseButton::Right, open_menu)
                                        .map(|row| {
                                            drag::tag_drag_source(
                                                row,
                                                drag_tag_id,
                                                drag_tag_name.into(),
                                                cx,
                                            )
                                        })
                                        .map(|row| drag::tag_drop_target(row, drop_tag_id, cx))
                                        .child(div().flex_1().min_w_0().truncate().child(tag.name))
                                        .when(files.downloading > 0 || files.pending > 0, |row| {
                                            if files.downloading == 0 {
                                                row.child(spinner(
                                                    ("tag-download-spinner", index),
                                                    12.,
                                                    t.accent,
                                                ))
                                            } else {
                                                row.child(progress_ring(
                                                    12.,
                                                    Some(fraction(files.local_bytes, files.bytes)),
                                                    t.accent,
                                                ))
                                            }
                                        })
                                        .child(
                                            h_flex()
                                                .id(("tag-panel-point", index))
                                                .w(px(14.))
                                                .h(px(14.))
                                                .flex_none()
                                                .justify_center()
                                                .child(
                                                    div()
                                                        .w(px(7.))
                                                        .h(px(7.))
                                                        .rounded_full()
                                                        .bg(if is_selected {
                                                            t.accent
                                                        } else {
                                                            t.text_faint
                                                        })
                                                        .when(!show_points, |this| {
                                                            this.invisible()
                                                        }),
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(next) = next_tag_filter(
                                                        TagClickField::PointIndicator,
                                                        point_tag_id.clone(),
                                                        this.requested_view().selected_tags(),
                                                    ) {
                                                        this.set_tag_filter(next);
                                                    }
                                                })),
                                        )
                                    },
                                ))),
                        )
                    }),
            )
            .when(
                self.library_info_view
                    .devices
                    .iter()
                    .any(|d| !d.this_device)
                    || self.catalog_view.availability().is_some(),
                |panel| panel.child(self.render_availability_selector(cx)),
            )
            .child(self.render_local_only_toggle(cx))
            .child(resize_edge)
            .into_any_element()
    }

    pub(crate) fn availability_device_name(&self) -> Option<&str> {
        let id = self.catalog_view.availability()?.device.to_string();
        Some(
            self.library_info_view
                .devices
                .iter()
                .find(|d| d.id == id)
                .map_or("Unknown device", |d| d.name.as_str()),
        )
    }

    fn render_availability_selector(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let selected = self
            .catalog_view
            .availability()
            .map(|reports| reports.device);
        let devices = &self.library_info_view.devices;
        let name = self.availability_device_name().unwrap_or("this device");
        let open = self.availability_menu_open;
        let mut menu = v_flex()
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(t.border)
            .text_xs();
        if open {
            let options = std::iter::once((None, "This device")).chain(
                devices.iter().filter(|d| !d.this_device).filter_map(|d| {
                    let id = u64::from_str_radix(&d.id, 16).ok()?;
                    Some((Some(tape_core::ops::DeviceId(id)), d.name.as_str()))
                }),
            );
            for (index, (device, label)) in options.enumerate() {
                menu = menu.child(
                    div()
                        .id(("availability-choice", index))
                        .px(px(12.))
                        .py(px(4.))
                        .truncate()
                        .text_color(if selected == device {
                            t.accent
                        } else {
                            t.text_muted
                        })
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text_primary))
                        .child(label.to_owned())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.availability_menu_open = false;
                            if selected != device {
                                this.dispatch(tape_app::AppCommand::Catalog(
                                    tape_app::CatalogCommand::ViewAvailability(device),
                                ));
                            }
                            cx.notify();
                        })),
                );
            }
        }
        menu.child(
            h_flex()
                .id("availability-selector")
                .px(px(12.))
                .h(px(28.))
                .gap(px(5.))
                .cursor_pointer()
                .text_color(if selected.is_some() {
                    t.accent
                } else {
                    t.text_muted
                })
                .hover(|s| s.text_color(t.text_primary))
                .child(div().min_w_0().truncate().child(format!("Files on {name}")))
                .child(if open { "▴" } else { "▾" })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.availability_menu_open = !this.availability_menu_open;
                    cx.notify();
                })),
        )
        .into_any_element()
    }

    /// The sidebar's width: as dragged, else as saved, within its bounds.
    pub(crate) fn sidebar_width(&self) -> Pixels {
        let width = self
            .sidebar_width
            .map_or(f32::from(self.settings.sidebar_width), |width| {
                width.as_f32()
            });
        px(width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH))
    }

    /// At the bottom of the sidebar, a line of text that switches the lists
    /// between the whole library and what is on this device. It names the
    /// mode a click shows, beside the tags' dot: lit while only local files
    /// are shown.
    fn render_local_only_toggle(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let local_only = self.requested_local_only();
        h_flex()
            .id("local-only")
            .w_full()
            .h(px(FOOTER_HEIGHT))
            .flex_none()
            .mt_auto()
            .px(px(12.))
            .gap(px(6.))
            .justify_center()
            .border_t_1()
            .border_color(t.border)
            .cursor_pointer()
            .text_xs()
            .text_color(t.text_muted)
            .hover(|style| style.text_color(theme().text_primary))
            .child(div().min_w_0().truncate().child(if local_only {
                "Show all library"
            } else {
                "Only show local data"
            }))
            .child(
                div()
                    .size(px(7.))
                    .flex_none()
                    .rounded_full()
                    .bg(if local_only { t.accent } else { t.text_faint }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_local_only(!this.requested_local_only());
                cx.notify();
            }))
            .into_any_element()
    }

    /// A tab at the bottom of the catalog's left gutter, under the rail (which
    /// takes the middle of the list's height) and away from the header's
    /// controls, that shows or hides the sidebar as Ctrl-B / ⌘B does. A box
    /// outlined as the sidebar is, with no left line (the sidebar's edge, or
    /// the window's while it is hidden, is that side) and rounded away from
    /// it, centered on the line over the sidebar's last line, the local data
    /// toggle. 80% of the gutter wide, with a chevron pointing where the
    /// sidebar goes.
    pub(crate) fn render_sidebar_knob(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let open = self.is_filter_panel_open;
        let shortcut = if cfg!(target_os = "macos") {
            "⌘B"
        } else {
            "Ctrl-B"
        };
        h_flex()
            .id("sidebar-knob")
            .absolute()
            .bottom(px(FOOTER_HEIGHT - KNOB_HEIGHT / 2.))
            .left_0()
            .w(HIT_WIDTH * 0.8)
            .h(px(KNOB_HEIGHT))
            .justify_center()
            .border_1()
            .border_l_0()
            .border_color(t.border)
            .rounded_r(px(4.))
            .bg(t.bg_base)
            .cursor_pointer()
            .hover(|style| style.bg(theme().ghost_hover))
            .child(icon(
                if open {
                    Icon::ChevronLeft
                } else {
                    Icon::ChevronRight
                },
                12.,
                t.icon_muted,
            ))
            .tooltip(Tooltip::builder(
                if open { "Hide sidebar" } else { "Show sidebar" }.into(),
                vec![shortcut.into()],
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.is_filter_panel_open = !this.is_filter_panel_open;
                cx.notify();
            }))
            .into_any_element()
    }

    /// The size of the listing shown, as parts to join with " · ": "49
    /// albums", "3 h 12 min", "1.2 GB", the last being what of it is
    /// downloaded on this device. None for a page.
    pub(crate) fn listing_summary(&self) -> Option<Vec<String>> {
        let listing = self.catalog_view.listing()?;
        let (count, totals) = (listing.total_count, listing.totals);
        let (one, many) = match &self.catalog_view {
            CatalogViewModel::Tracks(_) => ("track", "tracks"),
            CatalogViewModel::Albums(_) => ("album", "albums"),
            CatalogViewModel::Artists(_) => ("artist", "artists"),
            CatalogViewModel::Home(_) => return None,
        };
        let mut parts = vec![format!("{count} {}", if count == 1 { one } else { many })];
        if totals.duration_seconds > 0 {
            parts.push(format_total_duration(totals.duration_seconds));
        }
        parts.push(format_bytes(totals.downloaded_bytes));
        Some(parts)
    }

    /// Zed `ListHeader`-style collapsible section header.
    /// Section title of the sidebar (Search, Library, Tags), with a leading
    /// icon and an optional end slot. Clicking the title runs `on_click`.
    /// `section` is a small upper-case mono label (Library, Tags); the other
    /// is brighter and bolder than the rows below it.
    fn sidebar_section_header(
        id: &'static str,
        label: &'static str,
        section: bool,
        leading_icon: Icon,
        end_slot: Option<gpui::AnyElement>,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        h_flex()
            .id(id)
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .justify_between()
            .cursor_pointer()
            .when(section, |this| {
                mono(this)
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_faint)
            })
            .when(!section, |this| {
                this.text_size(rems(13. / 16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
            })
            .hover(|style| style.bg(theme().ghost_hover))
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(icon(leading_icon, 14., t.icon))
                    .child(if section {
                        label.to_uppercase()
                    } else {
                        label.to_owned()
                    }),
            )
            .children(end_slot)
            .on_click(on_click)
            .into_any_element()
    }

    fn disclosure_icon(collapsed: bool) -> Icon {
        if collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        }
    }

    /// A very light horizontal rule between sidebar sections.
    pub(crate) fn sidebar_divider() -> gpui::AnyElement {
        div()
            .flex_none()
            .mx_2()
            .my_1()
            .h(px(1.))
            .bg(theme().divider)
            .into_any_element()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagClickField {
    Text,
    PointIndicator,
}

fn next_tag_filter(
    field: TagClickField,
    clicked_tag_id: TagId,
    selected_tags: Option<&[TagId]>,
) -> Option<Option<TagSelection>> {
    let mut next = selected_tags.unwrap_or_default().to_vec();
    let is_selected = next.contains(&clicked_tag_id);
    match (field, is_selected, next.len()) {
        (TagClickField::PointIndicator, _, 0) => return None,
        (TagClickField::Text, true, 1) => return Some(None),
        (TagClickField::Text, false, 0 | 1) => next.clear(),
        _ => {}
    }
    if is_selected {
        next.retain(|id| *id != clicked_tag_id);
    } else {
        next.push(clicked_tag_id);
    }
    Some(Some(TagSelection::new(next)))
}
