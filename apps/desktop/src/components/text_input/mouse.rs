//! Mouse selection in a [`TextInput`]: click, shift-click, double click for a
//! word, triple click for the line, drag; on Linux, middle click pastes the
//! primary selection.

use gpui::{Context, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window, point};

use super::TextInput;
use crate::components::{primary_selection, words};

impl TextInput {
    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only a single click or a shift-click drags; a word or line
        // selection stays as it is when the pointer moves.
        self.is_selecting = event.modifiers.shift || event.click_count == 1;
        let index = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(index, window, cx);
        } else {
            match event.click_count {
                1 => self.move_to(index, window, cx),
                2 => {
                    let word = words::word_at(&self.content, index);
                    self.move_to(word.start, window, cx);
                    self.select_to(word.end, window, cx);
                }
                _ => {
                    self.move_to(self.line_start(index), window, cx);
                    self.select_to(self.line_end(index), window, cx);
                }
            }
        }
        if !self.is_selecting {
            self.publish_selection(cx);
        }
    }

    /// The selection is final: on Linux it becomes the primary selection.
    pub(super) fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.is_selecting = false;
            self.publish_selection(cx);
        }
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    /// Linux: pastes the primary selection at the pointer.
    pub(super) fn on_middle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if let Some(text) = primary_selection::read(cx) {
            self.focus_handle.focus(window, cx);
            let index = self.index_for_mouse_position(event.position);
            self.move_to(index, window, cx);
            self.paste_text(&text, window, cx);
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        if self.rows.is_some() {
            let (Some(bounds), Some(area)) = (self.last_bounds.as_ref(), self.last_area.as_ref())
            else {
                return 0;
            };
            let local = position - bounds.origin + point(Pixels::ZERO, self.scroll_y);
            return self.clamp_offset(area.index_for_position(local));
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        self.clamp_offset(line.closest_index_for_x(position.x - bounds.left() + self.scroll_x))
    }
}
