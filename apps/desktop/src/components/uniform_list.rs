use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    Hitbox, InspectorElementId, InteractiveElement, Interactivity, IntoElement, LayoutId, Overflow,
    Pixels, Point, StatefulInteractiveElement, UniformListScrollHandle, Window, point, px,
    relative, size,
};
use smallvec::SmallVec;
use std::{cmp, rc::Rc};

const DEFAULT_OVERSCAN: usize = 2;

type VisibleRangeCallback = dyn Fn(std::ops::Range<usize>, &mut Window, &mut App);
type RenderItem = dyn Fn(usize, &mut Window, &mut App) -> AnyElement;

pub struct UniformList {
    item_count: usize,
    item_height: Pixels,
    scroll_handle: Option<UniformListScrollHandle>,
    overscan: usize,
    on_visible_range: Option<Rc<VisibleRangeCallback>>,
    interactivity: Interactivity,
    render_item: Rc<RenderItem>,
}

pub struct UniformListFrameState {
    items: SmallVec<[AnyElement; 64]>,
}

impl UniformList {
    pub fn new(
        id: impl Into<ElementId>,
        item_count: usize,
        item_height: Pixels,
        scroll_handle: Option<UniformListScrollHandle>,
        render_item: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let mut interactivity = Interactivity::new();
        interactivity.element_id = Some(id.into());
        interactivity.base_style.overflow.y = Some(Overflow::Scroll);

        let mut this = Self {
            item_count,
            item_height,
            scroll_handle,
            overscan: DEFAULT_OVERSCAN,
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

    #[allow(dead_code)]
    pub fn overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    #[allow(dead_code)]
    pub fn on_visible_range(
        mut self,
        callback: impl Fn(std::ops::Range<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_visible_range = Some(Rc::new(callback));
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
        let overscan = self.overscan;
        let render_item = self.render_item.clone();
        let on_visible_range = self.on_visible_range.clone();
        let content_height = self.content_height();
        let content_size = size(bounds.size.width, content_height);
        let scroll_handle = self.scroll_handle.clone();

        self.interactivity.prepaint(
            id,
            inspector_id,
            bounds,
            content_size,
            window,
            cx,
            move |_, mut scroll_offset, hitbox, window, cx| {
                if let Some(ref scroll_handle) = scroll_handle {
                    let mut state = scroll_handle.0.borrow_mut();
                    state.last_item_size = Some(gpui::ItemSize {
                        item: bounds.size,
                        contents: content_size,
                    });
                    state.y_flipped = false;
                }

                if item_count == 0 || item_height <= px(0.0) {
                    return hitbox;
                }

                let min_vertical_scroll_offset = bounds.size.height - content_height;
                if scroll_offset.y < min_vertical_scroll_offset {
                    scroll_offset.y = min_vertical_scroll_offset;
                }
                if scroll_offset.y > px(0.0) {
                    scroll_offset.y = px(0.0);
                }

                if let Some(ref scroll_handle) = scroll_handle {
                    scroll_handle
                        .0
                        .borrow()
                        .base_handle
                        .set_offset(Point::new(scroll_offset.x, scroll_offset.y));
                }

                let viewport_start = (-scroll_offset.y).max(px(0.0));
                let viewport_end = (-scroll_offset.y + bounds.size.height).max(px(0.0));

                let first_visible = (viewport_start / item_height).floor() as usize;
                let last_visible = (viewport_end / item_height).ceil() as usize;

                let start = first_visible.saturating_sub(overscan);
                let end = cmp::min(last_visible + overscan, item_count);
                if let Some(callback) = on_visible_range.as_ref() {
                    callback(start..end, window, cx);
                }

                let content_mask = ContentMask { bounds };
                window.with_content_mask(Some(content_mask), |window| {
                    for idx in start..end {
                        let origin = point(
                            bounds.origin.x,
                            bounds.origin.y + item_height * idx as f32 + scroll_offset.y,
                        );

                        let mut item = (render_item)(idx, window, cx);
                        let available_space = size(
                            AvailableSpace::Definite(bounds.size.width),
                            AvailableSpace::Definite(item_height),
                        );

                        item.layout_as_root(available_space, window, cx);
                        item.prepaint_at(origin, window, cx);
                        frame_state.items.push(item);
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

pub fn uniform_list(
    id: impl Into<ElementId>,
    item_count: usize,
    item_height: Pixels,
    scroll_handle: impl Into<Option<UniformListScrollHandle>>,
    render_item: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> UniformList {
    UniformList::new(
        id,
        item_count,
        item_height,
        scroll_handle.into(),
        render_item,
    )
}
