//! Presentational primitives: buttons, icon, flex helpers, dialog card, modal
//! layer, badges. Components use them rather than building their own button,
//! card, backdrop or icon; add one here only when a second place needs it.
//! Dialog headings and warning notes support selection. Screens inside a
//! dialog share `subscreen_header` and `album_header` (`headers.rs`).

use std::sync::atomic::{AtomicU8, Ordering};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Decorations, Div, ElementId, MouseButton, MouseDownEvent, Pixels,
    Point, Rgba, SharedString, Stateful, Window, WindowControlArea, anchored, div, px, relative,
    rems, svg,
};

use crate::assets::MONO_FONT_FAMILY;
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::icons::Icon;
use crate::theme::theme;

mod artwork;
mod headers;
pub(crate) use artwork::{CoverResourceCache, artwork, artwork_anchored, artwork_img};
pub(crate) use headers::{album_header, subscreen_header};

pub(crate) type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The radius of the window's rounded corners.
pub(crate) const WINDOW_ROUNDING: Pixels = px(8.);

/// The window's rounded corners, as bits: top left, top right, bottom left,
/// bottom right. Set once per frame by the root, like the theme.
static WINDOW_CORNERS: AtomicU8 = AtomicU8::new(0);

/// Which corners of the window are rounded: with client-side decorations,
/// those not against a tiled screen edge. GPUI clips children to rectangles,
/// not to rounded corners, so each element painted into a corner of the
/// window rounds that corner itself.
#[derive(Clone, Copy)]
pub(crate) struct WindowCorners(u8);

impl WindowCorners {
    const TOP_LEFT: u8 = 1;
    const TOP_RIGHT: u8 = 2;
    const BOTTOM_LEFT: u8 = 4;
    const BOTTOM_RIGHT: u8 = 8;

    /// Reads them from the window and makes them [`Self::current`].
    pub(crate) fn publish(window: &Window) {
        let corners = match window.window_decorations() {
            Decorations::Server => 0,
            Decorations::Client { tiling } => [
                (!(tiling.top || tiling.left), Self::TOP_LEFT),
                (!(tiling.top || tiling.right), Self::TOP_RIGHT),
                (!(tiling.bottom || tiling.left), Self::BOTTOM_LEFT),
                (!(tiling.bottom || tiling.right), Self::BOTTOM_RIGHT),
            ]
            .into_iter()
            .filter(|(rounded, _)| *rounded)
            .fold(0, |bits, (_, corner)| bits | corner),
        };
        WINDOW_CORNERS.store(corners, Ordering::Relaxed);
    }

    pub(crate) fn current() -> Self {
        Self(WINDOW_CORNERS.load(Ordering::Relaxed))
    }

    /// Only its top corners.
    pub(crate) fn top(self) -> Self {
        Self(self.0 & (Self::TOP_LEFT | Self::TOP_RIGHT))
    }

    /// Only its bottom left corner.
    pub(crate) fn bottom_left(self) -> Self {
        Self(self.0 & Self::BOTTOM_LEFT)
    }

    /// Rounds `element`'s corners that are rounded corners of the window.
    pub(crate) fn round<E: Styled>(self, element: E) -> E {
        let radius = |corner: u8| {
            if self.0 & corner != 0 {
                WINDOW_ROUNDING
            } else {
                px(0.)
            }
        };
        element
            .rounded_tl(radius(Self::TOP_LEFT))
            .rounded_tr(radius(Self::TOP_RIGHT))
            .rounded_bl(radius(Self::BOTTOM_LEFT))
            .rounded_br(radius(Self::BOTTOM_RIGHT))
    }

    /// Whether either bottom corner owned by this element is rounded.
    pub(crate) fn has_bottom(self, left: bool, right: bool) -> bool {
        let owned = (if left { Self::BOTTOM_LEFT } else { 0 })
            | (if right { Self::BOTTOM_RIGHT } else { 0 });
        (self.0 & owned) != 0
    }

    /// For an element along the window's bottom edge, touching its left
    /// and/or right end: rounds the bottom corners it is in, and pads its
    /// bottom so that its children, which are not clipped to the curve,
    /// stay above it.
    pub(crate) fn round_bottom<E: Styled>(self, element: E, left: bool, right: bool) -> E {
        let owned = (if left { Self::BOTTOM_LEFT } else { 0 })
            | (if right { Self::BOTTOM_RIGHT } else { 0 });
        let corners = Self(self.0 & owned);
        let element = corners.round(element);
        if corners.0 != 0 {
            element.pb(WINDOW_ROUNDING)
        } else {
            element
        }
    }
}

