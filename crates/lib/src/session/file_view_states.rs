//! Состояния показа файлов - курсоры, прокрутка, свёрнутые строки - и их запись в сеанс строками
//! `place <состояние> <путь>`. Здесь же читаются из сеанса кодировки и перенос строк вкладок.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use pepe_core::{
    CaretRange, Command, Editor, TextPosition,
    diff::{LineChange, new_line},
};

/// Состояние показа файла. В `carets` главный курсор стоит последним; `top` - верх области: позиция
/// в тексте и доля ряда; `left` - сдвиг вправо в ширинах символа; `folds` - свёртки: первая строка
/// и последняя скрытая.
#[derive(Clone, Debug, PartialEq)]
pub struct FileViewState {
    pub carets: Vec<CaretRange>,
    pub top: (TextPosition, f64),
    pub left: f64,
    pub folds: Vec<(usize, usize)>,
}

impl FileViewState {
    /// Состояние редактора `editor` без свёрток `asked_folds`: их сделал не пользователь. `None` -
    /// запоминать нечего: файл показан с самого начала или это не текст.
    pub fn of(editor: &Editor, asked_folds: &[(usize, usize)]) -> Option<Self> {
        let state = Self {
            carets: editor.carets().collect(),
            top: editor.top_position(),
            left: editor.left(),
            // Высокие строки (оформленные докблоки) раскладываются заново при открытии.
            folds: (editor.folds().iter())
                .filter(|fold| fold.rows == 1)
                .map(|fold| (fold.head, fold.last))
                .filter(|fold| !asked_folds.contains(fold))
                .collect(),
        };
        let file_start = TextPosition { line: 0, column: 0 };
        let is_default = state.carets
            == [CaretRange {
                anchor: file_start,
                position: file_start,
            }]
            && state.top == (file_start, 0.0)
            && state.left == 0.0
            && state.folds.is_empty();

        (editor.buffer().is_supported() && !is_default).then_some(state)
    }

    /// То же место в тексте, который отличается изменениями `changes`.
    pub fn moved(&self, changes: &[LineChange]) -> Self {
        let position = |position: TextPosition| TextPosition {
            line: new_line(changes, position.line),
            ..position
        };
        let carets = self.carets.iter().map(|range| CaretRange {
            anchor: position(range.anchor),
            position: position(range.position),
        });
        let folds = self
            .folds
            .iter()
            .map(|&(head, last)| (new_line(changes, head), new_line(changes, last)));

        FileViewState {
            carets: carets.collect(),
            top: (position(self.top.0), self.top.1),
            left: self.left,
            folds: folds.filter(|(head, last)| head < last).collect(),
        }
    }

    /// Возвращает состояние редактору `editor`. Если файл с тех пор стал короче, позиция за его
    /// концом переносится на последнюю строку.
    pub fn apply_to(&self, editor: &mut Editor) {
        editor.apply(Command::SetCarets(self.carets.clone()));
        for &(head, last) in &self.folds {
            editor.apply(Command::Fold(head, last));
        }
        let (mut position, row_part) = self.top;
        position.line = position.line.min(editor.buffer().line_count() - 1);
        let top = editor.row_at(position) as f64 + row_part;
        editor.apply(Command::Scroll(top - editor.top()));
        editor.apply(Command::ScrollSideways(self.left - editor.left()));
    }

