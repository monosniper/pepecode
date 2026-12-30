//! Переходы по коду: толкует ответ сервера о местах, находит каталог пространства имён PHP. В
//! модулях - иерархия типов, значки у методов по ней, строки мест, символы проекта
//! и ссылки.

use std::path::{Path, PathBuf};

use crate::lsp::LocationKind;
use pepe_ui::{project_files::is_outside_project, text::UiText};

pub mod declarations;
pub mod hierarchy;
pub mod links;
pub mod locations;
pub mod method_icons;
pub mod symbols;

/// Ответ перехода, которому некуда вести.
pub const NOTHING_FOUND: UiText = UiText::NothingFound;
/// Сколько держится подсказка о переходе.
pub const HINT_DURATION: std::time::Duration = std::time::Duration::from_millis(1500);
/// На сколько пикселей окна может сдвинуться указатель, не гася подсказку о переходе.
pub const HINT_POINTER_SLACK: f64 = 4.0;

/// Назвал ли сервер определением только строку `line` файла `file`, на которой стоит курсор. Тогда
/// слово под курсором - само определение: переходить некуда, и вместо него спрашиваются
/// использования. Пустой ответ сюда не относится: он даёт "ничего не найдено".
pub fn is_own_definition(
    locations: &[(PathBuf, usize, usize)],
    (file, line): (&Path, usize),
    method: LocationKind,
) -> bool {
    method == LocationKind::Definition
        && !locations.is_empty()
        && (locations.iter()).all(|(location_file, location_line, _)| {
            location_file == file && *location_line == line
        })
}

/// Отсеивает из реализаций, найденных из файла проекта `origin`, места в файлах чужих библиотек
/// (`is_outside_project`); второе число - сколько отсеяно. Если `origin` сам лежит
/// в библиотеке, остаются все места.
pub fn project_locations(
    locations: Vec<(PathBuf, usize, usize)>,
    origin: &Path,
    root: &Path,
) -> (Vec<(PathBuf, usize, usize)>, usize) {
    if is_outside_project(origin, root) {
        return (locations, 0);
    }
    let total_count = locations.len();
    let project_locations: Vec<_> = (locations.into_iter())
        .filter(|(location_file, ..)| !is_outside_project(location_file, root))
        .collect();
    let hidden_count = total_count - project_locations.len();

    (project_locations, hidden_count)
}

/// Кончается ли `line_before_caret` (текст строки перед курсором) словом `new` и именем класса
/// после него, возможно с пространством имён перед именем.
pub fn is_after_new(line_before_caret: &str) -> bool {
    let is_name_char = |sign: char| pepe_core::is_word(sign) || sign == '\\';
    let before_keyword = line_before_caret
        .trim_end_matches(is_name_char)
        .trim_end()
        .strip_suffix("new");

    before_keyword.is_some_and(|before_keyword| {
        !before_keyword.ends_with(|sign: char| pepe_core::is_word(sign) || sign == '$')
    })
}

/// Пространство имён PHP до сегмента под символом `column` строки `line` включительно, без `\`
/// в начале: в `namespace` - любой сегмент, в `use` и в полном имени с `\` в начале - кроме
/// последнего, это имя класса.
pub fn namespace_at(line: &str, column: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let is_word_at = |index: usize| {
        chars
            .get(index)
            .is_some_and(|&sign| pepe_core::is_word(sign))
    };
    let column = match is_word_at(column) {
        true => column,
        false => column.checked_sub(1).filter(|&index| is_word_at(index))?,
    };
    let is_name_char = |sign: &char| pepe_core::is_word(*sign) || *sign == '\\';
    let start = (chars[..column].iter())
        .rposition(|sign| !is_name_char(sign))
        .map_or(0, |index| index + 1);
    let end = (chars[column..].iter())
        .position(|sign| !is_name_char(sign))
        .map_or(chars.len(), |index| column + index);
    let before_name: String = chars[..start].iter().collect();
    let is_declaration = match before_name.trim() {
        "namespace" => true,
        "use" | "use function" | "use const" => false,
        _ if chars[start] == '\\' => false,
        _ => return None,
    };
    // Сегмент перед `\` - пространство имён и в `use A\B\{C, D}`.
    let next_separator = chars[column..end].iter().position(|&sign| sign == '\\');
    if next_separator.is_none() && !is_declaration {
        return None;
    }
    let name: String = chars
        [start..next_separator.map_or(end, |next_separator| column + next_separator)]
        .iter()
        .collect();

    Some(name.trim_start_matches('\\').to_owned())
}

