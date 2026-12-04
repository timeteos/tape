//! A one-line text input: typing through the platform input handler (IME
//! composition included), selection by mouse and keyboard, clipboard, word
//! movement and deletion, undo and redo.
//!
//! A port of GPUI's `examples/input.rs` at the pinned revision, with
//! character (not grapheme) boundaries, horizontal scrolling and the theme.
//! Its keys are bound in the `TapeTextInput` context ([`bind_keys`]); the
//! files beside this one hold them (`actions`), the mouse (`mouse`), the line
//! drawing (`element`) and the undo steps (`history`).

mod actions;
mod element;
mod history;
mod mouse;

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    MouseButton, Pixels, Point, ShapedLine, SharedString, UTF16Selection, Window, point, px, rems,
};

pub(crate) use self::actions::{Backspace, Delete, bind_keys};
use self::actions::{CONTEXT, CONTEXT_KEEPING_ARROWS};
use self::element::TextElement;
use self::history::{History, Snapshot};
use crate::assets::MONO_FONT_FAMILY;
use crate::components::primary_selection;
use crate::components::ui::{h_flex, mono};
use crate::components::words::plain_word_char;
use crate::theme::{BASE_REM_SIZE, Theme, theme};

/// The user changed the text (not [`TextInput::set_text`]).
pub(crate) struct Edited;

type InputColor = fn(&Theme) -> gpui::Rgba;

pub(crate) struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    /// In bytes of `content`, on char boundaries.
    selected_range: Range<usize>,
    selection_reversed: bool,
    /// The IME composition.
    marked_range: Option<Range<usize>>,
    read_only: bool,
    /// Text size, color and weight of an input that reads as plain text: its
    /// box shows only on hover and focus.
    bare: Option<(f32, InputColor, gpui::FontWeight)>,
    /// How far the line is scrolled left, so the cursor stays visible.
    /// Negative while a centered line fits and is shifted right.
    scroll_x: Pixels,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    max_chars: Option<usize>,
    monospace_columns: Option<usize>,
    /// Centers the line (or placeholder) while it fits the field.
    centered: bool,
    history: History,
    /// Up and down are not this input's (macOS: home and end).
    keeps_arrows: bool,
}

impl EventEmitter<Edited> for TextInput {}

