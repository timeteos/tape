use super::uniform_list::{clamp_scroll_offset, update_scroll_content};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    Hitbox, InspectorElementId, InteractiveElement, Interactivity, IntoElement, LayoutId, Overflow,
    Pixels, StatefulInteractiveElement, UniformListScrollHandle, Window, point, px, relative, size,
};
use smallvec::SmallVec;
use std::{cmp, rc::Rc};

const DEFAULT_MIN_ITEM_WIDTH: f32 = 192.0;
const DEFAULT_ITEM_EXTRA_HEIGHT: f32 = 50.0;
const DEFAULT_OVERSCAN_ROWS: usize = 1;

type RenderItemCallback = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;
type VisibleRangeCallback = dyn Fn(std::ops::Range<usize>, &mut Window, &mut App);

pub struct UniformGrid {
    item_count: usize,
    scroll_handle: Option<UniformListScrollHandle>,
    min_item_width: Pixels,
    max_item_width: Option<Pixels>,
    gap: Pixels,
    top_padding: Pixels,
    bottom_padding: Pixels,
    inset: Pixels,
    item_extra_height: Pixels,
    overscan_rows: usize,
    on_visible_range: Option<Rc<VisibleRangeCallback>>,
    interactivity: Interactivity,
    render_item: RenderItemCallback,
}

pub struct UniformGridFrameState {
    items: SmallVec<[AnyElement; 64]>,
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
    pub fn new(
        id: impl Into<ElementId>,
        item_count: usize,
        scroll_handle: Option<UniformListScrollHandle>,
        render_item: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let mut interactivity = Interactivity::new();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.y = Some(Overflow::Scroll);

        let mut this = Self {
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
            interactivity,
            render_item: Rc::new(render_item),
        };

        if let Some(ref handle) = this.scroll_handle {
            let base_handle = handle.0.borrow().base_handle.clone();
            this = this.track_scroll(&base_handle);
        }

        this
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

    /// The items a line holds in a grid `viewport_width` wide.
    pub fn columns(&self, viewport_width: Pixels) -> usize {
        self.sizing()
            .metrics(viewport_width, self.item_count)
            .columns
    }

    /// The height of a line of items with the gap under it, in a grid
    /// `viewport_width` wide.
    pub fn row_stride(&self, viewport_width: Pixels) -> Pixels {
        self.sizing()
            .metrics(viewport_width, self.item_count)
            .row_stride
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
    type RequestLayoutState = UniformGridFrameState;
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

        (
            layout_id,
            UniformGridFrameState {
                items: SmallVec::new(),
            },
        )
    }

    fn id(&self) -> Option<ElementId> {
        self.interactivity.element_id.clone()
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        frame_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        frame_state.items.clear();

        let item_count = self.item_count;
        let overscan_rows = self.overscan_rows;
        let gap = self.gap.max(px(0.0));
        let top_padding = self.top_padding.max(px(0.0));
        let render_item = self.render_item.clone();
        let on_visible_range = self.on_visible_range.clone();
        let content_size = self.content_size_for(bounds);
        let scroll_handle = self.scroll_handle.clone();
        let metrics_for_bounds = self.compute_metrics(bounds.size.width);

        self.interactivity.prepaint(
            id,
            inspector_id,
            bounds,
            content_size,
            window,
            cx,
            move |_, mut scroll_offset, hitbox, window, cx| {
                let metrics = metrics_for_bounds;

                update_scroll_content(&scroll_handle, bounds.size, content_size);

                if metrics.row_count == 0 || metrics.row_stride <= px(0.0) {
                    return hitbox;
                }

                clamp_scroll_offset(
                    &scroll_handle,
                    &mut scroll_offset,
                    bounds.size,
                    content_size,
                );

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
                    for row in start_row..end_row {
                        let row_y = bounds.origin.y
                            + top_padding
                            + metrics.row_stride * row
                            + scroll_offset.y;

                        for col in 0..metrics.columns {
                            let idx = row * metrics.columns + col;
                            if idx >= item_count {
                                break;
                            }

                            let origin = point(
                                bounds.origin.x
                                    + metrics.offset_x
                                    + (metrics.item_width + gap) * col
                                    + scroll_offset.x,
                                row_y,
                            );

                            let mut item = (render_item)(idx, window, cx);
                            let available_space = size(
                                AvailableSpace::Definite(metrics.item_width),
                                AvailableSpace::Definite(metrics.item_height),
                            );

                            item.layout_as_root(available_space, window, cx);
                            item.prepaint_at(origin, window, cx);
                            frame_state.items.push(item);
                        }
                    }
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
        frame_state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.interactivity.paint(
            id,
            inspector_id,
            bounds,
            hitbox.as_ref(),
            window,
            cx,
            |_, window, cx| {
                for item in &mut frame_state.items {
                    item.paint(window, cx);
                }
            },
        )
    }
}

pub fn uniform_grid(
    id: impl Into<ElementId>,
    item_count: usize,
    scroll_handle: impl Into<Option<UniformListScrollHandle>>,
    render_item: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> UniformGrid {
    UniformGrid::new(id, item_count, scroll_handle.into(), render_item)
}

#[cfg(test)]
mod tests;
