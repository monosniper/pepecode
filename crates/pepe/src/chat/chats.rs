//! Чаты с Claude Code: сообщения из строки ввода, стенограмма во вкладке, запросы разрешений.

use crate::app::{ClaudeEvent, Effect, Effects};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::Command;

use crate::chat::{self, Chat, ChatUpdate};
use crate::text::{Text, t};
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
    editor::layout::rows,
    search::prompt::Hit,
};

/// Дописанная стенограмма уходит в подсветку и предпросмотр не чаще раза за столько.
const RETEXT: Duration = Duration::from_millis(250);

impl App {
    /// Enter в строке сообщения. В показанную стенограмму сообщение уходит её чату: работающему
    /// либо запущенному заново с той же сессией. Из любой другой вкладки начинается новый чат
    /// в каталоге проекта: его стенограмма создаётся и открывается вкладкой, и только потом
    /// чат запускается - всё, что он напишет, дописывается к уже прочитанному тексту.
    pub(crate) fn tell(&mut self) {
        let text = self
            .take_prompt()
            .map(|prompt| prompt.field.text)
            .unwrap_or_default();
        self.redraw();
        let Some(home) = chat::home().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let shown = self.tabs.shown().map(|editor| editor.buffer());
        let (script, root) = match shown.filter(|buffer| buffer.path().starts_with(home)) {
            Some(buffer) => {
                let first = buffer.line(0, 0..buffer.line_len(0));
                let root = first.trim_end().strip_prefix(chat::TITLE).map(Into::into);

                (
                    buffer.path().to_owned(),
                    root.unwrap_or_else(|| self.files.tree().root().to_owned()),
                )
            }
            None => {
                let (script, root) = match chat::session() {
                    Ok(id) => (
                        home.join(format!("{id}.md")),
                        self.files.tree().root().to_owned(),
                    ),
                    Err(error) => return self.fail(error),
                };
                let title = format!("{}{}\n", chat::TITLE, root.display());
                self.talk.waiting.insert(script.clone(), (root, text));

                return self.load(script, Some(title));
            }
        };
        self.launch_chat(script, &root, &text);
    }

    /// Отдаёт сообщение `text` чату стенограммы `script`. Неработающий чат готовится к запуску
    /// в каталоге `root` в фоновом потоке (запуск приходит событием `Launched`), сообщения ждут
    /// его.
    fn launch_chat(&mut self, script: PathBuf, root: &Path, text: &str) {
        if let Some((chat, turns)) = self.talk.chats.get_mut(&script) {
            chat.send_user_message(text.trim());
            *turns += 1;
            return self.update_busy_label();
        }
        let (_, texts) = (self.talk.launching.entry(script.clone()))
            .or_insert_with(|| (root.to_owned(), Vec::new()));
        texts.push(text.to_owned());
        if texts.len() > 1 {
            return;
        }
        let session = script
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (command, root) = (self.chrome.settings().claude.clone(), root.to_owned());
        self.proxy.clone().spawn(move || {
            Event::Claude(ClaudeEvent::Launched(
                script,
                chat::prepare(&command, &root, &session),
            ))
        });
    }

    /// Запуск чата стенограммы `script` готов: чат запускается, если его вкладка ещё открыта,
    /// и получает ждавшие сообщения.
    pub(crate) fn launched(&mut self, script: PathBuf, launch: Result<chat::Launch, String>) {
        let Some((root, texts)) = self.talk.launching.remove(&script) else {
            return;
        };
        if self.tabs.index_of(&script).is_none() {
            return;
        }
        let session = script.file_stem().unwrap_or_default().to_string_lossy();
        let proxy = self
            .proxy
            .map(|(script, told)| Event::Claude(ClaudeEvent::Chat(script, told)));
        let started =
            launch.and_then(|launch| Chat::start(launch, &root, script.clone(), &session, proxy));
        match started {
            Ok(chat) => self.talk.chats.insert(script.clone(), (chat, 0)),
            Err(error) => return self.fail(error),
        };
        log!("чат Claude в {}: {}", root.display(), script.display());
        for text in texts {
            self.launch_chat(script.clone(), &root, &text);
        }
    }

    /// Вкладка стенограммы `script` открылась: чат, ждавший её, запускается.
    pub(crate) fn script_shown(&mut self, script: &Path) {
        if let Some((root, text)) = self.talk.waiting.remove(script) {
            self.launch_chat(script.to_owned(), &root, &text);
        }
    }

