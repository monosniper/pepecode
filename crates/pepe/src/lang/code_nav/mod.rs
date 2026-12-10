//! Переходы по коду: вопросы языковому серверу о местах определения, реализации,
//! использования, о слове под указателем, о родителях и наследниках классов, и ответы
//! на них. Сами серверы ведёт `language_servers`.

use std::{
    borrow::Cow,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use crate::text::{Phrase, Text, t};
use crate::{
    app::App,
    lsp::language_servers::{Kind, PendingRequest, Places, Question, Spot, send},
};

mod heirs;
mod links;
mod marks;
mod parents;

/// Ответ перехода, которому некуда вести.
const NOTHING: &str = t(Text::NothingFound);
/// Сколько держится подсказка о переходе.
const TOLD: std::time::Duration = std::time::Duration::from_millis(1500);
/// На сколько пикселей окна может сдвинуться указатель, не гася подсказку о переходе.
const JITTER: f64 = 4.0;

/// Куда ведёт ссылка кадра: страница браузера, место имени кода в тексте докблока или
/// никуда (имени в тексте блока нет).
#[derive(Debug, PartialEq)]
pub(crate) enum LinkTarget {
    Page(String),
    Code(Cursor),
    Lost,
}

/// Файл родителя (интерфейса или класса) или наследника и что в нём объявлено.
pub type Declared = (PathBuf, Outline);
/// Что объявлено в файле родителя или наследника: методы и родитель класса.
pub type Outline = Arc<crate::lang::syntax::Outline>;

impl App {
    /// Короткая подсказка о переходе у курсора показанной вкладки (у места Ctrl+щелчка курсор
    /// уже там); гаснет сама через `TOLD`, от движения указателя, нажатия или колеса.
    pub(crate) fn nav_tip(&mut self, text: impl Into<Cow<'static, str>>) {
        self.lang.defs.nav_hint = Some(NavHint {
            text: text.into(),
            until: std::time::Instant::now() + TOLD,
            from: self.mouse.window(),
        });
        self.redraw();
    }

    /// Подсказка о переходе гаснет.
    pub(crate) fn hide_nav_hint(&mut self) {
        if self.lang.defs.nav_hint.take().is_some() {
            self.redraw();
        }
    }

    /// Указатель сдвинулся: подсказка о переходе гаснет, если он ушёл от места, где она
    /// появилась, дальше дрожания руки.
    pub(crate) fn hide_nav_hint_if_moved(&mut self) {
        let at = self.mouse.window();
        let moved = (self.lang.defs.nav_hint.as_ref())
            .is_some_and(|told| (told.from.x - at.x).hypot(told.from.y - at.y) > JITTER);
        if moved {
            self.hide_nav_hint();
        }
    }

    /// Срок подсказки о переходе: вышедший гасит её, иначе - когда проснуться ради неё.
    pub(crate) fn told_due(&mut self, now: std::time::Instant) -> Option<std::time::Instant> {
        let until = self.lang.defs.nav_hint.as_ref()?.until;
        if until > now {
            return Some(until);
        }
        self.hide_nav_hint();

        None
    }

    /// Подсказка о переходе для кадра: текст и место у курсора показанной вкладки.
    pub(crate) fn told_at(&mut self) -> Option<(Cow<'static, str>, (f64, f64))> {
        let text = self.lang.defs.nav_hint.as_ref()?.text.clone();
        let cursor = self.tabs.shown()?.cursor();

        Some((text, self.spot(cursor)?))
    }

    pub(crate) fn define(&mut self, method: Places, at: Spot) {
        if let Some(cursor) = self
            .tabs
            .get(self.tabs.active())
            .map(pepe_core::Editor::cursor)
        {
            self.define_at(method, at, cursor);
        }
    }

    /// Спрашивает у языкового сервера места определения, реализации или использования того,
    /// что стоит в месте `from` показанного файла; курсор остаётся на своём месте.
    pub(crate) fn define_at(&mut self, method: Places, at: Spot, from: Cursor) {
        let Some(editor) = self.tabs.get(self.tabs.active()) else {
            return;
        };
        let language = self
            .language(self.tabs.active())
            .filter(|_| editor.buffer().is_supported());
        let Some(language) = language else {
            let why = t(Text::NoLanguageForFile);

            return self.show_notice(Phrase::ServerNotAsked(&why).to_string());
        };
        self.lsp.allow_start(language.module());
        let command = match self.lsp.server_command(language.module()) {
            Some(command) if command.is_empty() => {
                return self.show_notice(Phrase::NoServerFor(&language.id()).to_string());
            }
            Some(command) => command.clone(),
            None => {
                // Сервер ещё находится или ставится: вопрос запоминается и задаётся сам, когда
                // сервер будет готов. Подпись о подготовке уже в строке статуса.
                let buffer = editor.buffer();
                let file = (buffer.path().to_owned(), buffer.revision());
                self.lsp.defer_places((method, at, from, file));

                return self.prepare_server(language);
            }
        };
        let question = Question::at(editor, language, Kind::Places(method, at, from), from);
        // Сервер, который остановился, запускается заново.
        self.serve(&command, language.module());
        // Прежний вопрос о местах, какому бы серверу он ни был задан, отменяется; остальные
        // ожидаемые ответы (токены, интерфейсы, подсказки) остаются.
        self.lsp
            .cancel(|asked| matches!(asked, PendingRequest::Places(..)));
        self.lsp.want(&command, question);
        self.rest();
    }

    /// Спрашивает у языкового сервера подсказку о месте `cursor` показанного файла
    /// (`textDocument/hover`); ответ приходит событием `Reply`. Сервер, который не готов или
    /// ещё сканирует проект, не спрашивается.
    pub(crate) fn ask_info(&mut self, word: crate::lang::hover::WordSpan) {
        let Some(editor) = self.tabs.get(self.tabs.active()) else {
            return;
        };
        let Some(language) = self
            .language(self.tabs.active())
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let Some(service) = self.lsp.ready(language, true) else {
            return;
        };
        service.cancel(|asked| matches!(asked, PendingRequest::Info(..)));
        let cursor = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Info(word), cursor);
        send(service, question, Some(editor.buffer()));
    }

    /// Спрашивает у языкового сервера варианты дополнения в месте курсора; ответ приходит
    /// событием `Reply`. Прежний вопрос о дополнении забывается. `false` - сервер не готов
    /// ответить: не запущен или не начал работу. Индексация вопросу не мешает: PHPantom
    /// отвечает и во время полной индексации проекта, а она идёт минутами.
    pub(crate) fn ask_completion(&mut self) -> bool {
        let Some(editor) = self.tabs.get(self.tabs.active()) else {
            return false;
        };
        let Some(language) = self.language(self.tabs.active()) else {
            return false;
        };
        let Some(service) = self.lsp.ready(language, false) else {
            return false;
        };
        service.cancel(|asked| matches!(asked, PendingRequest::Complete(..)));
        let question = Question::at(editor, language, Kind::Complete, editor.cursor());
        send(service, question, Some(editor.buffer()));

        true
    }

    /// Ответ о слове под указателем при зажатом Ctrl: `found` - определение есть. Слово
    /// становится ссылкой, если указатель с него не ушёл, а текст с тех пор не правили.
    pub(crate) fn answered_hover(
        &mut self,
        file: PathBuf,
        revision: u64,
        word: (usize, usize, usize),
        found: bool,
    ) {
        let editor = self.tabs.shown();
        let same = editor.is_some_and(|editor| {
            editor.buffer().path() == file && editor.buffer().revision() == revision
        });
        // Ответ о слове, с которого указатель уже ушёл, не нужен.
        let pointed = self.lang.defs.hovering == Some((word.0, word.1))
            && self.mouse.modifiers().control_key();
        self.lang.defs.link = (found && same && pointed).then_some((file, word));
        self.update_cursor_icon();
        self.redraw();
    }

    /// Ответ на вопрос `question` о местах определения, реализации или использования места
    /// `from` файла `file` с номером текста `revision`, список - у точки `at`. Ответ о файле,
    /// с которого ушли или который правили, отбрасывается; второй ответ на тот же вопрос
    /// только обновляет открытый им список.
    pub(crate) fn answered_places(
        &mut self,
        (file, revision, question): (PathBuf, u64, u64),
        (method, at, from): (Places, Spot, Cursor),
        answer: Result<Vec<(PathBuf, usize, usize)>, String>,
    ) {
        self.rest();
        let editor = self.tabs.shown();
        if editor.is_none_or(|editor| {
            editor.buffer().path() != file || editor.buffer().revision() != revision
        }) {
            return;
        }
        let again = std::mem::replace(&mut self.lang.defs.answered, question) == question;
        let mut places = match answer {
            Ok(places) => places,
            Err(failure) => return self.fail(failure),
        };
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        if self
            .tabs
            .shown()
            .is_some_and(|editor| constructs(editor, from))
        {
            places.truncate(1);
        }
        let (places, hidden) = match method {
            Places::Implementation => own_places(places, &file, self.files.tree().root()),
            _ => (places, 0),
        };
        let cursor = |(file, line, column)| (file, Cursor { line, column });
        if again {
            return self.refresh_places(places.into_iter().map(cursor).collect(), question);
        }
        if places.is_empty() && hidden > 0 {
            return self.nav_tip(Phrase::OnlyInLibraries(hidden).to_string());
        }
        match is_own_definition(&places, (&file, from.line), method) {
            true => self.define_at(Places::References, at, from),
            false => {
                match places.as_slice() {
                    [] => self.nav_tip(NOTHING),
                    [(file, line, column)] => {
                        let place = Cursor {
                            line: *line,
                            column: *column,
                        };
                        self.go_served(file.clone(), place);
                    }
                    _ => {
                        let places = places.into_iter().map(cursor).collect();
                        let name = self.word_at(from);
                        self.choose_place(places, (method, name, question), at);
                    }
                }
                self.redraw();
            }
        }
    }
}

