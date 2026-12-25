//! Безымянные тексты: вкладки без файла на диске. Такой текст узнают по пути - номеру в каталоге,
//! которого нет: по нему ничего не читают и не пишут.

use std::path::{Path, PathBuf};

use crate::text::Phrase;

/// Каталог безымянных текстов.
const UNTITLED_DIR: &str = "/.pepe-untitled";
/// Расширение, с которым безымянный текст предлагается сохранить.
const DEFAULT_EXTENSION: &str = "txt";
/// Сколько символов первой строки попадает в предложенное имя.
const MAX_NAME_LEN: usize = 60;

/// Путь безымянного текста с номером `number`.
pub fn untitled_path(number: usize) -> PathBuf {
    Path::new(UNTITLED_DIR).join(number.to_string())
}

/// Номер безымянного текста; `None` - это путь файла.
pub fn untitled_number(path: &Path) -> Option<usize> {
    let name = path.strip_prefix(UNTITLED_DIR).ok()?;

    name.to_str()?.parse().ok()
}

pub fn is_untitled(path: &Path) -> bool {
    untitled_number(path).is_some()
}

/// Название безымянного текста: "Без имени 1".
pub fn untitled_title(path: &Path) -> Option<String> {
    untitled_number(path).map(|number| Phrase::Untitled(number).to_string())
}

/// Путь с наименьшим номером, который не занят.
pub fn free_untitled_path(is_taken: impl Fn(&PathBuf) -> bool) -> PathBuf {
    let mut paths = (1..).map(untitled_path);

    paths
        .find(|path| !is_taken(path))
        .unwrap_or_else(|| untitled_path(1))
}

/// Имя файла, под которым предлагается сохранить безымянный текст `path`: его первая строка без
/// разметки в начале, а если в ней ничего нет - название вкладки.
pub fn suggested_name(path: &Path, first_line: &str) -> String {
    let visible_char = |character: char| match character {
        '/' | '\\' => '-',
        character if character.is_control() => ' ',
        character => character,
    };
    let line: String = first_line.chars().map(visible_char).collect();
    let name = line.trim_start_matches(|character: char| !character.is_alphanumeric());
    let name: String = name.chars().take(MAX_NAME_LEN).collect();
    let name = name.trim_end_matches(|character: char| {
        character.is_whitespace() || character.is_ascii_punctuation()
    });
    let name = match name {
        "" => untitled_title(path).unwrap_or_default(),
        name => name.to_owned(),
    };

    format!("{name}.{DEFAULT_EXTENSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_is_read_back_from_the_path() {
        let path = untitled_path(12);
        assert_eq!(untitled_number(&path), Some(12));
        assert_eq!(untitled_title(&path).as_deref(), Some("Без имени 12"));
        for file in ["/.pepe-untitled", "/.pepe-untitled/a", "/p/1", "1", "/"] {
            assert!(!is_untitled(Path::new(file)), "{file}");
        }
    }

    #[test]
    fn closed_number_is_given_again() {
        let taken_paths = [1, 2, 4].map(untitled_path);
        assert_eq!(
            free_untitled_path(|path| taken_paths.contains(path)),
            untitled_path(3)
        );
    }

    #[test]
    fn name_comes_from_the_first_line() {
        let suggest = |line: &str| suggested_name(&untitled_path(1), line);
        assert_eq!(suggest("# Отзыв сессий"), "Отзыв сессий.txt");
        assert_eq!(
            suggest("- app/Services:\tсписок."),
            "app-Services: список.txt"
        );
        assert_eq!(suggest("  // "), "Без имени 1.txt");
        assert_eq!(suggest(""), "Без имени 1.txt");
        let long_name = suggest(&"я".repeat(200));
        assert_eq!(long_name.chars().count(), MAX_NAME_LEN + ".txt".len());
    }
}
