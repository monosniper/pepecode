//! Чаты с Claude Code: сообщения из строки ввода, стенограмма во вкладке, запросы разрешений.

use crate::app::ask::Never;
use crate::app::{ClaudeEvent, Effect, Fx};
use crate::editor::texts::msg::{How, TextsMsg};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::chat::{self, Chat, ChatUpdate};
use crate::text::{Text, t};
use crate::{
    app::Event,
    chrome::{busy::msg::BusyMsg, status::BackgroundWork},
    search::prompt::msg::Hit,
};

/// Дописанная стенограмма уходит в подсветку и предпросмотр не чаще раза за столько.
const RETEXT: Duration = Duration::from_millis(250);

/// Сообщение компоненту чатов.
#[derive(Debug)]
pub(crate) enum Claude {
    /// Сообщение `text` из строки ввода. Показанная вкладка - стенограмма `script` (её
    /// первая строка) - получает его своему чату; иначе начинается новый чат в каталоге
    /// `root`. `command` - команда запуска Claude из настроек.
    Tell {
        text: String,
        shown: Option<(PathBuf, String)>,
        root: PathBuf,
        command: String,
    },
    /// Вкладка стенограммы открылась: чат, ждавший её, запускается.
    ScriptShown(PathBuf, String),
    /// Вкладка закрылась: её чат останавливается, ждавший её не начнётся.
    TabClosed(PathBuf),
    /// Запуск чата готов; `open` - его вкладка ещё открыта.
    Launched {
        script: PathBuf,
        launch: Result<chat::Launch, String>,
        open: bool,
    },
    /// Событие чата со стенограммой.
    Update(PathBuf, ChatUpdate),
    /// Ответ на первый в очереди запрос разрешения.
    #[expect(
        dead_code,
        reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
    )]
    Permit(bool),
    /// Сохранённые чаты списком.
    #[expect(
        dead_code,
        reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
    )]
    List,
}

impl crate::app::ask::Message for Claude {
    fn answered(_: crate::app::ask::Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}

impl Talk {
    fn tab_closed(&mut self, script: &Path, fx: &mut Fx<Talk>) {
        self.waiting.remove(script);
        if self.chats.contains_key(script) {
            self.stop_chat(script, fx);
        }
    }

    fn receive(&mut self, message: Claude, fx: &mut Fx<Talk>) {
        match message {
            Claude::Tell {
                text,
                shown,
                root,
                command,
            } => self.tell(text, shown, root, &command, fx),
            Claude::ScriptShown(script, command) => {
                if let Some((root, text)) = self.waiting.remove(&script) {
                    self.launch_chat(script, &root, &text, &command, fx);
                }
            }
            Claude::TabClosed(script) => self.tab_closed(&script, fx),
            Claude::Launched {
                script,
                launch,
                open,
            } => self.launched(script, launch, open, fx),
            Claude::Update(script, told) => self.update(script, told, fx),
            Claude::Permit(allowed) => self.answer_permit(allowed),
            Claude::List => list_chats(fx),
        }
    }
}

impl Talk {
    /// Сообщение `text` в показанную стенограмму уходит её чату: работающему либо запущенному
    /// заново с той же сессией. Из любой другой вкладки начинается новый чат в каталоге
    /// проекта: его стенограмма создаётся и открывается вкладкой, и только потом чат
    /// запускается - всё, что он напишет, дописывается к уже прочитанному тексту.
    fn tell(
        &mut self,
        text: String,
        shown: Option<(PathBuf, String)>,
        root: PathBuf,
        command: &str,
        fx: &mut Fx<Talk>,
    ) {
        let Some(home) = chat::home().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let (script, root) = match shown.filter(|(path, _)| path.starts_with(home)) {
            Some((script, first)) => {
                let named = first.trim_end().strip_prefix(chat::TITLE).map(Into::into);

                (script, named.unwrap_or(root))
            }
            None => {
                let script = match chat::session() {
                    Ok(id) => home.join(format!("{id}.md")),
                    Err(error) => return fx.push(Effect::Fail(error)),
                };
                let title = format!("{}{}\n", chat::TITLE, root.display());
                self.waiting.insert(script.clone(), (root, text));

                let how = How {
                    template: Some(title),
                    ..How::default()
                };
                return fx.to(TextsMsg::Open {
                    path: script,
                    at: None,
                    how,
                });
            }
        };
        self.launch_chat(script, &root, &text, command, fx);
    }

