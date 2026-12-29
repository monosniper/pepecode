//! Область поиска по проекту: директория, с вложенными или без них, маска имени файла, библиотеки.
//! Маски разбираются один раз, а файлы отбираются до чтения.

use std::path::{Component, Path, PathBuf};

use crate::files::path_pattern::{PathPattern, PatternSyntax, lowercase};

/// Маска всех файлов: так поле маски показывает, что её нет.
pub const ANY_FILE: &str = "*";

/// Где искать и заменять. По умолчанию - во всём проекте.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchScope {
    /// `None` - весь проект.
    pub directory: Option<ScopeDirectory>,
    pub mask: Option<FileMask>,
    /// Искать и в том, что обычно пропущено: в директориях с библиотеками и собранным, в файлах,
    /// которые прячет `.gitignore`.
    pub has_vendor: bool,
}

/// Директория, в которой ищут.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeDirectory {
    /// Путь от корня проекта; пустой - сам корень.
    pub path: PathBuf,
    /// Искать и в поддиректориях.
    pub is_nested: bool,
}

impl SearchScope {
    /// Входит ли в область файл `path` (путь от корня проекта).
    pub fn contains(&self, path: &Path) -> bool {
        let is_in_directory =
            self.directory
                .as_ref()
                .is_none_or(|directory| match directory.is_nested {
                    true => path.starts_with(&directory.path),
                    false => path.parent() == Some(&directory.path),
                });

        is_in_directory && self.has_masked(path)
    }

    /// Подходит ли файл `path` под маску, если она есть.
    pub fn has_masked(&self, path: &Path) -> bool {
        self.mask.as_ref().is_none_or(|mask| mask.matches(path))
    }

    /// Директория, с которой начинается обход: у всего проекта - его корень.
    pub fn base(&self) -> &Path {
        (self.directory.as_ref()).map_or(Path::new(""), |directory| &directory.path)
    }

    /// Заходит ли обход в поддиректории.
    pub fn is_nested(&self) -> bool {
        (self.directory.as_ref()).is_none_or(|directory| directory.is_nested)
    }
}

/// Маска файла: образцы через запятую, `!` перед образцом - исключение. Файл подходит, если подошёл
/// хотя бы под один образец без `!` (или таких нет) и ни под один с `!`.
///
/// `*` - любые символы, `?` - один символ; остальные знаки значат сами себя. Регистр букв не
/// важен. Образец без `/` сверяется с именем файла. Образец с `/` - с путём от корня проекта: в нём
/// `*` и `?` не переходят через `/`, `**` - любое число директорий, а `/` в конце - всё внутри
/// директории.
#[derive(Clone, Debug)]
pub struct FileMask {
    text: String,
    included: Vec<PathPattern>,
    excluded: Vec<PathPattern>,
}

impl PartialEq for FileMask {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

/// В образце ошибка: после `!` ничего нет или под путь не подойдёт ни один файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidMask;

impl FileMask {
    /// Разбирает набранное; `None` - маски нет: набрано `ANY_FILE` или только пробелы и запятые.
    pub fn parse(text: &str) -> Result<Option<Self>, InvalidMask> {
        let (mut included, mut excluded, mut parts) = (Vec::new(), Vec::new(), Vec::new());
        let parse = |text| {
            PathPattern::parse(text, PatternSyntax::Wildcards).map_err(|_| InvalidMask)
        };
        for part in text.split(',').map(str::trim) {
            if part.is_empty() {
                continue;
            }
            match part.strip_prefix('!') {
                Some(pattern) => excluded.push(parse(pattern.trim_start())?),
                None => included.push(parse(part)?),
            }
            parts.push(part);
        }

        Ok((!matches!(parts[..], [] | [ANY_FILE])).then(|| FileMask {
            text: parts.join(", "),
            included,
            excluded,
        }))
    }