/// A row: flex, children centered on the cross axis.
pub(crate) fn h_flex() -> Div {
    div().flex().items_center()
}

/// A column.
pub(crate) fn v_flex() -> Div {
    div().flex().flex_col()
}

pub(crate) fn icon(icon: Icon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.asset_path())
        .w(px(size))
        .h(px(size))
        .flex_none()
        .text_color(color)
        .into_any_element()
}

/// Clickable look and handler of a button; with `None` the element is left
/// as the caller styled it (disabled). The handler stops propagation.
fn clickable(
    this: Stateful<Div>,
    on_click: Option<OnClick>,
    hover: Rgba,
    active: Option<Rgba>,
) -> Stateful<Div> {
    this.when_some(on_click, |this, on_click| {
        this.cursor_pointer()
            .hover(move |style| style.bg(hover))
            .when_some(active, |this, active| {
                this.active(move |style| style.bg(active))
            })
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_click(event, window, cx);
            })
    })
}

/// The accent-filled button of a dialog. Disabled: dimmed, no handler.
pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    filled_button(
        id,
        label,
        on_click,
        t.accent,
        t.accent_on_fill,
        t.accent_hover,
    )
}

/// The red-filled button of a destructive dialog. Disabled: dimmed, no handler.
pub(crate) fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    filled_button(
        id,
        label,
        on_click,
        t.danger,
        t.danger_on_fill,
        t.danger_fill_hover,
    )
}

fn filled_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
    fill: Rgba,
    text: Rgba,
    hover: Rgba,
) -> AnyElement {
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(12.))
        .rounded_sm()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .bg(fill)
        .text_color(text)
        .when(on_click.is_none(), |this| this.opacity(0.4))
        .child(label.into());
    clickable(this, on_click, hover, None).into_any_element()
}

/// A bordered neutral button.
pub(crate) fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(10.))
        .rounded_sm()
        .text_xs()
        .border_1()
        .border_color(t.border_modal)
        .text_color(t.text_primary)
        .when(on_click.is_none(), |this| this.opacity(0.4))
        .child(label.into());
    clickable(this, on_click, t.ghost_hover, Some(t.ghost_selected)).into_any_element()
}

/// A text-only button; disabled: muted, no handler.
pub(crate) fn link_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(22.))
        .px(px(6.))
        .rounded_sm()
        .text_xs()
        .font_weight(gpui::FontWeight::NORMAL)
        .text_color(if on_click.is_some() {
            t.text_secondary
        } else {
            t.icon_disabled
        })
        .child(label.into());
    clickable(this, on_click, t.ghost_hover, Some(t.ghost_selected)).into_any_element()
}

/// Styles `element` as a counter: IBM Plex Mono, for what a machine counts
/// (times, years, numbers, counts, formats, shortcuts, small labels).
pub(crate) fn mono<E: Styled>(element: E) -> E {
    element.font_family(MONO_FONT_FAMILY)
}

/// A key of the deck: a rectangular 2px control, `down` (`bg_active`) when
/// on, `primary` (accent-filled) for the main action, with a small accent
/// LED after its content when `led`. Without `on_click` it is disabled:
/// dimmed, no hover. Put keys in a [`key_strip`].
pub(crate) struct Key {
    id: ElementId,
    icon: Option<Icon>,
    label: Option<SharedString>,
    mono: bool,
    down: bool,
    primary: bool,
    led: bool,
    grow: bool,
    tooltip: Option<(SharedString, Vec<SharedString>)>,
    on_click: Option<OnClick>,
}

