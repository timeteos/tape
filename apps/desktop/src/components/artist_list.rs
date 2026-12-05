//! Artist rows and the selectable empty-results message. A click opens an
//! artist, a Ctrl/Cmd- or Shift-click selects it, a right click opens its
//! menu, and it can be dragged onto a tag.

use std::cell::OnceCell;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, ContentMask, Context, Element, FontWeight, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, LineLayout, Style, TextStyle, Window, div, fill, point, px, relative,
    size,
};
use tape_app::{CatalogViewModel, Page};

use crate::components::drag::{DragPreview, DraggedCollections};
use crate::components::rail::{HIT_WIDTH, Rail};
use crate::components::selectable_text::selectable_text;
use crate::components::track_row::{paint_truncated_line, shape};
use crate::components::ui::h_flex;
use crate::components::uniform_list::uniform_list;
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

const ARTIST_ROW_HEIGHT: f32 = 40.;
const ARTIST_ROW_PAD_X: f32 = 12.;

struct ArtistScrubStyles {
    name: TextStyle,
    ellipsis: Arc<LineLayout>,
}

impl ArtistScrubStyles {
    fn new(window: &Window) -> Self {
        let mut name = window.text_style();
        name.font_weight = FontWeight::SEMIBOLD;
        Self {
            ellipsis: shape("…", &name, window),
            name,
        }
    }
}

/// Display-only artist row while scrubbing the rail: no Taffy flex tree,
/// hitboxes, or event closures.
struct ScrubArtistRowElement {
    name: String,
    styles: Arc<ArtistScrubStyles>,
}

struct ScrubArtistPaint {
    line: Arc<LineLayout>,
    text_bounds: Bounds<gpui::Pixels>,
}

impl IntoElement for ScrubArtistRowElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for ScrubArtistRowElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<ScrubArtistPaint>;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = px(ARTIST_ROW_HEIGHT).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Option<ScrubArtistPaint> {
        if window.content_mask().bounds.intersect(&bounds).is_empty() {
            return None;
        }
        let text_bounds = Bounds::new(
            point(bounds.left() + px(ARTIST_ROW_PAD_X), bounds.top()),
            size(
                (bounds.size.width - px(ARTIST_ROW_PAD_X * 2.)).max(px(0.)),
                bounds.size.height - px(1.),
            ),
        );
        Some(ScrubArtistPaint {
            line: shape(&self.name, &self.styles.name, window),
            text_bounds,
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        state: &mut Option<ScrubArtistPaint>,
        window: &mut Window,
        _: &mut App,
    ) {
        let Some(row) = state else { return };
        let t = theme();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left(), bounds.bottom() - px(1.)),
                    size(bounds.size.width, px(1.)),
                ),
                t.border,
            ));
            window.paint_layer(bounds, |window| {
                paint_truncated_line(
                    &row.line,
                    row.text_bounds,
                    self.styles.name.color,
                    &self.styles.ellipsis,
                    window,
                );
            });
        });
    }
}

impl TapeRoot {
    pub(crate) fn render_artist_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let CatalogViewModel::Artists(data) = &self.catalog_view else {
            return div().into_any_element();
        };

        let window = &data.window;
        if window.metadata.total_count == 0 {
            return h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_color(t.text_muted)
                .child(selectable_text("artist-list-empty", "No artists found."))
                .into_any_element();
        }

        let panel_page = self.side_panel_page();
        let selection = self.selection.clone();
        let rows = window.clone();
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let side = self.settings.rail_side;
        let scrubbing = self.rails.artists.is_scrubbing();
        let scrub_styles: OnceCell<Arc<ArtistScrubStyles>> = OnceCell::new();

        div()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                uniform_list(
                    "artist-list-scroll",
                    window.metadata.total_count,
                    px(ARTIST_ROW_HEIGHT),
                    self.scroll.artists.clone(),
                    move |index, _width, window, _cx| {
                        // A row not loaded yet is an empty line.
                        let Some(artist) = rows.row_at(index) else {
                            return h_flex()
                                .id(("artist-row", index))
                                .w_full()
                                .h(px(ARTIST_ROW_HEIGHT))
                                .px(px(ARTIST_ROW_PAD_X))
                                .border_b_1()
                                .border_color(theme().border)
                                .into_any_element();
                        };
                        if scrubbing {
                            let styles = scrub_styles
                                .get_or_init(|| Arc::new(ArtistScrubStyles::new(window)))
                                .clone();
                            return ScrubArtistRowElement {
                                name: artist.name.clone(),
                                styles,
                            }
                            .into_any_element();
                        }
                        let row = h_flex()
                            .id(("artist-row", index))
                            .w_full()
                            .h(px(ARTIST_ROW_HEIGHT))
                            .px(px(ARTIST_ROW_PAD_X))
                            .border_b_1()
                            .border_color(theme().border);
                        let page = Page::Artist(artist.id.clone());
                        let selected =
                            panel_page.as_ref() == Some(&page) || selection.contains(&page);
                        let open_menu = TapeRoot::collection_context_menu_opener(
                            page.clone(),
                            &artist.name,
                            artist.files,
                            false,
                            entity.clone(),
                        );
                        let dragged = DraggedCollections::of(&selection, &page, &artist.name);
                        row.when(selected, |row| row.bg(theme().ghost_selected))
                            .cursor_pointer()
                            .when(!selected, |row| {
                                row.hover(|style| style.bg(theme().track_bg_hover))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(artist.name.clone()),
                            )
                            .on_mouse_down(gpui::MouseButton::Right, open_menu)
                            .on_drag(dragged, |dragged, _, _, cx| {
                                DragPreview::new(&dragged.label, cx)
                            })
                            .on_click({
                                let entity = entity.clone();
                                let name = artist.name.clone();
                                move |event, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.collection_clicked(
                                            index,
                                            page.clone(),
                                            &name,
                                            event.modifiers(),
                                            cx,
                                        );
                                    });
                                }
                            })
                            .into_any_element()
                    },
                )
                .inset(HIT_WIDTH)
                .on_visible_range(move |visible, _window, cx| {
                    window_entity.update(cx, |this, cx| this.request_rows(visible, cx));
                }),
            )
            .child(
                Rail {
                    side,
                    scroll: &self.scroll.artists,
                    state: &self.rails.artists,
                    notify_id: self.surfaces.id(Surface::Catalog),
                    rail: &window.metadata.rail,
                    total: window.metadata.total_count,
                }
                .render(),
            )
            .into_any_element()
    }
}
