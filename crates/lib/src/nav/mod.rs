//! Переходы по коду: что ответ сервера о местах значит, пространства имён PHP, иерархия типов и
//! значки у методов по ней, строки мест.

use std::path::{Path, PathBuf};

use crate::lsp::LocationKind;
use pepe_ui::text::{UiText, t};

pub mod hierarchy;
pub mod links;
pub mod locations;
pub mod method_icons;

/// Ответ перехода, которому некуда вести.
pub const NOTHING_FOUND: &str = t(UiText::NothingFound);
/// Сколько держится подсказка о переходе.
pub const HINT_DURATION: std::time::Duration = std::time::Duration::from_millis(1500);
/// На сколько пикселей окна может сдвинуться указатель, не гася подсказку о переходе.
pub const HINT_POINTER_SLACK: f64 = 4.0;

/// Ответ на вопрос об определении называет только строку `line` файла `file` под курсором:
/// слово - само определение, переходить некуда, и спрашиваются его использования. Пустой
/// ответ - не определение: он даёт "ничего не найдено".
pub fn is_own_definition(
    places: &[(PathBuf, usize, usize)],
    (file, line): (&Path, usize),
    method: LocationKind,
) -> bool {
    method == LocationKind::Definition
        && !places.is_empty()
        && (places.iter()).all(|(place, at, _)| place == file && *at == line)
}

/// Реализации, найденные из файла проекта `from`: места в файлах чужих библиотек
/// (`pepe_core::is_outside_project`) отсеиваются, второе - сколько отсеяно. Из файла библиотеки
/// остаётся всё.
pub fn project_locations(
    places: Vec<(PathBuf, usize, usize)>,
    from: &Path,
    root: &Path,
) -> (Vec<(PathBuf, usize, usize)>, usize) {
    if pepe_core::is_outside_project(from, root) {
        return (places, 0);
    }
    let total = places.len();
    let own: Vec<_> = (places.into_iter())
        .filter(|(place, ..)| !pepe_core::is_outside_project(place, root))
        .collect();
    let hidden = total - own.len();

    (own, hidden)
}

/// Кончается ли `before` (текст строки перед курсором) словом `new` и именем класса после
/// него, возможно с пространством имён перед именем.
pub fn after_new(before: &str) -> bool {
    let name = |sign: char| pepe_core::is_word(sign) || sign == '\\';
    let head = before.trim_end_matches(name).trim_end().strip_suffix("new");

    head.is_some_and(|head| !head.ends_with(|sign: char| pepe_core::is_word(sign) || sign == '$'))
}

/// Пространство имён PHP до сегмента под символом `column` строки `line` включительно, без `\`
/// в начале: в `namespace` - любой сегмент, в `use` и в полном имени с `\` в начале - кроме
/// последнего, это имя класса.
pub fn namespace_at(line: &str, column: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let word = |at: usize| chars.get(at).is_some_and(|&sign| pepe_core::is_word(sign));
    let column = match word(column) {
        true => column,
        false => column.checked_sub(1).filter(|&at| word(at))?,
    };
    let part = |sign: &char| pepe_core::is_word(*sign) || *sign == '\\';
    let start = (chars[..column].iter())
        .rposition(|sign| !part(sign))
        .map_or(0, |at| at + 1);
    let end = (chars[column..].iter())
        .position(|sign| !part(sign))
        .map_or(chars.len(), |at| column + at);
    let head: String = chars[..start].iter().collect();
    let every = match head.trim() {
        "namespace" => true,
        "use" | "use function" | "use const" => false,
        _ if chars[start] == '\\' => false,
        _ => return None,
    };
    // Сегмент перед `\` - пространство имён и в `use A\B\{C, D}`.
    let tail = chars[column..end].iter().position(|&sign| sign == '\\');
    if tail.is_none() && !every {
        return None;
    }
    let name: String = chars[start..tail.map_or(end, |tail| column + tail)]
        .iter()
        .collect();

    Some(name.trim_start_matches('\\').to_owned())
}

