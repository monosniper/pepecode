//! Как показывается имя файла: байты не из UTF-8 и знаки, которых не видно или которые переставляют
//! соседние, записаны видимыми. Обратно такая запись не разбирается: путь из неё не строится.

use std::{
    borrow::Cow,
    ffi::OsStr,
    fmt::{self, Write},
    ops::Range,
};

/// Имя или путь для показа.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShownName<'a> {
    /// Имя, в котором особые знаки уже записаны видимыми. Имя без них - то же самое, без копии.
    pub text: Cow<'a, str>,
    /// Где в `text` стоят такие записи. По ним их отличают цветом от имени, в котором правда стоят
    /// обратная косая и буква.
    pub escapes: Vec<Range<usize>>,
}

impl<'a> ShownName<'a> {
    /// Надпись, которая не имя файла: в ней всё показано как есть.
    pub fn plain(text: impl Into<Cow<'a, str>>) -> Self {
        ShownName {
            text: text.into(),
            escapes: Vec::new(),
        }
    }

    pub fn into_text(self) -> String {
        self.text.into_owned()
    }

    /// То же имя без копии текста.
    pub fn borrowed(&self) -> ShownName<'_> {
        ShownName {
            text: Cow::Borrowed(&self.text),
            escapes: self.escapes.clone(),
        }
    }

    /// То же имя, которое не держит байтов, из которых сделано.
    pub fn into_owned(self) -> ShownName<'static> {
        ShownName {
            text: Cow::Owned(self.text.into_owned()),
            escapes: self.escapes,
        }
    }

    /// Куски текста по порядку: сам кусок и записан ли в нём особый знак.
    pub fn parts(&self) -> impl Iterator<Item = (&str, bool)> {
        let mut start = 0;
        let mut parts = Vec::with_capacity(self.escapes.len() * 2 + 1);
        for escape in &self.escapes {
            parts.push((&self.text[start..escape.start], false));
            parts.push((&self.text[escape.clone()], true));
            start = escape.end;
        }
        parts.push((&self.text[start..], false));

        parts.into_iter().filter(|(part, _)| !part.is_empty())
    }
}

impl fmt::Display for ShownName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(&self.text)
    }
}

/// Показывают ли знак `char` записью: управляющие, невидимые и те, что меняют направление письма.
fn is_escaped(char: char) -> bool {
    char.is_control()
        || matches!(char,
            '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}')
}

/// Имя файла из байтов `bytes`, как его показывать.
pub fn shown_name(bytes: &[u8]) -> ShownName<'_> {
    if let Ok(name) = std::str::from_utf8(bytes)
        && !name.contains(is_escaped)
    {
        return ShownName::plain(name);
    }
    let (mut text, mut escapes) = (String::with_capacity(bytes.len() + 8), Vec::new());
    let mut escape = |text: &mut String, arguments: fmt::Arguments| {
        let start = text.len();
        // В строку записать можно всегда.
        _ = text.write_fmt(arguments);
        escapes.push(start..text.len());
    };
    for chunk in bytes.utf8_chunks() {
        for char in chunk.valid().chars() {
            match char {
                '\n' => escape(&mut text, format_args!("\\n")),
                '\r' => escape(&mut text, format_args!("\\r")),
                '\t' => escape(&mut text, format_args!("\\t")),
                _ if char.is_ascii_control() => {
                    escape(&mut text, format_args!("\\x{:02X}", u32::from(char)));
                }
                _ if is_escaped(char) => {
                    escape(&mut text, format_args!("\\u{{{:04X}}}", u32::from(char)));
                }
                _ => text.push(char),
            }
        }
        for byte in chunk.invalid() {
            escape(&mut text, format_args!("\\x{byte:02X}"));
        }
    }

    ShownName {
        text: Cow::Owned(text),
        escapes,
    }
}

/// Директория пути `path` вместе с чертой после неё и имя файла.
pub fn split_file_name(path: &[u8]) -> (&[u8], &[u8]) {
    let name_start = path.iter().rposition(|&byte| byte == b'/');

    path.split_at(name_start.map_or(0, |index| index + 1))
}

/// Путь или имя `path` с диска, как его показывать.
pub fn visible_path(path: &(impl AsRef<OsStr> + ?Sized)) -> ShownName<'_> {
    shown_name(path.as_ref().as_encoded_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usual_names_are_shown_as_they_are_without_a_copy() {
        for name in [
            "a.txt",
            "с пробелом ",
            "back\\slash",
            "\"кавычки\"",
            "e\u{301}",
            "é",
            "*.rs",
            "\\n",
            "",
        ] {
            let shown = shown_name(name.as_bytes());
            assert!(matches!(shown.text, Cow::Borrowed(text) if text == name));
            assert!(shown.escapes.is_empty());
        }
    }

    #[test]
    fn special_signs_are_written_visibly() {
        // Записи знаков в показанном имени стоят в скобках.
        for (bytes, marked) in [
            (&b"\xff\xfe/a"[..], r"[\xFF][\xFE]/a"),
            (b"a\nb", r"a[\n]b"),
            (b"f\r", r"f[\r]"),
            (b"tab\t", r"tab[\t]"),
            (b"\x00\x1e\x7f", r"[\x00][\x1E][\x7F]"),
            ("\u{85}".as_bytes(), r"[\u{0085}]"),
            ("\u{202e}txt".as_bytes(), r"[\u{202E}]txt"),
            ("a\u{200b}".as_bytes(), r"a[\u{200B}]"),
            ("\u{2067}\u{feff}".as_bytes(), r"[\u{2067}][\u{FEFF}]"),
            // Буквы и начало буквы, у которой нет конца.
            ("яд\u{44f}".as_bytes(), "ядя"),
            (b"\xd1\x8f\xd1", r"я[\xD1]"),
        ] {
            let shown = shown_name(bytes);
            let parts = shown.parts().map(|(part, is_escape)| match is_escape {
                true => format!("[{part}]"),
                false => part.to_owned(),
            });
            assert_eq!(parts.collect::<String>(), marked);
            assert_eq!(shown.text, marked.replace(['[', ']'], ""));
        }
    }

    #[test]
    fn parts_tell_the_name_from_what_is_written_in_it() {
        let shown = shown_name(b"a\n\xffb");
        let parts: Vec<_> = shown.parts().collect();
        assert_eq!(
            parts,
            [("a", false), (r"\n", true), (r"\xFF", true), ("b", false)]
        );
        assert_eq!(shown_name(b"a").parts().count(), 1);
        assert_eq!(shown_name(b"").parts().count(), 0);
        assert_eq!(visible_path("a\tb").to_string(), r"a\tb");
        assert_eq!(split_file_name(b"a/\xff/b"), (&b"a/\xff/"[..], &b"b"[..]));
        assert_eq!(split_file_name(b"b"), (&b""[..], &b"b"[..]));
        assert_eq!(shown_name(b"\n").into_owned().into_text(), r"\n");
    }
}
