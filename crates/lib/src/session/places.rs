//! Места в файлах: курсоры, прокрутка и свёрнутое, их запись строками `place <место> <путь>`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use pepe_core::{Command, Cursor, Editor};

/// Место в файле: курсоры (второй край выделения и курсор, главный - последним), верх области
/// местом текста и долей ряда, сдвиг вправо в ширинах символа, свёрнутые строки (первая и
/// последняя скрытая).
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub carets: Vec<(Cursor, Cursor)>,
    pub top: (Cursor, f64),
    pub left: f64,
    pub folds: Vec<(usize, usize)>,
}

impl Placement {
    /// Место редактора `editor`; `None` - помнить нечего: начало файла или не текст.
    pub fn of(editor: &Editor) -> Option<Self> {
        let placement = Self {
            carets: editor
                .carets()
                .map(|(cursor, anchor)| (anchor, cursor))
                .collect(),
            top: editor.top_place(),
            left: editor.left(),
            // Высокие строки (оформленные докблоки) раскладываются заново при открытии.
            folds: (editor.folds().iter())
                .filter(|fold| fold.rows == 1)
                .map(|fold| (fold.head, fold.last))
                .collect(),
        };
        let start = Cursor { line: 0, column: 0 };
        let blank = placement.carets == [(start, start)]
            && placement.top == (start, 0.0)
            && placement.left == 0.0
            && placement.folds.is_empty();

        (editor.buffer().is_supported() && !blank).then_some(placement)
    }

    /// Ставит место в редактор `editor`; место за концом укороченного файла прижимается к нему.
    pub fn apply_to(&self, editor: &mut Editor) {
        editor.apply(Command::SetCarets(self.carets.clone()));
        for &(head, last) in &self.folds {
            editor.apply(Command::Fold(head, last));
        }
        let (mut place, part) = self.top;
        place.line = place.line.min(editor.buffer().line_count() - 1);
        let top = editor.row_at(place) as f64 + part;
        editor.apply(Command::Scroll(top - editor.top()));
        editor.apply(Command::ScrollSideways(self.left - editor.left()));
    }

    /// Место из слова `word`, записанного `msg::place_entry`.
    pub fn parse(word: &str) -> Option<Self> {
        let at = |text: &str| {
            let (line, column) = text.split_once('.')?;

            Some(Cursor {
                line: line.parse().ok()?,
                column: column.parse().ok()?,
            })
        };
        let fields: Vec<&str> = word.split(';').collect();
        let [carets, top, part, left, folds] = fields[..] else {
            return None;
        };
        fn items(text: &str) -> impl Iterator<Item = &str> {
            text.split(',').filter(|item| !item.is_empty())
        }
        let carets = items(carets)
            .map(|pair| {
                let (anchor, cursor) = pair.split_once('-')?;

                Some((at(anchor)?, at(cursor)?))
            })
            .collect::<Option<Vec<_>>>()?;
        let folds = items(folds)
            .map(|pair| {
                let (head, last) = pair.split_once('-')?;

                Some((head.parse().ok()?, last.parse().ok()?))
            })
            .collect::<Option<Vec<_>>>()?;
        let part: f64 = part.parse().ok()?;
        let left: f64 = left.parse().ok()?;
        let finite = part.is_finite() && left.is_finite();

        (finite && !carets.is_empty()).then_some(Self {
            carets,
            top: (at(top)?, part),
            left,
            folds,
        })
    }
}

/// Места файлов из текста сеанса `text`: строки `place <место> <путь>`.
pub fn places(text: &[u8]) -> Vec<(PathBuf, Placement)> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"place ")?;
            let at = line.iter().position(|&byte| byte == b' ')?;
            let placement = Placement::parse(std::str::from_utf8(&line[..at]).ok()?)?;

            Some((
                PathBuf::from(crate::platform::os_str(&line[at + 1..])),
                placement,
            ))
        })
        .collect()
}

/// Строка сеанса `<kind> <путь>`; путь пишется байтами, путь с переводом строки разбил бы файл
/// и не пишется.
pub fn entry(kind: &str, path: &Path) -> Vec<u8> {
    let bytes = crate::platform::bytes(path.as_os_str());
    let mut line = Vec::new();
    if !bytes.contains(&b'\n') {
        line.extend(kind.as_bytes());
        line.push(b' ');
        line.extend(bytes);
        line.push(b'\n');
    }

    line
}

/// Строка места `placement` файла `path`: `place <место> <путь>`.
pub fn place_entry(path: &Path, placement: &Placement) -> Vec<u8> {
    entry(&format!("place {}", encode(placement)), path)
}

/// Место одним словом: `курсоры;верх;доля;сдвиг;свёртки`, курсор - `строка.колонка`, пара -
/// через `-`, списки - через `,`.
fn encode(placement: &Placement) -> String {
    let at = |cursor: Cursor| format!("{}.{}", cursor.line, cursor.column);
    let carets: Vec<String> = (placement.carets.iter())
        .map(|&(anchor, cursor)| format!("{}-{}", at(anchor), at(cursor)))
        .collect();
    let folds: Vec<String> = (placement.folds.iter())
        .map(|(head, last)| format!("{head}-{last}"))
        .collect();
    let (top, part) = placement.top;

    format!(
        "{};{};{part};{};{}",
        carets.join(","),
        at(top),
        placement.left,
        folds.join(",")
    )
}
/// Кодировки вкладок из текста сеанса `text`: строки `encoding <имя с _ вместо пробела> <путь>`.
pub fn encodings(text: &[u8]) -> HashMap<PathBuf, pepe_core::Encoding> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"encoding ")?;
            let at = line.iter().position(|&byte| byte == b' ')?;
            let name = std::str::from_utf8(&line[..at]).ok()?.replace('_', " ");
            let path = PathBuf::from(crate::platform::os_str(&line[at + 1..]));

            Some((path, pepe_core::Encoding::named(&name)?))
        })
        .collect()
}

/// Перенос строк вкладок из текста сеанса `text`: строки `wrap on <путь>` и `wrap off <путь>`.
pub fn wraps(text: &[u8]) -> Vec<(PathBuf, bool)> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"wrap ")?;
            let (on, path) = match line.strip_prefix(b"on ") {
                Some(path) => (true, path),
                None => (false, line.strip_prefix(b"off ")?),
            };

            Some((PathBuf::from(crate::platform::os_str(path)), on))
        })
        .collect()
}
