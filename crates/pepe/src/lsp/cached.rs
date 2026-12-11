//! Какие вопросы языковому серверу идут через общий кэш ответов (`infra::answers`) и о чём
//! они: о файле или о проекте.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Server;
use crate::infra::answers::Key;

/// Поле ответа, пришедшего из кэша: свежий ответ сервера на тот же запрос придёт следом.
pub const MARK: &str = "pepe/cached";

/// Сколько ответов помнит каждый сервер.
pub const LIMIT: usize = 256;

/// Вопросы о файле: ответ устаревает с правкой этого файла.
const OF_FILE: [&str; 3] = [
    "textDocument/semanticTokens/full",
    "textDocument/documentSymbol",
    "textDocument/inlayHint",
];

/// Вопросы о проекте: ответ устаревает с правкой любого файла.
const OF_PROJECT: [&str; 7] = [
    "textDocument/definition",
    "textDocument/implementation",
    "textDocument/references",
    "textDocument/hover",
    "textDocument/prepareTypeHierarchy",
    "typeHierarchy/supertypes",
    "typeHierarchy/subtypes",
];

/// Ключ кэша вопроса `method` с параметрами `params`; `None` - ответ не кэшируется:
/// дополнение, параметры вызова и быстрые исправления спрашиваются при наборе или правят текст.
pub fn key(method: &str, params: &Value) -> Option<Key> {
    let question = format!("{method} {params}");
    if OF_PROJECT.contains(&method) {
        return Some(Key::project(question));
    }

    (OF_FILE.contains(&method))
        .then(|| document(params))
        .flatten()
        .map(|file| Key::file(file, question))
}

/// Файл, о котором вопрос или уведомление с параметрами `params`.
fn document(params: &Value) -> Option<PathBuf> {
    super::path(params.pointer("/textDocument/uri")?.as_str()?)
}

impl Server {
    /// Ответ `message` на запрос: `true` - его показать. Ответ из кэша показывается всегда,
    /// свежий - если он отличается от показанного из кэша; ошибка после ответа из кэша - нет.
    pub fn should_show(&mut self, message: &Value) -> bool {
        if message.get(MARK).is_some() {
            return true;
        }
        let id = message.get("id").and_then(Value::as_u64);
        let Some(asking) = id.and_then(|id| self.asking.remove(&id)) else {
            return true;
        };
        match message
            .get("result")
            .filter(|_| message.get("error").is_none())
        {
            Some(result) => self.answers.answered(asking, result.clone()),
            None => !asking.shown(),
        }
    }

    /// На запрос `id` уже ответил кэш: свежий ответ сервера придёт следом.
    pub fn cached(&self, id: u64) -> bool {
        self.asking.get(&id).is_some_and(|asking| asking.shown())
    }

    /// Вопрос `id` отменён: его свежий ответ не нужен.
    pub fn forget(&mut self, id: u64) {
        self.asking.remove(&id);
    }

    /// Файл `file` изменился на диске (`None` - что угодно в проекте): ответы о нём и о
    /// проекте устаревают.
    pub fn stale(&mut self, file: Option<&Path>) {
        match file {
            Some(file) => self.answers.changed(file),
            None => self.answers.clear(),
        }
    }