/// Каталог пространства имён `namespace`: по PSR-4 из `composer.json` (`autoload`
/// и `autoload-dev`) в каталогах от файла `file` до корня проекта `root`, с самым длинным
/// подходящим префиксом; без него - каталоги с именами сегментов от корня. Диск читают `read`
/// (текст файла) и `is_dir`.
pub fn namespace_dir(
    (root, file, namespace): (&Path, &Path, &str),
    read: impl Fn(&Path) -> Option<String>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let wanted = format!("{namespace}\\");
    let homes = (file.ancestors().skip(1)).take_while(|dir| dir.starts_with(root));
    let mut best: Option<(usize, PathBuf)> = None;
    for home in homes.chain([root]) {
        let Some(text) = read(&home.join("composer.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        for section in ["autoload", "autoload-dev"] {
            let Some(prefixes) = manifest[section]["psr-4"].as_object() else {
                continue;
            };
            for (prefix, bases) in prefixes {
                let Some(rest) = wanted.strip_prefix(prefix.as_str()) else {
                    continue;
                };
                if best
                    .as_ref()
                    .is_some_and(|(length, _)| *length >= prefix.len())
                {
                    continue;
                }
                let rest = rest.trim_end_matches('\\').replace('\\', "/");
                let bases = match bases {
                    serde_json::Value::Array(bases) => bases.iter().collect(),
                    base => vec![base],
                };
                let found = (bases.into_iter())
                    .filter_map(serde_json::Value::as_str)
                    .map(|base| home.join(base).join(&rest))
                    .find(|dir| is_dir(dir));
                if let Some(dir) = found {
                    best = Some((prefix.len(), dir));
                }
            }
        }
    }
    let by_path = || Some(root.join(namespace.replace('\\', "/"))).filter(|dir| is_dir(dir));

    best.map(|(_, dir)| dir).or_else(by_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_definition_naming_its_own_line_turns_to_references() {
        let file = Path::new("/a.php");
        let own = vec![(file.to_owned(), 3, 0)];
        let at = (file, 3);
        assert!(is_own_definition(&own, at, LocationKind::Definition));
        assert!(!is_own_definition(&[], at, LocationKind::Definition));
        assert!(!is_own_definition(&own, at, LocationKind::Implementation));
        assert!(!is_own_definition(
            &own,
            (file, 4),
            LocationKind::Definition
        ));
    }

    #[test]
    fn library_implementations_are_hidden_only_from_project_files() {
        let root = Path::new("/w");
        let place = |path: &str| (PathBuf::from(path), 1, 0);
        let places = vec![
            place("/w/src/A.php"),
            place("/w/vendor/x/B.php"),
            place("/lib/C.php"),
        ];
        let project = Path::new("/w/src/Contract.php");
        let library = Path::new("/w/vendor/x/Contract.php");
        assert_eq!(
            project_locations(places.clone(), project, root),
            (vec![place("/w/src/A.php")], 2)
        );
        assert_eq!(
            project_locations(places.clone(), library, root),
            (places, 0)
        );
        let foreign = vec![place("/w/node_modules/y/D.php")];
        assert_eq!(project_locations(foreign, project, root), (vec![], 1));
    }

    #[test]
    fn namespace_segment_under_cursor_is_cut_up_to_itself() {
        let line = "namespace Crm\\Bots\\Model;";
        assert_eq!(namespace_at(line, 15).as_deref(), Some("Crm\\Bots"));
        assert_eq!(namespace_at(line, 20).as_deref(), Some("Crm\\Bots\\Model"));
        // Курсор сразу за словом - то же слово.
        assert_eq!(namespace_at(line, 13).as_deref(), Some("Crm"));
        let used = "use Crm\\Bots\\Foo;";
        assert_eq!(namespace_at(used, 9).as_deref(), Some("Crm\\Bots"));
        assert_eq!(namespace_at(used, 15), None);
        assert_eq!(
            namespace_at("use A\\B\\{C, D};", 6).as_deref(),
            Some("A\\B")
        );
        let code = "$a = new \\Crm\\Bots\\Foo();";
        assert_eq!(namespace_at(code, 10).as_deref(), Some("Crm"));
        assert_eq!(namespace_at(code, 20), None);
        assert_eq!(namespace_at("$a = new Bots\\Foo();", 10), None);
        assert_eq!(namespace_at(line, 9), None);
    }

    #[test]
    fn namespace_dir_follows_psr4_of_nearest_composer_then_path() {
        let root = crate::infra::util::TempDir::new("namespaces");
        let model = root.join("app/src/Crm/Bots/Model");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(root.join("app/tests/Crm")).unwrap();
        std::fs::create_dir_all(root.join("Libs/Mail")).unwrap();
        let manifest = r#"{"autoload": {"psr-4": {"": "lib/", "Crm\\": ["none/", "src/Crm/"]}},
            "autoload-dev": {"psr-4": {"Tests\\Crm\\": "tests/Crm"}}}"#;
        std::fs::write(root.join("app/composer.json"), manifest).unwrap();
        let file = model.join("Foo.php");
        let read = |path: &Path| crate::infra::util::read_text(path).ok();
        let dir = |namespace| namespace_dir((&root, &file, namespace), read, Path::is_dir);
        assert_eq!(dir("Crm\\Bots"), Some(root.join("app/src/Crm/Bots")));
        assert_eq!(dir("Crm"), Some(root.join("app/src/Crm/")));
        assert_eq!(dir("Tests\\Crm"), Some(root.join("app/tests/Crm/")));
        assert_eq!(dir("Libs\\Mail"), Some(root.join("Libs/Mail")));
        assert_eq!(dir("Crm\\Nope"), None);
    }

    #[test]
    fn class_after_new_is_told_apart_from_words_ending_in_new() {
        assert!(after_new("$a = new Fo"));
        assert!(after_new("new \\App\\Fo"));
        assert!(after_new("(new Fo"));
        assert!(!after_new("$renew Fo"));
        assert!(!after_new("isnew Fo"));
        assert!(!after_new("$a = Fo"));
    }
}
