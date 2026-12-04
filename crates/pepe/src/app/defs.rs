//! Переходы по коду: вопросы языковому серверу о местах определения, реализации,
//! использования, о слове под указателем, символах проекта и интерфейсах классов, и ответы
//! на них. Сами серверы ведёт `servers`.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;
use serde_json::{Value, json};

use super::{
    App, Event, Zone,
    servers::{Asked, Kind, Places, Question, Spot, ask, send},
};
use crate::{lsp, syntax::Language};

/// Файл интерфейса и объявленные в нём методы.
pub type Parent = (PathBuf, Methods);
/// Методы, объявленные в файле интерфейса: имя, строка и символ имени.
pub type Methods = Arc<Vec<(String, usize, usize)>>;

impl App {
    /// Спрашивает у языкового сервера место определения, реализации или использования того,
    /// что стоит под курсором; ответ приходит событием `Served`. Новый вопрос отменяет прежний,
    /// на который ответа ещё нет. Список нескольких мест встаёт у точки `at`, без неё - у курсора.
    pub(super) fn define(&mut self, method: Places, at: Spot) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let language = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported());
        let Some(language) = language else {
            let why = "нет включённого модуля языка, файл не текст или больше 1 МБ";

            return self.say(format!("языковой сервер не спрошен: {why}"));
        };
        self.lsp.held.remove(&language.module());
        let command = match self.lsp.provided.get(&language.module()) {
            Some(command) if command.is_empty() => {
                return self.say(format!("у языка {} нет языкового сервера", language.id()));
            }
            Some(command) => command.clone(),
            None => {
                // Сервер ещё находится или ставится: вопрос запоминается и задаётся сам, когда
                // сервер будет готов. Подпись о подготовке уже в строке статуса.
                self.lsp.wish = Some((method, at, editor.buffer().path().to_owned()));

                return self.warm(language);
            }
        };
        let question = Question::at(editor, language, Kind::Places(method, at), editor.cursor());
        // Сервер, который остановился, запускается заново.
        self.serve(&command, language.module());
        // Прежний вопрос о местах, какому бы серверу он ни был задан, отменяется; остальные
        // ожидаемые ответы (токены, интерфейсы, подсказки) остаются.
        self.cancel(|asked| matches!(asked, Asked::Places(..)));
        for service in self.lsp.services.values_mut() {
            service.wanted = None;
        }
        let Some(service) = self.lsp.services.get_mut(&command) else {
            return;
        };
        service.wanted = Some(question);
        if service.ready {
            ask(service);
        }
        self.rest();
    }

    /// Набранное в открытой строке поиска символа, о котором сервер не мог ответить, пока не
    /// был готов, спрашивается снова.
    pub(super) fn reask_symbols(&mut self) {
        if self.find.asking(&[super::Ask::Symbol]) {
            self.ask_symbols();
        }
    }

    /// Спрашивает у языкового сервера символы проекта (`workspace/symbol`) по набранному
    /// в строке ввода; ответ встаёт списком в панель. Сервер - языка показанного файла, а без
    /// него - первый запущенный по вкладкам и порядку модулей.
    pub(super) fn ask_symbols(&mut self) {
        let Some(query) = (self.find.prompt.as_ref()).map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        if query.chars().count() < 2 {
            return self.offer(Vec::new());
        }
        // Языки показанной вкладки, затем остальных вкладок по порядку, затем все по порядку
        // модулей: сервер выбирается одинаково от вопроса к вопросу.
        let tabs = std::iter::once(self.active).chain(0..self.tabs.len());
        let open = (tabs.filter(|&index| index < self.tabs.len()))
            .filter_map(|index| self.language(index))
            .map(Language::module);
        let command = (open.chain(0..Language::MODULES.len()))
            .filter_map(|module| self.lsp.provided.get(&module))
            .find(|command| self.lsp.services.contains_key(*command))
            .cloned();
        let Some(service) = command.and_then(|command| self.lsp.services.get_mut(&command)) else {
            return self.say("языковой сервер не запущен: откройте файл языка".into());
        };
        if !service.ready {
            return;
        }
        service.cancel(|asked| matches!(asked, Asked::Symbols(_)));
        let id = service
            .server
            .request("workspace/symbol", json!({"query": query}));
        service.asked.insert(id, Asked::Symbols(query));
    }

    /// Спрашивает у языкового сервера подсказку о месте `cursor` показанного файла
    /// (`textDocument/hover`); ответ приходит событием `Served`. Сервер, который не готов или
    /// ещё сканирует проект, не спрашивается.
    pub(super) fn ask_info(&mut self, word: super::info::Word) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let Some(language) = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let Some(service) = self.lsp.ready(language, true) else {
            return;
        };
        service.cancel(|asked| matches!(asked, Asked::Info(..)));
        let cursor = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Info(word), cursor);
        send(service, question);
    }

    /// Спрашивает у языкового сервера варианты дополнения в месте курсора; ответ приходит
    /// событием `Served`. Прежний вопрос о дополнении забывается. `false` - сервер не готов
    /// ответить: не запущен или не начал работу. Индексация вопросу не мешает: PHPantom
    /// отвечает и во время полной индексации проекта, а она идёт минутами.
    pub(super) fn ask_completion(&mut self) -> bool {
        let Some(editor) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(language) = self.language(self.active) else {
            return false;
        };
        let Some(service) = self.lsp.ready(language, false) else {
            return false;
        };
        service.cancel(|asked| matches!(asked, Asked::Complete(..)));
        let question = Question::at(editor, language, Kind::Complete, editor.cursor());
        send(service, question);

        true
    }

    /// Ctrl зажат, указатель двинулся или клавиша сменилась: слово под указателем проверяется
    /// у языкового сервера, и если у него есть определение, рисуется ссылкой.
    pub(super) fn point_link(&mut self) {
        let held = self.mouse.modifiers.control_key()
            && self.mouse.zone == Zone::Pane
            && !self.mouse.dragging
            && !self.grepping();
        let editor = self
            .tabs
            .get(self.active)
            .filter(|_| held && self.setup.shown.is_none());
        let word = editor.and_then(|editor| {
            let cursor = self.pointed(self.mouse.at.y)?;
            let (start, end) = editor.buffer().word_at(cursor.line, cursor.column)?;

            Some((cursor.line, start, end))
        });
        if word.map(|word| (word.0, word.1)) == self.defs.hovering {
            return;
        }
        self.defs.hovering = word.map(|word| (word.0, word.1));
        if self.defs.link.take().is_some() {
            self.aim();
            self.redraw();
        }
        let (Some(word), Some(editor)) = (word, self.tabs.get(self.active)) else {
            return;
        };
        let Some(language) = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let at = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Question::at(editor, language, Kind::Hover(word), at);
        self.cancel(|asked| matches!(asked, Asked::Hover(..)));
        // Сервер, который не запущен, не готов или индексирует проект, о слове не спрашивается.
        if let Some(service) = self.lsp.ready(language, true) {
            send(service, question);
        }
    }

    /// Узнаёт у языкового сервера, где объявлены интерфейсы, названные классами файла `path`:
    /// по ним у методов, реализующих метод интерфейса, встаёт знак перехода к нему. Об
    /// интерфейсе спрашивается один раз; сервер, который не готов, спросят позже.
    pub(super) fn resolve(&mut self, path: &Path) {
        self.raise(path);
        let heirs = self.known.get(path).map(|parsed| &parsed.heirs);
        let (Some(index), Some(heirs)) = (self.tab_of(path), heirs) else {
            return;
        };
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let Some(service) = self.lsp.ready(language, true) else {
            return;
        };
        if !editor.buffer().is_supported() {
            return;
        }
        let mut asked = Vec::new();
        for heir in heirs {
            let (line, column, interface) = (
                &heir.interface.line,
                &heir.interface.column,
                &heir.interface_name,
            );
            let key = (path.to_owned(), interface.clone());
            if self.defs.parents.contains_key(&key) || asked.contains(interface) {
                continue;
            }
            asked.push(interface.clone());
            let at = Cursor {
                line: *line,
                column: *column,
            };
            let question = Question::at(editor, language, Kind::Parent(interface.clone()), at);
            send(service, question);
        }
        for interface in asked {
            self.defs.parents.insert((path.to_owned(), interface), None);
        }
    }

    /// Пересчитывает знаки перехода к методу интерфейса у методов файла `path` по тому, что
    /// известно об интерфейсах его классов.
    pub(super) fn raise(&mut self, path: &Path) {
        let heirs = (self.known.get(path))
            .map(|parsed| parsed.heirs.as_slice())
            .unwrap_or_default();
        let ups = heirs.iter().filter_map(|heir| {
            let (line, method, interface) =
                (&heir.method.line, &heir.method_name, &heir.interface_name);
            let (target, methods) = self
                .defs
                .parents
                .get(&(path.to_owned(), interface.clone()))?
                .as_ref()?;
            let (_, row, column) = methods.iter().find(|(name, ..)| name == method)?;

            Some(super::text::Up {
                line: *line,
                file: target.clone(),
                at: Cursor {
                    line: *row,
                    column: *column,
                },
            })
        });
        let ups: Vec<_> = ups.collect();
        let parsed = self.known.entry(path.to_owned()).or_default();
        let mut lines: Vec<usize> = ups.iter().map(|up| up.line).collect();
        lines.sort_unstable();
        parsed.up_lines = std::sync::Arc::new(lines);
        parsed.ups = ups;
        self.redraw();
    }

    /// Ответ о слове под указателем при зажатом Ctrl: `found` - определение есть. Слово
    /// становится ссылкой, если указатель с него не ушёл, а текст с тех пор не правили.
    pub(super) fn answered_hover(
        &mut self,
        file: PathBuf,
        revision: u64,
        word: (usize, usize, usize),
        found: bool,
    ) {
        let editor = self.tabs.get(self.active);
        let same = editor.is_some_and(|editor| {
            editor.buffer().path() == file && editor.buffer().revision() == revision
        });
        // Ответ о слове, с которого указатель уже ушёл, не нужен.
        let pointed =
            self.defs.hovering == Some((word.0, word.1)) && self.mouse.modifiers.control_key();
        self.defs.link = (found && same && pointed).then_some((file, word));
        self.aim();
        self.redraw();
    }

    /// Символы проекта по части имени `query`: список в окошке, если его ещё ждут.
    pub(super) fn answered_symbols(&mut self, query: &str, result: &Value) {
        let asked = (self.find.prompt.as_ref()).is_some_and(|prompt| {
            prompt.ask == super::prompt::Ask::Symbol && prompt.field.text == query
        });
        if !asked {
            return;
        }
        let root = self.tree.root().to_owned();
        let hits = symbols(result).into_iter().map(|(name, path, place)| {
            let shown = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();

            super::Hit::symbol(name, shown, path, place)
        });
        self.offer(hits.collect());
        self.redraw();
    }

    /// Место интерфейса `interface`, названного в файле `file`: его методы читаются в фоне,
    /// итог приходит событием `Parented`.
    pub(super) fn answered_parent(
        &mut self,
        file: PathBuf,
        interface: String,
        places: Vec<(PathBuf, usize, usize)>,
    ) {
        let Some((target, ..)) = places.into_iter().next() else {
            return;
        };
        if self.tab_of(&file).is_none() {
            return;
        }
        // Файл интерфейса, уже разобранный для другого класса, с диска не читается.
        if let Some(methods) = self.defs.declared.get(&target) {
            let parent = (target, Arc::clone(methods));

            return self.parented(file, interface, parent);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let methods = Language::of(&target)
                .zip(std::fs::read(&target).ok())
                .map(|(language, text)| crate::syntax::declared(language, &text));
            let parent = (target, Arc::new(methods.unwrap_or_default()));
            Event::Parented(file, interface, parent)
        });
    }

    /// Файлы `paths` изменились: методы, прочитанные из них как из файлов интерфейсов,
    /// забываются, а классы, ссылавшиеся на них, спрашивают о своих интерфейсах заново.
    pub(super) fn forget_declared<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let stale: HashSet<&Path> = (paths.into_iter())
            .filter(|path| self.defs.declared.remove(*path).is_some())
            .collect();
        if stale.is_empty() {
            return;
        }
        let mut files = HashSet::new();
        self.defs.parents.retain(|(file, _), parent| {
            let gone =
                (parent.as_ref()).is_some_and(|(target, _)| stale.contains(target.as_path()));
            if gone {
                files.insert(file.clone());
            }

            !gone
        });
        for file in files {
            self.resolve(&file);
        }
    }

    /// Методы интерфейса `interface`, названного в файле `file`, прочитаны.
    pub(super) fn parented(&mut self, file: PathBuf, interface: String, parent: Parent) {
        (self.defs.declared).insert(parent.0.clone(), Arc::clone(&parent.1));
        // Вкладку закрыли, пока файл интерфейса читался.
        if self.tab_of(&file).is_none() {
            return;
        }
        self.defs
            .parents
            .insert((file.clone(), interface), Some(parent));
        self.raise(&file);
    }

    /// Ответ о местах определения, реализации или использования для файла `file` с номером
    /// текста `revision`, список - у точки `at`. Ответ о файле, с которого ушли или который
    /// правили, отбрасывается.
    pub(super) fn answered_places(
        &mut self,
        (file, revision): (PathBuf, u64),
        method: Places,
        at: Spot,
        answer: Result<Vec<(PathBuf, usize, usize)>, String>,
    ) {
        self.rest();
        let editor = self.tabs.get(self.active);
        if editor.is_none_or(|editor| {
            editor.buffer().path() != file || editor.buffer().revision() != revision
        }) {
            return;
        }
        let places = match answer {
            Ok(places) => places,
            Err(failure) => return self.say(failure),
        };
        let cursor = self.tabs[self.active].cursor().line;
        match is_own_definition(&places, (&file, cursor), method) {
            true => self.define(Places::References, at),
            false => self.arrive(places, at),
        }
    }

    /// Места из ответа сервера: к единственному курсор переходит сразу, из нескольких выбирают
    /// во всплывающем списке у курсора; длинный список листается.
    fn arrive(&mut self, mut places: Vec<(PathBuf, usize, usize)>, at: Spot) {
        let cursor = |line, column| Cursor { line, column };
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        if self.tabs.get(self.active).is_some_and(constructs) {
            places.truncate(1);
        }
        match places.as_slice() {
            [] => self.say("ничего не найдено".into()),
            [(file, line, column)] => self.go_served(file.clone(), cursor(*line, *column)),
            _ => {
                let root = self.tree.root().to_owned();
                let named = places.into_iter().map(|(file, line, column)| {
                    let name = file.strip_prefix(&root).unwrap_or(&file).display();

                    (format!("{name}:{}", line + 1), file, cursor(line, column))
                });
                let named = named.collect();
                self.choose_place(named, at);
            }
        }
        self.redraw();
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

/// Символы из ответа на `workspace/symbol`: короткое имя с владельцем и видом, файл и место.
/// Сначала те, чьё короткое имя короче: точное совпадение выше длинных имён с той же частью.
fn symbols(result: &Value) -> Vec<(String, PathBuf, Cursor)> {
    let kind = |number: u64| match number {
        5 => "класс",
        6 => "метод",
        7 => "свойство",
        8 => "поле",
        9 => "конструктор",
        10 => "перечисление",
        11 => "интерфейс",
        12 => "функция",
        13 => "переменная",
        14 => "константа",
        22 => "значение",
        23 => "структура",
        _ => "",
    };
    let list = result.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut found: Vec<(String, PathBuf, Cursor)> = list
        .iter()
        .filter_map(|symbol| {
            let name = symbol.get("name")?.as_str()?;
            let place = lsp::locations(symbol.get("location")?).into_iter().next()?;
            // Полное имя PHPantom - пространство имён, класс и член через `::`.
            let short = name.rsplit(['\\', ':']).next().unwrap_or(name);
            let owner = name
                .rsplit_once("::")
                .map(|(owner, _)| owner.rsplit('\\').next().unwrap_or(owner));
            let what = kind(symbol.get("kind").and_then(Value::as_u64).unwrap_or(0));
            let label = match owner {
                Some(owner) => format!("{short}  {owner}  {what}"),
                None => format!("{short}  {what}"),
            };

            Some((
                label,
                place.0,
                Cursor {
                    line: place.1,
                    column: place.2,
                },
            ))
        })
        .collect();
    found.sort_by_key(|(label, ..)| label.split_whitespace().next().map_or(0, str::len));

    found
}

/// Стоит ли курсор на имени класса после `new`, возможно с пространством имён перед именем.
fn constructs(editor: &pepe_core::Editor) -> bool {
    let cursor = editor.cursor();

    after_new(&editor.buffer().line(cursor.line, 0..cursor.column))
}

/// Кончается ли `before` словом `new` и именем класса после него.
fn after_new(before: &str) -> bool {
    let name = |sign: char| pepe_core::is_word(sign) || sign == '\\';
    let head = before.trim_end_matches(name).trim_end().strip_suffix("new");

    head.is_some_and(|head| !head.ends_with(|sign: char| pepe_core::is_word(sign) || sign == '$'))
}

/// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
#[derive(Default)]
pub(super) struct Defs {
    /// Что известно об интерфейсе, названном в файле: файл интерфейса и объявленные в нём
    /// методы (имя, строка, символ). `None` - вопрос серверу задан, ответа ещё нет.
    pub(super) parents: HashMap<(PathBuf, String), Option<Parent>>,
    /// Методы, объявленные в файле интерфейса: файл читается один раз на все классы.
    pub(super) declared: HashMap<PathBuf, Methods>,
    /// Слово-ссылка: файл, строка и границы слова, у которого сервер нашёл определение.
    pub(super) link: Option<(PathBuf, (usize, usize, usize))>,
    /// Слово под указателем при зажатом Ctrl, о котором уже спросили: строка и начало.
    pub(super) hovering: Option<(usize, usize)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_of_a_closed_tab_is_only_cached() {
        let (mut app, _events) = crate::app::tests::with_tab("open.php", "<?php\n");
        let closed = PathBuf::from("/p/closed.php");
        let parent = (PathBuf::from("/p/Contract.php"), Arc::new(Vec::new()));
        app.parented(closed.clone(), "Contract".into(), parent);
        assert!(app.defs.declared.contains_key(Path::new("/p/Contract.php")));
        assert!(app.defs.parents.is_empty() && !app.known.contains_key(&closed));
    }

    #[test]
    fn changed_interface_file_takes_its_methods_away() {
        let (mut app, _events) = crate::app::tests::with_tab("class.php", "<?php\n");
        let file = app.tabs[0].buffer().path().to_owned();
        let place = |line| crate::syntax::Place { line, column: 0 };
        app.known.entry(file.clone()).or_default().heirs = vec![crate::syntax::Heir {
            method: place(3),
            method_name: "run".into(),
            interface: place(1),
            interface_name: "Contract".into(),
        }];
        let contract = PathBuf::from("/p/Contract.php");
        let methods = Arc::new(vec![("run".to_owned(), 7, 4)]);
        app.parented(file.clone(), "Contract".into(), (contract.clone(), methods));
        assert_eq!(app.known[&file].ups.len(), 1);
        app.forget_declared([Path::new("/p/Other.php")]);
        assert_eq!(app.known[&file].ups.len(), 1);
        app.forget_declared([contract.as_path()]);
        assert!(app.known[&file].ups.is_empty() && app.defs.declared.is_empty());
        assert!(app.defs.parents.is_empty());
    }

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
    fn class_after_new_is_told_apart_from_words_ending_in_new() {
        assert!(after_new("$a = new Fo"));
        assert!(after_new("new \\App\\Fo"));
        assert!(after_new("(new Fo"));
        assert!(!after_new("$renew Fo"));
        assert!(!after_new("isnew Fo"));
        assert!(!after_new("$a = Fo"));
    }

    #[test]
    fn workspace_symbols_get_short_names_and_owners() {
        let answer = json!([
            {"name": "Crm\\Service\\BotsService::VALIDATION_ERRORS_TYPE", "kind": 14,
             "location": {"uri": "file:///p/Bots.php", "range": {"start": {"line": 52, "character": 18}, "end": {"line": 52, "character": 18}}}},
            {"name": "Crm\\Service\\BotsService", "kind": 5,
             "location": {"uri": "file:///p/Bots.php", "range": {"start": {"line": 3, "character": 6}, "end": {"line": 3, "character": 6}}}},
        ]);
        let found = symbols(&answer);
        assert_eq!(found[0].0, "BotsService  класс");
        assert_eq!(found[1].0, "VALIDATION_ERRORS_TYPE  BotsService  константа");
        assert_eq!(
            found[1].2,
            Cursor {
                line: 52,
                column: 18
            }
        );
    }
}
