//! Word boundaries, shared by the text input and the selectable text.
//!
//! A word is a run of letters, digits, combining marks (a decomposed accent
//! stays with its letter) and `_`; an apostrophe between two of those belongs
//! to the word ("don't"). Offsets are bytes of the text.

use std::ops::Range;

use unicode_normalization::char::is_combining_mark;

pub(super) fn plain_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || is_combining_mark(ch)
}

fn word_char(text: &str, index: usize, ch: char) -> bool {
    plain_word_char(ch)
        || (matches!(ch, '\'' | '’')
            && text[..index].ends_with(plain_word_char)
            && text[index + ch.len_utf8()..].starts_with(plain_word_char))
}

fn scan_left(text: &str, offset: usize, word: bool) -> usize {
    text[..offset]
        .char_indices()
        .rev()
        .find(|&(index, ch)| word_char(text, index, ch) != word)
        .map_or(0, |(index, ch)| index + ch.len_utf8())
}

fn scan_right(text: &str, offset: usize, word: bool) -> usize {
    text[offset..]
        .char_indices()
        .find(|&(index, ch)| word_char(text, offset + index, ch) != word)
        .map_or(text.len(), |(index, _)| offset + index)
}

/// Where the word before the given char boundary starts.
pub(crate) fn previous_word_start(text: &str, offset: usize) -> usize {
    scan_left(text, scan_left(text, offset, false), true)
}

/// Where the word after the given char boundary ends.
pub(crate) fn next_word_end(text: &str, offset: usize) -> usize {
    scan_right(text, scan_right(text, offset, false), true)
}

/// Selects the word at the given char boundary. At the end of a word,
/// selects that word. Elsewhere, selects the surrounding separators.
pub(crate) fn word_at(text: &str, offset: usize) -> Range<usize> {
    if text[offset..]
        .chars()
        .next()
        .is_some_and(|ch| word_char(text, offset, ch))
        || text[..offset]
            .char_indices()
            .next_back()
            .is_some_and(|(index, ch)| word_char(text, index, ch))
    {
        scan_left(text, offset, true)..scan_right(text, offset, true)
    } else {
        scan_left(text, offset, false)..scan_right(text, offset, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_combining_accent_stays_with_its_letter() {
        let text = "Cafe\u{301} noir";
        assert_eq!(next_word_end(text, 0), "Cafe\u{301}".len());
        assert_eq!(previous_word_start(text, "Cafe\u{301}".len()), 0);
    }

    #[test]
    fn moving_right_skips_separators_then_the_word() {
        let text = "hello, big world";
        assert_eq!(next_word_end(text, 0), 5);
        assert_eq!(next_word_end(text, 5), 10);
        assert_eq!(next_word_end(text, 10), 16);
        assert_eq!(next_word_end(text, 16), 16);
        assert_eq!(next_word_end(text, 2), 5);
    }

    #[test]
    fn moving_left_skips_separators_then_the_word() {
        let text = "hello, big world";
        assert_eq!(previous_word_start(text, 16), 11);
        assert_eq!(previous_word_start(text, 11), 7);
        assert_eq!(previous_word_start(text, 7), 0);
        assert_eq!(previous_word_start(text, 0), 0);
        assert_eq!(previous_word_start(text, 3), 0);
    }

    #[test]
    fn an_apostrophe_between_word_chars_stays_in_the_word() {
        let text = "don't stop 'quoted' it’s";
        assert_eq!(next_word_end(text, 0), 5);
        assert_eq!(previous_word_start(text, 5), 0);
        assert_eq!(word_at(text, 2), 0..5);
        // The quotes around "quoted" are separators.
        assert_eq!(next_word_end(text, 11), 18);
        assert_eq!(word_at(text, 16), 12..18);
        assert_eq!(word_at(text, text.len()), 20..text.len());
    }

    #[test]
    fn underscores_digits_and_accents_are_word_chars() {
        let text = "snake_case 42 été";
        assert_eq!(next_word_end(text, 0), 10);
        assert_eq!(word_at(text, 11), 11..13);
        assert_eq!(word_at(text, 16), 14..text.len());
        assert_eq!(previous_word_start(text, text.len()), 14);
    }

    #[test]
    fn a_double_click_at_the_end_of_a_word_selects_that_word() {
        let text = "one two";
        assert_eq!(word_at(text, 3), 0..3);
        assert_eq!(word_at(text, 4), 4..7);
        assert_eq!(word_at(text, 1), 0..3);
    }

    #[test]
    fn a_double_click_between_words_selects_the_separators() {
        let text = "one -- two";
        assert_eq!(word_at(text, 5), 3..7);
        assert_eq!(word_at("", 0), 0..0);
    }
}
