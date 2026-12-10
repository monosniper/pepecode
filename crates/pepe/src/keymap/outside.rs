//! Проверка: клавиши решают и подписываются только через раскладку.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Файлы, где клавиши ещё решаются или подписываются мимо раскладки, и число находок в каждом.
/// Список только сокращается.
const ALLOWED: &[(&str, usize)] = &[
    ("crates/pepe/src/app/mod.rs", 3),
    ("crates/pepe/src/app/route/code_nav.rs", 2),
    ("crates/pepe/src/app/route/disk.rs", 1),
    ("crates/pepe/src/app/route/edit.rs", 6),
    ("crates/pepe/src/app/route/file_moves.rs", 2),
    ("crates/pepe/src/app/route/find.rs", 5),
    ("crates/pepe/src/app/route/grep.rs", 6),
    ("crates/pepe/src/app/route/hints.rs", 1),
    ("crates/pepe/src/app/route/keys.rs", 100),
    ("crates/pepe/src/app/route/menu.rs", 4),
    ("crates/pepe/src/app/route/modal.rs", 1),
    ("crates/pepe/src/app/route/preview.rs", 2),
    ("crates/pepe/src/app/route/prompt_lists.rs", 1),
    ("crates/pepe/src/app/route/setup.rs", 11),
    ("crates/pepe/src/app/route/text_click.rs", 5),
    ("crates/pepe/src/app/route/tree.rs", 15),
    ("crates/pepe/src/chrome/menu/keys.rs", 9),
    ("crates/pepe/src/chrome/menu/mod.rs", 1),
    ("crates/pepe/src/chrome/modal/mod.rs", 10),
    ("crates/pepe/src/editor/input_field.rs", 21),
    ("crates/pepe/src/editor/keys/mod.rs", 46),
    ("crates/pepe/src/files/tree_keys.rs", 8),
    ("crates/pepe/src/lang/completion/mod.rs", 12),
    ("crates/pepe/src/project/welcome.rs", 4),
    ("crates/pepe/src/search/prompt/keys.rs", 23),
    ("crates/ui/src/text/ru/mod.rs", 4),
    ("crates/ui/src/text/ru/phrase.rs", 1),
];

/// Вне проверки: сама раскладка.
const KEYMAP: [&str; 2] = ["crates/pepe/src/keymap/", "crates/ui/src/keys.rs"];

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

/// Клавиши, которые в строке считаются сочетанием рядом с "+" или " - ".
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

/// Код без строк и комментариев и строковые литералы файла до первого `#[cfg(test)]`.
fn split(text: &str) -> (String, Vec<String>) {
    let text = match text.find("\n#[cfg(test)]") {
        Some(at) => &text[..at],
        None => text,
    };
    let (mut code, mut strings) = (String::new(), Vec::new());
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &text[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            at += rest.find("*/").map_or(rest.len(), |end| end + 2);
        } else if let Some(hashes) = raw(rest).filter(|_| {
            at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')
        }) {
            let open = rest.find('"').unwrap() + 1;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = rest[open..]
                .find(&close)
                .map_or(rest.len(), |end| open + end);
            strings.push(rest[open..end].to_owned());
            at += (end + close.len()).min(rest.len()).max(1);
        } else if rest.starts_with('"') {
            let mut end = 1;
            while end < rest.len() && rest.as_bytes()[end] != b'"' {
                end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
            }
            strings.push(rest[1..end.min(rest.len())].to_owned());
            at += end + 1;
        } else if rest.starts_with("'\\") {
            at += rest[3..].find('\'').map_or(rest.len(), |end| end + 4);
        } else if rest.len() > 2 && rest.starts_with('\'') && rest[1..].chars().nth(1) == Some('\'')
        {
            at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8) + 1;
        } else {
            let sign = rest.chars().next().unwrap();
            code.push(sign);
            at += sign.len_utf8();
        }
    }

    (code, strings)
}

/// Число решёток сырой строки `r#"`, если она начинается здесь.
fn raw(rest: &str) -> Option<usize> {
    let body = rest.strip_prefix("br").or_else(|| rest.strip_prefix('r'))?;
    let hashes = body.len() - body.trim_start_matches('#').len();

    body[hashes..].starts_with('"').then_some(hashes)
}

/// Есть ли в строке подпись сочетания.
fn has_keys(text: &str) -> bool {
    if ["Ctrl+", "Alt+", "Shift+", "Super+"]
        .iter()
        .any(|mods| text.contains(mods))
    {
        return true;
    }
    let mut start = 0;
    for (at, sign) in text.char_indices().chain([(text.len(), ' ')]) {
        if sign.is_ascii_alphanumeric() {
            continue;
        }
        let word = &text[start..at];
        let function = word
            .strip_prefix('F')
            .and_then(|number| number.parse::<u8>().ok())
            .is_some_and(|number| (1..=24).contains(&number) && !word[1..].starts_with('0'));
        let joined = text[..start].ends_with('+')
            || text[..start].ends_with(" - ")
            || text[at..].starts_with('+')
            || text[at..].starts_with(" - ");
        if function || (NAMED.contains(&word) && joined) {
            return true;
        }
        start = at + sign.len_utf8();
    }

    false
}

/// Находки в файле: сравнения в коде и строки с подписями сочетаний.
fn findings(text: &str) -> usize {
    let (code, strings) = split(text);
    let compared: usize = CODE
        .iter()
        .map(|pattern| code.matches(pattern).count())
        .sum();

    compared + strings.iter().filter(|text| has_keys(text)).count()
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

/// Строки README с сочетаниями вне таблицы между метками `<!-- keys -->` и `<!-- /keys -->`.
fn readme(text: &str) -> usize {
    let mut inside = false;
    let mut count = 0;
    for line in text.lines() {
        match line.trim() {
            "<!-- keys -->" => inside = true,
            "<!-- /keys -->" => inside = false,
            line if !inside && has_keys(line) => count += 1,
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
    let mut found: Vec<(String, usize)> = paths
        .iter()
        .filter_map(|path| {
            let name = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let skipped = KEYMAP.iter().any(|keymap| name.starts_with(keymap));
            let count = findings(&fs::read_to_string(path).unwrap());
            (!skipped && count > 0).then_some((name, count))
        })
        .collect();
    let readme = readme(&fs::read_to_string(root.join("README.md")).unwrap());
    found.extend((readme > 0).then(|| ("README.md".to_owned(), readme)));
    found.sort();
    let allowed: Vec<(String, usize)> = ALLOWED
        .iter()
        .map(|(name, count)| (name.to_string(), *count))
        .collect();
    assert_eq!(
        found, allowed,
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

/// Строки таблицы сочетаний README по умолчаниям раскладки: перенастраиваемые действия
/// с сочетаниями.
fn readme_rows() -> Vec<String> {
    let rows = super::DEFAULTS
        .iter()
        .filter(|row| !row.fixed && !row.strokes.is_empty());

    rows.map(|row| {
        let strokes: Vec<String> = row.strokes.iter().map(ToString::to_string).collect();
        format!("| {} | {} |", strokes.join(", "), row.act.name())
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
