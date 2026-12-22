//! Проверка исходников: код узнаёт клавиши и подписывает их только через раскладку.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Файлы, которым разрешено подписывать клавиши мимо раскладки, и число находок в каждом. Список
/// можно только сокращать.
const ALLOWED: &[(&str, usize)] = &[
    // Окно узнаёт кнопки мыши по их именам, но действия им назначает раскладка.
    ("crates/pepe/src/system/window_loop.rs", 2),
    ("crates/ui/src/text/ru/mod.rs", 4),
    ("crates/ui/src/text/ru/phrase.rs", 1),
];

/// Код самой раскладки не проверяется.
const KEYMAP: [&str; 2] = ["crates/lib/src/keymap/", "crates/ui/src/keys.rs"];

/// Сценарии - модуль под `cfg(test)`. Нажатия в них изображают ввод, поэтому не проверяются.
const SCENARIOS: &str = "crates/pepe/src/scenarios/";

/// Сравнения с клавишами и модификаторами в коде.
const CODE: [&str; 11] = [
    "KeyCode::",
    "NamedKey::",
    "Key::Character",
    "Key::Named",
    "PhysicalKey::Code",
    ".control_key()",
    ".shift_key()",
    ".alt_key()",
    ".super_key()",
    "MouseButton::Back",
    "MouseButton::Forward",
];

/// Имена клавиш, которые в строке считаются сочетанием, если рядом стоит "+" или " - ".
const NAMED: [&str; 10] = [
    "Esc",
    "Enter",
    "Tab",
    "Delete",
    "Insert",
    "Backspace",
    "Home",
    "End",
    "PgUp",
    "PgDn",
];

/// Делит файл до первого `#[cfg(test)]` на код без строк и комментариев и строковые литералы.
fn split(text: &str) -> (String, Vec<String>) {
    let text = match text.find("\n#[cfg(test)]") {
        Some(end) => &text[..end],
        None => text,
    };
    let (mut code, mut strings) = (String::new(), Vec::new());
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let rest = &text[index..];
        if rest.starts_with("//") {
            index += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            index += rest.find("*/").map_or(rest.len(), |end| end + 2);
        } else if let Some(hashes) = raw(rest).filter(|_| {
            index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_')
        }) {
            let content_start = rest.find('"').unwrap() + 1;
            let closing_quote = format!("\"{}", "#".repeat(hashes));
            let end = rest[content_start..]
                .find(&closing_quote)
                .map_or(rest.len(), |end| content_start + end);
            strings.push(rest[content_start..end].to_owned());
            index += (end + closing_quote.len()).min(rest.len()).max(1);
        } else if rest.starts_with('"') {
            let mut end = 1;
            while end < rest.len() && rest.as_bytes()[end] != b'"' {
                end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
            }
            strings.push(rest[1..end.min(rest.len())].to_owned());
            index += end + 1;
        } else if rest.starts_with("'\\") {
            index += rest[3..].find('\'').map_or(rest.len(), |end| end + 4);
        } else if rest.len() > 2 && rest.starts_with('\'') && rest[1..].chars().nth(1) == Some('\'')
        {
            index += 1 + rest[1..].chars().next().map_or(0, char::len_utf8) + 1;
        } else {
            let char = rest.chars().next().unwrap();
            code.push(char);
            index += char.len_utf8();
        }
    }

    (code, strings)
}

/// Число решёток сырой строки `r#"`, если `rest` с неё начинается.
fn raw(rest: &str) -> Option<usize> {
    let body = rest.strip_prefix("br").or_else(|| rest.strip_prefix('r'))?;
    let hashes = body.len() - body.trim_start_matches('#').len();

    body[hashes..].starts_with('"').then_some(hashes)
}

/// Есть ли в строке подпись сочетания.
fn has_keys(text: &str) -> bool {
    if ["Ctrl+", "Alt+", "Shift+", "Super+"]
        .iter()
        .any(|modifier| text.contains(modifier))
    {
        return true;
    }
    let mut start = 0;
    for (index, char) in text.char_indices().chain([(text.len(), ' ')]) {
        if char.is_ascii_alphanumeric() {
            continue;
        }
        let word = &text[start..index];
        let is_function_key = word
            .strip_prefix('F')
            .and_then(|number| number.parse::<u8>().ok())
            .is_some_and(|number| (1..=24).contains(&number) && !word[1..].starts_with('0'));
        let is_near_joiner = text[..start].ends_with('+')
            || text[..start].ends_with(" - ")
            || text[index..].starts_with('+')
            || text[index..].starts_with(" - ");
        if is_function_key || (NAMED.contains(&word) && is_near_joiner) {
            return true;
        }
        start = index + char.len_utf8();
    }

    false
}

