//! Platform key bindings and editing actions for [`TextInput`].
//!
//! The bindings follow each platform's text-editing conventions. `secondary`
//! is cmd on macOS and ctrl elsewhere. Home and end go to the ends of the
//! line, which in one line are the text's.

use gpui::{App, ClipboardItem, Context, KeyBinding, Window, actions, point};

use super::history::Snapshot;
use super::{Edited, TextInput};
use crate::components::words::{next_word_end, previous_word_start};
use crate::helpers::secondary_binding;

actions!(
    tape_text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToLineStart,
        DeleteToLineEnd,
        SelectAll,
        Home,
        End,
        SelectToHome,
        SelectToEnd,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        // A text area's.
        Newline,
        Up,
        Down,
        SelectUp,
        SelectDown,
        DocumentStart,
        DocumentEnd,
        SelectToDocumentStart,
        SelectToDocumentEnd,
    ]
);

pub(super) const CONTEXT: &str = "TapeTextInput";
/// The context of an input that leaves up and down to its parent.
pub(super) const CONTEXT_KEEPING_ARROWS: &str = "TapeTextInput TapeKeepsArrows";
/// The context of a text area, [`TextInput::multiline`].
pub(super) const CONTEXT_AREA: &str = "TapeTextInput TapeTextArea";

/// The editing keys of every [`TextInput`].
pub(crate) fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    let area = Some("TapeTextArea");
    // In one line, the document's start and end are the line's.
    let line = Some("TapeTextInput && !TapeTextArea");
    let keys = [
        KeyBinding::new("enter", Newline, area),
        KeyBinding::new("shift-enter", Newline, area),
        KeyBinding::new("up", Up, area),
        KeyBinding::new("down", Down, area),
        KeyBinding::new("shift-up", SelectUp, area),
        KeyBinding::new("shift-down", SelectDown, area),
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        secondary_binding("secondary-a", SelectAll, ctx, cx),
        secondary_binding("secondary-v", Paste, ctx, cx),
        secondary_binding("secondary-c", Copy, ctx, cx),
        secondary_binding("secondary-x", Cut, ctx, cx),
        secondary_binding("secondary-z", Undo, ctx, cx),
        secondary_binding("secondary-shift-z", Redo, ctx, cx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new("shift-home", SelectToHome, ctx),
        KeyBinding::new("shift-end", SelectToEnd, ctx),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, ctx),
    ];
    cx.bind_keys(keys);
    if cfg!(target_os = "macos") {
        let vertical = Some("TapeTextInput && !TapeKeepsArrows && !TapeTextArea");
        cx.bind_keys([
            KeyBinding::new("cmd-up", DocumentStart, area),
            KeyBinding::new("cmd-down", DocumentEnd, area),
            KeyBinding::new("cmd-shift-up", SelectToDocumentStart, area),
            KeyBinding::new("cmd-shift-down", SelectToDocumentEnd, area),
            KeyBinding::new("cmd-left", Home, ctx),
            KeyBinding::new("cmd-right", End, ctx),
            KeyBinding::new("cmd-shift-left", SelectToHome, ctx),
            KeyBinding::new("cmd-shift-right", SelectToEnd, ctx),
            KeyBinding::new("alt-left", WordLeft, ctx),
            KeyBinding::new("alt-right", WordRight, ctx),
            KeyBinding::new("alt-shift-left", SelectWordLeft, ctx),
            KeyBinding::new("alt-shift-right", SelectWordRight, ctx),
            KeyBinding::new("alt-backspace", DeleteWordLeft, ctx),
            KeyBinding::new("alt-delete", DeleteWordRight, ctx),
            KeyBinding::new("cmd-backspace", DeleteToLineStart, ctx),
            KeyBinding::new("ctrl-k", DeleteToLineEnd, ctx),
            KeyBinding::new("up", Home, vertical),
            KeyBinding::new("down", End, vertical),
            KeyBinding::new("shift-up", SelectToHome, vertical),
            KeyBinding::new("shift-down", SelectToEnd, vertical),
            // Emacs.
            KeyBinding::new("ctrl-a", Home, ctx),
            KeyBinding::new("ctrl-e", End, ctx),
            KeyBinding::new("ctrl-b", Left, ctx),
            KeyBinding::new("ctrl-f", Right, ctx),
            KeyBinding::new("ctrl-h", Backspace, ctx),
            KeyBinding::new("ctrl-d", Delete, ctx),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-left", WordLeft, ctx),
            KeyBinding::new("ctrl-right", WordRight, ctx),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, ctx),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, ctx),
            KeyBinding::new("ctrl-backspace", DeleteWordLeft, ctx),
            KeyBinding::new("ctrl-delete", DeleteWordRight, ctx),
            KeyBinding::new("ctrl-home", Home, line),
            KeyBinding::new("ctrl-end", End, line),
            KeyBinding::new("ctrl-shift-home", SelectToHome, line),
            KeyBinding::new("ctrl-shift-end", SelectToEnd, line),
            KeyBinding::new("ctrl-home", DocumentStart, area),
            KeyBinding::new("ctrl-end", DocumentEnd, area),
            KeyBinding::new("ctrl-shift-home", SelectToDocumentStart, area),
            KeyBinding::new("ctrl-shift-end", SelectToDocumentEnd, area),
            KeyBinding::new("shift-insert", Paste, ctx),
            KeyBinding::new("ctrl-insert", Copy, ctx),
            KeyBinding::new("shift-delete", Cut, ctx),
            KeyBinding::new("ctrl-y", Redo, ctx),
        ]);
    }
}