    /// Серверу уходит уведомление `method`: правка файла делает устаревшими ответы о нём и
    /// о проекте, как и закрытие правленного - сервер возвращается к тексту с диска.
    pub(super) fn notification_sent(&mut self, method: &str, params: &Value) {
        match (method, document(params)) {
            ("textDocument/didChange", Some(file)) => {
                self.answers.changed(&file);
                self.edited.insert(file);
            }
            ("textDocument/didClose", Some(file)) if self.edited.remove(&file) => {
                self.answers.changed(&file);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn questions_while_typing_are_not_cached_and_file_questions_know_their_file() {
        let at = json!({"textDocument": {"uri": "file:///p/a.rs"}, "position": {}});
        assert!(key("textDocument/completion", &at).is_none());
        assert!(key("textDocument/signatureHelp", &at).is_none());
        assert!(key("textDocument/codeAction", &at).is_none());
        let file = Key::file(
            "/p/a.rs".into(),
            format!("textDocument/documentSymbol {at}"),
        );
        assert_eq!(key("textDocument/documentSymbol", &at), Some(file));
        let project = Key::project(format!("textDocument/references {at}"));
        assert_eq!(key("textDocument/references", &at), Some(project));
    }

    /// Вопрос об использованиях места `from` показанного файла; номер вопроса и номер сервера.
    fn ask_usages(app: &mut crate::app::App, command: &crate::lsp::Program) -> (u64, u64) {
        use crate::lsp::language_servers::{PendingRequest, Places};
        let from = Some(pepe_core::Cursor { line: 1, column: 9 });
        let (method, at) = (Places::References, None);
        app.send(crate::lang::nav::msg::NavMsg::Define { method, at, from });
        let service = app.parts.lsp.service(command).unwrap();
        let mut asked = service.asked.iter();
        let id = asked.find(|(_, asked)| matches!(asked, PendingRequest::Places(..)));

        (*id.unwrap().0, service.server.id)
    }

    /// Ответ из кэша, ушедший событием: номер сервера и сообщение.
    fn cached(events: &std::sync::mpsc::Receiver<crate::app::Event>) -> Option<(u64, Value)> {
        use crate::app::{Event, LspEvent};
        events.try_iter().find_map(|event| match event {
            Event::Lsp(LspEvent::Reply(id, message)) if message.get(MARK).is_some() => {
                Some((id, message))
            }
            _ => None,
        })
    }

    #[test]
    fn usages_asked_again_come_at_once_from_the_cache_and_fresh_ones_keep_the_pick() {
        let text = "<?php\nfunction f() {}\nf();\nf();\nf();\n";
        let (mut app, events) = crate::app::tests::with_tab("a.php", text);
        crate::app::harness::window(crate::app::component::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        let abilities = crate::lsp::language_servers::ServerCapabilities::default();
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        let file = app.parts.panes[0].to_owned();
        let at = |line: usize| {
            let place = json!({"line": line, "character": 0});
            json!({"uri": super::super::uri(&file), "range": {"start": place, "end": place}})
        };
        crate::app::tests::opened(&mut app, 0);
        let lines = |app: &crate::app::App| {
            let all = &app.parts.popup.menu().unwrap().all;
            (all.iter())
                .filter_map(|item| item.place.as_ref().map(|(_, line)| *line))
                .collect::<Vec<_>>()
        };
        let (id, server) = ask_usages(&mut app, &command);
        assert!(cached(&events).is_none(), "первый вопрос ждёт сервер");
        app.server_replied(server, json!({"id": id, "result": [at(2), at(3)]}));
        assert_eq!(lines(&app), [2, 3]);
        crate::app::tests::close_list(&mut app);
        // Тот же вопрос: список из кэша сразу, без ответа сервера.
        let (id, _) = ask_usages(&mut app, &command);
        let (server, message) = cached(&events).expect("ответ из кэша сразу");
        app.server_replied(server, message);
        assert_eq!(lines(&app), [2, 3]);
        app.parts.popup.pick_menu_row(1);
        // Свежий ответ другой: список обновляется, выбор остаётся на том же месте.
        app.server_replied(server, json!({"id": id, "result": [at(4), at(2), at(3)]}));
        assert_eq!(lines(&app), [4, 2, 3]);
        assert_eq!(app.parts.popup.menu().unwrap().picked, 2);
        // Тот же свежий ответ ещё раз - список не трогается, закрытый не открывается.
        crate::app::tests::close_list(&mut app);
        let (id, _) = ask_usages(&mut app, &command);
        let (server, message) = cached(&events).unwrap();
        app.server_replied(server, message);
        crate::app::tests::close_list(&mut app);
        app.server_replied(server, json!({"id": id, "result": [at(4), at(2), at(3)]}));
        assert!(app.parts.popup.menu().is_none());
        // Правка файла: ответы о проекте устарели.
        app.send(crate::editor::texts::msg::TextsMsg::Apply {
            on: crate::editor::texts::msg::On::Shown,
            command: pepe_core::Command::Type(" ".into()),
            scroll: crate::editor::texts::msg::ScrollAfter::Stay,
        });
        ask_usages(&mut app, &command);
        assert!(cached(&events).is_none(), "после правки - вопрос серверу");
    }

    #[test]
    fn change_on_disk_drops_the_answers_about_the_project() {
        let (mut app, events) = crate::app::tests::with_tab("a.php", "<?php\nfunction f() {}\n");
        let abilities = crate::lsp::language_servers::ServerCapabilities::default();
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        crate::app::tests::opened(&mut app, 0);
        let (id, server) = ask_usages(&mut app, &command);
        app.server_replied(server, json!({"id": id, "result": []}));
        ask_usages(&mut app, &command);
        assert!(cached(&events).is_some());
        let other = app.parts.texts[&app.parts.panes[0]]
            .buffer()
            .path()
            .with_file_name("b.php");
        let change = crate::platform::Change {
            path: other,
            presence: false,
        };
        let changes = vec![change];
        app.send(crate::files::disk::msg::DiskMsg::Changes {
            changes,
            lost: false,
        });
        ask_usages(&mut app, &command);
        assert!(
            cached(&events).is_none(),
            "после изменения на диске - вопрос серверу"
        );
    }
}
