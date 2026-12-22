//! Готовит строки кода для списка мест: читает их в фоне и определяет по тексту строки вид
//! использования - чтение, запись, импорт.

use std::path::{Path, PathBuf};

use pepe_core::TextPosition;

use crate::lang::syntax::snippets;

/// Строка кода места, прочитанная в фоне: `row` - номер строки списка, `text` - текст без отступа,
/// `range` - его место в строке файла, `found` - границы найденного имени в `text`, `kinds` - виды
/// использования битами по порядку `USAGE_KINDS`.
#[derive(Debug)]
pub struct LocationLine {
    pub row: usize,
    pub text: String,
    pub range: snippets::SnippetRange,
    pub found: (usize, usize),
    pub kinds: u8,
}

/// Виды места использования битами по порядку `USAGE_KINDS`: `text_before` - текст строки перед
/// именем, `text_after` - после него. Обращение через объект или класс: PHP `$this->`, `self::`,
/// `static::`, `parent::`; Rust `self.`, `Self::`; JavaScript, TypeScript, Java `this.`. Строка
/// `use` - импорт; запись - присваивание, `+=` и подобные, `++`, `--`; остальное - чтение.
pub fn usage_kinds(text_before: &str, text_after: &str) -> u8 {
    const RECEIVERS: [(&str, u8); 9] = [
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
    let trimmed_before = text_before.trim_end();
    // `$self.` и `myself.` - не обращение к себе: перед словом не должно быть буквы.
    let receiver = RECEIVERS.iter().find(|(receiver_text, _)| {
        trimmed_before
            .strip_suffix(receiver_text)
            .is_some_and(|before_receiver| {
                receiver_text.starts_with('$')
                    || !before_receiver.ends_with(|char_before: char| {
                        char_before.is_alphanumeric() || "_$".contains(char_before)
                    })
            })
    });
    let mut kinds = receiver.map_or(0, |(_, bit)| 1 << bit);
    // Текст перед получателем: `++` перед `$this->x` - тоже запись.
    let before_receiver = receiver
        .and_then(|(receiver_text, _)| trimmed_before.strip_suffix(receiver_text))
        .unwrap_or(trimmed_before)
        .trim_end();
    let line_start = text_before.trim_start();
    if line_start.starts_with("use ") || line_start.starts_with("import ") {
        return kinds | 1 << 4;
    }
    let trimmed_after = text_after.trim_start();
    let is_assignment = trimmed_after.starts_with('=')
        && !trimmed_after.starts_with("==")
        && !trimmed_after.starts_with("=>");
    let compound_assignments = [
        "+=", "-=", "*=", "/=", ".=", "%=", "??=", "**=", "|=", "&=", "^=", "<<=", ">>=",
    ];
    let is_write = is_assignment
        || compound_assignments.iter().any(|operator| trimmed_after.starts_with(operator))
        || trimmed_after.starts_with("++")
        || trimmed_after.starts_with("--")
        || before_receiver.ends_with("++")
        || before_receiver.ends_with("--")
        // `$this->prop[] = ` и `$a['k'] = `: присваивание в элемент.
        || trimmed_after.starts_with('[') && trimmed_after.split_once(']').is_some_and(|(_, tail)| {
            let tail = tail.trim_start();
            tail.starts_with('=') && !tail.starts_with("==") && !tail.starts_with("=>")
        });
    kinds |= if is_write { 1 << 6 } else { 1 << 5 };

    kinds
}

/// Строка `row` списка мест для строки файла `line`, в которой с позиции `utf16_column` (UTF-16,
/// как считает сервер) стоит имя длиной `name_length` символов.
pub fn location_line(
    row: usize,
    line: &str,
    utf16_column: usize,
    name_length: usize,
) -> LocationLine {
    let column = crate::lsp::column(line, utf16_column);
    let indent = line.chars().take_while(|sign| sign.is_whitespace()).count();
    let text: String = line.chars().skip(indent).take(MAX_CODE).collect::<String>();
    let text = text.trim_end().to_owned();
    let name_start = column.saturating_sub(indent);
    let text_before: String = line.chars().take(column).collect();
    let text_after: String = line.chars().skip(column + name_length).collect();

    let indent_bytes = pepe_ui::util::byte(line, indent);
    let range = snippets::SnippetRange {
        start: indent_bytes,
        end: indent_bytes + text.len(),
        snippet_start: 0,
    };

    LocationLine {
        row,
        range,
        found: (name_start, name_start + name_length),
        kinds: usage_kinds(&text_before, &text_after),
        text,
    }
}

/// Строки кода мест `locations` для имени длиной `name_length` символов. Строки открытых вкладок
/// уже лежат в `open_tab_lines`, остальные берутся из файлов через `read`. Для фонового потока.
pub fn read_lines(
    locations: &[(PathBuf, TextPosition)],
    open_tab_lines: Vec<Option<String>>,
    name_length: usize,
    read: impl Fn(&Path) -> Option<String>,
) -> Vec<LocationLine> {
    let mut files: std::collections::HashMap<PathBuf, Option<String>> = Default::default();

    (locations.iter().zip(open_tab_lines).enumerate())
        .filter_map(|(row, ((file, position), open_tab_line))| {
            let line = match open_tab_line {
                Some(line) => line,
                None => {
                    let text = files.entry(file.clone()).or_insert_with(|| read(file));
                    text.as_deref()?.lines().nth(position.line)?.to_owned()
                }
            };

            Some(location_line(row, &line, position.column, name_length))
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
        let kinds = |text_before: &str, text_after: &str| usage_kinds(text_before, text_after);
        let (through_this, through_self, through_static, through_parent, import, read, write) =
            (1, 1 << 1, 1 << 2, 1 << 3, 1 << 4, 1 << 5, 1 << 6);
        assert_eq!(
            kinds("        $this->", "->revokeAll();"),
            through_this | read
        );
        assert_eq!(kinds("$this?->", " ?? null"), through_this | read);
        assert_eq!(kinds("return self::", ";"), through_self | read);
        assert_eq!(kinds("static::", "();"), through_static | read);
        assert_eq!(kinds("parent::", "($a);"), through_parent | read);
        assert_eq!(kinds("let x = Self::", "::new()"), through_self | read);
        assert_eq!(kinds("this.", " = 1;"), through_this | write);
        assert_eq!(kinds("use App\\Models\\", ";"), import);
        assert_eq!(kinds("$this->", " = $value;"), through_this | write);
        assert_eq!(kinds("$this->", " += 2;"), through_this | write);
        assert_eq!(kinds("$this->", "++;"), through_this | write);
        assert_eq!(kinds("++$this->", ";"), through_this | write);
        assert_eq!(kinds("$a->", "[] = 1;"), write);
        assert_eq!(kinds("if ($a->", " === 1)"), read);
        assert_eq!(kinds("['k' => $", ", 'x' => 1]"), read);
        assert_eq!(kinds("$this->tokens->", "();"), read);
        assert_eq!(kinds("myself.", ""), read);
        assert_eq!(kinds("$self.", ""), read);
        let location = location_line(3, "    $this->revokeAll();", 11, 9);
        assert_eq!(
            (
                location.row,
                location.text.as_str(),
                location.found,
                location.kinds
            ),
            (3, "$this->revokeAll();", (7, 16), through_this | read)
        );
    }
}