    /// Отдаёт сообщение `text` чату стенограммы `script`. Неработающий чат готовится к запуску
    /// командой `command` в каталоге `root` в фоновом потоке (запуск приходит событием
    /// `Launched`), сообщения ждут его.
    fn launch_chat(
        &mut self,
        script: PathBuf,
        root: &Path,
        text: &str,
        command: &str,
        fx: &mut Fx<Talk>,
    ) {
        if let Some((chat, turns)) = self.chats.get_mut(&script) {
            chat.send_user_message(text.trim());
            *turns += 1;
            return self.update_busy_label(fx);
        }
        let (_, texts) =
            (self.launching.entry(script.clone())).or_insert_with(|| (root.to_owned(), Vec::new()));
        texts.push(text.to_owned());
        if texts.len() > 1 {
            return;
        }
        let session = script
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (command, root) = (command.to_owned(), root.to_owned());
        fx.legacy_background(move || {
            Event::Claude(ClaudeEvent::Launched(
                script,
                chat::prepare(&command, &root, &session),
            ))
        });
    }

    /// Запуск чата стенограммы `script` готов: чат запускается, если его вкладка ещё открыта
    /// (`open`), и получает ждавшие сообщения.
    fn launched(
        &mut self,
        script: PathBuf,
        launch: Result<chat::Launch, String>,
        open: bool,
        fx: &mut Fx<Talk>,
    ) {
        let Some((root, texts)) = self.launching.remove(&script) else {
            return;
        };
        if !open {
            return;
        }
        let session = script.file_stem().unwrap_or_default().to_string_lossy();
        let proxy =
            (self.proxy).map(|(script, told)| Event::Claude(ClaudeEvent::Chat(script, told)));
        let started =
            launch.and_then(|launch| Chat::start(launch, &root, script.clone(), &session, proxy));
        match started {
            Ok(chat) => self.chats.insert(script.clone(), (chat, 0)),
            Err(error) => return fx.push(Effect::Fail(error)),
        };
        log!("чат Claude в {}: {}", root.display(), script.display());
        for text in texts {
            // Чат уже работает: команда запуска не нужна.
            self.launch_chat(script.clone(), &root, &text, "", fx);
        }
    }

    /// Событие чата со стенограммой `script`.
    fn update(&mut self, script: PathBuf, told: ChatUpdate, fx: &mut Fx<Talk>) {
        match told {
            ChatUpdate::Appended(text) => {
                self.written.insert(script.clone());
                (self.rehighlight_at).get_or_insert(Instant::now() + RETEXT);
                fx.push(Effect::Transcribe(script, text));
            }
            // Дерево показанных каталогов следит за диском само; вкладка файла сверяется, даже
            // если её каталог не показан.
            ChatUpdate::FileEdited(path) => fx.push(Effect::Recheck(path)),
            // Запрос чата, вкладку которого уже закрыли, остался бы без ответа навсегда.
            ChatUpdate::PermissionAsked(..) if !self.chats.contains_key(&script) => {}
            ChatUpdate::PermissionAsked(id, about, input) => {
                log!("Claude просит разрешения: {about}");
                (self.permits).push_back(PermissionRequest {
                    script,
                    id,
                    about,
                    input,
                });
                fx.redraw();
            }
            ChatUpdate::Done => {
                fx.push(Effect::Retext(self.take_written()));
                if let Some((_, turns)) = self.chats.get_mut(&script) {
                    *turns = turns.saturating_sub(1);
                }
                self.update_busy_label(fx);
            }
            ChatUpdate::Ended => {
                if self.stop_chat(&script, fx) {
                    fx.push(Effect::Notice(t(Text::ChatEnded).into()));
                }
            }
        }
    }

    /// Останавливает чат со стенограммой `script`; `false` - такого чата не было.
    fn stop_chat(&mut self, script: &Path, fx: &mut Fx<Talk>) -> bool {
        let chat = self.chats.remove(script);
        self.permits.retain(|permit| permit.script != script);
        self.update_busy_label(fx);

        chat.is_some()
    }

