use gpui::{
    App, Bounds, ContentMask, Element, ElementId, GlobalElementId, Hitbox, InspectorElementId,
    InteractiveElement, Interactivity, IntoElement, LayoutId, Overflow, Pixels,
    StatefulInteractiveElement, Window, px, relative, size,
};
use std::{cmp, rc::Rc};

use crate::root::scroll::{AnchoredScrollHandle, ScrollGeometry};

const DEFAULT_MIN_ITEM_WIDTH: f32 = 192.0;
const DEFAULT_ITEM_EXTRA_HEIGHT: f32 = 50.0;
const DEFAULT_OVERSCAN_ROWS: usize = 1;

type VisibleRangeCallback = dyn Fn(std::ops::Range<usize>, &mut Window, &mut App);
type FramePaintCallback = dyn FnOnce(&Hitbox, &mut Window, &mut App);

/// Grid layout metrics passed to [`DirectGridItems`].
#[derive(Clone, Copy)]
pub(crate) struct DirectGridLayout {
    pub(crate) start_row: usize,
    pub(crate) end_row: usize,
    pub(crate) columns: usize,
    pub(crate) item_count: usize,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) offset_x: Pixels,
    pub(crate) top_padding: Pixels,
    pub(crate) item_width: Pixels,
    pub(crate) item_height: Pixels,
    pub(crate) gap: Pixels,
    pub(crate) row_stride: Pixels,
    pub(crate) scroll_offset: gpui::Point<Pixels>,
}

/// Direct-painted virtual grid items for [`UniformGrid`]: avoids per-card
/// `Div` wrappers, `AnyElement` boxing, and per-card Taffy layout passes.
pub(crate) trait DirectGridItems {
    fn prepaint_grid(&mut self, layout: DirectGridLayout, window: &mut Window, cx: &mut App);
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App);
}

pub(crate) struct UniformGrid {
    item_count: usize,
    scroll_handle: AnchoredScrollHandle,
    min_item_width: Pixels,
    max_item_width: Option<Pixels>,
    gap: Pixels,
    top_padding: Pixels,
    bottom_padding: Pixels,
    inset: Pixels,
    item_extra_height: Pixels,
    overscan_rows: usize,
    on_visible_range: Option<Rc<VisibleRangeCallback>>,
    on_frame_paint: Option<Box<FramePaintCallback>>,
    interactivity: Interactivity,
    items: Box<dyn DirectGridItems>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GridMetrics {
    columns: usize,
    item_width: Pixels,
    item_height: Pixels,
    row_stride: Pixels,
    row_count: usize,
    /// Horizontal offset of the first column: the inset, plus, when items
    /// reached `max_item_width`, the block of columns being centered: the
    /// leftover width becomes equal margins on both sides (the gap between
    /// items does not grow).
    offset_x: Pixels,
}

#[derive(Clone, Copy)]
struct GridSizing {
    min_item_width: Pixels,
    max_item_width: Option<Pixels>,
    gap: Pixels,
    item_extra_height: Pixels,
    /// Room left empty on each side of the viewport.
    inset: Pixels,
}

impl GridSizing {
    /// As many columns of at least `min_item_width` as fit between the
    /// insets; items then grow to fill the row, up to `max_item_width`.
    fn metrics(self, viewport_width: Pixels, item_count: usize) -> GridMetrics {
        let width = (viewport_width - self.inset * 2.).max(px(0.0));
        let gap = self.gap.max(px(0.0));
        let min_item_width = self.min_item_width.max(px(1.0));

        let columns = (((width + gap) / (min_item_width + gap)).floor().max(1.0)) as usize;
        let fill_width = if columns > 1 {
            (width - (columns.saturating_sub(1) as f32) * gap) / columns as f32
        } else {
            width
        }
        .max(px(0.0));
        let item_width = match self.max_item_width {
            Some(max) => fill_width.min(max.max(min_item_width)),
            None => fill_width,
        };
        let used_width = item_width * columns as f32 + gap * columns.saturating_sub(1) as f32;
        let offset_x = self.inset + ((width - used_width) / 2.0).max(px(0.0));

        let item_height = item_width + self.item_extra_height;
        let row_stride = item_height + gap;
        let row_count = item_count.div_ceil(columns.max(1));

        GridMetrics {
            columns,
            item_width,
            item_height,
            row_stride,
            row_count,
            offset_x,
        }
    }
}

impl UniformGrid {
    pub(crate) fn direct(
        id: impl Into<ElementId>,
        item_count: usize,
        scroll_handle: AnchoredScrollHandle,
        items: impl DirectGridItems + 'static,
    ) -> Self {
        let mut interactivity = Interactivity::new();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.y = Some(Overflow::Scroll);

        let base_handle = scroll_handle.base_handle();
        let this = Self {
            item_count,
            scroll_handle,
            min_item_width: px(DEFAULT_MIN_ITEM_WIDTH),
            max_item_width: None,
            gap: px(0.0),
            top_padding: px(0.0),
            bottom_padding: px(0.0),
            inset: px(0.0),
            item_extra_height: px(DEFAULT_ITEM_EXTRA_HEIGHT),
            overscan_rows: DEFAULT_OVERSCAN_ROWS,
            on_visible_range: None,
            on_frame_paint: None,
            interactivity,
            items: Box::new(items),
        };

        this.track_scroll(&base_handle)
    }

