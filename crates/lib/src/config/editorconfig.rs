//! Отступы из файлов `.editorconfig`: поиск вверх от файла, разделы по маскам, свойства отступа.
//! Остальные свойства не читаются.

use std::path::{Component, Path};

use pepe_core::{INDENT_SIZES, IndentStyle, IndentationLayer};

use crate::infra::util::{MAX_STATE_FILE_SIZE, read_regular};

pub const FILE_NAME: &str = ".editorconfig";
/// Сколько вариантов маски даёт раскрытие `{a,b}`; остальные отбрасываются.
const MAX_ALTERNATIVES: usize = 256;

/// Отступ, который задают файлу `path` файлы `.editorconfig` его каталога и каталогов выше до
/// файла с `root = true`. Ближний к файлу важнее дальнего, а в одном файле нижний раздел важнее
/// верхнего.
pub fn indentation(path: &Path) -> IndentationLayer {
    let mut properties = Properties::default();
    for folder in path.ancestors().skip(1) {
        let Ok(bytes) = read_regular(&folder.join(FILE_NAME), MAX_STATE_FILE_SIZE) else {
            continue;
        };
        let Some(name) = path.strip_prefix(folder).ok().and_then(slashed) else {
            continue;
        };
        let (file_properties, is_root) = parse(&String::from_utf8_lossy(&bytes), &name);
        properties = properties.or(file_properties);
        if is_root {
            break;
        }
    }

    properties.layer()
}

/// Путь `path` с косыми чертами между именами; `None` - в нём не только имена.
fn slashed(path: &Path) -> Option<String> {
    let names: Option<Vec<String>> = (path.components())
        .map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();

    Some(names?.join("/"))
}

/// Значения свойств отступа, как в файле. `unset` тоже значение: оно отменяет заданное выше.
#[derive(Clone, Debug, Default, PartialEq)]
struct Properties {
    style: Option<String>,
    size: Option<String>,
    tab_width: Option<String>,
}

impl Properties {
    fn or(self, lower: Properties) -> Properties {
        Properties {
            style: self.style.or(lower.style),
            size: self.size.or(lower.size),
            tab_width: self.tab_width.or(lower.tab_width),
        }
    }

    /// `indent_size` без `tab_width` задаёт и ширину таба, а `indent_size = tab` берёт шаг из неё.
    fn layer(&self) -> IndentationLayer {
        let number = |value: &Option<String>| {
            let size = value.as_deref()?.parse().ok()?;

            INDENT_SIZES.contains(&size).then_some(size)
        };
        let tab_width = number(&self.tab_width);
        let size = match self.size.as_deref() {
            Some("tab") => tab_width,
            _ => number(&self.size),
        };

        IndentationLayer {
            style: match self.style.as_deref() {
                Some("tab") => Some(IndentStyle::Tabs),
                Some("space") => Some(IndentStyle::Spaces),
                _ => None,
            },
            size,
            tab_width: tab_width.or(size),
        }
    }
}

/// Разбирает текст `.editorconfig` для файла `name` (путь от его каталога). Возвращает свойства и
/// есть ли в начале `root = true`.
fn parse(text: &str, name: &str) -> (Properties, bool) {
    let (mut properties, mut is_root) = (Properties::default(), false);
    // `None` - разделов ещё не было.
    let mut is_section_matched = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let section = line.strip_prefix('[');
        if let Some(mask) = section.and_then(|section| section.strip_suffix(']')) {
            is_section_matched = Some(matches(mask, name));
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim().to_lowercase(), value.trim().to_lowercase());
        match (is_section_matched, key.as_str()) {
            (None, "root") => is_root = value == "true",
            (Some(true), "indent_style") => properties.style = Some(value),
            (Some(true), "indent_size") => properties.size = Some(value),
            (Some(true), "tab_width") => properties.tab_width = Some(value),
            _ => {}
        }
    }

    (properties, is_root)
}

/// Подходит ли маске `mask` файл `name`. Маска без косой черты относится к имени файла в любом
/// каталоге, с ней - к пути от каталога `.editorconfig`.
fn matches(mask: &str, name: &str) -> bool {
    let mut alternatives = Vec::new();
    expand(mask, &mut alternatives);

    alternatives.iter().any(|alternative| {
        let (mask, name) = match alternative.contains('/') {
            true => (alternative.trim_start_matches('/'), name),
            false => (
                alternative.as_str(),
                name.rsplit('/').next().unwrap_or(name),
            ),
        };
        let (mask, name): (Vec<char>, Vec<char>) = (mask.chars().collect(), name.chars().collect());

        matches_glob(&mask, &name)
    })
}