    /// Подпись в строке статуса, пока хоть один чат занят ходом.
    fn update_busy_label(&mut self, fx: &mut Fx<Talk>) {
        let chatting = self.chats.values().any(|(_, turns)| *turns > 0);
        fx.push(Effect::Busy(BusyMsg::Set(
            BackgroundWork::Chatting,
            chatting,
        )));
    }
}

/// Стенограмма ли это: её текст ведёт чат, с клавиатуры он не правится.
pub(crate) fn is_script(path: &Path) -> bool {
    chat::home().is_some_and(|home| path.starts_with(home))
}

/// Ctrl+Shift+L: сохранённые чаты списком в панели файлов, свежие сверху; список приходит
/// событием `Chats`.
fn list_chats(fx: &mut Fx<Talk>) {
    let Some(home) = chat::home() else {
        return;
    };
    fx.push(Effect::Busy(BusyMsg::Start(BackgroundWork::Searching)));
    fx.legacy_background(move || {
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

/// Предел начала стенограммы, где ищется первая реплика, байт.
const HEAD: u64 = 64 << 10;

/// Первая реплика стенограммы `path`: строка `> ` в первых `HEAD` байтах.
fn first_line(path: &Path) -> Option<String> {
    let head = BufReader::new(fs::File::open(path).ok()?.take(HEAD));

    (head.lines().map_while(Result::ok)).find_map(|line| line.strip_prefix("> ").map(str::to_owned))
}

/// Чаты Claude: работающие процессы и запросы разрешений.
#[derive(Debug)]
pub(crate) struct Talk {
    /// Очередь событий окна: в неё пишут процессы чатов.
    proxy: crate::app::Proxy,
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
    pub(crate) fn new(proxy: crate::app::Proxy) -> Self {
        Self {
            proxy,
            chats: HashMap::new(),
            waiting: HashMap::new(),
            launching: HashMap::new(),
            permits: VecDeque::new(),
            written: HashSet::new(),
            rehighlight_at: None,
        }
    }

    /// У файла `path` идёт чат.
    pub(crate) fn has_chat(&self, path: &Path) -> bool {
        self.chats.contains_key(path)
    }

    /// Стенограммы, дописанные после их последней подсветки: срок их переписи снимается.
    pub(crate) fn take_written(&mut self) -> Vec<PathBuf> {
        self.rehighlight_at = None;

        std::mem::take(&mut self.written).into_iter().collect()
    }

    /// Первый запрос разрешения Claude.
    pub(crate) fn permit(&self) -> Option<&PermissionRequest> {
        self.permits.front()
    }
}

/// Запрос разрешения от чата.
#[derive(Debug)]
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

impl Talk {
    /// Ответ на первый в очереди запрос разрешения.
    fn answer_permit(&mut self, allowed: bool) {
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

/// Имя срока в трассе.
const RETEXT_DEADLINE: &str = "перепись стенограмм";

impl crate::app::Component for Talk {
    const PART: crate::app::Part = crate::app::Part::Talk;
    type Msg = Claude;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.receive(msg, fx);
    }

    /// Вкладка стенограммы закрыта: её чат останавливается, ждавший её не начнётся.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        match fact {
            crate::app::Fact::Closed { path, .. } => self.tab_closed(path, fx),
            crate::app::Fact::Resynced(state) => {
                let gone: Vec<PathBuf> = (self.chats.keys())
                    .filter(|script| !state.has(script))
                    .cloned()
                    .collect();
                for script in gone {
                    self.tab_closed(&script, fx);
                }
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Перепись текста дописанных стенограмм.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.rehighlight_at.map(|at| (at, RETEXT_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        fx.push(crate::app::Effect::Retext(self.take_written()));
    }

    /// Готовящиеся и ждущие вкладки чаты забываются; работающие остаются.
    fn reset_after_panic(&mut self) {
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
        app.parts
            .config
            .tune(|settings| settings.claude = "/nonexistent/claude".into());
        let dir = crate::infra::util::TempDir::new("talk");
        let script = dir.join("chat.md");
        fs::write(&script, "# чат\n").unwrap();
        let buffer = Buffer::open(&script).unwrap();
        (app.parts.talk.waiting).insert(script.clone(), ("/".into(), "привет".into()));
        crate::app::tests::open_read(&mut app, buffer);
        assert!(app.parts.talk.waiting.is_empty());
        // Второе сообщение до готовности запуска ждёт его.
        let command = app.parts.config.settings().claude.clone();
        app.within(
            |parts| &mut parts.talk,
            |talk, fx| talk.launch_chat(script.clone(), Path::new("/"), "ещё", &command, fx),
        );
        assert_eq!(app.parts.talk.launching[&script].1, ["привет", "ещё"]);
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
        app.claude(Claude::Launched {
            script,
            launch,
            open: true,
        });
        assert!(app.parts.talk.launching.is_empty() && app.parts.talk.chats.is_empty());
        // Чат запускался: команды нет, и ошибка запуска видна в строке статуса.
        assert!(
            app.parts
                .notice
                .text()
                .is_some_and(|notice| notice.contains("claude"))
        );
    }
}
