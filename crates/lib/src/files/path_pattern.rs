//! Шаблон пути: `*`, `**`, `?` и, если их просят, наборы `[..]`. По нему отбирают файлы маска поиска
//! и правила языков.

use std::path::Path;

/// Разобранный шаблон. Регистр букв не важен. Шаблон без `/` сверяется с именем файла, с `/` - с
/// путём от корня проекта: в нём `*` и `?` не переходят через `/`, `**` - любое число директорий, а
/// `/` в конце - всё внутри директории.
#[derive(Clone, Debug, PartialEq)]
pub enum PathPattern {
    /// `*.php`: имя кончается этими символами. Самый частый образец сверяется без перебора.
    NameSuffix(String),
    Name(Vec<Token>),
    /// Части пути между `/`; `None` - `**`.
    Path(Vec<Option<Vec<Token>>>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Char(char),
    AnyChar,
    AnyChars,
    /// Символ из этих отрезков, а с `is_excluded` - любой другой.
    Set {
        ranges: Vec<(char, char)>,
        is_excluded: bool,
    },
}

/// Какие знаки шаблона особые.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternSyntax {
    /// `*` и `?`.
    Wildcards,
    /// Ещё и `[abc]`, `[a-z]`, `[!a-z]`.
    WithSets,
}

/// Почему под шаблон не подойдёт ни один файл или он не разобран.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternError {
    Empty,
    /// Между `/` пусто, `.` или `..`.
    BadPart,
    UnclosedSet,
    EmptySet,
    /// Отрезок набора, который кончается раньше, чем начинается.
    ReversedRange(char, char),
}

/// Строчные буквы без ограничения ASCII; обычное имя - без перебора символов Юникода.
pub fn lowercase(text: &str) -> String {
    match text.is_ascii() {
        true => text.to_ascii_lowercase(),
        false => text.to_lowercase(),
    }
}

impl PathPattern {
    pub fn parse(text: &str, syntax: PatternSyntax) -> Result<Self, PatternError> {
        let text = lowercase(text);
        if text.is_empty() {
            return Err(PatternError::Empty);
        }
        if !text.contains('/') {
            let is_plain = |suffix: &&str| {
                !suffix.contains(['*', '?'])
                    && !(syntax == PatternSyntax::WithSets && suffix.contains('['))
            };

            return Ok(match text.strip_prefix('*').filter(is_plain) {
                Some(suffix) => PathPattern::NameSuffix(suffix.to_owned()),
                None => PathPattern::Name(tokens(&text, syntax)?),
            });
        }
        let path = text.strip_prefix('/').unwrap_or(&text);
        let (path, is_directory) = match path.strip_suffix('/') {
            Some(path) => (path, true),
            None => (path, false),
        };
        let mut parts = Vec::new();
        for part in path.split('/') {
            parts.push(match part {
                "" | "." | ".." => return Err(PatternError::BadPart),
                "**" => None,
                part => Some(tokens(part, syntax)?),
            });
        }
        if is_directory {
            parts.push(None);
        }

        Ok(PathPattern::Path(parts))
    }

    /// Подходит ли файл с именем `name` строчными буквами; `path` - путь от корня проекта, `None` -
    /// файл лежит вне его.
    pub fn matches(&self, name: &str, path: Option<&Path>) -> bool {
        match self {
            PathPattern::NameSuffix(suffix) => name.ends_with(suffix),
            PathPattern::Name(tokens) => is_match(tokens, name),
            PathPattern::Path(parts) => path.is_some_and(|path| {
                let names = path.iter().map(|name| lowercase(&name.to_string_lossy()));
                let names: Vec<String> = names.collect();

                is_path_match(parts, &names)
            }),
        }
    }
}