/// Дописывает в `out` варианты маски с раскрытыми `{a,b}` и `{1..9}`. Скобки без запятой и чисел
/// остаются как есть.
fn expand(mask: &str, out: &mut Vec<String>) {
    let mut pending_masks = vec![(String::new(), mask.to_owned())];
    while let Some((prefix, rest)) = pending_masks.pop() {
        if out.len() + pending_masks.len() >= MAX_ALTERNATIVES {
            return;
        }
        let Some((open, close)) = first_braces(&rest) else {
            out.push(prefix + &rest);
            continue;
        };
        let (prefix_mask, inner, suffix_mask) =
            (&rest[..open], &rest[open + 1..close], &rest[close + 1..]);
        let options = match (number_range(inner), split_options(inner)) {
            (Some(range), _) => range
                .take(MAX_ALTERNATIVES)
                .map(|number| number.to_string())
                .collect(),
            (None, options) if options.len() > 1 => options,
            _ => {
                pending_masks.push((
                    format!("{prefix}{prefix_mask}{{{inner}}}"),
                    suffix_mask.to_owned(),
                ));
                continue;
            }
        };
        for option in options {
            pending_masks.push((
                format!("{prefix}{prefix_mask}"),
                format!("{option}{suffix_mask}"),
            ));
        }
    }
}

/// Места первых фигурных скобок, у которых есть пара.
fn first_braces(mask: &str) -> Option<(usize, usize)> {
    let open = mask.find('{')?;
    let mut depth = 0;
    for (byte, ch) in mask[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some((open, open + byte));
        }
    }

    None
}

fn number_range(inner: &str) -> Option<std::ops::RangeInclusive<i64>> {
    let (first, last) = inner.split_once("..")?;
    let (first, last): (i64, i64) = (first.parse().ok()?, last.parse().ok()?);

    Some(first.min(last)..=first.max(last))
}

/// Части между запятыми, которые не стоят во вложенных скобках.
fn split_options(inner: &str) -> Vec<String> {
    let (mut options, mut depth) = (vec![String::new()], 0);
    for ch in inner.chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        match options.last_mut() {
            Some(option) if ch != ',' || depth > 0 => option.push(ch),
            _ => options.push(String::new()),
        }
    }

    options
}

/// Подходит ли маске без фигурных скобок текст `name`: `*` - любые символы, кроме `/`, `**` -
/// любые, `?` - один, кроме `/`, `[ab]`, `[a-z]` и `[!ab]` - один из названных или не из них.
/// `/**/` подходит и одной косой черте: между каталогами может не быть ни одного.
fn matches_glob(mask: &[char], name: &[char]) -> bool {
    // Какие начала `name` подходят прочитанной части маски.
    let mut matching_prefixes = vec![false; name.len() + 1];
    matching_prefixes[0] = true;
    let mut index = 0;
    while index < mask.len() {
        if mask[index..].starts_with(&['/', '*', '*', '/']) {
            // Первая косая черта подошла, а где-то дальше или она же сама - вторая.
            let mut is_after_slash = false;
            let mut next_prefixes = vec![false; name.len() + 1];
            for end in 1..=name.len() {
                let is_slash = name[end - 1] == '/';
                is_after_slash |= matching_prefixes[end - 1] && is_slash;
                next_prefixes[end] = is_after_slash && is_slash;
            }
            matching_prefixes = next_prefixes;
            index += 4;
            continue;
        }
        let is_any_path = mask[index..].starts_with(&['*', '*']);
        if mask[index] == '*' {
            for end in 1..=name.len() {
                matching_prefixes[end] |=
                    matching_prefixes[end - 1] && (is_any_path || name[end - 1] != '/');
            }
            index += if is_any_path { 2 } else { 1 };
            continue;
        }
        let (length, class) = match mask[index] {
            '\\' if index + 1 < mask.len() => (2, None),
            '[' => match mask[index..].iter().skip(2).position(|&ch| ch == ']') {
                Some(offset) => (offset + 3, Some(&mask[index + 1..index + 2 + offset])),
                None => (1, None),
            },
            _ => (1, None),
        };
        let is_matching = |ch: char| match (class, mask[index]) {
            (Some(class), _) => ch != '/' && matches_class(class, ch),
            (None, '?') => ch != '/',
            (None, _) => ch == mask[index + length - 1],
        };
        for end in (1..=name.len()).rev() {
            matching_prefixes[end] = matching_prefixes[end - 1] && is_matching(name[end - 1]);
        }
        matching_prefixes[0] = false;
        index += length;
    }

    matching_prefixes[name.len()]
}

