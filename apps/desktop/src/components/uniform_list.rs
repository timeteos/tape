use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, DeferredScrollToItem, Element, ElementId,
    GlobalElementId, Hitbox, InspectorElementId, InteractiveElement, Interactivity, IntoElement,
    LayoutId, Overflow, Pixels, Point, ScrollStrategy, StatefulInteractiveElement,
    UniformListScrollHandle, Window, point, px, relative, size,
};
use smallvec::SmallVec;
use std::{cmp, rc::Rc};

use crate::root::scroll::{AnchoredScrollHandle, ScrollGeometry};

const DEFAULT_OVERSCAN: usize = 2;

type VisibleRangeCallback = dyn Fn(std::ops::Range<usize>, &mut Window, &mut App);
type FramePaintCallback = dyn FnOnce(&Hitbox, &mut Window, &mut App);
type RenderItem = dyn Fn(usize, Pixels, &mut Window, &mut App) -> AnyElement;

/// Direct-painted virtual rows for [`UniformList`]: prepaints and paints a
/// visible range at known bounds without boxing child elements or running a
/// per-row Taffy layout pass.
pub(crate) trait DirectListRows {
    #[allow(clippy::too_many_arguments)]
    fn prepaint_range(
        &mut self,
        range: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        inset: Pixels,
        item_height: Pixels,
        scroll_offset_y: Pixels,
        window: &mut Window,
        cx: &mut App,
    );

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App);
}

enum ListItems {
    Elements(Rc<RenderItem>),
    Direct(Box<dyn DirectListRows>),
}

#[derive(Clone)]
pub(crate) enum ListScrollHandle {
    Uniform(UniformListScrollHandle),
    Anchored(AnchoredScrollHandle),
}

impl From<UniformListScrollHandle> for ListScrollHandle {
    fn from(handle: UniformListScrollHandle) -> Self {
        Self::Uniform(handle)
    }
}

impl From<AnchoredScrollHandle> for ListScrollHandle {
    fn from(handle: AnchoredScrollHandle) -> Self {
        Self::Anchored(handle)
    }
}

pub(crate) struct UniformList {
    item_count: usize,
    item_height: Pixels,
    inset: Pixels,
    scroll_handle: ListScrollHandle,
    on_visible_range: Option<Rc<VisibleRangeCallback>>,
    on_frame_paint: Option<Box<FramePaintCallback>>,
    interactivity: Interactivity,
    items: ListItems,
}

pub(crate) struct UniformListFrameState {
    items: SmallVec<[AnyElement; 64]>,
}

impl UniformList {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        item_count: usize,
        item_height: Pixels,
        scroll_handle: ListScrollHandle,
        render_item: impl Fn(usize, Pixels, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self::with_items(
            id,
            item_count,
            item_height,
            scroll_handle,
            ListItems::Elements(Rc::new(render_item)),
        )
    }

    pub(crate) fn direct(
        id: impl Into<ElementId>,
        item_count: usize,
        item_height: Pixels,
        scroll_handle: impl Into<ListScrollHandle>,
        rows: impl DirectListRows + 'static,
    ) -> Self {
        Self::with_items(
            id,
            item_count,
            item_height,
            scroll_handle.into(),
            ListItems::Direct(Box::new(rows)),
        )
    }

    fn with_items(
        id: impl Into<ElementId>,
        item_count: usize,
        item_height: Pixels,
        scroll_handle: ListScrollHandle,
        items: ListItems,
    ) -> Self {
        let mut interactivity = Interactivity::new();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.y = Some(Overflow::Scroll);

        let base_handle = match &scroll_handle {
            ListScrollHandle::Uniform(handle) => handle.0.borrow().base_handle.clone(),
            ListScrollHandle::Anchored(handle) => handle.base_handle(),
        };
        let this = Self {
            item_count,
            item_height,
            inset: px(0.),
            scroll_handle,
            on_visible_range: None,
            on_frame_paint: None,
            interactivity,
            items,
        };

        this.track_scroll(&base_handle)
    }

