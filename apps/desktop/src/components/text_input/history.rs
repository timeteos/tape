//! Undo and redo of one [`TextInput`](super::TextInput).

use std::collections::VecDeque;
use std::ops::Range;

use gpui::SharedString;

/// The most steps kept.
const MAX_STEPS: usize = 100;

/// The state an undo returns to.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Snapshot {
    pub(super) content: SharedString,
    pub(super) selected_range: Range<usize>,
    pub(super) selection_reversed: bool,
}

/// The snapshots before each step, most recent last.
///
/// A step is one edit, except that typed insertions in a row form one step:
/// the group ends at the next cursor move or click ([`History::end_group`]),
/// deletion, paste, cut, undo or the start of a word after whitespace.
/// An IME composition, from its first mark to its end, is one step, and
/// none (redo kept) if it ends with the text it started from.
#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Snapshot>,
    redo: VecDeque<Snapshot>,
    /// The last step is typing that the next typed text continues.
    typing: bool,
    /// The state before the IME composition in progress.
    composition: Option<Snapshot>,
}

impl History {
    /// An IME composition starts from `before`.
    pub(super) fn start_composition(&mut self, before: Snapshot) {
        self.composition = Some(before);
    }

    /// The composition ended (committed or cancelled) with `content`: it is
    /// a step if it changed the text.
    pub(super) fn end_composition(&mut self, content: &str) {
        match self.composition.take() {
            Some(before) if before.content != content => self.record(before, false),
            _ => self.end_group(),
        }
    }

    /// An edit is about to change the input from `before`. `typing` is an
    /// insertion that can join the previous step. Any edit clears redo.
    pub(super) fn record(&mut self, before: Snapshot, typing: bool) {
        self.redo.clear();
        if typing && self.typing {
            return;
        }
        push_capped(&mut self.undo, before);
        self.typing = typing;
    }

    /// The next typed text starts a new step.
    pub(super) fn end_group(&mut self) {
        self.typing = false;
    }

    /// The state to go back to, given the `current` one, or `None`.
    pub(super) fn undo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let previous = self.undo.pop_back()?;
        push_capped(&mut self.redo, current);
        self.typing = false;
        self.composition = None;
        Some(previous)
    }

    /// The state undone last, given the `current` one, or `None`.
    pub(super) fn redo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let next = self.redo.pop_back()?;
        push_capped(&mut self.undo, current);
        self.typing = false;
        self.composition = None;
        Some(next)
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

fn push_capped(steps: &mut VecDeque<Snapshot>, snapshot: Snapshot) {
    if steps.len() == MAX_STEPS {
        steps.pop_front();
    }
    steps.push_back(snapshot);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(content: &str) -> Snapshot {
        let end = content.len();
        Snapshot {
            content: content.to_owned().into(),
            selected_range: end..end,
            selection_reversed: false,
        }
    }

    #[test]
    fn typed_insertions_in_a_row_are_one_step() {
        let mut history = History::default();
        history.record(snapshot(""), true);
        history.record(snapshot("a"), true);
        history.record(snapshot("ab"), true);
        assert_eq!(history.undo(snapshot("abc")), Some(snapshot("")));
        assert_eq!(history.undo(snapshot("")), None);
    }

    #[test]
    fn a_cursor_move_ends_the_typing_group() {
        let mut history = History::default();
        history.record(snapshot(""), true);
        history.record(snapshot("a"), true);
        history.end_group();
        history.record(snapshot("ab"), true);
        assert_eq!(history.undo(snapshot("abc")), Some(snapshot("ab")));
        assert_eq!(history.undo(snapshot("ab")), Some(snapshot("")));
    }

    #[test]
    fn a_deletion_is_its_own_step_and_ends_the_group() {
        let mut history = History::default();
        history.record(snapshot(""), true);
        history.record(snapshot("ab"), false);
        history.record(snapshot("a"), true);
        assert_eq!(history.undo(snapshot("ac")), Some(snapshot("a")));
        assert_eq!(history.undo(snapshot("a")), Some(snapshot("ab")));
        assert_eq!(history.undo(snapshot("ab")), Some(snapshot("")));
    }

    #[test]
    fn redo_replays_what_undo_left_and_a_new_edit_clears_it() {
        let mut history = History::default();
        history.record(snapshot(""), true);
        let before = history.undo(snapshot("a")).unwrap();
        assert_eq!(before, snapshot(""));
        assert_eq!(history.redo(snapshot("")), Some(snapshot("a")));
        assert_eq!(history.undo(snapshot("a")), Some(snapshot("")));
        history.record(snapshot(""), false);
        assert_eq!(history.redo(snapshot("b")), None);
    }

    #[test]
    fn undo_ends_the_typing_group() {
        let mut history = History::default();
        history.record(snapshot(""), true);
        history.undo(snapshot("a"));
        history.redo(snapshot(""));
        history.record(snapshot("a"), true);
        assert_eq!(history.undo(snapshot("ab")), Some(snapshot("a")));
    }

    #[test]
    fn a_composition_is_one_step() {
        let mut history = History::default();
        history.start_composition(snapshot("a"));
        history.end_composition("a日本");
        assert_eq!(history.undo(snapshot("a日本")), Some(snapshot("a")));
    }

    #[test]
    fn a_cancelled_composition_keeps_redo() {
        let mut history = History::default();
        history.record(snapshot("a"), true);
        history.undo(snapshot("ab"));
        history.start_composition(snapshot("a"));
        history.end_composition("a");
        assert_eq!(history.redo(snapshot("a")), Some(snapshot("ab")));
    }

    #[test]
    fn only_the_last_steps_are_kept() {
        let mut history = History::default();
        for step in 0..MAX_STEPS + 10 {
            history.record(snapshot(&step.to_string()), false);
        }
        let mut undone = 0;
        while history.undo(snapshot("now")).is_some() {
            undone += 1;
        }
        assert_eq!(undone, MAX_STEPS);
    }

    #[test]
    fn clear_forgets_everything() {
        let mut history = History::default();
        history.record(snapshot(""), false);
        history.undo(snapshot("a"));
        history.clear();
        assert_eq!(history.undo(snapshot("a")), None);
        assert_eq!(history.redo(snapshot("a")), None);
    }
}