impl TextInput {
    pub(super) fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    pub(super) fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    pub(super) fn select_left(
        &mut self,
        _: &SelectLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    pub(super) fn select_right(
        &mut self,
        _: &SelectRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    pub(super) fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_start_before_cursor(), window, cx);
    }

    pub(super) fn word_right(
        &mut self,
        _: &WordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(self.word_end_after_cursor(), window, cx);
    }

    pub(super) fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.word_start_before_cursor(), window, cx);
    }

    pub(super) fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.word_end_after_cursor(), window, cx);
    }

    pub(super) fn select_all(
        &mut self,
        _: &SelectAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    pub(super) fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_start(self.cursor_offset()), window, cx);
    }

    pub(super) fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_end(self.cursor_offset()), window, cx);
    }

    pub(super) fn select_to_home(
        &mut self,
        _: &SelectToHome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.line_start(self.cursor_offset()), window, cx);
    }

    pub(super) fn select_to_end(
        &mut self,
        _: &SelectToEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.line_end(self.cursor_offset()), window, cx);
    }

    pub(super) fn document_start(
        &mut self,
        _: &DocumentStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(0, window, cx);
    }

    pub(super) fn document_end(
        &mut self,
        _: &DocumentEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(self.content.len(), window, cx);
    }

    pub(super) fn select_to_document_start(
        &mut self,
        _: &SelectToDocumentStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(0, window, cx);
    }

    pub(super) fn select_to_document_end(
        &mut self,
        _: &SelectToDocumentEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.content.len(), window, cx);
    }

    pub(super) fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(None, "\n", true, window, cx);
    }

    pub(super) fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.row_offset(-1), window, cx);
    }

    pub(super) fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.row_offset(1), window, cx);
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.row_offset(-1), window, cx);
    }

    pub(super) fn select_down(
        &mut self,
        _: &SelectDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.row_offset(1), window, cx);
    }

    pub(super) fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    pub(super) fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    pub(super) fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(self.word_start_before_cursor(), window, cx);
    }

    pub(super) fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(self.word_end_after_cursor(), window, cx);
    }

    pub(super) fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(self.line_start(self.cursor_offset()), window, cx);
    }

    pub(super) fn delete_to_line_end(
        &mut self,
        _: &DeleteToLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(self.line_end(self.cursor_offset()), window, cx);
    }

    pub(super) fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    pub(super) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, window, cx);
        }
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    pub(super) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.read_only {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.edit(None, "", false, window, cx)
        }
    }

    pub(super) fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only
            && let Some(before) = self.history.undo(self.snapshot())
        {
            self.restore(before, window, cx);
        }
    }

    pub(super) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only
            && let Some(after) = self.history.redo(self.snapshot())
        {
            self.restore(after, window, cx);
        }
    }

    /// Inserts `text` as one step of its own; in one line, line breaks
    /// become spaces.
    pub(super) fn paste_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(None, text, false, window, cx);
    }

    /// Deletes the selection, or else the text between the cursor and `target`.
    fn delete_to(&mut self, target: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let cursor = self.cursor_offset();
        let range = if self.selected_range.is_empty() {
            cursor.min(target)..cursor.max(target)
        } else {
            self.selected_range.clone()
        };
        self.edit(Some(range), "", false, window, cx);
    }

    /// The offset `rows` rows above (negative) or below the cursor, at the
    /// same x; past the first row, the start, and past the last, the end.
    fn row_offset(&self, rows: i32) -> usize {
        let past = if rows < 0 { 0 } else { self.content.len() };
        let Some(area) = self.current_area() else {
            return past;
        };
        let cursor = area.position_for_index(self.cursor_offset());
        // The middle of the target row.
        let y = cursor.y + area.line_height * (rows as f32 + 0.5);
        if y < gpui::px(0.) || y >= area.height() {
            return past;
        }
        self.clamp_offset(area.index_for_position(point(cursor.x, y)))
    }

    fn word_start_before_cursor(&self) -> usize {
        previous_word_start(&self.content, self.cursor_offset())
    }

    fn word_end_after_cursor(&self) -> usize {
        next_word_end(&self.content, self.cursor_offset())
    }

    fn restore(&mut self, snapshot: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.content = snapshot.content;
        self.selected_range = snapshot.selected_range;
        self.selection_reversed = snapshot.selection_reversed;
        self.publish_selection(cx);
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.emit(Edited);
        cx.notify();
    }
}