    pub fn on_visible_range(
        mut self,
        callback: impl Fn(std::ops::Range<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_visible_range = Some(Rc::new(callback));
        self
    }

    /// Install frame-local input handlers after painting the visible items.
    pub(crate) fn on_frame_paint(
        mut self,
        callback: impl FnOnce(&Hitbox, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_frame_paint = Some(Box::new(callback));
        self
    }

    /// Lay the items out between `inset` of room on each side; the list
    /// itself, and so its scrolling, keeps the full width.
    pub fn inset(mut self, inset: Pixels) -> Self {
        self.inset = inset.max(px(0.));
        self
    }

    fn content_height(&self) -> Pixels {
        self.item_height * self.item_count as f32
    }
}

impl IntoElement for UniformList {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl InteractiveElement for UniformList {
    fn interactivity(&mut self) -> &mut Interactivity {
        &mut self.interactivity
    }
}

impl StatefulInteractiveElement for UniformList {}

impl Element for UniformList {
    type RequestLayoutState = UniformListFrameState;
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
            UniformListFrameState {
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
        let item_height = self.item_height;
        let inset = self.inset;
        let on_visible_range = self.on_visible_range.clone();
        let content_height = self.content_height();
        let content_size = size(bounds.size.width, content_height);
        let scroll_handle = self.scroll_handle.clone();
        let external_offset_y = match &scroll_handle {
            ListScrollHandle::Anchored(handle) => handle.base_offset_y(),
            ListScrollHandle::Uniform(_) => px(0.),
        };
        let items = &mut self.items;

        self.interactivity.prepaint(
            id,
            inspector_id,
            bounds,
            content_size,
            window,
            cx,
            move |_, mut scroll_offset, hitbox, window, cx| {
                match &scroll_handle {
                    ListScrollHandle::Anchored(handle) => {
                        let geometry = ScrollGeometry {
                            columns: 1,
                            line_height: item_height,
                            top_padding: px(0.),
                        };
                        scroll_offset.y = handle.sync(
                            external_offset_y,
                            geometry,
                            item_count,
                            bounds.size,
                            content_size,
                        );
                    }
                    ListScrollHandle::Uniform(handle) => {
                        update_scroll_content(handle, bounds.size, content_size);
                        if item_count > 0 && item_height > px(0.0) {
                            if let Some(request) =
                                handle.0.borrow_mut().deferred_scroll_to_item.take()
                            {
                                apply_deferred_scroll(
                                    request,
                                    &mut scroll_offset,
                                    item_count,
                                    item_height,
                                    bounds.size,
                                );
                            }
                            clamp_scroll_offset(
                                handle,
                                &mut scroll_offset,
                                bounds.size,
                                content_size,
                            );
                        }
                    }
                }
                if item_count == 0 || item_height <= px(0.0) {
                    return hitbox;
                }

                let viewport_start = (-scroll_offset.y).max(px(0.0));
                let viewport_end = (-scroll_offset.y + bounds.size.height).max(px(0.0));

                let first_visible = (viewport_start / item_height).floor() as usize;
                let last_visible = (viewport_end / item_height).ceil() as usize;

                let start = first_visible.saturating_sub(DEFAULT_OVERSCAN);
                let end = cmp::min(last_visible + DEFAULT_OVERSCAN, item_count);
                if let Some(callback) = on_visible_range.as_ref() {
                    callback(start..end, window, cx);
                }

                let content_mask = ContentMask { bounds };
                window.with_content_mask(Some(content_mask), |window| match items {
                    ListItems::Elements(render_item) => {
                        let row_width = (bounds.size.width - inset * 2.).max(px(0.));
                        let available_space = size(
                            AvailableSpace::Definite(row_width),
                            AvailableSpace::Definite(item_height),
                        );
                        for idx in start..end {
                            let origin = point(
                                bounds.origin.x + inset,
                                bounds.origin.y + item_height * idx as f32 + scroll_offset.y,
                            );

                            let mut item = (render_item)(idx, row_width, window, cx);
                            item.layout_as_root(available_space, window, cx);
                            item.prepaint_at(origin, window, cx);
                            frame_state.items.push(item);
                        }
                    }
                    ListItems::Direct(rows) => {
                        rows.prepaint_range(
                            start..end,
                            bounds,
                            inset,
                            item_height,
                            scroll_offset.y,
                            window,
                            cx,
                        );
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
        let items = &mut self.items;
        self.interactivity.paint(
            id,
            inspector_id,
            bounds,
            hitbox.as_ref(),
            window,
            cx,
            |_, window, cx| match items {
                ListItems::Elements(_) => {
                    for item in &mut frame_state.items {
                        item.paint(window, cx);
                    }
                }
                ListItems::Direct(rows) => {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        rows.paint(bounds, window, cx);
                    });
                }
            },
        );
        if let (Some(callback), Some(hitbox)) = (self.on_frame_paint.take(), hitbox) {
            callback(hitbox, window, cx);
        }
    }
}

fn update_scroll_content(
    handle: &UniformListScrollHandle,
    viewport: gpui::Size<Pixels>,
    contents: gpui::Size<Pixels>,
) {
    let mut state = handle.0.borrow_mut();
    state.last_item_size = Some(gpui::ItemSize {
        item: viewport,
        contents,
    });
    state.y_flipped = false;
}

fn apply_deferred_scroll(
    request: DeferredScrollToItem,
    offset: &mut Point<Pixels>,
    item_count: usize,
    item_height: Pixels,
    viewport: gpui::Size<Pixels>,
) {
    let index = request.item_index.min(item_count - 1);
    let item_top = item_height * index as f32;
    let item_bottom = item_top + item_height;
    let margin = item_height * request.offset as f32;
    let viewport_top = -offset.y;
    let viewport_bottom = viewport_top + viewport.height;
    let target_top = match request.strategy {
        ScrollStrategy::Top => item_top - margin,
        ScrollStrategy::Center => item_top + item_height * 0.5 - viewport.height * 0.5,
        ScrollStrategy::Bottom => item_bottom - viewport.height + margin,
        ScrollStrategy::Nearest => {
            if item_top < viewport_top + margin {
                item_top - margin
            } else if item_bottom > viewport_bottom - margin {
                item_bottom - viewport.height + margin
            } else {
                viewport_top
            }
        }
    };
    offset.y = -target_top;
}

fn clamp_scroll_offset(
    handle: &UniformListScrollHandle,
    offset: &mut Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    contents: gpui::Size<Pixels>,
) {
    let min_vertical_scroll_offset = viewport.height - contents.height;
    if offset.y < min_vertical_scroll_offset {
        offset.y = min_vertical_scroll_offset;
    }
    if offset.y > px(0.0) {
        offset.y = px(0.0);
    }
    handle.0.borrow().base_handle.set_offset(*offset);
}

pub(crate) fn uniform_list(
    id: impl Into<ElementId>,
    item_count: usize,
    item_height: Pixels,
    scroll_handle: impl Into<ListScrollHandle>,
    render_item: impl Fn(usize, Pixels, &mut Window, &mut App) -> AnyElement + 'static,
) -> UniformList {
    UniformList::new(
        id,
        item_count,
        item_height,
        scroll_handle.into(),
        render_item,
    )
}
