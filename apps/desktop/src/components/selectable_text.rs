//! Selectable reading text with GPUI styling and focus-scoped clipboard actions.
//!
//! [`selectable_text`] draws like [`StyledText`] (it inherits the parent's
//! text style and wraps) and adds: press and drag to select, double click for
//! a word, triple click for everything, shift-click to extend, an I-beam
//! cursor, and `secondary-c` (also `ctrl-insert` off macOS) and
//! `secondary-a` while it has the focus.
//!
//! Each element owns its selection and a [`FocusHandle`]. It takes focus on
//! mouse down and sets the
//! `TapeSelectableText` key context, which scopes copy to its focus path. The
//! selection is drawn only while the element has the focus, so there is one
//! selection at a time, and a press outside the element clears it. Escape,
//! space and the other bindings bubble from this context to the ones above.
//! On Linux a finished selection also becomes the primary selection.
//!
//! Use it for text that is only read. A clickable or draggable surface (row,
//! card, button) must not hold one: its press would select instead.

use std::any::TypeId;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, ClipboardItem, CursorStyle, DispatchPhase, ElementId, FocusHandle,
    GlobalElementId, HighlightStyle, Hitbox, HitboxBehavior, InspectorElementId, KeyBinding,
    KeyContext, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    SharedString, StyledText, TextAlign, TextLayout, Window, actions,
};

use crate::components::{primary_selection, words};
use crate::theme::theme;

actions!(tape_selectable_text, [Copy, SelectAll]);

const CONTEXT: &str = "TapeSelectableText";

/// The keys of every [`SelectableText`]; `secondary` is cmd on macOS and ctrl
/// elsewhere.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("secondary-c", Copy, Some(CONTEXT)),
        KeyBinding::new("secondary-a", SelectAll, Some(CONTEXT)),
    ]);
    if !cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("ctrl-insert", Copy, Some(CONTEXT))]);
    }
}

/// Text to read and select. `id` must be unique among its siblings (it keys
/// the selection and the focus).
pub(crate) fn selectable_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> SelectableText {
    SelectableText {
        id: id.into(),
        text: text.into(),
        emphasis: Vec::new(),
        styled: None,
    }
}

/// Text to read and select, made of `parts` whose odd ones are emphasized:
/// bold, in the color of the text rather than the muted one around it.
pub(crate) fn emphasized_text(id: impl Into<ElementId>, parts: &[&str]) -> SelectableText {
    let mut text = String::new();
    let mut emphasis = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let start = text.len();
        text.push_str(part);
        if index % 2 == 1 {
            emphasis.push(start..text.len());
        }
    }
    SelectableText {
        emphasis,
        ..selectable_text(id, text)
    }
}

pub(crate) struct SelectableText {
    id: ElementId,
    text: SharedString,
    /// Byte ranges drawn bold, in the text's color.
    emphasis: Vec<Range<usize>>,
    /// Made by `request_layout`, once the selection to draw is known.
    styled: Option<StyledText>,
}

/// What the selection of one element is about.
struct Selection {
    /// The text it was made on: another text forgets it.
    text: SharedString,
    /// Where the press happened; `head` follows the pointer.
    anchor: usize,
    head: usize,
    dragging: bool,
}

impl Selection {
    fn new(text: SharedString) -> Self {
        Self {
            text,
            anchor: 0,
            head: 0,
            dragging: false,
        }
    }

    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Linux: the finished selection becomes the primary selection.
    fn publish(&self, cx: &App) {
        let range = self.range();
        if !range.is_empty() {
            primary_selection::write(&self.text[range], cx);
        }
    }
}

/// The state of one element, kept between frames under its id.
#[derive(Clone)]
pub(crate) struct SelectableTextState {
    focus: FocusHandle,
    selection: Rc<RefCell<Selection>>,
}

impl SelectableTextState {
    /// What to draw for `text`: the selection, forgotten when the text
    /// changed or the focus is elsewhere.
    fn visible_selection(&self, text: &SharedString, window: &Window) -> Range<usize> {
        let mut selection = self.selection.borrow_mut();
        if selection.text != *text || !self.focus.is_focused(window) {
            *selection = Selection::new(text.clone());
        }
        selection.range()
    }

    /// A press on the text, `index` the char under the pointer.
    fn press(&self, event: &MouseDownEvent, index: usize, window: &mut Window, cx: &mut App) {
        let extends = event.modifiers.shift && self.focus.is_focused(window);
        // Take the focus here, and keep a focusable parent from taking it.
        window.focus(&self.focus, cx);
        window.prevent_default();
        let mut selection = self.selection.borrow_mut();
        if extends {
            selection.head = index;
        } else {
            match event.click_count {
                1 => (selection.anchor, selection.head) = (index, index),
                2 => {
                    let word = words::word_at(&selection.text, index);
                    (selection.anchor, selection.head) = (word.start, word.end);
                }
                _ => (selection.anchor, selection.head) = (0, selection.text.len()),
            }
        }
        selection.dragging = extends || event.click_count == 1;
        if !selection.dragging {
            selection.publish(cx);
        }
        window.refresh();
    }

    /// The pointer moved while a press selects.
    fn drag(&self, event: &MouseMoveEvent, index: usize, window: &mut Window, cx: &mut App) {
        let mut selection = self.selection.borrow_mut();
        if event.pressed_button == Some(MouseButton::Left) {
            selection.head = index;
        } else {
            // The button was released where we were not told.
            selection.dragging = false;
            selection.publish(cx);
        }
        window.refresh();
    }

