//! Переход к определению и реализации: вопросы языковому серверу и его ответы.

use std::{collections::HashMap, path::PathBuf, thread};

use pepe_core::{Cursor, Snapshot};
use serde_json::{Value, json};

use super::{App, DEFINING, Event, Hit, INDEXING, PROVIDING, SEARCHING, Zone, menu::FEW};
use crate::{
    lsp::{self, Server},
    syntax::Language,
};

/// Чего редактор ждёт в ответ на запрос.
enum Asked {
    /// Ответа на `initialize`: после него сервер готов к вопросам.
    Start,
    /// Мест определения, реализации или использования (метод запроса) для файла в этом
    /// состоянии текста.
    Places(PathBuf, u64, &'static str),
    /// Использований имени интерфейса, из которых отбираются его реализации; с именем метода -
    /// реализации этого метода.
    Heirs(Option<String>),
    /// Есть ли определение у слова под указателем: файл, состояние текста, строка и границы
    /// слова в символах.
    Hover(PathBuf, u64, (usize, usize, usize)),
}

/// Вопрос серверу: всё о файле и курсоре на момент нажатия.
struct Question {
    method: &'static str,
    language: Language,
    file: PathBuf,
    state: u64,
    text: Snapshot,
    /// Строка и позиция в ней в единицах UTF-16, как их ждёт сервер.
    position: (usize, usize),
    /// Слово под указателем, о котором спрашивают при зажатом Ctrl: строка и границы.
    hover: Option<(usize, usize, usize)>,
    /// Вопрос об использованиях имени интерфейса ради его реализаций: имя метода, если ищут
    /// реализации метода.
    heirs: Option<Option<String>>,
}

/// Запущенный языковой сервер и то, что редактор ему уже сообщил.
pub(super) struct Service {
    server: Server,
    /// Сервер ответил на `initialize`.
    ready: bool,
    asked: HashMap<u64, Asked>,
    /// Файлы, открытые у сервера: состояние текста, которое он знает, и номер версии.
    opened: HashMap<PathBuf, (u64, i64)>,
    /// Вопрос, заданный до готовности сервера.
    wanted: Option<Question>,
    /// Сколько работ (индексация проекта) сервер начал и не закончил: вопрос ждёт их конца,
    /// иначе сервер ответил бы по неполному индексу.
    working: usize,
}

impl App {
    /// Спрашивает у языкового сервера место определения (`textDocument/definition`),
    /// реализации (`textDocument/implementation`) или использования
    /// (`textDocument/references`) того, что стоит под курсором; ответ приходит событием
    /// `Served`. Новый вопрос отменяет прежний, на который ответа ещё нет.
    pub(super) fn define(&mut self, method: &'static str) {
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
        let command = match self.provided.get(&language.module()) {
            Some(command) if command.is_empty() => {
                return self.say(format!("у языка {} нет языкового сервера", language.id()));
            }
            Some(command) => command.clone(),
            None => {
                // Сервер ещё находится или ставится: вопрос запоминается и задаётся сам, когда
                // сервер будет готов. Подпись о подготовке уже в строке статуса.
                self.wish = Some((method, editor.buffer().path().to_owned()));

                return self.warm(language);
            }
        };
        let (buffer, cursor) = (editor.buffer(), editor.cursor());
        let before = buffer.line(cursor.line, 0..cursor.column);
        let question = Question {
            method,
            language,
            file: buffer.path().to_owned(),
            state: editor.state(),
            text: buffer.snapshot(),
            position: (cursor.line, before.encode_utf16().count()),
            hover: None,
            heirs: None,
        };
        // Сервер, который остановился, запускается заново.
        self.serve(&command, language.module());
        // Прежний вопрос, какому бы серверу он ни был задан, отменяется.
        for service in self.services.values_mut() {
            service
                .asked
                .retain(|_, asked| matches!(asked, Asked::Start));
            service.wanted = None;
        }
        let Some(service) = self.services.get_mut(&command) else {
            return;
        };
        service.wanted = Some(question);
        if service.ready {
            ask(service);
        }
        self.rest();
    }

