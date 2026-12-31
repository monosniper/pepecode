//! Директории проекта, в которых есть файлы для поиска: их число по директориям, поддиректории
//! набранного пути, дополнение общей частью имён.

use std::{collections::BTreeMap, ops::Bound, path::Path};

/// Директории проекта и сколько файлов в каждой вместе с вложенными. Пути - от корня проекта.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectDirectories(BTreeMap<String, usize>);

impl ProjectDirectories {
    /// Собирает директории файлов `paths`. Директории с именем не в UTF-8 в списке нет: набрать её
    /// путь нельзя, а показанный вёл бы в никуда.
    pub fn new<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut directories: BTreeMap<String, usize> = BTreeMap::new();
        for path in paths {
            for directory in path.ancestors().skip(1) {
                let Some(name) = directory.to_str() else {
                    continue;
                };
                if name.is_empty() {
                    break;
                }
                match directories.get_mut(name) {
                    Some(count) => *count += 1,
                    None => _ = directories.insert(name.to_owned(), 1),
                }
            }
        }

        ProjectDirectories(directories)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }

    /// Поддиректории директории `parent` (пустая - корень) по алфавиту и число файлов в каждой.
    pub fn children(&self, parent: &str) -> Vec<(&str, usize)> {
        let prefix = match parent {
            "" => String::new(),
            parent => format!("{parent}/"),
        };
        let mut children = Vec::new();
        let mut start = Bound::Included(prefix.clone());
        // После каждой поддиректории поиск перескакивает всё, что лежит в ней.
        while let Some((path, count)) = self.0.range((start, Bound::Unbounded)).next()
            && let Some(name) = path.strip_prefix(&prefix)
        {
            match name.split_once('/') {
                None => {
                    children.push((&**path, *count));
                    start = Bound::Excluded(path.clone());
                }
                Some((name, _)) => start = Bound::Included(format!("{prefix}{name}0")),
            }
        }

        children
    }

    /// Поддиректории, которыми можно продолжить набранный путь: регистр букв не важен.
    pub fn completions(&self, typed_text: &str) -> Vec<(&str, usize)> {
        let (parent, start) = split_typed(typed_text);
        let start = start.to_lowercase();
        let name = |path: &str| path[path.rfind('/').map_or(0, |slash| slash + 1)..].to_lowercase();
        let mut completions = self.children(parent);
        completions.retain(|(path, _)| name(path).starts_with(&start));

        completions
    }

    /// Что поставить вместо набранного по Tab: при одном варианте - он целиком со `/`, при
    /// нескольких - общее начало их имён. `None` - дописать нечего.
    pub fn completed(&self, typed_text: &str) -> Option<String> {
        let completions = self.completions(typed_text);
        let completed = match completions[..] {
            [] => return None,
            [(path, _)] => format!("{path}/"),
            [(first, _), ..] => {
                let is_common = |length: &usize| {
                    let start = first[..*length].to_lowercase();

                    (completions.iter()).all(|(path, _)| path.to_lowercase().starts_with(&start))
                };
                let lengths = first
                    .char_indices()
                    .map(|(index, char)| index + char.len_utf8());
                let length = lengths.take_while(is_common).last().unwrap_or(0);

                first[..length].to_owned()
            }
        };
        let is_longer = completed.chars().count() > typed_text.chars().count();

        is_longer.then_some(completed)
    }
}

/// Делит набранный путь на директорию и начало имени в ней.
pub fn split_typed(typed_text: &str) -> (&str, &str) {
    typed_text.rsplit_once('/').unwrap_or(("", typed_text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directories(paths: &[&str]) -> ProjectDirectories {
        ProjectDirectories::new(paths.iter().map(Path::new))
    }

    fn sample() -> ProjectDirectories {
        directories(&[
            "app/Services/Security/a.php",
            "app/Services/b.php",
            "app/Support/c.php",
            "app/Services.old/d.php",
            "app/index.php",
            "config/auth.php",
            "readme.md",
        ])
    }

    #[test]
    fn directory_outside_utf8_is_not_listed() {
        let path = Path::new("app").join(crate::platform::os_str(b"\xff/deep/a.php").unwrap());
        let directories = ProjectDirectories::new([&*path]);
        assert_eq!(directories.children(""), [("app", 1)]);
        assert!(directories.children("app").is_empty());
    }

    #[test]
    fn children_are_counted_with_the_nested_files() {
        let sample = sample();
        assert_eq!(sample.children(""), [("app", 5), ("config", 1)]);
        assert_eq!(
            sample.children("app"),
            [
                ("app/Services", 2),
                ("app/Services.old", 1),
                ("app/Support", 1)
            ]
        );
        assert!(sample.children("config").is_empty());
        assert!(sample.children("нет").is_empty());
        assert!(sample.contains("app/Services/Security"));
        assert!(!sample.contains("app/Serv"));
        assert!(directories(&["a.txt"]).is_empty());
    }

    #[test]
    fn typed_path_is_continued_like_in_a_terminal() {
        let sample = sample();
        let names = |typed_text| -> Vec<&str> {
            let completions = sample.completions(typed_text).into_iter();

            completions.map(|(path, _)| path).collect()
        };
        assert_eq!(names("app/su"), ["app/Support"]);
        assert_eq!(names("c"), ["config"]);
        assert_eq!(names("app/").len(), 3);
        assert!(names("нет/").is_empty());
        let completed = |typed_text| sample.completed(typed_text);
        assert_eq!(completed("app/su").as_deref(), Some("app/Support/"));
        assert_eq!(completed("app/Se").as_deref(), Some("app/Services"));
        assert_eq!(
            completed("app/Services"),
            None,
            "вариантов два, а общее набрано"
        );
        assert_eq!(completed("app/"), Some("app/S".into()));
        assert_eq!(completed("app"), Some("app/".into()));
        assert_eq!(completed("x"), None);
    }
}