    /// Состояние из слова `word`, записанного `file_view_state_entry`.
    pub fn parse(word: &str) -> Option<Self> {
        let parse_position = |text: &str| {
            let (line, column) = text.split_once('.')?;

            Some(TextPosition {
                line: line.parse().ok()?,
                column: column.parse().ok()?,
            })
        };
        let fields: Vec<&str> = word.split(';').collect();
        let [carets, top, row_part, left, folds] = fields[..] else {
            return None;
        };
        fn list_items(text: &str) -> impl Iterator<Item = &str> {
            text.split(',').filter(|item| !item.is_empty())
        }
        let carets = list_items(carets)
            .map(|pair| {
                let (anchor, position) = pair.split_once('-')?;

                Some(CaretRange {
                    anchor: parse_position(anchor)?,
                    position: parse_position(position)?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let folds = list_items(folds)
            .map(|pair| {
                let (head, last) = pair.split_once('-')?;

                Some((head.parse().ok()?, last.parse().ok()?))
            })
            .collect::<Option<Vec<_>>>()?;
        let row_part: f64 = row_part.parse().ok()?;
        let left: f64 = left.parse().ok()?;
        let is_finite = row_part.is_finite() && left.is_finite();

        (is_finite && !carets.is_empty()).then_some(Self {
            carets,
            top: (parse_position(top)?, row_part),
            left,
            folds,
        })
    }
}

/// Состояния файлов из текста сеанса `text`: строки `place <состояние> <путь>`.
pub fn file_view_states(text: &[u8]) -> Vec<(PathBuf, FileViewState)> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"place ")?;
            let space = line.iter().position(|&byte| byte == b' ')?;
            let state = FileViewState::parse(std::str::from_utf8(&line[..space]).ok()?)?;

            Some((
                PathBuf::from(crate::platform::os_str(&line[space + 1..])?),
                state,
            ))
        })
        .collect()
}

/// Строка сеанса `<kind> <путь>`. Путь пишется байтами. Путь с переводом строки разбил бы файл,
/// поэтому для него строка пустая.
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

/// Строка состояния `state` файла `path`: `place <состояние> <путь>`.
pub fn file_view_state_entry(path: &Path, state: &FileViewState) -> Vec<u8> {
    entry(&format!("place {}", encode(state)), path)
}

/// Записывает состояние одним словом: `курсоры;верх;доля;сдвиг;свёртки`. Место пишется как
/// `строка.колонка`, пара - через `-`, список - через `,`.
fn encode(state: &FileViewState) -> String {
    let format_position = |position: TextPosition| format!("{}.{}", position.line, position.column);
    let carets: Vec<String> = (state.carets.iter())
        .map(|range| {
            format!(
                "{}-{}",
                format_position(range.anchor),
                format_position(range.position)
            )
        })
        .collect();
    let folds: Vec<String> = (state.folds.iter())
        .map(|(head, last)| format!("{head}-{last}"))
        .collect();
    let (top, row_part) = state.top;

    format!(
        "{};{};{row_part};{};{}",
        carets.join(","),
        format_position(top),
        state.left,
        folds.join(",")
    )
}

/// Кодировки вкладок из текста сеанса `text`: строки `encoding <имя с _ вместо пробела> <путь>`.
pub fn encodings(text: &[u8]) -> HashMap<PathBuf, pepe_core::FileEncoding> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"encoding ")?;
            let space = line.iter().position(|&byte| byte == b' ')?;
            let name = std::str::from_utf8(&line[..space]).ok()?;
            // Подчёркивание бывает и в самом имени: `Shift_JIS`.
            let name = name
                .strip_suffix("_BOM")
                .map_or_else(|| name.to_owned(), |charset| format!("{charset} BOM"));
            let path = PathBuf::from(crate::platform::os_str(&line[space + 1..])?);

            Some((path, pepe_core::FileEncoding::named(&name)?))
        })
        .collect()
}

/// Перенос строк вкладок из текста сеанса `text`: строки `wrap on <путь>` и `wrap off <путь>`.
pub fn wraps(text: &[u8]) -> Vec<(PathBuf, bool)> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"wrap ")?;
            let (is_wrapped, path) = match line.strip_prefix(b"on ") {
                Some(path) => (true, path),
                None => (false, line.strip_prefix(b"off ")?),
            };

            Some((PathBuf::from(crate::platform::os_str(path)?), is_wrapped))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_of_a_tab_is_read_back_by_any_name() {
        for encoding in pepe_core::FileEncoding::writable() {
            let line = format!("encoding {} /p/a б\n", encoding.name().replace(' ', "_"));
            let read = encodings(line.as_bytes());
            assert_eq!(read.get(Path::new("/p/a б")), Some(&encoding), "{line}");
        }
    }
}