    /// Открыт файл языка `language`: его языковой сервер готовится в фоновом потоке (находится
    /// или ставится) и запускается; команда приходит событием `Provided`. Языку без проекта,
    /// выключенному и уже готовому ничего не нужно.
    pub(super) fn warm(&mut self, language: Language) {
        let module = language.module();
        if !self.has_project() || !self.languages[module] || self.providing.contains(&module) {
            return;
        }
        if let Some(command) = self.provided.get(&module).cloned() {
            return self.serve(&command, module);
        }
        self.providing.insert(module);
        let (custom, proxy) = (self.commands[module].clone(), self.proxy.clone());
        self.begin(PROVIDING);
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Provided(module, lsp::provide(module, &custom)));
        });
    }

    /// Команда языкового сервера модуля `module` готова либо сервер не удалось поставить.
    pub(super) fn provided(&mut self, module: usize, command: Result<Option<String>, String>) {
        self.providing.remove(&module);
        if self.providing.is_empty() {
            self.busy.retain(|&work| work != PROVIDING);
        }
        match command {
            Ok(command) => {
                let command = command.unwrap_or_default();
                self.provided.insert(module, command.clone());
                self.serve(&command, module);
                // Вопрос, заданный до готовности сервера, задаётся, если тот же файл ещё показан.
                let shown = self
                    .tabs
                    .get(self.active)
                    .map(|editor| editor.buffer().path());
                if let Some((method, _)) =
                    self.wish.take_if(|(_, file)| shown == Some(file.as_path()))
                {
                    self.define(method);
                }
                self.redraw();
            }
            Err(error) => {
                self.wish = None;
                self.say(error);
            }
        }
    }

    /// Запускает языковой сервер командой `command`, если он не запущен; пустая команда -
    /// сервера у языка нет.
    fn serve(&mut self, command: &str, module: usize) {
        if command.is_empty() || self.services.contains_key(command) || !self.languages[module] {
            return;
        }
        let root = self.tree.root();
        // В окне просмотра открыт чужой код: rust-analyzer не запускает его сценарии
        // сборки и процедурные макросы.
        let options = match (module == Language::Rust.module(), &self.base) {
            (true, Some(_)) => json!({
                "cargo": {"buildScripts": {"enable": false}},
                "procMacro": {"enable": false},
                "checkOnSave": false,
            }),
            // Индекс intelephense лежит в кэше редактора: следующий запуск не индексирует
            // проект заново.
            _ if module == Language::Php.module() => match super::vcs::cache() {
                Some(cache) => {
                    json!({"storagePath": cache.join("intelephense"), "clearCache": false})
                }
                None => Value::Null,
            },
            _ => Value::Null,
        };
        log!("запуск языкового сервера: {command}");
        match Server::start(command, root, lsp::settings(module), self.proxy.clone()) {
            Ok(mut server) => {
                let id = server.request("initialize", lsp::initialize(root, options));
                let service = Service {
                    server,
                    ready: false,
                    asked: HashMap::from([(id, Asked::Start)]),
                    opened: HashMap::new(),
                    wanted: None,
                    working: 0,
                };
                self.services.insert(command.to_owned(), service);
            }
            Err(error) => self.say(error),
        }
    }

    /// Ctrl зажат, указатель двинулся или клавиша сменилась: слово под указателем проверяется
    /// у языкового сервера, и если у него есть определение, рисуется ссылкой.
    pub(super) fn point_link(&mut self) {
        let held = self.modifiers.control_key() && self.zone == Zone::Pane && !self.dragging;
        let editor = self
            .tabs
            .get(self.active)
            .filter(|_| held && self.setup.is_none());
        let word = editor
            .zip(self.pointed(self.pointer.y))
            .and_then(|(editor, cursor)| {
                let part = |sign: &char| sign.is_alphanumeric() || *sign == '_';
                let signs: Vec<char> = editor.buffer().line_chars(cursor.line).collect();
                let start = signs[..cursor.column.min(signs.len())]
                    .iter()
                    .rev()
                    .take_while(|sign| part(sign))
                    .count();
                let end = signs
                    .get(cursor.column..)?
                    .iter()
                    .take_while(|sign| part(sign))
                    .count();

                (end > 0).then_some((cursor.line, cursor.column - start, cursor.column + end))
            });
        if word.map(|word| (word.0, word.1)) == self.hovering {
            return;
        }
        self.hovering = word.map(|word| (word.0, word.1));
        if self.link.take().is_some() {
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
        let buffer = editor.buffer();
        let before = buffer.line(word.0, 0..word.1);
        let question = Question {
            method: "textDocument/definition",
            language,
            file: buffer.path().to_owned(),
            state: editor.state(),
            text: buffer.snapshot(),
            position: (word.0, before.encode_utf16().count()),
            hover: Some(word),
            heirs: None,
        };
        // Сервер, который не запущен, не готов или индексирует проект, о слове не спрашивается.
        let command = self.provided.get(&language.module());
        if let Some(service) = command.and_then(|command| self.services.get_mut(command))
            && service.ready
            && service.working == 0
        {
            send(service, question);
        }
    }

    /// Ответ языкового сервера с номером запуска `id` на запрос редактора.
    pub(super) fn served(&mut self, id: u64, message: Value) {
        let found = self
            .services
            .iter_mut()
            .find(|(_, service)| service.server.id == id);
        let Some((command, service)) = found else {
            return;
        };
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            let kind = message
                .pointer("/params/value/kind")
                .and_then(Value::as_str);
            let done = message
                .pointer("/params/value/percentage")
                .and_then(Value::as_u64);
            match (method, kind) {
                ("indexingStarted", _) | (_, Some("begin")) => service.working += 1,
                ("indexingEnded", _) | (_, Some("end")) => {
                    service.working = service.working.saturating_sub(1);
                }
                (_, Some("report")) => {}
                _ => return,
            }
            // Доля сделанного, если сервер её сообщает, идёт в подпись индексации.
            let busy = service.working > 0;
            self.indexed = done.or(self.indexed).filter(|_| busy);
            ask(service);

            return self.rest();
        }
        let number = message.get("id").and_then(Value::as_u64);
        let Some(asked) = number.and_then(|number| service.asked.remove(&number)) else {
            return;
        };
        let failure = message.get("error").map(|error| {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("без объяснения");

            format!("языковой сервер: {reason}")
        });
        match (asked, failure) {
            (Asked::Start, None) => {
                service.ready = true;
                service.server.notify("initialized", json!({}), None);
                ask(service);
            }
            (Asked::Start, Some(failure)) => {
                // Сервер, который не начал работу, останавливается: следующий вопрос
                // запустит его заново.
                let command = command.clone();
                self.services.remove(&command);
                self.rest();
                self.say(failure);
            }
            (Asked::Hover(file, state, word), failure) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                let editor = self.tabs.get(self.active);
                let same = editor.is_some_and(|editor| {
                    editor.buffer().path() == file && editor.state() == state
                });
                // Ответ о слове, с которого указатель уже ушёл, не нужен.
                let pointed =
                    self.hovering == Some((word.0, word.1)) && self.modifiers.control_key();
                let found = failure.is_none() && !places.is_empty() && same && pointed;
                self.link = found.then_some((file, word));
                self.aim();
                self.redraw();
            }
            (Asked::Heirs(method), failure) => {
                self.rest();
                let used = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                if let Some(failure) = failure {
                    return self.say(failure);
                }
                // Файлы использований читаются в фоновом потоке: итог приходит событием `Heirs`.
                let proxy = self.proxy.clone();
                self.begin(SEARCHING);
                thread::spawn(move || {
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Heirs(heirs(used, method.as_deref())));
                });
            }
            (Asked::Places(file, state, method), failure) => {
                self.rest();
                // Ответ о файле, с которого ушли или который с тех пор правили, отбрасывается.
                let editor = self.tabs.get(self.active);
                if editor
                    .is_none_or(|editor| editor.buffer().path() != file || editor.state() != state)
                {
                    return;
                }
                match failure {
                    Some(failure) => self.say(failure),
                    None => {
                        let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                        // Слово - само определение: переходить некуда, поэтому показываются
                        // его использования.
                        let cursor = self.tabs[self.active].cursor().line;
                        let own = places
                            .iter()
                            .all(|(place, line, _)| *place == file && *line == cursor);
                        // Сервер, который не ищет реализации сам, отвечает пусто: тогда их
                        // ищет редактор.
                        let heirless = places.is_empty() && method == "textDocument/implementation";
                        match (own && method == "textDocument/definition", heirless) {
                            (true, _) => self.define("textDocument/references"),
                            (_, true) => self.heirs(),
                            _ => self.arrive(places),
                        }
                    }
                }
            }
        }
    }

    /// Ищет реализации интерфейса или его метода под курсором без помощи сервера: спрашивает
    /// использования имени интерфейса и отбирает из них объявления классов.
    fn heirs(&mut self) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let (buffer, cursor) = (editor.buffer(), editor.cursor());
        let marks = self.contracts.get(buffer.path());
        let mark = marks.and_then(|marks| marks.iter().find(|mark| mark.0 == cursor.line).copied());
        let (Some((line, column, owner_line, owner_column)), Some(language)) =
            (mark, self.language(self.active))
        else {
            return self.say("ничего не найдено".into());
        };
        // Имя метода, если знак стоит у метода, а не у самого интерфейса.
        let word: String = buffer
            .line_chars(line)
            .skip(column)
            .take_while(|sign| sign.is_alphanumeric() || *sign == '_')
            .collect();
        let method = ((line, column) != (owner_line, owner_column)).then_some(word);
        let before = buffer.line(owner_line, 0..owner_column);
        let question = Question {
            method: "textDocument/references",
            language,
            file: buffer.path().to_owned(),
            state: editor.state(),
            text: buffer.snapshot(),
            position: (owner_line, before.encode_utf16().count()),
            hover: None,
            heirs: Some(method),
        };
        let command = self.provided.get(&language.module());
        if let Some(service) = command.and_then(|command| self.services.get_mut(command)) {
            send(service, question);
        }
        self.rest();
    }

    /// Места из ответа сервера: к единственному курсор переходит сразу, из нескольких выбирают
    /// во всплывающем списке у курсора, а много мест встаёт списком в панель файлов.
    // ponytail: позиция в строке от сервера - в единицах UTF-16, а берётся как число символов;
    // расходится, если левее на строке есть знаки вне основной плоскости (эмодзи).
    pub(super) fn arrive(&mut self, mut places: Vec<(PathBuf, usize, usize)>) {
        let cursor = |line, column| Cursor { line, column };
        // Точка у знака нужна только всплывающему списку этого ответа.
        let at = self
            .menu_at
            .take()
            .filter(|_| places.len() > 1 && places.len() <= FEW);
        self.menu_at = at;
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        if self.tabs.get(self.active).is_some_and(constructs) {
            places.truncate(1);
        }
        match places.as_slice() {
            [] => self.say("ничего не найдено".into()),
            [(file, line, column)] => self.go(file.clone(), Some(cursor(*line, *column))),
            few if few.len() <= FEW => {
                let root = self.tree.root().to_owned();
                let named = places.into_iter().map(|(file, line, column)| {
                    let name = file.strip_prefix(&root).unwrap_or(&file).display();

                    (format!("{name}:{}", line + 1), file, cursor(line, column))
                });
                let named = named.collect();
                self.choose_place(named);
            }
            _ => {
                let root = self.tree.root().to_owned();
                let hits = places.into_iter().map(|(file, line, column)| Hit {
                    label: format!(
                        "{}:{}",
                        file.strip_prefix(&root).unwrap_or(&file).display(),
                        line + 1
                    ),
                    place: Some(cursor(line, column)),
                    path: file,
                });
                let hits = hits.collect();
                self.dismiss();
                self.offer(hits);
                self.focus(true);
            }
        }
        self.redraw();
    }

    /// Языковой сервер с номером запуска `id` завершился: следующий вопрос запустит его заново.
    pub(super) fn stopped(&mut self, id: u64) {
        let before = self.services.len();
        self.services.retain(|_, service| service.server.id != id);
        if self.services.len() != before {
            self.rest();
            self.say("языковой сервер остановился".into());
        }
    }

    /// Останавливает серверы, которые не нужны ни одному из включённых языков `languages`.
    pub(super) fn retire(&mut self, languages: &[bool]) {
        let provided = &self.provided;
        self.services.retain(|command, _| {
            provided
                .iter()
                .any(|(&module, kept)| languages[module] && kept == command)
        });
        self.rest();
    }

    /// Останавливает серверы языков, файлов которых не осталось во вкладках: следующий открытый
    /// файл языка запустит сервер заново.
    pub(super) fn idle(&mut self) {
        let open = (0..self.tabs.len()).filter_map(|index| self.language(index));
        let needed: Vec<&String> = open
            .filter_map(|language| self.provided.get(&language.module()))
            .collect();
        self.services.retain(|command, _| needed.contains(&command));
        self.rest();
    }

    /// Вкладка файла закрыта или файл переименован: серверы забывают свой текст файла
    /// и читают его с диска, вопрос о нём отменяется.
    pub(super) fn shut(&mut self, file: &std::path::Path) {
        for service in self.services.values_mut() {
            if service.opened.remove(file).is_some() {
                let document = json!({"textDocument": {"uri": lsp::uri(file)}});
                service
                    .server
                    .notify("textDocument/didClose", document, None);
            }
            service.wanted.take_if(|question| question.file == file);
        }
        self.rest();
    }

    /// Подпись в строке статуса о серверах: идёт индексация проекта либо вопрос ждёт ответа.
    fn rest(&mut self) {
        let waiting = |service: &Service| {
            let places = |asked| matches!(asked, &Asked::Places(..) | &Asked::Heirs(_));

            service.wanted.is_some() || service.asked.values().any(places)
        };
        self.busy
            .retain(|&work| work != DEFINING && work != INDEXING);
        if self.services.values().any(|service| service.working > 0) {
            self.busy.push(INDEXING);
        } else if self.services.values().any(waiting) {
            self.busy.push(DEFINING);
        }
        self.redraw();
    }
}