    /// Install frame-local input handlers after painting the visible items.
    pub(crate) fn on_frame_paint(
        mut self,
        callback: impl FnOnce(&Hitbox, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_frame_paint = Some(Box::new(callback));
        self
    }

    pub fn min_item_width(mut self, width: Pixels) -> Self {
        self.min_item_width = width;
        self
    }

    /// Items stop growing past this width; the extra space goes to equal
    /// margins on the sides of the grid.
    pub fn max_item_width(mut self, width: Pixels) -> Self {
        self.max_item_width = Some(width);
        self
    }

    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap;
        self
    }

    pub fn py(mut self, padding: Pixels) -> Self {
        let padding = padding.max(px(0.0));
        self.top_padding = padding;
        self.bottom_padding = padding;
        self
    }

    /// Leave `inset` of room on each side of the grid; the grid itself, and
    /// so its scrolling, keeps the full width.
    pub fn inset(mut self, inset: Pixels) -> Self {
        self.inset = inset.max(px(0.0));
        self
    }

    /// Called each frame with the items drawn, overscan included.
    pub fn on_visible_range(
        mut self,
        callback: impl Fn(std::ops::Range<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_visible_range = Some(Rc::new(callback));
        self
    }

    pub fn item_extra_height(mut self, height: Pixels) -> Self {
        self.item_extra_height = height;
        self
    }

    fn sizing(&self) -> GridSizing {
        GridSizing {
            min_item_width: self.min_item_width,
            max_item_width: self.max_item_width,
            gap: self.gap,
            item_extra_height: self.item_extra_height,
            inset: self.inset,
        }
    }

    fn compute_metrics(&self, viewport_width: Pixels) -> GridMetrics {
        self.sizing().metrics(viewport_width, self.item_count)
    }

    fn content_size_for(&self, bounds: Bounds<Pixels>) -> gpui::Size<Pixels> {
        let metrics = self.compute_metrics(bounds.size.width);
        size(
            bounds.size.width,
            metrics.row_stride * metrics.row_count + self.top_padding + self.bottom_padding,
        )
    }
}

impl IntoElement for UniformGrid {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl InteractiveElement for UniformGrid {
    fn interactivity(&mut self) -> &mut Interactivity {
        &mut self.interactivity
    }
}

impl gpui::StatefulInteractiveElement for UniformGrid {}

impl Element for UniformGrid {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.interactivity.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = self.interactivity.request_layout(
            id,
            inspector_id,
            window,
            cx,
            |style, window, _cx| {
                let mut style = style;
                style.size.width = relative(1.).into();

                style.size.height = relative(1.).into();
                style.flex_grow = 1.0;
                style.flex_shrink = 1.0;
                window.request_layout(style, [], _cx)
            },
        );

        (layout_id, ())
    }

    fn id(&self) -> Option<ElementId> {
        self.interactivity.element_id.clone()
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let item_count = self.item_count;
        let overscan_rows = self.overscan_rows;
        let gap = self.gap.max(px(0.0));
        let top_padding = self.top_padding.max(px(0.0));
        let on_visible_range = self.on_visible_range.clone();
        let content_size = self.content_size_for(bounds);
        let scroll_handle = self.scroll_handle.clone();
        let external_offset_y = scroll_handle.base_offset_y();
        let metrics_for_bounds = self.compute_metrics(bounds.size.width);
        let items = &mut self.items;

        self.interactivity.prepaint(
            id,
            inspector_id,
            bounds,
            content_size,
            window,
            cx,
            move |_, mut scroll_offset, hitbox, window, cx| {
                let metrics = metrics_for_bounds;
                let geometry = ScrollGeometry {
                    columns: metrics.columns,
                    line_height: metrics.row_stride,
                    top_padding,
                };
                scroll_offset.y = scroll_handle.sync(
                    external_offset_y,
                    geometry,
                    item_count,
                    bounds.size,
                    content_size,
                );

                if metrics.row_count == 0 || metrics.row_stride <= px(0.0) {
                    return hitbox;
                }

                let viewport_start = (-scroll_offset.y - top_padding).max(px(0.0));
                let viewport_end =
                    (-scroll_offset.y + bounds.size.height - top_padding).max(px(0.0));

                let first_visible_row = (viewport_start / metrics.row_stride).floor() as usize;
                let last_visible_row = (viewport_end / metrics.row_stride).ceil() as usize;

                let start_row = first_visible_row.saturating_sub(overscan_rows);
                let end_row = cmp::min(last_visible_row + overscan_rows, metrics.row_count);

                if let Some(callback) = on_visible_range.as_ref() {
                    let first = start_row * metrics.columns;
                    let end = cmp::min(end_row * metrics.columns, item_count);
                    callback(first..end, window, cx);
                }

                let content_mask = ContentMask { bounds };
                window.with_content_mask(Some(content_mask), |window| {
                    items.prepaint_grid(
                        DirectGridLayout {
                            start_row,
                            end_row,
                            columns: metrics.columns,
                            item_count,
                            bounds,
                            offset_x: metrics.offset_x,
                            top_padding,
                            item_width: metrics.item_width,
                            item_height: metrics.item_height,
                            gap,
                            row_stride: metrics.row_stride,
                            scroll_offset,
                        },
                        window,
                        cx,
                    );
                });

                hitbox
            },
        )
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let items = &mut self.items;
        self.interactivity.paint(
            id,
            inspector_id,
            bounds,
            hitbox.as_ref(),
            window,
            cx,
            |_, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    items.paint(bounds, window, cx);
                });
            },
        );
        if let (Some(callback), Some(hitbox)) = (self.on_frame_paint.take(), hitbox) {
            callback(hitbox, window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
