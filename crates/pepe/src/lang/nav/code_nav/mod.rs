//! Переходы по коду: вопросы языковому серверу о местах определения, реализации,
//! использования, о слове под указателем, о родителях и наследниках классов, и ответы
//! на них. Сами серверы ведёт `language_servers`.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use crate::lsp::language_servers::Places;
use crate::text::{Text, t};

pub(crate) mod hierarchy;
#[cfg(test)]
mod links;
pub(crate) mod marks;

pub(crate) use hierarchy::Step;

/// Ответ перехода, которому некуда вести.
pub(crate) const NOTHING: &str = t(Text::NothingFound);
/// Сколько держится подсказка о переходе.
pub(crate) const TOLD: std::time::Duration = std::time::Duration::from_millis(1500);
/// На сколько пикселей окна может сдвинуться указатель, не гася подсказку о переходе.
pub(crate) const JITTER: f64 = 4.0;

/// Ответ на вопрос об определении называет только строку `line` файла `file` под курсором:
/// слово - само определение, переходить некуда, и спрашиваются его использования. Пустой
/// ответ - не определение: он даёт "ничего не найдено".
pub(crate) fn is_own_definition(
    places: &[(PathBuf, usize, usize)],
    (file, line): (&Path, usize),
    method: Places,
) -> bool {
    method == Places::Definition
        && !places.is_empty()
        && (places.iter()).all(|(place, at, _)| place == file && *at == line)
}