/// Реализации из мест `used`, где встречается имя интерфейса: строки объявления класса
/// с этим именем (`implements`, `extends`, `impl`), а с именем метода `method` - объявления
/// этого метода в тех же файлах. Читает файлы: вызывается из фонового потока.
fn heirs(used: Vec<(PathBuf, usize, usize)>, method: Option<&str>) -> Vec<(PathBuf, usize, usize)> {
    let mut found = Vec::new();
    for (file, line, column) in used {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        // Список интерфейсов бывает разбит на строки: слово ищется и строкой-двумя выше.
        let declares = lines[line.saturating_sub(2)..=line.min(lines.len().saturating_sub(1))]
            .iter()
            .any(|line| {
                ["implements", "extends"]
                    .iter()
                    .any(|word| line.contains(word))
                    || line.trim_start().starts_with("impl")
            });
        if !declares || lines.is_empty() {
            continue;
        }
        let Some(method) = method else {
            found.push((file, line, column));
            continue;
        };
        let forms = [
            format!("function {method}("),
            format!("fn {method}("),
            format!("fn {method}<"),
        ];
        let declared = lines.iter().enumerate().find_map(|(row, line)| {
            let at = forms
                .iter()
                .find_map(|form| Some(line.find(form.as_str())? + form.len() - method.len() - 1))?;

            Some((row, line[..at].chars().count()))
        });
        found.extend(declared.map(|(row, column)| (file, row, column)));
    }
    found.sort();
    found.dedup();

    found
}