    /// Событие чата со стенограммой `script`.
    pub(crate) fn on_chat_update(&mut self, script: &Path, told: ChatUpdate) {
        match told {
            ChatUpdate::Appended(text) => self.transcribe(script, text),
            // Дерево показанных каталогов следит за диском само; вкладка файла сверяется, даже
            // если её каталог не показан.
            ChatUpdate::FileEdited(path) => {
                if let Some(index) = self.tabs.index_of(&path) {
                    self.recheck(index);
                }
            }
            // Запрос чата, вкладку которого уже закрыли, остался бы без ответа навсегда.
            ChatUpdate::PermissionAsked(..) if !self.talk.chats.contains_key(script) => {}
            ChatUpdate::PermissionAsked(id, about, input) => {
                log!("Claude просит разрешения: {about}");
                let script = script.to_owned();
                (self.talk.permits).push_back(PermissionRequest {
                    script,
                    id,
                    about,
                    input,
                });
                self.redraw();
            }
            ChatUpdate::Done => {
                let written = self.talk.take_written();
                self.run_effects(Effects::one(Effect::Retext(written)));
                if let Some((_, turns)) = self.talk.chats.get_mut(script) {
                    *turns = turns.saturating_sub(1);
                }
                self.update_busy_label();
            }
            ChatUpdate::Ended => {
                if self.stop_chat(script) {
                    self.show_notice(t(Text::ChatEnded).into());
                }
            }
        }
    }

    /// Дописывает текст во вкладку стенограммы. Вид, в котором был виден её конец, идёт
    /// за текстом; курсор и выделение остаются на местах.
    fn transcribe(&mut self, script: &Path, text: String) {
        let Some(index) = self.tabs.index_of(script) else {
            return;
        };
        let shown = index == self.tabs.active();
        let editor = &mut self.tabs[index];
        let (last, top) = ((editor.rows() - 1) as f64, editor.top());
        editor.apply(Command::Append(text));
        if let (Some(surface), true) = (&self.surface, shown) {
            let page = rows(surface.window(), self.split) as f64;
            if last < top + page {
                let grown = (editor.rows() - 1) as f64;
                editor.apply(Command::Scroll((grown + 1.0 - page - top).max(0.0)));
            }
            self.redraw();
        }
        self.talk.written.insert(script.to_owned());
        self.talk
            .rehighlight_at
            .get_or_insert(Instant::now() + RETEXT);
    }

    /// Останавливает чат со стенограммой `script`; `false` - такого чата не было.
    pub(crate) fn stop_chat(&mut self, script: &Path) -> bool {
        let chat = self.talk.chats.remove(script);
        self.talk.permits.retain(|permit| permit.script != script);
        self.update_busy_label();

        chat.is_some()
    }

    /// Стенограмма ли это: её текст ведёт чат, с клавиатуры он не правится.
    pub(crate) fn is_script(path: &Path) -> bool {
        chat::home().is_some_and(|home| path.starts_with(home))
    }

    /// Подпись в строке статуса, пока хоть один чат занят ходом.
    fn update_busy_label(&mut self) {
        let chatting = self.talk.chats.values().any(|(_, turns)| *turns > 0);
        self.busy.set(BackgroundWork::Chatting, chatting);
        self.redraw();
    }

    /// Ctrl+Shift+L: сохранённые чаты списком в панели файлов, свежие сверху; список приходит
    /// событием `Chats`.
    pub(crate) fn list_chats(&mut self) {
        let Some(home) = chat::home() else {
            return;
        };
        let proxy = self.proxy.clone();
        self.begin(BackgroundWork::Searching);
        proxy.spawn(move || {
            let files = fs::read_dir(home).into_iter().flatten().flatten();
            let mut chats: Vec<_> = files
                .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
                .collect();
            chats.sort_by(|one, other| other.cmp(one));
            let hits = (chats.into_iter())
                .filter_map(|(_, path)| Some(Hit::file(first_line(&path)?, path, None)));
            Event::Claude(ClaudeEvent::Chats(hits.collect()))
        });
    }

    /// Список сохранённых чатов прочитан. Открытая за это время строка ввода важнее списка.
    pub(crate) fn listed(&mut self, chats: Vec<Hit>) {
        if self.find.prompt().is_some() {
            return;
        }
        if chats.is_empty() {
            return self.show_notice(t(Text::NoSavedChats).into());
        }
        self.offer(chats);
        self.focus(true);
        self.redraw();
    }
}

/// Предел начала стенограммы, где ищется первая реплика, байт.
const HEAD: u64 = 64 << 10;

/// Первая реплика стенограммы `path`: строка `> ` в первых `HEAD` байтах.
fn first_line(path: &Path) -> Option<String> {
    let head = BufReader::new(fs::File::open(path).ok()?.take(HEAD));

    (head.lines().map_while(Result::ok)).find_map(|line| line.strip_prefix("> ").map(str::to_owned))
}

/// Чаты Claude: работающие процессы и запросы разрешений.
#[derive(Default)]
pub(crate) struct Talk {
    /// Работающие чаты Claude по путям стенограмм: процесс и число ходов, которых он не закончил.
    pub(super) chats: HashMap<PathBuf, (Chat, usize)>,
    /// Новые чаты, ждущие вкладки своей стенограммы: каталог и первое сообщение.
    pub(super) waiting: HashMap<PathBuf, (PathBuf, String)>,
    /// Чаты, запуск которых готовится: каталог и ждущие сообщения.
    pub(super) launching: HashMap<PathBuf, (PathBuf, Vec<String>)>,
    pub(super) permits: VecDeque<PermissionRequest>,
    /// Стенограммы, дописанные после их последней подсветки, и когда их подсветить.
    pub(super) written: HashSet<PathBuf>,
    pub(super) rehighlight_at: Option<Instant>,
}

