//! Startup and empty-library screens with selectable explanations.

use gpui::prelude::*;
use gpui::{Context, div, px};

use tape_app::{CatalogViewModel, TapeMode};

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{h_flex, header_button, v_flex};
use crate::root::{LibraryOnboardingModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    /// Whether the library has nothing in it, whatever it is grouped by; not
    /// a tag selection or "On this device" that found nothing.
    pub(crate) fn is_library_empty(&self) -> bool {
        // Home shows the whole library, whatever the filters.
        if let Some(home) = &self.home_view {
            return home.library_is_empty;
        }
        let empty = match &self.catalog_view {
            CatalogViewModel::Albums(data) => data.library_is_empty,
            view => view
                .listing()
                .is_some_and(|listing| listing.total_count == 0),
        };
        empty
            && self.tags_view.request.request.selected_tags().is_none()
            && !self.tags_view.request.local_only
    }

    pub(crate) fn render_empty_library(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();

        let (title, body, actions) = match self.app_mode {
            TapeMode::Loading => ("Opening…", "", div().flex()),
            TapeMode::Onboarding => (
                "Set up a library",
                "Create a new library on this device, or join one from another device.",
                div()
                    .flex()
                    .gap_2()
                    .child(header_button(
                        "onboarding-create-library",
                        "Create library",
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.open_library_onboarding_modal(
                                LibraryOnboardingModal::CreateLibrary,
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(header_button(
                        "onboarding-join-library",
                        "Join a library",
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.open_library_onboarding_modal(
                                LibraryOnboardingModal::JoinLibrary,
                                window,
                                cx,
                            );
                        }),
                    )),
            ),
            // Only a device with an importer can import (ADR 0006).
            TapeMode::App if self.status_view.can_import => (
                "Your library is empty",
                "Import local music to add tracks to this library.",
                div().flex().gap_2().child(header_button(
                    "empty-import-music",
                    "Import music",
                    false,
                    cx.listener(|this, _, window, cx| {
                        this.open_library_onboarding_modal(
                            LibraryOnboardingModal::ImportMusic,
                            window,
                            cx,
                        );
                    }),
                )),
            ),
            TapeMode::App => (
                "Your library is empty",
                "Its tracks will appear here as they arrive from other devices.",
                div().flex(),
            ),
            _ => ("Library", "", div().flex()),
        };

        h_flex()
            .flex_1()
            .justify_center()
            .child(
                v_flex()
                    .w(px(460.))
                    .px(px(16.))
                    .py(px(16.))
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border)
                    .rounded_xl()
                    .gap_4()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(selectable_text("empty-library-title", title)),
                    )
                    .when(!body.is_empty(), |this| {
                        this.child(
                            div()
                                .text_color(t.text_muted)
                                .child(selectable_text("empty-library-body", body)),
                        )
                    })
                    .child(actions),
            )
            .into_any_element()
    }
}