/// Стоит ли курсор на имени класса после `new`, возможно с пространством имён перед именем.
fn constructs(editor: &pepe_core::Editor) -> bool {
    let cursor = editor.cursor();
    let before = editor.buffer().line(cursor.line, 0..cursor.column);
    let name = |sign: char| sign.is_alphanumeric() || sign == '_' || sign == '\\';

    before.trim_end_matches(name).trim_end().ends_with("new")
}

/// Отправляет готовому серверу отложенный вопрос, когда он закончил индексацию.
fn ask(service: &mut Service) {
    if service.working > 0 {
        return;
    }
    if let Some(question) = service.wanted.take() {
        send(service, question);
    }
}

/// Отправляет серверу вопрос: сначала текст файла, если сервер его не знает или знает другой.
fn send(service: &mut Service, question: Question) {
    let (address, state) = (lsp::uri(&question.file), question.state);
    match service.opened.get(&question.file).copied() {
        // Состояние 0 у текста, который не правили с открытия: оно одно и то же до и после
        // того, как файл перечитан с диска.
        // Вопрос о слове под указателем идёт часто: ради него неправленый текст не шлётся.
        Some((known, _)) if known == state && (state != 0 || question.hover.is_some()) => {}
        Some((_, version)) => {
            service
                .opened
                .insert(question.file.clone(), (state, version + 1));
            let document = json!({"uri": address, "version": version + 1});
            let params = json!({"textDocument": document, "contentChanges": [{"text": ""}]});
            let text = Some((question.text, "/params/contentChanges/0/text"));
            service
                .server
                .notify("textDocument/didChange", params, text);
        }
        None => {
            service.opened.insert(question.file.clone(), (state, 1));
            let language = question.language.id();
            let document =
                json!({"uri": address, "languageId": language, "version": 1, "text": ""});
            let text = Some((question.text, "/params/textDocument/text"));
            service.server.notify(
                "textDocument/didOpen",
                json!({"textDocument": document}),
                text,
            );
        }
    }
    let (line, character) = question.position;
    let position = json!({"line": line, "character": character});
    // `context` читает только запрос использований: само определение в их список не входит.
    let context = json!({"includeDeclaration": false});
    let params =
        json!({"textDocument": {"uri": address}, "position": position, "context": context});
    let id = service.server.request(question.method, params);
    let asked = match (question.hover, question.heirs) {
        (Some(word), _) => Asked::Hover(question.file, state, word),
        (None, Some(method)) => Asked::Heirs(method),
        (None, None) => Asked::Places(question.file, state, question.method),
    };
    service.asked.insert(id, asked);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heirs_are_the_classes_that_name_the_interface_and_their_methods() {
        let dir = std::env::temp_dir().join(format!("pepe-heirs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, text: &str| {
            let file = dir.join(name);
            std::fs::write(&file, text).unwrap();

            file
        };
        let heir = write(
            "A.php",
            "<?php\nclass A implements\n    Имя,\n    Other\n{\n    public function go(): void {}\n}\n",
        );
        let user = write("B.php", "<?php\nfunction f(Имя $x) { $x->go(); }\n");
        let used = vec![
            (heir.clone(), 2, 4),
            (user, 1, 11),
            (dir.join("gone.php"), 0, 0),
        ];

        assert_eq!(heirs(used.clone(), None), [(heir.clone(), 2, 4)]);
        assert_eq!(heirs(used, Some("go")), [(heir, 5, 20)]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