/// Каталог пространства имён `namespace`. Ищется по PSR-4 (`autoload` и `autoload-dev`)
/// в `composer.json` каталогов от файла `file` до корня проекта `root`; из подходящих префиксов
/// берётся самый длинный. Если ни один не подошёл, путь складывается из имён сегментов от корня.
/// К диску обращаются только `read` (текст файла) и `is_dir`.
pub fn namespace_dir(
    (root, file, namespace): (&Path, &Path, &str),
    read: impl Fn(&Path) -> Option<String>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let namespace_prefix = format!("{namespace}\\");
    let manifest_directories =
        (file.ancestors().skip(1)).take_while(|directory| directory.starts_with(root));
    let mut longest_match: Option<(usize, PathBuf)> = None;
    for manifest_directory in manifest_directories.chain([root]) {
        let Some(text) = read(&manifest_directory.join("composer.json")) else {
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
                let Some(rest) = namespace_prefix.strip_prefix(prefix.as_str()) else {
                    continue;
                };
                if longest_match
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
                let existing_directory = (bases.into_iter())
                    .filter_map(serde_json::Value::as_str)
                    .map(|base| manifest_directory.join(base).join(&rest))
                    .find(|directory| is_dir(directory));
                if let Some(directory) = existing_directory {
                    longest_match = Some((prefix.len(), directory));
                }
            }
        }
    }
    let directory_by_path =
        || Some(root.join(namespace.replace('\\', "/"))).filter(|directory| is_dir(directory));

    longest_match
        .map(|(_, directory)| directory)
        .or_else(directory_by_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_definition_naming_its_own_line_turns_to_references() {
        let file = Path::new("/a.php");
        let own_locations = vec![(file.to_owned(), 3, 0)];
        let file_line = (file, 3);
        assert!(is_own_definition(
            &own_locations,
            file_line,
            LocationKind::Definition
        ));
        assert!(!is_own_definition(&[], file_line, LocationKind::Definition));
        assert!(!is_own_definition(
            &own_locations,
            file_line,
            LocationKind::Implementation
        ));
        assert!(!is_own_definition(
            &own_locations,
            (file, 4),
            LocationKind::Definition
        ));
    }

    #[test]
    fn library_implementations_are_hidden_only_from_project_files() {
        let root = Path::new("/w");
        let location = |path: &str| (PathBuf::from(path), 1, 0);
        let locations = vec![
            location("/w/src/A.php"),
            location("/w/vendor/x/B.php"),
            location("/lib/C.php"),
        ];
        let project_file = Path::new("/w/src/Contract.php");
        let library_file = Path::new("/w/vendor/x/Contract.php");
        assert_eq!(
            project_locations(locations.clone(), project_file, root),
            (vec![location("/w/src/A.php")], 2)
        );
        assert_eq!(
            project_locations(locations.clone(), library_file, root),
            (locations, 0)
        );
        let library_locations = vec![location("/w/node_modules/y/D.php")];
        assert_eq!(
            project_locations(library_locations, project_file, root),
            (vec![], 1)
        );
    }

    #[test]
    fn namespace_segment_under_cursor_is_cut_up_to_itself() {
        let declaration = "namespace Crm\\Bots\\Model;";
        assert_eq!(namespace_at(declaration, 15).as_deref(), Some("Crm\\Bots"));
        assert_eq!(
            namespace_at(declaration, 20).as_deref(),
            Some("Crm\\Bots\\Model")
        );
        // Курсор сразу за словом - то же слово.
        assert_eq!(namespace_at(declaration, 13).as_deref(), Some("Crm"));
        let import = "use Crm\\Bots\\Foo;";
        assert_eq!(namespace_at(import, 9).as_deref(), Some("Crm\\Bots"));
        assert_eq!(namespace_at(import, 15), None);
        assert_eq!(
            namespace_at("use A\\B\\{C, D};", 6).as_deref(),
            Some("A\\B")
        );
        let expression = "$a = new \\Crm\\Bots\\Foo();";
        assert_eq!(namespace_at(expression, 10).as_deref(), Some("Crm"));
        assert_eq!(namespace_at(expression, 20), None);
        assert_eq!(namespace_at("$a = new Bots\\Foo();", 10), None);
        assert_eq!(namespace_at(declaration, 9), None);
    }

    #[test]
    fn namespace_dir_follows_psr4_of_nearest_composer_then_path() {
        let root = crate::infra::util::TempDir::new("namespaces");
        let model_directory = root.join("app/src/Crm/Bots/Model");
        std::fs::create_dir_all(&model_directory).unwrap();
        std::fs::create_dir_all(root.join("app/tests/Crm")).unwrap();
        std::fs::create_dir_all(root.join("Libs/Mail")).unwrap();
        let manifest = r#"{"autoload": {"psr-4": {"": "lib/", "Crm\\": ["none/", "src/Crm/"]}},
            "autoload-dev": {"psr-4": {"Tests\\Crm\\": "tests/Crm"}}}"#;
        std::fs::write(root.join("app/composer.json"), manifest).unwrap();
        let file = model_directory.join("Foo.php");
        let read = |path: &Path| crate::infra::util::read_text(path).ok();
        let directory = |namespace| namespace_dir((&root, &file, namespace), read, Path::is_dir);
        assert_eq!(directory("Crm\\Bots"), Some(root.join("app/src/Crm/Bots")));
        assert_eq!(directory("Crm"), Some(root.join("app/src/Crm/")));
        assert_eq!(directory("Tests\\Crm"), Some(root.join("app/tests/Crm/")));
        assert_eq!(directory("Libs\\Mail"), Some(root.join("Libs/Mail")));
        assert_eq!(directory("Crm\\Nope"), None);
    }

    #[test]
    fn class_after_new_is_told_apart_from_words_ending_in_new() {
        assert!(is_after_new("$a = new Fo"));
        assert!(is_after_new("new \\App\\Fo"));
        assert!(is_after_new("(new Fo"));
        assert!(!is_after_new("$renew Fo"));
        assert!(!is_after_new("isnew Fo"));
        assert!(!is_after_new("$a = Fo"));
    }
}