/// Считает находки в файле: сравнения с клавишами в коде и строки с подписями сочетаний.
fn findings(text: &str) -> usize {
    let (code, strings) = split(text);
    let comparison_count: usize = CODE
        .iter()
        .map(|pattern| code.matches(pattern).count())
        .sum();

    comparison_count + strings.iter().filter(|text| has_keys(text)).count()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Считает строки README с сочетаниями вне таблицы между метками `<!-- keys -->` и `<!-- /keys
/// -->`.
fn readme(text: &str) -> usize {
    let mut is_in_table = false;
    let mut count = 0;
    for line in text.lines() {
        match line.trim() {
            "<!-- keys -->" => is_in_table = true,
            "<!-- /keys -->" => is_in_table = false,
            line if !is_in_table && has_keys(line) => count += 1,
            _ => {}
        }
    }

    count
}

#[test]
fn no_keys_outside_keymap() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = Vec::new();
    for krate in fs::read_dir(root.join("crates")).unwrap().flatten() {
        files(&krate.path().join("src"), &mut paths);
    }
    let mut findings_by_file: Vec<(String, usize)> = paths
        .iter()
        .filter_map(|path| {
            let name = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let is_skipped =
                name.starts_with(SCENARIOS) || KEYMAP.iter().any(|keymap| name.starts_with(keymap));
            let count = findings(&fs::read_to_string(path).unwrap());
            (!is_skipped && count > 0).then_some((name, count))
        })
        .collect();
    let readme_count = readme(&fs::read_to_string(root.join("README.md")).unwrap());
    findings_by_file.extend((readme_count > 0).then(|| ("README.md".to_owned(), readme_count)));
    findings_by_file.sort();
    let allowed_findings: Vec<(String, usize)> = ALLOWED
        .iter()
        .map(|(name, count)| (name.to_string(), *count))
        .collect();
    assert_eq!(
        findings_by_file, allowed_findings,
        "клавиши мимо раскладки (keymap): новые находки - через раскладку, меньше находок - \
         сократи список ALLOWED"
    );
}

#[test]
fn findings_skip_comments_and_tests_and_see_strings() {
    let text = "// Ctrl+C\nlet a = \"Ctrl+O\"; let b = r#\"F5\"#;\nif key == Key::Named(NamedKey::Enter) {}\n\
                let c = \"Enter - open\"; let d = \"Enter\"; let e = 'x'; let f = \"F25 Tab\";\n\
                #[cfg(test)]\nlet g = \"Ctrl+X\";\n";
    assert_eq!(findings(text), 5);
    assert_eq!(
        readme("Ctrl+O\n<!-- keys -->\n| Ctrl+S |\n<!-- /keys -->\n"),
        1
    );
}

/// Какими должны быть строки таблицы сочетаний в README: перенастраиваемые действия, у которых есть
/// сочетания по умолчанию.
fn readme_rows() -> Vec<String> {
    let rows = crate::keymap::DEFAULTS
        .iter()
        .filter(|row| !row.fixed && !row.shortcuts.is_empty());

    rows.map(|row| {
        let shortcuts: Vec<String> = row.shortcuts.iter().map(ToString::to_string).collect();
        format!("| {} | {} |", shortcuts.join(", "), row.act.name())
    })
    .collect()
}

#[test]
fn readme_keys_match_defaults() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join("README.md")).unwrap();
    let table: Vec<&str> = text
        .lines()
        .skip_while(|line| line.trim() != "<!-- keys -->")
        .skip(3)
        .take_while(|line| line.trim() != "<!-- /keys -->")
        .collect();
    let expected = readme_rows();
    assert_eq!(
        table,
        expected,
        "таблица сочетаний README между <!-- keys --> и <!-- /keys --> после шапки:\n{}",
        expected.join("\n")
    );
}