impl App {
    /// Слово в месте `cursor` показанной вкладки: имя, о местах которого спрашивали.
    fn word_at(&self, cursor: Cursor) -> String {
        let Some(editor) = self.tabs.shown() else {
            return String::new();
        };
        let buffer = editor.buffer();
        let word = (buffer.word_at(cursor.line, cursor.column))
            .or_else(|| buffer.word_at(cursor.line, cursor.column.checked_sub(1)?));
        match word {
            Some((from, to)) => buffer.line(cursor.line, from..to).into_owned(),
            None => String::new(),
        }
    }
}

/// Ответ на вопрос об определении называет только строку `line` файла `file` под курсором:
/// слово - само определение, переходить некуда, и спрашиваются его использования. Пустой
/// ответ - не определение: он даёт "ничего не найдено".
fn is_own_definition(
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
fn own_places(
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

/// Стоит ли курсор на имени класса после `new`, возможно с пространством имён перед именем.
fn constructs(editor: &pepe_core::Editor, cursor: Cursor) -> bool {
    after_new(&editor.buffer().line(cursor.line, 0..cursor.column))
}

/// Кончается ли `before` словом `new` и именем класса после него.
fn after_new(before: &str) -> bool {
    let name = |sign: char| pepe_core::is_word(sign) || sign == '\\';
    let head = before.trim_end_matches(name).trim_end().strip_suffix("new");

    head.is_some_and(|head| !head.ends_with(|sign: char| pepe_core::is_word(sign) || sign == '$'))
}

/// Пространство имён PHP до сегмента под символом `column` строки `line` включительно, без `\`
/// в начале: в `namespace` - любой сегмент, в `use` и в полном имени с `\` в начале - кроме
/// последнего, это имя класса.
fn namespace_at(line: &str, column: usize) -> Option<String> {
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
fn namespace_dir(root: &Path, file: &Path, namespace: &str) -> Option<PathBuf> {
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

/// Подсказка о переходе у курсора: текст, до каких пор она держится, и место указателя в окне,
/// когда она появилась.
pub(crate) struct NavHint {
    pub(crate) text: Cow<'static, str>,
    pub(crate) until: std::time::Instant,
    pub(crate) from: winit::dpi::PhysicalPosition<f64>,
}

/// Переходы к определениям: ссылка под указателем с Ctrl, родители и наследники классов,
/// место списка мест.
#[derive(Default)]
pub(crate) struct Definitions {
    /// Что известно о родителе (интерфейсе или классе), названном в файле: файл родителя и
    /// что в нём объявлено. Файл - вкладка или файл класса-родителя, у которого спросили его
    /// родителя. `None` - вопрос серверу задан, ответа ещё нет.
    pub(crate) parents: HashMap<(PathBuf, String), Option<Declared>>,
    /// Наследники класса файла вкладки (имя класса), кроме библиотек: файлы и что в них
    /// объявлено. `None` - вопрос серверу задан, ответа ещё нет.
    pub(crate) heirs: HashMap<(PathBuf, String), Option<Vec<Declared>>>,
    /// Что объявлено в файлах родителей и наследников: файл читается один раз на все классы.
    pub(crate) declared: HashMap<PathBuf, Outline>,
    /// Слово-ссылка: файл, строка и границы слова, у которого сервер нашёл определение.
    pub(crate) link: Option<(PathBuf, (usize, usize, usize))>,
    /// Слово под указателем при зажатом Ctrl, о котором уже спросили: строка и начало.
    pub(crate) hovering: Option<(usize, usize)>,
    /// Адрес ссылки под указателем при зажатом Ctrl: `link` - её место.
    pub(crate) url: Option<String>,
    pub(crate) nav_hint: Option<NavHint>,
    /// Последний вопрос о местах, ответ на который показан.
    pub(crate) answered: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Вкладка PHP с текстом `text` в проекте - её каталоге - и курсором на символе `column`
    /// второй строки.
    fn php_tab(text: &str, column: usize) -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", text);
        let root = app.tabs[0].buffer().path().parent().unwrap().to_owned();
        app.files.open_project(root);
        let cursor = Cursor { line: 1, column };
        app.tabs[0].apply(pepe_core::Command::Place {
            cursor,
            select: false,
        });

        app
    }

    #[test]
    fn missing_namespace_dir_leaves_tree_and_tells_at_cursor() {
        let mut app = php_tab("<?php\nnamespace Nope\\Here;\n", 11);
        app.follow_link();
        assert!(app.files.tree().nodes().is_empty() && app.files.tree().selected().is_none());
        assert!(app.files.pending().0.is_empty() && app.files.pending().1.is_none());
        assert_eq!(
            app.lang
                .defs
                .nav_hint
                .as_ref()
                .map(|told| told.text.as_ref()),
            Some(NOTHING)
        );
        // Подсказка держится до срока и гаснет сама.
        let now = std::time::Instant::now();
        assert!(app.told_due(now).is_some() && app.lang.defs.nav_hint.is_some());
        assert_eq!(app.told_due(now + TOLD * 2), None);
        assert!(app.lang.defs.nav_hint.is_none());
    }

    #[test]
    fn tip_goes_out_on_pointer_move_beyond_jitter() {
        let mut app = php_tab("<?php\nnamespace Nope;\n", 11);
        app.follow_link();
        let at = app.mouse.window();
        app.mouse
            .moved_to(winit::dpi::PhysicalPosition::new(at.x + JITTER / 2.0, at.y));
        app.hide_nav_hint_if_moved();
        assert!(app.lang.defs.nav_hint.is_some());
        let at = app.mouse.window();
        app.mouse
            .moved_to(winit::dpi::PhysicalPosition::new(at.x + JITTER * 2.0, at.y));
        app.hide_nav_hint_if_moved();
        assert!(app.lang.defs.nav_hint.is_none());
    }

    #[test]
    fn found_namespace_dir_is_shown_in_tree() {
        let mut app = php_tab("<?php\nnamespace Crm\\Bots\\Model;\n", 15);
        let root = app.files.tree().root().to_owned();
        std::fs::create_dir_all(root.join("Crm/Bots/Model")).unwrap();
        app.split.panel = 0.0;
        app.follow_link();
        let bots = root.join("Crm/Bots");
        assert!(app.split.panel > 0.0 && app.lang.defs.nav_hint.is_none());
        assert_eq!(app.files.pending().1, Some(bots.as_path()));
        // Строка выбрана и видна выбранной без фокуса панели, пока клавиши не уйдут к дереву.
        assert!(!app.files.browsing() && app.files.found() == Some(bots.as_path()));
        app.focus(true);
        assert!(app.files.found().is_none());
        assert!(
            app.files.pending().0.contains(&bots)
                && app.files.pending().0.contains(&root.join("Crm"))
        );
        assert!(!app.files.pending().0.contains(&root.join("Crm/Bots/Model")));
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