fn tokens(text: &str, syntax: PatternSyntax) -> Result<Vec<Token>, PatternError> {
    let mut tokens = Vec::new();
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        let token = match char {
            '*' => Token::AnyChars,
            '?' => Token::AnyChar,
            '[' if syntax == PatternSyntax::WithSets => set(&mut chars)?,
            char => Token::Char(char),
        };
        if token != Token::AnyChars || tokens.last() != Some(&Token::AnyChars) {
            tokens.push(token);
        }
    }

    Ok(tokens)
}

/// Набор символов, `chars` начинается за `[`. `]` сразу за `[` кончает набор.
fn set(chars: &mut std::str::Chars) -> Result<Token, PatternError> {
    let (body, rest) = (chars.as_str().split_once(']')).ok_or(PatternError::UnclosedSet)?;
    *chars = rest.chars();
    let (body, is_excluded) = match body.strip_prefix(['!', '^']) {
        Some(body) => (body, true),
        None => (body, false),
    };
    if body.is_empty() {
        return Err(PatternError::EmptySet);
    }
    let signs: Vec<char> = body.chars().collect();
    let (mut ranges, mut index) = (Vec::new(), 0);
    while index < signs.len() {
        // Дефис с краю набора - обычный символ.
        let (start, end, length) = match signs[index..] {
            [start, '-', end, ..] => (start, end, 3),
            _ => (signs[index], signs[index], 1),
        };
        if start > end {
            return Err(PatternError::ReversedRange(start, end));
        }
        ranges.push((start, end));
        index += length;
    }

    Ok(Token::Set {
        ranges,
        is_excluded,
    })
}

/// Подходит ли имя под образец целиком. Возврат только к последней `*`: времени уходит не больше
/// произведения длин.
fn is_match(tokens: &[Token], name: &str) -> bool {
    let (mut token_index, mut rest) = (0, name.chars());
    let mut last_star: Option<(usize, std::str::Chars)> = None;
    loop {
        let is_fitting = match (tokens.get(token_index), rest.clone().next()) {
            (Some(Token::AnyChars), _) => {
                token_index += 1;
                last_star = Some((token_index, rest.clone()));
                continue;
            }
            (None, None) => return true,
            (Some(Token::AnyChar), Some(_)) => true,
            (Some(Token::Char(expected)), Some(char)) => *expected == char,
            (
                Some(Token::Set {
                    ranges,
                    is_excluded,
                }),
                Some(char),
            ) => {
                let is_in_set = |&(start, end): &(char, char)| (start..=end).contains(&char);

                ranges.iter().any(is_in_set) != *is_excluded
            }
            (None, Some(_)) | (Some(_), None) => false,
        };
        if is_fitting {
            (token_index, _) = (token_index + 1, rest.next());
            continue;
        }
        let Some((star_index, after_star)) = &mut last_star else {
            return false;
        };
        if after_star.next().is_none() {
            return false;
        }
        (token_index, rest) = (*star_index, after_star.clone());
    }
}