fn matches_class(class: &[char], ch: char) -> bool {
    let (is_negated, class) = match class {
        ['!', rest @ ..] => (true, rest),
        _ => (false, class),
    };
    let is_in_range =
        (class.windows(3)).any(|window| window[1] == '-' && (window[0]..=window[2]).contains(&ch));

    (class.contains(&ch) || is_in_range) != is_negated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::TempDir;

    fn layer(
        style: Option<IndentStyle>,
        size: Option<usize>,
        tab_width: Option<usize>,
    ) -> IndentationLayer {
        IndentationLayer {
            style,
            size,
            tab_width,
        }
    }

    fn of(text: &str, name: &str) -> IndentationLayer {
        parse(text, name).0.layer()
    }

    const TABS: Option<IndentStyle> = Some(IndentStyle::Tabs);
    const SPACES: Option<IndentStyle> = Some(IndentStyle::Spaces);

    #[test]
    fn section_of_the_mask_is_laid_over_the_common_one() {
        let text = "root = true\n\n[*]\nindent_style = space\nindent_size = 4\n\n\
                    ; комментарий\n[*.{js,ts}]\nindent_size = 2\n\n[Makefile]\nIndent_Style = TAB\n\
                    indent_size = tab\ntab_width = 8\n";

        assert_eq!(of(text, "src/a.rs"), layer(SPACES, Some(4), Some(4)));
        assert_eq!(of(text, "src/deep/a.ts"), layer(SPACES, Some(2), Some(2)));
        assert_eq!(of(text, "Makefile"), layer(TABS, Some(8), Some(8)));
        assert!(parse(text, "a.rs").1);
        assert!(!parse("[*]\nroot = true\n", "a.rs").1, "root - до разделов");
    }

    #[test]
    fn unset_and_wrong_values_say_nothing() {
        let text = "[*]\nindent_style = tab\ntab_width = 3\n[*.md]\nindent_style = unset\n\
                    tab_width = 0\n";

        assert_eq!(of(text, "a.c"), layer(TABS, None, Some(3)));
        assert_eq!(of(text, "a.md"), layer(None, None, None));
    }

    #[test]
    fn masks_match_names_and_paths() {
        for (mask, name, expected) in [
            ("*", "a/b.rs", true),
            ("*.rs", "a/b.rs", true),
            ("*.rs", "a/b.rsx", false),
            ("a/*.rs", "a/b.rs", true),
            ("a/*.rs", "a/c/b.rs", false),
            ("/b.rs", "a/b.rs", false),
            ("/b.rs", "b.rs", true),
            ("a/**.rs", "a/c/b.rs", true),
            ("a/**/b.rs", "a/c/d/b.rs", true),
            ("a/**/b.rs", "a/b.rs", true),
            ("a/**/b/**/c.rs", "a/x/b/c.rs", true),
            ("a/**/b/**/c.rs", "a/b/x/y/c.rs", true),
            ("a/**/b/**/c.rs", "a/b/c.rs", true),
            ("a/**/b/**/c.rs", "a/c.rs", false),
            ("a/**/b.rs", "ab.rs", false),
            ("a/**/b.rs", "a/xb.rs", false),
            ("?.rs", "b.rs", true),
            ("?.rs", "bb.rs", false),
            ("[ab].rs", "b.rs", true),
            ("[a-c].rs", "b.rs", true),
            ("[!ab].rs", "b.rs", false),
            ("[!ab].rs", "c.rs", true),
            ("{a,b{1,2}}.rs", "b2.rs", true),
            ("{a,b{1,2}}.rs", "b3.rs", false),
            ("v{1..12}", "v11", true),
            ("v{1..12}", "v13", false),
            ("{a}.rs", "{a}.rs", true),
            ("\\*.rs", "*.rs", true),
            ("\\*.rs", "a.rs", false),
            ("[a", "[a", true),
            ("{a", "{a", true),
        ] {
            assert_eq!(matches(mask, name), expected, "{mask} {name}");
        }
    }

    #[test]
    fn nearer_file_wins_and_the_root_stops_the_search() {
        let dir = TempDir::new("editorconfig");
        let deep = dir.join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        let write = |folder: &Path, text: &str| {
            std::fs::write(folder.join(FILE_NAME), text).unwrap();
        };
        write(
            &dir,
            "root = true\n[*]\nindent_style = tab\ntab_width = 8\n",
        );
        write(&dir.join("a"), "[b/*.rs]\ntab_width = 2\n");
        let file = deep.join("x.rs");
        assert_eq!(indentation(&file), layer(TABS, None, Some(2)));
        write(&dir.join("a"), "root = true\n[*]\nindent_size = 3\n");
        assert_eq!(indentation(&file), layer(None, Some(3), Some(3)));
    }
}