impl Key {
    pub(crate) fn new(id: impl Into<ElementId>, on_click: Option<OnClick>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            label: None,
            mono: false,
            down: false,
            primary: false,
            led: false,
            grow: false,
            tooltip: None,
            on_click,
        }
    }

    /// Names the key on hover, for a key without a label.
    pub(crate) fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some((tooltip.into(), Vec::new()));
        self
    }

    /// Names the key on hover with a muted line under the title (such as its
    /// keyboard shortcut).
    pub(crate) fn tooltip_with_detail(
        mut self,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> Self {
        self.tooltip = Some((title.into(), vec![detail.into()]));
        self
    }

    /// Shares the strip's width with the other growing keys, equally: give
    /// the strip a width.
    pub(crate) fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The label is a counter.
    pub(crate) fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub(crate) fn down(mut self, down: bool) -> Self {
        self.down = down;
        self
    }

    pub(crate) fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    pub(crate) fn led(mut self, led: bool) -> Self {
        self.led = led;
        self
    }

    fn render(self, form: StripForm) -> Stateful<Div> {
        let t = theme();
        let color = match (self.primary, self.down) {
            (true, _) => t.accent_on_fill,
            (false, true) => t.text_primary,
            (false, false) => t.text_secondary,
        };
        let (fill, hover) = match (self.primary, self.down) {
            (true, _) => (Some(t.accent), t.accent_hover),
            (false, true) => (Some(t.bg_active), t.bg_active),
            (false, false) => (None, t.ghost_hover),
        };
        let this = h_flex()
            .id(self.id)
            .map(|this| {
                if self.grow {
                    this.flex_1().flex_basis(relative(0.)).min_w_0()
                } else {
                    this.flex_none()
                }
            })
            .justify_center()
            .px(px(8.))
            .gap(px(6.))
            .text_xs()
            .text_color(color)
            .when_some(fill, |this, fill| this.bg(fill))
            .when(self.on_click.is_none(), |this| this.opacity(0.4))
            .children(self.icon.map(|name| icon(name, 14., color)))
            .children(self.label.map(|label| {
                let label = div().child(label);
                if self.mono {
                    mono(label).text_size(rems(11. / 16.))
                } else {
                    label
                }
            }));
        let led = self
            .led
            .then(|| div().size(px(5.)).flex_none().rounded_full().bg(t.accent));
        let this = match form {
            StripForm::Bordered => this.h(px(26.)).min_w(px(30.)).children(led),
            // Square, the content stacked, the LED in the top right corner;
            // 1px wider for the separator line.
            StripForm::FlushLeft | StripForm::FlushRight => this
                .relative()
                .w(px(FLUSH_KEY_SIZE + 1.))
                .h(px(FLUSH_KEY_SIZE))
                .flex_col()
                .gap(px(3.))
                .children(led.map(|led| led.absolute().top(px(6.)).right(px(6.)))),
        };
        let this = this.when_some(self.tooltip, |this, (title, lines)| {
            this.tooltip(Tooltip::builder(title, lines))
        });
        clickable(this, self.on_click, hover, None)
    }
}

/// The side of a key of a flush strip, which is square: the player's
/// height above its border.
pub(crate) const FLUSH_KEY_SIZE: f32 = 52.;

#[derive(Clone, Copy)]
pub(crate) enum StripForm {
    /// Outlined, 3px corners, on `bg_surface`.
    Bordered,
    /// For the player: no outline, the keys as high as their container; a
    /// separator on the right of each key (strip at the left edge)...
    FlushLeft,
    /// ... or on the left of each (strip at the right edge).
    FlushRight,
}

/// Keys side by side, a 1px separator between them.
pub(crate) fn key_strip(form: StripForm, keys: impl IntoIterator<Item = Key>) -> Div {
    let t = theme();
    let strip = h_flex().flex_none();
    let strip = match form {
        StripForm::Bordered => strip
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded(px(3.))
            .overflow_hidden(),
        StripForm::FlushLeft | StripForm::FlushRight => strip.h_full(),
    };
    strip.children(keys.into_iter().enumerate().map(|(index, key)| {
        let separator = match form {
            StripForm::Bordered => theme().border_modal,
            StripForm::FlushLeft | StripForm::FlushRight => theme().border,
        };
        key.render(form)
            .border_color(separator)
            .when(matches!(form, StripForm::Bordered) && index > 0, |key| {
                key.border_l_1()
            })
            .when(matches!(form, StripForm::FlushLeft), |key| key.border_r_1())
            .when(matches!(form, StripForm::FlushRight), |key| {
                key.border_l_1()
            })
    }))
}

