//! Переход к определению и реализации: вопросы языковому серверу и его ответы.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    thread,
};

use pepe_core::{Cursor, Snapshot};
use serde_json::{Value, json};

use super::{App, DEFINING, Event, INDEXING, PROVIDING, REFERENCING, Zone};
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
    /// Определения интерфейса, названного в файле: файл и имя интерфейса.
    Parent(PathBuf, String),
    /// Есть ли определение у слова под указателем: файл, состояние текста, строка и границы
    /// слова в символах.
    Hover(PathBuf, u64, (usize, usize, usize)),
    /// Вариантов дополнения для файла в этом состоянии текста.
    Complete(PathBuf, u64),
    /// Подсказки о слове под указателем в файле.
    Info(PathBuf),
    /// Семантических токенов файла в этом состоянии текста.
    Tokens(PathBuf, u64),
    /// Символов проекта по части имени.
    Symbols(String),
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
    /// Имя интерфейса, файл которого ищут ради знаков у методов класса.
    parent: Option<String>,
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
    /// Сколько работ (индексация проекта) сервер начал и не закончил.
    working: usize,
    /// Класс цвета каждого вида семантических токенов сервера; пусто - сервер их не даёт.
    legend: Vec<Option<crate::syntax::Class>>,
    /// Первая работа сервера закончена. Вопросы ждут только её: это быстрый скан классов,
    /// без которого ответ был бы по неполному индексу. Следующая работа PHPantom - полная
    /// индексация ради поиска использований - идёт минутами, и вопросы её не ждут.
    scanned: bool,
}