impl Talk {
    /// У файла `path` идёт чат.
    pub(crate) fn has_chat(&self, path: &Path) -> bool {
        self.chats.contains_key(path)
    }

    /// Стенограммы, дописанные после их последней подсветки: срок их переписи снимается.
    pub(crate) fn take_written(&mut self) -> Vec<PathBuf> {
        self.rehighlight_at = None;

        std::mem::take(&mut self.written).into_iter().collect()
    }

    /// Вкладки файла `path` больше нет: чат, ждавший её, не начнётся.
    pub(crate) fn forget_waiting(&mut self, path: &Path) {
        self.waiting.remove(path);
    }

    /// Первый запрос разрешения Claude.
    pub(crate) fn permit(&self) -> Option<&PermissionRequest> {
        self.permits.front()
    }
}

/// Запрос разрешения от чата.
pub(crate) struct PermissionRequest {
    /// Стенограмма чата.
    pub(crate) script: PathBuf,
    /// Номер запроса.
    pub(crate) id: String,
    /// Вопрос.
    pub(crate) about: String,
    /// Входные данные вызова.
    pub(crate) input: serde_json::Value,
}

impl crate::chat::chats::Talk {
    /// Ответ на первый в очереди запрос разрешения.
    pub(crate) fn answer_permit(&mut self, allowed: bool) {
        if let Some(permit) = self.permits.pop_front() {
            log!(
                "разрешение Claude ({}): {}",
                permit.about,
                if allowed { "да" } else { "нет" }
            );
            if let Some((chat, _)) = self.chats.get(&permit.script) {
                chat.answer(&permit.id, allowed.then_some(permit.input));
            }
        }
    }
}

impl Talk {
    /// Запрос разрешения Claude для строки статуса.
    pub(crate) fn permit_line(&self) -> Option<String> {
        self.permit()
            .map(|permit| crate::text::Phrase::ClaudeAsks(&permit.about).to_string())
    }
}

impl crate::app::Component for Talk {
    fn name(&self) -> &'static str {
        "talk"
    }

    /// Перепись текста дописанных стенограмм.
    fn next_deadline(&self) -> Option<Instant> {
        self.rehighlight_at
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut crate::app::Effects) {
        fx.push(crate::app::Effect::Retext(self.take_written()));
    }

    /// Готовящиеся и ждущие вкладки чаты забываются; работающие остаются.
    fn reset_after_panic(&mut self, _: &mut crate::app::Effects) {
        self.launching.clear();
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Buffer;

    use super::*;
    use crate::app::tests::headless;

    #[test]
    fn first_line_is_looked_for_only_near_the_start() {
        let place = crate::infra::util::TempDir::new("chathead");
        let script = place.join("a.md");
        fs::write(&script, "# Claude: a\n\n> привет\n").unwrap();
        assert_eq!(first_line(&script).as_deref(), Some("привет"));
        let far = format!("{}\n> поздно\n", "x".repeat(HEAD as usize));
        fs::write(&script, far).unwrap();
        assert_eq!(first_line(&script), None);
    }

    #[test]
    fn new_chat_starts_only_after_its_script_is_shown() {
        let (mut app, events) = headless();
        app.chrome.settings_mut().claude = "/nonexistent/claude".into();
        let dir = crate::infra::util::TempDir::new("talk");
        let script = dir.join("chat.md");
        fs::write(&script, "# чат\n").unwrap();
        let buffer = Buffer::open(&script).unwrap();
        (app.talk.waiting).insert(script.clone(), ("/".into(), "привет".into()));
        app.show(buffer);
        assert!(app.talk.waiting.is_empty());
        // Второе сообщение до готовности запуска ждёт его.
        app.launch_chat(script.clone(), Path::new("/"), "ещё");
        assert_eq!(app.talk.launching[&script].1, ["привет", "ещё"]);
        let launch = loop {
            match events.recv_timeout(Duration::from_secs(10)) {
                Ok(Event::Claude(ClaudeEvent::Launched(launched, launch)))
                    if launched == script =>
                {
                    break launch;
                }
                Ok(_) => {}
                Err(error) => panic!("{error}"),
            }
        };
        app.launched(script, launch);
        assert!(app.talk.launching.is_empty() && app.talk.chats.is_empty());
        // Чат запускался: команды нет, и ошибка запуска видна в строке статуса.
        assert!(
            app.notice
                .as_deref()
                .is_some_and(|notice| notice.contains("claude"))
        );
    }
}
