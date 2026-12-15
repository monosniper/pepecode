//! Строки списка мест: имя файла и путь, строки кода мест, прочитанные в фоне, виды мест
//! использования по тексту строки.

use std::path::{Path, PathBuf};

use pepe_core::Cursor;

use crate::chrome::popup::msg::Item;
use crate::lang::nav::msg::PlaceLine;
use crate::lang::syntax::pieces;

/// Виды места использования битами по порядку `USAGES`: `before` - текст строки перед именем,
/// `after` - после него. Обращение через объект или класс: PHP `$this->`, `self::`,
/// `static::`, `parent::`; Rust `self.`, `Self::`; JavaScript, TypeScript, Java `this.`.
/// Строка `use` - импорт; запись - присваивание, `+=` и подобные, `++`, `--`; остальное - чтение.
pub(super) fn usage_kinds(before: &str, after: &str) -> u8 {
    const THROUGH: [(&str, u8); 9] = [
        ("$this->", 0),
        ("$this?->", 0),
        ("self.", 0),
        ("this.", 0),
        ("self::", 1),
        ("Self::", 1),
        ("static::", 2),
        ("parent::", 3),
        ("super.", 3),
    ];
    let trimmed = before.trim_end();
    // `$self.` и `myself.` - не обращение к себе: перед словом не должно быть буквы.
    let through = THROUGH.iter().find(|(own, _)| {
        trimmed.strip_suffix(own).is_some_and(|rest| {
            own.starts_with('$')
                || !rest.ends_with(|sign: char| sign.is_alphanumeric() || "_$".contains(sign))
        })
    });
    let mut kinds = through.map_or(0, |(_, bit)| 1 << bit);
    // Текст перед получателем: `++` перед `$this->x` - тоже запись.
    let base = through
        .and_then(|(own, _)| trimmed.strip_suffix(own))
        .unwrap_or(trimmed)
        .trim_end();
    let line = before.trim_start();
    if line.starts_with("use ") || line.starts_with("import ") {
        return kinds | 1 << 4;
    }
    let rest = after.trim_start();
    let assigned = rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>");
    let compound = [
        "+=", "-=", "*=", "/=", ".=", "%=", "??=", "**=", "|=", "&=", "^=", "<<=", ">>=",
    ];
    let write = assigned
        || compound.iter().any(|sign| rest.starts_with(sign))
        || rest.starts_with("++")
        || rest.starts_with("--")
        || base.ends_with("++")
        || base.ends_with("--")
        // `$this->prop[] = ` и `$a['k'] = `: присваивание в элемент.
        || rest.starts_with('[') && rest.split_once(']').is_some_and(|(_, tail)| {
            let tail = tail.trim_start();
            tail.starts_with('=') && !tail.starts_with("==") && !tail.starts_with("=>")
        });
    kinds |= if write { 1 << 6 } else { 1 << 5 };

    kinds
}

/// Строка кода места в строке `row` списка: строка файла `line`, имя длиной `name` символов
/// в позиции `units` (UTF-16, как считает сервер).
pub(super) fn place_line(row: usize, line: &str, units: usize, name: usize) -> PlaceLine {
    let column = pepe_lib::lsp::column(line, units);
    let indent = line.chars().take_while(|sign| sign.is_whitespace()).count();
    let text: String = line.chars().skip(indent).take(MAX_CODE).collect::<String>();
    let text = text.trim_end().to_owned();
    let start = column.saturating_sub(indent);
    let before: String = line.chars().take(column).collect();
    let after: String = line.chars().skip(column + name).collect();

    let from = pepe_ui::util::byte(line, indent);
    let spot = pieces::Spot {
        from,
        to: from + text.len(),
        at: 0,
    };

    PlaceLine {
        row,
        spot,
        found: (start, start + name),
        kinds: usage_kinds(&before, &after),
        text,
    }
}

/// Строки списка мест: имя файла и путь файла от корня `root` с номером строки.
pub(super) fn place_rows(places: &[(PathBuf, Cursor)], root: &Path) -> Vec<Item> {
    (places.iter())
        .map(|(file, place)| {
            let name = crate::infra::util::name(file);
            let path = crate::infra::util::relative(file, root)
                .display()
                .to_string();
            let sub = format!("{path}:{}", place.line + 1);
            Item {
                text: name,
                sub,
                place: Some((file.clone(), place.line)),
                ..Item::default()
            }
        })
        .collect()
}

/// Строки кода мест `places` для имени длиной `name` символов: известные `known` (из текста
/// вкладок) как есть, прочие - из файлов. Для фонового потока.
pub(super) fn read_lines(
    places: &[(PathBuf, Cursor)],
    known: Vec<Option<String>>,
    name: usize,
) -> Vec<PlaceLine> {
    let mut files: std::collections::HashMap<PathBuf, Option<String>> = Default::default();

    (places.iter().zip(known).enumerate())
        .filter_map(|(row, ((file, place), known))| {
            let line = match known {
                Some(line) => line,
                None => {
                    let text = files
                        .entry(file.clone())
                        .or_insert_with(|| crate::infra::util::read_text(file).ok());
                    text.as_deref()?.lines().nth(place.line)?.to_owned()
                }
            };

            Some(place_line(row, &line, place.column, name))
        })
        .collect()
}

/// Сколько символов строки кода места остаётся в списке.
const MAX_CODE: usize = 300;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usages_are_sorted_by_the_text_of_their_line() {
        let kinds = |before: &str, after: &str| usage_kinds(before, after);
        let (this, own, stat, parent, import, read, write) =
            (1, 1 << 1, 1 << 2, 1 << 3, 1 << 4, 1 << 5, 1 << 6);
        assert_eq!(kinds("        $this->", "->revokeAll();"), this | read);
        assert_eq!(kinds("$this?->", " ?? null"), this | read);
        assert_eq!(kinds("return self::", ";"), own | read);
        assert_eq!(kinds("static::", "();"), stat | read);
        assert_eq!(kinds("parent::", "($a);"), parent | read);
        assert_eq!(kinds("let x = Self::", "::new()"), own | read);
        assert_eq!(kinds("this.", " = 1;"), this | write);
        assert_eq!(kinds("use App\\Models\\", ";"), import);
        assert_eq!(kinds("$this->", " = $value;"), this | write);
        assert_eq!(kinds("$this->", " += 2;"), this | write);
        assert_eq!(kinds("$this->", "++;"), this | write);
        assert_eq!(kinds("++$this->", ";"), this | write);
        assert_eq!(kinds("$a->", "[] = 1;"), write);
        assert_eq!(kinds("if ($a->", " === 1)"), read);
        assert_eq!(kinds("['k' => $", ", 'x' => 1]"), read);
        assert_eq!(kinds("$this->tokens->", "();"), read);
        assert_eq!(kinds("myself.", ""), read);
        assert_eq!(kinds("$self.", ""), read);
        let place = place_line(3, "    $this->revokeAll();", 11, 9);
        assert_eq!(
            (place.row, place.text.as_str(), place.found, place.kinds),
            (3, "$this->revokeAll();", (7, 16), this | read)
        );
    }
}