impl TextInput {
    pub(crate) fn new(text: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let content: SharedString = text.into();
        let end = content.len();
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            content,
            placeholder: SharedString::default(),
            selected_range: end..end,
            selection_reversed: false,
            marked_range: None,
            read_only: false,
            bare: None,
            scroll_x: px(0.),
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            max_chars: None,
            monospace_columns: None,
            centered: false,
            history: History::default(),
            keeps_arrows: false,
        }
    }

    /// Typing or pasting stops at `max` characters.
    pub(crate) fn with_max_chars(mut self, max: usize) -> Self {
        self.max_chars = Some(max);
        self
    }

    /// Sizes the field to a number of monospace characters without limiting input.
    pub(crate) fn with_monospace_columns(mut self, columns: usize) -> Self {
        self.monospace_columns = Some(columns);
        self
    }

    /// Centers the text and placeholder while they fit the field.
    pub(crate) fn centered(mut self) -> Self {
        self.centered = true;
        self
    }

    /// Its place in the Tab order.
    pub(crate) fn with_tab_index(mut self, index: isize) -> Self {
        self.focus_handle = self.focus_handle.tab_index(index);
        self
    }

    /// Up and down go to the parent (a list the input filters), not to the
    /// start and end of the line.
    pub(crate) fn keeping_arrows(mut self) -> Self {
        self.keeps_arrows = true;
        self
    }

    /// Draws the input as plain text of this size, color and weight.
    pub(crate) fn bare(mut self, size: f32, color: InputColor, weight: gpui::FontWeight) -> Self {
        self.bare = Some((size, color, weight));
        self
    }

    pub(crate) fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub(crate) fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text, cursor at its end, and forgets the undo steps; not
    /// an [`Edited`].
    pub(crate) fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.content = text.into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_x = px(0.);
        self.history.clear();
        cx.notify();
    }

    pub(crate) fn set_placeholder(&mut self, placeholder: impl Into<SharedString>) {
        self.placeholder = placeholder.into();
    }

    /// A read-only input keeps its focus and selection, and refuses edits.
    pub(crate) fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            self.focus_handle = self.focus_handle.clone().tab_stop(!read_only);
            cx.notify();
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.history.end_group();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.history.end_group();
        window.notify_text_selection_changed(&self.focus_handle);
        // A drag publishes its selection when the button is released.
        if !self.is_selecting {
            self.publish_selection(cx);
        }
        cx.notify()
    }

    /// Linux: the selection becomes the primary selection.
    fn publish_selection(&self, cx: &App) {
        if !self.selected_range.is_empty() {
            primary_selection::write(&self.content[self.selected_range.clone()], cx);
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            content: self.content.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        }
    }

    fn edit_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone())
    }

    fn single_line_text(&self, range: &Range<usize>, text: &str) -> String {
        let text = text.replace(['\r', '\n'], " ");
        if let Some(max) = self.max_chars {
            let kept = self.content[..range.start].chars().count()
                + self.content[range.end..].chars().count();
            text.chars().take(max.saturating_sub(kept)).collect()
        } else {
            text
        }
    }

    /// Replaces a byte range, the IME composition, or the current selection.
    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = self.edit_range(range);
        let fitted = self.single_line_text(&range, new_text);
        let composing = self.marked_range.is_some();
        // Nothing fits under `max_chars`: keep the selection rather than
        // delete it for nothing.
        if fitted.is_empty() && !new_text.is_empty() && !composing {
            return;
        }
        let new_text = fitted;
        // A composition becomes a step in `end_composition`, below.
        if !composing {
            if self.content[range.clone()] != new_text {
                let typing = typed && range.is_empty() && range.start == self.cursor_offset();
                if typing
                    && self.content[..range.start].ends_with(char::is_whitespace)
                    && new_text.starts_with(plain_word_char)
                {
                    self.history.end_group();
                }
                self.history.record(self.snapshot(), typing);
            } else {
                if !typed {
                    self.history.end_group();
                }
                if self.selected_range == range && range.is_empty() {
                    return;
                }
            }
        }
        self.content =
            (self.content[0..range.start].to_owned() + &new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        if composing {
            self.history.end_composition(&self.content);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(Edited);
        cx.notify();
    }

    /// Removes the final character and leaves the cursor at the end.
    pub(crate) fn delete_last_character(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.content.len();
        self.edit(
            Some(self.previous_boundary(end)..end),
            "",
            false,
            window,
            cx,
        );
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content[offset..]
            .chars()
            .next()
            .map_or(self.content.len(), |ch| offset + ch.len_utf8())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        self.history.end_group();
        self.publish_selection(cx);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.take().is_some() {
            self.history.end_composition(&self.content);
            cx.emit(Edited);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|range| self.range_from_utf16(&range));
        self.edit(range, new_text, true, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = self.edit_range(range_utf16.map(|range| self.range_from_utf16(&range)));
        let new_text = self.single_line_text(&range, new_text);

        if self.marked_range.is_none() {
            self.history.start_composition(self.snapshot());
        }
        self.content =
            (self.content[0..range.start].to_owned() + &new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            // An empty mark ends (cancels) the composition.
            self.marked_range = None;
            self.history.end_composition(&self.content);
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(Edited);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        let left = bounds.left() - self.scroll_x;
        Some(Bounds::from_corners(
            point(left + last_layout.x_for_index(range.start), bounds.top()),
            point(left + last_layout.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x + self.scroll_x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        let (size, color, weight) = self
            .bare
            .map(|(size, color, weight)| (size, color(t), weight))
            .unwrap_or((
                13.,
                if self.read_only {
                    t.text_muted
                } else {
                    t.text_primary
                },
                gpui::FontWeight::NORMAL,
            ));
        let line_height = window.rem_size() * ((size + 5.) / BASE_REM_SIZE.as_f32());
        let horizontal_padding = px(8.);
        h_flex()
            .map(|input| {
                if let Some(columns) = self.monospace_columns {
                    let text_system = window.text_system();
                    let font = gpui::Font {
                        weight,
                        ..gpui::font(MONO_FONT_FAMILY)
                    };
                    let font_id = text_system.resolve_font(&font);
                    let font_size = window.rem_size() * (size / 16.);
                    let advance = text_system
                        .advance(font_id, font_size, '0')
                        .map_or(font_size, |advance| advance.width);
                    // Two one-pixel borders and two pixels for the caret.
                    let width =
                        (advance * columns as f32).ceil() + horizontal_padding * 2. + px(4.);
                    mono(input).w(width)
                } else {
                    input.w_full()
                }
            })
            .h(line_height + px(12.))
            .px(horizontal_padding)
            .key_context(if self.keeps_arrows {
                CONTEXT_KEEPING_ARROWS
            } else {
                CONTEXT
            })
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::delete_to_line_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_to_home))
            .on_action(cx.listener(Self::select_to_end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_middle_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .border_1()
            .rounded_sm()
            .map(|input| {
                if self.bare.is_some() {
                    input
                        .border_color(gpui::transparent_black())
                        .hover(|style| {
                            style
                                .bg(theme().bg_input)
                                .border_color(theme().border_input)
                        })
                } else {
                    input.bg(t.bg_input).border_color(t.border_input)
                }
            })
            .focus(|style| style.border_color(theme().border_focus))
            .text_size(rems(size / 16.))
            .line_height(line_height)
            .font_weight(weight)
            .text_color(color)
            .overflow_hidden()
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