impl Service {
    /// Вопросы к серверу пока придержаны: он ещё не закончил первый скан проекта.
    fn scanning(&self) -> bool {
        self.working > 0 && !self.scanned
    }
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
            state: editor.buffer().revision(),
            text: buffer.snapshot(),
            position: (cursor.line, before.encode_utf16().count()),
            hover: None,
            parent: None,
        };
        // Сервер, который остановился, запускается заново.
        self.serve(&command, language.module());
        // Прежний вопрос о местах, какому бы серверу он ни был задан, отменяется; остальные
        // ожидаемые ответы (токены, интерфейсы, подсказки) остаются.
        for service in self.services.values_mut() {
            let stale: Vec<u64> = (service.asked.iter())
                .filter(|(_, asked)| matches!(asked, Asked::Places(..)))
                .map(|(id, _)| *id)
                .collect();
            for id in stale {
                service.asked.remove(&id);
                service
                    .server
                    .notify("$/cancelRequest", json!({"id": id}), None);
            }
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

    /// Спрашивает у языкового сервера варианты дополнения в месте курсора; ответ приходит
    /// событием `Served`. Прежний вопрос о дополнении забывается. `false` - сервер не готов
    /// ответить: не запущен или не начал работу. Индексация вопросу не мешает: PHPantom
    /// отвечает и во время полной индексации проекта, а она идёт минутами.
    /// Спрашивает у языкового сервера символы проекта (`workspace/symbol`) по набранному
    /// в строке ввода; ответ встаёт списком в панель. Сервер - языка показанного файла, а без
    /// него - любой запущенный.
    pub(super) fn ask_symbols(&mut self) {
        let Some(query) = (self.prompt.as_ref()).map(|prompt| prompt.text.clone()) else {
            return;
        };
        if query.chars().count() < 2 {
            return self.offer(Vec::new());
        }
        let own = (0..self.tabs.len())
            .contains(&self.active)
            .then(|| self.language(self.active))
            .flatten()
            .and_then(|language| self.provided.get(&language.module()).cloned());
        let command = own
            .filter(|command| self.services.contains_key(command))
            .or_else(|| self.services.keys().next().cloned());
        let Some(service) = command.and_then(|command| self.services.get_mut(&command)) else {
            return self.say("языковой сервер не запущен: откройте файл языка".into());
        };
        if !service.ready {
            return;
        }
        service
            .asked
            .retain(|_, asked| !matches!(asked, Asked::Symbols(_)));
        let id = service
            .server
            .request("workspace/symbol", json!({"query": query}));
        service.asked.insert(id, Asked::Symbols(query));
    }

    /// Спрашивает у языкового сервера подсказку о месте `cursor` показанного файла
    /// (`textDocument/hover`); ответ приходит событием `Served`. Сервер, который не готов или
    /// ещё сканирует проект, не спрашивается.
    pub(super) fn ask_info(&mut self, cursor: Cursor) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let Some(language) = self
            .language(self.active)
            .filter(|_| editor.buffer().is_supported())
        else {
            return;
        };
        let command = self.provided.get(&language.module());
        let Some(service) = command.and_then(|command| self.services.get_mut(command)) else {
            return;
        };
        if !service.ready || service.scanning() {
            return;
        }
        service
            .asked
            .retain(|_, asked| !matches!(asked, Asked::Info(..)));
        let buffer = editor.buffer();
        let before = buffer.line(cursor.line, 0..cursor.column);
        let question = Question {
            method: "textDocument/hover",
            language,
            file: buffer.path().to_owned(),
            state: buffer.revision(),
            text: buffer.snapshot(),
            position: (cursor.line, before.encode_utf16().count()),
            hover: None,
            parent: None,
        };
        send(service, question);
    }

    pub(super) fn ask_completion(&mut self) -> bool {
        let Some(editor) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(language) = self.language(self.active) else {
            return false;
        };
        let command = self.provided.get(&language.module());
        let Some(service) = command.and_then(|command| self.services.get_mut(command)) else {
            return false;
        };
        if !service.ready {
            return false;
        }
        service
            .asked
            .retain(|_, asked| !matches!(asked, Asked::Complete(..)));
        let (buffer, cursor) = (editor.buffer(), editor.cursor());
        let before = buffer.line(cursor.line, 0..cursor.column);
        let question = Question {
            method: "textDocument/completion",
            language,
            file: buffer.path().to_owned(),
            state: editor.buffer().revision(),
            text: buffer.snapshot(),
            position: (cursor.line, before.encode_utf16().count()),
            hover: None,
            parent: None,
        };
        send(service, question);

        true
    }

    /// Сообщает готовому языковому серверу текст вкладки `index`, если он его не знает: в ответ
    /// сервер присылает ошибки файла.
    // ponytail: на каждую правку уходит весь текст файла; частичные правки, если большие
    // файлы начнут тормозить.
    pub(super) fn tell_server(&mut self, index: usize) {
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let command = self.provided.get(&language.module());
        let Some(service) = command.and_then(|command| self.services.get_mut(command)) else {
            return;
        };
        if !service.ready || !editor.buffer().is_supported() {
            return;
        }
        let file = editor.buffer().path();
        if service
            .opened
            .get(file)
            .is_some_and(|(known, _)| *known == editor.buffer().revision())
        {
            return;
        }
        let revision = editor.buffer().revision();
        tell(
            service,
            file.to_owned(),
            language,
            revision,
            editor.buffer().snapshot(),
        );
        // Семантические токены нового текста: прежний вопрос о файле забывается.
        if !service.legend.is_empty() {
            let file = file.to_owned();
            // Прежний вопрос о токенах файла отменяется и у сервера: ответ устарел бы.
            let stale: Vec<u64> = (service.asked.iter())
                .filter(|(_, asked)| matches!(asked, Asked::Tokens(known, _) if *known == file))
                .map(|(id, _)| *id)
                .collect();
            for id in stale {
                service.asked.remove(&id);
                service
                    .server
                    .notify("$/cancelRequest", json!({"id": id}), None);
            }
            let document = json!({"textDocument": {"uri": lsp::uri(&file)}});
            let id = service
                .server
                .request("textDocument/semanticTokens/full", document);
            service.asked.insert(id, Asked::Tokens(file, revision));
        }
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
            _ => Value::Null,
        };
        log!("запуск языкового сервера: {command}");
        match Server::start(command, root, self.proxy.clone()) {
            Ok(mut server) => {
                let id = server.request("initialize", lsp::initialize(root, options));
                let service = Service {
                    server,
                    ready: false,
                    asked: HashMap::from([(id, Asked::Start)]),
                    opened: HashMap::new(),
                    wanted: None,
                    working: 0,
                    legend: Vec::new(),
                    scanned: false,
                };
                self.services.insert(command.to_owned(), service);
            }
            Err(error) => self.say(error),
        }
    }

    /// Ctrl зажат, указатель двинулся или клавиша сменилась: слово под указателем проверяется
    /// у языкового сервера, и если у него есть определение, рисуется ссылкой.
    pub(super) fn point_link(&mut self) {
        let held = self.modifiers.control_key()
            && self.zone == Zone::Pane
            && !self.dragging
            && !self.grepping();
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
            state: editor.buffer().revision(),
            text: buffer.snapshot(),
            position: (word.0, before.encode_utf16().count()),
            hover: Some(word),
            parent: None,
        };
        // Сервер, который не запущен, не готов или индексирует проект, о слове не спрашивается.
        let command = self.provided.get(&language.module());
        if let Some(service) = command.and_then(|command| self.services.get_mut(command))
            && service.ready
            && !service.scanning()
        {
            send(service, question);
        }
    }

    /// Узнаёт у языкового сервера, где объявлены интерфейсы, названные классами файла `path`:
    /// по ним у методов, реализующих метод интерфейса, встаёт знак перехода к нему. Об
    /// интерфейсе спрашивается один раз; сервер, который не готов, спросят позже.
    pub(super) fn resolve(&mut self, path: &Path) {
        self.raise(path);
        let (Some(index), Some(heirs)) = (self.tab_of(path), self.implementing.get(path)) else {
            return;
        };
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let command = self.provided.get(&language.module());
        let Some(service) = command.and_then(|command| self.services.get_mut(command)) else {
            return;
        };
        if !service.ready || service.scanning() || !editor.buffer().is_supported() {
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
            if self.parents.contains_key(&key) || asked.contains(interface) {
                continue;
            }
            asked.push(interface.clone());
            let before = editor.buffer().line(*line, 0..*column);
            let question = Question {
                method: "textDocument/definition",
                language,
                file: path.to_owned(),
                state: editor.buffer().revision(),
                text: editor.buffer().snapshot(),
                position: (*line, before.encode_utf16().count()),
                hover: None,
                parent: Some(interface.clone()),
            };
            send(service, question);
        }
        for interface in asked {
            self.parents.insert((path.to_owned(), interface), None);
        }
    }

    /// Пересчитывает знаки перехода к методу интерфейса у методов файла `path` по тому, что
    /// известно об интерфейсах его классов.
    pub(super) fn raise(&mut self, path: &Path) {
        let heirs = self
            .implementing
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let ups = heirs.iter().filter_map(|heir| {
            let (line, method, interface) =
                (&heir.method.line, &heir.method_name, &heir.interface_name);
            let (target, methods) = self
                .parents
                .get(&(path.to_owned(), interface.clone()))?
                .as_ref()?;
            let (_, row, column) = methods.iter().find(|(name, ..)| name == method)?;

            Some((
                *line,
                target.clone(),
                Cursor {
                    line: *row,
                    column: *column,
                },
            ))
        });
        let ups = ups.collect();
        self.ups.insert(path.to_owned(), ups);
        self.redraw();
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
        if message.get("method").and_then(Value::as_str) == Some(lsp::DIAGNOSTICS) {
            return self.diagnosed(message.get("params").unwrap_or(&Value::Null));
        }
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            let kind = message
                .pointer("/params/value/kind")
                .and_then(Value::as_str);
            let done = message
                .pointer("/params/value/percentage")
                .and_then(Value::as_u64);
            let scanning = service.scanning();
            match (method, kind) {
                ("indexingStarted", _) | (_, Some("begin")) => service.working += 1,
                ("indexingEnded", _) | (_, Some("end")) => {
                    service.working = service.working.saturating_sub(1);
                    service.scanned = true;
                }
                // Ход работы: меняется только доля в подписи, и кадр - только если она другая.
                (_, Some("report")) => {
                    let busy = service.working > 0;
                    let indexed = done.or(self.indexed).filter(|_| busy);
                    if std::mem::replace(&mut self.indexed, indexed) != indexed {
                        self.redraw();
                    }
                    return;
                }
                _ => return,
            }
            // Доля сделанного, если сервер её сообщает, идёт в подпись индексации.
            let busy = service.working > 0;
            self.indexed = done.or(self.indexed).filter(|_| busy);
            ask(service);
            // Знаки интерфейсов всех вкладок пересчитываются один раз - когда первый скан
            // закончился.
            let ready = scanning && !service.scanning();
            self.rest();
            if ready {
                let open: Vec<PathBuf> = self
                    .tabs
                    .iter()
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                open.iter().for_each(|path| self.resolve(path));
            }

            return;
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
                service.legend = legend(&message);
                service.server.notify("initialized", json!({}), None);
                ask(service);
                // Открытые файлы уходят серверу сразу: он присылает их ошибки.
                (0..self.tabs.len()).for_each(|index| self.tell_server(index));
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
                    editor.buffer().path() == file && editor.buffer().revision() == state
                });
                // Ответ о слове, с которого указатель уже ушёл, не нужен.
                let pointed =
                    self.hovering == Some((word.0, word.1)) && self.modifiers.control_key();
                let found = failure.is_none() && !places.is_empty() && same && pointed;
                self.link = found.then_some((file, word));
                self.aim();
                self.redraw();
            }
            (Asked::Complete(file, state), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.completed(file, state, result);
            }
            (Asked::Complete(..), Some(failure)) => log!("дополнение: {failure}"),
            (Asked::Info(file), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.answered_info(file, result);
            }
            (Asked::Info(_), Some(_)) => {}
            (Asked::Tokens(file, revision), None) => {
                let data = message.pointer("/result/data").and_then(Value::as_array);
                let numbers: Vec<u64> = data
                    .map(|data| data.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                let tokens = crate::semantic::decode(&numbers, &service.legend);
                self.tokens_arrived(file, revision, tokens);
            }
            (Asked::Tokens(..), Some(failure)) => log!("семантическая подсветка: {failure}"),
            (Asked::Symbols(query), None) => {
                let asked = (self.prompt.as_ref()).is_some_and(|prompt| {
                    prompt.ask == super::prompt::Ask::Symbol && prompt.text == query
                });
                if asked {
                    let found = message.get("result").map(symbols).unwrap_or_default();
                    let root = self.tree.root().to_owned();
                    let hits = found.into_iter().map(|(name, path, place)| super::Hit {
                        label: format!(
                            "{name}   {}",
                            path.strip_prefix(&root).unwrap_or(&path).display()
                        ),
                        place: Some(place),
                        path,
                    });
                    self.offer(hits.collect());
                    self.redraw();
                }
            }
            (Asked::Symbols(_), Some(failure)) => self.say(failure),
            (Asked::Parent(file, interface), _) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                let Some((target, ..)) = places.into_iter().next() else {
                    return;
                };
                // Файл интерфейса читается в фоновом потоке: итог приходит событием `Parented`.
                let proxy = self.proxy.clone();
                thread::spawn(move || {
                    let methods =
                        std::fs::read_to_string(&target).map(|text| crate::syntax::declared(&text));
                    let parent = (target, methods.unwrap_or_default());
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Parented(file, interface, parent));
                });
            }
            (Asked::Places(file, state, method), failure) => {
                self.rest();
                // Ответ о файле, с которого ушли или который с тех пор правили, отбрасывается.
                let editor = self.tabs.get(self.active);
                if editor.is_none_or(|editor| {
                    editor.buffer().path() != file || editor.buffer().revision() != state
                }) {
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
                        match own && method == "textDocument/definition" {
                            true => self.define("textDocument/references"),
                            false => self.arrive(places),
                        }
                    }
                }
            }
        }
    }

    /// Места из ответа сервера: к единственному курсор переходит сразу, из нескольких выбирают
    /// во всплывающем списке у курсора; длинный список листается.
    // ponytail: позиция в строке от сервера - в единицах UTF-16, а берётся как число символов;
    // расходится, если левее на строке есть знаки вне основной плоскости (эмодзи).
    fn arrive(&mut self, mut places: Vec<(PathBuf, usize, usize)>) {
        let cursor = |line, column| Cursor { line, column };
        // Точка у знака нужна только всплывающему списку этого ответа.
        let at = self.menu_at.take().filter(|_| places.len() > 1);
        self.menu_at = at;
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        if self.tabs.get(self.active).is_some_and(constructs) {
            places.truncate(1);
        }
        match places.as_slice() {
            [] => self.say("ничего не найдено".into()),
            [(file, line, column)] => self.go(file.clone(), Some(cursor(*line, *column))),
            _ => {
                let root = self.tree.root().to_owned();
                let named = places.into_iter().map(|(file, line, column)| {
                    let name = file.strip_prefix(&root).unwrap_or(&file).display();

                    (format!("{name}:{}", line + 1), file, cursor(line, column))
                });
                let named = named.collect();
                self.choose_place(named);
            }
        }
        self.redraw();
    }

    /// Языковой сервер с номером запуска `id` завершился: следующий вопрос запустит его заново.
    pub(super) fn stopped(&mut self, id: u64) {
        let before = self.services.len();
        self.services.retain(|_, service| service.server.id != id);
        if self.services.len() != before {
            // Ошибки остановленного сервера уже никто не обновит.
            self.served.clear();
            self.remerge_all();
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
        if self.services.is_empty() {
            self.served.clear();
            self.remerge_all();
        }
        self.rest();
    }

    /// Проект сменился: серверы прежнего проекта останавливаются, их ошибки забываются.
    pub(super) fn stop_servers(&mut self) {
        self.services.clear();
        self.served.clear();
        self.checked.clear();
        self.remerge_all();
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
        self.served.remove(file);
        self.remerge(file);
        self.tip = None;
        self.rest();
    }

    /// Подпись в строке статуса о серверах: идёт индексация проекта либо вопрос ждёт ответа.
    fn rest(&mut self) {
        let waiting = |service: &Service| {
            let places = |asked| matches!(asked, &Asked::Places(..));

            service.wanted.is_some() || service.asked.values().any(places)
        };
        self.busy
            .retain(|&work| ![DEFINING, INDEXING, REFERENCING].contains(&work));
        if self.services.values().any(Service::scanning) {
            self.busy.push(INDEXING);
        } else if self.services.values().any(waiting) {
            self.busy.push(DEFINING);
        } else if self.services.values().any(|service| service.working > 0) {
            self.busy.push(REFERENCING);
        }
        self.redraw();
    }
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

/// Классы цвета видов семантических токенов из ответа на `initialize`; пусто - сервер их
/// не даёт или не умеет отдавать весь файл сразу.
fn legend(message: &Value) -> Vec<Option<crate::syntax::Class>> {
    let provider = message.pointer("/result/capabilities/semanticTokensProvider");
    let full = provider
        .and_then(|provider| provider.get("full"))
        .is_some_and(|full| full.as_bool() == Some(true) || full.is_object());
    let types = provider
        .and_then(|provider| provider.pointer("/legend/tokenTypes"))
        .and_then(Value::as_array)
        .filter(|_| full);

    types
        .map(|types| {
            (types.iter())
                .map(|kind| crate::semantic::class(kind.as_str().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default()
}

/// Стоит ли курсор на имени класса после `new`, возможно с пространством имён перед именем.
fn constructs(editor: &pepe_core::Editor) -> bool {
    let cursor = editor.cursor();
    let before = editor.buffer().line(cursor.line, 0..cursor.column);
    let name = |sign: char| sign.is_alphanumeric() || sign == '_' || sign == '\\';

    before.trim_end_matches(name).trim_end().ends_with("new")
}

/// Отправляет готовому серверу отложенный вопрос, когда он закончил первый скан проекта.
fn ask(service: &mut Service) {
    if service.scanning() {
        return;
    }
    if let Some(question) = service.wanted.take() {
        send(service, question);
    }
}

/// Отправляет серверу текст файла `file` в состоянии `state`: открывает файл у сервера или
/// заменяет его текст.
fn tell(service: &mut Service, file: PathBuf, language: Language, state: u64, text: Snapshot) {
    let address = lsp::uri(&file);
    match service.opened.get(&file).copied() {
        Some((_, version)) => {
            service.opened.insert(file, (state, version + 1));
            let document = json!({"uri": address, "version": version + 1});
            let params = json!({"textDocument": document, "contentChanges": [{"text": ""}]});
            let text = Some((text, "/params/contentChanges/0/text"));
            service
                .server
                .notify("textDocument/didChange", params, text);
        }
        None => {
            service.opened.insert(file, (state, 1));
            let document =
                json!({"uri": address, "languageId": language.id(), "version": 1, "text": ""});
            let text = Some((text, "/params/textDocument/text"));
            service.server.notify(
                "textDocument/didOpen",
                json!({"textDocument": document}),
                text,
            );
        }
    }
}

/// Отправляет серверу вопрос: сначала текст файла, если сервер его не знает или знает другой.
fn send(service: &mut Service, question: Question) {
    let (address, state) = (lsp::uri(&question.file), question.state);
    let known = service.opened.get(&question.file).map(|(known, _)| *known);
    if known != Some(state) {
        tell(
            service,
            question.file.clone(),
            question.language,
            state,
            question.text,
        );
    }
    let (line, character) = question.position;
    let position = json!({"line": line, "character": character});
    // У запроса использований свой `context`: само определение в их список не входит.
    // Дополнение с чужим `context` сервер отвергает, ему нужен вид вызова (1 - набор).
    let context = match question.method {
        "textDocument/completion" => json!({"triggerKind": 1}),
        _ => json!({"includeDeclaration": false}),
    };
    let params =
        json!({"textDocument": {"uri": address}, "position": position, "context": context});
    let id = service.server.request(question.method, params);
    let asked = match (question.hover, question.parent) {
        (Some(word), _) => Asked::Hover(question.file, state, word),
        (None, Some(interface)) => Asked::Parent(question.file, interface),
        (None, None) if question.method == "textDocument/completion" => {
            Asked::Complete(question.file, state)
        }
        (None, None) if question.method == "textDocument/hover" => Asked::Info(question.file),
        (None, None) => Asked::Places(question.file, state, question.method),
    };
    service.asked.insert(id, asked);
}

#[cfg(test)]
mod tests {
    use super::*;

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