/// Реализации, найденные из файла проекта `from`: места в файлах чужих библиотек
/// (`pepe_core::is_outside_project`) отсеиваются, второе - сколько отсеяно. Из файла библиотеки
/// остаётся всё.
pub(crate) fn own_places(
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
pub(super) fn after_new(before: &str) -> bool {
    let name = |sign: char| pepe_core::is_word(sign) || sign == '\\';
    let head = before.trim_end_matches(name).trim_end().strip_suffix("new");

    head.is_some_and(|head| !head.ends_with(|sign: char| pepe_core::is_word(sign) || sign == '$'))
}

/// Пространство имён PHP до сегмента под символом `column` строки `line` включительно, без `\`
/// в начале: в `namespace` - любой сегмент, в `use` и в полном имени с `\` в начале - кроме
/// последнего, это имя класса.
pub(crate) fn namespace_at(line: &str, column: usize) -> Option<String> {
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
/// подходящим префиксом; без него - каталоги с именами сегментов от корня.
pub(crate) fn namespace_dir(root: &Path, file: &Path, namespace: &str) -> Option<PathBuf> {
    let wanted = format!("{namespace}\\");
    let homes = (file.ancestors().skip(1)).take_while(|dir| dir.starts_with(root));
    let mut best: Option<(usize, PathBuf)> = None;
    for home in homes.chain([root]) {
        let Ok(text) = crate::infra::util::read_text(&home.join("composer.json")) else {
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
                    .find(|dir| dir.is_dir());
                if let Some(dir) = found {
                    best = Some((prefix.len(), dir));
                }
            }
        }
    }
    let by_path = || Some(root.join(namespace.replace('\\', "/"))).filter(|dir| dir.is_dir());

    best.map(|(_, dir)| dir).or_else(by_path)
}

/// Подсказка о переходе у курсора: текст, до каких пор она держится, и первое место указателя
/// в окне после её появления.
#[derive(Debug)]
pub(crate) struct NavHint {
    pub(crate) text: Cow<'static, str>,
    pub(crate) until: std::time::Instant,
    pub(crate) from: Option<(f64, f64)>,
}

/// Место ссылки: файл, строка и границы слова.
pub(crate) type LinkPlace = (PathBuf, (usize, usize, usize));

impl crate::lang::nav::Nav {
    /// Подсказка о переходе гаснет; `true` - была видна.
    pub(crate) fn hide_nav_hint(&mut self) -> bool {
        self.defs.nav_hint.take().is_some()
    }

    /// Видимая подсказка о переходе.
    pub(crate) fn nav_hint(&self) -> Option<&NavHint> {
        self.defs.nav_hint.as_ref()
    }

    /// Ответ о слове `word` файла `file` под указателем с Ctrl: оно становится ссылкой, если
    /// `found` (определение есть, текст тот же), а указатель с него не ушёл и Ctrl не отпущен
    /// (слово под Ctrl то же).
    pub(crate) fn ctrl_answered(&mut self, place: LinkPlace, found: bool) {
        let word = place.1;
        let pointed = self.defs.hovering == Some((word.0, word.1));
        self.defs.link = (found && pointed).then_some(place);
    }

    /// Под указателем с Ctrl ссылка `address` в тексте на месте `place`; `true` - ссылка сменилась.
    pub(crate) fn point_url(&mut self, place: LinkPlace, address: String) -> bool {
        self.defs.hovering = None;
        if self.defs.link.as_ref() == Some(&place) {
            return false;
        }
        (self.defs.link, self.defs.url) = (Some(place), Some(address));

        true
    }

    /// Под указателем не ссылка в тексте: прежняя гаснет; `true` - она была.
    pub(crate) fn drop_url(&mut self) -> bool {
        if self.defs.url.take().is_none() {
            return false;
        }
        self.defs.link = None;

        true
    }

    /// Под указателем с Ctrl слово `word` (строка и начало); `None` - о нём уже спрашивали,
    /// иначе погасла ли прежняя ссылка.
    pub(crate) fn point_word(&mut self, word: Option<(usize, usize)>) -> Option<bool> {
        if word == self.defs.hovering {
            return None;
        }
        self.defs.hovering = word;

        Some(self.defs.link.take().is_some())
    }
}

/// Переходы к определениям: ссылка под указателем с Ctrl, родители и наследники классов,
/// место списка мест.
#[derive(Debug, Default)]
pub(crate) struct Definitions {
    /// Иерархия типов от сервера: по ней у методов встают знаки.
    pub(crate) hierarchy: hierarchy::Hierarchy,
    /// Слово-ссылка: файл, строка и границы слова, у которого сервер нашёл определение.
    pub(crate) link: Option<(PathBuf, (usize, usize, usize))>,
    /// Слово под указателем при зажатом Ctrl, о котором уже спросили: строка и начало.
    pub(crate) hovering: Option<(usize, usize)>,
    /// Адрес ссылки под указателем при зажатом Ctrl: `link` - её место.
    pub(crate) url: Option<String>,
    pub(crate) nav_hint: Option<NavHint>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
    use crate::lang::nav::msg::NavMsg;
    use pepe_core::Cursor;

    #[test]
    fn only_a_definition_naming_its_own_line_turns_to_references() {
        let file = Path::new("/a.php");
        let own = vec![(file.to_owned(), 3, 0)];
        let at = (file, 3);
        assert!(is_own_definition(&own, at, Places::Definition));
        assert!(!is_own_definition(&[], at, Places::Definition));
        assert!(!is_own_definition(&own, at, Places::Implementation));
        assert!(!is_own_definition(&own, (file, 4), Places::Definition));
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
            own_places(places.clone(), project, root),
            (vec![place("/w/src/A.php")], 2)
        );
        assert_eq!(own_places(places.clone(), library, root), (places, 0));
        let foreign = vec![place("/w/node_modules/y/D.php")];
        assert_eq!(own_places(foreign, project, root), (vec![], 1));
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
        let dir = |namespace| namespace_dir(&root, &file, namespace);
        assert_eq!(dir("Crm\\Bots"), Some(root.join("app/src/Crm/Bots")));
        assert_eq!(dir("Crm"), Some(root.join("app/src/Crm/")));
        assert_eq!(dir("Tests\\Crm"), Some(root.join("app/tests/Crm/")));
        assert_eq!(dir("Libs\\Mail"), Some(root.join("Libs/Mail")));
        assert_eq!(dir("Crm\\Nope"), None);
    }

    fn nav(app: &App) -> &crate::lang::nav::Nav {
        crate::app::component::Has::part(&app.parts)
    }

    /// Вкладка PHP с текстом `text` в проекте - её каталоге - и курсором на символе `column`
    /// второй строки.
    fn php_tab(text: &str, column: usize) -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", text);
        let root = app.parts.texts[&app.parts.panes[0]]
            .buffer()
            .path()
            .parent()
            .unwrap()
            .to_owned();
        crate::app::tests::open_project(&mut app, root);
        crate::app::tests::opened(&mut app, 0);
        let cursor = Cursor { line: 1, column };
        let command = pepe_core::Command::Place {
            cursor,
            select: false,
        };
        app.send(TextsMsg::Apply {
            on: On::Shown,
            command,
            scroll: ScrollAfter::Stay,
        });

        app
    }

    #[test]
    fn missing_namespace_dir_leaves_tree_and_tells_at_cursor() {
        let mut app = php_tab("<?php\nnamespace Nope\\Here;\n", 11);
        app.send(NavMsg::FollowLink);
        assert!(
            crate::app::tests::files(&app).tree().nodes().is_empty()
                && crate::app::tests::files(&app).tree().selected().is_none()
        );
        assert!(
            crate::app::tests::files(&app).pending().0.is_empty()
                && crate::app::tests::files(&app).pending().1.is_none()
        );
        assert_eq!(
            nav(&app)
                .defs
                .nav_hint
                .as_ref()
                .map(|told| told.text.as_ref()),
            Some(NOTHING)
        );
        // Подсказка держится до срока и гаснет сама.
        let now = std::time::Instant::now();
        app.deadlines(now);
        let due = crate::app::Component::next_deadline(nav(&app)).map(|(at, _)| at);
        assert!(due.is_some() && nav(&app).defs.nav_hint.is_some());
        app.deadlines(now + TOLD * 2);
        assert!(nav(&app).defs.nav_hint.is_none());
    }

    #[test]
    fn tip_goes_out_on_pointer_move_beyond_jitter() {
        let mut app = php_tab("<?php\nnamespace Nope;\n", 11);
        app.send(NavMsg::FollowLink);
        let pointer = |x: f64| {
            let (at, pointed, held) = ((x, 10.0), None, false);

            crate::lang::nav::msg::NavMsg::Pointer { at, pointed, held }
        };
        // Отсчёт - от первой точки указателя после появления подсказки.
        app.send(pointer(100.0));
        app.send(pointer(100.0 + JITTER / 2.0));
        assert!(nav(&app).defs.nav_hint.is_some());
        app.send(pointer(100.0 + JITTER * 2.0));
        assert!(nav(&app).defs.nav_hint.is_none());
    }

    #[test]
    fn found_namespace_dir_is_shown_in_tree() {
        let mut app = php_tab("<?php\nnamespace Crm\\Bots\\Model;\n", 15);
        let root = crate::app::tests::files(&app).tree().root().to_owned();
        std::fs::create_dir_all(root.join("Crm/Bots/Model")).unwrap();
        app.send(crate::layout::msg::LayoutMsg::FlipPanel);
        assert_eq!(crate::app::tests::split(&app).panel, 0.0);
        app.send(NavMsg::FollowLink);
        let bots = root.join("Crm/Bots");
        let panel = crate::app::tests::split(&app).panel;
        assert!(panel > 0.0 && nav(&app).defs.nav_hint.is_none());
        assert_eq!(
            crate::app::tests::files(&app).pending().1,
            Some(bots.as_path())
        );
        // Строка выбрана и видна выбранной без фокуса панели до первой клавиши в дереве.
        let found = crate::app::tests::files(&app).found();
        assert!(!app.parts.panes.browsing() && found == Some(bots.as_path()));
        let step = pepe_ui::keys::Act::ListUp;
        app.send(crate::files::msg::FilesMsg::Step(step));
        assert!(crate::app::tests::files(&app).found().is_none());
        assert!(
            crate::app::tests::files(&app).pending().0.contains(&bots)
                && crate::app::tests::files(&app)
                    .pending()
                    .0
                    .contains(&root.join("Crm"))
        );
        assert!(
            !crate::app::tests::files(&app)
                .pending()
                .0
                .contains(&root.join("Crm/Bots/Model"))
        );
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
