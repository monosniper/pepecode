//! Помогает двигаться по словам курсору и строкам ввода: определяет род символа и длину шага.

use std::iter::Peekable;

use unicode_width::UnicodeWidthChar;

use crate::cells::is_invisible;

/// Род символа для движения и выделения по словам.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CharKind {
    Space,
    /// Буквы, цифры и `_`.
    Word,
    Other,
}

pub fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || is_mark(ch)
}

/// Символ, который дополняет букву и сам места не занимает: ударение, огласовка, вирама, соединитель
/// слогов. Слово он не рвёт.
fn is_mark(ch: char) -> bool {
    let is_joiner = matches!(ch, '\u{200c}' | '\u{200d}');

    is_joiner || ch >= '\u{300}' && ch.width() == Some(0) && !is_invisible(ch)
}

impl CharKind {
    pub(crate) fn of(ch: char) -> Self {
        if ch.is_whitespace() {
            Self::Space
        } else if is_word(ch) {
            Self::Word
        } else {
            Self::Other
        }
    }
}

/// Число символов рода `kind` в начале `chars`.
pub(crate) fn count(chars: &mut Peekable<impl Iterator<Item = char>>, kind: CharKind) -> usize {
    let mut count = 0;
    while chars.next_if(|&ch| CharKind::of(ch) == kind).is_some() {
        count += 1;
    }

    count
}

/// Шаг по слову, как у `Motion::WordLeft`/`WordRight`: число символов в начале `chars`,
/// занятых пробелами и следующим за ними словом - подряд идущими символами одного рода.
pub fn word_step_len(chars: impl Iterator<Item = char>) -> usize {
    let mut chars = chars.peekable();
    let spaces = count(&mut chars, CharKind::Space);
    let kind = chars.peek().map(|&ch| CharKind::of(ch));

    spaces + kind.map_or(0, |kind| count(&mut chars, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_step_takes_spaces_then_one_kind() {
        assert_eq!(word_step_len("foo(bar".chars()), 3);
        assert_eq!(word_step_len("  (( x".chars()), 4);
        assert_eq!(word_step_len("".chars()), 0);
        // Ударение отдельным знаком, вирама и огласовки остаются в слове.
        assert_eq!(word_step_len("cafe\u{301}s x".chars()), 6);
        assert_eq!(word_step_len("नमस्ते दुनिया".chars()), 6);
        assert_eq!(word_step_len("שָׁלוֹם עולם".chars()), 7);
        // Пробел нулевой ширины и управляющие направлением - не буквы.
        assert_eq!(word_step_len("a\u{200b}b".chars()), 1);
        assert_eq!(word_step_len("a\u{202e}b".chars()), 1);
    }
}