/// То же для пути по частям: `**` (`None`) заменяет любое число директорий, а в конце - хотя бы одно
/// имя.
fn is_path_match(parts: &[Option<Vec<Token>>], names: &[String]) -> bool {
    let (mut part, mut name) = (0, 0);
    // Часть за последним `**` и имя, с которого она сверяется. Возвращаться дальше незачем: чем
    // раньше сошлось всё до него, тем больше имён осталось остальному.
    let mut last_any: Option<(usize, usize)> = None;
    loop {
        match parts.get(part) {
            None if name == names.len() => return true,
            Some(None) if part + 1 == parts.len() => return name < names.len(),
            Some(None) => {
                part += 1;
                last_any = Some((part, name));
                continue;
            }
            Some(Some(tokens)) if names.get(name).is_some_and(|it| is_match(tokens, it)) => {
                (part, name) = (part + 1, name + 1);
                continue;
            }
            _ => {}
        }
        let Some((after_any, start)) = &mut last_any else {
            return false;
        };
        *start += 1;
        if *start >= names.len() {
            return false;
        }
        (part, name) = (*after_any, *start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, path: &str) -> bool {
        let pattern = PathPattern::parse(pattern, PatternSyntax::WithSets).unwrap();
        let path = Path::new(path);
        let name = lowercase(&path.file_name().unwrap().to_string_lossy());

        pattern.matches(&name, Some(path))
    }

    /// Сверка длинного пути с множеством `**` не перебирает все сочетания.
    #[test]
    fn many_any_directories_are_matched_at_once() {
        let pattern = format!("{}b", "**/a/".repeat(20));
        let path = "a/".repeat(60);
        assert!(!matches(&pattern, &format!("{path}c")));
        assert!(matches(&pattern, &format!("{path}b")));
        assert!(matches("**/**/a/**", "x/a/b"));
        assert!(!matches("**/a/**", "x/a"));
    }

    #[test]
    fn pattern_with_a_slash_is_about_the_path_from_the_root() {
        for (pattern, path, expected) in [
            ("*.inc", "lib/a.inc", true),
            ("*.inc", "lib/a.inc.php", false),
            ("a?.inc", "lib/ab.inc", true),
            ("a?.inc", "lib/a.inc", false),
            ("deploy/*.conf", "deploy/a.conf", true),
            ("/deploy/*.conf", "deploy/a.conf", true),
            ("deploy/*.conf", "deploy/x/a.conf", false),
            ("deploy/*.conf", "app/deploy/a.conf", false),
            ("**/t/*.tpl*", "t/a.tpl", true),
            ("**/t/*.tpl*", "a/b/t/a.tpl.in", true),
            ("**/t/*.tpl*", "a/t/b/a.tpl", false),
            ("a/**/b.c", "a/b.c", true),
            ("a/**/b.c", "a/x/y/b.c", true),
            ("a/**", "a/x/y", true),
            ("a/", "a/x/y", true),
            ("A/*.TPL", "a/b.tpl", true),
        ] {
            assert_eq!(matches(pattern, path), expected, "{pattern}: {path}");
        }
    }

    #[test]
    fn set_is_one_character_of_the_listed() {
        for (pattern, name, expected) in [
            ("a[12].x", "a1.x", true),
            ("a[12].x", "a3.x", false),
            ("a[0-9a-c].x", "ab.x", true),
            ("a[!0-9].x", "a1.x", false),
            ("a[^0-9].x", "ab.x", true),
            ("a[!0-9].x", "a.x", false),
            ("*[-_].x", "a-.x", true),
            ("*.x[ab]", "q.xb", true),
            ("[[]a", "[a", true),
            ("a]", "a]", true),
            ("d/[ab]*/*.x", "d/bc/q.x", true),
        ] {
            assert_eq!(matches(pattern, name), expected, "{pattern}: {name}");
        }
        let mask = PathPattern::parse("a[1]", PatternSyntax::Wildcards).unwrap();
        assert!(mask.matches("a[1]", None) && !mask.matches("a1", None));
    }

    #[test]
    fn reason_of_a_bad_pattern_is_told() {
        for (pattern, error) in [
            ("", PatternError::Empty),
            ("lib/[*.inc", PatternError::UnclosedSet),
            ("a[]", PatternError::EmptySet),
            ("a[!]", PatternError::EmptySet),
            ("a[z-a]", PatternError::ReversedRange('z', 'a')),
            ("a//b", PatternError::BadPart),
            ("../a", PatternError::BadPart),
            ("/", PatternError::BadPart),
        ] {
            let result = PathPattern::parse(pattern, PatternSyntax::WithSets);
            assert_eq!(result, Err(error), "{pattern}");
        }
    }

    #[test]
    fn path_pattern_needs_a_project() {
        let pattern = |text| PathPattern::parse(text, PatternSyntax::WithSets).unwrap();
        assert!(!pattern("**/a.x").matches("a.x", None));
        assert!(pattern("a.x").matches("a.x", None));
    }
}