/// A filter chip: a 2px key, `bg_active` when selected.
pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: OnClick,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(10.))
        .rounded_sm()
        .text_xs()
        .border_1()
        .border_color(if selected { t.border_modal } else { t.border })
        .bg(if selected { t.bg_active } else { t.bg_surface })
        .text_color(if selected {
            t.text_primary
        } else {
            t.text_secondary
        })
        .child(label.into());
    clickable(this, Some(on_click), t.ghost_hover, None).into_any_element()
}

/// One of several things on or off, each its own: on, it has a check, an
/// accent outline and tint; off, an outline only. `detail` follows the
/// label, smaller (a size).
pub(crate) fn toggle_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    detail: Option<SharedString>,
    on: bool,
    on_click: OnClick,
) -> AnyElement {
    let t = theme();
    let tint = |a| Rgba { a, ..t.accent };
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(9.))
        .gap(px(6.))
        .rounded(px(3.))
        .border_1()
        .border_color(if on { t.accent } else { t.border_input })
        .when(on, |chip| {
            chip.bg(tint(0.22))
                .child(icon(Icon::Check, 12., t.text_primary))
        })
        .text_sm()
        .text_color(if on { t.text_primary } else { t.text_muted })
        .child(label.into())
        .children(detail.map(|detail| {
            div()
                .text_xs()
                .text_color(if on { t.text_secondary } else { t.text_faint })
                .child(detail)
        }));
    let hover = if on { tint(0.32) } else { t.ghost_hover };
    clickable(this, Some(on_click), hover, None).into_any_element()
}

/// One choice among a few: a strip of keys, the chosen one filled.
pub(crate) fn segmented(
    keys: impl IntoIterator<Item = (ElementId, SharedString, bool, OnClick)>,
) -> AnyElement {
    let t = theme();
    h_flex()
        .flex_none()
        .border_1()
        .border_color(t.border_input)
        .rounded(px(3.))
        .overflow_hidden()
        .children(
            keys.into_iter()
                .enumerate()
                .map(|(index, (id, label, chosen, on_click))| {
                    let key = h_flex()
                        .id(id)
                        .h(px(26.))
                        .px(px(12.))
                        .text_sm()
                        .when(index > 0, |key| {
                            key.border_l_1().border_color(t.border_input)
                        })
                        .when(chosen, |key| {
                            key.bg(t.accent)
                                .text_color(t.accent_on_fill)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                        })
                        .when(!chosen, |key| key.text_color(t.text_secondary))
                        .child(label);
                    if chosen {
                        key.into_any_element()
                    } else {
                        clickable(key, Some(on_click), t.ghost_hover, None).into_any_element()
                    }
                }),
        )
        .into_any_element()
}

/// A 20px ghost button of the window controls (as Zed's on Linux).
pub(crate) fn window_button(
    id: &'static str,
    icon_name: Icon,
    area: WindowControlArea,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .justify_center()
        .w(px(20.))
        .h(px(20.))
        .rounded_sm()
        .window_control_area(area)
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .child(icon(icon_name, 16., t.icon));
    clickable(
        this,
        Some(Box::new(on_click)),
        t.ghost_hover,
        Some(t.ghost_selected),
    )
    .into_any_element()
}

/// A 22x22 ghost icon button (Zed `IconButton` look).
pub(crate) fn ghost_icon_button(
    id: impl Into<ElementId>,
    icon_name: Icon,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .w(px(22.))
        .h(px(22.))
        .rounded_sm()
        .justify_center()
        .child(icon(icon_name, 14., t.icon));
    clickable(
        this,
        Some(Box::new(on_click)),
        t.ghost_hover,
        Some(t.ghost_selected),
    )
    .into_any_element()
}

/// A 12px muted label above a field.
pub(crate) fn field_label(label: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(theme().text_muted)
        .child(label.into())
        .into_any_element()
}

/// Small muted text to read: a description, a status, a path. It can be
/// selected; `id` must be unique among its siblings.
pub(crate) fn muted_text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(theme().text_muted)
        .child(selectable_text(id, text))
}

/// A note in the warning box style; its text can be selected. Its id is the
/// call site, so two notes of one parent need two call sites.
#[track_caller]
pub(crate) fn warning_note(text: impl Into<SharedString>) -> AnyElement {
    let t = theme();
    div()
        .px(px(8.))
        .py(px(4.))
        .rounded_sm()
        .border_1()
        .border_color(t.warning)
        .bg(t.warning_bg)
        .text_xs()
        .text_color(t.text_primary)
        .child(selectable_text(
            ElementId::from(std::panic::Location::caller()),
            text.into(),
        ))
        .into_any_element()
}

