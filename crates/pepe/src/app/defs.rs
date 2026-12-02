//! Переход к определению и реализации: вопросы языковому серверу и его ответы.

use std::{collections::HashMap, path::PathBuf};

use pepe_core::Cursor;
use serde_json::{Value, json};

use super::{App, DEFINING, Hit};
use crate::{
    lsp::{self, Server},
    syntax::Language,
};

/// Чего редактор ждёт в ответ на запрос.
enum Asked {
    /// Ответа на `initialize`: после него сервер готов к вопросам.
    Start,
    /// Мест определения или реализации.
    Places,
}

/// Языковой сервер одного языка и то, что редактор ему уже сообщил.
pub(super) struct Service {
    server: Server,
    /// Сервер ответил на `initialize`.
    ready: bool,
    asked: HashMap<u64, Asked>,
    /// Файлы, открытые у сервера: состояние текста, которое он знает, и номер версии.
    opened: HashMap<PathBuf, (u64, i64)>,
    /// Вопрос, заданный до готовности сервера: метод запроса.
    wanted: Option<&'static str>,
}

impl App {
    /// Спрашивает у языкового сервера место определения (`textDocument/definition`) или
    /// реализации (`textDocument/implementation`) того, что стоит под курсором. Сервер языка
    /// запускается при первом вопросе; ответ приходит событием `Served`.
    pub(super) fn define(&mut self, method: &'static str) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let Some(language) = self.language(self.active) else {
            return self.say("для этого файла нет включённого модуля языка".into());
        };
        let command = self.commands[language.module()].clone();
        if command.is_empty() {
            return self.say(format!(
                "для языка {} не задан языковой сервер",
                language.id()
            ));
        }
        if !self.services.contains_key(&language) {
            // Без проекта сервер смотрит на каталог файла.
            let file = editor.buffer().path();
            let root = match self.has_project() {
                true => self.tree.root(),
                false => file.parent().unwrap_or(file),
            };
            log!("запуск языкового сервера {}: {command}", language.id());
            let started = Server::start(language, &command, root, self.proxy.clone());
            let started = started.and_then(|mut server| {
                let id = server.request("initialize", lsp::initialize(root))?;

                Ok(Service {
                    server,
                    ready: false,
                    asked: HashMap::from([(id, Asked::Start)]),
                    opened: HashMap::new(),
                    wanted: None,
                })
            });
            match started {
                Ok(service) => self.services.insert(language, service),
                Err(error) => return self.say(error),
            };
        }
        let ready = self.services.get_mut(&language).is_some_and(|service| {
            service.wanted = Some(method);

            service.ready
        });
        self.begin(DEFINING);
        if ready {
            self.locate(language);
        }
    }

    /// Отправляет готовому серверу отложенный вопрос о показанном файле: сначала текст файла,
    /// если сервер знает прежний, затем сам вопрос.
    fn locate(&mut self, language: Language) {
        let (Some(editor), Some(service)) =
            (self.tabs.get(self.active), self.services.get_mut(&language))
        else {
            return;
        };
        let Some(method) = service.wanted.take() else {
            return;
        };
        let (buffer, cursor) = (editor.buffer(), editor.cursor());
        let (file, address) = (buffer.path().to_owned(), lsp::uri(buffer.path()));
        let text = || {
            let mut text = Vec::new();
            // Запись в память не отказывает.
            let _ = buffer.snapshot().write_to(&mut text);

            String::from_utf8_lossy(&text).into_owned()
        };
        let state = editor.state();
        let synced = match service.opened.get(&file).copied() {
            Some((known, _)) if known == state => Ok(()),
            Some((_, version)) => {
                service.opened.insert(file, (state, version + 1));
                let document = json!({"uri": address, "version": version + 1});
                let changes = json!([{"text": text()}]);
                let params = json!({"textDocument": document, "contentChanges": changes});

                service.server.notify("textDocument/didChange", params)
            }
            None => {
                service.opened.insert(file, (state, 1));
                let document = json!({
                    "uri": address,
                    "languageId": language.id(),
                    "version": 1,
                    "text": text(),
                });

                service
                    .server
                    .notify("textDocument/didOpen", json!({"textDocument": document}))
            }
        };
        // Позиция в строке считается в единицах UTF-16, как её ждёт сервер.
        let before = buffer.line(cursor.line, 0..cursor.column);
        let position = json!({"line": cursor.line, "character": before.encode_utf16().count()});
        let params = json!({"textDocument": {"uri": address}, "position": position});
        let asked = synced.and_then(|()| service.server.request(method, params));
        match asked {
            Ok(id) => {
                service.asked.insert(id, Asked::Places);
            }
            Err(error) => {
                self.busy.retain(|&work| work != DEFINING);
                self.say(error);
            }
        }
    }

    /// Сообщение языкового сервера: ответ на запрос редактора. Остальные сообщения (уведомления,
    /// запросы сервера) редактору не нужны.
    pub(super) fn served(&mut self, language: Language, message: Value) {
        let Some(service) = self.services.get_mut(&language) else {
            return;
        };
        let asked = message
            .get("id")
            .and_then(Value::as_u64)
            .filter(|_| message.get("method").is_none());
        let Some(asked) = asked.and_then(|id| service.asked.remove(&id)) else {
            return;
        };
        let failure = message.get("error").map(|error| {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("без объяснения");

            format!("языковой сервер {}: {reason}", language.id())
        });
        match (asked, failure) {
            (Asked::Start, None) => {
                service.ready = true;
                if let Err(error) = service.server.notify("initialized", json!({})) {
                    return self.say(error);
                }
                self.locate(language);
            }
            (Asked::Places, None) => {
                self.busy.retain(|&work| work != DEFINING);
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                self.arrive(places);
            }
            (_, Some(failure)) => {
                self.busy.retain(|&work| work != DEFINING);
                self.say(failure);
            }
        }
    }

    /// Места из ответа сервера: к единственному курсор переходит сразу, несколько встают списком
    /// в панель файлов.
    // ponytail: позиция в строке от сервера - в единицах UTF-16, а берётся как число символов;
    // расходится, если левее на строке есть знаки вне основной плоскости (эмодзи).
    fn arrive(&mut self, places: Vec<(PathBuf, usize, usize)>) {
        let cursor = |line, column| Cursor { line, column };
        match places.as_slice() {
            [] => self.say("определение не найдено".into()),
            [(file, line, column)] => self.go(file.clone(), Some(cursor(*line, *column))),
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
                self.offer(hits);
                self.focus(true);
            }
        }
        self.redraw();
    }

    /// Языковой сервер завершился: следующий вопрос запустит его заново.
    pub(super) fn stopped(&mut self, language: Language) {
        if self.services.remove(&language).is_some() {
            self.busy.retain(|&work| work != DEFINING);
            self.say(format!("языковой сервер {} остановился", language.id()));
        }
    }
}