    /// Образцы через запятую с пробелом, как их показывают и помнят.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Подходит ли файл `path` (путь от корня проекта).
    pub fn matches(&self, path: &Path) -> bool {
        let Some(name) = path.file_name() else {
            return false;
        };
        let name = lowercase(&name.to_string_lossy());
        let has_match = |patterns: &[PathPattern]| {
            let mut patterns = patterns.iter();

            patterns.any(|pattern| pattern.matches(&name, Some(path)))
        };

        (self.included.is_empty() || has_match(&self.included)) && !has_match(&self.excluded)
    }
}

/// Путь директории от корня проекта `root` по набранному: `/` по краям не важны, а абсолютный путь
/// внутри проекта становится путём от корня. `None` - путь ведёт из проекта.
pub fn directory_path(typed_text: &str, root: &Path) -> Option<PathBuf> {
    let typed_path = Path::new(typed_text.trim());
    let path = typed_path.strip_prefix(root).unwrap_or(typed_path);
    let mut directory = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => directory.push(name),
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir | Component::Prefix(_) => return None,
        }
    }

    Some(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(text: &str) -> FileMask {
        FileMask::parse(text).unwrap().unwrap()
    }

    /// Какие из `paths` подошли под маску `text`.
    fn matched<'a>(text: &str, paths: &[&'a str]) -> Vec<&'a str> {
        let mask = mask(text);
        let paths = paths.iter().copied();

        paths.filter(|path| mask.matches(Path::new(path))).collect()
    }

    const PATHS: [&str; 6] = [
        "app/User.php",
        "app/UserTest.php",
        "app/Http/view.twig",
        "tests/Feature/LoginTest.php",
        "README.md",
        "index.php",
    ];

    #[test]
    fn mask_without_a_slash_is_about_the_name() {
        assert_eq!(matched("*.md", &PATHS), ["README.md"]);
        assert_eq!(
            matched("*.php, *.twig", &PATHS),
            [
                "app/User.php",
                "app/UserTest.php",
                "app/Http/view.twig",
                "tests/Feature/LoginTest.php",
                "index.php"
            ]
        );
        assert_eq!(matched("index.php", &PATHS), ["index.php"]);
        assert_eq!(matched("readme*", &PATHS), ["README.md"], "регистр");
        assert_eq!(matched("User?????.php", &PATHS), Vec::<&str>::new());
        assert_eq!(matched("User????.php", &PATHS), ["app/UserTest.php"]);
        assert_eq!(matched("app", &PATHS), Vec::<&str>::new(), "директория");
    }

    #[test]
    fn exclusion_narrows_the_mask_or_everything() {
        assert_eq!(
            matched("*.php, !*Test.php", &PATHS),
            ["app/User.php", "index.php"]
        );
        assert_eq!(
            matched("! *Test.php , !*.md", &PATHS),
            ["app/User.php", "app/Http/view.twig", "index.php"]
        );
    }

    #[test]
    fn mask_with_a_slash_is_about_the_path() {
        assert_eq!(
            matched("app/*.php", &PATHS),
            ["app/User.php", "app/UserTest.php"]
        );
        assert_eq!(
            matched("/app/**/*.twig, **/view.twig", &PATHS),
            ["app/Http/view.twig"]
        );
        assert_eq!(
            matched("**/*.php", &PATHS),
            [
                "app/User.php",
                "app/UserTest.php",
                "tests/Feature/LoginTest.php",
                "index.php"
            ]
        );
        assert_eq!(
            matched("!app/, !tests/**", &PATHS),
            ["README.md", "index.php"]
        );
        assert_eq!(
            matched("*/Feature/*", &PATHS),
            ["tests/Feature/LoginTest.php"]
        );
    }

    #[test]
    fn stars_are_matched_with_a_return() {
        let is_name_match = |mask_text: &str, name: &str| mask(mask_text).matches(Path::new(name));
        assert!(is_name_match("*aab*c", "aaaabxc"));
        assert!(is_name_match("a**b", "ab"));
        assert!(is_name_match("*, *", "любое.имя"));
        assert!(is_name_match("*.ТХТ", "письмо.тхт"));
        assert!(!is_name_match("a*b*c", "a-b-d"));
        assert!(is_name_match("[id]*.tsx", "[id].page.tsx"), "скобки - сами");
        assert!(!is_name_match("[id]*.tsx", "i.tsx"));
        let long_name = "a".repeat(5000);
        assert!(!is_name_match(
            &"*a".repeat(50).replacen("*a", "*ab", 1),
            &long_name
        ));
    }

    #[test]
    fn typed_mask_is_tidied_or_refused() {
        assert_eq!(mask(" *.php,*.twig , ").text(), "*.php, *.twig");
        for text in ["", " , ", "*", " *, "] {
            assert_eq!(FileMask::parse(text), Ok(None), "{text}");
        }
        assert_eq!(mask("*, !*.md").text(), "*, !*.md");
        for text in ["!", "*.php, !", "a//b", "../a", "a/./b", "/"] {
            assert_eq!(FileMask::parse(text), Err(InvalidMask), "{text}");
        }
    }

    #[test]
    fn scope_takes_the_directory_with_or_without_the_nested_ones() {
        let scope = |path: &str, is_nested| SearchScope {
            directory: Some(ScopeDirectory {
                path: path.into(),
                is_nested,
            }),
            mask: FileMask::parse("*.php").unwrap(),
            ..SearchScope::default()
        };
        let scoped = |scope: SearchScope| -> Vec<&str> {
            let paths = PATHS.into_iter();

            paths
                .filter(|path| scope.contains(Path::new(path)))
                .collect()
        };
        assert_eq!(
            scoped(scope("app", true)),
            ["app/User.php", "app/UserTest.php"]
        );
        assert_eq!(
            scoped(scope("tests", true)),
            ["tests/Feature/LoginTest.php"]
        );
        assert_eq!(scoped(scope("tests", false)), Vec::<&str>::new());
        assert_eq!(scoped(scope("", false)), ["index.php"]);
        assert_eq!(scoped(scope("ap", true)), Vec::<&str>::new(), "часть имени");
        assert!(SearchScope::default().contains(Path::new("README.md")));
    }

    #[test]
    fn typed_path_is_counted_from_the_root_and_stays_inside() {
        let root = Path::new("/home/me/proj");
        let path = |typed_text| directory_path(typed_text, root);
        for typed_text in [
            "app/Http",
            " app/Http/ ",
            "/app/Http",
            "./app//Http",
            "/home/me/proj/app/Http",
        ] {
            assert_eq!(path(typed_text), Some("app/Http".into()), "{typed_text}");
        }
        assert_eq!(path(""), Some(PathBuf::new()));
        assert_eq!(path("app/../.."), None);
    }
}