/// A small outlined badge.
pub(crate) fn badge(text: impl Into<SharedString>, color: Rgba) -> AnyElement {
    div()
        .flex_none()
        .px(px(6.))
        .rounded_sm()
        .border_1()
        .border_color(color)
        .text_size(rems(11. / 16.))
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

/// A 12px check box, filled when checked.
pub(crate) fn checkbox(checked: bool) -> AnyElement {
    let t = theme();
    div()
        .size(px(12.))
        .flex_none()
        .rounded(px(2.))
        .border_1()
        .border_color(if checked { t.accent } else { t.border_input })
        .when(checked, |this| this.bg(t.accent))
        .into_any_element()
}

/// Full-width sidebar row: 24px tall, 14px icon, single-line label.
pub(crate) fn sidebar_row(
    id: impl Into<gpui::ElementId>,
    selected: bool,
    icon: gpui::AnyElement,
) -> gpui::Stateful<gpui::Div> {
    let t = theme();
    h_flex()
        .id(id)
        .w_full()
        .h(px(24.))
        .px(px(10.))
        .gap(px(6.))
        .flex_none()
        .cursor_pointer()
        .text_sm()
        .text_color(if selected {
            t.text_primary
        } else {
            t.text_muted
        })
        .relative()
        .when(selected, |this| {
            this.bg(t.bg_active).child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(2.))
                    .bg(t.text_primary),
            )
        })
        .when(!selected, |this| {
            this.hover(|style| style.bg(theme().ghost_hover))
        })
        .child(icon)
}

/// What a card's caption takes under its picture: 7 above, the 18px title,
/// the 16px second line, 6 below.
pub(crate) const CARD_CAPTION_HEIGHT: f32 = 7. + 18. + 16. + 6.;

/// A card of a grid or a page: a picture over a [`card_caption`], lit on
/// hover or while its detail is open. The caller sizes it.
pub(crate) fn picture_card(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    v_flex()
        .id(id)
        .relative()
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(theme().ghost_hover))
        .when(selected, |card| {
            // Frame the cover and caption without resizing the card.
            let padding = px(4.);
            card.child(
                div()
                    .absolute()
                    .top(-padding)
                    .right(-padding)
                    .bottom(-padding)
                    .left(-padding)
                    .rounded_sm()
                    .bg(theme().ghost_selected),
            )
        })
}

/// The two lines under a card's picture: the `title`, then the `subtitle`
/// with the mono `label` (a year, a time) at its right.
pub(crate) fn card_caption(
    title: impl IntoElement,
    badge: Option<AnyElement>,
    subtitle: impl IntoElement,
    label: Option<String>,
) -> Div {
    let t = theme();
    v_flex()
        .h(px(CARD_CAPTION_HEIGHT))
        .flex_none()
        .pt(px(7.))
        .child(
            h_flex()
                .h(px(18.))
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(rems(13. / 16.))
                        .line_height(px(18.))
                        .text_color(t.text_primary)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title),
                )
                .children(badge),
        )
        .child(
            h_flex()
                .h(px(16.))
                .gap_2()
                .text_xs()
                .line_height(px(16.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(t.text_muted)
                        .truncate()
                        .child(subtitle),
                )
                .children(label.map(|label| {
                    mono(div())
                        .flex_none()
                        .text_color(t.text_faint)
                        .child(label)
                })),
        )
}

/// The title and optional context of a dialog; both can be selected. Their
/// ids are the call site.
#[track_caller]
pub(crate) fn dialog_header(
    title: impl Into<SharedString>,
    subtitle: Option<impl Into<SharedString>>,
    close: Option<OnClick>,
) -> Div {
    let t = theme();
    let id = ElementId::from(std::panic::Location::caller());
    h_flex()
        .flex_none()
        .gap_2()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(selectable_text((id.clone(), "title"), title.into())),
                )
                .children(subtitle.map(|subtitle| {
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(selectable_text((id, "subtitle"), subtitle.into()))
                })),
        )
        .children(close.map(|on_click| ghost_icon_button("close-dialog", Icon::Close, on_click)))
}

