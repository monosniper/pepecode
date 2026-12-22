//! Слова: символ слова и шаг по слову для курсора и строк ввода.

use std::iter::Peekable;

/// Род символа для движения и выделения по словам.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CharKind {
    Space,
    /// Буквы, цифры и `_`.
    Word,
    Other,
}

/// Символ слова: буква, цифра или `_`.
pub fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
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
    }
}
