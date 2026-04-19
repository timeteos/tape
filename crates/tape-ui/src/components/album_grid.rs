use gpui::prelude::*;
use gpui::{Context, ObjectFit, div, img, px};
use tape_app::{AlbumData, AlbumSortAttribute, LibraryData};

use crate::components::scrollbar::render_scrollbar;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    fn album_data(&self) -> Option<&AlbumData> {
        match &self.library_view.data {
            LibraryData::Album(data) => Some(data),
            _ => None,
        }
    }

    pub(crate) fn render_album_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let (sort_attribute, sort_ascending) = match self.album_data() {
            Some(data) => (data.sort_attribute, data.sort_ascending),
            None => (AlbumSortAttribute::Artist, true),
        };

        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_3()
            .text_sm()
            .text_color(t.text_secondary)
            .children(
                [AlbumSortAttribute::Name, AlbumSortAttribute::Artist]
                    .into_iter()
                    .enumerate()
                    .map(|(index, attribute)| {
                        let suffix = if sort_attribute == attribute {
                            if sort_ascending { " ↑" } else { " ↓" }
                        } else {
                            ""
                        };

                        div()
                            .id(("album-sort", index))
                            .cursor_pointer()
                            .child(format!("{}{}", attribute.label(), suffix))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(error) = this.app_shell.toggle_album_sort(attribute) {
                                    this.local_error = Some(error.message);
                                }
                                cx.notify();
                            }))
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn render_album_card(
        &self,
        index: usize,
        album: &tape_app::AlbumViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let album_index = index;

        let artwork_element = match &album.artwork_path {
            Some(path) => div()
                .w_full()
                .h(px(250.))
                .flex_none()
                .overflow_hidden()
                .child(
                    img(path.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .with_fallback(|| {
                            let t = theme();
                            div()
                                .size_full()
                                .bg(t.artwork_fallback_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(t.artwork_fallback_text)
                                .text_xl()
                                .child("♪")
                                .into_any_element()
                        }),
                )
                .into_any_element(),
            None => div()
                .w_full()
                .h(px(250.))
                .flex_none()
                .bg(t.artwork_fallback_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.artwork_fallback_text)
                .text_xl()
                .child("♪")
                .into_any_element(),
        };

        let track_label = if album.track_count == 1 {
            "1 track".to_string()
        } else {
            format!("{} tracks", album.track_count)
        };

        div()
            .id(("album-card", index))
            .w(px(250.))
            .bg(t.bg_surface)
            .rounded_lg()
            .overflow_hidden()
            .cursor_pointer()
            .hover(|style| style.bg(theme().bg_muted))
            .flex()
            .flex_col()
            .child(artwork_element)
            .child(
                div()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_color(t.text_primary)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(album.album_title.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_secondary)
                            .truncate()
                            .child(album.artist_name.clone()),
                    )
                    .child(div().text_xs().text_color(t.text_muted).child(track_label)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Err(error) = this.app_shell.view_album(album_index) {
                    this.local_error = Some(error.message);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    pub(crate) fn render_album_grid(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(album_data) = self.album_data() else {
            return div().into_any_element();
        };

        if album_data.rows.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child("No albums found.")
                .into_any_element();
        }

        let notify_id = cx.entity().entity_id();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(format!("{} albums", album_data.total_count)),
            )
            .child(self.render_album_sort_header(cx))
            .child(
                div()
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("album-grid-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .child(
                                div().w_full().p_3().flex().flex_wrap().gap_3().children(
                                    album_data.rows.iter().enumerate().map(|(index, album)| {
                                        self.render_album_card(index, album, cx)
                                    }),
                                ),
                            ),
                    )
                    .child(render_scrollbar(
                        &self.scroll_handle,
                        &self.scrollbar_drag,
                        notify_id,
                    )),
            )
            .into_any_element()
    }
}