/// Dialog buttons stay together at the trailing edge, beside a wrapping message.
pub(crate) fn dialog_footer(
    message: Option<AnyElement>,
    buttons: impl IntoIterator<Item = AnyElement>,
) -> Div {
    h_flex()
        .flex_none()
        .gap_2()
        .justify_end()
        .children(message.map(|message| div().flex_1().min_w_0().text_xs().child(message)))
        .child(h_flex().justify_end().flex_wrap().gap_2().children(buttons))
}

/// The bare chrome of a dialog: width, surface, border, shadow, a column,
/// capped to the modal layer's size.
pub(crate) fn modal_card(width: f32) -> Div {
    v_flex()
        .w(px(width))
        .max_w_full()
        .max_h_full()
        .overflow_hidden()
        .bg(theme().bg_surface)
        .border_1()
        .border_color(theme().border_modal)
        .rounded(px(6.))
        .shadow_lg()
}

/// The usual dialog card: [`modal_card`] with padding, gap and 13px text.
pub(crate) fn card(width: f32) -> Div {
    modal_card(width)
        .px(px(16.))
        .py(px(16.))
        .gap_3()
        .text_size(rems(13. / 16.))
        .text_color(theme().text_primary)
}

/// A menu snapped inside the window, with a backdrop that dismisses it on left or right click.
pub(crate) fn anchored_menu(
    position: Point<Pixels>,
    card: Stateful<Div>,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .size_full()
                .occlude()
                .on_any_mouse_down(move |event, window, cx| {
                    if matches!(event.button, MouseButton::Left | MouseButton::Right) {
                        on_dismiss(event, window, cx);
                    }
                }),
        )
        .child(
            anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.))
                .child(card.occlude()),
        )
        .into_any_element()
}

/// [`modal_layer`] whose dimmed backdrop also accepts drops of `T` (so a drop
/// outside the card is handled without being occluded by the backdrop).
pub(crate) fn modal_layer_with_drop<T: 'static>(
    backdrop_id: &'static str,
    card: impl InteractiveElement + IntoElement,
    on_backdrop_click: Option<OnClick>,
    on_backdrop_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    render_modal_layer(
        modal_backdrop(backdrop_id, on_backdrop_click).on_drop(on_backdrop_drop),
        card,
        None,
    )
}

/// A full-window modal layer: a dimmed backdrop that blocks all mouse input
/// (clicks, hover, scroll) to everything behind it, with `card` centered on top.
///
/// `backdrop_id` must be unique per modal. When `on_backdrop_click` is `None`
/// the backdrop still swallows clicks but does nothing with them.
pub(crate) fn modal_layer(
    backdrop_id: &'static str,
    card: impl InteractiveElement + IntoElement,
    on_backdrop_click: Option<OnClick>,
) -> AnyElement {
    modal_layer_at(backdrop_id, card, on_backdrop_click, None)
}

/// [`modal_layer`] with the top edge of the card `top` from the window's, so
/// that a card that grows does not move; centered when `None`.
pub(crate) fn modal_layer_at(
    backdrop_id: &'static str,
    card: impl InteractiveElement + IntoElement,
    on_backdrop_click: Option<OnClick>,
    top: Option<Pixels>,
) -> AnyElement {
    render_modal_layer(modal_backdrop(backdrop_id, on_backdrop_click), card, top)
}

fn modal_backdrop(backdrop_id: &'static str, on_backdrop_click: Option<OnClick>) -> Stateful<Div> {
    div()
        .id(backdrop_id)
        .absolute()
        .inset_0()
        .bg(theme().bg_overlay)
        .map(|backdrop| WindowCorners::current().round(backdrop))
        .occlude()
        .when_some(on_backdrop_click, |this, on_click| this.on_click(on_click))
}

fn render_modal_layer(
    backdrop: Stateful<Div>,
    card: impl InteractiveElement + IntoElement,
    top: Option<Pixels>,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .child(backdrop)
        .child(
            div()
                .size_full()
                .flex()
                .justify_center()
                .p(px(16.))
                .map(|this| match top {
                    Some(top) => this.items_start().pt(top.max(px(16.))),
                    None => this.items_center(),
                })
                .child(card.occlude()),
        )
        .into_any_element()
}