    fn release(&self, window: &mut Window, cx: &mut App) {
        let mut selection = self.selection.borrow_mut();
        if selection.dragging {
            selection.dragging = false;
            selection.publish(cx);
            window.refresh();
        }
    }

    /// A press elsewhere.
    fn clear(&self, window: &mut Window) {
        let mut selection = self.selection.borrow_mut();
        if selection.dragging || !selection.range().is_empty() {
            *selection = Selection::new(selection.text.clone());
            window.refresh();
        }
    }

    fn copy(&self, cx: &mut App) {
        let selection = self.selection.borrow();
        let range = selection.range();
        if !range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selection.text[range].to_string()));
        }
    }

    fn select_all(&self, window: &mut Window, cx: &mut App) {
        let mut selection = self.selection.borrow_mut();
        (selection.anchor, selection.head) = (0, selection.text.len());
        selection.publish(cx);
        window.refresh();
    }
}

/// The char under `position` (the nearest one outside the text), on a char
/// boundary of `text`.
fn index_at(
    layout: &TextLayout,
    text: &str,
    align: TextAlign,
    mut position: Point<Pixels>,
) -> usize {
    // A truncated text shows a prefix of `text` and then "…": only that
    // prefix can be selected by the pointer.
    let shown = layout.text();
    let visible = text
        .char_indices()
        .zip(shown.chars())
        .find(|((_, source), shown)| source != shown)
        .map_or(shown.len().min(text.len()), |((index, _), _)| index);
    let bounds = layout.bounds();
    if position.y >= bounds.bottom() {
        return visible;
    }
    if align != TextAlign::Left && position.y >= bounds.top() {
        // GPUI's hit test uses left-aligned coordinates. Match the offset
        // used in paint for this particular wrapped row.
        let mut row = ((position.y - bounds.top()) / layout.line_height()) as usize;
        for line in layout.line_layouts() {
            let wraps = line.wrap_boundaries();
            if row > wraps.len() {
                row -= wraps.len() + 1;
                continue;
            }
            let x = |index| {
                let boundary: &gpui::WrapBoundary = &wraps[index];
                line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix]
                    .position
                    .x
            };
            let start = row.checked_sub(1).map_or(Pixels::ZERO, x);
            let end = if row == wraps.len() {
                line.unwrapped_layout.width
            } else {
                x(row)
            };
            let padding = bounds.size.width - (end - start);
            position.x -= if align == TextAlign::Center {
                padding / 2.
            } else {
                padding
            };
            break;
        }
    }
    let mut index = layout
        .index_for_position(position)
        .unwrap_or_else(|nearest| nearest)
        .min(visible);
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

impl IntoElement for SelectableText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SelectableText {
    type RequestLayoutState = SelectableTextState;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = window.with_element_state(
            id.expect("a selectable text has an id"),
            |state: Option<SelectableTextState>, _| {
                let state = state.unwrap_or_else(|| SelectableTextState {
                    focus: cx.focus_handle(),
                    selection: Rc::new(RefCell::new(Selection::new(self.text.clone()))),
                });
                (state.clone(), state)
            },
        );
        let range = state.visible_selection(&self.text, window);
        let t = theme();
        let selection = (!range.is_empty()).then(|| {
            (
                range,
                HighlightStyle {
                    background_color: Some(t.selection.into()),
                    ..Default::default()
                },
            )
        });
        let emphasis = self.emphasis.iter().map(|range| {
            (
                range.clone(),
                HighlightStyle {
                    color: Some(t.text_primary.into()),
                    font_weight: Some(gpui::FontWeight::BOLD),
                    ..Default::default()
                },
            )
        });
        let mut styled = StyledText::new(self.text.clone())
            .with_highlights(gpui::combine_highlights(emphasis, selection));
        let (layout_id, ()) = styled.request_layout(None, inspector_id, window, cx);
        self.styled = Some(styled);
        (layout_id, state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let styled = self.styled.as_mut().expect("request_layout made the text");
        styled.prepaint(None, inspector_id, bounds, &mut (), window, cx);
        window.set_focus_handle(&state.focus, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut styled = self.styled.take().expect("request_layout made the text");
        let layout = styled.layout().clone();
        let align = window.text_style().text_align;
        let text = self.text.clone();

        let mut key_context = KeyContext::default();
        key_context.add(CONTEXT);
        window.set_key_context(key_context);
        window.set_cursor_style(CursorStyle::IBeam, hitbox);

        window.on_action(TypeId::of::<Copy>(), {
            let state = state.clone();
            move |_, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    state.copy(cx);
                }
            }
        });
        window.on_action(TypeId::of::<SelectAll>(), {
            let state = state.clone();
            move |_, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    state.select_all(window, cx);
                }
            }
        });

        window.on_mouse_event({
            let (state, layout, text, hitbox) =
                (state.clone(), layout.clone(), text.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                let hovered = hitbox.is_hovered(window);
                if phase == DispatchPhase::Capture && !hovered {
                    state.clear(window);
                } else if phase == DispatchPhase::Bubble
                    && hovered
                    && event.button == MouseButton::Left
                {
                    state.press(
                        event,
                        index_at(&layout, &text, align, event.position),
                        window,
                        cx,
                    );
                }
            }
        });
        window.on_mouse_event({
            let (state, layout, text) = (state.clone(), layout, text);
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && state.focus.is_focused(window)
                    && state.selection.borrow().dragging
                {
                    state.drag(
                        event,
                        index_at(&layout, &text, align, event.position),
                        window,
                        cx,
                    );
                }
            }
        });
        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    state.release(window, cx);
                }
            }
        });

        styled.paint(None, inspector_id, bounds, &mut (), &mut (), window, cx);
    }
}
