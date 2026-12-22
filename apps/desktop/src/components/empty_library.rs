//! Startup and empty-library screens with selectable explanations.

use gpui::prelude::*;
use gpui::{Context, div, px};

use tape_app::{CatalogViewModel, TapeMode};

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{OnClick, h_flex, icon, v_flex};
use crate::icons::Icon;
use crate::root::{LibraryOnboardingModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    /// Whether the library has nothing in it, whatever it is grouped by; not
    /// a tag selection or "On this device" that found nothing.
    pub(crate) fn is_library_empty(&self) -> bool {
        // Home shows the whole library, whatever the filters.
        if let CatalogViewModel::Home(home) = &self.catalog_view {
            return home.library_is_empty;
        }
        self.catalog_view.listing().is_some_and(|listing| {
            let empty = match &self.catalog_view {
                CatalogViewModel::Albums(data) => data.library_is_empty,
                _ => listing.total_count == 0,
            };
            empty && listing.request.selected_tags().is_none() && !listing.local_only
        })
    }

    /// Centered on the window, without a card: a title, then either the two
    /// ways to set up a library side by side, or a line and its action.
    pub(crate) fn render_empty_library(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let open = |modal: LibraryOnboardingModal| -> OnClick {
            Box::new(cx.listener(move |this, _, window, cx| {
                this.open_library_onboarding_modal(modal, window, cx);
            }))
        };

        let (title, content) = match self.app_mode {
            TapeMode::Loading => ("Opening…", None),
            TapeMode::Onboarding => (
                "Set up a library",
                Some(
                    h_flex()
                        .items_start()
                        .child(choice(
                            "onboarding-create-library",
                            Icon::RecordStack,
                            "Create library",
                            "Start a new library here and import local music.",
                            open(LibraryOnboardingModal::CreateLibrary),
                        ))
                        .child(div().w(px(1.)).h(px(112.)).self_center().bg(t.border))
                        .child(choice(
                            "onboarding-join-library",
                            Icon::MonitorSmartphone,
                            "Join a library",
                            "Join from another device on your network. Needs a pairing code.",
                            open(LibraryOnboardingModal::JoinLibrary),
                        ))
                        .into_any_element(),
                ),
            ),
            // Only a device with an importer can import (ADR 0006).
            TapeMode::App if self.status_view.can_import => (
                "Your library is empty",
                Some(message(
                    "Import local music to add tracks to this library.",
                    Some(key(
                        "empty-import-music",
                        "Import music",
                        open(LibraryOnboardingModal::ImportMusic),
                    )),
                )),
            ),
            TapeMode::App => (
                "Your library is empty",
                Some(message(
                    "Its tracks will appear here as they arrive from other devices.",
                    None,
                )),
            ),
            _ => ("Library", None),
        };

        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(40.))
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(selectable_text("empty-library-title", title)),
            )
            .children(content)
            .into_any_element()
    }
}

/// One way to set up a library: its icon, its key and what it does.
fn choice(
    id: &'static str,
    glyph: Icon,
    label: &'static str,
    explanation: &'static str,
    on_click: OnClick,
) -> gpui::AnyElement {
    let t = theme();
    v_flex()
        .w(px(252.))
        .px(px(28.))
        .items_center()
        .child(div().mb(px(14.)).child(icon(glyph, 20., t.icon_muted)))
        .child(key(id, label, on_click))
        .child(
            div()
                .mt(px(12.))
                .text_xs()
                .text_center()
                .text_color(t.text_muted)
                .child(selectable_text((id, 1usize), explanation)),
        )
        .into_any_element()
}

/// A line of explanation and, if there is one, its action.
fn message(body: &'static str, action: Option<gpui::AnyElement>) -> gpui::AnyElement {
    v_flex()
        .items_center()
        .gap(px(20.))
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_color(theme().text_muted)
                .child(selectable_text("empty-library-body", body)),
        )
        .children(action)
        .into_any_element()
}

/// The large key of these screens: a bordered rectangle, 2px corners.
fn key(id: &'static str, label: &'static str, on_click: OnClick) -> gpui::AnyElement {
    let t = theme();
    h_flex()
        .id(id)
        .h(px(34.))
        .min_w(px(152.))
        .px(px(18.))
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(t.border_modal)
        .bg(t.bg_surface)
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(t.text_primary)
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(theme().ghost_hover)
                .border_color(theme().border_input)
        })
        .active(|style| style.bg(theme().bg_active))
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            on_click(event, window, cx);
        })
        .child(label)
        .into_any_element()
}
